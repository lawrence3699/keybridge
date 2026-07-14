use std::{
    collections::{HashMap, HashSet},
    convert::Infallible,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    extract::State,
    http::{header, HeaderMap, Response, StatusCode},
    response::IntoResponse,
    routing::{get, head, post},
    Json, Router,
};
use bytes::Bytes;
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::{json, Value};
use tokio::{
    net::TcpListener,
    sync::{oneshot, Mutex},
};

use crate::{
    credentials,
    error::Result,
    models::{GatewayStatus, ProviderKind, ProviderProfile},
    storage::ConfigStore,
};

#[derive(Clone)]
struct GatewayAppState {
    store: Arc<ConfigStore>,
    client: Client,
    sessions: Arc<Mutex<HashMap<String, SessionContinuation>>>,
}

#[derive(Clone)]
struct SessionContinuation {
    output_items: Vec<Value>,
    updated_at: Instant,
}

struct GatewayRuntime {
    address: String,
    shutdown: oneshot::Sender<()>,
}

pub struct GatewayManager {
    store: Arc<ConfigStore>,
    runtime: Mutex<Option<GatewayRuntime>>,
}

impl GatewayManager {
    pub fn new(store: Arc<ConfigStore>) -> Self {
        Self {
            store,
            runtime: Mutex::new(None),
        }
    }

    pub async fn start(&self) -> Result<GatewayStatus> {
        let mut runtime = self.runtime.lock().await;
        if let Some(current) = runtime.as_ref() {
            return Ok(self.status_from_address(true, current.address.clone()));
        }

        let config = self.store.snapshot();
        let listener = TcpListener::bind(("127.0.0.1", config.gateway.port)).await?;
        let address = listener.local_addr()?.to_string();
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let state = GatewayAppState {
            store: self.store.clone(),
            client: Client::builder()
                .timeout(Duration::from_secs(300))
                .build()?,
            sessions: Arc::new(Mutex::new(HashMap::new())),
        };
        let app = Router::new()
            .route("/", head(health))
            .route("/health", get(health))
            .route("/v1/messages", post(messages))
            .route("/v1/messages/count_tokens", post(count_tokens))
            .route("/v1/models", get(models))
            .with_state(state);

        tauri::async_runtime::spawn(async move {
            let server = axum::serve(listener, app).with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            });
            if let Err(error) = server.await {
                eprintln!("KeyBridge gateway stopped: {error}");
            }
        });

        *runtime = Some(GatewayRuntime {
            address: address.clone(),
            shutdown: shutdown_tx,
        });
        Ok(self.status_from_address(true, address))
    }

    pub async fn stop(&self) -> GatewayStatus {
        let mut runtime = self.runtime.lock().await;
        if let Some(current) = runtime.take() {
            let _ = current.shutdown.send(());
        }
        let port = self.store.snapshot().gateway.port;
        self.status_from_address(false, format!("127.0.0.1:{port}"))
    }

    pub async fn status(&self) -> GatewayStatus {
        let runtime = self.runtime.lock().await;
        match runtime.as_ref() {
            Some(current) => self.status_from_address(true, current.address.clone()),
            None => {
                let port = self.store.snapshot().gateway.port;
                self.status_from_address(false, format!("127.0.0.1:{port}"))
            }
        }
    }

    fn status_from_address(&self, running: bool, address: String) -> GatewayStatus {
        let config = self.store.snapshot();
        GatewayStatus {
            running,
            address: format!("http://{address}"),
            active_profile_id: config.routes.claude_code,
        }
    }
}

async fn health(State(state): State<GatewayAppState>) -> impl IntoResponse {
    let config = state.store.snapshot();
    Json(json!({
        "ok": true,
        "service": "KeyBridge",
        "activeProfileId": config.routes.claude_code,
    }))
}

