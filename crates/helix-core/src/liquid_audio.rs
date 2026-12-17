use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, Command};
use tokio::sync::{watch, Mutex as TokioMutex};

use crate::events::EventSink;

pub const LIQUID_AUDIO_MODEL_ID: &str = "lfm2.5-audio-1.5b-q4_0";
pub const LIQUID_AUDIO_MODEL_NAME: &str = "Liquid AI LFM2.5-Audio 1.5B (Q4_0)";
pub const LIQUID_AUDIO_DEFAULT_BASE_URL: &str =
    "https://huggingface.co/LiquidAI/LFM2.5-Audio-1.5B-GGUF/resolve/main";
pub const LLAMA_CPP_RELEASES_API_URL: &str =
    "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10";

#[derive(Debug, Clone, Copy)]
pub struct LiquidAudioFileSpec {
    pub remote_path: &'static str,
    pub local_name: &'static str,
    pub approx_bytes: u64,
}

pub const LIQUID_AUDIO_MODEL_FILES: &[LiquidAudioFileSpec] = &[
    LiquidAudioFileSpec {
        remote_path: "LFM2.5-Audio-1.5B-Q4_0.gguf",
        local_name: "LFM2.5-Audio-1.5B-Q4_0.gguf",
        approx_bytes: 695_750_880,
    },
    LiquidAudioFileSpec {
        remote_path: "mmproj-LFM2.5-Audio-1.5B-Q4_0.gguf",
        local_name: "mmproj-LFM2.5-Audio-1.5B-Q4_0.gguf",
        approx_bytes: 219_511_136,
    },
    LiquidAudioFileSpec {
        remote_path: "vocoder-LFM2.5-Audio-1.5B-Q4_0.gguf",
        local_name: "vocoder-LFM2.5-Audio-1.5B-Q4_0.gguf",
        approx_bytes: 108_986_560,
    },
    LiquidAudioFileSpec {
        remote_path: "tokenizer-LFM2.5-Audio-1.5B-Q4_0.gguf",
        local_name: "tokenizer-LFM2.5-Audio-1.5B-Q4_0.gguf",
        approx_bytes: 50_546_112,
    },
];

pub fn platform_runner_spec() -> Option<LiquidAudioFileSpec> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        return Some(LiquidAudioFileSpec {
            remote_path: "runners/llama-liquid-audio-macos-arm64.zip",
            local_name: "llama-liquid-audio-macos-arm64.zip",
            approx_bytes: 7_026_180,
        });
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        return Some(LiquidAudioFileSpec {
            remote_path: "runners/llama-liquid-audio-ubuntu-x64.zip",
            local_name: "llama-liquid-audio-ubuntu-x64.zip",
            approx_bytes: 13_241_089,
        });
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        return Some(LiquidAudioFileSpec {
            remote_path: "runners/llama-liquid-audio-ubuntu-arm64.zip",
            local_name: "llama-liquid-audio-ubuntu-arm64.zip",
            approx_bytes: 8_931_308,
        });
    }
    #[allow(unreachable_code)]
    None
}

pub fn runner_auto_download_supported() -> bool {
    platform_runner_spec().is_some() || cfg!(all(target_os = "windows", target_arch = "x86_64"))
}

