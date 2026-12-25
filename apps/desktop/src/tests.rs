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
        AgentsResult, AppInfo, AuthSession, BadgeParams, BadgeTone, FilePreviewContent, FsEntry,
        FsListResult, GitDiffResult, GitFileChange, GitStatusResult, ProjectsResult, RpcRequest,
        RpcResponse, Settings, ThreadFindMatch, ThreadOpenResult, ThreadRawResult,
        ThreadSideQuestionResult, ThreadsListResult, WorkspaceFileResult,
    },
    AgentAuth, AgentCapabilities, AgentInfo, AgentKind, AuthState, ConfigCategory, ConfigChoice,
    ConfigOption, ContentBlock, ForkCapabilities, InteractionRequest, Item, ItemKind, NoticeLevel,
    PermissionOption, PermissionOptionKind, Project, RateLimit, RawDirection, RawEntry,
    RequestBody, RequestResolution, SideAnswer, SlashCommand, StopReason, ThreadSource,
    ThreadStatus, ThreadSummary, ThreadUsage, TokenUsage, ToolCall, ToolContent, ToolFileStats,
    ToolKind, ToolStatus, TurnRun, PROTOCOL_VERSION,
};

use crate::{
    app::{compute_badge_state, VerreRemoteApp},
    hosts::{ConfigStore, HostProfile},
    i18n::{install_translations, translations, LanguagePref},
    markdown::{classify_unified_diff_lines, parse_blocks, Block, DiffLineKind},
    ui::{
        agent_icons::parse_svg_path,
        composer::{
            context_meter_stats, filter_limits_for_model, format_tokens, is_danger_choice,
            leaving_slash_command, partition_options, resolve_active_model_text, short_limit_label,
            show_composer, slash_command_query, unrecognized_slash_command, ComposerAction,
            ComposerState, ComposerView, ContextMeterStats,
        },
        drawer::{show_drawer, wrap_wire_payload, DrawerState, DrawerTab},
        history_edit::{
            is_native_fork_turn_id, resolve_message_edit_actions, side_question_of, turn_openers,
            MessageEditAction,
        },
        hosts_dialog::PairFormState,
        subagent::{omitted_body, subagent_activity, subagent_items},
        tilde_path,
        timeline::{
            anchored_offset_after_prepend, compute_turn_meta, format_resume_command,
            format_thread_as_markdown, show_timeline, tool_diff_counts, QuestionDrafts,
            ThreadFindState, TimelineAction, TimelineScrollState,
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
            leaves_thread: None,
        },
        SlashCommand {
            native: None,
            name: "review".into(),
            description: None,
            input_hint: None,
            leaves_thread: None,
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
    // Verre v0.7.8 (TRAE) & v0.7.9 (Rovo) provider marks
    assert!(!parse_svg_path("M8.5 9h7M12 9v6.5", (0.0, 0.0, 24.0, 24.0), (16.0, 16.0)).is_empty());
    assert!(!parse_svg_path(
        "M6 20V4h7a4.5 4.5 0 0 1 0 9H6m6 0 6 7",
        (0.0, 0.0, 24.0, 24.0),
        (16.0, 16.0)
    )
    .is_empty());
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
                    usage: None,
                    rate_limits: &[],
                    active_model: None,
                    has_cwd: false,
                    new_thread: None,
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
                self_update: false,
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
                        side_question: true,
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
                            blocking: true,
                            expires_at: None,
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
                side_answers: vec![],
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
            "threads.sideQuestion" => {
                let q = req
                    .params
                    .get("question")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                serde_json::to_value(ThreadSideQuestionResult {
                    answer: format!("Side answer for **{q}**"),
                })
                .unwrap()
            }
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

    // Side question header toggle opens Side tab (enabled via agent.capabilities.side_question),
    // renders within viewport bounds, and clicking again collapses it.
    harness.click(Role::Button, "Side question");
    harness.frame();
    assert!(harness.app.drawer.open);
    assert_eq!(harness.app.drawer.active_tab(), DrawerTab::Side);
    let side_close = harness.get(Role::Button, "Close").rect();
    assert!(
        side_close.x + side_close.w <= 1280.0,
        "side drawer Close button clipped past right edge: {side_close:?}"
    );
    harness.click(Role::Button, "Side question");
    harness.frame();
    assert!(!harness.app.drawer.open);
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
        open_question: false,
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
        open_question: false,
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
        side_answers: vec![],
    });
    // Keep clippy happy on mut binding if needed
    timeline.has_more = false;

    struct TimelineHarness {
        timeline: verre_client::ThreadTimeline,
        threads: Vec<ThreadSummary>,
        agents: Vec<AgentInfo>,
        drafts: QuestionDrafts,
        scroll: TimelineScrollState,
        find: ThreadFindState,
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
                &mut self.find,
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
        find: ThreadFindState::default(),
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

#[test]
fn history_edit_resolution_matches_verre_v0_7_6_rules() {
    assert!(is_native_fork_turn_id(Some("step-4")));
    assert!(is_native_fork_turn_id(Some("msg-uuid-1")));
    assert!(!is_native_fork_turn_id(None));
    assert!(!is_native_fork_turn_id(Some("")));
    assert!(!is_native_fork_turn_id(Some("   ")));
    assert!(!is_native_fork_turn_id(Some("acp:turn-1")));
    assert!(!is_native_fork_turn_id(Some("replay:u1")));

    let mk_user = |id: &str, ord: u64, turn_id: Option<&str>| Item {
        id: id.into(),
        ordinal: ord,
        ts: Some(1),
        turn_id: turn_id.map(ToOwned::to_owned),
        kind: ItemKind::UserMessage {
            content: vec![ContentBlock::Text { text: "hi".into() }],
        },
    };
    let mk_agent = |id: &str, ord: u64, turn_id: Option<&str>| Item {
        id: id.into(),
        ordinal: ord,
        ts: Some(2),
        turn_id: turn_id.map(ToOwned::to_owned),
        kind: ItemKind::AgentMessage {
            text: "ok".into(),
            streaming: false,
        },
    };
    let mk_end = |id: &str, ord: u64, turn_id: Option<&str>, stop_reason: StopReason| Item {
        id: id.into(),
        ordinal: ord,
        ts: Some(3),
        turn_id: turn_id.map(ToOwned::to_owned),
        kind: ItemKind::TurnEnd {
            stop_reason,
            duration_ms: Some(100),
            usage: None,
            run: TurnRun::default(),
        },
    };
    let mk_notice = |id: &str, ord: u64| Item {
        id: id.into(),
        ordinal: ord,
        ts: Some(1),
        turn_id: None,
        kind: ItemKind::Notice {
            level: NoticeLevel::Info,
            text: "note".into(),
            detail: None,
        },
    };

    // turn_openers keeps only the first user message per turn and guards has_more
    let opener_items = vec![
        mk_user("u1", 1, Some("t1")),
        mk_user("u1b", 2, Some("t1")),
        mk_agent("a1", 3, Some("t1")),
        mk_user("u2", 4, Some("t2")),
    ];
    let openers_all = turn_openers(&opener_items, false);
    assert!(
        openers_all.contains("u1") && openers_all.contains("u2") && !openers_all.contains("u1b")
    );
    let openers_more = turn_openers(&opener_items, true);
    assert!(!openers_more.contains("u1") && openers_more.contains("u2"));

    // Per-turn fork (Antigravity 1.5.28+ / Kiro 3.11+): turn 1 -> NewThread, later turns -> Fork,
    // skipping steer messages, cancelled/error/synthetic turn ends, and missing turn_end.
    let branch_items = vec![
        mk_notice("n0", 1),
        mk_user("u1", 2, Some("turn-0")),
        mk_agent("a1", 3, Some("turn-0")),
        mk_end("e1", 4, Some("step-2"), StopReason::EndTurn),
        mk_user("u2", 5, Some("turn-3")),
        mk_user("u2-steer", 6, Some("turn-3")),
        mk_agent("a2", 7, Some("turn-3")),
        mk_end("e2", 8, Some("step-5"), StopReason::Cancelled),
        mk_user("u3", 9, Some("turn-6")),
        mk_agent("a3", 10, Some("turn-6")),
        mk_end("e3", 11, Some("replay:u3"), StopReason::EndTurn),
        mk_user("u4", 12, Some("turn-7")),
        mk_agent("a4", 13, Some("turn-7")),
        mk_end("e4", 14, Some("step-9"), StopReason::EndTurn),
        mk_user("u5", 15, Some("turn-10")),
    ];
    let actions = resolve_message_edit_actions(&branch_items, false, false, true, None);
    assert_eq!(actions.get("u1"), Some(&MessageEditAction::NewThread));
    assert_eq!(
        actions.get("u2"),
        Some(&MessageEditAction::Fork {
            turn_id: "step-2".into()
        })
    );
    assert!(!actions.contains_key("u2-steer"));
    assert!(!actions.contains_key("u3"));
    assert!(!actions.contains_key("u4"));
    assert_eq!(
        actions.get("u5"),
        Some(&MessageEditAction::Fork {
            turn_id: "step-9".into()
        })
    );

    // When has_more is true, first visible user message is never treated as turn 1
    let paged = vec![
        mk_user("u5", 50, Some("t5")),
        mk_agent("a5", 51, Some("t5")),
        mk_end("e5", 52, Some("step-10"), StopReason::EndTurn),
        mk_user("u6", 53, Some("t6")),
    ];
    let paged_actions = resolve_message_edit_actions(&paged, true, false, true, None);
    assert!(!paged_actions.contains_key("u5"));
    assert_eq!(
        paged_actions.get("u6"),
        Some(&MessageEditAction::Fork {
            turn_id: "step-10".into()
        })
    );

    // Rollback takes precedence when supported
    let rb = resolve_message_edit_actions(&paged, false, true, true, Some("u6"));
    assert_eq!(
        rb.get("u5"),
        Some(&MessageEditAction::Rollback {
            turn_id: "t5".into()
        })
    );
    assert_eq!(
        rb.get("u6"),
        Some(&MessageEditAction::Rollback {
            turn_id: "t6".into()
        })
    );

    // /btw side question parsing
    assert_eq!(
        side_question_of(&[ContentBlock::Text {
            text: "/btw why did this fail?".into()
        }]),
        Some("why did this fail?".into())
    );
    assert_eq!(
        side_question_of(&[ContentBlock::Text {
            text: "  /btw  ".into()
        }]),
        Some(String::new())
    );
    assert_eq!(
        side_question_of(&[ContentBlock::Text {
            text: "/btwnope".into()
        }]),
        None
    );

    // Composer draft restoration reports missing inline image data
    let mut composer = ComposerState::default();
    let all_restored = composer.restore_from_blocks(&[
        ContentBlock::Text {
            text: "Fix build".into(),
        },
        ContentBlock::File {
            path: "src/main.rs".into(),
            name: None,
        },
        ContentBlock::Image {
            mime_type: "image/png".into(),
            data: None,
            uri: Some("file:///tmp/x.png".into()),
        },
    ]);
    assert!(!all_restored);
    assert_eq!(composer.draft, "Fix build");
    assert_eq!(composer.file_mentions, vec!["src/main.rs".to_string()]);
}

#[test]
fn timeline_surfaces_per_turn_fork_and_branch_edit_for_antigravity_v0_7_6() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    cpui::i18n::set_language("en-US");

    let thread = ThreadSummary {
        id: "antigravity:s1".into(),
        agent_id: "antigravity".into(),
        native_id: "s1".into(),
        title: "Per-turn fork demo".into(),
        preview: None,
        cwd: Some("/workspace/app".into()),
        created_at: Some(1_700_000_000_000),
        updated_at: 1_700_000_060_000,
        source: ThreadSource::Verre,
        origin: None,
        status: ThreadStatus::Idle,
        open_question: false,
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
        capabilities: AgentCapabilities {
            resume: true,
            fork: ForkCapabilities {
                whole: true,
                at_turn: true,
            },
            ..Default::default()
        },
        error: None,
        rate_limits: vec![],
        rate_limits_updated_at: None,
        rate_limits_source: None,
        rate_limits_external: false,
    }];

    let timeline = verre_client::ThreadTimeline::from_open(ThreadOpenResult {
        thread,
        items: vec![
            Item {
                id: "u1".into(),
                ordinal: 1,
                ts: Some(1_700_000_001_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::UserMessage {
                    content: vec![ContentBlock::Text {
                        text: "First prompt".into(),
                    }],
                },
            },
            Item {
                id: "a1".into(),
                ordinal: 2,
                ts: Some(1_700_000_002_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::AgentMessage {
                    text: "First answer".into(),
                    streaming: false,
                },
            },
            Item {
                id: "e1".into(),
                ordinal: 3,
                ts: Some(1_700_000_003_000),
                turn_id: Some("step-4".into()),
                kind: ItemKind::TurnEnd {
                    stop_reason: StopReason::EndTurn,
                    duration_ms: Some(2000),
                    usage: None,
                    run: TurnRun::default(),
                },
            },
            Item {
                id: "u2".into(),
                ordinal: 4,
                ts: Some(1_700_000_004_000),
                turn_id: Some("t2".into()),
                kind: ItemKind::UserMessage {
                    content: vec![ContentBlock::Text {
                        text: "Second prompt".into(),
                    }],
                },
            },
        ],
        has_more: false,
        seq: 4,
        options: vec![],
        commands: vec![],
        usage: ThreadUsage::default(),
        queue: vec![],
        side_answers: vec![],
    });

    struct HarnessApp {
        timeline: verre_client::ThreadTimeline,
        agents: Vec<AgentInfo>,
        drafts: QuestionDrafts,
        scroll: TimelineScrollState,
        find: ThreadFindState,
        last_action: Option<TimelineAction>,
    }

    impl cpui::App for HarnessApp {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            if let Some(a) = show_timeline(
                ui,
                &self.timeline,
                &[],
                &self.agents,
                &mut self.drafts,
                &mut self.scroll,
                &mut self.find,
            ) {
                self.last_action = Some(a);
            }
        }
    }

    let mut harness = Harness::with(
        Setup::new().size(900, 720),
        HarnessApp {
            timeline,
            agents,
            drafts: QuestionDrafts::default(),
            scroll: TimelineScrollState::default(),
            find: ThreadFindState::default(),
            last_action: None,
        },
    );
    harness.frame();

    // Turn 1 -> "Edit in new chat", Turn 1 TurnEnd -> "Fork from here", Turn 2 -> "Edit in new branch"
    assert!(harness.find(Role::Button, "Edit in new chat").is_some());
    assert!(harness.find(Role::Button, "Fork from here").is_some());
    assert!(harness.find(Role::Button, "Edit in new branch").is_some());

    harness.click(Role::Button, "Edit in new branch");
    assert!(matches!(
        harness.app.last_action,
        Some(TimelineAction::RequestEditMessage {
            action: MessageEditAction::Fork { ref turn_id },
            ..
        }) if turn_id == "step-4"
    ));

    harness.app.last_action = None;
    harness.click(Role::Button, "Fork from here");
    assert!(matches!(
        harness.app.last_action,
        Some(TimelineAction::ForkThread {
            turn_id: Some(ref tid)
        }) if tid == "step-4"
    ));
}

#[test]
fn composer_renders_context_percent_meter_and_slash_command_autocomplete() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    cpui::i18n::set_language("en-US");

    // Unit checks on context_meter_stats, format_tokens, slash_command_query
    let usage = ThreadUsage {
        last_turn: Some(TokenUsage {
            input: Some(14_200),
            cached_input: Some(9_800),
            output: Some(420),
            reasoning: Some(120),
            context_used: Some(48_960),
            context_window: Some(272_000),
            context_percent: None,
        }),
        total: None,
        rate_limits: vec![],
    };
    assert_eq!(
        context_meter_stats(Some(&usage)),
        Some(ContextMeterStats {
            percent: Some(18),
            used_tokens: Some(48_960),
            window_tokens: Some(272_000),
        })
    );
    assert_eq!(format_tokens(420), "420");
    assert_eq!(format_tokens(14_620), "14.6k");
    assert_eq!(format_tokens(272_000), "272k");
    assert_eq!(format_tokens(1_250_000), "1.2M");
    assert_eq!(slash_command_query("/com"), Some("com"));
    assert_eq!(slash_command_query("/"), Some(""));
    assert_eq!(slash_command_query("/compact now"), None);
    assert_eq!(slash_command_query("hello /compact"), None);

    struct ComposerMeterApp {
        state: ComposerState,
        usage: ThreadUsage,
        rate_limits: Vec<RateLimit>,
        commands: Vec<SlashCommand>,
    }

    impl cpui::App for ComposerMeterApp {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            let _ = show_composer(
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
                    commands: &self.commands,
                    queue: &[],
                    usage: Some(&self.usage),
                    rate_limits: &self.rate_limits,
                    active_model: None,
                    has_cwd: true,
                    new_thread: None,
                },
            );
        }
    }

    let state = ComposerState {
        draft: "/com".into(),
        ..Default::default()
    };
    let app = ComposerMeterApp {
        state,
        usage,
        rate_limits: vec![RateLimit {
            label: "Gemini Models (5h)".into(),
            used_percent: 8.0,
            resets_at: None,
            detail: None,
        }],
        commands: vec![SlashCommand {
            name: "compact".into(),
            description: Some("Compact conversation context".into()),
            input_hint: None,
            native: Some(true),
            leaves_thread: None,
        }],
    };
    let mut harness = Harness::with(Setup::new().size(900, 420), app);
    harness.frame();

    let labels: Vec<String> = harness
        .all(Role::Label)
        .into_iter()
        .filter_map(|e| e.name().map(ToOwned::to_owned))
        .collect();
    assert!(
        labels.iter().any(|l| l == "Context")
            && labels
                .iter()
                .any(|l| l.contains("18%") && l.contains("49.0k/272k")),
        "expected Context 18% · 49.0k/272k meter beneath composer, got: {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l == "92%"),
        "expected rate limit chip alongside context meter, got: {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l == "/compact"),
        "expected /compact slash autocomplete popup, got: {labels:?}"
    );
}

