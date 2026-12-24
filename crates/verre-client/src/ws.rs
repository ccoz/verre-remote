use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, RwLock,
    },
    time::{Duration, Instant},
};

use flate2::read::GzDecoder;
use futures_util::{SinkExt, StreamExt};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc, oneshot, Notify};
use tokio_tungstenite::{
    connect_async_tls_with_config,
    tungstenite::{
        client::IntoClientRequest,
        protocol::{frame::coding::CloseCode, CloseFrame, Message, WebSocketConfig},
    },
    Connector,
};
use verre_proto::{
    rpc::{
        AgentMentionsParams, AgentMentionsResult, AgentOptionsParams, AgentOptionsResult,
        AgentsResult, AppInfo, Empty, FsFindParams, FsFindResult, FsListParams, FsListResult,
        GitDiffParams, GitDiffResult, GitStatusResult, HelloParams, OptionsResult, Prefs,
        PresenceParams, ProjectAddParams, ProjectArchiveParams, ProjectArchiveResult,
        ProjectUpdateParams, ProjectsResult, RemoteRevokeParams, RemoteStatus, RewindFilesResult,
        RpcRequest, RpcResponse, SearchParams, SearchResult, ServerEvent, Settings,
        SettingsUpdateParams, ThreadAcknowledgeFailureParams, ThreadCancelSendParams,
        ThreadCancelSendResult, ThreadDeleteParams, ThreadDetachParams, ThreadFindParams,
        ThreadFindResult, ThreadForkParams, ThreadIdParams, ThreadItemParams, ThreadItemResult,
        ThreadItemsParams, ThreadItemsResult, ThreadOpenParams, ThreadOpenResult,
        ThreadQueueCancelParams, ThreadQueueCancelResult, ThreadRawParams, ThreadRawResult,
        ThreadRespondParams, ThreadResult, ThreadRewindFilesParams, ThreadRollbackParams,
        ThreadSendParams, ThreadSetOptionParams, ThreadSideQuestionParams,
        ThreadSideQuestionResult, ThreadStartParams, ThreadTurnsResult, ThreadUpdateParams,
        ThreadsListParams, ThreadsListResult, VoiceCleanupParams, VoiceCleanupResult, VoiceStatus,
        VoiceTranscribeParams, VoiceTranscribeResult, VoiceWarmupParams, WorkspaceFileParams,
        WorkspaceFileResult, WorkspacePathParams, WorktreesResult,
    },
    Item, Project, ThreadSummary, PROTOCOL_VERSION,
};

use crate::{
    auth::{build_rustls_config, HttpClient},
    error::{ClientError, Result},
    store::{ClientStore, LocalAlert, ThreadTimeline},
    url::ServerUrl,
};

const MAX_WS_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_GZIP_OUTPUT_BYTES: u64 = 64 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(25);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(8);
const HEARTBEAT_TIMEOUT_CLOSE_CODE: u16 = 4000;
const STABLE_CONNECTION_DURATION: Duration = Duration::from_secs(15);
const MAX_BACKOFF_MS: u64 = 15_000;
const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(30);
const DELTA_COALESCE_INTERVAL: Duration = Duration::from_millis(32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Connected { reconnected: bool },
    Reconnecting { attempt: u32, reason: String },
    Unauthorized { message: String },
    Disconnected,
}

#[derive(Debug, Clone)]
pub enum ClientNotification {
    Connection(ConnectionState),
    AppInfo(AppInfo),
    AgentsUpdated,
    AgentOptionsInvalidated { agent_id: String },
    ProjectsUpdated,
    ThreadsUpdated,
    TimelineUpdated { thread_id: String },
    Alert(LocalAlert),
}

enum Command {
    Rpc {
        method: String,
        params: Value,
        reply: oneshot::Sender<Result<Value>>,
    },
    SetVisible(bool),
    Probe {
        reset_backoff: bool,
    },
    Disconnect,
}

pub struct RemoteClient {
    server: ServerUrl,
    session: String,
    http: HttpClient,
    cmd_tx: mpsc::UnboundedSender<Command>,
    events_tx: broadcast::Sender<ClientNotification>,
    store: Arc<RwLock<ClientStore>>,
    state: Arc<RwLock<ConnectionState>>,
    opening_threads: Arc<RwLock<HashSet<String>>>,
    visible: Arc<AtomicBool>,
    shutdown: Arc<Notify>,
}

impl RemoteClient {
    pub fn connect(server: ServerUrl, session: String, client_name: String) -> Result<Arc<Self>> {
        let http = HttpClient::new()?;
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (events_tx, _) = broadcast::channel(256);
        let store = Arc::new(RwLock::new(ClientStore::default()));
        let state = Arc::new(RwLock::new(ConnectionState::Connecting));
        let opening_threads = Arc::new(RwLock::new(HashSet::new()));
        let visible = Arc::new(AtomicBool::new(true));
        let shutdown = Arc::new(Notify::new());
        let next_id = Arc::new(AtomicU64::new(1));

        let client = Arc::new(Self {
            server: server.clone(),
            session: session.clone(),
            http,
            cmd_tx,
            events_tx: events_tx.clone(),
            store: store.clone(),
            state: state.clone(),
            opening_threads: opening_threads.clone(),
            visible: visible.clone(),
            shutdown: shutdown.clone(),
        });

        let weak = Arc::downgrade(&client);
        tokio::spawn(supervisor_loop(
            SupervisorArgs {
                server,
                session,
                client_name,
                cmd_rx,
                events_tx,
                store,
                state,
                opening_threads,
                visible,
                shutdown,
                next_id,
            },
            weak,
        ));

        Ok(client)
    }