pub fn approx_total_liquid_bytes() -> u64 {
    let models: u64 = LIQUID_AUDIO_MODEL_FILES.iter().map(|f| f.approx_bytes).sum();
    let runner = platform_runner_spec()
        .map(|r| r.approx_bytes)
        .unwrap_or_else(|| {
            if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
                35_000_000
            } else {
                0
            }
        });
    models + runner
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LiquidAudioStatus {
    pub model_id: String,
    pub model_name: String,
    pub model_installed: bool,
    pub runner_installed: bool,
    pub runner_auto_download_supported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner_path: Option<String>,
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
    pub downloading: bool,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub size_on_disk_bytes: u64,
    pub model_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiquidAudioProgressEvent {
    pub status: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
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

struct RunningServer {
    child: Child,
    endpoint_url: String,
}

pub struct LiquidAudioManager {
    root_dir: PathBuf,
    base_url: String,
    download_state: Arc<TokioMutex<DownloadState>>,
    download_lock: Arc<TokioMutex<()>>,
    server: Arc<TokioMutex<Option<RunningServer>>>,
    start_lock: Arc<TokioMutex<()>>,
}

impl Default for LiquidAudioManager {
    fn default() -> Self {
        Self::new(std::env::temp_dir().join("helix-acp"))
    }
}

impl LiquidAudioManager {
    pub fn new(data_dir: PathBuf) -> Self {
        Self::with_base_url(data_dir, LIQUID_AUDIO_DEFAULT_BASE_URL.to_string())
    }

    pub fn with_base_url(data_dir: PathBuf, base_url: String) -> Self {
        Self {
            root_dir: data_dir.join("voice").join("liquid-audio"),
            base_url: base_url.trim_end_matches('/').to_string(),
            download_state: Arc::new(TokioMutex::new(DownloadState::default())),
            download_lock: Arc::new(TokioMutex::new(())),
            server: Arc::new(TokioMutex::new(None)),
            start_lock: Arc::new(TokioMutex::new(())),
        }
    }

    pub fn model_dir(&self) -> PathBuf {
        self.root_dir.join(LIQUID_AUDIO_MODEL_ID)
    }

    pub fn runner_dir(&self) -> PathBuf {
        self.root_dir.join("runner")
    }

    fn inspect_models(&self) -> (bool, u64) {
        let dir = self.model_dir();
        let mut all_present = true;
        let mut total_size = 0u64;
        for spec in LIQUID_AUDIO_MODEL_FILES {
            let path = dir.join(spec.local_name);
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

    /// Resolves the server binary in priority order:
    /// 1. Explicit `custom_binary_path` from user settings
    /// 2. Managed runner inside `data_dir/voice/liquid-audio/runner`
    /// 3. `llama-liquid-audio-server` (or `.exe`) on `PATH`
    pub fn resolve_runner_binary(&self, custom_binary_path: Option<&str>) -> Option<PathBuf> {
        if let Some(custom) = custom_binary_path {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                if p.is_file() {
                    return Some(p);
                }
            }
        }

        let runner_dir = self.runner_dir();
        if let Some(found) = find_server_binary_in_dir(&runner_dir) {
            return Some(found);
        }

        find_binary_on_path(&[
            "llama-liquid-audio-server.exe",
            "llama-liquid-audio-server",
            "llama-server.exe",
            "llama-server",
        ])
    }

    pub async fn get_status(&self, custom_binary_path: Option<&str>) -> LiquidAudioStatus {
        let (model_installed, size_on_disk_bytes) = self.inspect_models();
        let runner = self.resolve_runner_binary(custom_binary_path);

        // Clean up exited child process if it stopped unexpectedly.
        let (running, endpoint_url) = {
            let mut srv_guard = self.server.lock().await;
            if let Some(srv) = srv_guard.as_mut() {
                match srv.child.try_wait() {
                    Ok(Some(_)) => {
                        *srv_guard = None;
                        (false, None)
                    }
                    Ok(None) => (true, Some(srv.endpoint_url.clone())),
                    Err(_) => (false, None),
                }
            } else {
                (false, None)
            }
        };

        let dl = self.download_state.lock().await;
        let total_bytes = if dl.total_bytes > 0 {
            dl.total_bytes
        } else if model_installed {
            size_on_disk_bytes
        } else {
            approx_total_liquid_bytes()
        };
        let downloaded_bytes = if dl.downloading {
            dl.downloaded_bytes
        } else if model_installed {
            size_on_disk_bytes
        } else {
            0
        };

        LiquidAudioStatus {
            model_id: LIQUID_AUDIO_MODEL_ID.to_string(),
            model_name: LIQUID_AUDIO_MODEL_NAME.to_string(),
            model_installed,
            runner_installed: runner.is_some(),
            runner_auto_download_supported: runner_auto_download_supported(),
            runner_path: runner.map(|p| p.to_string_lossy().to_string()),
            running,
            endpoint_url,
            downloading: dl.downloading,
            downloaded_bytes,
            total_bytes,
            size_on_disk_bytes,
            model_dir: self.model_dir().to_string_lossy().to_string(),
            current_file: dl.current_file.clone(),
            error: dl.error.clone(),
        }
    }

    pub async fn cancel_download(&self, custom_binary_path: Option<&str>) -> LiquidAudioStatus {
        {
            let dl = self.download_state.lock().await;
            if let Some(tx) = &dl.cancel_tx {
                let _ = tx.send(true);
            }
        }
        self.get_status(custom_binary_path).await
    }

    pub async fn stop_server(&self, custom_binary_path: Option<&str>) -> LiquidAudioStatus {
        let mut srv_guard = self.server.lock().await;
        if let Some(mut srv) = srv_guard.take() {
            let _ = srv.child.kill().await;
            let _ = srv.child.wait().await;
        }
        drop(srv_guard);
        self.get_status(custom_binary_path).await
    }

    pub async fn delete_files(
        &self,
        custom_binary_path: Option<&str>,
    ) -> Result<LiquidAudioStatus, String> {
        let _ = self.cancel_download(custom_binary_path).await;
        let _dl_guard = self.download_lock.lock().await;
        let _ = self.stop_server(custom_binary_path).await;

        if self.root_dir.exists() {
            tokio::fs::remove_dir_all(&self.root_dir)
                .await
                .map_err(|e| format!("Failed to delete Liquid Audio directory: {}", e))?;
        }
        {
            let mut dl = self.download_state.lock().await;
            dl.downloading = false;
            dl.downloaded_bytes = 0;
            dl.total_bytes = approx_total_liquid_bytes();
            dl.current_file = None;
            dl.error = None;
            dl.cancel_tx = None;
        }
        Ok(self.get_status(custom_binary_path).await)
    }

    pub async fn download_all(
        &self,
        sink: Arc<dyn EventSink>,
        custom_binary_path: Option<&str>,
    ) -> Result<LiquidAudioStatus, String> {
        let _dl_guard = self.download_lock.lock().await;

        let (models_ok, _) = self.inspect_models();
        let runner_needed = runner_auto_download_supported()
            && self.resolve_runner_binary(custom_binary_path).is_none();
        if models_ok && !runner_needed {
            return Ok(self.get_status(custom_binary_path).await);
        }

        let model_dir = self.model_dir();
        let runner_dir = self.runner_dir();
        tokio::fs::create_dir_all(&model_dir)
            .await
            .map_err(|e| format!("Failed to create Liquid Audio model dir: {}", e))?;
        tokio::fs::create_dir_all(&runner_dir)
            .await
            .map_err(|e| format!("Failed to create Liquid Audio runner dir: {}", e))?;

        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let approx_total = approx_total_liquid_bytes();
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
        let mut items: Vec<(String, String, PathBuf, bool)> = LIQUID_AUDIO_MODEL_FILES
            .iter()
            .map(|spec| {
                (
                    format!("{}/{}", self.base_url, spec.remote_path),
                    spec.local_name.to_string(),
                    model_dir.join(spec.local_name),
                    false,
                )
            })
            .collect();

        if runner_needed {
            if let Some(runner_spec) = platform_runner_spec() {
                items.push((
                    format!("{}/{}", self.base_url, runner_spec.remote_path),
                    runner_spec.local_name.to_string(),
                    runner_dir.join(runner_spec.local_name),
                    true,
                ));
            } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
                if let Some((win_url, win_name)) =
                    resolve_windows_llama_server_zip(&client, &self.base_url).await
                {
                    items.push((win_url, win_name.clone(), runner_dir.join(&win_name), true));
                }
            }
        }

        let result: Result<(), DownloadFailure> = async {
            for (url, local_name, dest_path, is_runner_zip) in items {
                if *cancel_rx.borrow() {
                    return Err(DownloadFailure::Cancelled);
                }

                if !is_runner_zip {
                    if let Ok(meta) = tokio::fs::metadata(&dest_path).await {
                        if meta.is_file() && meta.len() > 0 {
                            downloaded_total = downloaded_total.saturating_add(meta.len());
                            continue;
                        }
                    }
                }

                {
                    let mut dl = self.download_state.lock().await;
                    dl.current_file = Some(local_name.clone());
                }
                emit_liquid_progress(
                    &sink,
                    LiquidAudioProgressEvent {
                        status: "downloading".to_string(),
                        downloaded_bytes: downloaded_total,
                        total_bytes: approx_total,
                        percent: compute_percent(downloaded_total, approx_total, false),
                        current_file: Some(local_name.clone()),
                        error: None,
                    },
                );

                let resp = client
                    .get(&url)
                    .send()
                    .await
                    .map_err(|e| DownloadFailure::Error(format!("Failed to download {}: {}", local_name, e)))?;

                if !resp.status().is_success() {
                    return Err(DownloadFailure::Error(format!(
                        "Failed to download {}: HTTP {}",
                        local_name,
                        resp.status()
                    )));
                }

                let part_path = dest_path.with_extension("part");
                let mut file = tokio::fs::File::create(&part_path)
                    .await
                    .map_err(|e| DownloadFailure::Error(format!("Failed to create {}: {}", part_path.display(), e)))?;

                let mut stream = resp.bytes_stream();
                let mut last_emit = std::time::Instant::now();

                loop {
                    tokio::select! {
                        changed = cancel_rx.changed() => {
                            if changed.is_ok() && *cancel_rx.borrow() {
                                drop(file);
                                let _ = tokio::fs::remove_file(&part_path).await;
                                return Err(DownloadFailure::Cancelled);
                            }
                        }
                        chunk = stream.next() => {
                            match chunk {
                                Some(Ok(bytes)) => {
                                    file.write_all(&bytes)
                                        .await
                                        .map_err(|e| DownloadFailure::Error(format!("Write error for {}: {}", local_name, e)))?;
                                    downloaded_total = downloaded_total.saturating_add(bytes.len() as u64);
                                    if last_emit.elapsed() >= Duration::from_millis(120) {
                                        last_emit = std::time::Instant::now();
                                        {
                                            let mut dl = self.download_state.lock().await;
                                            dl.downloaded_bytes = downloaded_total;
                                        }
                                        emit_liquid_progress(
                                            &sink,
                                            LiquidAudioProgressEvent {
                                                status: "downloading".to_string(),
                                                downloaded_bytes: downloaded_total,
                                                total_bytes: approx_total.max(downloaded_total),
                                                percent: compute_percent(downloaded_total, approx_total.max(downloaded_total), false),
                                                current_file: Some(local_name.clone()),
                                                error: None,
                                            },
                                        );
                                    }
                                }
                                Some(Err(e)) => {
                                    drop(file);
                                    let _ = tokio::fs::remove_file(&part_path).await;
                                    return Err(DownloadFailure::Error(format!("Stream error for {}: {}", local_name, e)));
                                }
                                None => break,
                            }
                        }
                    }
                }

                file.flush()
                    .await
                    .map_err(|e| DownloadFailure::Error(format!("Flush error for {}: {}", local_name, e)))?;
                drop(file);

                tokio::fs::rename(&part_path, &dest_path)
                    .await
                    .map_err(|e| DownloadFailure::Error(format!("Rename error for {}: {}", local_name, e)))?;

                if is_runner_zip {
                    let zip_path = dest_path.clone();
                    let extract_dir = runner_dir.clone();
                    tokio::task::spawn_blocking(move || extract_runner_zip(&zip_path, &extract_dir))
                        .await
                        .map_err(|e| DownloadFailure::Error(format!("Runner extraction panicked: {}", e)))?
                        .map_err(DownloadFailure::Error)?;
                    let _ = tokio::fs::remove_file(&dest_path).await;
                }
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
                emit_liquid_progress(
                    &sink,
                    LiquidAudioProgressEvent {
                        status: "ready".to_string(),
                        downloaded_bytes: downloaded_total,
                        total_bytes: downloaded_total,
                        percent: 100,
                        current_file: None,
                        error: None,
                    },
                );
                Ok(self.get_status(custom_binary_path).await)
            }
            Err(DownloadFailure::Cancelled) => {
                {
                    let mut dl = self.download_state.lock().await;
                    dl.downloading = false;
                    dl.current_file = None;
                    dl.error = None;
                    dl.cancel_tx = None;
                }
                emit_liquid_progress(
                    &sink,
                    LiquidAudioProgressEvent {
                        status: "cancelled".to_string(),
                        downloaded_bytes: downloaded_total,
                        total_bytes: approx_total,
                        percent: 0,
                        current_file: None,
                        error: None,
                    },
                );
                Err("Liquid Audio download cancelled".to_string())
            }
            Err(DownloadFailure::Error(msg)) => {
                {
                    let mut dl = self.download_state.lock().await;
                    dl.downloading = false;
                    dl.current_file = None;
                    dl.error = Some(msg.clone());
                    dl.cancel_tx = None;
                }
                emit_liquid_progress(
                    &sink,
                    LiquidAudioProgressEvent {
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

    /// Starts the managed Liquid Audio server if not already running, returning its base URL.
    pub async fn ensure_started(&self, custom_binary_path: Option<&str>) -> Result<String, String> {
        let _start_guard = self.start_lock.lock().await;

        // Check if already running and healthy.
        {
            let mut srv_guard = self.server.lock().await;
            if let Some(srv) = srv_guard.as_mut() {
                if let Ok(None) = srv.child.try_wait() {
                    return Ok(srv.endpoint_url.clone());
                }
                *srv_guard = None;
            }
        }

        let (models_ok, _) = self.inspect_models();
        if !models_ok {
            return Err(
                "Liquid Audio model files are not downloaded yet. Click Download in Settings → Voice."
                    .to_string(),
            );
        }

        let runner = self.resolve_runner_binary(custom_binary_path).ok_or_else(|| {
            if cfg!(target_os = "windows") {
                "No llama-liquid-audio-server.exe found. Liquid AI does not publish a prebuilt Windows runner yet—install llama.cpp (winget install llama.cpp) or set a custom Server Binary Path in Settings → Voice, or switch to Custom Server URL.".to_string()
            } else {
                "Liquid Audio runner binary is not installed yet. Click Download in Settings → Voice.".to_string()
            }
        })?;

        let port = pick_free_local_port()?;
        let endpoint_url = format!("http://127.0.0.1:{}", port);

        let dir = self.model_dir();
        let model_path = dir.join(LIQUID_AUDIO_MODEL_FILES[0].local_name);
        let mmproj_path = dir.join(LIQUID_AUDIO_MODEL_FILES[1].local_name);
        let vocoder_path = dir.join(LIQUID_AUDIO_MODEL_FILES[2].local_name);
        let tokenizer_path = dir.join(LIQUID_AUDIO_MODEL_FILES[3].local_name);

        let is_liquid_audio_binary = runner
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.to_ascii_lowercase().contains("liquid-audio"))
            .unwrap_or(false);

        let mut cmd = Command::new(&runner);
        cmd.arg("-m").arg(&model_path);
        if is_liquid_audio_binary {
            cmd.arg("-mm")
                .arg(&mmproj_path)
                .arg("-mv")
                .arg(&vocoder_path)
                .arg("--tts-speaker-file")
                .arg(&tokenizer_path);
        }
        cmd.arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .kill_on_drop(true)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());

        if let Some(parent) = runner.parent() {
            cmd.current_dir(parent);
        }

        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start {}: {}", runner.display(), e))?;

        // Wait up to 30 seconds for /health to become ready.
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap_or_default();
        let health_url = format!("{}/health", endpoint_url);
        let deadline = std::time::Instant::now() + Duration::from_secs(30);

        loop {
            if let Ok(Some(exit)) = child.try_wait() {
                return Err(format!(
                    "Managed Liquid Audio server ({}) exited immediately with status {}",
                    runner.display(),
                    exit
                ));
            }
            if let Ok(resp) = client.get(&health_url).send().await {
                if resp.status().is_success() {
                    break;
                }
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill().await;
                return Err(format!(
                    "Timed out waiting for managed Liquid Audio server at {} to become ready.",
                    endpoint_url
                ));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }

        let mut srv_guard = self.server.lock().await;
        *srv_guard = Some(RunningServer {
            child,
            endpoint_url: endpoint_url.clone(),
        });
        Ok(endpoint_url)
    }

    pub async fn active_endpoint_url(&self) -> Option<String> {
        let mut srv_guard = self.server.lock().await;
        if let Some(srv) = srv_guard.as_mut() {
            if let Ok(None) = srv.child.try_wait() {
                return Some(srv.endpoint_url.clone());
            }
            *srv_guard = None;
        }
        None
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

fn emit_liquid_progress(sink: &Arc<dyn EventSink>, payload: LiquidAudioProgressEvent) {
    sink.emit("liquid-audio-progress", json!(payload));
}

fn pick_free_local_port() -> Result<u16, String> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Failed to allocate local port: {}", e))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed to read local port: {}", e))?
        .port();
    drop(listener);
    Ok(port)
}

pub fn extract_runner_zip(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path)
        .map_err(|e| format!("Failed to open runner archive: {}", e))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("Invalid runner zip archive: {}", e))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Failed to read zip entry: {}", e))?;
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = dest_dir.join(rel_path);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)
                .map_err(|e| format!("Failed to create dir {}: {}", out_path.display(), e))?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create parent dir: {}", e))?;
            }
            let mut buf = Vec::new();
            entry
                .read_to_end(&mut buf)
                .map_err(|e| format!("Failed to read zip file bytes: {}", e))?;
            std::fs::write(&out_path, &buf)
                .map_err(|e| format!("Failed to write {}: {}", out_path.display(), e))?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(name) = out_path.file_name().and_then(|n| n.to_str()) {
                    if name.starts_with("llama-") || name.ends_with(".dylib") || name.ends_with(".so")
                    {
                        let _ = std::fs::set_permissions(
                            &out_path,
                            std::fs::Permissions::from_mode(0o755),
                        );
                    }
                }
            }
        }
    }

    // On macOS, clear quarantine attribute if present so Gatekeeper doesn't block the runner.
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(dest_dir)
            .status();
    }

    Ok(())
}