#[test]
fn thread_find_markdown_export_and_resume_command_helpers() {
    let mut find = ThreadFindState::default();
    find.open_for_thread("t1");
    find.matches = vec![
        ThreadFindMatch {
            item_id: "i1".into(),
            ordinal: 1,
            count: 1,
        },
        ThreadFindMatch {
            item_id: "i2".into(),
            ordinal: 2,
            count: 2,
        },
    ];
    assert_eq!(find.active_item_id(), Some("i1"));
    find.step_next();
    assert_eq!(find.active_item_id(), Some("i2"));
    find.step_next();
    assert_eq!(find.active_item_id(), Some("i1"));
    find.step_prev();
    assert_eq!(find.active_item_id(), Some("i2"));

    assert_eq!(
        format_resume_command(
            &["claude".into(), "--resume".into(), "{id}".into()],
            "sess-123"
        ),
        Some("claude --resume sess-123".into())
    );
    assert_eq!(
        format_resume_command(
            &["agy".into(), "--conversation".into(), "{id}".into()],
            "id with space"
        ),
        Some("agy --conversation 'id with space'".into())
    );

    let tl = verre_client::ThreadTimeline::from_open(ThreadOpenResult {
        thread: ThreadSummary {
            id: "claude:s1".into(),
            agent_id: "claude".into(),
            native_id: "s1".into(),
            title: "Demo Chat".into(),
            preview: None,
            cwd: Some("/work".into()),
            created_at: None,
            updated_at: 1,
            source: ThreadSource::Verre,
            origin: None,
            status: ThreadStatus::Idle,
            open_question: false,
            live: false,
            resumable: true,
            parent: None,
            child_count: 0,
            model: None,
            archived: false,
            pinned: false,
            internal: false,
            unseen_failure_id: None,
        },
        items: vec![
            Item {
                id: "u1".into(),
                ordinal: 1,
                ts: None,
                turn_id: None,
                kind: ItemKind::UserMessage {
                    content: vec![ContentBlock::Text {
                        text: "Hello!".into(),
                    }],
                },
            },
            Item {
                id: "a1".into(),
                ordinal: 2,
                ts: None,
                turn_id: None,
                kind: ItemKind::AgentMessage {
                    text: "Hi there.".into(),
                    streaming: false,
                },
            },
        ],
        has_more: false,
        seq: 2,
        options: vec![],
        commands: vec![],
        usage: ThreadUsage::default(),
        queue: vec![],
        side_answers: vec![],
    });
    let md = format_thread_as_markdown(&tl, "Claude Code");
    assert!(md.contains("# Demo Chat"));
    assert!(md.contains("## User\n\nHello!"));
    assert!(md.contains("## Claude Code\n\nHi there."));
}

