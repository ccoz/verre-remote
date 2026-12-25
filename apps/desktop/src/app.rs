use std::collections::{BTreeMap, HashMap, HashSet};

use cpui::{
    t, App, AppControl, Appearance, Bitmap, FileDialog, FileDialogOutcome, IconName, Options,
    Shortcut, Side, Ui, Window,
};
use cpui_desktop::{SingleInstance, Tray, TrayEvent, TrayItem, TrayMenu};
use cpui_notify::{Notification, Notifications};
use verre_client::{AlertKind, ConnectionState, ThreadTimeline};
use verre_proto::{
    rpc::{AppInfo, BadgeParams, BadgeTone, RewindFilesResult, SearchHit},
    AgentInfo, ConfigOption, ContentBlock, ItemKind, Project, RateLimit, SlashCommand,
    ThreadStatus, ThreadSummary,
};

use crate::{
    bridge::{BridgeEvent, ClientBridge},
    hosts::{now_ms, AppearancePref, ConfigStore, HostProfile},
    i18n::{apply_language, LanguagePref},
    theme::{dark_theme, light_theme, semantics},
    ui::{
        composer::{
            show_composer, ComposerAction, ComposerState, ComposerView, NewThreadComposerControls,
            PendingRecovery,
        },
        draw_agent_badge, draw_project_monogram,
        drawer::{show_drawer, DrawerAction, DrawerState, DrawerTab},
        folder_browser::{
            show_folder_browser, FolderBrowserAction, FolderBrowserState, FolderBrowserTarget,
            FOLDER_BROWSER_DIALOG_KEY,
        },
        history_edit::{side_question_of, MessageEditAction},
        hosts_dialog::{show_hosts_dialog, HostsDialogAction, PairFormState, HOSTS_DIALOG_KEY},
        is_quick_chat, normalize_path,
        settings_dialog::{
            show_settings_dialog, SettingsAction, SettingsState, SETTINGS_DIALOG_KEY,
        },
        short_path,
        sidebar::{show_sidebar, SidebarAction, SidebarView},
        status_label, tilde_path,
        timeline::{
            format_resume_command, format_thread_as_markdown, show_timeline, QuestionDrafts,
            ThreadFindState, TimelineAction, TimelineScrollState,
        },
    },
};

const EDIT_MESSAGE_DIALOG_KEY: &str = "edit-message-dialog";
const REWIND_FILES_DIALOG_KEY: &str = "rewind-files-dialog";
const DELETE_THREAD_DIALOG_KEY: &str = "delete-thread-dialog";
const EXPORT_MARKDOWN_DIALOG_KEY: &str = "export-markdown-file";

#[derive(Debug, Clone)]
struct PendingDeleteDialog {
    thread: ThreadSummary,
    children: Option<Vec<String>>,
    error: Option<String>,
    deleting: bool,
}

#[derive(Debug, Clone)]
struct PendingEditDialog {
    thread_id: String,
    action: MessageEditAction,
    content: Vec<ContentBlock>,
    last_user_message_id: Option<String>,
    busy: bool,
    background_work: bool,
}

#[derive(Debug, Clone)]
enum RewindPhase {
    Loading,
    Ready(Option<RewindFilesResult>),
    Error(String),
    Skipped(u64),
}

#[derive(Debug, Clone)]
struct PendingRewindDialog {
    thread_id: String,
    user_message_id: String,
    phase: RewindPhase,
    busy: bool,
}

#[derive(Default)]
struct NewThreadForm {
    agent_id: String,
    cwd: String,
    project_search: String,
    options: Vec<ConfigOption>,
    commands: Vec<SlashCommand>,
    selected_options: BTreeMap<String, String>,
    needs_session: bool,
    options_loaded_for: Option<(String, String)>,
}

pub struct VerreRemoteApp {
    pub(crate) config_store: ConfigStore,
    pub(crate) bridge: ClientBridge,
    single_instance: Option<SingleInstance>,
    tray: Option<Tray>,
    tray_tried: bool,
    notifications: Option<Notifications>,
    notifications_tried: bool,
    theme_initialized: bool,

    // Remote state
    pub(crate) connection: ConnectionState,
    pub(crate) app_info: Option<AppInfo>,
    pub(crate) agents: Vec<AgentInfo>,
    pub(crate) projects: Vec<Project>,
    pub(crate) threads: Vec<ThreadSummary>,
    pub(crate) timelines: HashMap<String, ThreadTimeline>,

    // View state
    pub(crate) sidebar_open: bool,
    pub(crate) collapsed_projects: HashSet<String>,
    pub(crate) active_thread_id: Option<String>,
    pub(crate) creating_new_thread: bool,
    new_thread: NewThreadForm,
    pub(crate) search_open: bool,
    pub(crate) search_query: String,
    pub(crate) search_hits: Option<Vec<SearchHit>>,
    pub(crate) show_archived: bool,
    pub(crate) composer: ComposerState,
    pub(crate) question_drafts: QuestionDrafts,
    pub(crate) timeline_scroll: TimelineScrollState,
    pub(crate) thread_find: ThreadFindState,
    pub(crate) drawer: DrawerState,
    pub(crate) pair_form: PairFormState,
    pub(crate) settings_state: SettingsState,
    pub(crate) folder_browser: FolderBrowserState,

    // Inline thread rename state
    renaming_thread_id: Option<String>,
    rename_draft: String,

    // Pending toasts & dialog triggers from async bridge events
    pending_toasts: Vec<(bool, String)>,
    pending_clipboard: Option<(String, String)>,
    unread_completed: HashSet<String>,
    attaching_threads: HashSet<String>,
    last_badge: BadgeParams,
    pending_open_hosts_dialog: bool,
    pending_close_hosts_dialog: bool,
    pending_open_folder_browser: bool,
    pending_close_folder_browser: bool,
    pending_open_edit_dialog: bool,
    pending_close_edit_dialog: bool,
    pending_open_rewind_dialog: bool,
    pending_close_rewind_dialog: bool,
    pending_open_delete_dialog: bool,
    pending_close_delete_dialog: bool,
    pending_edit: Option<PendingEditDialog>,
    pending_rewind: Option<PendingRewindDialog>,
    pending_delete: Option<PendingDeleteDialog>,
    pending_export_markdown: Option<String>,
    last_visible: bool,
    window_minimized_or_hidden: bool,
    initial_connect_done: bool,
}

impl VerreRemoteApp {
    pub fn new(
        config_store: ConfigStore,
        single_instance: Option<SingleInstance>,
        initial_pair_link: Option<String>,
    ) -> Result<Self, String> {
        let bridge = ClientBridge::new()?;
        let mut app = Self {
            config_store,
            bridge,
            single_instance,
            tray: None,
            tray_tried: false,
            notifications: None,
            notifications_tried: false,
            theme_initialized: false,
            connection: ConnectionState::Disconnected,
            app_info: None,
            agents: Vec::new(),
            projects: Vec::new(),
            threads: Vec::new(),
            timelines: HashMap::new(),
            sidebar_open: true,
            collapsed_projects: HashSet::new(),
            active_thread_id: None,
            creating_new_thread: false,
            new_thread: NewThreadForm::default(),
            search_open: false,
            search_query: String::new(),
            search_hits: None,
            show_archived: false,
            composer: ComposerState::default(),
            question_drafts: QuestionDrafts::default(),
            timeline_scroll: TimelineScrollState::default(),
            thread_find: ThreadFindState::default(),
            drawer: DrawerState::default(),
            pair_form: PairFormState::default(),
            settings_state: SettingsState::default(),
            folder_browser: FolderBrowserState::default(),
            renaming_thread_id: None,
            rename_draft: String::new(),
            pending_toasts: Vec::new(),
            pending_clipboard: None,
            unread_completed: HashSet::new(),
            attaching_threads: HashSet::new(),
            last_badge: BadgeParams::default(),
            pending_open_hosts_dialog: false,
            pending_close_hosts_dialog: false,
            pending_open_folder_browser: false,
            pending_close_folder_browser: false,
            pending_open_edit_dialog: false,
            pending_close_edit_dialog: false,
            pending_open_rewind_dialog: false,
            pending_close_rewind_dialog: false,
            pending_open_delete_dialog: false,
            pending_close_delete_dialog: false,
            pending_edit: None,
            pending_rewind: None,
            pending_delete: None,
            pending_export_markdown: None,
            last_visible: true,
            window_minimized_or_hidden: false,
            initial_connect_done: false,
        };
        if let Some(link) = initial_pair_link {
            app.pair_form.prefill_input(&link);
            app.pending_open_hosts_dialog = true;
        }
        Ok(app)
    }

    pub fn connect_active_host(&mut self) {
        self.reset_remote_session_state();
        if let Some(host) = self.config_store.active_host().cloned() {
            self.connection = ConnectionState::Connecting;
            self.bridge.connect(host);
        }
    }

    fn reset_remote_session_state(&mut self) {
        self.connection = ConnectionState::Disconnected;
        self.app_info = None;
        self.agents.clear();
        self.projects.clear();
        self.threads.clear();
        self.timelines.clear();
        self.active_thread_id = None;
        self.collapsed_projects.clear();
        self.search_open = false;
        self.search_hits = None;
        self.creating_new_thread = false;
        self.new_thread = NewThreadForm::default();
        self.drawer = DrawerState::default();
        self.settings_state = SettingsState::default();
        self.folder_browser = FolderBrowserState::default();
        self.renaming_thread_id = None;
        self.pending_edit = None;
        self.pending_rewind = None;
        self.pending_delete = None;
        self.pending_export_markdown = None;
        self.thread_find = ThreadFindState::default();
        self.unread_completed.clear();
        self.attaching_threads.clear();
        self.pending_clipboard = None;
        self.last_badge = BadgeParams::default();
    }

