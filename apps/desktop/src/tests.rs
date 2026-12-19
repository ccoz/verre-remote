use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use cpui_test::{Harness, Role, Setup};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use verre_client::ConnectionState;
use verre_proto::{
    rpc::{
        AgentsResult, AppInfo, AuthSession, FilePreviewContent, GitDiffResult, GitFileChange,
        GitStatusResult, ProjectsResult, RpcRequest, RpcResponse, ThreadOpenResult,
        ThreadRawResult, ThreadsListResult, WorkspaceFileResult,
    },
    AgentAuth, AgentCapabilities, AgentInfo, AgentKind, AuthState, ConfigCategory, ConfigChoice,
    ConfigOption, ContentBlock, InteractionRequest, Item, ItemKind, NoticeLevel, PermissionOption,
    PermissionOptionKind, Project, RawDirection, RawEntry, RequestBody, SlashCommand, ThreadSource,
    ThreadStatus, ThreadSummary, ThreadUsage, ToolCall, ToolContent, ToolKind, ToolStatus,
    PROTOCOL_VERSION,
};

use crate::{
    app::VerreRemoteApp,
    hosts::{ConfigStore, HostProfile},
    i18n::{install_translations, translations, LanguagePref},
    markdown::{parse_blocks, Block},
    ui::{
        agent_icons::parse_svg_path,
        composer::{
            is_danger_choice, partition_options, short_limit_label, show_composer,
            unrecognized_slash_command, ComposerAction, ComposerState, ComposerView,
        },
        drawer::{wrap_wire_payload, DrawerTab},
        hosts_dialog::PairFormState,
        timeline::{
            anchored_offset_after_prepend, show_timeline, QuestionDrafts, TimelineAction,
            TimelineScrollState,
        },
    },
};

static LANG_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn fluent_translations_are_complete_and_valid() {
    let issues = translations().check();
    assert!(
        issues.is_empty(),
        "translation check found issues: {issues:#?}"
    );
}

#[test]
fn chinese_locale_renders_localized_ui() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    let dir = tempfile::tempdir().unwrap();
    let mut store = ConfigStore::load_from(dir.path().join("config.json"));
    store.config.language = LanguagePref::ZhCn;
    let app = VerreRemoteApp::new(store, None, None).unwrap();
    let mut harness = Harness::with(Setup::new().size(1200, 780), app);

    assert!(harness.find(Role::Button, "配对远程主机").is_some());
    assert!(harness.find(Role::Button, "设置").is_some());
    harness.click(Role::Button, "配对远程主机");
    harness.frame();
    assert!(harness.find(Role::Button, "配对并连接").is_some());
}

#[test]
fn config_store_persists_and_switches_hosts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let mut store = ConfigStore::load_from(path.clone());
    assert!(store.active_host().is_none());

    store.upsert_host(HostProfile {
        id: "h1".into(),
        name: "workstation".into(),
        url: "https://workstation.tailnet.ts.net:8443".into(),
        session: "0123456789abcdef0123456789abcdef.0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into(),
        device_name: "Laptop".into(),
        manage_host: true,
        last_connected_at: Some(1234),
    });

    let reloaded = ConfigStore::load_from(path);
    assert_eq!(reloaded.config.hosts.len(), 1);
    assert_eq!(
        reloaded.active_host().map(|h| h.name.as_str()),
        Some("workstation")
    );
    assert!(reloaded.active_host().unwrap().manage_host);
}

#[test]
fn pair_form_extracts_code_from_pair_url() {
    let mut form = PairFormState::default();
    form.prefill_input("http://192.168.1.50:47600/#pair=abcd1234");
    assert_eq!(form.address, "http://192.168.1.50:47600");
    assert_eq!(form.code, "abcd1234");
}

