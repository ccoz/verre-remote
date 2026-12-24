use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
};

use cpui::Waker;
use tokio::runtime::Runtime;
use verre_client::{
    new_client_message_id, parse_pairing_input, ClientError, ClientNotification, ConnectionState,
    HttpClient, LocalAlert, RemoteClient, ServerUrl, ThreadTimeline,
};
use verre_proto::{
    rpc::{
        AgentMentionsParams, AgentOptionsParams, AgentOptionsResult, AppInfo, FsFindParams,
        FsListResult, GitDiffResult, GitStatusResult, ProjectArchiveParams, ProjectUpdateParams,
        RemoteStatus, RewindFilesResult, SearchHit, SearchParams, ThreadFindMatch,
        ThreadFindParams, ThreadForkParams, ThreadOpenResult, ThreadRespondParams,
        ThreadRewindFilesParams, ThreadRollbackParams, ThreadSendParams, ThreadSetOptionParams,
        ThreadSideQuestionParams, ThreadStartParams, ThreadUpdateParams, WorkspaceFileResult,
    },
    AgentInfo, ContentBlock, MentionTarget, Project, RawEntry, RequestResolution, ThreadSummary,
};

use crate::hosts::HostProfile;

#[derive(Debug, Clone)]
pub struct PairSuccess {
    pub server_url: String,
    pub session: String,
    pub device_name: String,
    pub hostname: Option<String>,
}

#[derive(Debug, Clone)]
pub enum BridgeEvent {
    Connection {
        host_id: String,
        state: ConnectionState,
    },
    AppInfo {
        host_id: String,
        info: AppInfo,
    },
    Snapshot {
        host_id: String,
        agents: Vec<AgentInfo>,
        projects: Vec<Project>,
        threads: Vec<ThreadSummary>,
    },
    TimelineUpdated {
        host_id: String,
        thread_id: String,
        timeline: Box<ThreadTimeline>,
    },
    ThreadOpened {
        host_id: String,
        result: Result<Box<ThreadOpenResult>, String>,
    },
    OlderItemsFinished {
        host_id: String,
        thread_id: String,
        error: Option<String>,
    },
    ThreadStarted {
        host_id: String,
        client_message_id: String,
        cancelled: bool,
        result: Result<ThreadSummary, String>,
    },
    SendFinished {
        host_id: String,
        thread_id: String,
        client_message_id: String,
        cancelled: bool,
        result: Result<(), String>,
    },
    ThreadItemFinished {
        item_id: String,
        error: Option<String>,
    },
    ThreadAttached {
        thread_id: String,
        result: Result<(), String>,
    },
    QueuedRestored {
        thread_id: String,
        content: Vec<ContentBlock>,
    },
    CopyToClipboard {
        text: String,
        toast: String,
    },
    ThreadForked {
        host_id: String,
        result: Result<ThreadSummary, String>,
        draft: Option<Vec<ContentBlock>>,
    },
    ThreadRolledBack {
        host_id: String,
        thread_id: String,
        background_work: bool,
        result: Result<Box<ThreadOpenResult>, String>,
        content: Vec<ContentBlock>,
    },
    RewindFilesFinished {
        thread_id: String,
        user_message_id: String,
        dry_run: bool,
        result: Result<RewindFilesResult, String>,
    },
    SideQuestionFinished {
        thread_id: String,
        question_id: u64,
        result: Result<String, String>,
    },
    ThreadFindResults {
        thread_id: String,
        query: String,
        result: Result<Vec<ThreadFindMatch>, String>,
    },
    ThreadDeletePreviewLoaded {
        thread_id: String,
        result: Result<Vec<String>, String>,
    },
    ThreadDeleted {
        host_id: String,
        thread_id: String,
        result: Result<(), String>,
    },
    AgentOptionsLoaded {
        agent_id: String,
        cwd: Option<String>,
        result: Result<AgentOptionsResult, String>,
    },
    AgentOptionsInvalidated {
        agent_id: String,
    },
    SearchResults {
        query: String,
        result: Result<Vec<SearchHit>, String>,
    },
    FileMentions {
        query: String,
        paths: Vec<String>,
    },
    AgentMentions {
        targets: Vec<MentionTarget>,
    },
    GitStatusLoaded {
        cwd: String,
        result: Result<GitStatusResult, String>,
    },
    GitDiffLoaded {
        path: String,
        result: Result<GitDiffResult, String>,
    },
    FilePreviewLoaded {
        result: Result<WorkspaceFileResult, String>,
    },
    PdfSaved {
        path: String,
        result: Result<PathBuf, String>,
    },
    RawLogLoaded {
        thread_id: String,
        result: Result<Vec<RawEntry>, String>,
    },
    RemoteStatusLoaded {
        result: Result<RemoteStatus, String>,
    },
    HostDirLoaded {
        request_id: u64,
        result: Result<FsListResult, String>,
    },
    ProjectAdded {
        host_id: String,
        result: Result<Project, String>,
    },
    PairFinished {
        result: Result<PairSuccess, String>,
    },
    ActionNotice {
        tone_danger: bool,
        message: String,
    },
    Alert {
        alert: LocalAlert,
    },
}