    fn drain_bridge(&mut self) {
        let active_id = self.config_store.config.active_host_id.clone();
        let events = self.bridge.drain_events();
        for ev in events {
            match ev {
                BridgeEvent::Connection { host_id, state } => {
                    if active_id.as_deref() == Some(host_id.as_str()) {
                        self.connection = state;
                    }
                }
                BridgeEvent::AppInfo { host_id, info } => {
                    if active_id.as_deref() == Some(host_id.as_str()) {
                        self.config_store.mark_connected(
                            &host_id,
                            Some(&info.hostname),
                            info.manage_host,
                        );
                        self.app_info = Some(info);
                    }
                }
                BridgeEvent::Snapshot {
                    host_id,
                    agents,
                    projects,
                    threads,
                } => {
                    if active_id.as_deref() == Some(host_id.as_str()) {
                        let prev_selected_installed = self
                            .agents
                            .iter()
                            .find(|a| a.id == self.new_thread.agent_id)
                            .is_some_and(|a| a.installed);
                        self.agents = agents;
                        self.projects = projects;
                        self.threads = threads;
                        for th in &self.threads {
                            if let Some(tl) = self.timelines.get_mut(&th.id) {
                                tl.thread = th.clone();
                            }
                        }
                        self.unread_completed
                            .retain(|id| self.threads.iter().any(|t| t.id == *id && !t.archived));
                        let prev_agent = self.new_thread.agent_id.clone();
                        self.ensure_new_thread_defaults();
                        let now_selected_installed = self
                            .agents
                            .iter()
                            .find(|a| a.id == self.new_thread.agent_id)
                            .is_some_and(|a| a.installed);
                        if self.creating_new_thread
                            && (self.new_thread.agent_id != prev_agent
                                || (!prev_selected_installed && now_selected_installed))
                        {
                            self.request_new_thread_options(false);
                        }
                    }
                }
                BridgeEvent::TimelineUpdated {
                    host_id,
                    thread_id,
                    timeline,
                } => {
                    if active_id.as_deref() == Some(host_id.as_str()) {
                        self.drawer
                            .prune_persisted_side_questions(&thread_id, &timeline.side_answers);
                        self.timelines.insert(thread_id, *timeline);
                    }
                }
                BridgeEvent::ThreadItemFinished { item_id, error } => {
                    self.question_drafts.loading_tool_items.remove(&item_id);
                    if let Some(err) = error {
                        self.question_drafts.failed_tool_items.insert(item_id, err);
                    } else {
                        self.question_drafts.failed_tool_items.remove(&item_id);
                    }
                }
                BridgeEvent::ThreadAttached { thread_id, result } => {
                    self.attaching_threads.remove(&thread_id);
                    match result {
                        Ok(()) => {
                            self.pending_toasts
                                .push((false, t!("thread-session-resumed").to_string()));
                        }
                        Err(err) => {
                            self.pending_toasts
                                .push((true, format!("Could not resume session: {err}")));
                        }
                    }
                }
                BridgeEvent::QueuedRestored { thread_id, content } => {
                    if self.active_thread_id.as_deref() == Some(thread_id.as_str())
                        && !content.is_empty()
                    {
                        if self.composer.draft.trim().is_empty()
                            && self.composer.images.is_empty()
                            && self.composer.file_mentions.is_empty()
                        {
                            let _ = self.composer.restore_from_blocks(&content);
                        } else {
                            let extra: Vec<&str> = content
                                .iter()
                                .filter_map(|b| match b {
                                    ContentBlock::Text { text } if !text.is_empty() => {
                                        Some(text.as_str())
                                    }
                                    _ => None,
                                })
                                .collect();
                            if !extra.is_empty() {
                                if !self.composer.draft.is_empty() {
                                    self.composer.draft.push('\n');
                                }
                                self.composer.draft.push_str(&extra.join("\n"));
                            }
                        }
                    }
                }
                BridgeEvent::CopyToClipboard { text, toast } => {
                    self.pending_clipboard = Some((text, toast));
                }
                BridgeEvent::ThreadOpened { host_id, result } => {
                    if active_id.as_deref() != Some(host_id.as_str()) {
                        continue;
                    }
                    match result {
                        Ok(open) => {
                            let tid = open.thread.id.clone();
                            let tl = ThreadTimeline::from_open(*open);
                            let cwd = tl.thread.cwd.clone();
                            let agent_id = tl.thread.agent_id.clone();
                            self.timelines.insert(tid.clone(), tl);
                            if self.active_thread_id.as_deref() != Some(tid.as_str()) {
                                self.timeline_scroll.reset_for_thread(&tid);
                            }
                            self.active_thread_id = Some(tid.clone());
                            self.unread_completed.remove(&tid);
                            self.creating_new_thread = false;
                            if let Some(cwd) = cwd {
                                if self
                                    .agents
                                    .iter()
                                    .any(|a| a.id == agent_id && a.capabilities.mention_targets)
                                {
                                    self.bridge.load_agent_mentions(agent_id, cwd);
                                }
                            }
                        }
                        Err(err) => {
                            self.pending_toasts
                                .push((true, format!("Could not open thread: {err}")));
                        }
                    }
                }
                BridgeEvent::OlderItemsFinished {
                    host_id,
                    thread_id,
                    error,
                } => {
                    if active_id.as_deref() == Some(host_id.as_str()) {
                        self.timeline_scroll.on_older_finished(&thread_id, error);
                    }
                }
                BridgeEvent::ThreadStarted {
                    host_id,
                    client_message_id,
                    cancelled,
                    result,
                } => {
                    if active_id.as_deref() != Some(host_id.as_str()) {
                        continue;
                    }
                    self.composer.sending = false;
                    if self.composer.in_flight_message_id.as_deref()
                        == Some(client_message_id.as_str())
                    {
                        self.composer.in_flight_message_id = None;
                    }
                    match result {
                        Ok(summary) => {
                            self.composer.clear_after_send();
                            self.creating_new_thread = false;
                            let tid = summary.id.clone();
                            self.active_thread_id = Some(tid.clone());
                            self.bridge.open_thread(tid);
                        }
                        Err(_) if cancelled => {
                            // User cancelled before the agent received the message; keep the draft.
                        }
                        Err(err) => {
                            let content = self.composer.build_content();
                            self.composer.recovery = Some(PendingRecovery {
                                client_message_id,
                                content,
                                reason: err.clone(),
                            });
                            self.pending_toasts
                                .push((true, format!("Could not start conversation: {err}")));
                        }
                    }
                }
                BridgeEvent::SendFinished {
                    host_id,
                    thread_id,
                    client_message_id,
                    cancelled,
                    result,
                } => {
                    if active_id.as_deref() != Some(host_id.as_str()) {
                        continue;
                    }
                    self.composer.sending = false;
                    if self.composer.in_flight_message_id.as_deref()
                        == Some(client_message_id.as_str())
                    {
                        self.composer.in_flight_message_id = None;
                    }
                    match result {
                        Ok(()) => {
                            self.composer.clear_after_send();
                        }
                        Err(_) if cancelled => {
                            // User cancelled before the agent received the message; keep the draft.
                        }
                        Err(err) => {
                            if self.active_thread_id.as_deref() == Some(thread_id.as_str()) {
                                let content = self.composer.build_content();
                                self.composer.recovery = Some(PendingRecovery {
                                    client_message_id,
                                    content,
                                    reason: err.clone(),
                                });
                            }
                            self.pending_toasts
                                .push((true, format!("Send failed: {err}")));
                        }
                    }
                }
                BridgeEvent::AgentOptionsLoaded {
                    agent_id,
                    cwd,
                    result,
                } => {
                    if self.new_thread.agent_id == agent_id {
                        match result {
                            Ok(res) => {
                                self.new_thread.options = res.options;
                                self.new_thread.commands = res.commands;
                                self.new_thread.needs_session = res.needs_session;
                                self.new_thread.options_loaded_for =
                                    Some((agent_id, cwd.unwrap_or_default()));
                            }
                            Err(err) => {
                                self.pending_toasts
                                    .push((true, format!("Could not load agent options: {err}")));
                            }
                        }
                    }
                }
                BridgeEvent::AgentOptionsInvalidated { agent_id } => {
                    if self.creating_new_thread && self.new_thread.agent_id == agent_id {
                        self.request_new_thread_options(false);
                    }
                }
                BridgeEvent::ThreadForked {
                    host_id,
                    result,
                    draft,
                } => {
                    if Some(host_id.as_str()) != active_id.as_deref() {
                        continue;
                    }
                    if let Some(edit) = self.pending_edit.as_mut() {
                        edit.busy = false;
                    }
                    match result {
                        Ok(forked) => {
                            if let Some(pos) = self.threads.iter().position(|t| t.id == forked.id) {
                                self.threads[pos] = forked.clone();
                            } else {
                                self.threads.insert(0, forked.clone());
                            }
                            self.creating_new_thread = false;
                            self.active_thread_id = Some(forked.id.clone());
                            self.composer.recovery = None;
                            let is_branch_edit = draft.is_some();
                            if let Some(blocks) = draft {
                                if !self.composer.restore_from_blocks(&blocks) {
                                    self.pending_toasts.push((
                                        false,
                                        t!("history-images-not-restored").to_string(),
                                    ));
                                }
                            } else {
                                self.pending_toasts
                                    .push((false, t!("thread-forked").to_string()));
                            }
                            let _ = is_branch_edit;
                            self.pending_edit = None;
                            self.pending_close_edit_dialog = true;
                            if !self.timelines.contains_key(&forked.id) {
                                self.bridge.open_thread(forked.id);
                            }
                        }
                        Err(err) => {
                            self.pending_toasts.push((true, err));
                        }
                    }
                }
                BridgeEvent::ThreadRolledBack {
                    host_id,
                    thread_id,
                    background_work,
                    result,
                    content,
                } => {
                    if Some(host_id.as_str()) != active_id.as_deref() {
                        continue;
                    }
                    match result {
                        Ok(open) => {
                            let cwd = open.thread.cwd.clone();
                            let tl = ThreadTimeline::from_open(*open);
                            if let Some(pos) = self.threads.iter().position(|t| t.id == thread_id) {
                                self.threads[pos] = tl.thread.clone();
                            }
                            self.timelines.insert(thread_id.clone(), tl);
                            if self.active_thread_id.as_deref() == Some(thread_id.as_str())
                                && !self.composer.restore_from_blocks(&content)
                            {
                                self.pending_toasts
                                    .push((false, t!("history-images-not-restored").to_string()));
                            }
                            self.pending_edit = None;
                            self.pending_close_edit_dialog = true;
                            if let Some(cwd) = cwd {
                                if self.drawer.open && self.drawer.active_tab() == DrawerTab::Git {
                                    self.bridge.load_git_status(cwd);
                                }
                            }
                        }
                        Err(err) => {
                            if let Some(edit) = self.pending_edit.as_mut() {
                                edit.busy = false;
                                if background_work {
                                    edit.background_work = true;
                                }
                            }
                            if !background_work {
                                self.pending_toasts.push((true, err));
                            }
                        }
                    }
                }
                BridgeEvent::RewindFilesFinished {
                    thread_id,
                    user_message_id,
                    dry_run,
                    result,
                } => {
                    let matches_active = self.pending_rewind.as_ref().is_some_and(|r| {
                        r.thread_id == thread_id && r.user_message_id == user_message_id
                    });
                    if !matches_active {
                        continue;
                    }
                    if let Some(rewind) = self.pending_rewind.as_mut() {
                        rewind.busy = false;
                        match result {
                            Ok(res) if dry_run => {
                                rewind.phase = RewindPhase::Ready(Some(res));
                            }
                            Ok(res) => {
                                if !res.can_rewind {
                                    rewind.phase = RewindPhase::Ready(Some(res));
                                } else if res.skipped_links > 0 {
                                    rewind.phase = RewindPhase::Skipped(res.skipped_links);
                                    if let Some(cwd) = self.current_cwd() {
                                        if self.drawer.open
                                            && self.drawer.active_tab() == DrawerTab::Git
                                        {
                                            self.bridge.load_git_status(cwd);
                                        }
                                    }
                                } else {
                                    self.pending_rewind = None;
                                    self.pending_close_rewind_dialog = true;
                                    self.pending_toasts
                                        .push((false, t!("history-rewound").to_string()));
                                    if let Some(cwd) = self.current_cwd() {
                                        if self.drawer.open
                                            && self.drawer.active_tab() == DrawerTab::Git
                                        {
                                            self.bridge.load_git_status(cwd);
                                        }
                                    }
                                }
                            }
                            Err(err) => {
                                rewind.phase = RewindPhase::Error(err);
                            }
                        }
                    }
                }
                BridgeEvent::SideQuestionFinished {
                    thread_id,
                    question_id,
                    result,
                } => {
                    self.drawer
                        .settle_side_question(&thread_id, question_id, result);
                }
                BridgeEvent::ThreadFindResults {
                    thread_id,
                    query,
                    result,
                } => {
                    if self.thread_find.thread_id.as_deref() == Some(thread_id.as_str())
                        && self.thread_find.last_queried == query
                    {
                        self.thread_find.loading = false;
                        match result {
                            Ok(matches) => {
                                self.thread_find.matches = matches;
                                self.thread_find.active_index = 0;
                                self.thread_find.error = None;
                            }
                            Err(err) => {
                                self.thread_find.matches.clear();
                                self.thread_find.error = Some(err);
                            }
                        }
                    }
                }
                BridgeEvent::ThreadDeletePreviewLoaded { thread_id, result } => {
                    if let Some(del) = self.pending_delete.as_mut() {
                        if del.thread.id == thread_id {
                            match result {
                                Ok(ids) => {
                                    del.children = Some(ids);
                                    del.error = None;
                                }
                                Err(err) => {
                                    del.error = Some(err);
                                }
                            }
                        }
                    }
                }
                BridgeEvent::ThreadDeleted {
                    host_id,
                    thread_id,
                    result,
                } => {
                    if Some(host_id.as_str()) != active_id.as_deref() {
                        continue;
                    }
                    match result {
                        Ok(()) => {
                            self.threads.retain(|t| t.id != thread_id);
                            self.timelines.remove(&thread_id);
                            if self.active_thread_id.as_deref() == Some(thread_id.as_str()) {
                                self.active_thread_id = None;
                            }
                            self.pending_delete = None;
                            self.pending_close_delete_dialog = true;
                            self.pending_toasts
                                .push((false, t!("thread-deleted").to_string()));
                        }
                        Err(err) => {
                            if let Some(del) = self.pending_delete.as_mut() {
                                del.deleting = false;
                                del.error = Some(err);
                            }
                        }
                    }
                }
                BridgeEvent::SearchResults { query, result } => {
                    if self.search_query.trim() == query {
                        match result {
                            Ok(hits) => self.search_hits = Some(hits),
                            Err(err) => self
                                .pending_toasts
                                .push((true, format!("Search failed: {err}"))),
                        }
                    }
                }
                BridgeEvent::FileMentions { query, paths } => {
                    if self.composer.active_at_query.as_deref() == Some(query.as_str()) {
                        self.composer.file_suggestions = paths;
                    }
                }
                BridgeEvent::AgentMentions { targets } => {
                    self.composer.agent_mentions = targets;
                }
                BridgeEvent::GitStatusLoaded { cwd, result } => {
                    self.drawer.apply_git_status(cwd, result);
                }
                BridgeEvent::GitDiffLoaded { path, result } => {
                    if self.drawer.selected_diff_path.as_deref() == Some(path.as_str()) {
                        self.drawer.git_diff = Some(result);
                    }
                }
                BridgeEvent::FilePreviewLoaded { result } => {
                    self.drawer.set_file_preview(result);
                }
                BridgeEvent::PdfSaved { path, result } => match result {
                    Ok(saved) => self
                        .pending_toasts
                        .push((false, format!("Saved {path} to {}", saved.display()))),
                    Err(err) => self
                        .pending_toasts
                        .push((true, format!("Could not save PDF: {err}"))),
                },
                BridgeEvent::RawLogLoaded { thread_id, result } => {
                    self.drawer.raw_thread_id = Some(thread_id);
                    self.drawer.raw_entries = Some(result);
                }
                BridgeEvent::RemoteStatusLoaded { result } => {
                    self.settings_state.remote_status = Some(result);
                }
                BridgeEvent::HostDirLoaded { request_id, result } => {
                    self.folder_browser.apply_listing(request_id, result);
                }
                BridgeEvent::ProjectAdded { host_id, result } => {
                    if active_id.as_deref() != Some(host_id.as_str()) {
                        continue;
                    }
                    self.folder_browser.adding = false;
                    match result {
                        Ok(project) => {
                            self.folder_browser.error = None;
                            self.pending_close_folder_browser = true;
                            let norm = normalize_path(&project.path);
                            if let Some(slot) = self
                                .projects
                                .iter_mut()
                                .find(|p| normalize_path(&p.path) == norm)
                            {
                                *slot = project.clone();
                            } else {
                                self.projects.push(project.clone());
                            }
                            self.collapsed_projects.remove(&norm);
                            self.pending_toasts.push((
                                false,
                                t!("project-added-toast", name = project.name.as_str()).to_string(),
                            ));
                            match self.folder_browser.target {
                                FolderBrowserTarget::Sidebar => {
                                    self.start_new_thread_flow(Some(project.path));
                                }
                                FolderBrowserTarget::NewThread => {
                                    self.new_thread.cwd = project.path;
                                    self.new_thread.options_loaded_for = None;
                                    self.request_new_thread_options(false);
                                }
                                FolderBrowserTarget::Settings => {}
                            }
                        }
                        Err(err) => {
                            self.folder_browser.error = Some(err.clone());
                            self.pending_toasts.push((
                                true,
                                t!("project-add-failed", error = err.as_str()).to_string(),
                            ));
                        }
                    }
                }
                BridgeEvent::PairFinished { result } => {
                    self.pair_form.busy = false;
                    match result {
                        Ok(ok) => {
                            let id = format!("host-{}", now_ms());
                            let name = ok.hostname.clone().unwrap_or_else(|| ok.server_url.clone());
                            let profile = HostProfile {
                                id,
                                name,
                                url: ok.server_url,
                                session: ok.session,
                                device_name: ok.device_name,
                                manage_host: false,
                                last_connected_at: Some(now_ms()),
                            };
                            self.config_store.upsert_host(profile);
                            self.pair_form.reset_on_success();
                            self.pending_close_hosts_dialog = true;
                            self.pending_toasts
                                .push((false, t!("hosts-paired-toast").to_string()));
                            self.connect_active_host();
                        }
                        Err(err) => {
                            self.pair_form.error = Some(err);
                        }
                    }
                }
                BridgeEvent::ActionNotice {
                    tone_danger,
                    message,
                } => {
                    self.pending_toasts.push((tone_danger, message));
                }
                BridgeEvent::Alert { alert } => {
                    if alert.kind == AlertKind::Completed
                        && (self.window_minimized_or_hidden
                            || self.active_thread_id.as_deref() != Some(alert.thread_id.as_str()))
                    {
                        self.unread_completed.insert(alert.thread_id.clone());
                    }
                    if self.config_store.config.notifications_enabled {
                        let (title, body) = match alert.kind {
                            AlertKind::NeedsInput => (
                                t!("notify-approval-title").to_string(),
                                format!("{} ({})", alert.title, alert.agent_id),
                            ),
                            AlertKind::Completed => (
                                t!("notify-completed-title").to_string(),
                                format!("{} ({})", alert.title, alert.agent_id),
                            ),
                            AlertKind::Failed => (
                                t!("notify-failed-title").to_string(),
                                format!("{} ({})", alert.title, alert.agent_id),
                            ),
                        };
                        if let Some(notifs) = &self.notifications {
                            let _ =
                                notifs.send(&alert.thread_id, Notification::new(title).body(body));
                        }
                    }
                }
            }
        }
    }