#[test]
fn option_slots_keep_fixed_verre_order() {
    let choice = |v: &str| ConfigChoice {
        value: v.into(),
        name: v.into(),
        description: None,
        group: None,
        danger: false,
    };
    let opts = vec![
        ConfigOption {
            id: "mode".into(),
            name: "Mode".into(),
            description: None,
            category: ConfigCategory::Mode,
            current_value: "ask".into(),
            choices: vec![choice("ask")],
        },
        ConfigOption {
            id: "other".into(),
            name: "Other".into(),
            description: None,
            category: ConfigCategory::Other,
            current_value: "x".into(),
            choices: vec![choice("x")],
        },
        ConfigOption {
            id: "model".into(),
            name: "Model".into(),
            description: None,
            category: ConfigCategory::Model,
            current_value: "sonnet".into(),
            choices: vec![choice("sonnet")],
        },
        ConfigOption {
            id: "think".into(),
            name: "Thinking".into(),
            description: None,
            category: ConfigCategory::ThoughtLevel,
            current_value: "medium".into(),
            choices: vec![choice("medium")],
        },
    ];
    let (primary, extra) = partition_options(&opts, None);
    let ordered: Vec<&str> = primary.iter().map(|o| o.id.as_str()).collect();
    let overflow: Vec<&str> = extra.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ordered, vec!["model", "think", "mode"]);
    assert_eq!(overflow, vec!["other"]);
}

#[test]
fn slash_command_detection_flags_unknown_and_accepts_known() {
    let cmds = vec![
        SlashCommand {
            native: Some(true),
            name: "compact".into(),
            description: None,
            input_hint: None,
        },
        SlashCommand {
            native: None,
            name: "review".into(),
            description: None,
            input_hint: None,
        },
    ];
    assert_eq!(unrecognized_slash_command("/compact", &cmds), None);
    assert_eq!(
        unrecognized_slash_command("/Compact", &cmds),
        Some("Compact")
    );
    assert_eq!(unrecognized_slash_command("/REVIEW", &cmds), None);
    assert_eq!(
        unrecognized_slash_command("/unknown arg", &cmds),
        Some("unknown")
    );
    assert_eq!(unrecognized_slash_command("hello /world", &cmds), None);
}

#[test]
fn danger_mode_and_short_rate_limit_labels_match_verre() {
    let mode_opt = ConfigOption {
        id: "mode".into(),
        name: "Mode".into(),
        description: None,
        category: ConfigCategory::Mode,
        current_value: "turbo".into(),
        choices: vec![
            ConfigChoice {
                value: "ask".into(),
                name: "Ask".into(),
                description: None,
                group: None,
                danger: false,
            },
            ConfigChoice {
                value: "turbo".into(),
                name: "Turbo".into(),
                description: None,
                group: None,
                danger: false,
            },
        ],
    };
    assert!(!is_danger_choice(&mode_opt, &mode_opt.choices[0]));
    assert!(is_danger_choice(&mode_opt, &mode_opt.choices[1]));

    let siblings = ["Gemini Models (7d)", "Gemini Models (5h)"];
    assert_eq!(
        short_limit_label("Gemini Models (7d)", &siblings),
        "Gemini 7d"
    );
    assert_eq!(
        short_limit_label("Gemini Models (5h)", &siblings),
        "Gemini 5h"
    );
    assert_eq!(short_limit_label("codex (5h)", &["codex (5h)"]), "5h");
    assert_eq!(short_limit_label("weekly", &["weekly"]), "7d");
}

#[test]
fn scroll_anchoring_preserves_viewport_position_on_prepend() {
    // User scrolled up near the top (offset=120, extent=2000). 2800px of older items prepend
    // above the viewport (new extent=4800, max_offset=4100). Anchor shifts offset to 2920
    // so the previously visible top message stays at the exact same pixel.
    assert_eq!(
        anchored_offset_after_prepend(120.0, 2000.0, 4800.0, 4100.0),
        Some(2920.0)
    );
    // Short initial page (offset=0, extent=400) expands to extent=2400 (max_offset=1700):
    // clamped cleanly to max_offset so newest messages stay visible at the bottom while older
    // history becomes scrollable above.
    assert_eq!(
        anchored_offset_after_prepend(0.0, 400.0, 2400.0, 1700.0),
        Some(1700.0)
    );
    // No content growth -> no offset adjustment.
    assert_eq!(
        anchored_offset_after_prepend(120.0, 2000.0, 2000.0, 1300.0),
        None
    );
}

