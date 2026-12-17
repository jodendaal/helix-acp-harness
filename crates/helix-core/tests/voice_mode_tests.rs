use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine as _;
use helix_core::events::EventSink;
use helix_core::liquid_audio::{
    extract_runner_zip, LiquidAudioManager, LIQUID_AUDIO_MODEL_FILES,
};
use helix_core::voice::VoiceManager;
use helix_core::voice_mode::{
    pcm16_to_wav_bytes, route_utterance_locally, sanitize_for_speech, synthesize_proactive_speech,
    LiquidAudioConfig, OpenAiCompatibleVoiceConfig, VoiceAction, VoiceAnnouncementOutput,
    VoiceBackendCheckResult, VoiceBackendInfo, VoiceModeBackend, VoiceModeConfig,
    VoiceModeManager, VoicePendingQuestion, VoicePermissionOption, VoicePermissionSummary,
    VoiceProactiveEvent, VoiceSessionContext, VoiceToolSummary, VoiceTurnInput, VoiceTurnOutput,
    BACKEND_ID_LIQUID_AUDIO, BACKEND_ID_LOCAL_BUILTIN, BACKEND_ID_OPENAI_COMPATIBLE,
};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn temp_voice_mode_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "helix-voice-mode-test-{}-{}",
        label,
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

struct MockCustomBackend;

#[async_trait]
impl VoiceModeBackend for MockCustomBackend {
    fn info(&self) -> VoiceBackendInfo {
        VoiceBackendInfo {
            id: "custom-mock".to_string(),
            display_name: "Custom Mock Backend".to_string(),
            description: "Test pluggable backend".to_string(),
            supports_native_audio_in: true,
            supports_native_audio_out: true,
            requires_endpoint: false,
            requires_local_stt: false,
        }
    }

    async fn check_health(
        &self,
        _config: &VoiceModeConfig,
        _voice_manager: &VoiceManager,
    ) -> Result<VoiceBackendCheckResult, String> {
        Ok(VoiceBackendCheckResult {
            backend_id: "custom-mock".to_string(),
            ready: true,
            message: "Mock ready".to_string(),
            latency_ms: Some(1),
        })
    }

    async fn process_turn(
        &self,
        input: &VoiceTurnInput,
        ctx: &VoiceSessionContext,
        _config: &VoiceModeConfig,
        _voice_manager: &VoiceManager,
    ) -> Result<VoiceTurnOutput, String> {
        let prompt = input
            .text
            .clone()
            .unwrap_or_else(|| "from-audio".to_string());
        Ok(VoiceTurnOutput {
            user_transcript: Some(prompt.clone()),
            assistant_speech_text: format!("Custom reply for {} (history={})", ctx.session_id, ctx.voice_history.len()),
            assistant_audio_base64: Some("QUJD".to_string()),
            assistant_audio_mime: Some("audio/wav".to_string()),
            action: VoiceAction::SendPrompt { prompt },
            backend_id: "custom-mock".to_string(),
            latency_ms: 2,
        })
    }

    async fn announce_event(
        &self,
        event: &VoiceProactiveEvent,
        _ctx: &VoiceSessionContext,
        _config: &VoiceModeConfig,
    ) -> Result<VoiceAnnouncementOutput, String> {
        Ok(VoiceAnnouncementOutput {
            speech_text: format!("Custom announce: {}", synthesize_proactive_speech(event)),
            audio_base64: None,
            audio_mime: None,
            backend_id: "custom-mock".to_string(),
            latency_ms: 1,
        })
    }
}