    fn ensure_new_thread_defaults(&mut self) {
        let current_usable = !self.new_thread.agent_id.is_empty()
            && self
                .agents
                .iter()
                .any(|a| a.id == self.new_thread.agent_id && a.installed && a.error.is_none());
        if !current_usable {
            if let Some(agent) = self
                .agents
                .iter()
                .find(|a| a.installed && a.error.is_none())
                .or_else(|| self.agents.iter().find(|a| a.installed))
                .or_else(|| self.agents.first())
            {
                self.new_thread.agent_id = agent.id.clone();
            }
        }
    }

    fn open_folder_browser(&mut self, target: FolderBrowserTarget) {
        let req_id = self.folder_browser.begin_open(target);
        self.pending_open_folder_browser = true;
        if self.app_info.as_ref().is_some_and(|i| i.manage_host) {
            self.bridge.list_host_dir(req_id, None);
        } else {
            self.folder_browser.loading = false;
        }
    }

    fn request_new_thread_options(&mut self, prepare: bool) {
        if self.new_thread.agent_id.is_empty() {
            return;
        }
        let cwd = (!self.new_thread.cwd.is_empty()).then(|| self.new_thread.cwd.clone());
        let selected = (!self.new_thread.selected_options.is_empty())
            .then(|| self.new_thread.selected_options.clone());
        self.bridge
            .load_agent_options(self.new_thread.agent_id.clone(), cwd, selected, prepare);
    }

    fn quick_chat_dirs(&self) -> &[String] {
        self.app_info
            .as_ref()
            .map(|i| i.quick_chat_dirs.as_slice())
            .unwrap_or(&[])
    }

    fn current_cwd(&self) -> Option<String> {
        if self.creating_new_thread {
            (!self.new_thread.cwd.is_empty()).then(|| self.new_thread.cwd.clone())
        } else {
            self.active_thread_id
                .as_deref()
                .and_then(|id| self.timelines.get(id))
                .and_then(|tl| tl.thread.cwd.clone())
                .or_else(|| {
                    self.active_thread_id
                        .as_deref()
                        .and_then(|id| self.threads.iter().find(|t| t.id == id))
                        .and_then(|t| t.cwd.clone())
                })
        }
    }

    fn active_thread_summary(&self) -> Option<&ThreadSummary> {
        let tid = self.active_thread_id.as_deref()?;
        self.timelines
            .get(tid)
            .map(|tl| &tl.thread)
            .or_else(|| self.threads.iter().find(|t| t.id == tid))
    }

    fn active_thread_can_side_question(&self) -> bool {
        let Some(summary) = self.active_thread_summary() else {
            return false;
        };
        summary.resumable
            && self
                .agents
                .iter()
                .find(|a| a.id == summary.agent_id)
                .is_some_and(|a| a.capabilities.side_question)
    }

    fn active_thread_side_question_history(&self) -> bool {
        let Some(summary) = self.active_thread_summary() else {
            return false;
        };
        self.agents
            .iter()
            .find(|a| a.id == summary.agent_id)
            .is_some_and(|a| a.capabilities.side_question_history)
    }

    fn open_drawer_tab(&mut self, tab: DrawerTab) {
        self.drawer.open_tab(tab);
        match tab {
            DrawerTab::Git => {
                if let Some(cwd) = self.current_cwd() {
                    self.drawer.git_status = None;
                    self.drawer.git_diff = None;
                    self.drawer.selected_diff_path = None;
                    self.bridge.load_git_status(cwd);
                }
            }
            DrawerTab::File | DrawerTab::Side => {}
            DrawerTab::Raw => {
                if let Some(tid) = self.active_thread_id.clone() {
                    self.drawer.raw_entries = None;
                    self.bridge.load_raw_log(tid);
                }
            }
        }
    }

    fn toggle_drawer_tab(&mut self, tab: DrawerTab) {
        if self.drawer.open && self.drawer.active_tab() == tab {
            self.drawer.open = false;
        } else {
            self.open_drawer_tab(tab);
        }
    }

    fn apply_appearance(ui: &mut Ui<'_>, pref: AppearancePref) {
        let appearance = match pref {
            AppearancePref::System => Appearance::System,
            AppearancePref::Light => Appearance::Light,
            AppearancePref::Dark => Appearance::Dark,
        };
        ui.set_appearance(appearance);
    }

    fn render_window_controls(ui: &mut Ui<'_>) {
        if !cfg!(target_os = "windows") {
            return;
        }
        ui.vertical_separator();
        ui.row().gap(2).items_center().children(|ui| {
            if ui
                .button(t!("header-minimize-tooltip"))
                .icon(IconName::Minus)
                .icon_only()
                .tooltip(t!("header-minimize-tooltip"))
                .small()
                .ghost()
                .clicked()
            {
                ui.minimize_window();
            }
            let maximized = ui.window_maximized();
            let max_label = if maximized {
                t!("header-restore-window-tooltip").to_string()
            } else {
                t!("header-maximize-tooltip").to_string()
            };
            if ui
                .button(&max_label)
                .icon(if maximized {
                    IconName::WindowRestore
                } else {
                    IconName::WindowMaximize
                })
                .icon_only()
                .tooltip(&max_label)
                .small()
                .ghost()
                .clicked()
            {
                ui.set_window_maximized(!maximized);
            }
            if ui
                .button(t!("header-close-window-tooltip"))
                .icon(IconName::Close)
                .icon_only()
                .tooltip(t!("header-close-window-tooltip"))
                .small()
                .ghost()
                .clicked()
            {
                ui.request_close();
            }
        });
    }