#[test]
fn markdown_coalesces_cjk_text_and_parses_tables_strikethrough_and_nested_lists() {
    let md = concat!(
        "已完成本地校验，并自动发布 `v0.0.3` Release（[查看构建进度](https://example.com/run)）。\n\n",
        "| Platform | Format |\n",
        "| --- | --- |\n",
        "| Windows | `.msi` |\n",
        "| macOS | ~~`.zip`~~ `.dmg` |\n\n",
        "- Parent\n",
        "  - Child item"
    );
    let blocks = parse_blocks(md);

    // First block is the paragraph with coalesced CJK prose around code + link
    match &blocks[0] {
        Block::Paragraph(spans) => {
            assert_eq!(spans.len(), 5, "expected coalesced spans: {spans:#?}");
            assert_eq!(spans[0].text, "已完成本地校验，并自动发布 ");
            assert!(spans[1].code && spans[1].text == "v0.0.3");
            assert_eq!(spans[2].text, " Release（");
            assert_eq!(spans[3].text, "查看构建进度");
            assert_eq!(spans[3].link.as_deref(), Some("https://example.com/run"));
            assert_eq!(spans[4].text, "）。");
        }
        other => panic!("expected Paragraph, got {other:?}"),
    }

    // Second block is the parsed table with headers and rows (including strikethrough)
    match &blocks[1] {
        Block::Table { headers, rows } => {
            assert_eq!(headers.len(), 2);
            assert_eq!(rows.len(), 2);
            assert!(rows[1][1].iter().any(|s| s.strikethrough && s.code));
        }
        other => panic!("expected Table, got {other:?}"),
    }

    // Nested list preserves depth 0 -> depth 1
    assert!(matches!(&blocks[2], Block::ListItem { depth: 0, .. }));
    assert!(matches!(&blocks[3], Block::ListItem { depth: 1, .. }));
}

#[test]
fn verre_provider_icons_parse_and_decode_cleanly() {
    let p = parse_svg_path(
        "M5 11a7 7 0 0 1 14 0v8.6c0 .9-1.1 1.3-1.7.7L16 19Z",
        (0.0, 0.0, 24.0, 24.0),
        (16.0, 16.0),
    );
    assert!(!p.is_empty());
    let bmp = cpui::Bitmap::from_png(include_bytes!("../assets/antigravity.png"));
    assert!(bmp.is_ok(), "embedded Verre antigravity.png must decode");
}

#[test]
fn composer_enter_sends_and_ctrl_enter_inserts_newline() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    cpui::i18n::set_language("en-US");

    struct TestComposerApp {
        state: ComposerState,
        sent_count: usize,
    }
    impl cpui::App for TestComposerApp {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            let act = show_composer(
                ui,
                ComposerView {
                    state: &mut self.state,
                    agent: None,
                    status: Some(ThreadStatus::Idle),
                    resumable: true,
                    connected: true,
                    options: &[],
                    selected_overrides: None,
                    needs_session_for_options: false,
                    commands: &[],
                    queue: &[],
                    rate_limits: &[],
                    has_cwd: false,
                },
            );
            if matches!(act, Some(ComposerAction::Send)) {
                self.sent_count += 1;
            }
        }
    }

    let app = TestComposerApp {
        state: ComposerState::default(),
        sent_count: 0,
    };
    let mut harness = Harness::with(Setup::new().size(800, 300), app);
    harness.click(Role::MultilineTextInput, "Message the remote agent…");
    harness.frame();
    assert!(harness.app.state.composer_focused);

    harness.type_text("hello");
    harness.frame();
    assert_eq!(harness.app.state.draft, "hello");

    // Ctrl+Enter inserts a newline and does NOT send
    harness.shortcut(cpui::Shortcut::new(cpui::Key::Enter).ctrl());
    harness.frame();
    assert_eq!(harness.app.sent_count, 0);
    assert_eq!(harness.app.state.draft, "hello\n");

    harness.type_text("world");
    harness.frame();
    assert_eq!(harness.app.state.draft, "hello\nworld");

    // Plain Enter sends the message without inserting a trailing newline
    harness.shortcut(cpui::Shortcut::new(cpui::Key::Enter));
    harness.frame();
    assert_eq!(harness.app.sent_count, 1);
    assert_eq!(harness.app.state.draft, "hello\nworld");
}

