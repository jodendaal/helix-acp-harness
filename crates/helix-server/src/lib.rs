use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::ws::{Message as WsMessage, WebSocket};
use axum::extract::{Path, Query, State, WebSocketUpgrade};
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures::{SinkExt, StreamExt};
use qrcode::render::{svg, unicode};
use qrcode::QrCode;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

use helix_core::auth::{
    list_paired_devices, revoke_paired_device, verify_device_token, AuthManager,
};
use helix_core::db::Db;
use helix_core::events::EventSink;
use helix_core::service::{self, list_pending_permission_events, AcpSessionManager};

pub struct WsEventSink {
    tx: broadcast::Sender<String>,
}

impl WsEventSink {
    pub fn new(tx: broadcast::Sender<String>) -> Self {
        Self { tx }
    }
}

impl EventSink for WsEventSink {
    fn emit(&self, event: &str, payload: Value) {
        let msg = json!({
            "event": event,
            "payload": payload,
        })
        .to_string();
        let _ = self.tx.send(msg);
    }
}

pub struct ServerState {
    pub db: Db,
    pub acp_manager: Arc<AcpSessionManager>,
    pub auth: Arc<AuthManager>,
    pub events_tx: broadcast::Sender<String>,
    pub event_sink: Arc<dyn EventSink>,
}

impl ServerState {
    pub fn new(db: Db) -> Arc<Self> {
        Self::with_shared(db, Arc::new(AcpSessionManager::default()))
    }

    pub fn with_shared(db: Db, acp_manager: Arc<AcpSessionManager>) -> Arc<Self> {
        let (events_tx, _) = broadcast::channel(512);
        let event_sink: Arc<dyn EventSink> = Arc::new(WsEventSink::new(events_tx.clone()));
        Arc::new(Self {
            db,
            acp_manager,
            auth: Arc::new(AuthManager::default()),
            events_tx,
            event_sink,
        })
    }
}

pub type AssetLookup = Arc<dyn Fn(&str) -> Option<(Vec<u8>, String)> + Send + Sync>;

fn build_api_router(state: Arc<ServerState>) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/auth/pair", post(pair))
        .route("/api/auth/pairing-code", post(create_pairing_code))
        .route("/api/devices", get(get_devices))
        .route("/api/devices/{id}", delete(remove_device))
        .route("/api/rpc/{command}", post(rpc_dispatch))
        .route("/api/events", get(ws_events))
        .with_state(state)
        .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024))
        .layer(CorsLayer::permissive())
}

pub fn build_router(state: Arc<ServerState>, static_dir: Option<PathBuf>) -> Router {
    let api = build_api_router(state);

    if let Some(dir) = static_dir {
        let index = dir.join("index.html");
        api.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)))
    } else {
        api
    }
}

/// Resolve the web UI static assets directory for the standalone `helix-server` binary:
/// 1. Explicit `--static-dir` / `HELIX_STATIC_DIR` when provided and non-empty.
/// 2. Sibling `dist/` directory next to the `helix-server` executable (when `index.html` exists).
/// 3. `./dist/` in the current working directory (when `index.html` exists).
pub fn resolve_static_dir(
    explicit: Option<PathBuf>,
    exe_path: Option<&std::path::Path>,
    cwd: Option<&std::path::Path>,
) -> Option<PathBuf> {
    if let Some(dir) = explicit.filter(|p| !p.as_os_str().is_empty()) {
        return Some(dir);
    }
    if let Some(exe_dir) = exe_path.and_then(|p| p.parent()) {
        let candidate = exe_dir.join("dist");
        if candidate.join("index.html").is_file() {
            return Some(candidate);
        }
    }
    if let Some(cwd_dir) = cwd {
        let candidate = cwd_dir.join("dist");
        if candidate.join("index.html").is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn build_router_with_asset_lookup(state: Arc<ServerState>, asset_lookup: AssetLookup) -> Router {
    build_api_router(state).fallback(move |uri: Uri| {
        let lookup = asset_lookup.clone();
        async move {
            let raw = uri.path().trim_start_matches('/');
            let rel = if raw.is_empty() { "index.html" } else { raw };
            if let Some((bytes, mime)) = lookup(rel) {
                return (StatusCode::OK, [(header::CONTENT_TYPE, mime)], bytes).into_response();
            }
            if !rel.contains('.') {
                if let Some((bytes, mime)) = lookup("index.html") {
                    return (StatusCode::OK, [(header::CONTENT_TYPE, mime)], bytes).into_response();
                }
            }
            StatusCode::NOT_FOUND.into_response()
        }
    })
}

pub async fn start_server_on(
    listener: tokio::net::TcpListener,
    router: Router,
    shutdown_rx: tokio::sync::oneshot::Receiver<()>,
) -> Result<(), String> {
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        })
        .await
        .map_err(|e| e.to_string())
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairRequest {
    code: String,
    device_id: String,
    device_name: String,
}

async fn pair(
    State(state): State<Arc<ServerState>>,
    Json(body): Json<PairRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let res = state
        .auth
        .pair_device(&state.db, &body.code, &body.device_id, &body.device_name)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))))?;

    Ok(Json(json!({
        "token": res.token,
        "deviceId": res.device_id,
        "deviceName": res.device_name,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "version": env!("CARGO_PKG_VERSION"),
    })))
}

async fn require_auth(headers: &HeaderMap, state: &ServerState) -> Result<(), (StatusCode, Json<Value>)> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer ").or_else(|| s.strip_prefix("bearer ")))
        .map(str::trim)
        .unwrap_or("");
    let device_id = headers
        .get("x-helix-device-id")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .unwrap_or("");

    let ok = verify_device_token(&state.db, token, device_id)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))))?;

    if ok {
        Ok(())
    } else {
        Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized: invalid or mismatched device token" })),
        ))
    }
}