    fn show_header(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        let insets = ui.title_bar_insets();
        let bar_h = insets.height.max(46.0);
        let active_summary = self.active_thread_id.as_deref().and_then(|id| {
            self.timelines
                .get(id)
                .map(|tl| tl.thread.clone())
                .or_else(|| self.threads.iter().find(|t| t.id == id).cloned())
        });
        let left_pad = if !self.sidebar_open && insets.left > 0.0 {
            insets.left + 8.0
        } else {
            16.0
        };
        let connected = matches!(self.connection, ConnectionState::Connected { .. });

        ui.row()
            .w_fill()
            .h(bar_h)
            .pl(left_pad)
            .pr(12)
            .gap(8)
            .items_center()
            .bg(theme.background)
            .drag_window()
            .children(|ui| {
                // Sidebar expand button when sidebar is collapsed
                if !self.sidebar_open {
                    if ui
                        .button(t!("sidebar-expand-tooltip"))
                        .icon(IconName::SidebarCollapsed)
                        .icon_only()
                        .tooltip(t!("sidebar-expand-tooltip"))
                        .small()
                        .ghost()
                        .clicked()
                    {
                        self.sidebar_open = true;
                    }
                    if ui
                        .button(t!("sidebar-new-chat"))
                        .icon(IconName::Edit)
                        .icon_only()
                        .tooltip(t!("sidebar-new-chat"))
                        .small()
                        .ghost()
                        .disabled(!connected)
                        .clicked()
                    {
                        self.start_new_thread_flow(None);
                    }
                }

                if self.creating_new_thread {
                    ui.icon(IconName::Plus).size(15);
                    ui.text(t!("header-new-conversation")).font_semibold();
                    ui.spacer();
                } else if let Some(thread) = active_summary {
                    let is_renaming =
                        self.renaming_thread_id.as_deref() == Some(thread.id.as_str());
                    if is_renaming {
                        let res = ui
                            .text_input(&mut self.rename_draft)
                            .small()
                            .w(280)
                            .autofocus();
                        if res.submitted()
                            || ui.button(t!("action-save")).small().primary().clicked()
                        {
                            let title = self.rename_draft.trim().to_owned();
                            self.bridge
                                .update_thread(thread.id.clone(), Some(title), None, None);
                            self.renaming_thread_id = None;
                        }
                        if ui.button(t!("action-cancel")).small().ghost().clicked() {
                            self.renaming_thread_id = None;
                        }
                        ui.spacer();
                    } else {
                        // Exact Verre breadcrumb: [Agent badge] [Project / 快速对话] › [Thread title]
                        draw_agent_badge(ui, &thread.agent_id, 16.0);
                        let context_label =
                            if is_quick_chat(thread.cwd.as_deref(), self.quick_chat_dirs()) {
                                t!("sidebar-quick-chats").to_string()
                            } else if let Some(cwd) = thread.cwd.as_deref() {
                                short_path(cwd).to_owned()
                            } else {
                                t!("sidebar-quick-chats").to_string()
                            };
                        ui.text(context_label).muted();
                        ui.icon(IconName::ChevronRight)
                            .size(13)
                            .text_color(theme.muted_foreground);

                        if thread.title.trim().is_empty() {
                            ui.text(t!("sidebar-untitled"))
                                .font_medium()
                                .truncate()
                                .w_fill();
                        } else {
                            ui.text(&thread.title).font_medium().truncate().w_fill();
                        }

                        if thread.status != ThreadStatus::Idle {
                            let b = ui.badge(status_label(thread.status));
                            match thread.status {
                                ThreadStatus::AwaitingInput => {
                                    b.warning();
                                }
                                ThreadStatus::Error => {
                                    b.danger();
                                }
                                _ => {
                                    b.primary();
                                }
                            }
                        }
                    }

                    // Calm icon-only right actions matching Verre desktop: [Git] [Files] [Side?] [•••]
                    // Clicking an active drawer icon again collapses the drawer.
                    let thread_agent = self
                        .agents
                        .iter()
                        .find(|a| a.id == thread.agent_id)
                        .cloned();
                    let can_side = thread.resumable
                        && thread_agent
                            .as_ref()
                            .is_some_and(|a| a.capabilities.side_question);
                    let can_fork_whole = thread.resumable
                        && thread_agent
                            .as_ref()
                            .is_some_and(|a| a.capabilities.fork.whole);
                    let thread_idle = !matches!(
                        thread.status,
                        ThreadStatus::Running | ThreadStatus::AwaitingInput
                    );

                    if thread.cwd.is_some() {
                        let git_active =
                            self.drawer.open && self.drawer.active_tab() == DrawerTab::Git;
                        let git_clicked = if git_active {
                            ui.button(t!("header-git"))
                                .icon(IconName::GitBranch)
                                .icon_only()
                                .tooltip(t!("drawer-tab-git"))
                                .small()
                                .clicked()
                        } else {
                            ui.button(t!("header-git"))
                                .icon(IconName::GitBranch)
                                .icon_only()
                                .tooltip(t!("drawer-tab-git"))
                                .small()
                                .ghost()
                                .clicked()
                        };
                        if git_clicked {
                            self.toggle_drawer_tab(DrawerTab::Git);
                        }

                        let file_active =
                            self.drawer.open && self.drawer.active_tab() == DrawerTab::File;
                        let file_clicked = if file_active {
                            ui.button(t!("header-files"))
                                .icon(IconName::FileCode)
                                .icon_only()
                                .tooltip(t!("drawer-tab-file"))
                                .small()
                                .clicked()
                        } else {
                            ui.button(t!("header-files"))
                                .icon(IconName::FileCode)
                                .icon_only()
                                .tooltip(t!("drawer-tab-file"))
                                .small()
                                .ghost()
                                .clicked()
                        };
                        if file_clicked {
                            self.toggle_drawer_tab(DrawerTab::File);
                        }
                    }

                    if can_side {
                        let side_active =
                            self.drawer.open && self.drawer.active_tab() == DrawerTab::Side;
                        let side_clicked = if side_active {
                            ui.button(t!("side-title"))
                                .icon(IconName::MessageCircle)
                                .icon_only()
                                .tooltip(t!("side-title"))
                                .small()
                                .clicked()
                        } else {
                            ui.button(t!("side-title"))
                                .icon(IconName::MessageCircle)
                                .icon_only()
                                .tooltip(t!("side-title"))
                                .small()
                                .ghost()
                                .clicked()
                        };
                        if side_clicked {
                            self.toggle_drawer_tab(DrawerTab::Side);
                        }
                    }

                    let more_btn = ui
                        .button(t!("header-more-tooltip"))
                        .icon(IconName::More)
                        .icon_only()
                        .tooltip(t!("header-more-tooltip"))
                        .small()
                        .ghost()
                        .response();
                    ui.dropdown_menu(&more_btn)
                        .side(Side::Bottom)
                        .children(|ui| {
                            if ui
                                .menu_item(t!("header-rename"))
                                .icon(IconName::Edit)
                                .clicked()
                            {
                                self.renaming_thread_id = Some(thread.id.clone());
                                self.rename_draft = thread.title.clone();
                            }
                            if !thread.archived {
                                let is_unread = self.unread_completed.contains(&thread.id);
                                let unread_label = if is_unread {
                                    t!("thread-mark-read")
                                } else {
                                    t!("thread-mark-unread")
                                };
                                if ui
                                    .menu_item(unread_label)
                                    .icon(if is_unread {
                                        IconName::Check
                                    } else {
                                        IconName::Circle
                                    })
                                    .clicked()
                                {
                                    if is_unread {
                                        self.unread_completed.remove(&thread.id);
                                    } else {
                                        self.unread_completed.insert(thread.id.clone());
                                    }
                                }
                            }
                            let pin_label = if thread.pinned {
                                t!("header-unpin")
                            } else {
                                t!("header-pin")
                            };
                            if ui
                                .menu_item(pin_label)
                                .icon(if thread.pinned {
                                    IconName::PinOff
                                } else {
                                    IconName::Pin
                                })
                                .clicked()
                            {
                                self.bridge.update_thread(
                                    thread.id.clone(),
                                    None,
                                    None,
                                    Some(!thread.pinned),
                                );
                            }
                            let archive_label = if thread.archived {
                                t!("header-restore")
                            } else {
                                t!("header-archive")
                            };
                            if ui
                                .menu_item(archive_label)
                                .icon(IconName::Archive)
                                .clicked()
                            {
                                self.bridge.update_thread(
                                    thread.id.clone(),
                                    None,
                                    Some(!thread.archived),
                                    None,
                                );
                            }
                            ui.menu_separator();
                            if ui
                                .menu_item(t!("find-placeholder"))
                                .icon(IconName::Search)
                                .clicked()
                            {
                                self.thread_find.open_for_thread(&thread.id);
                            }
                            if thread.resumable {
                                if let Some(cmd) = thread_agent
                                    .as_ref()
                                    .and_then(|a| {
                                        a.capabilities.session_management.resume_command.as_deref()
                                    })
                                    .and_then(|tpl| format_resume_command(tpl, &thread.native_id))
                                {
                                    if ui
                                        .menu_item(t!("thread-copy-resume"))
                                        .icon(IconName::Terminal)
                                        .clicked()
                                    {
                                        ui.copy_text(&cmd);
                                        ui.toast(t!("thread-copied-resume"));
                                    }
                                }
                            }
                            if can_fork_whole
                                && ui
                                    .menu_item(t!("thread-fork"))
                                    .icon(IconName::GitFork)
                                    .disabled(!thread_idle)
                                    .clicked()
                            {
                                self.bridge.fork_thread(thread.id.clone(), None, None);
                            }
                            if can_side
                                && ui
                                    .menu_item(t!("side-title"))
                                    .icon(IconName::MessageCircle)
                                    .clicked()
                            {
                                self.toggle_drawer_tab(DrawerTab::Side);
                            }
                            if ui
                                .menu_item(t!("drawer-tab-raw"))
                                .icon(IconName::Terminal)
                                .clicked()
                            {
                                self.toggle_drawer_tab(DrawerTab::Raw);
                            }
                            if let Some(parent) = thread.parent.as_ref() {
                                if ui
                                    .menu_item(t!("thread-open-parent"))
                                    .icon(IconName::ArrowUp)
                                    .clicked()
                                {
                                    let pid = parent.thread_id.clone();
                                    self.active_thread_id = Some(pid.clone());
                                    self.bridge.open_thread(pid);
                                }
                            }

                            if let Some(tl) = self.timelines.get(&thread.id) {
                                if !tl.items.is_empty() {
                                    let agent_name = thread_agent
                                        .as_ref()
                                        .map(|a| a.name.as_str())
                                        .unwrap_or(thread.agent_id.as_str());
                                    ui.menu_separator();
                                    if ui
                                        .menu_item(t!("thread-copy-markdown"))
                                        .icon(IconName::Copy)
                                        .clicked()
                                    {
                                        let md = format_thread_as_markdown(tl, agent_name);
                                        ui.copy_text(&md);
                                        ui.toast(t!("thread-copied-markdown"));
                                    }
                                    if ui
                                        .menu_item(t!("thread-export-markdown"))
                                        .icon(IconName::DownloadLine)
                                        .clicked()
                                    {
                                        let md = format_thread_as_markdown(tl, agent_name);
                                        let safe_title: String = thread
                                            .title
                                            .trim()
                                            .chars()
                                            .map(|c| {
                                                if c.is_alphanumeric() || c == '-' || c == '_' {
                                                    c
                                                } else {
                                                    '-'
                                                }
                                            })
                                            .take(48)
                                            .collect();
                                        let fname = if safe_title.trim_matches('-').is_empty() {
                                            "conversation.md".to_owned()
                                        } else {
                                            format!("{}.md", safe_title.trim_matches('-'))
                                        };
                                        self.pending_export_markdown = Some(md);
                                        ui.show_file_dialog(
                                            EXPORT_MARKDOWN_DIALOG_KEY,
                                            FileDialog::save_file()
                                                .title(t!("thread-export-markdown").to_string())
                                                .file_name(fname)
                                                .filter("Markdown", &["md"]),
                                        );
                                    }
                                }
                            }

                            ui.menu_separator();
                            if ui
                                .menu_item(t!("thread-copy-id"))
                                .icon(IconName::Copy)
                                .clicked()
                            {
                                ui.copy_text(&thread.native_id);
                                ui.toast(t!("thread-copied-id"));
                            }
                            if thread.live {
                                if ui
                                    .menu_item(t!("header-release"))
                                    .icon(IconName::Power)
                                    .clicked()
                                {
                                    self.bridge.detach_thread(thread.id.clone(), false);
                                }
                            } else if thread.resumable && !thread.archived {
                                let attaching = self.attaching_threads.contains(&thread.id);
                                let label = if attaching {
                                    t!("thread-resuming-session")
                                } else {
                                    t!("thread-resume-session")
                                };
                                if ui
                                    .menu_item(label)
                                    .icon(IconName::Play)
                                    .disabled(attaching)
                                    .clicked()
                                {
                                    self.attaching_threads.insert(thread.id.clone());
                                    self.bridge.attach_thread(thread.id.clone());
                                }
                            }
                            if let Some(fail_id) = thread.unseen_failure_id.clone() {
                                if ui
                                    .menu_item(t!("header-clear-error"))
                                    .icon(IconName::Check)
                                    .clicked()
                                {
                                    self.bridge.acknowledge_failure(thread.id.clone(), fail_id);
                                }
                            }
                            if self.app_info.as_ref().is_some_and(|i| i.manage_host) {
                                let agent_name = thread_agent
                                    .as_ref()
                                    .map(|a| a.name.as_str())
                                    .unwrap_or(thread.agent_id.as_str());
                                let can_delete = thread_agent
                                    .as_ref()
                                    .is_some_and(|a| a.capabilities.session_management.delete);
                                ui.menu_separator();
                                let mut del_item = ui
                                    .menu_item(t!("thread-delete"))
                                    .icon(IconName::Trash)
                                    .danger()
                                    .disabled(!can_delete);
                                if !can_delete {
                                    del_item = del_item.description(t!(
                                        "thread-delete-unsupported",
                                        agent = agent_name
                                    ));
                                }
                                if del_item.clicked() {
                                    self.open_delete_thread_dialog(thread.clone());
                                }
                            }
                        });
                } else {
                    ui.spacer();
                    if ui
                        .button(t!("header-manage-hosts"))
                        .icon(IconName::Server)
                        .small()
                        .ghost()
                        .clicked()
                    {
                        ui.open_dialog(HOSTS_DIALOG_KEY);
                    }
                }

                Self::render_window_controls(ui);
            });
    }

    fn show_main_area(
        &mut self,
        ui: &mut Ui<'_>,
        drawer_width: &mut f32,
        drawer_action: &mut Option<DrawerAction>,
    ) {
        let theme = ui.theme();
        ui.column()
            .fill()
            .min_w(0)
            .overflow_hidden()
            .bg(theme.background)
            .children(|ui| {
                self.show_header(ui);

                if self.drawer.open {
                    let cwd = self.current_cwd();
                    let tid = self.active_thread_id.clone();
                    let can_side = self.active_thread_can_side_question();
                    let side_history = self.active_thread_side_question_history();
                    let persisted_side = tid
                        .as_deref()
                        .and_then(|id| self.timelines.get(id))
                        .map(|tl| tl.side_answers.clone())
                        .unwrap_or_default();
                    ui.resizable(drawer_width)
                        .size_second()
                        .min(300)
                        .max(680)
                        .min_rest(360)
                        .first(|ui| {
                            self.show_center_body(ui);
                        })
                        .second(|ui| {
                            *drawer_action = show_drawer(
                                ui,
                                &mut self.drawer,
                                cwd.as_deref(),
                                tid.as_deref(),
                                can_side,
                                side_history,
                                &persisted_side,
                            );
                        });
                } else {
                    self.show_center_body(ui);
                }
            });
    }