#[test]
fn headless_ui_shows_welcome_and_opens_pair_dialog() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    cpui::i18n::set_language("en-US");
    let dir = tempfile::tempdir().unwrap();
    let mut store = ConfigStore::load_from(dir.path().join("config.json"));
    store.config.language = LanguagePref::EnUs;
    let app = VerreRemoteApp::new(store, None, None).unwrap();
    let mut harness = Harness::with(Setup::new().size(1200, 780), app);

    assert!(harness.find(Role::Button, "Pair a remote host").is_some());
    harness.click(Role::Button, "Pair a remote host");
    harness.frame();
    let pair_btn = harness
        .find(Role::Button, "Pair & Connect")
        .expect("pair submit button");
    let dialog_el = harness
        .find(Role::Dialog, "Remote Verre Hosts")
        .expect("hosts dialog");
    // Ensure Pair & Connect is completely inside the dialog bounds (no right-edge clipping)
    if let (Some(btn_rect), Some(dlg_rect)) = (pair_btn.node.bounds(), dialog_el.node.bounds()) {
        assert!(
            btn_rect.x1 <= dlg_rect.x1 + 1.0,
            "Pair & Connect button ({btn_rect:?}) overflowed dialog ({dlg_rect:?})"
        );
    }
    // Collapse and expand sidebar
    harness.click(Role::Button, "Close");
    harness.frame();
    harness.click(Role::Button, "Collapse sidebar");
    harness.frame();
    assert!(!harness.app.sidebar_open);
    assert!(harness.find(Role::Button, "Expand sidebar").is_some());
    harness.click(Role::Button, "Expand sidebar");
    harness.frame();
    assert!(harness.app.sidebar_open);
}

#[derive(Default)]
struct MockServerState {
    approved: Mutex<Vec<String>>,
    sent_messages: Mutex<Vec<String>>,
}

async fn spawn_mock_verre_server() -> (String, Arc<MockServerState>) {
    let state = Arc::new(MockServerState::default());
    let router = Router::new()
        .route(
            "/api/health",
            get(|| async { Json(json!({ "ok": true, "version": "0.7.4" })) }),
        )
        .route(
            "/api/auth/pair",
            post(|Json(body): Json<Value>| async move {
                let proposed = body
                    .get("proposedSession")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        "00112233445566778899aabbccddeeff.00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff".into()
                    });
                Json(AuthSession {
                    session: proposed,
                    remote_client: true,
                })
            }),
        )
        .route("/api/ws", get(mock_ws_upgrade))
        .with_state(state.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{addr}"), state)
}

async fn mock_ws_upgrade(
    State(state): State<Arc<MockServerState>>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_mock_ws(socket, state))
}