fn find_server_binary_in_dir(dir: &Path) -> Option<PathBuf> {
    if !dir.exists() {
        return None;
    }
    let targets = [
        "llama-liquid-audio-server.exe",
        "llama-liquid-audio-server",
        "llama-server.exe",
        "llama-server",
    ];
    let mut best_match: Option<(usize, PathBuf)> = None;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if let Some(prio) = targets.iter().position(|t| t.eq_ignore_ascii_case(name)) {
                        let replace = best_match
                            .as_ref()
                            .map(|(cur, _)| prio < *cur)
                            .unwrap_or(true);
                        if replace {
                            best_match = Some((prio, path));
                        }
                    }
                }
            }
        }
    }
    best_match.map(|(_, p)| p)
}

async fn resolve_windows_llama_server_zip(
    client: &reqwest::Client,
    base_url: &str,
) -> Option<(String, String)> {
    // Allow mock/test base URLs to serve a local runner zip directly without hitting GitHub.
    if base_url.starts_with("http://127.0.0.1") || base_url.starts_with("http://localhost") {
        return Some((
            format!("{}/runners/llama-liquid-audio-win-x64.zip", base_url),
            "llama-liquid-audio-win-x64.zip".to_string(),
        ));
    }
    let resp = client.get(LLAMA_CPP_RELEASES_API_URL).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let releases: Vec<serde_json::Value> = resp.json().await.ok()?;
    for rel in releases {
        let Some(assets) = rel.get("assets").and_then(|v| v.as_array()) else {
            continue;
        };
        // Prefer CPU x64 build for universal Windows compatibility without requiring GPU drivers.
        for pattern in ["bin-win-cpu-x64.zip", "bin-win-vulkan-x64.zip"] {
            if let Some(asset) = assets.iter().find(|a| {
                a.get("name")
                    .and_then(|n| n.as_str())
                    .map(|n| n.contains(pattern))
                    .unwrap_or(false)
            }) {
                let url = asset.get("browser_download_url")?.as_str()?.to_string();
                let name = asset.get("name")?.as_str()?.to_string();
                return Some((url, name));
            }
        }
    }
    None
}

fn find_binary_on_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