    fn show_center_body(&mut self, ui: &mut Ui<'_>) {
        let theme = ui.theme();
        ui.column()
            .fill()
            .min_w(0)
            .overflow_hidden()
            .bg(theme.background)
            .children(|ui| {
                // Connection banner if not connected
                match &self.connection {
                    ConnectionState::Reconnecting { attempt, reason } => {
                        ui.row().w_fill().px(20).pt(6).children(|ui| {
                            ui.alert(t!(
                                "banner-reconnecting",
                                attempt = *attempt,
                                reason = reason.as_str(),
                            ))
                            .warning();
                        });
                    }
                    ConnectionState::Unauthorized { message } => {
                        ui.row()
                            .w_fill()
                            .px(20)
                            .pt(6)
                            .gap(8)
                            .items_center()
                            .children(|ui| {
                                ui.alert(t!("banner-auth-required", message = message.as_str()))
                                    .danger();
                                if ui.button(t!("banner-repair")).small().primary().clicked() {
                                    ui.open_dialog(HOSTS_DIALOG_KEY);
                                }
                            });
                    }
                    _ => {}
                }

                // Index error notice (Verre product rule #9: no silent failure)
                if let Some(err) = self
                    .app_info
                    .as_ref()
                    .and_then(|i| i.index_error.as_deref())
                {
                    ui.row().w_fill().px(20).pt(6).children(|ui| {
                        ui.alert(t!("banner-index-memory", error = err)).warning();
                    });
                }

                // Empty / Welcome state when no host configured
                if self.config_store.active_host().is_none() {
                    ui.column()
                        .fill()
                        .items_center()
                        .justify_center()
                        .p(32)
                        .children(|ui| {
                            ui.empty(t!("welcome-title"))
                                .icon(IconName::Server)
                                .description(t!("welcome-desc"))
                                .children(|ui| {
                                    if ui
                                        .button(t!("welcome-cta"))
                                        .icon(IconName::Plug)
                                        .primary()
                                        .clicked()
                                    {
                                        ui.open_dialog(HOSTS_DIALOG_KEY);
                                    }
                                });
                        });
                    return;
                }

                // New thread setup screen
                if self.creating_new_thread {
                    self.show_new_thread_body(ui);
                    return;
                }

                // Open thread timeline + composer
                if let Some(tid) = self.active_thread_id.clone() {
                    if let Some(timeline) = self.timelines.get(&tid).cloned() {
                        if let Some(tl_action) = show_timeline(
                            ui,
                            &timeline,
                            &self.threads,
                            &self.agents,
                            &mut self.question_drafts,
                            &mut self.timeline_scroll,
                            &mut self.thread_find,
                        ) {
                            match tl_action {
                                TimelineAction::LoadOlder => {
                                    self.timeline_scroll.mark_loading_older();
                                    self.bridge.load_older_items(tid.clone());
                                }
                                TimelineAction::LoadToolItem { item_id } => {
                                    self.bridge.fetch_thread_item(tid.clone(), item_id);
                                }
                                TimelineAction::Respond {
                                    request_id,
                                    resolution,
                                } => {
                                    self.bridge.respond_request(
                                        tid.clone(),
                                        request_id,
                                        resolution,
                                    );
                                }
                                TimelineAction::OpenChildThread(child_id) => {
                                    self.bridge.open_thread(child_id);
                                }
                                TimelineAction::PreviewFile(path) => {
                                    self.drawer.open_tab(DrawerTab::File);
                                    self.drawer.file_query = path.clone();
                                    if let Some(cwd) = timeline.thread.cwd.clone() {
                                        self.drawer.file_preview = None;
                                        self.bridge.read_workspace_file(cwd, path);
                                    }
                                }
                                TimelineAction::ForkThread { turn_id } => {
                                    self.bridge.fork_thread(tid.clone(), turn_id, None);
                                }
                                TimelineAction::RequestEditMessage {
                                    action,
                                    content,
                                    last_user_message_id,
                                } => {
                                    self.pending_edit = Some(PendingEditDialog {
                                        thread_id: tid.clone(),
                                        action,
                                        content,
                                        last_user_message_id,
                                        busy: false,
                                        background_work: false,
                                    });
                                    self.pending_open_edit_dialog = true;
                                }
                                TimelineAction::RequestRewindFiles { user_message_id } => {
                                    let can_preview = self
                                        .agents
                                        .iter()
                                        .find(|a| a.id == timeline.thread.agent_id)
                                        .is_some_and(|a| {
                                            a.capabilities.history_edit.preview_rewind_files
                                        });
                                    self.pending_rewind = Some(PendingRewindDialog {
                                        thread_id: tid.clone(),
                                        user_message_id: user_message_id.clone(),
                                        phase: if can_preview {
                                            RewindPhase::Loading
                                        } else {
                                            RewindPhase::Ready(None)
                                        },
                                        busy: false,
                                    });
                                    self.pending_open_rewind_dialog = true;
                                    if can_preview {
                                        self.bridge.rewind_files(
                                            tid.clone(),
                                            user_message_id,
                                            true,
                                        );
                                    }
                                }
                                TimelineAction::FindQuery(query) => {
                                    self.bridge.find_in_thread(tid.clone(), query);
                                }
                            }
                        }

                        let agent = self
                            .agents
                            .iter()
                            .find(|a| a.id == timeline.thread.agent_id);
                        let external_limits = agent.is_some_and(|a| a.rate_limits_external);
                        let rate_limits: &[RateLimit] =
                            if !external_limits && !timeline.usage.rate_limits.is_empty() {
                                &timeline.usage.rate_limits
                            } else if let Some(a) = agent {
                                &a.rate_limits
                            } else {
                                &[]
                            };
                        let can_side_cmd = timeline.thread.resumable
                            && agent.is_some_and(|a| a.capabilities.side_question)
                            && !timeline.commands.iter().any(|c| c.name == "btw");
                        let commands_with_btw: Vec<SlashCommand>;
                        let effective_commands: &[SlashCommand] = if can_side_cmd {
                            let mut cmds = timeline.commands.clone();
                            cmds.push(SlashCommand {
                                name: "btw".into(),
                                description: Some(t!("side-command").to_string()),
                                input_hint: None,
                                native: Some(false),
                                leaves_thread: None,
                            });
                            commands_with_btw = cmds;
                            &commands_with_btw
                        } else {
                            &timeline.commands
                        };
                        let connected =
                            matches!(self.connection, ConnectionState::Connected { .. });
                        let active_model = timeline
                            .thread
                            .model
                            .as_deref()
                            .filter(|m| !m.trim().is_empty())
                            .or_else(|| {
                                timeline
                                    .items
                                    .iter()
                                    .rev()
                                    .find_map(|item| match &item.kind {
                                        ItemKind::TurnEnd { run, .. } => {
                                            run.model.as_deref().filter(|m| !m.trim().is_empty())
                                        }
                                        _ => None,
                                    })
                            });
                        let comp_action = show_composer(
                            ui,
                            ComposerView {
                                state: &mut self.composer,
                                agent,
                                status: Some(timeline.thread.status),
                                resumable: timeline.thread.resumable,
                                connected,
                                options: &timeline.options,
                                selected_overrides: None,
                                needs_session_for_options: false,
                                commands: effective_commands,
                                queue: &timeline.queue,
                                usage: Some(&timeline.usage),
                                rate_limits,
                                active_model,
                                has_cwd: timeline.thread.cwd.is_some(),
                                new_thread: None,
                            },
                        );
                        if let Some(act) = comp_action {
                            self.handle_existing_thread_composer_action(&tid, &timeline, act);
                        }
                    } else {
                        ui.column()
                            .fill()
                            .items_center()
                            .justify_center()
                            .gap(10)
                            .children(|ui| {
                                ui.spinner().size(22);
                                ui.text(t!("loading-conversation")).muted();
                            });
                    }
                } else {
                    ui.column()
                        .fill()
                        .items_center()
                        .justify_center()
                        .p(32)
                        .children(|ui| {
                            ui.empty(t!("empty-select-title"))
                                .icon(IconName::MessageSquare)
                                .description(t!("empty-select-desc"))
                                .children(|ui| {
                                    let connected = matches!(
                                        self.connection,
                                        ConnectionState::Connected { .. }
                                    );
                                    if ui
                                        .button(t!("sidebar-new-chat"))
                                        .icon(IconName::Plus)
                                        .primary()
                                        .disabled(!connected)
                                        .clicked()
                                    {
                                        self.start_new_thread_flow(None);
                                    }
                                });
                        });
                }
            });
    }

    fn show_new_thread_body(&mut self, ui: &mut Ui<'_>) {
        self.ensure_new_thread_defaults();
        let installed_agents: Vec<AgentInfo> = self
            .agents
            .iter()
            .filter(|a| a.installed)
            .cloned()
            .collect();
        let picker_agents: Vec<AgentInfo> = if installed_agents.is_empty() {
            self.agents.clone()
        } else {
            installed_agents
        };
        let quick_dirs = self.quick_chat_dirs().to_vec();
        let visible_projects: Vec<Project> = self
            .projects
            .iter()
            .filter(|p| !p.hidden && !is_quick_chat(Some(&p.path), &quick_dirs))
            .cloned()
            .collect();
        let home_dir = self.app_info.as_ref().map(|i| i.home_dir.clone());
        let can_manage_host = self.app_info.as_ref().is_some_and(|i| i.manage_host);

        let effective_cwd =
            (!self.new_thread.cwd.trim().is_empty()).then(|| self.new_thread.cwd.clone());
        let selected_project = effective_cwd.as_deref().and_then(|cwd| {
            let norm = normalize_path(cwd);
            self.projects
                .iter()
                .find(|p| normalize_path(&p.path) == norm)
                .cloned()
        });
        let selected_name = effective_cwd.as_deref().map(|cwd| {
            selected_project
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_else(|| {
                    let base = short_path(cwd);
                    if base.is_empty() {
                        tilde_path(cwd, home_dir.as_deref())
                    } else {
                        base.to_owned()
                    }
                })
        });
        let duplicate_project_name = selected_name.as_deref().is_some_and(|name| {
            let lower = name.to_lowercase();
            visible_projects
                .iter()
                .filter(|p| p.name.to_lowercase() == lower)
                .count()
                > 1
        });
        let missing_folder = selected_project.as_ref().is_some_and(|p| !p.exists);

        let agent_snapshot = self
            .agents
            .iter()
            .find(|a| a.id == self.new_thread.agent_id)
            .cloned();
        let rate_limits: Vec<RateLimit> = agent_snapshot
            .as_ref()
            .map(|a| a.rate_limits.clone())
            .unwrap_or_default();
        let connected = matches!(self.connection, ConnectionState::Connected { .. });
        let can_start = connected && !self.new_thread.agent_id.is_empty() && !missing_folder;

        let mut comp_action = None;
        let theme = ui.theme();

        // Vertically centered NewThread layout matching Verre's NewThread.tsx:
        // [Centered Project Monogram + Name / "New thread"] -> [Composer with AgentPicker & ProjectPicker]
        ui.column()
            .fill()
            .justify_center()
            .items_center()
            .pb(24)
            .children(|ui| {
                ui.column()
                    .w_fill()
                    .max_w(760)
                    .px(24)
                    .pb(18)
                    .gap(4)
                    .items_center()
                    .children(|ui| {
                        if let (Some(cwd), Some(name)) =
                            (effective_cwd.as_deref(), selected_name.as_deref())
                        {
                            ui.row().gap(10).items_center().children(|ui| {
                                if missing_folder {
                                    ui.icon(IconName::Folder)
                                        .size(26)
                                        .text_color(theme.muted_foreground.alpha(0.7));
                                } else {
                                    draw_project_monogram(ui, name, 28.0);
                                }
                                ui.heading(name);
                            });
                            if duplicate_project_name || missing_folder {
                                ui.text(tilde_path(cwd, home_dir.as_deref()))
                                    .mono()
                                    .text_sm()
                                    .muted()
                                    .truncate();
                            }
                        } else {
                            ui.heading(t!("new-thread-title"));
                        }
                    });

                comp_action = show_composer(
                    ui,
                    ComposerView {
                        state: &mut self.composer,
                        agent: agent_snapshot.as_ref(),
                        status: None,
                        resumable: true,
                        connected: can_start,
                        options: &self.new_thread.options,
                        selected_overrides: Some(&self.new_thread.selected_options),
                        needs_session_for_options: self.new_thread.needs_session,
                        commands: &self.new_thread.commands,
                        queue: &[],
                        usage: None,
                        rate_limits: &rate_limits,
                        active_model: None,
                        has_cwd: effective_cwd.is_some(),
                        new_thread: Some(NewThreadComposerControls {
                            agents: &picker_agents,
                            selected_agent_id: &self.new_thread.agent_id,
                            projects: &visible_projects,
                            selected_cwd: effective_cwd.as_deref(),
                            home_dir: home_dir.as_deref(),
                            can_manage_host,
                            project_search: &mut self.new_thread.project_search,
                        }),
                    },
                );
            });

        if let Some(act) = comp_action {
            match act {
                ComposerAction::Send => {
                    let content = self.composer.build_content();
                    self.composer.sending = true;
                    let msg_id = self.bridge.start_thread(
                        self.new_thread.agent_id.clone(),
                        self.new_thread.cwd.clone(),
                        content,
                        self.new_thread.selected_options.clone(),
                        None,
                        false,
                    );
                    self.composer.in_flight_message_id = Some(msg_id);
                }
                ComposerAction::CancelSend => {
                    if let Some(msg_id) = self.composer.in_flight_message_id.clone() {
                        self.bridge.cancel_send(msg_id);
                    }
                }
                ComposerAction::RecoverSend => {
                    if let Some(rec) = self.composer.recovery.clone() {
                        self.composer.sending = true;
                        let msg_id = self.bridge.start_thread(
                            self.new_thread.agent_id.clone(),
                            self.new_thread.cwd.clone(),
                            rec.content,
                            self.new_thread.selected_options.clone(),
                            Some(rec.client_message_id),
                            true,
                        );
                        self.composer.in_flight_message_id = Some(msg_id);
                    }
                }
                ComposerAction::SendAnyway => {
                    self.composer.recovery = None;
                    let content = self.composer.build_content();
                    self.composer.sending = true;
                    let msg_id = self.bridge.start_thread(
                        self.new_thread.agent_id.clone(),
                        self.new_thread.cwd.clone(),
                        content,
                        self.new_thread.selected_options.clone(),
                        None,
                        false,
                    );
                    self.composer.in_flight_message_id = Some(msg_id);
                }
                ComposerAction::DismissRecovery => {
                    self.composer.recovery = None;
                }
                ComposerAction::SetOption { option_id, value } => {
                    self.new_thread.selected_options.insert(option_id, value);
                    self.request_new_thread_options(false);
                }
                ComposerAction::PrepareNewOptions => {
                    self.request_new_thread_options(true);
                }
                ComposerAction::QueryFiles(query) => {
                    if !self.new_thread.cwd.is_empty() {
                        self.bridge.find_files(self.new_thread.cwd.clone(), query);
                    }
                }
                ComposerAction::SelectAgent(agent_id) => {
                    if self.new_thread.agent_id != agent_id {
                        self.new_thread.agent_id = agent_id;
                        self.new_thread.selected_options.clear();
                        self.new_thread.options.clear();
                        self.new_thread.commands.clear();
                        self.request_new_thread_options(false);
                    }
                }
                ComposerAction::RefreshAgents => {
                    self.bridge.refresh_agents();
                }
                ComposerAction::SelectProject(path) => {
                    self.new_thread.cwd = path.unwrap_or_default();
                    self.new_thread.options_loaded_for = None;
                    self.request_new_thread_options(false);
                }
                ComposerAction::AddFolder => {
                    self.open_folder_browser(FolderBrowserTarget::NewThread);
                }
                ComposerAction::Interrupt | ComposerAction::CancelQueued(_) => {}
            }
        }
    }