async fn handle_mock_ws(mut socket: WebSocket, state: Arc<MockServerState>) {
    let thread = ThreadSummary {
        id: "claude:sess-1".into(),
        agent_id: "claude".into(),
        native_id: "sess-1".into(),
        title: "Refactor remote client".into(),
        preview: Some("Let's inspect the architecture".into()),
        cwd: Some("/workspace/demo".into()),
        created_at: Some(1_700_000_000_000),
        updated_at: 1_700_000_100_000,
        source: ThreadSource::Verre,
        origin: None,
        status: ThreadStatus::AwaitingInput,
        live: true,
        resumable: true,
        parent: None,
        child_count: 0,
        model: Some("claude-sonnet".into()),
        archived: false,
        pinned: false,
        internal: false,
        unseen_failure_id: None,
    };

    while let Some(Ok(Message::Text(text))) = socket.recv().await {
        let Ok(req) = serde_json::from_str::<RpcRequest>(&text) else {
            continue;
        };
        let result = match req.method.as_str() {
            "app.hello" => serde_json::to_value(AppInfo {
                version: "0.7.4".into(),
                protocol_version: PROTOCOL_VERSION,
                platform: "linux".into(),
                hostname: "remote-box".into(),
                home_dir: "/home/dev".into(),
                data_dir: "/home/dev/.verre".into(),
                quick_chat_dirs: vec![],
                builtin_agent_ids: vec!["claude".into()],
                manage_host: false,
                remote_client: true,
                index_error: None,
            })
            .unwrap(),
            "agents.list" => serde_json::to_value(AgentsResult {
                agents: vec![AgentInfo {
                    id: "claude".into(),
                    name: "Claude Code".into(),
                    kind: AgentKind::Claude,
                    installed: true,
                    path: Some("/usr/local/bin/claude".into()),
                    version: Some("1.0.0".into()),
                    auth: AgentAuth {
                        state: AuthState::Ok,
                        methods: vec![],
                        account: Some("Pro".into()),
                        provider: None,
                        endpoint: None,
                    },
                    capabilities: AgentCapabilities {
                        image_input: true,
                        mid_turn_input: false,
                        resume: true,
                        list_sessions: true,
                        ..Default::default()
                    },
                    error: None,
                    rate_limits: vec![],
                    rate_limits_updated_at: None,
                    rate_limits_source: None,
                    rate_limits_external: false,
                }],
            })
            .unwrap(),
            "projects.list" => serde_json::to_value(ProjectsResult {
                projects: vec![Project {
                    path: "/workspace/demo".into(),
                    name: "demo".into(),
                    exists: true,
                    pinned: false,
                    hidden: false,
                    added: true,
                    thread_count: 1,
                    last_activity_at: Some(1_700_000_100_000),
                    root_thread_count: 1,
                    last_root_activity_at: Some(1_700_000_100_000),
                }],
            })
            .unwrap(),
            "threads.list" | "threads.active" => serde_json::to_value(ThreadsListResult {
                threads: vec![thread.clone()],
                next_cursor: None,
            })
            .unwrap(),
            "threads.open" => serde_json::to_value(ThreadOpenResult {
                thread: thread.clone(),
                items: vec![
                    Item {
                        id: "i1".into(),
                        ordinal: 1,
                        ts: Some(1_700_000_000_000),
                        turn_id: Some("t1".into()),
                        kind: ItemKind::UserMessage {
                            content: vec![ContentBlock::Text {
                                text: "Check git status".into(),
                            }],
                        },
                    },
                    Item {
                        id: "i2".into(),
                        ordinal: 2,
                        ts: Some(1_700_000_050_000),
                        turn_id: Some("t1".into()),
                        kind: ItemKind::AgentMessage {
                            text: "Here is a **Markdown** reply:\n\n```rust\nfn main() {}\n```"
                                .into(),
                            streaming: false,
                        },
                    },
                    Item {
                        id: "i3".into(),
                        ordinal: 3,
                        ts: Some(1_700_000_060_000),
                        turn_id: Some("t1".into()),
                        kind: ItemKind::Request(InteractionRequest {
                            request_id: "req-1".into(),
                            call_id: None,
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
                        }),
                    },
                ],
                has_more: false,
                seq: 3,
                options: vec![ConfigOption {
                    id: "model".into(),
                    name: "Model".into(),
                    description: None,
                    category: ConfigCategory::Model,
                    current_value: "claude-sonnet".into(),
                    choices: vec![ConfigChoice {
                        value: "claude-sonnet".into(),
                        name: "Claude Sonnet".into(),
                        description: None,
                        group: None,
                        danger: false,
                    }],
                }],
                commands: vec![],
                usage: ThreadUsage::default(),
                queue: vec![],
            })
            .unwrap(),
            "threads.respond" => {
                if let Some(rid) = req.params.get("requestId").and_then(|v| v.as_str()) {
                    state.approved.lock().unwrap().push(rid.to_owned());
                }
                json!({})
            }
            "threads.send" => {
                if let Some(tid) = req.params.get("threadId").and_then(|v| v.as_str()) {
                    state.sent_messages.lock().unwrap().push(tid.to_owned());
                }
                json!({})
            }
            "workspace.gitStatus" => serde_json::to_value(GitStatusResult {
                is_repo: true,
                root: Some("/workspace/demo".into()),
                branch: Some("main".into()),
                dirty: true,
                files: vec![
                    GitFileChange {
                        path: "src/lib.rs".into(),
                        status: "modified".into(),
                        additions: Some(2),
                        deletions: Some(1),
                    },
                    GitFileChange {
                        path: "apps/android/app/src/main/java/dev/verre/remote/ui/components/VeryLongAndroidFileNameForTestingTruncation.kt".into(),
                        status: "untracked".into(),
                        additions: Some(369),
                        deletions: Some(20),
                    },
                ],
            })
            .unwrap(),
            "workspace.gitDiff" => serde_json::to_value(GitDiffResult {
                path: "src/lib.rs".into(),
                old_text: None,
                new_text: None,
                diff: Some("@@ -1,2 +1,3 @@\n-old\n+new\n+line".into()),
                binary: false,
                truncated: false,
            })
            .unwrap(),
            "workspace.file" => serde_json::to_value(WorkspaceFileResult {
                path: "src/lib.rs".into(),
                resolved_path: "/workspace/demo/src/lib.rs".into(),
                size_bytes: 128,
                content: FilePreviewContent::Text {
                    text: "pub fn very_long_function_name_for_horizontal_scroll_check(parameter_one: usize, parameter_two: usize) -> usize { parameter_one + parameter_two }".into(),
                    language: Some("rust".into()),
                    truncated: false,
                },
            })
            .unwrap(),
            "threads.raw" => serde_json::to_value(ThreadRawResult {
                entries: vec![
                    RawEntry {
                        ts: 1_700_000_000_000,
                        direction: RawDirection::Spawn,
                        text: r#"{"args":["acp"],"cwd":"/root/work/code/verre-android/subpath/very/long/directory","env":{},"program":"/root/.local/bin/agy"}"#.into(),
                    },
                    RawEntry {
                        ts: 1_700_000_001_000,
                        direction: RawDirection::Received,
                        text: r#"{"jsonrpc":"2.0","result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true,"audio":true,"embeddedContext":true},"sessionCapabilities":{"resume":{},"close":{},"additionalDirectories":{},"fork":{}},"mcpCapabilities":{"http":true},"auth":{"logout":{}},"_meta":{"antigravity":{"tier":true,"autoReview":true,"turnUsage":true}}}},"id":1}"#.into(),
                    },
                ],
            })
            .unwrap(),
            _ => json!({}),
        };

        let resp = RpcResponse {
            id: req.id,
            result: Some(result),
            error: None,
        };
        let _ = socket
            .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
            .await;
    }
}