async fn messages(
    State(state): State<GatewayAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> std::result::Result<Response<Body>, GatewayHttpError> {
    let (profile, secret) = active_profile_and_secret(&state, &headers)?;
    let session_id = headers
        .get("x-claude-code-session-id")
        .and_then(|value| value.to_str().ok())
        .map(ToString::to_string);
    match profile.kind {
        ProviderKind::Anthropic => {
            proxy_anthropic(&state.client, &profile, &secret, headers, body).await
        }
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => {
            proxy_openai(&state, &profile, &secret, body, session_id).await
        }
    }
}

async fn count_tokens(
    State(state): State<GatewayAppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> std::result::Result<Json<Value>, GatewayHttpError> {
    let _ = active_profile_and_secret(&state, &headers)?;
    let mut characters = extract_text(body.get("system")).chars().count();
    if let Some(messages) = body.get("messages").and_then(Value::as_array) {
        for message in messages {
            characters += extract_text(message.get("content")).chars().count() + 24;
        }
    }
    let input_tokens = ((characters as f64) / 3.5).ceil() as u64;
    Ok(Json(json!({ "input_tokens": input_tokens.max(1) })))
}

async fn models(
    State(state): State<GatewayAppState>,
    headers: HeaderMap,
) -> std::result::Result<Json<Value>, GatewayHttpError> {
    let (profile, _) = active_profile_and_secret(&state, &headers)?;
    Ok(Json(json!({
        "data": [{
            "type": "model",
            "id": profile.model,
            "display_name": profile.label,
            "created_at": profile.created_at.to_rfc3339(),
        }],
        "has_more": false,
        "first_id": profile.model,
        "last_id": profile.model,
    })))
}

fn active_profile_and_secret(
    state: &GatewayAppState,
    headers: &HeaderMap,
) -> std::result::Result<(ProviderProfile, String), GatewayHttpError> {
    let config = state.store.snapshot();
    if !is_authorized(headers, &config.gateway.local_token) {
        return Err(GatewayHttpError::new(
            StatusCode::UNAUTHORIZED,
            "本地网关令牌无效",
        ));
    }
    let profile_id = config.routes.claude_code.ok_or_else(|| {
        GatewayHttpError::new(
            StatusCode::PRECONDITION_FAILED,
            "尚未为 Claude Code 选择 API 配置",
        )
    })?;
    let profile = config
        .profiles
        .into_iter()
        .find(|profile| profile.id == profile_id)
        .ok_or_else(|| GatewayHttpError::new(StatusCode::NOT_FOUND, "选中的 API 配置已不存在"))?;
    let secret = credentials::get(&profile.id).map_err(|_| {
        GatewayHttpError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "无法从系统钥匙串读取 API Key",
        )
    })?;
    Ok((profile, secret))
}

fn is_authorized(headers: &HeaderMap, expected: &str) -> bool {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    let api_key = headers
        .get("x-api-key")
        .and_then(|value| value.to_str().ok());
    bearer == Some(expected) || api_key == Some(expected)
}

async fn proxy_anthropic(
    client: &Client,
    profile: &ProviderProfile,
    secret: &str,
    incoming_headers: HeaderMap,
    body: Value,
) -> std::result::Result<Response<Body>, GatewayHttpError> {
    let url = join_endpoint(&profile.base_url, "/v1/messages");
    let mut request = client
        .post(url)
        .header("x-api-key", secret)
        .header(
            "anthropic-version",
            incoming_headers
                .get("anthropic-version")
                .and_then(|value| value.to_str().ok())
                .unwrap_or("2023-06-01"),
        )
        .json(&body);
    if let Some(beta) = incoming_headers
        .get("anthropic-beta")
        .and_then(|value| value.to_str().ok())
    {
        request = request.header("anthropic-beta", beta);
    }
    let response = request.send().await.map_err(GatewayHttpError::from)?;
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .cloned()
        .unwrap_or_else(|| header::HeaderValue::from_static("application/json"));
    let stream = response.bytes_stream();
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from_stream(stream))
        .map_err(|error| {
            GatewayHttpError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        })
}

