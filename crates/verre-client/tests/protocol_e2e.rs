use std::{
    io::Write,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use flate2::{write::GzEncoder, Compression};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::{net::TcpListener, sync::Notify};
use verre_client::{
    encode_pcm16_mono_16khz_wav, encode_wav_base64, new_client_message_id, new_proposed_session,
    ClientError, ClientNotification, ConnectionState, HttpClient, RemoteClient, ServerUrl,
};
use verre_proto::{
    rpc::{
        AppInfo, AuthSession, ErrorCode, HelloParams, RpcRequest, RpcResponse, ServerEvent,
        ThreadOpenResult, ThreadRespondParams, ThreadSendParams, ThreadsListParams,
        ThreadsListResult, VoiceTranscribeParams, VoiceTranscribeResult,
    },
    ContentBlock, InteractionRequest, Item, ItemKind, PermissionOption, PermissionOptionKind,
    RequestBody, RequestResolution, ThreadEvent, ThreadSource, ThreadStatus, ThreadSummary,
    ThreadUsage, PROTOCOL_VERSION,
};

#[derive(Default)]
struct MockState {
    pairing_code: Mutex<Option<String>>,
    paired_session: Mutex<Option<String>>,
    presence_visible: AtomicBool,
    open_calls: AtomicUsize,
    responded_requests: Mutex<Vec<String>>,
    received_sends: Mutex<Vec<(String, Option<String>)>>,
    trigger_gap: AtomicBool,
    presence_notify: Notify,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairBody {
    code: String,
    device_name: String,
    proposed_session: Option<String>,
}

#[derive(Deserialize)]
struct PdfQuery {
    cwd: String,
    path: String,
}

async fn start_mock_server() -> (ServerUrl, Arc<MockState>) {
    let state = Arc::new(MockState {
        pairing_code: Mutex::new(Some("1234abcd".into())),
        ..Default::default()
    });
    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/auth/pair", post(pair))
        .route("/api/auth/session", get(check_session))
        .route("/api/workspace/file", get(pdf_file))
        .route("/api/ws", get(ws_upgrade))
        .with_state(state.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let url = ServerUrl::parse(&format!("http://{addr}")).unwrap();
    (url, state)
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": "0.7.4" }))
}

async fn pair(
    State(state): State<Arc<MockState>>,
    Json(body): Json<PairBody>,
) -> impl IntoResponse {
    if body.device_name.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "message": "empty device" })),
        )
            .into_response();
    }
    // Idempotent recovery when proposed_session already matches paired session.
    if let Some(proposed) = &body.proposed_session {
        if state.paired_session.lock().unwrap().as_deref() == Some(proposed.as_str()) {
            return (
                StatusCode::OK,
                Json(AuthSession {
                    session: proposed.clone(),
                    remote_client: true,
                }),
            )
                .into_response();
        }
    }
    let mut code_guard = state.pairing_code.lock().unwrap();
    if code_guard.as_deref() != Some(body.code.as_str()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "message": "Invalid or expired pairing code" })),
        )
            .into_response();
    }
    *code_guard = None;
    let session = body
        .proposed_session
        .unwrap_or_else(|| new_proposed_session().unwrap());
    *state.paired_session.lock().unwrap() = Some(session.clone());
    (
        StatusCode::OK,
        Json(AuthSession {
            session,
            remote_client: true,
        }),
    )
        .into_response()
}