#[test]
fn end_to_end_connect_open_thread_approve_and_view_git_diff() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    cpui::i18n::set_language("en-US");
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let (base_url, mock_state) = rt.block_on(spawn_mock_verre_server());

    let dir = tempfile::tempdir().unwrap();
    let mut store = ConfigStore::load_from(dir.path().join("config.json"));
    store.config.language = LanguagePref::EnUs;
    store.upsert_host(HostProfile {
        id: "mock".into(),
        name: "mock-host".into(),
        url: base_url,
        session: "00112233445566778899aabbccddeeff.00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff".into(),
        device_name: "Test Client".into(),
        manage_host: false,
        last_connected_at: None,
    });

    let mut app = VerreRemoteApp::new(store, None, None).unwrap();
    app.connect_active_host();
    let mut harness = Harness::with(Setup::new().size(1280, 820), app);

    // Wait for WS handshake and initial snapshot
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        harness.frame();
        if matches!(harness.app.connection, ConnectionState::Connected { .. })
            && !harness.app.threads.is_empty()
        {
            break;
        }
    }
    assert!(matches!(
        harness.app.connection,
        ConnectionState::Connected { .. }
    ));
    assert_eq!(harness.app.threads.len(), 1);

    // Open thread and wait for timeline
    harness.app.bridge.open_thread("claude:sess-1".into());
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(40));
        harness.frame();
        if harness.app.timelines.contains_key("claude:sess-1") {
            break;
        }
    }
    assert!(harness.app.timelines.contains_key("claude:sess-1"));

    // Approval card button should be visible and clickable
    assert!(harness.find(Role::Button, "Allow once").is_some());
    harness.click(Role::Button, "Allow once");

    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(30));
        if !mock_state.approved.lock().unwrap().is_empty() {
            break;
        }
    }
    assert_eq!(mock_state.approved.lock().unwrap().as_slice(), &["req-1"]);

    // Open Git drawer and verify branch + changed files stay strictly within viewport bounds
    harness.click(Role::Button, "Git");
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(30));
        harness.frame();
        if harness.app.drawer.git_status.is_some() {
            break;
        }
    }
    assert!(harness.app.drawer.open);
    assert_eq!(harness.app.drawer.active_tab(), DrawerTab::Git);
    assert!(harness
        .app
        .drawer
        .git_status
        .as_ref()
        .is_some_and(|r| r.is_ok()));

    // Verify drawer right-edge controls are NOT clipped beyond the 1280px window width even with
    // very long nested file paths
    let close_rect = harness.get(Role::Button, "Close").rect();
    assert!(
        close_rect.x + close_rect.w <= 1280.0,
        "drawer Close button clipped past right edge: {close_rect:?}"
    );
    let drawer_refresh = harness
        .all(Role::Button)
        .into_iter()
        .filter(|e| e.name() == Some("Refresh"))
        .map(|e| e.rect())
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .expect("drawer Refresh button missing");
    assert!(
        drawer_refresh.x > 800.0 && drawer_refresh.x + drawer_refresh.w <= 1280.0,
        "drawer Refresh button clipped past right edge: {drawer_refresh:?}"
    );

    // Clicking the active Git header icon again collapses the drawer
    harness.click(Role::Button, "Git");
    harness.frame();
    assert!(!harness.app.drawer.open);

    // Clicking Files header icon opens File tab, clicking again collapses it
    harness.click(Role::Button, "Files");
    harness.frame();
    assert!(harness.app.drawer.open);
    assert_eq!(harness.app.drawer.active_tab(), DrawerTab::File);
    let file_close = harness.get(Role::Button, "Close").rect();
    assert!(
        file_close.x + file_close.w <= 1280.0,
        "file drawer Close button clipped past right edge: {file_close:?}"
    );
    harness.click(Role::Button, "Files");
    harness.frame();
    assert!(!harness.app.drawer.open);

    // Open Raw log tab with long unbroken JSON payload and confirm zero right-edge clipping
    harness.click(Role::Button, "Git");
    harness.frame();
    harness.app.drawer.open_tab(DrawerTab::Raw);
    harness.app.bridge.load_raw_log("claude:sess-1".into());
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(30));
        harness.frame();
        if harness.app.drawer.raw_entries.is_some() {
            break;
        }
    }
    let raw_close = harness.get(Role::Button, "Close").rect();
    let raw_copy_all = harness.get(Role::Button, "Copy all").rect();
    assert!(
        raw_close.x + raw_close.w <= 1280.0,
        "raw drawer Close button clipped past right edge: {raw_close:?}"
    );
    assert!(
        raw_copy_all.x + raw_copy_all.w <= 1280.0,
        "raw drawer Copy all button clipped past right edge: {raw_copy_all:?}"
    );
}