    pub fn server(&self) -> &ServerUrl {
        &self.server
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ClientNotification> {
        self.events_tx.subscribe()
    }

    pub fn connection_state(&self) -> ConnectionState {
        self.state.read().unwrap().clone()
    }

    pub fn store(&self) -> &Arc<RwLock<ClientStore>> {
        &self.store
    }

    pub fn timeline_snapshot(&self, thread_id: &str) -> Option<ThreadTimeline> {
        self.store
            .read()
            .unwrap()
            .open_threads
            .get(thread_id)
            .cloned()
    }

    pub fn set_visible(&self, visible: bool) {
        self.visible.store(visible, Ordering::SeqCst);
        let _ = self.cmd_tx.send(Command::SetVisible(visible));
    }

    pub fn probe_connection(&self, reset_backoff: bool) {
        let _ = self.cmd_tx.send(Command::Probe { reset_backoff });
    }

    pub fn disconnect(&self) {
        let _ = self.cmd_tx.send(Command::Disconnect);
        self.shutdown.notify_waiters();
    }

    pub async fn call<P: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: &P,
    ) -> Result<R> {
        self.call_with_timeout(method, params, DEFAULT_RPC_TIMEOUT)
            .await
    }

    pub async fn call_with_timeout<P: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: &P,
        timeout: Duration,
    ) -> Result<R> {
        let value =
            serde_json::to_value(params).map_err(|err| ClientError::Protocol(err.to_string()))?;
        let (tx, rx) = oneshot::channel();
        self.cmd_tx
            .send(Command::Rpc {
                method: method.to_owned(),
                params: value,
                reply: tx,
            })
            .map_err(|_| ClientError::Disconnected)?;
        let raw = tokio::time::timeout(timeout, rx)
            .await
            .map_err(|_| ClientError::Timeout)?
            .map_err(|_| ClientError::Disconnected)??;
        serde_json::from_value(raw).map_err(|err| ClientError::Protocol(err.to_string()))
    }

    // --- Typed RPC methods ---------------------------------------------------------------------

    pub async fn agents_list(&self) -> Result<AgentsResult> {
        let result: AgentsResult = self.call("agents.list", &Empty {}).await?;
        self.store
            .write()
            .unwrap()
            .set_agents(result.agents.clone());
        let _ = self.events_tx.send(ClientNotification::AgentsUpdated);
        Ok(result)
    }

    pub async fn agents_refresh(&self) -> Result<AgentsResult> {
        let result: AgentsResult = self.call("agents.refresh", &Empty {}).await?;
        self.store
            .write()
            .unwrap()
            .set_agents(result.agents.clone());
        let _ = self.events_tx.send(ClientNotification::AgentsUpdated);
        Ok(result)
    }

    pub async fn agents_options(&self, params: AgentOptionsParams) -> Result<AgentOptionsResult> {
        self.call("agents.options", &params).await
    }

    pub async fn agents_mentions(
        &self,
        params: AgentMentionsParams,
    ) -> Result<AgentMentionsResult> {
        self.call("agents.mentions", &params).await
    }

    pub async fn projects_list(&self) -> Result<ProjectsResult> {
        let result: ProjectsResult = self.call("projects.list", &Empty {}).await?;
        self.store
            .write()
            .unwrap()
            .set_projects(result.projects.clone());
        let _ = self.events_tx.send(ClientNotification::ProjectsUpdated);
        Ok(result)
    }

    pub async fn projects_add(&self, path: String) -> Result<Project> {
        self.call("projects.add", &ProjectAddParams { path }).await
    }

    pub async fn projects_remove(&self, path: String) -> Result<()> {
        let _: Empty = self
            .call("projects.remove", &ProjectAddParams { path })
            .await?;
        Ok(())
    }

    pub async fn projects_update(&self, params: ProjectUpdateParams) -> Result<Project> {
        self.call("projects.update", &params).await
    }

    pub async fn projects_archive_threads(
        &self,
        params: ProjectArchiveParams,
    ) -> Result<ProjectArchiveResult> {
        self.call("projects.archiveThreads", &params).await
    }

    pub async fn threads_list(&self, params: ThreadsListParams) -> Result<ThreadsListResult> {
        let replace = params.cursor.is_none()
            && params.project_path.is_none()
            && params.agent_ids.is_none()
            && params.sources.is_none()
            && params.parent_id.is_none()
            && !params.include_archived.unwrap_or(false)
            && !params.include_internal.unwrap_or(false);
        let result: ThreadsListResult = self.call("threads.list", &params).await?;
        {
            let mut store = self.store.write().unwrap();
            if replace {
                store.replace_threads(result.threads.clone());
            } else {
                store.merge_threads(result.threads.clone());
            }
        }
        let _ = self.events_tx.send(ClientNotification::ThreadsUpdated);
        Ok(result)
    }

    pub async fn threads_active(&self) -> Result<ThreadsListResult> {
        let result: ThreadsListResult = self.call("threads.active", &Empty {}).await?;
        self.store
            .write()
            .unwrap()
            .set_active_threads(result.threads.clone());
        let _ = self.events_tx.send(ClientNotification::ThreadsUpdated);
        Ok(result)
    }

    pub async fn threads_open(
        &self,
        thread_id: String,
        limit: Option<u32>,
    ) -> Result<ThreadOpenResult> {
        self.threads_open_with_options(thread_id, limit, Some(true))
            .await
    }

    pub async fn threads_open_with_options(
        &self,
        thread_id: String,
        limit: Option<u32>,
        collapsed: Option<bool>,
    ) -> Result<ThreadOpenResult> {
        self.opening_threads
            .write()
            .unwrap()
            .insert(thread_id.clone());
        let res: Result<ThreadOpenResult> = self
            .call(
                "threads.open",
                &ThreadOpenParams {
                    thread_id: thread_id.clone(),
                    limit,
                    collapsed,
                },
            )
            .await;
        self.opening_threads.write().unwrap().remove(&thread_id);
        let result = res?;
        self.store.write().unwrap().open_thread(result.clone());
        let _ = self
            .events_tx
            .send(ClientNotification::TimelineUpdated { thread_id });
        Ok(result)
    }

    pub async fn threads_item(&self, thread_id: String, item_id: String) -> Result<Item> {
        let result: ThreadItemResult = self
            .call(
                "threads.item",
                &ThreadItemParams {
                    thread_id: thread_id.clone(),
                    item_id,
                },
            )
            .await?;
        if let Some(tl) = self.store.write().unwrap().open_threads.get_mut(&thread_id) {
            tl.replace_item(result.item.clone());
        }
        let _ = self
            .events_tx
            .send(ClientNotification::TimelineUpdated { thread_id });
        Ok(result.item)
    }

    pub async fn threads_close(&self, thread_id: String) -> Result<()> {
        self.store.write().unwrap().close_thread(&thread_id);
        let _: Empty = self
            .call("threads.close", &ThreadIdParams { thread_id })
            .await?;
        Ok(())
    }

    pub async fn threads_load_older(
        &self,
        thread_id: String,
        limit: Option<u32>,
    ) -> Result<ThreadItemsResult> {
        let before = self
            .store
            .read()
            .unwrap()
            .open_threads
            .get(&thread_id)
            .and_then(ThreadTimeline::oldest_ordinal)
            .ok_or_else(|| ClientError::Protocol("thread is not open".into()))?;
        let page: ThreadItemsResult = self
            .call(
                "threads.items",
                &ThreadItemsParams {
                    thread_id: thread_id.clone(),
                    before,
                    after: None,
                    limit,
                    collapsed: Some(true),
                },
            )
            .await?;
        if let Some(tl) = self.store.write().unwrap().open_threads.get_mut(&thread_id) {
            tl.merge_older_page(page.clone());
        }
        let _ = self
            .events_tx
            .send(ClientNotification::TimelineUpdated { thread_id });
        Ok(page)
    }

    pub async fn threads_items_raw(&self, params: ThreadItemsParams) -> Result<ThreadItemsResult> {
        self.call("threads.items", &params).await
    }

    pub async fn threads_find(&self, params: ThreadFindParams) -> Result<ThreadFindResult> {
        self.call("threads.find", &params).await
    }

    pub async fn threads_turns(&self, thread_id: String) -> Result<ThreadTurnsResult> {
        self.call("threads.turns", &ThreadIdParams { thread_id })
            .await
    }

    pub async fn threads_start(&self, params: ThreadStartParams) -> Result<ThreadSummary> {
        let result: ThreadResult = self
            .call_with_timeout("threads.start", &params, Duration::from_secs(60))
            .await?;
        let _ = self.threads_open(result.thread.id.clone(), None).await;
        Ok(result.thread)
    }

    pub async fn threads_send(&self, params: ThreadSendParams) -> Result<()> {
        let _: Empty = self
            .call_with_timeout("threads.send", &params, Duration::from_secs(60))
            .await?;
        Ok(())
    }

    pub async fn threads_cancel_send(&self, client_message_id: String) -> Result<bool> {
        let res: ThreadCancelSendResult = self
            .call(
                "threads.cancelSend",
                &ThreadCancelSendParams { client_message_id },
            )
            .await?;
        Ok(res.cancelled)
    }

    pub async fn threads_cancel_queued(
        &self,
        thread_id: String,
        queue_id: String,
    ) -> Result<ThreadQueueCancelResult> {
        self.call(
            "threads.cancelQueued",
            &ThreadQueueCancelParams {
                thread_id,
                queue_id,
            },
        )
        .await
    }

    pub async fn threads_interrupt(&self, thread_id: String) -> Result<()> {
        let _: Empty = self
            .call("threads.interrupt", &ThreadIdParams { thread_id })
            .await?;
        Ok(())
    }

    pub async fn threads_set_option(&self, params: ThreadSetOptionParams) -> Result<OptionsResult> {
        self.call("threads.setOption", &params).await
    }

    pub async fn threads_respond(&self, params: ThreadRespondParams) -> Result<()> {
        let _: Empty = self.call("threads.respond", &params).await?;
        Ok(())
    }

    pub async fn threads_fork(&self, params: ThreadForkParams) -> Result<ThreadSummary> {
        let result: ThreadResult = self.call("threads.fork", &params).await?;
        let _ = self.threads_open(result.thread.id.clone(), None).await;
        Ok(result.thread)
    }

    pub async fn threads_rollback(&self, params: ThreadRollbackParams) -> Result<ThreadOpenResult> {
        let thread_id = params.thread_id.clone();
        let open: ThreadOpenResult = self.call("threads.rollback", &params).await?;
        self.store.write().unwrap().open_thread(open.clone());
        let _ = self
            .events_tx
            .send(ClientNotification::TimelineUpdated { thread_id });
        Ok(open)
    }

    pub async fn threads_rewind_files(
        &self,
        params: ThreadRewindFilesParams,
    ) -> Result<RewindFilesResult> {
        self.call("threads.rewindFiles", &params).await
    }

    pub async fn threads_side_question(
        &self,
        params: ThreadSideQuestionParams,
    ) -> Result<ThreadSideQuestionResult> {
        self.call_with_timeout("threads.sideQuestion", &params, Duration::from_secs(90))
            .await
    }

    pub async fn threads_clear_side_answers(&self, thread_id: String) -> Result<()> {
        let _: Empty = self
            .call(
                "threads.clearSideAnswers",
                &ThreadIdParams {
                    thread_id: thread_id.clone(),
                },
            )
            .await?;
        if let Some(tl) = self.store.write().unwrap().open_threads.get_mut(&thread_id) {
            tl.side_answers.clear();
        }
        let _ = self
            .events_tx
            .send(ClientNotification::TimelineUpdated { thread_id });
        Ok(())
    }

    pub async fn threads_attach(&self, thread_id: String) -> Result<()> {
        let _: Empty = self
            .call_with_timeout(
                "threads.attach",
                &ThreadIdParams { thread_id },
                Duration::from_secs(60),
            )
            .await?;
        Ok(())
    }

    pub async fn threads_update(&self, params: ThreadUpdateParams) -> Result<ThreadSummary> {
        let result: ThreadResult = self.call("threads.update", &params).await?;
        Ok(result.thread)
    }

    pub async fn threads_acknowledge_failure(
        &self,
        thread_id: String,
        failure_id: String,
    ) -> Result<ThreadSummary> {
        let result: ThreadResult = self
            .call(
                "threads.acknowledgeFailure",
                &ThreadAcknowledgeFailureParams {
                    thread_id,
                    failure_id,
                },
            )
            .await?;
        Ok(result.thread)
    }

    pub async fn threads_detach(&self, thread_id: String, force: bool) -> Result<()> {
        let _: Empty = self
            .call(
                "threads.detach",
                &ThreadDetachParams {
                    thread_id,
                    force: Some(force),
                },
            )
            .await?;
        Ok(())
    }

    pub async fn threads_delete_preview(&self, thread_id: String) -> Result<Vec<String>> {
        self.call("threads.deletePreview", &ThreadIdParams { thread_id })
            .await
    }

    pub async fn threads_delete(&self, thread_id: String, child_ids: Vec<String>) -> Result<()> {
        let _: Empty = self
            .call(
                "threads.delete",
                &ThreadDeleteParams {
                    thread_id,
                    child_ids,
                },
            )
            .await?;
        Ok(())
    }

    pub async fn threads_raw(
        &self,
        thread_id: String,
        limit: Option<u32>,
    ) -> Result<ThreadRawResult> {
        self.call("threads.raw", &ThreadRawParams { thread_id, limit })
            .await
    }

    pub async fn search_threads(&self, params: SearchParams) -> Result<SearchResult> {
        self.call("search.threads", &params).await
    }

    pub async fn fs_list(&self, path: Option<String>) -> Result<FsListResult> {
        self.call("fs.list", &FsListParams { path }).await
    }

    pub async fn fs_find(&self, params: FsFindParams) -> Result<FsFindResult> {
        self.call("fs.find", &params).await
    }

    pub async fn workspace_git_status(&self, cwd: String) -> Result<GitStatusResult> {
        self.call("workspace.gitStatus", &WorkspacePathParams { cwd })
            .await
    }

    pub async fn workspace_git_diff(&self, cwd: String, path: String) -> Result<GitDiffResult> {
        self.call("workspace.gitDiff", &GitDiffParams { cwd, path })
            .await
    }

    pub async fn workspace_read_file(
        &self,
        cwd: String,
        path: String,
    ) -> Result<WorkspaceFileResult> {
        self.call(
            "workspace.readFile",
            &WorkspaceFileParams {
                cwd,
                path,
                workspace_only: Some(true),
            },
        )
        .await
    }

    pub async fn workspace_worktrees(&self, cwd: String) -> Result<WorktreesResult> {
        self.call("workspace.worktrees", &WorkspacePathParams { cwd })
            .await
    }

    pub async fn workspace_fetch_pdf(&self, cwd: &str, path: &str) -> Result<Vec<u8>> {
        self.http
            .fetch_workspace_pdf(&self.server, &self.session, cwd, path)
            .await
    }

    pub async fn voice_status(&self) -> Result<VoiceStatus> {
        self.call("voice.status", &Empty {}).await
    }

    pub async fn voice_warmup(&self, context_terms: Option<Vec<String>>) -> Result<()> {
        let _: Empty = self
            .call("voice.warmup", &VoiceWarmupParams { context_terms })
            .await?;
        Ok(())
    }

    pub async fn voice_transcribe(
        &self,
        params: VoiceTranscribeParams,
    ) -> Result<VoiceTranscribeResult> {
        self.call_with_timeout("voice.transcribe", &params, Duration::from_secs(90))
            .await
    }

    pub async fn voice_cleanup(&self, params: VoiceCleanupParams) -> Result<VoiceCleanupResult> {
        self.call_with_timeout("voice.cleanup", &params, Duration::from_secs(60))
            .await
    }

    pub async fn settings_get(&self) -> Result<Settings> {
        self.call("settings.get", &Empty {}).await
    }

    pub async fn settings_update(&self, patch: Value) -> Result<Settings> {
        self.call("settings.update", &SettingsUpdateParams { patch })
            .await
    }

    pub async fn prefs_get(&self) -> Result<Prefs> {
        self.call("prefs.get", &Empty {}).await
    }

    pub async fn prefs_set(&self, prefs: Value) -> Result<()> {
        let _: Empty = self.call("prefs.set", &Prefs { prefs }).await?;
        Ok(())
    }

    pub async fn remote_status(&self) -> Result<RemoteStatus> {
        self.call("remote.status", &Empty {}).await
    }

    pub async fn remote_revoke_device(&self, device_id: String) -> Result<RemoteStatus> {
        self.call("remote.revokeDevice", &RemoteRevokeParams { device_id })
            .await
    }

    pub async fn refresh_all(&self) {
        let _ = self.agents_list().await;
        let _ = self.projects_list().await;
        let _ = self.threads_active().await;
        let _ = self.threads_list(ThreadsListParams::default()).await;
        let subscribed: Vec<String> = self
            .store
            .read()
            .unwrap()
            .open_threads
            .keys()
            .cloned()
            .collect();
        for thread_id in subscribed {
            let _ = self.threads_open(thread_id, None).await;
        }
    }
}

