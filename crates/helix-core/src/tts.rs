use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::sync::{watch, Mutex as TokioMutex};

use crate::events::EventSink;
use crate::voice_mode::pcm16_to_wav_bytes;

pub const KOKORO_MODEL_ID: &str = "kokoro-82m-v1.0-int8";
pub const KOKORO_MODEL_NAME: &str = "Kokoro-82M v1.0 Neural TTS (INT8)";
pub const KOKORO_DEFAULT_BASE_URL: &str =
    "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0";
pub const KOKORO_SAMPLE_RATE_HZ: u32 = 24_000;
pub const KOKORO_DEFAULT_VOICE: &str = "af_heart";
const KOKORO_STYLE_DIM: usize = 256;
const KOKORO_MAX_PHONEME_TOKENS: usize = 508;

#[derive(Debug, Clone, Copy)]
pub struct KokoroFileSpec {
    pub filename: &'static str,
    pub approx_bytes: u64,
}

pub const KOKORO_MODEL_FILES: &[KokoroFileSpec] = &[
    KokoroFileSpec {
        filename: "kokoro-v1.0.int8.onnx",
        approx_bytes: 92_361_271,
    },
    KokoroFileSpec {
        filename: "voices-v1.0.bin",
        approx_bytes: 28_214_398,
    },
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KokoroVoiceOption {
    pub id: String,
    pub label: String,
    pub accent: String,
}

pub fn available_kokoro_voices() -> Vec<KokoroVoiceOption> {
    vec![
        KokoroVoiceOption {
            id: "af_heart".to_string(),
            label: "Heart (Warm, Natural)".to_string(),
            accent: "US Female".to_string(),
        },
        KokoroVoiceOption {
            id: "af_bella".to_string(),
            label: "Bella".to_string(),
            accent: "US Female".to_string(),
        },
        KokoroVoiceOption {
            id: "af_sarah".to_string(),
            label: "Sarah".to_string(),
            accent: "US Female".to_string(),
        },
        KokoroVoiceOption {
            id: "af_sky".to_string(),
            label: "Sky".to_string(),
            accent: "US Female".to_string(),
        },
        KokoroVoiceOption {
            id: "am_michael".to_string(),
            label: "Michael".to_string(),
            accent: "US Male".to_string(),
        },
        KokoroVoiceOption {
            id: "am_adam".to_string(),
            label: "Adam".to_string(),
            accent: "US Male".to_string(),
        },
        KokoroVoiceOption {
            id: "bf_emma".to_string(),
            label: "Emma".to_string(),
            accent: "UK Female".to_string(),
        },
        KokoroVoiceOption {
            id: "bf_isabella".to_string(),
            label: "Isabella".to_string(),
            accent: "UK Female".to_string(),
        },
        KokoroVoiceOption {
            id: "bm_george".to_string(),
            label: "George".to_string(),
            accent: "UK Male".to_string(),
        },
        KokoroVoiceOption {
            id: "bm_lewis".to_string(),
            label: "Lewis".to_string(),
            accent: "UK Male".to_string(),
        },
    ]
}

pub fn approx_total_kokoro_bytes() -> u64 {
    KOKORO_MODEL_FILES.iter().map(|f| f.approx_bytes).sum()
}

pub fn is_kokoro_tts_supported() -> bool {
    !cfg!(all(target_os = "macos", target_arch = "x86_64"))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KokoroTtsStatus {
    pub model_id: String,
    pub model_name: String,
    pub supported: bool,
    pub installed: bool,
    pub loaded: bool,
    pub downloading: bool,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub size_on_disk_bytes: u64,
    pub model_dir: String,
    pub voices: Vec<KokoroVoiceOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KokoroDownloadProgressEvent {
    pub model_id: String,
    pub status: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KokoroSynthesizeResult {
    pub audio_base64: String,
    pub audio_mime: String,
    pub sample_rate: u32,
    pub duration_ms: u64,
}

#[cfg(not(all(target_os = "macos", target_arch = "x86_64")))]
struct LoadedKokoroEngine {
    session: ort::session::Session,
    token_input_name: String,
    g2p_us: misaki_rs::G2P,
    g2p_gb: misaki_rs::G2P,
    voices_cache: HashMap<String, Vec<f32>>,
    last_used: Instant,
}

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
struct LoadedKokoroEngine {
    last_used: Instant,
}

#[derive(Default)]
struct DownloadState {
    downloading: bool,
    downloaded_bytes: u64,
    total_bytes: u64,
    current_file: Option<String>,
    error: Option<String>,
    cancel_tx: Option<watch::Sender<bool>>,
}

pub struct KokoroTtsManager {
    models_root: PathBuf,
    base_url: String,
    engine: Arc<TokioMutex<Option<LoadedKokoroEngine>>>,
    download_state: Arc<TokioMutex<DownloadState>>,
    download_lock: Arc<TokioMutex<()>>,
}

impl Default for KokoroTtsManager {
    fn default() -> Self {
        Self::new(std::env::temp_dir().join("helix-acp"))
    }
}

impl KokoroTtsManager {
    pub fn new(data_dir: PathBuf) -> Self {
        Self::with_base_url(data_dir, KOKORO_DEFAULT_BASE_URL.to_string())
    }

    pub fn with_base_url(data_dir: PathBuf, base_url: String) -> Self {
        Self {
            models_root: data_dir.join("voice").join("tts"),
            base_url: base_url.trim_end_matches('/').to_string(),
            engine: Arc::new(TokioMutex::new(None)),
            download_state: Arc::new(TokioMutex::new(DownloadState::default())),
            download_lock: Arc::new(TokioMutex::new(())),
        }
    }

    pub fn model_dir(&self) -> PathBuf {
        self.models_root.join(KOKORO_MODEL_ID)
    }

    fn inspect_installed(&self) -> (bool, u64) {
        let dir = self.model_dir();
        let mut all_present = true;
        let mut total_size = 0u64;
        for spec in KOKORO_MODEL_FILES {
            let path = dir.join(spec.filename);
            match std::fs::metadata(&path) {
                Ok(meta) if meta.is_file() && meta.len() > 0 => {
                    total_size = total_size.saturating_add(meta.len());
                }
                _ => {
                    all_present = false;
                }
            }
        }
        (all_present, total_size)
    }

    pub fn is_installed(&self) -> bool {
        self.inspect_installed().0
    }

    pub async fn get_status(&self) -> KokoroTtsStatus {
        let (installed, size_on_disk_bytes) = self.inspect_installed();
        let loaded = self.engine.lock().await.is_some();
        let dl = self.download_state.lock().await;
        let total_bytes = if dl.total_bytes > 0 {
            dl.total_bytes
        } else if installed {
            size_on_disk_bytes
        } else {
            approx_total_kokoro_bytes()
        };
        let downloaded_bytes = if dl.downloading {
            dl.downloaded_bytes
        } else if installed {
            size_on_disk_bytes
        } else {
            0
        };
        KokoroTtsStatus {
            model_id: KOKORO_MODEL_ID.to_string(),
            model_name: KOKORO_MODEL_NAME.to_string(),
            supported: is_kokoro_tts_supported(),
            installed,
            loaded,
            downloading: dl.downloading,
            downloaded_bytes,
            total_bytes,
            size_on_disk_bytes,
            model_dir: self.model_dir().to_string_lossy().to_string(),
            voices: available_kokoro_voices(),
            current_file: dl.current_file.clone(),
            error: dl.error.clone(),
        }
    }

    pub async fn cancel_download(&self) -> KokoroTtsStatus {
        {
            let dl = self.download_state.lock().await;
            if let Some(tx) = &dl.cancel_tx {
                let _ = tx.send(true);
            }
        }
        self.get_status().await
    }

    pub async fn unload(&self) {
        let mut guard = self.engine.lock().await;
        *guard = None;
    }

    pub async fn delete_model(&self) -> Result<KokoroTtsStatus, String> {
        let _ = self.cancel_download().await;
        let _dl_guard = self.download_lock.lock().await;
        self.unload().await;

        let dir = self.model_dir();
        if dir.exists() {
            tokio::fs::remove_dir_all(&dir)
                .await
                .map_err(|e| format!("Failed to delete Kokoro TTS directory: {}", e))?;
        }
        {
            let mut dl = self.download_state.lock().await;
            dl.downloading = false;
            dl.downloaded_bytes = 0;
            dl.total_bytes = approx_total_kokoro_bytes();
            dl.current_file = None;
            dl.error = None;
            dl.cancel_tx = None;
        }
        Ok(self.get_status().await)
    }

    pub async fn download_model(&self, sink: Arc<dyn EventSink>) -> Result<KokoroTtsStatus, String> {
        if !is_kokoro_tts_supported() {
            return Err("Kokoro ONNX TTS is not supported on Intel macOS (x86_64).".to_string());
        }

        let _dl_guard = self.download_lock.lock().await;
        if self.is_installed() {
            return Ok(self.get_status().await);
        }

        let dir = self.model_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| format!("Failed to create Kokoro TTS directory: {}", e))?;

        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let approx_total = approx_total_kokoro_bytes();
        {
            let mut dl = self.download_state.lock().await;
            dl.downloading = true;
            dl.downloaded_bytes = 0;
            dl.total_bytes = approx_total;
            dl.current_file = None;
            dl.error = None;
            dl.cancel_tx = Some(cancel_tx);
        }

        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .user_agent("helix-acp")
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {}", e))?;

        let mut downloaded_total: u64 = 0;

        let result: Result<(), DownloadFailure> = async {
            for spec in KOKORO_MODEL_FILES {
                if *cancel_rx.borrow() {
                    return Err(DownloadFailure::Cancelled);
                }
                let dest = dir.join(spec.filename);
                if let Ok(meta) = tokio::fs::metadata(&dest).await {
                    if meta.is_file() && meta.len() > 0 {
                        downloaded_total = downloaded_total.saturating_add(meta.len());
                        continue;
                    }
                }

                {
                    let mut dl = self.download_state.lock().await;
                    dl.current_file = Some(spec.filename.to_string());
                }
                emit_tts_progress(
                    &sink,
                    KokoroDownloadProgressEvent {
                        model_id: KOKORO_MODEL_ID.to_string(),
                        status: "downloading".to_string(),
                        downloaded_bytes: downloaded_total,
                        total_bytes: approx_total,
                        percent: compute_percent(downloaded_total, approx_total, false),
                        current_file: Some(spec.filename.to_string()),
                        error: None,
                    },
                );

                let url = format!("{}/{}", self.base_url, spec.filename);
                let resp = client
                    .get(&url)
                    .send()
                    .await
                    .map_err(|e| DownloadFailure::Error(format!("Failed to download {}: {}", spec.filename, e)))?;
                if !resp.status().is_success() {
                    return Err(DownloadFailure::Error(format!(
                        "Failed to download {}: HTTP {}",
                        spec.filename,
                        resp.status()
                    )));
                }

                let part = dest.with_extension("part");
                let mut file = tokio::fs::File::create(&part)
                    .await
                    .map_err(|e| DownloadFailure::Error(format!("Failed to create {}: {}", part.display(), e)))?;
                let mut stream = resp.bytes_stream();
                let mut last_emit = Instant::now();

                loop {
                    tokio::select! {
                        changed = cancel_rx.changed() => {
                            if changed.is_ok() && *cancel_rx.borrow() {
                                drop(file);
                                let _ = tokio::fs::remove_file(&part).await;
                                return Err(DownloadFailure::Cancelled);
                            }
                        }
                        chunk = stream.next() => {
                            match chunk {
                                Some(Ok(bytes)) => {
                                    file.write_all(&bytes)
                                        .await
                                        .map_err(|e| DownloadFailure::Error(format!("Write error for {}: {}", spec.filename, e)))?;
                                    downloaded_total = downloaded_total.saturating_add(bytes.len() as u64);
                                    if last_emit.elapsed() >= Duration::from_millis(120) {
                                        last_emit = Instant::now();
                                        {
                                            let mut dl = self.download_state.lock().await;
                                            dl.downloaded_bytes = downloaded_total;
                                        }
                                        emit_tts_progress(
                                            &sink,
                                            KokoroDownloadProgressEvent {
                                                model_id: KOKORO_MODEL_ID.to_string(),
                                                status: "downloading".to_string(),
                                                downloaded_bytes: downloaded_total,
                                                total_bytes: approx_total.max(downloaded_total),
                                                percent: compute_percent(downloaded_total, approx_total.max(downloaded_total), false),
                                                current_file: Some(spec.filename.to_string()),
                                                error: None,
                                            },
                                        );
                                    }
                                }
                                Some(Err(e)) => {
                                    drop(file);
                                    let _ = tokio::fs::remove_file(&part).await;
                                    return Err(DownloadFailure::Error(format!("Stream error for {}: {}", spec.filename, e)));
                                }
                                None => break,
                            }
                        }
                    }
                }

                file.flush()
                    .await
                    .map_err(|e| DownloadFailure::Error(format!("Flush error for {}: {}", spec.filename, e)))?;
                drop(file);
                tokio::fs::rename(&part, &dest)
                    .await
                    .map_err(|e| DownloadFailure::Error(format!("Rename error for {}: {}", spec.filename, e)))?;
            }
            Ok(())
        }
        .await;

        match result {
            Ok(()) => {
                {
                    let mut dl = self.download_state.lock().await;
                    dl.downloading = false;
                    dl.downloaded_bytes = downloaded_total;
                    dl.total_bytes = downloaded_total;
                    dl.current_file = None;
                    dl.error = None;
                    dl.cancel_tx = None;
                }
                emit_tts_progress(
                    &sink,
                    KokoroDownloadProgressEvent {
                        model_id: KOKORO_MODEL_ID.to_string(),
                        status: "ready".to_string(),
                        downloaded_bytes: downloaded_total,
                        total_bytes: downloaded_total,
                        percent: 100,
                        current_file: None,
                        error: None,
                    },
                );
                Ok(self.get_status().await)
            }
            Err(DownloadFailure::Cancelled) => {
                {
                    let mut dl = self.download_state.lock().await;
                    dl.downloading = false;
                    dl.current_file = None;
                    dl.error = None;
                    dl.cancel_tx = None;
                }
                emit_tts_progress(
                    &sink,
                    KokoroDownloadProgressEvent {
                        model_id: KOKORO_MODEL_ID.to_string(),
                        status: "cancelled".to_string(),
                        downloaded_bytes: downloaded_total,
                        total_bytes: approx_total,
                        percent: 0,
                        current_file: None,
                        error: None,
                    },
                );
                Err("Kokoro TTS download cancelled".to_string())
            }
            Err(DownloadFailure::Error(msg)) => {
                {
                    let mut dl = self.download_state.lock().await;
                    dl.downloading = false;
                    dl.current_file = None;
                    dl.error = Some(msg.clone());
                    dl.cancel_tx = None;
                }
                emit_tts_progress(
                    &sink,
                    KokoroDownloadProgressEvent {
                        model_id: KOKORO_MODEL_ID.to_string(),
                        status: "error".to_string(),
                        downloaded_bytes: downloaded_total,
                        total_bytes: approx_total,
                        percent: 0,
                        current_file: None,
                        error: Some(msg.clone()),
                    },
                );
                Err(msg)
            }
        }
    }

    /// Synthesizes natural 24 kHz neural speech as a base64-encoded WAV.
    pub async fn synthesize_wav_base64(
        &self,
        text: &str,
        voice_id: &str,
        speed: f32,
    ) -> Result<KokoroSynthesizeResult, String> {
        let clean = text.trim().to_string();
        if clean.is_empty() {
            return Err("Text to synthesize is empty".to_string());
        }
        if !self.is_installed() {
            return Err("Kokoro TTS model is not downloaded yet".to_string());
        }

        #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
        {
            let _ = (voice_id, speed);
            Err("Kokoro ONNX TTS is not supported on Intel macOS (x86_64).".to_string())
        }

        #[cfg(not(all(target_os = "macos", target_arch = "x86_64")))]
        {
            let model_dir = self.model_dir();
            let engine_arc = self.engine.clone();
            let voice = if voice_id.trim().is_empty() {
                KOKORO_DEFAULT_VOICE.to_string()
            } else {
                voice_id.trim().to_string()
            };
            let clamped_speed = speed.clamp(0.6, 1.8);
            let started = Instant::now();

            let pcm_bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
                let mut guard = engine_arc.blocking_lock();
                if guard.is_none() {
                    let onnx_path = model_dir.join(KOKORO_MODEL_FILES[0].filename);
                    let session = ort::session::Session::builder()
                        .map_err(|e| format!("Failed to init ONNX session builder: {}", e))?
                        .commit_from_file(&onnx_path)
                        .map_err(|e| format!("Failed to load Kokoro ONNX model: {}", e))?;

                    let token_input_name = session
                        .inputs()
                        .first()
                        .map(|i| i.name().to_string())
                        .unwrap_or_else(|| "tokens".to_string());

                    *guard = Some(LoadedKokoroEngine {
                        session,
                        token_input_name,
                        g2p_us: misaki_rs::G2P::new(misaki_rs::Language::EnglishUS),
                        g2p_gb: misaki_rs::G2P::new(misaki_rs::Language::EnglishGB),
                        voices_cache: HashMap::new(),
                        last_used: Instant::now(),
                    });
                }

                let entry = guard.as_mut().expect("engine loaded");
                entry.last_used = Instant::now();

                // Load & cache requested voice style embedding from voices-v1.0.bin (.npz).
                if !entry.voices_cache.contains_key(&voice) {
                    let voices_path = model_dir.join(KOKORO_MODEL_FILES[1].filename);
                    let style_data = load_voice_embedding_from_npz(&voices_path, &voice)
                        .or_else(|_| {
                            load_voice_embedding_from_npz(&voices_path, KOKORO_DEFAULT_VOICE)
                        })?;
                    entry.voices_cache.insert(voice.clone(), style_data);
                }

                let style_table = entry
                    .voices_cache
                    .get(&voice)
                    .ok_or_else(|| format!("Voice '{}' not found", voice))?
                    .clone();

                let is_gb = voice.starts_with("bf_") || voice.starts_with("bm_");
                let g2p = if is_gb { &entry.g2p_gb } else { &entry.g2p_us };

                let chunks = split_text_for_tts(&clean, 240);
                let mut all_samples: Vec<f32> = Vec::new();

                for chunk_text in chunks {
                    let (phonemes, _) = g2p
                        .g2p(&chunk_text)
                        .map_err(|e| format!("Phonemization failed: {}", e))?;
                    let token_ids = phonemes_to_kokoro_tokens(&phonemes);
                    if token_ids.is_empty() {
                        continue;
                    }
                    let token_count = token_ids.len().min(KOKORO_MAX_PHONEME_TOKENS);
                    let mut padded: Vec<i64> = Vec::with_capacity(token_count + 2);
                    padded.push(0);
                    padded.extend_from_slice(&token_ids[..token_count]);
                    padded.push(0);

                    let num_styles = style_table.len() / KOKORO_STYLE_DIM;
                    if num_styles == 0 {
                        return Err("Loaded Kokoro voice embedding is empty".to_string());
                    }
                    let style_idx = token_count.min(num_styles - 1);
                    let style_slice = &style_table
                        [style_idx * KOKORO_STYLE_DIM..(style_idx + 1) * KOKORO_STYLE_DIM];

                    let tokens_val = ort::value::Tensor::from_array((
                        [1usize, padded.len()],
                        padded.into_boxed_slice(),
                    ))
                    .map_err(|e| format!("Failed to create tokens tensor: {}", e))?;
                    let style_val = ort::value::Tensor::from_array((
                        [1usize, KOKORO_STYLE_DIM],
                        style_slice.to_vec().into_boxed_slice(),
                    ))
                    .map_err(|e| format!("Failed to create style tensor: {}", e))?;
                    let speed_val = ort::value::Tensor::from_array((
                        [1usize],
                        vec![clamped_speed].into_boxed_slice(),
                    ))
                    .map_err(|e| format!("Failed to create speed tensor: {}", e))?;

                    let token_name = entry.token_input_name.as_str();
                    let outputs = entry
                        .session
                        .run(ort::inputs![
                            token_name => tokens_val,
                            "style" => style_val,
                            "speed" => speed_val
                        ])
                        .map_err(|e| format!("Kokoro ONNX inference failed: {}", e))?;

                    let (_shape, audio_slice) = outputs[0]
                        .try_extract_tensor::<f32>()
                        .map_err(|e| format!("Failed to extract Kokoro audio tensor: {}", e))?;
                    all_samples.extend_from_slice(audio_slice);
                }

                if all_samples.is_empty() {
                    return Err("Kokoro produced no audio samples".to_string());
                }

                // Convert f32 [-1.0, 1.0] to signed 16-bit PCM LE.
                let mut pcm = Vec::with_capacity(all_samples.len() * 2);
                for &s in &all_samples {
                    let clamped = s.clamp(-1.0, 1.0);
                    let i16_val = if clamped < 0.0 {
                        (clamped * 32768.0).round() as i16
                    } else {
                        (clamped * 32767.0).round() as i16
                    };
                    pcm.extend_from_slice(&i16_val.to_le_bytes());
                }
                Ok(pcm)
            })
            .await
            .map_err(|e| format!("Kokoro TTS task panicked: {}", e))??;

            let wav = pcm16_to_wav_bytes(&pcm_bytes, KOKORO_SAMPLE_RATE_HZ);
            let b64 = base64::engine::general_purpose::STANDARD.encode(&wav);

            Ok(KokoroSynthesizeResult {
                audio_base64: b64,
                audio_mime: "audio/wav".to_string(),
                sample_rate: KOKORO_SAMPLE_RATE_HZ,
                duration_ms: started.elapsed().as_millis() as u64,
            })
        }
    }
}

enum DownloadFailure {
    Cancelled,
    Error(String),
}

fn compute_percent(downloaded: u64, total: u64, done: bool) -> u8 {
    if done {
        return 100;
    }
    if total == 0 {
        return 0;
    }
    ((downloaded.saturating_mul(100)) / total).min(99) as u8
}

fn emit_tts_progress(sink: &Arc<dyn EventSink>, payload: KokoroDownloadProgressEvent) {
    sink.emit("voice-tts-progress", json!(payload));
}

/// Official Kokoro-82M v1.0 phoneme character to token ID mapping (from hexgrad/Kokoro-82M config.json).
pub fn kokoro_phoneme_token_id(ch: char) -> Option<i64> {
    let id = match ch {
        ';' => 1,
        ':' => 2,
        ',' => 3,
        '.' => 4,
        '!' => 5,
        '?' => 6,
        '—' => 9,
        '…' => 10,
        '"' => 11,
        '(' => 12,
        ')' => 13,
        '“' => 14,
        '”' => 15,
        ' ' => 16,
        '\u{0303}' => 17,
        'ʣ' => 18,
        'ʥ' => 19,
        'ʦ' => 20,
        'ʨ' => 21,
        'ᵝ' => 22,
        '\u{AB67}' => 23,
        'A' => 24,
        'I' => 25,
        'O' => 31,
        'Q' => 33,
        'S' => 35,
        'T' => 36,
        'W' => 39,
        'Y' => 41,
        'ᵊ' => 42,
        'a' => 43,
        'b' => 44,
        'c' => 45,
        'd' => 46,
        'e' => 47,
        'f' => 48,
        'h' => 50,
        'i' => 51,
        'j' => 52,
        'k' => 53,
        'l' => 54,
        'm' => 55,
        'n' => 56,
        'o' => 57,
        'p' => 58,
        'q' => 59,
        'r' => 60,
        's' => 61,
        't' => 62,
        'u' => 63,
        'v' => 64,
        'w' => 65,
        'x' => 66,
        'y' => 67,
        'z' => 68,
        'ɑ' => 69,
        'ɐ' => 70,
        'ɒ' => 71,
        'æ' => 72,
        'β' => 75,
        'ɔ' => 76,
        'ɕ' => 77,
        'ç' => 78,
        'ɖ' => 80,
        'ð' => 81,
        'ʤ' => 82,
        'ə' => 83,
        'ɚ' => 85,
        'ɛ' => 86,
        'ɜ' => 87,
        'ɟ' => 90,
        'ɡ' => 92,
        'ɥ' => 99,
        'ɨ' => 101,
        'ɪ' => 102,
        'ʝ' => 103,
        'ɯ' => 110,
        'ɰ' => 111,
        'ŋ' => 112,
        'ɳ' => 113,
        'ɲ' => 114,
        'ɴ' => 115,
        'ø' => 116,
        'ɸ' => 118,
        'θ' => 119,
        'œ' => 120,
        'ɹ' => 123,
        'ɾ' => 125,
        'ɻ' => 126,
        'ʁ' => 128,
        'ɽ' => 129,
        'ʂ' => 130,
        'ʃ' => 131,
        'ʈ' => 132,
        'ʧ' => 133,
        'ʊ' => 135,
        'ʋ' => 136,
        'ʌ' => 138,
        'ɣ' => 139,
        'ɤ' => 140,
        'χ' => 142,
        'ʎ' => 143,
        'ʒ' => 147,
        'ʔ' => 148,
        'ˈ' => 156,
        'ˌ' => 157,
        'ː' => 158,
        'ʰ' => 162,
        'ʲ' => 164,
        '↓' => 169,
        '→' => 171,
        '↗' => 172,
        '↘' => 173,
        'ᵻ' => 177,
        _ => return None,
    };
    Some(id)
}

pub fn phonemes_to_kokoro_tokens(phonemes: &str) -> Vec<i64> {
    phonemes
        .chars()
        .filter_map(kokoro_phoneme_token_id)
        .collect()
}

pub fn split_text_for_tts(text: &str, max_chars: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.len() <= max_chars {
        return vec![trimmed.to_string()];
    }

    let mut chunks = Vec::new();
    let mut current = String::new();
    for sentence in trimmed.split_inclusive(['.', '!', '?']) {
        let piece = sentence.trim();
        if piece.is_empty() {
            continue;
        }
        if !current.is_empty() && current.len() + 1 + piece.len() > max_chars {
            chunks.push(current.trim().to_string());
            current.clear();
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(piece);
    }
    if !current.trim().is_empty() {
        chunks.push(current.trim().to_string());
    }
    chunks
}

/// Parses a single `<voice_id>.npy` float32 array from a NumPy `.npz` (`voices-v1.0.bin`) archive.
pub fn load_voice_embedding_from_npz(npz_path: &Path, voice_id: &str) -> Result<Vec<f32>, String> {
    let file = std::fs::File::open(npz_path)
        .map_err(|e| format!("Failed to open {}: {}", npz_path.display(), e))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("Invalid voices .npz archive: {}", e))?;

    let target_name = format!("{}.npy", voice_id);
    let mut entry = archive
        .by_name(&target_name)
        .map_err(|_| format!("Voice '{}' not found in voices archive", voice_id))?;

    let mut raw = Vec::new();
    entry
        .read_to_end(&mut raw)
        .map_err(|e| format!("Failed to read voice '{}': {}", voice_id, e))?;

    parse_npy_f32(&raw)
}

/// Parses a NumPy `.npy` (v1.0 or v2.0) little-endian float32 buffer into `Vec<f32>`.
pub fn parse_npy_f32(raw: &[u8]) -> Result<Vec<f32>, String> {
    if raw.len() < 10 || &raw[0..6] != b"\x93NUMPY" {
        return Err("Invalid NPY magic header".to_string());
    }
    let major = raw[6];
    let (header_len, data_offset) = match major {
        1 => {
            let hlen = u16::from_le_bytes([raw[8], raw[9]]) as usize;
            (hlen, 10 + hlen)
        }
        2 | 3 => {
            if raw.len() < 12 {
                return Err("Truncated NPY v2 header".to_string());
            }
            let hlen = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize;
            (hlen, 12 + hlen)
        }
        _ => return Err(format!("Unsupported NPY major version {}", major)),
    };
    let _ = header_len;
    if data_offset > raw.len() {
        return Err("Truncated NPY payload".to_string());
    }
    let payload = &raw[data_offset..];
    if payload.len() % 4 != 0 {
        return Err("NPY float32 payload length is not a multiple of 4".to_string());
    }
    let mut out = Vec::with_capacity(payload.len() / 4);
    for chunk in payload.chunks_exact(4) {
        out.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(out)
}