#[test]
fn subagent_items_and_activity_match_verre_v0_7_7() {
    let make_call = |output: Option<Value>, status: ToolStatus| ToolCall {
        call_id: "call".into(),
        kind: ToolKind::Agent,
        name: Some("Agent".into()),
        title: "Review".into(),
        status,
        input: None,
        output,
        content: vec![],
        locations: vec![],
        child_thread_ids: vec![],
    };

    // Reads nested steps at the call's ordinal when in_progress
    let running_call = make_call(
        Some(json!({
            "result": null,
            "subagentItems": [
                { "id": "a", "ts": 2, "turnId": null, "kind": { "type": "agent_message", "text": "Looking\nmore", "streaming": false } },
                { "id": "b", "ts": 3, "turnId": null, "kind": { "type": "turn_end", "stopReason": "end_turn", "usage": null, "durationMs": null } },
            ],
        })),
        ToolStatus::InProgress,
    );
    let steps = subagent_items(&running_call, 7).expect("should parse subagent items");
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].id, "a");
    assert_eq!(steps[0].ordinal, 7);
    assert_eq!(subagent_activity(&steps), "Looking");

    // Settles open steps once the call has ended and drops malformed ones
    let stopped_call = make_call(
        Some(json!({
            "subagentItems": [
                null,
                {},
                { "id": "x", "kind": null },
                {
                    "id": "a",
                    "ts": 2,
                    "turnId": null,
                    "kind": {
                        "type": "tool_call",
                        "callId": "c1",
                        "kind": "execute",
                        "title": "Run",
                        "status": "in_progress",
                        "content": [],
                        "locations": [],
                        "childThreadIds": []
                    }
                }
            ]
        })),
        ToolStatus::Cancelled,
    );
    let settled = subagent_items(&stopped_call, 7).expect("should keep valid step");
    assert_eq!(settled.len(), 1);
    assert_eq!(settled[0].id, "a");
    assert_eq!(settled[0].ordinal, 0);
    assert_eq!(subagent_activity(&settled), "Run");

    // Filters out non-shown item kinds (e.g. user_message) while returning Some(vec![])
    let user_only = make_call(
        Some(json!({
            "subagentItems": [
                { "id": "p", "kind": { "type": "user_message", "content": [] } }
            ]
        })),
        ToolStatus::InProgress,
    );
    assert_eq!(subagent_items(&user_only, 7).unwrap().len(), 0);

    // Ignores calls without nested steps
    for output in [
        None,
        Some(json!("text")),
        Some(json!([])),
        Some(json!({})),
        Some(json!({ "subagentItems": [] })),
        Some(json!({ "subagentItems": "x" })),
    ] {
        assert!(subagent_items(&make_call(output, ToolStatus::InProgress), 7).is_none());
    }
    assert_eq!(subagent_activity(&[]), "");
}