struct SupervisorArgs {
    server: ServerUrl,
    session: String,
    client_name: String,
    cmd_rx: mpsc::UnboundedReceiver<Command>,
    events_tx: broadcast::Sender<ClientNotification>,
    store: Arc<RwLock<ClientStore>>,
    state: Arc<RwLock<ConnectionState>>,
    opening_threads: Arc<RwLock<HashSet<String>>>,
    visible: Arc<AtomicBool>,
    shutdown: Arc<Notify>,
    next_id: Arc<AtomicU64>,
}

enum RunOutcome {
    Stopped,
    Unauthorized(String),
    Disconnected(String),
}

async fn supervisor_loop(mut args: SupervisorArgs, weak_client: std::sync::Weak<RemoteClient>) {
    let mut attempt: u32 = 0;
    let mut ever_opened = false;

    loop {
        set_state(&args.state, &args.events_tx, ConnectionState::Connecting);
        let outcome = run_connection(&mut args, &weak_client, &mut ever_opened, &mut attempt).await;

        match outcome {
            RunOutcome::Stopped => {
                set_state(&args.state, &args.events_tx, ConnectionState::Disconnected);
                return;
            }
            RunOutcome::Unauthorized(message) => {
                set_state(
                    &args.state,
                    &args.events_tx,
                    ConnectionState::Unauthorized { message },
                );
                return;
            }
            RunOutcome::Disconnected(reason) => {
                attempt = attempt.saturating_add(1);
                set_state(
                    &args.state,
                    &args.events_tx,
                    ConnectionState::Reconnecting { attempt, reason },
                );
                let delay = backoff_delay(attempt);
                if wait_for_retry(&mut args.cmd_rx, &args.shutdown, delay, &mut attempt).await {
                    set_state(&args.state, &args.events_tx, ConnectionState::Disconnected);
                    return;
                }
            }
        }
    }
}