    fn handle_existing_thread_composer_action(
        &mut self,
        tid: &str,
        timeline: &ThreadTimeline,
        act: ComposerAction,
    ) {
        match act {
            ComposerAction::Send => {
                let content = self.composer.build_content();
                let can_side_cmd = timeline.thread.resumable
                    && self
                        .agents
                        .iter()
                        .find(|a| a.id == timeline.thread.agent_id)
                        .is_some_and(|a| a.capabilities.side_question)
                    && !timeline.commands.iter().any(|c| c.name == "btw");
                if can_side_cmd {
                    if let Some(question) = side_question_of(&content) {
                        if content
                            .iter()
                            .any(|b| matches!(b, ContentBlock::Image { .. }))
                        {
                            self.pending_toasts
                                .push((true, t!("side-text-only").to_string()));
                            return;
                        }
                        self.composer.clear_after_send();
                        self.drawer.open_tab(DrawerTab::Side);
                        if !question.is_empty() {
                            let qid = self.drawer.push_side_question(tid, question.clone());
                            self.bridge.ask_side_question(tid.to_owned(), qid, question);
                        }
                        return;
                    }
                }
                self.composer.sending = true;
                self.timeline_scroll.request_scroll_to_end();
                let msg_id = self
                    .bridge
                    .send_message(tid.to_owned(), content, None, false);
                self.composer.in_flight_message_id = Some(msg_id);
            }
            ComposerAction::CancelSend => {
                if let Some(msg_id) = self.composer.in_flight_message_id.clone() {
                    self.bridge.cancel_send(msg_id);
                }
            }
            ComposerAction::Interrupt => {
                let queued_ids: Vec<String> = timeline.queue.iter().map(|q| q.id.clone()).collect();
                self.bridge.interrupt_thread(tid.to_owned(), queued_ids);
            }
            ComposerAction::CancelQueued(qid) => {
                self.bridge.cancel_queued(tid.to_owned(), qid);
            }
            ComposerAction::RecoverSend => {
                if let Some(rec) = self.composer.recovery.clone() {
                    self.composer.sending = true;
                    let msg_id = self.bridge.send_message(
                        tid.to_owned(),
                        rec.content,
                        Some(rec.client_message_id),
                        true,
                    );
                    self.composer.in_flight_message_id = Some(msg_id);
                }
            }
            ComposerAction::SendAnyway => {
                self.composer.recovery = None;
                let content = self.composer.build_content();
                self.composer.sending = true;
                let msg_id = self
                    .bridge
                    .send_message(tid.to_owned(), content, None, false);
                self.composer.in_flight_message_id = Some(msg_id);
            }
            ComposerAction::DismissRecovery => {
                self.composer.recovery = None;
            }
            ComposerAction::SetOption { option_id, value } => {
                self.bridge
                    .set_thread_option(tid.to_owned(), option_id, value);
            }
            ComposerAction::QueryFiles(query) => {
                if let Some(cwd) = timeline.thread.cwd.clone() {
                    self.bridge.find_files(cwd, query);
                }
            }
            ComposerAction::PrepareNewOptions
            | ComposerAction::SelectAgent(_)
            | ComposerAction::RefreshAgents
            | ComposerAction::SelectProject(_)
            | ComposerAction::AddFolder => {}
        }
    }

    fn start_new_thread_flow(&mut self, project_path: Option<String>) {
        self.creating_new_thread = true;
        self.active_thread_id = None;
        self.composer.recovery = None;
        self.new_thread.cwd = project_path.unwrap_or_default();
        self.new_thread.project_search.clear();
        self.ensure_new_thread_defaults();
        self.request_new_thread_options(false);
    }

    fn handle_drawer_action(&mut self, action: DrawerAction) {
        let cwd = self.current_cwd();
        let tid = self.active_thread_id.clone();
        match action {
            DrawerAction::Close => {
                self.drawer.open = false;
            }
            DrawerAction::SwitchTab(tab) => {
                self.open_drawer_tab(tab);
            }
            DrawerAction::RefreshGit => {
                if let Some(cwd) = cwd {
                    self.drawer.git_status = None;
                    self.bridge.load_git_status(cwd);
                }
            }
            DrawerAction::SelectDiffFile(path) => {
                self.drawer.selected_diff_path = Some(path.clone());
                self.drawer.git_diff = None;
                if let Some(cwd) = cwd {
                    self.bridge.load_git_diff(cwd, path);
                }
            }
            DrawerAction::CollapseDiffFile => {
                self.drawer.selected_diff_path = None;
                self.drawer.git_diff = None;
            }
            DrawerAction::MentionFile(path) => {
                if !self.composer.draft.is_empty() && !self.composer.draft.ends_with(' ') {
                    self.composer.draft.push(' ');
                }
                self.composer.draft.push('@');
                self.composer.draft.push_str(&path);
                self.composer.draft.push(' ');
            }
            DrawerAction::ReadFile(path) => {
                self.drawer.open_tab(DrawerTab::File);
                self.drawer.file_query = path.clone();
                self.drawer.file_preview = None;
                if let Some(cwd) = cwd {
                    self.bridge.read_workspace_file(cwd, path);
                }
            }
            DrawerAction::SavePdf(path) => {
                if let Some(cwd) = cwd {
                    let filename = short_path(&path);
                    let save_dir = dirs::download_dir()
                        .or_else(dirs::home_dir)
                        .unwrap_or_else(std::env::temp_dir);
                    let save_to = save_dir.join(filename);
                    self.bridge.download_pdf(cwd, path, save_to);
                }
            }
            DrawerAction::RefreshRaw => {
                if let Some(tid) = tid {
                    self.drawer.raw_entries = None;
                    self.bridge.load_raw_log(tid);
                }
            }
            DrawerAction::AskSideQuestion {
                thread_id,
                question,
            } => {
                let qid = self.drawer.push_side_question(&thread_id, question.clone());
                self.bridge.ask_side_question(thread_id, qid, question);
            }
            DrawerAction::ClearSideQuestions(thread_id) => {
                self.drawer.clear_side_questions(&thread_id);
                if let Some(tl) = self.timelines.get_mut(&thread_id) {
                    tl.side_answers.clear();
                }
                self.bridge.clear_side_answers(thread_id);
            }
        }
    }

    fn show_edit_message_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(snapshot) = self.pending_edit.clone() else {
            return;
        };
        let title = match &snapshot.action {
            MessageEditAction::Rollback { .. } => {
                if snapshot.background_work {
                    t!("thread-detach-background-title").to_string()
                } else {
                    t!("history-rollback-title").to_string()
                }
            }
            MessageEditAction::Fork { .. } => t!("history-edit-in-branch-title").to_string(),
            MessageEditAction::NewThread => t!("history-edit-in-new-chat-title").to_string(),
        };
        let body = match &snapshot.action {
            MessageEditAction::Rollback { .. } => t!("history-rollback-body").to_string(),
            MessageEditAction::Fork { .. } => t!("history-edit-in-branch-body").to_string(),
            MessageEditAction::NewThread => t!("history-edit-in-new-chat-body").to_string(),
        };
        let confirm_label = match &snapshot.action {
            MessageEditAction::Rollback { .. } => {
                if snapshot.background_work {
                    t!("history-release-and-edit").to_string()
                } else {
                    t!("history-rollback-confirm").to_string()
                }
            }
            MessageEditAction::Fork { .. } => t!("history-edit-in-branch-confirm").to_string(),
            MessageEditAction::NewThread => t!("history-edit-in-new-chat-confirm").to_string(),
        };
        let is_destructive = matches!(snapshot.action, MessageEditAction::Rollback { .. })
            && snapshot.background_work;

        let mut cancel_clicked = false;
        let mut confirm_clicked = false;