#[test]
fn wire_payload_wraps_long_unbroken_json_lines() {
    let payload = r#"{"jsonrpc":"2.0","result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true,"audio":true,"embeddedContext":true}}},"id":1}"#;
    let wrapped = wrap_wire_payload(payload, 50);
    assert!(wrapped.lines().count() >= 4);
    for line in wrapped.lines() {
        assert!(
            line.chars().count() <= 50,
            "wrapped line exceeded 50 chars: {line}"
        );
    }
}

#[test]
fn timeline_worklog_expands_steps_and_surfaces_delegated_child_card() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    cpui::i18n::set_language("en-US");

    let parent_thread = ThreadSummary {
        id: "antigravity:parent-1".into(),
        agent_id: "antigravity".into(),
        native_id: "parent-1".into(),
        title: "Audit Android repo".into(),
        preview: None,
        cwd: Some("/workspace/android".into()),
        created_at: Some(1_700_000_000_000),
        updated_at: 1_700_000_060_000,
        source: ThreadSource::Verre,
        origin: None,
        status: ThreadStatus::Idle,
        live: false,
        resumable: true,
        parent: None,
        child_count: 1,
        model: None,
        archived: false,
        pinned: false,
        internal: false,
        unseen_failure_id: None,
    };
    let child_thread = ThreadSummary {
        id: "antigravity:child-1".into(),
        agent_id: "antigravity".into(),
        native_id: "child-1".into(),
        title: "Android Code & Perf Auditor".into(),
        preview: None,
        cwd: Some("/workspace/android".into()),
        created_at: Some(1_700_000_010_000),
        updated_at: 1_700_000_050_000,
        source: ThreadSource::Verre,
        origin: None,
        status: ThreadStatus::Idle,
        live: false,
        resumable: true,
        parent: None,
        child_count: 0,
        model: None,
        archived: false,
        pinned: false,
        internal: false,
        unseen_failure_id: None,
    };
    let agents = vec![AgentInfo {
        id: "antigravity".into(),
        name: "Antigravity".into(),
        kind: AgentKind::Acp,
        installed: true,
        version: Some("1.5.32".into()),
        path: Some("/usr/local/bin/agy".into()),
        auth: AgentAuth {
            state: AuthState::Ok,
            methods: vec![],
            account: None,
            provider: None,
            endpoint: None,
        },
        capabilities: AgentCapabilities::default(),
        error: None,
        rate_limits: vec![],
        rate_limits_updated_at: None,
        rate_limits_source: None,
        rate_limits_external: false,
    }];

    let mut timeline = verre_client::ThreadTimeline::from_open(ThreadOpenResult {
        thread: parent_thread,
        items: vec![
            Item {
                id: "s1".into(),
                ordinal: 1,
                ts: Some(1_700_000_001_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::Reasoning {
                    text: "Codebase audit required to identify performance bottlenecks".into(),
                    streaming: false,
                },
            },
            Item {
                id: "s2".into(),
                ordinal: 2,
                ts: Some(1_700_000_002_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::ToolCall(ToolCall {
                    call_id: "c1".into(),
                    title: "Ran inspect git history".into(),
                    name: Some("run_command".into()),
                    kind: ToolKind::Execute,
                    status: ToolStatus::Completed,
                    locations: vec![],
                    content: vec![ToolContent::Text { text: "ok".into() }],
                    input: None,
                    output: None,
                    child_thread_ids: vec![],
                }),
            },
            Item {
                id: "s3".into(),
                ordinal: 3,
                ts: Some(1_700_000_003_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::ToolCall(ToolCall {
                    call_id: "c2".into(),
                    title: "Updated MainActivity.kt".into(),
                    name: Some("edit_file".into()),
                    kind: ToolKind::Edit,
                    status: ToolStatus::Failed,
                    locations: vec![],
                    content: vec![ToolContent::Diff {
                        path: "MainActivity.kt".into(),
                        old_text: Some("a\nb\n".into()),
                        new_text: Some("a\nc\nd\n".into()),
                        unified: None,
                    }],
                    input: None,
                    output: None,
                    child_thread_ids: vec![],
                }),
            },
            Item {
                id: "s4".into(),
                ordinal: 4,
                ts: Some(1_700_000_004_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::Notice {
                    level: NoticeLevel::Info,
                    text: "Message from Android Code & Perf Auditor (research)".into(),
                    detail: None,
                },
            },
            Item {
                id: "del-1".into(),
                ordinal: 5,
                ts: Some(1_700_000_005_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::ToolCall(ToolCall {
                    call_id: "c3".into(),
                    title: "Started Android Code & Perf Auditor".into(),
                    name: Some("invoke_subagent".into()),
                    kind: ToolKind::Other,
                    status: ToolStatus::Completed,
                    locations: vec![],
                    content: vec![],
                    input: None,
                    output: None,
                    child_thread_ids: vec!["antigravity:child-1".into()],
                }),
            },
            Item {
                id: "ans-1".into(),
                ordinal: 6,
                ts: Some(1_700_000_010_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::AgentMessage {
                    text: "Audit finished.".into(),
                    streaming: false,
                },
            },
        ],
        has_more: false,
        seq: 6,
        options: vec![],
        commands: vec![],
        usage: ThreadUsage::default(),
        queue: vec![],
    });
    // Keep clippy happy on mut binding if needed
    timeline.has_more = false;

    struct TimelineHarness {
        timeline: verre_client::ThreadTimeline,
        threads: Vec<ThreadSummary>,
        agents: Vec<AgentInfo>,
        drafts: QuestionDrafts,
        scroll: TimelineScrollState,
        last_action: Option<TimelineAction>,
    }

    impl cpui::App for TimelineHarness {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            if let Some(a) = show_timeline(
                ui,
                &self.timeline,
                &self.threads,
                &self.agents,
                &mut self.drafts,
                &mut self.scroll,
            ) {
                self.last_action = Some(a);
            }
        }
    }

    let mut drafts = QuestionDrafts::default();
    drafts.expanded_step_groups.insert("s1".into());
    let app = TimelineHarness {
        timeline,
        threads: vec![child_thread],
        agents,
        drafts,
        scroll: TimelineScrollState::default(),
        last_action: None,
    };

    let mut harness = Harness::with(Setup::new().size(900, 720), app);
    harness.frame();

    // Rich step summary + expanded child step labels + delegated child card should all render
    let all_labels: Vec<String> = harness
        .all(Role::Label)
        .into_iter()
        .filter_map(|e| e.name().map(ToOwned::to_owned))
        .collect();
    assert!(
        all_labels
            .iter()
            .any(|l| l.contains("Ran inspect git history")),
        "expected expanded command row, got: {all_labels:?}"
    );
    assert!(
        all_labels
            .iter()
            .any(|l| l.contains("Delegated to Antigravity")),
        "expected delegated child card label, got: {all_labels:?}"
    );
    assert!(
        all_labels
            .iter()
            .any(|l| l.contains("Android Code & Perf Auditor")),
        "expected child thread title on delegated card, got: {all_labels:?}"
    );
    assert!(
        all_labels.iter().any(|l| l.contains("1 failed")),
        "expected failure count in rich WorkLog summary, got: {all_labels:?}"
    );
}