async fn spawn_mock_http_server(
    handler: impl Fn(&str, &str, &str) -> (u16, &'static str, Vec<u8>) + Send + Sync + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local addr");
    let handler = Arc::new(handler);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let handler = handler.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len: usize = 0;

                loop {
                    let Ok(n) = socket.read(&mut tmp).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let headers = String::from_utf8_lossy(&buf[..pos]);
                            for line in headers.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if buf.len() >= end + content_len {
                            break;
                        }
                    }
                }

                let end = header_end.unwrap_or(buf.len());
                let header_str = String::from_utf8_lossy(&buf[..end]).to_string();
                let body_str = String::from_utf8_lossy(&buf[end..]).to_string();
                let first_line = header_str.lines().next().unwrap_or("GET / HTTP/1.1");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");

                let (status, content_type, body) = handler(method, path, &body_str);
                let resp_headers = format!(
                    "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    status,
                    content_type,
                    body.len()
                );
                let _ = socket.write_all(resp_headers.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            });
        }
    });

    format!("http://{}", addr)
}

#[tokio::test]
async fn config_persists_and_rejects_unknown_backend() {
    let dir = temp_voice_mode_dir("config");
    let mgr = VoiceModeManager::new(dir.clone());

    let default_cfg = mgr.get_config().await;
    assert_eq!(default_cfg.backend_id, BACKEND_ID_LOCAL_BUILTIN);
    assert!(default_cfg.auto_listen);

    let mut bad_cfg = default_cfg.clone();
    bad_cfg.backend_id = "non-existent".to_string();
    assert!(mgr.update_config(bad_cfg).await.is_err());

    let mut updated = default_cfg;
    updated.backend_id = BACKEND_ID_LIQUID_AUDIO.to_string();
    updated.silence_timeout_ms = 1800;
    updated.liquid_audio.endpoint_url = "http://127.0.0.1:9090".to_string();
    mgr.update_config(updated.clone())
        .await
        .expect("save config");

    // Reload from disk in a fresh manager instance.
    let reloaded = VoiceModeManager::new(dir.clone());
    assert_eq!(reloaded.get_config().await, updated);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn pluggable_backend_registration_and_history_work() {
    let dir = temp_voice_mode_dir("pluggable");
    let mgr = VoiceModeManager::new(dir.clone());
    let voice_mgr = VoiceManager::new(dir.clone());

    let ids: Vec<String> = mgr.list_backends().into_iter().map(|b| b.id).collect();
    assert!(ids.contains(&BACKEND_ID_LOCAL_BUILTIN.to_string()));
    assert!(ids.contains(&BACKEND_ID_LIQUID_AUDIO.to_string()));
    assert!(ids.contains(&BACKEND_ID_OPENAI_COMPATIBLE.to_string()));

    mgr.register_backend(Arc::new(MockCustomBackend));
    let mut cfg = mgr.get_config().await;
    cfg.backend_id = "custom-mock".to_string();
    mgr.update_config(cfg).await.expect("switch backend");

    let check = mgr
        .check_active_backend(&voice_mgr)
        .await
        .expect("health check");
    assert!(check.ready);
    assert_eq!(check.backend_id, "custom-mock");

    let ctx = VoiceSessionContext {
        session_id: "sess-1".to_string(),
        ..Default::default()
    };
    let out1 = mgr
        .process_turn(
            VoiceTurnInput {
                audio_base64: None,
                sample_rate: 16_000,
                text: Some("Add a settings page".to_string()),
            },
            ctx.clone(),
            &voice_mgr,
        )
        .await
        .expect("turn 1");
    assert_eq!(out1.backend_id, "custom-mock");
    assert_eq!(out1.assistant_audio_base64.as_deref(), Some("QUJD"));
    assert!(out1.assistant_speech_text.contains("history=0"));

    // Second turn should see the 2 history entries (user + assistant from turn 1).
    let out2 = mgr
        .process_turn(
            VoiceTurnInput {
                audio_base64: None,
                sample_rate: 16_000,
                text: Some("Second turn".to_string()),
            },
            ctx,
            &voice_mgr,
        )
        .await
        .expect("turn 2");
    assert!(out2.assistant_speech_text.contains("history=2"));

    mgr.reset_history("sess-1").await;
    assert!(mgr.get_history("sess-1").await.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn local_router_handles_dispatch_status_permissions_questions_and_cancel() {
    // 1. Idle feature request -> SendPrompt
    let idle_ctx = VoiceSessionContext {
        session_id: "s1".to_string(),
        is_running: false,
        ..Default::default()
    };
    let (speech, action) = route_utterance_locally("Add dark mode to the settings panel", &idle_ctx);
    assert_eq!(
        action,
        VoiceAction::SendPrompt {
            prompt: "Add dark mode to the settings panel".to_string()
        }
    );
    assert!(speech.to_ascii_lowercase().contains("starting"));

    // 2. Status check while running -> StatusSummary (does not interrupt coding agent)
    let running_ctx = VoiceSessionContext {
        session_id: "s1".to_string(),
        is_running: true,
        elapsed_ms: Some(15_000),
        tool_calls: vec![VoiceToolSummary {
            title: "Running cargo test".to_string(),
            status: "in_progress".to_string(),
        }],
        ..Default::default()
    };
    let (status_speech, status_action) =
        route_utterance_locally("How are you getting on?", &running_ctx);
    assert_eq!(status_action, VoiceAction::StatusSummary);
    assert!(status_speech.contains("Running cargo test"));

    // 3. Pending permission approval -> ResolvePermission
    let perm_ctx = VoiceSessionContext {
        session_id: "s1".to_string(),
        is_running: true,
        pending_permissions: vec![VoicePermissionSummary {
            request_id: "req-42".to_string(),
            title: "run npm test".to_string(),
            tool_name: Some("shell".to_string()),
            options: vec![
                VoicePermissionOption {
                    option_id: "allow-once".to_string(),
                    name: "Allow once".to_string(),
                    kind: Some("allow_once".to_string()),
                },
                VoicePermissionOption {
                    option_id: "reject-once".to_string(),
                    name: "Reject".to_string(),
                    kind: Some("reject_once".to_string()),
                },
            ],
        }],
        ..Default::default()
    };
    let (_, perm_action) = route_utterance_locally("Yeah go ahead and allow it", &perm_ctx);
    assert_eq!(
        perm_action,
        VoiceAction::ResolvePermission {
            request_id: "req-42".to_string(),
            option_id: "allow-once".to_string(),
            scope: Some("once".to_string()),
        }
    );

    // 4. Pending question -> AnswerQuestion
    let q_ctx = VoiceSessionContext {
        session_id: "s1".to_string(),
        is_running: false,
        pending_questions: vec![VoicePendingQuestion {
            question: "Which database should we use?".to_string(),
            options: vec!["SQLite".to_string(), "Postgres".to_string()],
        }],
        ..Default::default()
    };
    let (_, q_action) = route_utterance_locally("Go with option 2", &q_ctx);
    assert_eq!(
        q_action,
        VoiceAction::AnswerQuestion {
            answer: "Postgres".to_string()
        }
    );

    // 5. Cancel while running -> CancelTurn
    let (_, cancel_action) = route_utterance_locally("Cancel that", &running_ctx);
    assert_eq!(cancel_action, VoiceAction::CancelTurn);

    // 6. Mic check / greeting -> VoiceAction::None (does not spam coding agent)
    let (greet_speech, greet_action) =
        route_utterance_locally("Hey, cool. So can you hear me?", &idle_ctx);
    assert_eq!(greet_action, VoiceAction::None);
    assert!(greet_speech.to_ascii_lowercase().contains("hear you"));
}

#[tokio::test]
async fn malformed_multi_json_reply_never_speaks_raw_json() {
    let base_url = spawn_mock_http_server(|method, path, _body| {
        if method == "POST" && path == "/v1/chat/completions" {
            let malformed = r#"{ "speech": "Yep, I can hear you loud and clear!", "action": "sendPrompt" } | {"type": "statusSummary", "status": "running"}"#;
            let resp = json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": malformed
                    }
                }]
            });
            return (200, "application/json", resp.to_string().into_bytes());
        }
        (404, "text/plain", b"not found".to_vec())
    })
    .await;

    let dir = temp_voice_mode_dir("malformed-json");
    let mgr = VoiceModeManager::new(dir.clone());
    let voice_mgr = VoiceManager::new(dir.clone());

    let mut cfg = mgr.get_config().await;
    cfg.backend_id = BACKEND_ID_OPENAI_COMPATIBLE.to_string();
    cfg.openai_compatible = OpenAiCompatibleVoiceConfig {
        endpoint_url: format!("{}/v1", base_url),
        model: "lfm2.5".to_string(),
        api_key: None,
        tts_endpoint_url: None,
        tts_model: None,
        tts_voice: None,
    };
    mgr.update_config(cfg).await.expect("update cfg");

    let out = mgr
        .process_turn(
            VoiceTurnInput {
                audio_base64: None,
                sample_rate: 16_000,
                text: Some("Hey, cool. So can you hear me?".to_string()),
            },
            VoiceSessionContext {
                session_id: "s-malformed".to_string(),
                ..Default::default()
            },
            &voice_mgr,
        )
        .await
        .expect("turn");

    assert_eq!(out.assistant_speech_text, "Yep, I can hear you loud and clear!");
    assert!(!out.assistant_speech_text.contains('{'));
    assert_eq!(out.action, VoiceAction::None);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn capability_refusal_from_small_model_is_replaced_with_dispatch_acknowledgement() {
    let base_url = spawn_mock_http_server(|method, path, body| {
        if method == "POST" && path == "/v1/chat/completions" {
            // Confirm our action-aware prompt told the model NOT to answer the request itself.
            assert!(body.contains("Do NOT answer the request yourself"));
            let resp = json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "I can't browse the web, but you can check BBC's news website."
                    }
                }]
            });
            return (200, "application/json", resp.to_string().into_bytes());
        }
        (404, "text/plain", b"not found".to_vec())
    })
    .await;

    let dir = temp_voice_mode_dir("refusal-guard");
    let mgr = VoiceModeManager::new(dir.clone());
    let voice_mgr = VoiceManager::new(dir.clone());

    let mut cfg = mgr.get_config().await;
    cfg.backend_id = BACKEND_ID_OPENAI_COMPATIBLE.to_string();
    cfg.openai_compatible = OpenAiCompatibleVoiceConfig {
        endpoint_url: format!("{}/v1", base_url),
        model: "lfm2.5".to_string(),
        api_key: None,
        tts_endpoint_url: None,
        tts_model: None,
        tts_voice: None,
    };
    mgr.update_config(cfg).await.expect("update cfg");

    let out = mgr
        .process_turn(
            VoiceTurnInput {
                audio_base64: None,
                sample_rate: 16_000,
                text: Some(
                    "Can you quickly just search BBC and give me the top news article for today, please?"
                        .to_string(),
                ),
            },
            VoiceSessionContext {
                session_id: "s-bbc".to_string(),
                ..Default::default()
            },
            &voice_mgr,
        )
        .await
        .expect("turn");

    assert_eq!(
        out.action,
        VoiceAction::SendPrompt {
            prompt: "Can you quickly just search BBC and give me the top news article for today, please?"
                .to_string()
        }
    );
    assert!(!out.assistant_speech_text.to_ascii_lowercase().contains("can't browse"));
    assert!(out.assistant_speech_text.to_ascii_lowercase().contains("starting"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wav_encoding_and_speech_sanitization() {
    let pcm = vec![0u8; 320];
    let wav = pcm16_to_wav_bytes(&pcm, 16_000);
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert_eq!(&wav[36..40], b"data");
    assert_eq!(wav.len(), 44 + pcm.len());

    let md = "## Summary\nAdded `voice_mode.rs`.\n```rust\nfn secret_code() {}\n```\nAll **tests** passed.";
    let clean = sanitize_for_speech(md, 200);
    assert!(!clean.contains("secret_code"));
    assert!(!clean.contains("```"));
    assert!(clean.contains("Added voice_mode.rs."));
    assert!(clean.contains("All tests passed."));

    // Markdown links, images, and bare URLs should be spoken cleanly without URLs or brackets.
    let bbc = "The top story on [BBC News UK](https://www.bbc.co.uk/news) right now is: [LIVE: House of Lords to be scrapped says PM](https://www.bbc.co.uk/news/live/12345). See also https://example.com/story and ![thumb](https://img.example.com/a.png).";
    let clean_bbc = sanitize_for_speech(bbc, 240);
    assert!(!clean_bbc.contains("https://"));
    assert!(!clean_bbc.contains('['));
    assert!(!clean_bbc.contains(']'));
    assert!(!clean_bbc.contains("thumb"));
    assert!(clean_bbc.contains("The top story on BBC News UK right now is: LIVE: House of Lords to be scrapped says PM."));
}

#[tokio::test]
async fn liquid_audio_backend_sends_wav_and_parses_audio_and_action() {
    let base_url = spawn_mock_http_server(|method, path, body| {
        if method == "GET" && path == "/health" {
            return (200, "application/json", b"{\"status\":\"ok\"}".to_vec());
        }
        if method == "POST" && path == "/v1/chat/completions" {
            let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let has_audio_input = parsed
                .pointer("/messages/1/content/0/type")
                .and_then(|v| v.as_str())
                == Some("input_audio");
            let reply_json = if has_audio_input {
                json!({
                    "transcript": "Add a dark mode toggle",
                    "speech": "Starting your dark mode toggle now.",
                    "action": { "type": "sendPrompt", "prompt": "Add a dark mode toggle" }
                })
                .to_string()
            } else {
                "All done.".to_string()
            };
            let resp = json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": reply_json,
                        "audio": {
                            "data": "UklGRg==",
                            "transcript": "Starting your dark mode toggle now."
                        }
                    }
                }]
            });
            return (200, "application/json", resp.to_string().into_bytes());
        }
        (404, "text/plain", b"not found".to_vec())
    })
    .await;

    let dir = temp_voice_mode_dir("liquid");
    let mgr = VoiceModeManager::new(dir.clone());
    let voice_mgr = VoiceManager::new(dir.clone());

    let mut cfg = mgr.get_config().await;
    cfg.backend_id = BACKEND_ID_LIQUID_AUDIO.to_string();
    cfg.liquid_audio = LiquidAudioConfig {
        managed: false,
        endpoint_url: base_url,
        model: "LFM2.5-Audio-1.5B".to_string(),
        voice: "default".to_string(),
        api_key: None,
        custom_binary_path: None,
    };
    mgr.update_config(cfg).await.expect("update cfg");

    let health = mgr
        .check_active_backend(&voice_mgr)
        .await
        .expect("health");
    assert!(health.ready);

    let pcm_b64 = base64::engine::general_purpose::STANDARD.encode(vec![0u8; 640]);
    let out = mgr
        .process_turn(
            VoiceTurnInput {
                audio_base64: Some(pcm_b64),
                sample_rate: 16_000,
                text: None,
            },
            VoiceSessionContext {
                session_id: "liq-1".to_string(),
                ..Default::default()
            },
            &voice_mgr,
        )
        .await
        .expect("liquid turn");

    assert_eq!(out.backend_id, BACKEND_ID_LIQUID_AUDIO);
    assert_eq!(out.user_transcript.as_deref(), Some("Add a dark mode toggle"));
    assert_eq!(out.assistant_speech_text, "Starting your dark mode toggle now.");
    assert_eq!(out.assistant_audio_base64.as_deref(), Some("UklGRg=="));
    assert_eq!(out.assistant_audio_mime.as_deref(), Some("audio/wav"));
    assert_eq!(
        out.action,
        VoiceAction::SendPrompt {
            prompt: "Add a dark mode toggle".to_string()
        }
    );

    let ann = mgr
        .announce_event(
            VoiceProactiveEvent::TurnCompleted {
                summary_source: "Added the toggle and verified tests.".to_string(),
                failed: false,
            },
            VoiceSessionContext {
                session_id: "liq-1".to_string(),
                ..Default::default()
            },
        )
        .await
        .expect("announce");
    assert_eq!(ann.audio_base64.as_deref(), Some("UklGRg=="));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn openai_compatible_backend_routes_and_calls_optional_tts() {
    let base_url = spawn_mock_http_server(|method, path, _body| {
        if method == "GET" && path == "/v1/models" {
            return (200, "application/json", b"{\"data\":[]}".to_vec());
        }
        if method == "POST" && path == "/v1/chat/completions" {
            let reply_json = json!({
                "speech": "Still running tests on the backend.",
                "action": { "type": "statusSummary" }
            })
            .to_string();
            let resp = json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": reply_json
                    }
                }]
            });
            return (200, "application/json", resp.to_string().into_bytes());
        }
        if method == "POST" && path == "/v1/audio/speech" {
            return (200, "audio/mpeg", b"FAKE_MP3_BYTES".to_vec());
        }
        (404, "text/plain", b"not found".to_vec())
    })
    .await;

    let dir = temp_voice_mode_dir("openai");
    let mgr = VoiceModeManager::new(dir.clone());
    let voice_mgr = VoiceManager::new(dir.clone());

    let mut cfg = mgr.get_config().await;
    cfg.backend_id = BACKEND_ID_OPENAI_COMPATIBLE.to_string();
    cfg.openai_compatible = OpenAiCompatibleVoiceConfig {
        endpoint_url: format!("{}/v1", base_url),
        model: "llama3.2".to_string(),
        api_key: None,
        tts_endpoint_url: Some(format!("{}/v1", base_url)),
        tts_model: Some("tts-1".to_string()),
        tts_voice: Some("alloy".to_string()),
    };
    mgr.update_config(cfg).await.expect("update cfg");

    let out = mgr
        .process_turn(
            VoiceTurnInput {
                audio_base64: None,
                sample_rate: 16_000,
                text: Some("How's it going?".to_string()),
            },
            VoiceSessionContext {
                session_id: "oa-1".to_string(),
                is_running: true,
                ..Default::default()
            },
            &voice_mgr,
        )
        .await
        .expect("openai turn");

    assert_eq!(out.backend_id, BACKEND_ID_OPENAI_COMPATIBLE);
    assert_eq!(out.action, VoiceAction::StatusSummary);
    assert_eq!(out.assistant_speech_text, "Still running tests on the backend.");
    assert_eq!(out.assistant_audio_mime.as_deref(), Some("audio/mpeg"));
    assert!(out.assistant_audio_base64.is_some());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn liquid_audio_detects_missing_mmproj_and_falls_back_to_text() {
    let base_url = spawn_mock_http_server(|method, path, body| {
        if method == "GET" && path == "/health" {
            return (200, "application/json", b"{\"status\":\"ok\"}".to_vec());
        }
        if method == "GET" && path == "/props" {
            return (
                200,
                "application/json",
                b"{\"modalities\":{\"audio\":false,\"vision\":false}}".to_vec(),
            );
        }
        if method == "POST" && path == "/v1/chat/completions" {
            let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let has_audio_input = parsed
                .pointer("/messages/1/content/0/type")
                .and_then(|v| v.as_str())
                == Some("input_audio");
            if has_audio_input {
                return (
                    500,
                    "application/json",
                    b"{\"error\":{\"code\":500,\"message\":\"audio input is not supported - hint: if this is unexpected, you may need to provide the mmproj\",\"type\":\"server_error\"}}".to_vec(),
                );
            }
            let reply_json = json!({
                "speech": "Starting on that via text fallback.",
                "action": { "type": "sendPrompt", "prompt": "Add voice settings" }
            })
            .to_string();
            let resp = json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": reply_json
                    }
                }]
            });
            return (200, "application/json", resp.to_string().into_bytes());
        }
        (404, "text/plain", b"not found".to_vec())
    })
    .await;

    let dir = temp_voice_mode_dir("liquid-mmproj");
    let mgr = VoiceModeManager::new(dir.clone());
    let voice_mgr = VoiceManager::new(dir.clone());

    let mut cfg = mgr.get_config().await;
    cfg.backend_id = BACKEND_ID_LIQUID_AUDIO.to_string();
    cfg.liquid_audio = LiquidAudioConfig {
        managed: false,
        endpoint_url: base_url,
        model: "LFM2.5-Audio-1.5B".to_string(),
        voice: "default".to_string(),
        api_key: None,
        custom_binary_path: None,
    };
    mgr.update_config(cfg).await.expect("update cfg");

    // Health check should flag missing mmproj when /props says modalities.audio == false.
    let health = mgr
        .check_active_backend(&voice_mgr)
        .await
        .expect("health");
    assert!(!health.ready);
    assert!(health.message.contains("mmproj"));

    // When both audio and fallback text are provided and server rejects input_audio, it retries as text.
    let pcm_b64 = base64::engine::general_purpose::STANDARD.encode(vec![0u8; 320]);
    let out = mgr
        .process_turn(
            VoiceTurnInput {
                audio_base64: Some(pcm_b64),
                sample_rate: 16_000,
                text: Some("Add voice settings".to_string()),
            },
            VoiceSessionContext {
                session_id: "liq-fallback".to_string(),
                ..Default::default()
            },
            &voice_mgr,
        )
        .await
        .expect("fallback turn");

    assert_eq!(out.assistant_speech_text, "Starting on that via text fallback.");
    assert_eq!(
        out.action,
        VoiceAction::SendPrompt {
            prompt: "Add voice settings".to_string()
        }
    );

    let _ = std::fs::remove_dir_all(&dir);
}