async fn proxy_openai(
    state: &GatewayAppState,
    profile: &ProviderProfile,
    secret: &str,
    anthropic_body: Value,
    session_id: Option<String>,
) -> std::result::Result<Response<Body>, GatewayHttpError> {
    let wants_stream = anthropic_body
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let pending = if let Some(session_id) = session_id.as_ref() {
        state
            .sessions
            .lock()
            .await
            .get(session_id)
            .map(|continuation| continuation.output_items.clone())
    } else {
        None
    };
    let (request_body, used_pending) = anthropic_to_openai_request_with_continuation(
        &anthropic_body,
        &profile.model,
        pending.as_deref(),
        wants_stream,
    );
    let url = join_endpoint(&profile.base_url, "/responses");
    let response = state
        .client
        .post(url)
        .bearer_auth(secret)
        .json(&request_body)
        .send()
        .await
        .map_err(GatewayHttpError::from)?;
    let status = response.status();
    if !status.is_success() {
        let payload: Value = response.json().await.map_err(GatewayHttpError::from)?;
        let message = payload
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("OpenAI 兼容接口返回错误");
        return Err(GatewayHttpError::new(status, message));
    }

    if wants_stream {
        let mut upstream = response.bytes_stream();
        let gateway_state = state.clone();
        let stream_session_id = session_id.clone();
        let fallback_model = profile.model.clone();
        let mapped = async_stream::stream! {
            let mut buffer = Vec::new();
            let mut mapper = OpenAiStreamMapper::new(fallback_model);
            let mut saw_terminal_event = false;

            while let Some(chunk) = upstream.next().await {
                match chunk {
                    Ok(chunk) => buffer.extend_from_slice(&chunk),
                    Err(error) => {
                        let event = gateway_error_sse(format!("OpenAI 流式响应中断：{error}"));
                        yield Ok::<Bytes, Infallible>(Bytes::from(event));
                        saw_terminal_event = true;
                        break;
                    }
                }

                while let Some(frame) = take_sse_frame(&mut buffer) {
                    let Some(data) = sse_data(&frame) else {
                        continue;
                    };
                    if data == "[DONE]" {
                        continue;
                    }
                    let payload = match serde_json::from_str::<Value>(&data) {
                        Ok(payload) => payload,
                        Err(_) => continue,
                    };

                    for event in mapper.map_event(&payload) {
                        yield Ok::<Bytes, Infallible>(Bytes::from(event));
                    }

                    if payload.get("type").and_then(Value::as_str) == Some("response.completed") {
                        saw_terminal_event = true;
                        if let Some(session_id) = stream_session_id.as_ref() {
                            update_session_continuation(
                                &gateway_state,
                                session_id,
                                payload
                                    .pointer("/response/output")
                                    .and_then(Value::as_array)
                                    .map(Vec::as_slice),
                                used_pending,
                            )
                            .await;
                        }
                    }
                }
            }

            if !saw_terminal_event {
                for event in mapper.finish_without_completion() {
                    yield Ok::<Bytes, Infallible>(Bytes::from(event));
                }
            }
        };
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .header(header::CACHE_CONTROL, "no-cache")
            .header("x-accel-buffering", "no")
            .body(Body::from_stream(mapped))
            .map_err(|error| {
                GatewayHttpError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
            })
    } else {
        let payload: Value = response.json().await.map_err(GatewayHttpError::from)?;
        if let Some(session_id) = session_id.as_ref() {
            update_session_continuation(
                state,
                session_id,
                payload
                    .get("output")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice),
                used_pending,
            )
            .await;
        }
        let converted = openai_to_anthropic_response(&payload, &profile.model);
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(converted.to_string()))
            .map_err(|error| {
                GatewayHttpError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
            })
    }
}

#[cfg(test)]
fn anthropic_to_openai_request(body: &Value, model: &str) -> Value {
    anthropic_to_openai_request_with_continuation(body, model, None, false).0
}