async fn run_connection(
    args: &mut SupervisorArgs,
    weak_client: &std::sync::Weak<RemoteClient>,
    ever_opened: &mut bool,
    attempt: &mut u32,
) -> RunOutcome {
    let mut request = match args.server.ws_url().into_client_request() {
        Ok(req) => req,
        Err(err) => return RunOutcome::Disconnected(err.to_string()),
    };
    if let Ok(origin) = args.server.origin().parse() {
        request.headers_mut().insert("Origin", origin);
    }

    let ws_config = WebSocketConfig::default()
        .max_message_size(Some(MAX_WS_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_WS_MESSAGE_BYTES));

    let connector = Connector::Rustls(Arc::new(build_rustls_config()));
    let connect_fut =
        connect_async_tls_with_config(request, Some(ws_config), false, Some(connector));
    let (mut ws, _) = match tokio::time::timeout(CONNECT_TIMEOUT, connect_fut).await {
        Ok(Ok(pair)) => pair,
        Ok(Err(err)) => return RunOutcome::Disconnected(err.to_string()),
        Err(_) => return RunOutcome::Disconnected("connection timed out".into()),
    };

    // Perform mandatory `app.hello` handshake before sending any other method.
    let hello_id = args.next_id.fetch_add(1, Ordering::Relaxed);
    let hello_params = HelloParams {
        client_name: args.client_name.clone(),
        protocol_version: PROTOCOL_VERSION,
        session: Some(args.session.clone()),
        compression: Some(vec!["gzip".into()]),
    };
    let hello_req = RpcRequest {
        id: hello_id,
        method: "app.hello".into(),
        params: serde_json::to_value(hello_params).unwrap_or(Value::Null),
    };
    let hello_text = match serde_json::to_string(&hello_req) {
        Ok(text) => text,
        Err(err) => return RunOutcome::Disconnected(err.to_string()),
    };
    if let Err(err) = ws.send(Message::Text(hello_text.into())).await {
        return RunOutcome::Disconnected(err.to_string());
    }

    let app_info = match tokio::time::timeout(CONNECT_TIMEOUT, async {
        while let Some(frame) = ws.next().await {
            let msg = frame.map_err(|err| ClientError::Network(err.to_string()))?;
            let Some(text) = decode_ws_message(msg)? else {
                continue;
            };
            let resp: RpcResponse = serde_json::from_str(&text)
                .map_err(|err| ClientError::Protocol(err.to_string()))?;
            if resp.id != hello_id {
                continue;
            }
            if let Some(err) = resp.error {
                return Err(ClientError::from_rpc(err.code, err.message));
            }
            let result = resp.result.unwrap_or(Value::Null);
            let info: AppInfo = serde_json::from_value(result)
                .map_err(|err| ClientError::Protocol(err.to_string()))?;
            return Ok(info);
        }
        Err(ClientError::Disconnected)
    })
    .await
    {
        Ok(Ok(info)) => info,
        Ok(Err(ClientError::Unauthorized(msg))) => return RunOutcome::Unauthorized(msg),
        Ok(Err(err)) => return RunOutcome::Disconnected(err.to_string()),
        Err(_) => return RunOutcome::Disconnected("app.hello timed out".into()),
    };

    let reconnected = *ever_opened;
    *ever_opened = true;
    args.store.write().unwrap().set_app_info(app_info.clone());
    let _ = args.events_tx.send(ClientNotification::AppInfo(app_info));
    set_state(
        &args.state,
        &args.events_tx,
        ConnectionState::Connected { reconnected },
    );

    // Report current foreground/background visibility right after hello.
    let initial_visible = args.visible.load(Ordering::SeqCst);
    let _ = send_fire_and_forget(
        &mut ws,
        &args.next_id,
        "app.presence",
        &PresenceParams {
            visible: initial_visible,
        },
    )
    .await;

    if reconnected {
        if let Some(client) = weak_client.upgrade() {
            tokio::spawn(async move {
                client.refresh_all().await;
            });
        }
    }

    let (mut ws_sink, mut ws_stream) = ws.split();
    let mut pending: HashMap<u64, oneshot::Sender<Result<Value>>> = HashMap::new();
    let mut heartbeat_id: Option<u64> = None;
    let mut dirty_delta_threads: HashSet<String> = HashSet::new();

    let connected_at = Instant::now();
    let mut stability_reset = false;
    let mut heartbeat_timer = tokio::time::interval(HEARTBEAT_INTERVAL);
    heartbeat_timer.reset();
    let mut delta_flush = tokio::time::interval(DELTA_COALESCE_INTERVAL);
    delta_flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut heartbeat_deadline: Option<tokio::time::Instant> = None;

    let outcome = loop {
        if !stability_reset && connected_at.elapsed() >= STABLE_CONNECTION_DURATION {
            *attempt = 0;
            stability_reset = true;
        }

        let heartbeat_timeout_fut = async {
            match heartbeat_deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };

        tokio::select! {
            _ = args.shutdown.notified() => {
                let _ = ws_sink.send(Message::Close(None)).await;
                break RunOutcome::Stopped;
            }
            _ = heartbeat_timeout_fut => {
                let _ = ws_sink.send(Message::Close(Some(CloseFrame {
                    code: CloseCode::Library(HEARTBEAT_TIMEOUT_CLOSE_CODE),
                    reason: "heartbeat timeout".into(),
                }))).await;
                break RunOutcome::Disconnected("heartbeat timed out".into());
            }
            _ = heartbeat_timer.tick() => {
                if heartbeat_id.is_none() {
                    let id = args.next_id.fetch_add(1, Ordering::Relaxed);
                    let ping = json!({ "id": id, "method": "app.ping", "params": {} });
                    if let Err(err) = ws_sink.send(Message::Text(ping.to_string().into())).await {
                        break RunOutcome::Disconnected(err.to_string());
                    }
                    heartbeat_id = Some(id);
                    heartbeat_deadline = Some(tokio::time::Instant::now() + HEARTBEAT_TIMEOUT);
                }
            }
            _ = delta_flush.tick(), if !dirty_delta_threads.is_empty() => {
                for thread_id in dirty_delta_threads.drain() {
                    let _ = args.events_tx.send(ClientNotification::TimelineUpdated { thread_id });
                }
            }
            cmd = args.cmd_rx.recv() => {
                match cmd {
                    Some(Command::Disconnect) | None => {
                        let _ = ws_sink.send(Message::Close(None)).await;
                        break RunOutcome::Stopped;
                    }
                    Some(Command::SetVisible(visible)) => {
                        let id = args.next_id.fetch_add(1, Ordering::Relaxed);
                        let req = RpcRequest {
                            id,
                            method: "app.presence".into(),
                            params: serde_json::to_value(PresenceParams { visible }).unwrap_or(Value::Null),
                        };
                        if let Ok(text) = serde_json::to_string(&req) {
                            if let Err(err) = ws_sink.send(Message::Text(text.into())).await {
                                break RunOutcome::Disconnected(err.to_string());
                            }
                        }
                    }
                    Some(Command::Probe { .. }) => {
                        if heartbeat_id.is_none() {
                            let id = args.next_id.fetch_add(1, Ordering::Relaxed);
                            let ping = json!({ "id": id, "method": "app.ping", "params": {} });
                            if let Err(err) = ws_sink.send(Message::Text(ping.to_string().into())).await {
                                break RunOutcome::Disconnected(err.to_string());
                            }
                            heartbeat_id = Some(id);
                            heartbeat_deadline = Some(tokio::time::Instant::now() + HEARTBEAT_TIMEOUT);
                        }
                    }
                    Some(Command::Rpc { method, params, reply }) => {
                        let id = args.next_id.fetch_add(1, Ordering::Relaxed);
                        let req = RpcRequest { id, method, params };
                        match serde_json::to_string(&req) {
                            Ok(text) => {
                                pending.insert(id, reply);
                                if let Err(err) = ws_sink.send(Message::Text(text.into())).await {
                                    if let Some(reply) = pending.remove(&id) {
                                        let _ = reply.send(Err(ClientError::Disconnected));
                                    }
                                    break RunOutcome::Disconnected(err.to_string());
                                }
                            }
                            Err(err) => {
                                let _ = reply.send(Err(ClientError::Protocol(err.to_string())));
                            }
                        }
                    }
                }
            }
            incoming = ws_stream.next() => {
                match incoming {
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = ws_sink.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Close(frame))) => {
                        let reason = frame
                            .map(|f| format!("closed ({}): {}", f.code, f.reason))
                            .unwrap_or_else(|| "server closed connection".into());
                        break RunOutcome::Disconnected(reason);
                    }
                    Some(Ok(msg)) => {
                        heartbeat_timer.reset();
                        let decoded = match decode_ws_message(msg) {
                            Ok(Some(text)) => text,
                            Ok(None) => continue,
                            Err(err) => break RunOutcome::Disconnected(err.to_string()),
                        };
                        handle_text_frame(
                            &decoded,
                            args,
                            weak_client,
                            &mut pending,
                            &mut heartbeat_id,
                            &mut heartbeat_deadline,
                            &mut dirty_delta_threads,
                        );
                    }
                    Some(Err(err)) => {
                        break RunOutcome::Disconnected(err.to_string());
                    }
                    None => {
                        break RunOutcome::Disconnected("stream ended".into());
                    }
                }
            }
        }
    };

    for (_, reply) in pending.drain() {
        let _ = reply.send(Err(ClientError::Disconnected));
    }
    for thread_id in dirty_delta_threads.drain() {
        let _ = args
            .events_tx
            .send(ClientNotification::TimelineUpdated { thread_id });
    }
    outcome
}