struct CaptureSink {
    events: std::sync::Mutex<Vec<(String, Value)>>,
}

impl CaptureSink {
    fn new() -> Self {
        Self {
            events: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl EventSink for CaptureSink {
    fn emit(&self, event: &str, payload: Value) {
        if let Ok(mut g) = self.events.lock() {
            g.push((event.to_string(), payload));
        }
    }
}

#[tokio::test]
async fn managed_liquid_audio_downloads_models_emits_progress_and_deletes() {
    let base_url = spawn_mock_http_server(|method, path, _body| {
        if method == "GET" && path.ends_with(".gguf") {
            return (200, "application/octet-stream", b"mock-gguf-payload".to_vec());
        }
        if method == "GET" && path.ends_with(".zip") {
            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut zip_writer = zip::ZipWriter::new(&mut cursor);
                let options = zip::write::SimpleFileOptions::default();
                zip_writer
                    .start_file("llama-liquid-audio-server", options)
                    .unwrap();
                std::io::Write::write_all(&mut zip_writer, b"mock-runner").unwrap();
                zip_writer.finish().unwrap();
            }
            return (200, "application/zip", cursor.into_inner());
        }
        (404, "text/plain", b"not found".to_vec())
    })
    .await;

    let dir = temp_voice_mode_dir("liquid-managed");
    let mgr = LiquidAudioManager::with_base_url(dir.clone(), base_url);
    let sink = Arc::new(CaptureSink::new());

    let initial = mgr.get_status(None).await;
    assert!(!initial.model_installed);
    assert!(!initial.running);

    let after_dl = mgr
        .download_all(sink.clone(), None)
        .await
        .expect("download models");
    assert!(after_dl.model_installed);
    for spec in LIQUID_AUDIO_MODEL_FILES {
        assert!(mgr.model_dir().join(spec.local_name).is_file());
    }
    let events = sink.events.lock().unwrap().clone();
    assert!(events
        .iter()
        .any(|(name, payload)| name == "liquid-audio-progress"
            && payload.get("status").and_then(|v| v.as_str()) == Some("ready")));

    // Verify zip extraction helper directly.
    let zip_path = dir.join("runner-test.zip");
    {
        let f = std::fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        zw.start_file("sub/llama-liquid-audio-server.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut zw, b"fake-exe").unwrap();
        zw.finish().unwrap();
    }
    extract_runner_zip(&zip_path, &mgr.runner_dir()).expect("extract zip");
    assert!(mgr.resolve_runner_binary(None).is_some());

    let after_del = mgr.delete_files(None).await.expect("delete");
    assert!(!after_del.model_installed);

    let _ = std::fs::remove_dir_all(&dir);
}