pub fn render_qr_unicode(data: &str) -> Result<String, String> {
    let code = QrCode::new(data.as_bytes()).map_err(|e| e.to_string())?;
    Ok(code
        .render::<unicode::Dense1x2>()
        .dark_color(unicode::Dense1x2::Light)
        .light_color(unicode::Dense1x2::Dark)
        .build())
}

pub fn render_qr_svg(data: &str) -> Result<String, String> {
    let code = QrCode::new(data.as_bytes()).map_err(|e| e.to_string())?;
    Ok(code
        .render::<svg::Color>()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PairingCodeRequest {
    base_url: Option<String>,
}

async fn create_pairing_code(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    body: Option<Json<PairingCodeRequest>>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    require_auth(&headers, &state).await?;
    let info = state.auth.generate_pairing_code().await;

    let origin = body
        .and_then(|b| b.0.base_url)
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            headers
                .get("host")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|h| !h.is_empty())
                .map(|h| format!("http://{}", h))
        });

    let pairing_url = origin.map(|base| format!("{}/?pair={}", base, info.code));
    let qr_target = pairing_url.as_deref().unwrap_or(&info.code);
    let qr_svg = render_qr_svg(qr_target).ok();

    Ok(Json(json!({
        "code": info.code,
        "expiresAt": info.expires_at,
        "pairingUrl": pairing_url,
        "qrSvg": qr_svg,
    })))
}

async fn get_devices(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    require_auth(&headers, &state).await?;
    let devices = list_paired_devices(&state.db)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))))?;
    Ok(Json(serde_json::to_value(devices).unwrap()))
}

async fn remove_device(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    require_auth(&headers, &state).await?;
    revoke_paired_device(&state.db, &id)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WsAuthQuery {
    token: String,
    device_id: String,
}

async fn ws_events(
    ws: WebSocketUpgrade,
    Query(query): Query<WsAuthQuery>,
    State(state): State<Arc<ServerState>>,
) -> Response {
    let ok = verify_device_token(&state.db, &query.token, &query.device_id)
        .await
        .unwrap_or(false);
    if !ok {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Unauthorized WebSocket connection" })),
        )
            .into_response();
    }
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

async fn handle_ws(socket: WebSocket, state: Arc<ServerState>) {
    let (mut sender, mut receiver) = socket.split();

    // Replay any currently pending permission requests so reconnecting devices (e.g. phones) can answer them.
    for pending in list_pending_permission_events(&state.acp_manager).await {
        let msg = json!({
            "event": "acp-permission-request",
            "payload": pending,
        })
        .to_string();
        if sender.send(WsMessage::Text(msg.into())).await.is_err() {
            return;
        }
    }

    let mut rx = state.events_tx.subscribe();
    let send_task = tokio::spawn(async move {
        while let Ok(msg) = rx.recv().await {
            if sender.send(WsMessage::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = receiver.next().await {
        if matches!(msg, WsMessage::Close(_)) {
            break;
        }
    }
    send_task.abort();
}

fn str_arg(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(String::from)
        .ok_or_else(|| format!("missing required key {}", key))
}

fn opt_str_arg(args: &Value, key: &str) -> Option<String> {
    args.get(key).and_then(|v| v.as_str()).map(String::from)
}

fn bool_arg(args: &Value, key: &str) -> Result<bool, String> {
    args.get(key)
        .and_then(|v| v.as_bool())
        .ok_or_else(|| format!("missing required boolean key {}", key))
}

fn opt_bool_arg(args: &Value, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("invalid boolean key {}", key)),
    }
}

fn opt_usize_arg(args: &Value, key: &str) -> Result<Option<usize>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("invalid integer key {}", key)),
    }
}

fn i64_arg(args: &Value, key: &str) -> Result<i64, String> {
    args.get(key)
        .and_then(|v| v.as_i64())
        .ok_or_else(|| format!("missing required integer key {}", key))
}

fn f64_arg(args: &Value, key: &str) -> Result<f64, String> {
    args.get(key)
        .and_then(|v| v.as_f64())
        .ok_or_else(|| format!("missing required number key {}", key))
}

fn json_arg<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<T, String> {
    let val = args
        .get(key)
        .ok_or_else(|| format!("missing required key {}", key))?;
    serde_json::from_value(val.clone()).map_err(|e| format!("invalid {}: {}", key, e))
}

fn opt_json_arg<T: serde::de::DeserializeOwned>(
    args: &Value,
    key: &str,
) -> Result<Option<T>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(val) => serde_json::from_value(val.clone())
            .map(Some)
            .map_err(|e| format!("invalid {}: {}", key, e)),
    }
}

async fn rpc_dispatch(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Path(command): Path<String>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    require_auth(&headers, &state).await?;
    let args = body.map(|b| b.0).unwrap_or(Value::Object(Default::default()));

    let res = dispatch_command(&state, &command, &args).await;
    match res {
        Ok(val) => Ok(Json(val)),
        Err(err) => Err((StatusCode::BAD_REQUEST, Json(json!({ "error": err })))),
    }
}