        ui.dialog(EDIT_MESSAGE_DIALOG_KEY)
            .title(&title)
            .children(|ui| {
                ui.column().w_fill().gap(14).children(|ui| {
                    if is_destructive {
                        ui.alert(t!("thread-detach-background-body")).warning();
                    }
                    ui.text(&body).text_sm().muted().w_fill();
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.spacer();
                        if ui
                            .button(t!("action-cancel"))
                            .ghost()
                            .disabled(snapshot.busy)
                            .clicked()
                        {
                            cancel_clicked = true;
                        }
                        let btn = ui.button(&confirm_label).disabled(snapshot.busy);
                        let clicked = if is_destructive {
                            btn.danger().clicked()
                        } else {
                            btn.primary().clicked()
                        };
                        if clicked {
                            confirm_clicked = true;
                        }
                    });
                });
            });

        if cancel_clicked {
            self.pending_edit = None;
            ui.close_dialog(EDIT_MESSAGE_DIALOG_KEY);
        } else if confirm_clicked {
            match snapshot.action {
                MessageEditAction::Rollback { turn_id } => {
                    if let Some(last_id) = snapshot.last_user_message_id {
                        if let Some(edit) = self.pending_edit.as_mut() {
                            edit.busy = true;
                        }
                        self.bridge.rollback_thread(
                            snapshot.thread_id,
                            turn_id,
                            last_id,
                            snapshot.content,
                            snapshot.background_work,
                        );
                    } else {
                        self.pending_edit = None;
                        ui.close_dialog(EDIT_MESSAGE_DIALOG_KEY);
                    }
                }
                MessageEditAction::Fork { turn_id } => {
                    if let Some(edit) = self.pending_edit.as_mut() {
                        edit.busy = true;
                    }
                    self.bridge.fork_thread(
                        snapshot.thread_id,
                        Some(turn_id),
                        Some(snapshot.content),
                    );
                }
                MessageEditAction::NewThread => {
                    let summary = self
                        .timelines
                        .get(&snapshot.thread_id)
                        .map(|tl| tl.thread.clone())
                        .or_else(|| {
                            self.threads
                                .iter()
                                .find(|t| t.id == snapshot.thread_id)
                                .cloned()
                        });
                    self.pending_edit = None;
                    ui.close_dialog(EDIT_MESSAGE_DIALOG_KEY);
                    if let Some(summary) = summary {
                        let cwd = summary
                            .cwd
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToOwned::to_owned);
                        self.new_thread.agent_id = summary.agent_id;
                        self.start_new_thread_flow(cwd);
                        if !self.composer.restore_from_blocks(&snapshot.content) {
                            self.pending_toasts
                                .push((false, t!("history-images-not-restored").to_string()));
                        }
                    }
                }
            }
        }
    }

    fn show_rewind_files_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(snapshot) = self.pending_rewind.clone() else {
            return;
        };
        let theme = ui.theme();
        let sem = semantics(&theme);

        let title = match &snapshot.phase {
            RewindPhase::Skipped(_) => t!("history-rewound").to_string(),
            _ => t!("history-rewind-title").to_string(),
        };
        let preview = match &snapshot.phase {
            RewindPhase::Ready(res) => res.as_ref(),
            _ => None,
        };
        let failure: Option<String> = match &snapshot.phase {
            RewindPhase::Error(msg) => Some(msg.clone()),
            RewindPhase::Ready(Some(res)) if !res.can_rewind => Some(
                res.error
                    .clone()
                    .unwrap_or_else(|| t!("history-rewind-unavailable").to_string()),
            ),
            _ => None,
        };
        let ready = matches!(snapshot.phase, RewindPhase::Ready(_)) && failure.is_none();

        let mut close_clicked = false;
        let mut confirm_clicked = false;

        ui.dialog(REWIND_FILES_DIALOG_KEY)
            .title(&title)
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    if ready {
                        ui.text(t!("history-rewind-body"))
                            .text_sm()
                            .muted()
                            .w_fill();
                    }
                    match &snapshot.phase {
                        RewindPhase::Loading => {
                            ui.row().gap(8).items_center().children(|ui| {
                                ui.spinner().size(14);
                                ui.text(t!("history-checking")).text_sm().muted();
                            });
                        }
                        RewindPhase::Skipped(count) => {
                            ui.alert(t!("history-rewound-skipped", count = *count))
                                .warning();
                        }
                        _ if failure.is_some() => {
                            if let Some(msg) = &failure {
                                ui.alert(msg).danger();
                            }
                        }
                        RewindPhase::Ready(Some(res)) => {
                            if res.files_changed.is_empty() {
                                ui.text(t!("history-rewind-no-files"))
                                    .text_sm()
                                    .muted()
                                    .w_fill();
                            } else {
                                ui.row().w_fill().gap(8).items_center().children(|ui| {
                                    ui.text(t!(
                                        "history-rewind-file-list",
                                        count = res.files_changed.len()
                                    ))
                                    .text_sm()
                                    .muted();
                                    ui.spacer();
                                    if res.insertions.unwrap_or(0) > 0
                                        || res.deletions.unwrap_or(0) > 0
                                    {
                                        ui.text(format!("+{}", res.insertions.unwrap_or(0)))
                                            .mono()
                                            .text_sm()
                                            .text_color(sem.diff_add_fg);
                                        ui.text(format!("-{}", res.deletions.unwrap_or(0)))
                                            .mono()
                                            .text_sm()
                                            .text_color(sem.diff_del_fg);
                                    }
                                });
                                ui.scroll()
                                    .w_fill()
                                    .max_h(200)
                                    .p(8)
                                    .bg(theme.muted)
                                    .rounded(8)
                                    .children(|ui| {
                                        ui.column().w_fill().gap(3).children(|ui| {
                                            for file in &res.files_changed {
                                                ui.text(file).mono().text_sm().truncate().w_fill();
                                            }
                                        });
                                    });
                            }
                        }
                        RewindPhase::Ready(None) | RewindPhase::Error(_) => {}
                    }

                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.spacer();
                        if ready {
                            if ui
                                .button(t!("action-cancel"))
                                .ghost()
                                .disabled(snapshot.busy)
                                .clicked()
                            {
                                close_clicked = true;
                            }
                            if ui
                                .button(t!("history-rewind-confirm"))
                                .primary()
                                .disabled(snapshot.busy)
                                .clicked()
                            {
                                confirm_clicked = true;
                            }
                        } else if ui.button(t!("action-close")).ghost().clicked() {
                            close_clicked = true;
                        }
                    });
                });
            });

        if close_clicked {
            self.pending_rewind = None;
            ui.close_dialog(REWIND_FILES_DIALOG_KEY);
        } else if confirm_clicked {
            if let Some(rewind) = self.pending_rewind.as_mut() {
                rewind.busy = true;
            }
            self.bridge
                .rewind_files(snapshot.thread_id, snapshot.user_message_id, false);
        }
        let _ = preview;
    }

    fn open_delete_thread_dialog(&mut self, thread: ThreadSummary) {
        let tid = thread.id.clone();
        self.pending_delete = Some(PendingDeleteDialog {
            thread,
            children: None,
            error: None,
            deleting: false,
        });
        self.pending_open_delete_dialog = true;
        self.bridge.delete_thread_preview(tid);
    }

    fn show_delete_thread_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(snapshot) = self.pending_delete.clone() else {
            return;
        };
        let agent_name = self
            .agents
            .iter()
            .find(|a| a.id == snapshot.thread.agent_id)
            .map(|a| a.name.as_str())
            .unwrap_or(snapshot.thread.agent_id.as_str())
            .to_owned();
        let display_title = if snapshot.thread.title.trim().is_empty() {
            t!("sidebar-untitled").to_string()
        } else {
            snapshot.thread.title.clone()
        };

        let mut cancel_clicked = false;
        let mut retry_clicked = false;
        let mut confirm_clicked = false;

        ui.dialog(DELETE_THREAD_DIALOG_KEY)
            .title(t!("thread-delete-title"))
            .children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    ui.text(format!("“{display_title}”")).font_medium().w_fill();
                    ui.text(t!("thread-delete-body", agent = agent_name.as_str()))
                        .text_sm()
                        .muted()
                        .w_fill();
                    if let Some(children) = &snapshot.children {
                        if !children.is_empty() {
                            ui.alert(t!("thread-delete-children", count = children.len()))
                                .warning();
                        }
                    }
                    if let Some(err) = &snapshot.error {
                        ui.alert(err).danger();
                    }

                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.spacer();
                        if ui
                            .button(t!("action-cancel"))
                            .ghost()
                            .disabled(snapshot.deleting)
                            .clicked()
                        {
                            cancel_clicked = true;
                        }
                        if snapshot.error.is_some() {
                            if ui.button(t!("action-retry")).primary().clicked() {
                                retry_clicked = true;
                            }
                        } else {
                            let label = if snapshot.children.is_some() {
                                t!("thread-delete-confirm").to_string()
                            } else {
                                t!("action-loading").to_string()
                            };
                            if ui
                                .button(&label)
                                .danger()
                                .disabled(snapshot.deleting || snapshot.children.is_none())
                                .clicked()
                            {
                                confirm_clicked = true;
                            }
                        }
                    });
                });
            });

        if cancel_clicked {
            self.pending_delete = None;
            ui.close_dialog(DELETE_THREAD_DIALOG_KEY);
        } else if retry_clicked {
            if let Some(del) = self.pending_delete.as_mut() {
                del.error = None;
                del.children = None;
            }
            self.bridge.delete_thread_preview(snapshot.thread.id);
        } else if confirm_clicked {
            if let Some(children) = snapshot.children {
                if let Some(del) = self.pending_delete.as_mut() {
                    del.deleting = true;
                }
                self.bridge.delete_thread(snapshot.thread.id, children);
            }
        }
    }
}