async fn check_session(
    State(state): State<Arc<MockState>>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let expected = state.paired_session.lock().unwrap().clone();
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    if bearer.is_some() && bearer == expected.as_deref() {
        (
            StatusCode::OK,
            Json(json!({ "authenticated": true, "remoteClient": true })),
        )
            .into_response()
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

async fn pdf_file(
    State(state): State<Arc<MockState>>,
    headers: HeaderMap,
    Query(query): Query<PdfQuery>,
) -> impl IntoResponse {
    let expected = state.paired_session.lock().unwrap().clone();
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    if bearer.is_none() || bearer != expected.as_deref() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if query.cwd.is_empty() || !query.path.ends_with(".pdf") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/pdf")],
        b"%PDF-1.7\n%mock\n".to_vec(),
    )
        .into_response()
}

async fn ws_upgrade(
    State(state): State<Arc<MockState>>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

fn sample_thread(status: ThreadStatus) -> ThreadSummary {
    ThreadSummary {
        id: "claude:sess-1".into(),
        agent_id: "claude".into(),
        native_id: "sess-1".into(),
        title: "Refactor parser".into(),
        preview: Some("Working on parser".into()),
        cwd: Some("/work/demo".into()),
        created_at: Some(1_700_000_000_000),
        updated_at: 1_700_000_001_000,
        source: ThreadSource::Verre,
        origin: None,
        status,
        open_question: false,
        live: true,
        resumable: true,
        parent: None,
        child_count: 0,
        model: Some("claude-sonnet".into()),
        archived: false,
        pinned: false,
        internal: false,
        unseen_failure_id: None,
    }
}

fn gzip_json(value: &impl serde::Serialize) -> Message {
    let json = serde_json::to_vec(value).unwrap();
    let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&json).unwrap();
    Message::Binary(enc.finish().unwrap().into())
}

async fn handle_ws(mut socket: WebSocket, state: Arc<MockState>) {
    let mut authed = false;
    let mut gzip = false;

    while let Some(Ok(Message::Text(text))) = socket.recv().await {
        let req: RpcRequest = serde_json::from_str(&text).unwrap();
        if !authed {
            if req.method != "app.hello" {
                let resp = RpcResponse {
                    id: req.id,
                    result: None,
                    error: Some(verre_proto::rpc::RpcError {
                        code: ErrorCode::Unauthorized,
                        message: "Call app.hello first".into(),
                    }),
                };
                let _ = socket
                    .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                    .await;
                continue;
            }
            let params: HelloParams = serde_json::from_value(req.params).unwrap();
            let expected = state.paired_session.lock().unwrap().clone();
            if params.protocol_version != PROTOCOL_VERSION
                || params.session.as_deref() != expected.as_deref()
            {
                let resp = RpcResponse {
                    id: req.id,
                    result: None,
                    error: Some(verre_proto::rpc::RpcError {
                        code: ErrorCode::Unauthorized,
                        message: "Invalid session".into(),
                    }),
                };
                let _ = socket
                    .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                    .await;
                return;
            }
            authed = true;
            gzip = params
                .compression
                .as_deref()
                .is_some_and(|list| list.iter().any(|c| c == "gzip"));
            let info = AppInfo {
                version: "0.7.4".into(),
                protocol_version: PROTOCOL_VERSION,
                platform: "linux".into(),
                hostname: "devbox".into(),
                home_dir: "/home/dev".into(),
                data_dir: "/home/dev/.verre".into(),
                quick_chat_dirs: vec!["/home/dev/.verre/scratch".into()],
                builtin_agent_ids: vec!["claude".into(), "codex".into()],
                manage_host: false,
                remote_client: true,
                index_error: None,
                self_update: false,
            };
            let resp = RpcResponse {
                id: req.id,
                result: Some(serde_json::to_value(info).unwrap()),
                error: None,
            };
            let _ = socket
                .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                .await;
            continue;
        }

        match req.method.as_str() {
            "app.ping" => {
                let resp = RpcResponse {
                    id: req.id,
                    result: Some(json!({})),
                    error: None,
                };
                let _ = socket
                    .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                    .await;
            }
            "app.presence" => {
                let visible = req
                    .params
                    .get("visible")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                state.presence_visible.store(visible, Ordering::SeqCst);
                state.presence_notify.notify_waiters();
                let resp = RpcResponse {
                    id: req.id,
                    result: Some(json!({})),
                    error: None,
                };
                let _ = socket
                    .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                    .await;
            }
            "threads.list" => {
                let result = ThreadsListResult {
                    threads: vec![sample_thread(ThreadStatus::Running)],
                    next_cursor: None,
                };
                let resp = RpcResponse {
                    id: req.id,
                    result: Some(serde_json::to_value(result).unwrap()),
                    error: None,
                };
                // Test gzip binary frame decoding when negotiated.
                let frame = if gzip {
                    gzip_json(&resp)
                } else {
                    Message::Text(serde_json::to_string(&resp).unwrap().into())
                };
                let _ = socket.send(frame).await;
            }
            "threads.open" => {
                let count = state.open_calls.fetch_add(1, Ordering::SeqCst) + 1;
                let open = ThreadOpenResult {
                    thread: sample_thread(ThreadStatus::Running),
                    items: vec![
                        Item {
                            id: "u1".into(),
                            ordinal: 1,
                            ts: Some(1_700_000_000_000),
                            turn_id: Some("turn-1".into()),
                            kind: ItemKind::UserMessage {
                                content: vec![ContentBlock::Text {
                                    text: "Refactor the parser".into(),
                                }],
                            },
                        },
                        Item {
                            id: "a1".into(),
                            ordinal: 2,
                            ts: Some(1_700_000_000_500),
                            turn_id: Some("turn-1".into()),
                            kind: ItemKind::AgentMessage {
                                text: if count == 1 {
                                    "Starting".into()
                                } else {
                                    "Recovered full answer".into()
                                },
                                streaming: count == 1,
                            },
                        },
                        Item {
                            id: "req1".into(),
                            ordinal: 3,
                            ts: Some(1_700_000_000_600),
                            turn_id: Some("turn-1".into()),
                            kind: ItemKind::Request(InteractionRequest {
                                request_id: "perm-1".into(),
                                call_id: Some("call-1".into()),
                                title: "Run cargo test".into(),
                                detail: Some("cargo test --workspace".into()),
                                body: RequestBody::Permission {
                                    options: vec![PermissionOption {
                                        id: "allow".into(),
                                        label: "Allow once".into(),
                                        kind: PermissionOptionKind::AllowOnce,
                                    }],
                                },
                                resolution: None,
                                blocking: true,
                                expires_at: None,
                            }),
                        },
                    ],
                    has_more: false,
                    seq: if count == 1 { 10 } else { 20 },
                    options: vec![],
                    commands: vec![],
                    usage: ThreadUsage::default(),
                    queue: vec![],
                    side_answers: vec![],
                };
                let resp = RpcResponse {
                    id: req.id,
                    result: Some(serde_json::to_value(open).unwrap()),
                    error: None,
                };
                let _ = socket.send(gzip_json(&resp)).await;

                if count == 1 {
                    let delta = ServerEvent::Thread {
                        thread_id: "claude:sess-1".into(),
                        seq: 11,
                        event: ThreadEvent::TextDelta {
                            item_id: "a1".into(),
                            delta: " refactor...".into(),
                        },
                    };
                    let _ = socket.send(gzip_json(&delta)).await;

                    if state.trigger_gap.load(Ordering::SeqCst) {
                        // Send seq 15 (gap!) so client must automatically re-open.
                        let gap = ServerEvent::Thread {
                            thread_id: "claude:sess-1".into(),
                            seq: 15,
                            event: ThreadEvent::TextDelta {
                                item_id: "a1".into(),
                                delta: " skipped".into(),
                            },
                        };
                        let _ = socket
                            .send(Message::Text(serde_json::to_string(&gap).unwrap().into()))
                            .await;
                    }
                }
            }
            "threads.send" => {
                let params: ThreadSendParams = serde_json::from_value(req.params).unwrap();
                state
                    .received_sends
                    .lock()
                    .unwrap()
                    .push((params.thread_id, params.client_message_id));
                let resp = RpcResponse {
                    id: req.id,
                    result: Some(json!({})),
                    error: None,
                };
                let _ = socket
                    .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                    .await;
            }
            "threads.respond" => {
                let params: ThreadRespondParams = serde_json::from_value(req.params).unwrap();
                state
                    .responded_requests
                    .lock()
                    .unwrap()
                    .push(params.request_id);
                let resp = RpcResponse {
                    id: req.id,
                    result: Some(json!({})),
                    error: None,
                };
                let _ = socket
                    .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                    .await;
            }
            "voice.transcribe" => {
                let params: VoiceTranscribeParams = serde_json::from_value(req.params).unwrap();
                assert!(!params.audio_base64.is_empty());
                let resp = RpcResponse {
                    id: req.id,
                    result: Some(
                        serde_json::to_value(VoiceTranscribeResult {
                            text: "run cargo test".into(),
                            duration_ms: 420,
                        })
                        .unwrap(),
                    ),
                    error: None,
                };
                let _ = socket
                    .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                    .await;
            }
            _ => {
                let resp = RpcResponse {
                    id: req.id,
                    result: Some(json!({})),
                    error: None,
                };
                let _ = socket
                    .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                    .await;
            }
        }
    }
}

#[tokio::test]
async fn end_to_end_pairing_gzip_streaming_gap_recovery_and_voice() {
    let (url, state) = start_mock_server().await;
    let http = HttpClient::new().unwrap();

    // 1. Health check
    let health = http.health(&url).await.unwrap();
    assert!(health.ok);
    assert_eq!(health.version, "0.7.4");

    // 2. Pair with proposed session + verify idempotent retry after code consumption
    let proposed = new_proposed_session().unwrap();
    let paired = http
        .pair(&url, "1234abcd", "Pixel 9 Pro", Some(&proposed))
        .await
        .unwrap();
    assert_eq!(paired.session, proposed);
    assert!(paired.remote_client);

    let recovered = http
        .pair(&url, "1234abcd", "Pixel 9 Pro", Some(&proposed))
        .await
        .unwrap();
    assert_eq!(recovered.session, proposed);

    // 3. Verify HTTP Bearer session check & PDF download
    let check = http.check_session(&url, &paired.session).await.unwrap();
    assert!(check.authenticated);
    let pdf = http
        .fetch_workspace_pdf(&url, &paired.session, "/work/demo", "report.pdf")
        .await
        .unwrap();
    assert!(pdf.starts_with(b"%PDF-"));

    // 4. Connect WebSocket with gzip negotiation
    let client =
        RemoteClient::connect(url.clone(), paired.session.clone(), "verre-android".into()).unwrap();
    let mut rx = client.subscribe();

    // Wait for Connected state
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if matches!(client.connection_state(), ConnectionState::Connected { .. }) {
                break;
            }
            if let Ok(ClientNotification::Connection(ConnectionState::Connected { .. })) =
                rx.recv().await
            {
                break;
            }
        }
    })
    .await
    .unwrap();

    // 5. Presence update reaches server
    client.set_visible(false);
    tokio::time::timeout(Duration::from_secs(3), async {
        while state.presence_visible.load(Ordering::SeqCst) {
            state.presence_notify.notified().await;
        }
    })
    .await
    .unwrap();

    // 6. Gzipped threads.list + threads.open + streaming text_delta + seq gap auto-resync
    state.trigger_gap.store(true, Ordering::SeqCst);
    let list = client
        .threads_list(ThreadsListParams::default())
        .await
        .unwrap();
    assert_eq!(list.threads.len(), 1);

    let _ = client
        .threads_open("claude:sess-1".into(), Some(50))
        .await
        .unwrap();

    // Gap at seq 15 triggers an automatic second threads.open returning "Recovered full answer"
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(tl) = client.timeline_snapshot("claude:sess-1") {
                if tl.seq == 20 {
                    match &tl.items[1].kind {
                        ItemKind::AgentMessage { text, streaming } => {
                            assert_eq!(text, "Recovered full answer");
                            assert!(!streaming);
                        }
                        _ => panic!("expected agent message"),
                    }
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(state.open_calls.load(Ordering::SeqCst), 2);

    // 7. Send with clientMessageId & answer pending permission request
    let msg_id = new_client_message_id().unwrap();
    client
        .threads_send(ThreadSendParams {
            thread_id: "claude:sess-1".into(),
            content: vec![ContentBlock::Text {
                text: "Looks good".into(),
            }],
            client_message_id: Some(msg_id.clone()),
            recover_only: None,
        })
        .await
        .unwrap();
    assert_eq!(
        state.received_sends.lock().unwrap().as_slice(),
        &[("claude:sess-1".to_owned(), Some(msg_id))]
    );

    client
        .threads_respond(ThreadRespondParams {
            thread_id: "claude:sess-1".into(),
            request_id: "perm-1".into(),
            resolution: RequestResolution::Selected {
                option_id: "allow".into(),
            },
        })
        .await
        .unwrap();
    assert_eq!(
        state.responded_requests.lock().unwrap().as_slice(),
        &["perm-1".to_owned()]
    );

    // 8. Voice PCM16 -> WAV -> Base64 -> voice.transcribe
    let wav = encode_pcm16_mono_16khz_wav(&[0, 500, -500, 1200]).unwrap();
    let audio_base64 = encode_wav_base64(&wav).unwrap();
    let transcribed = client
        .voice_transcribe(VoiceTranscribeParams {
            audio_base64,
            language: Some("en".into()),
            context_terms: None,
        })
        .await
        .unwrap();
    assert_eq!(transcribed.text, "run cargo test");

    client.disconnect();
}

#[tokio::test]
async fn unauthorized_session_stops_reconnecting() {
    let (url, _) = start_mock_server().await;
    let http = HttpClient::new().unwrap();
    let check = http.check_session(&url, "bad.token").await;
    assert!(matches!(check, Err(ClientError::Unauthorized(_))));

    let client = RemoteClient::connect(url, "bad.token".into(), "verre-android".into()).unwrap();
    let mut rx = client.subscribe();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if matches!(
                client.connection_state(),
                ConnectionState::Unauthorized { .. }
            ) {
                break;
            }
            if let Ok(ClientNotification::Connection(ConnectionState::Unauthorized { .. })) =
                rx.recv().await
            {
                break;
            }
        }
    })
    .await
    .unwrap();
}