fn handle_text_frame(
    text: &str,
    args: &SupervisorArgs,
    weak_client: &std::sync::Weak<RemoteClient>,
    pending: &mut HashMap<u64, oneshot::Sender<Result<Value>>>,
    heartbeat_id: &mut Option<u64>,
    heartbeat_deadline: &mut Option<tokio::time::Instant>,
    dirty_delta_threads: &mut HashSet<String>,
) {
    let Ok(raw) = serde_json::from_str::<Value>(text) else {
        return;
    };

    if let Some(id) = raw.get("id").and_then(Value::as_u64) {
        if *heartbeat_id == Some(id) {
            *heartbeat_id = None;
            *heartbeat_deadline = None;
            return;
        }
        if let Some(reply) = pending.remove(&id) {
            match serde_json::from_value::<RpcResponse>(raw) {
                Ok(resp) => {
                    if let Some(err) = resp.error {
                        let _ = reply.send(Err(ClientError::from_rpc(err.code, err.message)));
                    } else {
                        let _ = reply.send(Ok(resp.result.unwrap_or(Value::Null)));
                    }
                }
                Err(err) => {
                    let _ = reply.send(Err(ClientError::Protocol(err.to_string())));
                }
            }
        }
        return;
    }

    if raw.get("event").is_some() {
        if let Ok(event) = serde_json::from_value::<ServerEvent>(raw) {
            let effects = args.store.write().unwrap().apply_server_event(event);
            if effects.resync_required {
                if let Some(client) = weak_client.upgrade() {
                    tokio::spawn(async move {
                        client.refresh_all().await;
                    });
                }
            }
            if let Some(thread_id) = effects.gap_thread_id {
                // Reopen a thread only once while an open is already in flight (matches Verre #38).
                let already_opening = args.opening_threads.read().unwrap().contains(&thread_id);
                if !already_opening {
                    if let Some(client) = weak_client.upgrade() {
                        tokio::spawn(async move {
                            let _ = client.threads_open(thread_id, None).await;
                        });
                    }
                }
            }
            if let Some(thread_id) = effects.timeline_changed {
                dirty_delta_threads.remove(&thread_id);
                let _ = args
                    .events_tx
                    .send(ClientNotification::TimelineUpdated { thread_id });
            }
            if let Some(thread_id) = effects.timeline_delta {
                dirty_delta_threads.insert(thread_id);
            }
            if effects.threads_changed {
                let _ = args.events_tx.send(ClientNotification::ThreadsUpdated);
            }
            if effects.agents_changed {
                let _ = args.events_tx.send(ClientNotification::AgentsUpdated);
            }
            if let Some(agent_id) = effects.options_invalidated_agent {
                let _ = args
                    .events_tx
                    .send(ClientNotification::AgentOptionsInvalidated { agent_id });
            }
            if effects.projects_changed {
                let _ = args.events_tx.send(ClientNotification::ProjectsUpdated);
            }
            for alert in effects.alerts {
                let _ = args.events_tx.send(ClientNotification::Alert(alert));
            }
        }
    }
}