impl App for VerreRemoteApp {
    fn update(&mut self, app: &mut AppControl<'_>) {
        self.bridge.set_waker(app.waker());
        if !self.initial_connect_done {
            self.initial_connect_done = true;
            if self.config_store.active_host().is_some() {
                self.connect_active_host();
            }
        }

        // Single-instance activation handling (e.g. second launch with a #pair= URL)
        if let Some(instance) = &self.single_instance {
            instance.wake_with(app.waker());
            for act in instance.activations() {
                if let Some(link) = act
                    .args()
                    .iter()
                    .skip(1)
                    .map(|a| a.to_string_lossy().into_owned())
                    .find(|a| a.starts_with("http://") || a.starts_with("https://"))
                {
                    self.pair_form.prefill_input(&link);
                    self.pending_open_hosts_dialog = true;
                }
                if !app.windows().contains(&Window::MAIN) {
                    app.open_window(Window::MAIN, main_window_options());
                } else {
                    app.show_window(Window::MAIN);
                    app.focus_window_with_token(Window::MAIN, act.activation_token());
                }
            }
        }

        // Optional system tray setup when close_to_tray is enabled
        if self.config_store.config.close_to_tray && !self.tray_tried {
            self.tray_tried = true;
            if let Ok(tray) = Tray::new("io.verre.remote", &tray_icon_bitmap()) {
                tray.wake_with(app.waker());
                tray.set_tooltip("Verre Remote");
                tray.set_menu(
                    &TrayMenu::new()
                        .item(TrayItem::new("open", t!("tray-open").to_string()))
                        .separator()
                        .item(TrayItem::new("quit", t!("tray-quit").to_string())),
                );
                self.tray = Some(tray);
            }
        }

        let tray_events: Vec<_> = self.tray.iter().flat_map(Tray::events).collect();
        for ev in tray_events {
            match ev {
                TrayEvent::Clicked => {
                    if !app.windows().contains(&Window::MAIN) {
                        app.open_window(Window::MAIN, main_window_options());
                    } else {
                        app.show_window(Window::MAIN);
                        app.focus_window(Window::MAIN);
                    }
                }
                TrayEvent::Menu(id) if id == "open" => {
                    if !app.windows().contains(&Window::MAIN) {
                        app.open_window(Window::MAIN, main_window_options());
                    } else {
                        app.show_window(Window::MAIN);
                        app.focus_window(Window::MAIN);
                    }
                }
                TrayEvent::Menu(id) if id == "quit" => {
                    self.bridge.disconnect();
                    app.quit();
                    return;
                }
                _ => {}
            }
        }

        // Notification click handling
        if !self.notifications_tried {
            self.notifications_tried = true;
            if let Ok(n) = Notifications::new("Verre Remote", app.waker()) {
                self.notifications = Some(n);
            }
        }
        let clicked_threads: Vec<String> = self
            .notifications
            .iter()
            .flat_map(Notifications::clicked)
            .collect();
        for thread_id in clicked_threads {
            if !app.windows().contains(&Window::MAIN) {
                app.open_window(Window::MAIN, main_window_options());
            } else {
                app.show_window(Window::MAIN);
                app.focus_window(Window::MAIN);
            }
            self.bridge.open_thread(thread_id);
        }

        // Reopen on macOS Dock click
        if app.reopened() {
            if !app.windows().contains(&Window::MAIN) {
                app.open_window(Window::MAIN, main_window_options());
            } else {
                app.show_window(Window::MAIN);
                app.focus_window(Window::MAIN);
            }
        }

        // Sync visibility -> app.presence on the remote host
        let visible = app.is_window_visible(Window::MAIN) && !app.is_window_minimized(Window::MAIN);
        self.window_minimized_or_hidden = !visible;
        if visible != self.last_visible {
            self.last_visible = visible;
            self.bridge.set_visible(visible);
            if visible {
                if let Some(tid) = self.active_thread_id.as_deref() {
                    self.unread_completed.remove(tid);
                }
            }
        }

        self.drain_bridge();

        let badge = compute_badge_state(&self.threads, &self.unread_completed);
        if badge != self.last_badge {
            self.last_badge = badge;
            if let Some(tray) = &self.tray {
                if badge.count == 0 {
                    tray.set_tooltip("Verre Remote");
                } else if badge.tone == BadgeTone::Input {
                    tray.set_tooltip(&format!("Verre Remote ({} awaiting input)", badge.count));
                } else {
                    tray.set_tooltip(&format!("Verre Remote ({})", badge.count));
                }
            }
        }

        if app.windows().is_empty() && !self.config_store.config.close_to_tray {
            self.bridge.disconnect();
            app.quit();
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        if self.config_store.config.close_to_tray && self.tray.is_some() {
            return true;
        }
        self.bridge.disconnect();
        true
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.bridge.set_waker(ui.waker());
        self.drain_bridge();

        if !self.theme_initialized {
            self.theme_initialized = true;
            let motion = ui.theme().motion;
            let mut light = light_theme();
            light.motion = motion;
            let mut dark = dark_theme();
            dark.motion = motion;
            ui.set_themes(light, dark);
            Self::apply_appearance(ui, self.config_store.config.appearance);
            if self.config_store.config.language != LanguagePref::System {
                apply_language(ui, self.config_store.config.language);
            }
        }

        // Global desktop shortcuts
        if ui.shortcut_pressed(Shortcut::command('n'))
            && matches!(self.connection, ConnectionState::Connected { .. })
        {
            self.start_new_thread_flow(None);
        }
        if ui.shortcut_pressed(Shortcut::command('k')) {
            self.sidebar_open = true;
            self.search_open = true;
        }
        if ui.shortcut_pressed(Shortcut::command('f')) {
            if let Some(tid) = self.active_thread_id.clone() {
                if !self.creating_new_thread {
                    self.thread_find.open_for_thread(&tid);
                }
            }
        }
        if ui.shortcut_pressed(Shortcut::command(',')) {
            self.bridge.load_remote_status();
            ui.open_dialog(SETTINGS_DIALOG_KEY);
        }
        if ui.shortcut_pressed(Shortcut::command('r'))
            && matches!(self.connection, ConnectionState::Connected { .. })
        {
            self.bridge.refresh_all();
        }

        if std::mem::take(&mut self.pending_open_hosts_dialog) {
            ui.open_dialog(HOSTS_DIALOG_KEY);
        }
        if std::mem::take(&mut self.pending_close_hosts_dialog) {
            ui.close_dialog(HOSTS_DIALOG_KEY);
        }
        if std::mem::take(&mut self.pending_open_folder_browser) {
            ui.open_dialog(FOLDER_BROWSER_DIALOG_KEY);
        }
        if std::mem::take(&mut self.pending_close_folder_browser) {
            ui.close_dialog(FOLDER_BROWSER_DIALOG_KEY);
        }
        if std::mem::take(&mut self.pending_open_edit_dialog) {
            ui.open_dialog(EDIT_MESSAGE_DIALOG_KEY);
        }
        if std::mem::take(&mut self.pending_close_edit_dialog) {
            ui.close_dialog(EDIT_MESSAGE_DIALOG_KEY);
        }
        if std::mem::take(&mut self.pending_open_rewind_dialog) {
            ui.open_dialog(REWIND_FILES_DIALOG_KEY);
        }
        if std::mem::take(&mut self.pending_close_rewind_dialog) {
            ui.close_dialog(REWIND_FILES_DIALOG_KEY);
        }
        if std::mem::take(&mut self.pending_open_delete_dialog) {
            ui.open_dialog(DELETE_THREAD_DIALOG_KEY);
        }
        if std::mem::take(&mut self.pending_close_delete_dialog) {
            ui.close_dialog(DELETE_THREAD_DIALOG_KEY);
        }

        // Complete pending Markdown export save dialog
        if let Some(FileDialogOutcome::Chosen(paths)) =
            ui.file_dialog_outcome(EXPORT_MARKDOWN_DIALOG_KEY)
        {
            if let (Some(dest), Some(md)) = (paths.first(), self.pending_export_markdown.take()) {
                match std::fs::write(dest, md) {
                    Ok(()) => {
                        let p = dest.display().to_string();
                        self.pending_toasts.push((
                            false,
                            t!("thread-exported-markdown", path = p.as_str()).to_string(),
                        ));
                    }
                    Err(err) => {
                        let e = err.to_string();
                        self.pending_toasts.push((
                            true,
                            t!("thread-export-failed", error = e.as_str()).to_string(),
                        ));
                    }
                }
            }
        }

        if let Some((text, toast)) = self.pending_clipboard.take() {
            ui.copy_text(&text);
            ui.toast(toast);
        }

        for (danger, msg) in std::mem::take(&mut self.pending_toasts) {
            if danger {
                ui.toast(msg).danger();
            } else {
                ui.toast(msg);
            }
        }

        if let Some(host) = self.config_store.active_host() {
            ui.set_title(t!("app-title-host", host = host.name.as_str()));
        } else {
            ui.set_title(t!("app-title"));
        }

        let mut sidebar_width = self.config_store.config.sidebar_width;
        let mut drawer_width = self.config_store.config.drawer_width;
        let mut sidebar_action = None;
        let mut drawer_action = None;

        let quick_dirs = self.quick_chat_dirs().to_vec();

        if self.sidebar_open {
            ui.resizable(&mut sidebar_width)
                .min(220)
                .max(380)
                .min_rest(420)
                .first(|ui| {
                    let active_host = self.config_store.active_host().cloned();
                    let can_manage_host = self.app_info.as_ref().is_some_and(|i| i.manage_host);
                    sidebar_action = show_sidebar(
                        ui,
                        SidebarView {
                            hosts: &self.config_store.config.hosts,
                            active_host: active_host.as_ref(),
                            connection: &self.connection,
                            can_manage_host,
                            agents: &self.agents,
                            projects: &self.projects,
                            quick_chat_dirs: &quick_dirs,
                            collapsed_projects: &self.collapsed_projects,
                            threads: &self.threads,
                            unread_threads: &self.unread_completed,
                            attaching_threads: &self.attaching_threads,
                            active_thread_id: self.active_thread_id.as_deref(),
                            search_open: &mut self.search_open,
                            search_query: &mut self.search_query,
                            search_hits: self.search_hits.as_deref(),
                            show_archived: self.show_archived,
                        },
                    );
                })
                .second(|ui| {
                    self.show_main_area(ui, &mut drawer_width, &mut drawer_action);
                });
        } else {
            self.show_main_area(ui, &mut drawer_width, &mut drawer_action);
        }

        self.config_store.config.sidebar_width = sidebar_width;
        self.config_store.config.drawer_width = drawer_width;

        if let Some(act) = sidebar_action {
            match act {
                SidebarAction::CollapseSidebar => {
                    self.sidebar_open = false;
                }
                SidebarAction::OpenHostsDialog => ui.open_dialog(HOSTS_DIALOG_KEY),
                SidebarAction::OpenSettingsDialog => {
                    self.bridge.load_remote_status();
                    ui.open_dialog(SETTINGS_DIALOG_KEY);
                }
                SidebarAction::SwitchHost(id) => {
                    self.config_store.config.active_host_id = Some(id);
                    let _ = self.config_store.save();
                    self.connect_active_host();
                }
                SidebarAction::Reconnect => {
                    self.bridge.probe_connection(true);
                }
                SidebarAction::Refresh => {
                    self.bridge.refresh_all();
                }
                SidebarAction::NewThread(proj) => {
                    self.start_new_thread_flow(proj);
                }
                SidebarAction::SelectThread(tid) => {
                    self.creating_new_thread = false;
                    self.active_thread_id = Some(tid.clone());
                    self.unread_completed.remove(&tid);
                    self.composer.recovery = None;
                    self.bridge.open_thread(tid);
                }
                SidebarAction::SearchSubmit(q) => {
                    self.bridge.search_threads(q);
                }
                SidebarAction::SearchClear => {
                    self.search_query.clear();
                    self.search_hits = None;
                }
                SidebarAction::ToggleShowArchived => {
                    self.show_archived = !self.show_archived;
                }
                SidebarAction::ToggleProjectCollapsed(key) => {
                    if !self.collapsed_projects.remove(&key) {
                        self.collapsed_projects.insert(key);
                    }
                }
                SidebarAction::TogglePinThread(tid, pinned) => {
                    self.bridge.update_thread(tid, None, None, Some(pinned));
                }
                SidebarAction::ToggleArchiveThread(tid, archived) => {
                    self.bridge.update_thread(tid, None, Some(archived), None);
                }
                SidebarAction::ToggleUnreadThread(tid, unread) => {
                    if unread {
                        self.unread_completed.insert(tid);
                    } else {
                        self.unread_completed.remove(&tid);
                    }
                }
                SidebarAction::AttachThread(tid) => {
                    self.attaching_threads.insert(tid.clone());
                    self.bridge.attach_thread(tid);
                }
                SidebarAction::CopyThreadMarkdown(tid) => {
                    let agent_name = self
                        .threads
                        .iter()
                        .find(|t| t.id == tid)
                        .and_then(|t| {
                            self.agents
                                .iter()
                                .find(|a| a.id == t.agent_id)
                                .map(|a| a.name.clone())
                                .or_else(|| Some(t.agent_id.clone()))
                        })
                        .unwrap_or_else(|| "Agent".to_owned());
                    if let Some(tl) = self.timelines.get(&tid) {
                        let md = format_thread_as_markdown(tl, &agent_name);
                        ui.copy_text(&md);
                        ui.toast(t!("thread-copied-markdown"));
                    } else {
                        self.bridge.copy_thread_markdown(
                            tid,
                            agent_name,
                            t!("thread-copied-markdown").to_string(),
                        );
                    }
                }
                SidebarAction::DeleteThread(thread) => {
                    self.open_delete_thread_dialog(*thread);
                }
                SidebarAction::TogglePinProject(path, pinned) => {
                    self.bridge.update_project(path, Some(pinned), None);
                }
                SidebarAction::ArchiveProjectThreads(path) => {
                    self.bridge.archive_project_threads(path);
                }
                SidebarAction::AddProject => {
                    self.open_folder_browser(FolderBrowserTarget::Sidebar);
                }
            }
        }

        if let Some(act) = drawer_action {
            self.handle_drawer_action(act);
        }

        // Modals
        self.show_edit_message_dialog(ui);
        self.show_rewind_files_dialog(ui);
        self.show_delete_thread_dialog(ui);
        let can_manage_host = self.app_info.as_ref().is_some_and(|i| i.manage_host);
        if let Some(act) = show_folder_browser(ui, &mut self.folder_browser, can_manage_host) {
            match act {
                FolderBrowserAction::Navigate(path) => {
                    let req_id = self.folder_browser.begin_navigate(path.as_deref());
                    self.bridge.list_host_dir(req_id, path);
                }
                FolderBrowserAction::Choose(path) => {
                    self.folder_browser.adding = true;
                    self.folder_browser.error = None;
                    self.bridge.add_project(path);
                }
                FolderBrowserAction::Cancel => {
                    ui.close_dialog(FOLDER_BROWSER_DIALOG_KEY);
                }
            }
        }
        let hosts_snapshot = self.config_store.config.hosts.clone();
        let active_id_snapshot = self.config_store.config.active_host_id.clone();
        if let Some(act) = show_hosts_dialog(
            ui,
            &hosts_snapshot,
            active_id_snapshot.as_deref(),
            &mut self.pair_form,
        ) {
            match act {
                HostsDialogAction::Connect(id) => {
                    self.config_store.config.active_host_id = Some(id);
                    let _ = self.config_store.save();
                    ui.close_dialog(HOSTS_DIALOG_KEY);
                    self.connect_active_host();
                }
                HostsDialogAction::Remove(id) => {
                    let was_active =
                        self.config_store.config.active_host_id.as_deref() == Some(id.as_str());
                    self.config_store.remove_host(&id);
                    if was_active {
                        self.bridge.disconnect();
                        self.connect_active_host();
                    }
                }
                HostsDialogAction::Pair {
                    address,
                    code,
                    device_name,
                    proposed_session,
                } => {
                    self.bridge
                        .pair_host(address, code, device_name, Some(proposed_session));
                }
            }
        }

        let active_host_snapshot = self.config_store.active_host().cloned();
        let app_info_snapshot = self.app_info.clone();
        let projects_snapshot = self.projects.clone();
        if let Some(act) = show_settings_dialog(
            ui,
            &mut self.config_store.config,
            active_host_snapshot.as_ref(),
            app_info_snapshot.as_ref(),
            &projects_snapshot,
            &mut self.settings_state,
        ) {
            match act {
                SettingsAction::AppearanceChanged(pref) => {
                    Self::apply_appearance(ui, pref);
                    let _ = self.config_store.save();
                }
                SettingsAction::LanguageChanged(pref) => {
                    apply_language(ui, pref);
                    if let Some(tray) = &self.tray {
                        tray.set_menu(
                            &TrayMenu::new()
                                .item(TrayItem::new("open", t!("tray-open").to_string()))
                                .separator()
                                .item(TrayItem::new("quit", t!("tray-quit").to_string())),
                        );
                    }
                    let _ = self.config_store.save();
                }
                SettingsAction::NotificationsToggled | SettingsAction::CloseToTrayToggled => {
                    let _ = self.config_store.save();
                }
                SettingsAction::RefreshRemoteStatus => {
                    self.bridge.load_remote_status();
                }
                SettingsAction::RevokeSelf(dev_id) => {
                    self.bridge.revoke_device(dev_id);
                    if let Some(host_id) = active_host_snapshot.map(|h| h.id) {
                        self.config_store.remove_host(&host_id);
                        self.bridge.disconnect();
                        self.reset_remote_session_state();
                        ui.close_dialog(SETTINGS_DIALOG_KEY);
                    }
                }
                SettingsAction::OpenFolderBrowser => {
                    self.open_folder_browser(FolderBrowserTarget::Settings);
                }
                SettingsAction::AddProject(path) => {
                    self.folder_browser.target = FolderBrowserTarget::Settings;
                    self.bridge.add_project(path);
                }
                SettingsAction::RemoveProject(path) => {
                    self.bridge.remove_project(path);
                }
            }
        }
    }
}

pub fn main_window_options() -> Options {
    let mut opts = Options::new(t!("app-title").to_string())
        .size(1220, 800)
        .min_size(840, 560)
        .centered()
        .app_id("io.verre.remote")
        .themes(light_theme(), dark_theme());

    // Frameless integrated titlebar matching native Verre desktop on Windows & macOS
    #[cfg(target_os = "windows")]
    {
        opts = opts.decorations(false);
    }
    #[cfg(target_os = "macos")]
    {
        opts = opts.integrated_title_bar(true);
    }

    if let Ok(icon) = Bitmap::from_png(include_bytes!("../../../packaging/icons/128x128.png")) {
        opts = opts.icon(icon);
    }
    opts
}

/// Computes attention badge count and tone matching Verre v0.7.10's `computeBadgeState`.
/// Threads awaiting user input always escalate the tone to `BadgeTone::Input`.
pub fn compute_badge_state(
    threads: &[ThreadSummary],
    unread_completed: &HashSet<String>,
) -> BadgeParams {
    let mut counted: HashSet<&str> = HashSet::new();
    let mut has_input = false;
    for thread in threads {
        if thread.parent.is_some() {
            continue;
        }
        if thread.status == ThreadStatus::AwaitingInput || thread.open_question {
            counted.insert(thread.id.as_str());
            has_input = true;
        } else if !thread.archived && unread_completed.contains(&thread.id) {
            counted.insert(thread.id.as_str());
        }
    }
    BadgeParams {
        count: counted.len() as u32,
        tone: if has_input {
            BadgeTone::Input
        } else {
            BadgeTone::Attention
        },
    }
}

fn tray_icon_bitmap() -> Bitmap {
    if let Ok(bmp) = Bitmap::from_png(include_bytes!("../../../packaging/icons/32x32.png")) {
        return bmp;
    }
    const SIZE: usize = 24;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let inside = (2..SIZE - 2).contains(&x) && (2..SIZE - 2).contains(&y);
            if inside {
                let idx = (y * SIZE + x) * 4;
                let dx = (x as i32 - 12).abs();
                let target_dx = ((17 - y as i32).max(0) * 6) / 11;
                let is_v = (6..=17).contains(&y) && (dx - target_dx).abs() <= 1;
                if is_v {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 255;
                    rgba[idx + 2] = 255;
                    rgba[idx + 3] = 255;
                } else {
                    rgba[idx] = 37;
                    rgba[idx + 1] = 99;
                    rgba[idx + 2] = 235;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }
    Bitmap::from_rgba(SIZE as u32, SIZE as u32, rgba).expect("valid 24x24 tray icon")
}