async fn dispatch_command(state: &ServerState, command: &str, args: &Value) -> Result<Value, String> {
    let db = &state.db;
    let acp = &state.acp_manager;
    let sink = Some(state.event_sink.clone());

    match command {
        "create_project" => {
            let res = service::create_project(
                db,
                str_arg(args, "name")?,
                str_arg(args, "description")?,
                str_arg(args, "instructions")?,
                str_arg(args, "workingDir")?,
                opt_str_arg(args, "defaultAgentConnectionId"),
                opt_str_arg(args, "defaultConfigOptions"),
                opt_str_arg(args, "permissionPolicy"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_projects" => {
            let res = service::list_projects(db).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_project" => {
            let res = service::get_project(db, str_arg(args, "id")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_project" => {
            let res = service::update_project(
                db,
                acp,
                str_arg(args, "id")?,
                str_arg(args, "name")?,
                str_arg(args, "description")?,
                str_arg(args, "instructions")?,
                str_arg(args, "workingDir")?,
                opt_str_arg(args, "defaultAgentConnectionId"),
                opt_str_arg(args, "defaultConfigOptions"),
                opt_str_arg(args, "permissionPolicy"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_project" => {
            service::delete_project(db, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        "create_skill" => {
            let res = service::create_skill(
                db,
                str_arg(args, "projectId")?,
                str_arg(args, "name")?,
                str_arg(args, "content")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_skills_for_project" => {
            let res = service::list_skills_for_project(db, str_arg(args, "projectId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_skill" => {
            let res = service::update_skill(
                db,
                str_arg(args, "id")?,
                str_arg(args, "name")?,
                str_arg(args, "content")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_skill" => {
            service::delete_skill(db, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        "create_session" => {
            let res = service::create_session(
                db,
                opt_str_arg(args, "projectId"),
                str_arg(args, "title")?,
                opt_str_arg(args, "agentConnectionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_sessions_for_project" => {
            let res = service::list_sessions_for_project(db, str_arg(args, "projectId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_standalone_sessions" => {
            let res = service::list_standalone_sessions(db).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_session" => {
            let res = service::get_session(db, str_arg(args, "id")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_session_title" => {
            let res =
                service::update_session_title(db, str_arg(args, "id")?, str_arg(args, "title")?)
                    .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_session_agent" => {
            let res = service::update_session_agent(
                db,
                acp,
                str_arg(args, "id")?,
                opt_str_arg(args, "agentConnectionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_session" => {
            service::delete_session(db, acp, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        "create_message" => {
            let attachments: Option<Vec<service::PromptAttachment>> = args
                .get("attachments")
                .filter(|v| !v.is_null())
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()
                .map_err(|e| e.to_string())?;
            let res = service::create_message(
                db,
                str_arg(args, "sessionId")?,
                str_arg(args, "role")?,
                str_arg(args, "content")?,
                attachments,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_messages_for_session" => {
            let res = service::list_messages_for_session(db, str_arg(args, "sessionId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_message" => {
            service::delete_message(db, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        "create_agent_connection" => {
            let res = service::create_agent_connection(
                db,
                str_arg(args, "name")?,
                str_arg(args, "transport")?,
                str_arg(args, "config")?,
                opt_str_arg(args, "defaultConfigOptions"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_agent_connections" => {
            let res = service::list_agent_connections(db).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_agent_connection" => {
            let res = service::get_agent_connection(db, str_arg(args, "id")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_agent_connection" => {
            let res = service::update_agent_connection(
                db,
                acp,
                str_arg(args, "id")?,
                str_arg(args, "name")?,
                str_arg(args, "transport")?,
                str_arg(args, "config")?,
                opt_str_arg(args, "defaultConfigOptions"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_agent_connection" => {
            service::delete_agent_connection(db, acp, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        "set_default_agent_connection" => {
            let res = service::set_default_agent_connection(db, str_arg(args, "id")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "detect_agent_executable" => {
            let res = service::detect_agent_executable(&str_arg(args, "presetId")?);
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "detect_installed_agents" => {
            let res = service::detect_installed_agents(db).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "bulk_create_agent_connections" => {
            let specs_val = args
                .get("agents")
                .cloned()
                .ok_or_else(|| "missing agents".to_string())?;
            let specs: Vec<helix_core::acp::discovery::BulkAgentSpec> =
                serde_json::from_value(specs_val).map_err(|e| e.to_string())?;
            let res = service::bulk_create_agent_connections(db, specs).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_agent_auth_methods" => {
            let res = service::list_agent_auth_methods(db, str_arg(args, "agentConnectionId")?)
                .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "start_agent_auth" => {
            let res = service::start_agent_auth(
                db,
                acp,
                str_arg(args, "agentConnectionId")?,
                str_arg(args, "methodId")?,
                opt_str_arg(args, "clientMode").unwrap_or_else(|| "remote".to_string()),
                state.event_sink.clone(),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "submit_agent_auth_response" => {
            let payload_val = args
                .get("payload")
                .cloned()
                .ok_or_else(|| "missing payload".to_string())?;
            let payload: helix_core::acp::auth_flow::AuthSubmitPayload =
                serde_json::from_value(payload_val).map_err(|e| e.to_string())?;
            service::submit_agent_auth_response(acp, str_arg(args, "flowId")?, payload).await?;
            Ok(Value::Null)
        }
        "cancel_agent_auth" => {
            service::cancel_agent_auth(acp, str_arg(args, "flowId")?, state.event_sink.clone())
                .await?;
            Ok(Value::Null)
        }
        "test_agent_connection" => {
            let res = service::test_agent_connection(
                db,
                acp,
                str_arg(args, "agentConnectionId")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "check_session_agent_auth" => {
            let res = service::check_session_agent_auth(db, str_arg(args, "sessionId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "session_supports_images" => {
            let res =
                service::session_supports_images(acp, str_arg(args, "sessionId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "probe_agent_config_options" => {
            let res = service::probe_agent_config_options(
                db,
                acp,
                str_arg(args, "agentConnectionId")?,
                opt_str_arg(args, "workingDir"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "check_agent_supports_mcp_http" => {
            let res = service::check_agent_supports_mcp_http(
                db,
                acp,
                str_arg(args, "agentConnectionId")?,
                opt_str_arg(args, "workingDir"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "connect_acp_session" => {
            let res =
                service::connect_acp_session(sink, db, acp, str_arg(args, "sessionId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "set_session_config_option" => {
            let res = service::set_session_config_option(
                sink,
                db,
                acp,
                str_arg(args, "sessionId")?,
                str_arg(args, "configId")?,
                str_arg(args, "value")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_permission_rules" => {
            let res = service::list_permission_rules(db, opt_str_arg(args, "projectId")).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_permission_rule" => {
            service::delete_permission_rule(db, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        "respond_permission" => {
            service::respond_permission(
                db,
                acp,
                str_arg(args, "requestId")?,
                opt_str_arg(args, "optionId"),
                opt_str_arg(args, "scope"),
            )
            .await?;
            Ok(Value::Null)
        }
        "cancel_prompt" => {
            service::cancel_prompt(sink, acp, str_arg(args, "sessionId")?).await?;
            Ok(Value::Null)
        }
        "list_session_workspace_files" => {
            let res = service::list_session_workspace_files(
                db,
                str_arg(args, "sessionId")?,
                opt_str_arg(args, "query"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "read_session_workspace_file" => {
            let res = service::read_session_workspace_file(
                db,
                str_arg(args, "sessionId")?,
                str_arg(args, "path")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "read_session_workspace_file_for_download" => {
            let res = service::read_session_workspace_file_for_download(
                db,
                str_arg(args, "sessionId")?,
                str_arg(args, "path")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "send_prompt" => {
            let attachments: Option<Vec<service::PromptAttachment>> = args
                .get("attachments")
                .filter(|v| !v.is_null())
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()
                .map_err(|e| e.to_string())?;
            let session_id = str_arg(args, "sessionId")?;
            let content = str_arg(args, "content")?;
            let db_owned = db.clone();
            let acp_owned = state.acp_manager.clone();
            let handle = tokio::spawn(async move {
                helix_core::teamwork::engine::ensure_teamwork_mcp_attached_for_session(
                    &db_owned,
                    sink.as_ref(),
                    &acp_owned,
                    &session_id,
                )
                .await;
                service::send_prompt(sink, &db_owned, &acp_owned, session_id, content, attachments)
                    .await
            });
            handle
                .await
                .map_err(|e| format!("send_prompt task failed: {}", e))??;
            Ok(Value::Null)
        }
        "get_session_live_state" => {
            let res = service::get_session_live_state(acp, str_arg(args, "sessionId")?).await;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_active_sessions" => {
            let res = service::list_active_sessions(db, acp).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_session_available_commands" => {
            let res =
                service::list_session_available_commands(acp, str_arg(args, "sessionId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_agent_acp_sessions" => {
            let res = service::list_agent_acp_sessions(
                sink,
                db,
                acp,
                str_arg(args, "sessionId")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "import_acp_session" => {
            let res = service::import_acp_session(
                db,
                acp,
                opt_str_arg(args, "projectId"),
                str_arg(args, "agentConnectionId")?,
                str_arg(args, "acpSessionId")?,
                opt_str_arg(args, "title"),
                opt_str_arg(args, "cwd"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "read_subagent_activity" => {
            let res = service::read_subagent_activity(str_arg(args, "conversationId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "read_swarm_members" => {
            let res =
                service::read_swarm_members_for_session(db, str_arg(args, "rootSessionId")?)
                    .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "create_session_worktree" => {
            let res = service::create_session_worktree(
                db,
                acp,
                str_arg(args, "sessionId")?,
                opt_str_arg(args, "branchName"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "commit_session_changes" => {
            let res = service::commit_session_changes(
                db,
                str_arg(args, "sessionId")?,
                str_arg(args, "message")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        // Memory
        "get_memory_config" => {
            let res = service::get_memory_config(db).await;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_memory_config" => {
            let res = service::update_memory_config(db, json_arg(args, "config")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "test_memory_connection" => {
            let res = service::test_memory_connection(db).await;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_hindsight_banks" => {
            let res = service::list_hindsight_banks(
                db,
                opt_str_arg(args, "baseUrl"),
                opt_str_arg(args, "apiKey"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "ensure_hindsight_bank" => {
            let res = service::ensure_hindsight_bank(
                db,
                opt_str_arg(args, "baseUrl"),
                opt_str_arg(args, "apiKey"),
                str_arg(args, "bankId")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_usage_report" => {
            let res = service::get_usage_report(
                db,
                opt_str_arg(args, "timeframe").unwrap_or_else(|| "7d".to_string()),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_session_stats" => {
            let res = service::get_session_stats(db, str_arg(args, "sessionId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_memories" => {
            let res = service::list_memories(
                db,
                json_arg(args, "scope")?,
                opt_str_arg(args, "query"),
                opt_usize_arg(args, "limit")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "retain_memory" => {
            let res = service::retain_memory(
                db,
                json_arg(args, "scope")?,
                str_arg(args, "content")?,
                json_arg(args, "tags")?,
                opt_str_arg(args, "source"),
                opt_bool_arg(args, "pinned")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "recall_memories" => {
            let res = service::recall_memories(
                db,
                json_arg(args, "scope")?,
                str_arg(args, "query")?,
                opt_usize_arg(args, "limit")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "reflect_memories" => {
            let res = service::reflect_memories(
                db,
                json_arg(args, "scope")?,
                str_arg(args, "query")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "set_memory_pinned" => {
            let res = service::set_memory_pinned(
                db,
                str_arg(args, "id")?,
                bool_arg(args, "pinned")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "forget_memory" => {
            service::forget_memory(db, json_arg(args, "scope")?, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        "clear_memories" => {
            let res = service::clear_memories(db, json_arg(args, "scope")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        // MCP servers
        "create_mcp_server" => {
            let res = service::create_mcp_server(
                db,
                str_arg(args, "name")?,
                str_arg(args, "transport")?,
                str_arg(args, "config")?,
                bool_arg(args, "enabledByDefault")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_mcp_servers" => {
            let res = service::list_mcp_servers(db).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_mcp_server" => {
            let res = service::update_mcp_server(
                db,
                str_arg(args, "id")?,
                str_arg(args, "name")?,
                str_arg(args, "transport")?,
                str_arg(args, "config")?,
                bool_arg(args, "enabledByDefault")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_mcp_server" => {
            service::delete_mcp_server(db, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        // Secrets
        "list_secrets" => {
            let res = service::list_secrets(db, &state.acp_manager.secret_store).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "create_secret" => {
            let res = service::create_secret(
                db,
                &state.acp_manager.secret_store,
                str_arg(args, "name")?,
                str_arg(args, "value")?,
                opt_str_arg(args, "description"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "upsert_secret" => {
            let res = service::upsert_secret(
                db,
                &state.acp_manager.secret_store,
                str_arg(args, "name")?,
                str_arg(args, "value")?,
                opt_str_arg(args, "description"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_secret" => {
            let res = service::update_secret(
                db,
                &state.acp_manager.secret_store,
                str_arg(args, "id")?,
                opt_str_arg(args, "name"),
                opt_str_arg(args, "value"),
                opt_str_arg(args, "description"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_secret" => {
            service::delete_secret(db, &state.acp_manager.secret_store, str_arg(args, "id")?)
                .await?;
            Ok(Value::Null)
        }
        "get_secret_store_info" => {
            let res = service::get_secret_store_info(&state.acp_manager.secret_store);
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_project_mcp_servers" => {
            let res = service::update_project_mcp_servers(
                db,
                str_arg(args, "projectId")?,
                json_arg(args, "serverIds")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_project_memory" => {
            let res = service::update_project_memory(
                db,
                str_arg(args, "projectId")?,
                opt_str_arg(args, "memoryProvider"),
                opt_str_arg(args, "memoryBankId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_session_mcp_servers" => {
            let res = service::update_session_mcp_servers(
                db,
                str_arg(args, "sessionId")?,
                opt_json_arg(args, "serverIds")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        // Quick Chat Tool Permissions
        "get_quick_chat_permission_policy" => {
            let res = service::get_quick_chat_permission_policy(db).await;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_quick_chat_permission_policy" => {
            let res =
                service::update_quick_chat_permission_policy(db, str_arg(args, "policy")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        // Terminal / Shell
        "get_terminal_config" => {
            let res = service::get_terminal_config(db).await;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_terminal_config" => {
            let res = service::update_terminal_config(db, json_arg(args, "config")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_available_shells" => {
            let res = service::list_available_shells();
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        // Browser
        "get_browser_config" => {
            let res = service::get_browser_config(db).await;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_browser_config" => {
            let res = service::update_browser_config(db, json_arg(args, "config")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        // App Shell Control
        "get_app_control_config" => {
            let res = service::get_app_control_config(db).await;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_app_control_config" => {
            let res = service::update_app_control_config(db, json_arg(args, "config")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "respond_app_control" => {
            let result = args
                .get("result")
                .filter(|v| !v.is_null())
                .cloned();
            service::respond_app_control(
                acp,
                str_arg(args, "requestId")?,
                bool_arg(args, "ok")?,
                result,
                opt_str_arg(args, "errorCode"),
                opt_str_arg(args, "errorMessage"),
            )
            .await?;
            Ok(Value::Null)
        }
        "detect_browser_executable" => {
            let res = service::detect_browser_executable();
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_get_state" => {
            let res = service::browser_get_state(acp, opt_str_arg(args, "sessionId")).await;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_open" => {
            let res = service::browser_open(
                db,
                acp,
                &state.event_sink,
                str_arg(args, "url")?,
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_back" => {
            let res = service::browser_back(
                db,
                acp,
                &state.event_sink,
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_forward" => {
            let res = service::browser_forward(
                db,
                acp,
                &state.event_sink,
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_reload" => {
            let res = service::browser_reload(
                db,
                acp,
                &state.event_sink,
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_screenshot" => {
            let res = service::browser_screenshot(
                db,
                acp,
                &state.event_sink,
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_scroll" => {
            let res = service::browser_scroll(
                db,
                acp,
                &state.event_sink,
                str_arg(args, "direction")?,
                i64_arg(args, "amount")?,
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_click_at" => {
            let res = service::browser_click_at(
                db,
                acp,
                &state.event_sink,
                f64_arg(args, "xRatio")?,
                f64_arg(args, "yRatio")?,
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_send_key" => {
            let res = service::browser_send_key(
                db,
                acp,
                &state.event_sink,
                str_arg(args, "key")?,
                opt_str_arg(args, "text"),
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_manual_login" => {
            let res = service::browser_manual_login(
                db,
                acp,
                &state.event_sink,
                opt_str_arg(args, "url"),
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "browser_close" => {
            service::browser_close(acp, &state.event_sink, opt_str_arg(args, "sessionId")).await?;
            Ok(Value::Null)
        }
        "browser_pick_element" => {
            let res = service::browser_pick_element(
                db,
                acp,
                &state.event_sink,
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(res)
        }
        "open_file_link"
        | "reveal_session_workspace_file"
        | "open_file_in_default_app"
        | "download_session_workspace_file"
        | "browser_popout_window" => {
            Err("This action is only available in the desktop app".to_string())
        }
        "pick_executable_file" | "pick_directory" => Ok(Value::Null),
        "list_filesystem_entries" => {
            let path = opt_str_arg(args, "path");
            let include_files = args
                .get("includeFiles")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let show_hidden = args
                .get("showHidden")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let res = tokio::task::spawn_blocking(move || {
                helix_core::filesystem::list_filesystem_entries(path, include_files, show_hidden)
            })
            .await
            .map_err(|e| e.to_string())??;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "create_directory" => {
            let parent_path = str_arg(args, "parentPath")?;
            let name = str_arg(args, "name")?;
            let res = tokio::task::spawn_blocking(move || {
                helix_core::filesystem::create_directory(parent_path, name)
            })
            .await
            .map_err(|e| e.to_string())??;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_team_presets" => {
            let res = helix_core::teamwork::list_team_presets(db, opt_str_arg(args, "projectId"))
                .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "create_team_preset" => {
            let input: helix_core::teamwork::TeamPresetInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or(Value::Null))
                    .map_err(|e| e.to_string())?;
            let res = helix_core::teamwork::create_team_preset(db, input).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_team_preset" => {
            let input: helix_core::teamwork::TeamPresetInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or(Value::Null))
                    .map_err(|e| e.to_string())?;
            let res = helix_core::teamwork::update_team_preset(db, str_arg(args, "id")?, input)
                .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_team_preset" => {
            helix_core::teamwork::delete_team_preset(db, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        "generate_team_preset" => {
            let input: helix_core::teamwork::GenerateTeamPresetInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or(Value::Null))
                    .map_err(|e| e.to_string())?;
            let res = helix_core::teamwork::engine::generate_team_preset(
                db,
                &state.acp_manager.secret_store,
                input,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "start_teamwork_run" => {
            let input: helix_core::teamwork::StartTeamworkRunInput =
                serde_json::from_value(args.get("input").cloned().unwrap_or(Value::Null))
                    .map_err(|e| e.to_string())?;
            let res = helix_core::teamwork::engine::start_teamwork_run(
                Some(state.event_sink.clone()),
                db.clone(),
                acp.clone(),
                input,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "refine_teamwork_plan" => {
            let res = helix_core::teamwork::engine::refine_teamwork_plan(
                Some(state.event_sink.clone()),
                db.clone(),
                acp.clone(),
                str_arg(args, "runId")?,
                str_arg(args, "feedback")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_teamwork_runs_for_session" => {
            let res = helix_core::teamwork::list_teamwork_runs_for_session(
                db,
                str_arg(args, "sessionId")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_teamwork_run_snapshot" => {
            let res =
                helix_core::teamwork::get_teamwork_run_snapshot(db, str_arg(args, "runId")?)
                    .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "approve_teamwork_run" => {
            let res = helix_core::teamwork::engine::approve_teamwork_run(
                Some(state.event_sink.clone()),
                db.clone(),
                acp.clone(),
                str_arg(args, "runId")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "cancel_teamwork_run" => {
            let res = helix_core::teamwork::engine::cancel_teamwork_run(
                Some(state.event_sink.clone()),
                db.clone(),
                acp.clone(),
                str_arg(args, "runId")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "upsert_teamwork_task" => {
            let task: helix_core::teamwork::UpsertTeamworkTaskInput =
                serde_json::from_value(args.get("task").cloned().unwrap_or(Value::Null))
                    .map_err(|e| e.to_string())?;
            let res = helix_core::teamwork::upsert_teamwork_tasks(
                db,
                Some(&state.event_sink),
                str_arg(args, "runId")?,
                vec![task],
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_teamwork_task" => {
            let patch: helix_core::teamwork::UpdateTeamworkTaskPatch =
                serde_json::from_value(args.get("patch").cloned().unwrap_or(Value::Null))
                    .map_err(|e| e.to_string())?;
            let res = helix_core::teamwork::update_teamwork_task(
                db,
                Some(&state.event_sink),
                str_arg(args, "taskId")?,
                patch,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_teamwork_task" => {
            helix_core::teamwork::delete_teamwork_task(
                db,
                Some(&state.event_sink),
                str_arg(args, "taskId")?,
            )
            .await?;
            Ok(Value::Null)
        }
        "retry_teamwork_task" => {
            let config_options: Option<std::collections::HashMap<String, String>> = args
                .get("configOptions")
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let res = helix_core::teamwork::engine::retry_teamwork_task(
                Some(state.event_sink.clone()),
                db.clone(),
                acp.clone(),
                str_arg(args, "taskId")?,
                opt_str_arg(args, "assignedRole"),
                opt_str_arg(args, "agentConnectionId"),
                config_options,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_teamwork_run_config" => {
            let max_retries = args.get("maxRetries").and_then(|v| v.as_i64());
            let max_parallel_workers = args.get("maxParallelWorkers").and_then(|v| v.as_i64());
            let res = helix_core::teamwork::engine::update_teamwork_run_config(
                Some(state.event_sink.clone()),
                db.clone(),
                acp.clone(),
                str_arg(args, "runId")?,
                max_retries,
                max_parallel_workers,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "skip_teamwork_task" => {
            let res = helix_core::teamwork::engine::skip_teamwork_task(
                Some(state.event_sink.clone()),
                db.clone(),
                acp.clone(),
                str_arg(args, "taskId")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "add_teamwork_note" => {
            let res = helix_core::teamwork::add_teamwork_note(
                db,
                Some(&state.event_sink),
                str_arg(args, "runId")?,
                opt_str_arg(args, "taskId"),
                "user".to_string(),
                "User".to_string(),
                str_arg(args, "kind")?,
                str_arg(args, "content")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "merge_teamwork_task_worktree" => {
            let res = helix_core::teamwork::engine::merge_teamwork_task_worktree(
                Some(&state.event_sink),
                db,
                str_arg(args, "taskId")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_source_control_configs" => {
            let res = service::list_source_control_configs(db).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "upsert_source_control_config" => {
            let res = service::upsert_source_control_config(
                db,
                acp,
                str_arg(args, "provider")?,
                str_arg(args, "host")?,
                opt_str_arg(args, "authMode").unwrap_or_else(|| "auto".to_string()),
                opt_str_arg(args, "tokenRef").unwrap_or_default(),
                args.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_source_control_config" => {
            service::delete_source_control_config(db, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        "test_source_control_connection" => {
            let res = service::test_source_control_connection(
                db,
                acp,
                str_arg(args, "provider")?,
                str_arg(args, "host")?,
                opt_str_arg(args, "organizationHint"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "detect_project_source_control" => {
            let res = service::detect_project_source_control(db, str_arg(args, "projectId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_project_git_branches" => {
            let res = service::get_project_git_branches(db, str_arg(args, "projectId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_project_source_control" => {
            let res =
                service::get_project_source_control(db, acp, str_arg(args, "projectId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_project_source_control" => {
            let res = service::update_project_source_control(
                db,
                str_arg(args, "projectId")?,
                str_arg(args, "provider")?,
                str_arg(args, "host")?,
                str_arg(args, "repoPath")?,
                str_arg(args, "issueScope")?,
                opt_str_arg(args, "defaultBranch").unwrap_or_else(|| "main".to_string()),
                args.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_project_source_control" => {
            service::delete_project_source_control(db, str_arg(args, "projectId")?).await?;
            Ok(Value::Null)
        }
        "list_pull_requests" => {
            let filter: Option<helix_core::source_control::PullRequestListFilter> = args
                .get("filter")
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let res =
                service::list_pull_requests(db, acp, str_arg(args, "projectId")?, filter).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_pull_request" => {
            let number = args
                .get("number")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing 'number'".to_string())?;
            let res =
                service::get_pull_request(db, acp, str_arg(args, "projectId")?, number).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_pull_request_diff" => {
            let number = args
                .get("number")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing 'number'".to_string())?;
            let res =
                service::get_pull_request_diff(db, acp, str_arg(args, "projectId")?, number)
                    .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "create_pull_request" => {
            let input: helix_core::source_control::CreatePullRequestInput =
                serde_json::from_value(
                    args.get("input")
                        .cloned()
                        .ok_or_else(|| "Missing 'input'".to_string())?,
                )
                .map_err(|e| format!("Invalid PR input: {}", e))?;
            let res = service::create_pull_request(
                db,
                acp,
                str_arg(args, "projectId")?,
                input,
                opt_str_arg(args, "sessionId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "comment_pull_request" => {
            let number = args
                .get("number")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing 'number'".to_string())?;
            let res = service::comment_pull_request(
                db,
                acp,
                str_arg(args, "projectId")?,
                number,
                str_arg(args, "body")?,
                opt_str_arg(args, "threadId"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "review_pull_request" => {
            let number = args
                .get("number")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing 'number'".to_string())?;
            service::review_pull_request(
                db,
                acp,
                str_arg(args, "projectId")?,
                number,
                str_arg(args, "verdict")?,
                opt_str_arg(args, "body"),
            )
            .await?;
            Ok(Value::Null)
        }
        "merge_pull_request" => {
            let number = args
                .get("number")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing 'number'".to_string())?;
            service::merge_pull_request(
                db,
                acp,
                str_arg(args, "projectId")?,
                number,
                opt_str_arg(args, "method"),
                opt_str_arg(args, "commitTitle"),
            )
            .await?;
            Ok(Value::Null)
        }
        "checkout_pull_request_session" => {
            let number = args
                .get("number")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing 'number'".to_string())?;
            let res = service::checkout_pull_request_session(
                db,
                acp,
                str_arg(args, "projectId")?,
                number,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_session_git_branch" => {
            let res = service::get_session_git_branch(db, str_arg(args, "sessionId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "push_session_git_branch" => {
            let res = service::push_session_git_branch(
                db,
                str_arg(args, "sessionId")?,
                opt_str_arg(args, "branch"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_issues" => {
            let filter: Option<helix_core::source_control::IssueListFilter> = args
                .get("filter")
                .and_then(|v| serde_json::from_value(v.clone()).ok());
            let res = service::list_issues(db, acp, str_arg(args, "projectId")?, filter).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_issue" => {
            let res = service::get_issue(
                db,
                acp,
                str_arg(args, "projectId")?,
                str_arg(args, "key")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "create_issue" => {
            let input: helix_core::source_control::CreateIssueInput = serde_json::from_value(
                args.get("input")
                    .cloned()
                    .ok_or_else(|| "Missing 'input'".to_string())?,
            )
            .map_err(|e| format!("Invalid issue input: {}", e))?;
            let res = service::create_issue(db, acp, str_arg(args, "projectId")?, input).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "comment_issue" => {
            let res = service::comment_issue(
                db,
                acp,
                str_arg(args, "projectId")?,
                str_arg(args, "key")?,
                str_arg(args, "body")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_issue_state" => {
            service::update_issue_state(
                db,
                acp,
                str_arg(args, "projectId")?,
                str_arg(args, "key")?,
                str_arg(args, "state")?,
            )
            .await?;
            Ok(Value::Null)
        }
        "start_session_from_issue" => {
            let res = service::start_session_from_issue(
                db,
                acp,
                str_arg(args, "projectId")?,
                str_arg(args, "key")?,
                args.get("createWorktree")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "list_session_source_control_links" => {
            let res =
                service::list_session_source_control_links(db, str_arg(args, "sessionId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "link_session_source_control_item" => {
            let res = service::link_session_source_control_item(
                db,
                str_arg(args, "sessionId")?,
                str_arg(args, "linkType")?,
                str_arg(args, "provider")?,
                str_arg(args, "host")?,
                str_arg(args, "scope")?,
                str_arg(args, "itemKey")?,
                opt_str_arg(args, "title").unwrap_or_default(),
                opt_str_arg(args, "url").unwrap_or_default(),
                opt_str_arg(args, "state").unwrap_or_default(),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "unlink_session_source_control_item" => {
            service::unlink_session_source_control_item(db, str_arg(args, "linkId")?).await?;
            Ok(Value::Null)
        }
        "list_chat_macros" => {
            let res = service::list_chat_macros(db).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "create_chat_macro" => {
            let res = service::create_chat_macro(
                db,
                str_arg(args, "trigger")?,
                opt_str_arg(args, "description").unwrap_or_default(),
                str_arg(args, "template")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_chat_macro" => {
            let res = service::update_chat_macro(
                db,
                str_arg(args, "id")?,
                str_arg(args, "trigger")?,
                opt_str_arg(args, "description").unwrap_or_default(),
                str_arg(args, "template")?,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_chat_macro" => {
            service::delete_chat_macro(db, str_arg(args, "id")?).await?;
            Ok(Value::Null)
        }
        "voice_get_status" => {
            let res = service::voice_get_status(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_download_model" => {
            let res =
                service::voice_download_model(&state.acp_manager, state.event_sink.clone()).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_cancel_download" => {
            let res = service::voice_cancel_download(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_delete_model" => {
            let res = service::voice_delete_model(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_transcribe" => {
            let audio_base64 = str_arg(args, "audioBase64")?;
            let sample_rate = args
                .get("sampleRate")
                .and_then(|v| v.as_u64())
                .map(|v| v as u32)
                .unwrap_or(helix_core::voice::VOICE_SAMPLE_RATE_HZ);
            let res =
                service::voice_transcribe(&state.acp_manager, audio_base64, sample_rate).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_get_config" => {
            let res = service::voice_mode_get_config(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_update_config" => {
            let config: helix_core::voice_mode::VoiceModeConfig = serde_json::from_value(
                args.get("config")
                    .cloned()
                    .ok_or_else(|| "Missing config".to_string())?,
            )
            .map_err(|e| format!("Invalid voice mode config: {}", e))?;
            let res = service::voice_mode_update_config(&state.acp_manager, config).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_list_backends" => {
            let res = service::voice_mode_list_backends(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_check_backend" => {
            let res = service::voice_mode_check_backend(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_process_turn" => {
            let session_id = str_arg(args, "sessionId")?;
            let input: helix_core::voice_mode::VoiceTurnInput = serde_json::from_value(
                args.get("input")
                    .cloned()
                    .ok_or_else(|| "Missing input".to_string())?,
            )
            .map_err(|e| format!("Invalid voice turn input: {}", e))?;
            let pending_questions: Vec<helix_core::voice_mode::VoicePendingQuestion> = args
                .get("pendingQuestions")
                .cloned()
                .map(|v| serde_json::from_value(v).unwrap_or_default())
                .unwrap_or_default();
            let res = service::voice_mode_process_turn(
                db,
                &state.acp_manager,
                session_id,
                input,
                pending_questions,
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_announce" => {
            let session_id = str_arg(args, "sessionId")?;
            let event: helix_core::voice_mode::VoiceProactiveEvent = serde_json::from_value(
                args.get("event")
                    .cloned()
                    .ok_or_else(|| "Missing event".to_string())?,
            )
            .map_err(|e| format!("Invalid voice proactive event: {}", e))?;
            let res =
                service::voice_mode_announce(db, &state.acp_manager, session_id, event).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_reset_conversation" => {
            let session_id = str_arg(args, "sessionId")?;
            service::voice_mode_reset_conversation(&state.acp_manager, session_id).await?;
            Ok(Value::Null)
        }
        "voice_mode_liquid_get_status" => {
            let res = service::voice_mode_liquid_get_status(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_liquid_download" => {
            let res =
                service::voice_mode_liquid_download(&state.acp_manager, state.event_sink.clone())
                    .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_liquid_cancel_download" => {
            let res = service::voice_mode_liquid_cancel_download(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_liquid_start" => {
            let res = service::voice_mode_liquid_start(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_liquid_stop" => {
            let res = service::voice_mode_liquid_stop(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_mode_liquid_delete" => {
            let res = service::voice_mode_liquid_delete(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_tts_get_status" => {
            let res = service::voice_tts_get_status(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_tts_download" => {
            let res =
                service::voice_tts_download(&state.acp_manager, state.event_sink.clone()).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_tts_cancel_download" => {
            let res = service::voice_tts_cancel_download(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_tts_delete" => {
            let res = service::voice_tts_delete(&state.acp_manager).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "voice_tts_synthesize" => {
            let text = str_arg(args, "text")?;
            let voice = args
                .get("voice")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let speed = args
                .get("speed")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32);
            let res = service::voice_tts_synthesize(&state.acp_manager, text, voice, speed).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_project_devin_config" => {
            let res =
                service::get_project_devin_config(db, str_arg(args, "projectId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "update_project_devin_config" => {
            let config: helix_core::acp::devin_api::ProjectDevinConfig = serde_json::from_value(
                args.get("config")
                    .cloned()
                    .ok_or_else(|| "Missing config".to_string())?,
            )
            .map_err(|e| e.to_string())?;
            let res = service::update_project_devin_config(db, config).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "delete_project_devin_config" => {
            service::delete_project_devin_config(db, str_arg(args, "projectId")?).await?;
            Ok(Value::Null)
        }
        "list_devin_org_resources" => {
            let res = service::list_devin_org_resources(
                db,
                acp,
                str_arg(args, "agentConnectionId")?,
                opt_str_arg(args, "orgIdOverride"),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "get_devin_session_status" => {
            let res =
                service::get_devin_session_status(db, acp, str_arg(args, "sessionId")?).await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        "archive_devin_session" => {
            service::archive_devin_session(db, acp, str_arg(args, "sessionId")?).await?;
            Ok(Value::Null)
        }
        "unarchive_devin_session" => {
            service::unarchive_devin_session(db, acp, str_arg(args, "sessionId")?).await?;
            Ok(Value::Null)
        }
        "terminate_devin_session" => {
            service::terminate_devin_session(db, acp, str_arg(args, "sessionId")?).await?;
            Ok(Value::Null)
        }
        "disconnect_session_acp" => {
            service::disconnect_session_acp(acp, str_arg(args, "sessionId")?).await?;
            Ok(Value::Null)
        }
        "sync_devin_session_messages" => {
            let res = service::sync_devin_session_messages(
                db,
                acp,
                str_arg(args, "sessionId")?,
                opt_str_arg(args, "remoteUpdatedAt"),
                args.get("force").and_then(|v| v.as_bool()),
            )
            .await?;
            Ok(serde_json::to_value(res).map_err(|e| e.to_string())?)
        }
        other => Err(format!("Unknown RPC command: {}", other)),
    }
}