async fn wait_for_retry(
    cmd_rx: &mut mpsc::UnboundedReceiver<Command>,
    shutdown: &Notify,
    delay: Duration,
    attempt: &mut u32,
) -> bool {
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = shutdown.notified() => return true,
            _ = &mut sleep => return false,
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(Command::Disconnect) | None => return true,
                    Some(Command::Probe { reset_backoff }) => {
                        if reset_backoff {
                            *attempt = 0;
                        }
                        return false;
                    }
                    Some(Command::Rpc { reply, .. }) => {
                        let _ = reply.send(Err(ClientError::Disconnected));
                    }
                    Some(Command::SetVisible(_)) => {}
                }
            }
        }
    }
}

async fn send_fire_and_forget<S, P>(
    ws: &mut S,
    next_id: &AtomicU64,
    method: &str,
    params: &P,
) -> Result<()>
where
    S: SinkExt<Message> + Unpin,
    S::Error: std::fmt::Display,
    P: Serialize,
{
    let id = next_id.fetch_add(1, Ordering::Relaxed);
    let req = RpcRequest {
        id,
        method: method.to_owned(),
        params: serde_json::to_value(params).unwrap_or(Value::Null),
    };
    let text = serde_json::to_string(&req).map_err(|err| ClientError::Protocol(err.to_string()))?;
    ws.send(Message::Text(text.into()))
        .await
        .map_err(|err| ClientError::Network(err.to_string()))
}