fn anthropic_to_openai_request_with_continuation(
    body: &Value,
    model: &str,
    pending_output: Option<&[Value]>,
    stream: bool,
) -> (Value, bool) {
    let mut input = Vec::new();
    let pending_call_ids = pending_output
        .unwrap_or_default()
        .iter()
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("function_call"))
        .filter_map(|item| {
            item.get("call_id")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .map(ToString::to_string)
        })
        .collect::<HashSet<_>>();
    let should_use_pending = !pending_call_ids.is_empty()
        && body
            .get("messages")
            .and_then(Value::as_array)
            .is_some_and(|messages| {
                messages.iter().any(|message| {
                    message
                        .get("content")
                        .and_then(Value::as_array)
                        .is_some_and(|blocks| {
                            blocks.iter().any(|block| {
                                block.get("type").and_then(Value::as_str) == Some("tool_result")
                                    && block
                                        .get("tool_use_id")
                                        .and_then(Value::as_str)
                                        .is_some_and(|id| pending_call_ids.contains(id))
                            })
                        })
                })
            });
    let mut inserted_pending = false;

    if let Some(messages) = body.get("messages").and_then(Value::as_array) {
        for message in messages {
            let role = message
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("user");
            let content = message.get("content");
            let mut text_parts = Vec::new();

            if should_use_pending
                && role == "assistant"
                && content.and_then(Value::as_array).is_some_and(|blocks| {
                    blocks.iter().any(|block| {
                        block.get("type").and_then(Value::as_str) == Some("tool_use")
                            && block
                                .get("id")
                                .and_then(Value::as_str)
                                .is_some_and(|id| pending_call_ids.contains(id))
                    })
                })
            {
                continue;
            }

            match content {
                Some(Value::String(text)) => text_parts.push(text.clone()),
                Some(Value::Array(blocks)) => {
                    for block in blocks {
                        match block.get("type").and_then(Value::as_str) {
                            Some("text") => {
                                if let Some(text) = block.get("text").and_then(Value::as_str) {
                                    text_parts.push(text.to_string());
                                }
                            }
                            Some("tool_use") => {
                                input.push(json!({
                                    "type": "function_call",
                                    "call_id": block.get("id").and_then(Value::as_str).unwrap_or("call_keybridge"),
                                    "name": block.get("name").and_then(Value::as_str).unwrap_or("tool"),
                                    "arguments": serde_json::to_string(block.get("input").unwrap_or(&json!({}))).unwrap_or_else(|_| "{}".to_string()),
                                }));
                            }
                            Some("tool_result") => {
                                let call_id = block
                                    .get("tool_use_id")
                                    .and_then(Value::as_str)
                                    .unwrap_or("call_keybridge");
                                if should_use_pending
                                    && !inserted_pending
                                    && pending_call_ids.contains(call_id)
                                {
                                    input
                                        .extend(pending_output.unwrap_or_default().iter().cloned());
                                    inserted_pending = true;
                                }
                                input.push(json!({
                                    "type": "function_call_output",
                                    "call_id": call_id,
                                    "output": extract_text(block.get("content")),
                                }));
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }

            if !text_parts.is_empty() {
                input.push(json!({
                    "role": role,
                    "content": text_parts.join("\n"),
                }));
            }
        }
    }

    let tools = body
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .map(|tool| {
                    json!({
                        "type": "function",
                        "name": tool.get("name").cloned().unwrap_or(Value::String("tool".to_string())),
                        "description": tool.get("description").cloned().unwrap_or(Value::String(String::new())),
                        "parameters": tool.get("input_schema").cloned().unwrap_or_else(|| json!({"type": "object"})),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut request = json!({
        "model": model,
        "input": input,
        "store": false,
        "stream": stream,
        "max_output_tokens": body.get("max_tokens").and_then(Value::as_u64).unwrap_or(4096),
    });
    let object = request.as_object_mut().expect("request is an object");
    let instructions = extract_text(body.get("system"));
    if !instructions.is_empty() {
        object.insert("instructions".to_string(), Value::String(instructions));
    }
    if !tools.is_empty() {
        object.insert("tools".to_string(), Value::Array(tools));
    }
    if let Some(temperature) = body.get("temperature").cloned() {
        object.insert("temperature".to_string(), temperature);
    }
    if let Some(choice) = body.get("tool_choice") {
        let converted = match choice.get("type").and_then(Value::as_str) {
            Some("any") => Value::String("required".to_string()),
            Some("tool") => json!({
                "type": "function",
                "name": choice.get("name").cloned().unwrap_or(Value::String("tool".to_string())),
            }),
            _ => Value::String("auto".to_string()),
        };
        object.insert("tool_choice".to_string(), converted);
    }
    (request, inserted_pending)
}

async fn update_session_continuation(
    state: &GatewayAppState,
    session_id: &str,
    output_items: Option<&[Value]>,
    _used_pending: bool,
) {
    let now = Instant::now();
    let items = output_items.unwrap_or_default();
    let has_function_call = items
        .iter()
        .any(|item| item.get("type").and_then(Value::as_str) == Some("function_call"));
    let mut sessions = state.sessions.lock().await;
    sessions.retain(|_, continuation| {
        now.duration_since(continuation.updated_at) < Duration::from_secs(30 * 60)
    });

    if has_function_call {
        sessions.insert(
            session_id.to_string(),
            SessionContinuation {
                output_items: items.to_vec(),
                updated_at: now,
            },
        );
    } else {
        sessions.remove(session_id);
    }

    if sessions.len() > 64 {
        if let Some(oldest) = sessions
            .iter()
            .min_by_key(|(_, continuation)| continuation.updated_at)
            .map(|(id, _)| id.clone())
        {
            sessions.remove(&oldest);
        }
    }
}

struct OpenAiStreamMapper {
    message_id: String,
    model: String,
    started: bool,
    terminal: bool,
    next_index: usize,
    block_indices: HashMap<String, usize>,
    open_blocks: HashSet<usize>,
    closed_blocks: HashSet<usize>,
    delta_blocks: HashSet<usize>,
    tool_used: bool,
}

impl OpenAiStreamMapper {
    fn new(fallback_model: String) -> Self {
        Self {
            model: fallback_model.clone(),
            message_id: format!("msg_{}", uuid::Uuid::new_v4()),
            started: false,
            terminal: false,
            next_index: 0,
            block_indices: HashMap::new(),
            open_blocks: HashSet::new(),
            closed_blocks: HashSet::new(),
            delta_blocks: HashSet::new(),
            tool_used: false,
        }
    }

    fn map_event(&mut self, payload: &Value) -> Vec<String> {
        let event_type = payload
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mut events = Vec::new();
        match event_type {
            "response.created" | "response.in_progress" => {
                events.extend(self.ensure_message_start(payload.get("response")));
            }
            "response.output_item.added" => {
                events.extend(self.ensure_message_start(payload.get("response")));
                if let Some(item) = payload.get("item") {
                    if item.get("type").and_then(Value::as_str) == Some("function_call") {
                        let output_index = payload
                            .get("output_index")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let start = self.start_tool_block(item, output_index);
                        if !start.is_empty() {
                            events.push(start);
                        }
                    }
                }
            }
            "response.output_text.delta" => {
                events.extend(self.ensure_message_start(None));
                let output_index = payload
                    .get("output_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let content_index = payload
                    .get("content_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let key = format!("text:{output_index}:{content_index}");
                let (index, start) = self.ensure_text_block(key);
                if let Some(start) = start {
                    events.push(start);
                }
                self.delta_blocks.insert(index);
                events.push(sse_event(
                    "content_block_delta",
                    &json!({
                        "type": "content_block_delta",
                        "index": index,
                        "delta": {
                            "type": "text_delta",
                            "text": payload.get("delta").cloned().unwrap_or(Value::String(String::new())),
                        }
                    }),
                ));
            }
            "response.function_call_arguments.delta" => {
                events.extend(self.ensure_message_start(None));
                let (index, start) = self.ensure_tool_from_delta(payload);
                if let Some(start) = start {
                    events.push(start);
                }
                self.delta_blocks.insert(index);
                events.push(sse_event(
                    "content_block_delta",
                    &json!({
                        "type": "content_block_delta",
                        "index": index,
                        "delta": {
                            "type": "input_json_delta",
                            "partial_json": payload.get("delta").cloned().unwrap_or(Value::String(String::new())),
                        }
                    }),
                ));
            }
            "response.output_text.done" => {
                let output_index = payload
                    .get("output_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let content_index = payload
                    .get("content_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let key = format!("text:{output_index}:{content_index}");
                if let Some(index) = self.block_indices.get(&key).copied() {
                    if !self.delta_blocks.contains(&index) {
                        if let Some(text) = payload.get("text").and_then(Value::as_str) {
                            events.push(sse_event(
                                "content_block_delta",
                                &json!({
                                    "type": "content_block_delta",
                                    "index": index,
                                    "delta": {"type": "text_delta", "text": text}
                                }),
                            ));
                        }
                    }
                    if let Some(stop) = self.close_block(index) {
                        events.push(stop);
                    }
                }
            }
            "response.output_item.done" => {
                if let Some(item) = payload.get("item") {
                    let output_index = payload
                        .get("output_index")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    match item.get("type").and_then(Value::as_str) {
                        Some("function_call") => {
                            let (index, start) = self.ensure_tool_block(item, output_index);
                            if let Some(start) = start {
                                events.push(start);
                            }
                            if !self.delta_blocks.contains(&index) {
                                if let Some(arguments) =
                                    item.get("arguments").and_then(Value::as_str)
                                {
                                    events.push(sse_event(
                                        "content_block_delta",
                                        &json!({
                                            "type": "content_block_delta",
                                            "index": index,
                                            "delta": {"type": "input_json_delta", "partial_json": arguments}
                                        }),
                                    ));
                                }
                            }
                            if let Some(stop) = self.close_block(index) {
                                events.push(stop);
                            }
                        }
                        Some("message") => {
                            let prefix = format!("text:{output_index}:");
                            let indices = self
                                .block_indices
                                .iter()
                                .filter(|(key, _)| key.starts_with(&prefix))
                                .map(|(_, index)| *index)
                                .collect::<Vec<_>>();
                            for index in indices {
                                if let Some(stop) = self.close_block(index) {
                                    events.push(stop);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            "response.completed" => {
                events.extend(self.complete(payload.get("response")));
            }
            "response.failed" | "response.incomplete" | "error" => {
                self.terminal = true;
                let message = payload
                    .pointer("/response/error/message")
                    .or_else(|| payload.pointer("/error/message"))
                    .and_then(Value::as_str)
                    .unwrap_or("OpenAI 流式响应失败");
                events.push(gateway_error_sse(message.to_string()));
            }
            _ => {}
        }
        events
    }

    fn ensure_message_start(&mut self, response: Option<&Value>) -> Vec<String> {
        if let Some(response) = response {
            if let Some(id) = response.get("id").and_then(Value::as_str) {
                self.message_id = id.to_string();
            }
            if let Some(model) = response.get("model").and_then(Value::as_str) {
                self.model = model.to_string();
            }
        }
        if self.started {
            return Vec::new();
        }
        self.started = true;
        let input_tokens = response
            .and_then(|response| response.pointer("/usage/input_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        vec![sse_event(
            "message_start",
            &json!({
                "type": "message_start",
                "message": {
                    "id": self.message_id,
                    "type": "message",
                    "role": "assistant",
                    "model": self.model,
                    "content": [],
                    "stop_reason": Value::Null,
                    "stop_sequence": Value::Null,
                    "usage": {"input_tokens": input_tokens, "output_tokens": 0}
                }
            }),
        )]
    }

    fn ensure_text_block(&mut self, key: String) -> (usize, Option<String>) {
        if let Some(index) = self.block_indices.get(&key).copied() {
            return (index, None);
        }
        let index = self.next_index;
        self.next_index += 1;
        self.block_indices.insert(key, index);
        self.open_blocks.insert(index);
        (
            index,
            Some(sse_event(
                "content_block_start",
                &json!({
                    "type": "content_block_start",
                    "index": index,
                    "content_block": {"type": "text", "text": ""}
                }),
            )),
        )
    }

    fn start_tool_block(&mut self, item: &Value, output_index: u64) -> String {
        self.ensure_tool_block(item, output_index)
            .1
            .unwrap_or_default()
    }

    fn ensure_tool_block(&mut self, item: &Value, output_index: u64) -> (usize, Option<String>) {
        let item_id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("item_keybridge");
        let item_key = format!("tool-item:{item_id}");
        if let Some(index) = self.block_indices.get(&item_key).copied() {
            return (index, None);
        }
        let index = self.next_index;
        self.next_index += 1;
        self.tool_used = true;
        self.block_indices.insert(item_key, index);
        self.block_indices
            .insert(format!("tool-output:{output_index}"), index);
        self.open_blocks.insert(index);
        let call_id = item
            .get("call_id")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("call_keybridge");
        let name = item.get("name").and_then(Value::as_str).unwrap_or("tool");
        (
            index,
            Some(sse_event(
                "content_block_start",
                &json!({
                    "type": "content_block_start",
                    "index": index,
                    "content_block": {"type": "tool_use", "id": call_id, "name": name, "input": {}}
                }),
            )),
        )
    }

    fn ensure_tool_from_delta(&mut self, payload: &Value) -> (usize, Option<String>) {
        let item_id = payload
            .get("item_id")
            .and_then(Value::as_str)
            .unwrap_or("item_keybridge");
        let output_index = payload
            .get("output_index")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if let Some(index) = self
            .block_indices
            .get(&format!("tool-item:{item_id}"))
            .or_else(|| {
                self.block_indices
                    .get(&format!("tool-output:{output_index}"))
            })
            .copied()
        {
            return (index, None);
        }
        self.ensure_tool_block(
            &json!({"id": item_id, "call_id": item_id, "name": "tool"}),
            output_index,
        )
    }

    fn close_block(&mut self, index: usize) -> Option<String> {
        if self.closed_blocks.contains(&index) {
            return None;
        }
        self.open_blocks.remove(&index);
        self.closed_blocks.insert(index);
        Some(sse_event(
            "content_block_stop",
            &json!({"type": "content_block_stop", "index": index}),
        ))
    }

    fn complete(&mut self, response: Option<&Value>) -> Vec<String> {
        if self.terminal {
            return Vec::new();
        }
        let mut events = self.ensure_message_start(response);
        let mut open = self.open_blocks.iter().copied().collect::<Vec<_>>();
        open.sort_unstable();
        for index in open {
            if let Some(stop) = self.close_block(index) {
                events.push(stop);
            }
        }
        let output_tokens = response
            .and_then(|response| response.pointer("/usage/output_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        events.push(sse_event(
            "message_delta",
            &json!({
                "type": "message_delta",
                "delta": {
                    "stop_reason": if self.tool_used { "tool_use" } else { "end_turn" },
                    "stop_sequence": Value::Null
                },
                "usage": {"output_tokens": output_tokens}
            }),
        ));
        events.push(sse_event("message_stop", &json!({"type": "message_stop"})));
        self.terminal = true;
        events
    }

    fn finish_without_completion(&mut self) -> Vec<String> {
        if self.terminal {
            return Vec::new();
        }
        self.terminal = true;
        vec![gateway_error_sse(
            "上游流在 response.completed 之前结束".to_string(),
        )]
    }
}

fn take_sse_frame(buffer: &mut Vec<u8>) -> Option<Vec<u8>> {
    let separator = buffer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|position| (position, 4))
        .or_else(|| {
            buffer
                .windows(2)
                .position(|window| window == b"\n\n")
                .map(|position| (position, 2))
        })?;
    let frame = buffer[..separator.0].to_vec();
    buffer.drain(..separator.0 + separator.1);
    Some(frame)
}

fn sse_data(frame: &[u8]) -> Option<String> {
    let frame = String::from_utf8_lossy(frame);
    let data = frame
        .lines()
        .filter_map(|line| line.trim_end_matches('\r').strip_prefix("data:"))
        .map(str::trim_start)
        .collect::<Vec<_>>()
        .join("\n");
    (!data.is_empty()).then_some(data)
}

fn sse_event(event: &str, payload: &Value) -> String {
    let mut output = String::new();
    push_sse(&mut output, event, payload);
    output
}

fn gateway_error_sse(message: String) -> String {
    sse_event(
        "error",
        &json!({
            "type": "error",
            "error": {"type": "api_error", "message": message}
        }),
    )
}

fn openai_to_anthropic_response(response: &Value, fallback_model: &str) -> Value {
    let mut content = Vec::new();
    let mut used_tool = false;
    if let Some(output) = response.get("output").and_then(Value::as_array) {
        for item in output {
            match item.get("type").and_then(Value::as_str) {
                Some("message") => {
                    if let Some(parts) = item.get("content").and_then(Value::as_array) {
                        for part in parts {
                            match part.get("type").and_then(Value::as_str) {
                                Some("output_text") | Some("text") => {
                                    if let Some(text) = part.get("text").and_then(Value::as_str) {
                                        content.push(json!({"type": "text", "text": text}));
                                    }
                                }
                                Some("refusal") => {
                                    if let Some(text) = part.get("refusal").and_then(Value::as_str)
                                    {
                                        content.push(json!({"type": "text", "text": text}));
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Some("function_call") => {
                    used_tool = true;
                    let input = item
                        .get("arguments")
                        .and_then(Value::as_str)
                        .and_then(|arguments| serde_json::from_str::<Value>(arguments).ok())
                        .unwrap_or_else(|| json!({}));
                    content.push(json!({
                        "type": "tool_use",
                        "id": item.get("call_id").or_else(|| item.get("id")).cloned().unwrap_or(Value::String("call_keybridge".to_string())),
                        "name": item.get("name").cloned().unwrap_or(Value::String("tool".to_string())),
                        "input": input,
                    }));
                }
                _ => {}
            }
        }
    }
    if content.is_empty() {
        if let Some(text) = response.get("output_text").and_then(Value::as_str) {
            content.push(json!({"type": "text", "text": text}));
        }
    }

    json!({
        "id": response.get("id").cloned().unwrap_or(Value::String(format!("msg_{}", uuid::Uuid::new_v4()))),
        "type": "message",
        "role": "assistant",
        "model": response.get("model").and_then(Value::as_str).unwrap_or(fallback_model),
        "content": content,
        "stop_reason": if used_tool { "tool_use" } else { "end_turn" },
        "stop_sequence": Value::Null,
        "usage": {
            "input_tokens": response.pointer("/usage/input_tokens").and_then(Value::as_u64).unwrap_or(0),
            "output_tokens": response.pointer("/usage/output_tokens").and_then(Value::as_u64).unwrap_or(0),
        }
    })
}

fn push_sse(target: &mut String, event: &str, payload: &Value) {
    target.push_str("event: ");
    target.push_str(event);
    target.push('\n');
    target.push_str("data: ");
    target.push_str(&payload.to_string());
    target.push_str("\n\n");
}

fn extract_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                if let Some(text) = item.as_str() {
                    return Some(text.to_string());
                }
                item.get("text")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Value::Object(object)) => object
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    }
}

fn join_endpoint(base_url: &str, path: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if base.ends_with("/v1") && path.starts_with("/v1/") {
        format!("{}{}", base, &path[3..])
    } else {
        format!("{base}{path}")
    }
}

struct GatewayHttpError {
    status: StatusCode,
    message: String,
}

impl GatewayHttpError {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl From<reqwest::Error> for GatewayHttpError {
    fn from(error: reqwest::Error) -> Self {
        Self::new(
            StatusCode::BAD_GATEWAY,
            format!("上游接口请求失败：{error}"),
        )
    }
}

impl IntoResponse for GatewayHttpError {
    fn into_response(self) -> axum::response::Response {
        (
            self.status,
            Json(json!({
                "type": "error",
                "error": {
                    "type": "keybridge_error",
                    "message": self.message,
                }
            })),
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_versioned_endpoints_without_duplicate_v1() {
        assert_eq!(
            join_endpoint("https://api.openai.com/v1", "/responses"),
            "https://api.openai.com/v1/responses"
        );
        assert_eq!(
            join_endpoint("https://proxy.example/v1", "/v1/messages"),
            "https://proxy.example/v1/messages"
        );
    }

    #[test]
    fn converts_anthropic_tools_to_responses_tools() {
        let body = json!({
            "messages": [{"role": "user", "content": "List files"}],
            "tools": [{
                "name": "list_files",
                "description": "List files",
                "input_schema": {"type": "object", "properties": {}}
            }]
        });
        let converted = anthropic_to_openai_request(&body, "gpt-test");
        assert_eq!(converted["model"], "gpt-test");
        assert_eq!(converted["tools"][0]["name"], "list_files");
    }

    #[test]
    fn converts_responses_output_to_anthropic_message() {
        let response = json!({
            "id": "resp_1",
            "model": "gpt-test",
            "output": [{
                "type": "message",
                "content": [{"type": "output_text", "text": "Hello"}]
            }],
            "usage": {"input_tokens": 4, "output_tokens": 2}
        });
        let converted = openai_to_anthropic_response(&response, "fallback");
        assert_eq!(converted["content"][0]["text"], "Hello");
        assert_eq!(converted["usage"]["output_tokens"], 2);
    }

    #[test]
    fn preserves_reasoning_items_for_follow_up_tool_results() {
        let pending = vec![
            json!({"type": "reasoning", "id": "rs_1", "summary": []}),
            json!({
                "type": "function_call",
                "id": "fc_1",
                "call_id": "call_1",
                "name": "read_file",
                "arguments": "{\"path\":\"README.md\"}"
            }),
        ];
        let body = json!({
            "messages": [
                {"role": "user", "content": "Read the file"},
                {"role": "assistant", "content": [{
                    "type": "tool_use",
                    "id": "call_1",
                    "name": "read_file",
                    "input": {"path": "README.md"}
                }]},
                {"role": "user", "content": [{
                    "type": "tool_result",
                    "tool_use_id": "call_1",
                    "content": "hello"
                }]}
            ]
        });
        let (converted, used_pending) =
            anthropic_to_openai_request_with_continuation(&body, "gpt-test", Some(&pending), false);
        assert!(used_pending);
        assert_eq!(converted["input"][1]["type"], "reasoning");
        assert_eq!(converted["input"][2]["call_id"], "call_1");
        assert_eq!(converted["input"][3]["type"], "function_call_output");
    }

    #[test]
    fn maps_openai_stream_events_to_anthropic_sse() {
        let mut mapper = OpenAiStreamMapper::new("gpt-test".to_string());
        let created = mapper.map_event(&json!({
            "type": "response.created",
            "response": {"id": "resp_1", "model": "gpt-test"}
        }));
        let delta = mapper.map_event(&json!({
            "type": "response.output_text.delta",
            "output_index": 0,
            "content_index": 0,
            "delta": "hello"
        }));
        let completed = mapper.map_event(&json!({
            "type": "response.completed",
            "response": {"usage": {"output_tokens": 1}, "output": []}
        }));
        assert!(created.join("").contains("message_start"));
        assert!(delta.join("").contains("text_delta"));
        assert!(completed.join("").contains("message_stop"));
    }

    #[test]
    fn parses_crlf_sse_frames_without_corrupting_json() {
        let mut buffer = b"event: response.output_text.delta\r\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}\r\n\r\n"
            .to_vec();
        let frame = take_sse_frame(&mut buffer).expect("frame");
        let data = sse_data(&frame).expect("data");
        assert_eq!(serde_json::from_str::<Value>(&data).unwrap()["delta"], "hi");
        assert!(buffer.is_empty());
    }
}