#[test]
fn timeline_renders_claude_code_subagent_steps_and_failure_details() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    cpui::i18n::set_language("en-US");

    let open = ThreadOpenResult {
        thread: ThreadSummary {
            id: "claude:subagent-1".into(),
            agent_id: "claude".into(),
            native_id: "subagent-1".into(),
            title: "Subagent demo".into(),
            preview: None,
            cwd: Some("/work/app".into()),
            created_at: None,
            updated_at: 100,
            source: ThreadSource::Verre,
            origin: None,
            status: ThreadStatus::Idle,
            open_question: false,
            live: false,
            resumable: true,
            parent: None,
            child_count: 0,
            model: None,
            archived: false,
            pinned: false,
            internal: false,
            unseen_failure_id: None,
        },
        items: vec![
            Item {
                id: "call-running".into(),
                ordinal: 1,
                ts: Some(1_700_000_000_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::ToolCall(ToolCall {
                    call_id: "call-running".into(),
                    kind: ToolKind::Agent,
                    name: Some("Agent".into()),
                    title: "Audit auth".into(),
                    status: ToolStatus::InProgress,
                    input: None,
                    output: Some(json!({
                        "subagentItems": [
                            { "id": "s1", "ts": 1, "kind": { "type": "agent_message", "text": "Checking JWT middleware\ndetails", "streaming": false } }
                        ]
                    })),
                    content: vec![],
                    locations: vec![],
                    child_thread_ids: vec![],
                }),
            },
            Item {
                id: "call-failed".into(),
                ordinal: 2,
                ts: Some(1_700_000_010_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::ToolCall(ToolCall {
                    call_id: "call-failed".into(),
                    kind: ToolKind::Agent,
                    name: Some("Agent".into()),
                    title: "Run deploy check".into(),
                    status: ToolStatus::Failed,
                    input: None,
                    output: Some(json!({
                        "subagentItems": [
                            { "id": "f1", "ts": 2, "kind": { "type": "agent_message", "text": "Inspecting config", "streaming": false } }
                        ]
                    })),
                    content: vec![ToolContent::Text {
                        text: "Permission denied on host".into(),
                    }],
                    locations: vec![],
                    child_thread_ids: vec![],
                }),
            },
        ],
        has_more: false,
        seq: 2,
        options: vec![],
        commands: vec![],
        usage: ThreadUsage::default(),
        queue: vec![],
        side_answers: vec![],
    };

    struct SubagentTimelineApp {
        timeline: verre_client::ThreadTimeline,
        drafts: QuestionDrafts,
        scroll: TimelineScrollState,
        find: ThreadFindState,
    }
    impl cpui::App for SubagentTimelineApp {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            let _ = show_timeline(
                ui,
                &self.timeline,
                &[],
                &[],
                &mut self.drafts,
                &mut self.scroll,
                &mut self.find,
            );
        }
    }

    let mut drafts = QuestionDrafts::default();
    drafts.expanded_steps.insert("call-failed".into());
    let app = SubagentTimelineApp {
        timeline: verre_client::ThreadTimeline::from_open(open),
        drafts,
        scroll: TimelineScrollState::default(),
        find: ThreadFindState::default(),
    };
    let mut harness = Harness::with(Setup::new().size(960, 680), app);
    harness.frame();

    let labels: Vec<String> = harness
        .all(Role::Label)
        .into_iter()
        .filter_map(|e| e.name().map(ToOwned::to_owned))
        .collect();
    // Both subagent calls stay top-level (not folded into a StepGroup) with "Subagent" prefix
    assert!(
        labels.iter().any(|l| l == "Subagent"),
        "expected Subagent label, got: {labels:?}"
    );
    // Collapsed running subagent previews its last activity line
    assert!(
        labels.iter().any(|l| l.contains("Checking JWT middleware")),
        "expected live subagent activity preview, got: {labels:?}"
    );
    // Expanded failed subagent renders both nested step text AND failure content
    assert!(
        labels.iter().any(|l| l.contains("Inspecting config")),
        "expected nested subagent step, got: {labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|l| l.contains("Permission denied on host")),
        "expected failure reason content to remain visible, got: {labels:?}"
    );
}