fn decode_ws_message(msg: Message) -> Result<Option<String>> {
    match msg {
        Message::Text(text) => Ok(Some(text.to_string())),
        Message::Binary(bytes) => {
            let mut decoder = GzDecoder::new(&bytes[..]).take(MAX_GZIP_OUTPUT_BYTES + 1);
            let mut out = Vec::new();
            decoder
                .read_to_end(&mut out)
                .map_err(|err| ClientError::Protocol(format!("gzip decode failed: {err}")))?;
            if out.len() as u64 > MAX_GZIP_OUTPUT_BYTES {
                return Err(ClientError::Protocol(
                    "decompressed WebSocket frame exceeds size cap".into(),
                ));
            }
            let text = String::from_utf8(out)
                .map_err(|err| ClientError::Protocol(format!("invalid UTF-8 frame: {err}")))?;
            Ok(Some(text))
        }
        Message::Pong(_) | Message::Ping(_) | Message::Frame(_) => Ok(None),
        Message::Close(_) => Err(ClientError::Disconnected),
    }
}

fn backoff_delay(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(6);
    let base = 500u64.saturating_mul(1u64 << shift).min(MAX_BACKOFF_MS);
    let mut jitter_byte = [0u8; 1];
    let _ = getrandom::fill(&mut jitter_byte);
    // Jitter in [0.75, 1.25] matching apps/web/src/api/ws.ts.
    let factor = 0.75 + (f64::from(jitter_byte[0]) / 255.0) * 0.5;
    Duration::from_millis((base as f64 * factor) as u64)
}

fn set_state(
    state: &RwLock<ConnectionState>,
    events_tx: &broadcast::Sender<ClientNotification>,
    next: ConnectionState,
) {
    *state.write().unwrap() = next.clone();
    let _ = events_tx.send(ClientNotification::Connection(next));
}
