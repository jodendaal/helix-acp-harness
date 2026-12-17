use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Mutex as TokioMutex;

use crate::liquid_audio::LiquidAudioManager;
use crate::tts::{KokoroTtsManager, KOKORO_DEFAULT_VOICE};
use crate::voice::{VoiceManager, VOICE_SAMPLE_RATE_HZ};

pub const BACKEND_ID_LOCAL_BUILTIN: &str = "local-builtin";
pub const BACKEND_ID_LIQUID_AUDIO: &str = "liquid-audio";
pub const BACKEND_ID_OPENAI_COMPATIBLE: &str = "openai-compatible";

const MAX_VOICE_HISTORY_TURNS: usize = 12;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LiquidAudioConfig {
    #[serde(default = "default_true")]
    pub managed: bool,
    pub endpoint_url: String,
    pub model: String,
    pub voice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_binary_path: Option<String>,
}

impl Default for LiquidAudioConfig {
    fn default() -> Self {
        Self {
            managed: true,
            endpoint_url: "http://127.0.0.1:8080".to_string(),
            model: "LFM2.5-Audio-1.5B".to_string(),
            voice: "default".to_string(),
            api_key: None,
            custom_binary_path: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenAiCompatibleVoiceConfig {
    pub endpoint_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_endpoint_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_voice: Option<String>,
}

impl Default for OpenAiCompatibleVoiceConfig {
    fn default() -> Self {
        Self {
            endpoint_url: "http://127.0.0.1:11434/v1".to_string(),
            model: "llama3.2".to_string(),
            api_key: None,
            tts_endpoint_url: None,
            tts_model: None,
            tts_voice: None,
        }
    }
}

fn default_tts_voice() -> String {
    KOKORO_DEFAULT_VOICE.to_string()
}

fn default_tts_speed() -> f32 {
    1.05
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceModeConfig {
    pub backend_id: String,
    pub auto_listen: bool,
    pub silence_timeout_ms: u32,
    pub announce_permissions: bool,
    pub announce_questions: bool,
    pub announce_completion: bool,
    #[serde(default = "default_true")]
    pub use_kokoro_tts: bool,
    #[serde(default = "default_tts_voice")]
    pub kokoro_voice: String,
    #[serde(default = "default_tts_speed")]
    pub kokoro_speed: f32,
    #[serde(default)]
    pub liquid_audio: LiquidAudioConfig,
    #[serde(default)]
    pub openai_compatible: OpenAiCompatibleVoiceConfig,
}

impl Default for VoiceModeConfig {
    fn default() -> Self {
        Self {
            backend_id: BACKEND_ID_LOCAL_BUILTIN.to_string(),
            auto_listen: true,
            silence_timeout_ms: 1200,
            announce_permissions: true,
            announce_questions: true,
            announce_completion: true,
            use_kokoro_tts: true,
            kokoro_voice: KOKORO_DEFAULT_VOICE.to_string(),
            kokoro_speed: 1.05,
            liquid_audio: LiquidAudioConfig::default(),
            openai_compatible: OpenAiCompatibleVoiceConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceBackendInfo {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub supports_native_audio_in: bool,
    pub supports_native_audio_out: bool,
    pub requires_endpoint: bool,
    pub requires_local_stt: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceBackendCheckResult {
    pub backend_id: String,
    pub ready: bool,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoicePendingQuestion {
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceToolSummary {
    pub title: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoicePermissionOption {
    pub option_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoicePermissionSummary {
    pub request_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub options: Vec<VoicePermissionOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceRecentMessage {
    pub role: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceConversationTurn {
    pub role: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSessionContext {
    pub session_id: String,
    pub is_running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(default)]
    pub streaming_excerpt: String,
    #[serde(default)]
    pub tool_calls: Vec<VoiceToolSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_summary: Option<String>,
    #[serde(default)]
    pub pending_permissions: Vec<VoicePermissionSummary>,
    #[serde(default)]
    pub pending_questions: Vec<VoicePendingQuestion>,
    #[serde(default)]
    pub recent_messages: Vec<VoiceRecentMessage>,
    #[serde(default)]
    pub voice_history: Vec<VoiceConversationTurn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceTurnInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_base64: Option<String>,
    #[serde(default = "default_sample_rate")]
    pub sample_rate: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

fn default_sample_rate() -> u32 {
    VOICE_SAMPLE_RATE_HZ
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum VoiceAction {
    None,
    SendPrompt {
        prompt: String,
    },
    StatusSummary,
    ResolvePermission {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "optionId")]
        option_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<String>,
    },
    AnswerQuestion {
        answer: String,
    },
    CancelTurn,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceTurnOutput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_transcript: Option<String>,
    pub assistant_speech_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_audio_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant_audio_mime: Option<String>,
    pub action: VoiceAction,
    pub backend_id: String,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VoiceProactiveEvent {
    PermissionRequested {
        permission: VoicePermissionSummary,
    },
    QuestionAsked {
        questions: Vec<VoicePendingQuestion>,
    },
    TurnCompleted {
        #[serde(rename = "summarySource")]
        summary_source: String,
        #[serde(default)]
        failed: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceAnnouncementOutput {
    pub speech_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_mime: Option<String>,
    pub backend_id: String,
    pub latency_ms: u64,
}

#[async_trait]
pub trait VoiceModeBackend: Send + Sync {
    fn info(&self) -> VoiceBackendInfo;

    async fn check_health(
        &self,
        config: &VoiceModeConfig,
        voice_manager: &VoiceManager,
    ) -> Result<VoiceBackendCheckResult, String>;

    async fn process_turn(
        &self,
        input: &VoiceTurnInput,
        ctx: &VoiceSessionContext,
        config: &VoiceModeConfig,
        voice_manager: &VoiceManager,
    ) -> Result<VoiceTurnOutput, String>;

    async fn announce_event(
        &self,
        event: &VoiceProactiveEvent,
        ctx: &VoiceSessionContext,
        config: &VoiceModeConfig,
    ) -> Result<VoiceAnnouncementOutput, String>;
}

pub struct VoiceModeManager {
    config_path: PathBuf,
    config: TokioMutex<VoiceModeConfig>,
    backends: RwLock<HashMap<String, Arc<dyn VoiceModeBackend>>>,
    histories: TokioMutex<HashMap<String, Vec<VoiceConversationTurn>>>,
    pub liquid_audio_manager: Arc<LiquidAudioManager>,
    pub kokoro_tts: Arc<KokoroTtsManager>,
}

impl Default for VoiceModeManager {
    fn default() -> Self {
        let base = std::env::temp_dir().join("helix-acp");
        Self::new(base)
    }
}

impl VoiceModeManager {
    pub fn new(data_dir: PathBuf) -> Self {
        let config_path = data_dir.join("voice").join("voice_mode_config.json");
        let loaded = std::fs::read_to_string(&config_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<VoiceModeConfig>(&raw).ok())
            .unwrap_or_default();

        let liquid_audio_manager = Arc::new(LiquidAudioManager::new(data_dir.clone()));
        let kokoro_tts = Arc::new(KokoroTtsManager::new(data_dir));

        let mut backends: HashMap<String, Arc<dyn VoiceModeBackend>> = HashMap::new();
        let builtin: Arc<dyn VoiceModeBackend> = Arc::new(LocalBuiltInVoiceBackend);
        let liquid: Arc<dyn VoiceModeBackend> =
            Arc::new(LiquidAudioVoiceBackend::new(liquid_audio_manager.clone()));
        let openai: Arc<dyn VoiceModeBackend> = Arc::new(OpenAiCompatibleVoiceBackend::new());
        backends.insert(builtin.info().id, builtin);
        backends.insert(liquid.info().id, liquid);
        backends.insert(openai.info().id, openai);

        Self {
            config_path,
            config: TokioMutex::new(loaded),
            backends: RwLock::new(backends),
            histories: TokioMutex::new(HashMap::new()),
            liquid_audio_manager,
            kokoro_tts,
        }
    }

    pub fn register_backend(&self, backend: Arc<dyn VoiceModeBackend>) {
        let id = backend.info().id;
        if let Ok(mut map) = self.backends.write() {
            map.insert(id, backend);
        }
    }

    pub fn list_backends(&self) -> Vec<VoiceBackendInfo> {
        let mut list: Vec<VoiceBackendInfo> = self
            .backends
            .read()
            .map(|map| map.values().map(|b| b.info()).collect())
            .unwrap_or_default();
        // Keep deterministic ordering: local-builtin, liquid-audio, openai-compatible, then any custom ones.
        list.sort_by_key(|info| match info.id.as_str() {
            BACKEND_ID_LOCAL_BUILTIN => (0, info.id.clone()),
            BACKEND_ID_LIQUID_AUDIO => (1, info.id.clone()),
            BACKEND_ID_OPENAI_COMPATIBLE => (2, info.id.clone()),
            _ => (3, info.id.clone()),
        });
        list
    }

    pub fn get_backend(&self, id: &str) -> Option<Arc<dyn VoiceModeBackend>> {
        self.backends
            .read()
            .ok()
            .and_then(|map| map.get(id).cloned())
    }

    pub async fn get_config(&self) -> VoiceModeConfig {
        self.config.lock().await.clone()
    }

    pub async fn update_config(&self, next: VoiceModeConfig) -> Result<VoiceModeConfig, String> {
        if self.get_backend(&next.backend_id).is_none() {
            return Err(format!("Unknown voice mode backend: {}", next.backend_id));
        }
        if let Some(parent) = self.config_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| format!("Failed to create voice config directory: {}", e))?;
        }
        let serialized = serde_json::to_string_pretty(&next)
            .map_err(|e| format!("Failed to serialize voice mode config: {}", e))?;
        tokio::fs::write(&self.config_path, serialized)
            .await
            .map_err(|e| format!("Failed to save voice mode config: {}", e))?;
        let mut guard = self.config.lock().await;
        *guard = next.clone();
        Ok(next)
    }

    pub async fn check_active_backend(
        &self,
        voice_manager: &VoiceManager,
    ) -> Result<VoiceBackendCheckResult, String> {
        let config = self.get_config().await;
        let backend = self
            .get_backend(&config.backend_id)
            .ok_or_else(|| format!("Unknown voice mode backend: {}", config.backend_id))?;
        backend.check_health(&config, voice_manager).await
    }

    pub async fn get_history(&self, session_id: &str) -> Vec<VoiceConversationTurn> {
        self.histories
            .lock()
            .await
            .get(session_id)
            .cloned()
            .unwrap_or_default()
    }

    pub async fn reset_history(&self, session_id: &str) {
        self.histories.lock().await.remove(session_id);
    }

    async fn append_history(&self, session_id: &str, role: &str, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut guard = self.histories.lock().await;
        let entry = guard.entry(session_id.to_string()).or_default();
        entry.push(VoiceConversationTurn {
            role: role.to_string(),
            text: trimmed.to_string(),
        });
        if entry.len() > MAX_VOICE_HISTORY_TURNS {
            let overflow = entry.len() - MAX_VOICE_HISTORY_TURNS;
            entry.drain(0..overflow);
        }
    }

    pub async fn process_turn(
        &self,
        input: VoiceTurnInput,
        mut ctx: VoiceSessionContext,
        voice_manager: &VoiceManager,
    ) -> Result<VoiceTurnOutput, String> {
        let config = self.get_config().await;
        let backend = self
            .get_backend(&config.backend_id)
            .ok_or_else(|| format!("Unknown voice mode backend: {}", config.backend_id))?;

        ctx.voice_history = self.get_history(&ctx.session_id).await;
        let mut output = backend
            .process_turn(&input, &ctx, &config, voice_manager)
            .await?;

        if output.assistant_audio_base64.is_none()
            && config.use_kokoro_tts
            && self.kokoro_tts.is_installed()
            && !output.assistant_speech_text.trim().is_empty()
        {
            if let Ok(synth) = self
                .kokoro_tts
                .synthesize_wav_base64(
                    &output.assistant_speech_text,
                    &config.kokoro_voice,
                    config.kokoro_speed,
                )
                .await
            {
                output.assistant_audio_base64 = Some(synth.audio_base64);
                output.assistant_audio_mime = Some(synth.audio_mime);
            }
        }

        if let Some(ref transcript) = output.user_transcript {
            self.append_history(&ctx.session_id, "user", transcript)
                .await;
        }
        self.append_history(&ctx.session_id, "assistant", &output.assistant_speech_text)
            .await;

        Ok(output)
    }

    pub async fn announce_event(
        &self,
        event: VoiceProactiveEvent,
        mut ctx: VoiceSessionContext,
    ) -> Result<VoiceAnnouncementOutput, String> {
        let config = self.get_config().await;
        let backend = self
            .get_backend(&config.backend_id)
            .ok_or_else(|| format!("Unknown voice mode backend: {}", config.backend_id))?;

        ctx.voice_history = self.get_history(&ctx.session_id).await;
        let mut output = backend.announce_event(&event, &ctx, &config).await?;

        if output.audio_base64.is_none()
            && config.use_kokoro_tts
            && self.kokoro_tts.is_installed()
            && !output.speech_text.trim().is_empty()
        {
            if let Ok(synth) = self
                .kokoro_tts
                .synthesize_wav_base64(
                    &output.speech_text,
                    &config.kokoro_voice,
                    config.kokoro_speed,
                )
                .await
            {
                output.audio_base64 = Some(synth.audio_base64);
                output.audio_mime = Some(synth.audio_mime);
            }
        }

        self.append_history(&ctx.session_id, "assistant", &output.speech_text)
            .await;
        Ok(output)
    }
}

// ---------------------------------------------------------------------------
// Shared audio, text, and routing helpers
// ---------------------------------------------------------------------------

/// Wraps raw 16-bit little-endian mono PCM bytes in a standard RIFF/WAV header.
pub fn pcm16_to_wav_bytes(pcm16_bytes: &[u8], sample_rate: u32) -> Vec<u8> {
    let channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let byte_rate: u32 = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
    let block_align: u16 = channels * (bits_per_sample / 8);
    let data_len = pcm16_bytes.len() as u32;
    let riff_len = 36u32.saturating_add(data_len);

    let mut wav = Vec::with_capacity(44 + pcm16_bytes.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_len.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&bits_per_sample.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(pcm16_bytes);
    wav
}

/// Strips fenced code blocks, markdown links/images, bare URLs, and markdown
/// punctuation so spoken summaries sound completely natural.
pub fn sanitize_for_speech(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut in_code_block = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_code_block = !in_code_block;
            continue;
        }
        if in_code_block {
            continue;
        }
        // Skip markdown table divider lines like |---|---|
        if !trimmed.is_empty()
            && trimmed
                .chars()
                .all(|c| c == '|' || c == '-' || c == ':' || c.is_whitespace())
        {
            continue;
        }
        let without_links = strip_markdown_links_and_urls(trimmed);
        let cleaned = without_links
            .trim_start_matches('#')
            .trim_start_matches(['-', '*', '>', '•'])
            .trim()
            .replace('`', "")
            .replace("**", "")
            .replace("__", "")
            .replace("~~", "")
            .replace('*', "")
            .replace('|', " ");
        let collapsed: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        let collapsed = collapsed
            .replace(" ()", "")
            .replace("()", "")
            .replace(" ,", ",")
            .replace(" .", ".")
            .trim()
            .to_string();
        if collapsed.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&collapsed);
        if out.len() >= max_chars {
            break;
        }
    }

    if out.len() > max_chars {
        let mut cut = max_chars;
        while cut > 0 && !out.is_char_boundary(cut) {
            cut -= 1;
        }
        let slice = &out[..cut];
        if let Some(pos) = slice.rfind(['.', '!', '?']) {
            if pos > max_chars / 3 {
                return slice[..=pos].trim().to_string();
            }
        }
        // Avoid cutting mid-word
        if let Some(ws) = slice.rfind(' ') {
            if ws > max_chars / 2 {
                return format!("{}…", slice[..ws].trim_end());
            }
        }
        format!("{}…", slice.trim_end())
    } else {
        out
    }
}

fn strip_markdown_links_and_urls(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < len {
        // Markdown image: ![alt](url) -> omit completely
        if chars[i] == '!' && i + 1 < len && chars[i + 1] == '[' {
            if let Some(close_bracket) = find_char(&chars, i + 2, ']') {
                if close_bracket + 1 < len && chars[close_bracket + 1] == '(' {
                    if let Some(close_paren) = find_char(&chars, close_bracket + 2, ')') {
                        i = close_paren + 1;
                        continue;
                    }
                }
            }
        }

        // Markdown link: [label](url) -> keep only label
        if chars[i] == '[' {
            if let Some(close_bracket) = find_char(&chars, i + 1, ']') {
                if close_bracket + 1 < len && chars[close_bracket + 1] == '(' {
                    if let Some(close_paren) = find_char(&chars, close_bracket + 2, ')') {
                        for &c in &chars[i + 1..close_bracket] {
                            out.push(c);
                        }
                        i = close_paren + 1;
                        continue;
                    }
                }
            }
        }

        // Bare URLs: http://..., https://..., file:///..., www....
        let remaining: String = chars[i..].iter().take(8).collect();
        let lower_rem = remaining.to_ascii_lowercase();
        if lower_rem.starts_with("https://")
            || lower_rem.starts_with("http://")
            || lower_rem.starts_with("file://")
            || lower_rem.starts_with("www.")
        {
            while i < len
                && !chars[i].is_whitespace()
                && !matches!(chars[i], ')' | ']' | '>' | '"' | '\'')
            {
                i += 1;
            }
            continue;
        }

        out.push(chars[i]);
        i += 1;
    }

    out
}

fn find_char(chars: &[char], start: usize, target: char) -> Option<usize> {
    (start..chars.len()).find(|&idx| chars[idx] == target)
}

pub fn synthesize_status_speech(ctx: &VoiceSessionContext) -> String {
    if let Some(perm) = ctx.pending_permissions.first() {
        return format!(
            "I'm waiting on your approval to {}. Say allow or deny to continue.",
            perm.title
        );
    }

    if let Some(q) = ctx.pending_questions.first() {
        return format!(
            "I'm waiting for your answer to: {}",
            sanitize_for_speech(&q.question, 160)
        );
    }

    if !ctx.is_running {
        if let Some(last_assistant) = ctx
            .recent_messages
            .iter()
            .rev()
            .find(|m| m.role == "assistant" && !m.excerpt.trim().is_empty())
        {
            let summary = sanitize_for_speech(&last_assistant.excerpt, 180);
            if !summary.is_empty() {
                return format!("I'm not actively running anything right now. Last update: {}", summary);
            }
        }
        return "I'm idle right now and ready whenever you want to start something.".to_string();
    }

    let mut parts = Vec::new();
    if let Some(ms) = ctx.elapsed_ms {
        let secs = ms / 1000;
        if secs >= 60 {
            parts.push(format!("Still working, about {} minute{} in.", secs / 60, if secs / 60 == 1 { "" } else { "s" }));
        } else if secs >= 5 {
            parts.push(format!("Still working, {} seconds in.", secs));
        } else {
            parts.push("Just got started on your request.".to_string());
        }
    } else {
        parts.push("I'm actively working on your request.".to_string());
    }

    if let Some(latest_tool) = ctx.tool_calls.last() {
        let running_count = ctx
            .tool_calls
            .iter()
            .filter(|t| t.status.eq_ignore_ascii_case("in_progress") || t.status.eq_ignore_ascii_case("running") || t.status.eq_ignore_ascii_case("pending"))
            .count();
        if running_count > 0 {
            parts.push(format!("Currently running {}.", latest_tool.title));
        } else {
            parts.push(format!(
                "Completed {} step{}, most recently {}.",
                ctx.tool_calls.len(),
                if ctx.tool_calls.len() == 1 { "" } else { "s" },
                latest_tool.title
            ));
        }
    } else if !ctx.streaming_excerpt.trim().is_empty() {
        let snippet = sanitize_for_speech(&ctx.streaming_excerpt, 140);
        if !snippet.is_empty() {
            parts.push(format!("Latest note: {}", snippet));
        }
    }

    parts.join(" ")
}

pub fn synthesize_proactive_speech(event: &VoiceProactiveEvent) -> String {
    match event {
        VoiceProactiveEvent::PermissionRequested { permission } => {
            format!(
                "Quick check: the agent wants permission to {}. Should I allow it?",
                sanitize_for_speech(&permission.title, 120)
            )
        }
        VoiceProactiveEvent::QuestionAsked { questions } => {
            if let Some(first) = questions.first() {
                if first.options.is_empty() {
                    format!(
                        "The agent has a question for you: {}",
                        sanitize_for_speech(&first.question, 160)
                    )
                } else {
                    let opts = first
                        .options
                        .iter()
                        .take(4)
                        .enumerate()
                        .map(|(i, o)| format!("option {}, {}", i + 1, o))
                        .collect::<Vec<_>>()
                        .join("; ");
                    format!(
                        "The agent needs your input: {}. Your choices are {}.",
                        sanitize_for_speech(&first.question, 120),
                        opts
                    )
                }
            } else {
                "The agent has a question for you.".to_string()
            }
        }
        VoiceProactiveEvent::TurnCompleted {
            summary_source,
            failed,
        } => {
            let summary = sanitize_for_speech(summary_source, 200);
            if *failed {
                if summary.is_empty() {
                    "The agent ran into an error and stopped.".to_string()
                } else {
                    format!("The agent hit an error: {}", summary)
                }
            } else if summary.is_empty() {
                "All done with that request. Ready for what's next.".to_string()
            } else {
                format!("All done. {}", summary)
            }
        }
    }
}

/// Deterministic, fast intent router used by `LocalBuiltInVoiceBackend` and as a fallback
/// when an external LLM returns non-JSON text.
pub fn route_utterance_locally(utterance: &str, ctx: &VoiceSessionContext) -> (String, VoiceAction) {
    let trimmed = utterance.trim();
    let lower = trimmed.to_ascii_lowercase();

    // 1. Resolve pending permission if one is active and the user sounds like approving/denying.
    if let Some(perm) = ctx.pending_permissions.first() {
        let wants_allow = lower.contains("allow")
            || lower.contains("approve")
            || lower.contains("go ahead")
            || lower.contains("yes")
            || lower.contains("yeah")
            || lower.contains("yep")
            || lower.contains("sure")
            || lower.contains("do it")
            || lower.contains("proceed");
        let wants_deny = lower.contains("deny")
            || lower.contains("reject")
            || lower.contains("don't")
            || lower.contains("do not")
            || lower == "no"
            || lower.starts_with("no ")
            || lower.starts_with("no,")
            || lower.contains("nope")
            || lower.contains("cancel");

        if wants_allow && !wants_deny {
            let always = lower.contains("always") || lower.contains("session");
            let chosen = pick_permission_option(perm, true, always);
            if let Some(opt) = chosen {
                let scope = if always {
                    Some("session".to_string())
                } else {
                    Some("once".to_string())
                };
                return (
                    format!("Approved. Letting the agent {}.", perm.title),
                    VoiceAction::ResolvePermission {
                        request_id: perm.request_id.clone(),
                        option_id: opt.option_id.clone(),
                        scope,
                    },
                );
            }
        } else if wants_deny && !wants_allow {
            if let Some(opt) = pick_permission_option(perm, false, false) {
                return (
                    "Denied that permission request.".to_string(),
                    VoiceAction::ResolvePermission {
                        request_id: perm.request_id.clone(),
                        option_id: opt.option_id.clone(),
                        scope: None,
                    },
                );
            }
        }
    }

    // 2. Cancel active turn.
    if ctx.is_running
        && (lower == "stop"
            || lower == "cancel"
            || lower == "abort"
            || lower.contains("cancel that")
            || lower.contains("stop working")
            || lower.contains("stop the agent")
            || lower.contains("abort that")
            || lower.contains("never mind"))
    {
        return (
            "Stopping the current run now.".to_string(),
            VoiceAction::CancelTurn,
        );
    }

    // 3. Status check-in (never interrupts the coding agent).
    let is_status_check = lower.contains("how are you getting on")
        || lower.contains("how's it going")
        || lower.contains("how is it going")
        || lower.contains("what's the status")
        || lower.contains("what is the status")
        || lower.contains("status update")
        || lower.contains("any progress")
        || lower.contains("how far")
        || lower.contains("what are you doing")
        || lower.contains("what's it doing")
        || lower.contains("are you done")
        || lower.contains("finished yet")
        || lower == "status"
        || lower == "progress"
        || lower == "update";

    if is_status_check {
        return (synthesize_status_speech(ctx), VoiceAction::StatusSummary);
    }

    // 4. Answer pending question if one is waiting.
    if let Some(q) = ctx.pending_questions.first() {
        if !q.options.is_empty() {
            if let Some(matched) = match_question_option(&lower, &q.options) {
                return (
                    format!("Got it, going with {}.", matched),
                    VoiceAction::AnswerQuestion { answer: matched },
                );
            }
        }
        return (
            "Got it, passing your answer to the agent.".to_string(),
            VoiceAction::AnswerQuestion {
                answer: trimmed.to_string(),
            },
        );
    }

    // 5. Conversational greetings / mic checks / acknowledgements (don't spam the coding agent).
    let is_small_talk = lower.contains("can you hear me")
        || lower.contains("hear me")
        || lower.contains("are you there")
        || lower.contains("mic check")
        || lower == "testing"
        || lower == "test"
        || lower == "hello"
        || lower == "hi"
        || lower == "hey"
        || lower.starts_with("hello ")
        || lower.starts_with("hi ")
        || lower.starts_with("hey ")
        || lower == "thanks"
        || lower == "thank you"
        || lower == "cool"
        || lower == "awesome"
        || lower == "okay"
        || lower == "ok"
        || lower == "got it"
        || lower == "sounds good";

    if is_small_talk
        && !lower.contains("add ")
        && !lower.contains("fix ")
        && !lower.contains("create ")
        && !lower.contains("build ")
        && !lower.contains("update ")
        && !lower.contains("change ")
        && !lower.contains("refactor ")
        && !lower.contains("implement ")
    {
        let reply = if lower.contains("hear me") || lower.contains("are you there") || lower.contains("test") {
            "Yep, I can hear you loud and clear! What would you like to work on?".to_string()
        } else if lower.contains("thank") {
            "You're welcome! Let me know if you need anything else.".to_string()
        } else {
            "Hey! I'm here and ready whenever you want to kick off a task.".to_string()
        };
        return (reply, VoiceAction::None);
    }

    // 6. Default: dispatch as a prompt to the coding agent.
    let speech = if ctx.is_running {
        "I've queued that follow-up for the agent while it finishes the current step.".to_string()
    } else {
        "Starting on that now. Ask anytime if you want a progress update.".to_string()
    };
    (
        speech,
        VoiceAction::SendPrompt {
            prompt: trimmed.to_string(),
        },
    )
}

fn pick_permission_option<'a>(
    perm: &'a VoicePermissionSummary,
    allow: bool,
    always: bool,
) -> Option<&'a VoicePermissionOption> {
    if allow {
        if always {
            if let Some(opt) = perm.options.iter().find(|o| {
                o.kind.as_deref() == Some("allow_always")
                    || o.name.to_ascii_lowercase().contains("always")
            }) {
                return Some(opt);
            }
        }
        perm.options
            .iter()
            .find(|o| {
                o.kind.as_deref() == Some("allow_once")
                    || o.kind.as_deref() == Some("allow_always")
                    || o.name.to_ascii_lowercase().contains("allow")
            })
            .or_else(|| perm.options.first())
    } else {
        perm.options
            .iter()
            .find(|o| {
                o.kind.as_deref() == Some("reject_once")
                    || o.kind.as_deref() == Some("reject_always")
                    || o.name.to_ascii_lowercase().contains("reject")
                    || o.name.to_ascii_lowercase().contains("deny")
            })
            .or_else(|| perm.options.last())
    }
}

fn match_question_option(lower: &str, options: &[String]) -> Option<String> {
    let ordinals = [
        (0, &["option 1", "option one", "first", "number 1", "choice a", "option a"][..]),
        (1, &["option 2", "option two", "second", "number 2", "choice b", "option b"][..]),
        (2, &["option 3", "option three", "third", "number 3", "choice c", "option c"][..]),
        (3, &["option 4", "option four", "fourth", "number 4", "choice d", "option d"][..]),
    ];
    for (idx, needles) in ordinals {
        if idx < options.len() && needles.iter().any(|n| lower.contains(n)) {
            return Some(options[idx].clone());
        }
    }
    for opt in options {
        let opt_lower = opt.to_ascii_lowercase();
        if !opt_lower.is_empty() && lower.contains(&opt_lower) {
            return Some(opt.clone());
        }
    }
    None
}

fn build_action_aware_prompts(
    ctx: &VoiceSessionContext,
    planned_action: Option<&VoiceAction>,
    utterance: Option<&str>,
) -> (String, Option<String>) {
    let status_line = if ctx.is_running {
        let latest_tool = ctx
            .tool_calls
            .last()
            .map(|t| format!("currently running {}", t.title))
            .unwrap_or_else(|| "actively working".to_string());
        format!("The AI agent is currently RUNNING ({}).", latest_tool)
    } else {
        "The AI agent is currently IDLE and ready for tasks.".to_string()
    };

    let perm_line = ctx
        .pending_permissions
        .first()
        .map(|p| format!("Pending permission waiting for approval: {}.", p.title))
        .unwrap_or_default();

    let excerpt = sanitize_for_speech(&ctx.streaming_excerpt, 200);
    let excerpt_line = if excerpt.is_empty() {
        String::new()
    } else {
        format!("Latest agent output: {}", excerpt)
    };

    let system = format!(
        "You are Helix, a friendly voice coordinator sitting in front of a powerful AI agent that CAN browse the web, search online, run terminal commands, and edit code.\n\
         You NEVER perform the task yourself and you NEVER say 'I cannot browse the web', 'I don't have access', or refuse a task — the AI agent handles all tasks.\n\
         Always reply in 1 short, natural spoken sentence in plain English ONLY (no JSON, no markdown, no code).\n\
         {}\n{}\n{}",
        status_line, perm_line, excerpt_line
    )
    .trim()
    .to_string();

    let rewritten_user = match (planned_action, utterance) {
        (Some(VoiceAction::SendPrompt { prompt }), _) => {
            if ctx.is_running {
                Some(format!(
                    "Helix just queued this follow-up for the AI agent: \"{}\". Give a brief 1-sentence spoken confirmation that it's queued.",
                    prompt
                ))
            } else {
                Some(format!(
                    "Helix just started the AI agent working on: \"{}\". Do NOT answer the request yourself; just give a brief 1-sentence spoken confirmation that you've started it and will update the user when it's ready.",
                    prompt
                ))
            }
        }
        (Some(VoiceAction::StatusSummary), Some(u)) => Some(format!(
            "The user asked for a status update: \"{}\". Summarize the live status naturally in 1-2 short spoken sentences: {}",
            u,
            synthesize_status_speech(ctx)
        )),
        (Some(VoiceAction::ResolvePermission { .. }), Some(u)) => Some(format!(
            "The user responded to a permission request: \"{}\". Confirm in 1 short sentence that you handled it.",
            u
        )),
        (Some(VoiceAction::AnswerQuestion { answer }), _) => Some(format!(
            "Helix just sent the user's answer (\"{}\") to the AI agent. Confirm in 1 short sentence.",
            answer
        )),
        (Some(VoiceAction::CancelTurn), _) => Some(
            "Helix just cancelled the active AI agent run. Confirm in 1 short sentence.".to_string(),
        ),
        _ => utterance.map(|u| u.to_string()),
    };

    (system, rewritten_user)
}

fn looks_like_capability_refusal(speech: &str) -> bool {
    let lower = speech.to_ascii_lowercase();
    lower.contains("i can't browse")
        || lower.contains("i cannot browse")
        || lower.contains("can't access the web")
        || lower.contains("cannot access the web")
        || lower.contains("don't have access to the internet")
        || lower.contains("do not have access to the internet")
        || lower.contains("don't have real-time")
        || lower.contains("do not have real-time")
        || lower.contains("as an ai")
        || lower.contains("i'm unable to search")
        || lower.contains("i am unable to search")
        || lower.contains("i can't search")
        || lower.contains("i cannot search")
}

#[derive(Debug, Deserialize)]
struct StructuredCompanionReply {
    #[serde(default)]
    transcript: Option<String>,
    #[serde(default)]
    speech: Option<String>,
    #[serde(default)]
    action: Option<VoiceAction>,
}

fn parse_structured_reply(
    raw_text: &str,
    fallback_utterance: Option<&str>,
    ctx: &VoiceSessionContext,
) -> (Option<String>, String, VoiceAction) {
    let trimmed = raw_text.trim();

    // 1. Try parsing a clean single JSON object first (e.g. from OpenAI-compatible structured backends).
    if let Some(json_candidate) = extract_first_json_object(trimmed) {
        if let Ok(parsed) = serde_json::from_str::<StructuredCompanionReply>(json_candidate) {
            let speech = parsed
                .speech
                .map(|s| sanitize_for_speech(&s, 360))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Got it.".to_string());
            let action = parsed.action.unwrap_or_else(|| {
                fallback_utterance
                    .map(|u| route_utterance_locally(u, ctx).1)
                    .unwrap_or(VoiceAction::None)
            });
            return (parsed.transcript, speech, action);
        }
    }

    // 2. Guard against malformed JSON-like output (e.g. 1.5B models echoing `{ "speech": "..." } | ...`).
    if trimmed.contains('{') && trimmed.contains("\"speech\"") {
        if let Some(extracted) = extract_quoted_field(trimmed, "speech") {
            let clean_speech = sanitize_for_speech(&extracted, 360);
            let action = fallback_utterance
                .map(|u| route_utterance_locally(u, ctx).1)
                .unwrap_or(VoiceAction::None);
            return (
                fallback_utterance.map(|s| s.to_string()),
                if clean_speech.is_empty() {
                    "Got it.".to_string()
                } else {
                    clean_speech
                },
                action,
            );
        }
    }

    // 3. Normal plain-English conversational reply: route action locally and speak the natural reply.
    let looks_like_raw_json = trimmed.starts_with('{') || trimmed.contains("\"action\":") || trimmed.contains("\"type\":");
    let speech = if looks_like_raw_json {
        String::new()
    } else {
        sanitize_for_speech(trimmed, 360)
    };

    if let Some(utt) = fallback_utterance {
        let (fallback_speech, action) = route_utterance_locally(utt, ctx);
        let final_speech = if speech.is_empty()
            || (matches!(action, VoiceAction::SendPrompt { .. })
                && looks_like_capability_refusal(&speech))
        {
            fallback_speech
        } else {
            speech
        };
        return (Some(utt.to_string()), final_speech, action);
    }
    (
        None,
        if speech.is_empty() {
            "Got it.".to_string()
        } else {
            speech
        },
        VoiceAction::None,
    )
}

fn extract_first_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, ch) in text[start..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&text[start..=start + offset]);
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_quoted_field(text: &str, field: &str) -> Option<String> {
    let needle = format!("\"{}\"", field);
    let idx = text.find(&needle)?;
    let rest = &text[idx + needle.len()..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    if !after_colon.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for ch in after_colon[1..].chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

async fn resolve_transcript_with_local_stt(
    input: &VoiceTurnInput,
    voice_manager: &VoiceManager,
) -> Result<String, String> {
    if let Some(ref text) = input.text {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }
    let audio_b64 = input
        .audio_base64
        .as_deref()
        .ok_or_else(|| "Either text or audioBase64 must be provided".to_string())?;
    let result = voice_manager
        .transcribe_base64_pcm16(audio_b64, input.sample_rate)
        .await?;
    let trimmed = result.text.trim();
    if trimmed.is_empty() {
        return Err("No speech detected in audio".to_string());
    }
    Ok(trimmed.to_string())
}

// ---------------------------------------------------------------------------
// Backend 1: Built-in Local (Parakeet STT + Fast Intent Router + Browser TTS)
// ---------------------------------------------------------------------------

pub struct LocalBuiltInVoiceBackend;

#[async_trait]
impl VoiceModeBackend for LocalBuiltInVoiceBackend {
    fn info(&self) -> VoiceBackendInfo {
        VoiceBackendInfo {
            id: BACKEND_ID_LOCAL_BUILTIN.to_string(),
            display_name: "Built-in Local (Parakeet + Fast Router)".to_string(),
            description: "Zero-setup offline voice mode using local Parakeet STT, instant intent routing, and device speech synthesis.".to_string(),
            supports_native_audio_in: false,
            supports_native_audio_out: false,
            requires_endpoint: false,
            requires_local_stt: true,
        }
    }

    async fn check_health(
        &self,
        _config: &VoiceModeConfig,
        voice_manager: &VoiceManager,
    ) -> Result<VoiceBackendCheckResult, String> {
        let status = voice_manager.get_status().await;
        if status.installed {
            Ok(VoiceBackendCheckResult {
                backend_id: BACKEND_ID_LOCAL_BUILTIN.to_string(),
                ready: true,
                message: format!("Ready (local {} installed).", status.model_name),
                latency_ms: Some(0),
            })
        } else {
            Ok(VoiceBackendCheckResult {
                backend_id: BACKEND_ID_LOCAL_BUILTIN.to_string(),
                ready: false,
                message: "Local Parakeet STT model is not downloaded yet. Download it in Voice Dictation above.".to_string(),
                latency_ms: None,
            })
        }
    }

    async fn process_turn(
        &self,
        input: &VoiceTurnInput,
        ctx: &VoiceSessionContext,
        _config: &VoiceModeConfig,
        voice_manager: &VoiceManager,
    ) -> Result<VoiceTurnOutput, String> {
        let started = Instant::now();
        let transcript = resolve_transcript_with_local_stt(input, voice_manager).await?;
        let (speech, action) = route_utterance_locally(&transcript, ctx);
        Ok(VoiceTurnOutput {
            user_transcript: Some(transcript),
            assistant_speech_text: speech,
            assistant_audio_base64: None,
            assistant_audio_mime: None,
            action,
            backend_id: BACKEND_ID_LOCAL_BUILTIN.to_string(),
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }

    async fn announce_event(
        &self,
        event: &VoiceProactiveEvent,
        _ctx: &VoiceSessionContext,
        _config: &VoiceModeConfig,
    ) -> Result<VoiceAnnouncementOutput, String> {
        let started = Instant::now();
        let speech_text = synthesize_proactive_speech(event);
        Ok(VoiceAnnouncementOutput {
            speech_text,
            audio_base64: None,
            audio_mime: None,
            backend_id: BACKEND_ID_LOCAL_BUILTIN.to_string(),
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }
}

// ---------------------------------------------------------------------------
// Backend 2: Liquid AI Audio (LFM2.5-Audio / LFM3-Audio via local server)
// ---------------------------------------------------------------------------

pub struct LiquidAudioVoiceBackend {
    client: reqwest::Client,
    manager: Arc<LiquidAudioManager>,
}

impl LiquidAudioVoiceBackend {
    pub fn new(manager: Arc<LiquidAudioManager>) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_default();
        Self { client, manager }
    }

    async fn resolve_base_url(&self, config: &VoiceModeConfig) -> Result<String, String> {
        if config.liquid_audio.managed {
            self.manager
                .ensure_started(config.liquid_audio.custom_binary_path.as_deref())
                .await
        } else {
            let base = config.liquid_audio.endpoint_url.trim().trim_end_matches('/');
            if base.is_empty() {
                return Err("Liquid Audio endpoint URL is empty".to_string());
            }
            Ok(base.to_string())
        }
    }
}

impl Default for LiquidAudioVoiceBackend {
    fn default() -> Self {
        Self::new(Arc::new(LiquidAudioManager::default()))
    }
}

#[async_trait]
impl VoiceModeBackend for LiquidAudioVoiceBackend {
    fn info(&self) -> VoiceBackendInfo {
        VoiceBackendInfo {
            id: BACKEND_ID_LIQUID_AUDIO.to_string(),
            display_name: "Liquid AI Audio (LFM2.5 / LFM3 Server)".to_string(),
            description: "End-to-end speech-to-speech + LLM via a local llama-liquid-audio-server (or compatible audio chat endpoint).".to_string(),
            supports_native_audio_in: true,
            supports_native_audio_out: true,
            requires_endpoint: true,
            requires_local_stt: false,
        }
    }

    async fn check_health(
        &self,
        config: &VoiceModeConfig,
        voice_manager: &VoiceManager,
    ) -> Result<VoiceBackendCheckResult, String> {
        if config.liquid_audio.managed {
            let status = self
                .manager
                .get_status(config.liquid_audio.custom_binary_path.as_deref())
                .await;
            if status.running {
                return Ok(VoiceBackendCheckResult {
                    backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
                    ready: true,
                    message: format!(
                        "Managed Liquid Audio server is running at {}.",
                        status.endpoint_url.as_deref().unwrap_or("localhost")
                    ),
                    latency_ms: Some(0),
                });
            }
            if !status.model_installed {
                return Ok(VoiceBackendCheckResult {
                    backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
                    ready: false,
                    message: "Liquid Audio models are not downloaded yet. Click Download (~1.07 GB) to install them.".to_string(),
                    latency_ms: None,
                });
            }
            if !status.runner_installed {
                let msg = if status.runner_auto_download_supported {
                    "Liquid Audio runner binary is missing. Click Download to install it.".to_string()
                } else {
                    "Models are downloaded, but no llama-liquid-audio-server binary was found. Install llama.cpp (winget install llama.cpp) or set Server Binary Path, or switch to Custom Server URL.".to_string()
                };
                return Ok(VoiceBackendCheckResult {
                    backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
                    ready: false,
                    message: msg,
                    latency_ms: None,
                });
            }
            return Ok(VoiceBackendCheckResult {
                backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
                ready: true,
                message: "Ready! Helix will auto-start the managed Liquid Audio server when you enter Voice Mode.".to_string(),
                latency_ms: Some(0),
            });
        }

        let base = config.liquid_audio.endpoint_url.trim().trim_end_matches('/');
        if base.is_empty() {
            return Ok(VoiceBackendCheckResult {
                backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
                ready: false,
                message: "Liquid Audio server URL is not configured.".to_string(),
                latency_ms: None,
            });
        }
        let started = Instant::now();
        let mut req = self.client.get(format!("{}/health", base));
        if let Some(ref key) = config.liquid_audio.api_key {
            if !key.trim().is_empty() {
                req = req.bearer_auth(key.trim());
            }
        }
        let reachable = match req.send().await {
            Ok(resp) if resp.status().is_success() => Ok(()),
            Ok(resp) => {
                // Fall back to /v1/models in case the server exposes OpenAI routes without /health.
                let mut models_req = self.client.get(format!("{}/v1/models", base));
                if let Some(ref key) = config.liquid_audio.api_key {
                    if !key.trim().is_empty() {
                        models_req = models_req.bearer_auth(key.trim());
                    }
                }
                match models_req.send().await {
                    Ok(m_resp) if m_resp.status().is_success() => Ok(()),
                    _ => Err(format!(
                        "Server at {} responded with HTTP {}.",
                        base,
                        resp.status()
                    )),
                }
            }
            Err(err) => Err(format!(
                "Could not reach Liquid Audio server at {}: {}",
                base, err
            )),
        };

        if let Err(message) = reachable {
            return Ok(VoiceBackendCheckResult {
                backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
                ready: false,
                message,
                latency_ms: Some(started.elapsed().as_millis() as u64),
            });
        }

        // Probe llama.cpp /props if available to verify whether audio mmproj is loaded.
        let mut props_req = self.client.get(format!("{}/props", base));
        if let Some(ref key) = config.liquid_audio.api_key {
            if !key.trim().is_empty() {
                props_req = props_req.bearer_auth(key.trim());
            }
        }
        if let Ok(props_resp) = props_req.send().await {
            if props_resp.status().is_success() {
                if let Ok(props) = props_resp.json::<Value>().await {
                    if props
                        .pointer("/modalities/audio")
                        .and_then(|v| v.as_bool())
                        == Some(false)
                    {
                        let stt_installed = voice_manager.get_status().await.installed;
                        let msg = if stt_installed {
                            format!(
                                "Connected to {}, but the server does not have audio input enabled (missing -mm mmproj). Helix will fall back to local Parakeet STT for speech input.",
                                base
                            )
                        } else {
                            format!(
                                "Connected to {}, but audio input is not enabled on this server. Launch llama-liquid-audio-server with -mm mmproj-LFM2.5-Audio-1.5B-*.gguf (or download local Parakeet STT).",
                                base
                            )
                        };
                        return Ok(VoiceBackendCheckResult {
                            backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
                            ready: stt_installed,
                            message: msg,
                            latency_ms: Some(started.elapsed().as_millis() as u64),
                        });
                    }
                }
            }
        }

        Ok(VoiceBackendCheckResult {
            backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
            ready: true,
            message: format!("Connected to Liquid Audio server at {}.", base),
            latency_ms: Some(started.elapsed().as_millis() as u64),
        })
    }

    async fn process_turn(
        &self,
        input: &VoiceTurnInput,
        ctx: &VoiceSessionContext,
        config: &VoiceModeConfig,
        voice_manager: &VoiceManager,
    ) -> Result<VoiceTurnOutput, String> {
        let started = Instant::now();
        let base = self.resolve_base_url(config).await?;

        let (system_prompt, _) = build_action_aware_prompts(ctx, None, input.text.as_deref());
        let mut base_messages = vec![json!({
            "role": "system",
            "content": system_prompt,
        })];
        for turn in &ctx.voice_history {
            base_messages.push(json!({
                "role": turn.role,
                "content": turn.text,
            }));
        }

        let mut messages = base_messages.clone();
        let sending_audio = input.audio_base64.is_some();

        let user_content = if let Some(ref b64) = input.audio_base64 {
            let pcm_bytes = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|e| format!("Invalid base64 audio payload: {}", e))?;
            let wav_bytes = pcm16_to_wav_bytes(&pcm_bytes, input.sample_rate);
            let wav_b64 = base64::engine::general_purpose::STANDARD.encode(&wav_bytes);
            json!([
                {
                    "type": "input_audio",
                    "input_audio": {
                        "data": wav_b64,
                        "format": "wav"
                    }
                }
            ])
        } else if let Some(ref text) = input.text {
            json!(text)
        } else {
            return Err("Either text or audioBase64 must be provided".to_string());
        };

        messages.push(json!({
            "role": "user",
            "content": user_content,
        }));

        let url = if base.ends_with("/v1") {
            format!("{}/chat/completions", base)
        } else {
            format!("{}/v1/chat/completions", base)
        };

        let body = json!({
            "model": config.liquid_audio.model,
            "modalities": ["text", "audio"],
            "audio": {
                "voice": config.liquid_audio.voice,
                "format": "wav"
            },
            "messages": messages,
            "temperature": 0.2
        });

        let mut req = self.client.post(&url).json(&body);
        if let Some(ref key) = config.liquid_audio.api_key {
            if !key.trim().is_empty() {
                req = req.bearer_auth(key.trim());
            }
        }

        let resp = req
            .send()
            .await
            .map_err(|e| format!("Liquid Audio request failed: {}", e))?;

        let mut fallback_transcript: Option<String> = input.text.clone();
        let payload: Value = if !resp.status().is_success() {
            let status = resp.status();
            let err_body = resp.text().await.unwrap_or_default();
            let audio_unsupported = sending_audio
                && (err_body.to_ascii_lowercase().contains("audio input is not supported")
                    || err_body.to_ascii_lowercase().contains("mmproj"));

            if audio_unsupported {
                // Automatic fallback: transcribe locally with Parakeet STT and send text to the server.
                let transcript = match resolve_transcript_with_local_stt(input, voice_manager).await
                {
                    Ok(t) => t,
                    Err(stt_err) => {
                        return Err(format!(
                            "Liquid Audio server has no audio mmproj loaded ({}). Start llama-liquid-audio-server with -mm mmproj-LFM2.5-Audio-1.5B-*.gguf, or download local Parakeet STT for automatic fallback ({}).",
                            err_body.chars().take(160).collect::<String>(),
                            stt_err
                        ));
                    }
                };
                fallback_transcript = Some(transcript.clone());

                let (_, planned_action) = route_utterance_locally(&transcript, ctx);
                let (action_system, action_user) =
                    build_action_aware_prompts(ctx, Some(&planned_action), Some(&transcript));

                let mut text_messages = vec![json!({
                    "role": "system",
                    "content": action_system,
                })];
                for turn in &ctx.voice_history {
                    text_messages.push(json!({
                        "role": turn.role,
                        "content": turn.text,
                    }));
                }
                text_messages.push(json!({
                    "role": "user",
                    "content": action_user.unwrap_or_else(|| transcript.clone()),
                }));
                let retry_body = json!({
                    "model": config.liquid_audio.model,
                    "messages": text_messages,
                    "temperature": 0.3,
                    "max_tokens": 120
                });
                let mut retry_req = self.client.post(&url).json(&retry_body);
                if let Some(ref key) = config.liquid_audio.api_key {
                    if !key.trim().is_empty() {
                        retry_req = retry_req.bearer_auth(key.trim());
                    }
                }
                let retry_resp = retry_req
                    .send()
                    .await
                    .map_err(|e| format!("Liquid Audio text fallback request failed: {}", e))?;
                if !retry_resp.status().is_success() {
                    let retry_status = retry_resp.status();
                    let retry_err = retry_resp.text().await.unwrap_or_default();
                    return Err(format!(
                        "Liquid Audio server returned HTTP {}: {}",
                        retry_status,
                        retry_err.chars().take(240).collect::<String>()
                    ));
                }
                retry_resp
                    .json()
                    .await
                    .map_err(|e| format!("Invalid JSON from Liquid Audio server: {}", e))?
            } else {
                return Err(format!(
                    "Liquid Audio server returned HTTP {}: {}",
                    status,
                    err_body.chars().take(240).collect::<String>()
                ));
            }
        } else {
            resp.json()
                .await
                .map_err(|e| format!("Invalid JSON from Liquid Audio server: {}", e))?
        };

        let message = payload
            .pointer("/choices/0/message")
            .ok_or_else(|| "Liquid Audio response missing choices[0].message".to_string())?;

        let raw_text = message
            .get("content")
            .and_then(|v| v.as_str())
            .or_else(|| message.pointer("/audio/transcript").and_then(|v| v.as_str()))
            .unwrap_or("");

        let audio_data = message
            .pointer("/audio/data")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string());

        let (parsed_transcript, speech, action) =
            parse_structured_reply(raw_text, fallback_transcript.as_deref(), ctx);

        Ok(VoiceTurnOutput {
            user_transcript: parsed_transcript.or(fallback_transcript),
            assistant_speech_text: speech,
            assistant_audio_mime: audio_data.as_ref().map(|_| "audio/wav".to_string()),
            assistant_audio_base64: audio_data,
            action,
            backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }

    async fn announce_event(
        &self,
        event: &VoiceProactiveEvent,
        _ctx: &VoiceSessionContext,
        config: &VoiceModeConfig,
    ) -> Result<VoiceAnnouncementOutput, String> {
        let started = Instant::now();
        let speech_text = synthesize_proactive_speech(event);
        let base = if config.liquid_audio.managed {
            self.manager
                .active_endpoint_url()
                .await
                .unwrap_or_default()
        } else {
            config
                .liquid_audio
                .endpoint_url
                .trim()
                .trim_end_matches('/')
                .to_string()
        };

        if !base.is_empty() {
            let url = if base.ends_with("/v1") {
                format!("{}/chat/completions", base)
            } else {
                format!("{}/v1/chat/completions", base)
            };
            let body = json!({
                "model": config.liquid_audio.model,
                "modalities": ["text", "audio"],
                "audio": {
                    "voice": config.liquid_audio.voice,
                    "format": "wav"
                },
                "messages": [
                    {
                        "role": "system",
                        "content": "Repeat the user's status announcement naturally in a warm, concise voice."
                    },
                    {
                        "role": "user",
                        "content": speech_text
                    }
                ],
                "temperature": 0.2
            });
            let mut req = self.client.post(&url).json(&body);
            if let Some(ref key) = config.liquid_audio.api_key {
                if !key.trim().is_empty() {
                    req = req.bearer_auth(key.trim());
                }
            }
            if let Ok(resp) = req.send().await {
                if resp.status().is_success() {
                    if let Ok(payload) = resp.json::<Value>().await {
                        if let Some(audio_b64) = payload
                            .pointer("/choices/0/message/audio/data")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.trim().is_empty())
                        {
                            return Ok(VoiceAnnouncementOutput {
                                speech_text,
                                audio_base64: Some(audio_b64.to_string()),
                                audio_mime: Some("audio/wav".to_string()),
                                backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
                                latency_ms: started.elapsed().as_millis() as u64,
                            });
                        }
                    }
                }
            }
        }

        Ok(VoiceAnnouncementOutput {
            speech_text,
            audio_base64: None,
            audio_mime: None,
            backend_id: BACKEND_ID_LIQUID_AUDIO.to_string(),
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }
}

// ---------------------------------------------------------------------------
// Backend 3: OpenAI-Compatible LLM + Local STT + Optional TTS Endpoint
// ---------------------------------------------------------------------------

pub struct OpenAiCompatibleVoiceBackend {
    client: reqwest::Client,
}

impl OpenAiCompatibleVoiceBackend {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_default();
        Self { client }
    }

    async fn maybe_synthesize_tts(
        &self,
        text: &str,
        cfg: &OpenAiCompatibleVoiceConfig,
    ) -> (Option<String>, Option<String>) {
        let Some(ref tts_base) = cfg.tts_endpoint_url else {
            return (None, None);
        };
        let trimmed = tts_base.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return (None, None);
        }
        let url = if trimmed.ends_with("/audio/speech") {
            trimmed.to_string()
        } else {
            format!("{}/audio/speech", trimmed)
        };
        let body = json!({
            "model": cfg.tts_model.as_deref().unwrap_or("tts-1"),
            "voice": cfg.tts_voice.as_deref().unwrap_or("alloy"),
            "input": text,
            "response_format": "mp3"
        });
        let mut req = self.client.post(&url).json(&body);
        if let Some(ref key) = cfg.api_key {
            if !key.trim().is_empty() {
                req = req.bearer_auth(key.trim());
            }
        }
        if let Ok(resp) = req.send().await {
            if resp.status().is_success() {
                if let Ok(bytes) = resp.bytes().await {
                    if !bytes.is_empty() {
                        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                        return (Some(b64), Some("audio/mpeg".to_string()));
                    }
                }
            }
        }
        (None, None)
    }
}

impl Default for OpenAiCompatibleVoiceBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl VoiceModeBackend for OpenAiCompatibleVoiceBackend {
    fn info(&self) -> VoiceBackendInfo {
        VoiceBackendInfo {
            id: BACKEND_ID_OPENAI_COMPATIBLE.to_string(),
            display_name: "OpenAI-Compatible LLM + Voice".to_string(),
            description: "Uses local Parakeet STT with any OpenAI-compatible chat model (Ollama, LM Studio, OpenAI, Groq) and optional TTS endpoint.".to_string(),
            supports_native_audio_in: false,
            supports_native_audio_out: true,
            requires_endpoint: true,
            requires_local_stt: true,
        }
    }

    async fn check_health(
        &self,
        config: &VoiceModeConfig,
        voice_manager: &VoiceManager,
    ) -> Result<VoiceBackendCheckResult, String> {
        let base = config
            .openai_compatible
            .endpoint_url
            .trim()
            .trim_end_matches('/');
        if base.is_empty() {
            return Ok(VoiceBackendCheckResult {
                backend_id: BACKEND_ID_OPENAI_COMPATIBLE.to_string(),
                ready: false,
                message: "OpenAI-compatible endpoint URL is not configured.".to_string(),
                latency_ms: None,
            });
        }
        let stt_status = voice_manager.get_status().await;
        let started = Instant::now();
        let url = format!("{}/models", base);
        let mut req = self.client.get(&url);
        if let Some(ref key) = config.openai_compatible.api_key {
            if !key.trim().is_empty() {
                req = req.bearer_auth(key.trim());
            }
        }
        match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                let stt_note = if stt_status.installed {
                    "Local STT ready."
                } else {
                    "Note: local Parakeet STT not downloaded yet."
                };
                Ok(VoiceBackendCheckResult {
                    backend_id: BACKEND_ID_OPENAI_COMPATIBLE.to_string(),
                    ready: stt_status.installed,
                    message: format!("Connected to {}. {}", base, stt_note),
                    latency_ms: Some(started.elapsed().as_millis() as u64),
                })
            }
            Ok(resp) => Ok(VoiceBackendCheckResult {
                backend_id: BACKEND_ID_OPENAI_COMPATIBLE.to_string(),
                ready: false,
                message: format!("Endpoint {} returned HTTP {}.", url, resp.status()),
                latency_ms: Some(started.elapsed().as_millis() as u64),
            }),
            Err(err) => Ok(VoiceBackendCheckResult {
                backend_id: BACKEND_ID_OPENAI_COMPATIBLE.to_string(),
                ready: false,
                message: format!("Could not reach {}: {}", url, err),
                latency_ms: None,
            }),
        }
    }

    async fn process_turn(
        &self,
        input: &VoiceTurnInput,
        ctx: &VoiceSessionContext,
        config: &VoiceModeConfig,
        voice_manager: &VoiceManager,
    ) -> Result<VoiceTurnOutput, String> {
        let started = Instant::now();
        let transcript = resolve_transcript_with_local_stt(input, voice_manager).await?;
        let base = config
            .openai_compatible
            .endpoint_url
            .trim()
            .trim_end_matches('/');
        if base.is_empty() {
            return Err("OpenAI-compatible endpoint URL is empty".to_string());
        }

        let (_, planned_action) = route_utterance_locally(&transcript, ctx);
        let (action_system, action_user) =
            build_action_aware_prompts(ctx, Some(&planned_action), Some(&transcript));

        let mut messages = vec![json!({
            "role": "system",
            "content": action_system,
        })];
        for turn in &ctx.voice_history {
            messages.push(json!({
                "role": turn.role,
                "content": turn.text,
            }));
        }
        messages.push(json!({
            "role": "user",
            "content": action_user.unwrap_or_else(|| transcript.clone()),
        }));

        let url = format!("{}/chat/completions", base);
        let body = json!({
            "model": config.openai_compatible.model,
            "messages": messages,
            "temperature": 0.3,
            "max_tokens": 120
        });

        let mut req = self.client.post(&url).json(&body);
        if let Some(ref key) = config.openai_compatible.api_key {
            if !key.trim().is_empty() {
                req = req.bearer_auth(key.trim());
            }
        }

        let resp = req
            .send()
            .await
            .map_err(|e| format!("LLM request failed: {}", e))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let err_body = resp.text().await.unwrap_or_default();
            return Err(format!(
                "LLM endpoint returned HTTP {}: {}",
                status,
                err_body.chars().take(240).collect::<String>()
            ));
        }

        let payload: Value = resp
            .json()
            .await
            .map_err(|e| format!("Invalid JSON from LLM endpoint: {}", e))?;
        let raw_text = payload
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .unwrap_or("");

        let (_, speech, action) = parse_structured_reply(raw_text, Some(&transcript), ctx);
        let (audio_b64, audio_mime) = self
            .maybe_synthesize_tts(&speech, &config.openai_compatible)
            .await;

        Ok(VoiceTurnOutput {
            user_transcript: Some(transcript),
            assistant_speech_text: speech,
            assistant_audio_base64: audio_b64,
            assistant_audio_mime: audio_mime,
            action,
            backend_id: BACKEND_ID_OPENAI_COMPATIBLE.to_string(),
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }

    async fn announce_event(
        &self,
        event: &VoiceProactiveEvent,
        _ctx: &VoiceSessionContext,
        config: &VoiceModeConfig,
    ) -> Result<VoiceAnnouncementOutput, String> {
        let started = Instant::now();
        let speech_text = synthesize_proactive_speech(event);
        let (audio_b64, audio_mime) = self
            .maybe_synthesize_tts(&speech_text, &config.openai_compatible)
            .await;
        Ok(VoiceAnnouncementOutput {
            speech_text,
            audio_base64: audio_b64,
            audio_mime,
            backend_id: BACKEND_ID_OPENAI_COMPATIBLE.to_string(),
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }
}