#[test]
fn add_project_via_folder_browser_from_sidebar_and_new_thread_project_picker() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();

    assert_eq!(
        tilde_path("/home/dev/work/app", Some("/home/dev")),
        "~/work/app"
    );
    assert_eq!(tilde_path("/home/dev", Some("/home/dev")), "~");

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();

    #[derive(Default)]
    struct HostBrowserMock {
        projects: Mutex<Vec<Project>>,
        added_paths: Mutex<Vec<String>>,
        listed_paths: Mutex<Vec<Option<String>>>,
    }

    let mock_state = Arc::new(HostBrowserMock {
        projects: Mutex::new(vec![Project {
            path: "/home/dev/existing".into(),
            name: "existing".into(),
            exists: true,
            pinned: false,
            hidden: false,
            added: true,
            thread_count: 0,
            last_activity_at: Some(1_700_000_000_000),
            root_thread_count: 0,
            last_root_activity_at: Some(1_700_000_000_000),
        }]),
        added_paths: Mutex::new(vec![]),
        listed_paths: Mutex::new(vec![]),
    });

    let server_url = rt.block_on(async {
        let state_for_ws = mock_state.clone();
        let router = Router::new().route(
            "/api/ws",
            get(move |ws: WebSocketUpgrade| {
                let st = state_for_ws.clone();
                async move {
                    ws.on_upgrade(move |mut socket| async move {
                        while let Some(Ok(Message::Text(text))) = socket.recv().await {
                            let Ok(req) = serde_json::from_str::<RpcRequest>(&text) else {
                                continue;
                            };
                            let result = match req.method.as_str() {
                                "app.hello" => serde_json::to_value(AppInfo {
                                    version: "0.7.9".into(),
                                    protocol_version: PROTOCOL_VERSION,
                                    platform: "linux".into(),
                                    hostname: "dev-host".into(),
                                    home_dir: "/home/dev".into(),
                                    data_dir: "/home/dev/.verre".into(),
                                    quick_chat_dirs: vec![],
                                    builtin_agent_ids: vec![
                                        "claude".into(),
                                        "trae".into(),
                                        "rovo".into(),
                                    ],
                                    manage_host: true,
                                    remote_client: true,
                                    index_error: None,
                                    self_update: false,
                                })
                                .unwrap(),
                                "agents.list" => serde_json::to_value(AgentsResult {
                                    agents: vec![AgentInfo {
                                        id: "claude".into(),
                                        name: "Claude Code".into(),
                                        kind: AgentKind::Claude,
                                        installed: true,
                                        path: Some("/usr/bin/claude".into()),
                                        version: Some("1.0.0".into()),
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
                                    }],
                                })
                                .unwrap(),
                                "projects.list" => serde_json::to_value(ProjectsResult {
                                    projects: st.projects.lock().unwrap().clone(),
                                })
                                .unwrap(),
                                "threads.list" | "threads.active" => {
                                    serde_json::to_value(ThreadsListResult {
                                        threads: vec![],
                                        next_cursor: None,
                                    })
                                    .unwrap()
                                }
                                "agents.options" => json!({
                                    "options": [],
                                    "commands": [],
                                    "needsSession": false
                                }),
                                "fs.list" => {
                                    let requested = req
                                        .params
                                        .get("path")
                                        .and_then(|v| v.as_str())
                                        .map(ToOwned::to_owned);
                                    st.listed_paths.lock().unwrap().push(requested.clone());
                                    let listing = match requested.as_deref() {
                                        None | Some("/home/dev") => FsListResult {
                                            path: "/home/dev".into(),
                                            parent: Some("/home".into()),
                                            entries: vec![
                                                FsEntry {
                                                    name: "code".into(),
                                                    path: "/home/dev/code".into(),
                                                    is_dir: true,
                                                },
                                                FsEntry {
                                                    name: "README.md".into(),
                                                    path: "/home/dev/README.md".into(),
                                                    is_dir: false,
                                                },
                                            ],
                                        },
                                        Some("/home/dev/code") => FsListResult {
                                            path: "/home/dev/code".into(),
                                            parent: Some("/home/dev".into()),
                                            entries: vec![FsEntry {
                                                name: "my-new-app".into(),
                                                path: "/home/dev/code/my-new-app".into(),
                                                is_dir: true,
                                            }],
                                        },
                                        Some(other) => FsListResult {
                                            path: other.into(),
                                            parent: Some("/home/dev/code".into()),
                                            entries: vec![],
                                        },
                                    };
                                    serde_json::to_value(listing).unwrap()
                                }
                                "projects.add" => {
                                    let p = req
                                        .params
                                        .get("path")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("")
                                        .to_owned();
                                    let name = p
                                        .rsplit('/')
                                        .find(|s| !s.is_empty())
                                        .unwrap_or("project")
                                        .to_owned();
                                    st.added_paths.lock().unwrap().push(p.clone());
                                    let proj = Project {
                                        path: p,
                                        name,
                                        exists: true,
                                        pinned: false,
                                        hidden: false,
                                        added: true,
                                        thread_count: 0,
                                        last_activity_at: Some(1_700_000_200_000),
                                        root_thread_count: 0,
                                        last_root_activity_at: Some(1_700_000_200_000),
                                    };
                                    st.projects.lock().unwrap().push(proj.clone());
                                    serde_json::to_value(proj).unwrap()
                                }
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
                    })
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        format!("http://{addr}")
    });

    let dir = tempfile::tempdir().unwrap();
    let mut store = ConfigStore::load_from(dir.path().join("config.json"));
    store.config.language = LanguagePref::EnUs;
    store.upsert_host(HostProfile {
        id: "h1".into(),
        name: "dev-host".into(),
        url: server_url,
        session: "00112233445566778899aabbccddeeff.00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff".into(),
        device_name: "Laptop".into(),
        manage_host: true,
        last_connected_at: None,
    });

    let app = VerreRemoteApp::new(store, None, None).unwrap();
    let mut harness = Harness::with(Setup::new().size(1280, 820), app);
    harness.app.connect_active_host();

    let wait_until = |h: &mut Harness<VerreRemoteApp>, pred: &dyn Fn(&VerreRemoteApp) -> bool| {
        for _ in 0..80 {
            h.frame();
            if pred(&h.app) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        false
    };

    assert!(wait_until(&mut harness, &|a| {
        matches!(a.connection, ConnectionState::Connected { .. })
            && a.app_info.as_ref().is_some_and(|i| i.manage_host)
            && !a.projects.is_empty()
    }));

    // 1. Click "Add project" in the sidebar -> opens Verre-style FolderBrowser (NOT Settings!)
    harness.click(Role::Button, "Add project");
    harness.frame();
    assert!(
        harness.find(Role::Dialog, "Select folder").is_some(),
        "Add project button should open the Select folder dialog"
    );
    assert!(wait_until(&mut harness, &|a| {
        a.folder_browser
            .current_listing()
            .is_some_and(|l| l.path == "/home/dev")
    }));

    // 2. Click into "code" folder on remote host -> navigates via fs.list("/home/dev/code")
    harness.click(Role::Label, "code");
    harness.frame();
    assert!(wait_until(&mut harness, &|a| {
        a.folder_browser
            .current_listing()
            .is_some_and(|l| l.path == "/home/dev/code")
    }));

    // 3. Click into "my-new-app" folder and click "Select folder" -> calls projects.add
    harness.click(Role::Label, "my-new-app");
    harness.frame();
    assert!(wait_until(&mut harness, &|a| {
        a.folder_browser
            .current_listing()
            .is_some_and(|l| l.path == "/home/dev/code/my-new-app")
    }));
    harness.click(Role::Button, "Select folder");
    harness.frame();

    assert!(wait_until(&mut harness, &|a| {
        a.projects
            .iter()
            .any(|p| p.path == "/home/dev/code/my-new-app")
            && a.creating_new_thread
    }));
    assert_eq!(
        mock_state.added_paths.lock().unwrap().as_slice(),
        &["/home/dev/code/my-new-app".to_string()]
    );

    // 4. On New Thread screen, verify ProjectPicker trigger is shown, opens popover, and "Add folder…"
    // opens FolderBrowser where the user can enter a custom host path and add it directly.
    harness.frame();
    let labels: Vec<String> = harness
        .all(Role::Label)
        .into_iter()
        .filter_map(|e| e.name().map(ToOwned::to_owned))
        .collect();
    assert!(
        labels.iter().any(|l| l == "my-new-app") && labels.iter().any(|l| l == "~/code/my-new-app"),
        "expected New Thread hero & ProjectPicker to show added project, got: {labels:?}"
    );

    harness.click(Role::Label, "~/code/my-new-app");
    harness.frame();
    harness.click(Role::Button, "Add folder…");
    harness.frame();
    assert!(
        harness.find(Role::Dialog, "Select folder").is_some(),
        "Add folder… inside ProjectPicker should open the Select folder dialog"
    );
    assert!(wait_until(&mut harness, &|a| {
        a.folder_browser
            .current_listing()
            .is_some_and(|l| l.path == "/home/dev")
    }));
    harness.app.folder_browser.typed_path = "/home/dev/custom-repo".into();
    harness.frame();
    harness.click(Role::Button, "Select folder");
    harness.frame();

    assert!(wait_until(&mut harness, &|a| {
        a.projects.iter().any(|p| p.path == "/home/dev/custom-repo")
    }));
    assert_eq!(
        mock_state.added_paths.lock().unwrap().as_slice(),
        &[
            "/home/dev/code/my-new-app".to_string(),
            "/home/dev/custom-repo".to_string(),
        ]
    );
}

#[test]
fn multi_turn_timeline_allows_forking_from_any_ai_reply() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    cpui::i18n::set_language("en-US");

    let base_thread = |status: ThreadStatus| ThreadSummary {
        id: "claude:multi-1".into(),
        agent_id: "claude".into(),
        native_id: "multi-1".into(),
        title: "Multi-turn fork test".into(),
        preview: None,
        cwd: Some("/workspace/app".into()),
        created_at: Some(1_700_000_000_000),
        updated_at: 1_700_000_090_000,
        source: ThreadSource::Verre,
        origin: None,
        status,
        open_question: false,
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
        id: "claude".into(),
        name: "Claude Code".into(),
        kind: AgentKind::Claude,
        installed: true,
        version: Some("1.0.0".into()),
        path: Some("/usr/local/bin/claude".into()),
        auth: AgentAuth {
            state: AuthState::Ok,
            methods: vec![],
            account: None,
            provider: None,
            endpoint: None,
        },
        capabilities: AgentCapabilities {
            resume: true,
            fork: ForkCapabilities {
                whole: true,
                at_turn: true,
            },
            ..Default::default()
        },
        error: None,
        rate_limits: vec![],
        rate_limits_updated_at: None,
        rate_limits_source: None,
        rate_limits_external: false,
    }];

    // Deliberately keep timeline.thread as Running while `threads` holds Idle to also verify
    // freshest-summary sync, and insert empty reasoning + trailing tool call before TurnEnds.
    let timeline = verre_client::ThreadTimeline::from_open(ThreadOpenResult {
        thread: base_thread(ThreadStatus::Running),
        items: vec![
            // Turn 1: answer followed by an empty non-streaming reasoning item before TurnEnd
            Item {
                id: "u1".into(),
                ordinal: 1,
                ts: Some(1_700_000_001_000),
                turn_id: Some("turn-1".into()),
                kind: ItemKind::UserMessage {
                    content: vec![ContentBlock::Text {
                        text: "Question 1".into(),
                    }],
                },
            },
            Item {
                id: "a1".into(),
                ordinal: 2,
                ts: Some(1_700_000_002_000),
                turn_id: Some("turn-1".into()),
                kind: ItemKind::AgentMessage {
                    text: "Reply 1".into(),
                    streaming: false,
                },
            },
            Item {
                id: "r1-empty".into(),
                ordinal: 3,
                ts: Some(1_700_000_002_500),
                turn_id: Some("turn-1".into()),
                kind: ItemKind::Reasoning {
                    text: "   ".into(),
                    streaming: false,
                },
            },
            Item {
                id: "e1".into(),
                ordinal: 4,
                ts: Some(1_700_000_003_000),
                turn_id: Some("turn-1".into()),
                kind: ItemKind::TurnEnd {
                    stop_reason: StopReason::EndTurn,
                    duration_ms: Some(1500),
                    usage: None,
                    run: TurnRun::default(),
                },
            },
            // Turn 2: answer followed by a tool call before TurnEnd (previously detached!)
            Item {
                id: "u2".into(),
                ordinal: 5,
                ts: Some(1_700_000_004_000),
                turn_id: Some("turn-2".into()),
                kind: ItemKind::UserMessage {
                    content: vec![ContentBlock::Text {
                        text: "Question 2".into(),
                    }],
                },
            },
            Item {
                id: "a2".into(),
                ordinal: 6,
                ts: Some(1_700_000_005_000),
                turn_id: Some("turn-2".into()),
                kind: ItemKind::AgentMessage {
                    text: "Reply 2".into(),
                    streaming: false,
                },
            },
            Item {
                id: "tc2".into(),
                ordinal: 7,
                ts: Some(1_700_000_006_000),
                turn_id: Some("turn-2".into()),
                kind: ItemKind::ToolCall(ToolCall {
                    call_id: "c2".into(),
                    kind: ToolKind::Read,
                    name: Some("Read".into()),
                    title: "Read Cargo.toml".into(),
                    status: ToolStatus::Completed,
                    input: None,
                    output: None,
                    content: vec![],
                    locations: vec![],
                    child_thread_ids: vec![],
                }),
            },
            Item {
                id: "e2".into(),
                ordinal: 8,
                ts: Some(1_700_000_007_000),
                turn_id: Some("turn-2".into()),
                kind: ItemKind::TurnEnd {
                    stop_reason: StopReason::EndTurn,
                    duration_ms: Some(2300),
                    usage: Some(TokenUsage {
                        input: Some(1200),
                        output: Some(340),
                        cached_input: None,
                        reasoning: None,
                        context_used: None,
                        context_window: None,
                        context_percent: None,
                    }),
                    run: TurnRun::default(),
                },
            },
            // Turn 3: latest reply
            Item {
                id: "u3".into(),
                ordinal: 9,
                ts: Some(1_700_000_008_000),
                turn_id: Some("turn-3".into()),
                kind: ItemKind::UserMessage {
                    content: vec![ContentBlock::Text {
                        text: "Question 3".into(),
                    }],
                },
            },
            Item {
                id: "a3".into(),
                ordinal: 10,
                ts: Some(1_700_000_009_000),
                turn_id: Some("turn-3".into()),
                kind: ItemKind::AgentMessage {
                    text: "Reply 3".into(),
                    streaming: false,
                },
            },
            Item {
                id: "e3".into(),
                ordinal: 11,
                ts: Some(1_700_000_010_000),
                turn_id: Some("turn-3".into()),
                kind: ItemKind::TurnEnd {
                    stop_reason: StopReason::EndTurn,
                    duration_ms: Some(900),
                    usage: None,
                    run: TurnRun::default(),
                },
            },
        ],
        has_more: false,
        seq: 11,
        options: vec![],
        commands: vec![],
        usage: ThreadUsage::default(),
        queue: vec![],
        side_answers: vec![],
    });

    struct MultiTurnApp {
        timeline: verre_client::ThreadTimeline,
        threads: Vec<ThreadSummary>,
        agents: Vec<AgentInfo>,
        drafts: QuestionDrafts,
        scroll: TimelineScrollState,
        find: ThreadFindState,
        last_action: Option<TimelineAction>,
    }

    impl cpui::App for MultiTurnApp {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            if let Some(a) = show_timeline(
                ui,
                &self.timeline,
                &self.threads,
                &self.agents,
                &mut self.drafts,
                &mut self.scroll,
                &mut self.find,
            ) {
                self.last_action = Some(a);
            }
        }
    }

    let mut harness = Harness::with(
        Setup::new().size(900, 1200),
        MultiTurnApp {
            timeline,
            threads: vec![base_thread(ThreadStatus::Idle)],
            agents,
            drafts: QuestionDrafts::default(),
            scroll: TimelineScrollState::default(),
            find: ThreadFindState::default(),
            last_action: None,
        },
    );
    harness.frame();

    let fork_buttons: Vec<_> = harness
        .all(Role::Button)
        .into_iter()
        .filter(|b| b.name() == Some("Fork from here"))
        .collect();
    assert_eq!(
        fork_buttons.len(),
        3,
        "every AI reply turn must render its own Fork from here button"
    );

    for (idx, expected_turn) in ["turn-1", "turn-2", "turn-3"].into_iter().enumerate() {
        let buttons: Vec<_> = harness
            .all(Role::Button)
            .into_iter()
            .filter(|b| b.name() == Some("Fork from here"))
            .collect();
        let rect = buttons[idx].node.bounds().expect("fork button bounds");
        harness.app.last_action = None;
        harness.click_at((
            ((rect.x0 + rect.x1) * 0.5) as f32,
            ((rect.y0 + rect.y1) * 0.5) as f32,
        ));
        assert!(
            matches!(
                harness.app.last_action,
                Some(TimelineAction::ForkThread {
                    turn_id: Some(ref tid)
                }) if tid == expected_turn
            ),
            "clicking fork button #{idx} should fork at {expected_turn}, got {:?}",
            harness.app.last_action.as_ref().map(|_| expected_turn)
        );
    }
}

#[test]
fn badge_state_and_verre_v0_7_10_proto_defaults() {
    assert_eq!(Settings::default().idle_release_minutes, 60);

    let decoded: BadgeParams = serde_json::from_str(r#"{"count":3,"tone":"input"}"#).unwrap();
    assert_eq!(
        decoded,
        BadgeParams {
            count: 3,
            tone: BadgeTone::Input
        }
    );
    let default_tone: BadgeParams = serde_json::from_str(r#"{"count":2}"#).unwrap();
    assert_eq!(default_tone.tone, BadgeTone::Attention);

    let mk = |id: &str, status: ThreadStatus, archived: bool, child: bool| ThreadSummary {
        id: id.into(),
        agent_id: "claude".into(),
        native_id: id.into(),
        title: id.into(),
        preview: None,
        cwd: None,
        created_at: None,
        updated_at: 1,
        source: ThreadSource::Verre,
        origin: None,
        status,
        open_question: false,
        live: false,
        resumable: true,
        parent: child.then(|| verre_proto::ThreadParent {
            thread_id: "parent".into(),
            call_id: None,
            confidence: verre_proto::LinkConfidence::Exact,
        }),
        child_count: 0,
        model: None,
        archived,
        pinned: false,
        internal: false,
        unseen_failure_id: None,
    };

    let unread: std::collections::HashSet<String> = ["t1".into(), "archived".into()].into();
    let threads = vec![
        mk("t1", ThreadStatus::Idle, false, false),
        mk("archived", ThreadStatus::Idle, true, false),
        mk("child", ThreadStatus::AwaitingInput, false, true),
    ];
    assert_eq!(
        compute_badge_state(&threads, &unread),
        BadgeParams {
            count: 1,
            tone: BadgeTone::Attention
        }
    );

    let mut with_input = threads;
    with_input.push(mk("t2", ThreadStatus::AwaitingInput, false, false));
    assert_eq!(
        compute_badge_state(&with_input, &unread),
        BadgeParams {
            count: 2,
            tone: BadgeTone::Input
        }
    );

    // Non-blocking open_question on an Idle thread also escalates the badge tone to Input
    let mut open_q = mk("t3", ThreadStatus::Idle, false, false);
    open_q.open_question = true;
    assert_eq!(
        compute_badge_state(&[open_q], &std::collections::HashSet::new()),
        BadgeParams {
            count: 1,
            tone: BadgeTone::Input
        }
    );
}

#[test]
fn verre_v0_8_diff_headers_context_percent_and_leaving_commands() {
    // Unified diff lines starting with `---` or `+++` INSIDE a hunk are real del/add lines (Verre #66)
    let diff = concat!(
        "diff --git a/schema.sql b/schema.sql\n",
        "index 111..222 100644\n",
        "--- a/schema.sql\n",
        "+++ b/schema.sql\n",
        "@@ -1,2 +1,2 @@\n",
        "--- old sql comment\n",
        "+++ new marker\n",
        " SELECT 1;\n"
    );
    let classified = classify_unified_diff_lines(diff);
    assert_eq!(classified[0].0, DiffLineKind::Header);
    assert_eq!(classified[2].0, DiffLineKind::Header);
    assert_eq!(classified[3].0, DiffLineKind::Header);
    assert_eq!(classified[4].0, DiffLineKind::Hunk);
    assert_eq!(classified[5], (DiffLineKind::Del, "--- old sql comment"));
    assert_eq!(classified[6], (DiffLineKind::Add, "+++ new marker"));
    assert_eq!(classified[7].0, DiffLineKind::Context);
    assert_eq!(
        tool_diff_counts(&[ToolContent::Diff {
            path: "schema.sql".into(),
            old_text: None,
            new_text: None,
            unified: Some(diff.into()),
        }]),
        (1, 1)
    );

    // Direct context_percent without token counts (e.g. Kiro, Verre v0.7.13)
    let pct_usage = ThreadUsage {
        last_turn: Some(TokenUsage {
            input: Some(10),
            cached_input: None,
            output: None,
            reasoning: None,
            context_used: None,
            context_window: None,
            context_percent: Some(42),
        }),
        total: None,
        rate_limits: vec![],
    };
    assert_eq!(
        context_meter_stats(Some(&pct_usage)),
        Some(ContextMeterStats {
            percent: Some(42),
            used_tokens: Some(10),
            window_tokens: None,
        })
    );

    // Custom/proxy model reporting tokens without a known context window still displays size
    let tokens_only_usage = ThreadUsage {
        last_turn: Some(TokenUsage {
            input: Some(12_000),
            cached_input: None,
            output: Some(300),
            reasoning: None,
            context_used: Some(45_000),
            context_window: None,
            context_percent: None,
        }),
        total: None,
        rate_limits: vec![],
    };
    assert_eq!(
        context_meter_stats(Some(&tokens_only_usage)),
        Some(ContextMeterStats {
            percent: None,
            used_tokens: Some(45_000),
            window_tokens: None,
        })
    );

    // Slash commands marked leaves_thread (e.g. Claude /resume, Verre #50) are detected
    let cmds = vec![
        SlashCommand {
            name: "resume".into(),
            description: Some("Switch session".into()),
            input_hint: None,
            native: Some(true),
            leaves_thread: Some(true),
        },
        SlashCommand {
            name: "compact".into(),
            description: None,
            input_hint: None,
            native: Some(true),
            leaves_thread: None,
        },
    ];
    assert_eq!(leaving_slash_command("/resume abc", &cmds), Some("resume"));
    assert_eq!(leaving_slash_command("/compact", &cmds), None);
}

#[test]
fn verre_v0_8_omitted_tool_calls_turn_meta_timed_out_and_side_answers() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    cpui::i18n::set_language("en-US");

    // 1. Omitted tool call stats + subagent detection (Verre v0.8.6)
    let omitted_call = ToolCall {
        call_id: "c-omit".into(),
        kind: ToolKind::Edit,
        name: Some("edit_file".into()),
        title: "Edit".into(),
        status: ToolStatus::Failed,
        input: None,
        output: None,
        content: vec![ToolContent::Omitted {
            files: vec![ToolFileStats {
                path: "src/lib.rs".into(),
                additions: 12,
                deletions: 4,
            }],
            exit_code: Some(1),
            subagent: false,
        }],
        locations: vec![],
        child_thread_ids: vec![],
    };
    assert_eq!(tool_diff_counts(&omitted_call.content), (12, 4));
    assert!(omitted_body(&omitted_call).is_some());
    assert!(subagent_items(&omitted_call, 1).is_none());

    let omitted_subagent = ToolCall {
        content: vec![ToolContent::Omitted {
            files: vec![],
            exit_code: None,
            subagent: true,
        }],
        ..omitted_call.clone()
    };
    assert_eq!(subagent_items(&omitted_subagent, 1), Some(vec![]));

    // 2. TurnMeta tracks started_at and model/effort changes across turns (Verre v0.8.3)
    let turn_items = vec![
        Item {
            id: "u1".into(),
            ordinal: 1,
            ts: Some(1_700_000_000_000),
            turn_id: Some("t1".into()),
            kind: ItemKind::UserMessage {
                content: vec![ContentBlock::Text { text: "hi".into() }],
            },
        },
        Item {
            id: "e1".into(),
            ordinal: 2,
            ts: Some(1_700_000_002_000),
            turn_id: Some("t1".into()),
            kind: ItemKind::TurnEnd {
                stop_reason: StopReason::EndTurn,
                duration_ms: Some(2000),
                usage: None,
                run: TurnRun {
                    model: Some("sonnet".into()),
                    effort: Some("medium".into()),
                    thinking_ms: Some(500),
                },
            },
        },
        Item {
            id: "e2".into(),
            ordinal: 3,
            ts: Some(1_700_000_010_000),
            turn_id: Some("t2".into()),
            kind: ItemKind::TurnEnd {
                stop_reason: StopReason::EndTurn,
                duration_ms: Some(3000),
                usage: None,
                run: TurnRun {
                    model: Some("opus".into()),
                    effort: Some("high".into()),
                    thinking_ms: Some(1200),
                },
            },
        },
    ];
    let meta = compute_turn_meta(&turn_items);
    assert_eq!(meta["e1"].started_at, Some(1_700_000_000_000));
    assert!(!meta["e1"].changed);
    assert_eq!(meta["e2"].started_at, Some(1_700_000_007_000));
    assert!(meta["e2"].changed);

    // 3. Timeline renders omitted tool call (emitting LoadToolItem on expand) and TimedOut request
    let tl = verre_client::ThreadTimeline::from_open(ThreadOpenResult {
        thread: ThreadSummary {
            id: "claude:v08".into(),
            agent_id: "claude".into(),
            native_id: "v08".into(),
            title: "v0.8 features".into(),
            preview: None,
            cwd: Some("/work".into()),
            created_at: None,
            updated_at: 100,
            source: ThreadSource::Verre,
            origin: None,
            status: ThreadStatus::Idle,
            open_question: false,
            live: false,
            resumable: true,
            parent: None,
            child_count: 0,
            model: None,
            archived: false,
            pinned: false,
            internal: false,
            unseen_failure_id: None,
        },
        items: vec![
            Item {
                id: "omit-1".into(),
                ordinal: 1,
                ts: Some(1_700_000_001_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::ToolCall(omitted_call),
            },
            Item {
                id: "req-to".into(),
                ordinal: 2,
                ts: Some(1_700_000_002_000),
                turn_id: Some("t1".into()),
                kind: ItemKind::Request(InteractionRequest {
                    request_id: "r1".into(),
                    call_id: None,
                    title: "Delete wide path".into(),
                    detail: None,
                    body: RequestBody::Permission { options: vec![] },
                    resolution: Some(RequestResolution::TimedOut),
                    blocking: true,
                    expires_at: None,
                }),
            },
        ],
        has_more: false,
        seq: 2,
        options: vec![],
        commands: vec![],
        usage: ThreadUsage::default(),
        queue: vec![],
        side_answers: vec![SideAnswer {
            id: "sa-1".into(),
            ts: 1_700_000_003_000,
            question: "What does this module do?".into(),
            answer: "It parses unified diffs.".into(),
        }],
    });

    struct V08App {
        tl: verre_client::ThreadTimeline,
        drafts: QuestionDrafts,
        scroll: TimelineScrollState,
        find: ThreadFindState,
        drawer: DrawerState,
        actions: Vec<String>,
    }
    impl cpui::App for V08App {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            ui.row().fill().children(|ui| {
                ui.column().fill().children(|ui| {
                    if let Some(TimelineAction::LoadToolItem { item_id }) = show_timeline(
                        ui,
                        &self.tl,
                        &[],
                        &[],
                        &mut self.drafts,
                        &mut self.scroll,
                        &mut self.find,
                    ) {
                        self.actions.push(item_id);
                    }
                });
                ui.column().w(340).h_fill().children(|ui| {
                    let _ = show_drawer(
                        ui,
                        &mut self.drawer,
                        Some("/work"),
                        Some(&self.tl.thread.id),
                        true,
                        false,
                        &self.tl.side_answers,
                    );
                });
            });
        }
    }

    let mut drafts = QuestionDrafts::default();
    drafts.expanded_step_groups.insert("omit-1".into());
    drafts.expanded_steps.insert("omit-1".into());
    let mut drawer = DrawerState::default();
    drawer.open_tab(DrawerTab::Side);
    let mut harness = Harness::with(
        Setup::new().size(1200, 720),
        V08App {
            tl,
            drafts,
            scroll: TimelineScrollState::default(),
            find: ThreadFindState::default(),
            drawer,
            actions: vec![],
        },
    );
    harness.frame();

    assert_eq!(harness.app.actions, vec!["omit-1".to_string()]);
    let labels: Vec<String> = harness
        .all(Role::Label)
        .into_iter()
        .filter_map(|e| e.name().map(ToOwned::to_owned))
        .collect();
    assert!(
        labels.iter().any(|l| l == "Timed out"),
        "expected Timed out badge, got: {labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|l| l.contains("What does this module do?")),
        "expected persisted side answer question in Side drawer, got: {labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|l| l.contains("Each side question starts separately")),
        "expected side-separate hint when side_question_history is false, got: {labels:?}"
    );

    // 4. Git status keeps previous snapshot and surfaces error banner on failed refresh (Verre #41)
    let mut git_drawer = DrawerState::default();
    git_drawer.apply_git_status(
        "/work".into(),
        Ok(GitStatusResult {
            is_repo: true,
            root: Some("/work".into()),
            branch: Some("main".into()),
            dirty: false,
            files: vec![],
        }),
    );
    git_drawer.apply_git_status("/work".into(), Err("git status timed out".into()));
    assert!(matches!(git_drawer.git_status, Some(Ok(_))));
    assert_eq!(
        git_drawer.git_status_error.as_deref(),
        Some("git status timed out")
    );
}

#[test]
fn composer_filters_inline_rate_limits_to_active_model_family() {
    let _guard = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install_translations();
    cpui::i18n::set_language("en-US");

    let limits = vec![
        RateLimit {
            label: "Gemini Models (7d)".into(),
            used_percent: 27.0,
            resets_at: None,
            detail: None,
        },
        RateLimit {
            label: "Gemini Models (5h)".into(),
            used_percent: 66.0,
            resets_at: None,
            detail: None,
        },
        RateLimit {
            label: "Claude and GPT models (7d)".into(),
            used_percent: 88.0,
            resets_at: None,
            detail: None,
        },
        RateLimit {
            label: "Claude and GPT models (5h)".into(),
            used_percent: 95.0,
            resets_at: None,
            detail: None,
        },
    ];

    // Gemini active model keeps only Gemini buckets even when Claude/GPT buckets have higher usage
    let gemini_only = filter_limits_for_model(&limits, Some("Gemini 3.1 Pro"));
    let gemini_labels: Vec<&str> = gemini_only.iter().map(|l| l.label.as_str()).collect();
    assert_eq!(
        gemini_labels,
        vec!["Gemini Models (7d)", "Gemini Models (5h)"]
    );

    // Claude active model keeps only Claude/GPT buckets
    let claude_only = filter_limits_for_model(&limits, Some("claude-sonnet-4-6"));
    let claude_labels: Vec<&str> = claude_only.iter().map(|l| l.label.as_str()).collect();
    assert_eq!(
        claude_labels,
        vec!["Claude and GPT models (7d)", "Claude and GPT models (5h)"]
    );

    // Model-agnostic buckets (like Claude Code 5h/7d) are kept untouched
    let generic = vec![
        RateLimit {
            label: "5h".into(),
            used_percent: 20.0,
            resets_at: None,
            detail: None,
        },
        RateLimit {
            label: "7d".into(),
            used_percent: 10.0,
            resets_at: None,
            detail: None,
        },
    ];
    assert_eq!(
        filter_limits_for_model(&generic, Some("claude-opus-4-6")).len(),
        2
    );

    // Unknown model falls back to all buckets
    assert_eq!(
        filter_limits_for_model(&limits, Some("custom-internal-model")).len(),
        4
    );

    // Resolving active model prefers Model ConfigOption over fallback
    let model_opt = ConfigOption {
        id: "model".into(),
        name: "Model".into(),
        description: None,
        category: ConfigCategory::Model,
        current_value: "gemini-3.1-pro".into(),
        choices: vec![ConfigChoice {
            value: "gemini-3.1-pro".into(),
            name: "Gemini 3.1 Pro".into(),
            description: None,
            group: None,
            danger: false,
        }],
    };
    let resolved =
        resolve_active_model_text(std::slice::from_ref(&model_opt), None, Some("claude"));
    assert_eq!(resolved.as_deref(), Some("Gemini 3.1 Pro gemini-3.1-pro"));

    // Rendering inline composer shows Gemini limits and "+2" for the hidden Claude/GPT limits
    struct FilteredLimitsApp {
        state: ComposerState,
        options: Vec<ConfigOption>,
        rate_limits: Vec<RateLimit>,
    }
    impl cpui::App for FilteredLimitsApp {
        fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
            let _ = show_composer(
                ui,
                ComposerView {
                    state: &mut self.state,
                    agent: None,
                    status: Some(ThreadStatus::Idle),
                    resumable: true,
                    connected: true,
                    options: &self.options,
                    selected_overrides: None,
                    needs_session_for_options: false,
                    commands: &[],
                    queue: &[],
                    usage: None,
                    rate_limits: &self.rate_limits,
                    active_model: None,
                    has_cwd: true,
                    new_thread: None,
                },
            );
        }
    }

    let mut harness = Harness::with(
        Setup::new().size(900, 320),
        FilteredLimitsApp {
            state: ComposerState::default(),
            options: vec![model_opt],
            rate_limits: limits,
        },
    );
    harness.frame();
    let labels: Vec<String> = harness
        .all(Role::Label)
        .into_iter()
        .filter_map(|e| e.name().map(ToOwned::to_owned))
        .collect();
    assert!(
        labels.iter().any(|l| l == "Gemini 7d") && labels.iter().any(|l| l == "Gemini 5h"),
        "expected inline Gemini limits, got: {labels:?}"
    );
    assert!(
        !labels.iter().any(|l| l.contains("Claude")),
        "did not expect non-matching Claude limits inline, got: {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l == "+2"),
        "expected +2 indicator for hidden limits viewable in popover, got: {labels:?}"
    );
}