struct ActiveConnection {
    host_id: String,
    client: Arc<RemoteClient>,
    forward_task: tokio::task::JoinHandle<()>,
}

pub struct ClientBridge {
    runtime: Arc<Runtime>,
    tx: mpsc::Sender<BridgeEvent>,
    rx: mpsc::Receiver<BridgeEvent>,
    waker: Arc<Mutex<Option<Waker>>>,
    active: Arc<Mutex<Option<ActiveConnection>>>,
}

impl ClientBridge {
    pub fn new() -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("verre-remote-io")
            .build()
            .map_err(|e| format!("failed to start async runtime: {e}"))?;
        let (tx, rx) = mpsc::channel();
        Ok(Self {
            runtime: Arc::new(runtime),
            tx,
            rx,
            waker: Arc::new(Mutex::new(None)),
            active: Arc::new(Mutex::new(None)),
        })
    }

    pub fn set_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap() = Some(waker);
    }

    pub fn drain_events(&self) -> Vec<BridgeEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    fn emit(&self, event: BridgeEvent) {
        emit_with(&self.tx, &self.waker, event);
    }

    fn current_client(&self) -> Option<(String, Arc<RemoteClient>)> {
        self.active
            .lock()
            .unwrap()
            .as_ref()
            .map(|conn| (conn.host_id.clone(), conn.client.clone()))
    }

    pub fn disconnect(&self) {
        if let Some(conn) = self.active.lock().unwrap().take() {
            conn.forward_task.abort();
            conn.client.disconnect();
            self.emit(BridgeEvent::Connection {
                host_id: conn.host_id,
                state: ConnectionState::Disconnected,
            });
        }
    }

    pub fn connect(&self, host: HostProfile) {
        self.disconnect();
        let server = match ServerUrl::parse(&host.url) {
            Ok(url) => url,
            Err(err) => {
                self.emit(BridgeEvent::Connection {
                    host_id: host.id,
                    state: ConnectionState::Reconnecting {
                        attempt: 1,
                        reason: err.to_string(),
                    },
                });
                return;
            }
        };

        let host_id = host.id.clone();
        let client_name = host.device_name.clone();
        let session = host.session.clone();
        let client = {
            let _guard = self.runtime.enter();
            match RemoteClient::connect(server, session, client_name) {
                Ok(client) => client,
                Err(err) => {
                    self.emit(BridgeEvent::Connection {
                        host_id,
                        state: ConnectionState::Reconnecting {
                            attempt: 1,
                            reason: err.to_string(),
                        },
                    });
                    return;
                }
            }
        };

        let mut sub = client.subscribe();
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        let client_for_task = client.clone();
        let host_id_for_task = host_id.clone();

        let forward_task = self.runtime.spawn(async move {
            emit_with(
                &tx,
                &waker,
                BridgeEvent::Connection {
                    host_id: host_id_for_task.clone(),
                    state: ConnectionState::Connecting,
                },
            );
            loop {
                match sub.recv().await {
                    Ok(ClientNotification::Connection(state)) => {
                        if matches!(state, ConnectionState::Connected { reconnected: false }) {
                            let c = client_for_task.clone();
                            tokio::spawn(async move {
                                c.refresh_all().await;
                            });
                        }
                        emit_with(
                            &tx,
                            &waker,
                            BridgeEvent::Connection {
                                host_id: host_id_for_task.clone(),
                                state,
                            },
                        );
                    }
                    Ok(ClientNotification::AppInfo(info)) => {
                        emit_with(
                            &tx,
                            &waker,
                            BridgeEvent::AppInfo {
                                host_id: host_id_for_task.clone(),
                                info,
                            },
                        );
                    }
                    Ok(
                        ClientNotification::AgentsUpdated
                        | ClientNotification::ProjectsUpdated
                        | ClientNotification::ThreadsUpdated,
                    ) => {
                        let (agents, projects, threads) = {
                            let guard = client_for_task.store().read().unwrap();
                            let mut list: Vec<ThreadSummary> =
                                guard.threads.values().cloned().collect();
                            list.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
                            (guard.agents.clone(), guard.projects.clone(), list)
                        };
                        emit_with(
                            &tx,
                            &waker,
                            BridgeEvent::Snapshot {
                                host_id: host_id_for_task.clone(),
                                agents,
                                projects,
                                threads,
                            },
                        );
                    }
                    Ok(ClientNotification::AgentOptionsInvalidated { agent_id }) => {
                        emit_with(
                            &tx,
                            &waker,
                            BridgeEvent::AgentOptionsInvalidated { agent_id },
                        );
                    }
                    Ok(ClientNotification::TimelineUpdated { thread_id }) => {
                        if let Some(timeline) = client_for_task.timeline_snapshot(&thread_id) {
                            emit_with(
                                &tx,
                                &waker,
                                BridgeEvent::TimelineUpdated {
                                    host_id: host_id_for_task.clone(),
                                    thread_id,
                                    timeline: Box::new(timeline),
                                },
                            );
                        }
                    }
                    Ok(ClientNotification::Alert(alert)) => {
                        emit_with(&tx, &waker, BridgeEvent::Alert { alert });
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let (agents, projects, threads) = {
                            let guard = client_for_task.store().read().unwrap();
                            let mut list: Vec<ThreadSummary> =
                                guard.threads.values().cloned().collect();
                            list.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
                            (guard.agents.clone(), guard.projects.clone(), list)
                        };
                        emit_with(
                            &tx,
                            &waker,
                            BridgeEvent::Snapshot {
                                host_id: host_id_for_task.clone(),
                                agents,
                                projects,
                                threads,
                            },
                        );
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        *self.active.lock().unwrap() = Some(ActiveConnection {
            host_id,
            client,
            forward_task,
        });
    }

    pub fn set_visible(&self, visible: bool) {
        if let Some((_, client)) = self.current_client() {
            client.set_visible(visible);
        }
    }

    pub fn probe_connection(&self, reset_backoff: bool) {
        if let Some((_, client)) = self.current_client() {
            client.probe_connection(reset_backoff);
        }
    }

    pub fn pair_host(
        &self,
        raw_address: String,
        manual_code: String,
        device_name: String,
        proposed_session: Option<String>,
    ) {
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let outcome = async {
                let parsed = parse_pairing_input(&raw_address).map_err(|e| e.to_string())?;
                let code = if !manual_code.trim().is_empty() {
                    manual_code.trim().to_owned()
                } else if let Some(c) = parsed.code {
                    c
                } else {
                    return Err("Enter a pairing code or paste a #pair= link".into());
                };
                let http = HttpClient::new().map_err(|e| e.to_string())?;
                let health = http.health(&parsed.server).await.ok();
                let auth = http
                    .pair(
                        &parsed.server,
                        &code,
                        device_name.trim(),
                        proposed_session.as_deref(),
                    )
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(PairSuccess {
                    server_url: parsed.server.origin().to_owned(),
                    session: auth.session,
                    device_name: device_name.trim().to_owned(),
                    hostname: health.map(|_| parsed.server.authority().to_owned()),
                })
            }
            .await;
            emit_with(&tx, &waker, BridgeEvent::PairFinished { result: outcome });
        });
    }

    pub fn refresh_all(&self) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        self.runtime.spawn(async move {
            client.refresh_all().await;
        });
    }

    pub fn refresh_agents(&self) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            if let Err(err) = client.agents_refresh().await {
                emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Could not refresh agents: {err}"),
                    },
                );
            }
        });
    }

    pub fn open_thread(&self, thread_id: String) {
        let Some((host_id, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .threads_open(thread_id, Some(200))
                .await
                .map(Box::new)
                .map_err(|e| e.to_string());
            emit_with(&tx, &waker, BridgeEvent::ThreadOpened { host_id, result });
        });
    }

    pub fn load_older_items(&self, thread_id: String) {
        let Some((host_id, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let error = client
                .threads_load_older(thread_id.clone(), Some(100))
                .await
                .err()
                .map(|err| err.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::OlderItemsFinished {
                    host_id,
                    thread_id,
                    error,
                },
            );
        });
    }

    pub fn fetch_thread_item(&self, thread_id: String, item_id: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let error = client
                .threads_item(thread_id.clone(), item_id.clone())
                .await
                .err()
                .map(|err| err.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::ThreadItemFinished { item_id, error },
            );
        });
    }

    pub fn attach_thread(&self, thread_id: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .threads_attach(thread_id.clone())
                .await
                .map_err(|e| e.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::ThreadAttached { thread_id, result },
            );
        });
    }

    pub fn clear_side_answers(&self, thread_id: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            if let Err(err) = client.threads_clear_side_answers(thread_id).await {
                emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Could not clear side answers: {err}"),
                    },
                );
            }
        });
    }

    pub fn copy_thread_markdown(&self, thread_id: String, agent_name: String, toast: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            match client
                .threads_open_with_options(thread_id, Some(500), Some(false))
                .await
            {
                Ok(open) => {
                    let tl = ThreadTimeline::from_open(open);
                    let md = crate::ui::timeline::format_thread_as_markdown(&tl, &agent_name);
                    emit_with(
                        &tx,
                        &waker,
                        BridgeEvent::CopyToClipboard { text: md, toast },
                    );
                }
                Err(err) => {
                    emit_with(
                        &tx,
                        &waker,
                        BridgeEvent::ActionNotice {
                            tone_danger: true,
                            message: format!("Could not copy conversation: {err}"),
                        },
                    );
                }
            }
        });
    }

    pub fn start_thread(
        &self,
        agent_id: String,
        cwd: String,
        content: Vec<ContentBlock>,
        options: BTreeMap<String, String>,
        existing_client_message_id: Option<String>,
        recover_only: bool,
    ) -> String {
        let client_message_id = existing_client_message_id
            .unwrap_or_else(|| new_client_message_id().unwrap_or_else(|_| "msg".into()));
        let Some((host_id, client)) = self.current_client() else {
            return client_message_id;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        let id_copy = client_message_id.clone();
        self.runtime.spawn(async move {
            let res = client
                .threads_start(ThreadStartParams {
                    agent_id,
                    cwd,
                    content,
                    options,
                    client_message_id: Some(id_copy.clone()),
                    recover_only: recover_only.then_some(true),
                })
                .await;
            let cancelled = matches!(res, Err(ClientError::Cancelled(_)));
            let result = res.map_err(|e| e.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::ThreadStarted {
                    host_id,
                    client_message_id: id_copy,
                    cancelled,
                    result,
                },
            );
        });
        client_message_id
    }

    pub fn send_message(
        &self,
        thread_id: String,
        content: Vec<ContentBlock>,
        existing_client_message_id: Option<String>,
        recover_only: bool,
    ) -> String {
        let client_message_id = existing_client_message_id
            .unwrap_or_else(|| new_client_message_id().unwrap_or_else(|_| "msg".into()));
        let Some((host_id, client)) = self.current_client() else {
            return client_message_id;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        let id_copy = client_message_id.clone();
        let tid_copy = thread_id.clone();
        self.runtime.spawn(async move {
            let res = client
                .threads_send(ThreadSendParams {
                    thread_id: tid_copy.clone(),
                    content,
                    client_message_id: Some(id_copy.clone()),
                    recover_only: recover_only.then_some(true),
                })
                .await;
            let cancelled = matches!(res, Err(ClientError::Cancelled(_)));
            let result = res.map_err(|e| e.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::SendFinished {
                    host_id,
                    thread_id: tid_copy,
                    client_message_id: id_copy,
                    cancelled,
                    result,
                },
            );
        });
        client_message_id
    }

    pub fn cancel_send(&self, client_message_id: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            if let Err(err) = client.threads_cancel_send(client_message_id).await {
                emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Could not cancel send: {err}"),
                    },
                );
            }
        });
    }

    /// Returns any queued messages to the composer before stopping the turn (matches Verre #43).
    pub fn interrupt_thread(&self, thread_id: String, queued_ids: Vec<String>) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let mut restored: Vec<ContentBlock> = Vec::new();
            for qid in queued_ids {
                if let Ok(res) = client.threads_cancel_queued(thread_id.clone(), qid).await {
                    if let Some(cancelled) = res.cancelled {
                        restored.extend(cancelled.content);
                    }
                }
            }
            if !restored.is_empty() {
                emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::QueuedRestored {
                        thread_id: thread_id.clone(),
                        content: restored,
                    },
                );
            }
            if let Err(err) = client.threads_interrupt(thread_id).await {
                emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Interrupt failed: {err}"),
                    },
                );
            }
        });
    }

    pub fn cancel_queued(&self, thread_id: String, queue_id: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            match client
                .threads_cancel_queued(thread_id.clone(), queue_id)
                .await
            {
                Ok(res) => {
                    if let Some(cancelled) = res.cancelled {
                        if !cancelled.content.is_empty() {
                            emit_with(
                                &tx,
                                &waker,
                                BridgeEvent::QueuedRestored {
                                    thread_id,
                                    content: cancelled.content,
                                },
                            );
                        }
                    }
                }
                Err(err) => {
                    emit_with(
                        &tx,
                        &waker,
                        BridgeEvent::ActionNotice {
                            tone_danger: true,
                            message: format!("Cancel queued message failed: {err}"),
                        },
                    );
                }
            }
        });
    }

    pub fn respond_request(
        &self,
        thread_id: String,
        request_id: String,
        resolution: RequestResolution,
    ) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            if let Err(err) = client
                .threads_respond(ThreadRespondParams {
                    thread_id,
                    request_id,
                    resolution,
                })
                .await
            {
                emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Could not submit response: {err}"),
                    },
                );
            }
        });
    }

    pub fn set_thread_option(&self, thread_id: String, option_id: String, value: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            if let Err(err) = client
                .threads_set_option(ThreadSetOptionParams {
                    thread_id,
                    option_id,
                    value,
                })
                .await
            {
                emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Could not change option: {err}"),
                    },
                );
            }
        });
    }

    pub fn load_agent_options(
        &self,
        agent_id: String,
        cwd: Option<String>,
        selected: Option<BTreeMap<String, String>>,
        prepare: bool,
    ) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .agents_options(AgentOptionsParams {
                    agent_id: agent_id.clone(),
                    cwd: cwd.clone(),
                    selected,
                    prepare: prepare.then_some(true),
                })
                .await
                .map_err(|e| e.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::AgentOptionsLoaded {
                    agent_id,
                    cwd,
                    result,
                },
            );
        });
    }

    pub fn update_thread(
        &self,
        thread_id: String,
        title: Option<String>,
        archived: Option<bool>,
        pinned: Option<bool>,
    ) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            match client
                .threads_update(ThreadUpdateParams {
                    thread_id,
                    title,
                    archived,
                    pinned,
                })
                .await
            {
                Ok(_) => {}
                Err(err) => emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Update thread failed: {err}"),
                    },
                ),
            }
        });
    }

    pub fn acknowledge_failure(&self, thread_id: String, failure_id: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        self.runtime.spawn(async move {
            let _ = client
                .threads_acknowledge_failure(thread_id, failure_id)
                .await;
        });
    }

    pub fn detach_thread(&self, thread_id: String, force: bool) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            match client.threads_detach(thread_id, force).await {
                Ok(()) => emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: false,
                        message: "Session released on remote host".into(),
                    },
                ),
                Err(err) => emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Could not release session: {err}"),
                    },
                ),
            }
        });
    }

    pub fn fork_thread(
        &self,
        thread_id: String,
        turn_id: Option<String>,
        draft: Option<Vec<ContentBlock>>,
    ) {
        let Some((host_id, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .threads_fork(ThreadForkParams { thread_id, turn_id })
                .await
                .map_err(|e| e.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::ThreadForked {
                    host_id,
                    result,
                    draft,
                },
            );
        });
    }

    pub fn rollback_thread(
        &self,
        thread_id: String,
        before_turn_id: String,
        last_seen_user_message_id: String,
        content: Vec<ContentBlock>,
        allow_background_release: bool,
    ) {
        let Some((host_id, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            match client
                .threads_rollback(ThreadRollbackParams {
                    thread_id: thread_id.clone(),
                    before_turn_id,
                    last_seen_user_message_id,
                    allow_background_release: allow_background_release.then_some(true),
                })
                .await
            {
                Ok(open) => {
                    emit_with(
                        &tx,
                        &waker,
                        BridgeEvent::ThreadRolledBack {
                            host_id,
                            thread_id,
                            background_work: false,
                            result: Ok(Box::new(open)),
                            content,
                        },
                    );
                }
                Err(err) => {
                    let background_work = matches!(err, ClientError::BackgroundWork(_));
                    emit_with(
                        &tx,
                        &waker,
                        BridgeEvent::ThreadRolledBack {
                            host_id,
                            thread_id,
                            background_work,
                            result: Err(err.to_string()),
                            content,
                        },
                    );
                }
            }
        });
    }

    pub fn rewind_files(&self, thread_id: String, user_message_id: String, dry_run: bool) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .threads_rewind_files(ThreadRewindFilesParams {
                    thread_id: thread_id.clone(),
                    user_message_id: user_message_id.clone(),
                    dry_run,
                })
                .await
                .map_err(|e| e.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::RewindFilesFinished {
                    thread_id,
                    user_message_id,
                    dry_run,
                    result,
                },
            );
        });
    }

    pub fn ask_side_question(&self, thread_id: String, question_id: u64, question: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .threads_side_question(ThreadSideQuestionParams {
                    thread_id: thread_id.clone(),
                    question,
                })
                .await
                .map(|r| r.answer)
                .map_err(|e| e.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::SideQuestionFinished {
                    thread_id,
                    question_id,
                    result,
                },
            );
        });
    }

    pub fn search_threads(&self, query: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .search_threads(SearchParams {
                    query: query.clone(),
                    limit: Some(40),
                    include_hidden: Some(false),
                    include_internal: Some(false),
                })
                .await
                .map(|r| r.hits)
                .map_err(|e| e.to_string());
            emit_with(&tx, &waker, BridgeEvent::SearchResults { query, result });
        });
    }

    pub fn find_files(&self, cwd: String, query: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            if let Ok(res) = client
                .fs_find(FsFindParams {
                    cwd,
                    query: query.clone(),
                    limit: Some(15),
                })
                .await
            {
                emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::FileMentions {
                        query,
                        paths: res.paths,
                    },
                );
            }
        });
    }

    pub fn load_agent_mentions(&self, agent_id: String, cwd: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            if let Ok(res) = client
                .agents_mentions(AgentMentionsParams { agent_id, cwd })
                .await
            {
                emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::AgentMentions {
                        targets: res.targets,
                    },
                );
            }
        });
    }

    pub fn load_git_status(&self, cwd: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .workspace_git_status(cwd.clone())
                .await
                .map_err(|e| e.to_string());
            emit_with(&tx, &waker, BridgeEvent::GitStatusLoaded { cwd, result });
        });
    }

    pub fn load_git_diff(&self, cwd: String, path: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .workspace_git_diff(cwd.clone(), path.clone())
                .await
                .map_err(|e| e.to_string());
            emit_with(&tx, &waker, BridgeEvent::GitDiffLoaded { path, result });
        });
    }

    pub fn read_workspace_file(&self, cwd: String, path: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .workspace_read_file(cwd.clone(), path.clone())
                .await
                .map_err(|e| e.to_string());
            emit_with(&tx, &waker, BridgeEvent::FilePreviewLoaded { result });
        });
    }

    pub fn download_pdf(&self, cwd: String, path: String, save_to: PathBuf) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = match client.workspace_fetch_pdf(&cwd, &path).await {
                Ok(bytes) => std::fs::write(&save_to, bytes)
                    .map(|()| save_to)
                    .map_err(|e| format!("Could not save PDF: {e}")),
                Err(err) => Err(err.to_string()),
            };
            emit_with(&tx, &waker, BridgeEvent::PdfSaved { path, result });
        });
    }

    pub fn load_raw_log(&self, thread_id: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .threads_raw(thread_id.clone(), Some(500))
                .await
                .map(|r| r.entries)
                .map_err(|e| e.to_string());
            emit_with(&tx, &waker, BridgeEvent::RawLogLoaded { thread_id, result });
        });
    }

    pub fn load_remote_status(&self) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client.remote_status().await.map_err(|e| e.to_string());
            emit_with(&tx, &waker, BridgeEvent::RemoteStatusLoaded { result });
        });
    }

    pub fn revoke_device(&self, device_id: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            match client.remote_revoke_device(device_id).await {
                Ok(_) => emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: false,
                        message: "Device pairing revoked on remote host".into(),
                    },
                ),
                Err(err) => emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Could not revoke device: {err}"),
                    },
                ),
            }
        });
    }

    pub fn list_host_dir(&self, request_id: u64, path: Option<String>) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client.fs_list(path).await.map_err(|e| e.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::HostDirLoaded { request_id, result },
            );
        });
    }

    pub fn add_project(&self, path: String) {
        let Some((host_id, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = match client.projects_add(path).await {
                Ok(project) => {
                    let _ = client.projects_list().await;
                    Ok(project)
                }
                Err(err) => Err(err.to_string()),
            };
            emit_with(&tx, &waker, BridgeEvent::ProjectAdded { host_id, result });
        });
    }

    pub fn remove_project(&self, path: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            match client.projects_remove(path).await {
                Ok(()) => {
                    let _ = client.projects_list().await;
                    emit_with(
                        &tx,
                        &waker,
                        BridgeEvent::ActionNotice {
                            tone_danger: false,
                            message: "Removed project from remote host".into(),
                        },
                    );
                }
                Err(err) => emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Could not remove project: {err}"),
                    },
                ),
            }
        });
    }

    pub fn update_project(&self, path: String, pinned: Option<bool>, hidden: Option<bool>) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            match client
                .projects_update(ProjectUpdateParams {
                    path,
                    name: None,
                    pinned,
                    hidden,
                })
                .await
            {
                Ok(_) => {
                    let _ = client.projects_list().await;
                }
                Err(err) => emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Could not update project: {err}"),
                    },
                ),
            }
        });
    }

    pub fn archive_project_threads(&self, path: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            match client
                .projects_archive_threads(ProjectArchiveParams {
                    path,
                    thread_ids: None,
                })
                .await
            {
                Ok(_) => {
                    client.refresh_all().await;
                }
                Err(err) => emit_with(
                    &tx,
                    &waker,
                    BridgeEvent::ActionNotice {
                        tone_danger: true,
                        message: format!("Could not archive project conversations: {err}"),
                    },
                ),
            }
        });
    }

    pub fn find_in_thread(&self, thread_id: String, query: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .threads_find(ThreadFindParams {
                    thread_id: thread_id.clone(),
                    query: query.clone(),
                })
                .await
                .map(|r| r.matches)
                .map_err(|e| e.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::ThreadFindResults {
                    thread_id,
                    query,
                    result,
                },
            );
        });
    }

    pub fn delete_thread_preview(&self, thread_id: String) {
        let Some((_, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .threads_delete_preview(thread_id.clone())
                .await
                .map_err(|e| e.to_string());
            emit_with(
                &tx,
                &waker,
                BridgeEvent::ThreadDeletePreviewLoaded { thread_id, result },
            );
        });
    }

    pub fn delete_thread(&self, thread_id: String, child_ids: Vec<String>) {
        let Some((host_id, client)) = self.current_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        self.runtime.spawn(async move {
            let result = client
                .threads_delete(thread_id.clone(), child_ids)
                .await
                .map_err(|e| e.to_string());
            if result.is_ok() {
                client.refresh_all().await;
            }
            emit_with(
                &tx,
                &waker,
                BridgeEvent::ThreadDeleted {
                    host_id,
                    thread_id,
                    result,
                },
            );
        });
    }
}

fn emit_with(
    tx: &mpsc::Sender<BridgeEvent>,
    waker: &Arc<Mutex<Option<Waker>>>,
    event: BridgeEvent,
) {
    let _ = tx.send(event);
    if let Some(w) = waker.lock().unwrap().as_ref() {
        w.wake();
    }
}
