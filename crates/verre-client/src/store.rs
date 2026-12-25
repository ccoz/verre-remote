use std::collections::{HashMap, HashSet};

use verre_proto::{
    rpc::{AppInfo, ServerEvent, StorageStatus, ThreadItemsResult, ThreadOpenResult},
    AgentInfo, ConfigOption, InteractionRequest, Item, ItemKind, Project, QueuedMessage,
    SideAnswer, SlashCommand, ThreadEvent, ThreadStatus, ThreadSummary, ThreadUsage,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    DeltaApplied,
    Ignored,
    GapDetected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    Completed,
    NeedsInput,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAlert {
    pub kind: AlertKind,
    pub thread_id: String,
    pub title: String,
    pub agent_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexProgress {
    pub agent_id: String,
    pub scanned: u32,
    pub total: u32,
    pub done: bool,
}

#[derive(Debug, Clone)]
pub struct ThreadTimeline {
    pub thread: ThreadSummary,
    pub items: Vec<Item>,
    pub has_more: bool,
    pub seq: u64,
    pub options: Vec<ConfigOption>,
    pub commands: Vec<SlashCommand>,
    pub usage: ThreadUsage,
    pub queue: Vec<QueuedMessage>,
    pub side_answers: Vec<SideAnswer>,
    index: HashMap<String, usize>,
}

impl ThreadTimeline {
    pub fn from_open(open: ThreadOpenResult) -> Self {
        let mut items = open.items;
        items.sort_by_key(|item| item.ordinal);
        let index = rebuild_index(&items);
        let mut usage = open.usage;
        if usage.last_turn.is_none() {
            usage.last_turn = items.iter().rev().find_map(|item| match &item.kind {
                ItemKind::TurnEnd { usage, .. } => usage.clone(),
                _ => None,
            });
        }
        Self {
            thread: open.thread,
            items,
            has_more: open.has_more,
            seq: open.seq,
            options: open.options,
            commands: open.commands,
            usage,
            queue: open.queue,
            side_answers: open.side_answers,
            index,
        }
    }

    pub fn replace_item(&mut self, item: Item) {
        self.upsert_item(item);
    }

    pub fn oldest_ordinal(&self) -> Option<u64> {
        self.items.first().map(|item| item.ordinal)
    }

    pub fn pending_requests(&self) -> Vec<&InteractionRequest> {
        self.items
            .iter()
            .filter_map(|item| match &item.kind {
                ItemKind::Request(req) if req.resolution.is_none() => Some(req),
                _ => None,
            })
            .collect()
    }

    pub fn merge_older_page(&mut self, page: ThreadItemsResult) {
        self.has_more = page.has_more;
        if page.items.is_empty() {
            return;
        }
        let mut changed = false;
        for item in page.items {
            if let Some(&pos) = self.index.get(&item.id) {
                self.items[pos] = item;
            } else {
                self.items.push(item);
                changed = true;
            }
        }
        if changed {
            self.items.sort_by_key(|item| item.ordinal);
            self.index = rebuild_index(&self.items);
        }
    }

    pub fn apply_event(&mut self, seq: u64, event: ThreadEvent) -> ApplyOutcome {
        if seq <= self.seq {
            return ApplyOutcome::Ignored;
        }
        if seq > self.seq + 1 {
            return ApplyOutcome::GapDetected;
        }
        self.seq = seq;

        match event {
            ThreadEvent::ItemAdded { item } | ThreadEvent::ItemUpdated { item } => {
                self.upsert_item(item);
                ApplyOutcome::Applied
            }
            ThreadEvent::TextDelta { item_id, delta } => {
                if let Some(&pos) = self.index.get(&item_id) {
                    match &mut self.items[pos].kind {
                        ItemKind::AgentMessage { text, streaming }
                        | ItemKind::Reasoning { text, streaming }
                            if *streaming =>
                        {
                            text.push_str(&delta);
                            return ApplyOutcome::DeltaApplied;
                        }
                        _ => {}
                    }
                }
                ApplyOutcome::Ignored
            }
            ThreadEvent::Summary { thread } => {
                self.thread = thread;
                ApplyOutcome::Applied
            }
            ThreadEvent::Options { options } => {
                self.options = options;
                ApplyOutcome::Applied
            }
            ThreadEvent::Commands { commands } => {
                self.commands = commands;
                ApplyOutcome::Applied
            }
            ThreadEvent::Usage { usage } => {
                if usage.last_turn.is_some() {
                    self.usage.last_turn = usage.last_turn;
                }
                if usage.total.is_some() {
                    self.usage.total = usage.total;
                }
                if !usage.rate_limits.is_empty() {
                    self.usage.rate_limits = usage.rate_limits;
                }
                ApplyOutcome::Applied
            }
            ThreadEvent::Queue { messages } => {
                self.queue = messages;
                ApplyOutcome::Applied
            }
            ThreadEvent::SideAnswers { answers } => {
                self.side_answers = answers;
                ApplyOutcome::Applied
            }
        }
    }

    fn upsert_item(&mut self, item: Item) {
        if let Some(&pos) = self.index.get(&item.id) {
            let ordinal_changed = self.items[pos].ordinal != item.ordinal;
            self.items[pos] = item;
            if ordinal_changed {
                self.items.sort_by_key(|entry| entry.ordinal);
                self.index = rebuild_index(&self.items);
            }
            return;
        }
        let insert_at_end = self
            .items
            .last()
            .is_none_or(|last| last.ordinal <= item.ordinal);
        if insert_at_end {
            let pos = self.items.len();
            self.index.insert(item.id.clone(), pos);
            self.items.push(item);
        } else {
            let pos = self
                .items
                .partition_point(|existing| existing.ordinal <= item.ordinal);
            self.items.insert(pos, item);
            self.index = rebuild_index(&self.items);
        }
    }
}

fn rebuild_index(items: &[Item]) -> HashMap<String, usize> {
    items
        .iter()
        .enumerate()
        .map(|(idx, item)| (item.id.clone(), idx))
        .collect()
}

#[derive(Debug, Default)]
pub struct ClientStore {
    pub app_info: Option<AppInfo>,
    pub agents: Vec<AgentInfo>,
    pub projects: Vec<Project>,
    pub threads: HashMap<String, ThreadSummary>,
    pub active_thread_ids: HashSet<String>,
    pub open_threads: HashMap<String, ThreadTimeline>,
    pub index_progress: HashMap<String, IndexProgress>,
    seen_alerts: HashMap<String, (ThreadStatus, bool, Option<String>)>,
}

#[derive(Debug, Default)]
pub struct ServerEventEffects {
    pub resync_required: bool,
    pub gap_thread_id: Option<String>,
    pub timeline_changed: Option<String>,
    pub timeline_delta: Option<String>,
    pub threads_changed: bool,
    pub agents_changed: bool,
    pub options_invalidated_agent: Option<String>,
    pub projects_changed: bool,
    pub alerts: Vec<LocalAlert>,
}

impl ClientStore {
    pub fn set_app_info(&mut self, info: AppInfo) {
        self.app_info = Some(info);
    }

    pub fn set_agents(&mut self, agents: Vec<AgentInfo>) {
        self.agents = agents;
    }

    pub fn set_projects(&mut self, projects: Vec<Project>) {
        self.projects = projects;
    }

    pub fn replace_threads(&mut self, list: Vec<ThreadSummary>) {
        self.threads.clear();
        self.seen_alerts.clear();
        for thread in list {
            self.seen_alerts.insert(
                thread.id.clone(),
                (
                    thread.status,
                    thread.open_question,
                    thread.unseen_failure_id.clone(),
                ),
            );
            self.threads.insert(thread.id.clone(), thread);
        }
    }

    pub fn merge_threads(&mut self, list: Vec<ThreadSummary>) {
        for thread in list {
            self.seen_alerts
                .entry(thread.id.clone())
                .or_insert_with(|| {
                    (
                        thread.status,
                        thread.open_question,
                        thread.unseen_failure_id.clone(),
                    )
                });
            self.threads.insert(thread.id.clone(), thread);
        }
    }

    pub fn set_active_threads(&mut self, list: Vec<ThreadSummary>) {
        self.active_thread_ids = list.iter().map(|t| t.id.clone()).collect();
        self.merge_threads(list);
    }

    pub fn open_thread(&mut self, open: ThreadOpenResult) {
        let id = open.thread.id.clone();
        self.seen_alerts.insert(
            id.clone(),
            (
                open.thread.status,
                open.thread.open_question,
                open.thread.unseen_failure_id.clone(),
            ),
        );
        self.threads.insert(id.clone(), open.thread.clone());
        self.open_threads
            .insert(id, ThreadTimeline::from_open(open));
    }

    pub fn close_thread(&mut self, thread_id: &str) {
        self.open_threads.remove(thread_id);
    }

    pub fn sorted_threads(&self) -> Vec<ThreadSummary> {
        let mut list: Vec<_> = self.threads.values().cloned().collect();
        list.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.id.cmp(&b.id))
        });
        list
    }

    pub fn is_quick_chat(&self, cwd: Option<&str>) -> bool {
        let Some(cwd) = cwd else {
            return false;
        };
        let Some(info) = &self.app_info else {
            return false;
        };
        info.quick_chat_dirs
            .iter()
            .any(|dir| path_is_within(cwd, dir))
    }

    pub fn apply_storage_status(&mut self, status: &StorageStatus) {
        if let Some(info) = &mut self.app_info {
            let mut dirs = Vec::with_capacity(1 + status.earlier_quick_chats.len());
            dirs.push(status.quick_chats.path.clone());
            for folder in &status.earlier_quick_chats {
                dirs.push(folder.path.clone());
            }
            info.quick_chat_dirs = dirs;
        }
    }

    pub fn apply_server_event(&mut self, event: ServerEvent) -> ServerEventEffects {
        let mut effects = ServerEventEffects::default();
        match event {
            ServerEvent::AppResync {} => {
                effects.resync_required = true;
            }
            ServerEvent::Thread {
                thread_id,
                seq,
                event,
            } => {
                if let Some(timeline) = self.open_threads.get_mut(&thread_id) {
                    match timeline.apply_event(seq, event) {
                        ApplyOutcome::Applied => {
                            let summary = timeline.thread.clone();
                            self.threads.insert(thread_id.clone(), summary);
                            effects.timeline_changed = Some(thread_id);
                        }
                        ApplyOutcome::DeltaApplied => {
                            effects.timeline_delta = Some(thread_id);
                        }
                        ApplyOutcome::GapDetected => {
                            effects.gap_thread_id = Some(thread_id);
                        }
                        ApplyOutcome::Ignored => {}
                    }
                }
            }
            ServerEvent::ThreadCompleted { thread } => {
                self.upsert_summary(thread.clone(), false, &mut effects);
                effects.alerts.push(LocalAlert {
                    kind: AlertKind::Completed,
                    thread_id: thread.id,
                    title: thread.title,
                    agent_id: thread.agent_id,
                });
                effects.threads_changed = true;
            }
            ServerEvent::ThreadsUpserted { threads } => {
                for thread in threads {
                    self.upsert_summary(thread, true, &mut effects);
                }
                effects.threads_changed = true;
            }
            ServerEvent::ThreadsRemoved { thread_ids } => {
                for id in thread_ids {
                    self.threads.remove(&id);
                    self.active_thread_ids.remove(&id);
                    self.open_threads.remove(&id);
                    self.seen_alerts.remove(&id);
                }
                effects.threads_changed = true;
            }
            ServerEvent::AgentsUpdated { agents } => {
                self.agents = agents;
                effects.agents_changed = true;
            }
            ServerEvent::AgentChanged { agent } => {
                if let Some(slot) = self.agents.iter_mut().find(|a| a.id == agent.id) {
                    *slot = agent;
                } else {
                    self.agents.push(agent);
                }
                effects.agents_changed = true;
            }
            ServerEvent::AgentOptionsChanged { agent_id } => {
                effects.options_invalidated_agent = Some(agent_id);
            }
            ServerEvent::ProjectsUpdated { projects } => {
                self.projects = projects;
                effects.projects_changed = true;
            }
            ServerEvent::IndexProgress {
                agent_id,
                scanned,
                total,
                done,
            } => {
                self.index_progress.insert(
                    agent_id.clone(),
                    IndexProgress {
                        agent_id,
                        scanned,
                        total,
                        done,
                    },
                );
            }
            ServerEvent::StorageUpdated { status } => {
                self.apply_storage_status(&status);
            }
            ServerEvent::RemoteUpdated { .. }
            | ServerEvent::HostsUpdated { .. }
            | ServerEvent::AppNavigate { .. }
            | ServerEvent::VoiceProgress { .. }
            | ServerEvent::UpdateProgress { .. } => {}
        }
        effects
    }

    fn upsert_summary(
        &mut self,
        thread: ThreadSummary,
        check_transition_alerts: bool,
        effects: &mut ServerEventEffects,
    ) {
        let needs_input = thread.status == ThreadStatus::AwaitingInput || thread.open_question;
        if check_transition_alerts {
            if let Some((prev_status, prev_open_question, prev_failure)) =
                self.seen_alerts.get(&thread.id)
            {
                let prev_needs_input =
                    *prev_status == ThreadStatus::AwaitingInput || *prev_open_question;
                if needs_input && !prev_needs_input {
                    effects.alerts.push(LocalAlert {
                        kind: AlertKind::NeedsInput,
                        thread_id: thread.id.clone(),
                        title: thread.title.clone(),
                        agent_id: thread.agent_id.clone(),
                    });
                } else if thread.status == ThreadStatus::Error
                    && thread.unseen_failure_id.is_some()
                    && thread.unseen_failure_id != *prev_failure
                {
                    effects.alerts.push(LocalAlert {
                        kind: AlertKind::Failed,
                        thread_id: thread.id.clone(),
                        title: thread.title.clone(),
                        agent_id: thread.agent_id.clone(),
                    });
                }
            }
        }
        self.seen_alerts.insert(
            thread.id.clone(),
            (
                thread.status,
                thread.open_question,
                thread.unseen_failure_id.clone(),
            ),
        );
        if matches!(
            thread.status,
            ThreadStatus::Running | ThreadStatus::AwaitingInput
        ) || thread.open_question
            || thread.unseen_failure_id.is_some()
        {
            self.active_thread_ids.insert(thread.id.clone());
        } else {
            self.active_thread_ids.remove(&thread.id);
        }
        if let Some(timeline) = self.open_threads.get_mut(&thread.id) {
            timeline.thread = thread.clone();
        }
        self.threads.insert(thread.id.clone(), thread);
    }
}

fn path_is_within(path: &str, root: &str) -> bool {
    let norm_path = path.trim_end_matches(['/', '\\']);
    let norm_root = root.trim_end_matches(['/', '\\']);
    if norm_path == norm_root {
        return true;
    }
    norm_path
        .strip_prefix(norm_root)
        .is_some_and(|rest| rest.starts_with('/') || rest.starts_with('\\'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use verre_proto::{ThreadSource, ThreadStatus};

    fn sample_summary(id: &str, status: ThreadStatus) -> ThreadSummary {
        ThreadSummary {
            id: id.into(),
            agent_id: "claude".into(),
            native_id: "n1".into(),
            title: "Test thread".into(),
            preview: None,
            cwd: Some("/work/app".into()),
            created_at: Some(1),
            updated_at: 100,
            source: ThreadSource::Verre,
            origin: None,
            status,
            open_question: false,
            live: true,
            resumable: true,
            parent: None,
            child_count: 0,
            model: None,
            archived: false,
            pinned: false,
            internal: false,
            unseen_failure_id: None,
        }
    }

    fn open_snapshot(seq: u64) -> ThreadOpenResult {
        ThreadOpenResult {
            thread: sample_summary("claude:n1", ThreadStatus::Running),
            items: vec![Item {
                id: "m1".into(),
                ordinal: 1,
                ts: Some(10),
                turn_id: Some("t1".into()),
                kind: ItemKind::AgentMessage {
                    text: "Hel".into(),
                    streaming: true,
                },
            }],
            has_more: false,
            seq,
            options: vec![],
            commands: vec![],
            usage: ThreadUsage::default(),
            queue: vec![],
            side_answers: vec![],
        }
    }

    #[test]
    fn timeline_handles_deltas_out_of_order_and_gaps() {
        let mut tl = ThreadTimeline::from_open(open_snapshot(5));
        assert_eq!(
            tl.apply_event(
                5,
                ThreadEvent::TextDelta {
                    item_id: "m1".into(),
                    delta: "stale".into()
                }
            ),
            ApplyOutcome::Ignored
        );
        assert_eq!(
            tl.apply_event(
                6,
                ThreadEvent::TextDelta {
                    item_id: "m1".into(),
                    delta: "lo".into()
                }
            ),
            ApplyOutcome::DeltaApplied
        );
        match &tl.items[0].kind {
            ItemKind::AgentMessage { text, .. } => assert_eq!(text, "Hello"),
            _ => panic!("expected agent message"),
        }
        assert_eq!(
            tl.apply_event(
                9,
                ThreadEvent::TextDelta {
                    item_id: "m1".into(),
                    delta: "!".into()
                }
            ),
            ApplyOutcome::GapDetected
        );
    }

    #[test]
    fn detects_needs_input_and_failure_transitions() {
        let mut store = ClientStore::default();
        store.replace_threads(vec![sample_summary("claude:n1", ThreadStatus::Running)]);

        let effects = store.apply_server_event(ServerEvent::ThreadsUpserted {
            threads: vec![sample_summary("claude:n1", ThreadStatus::AwaitingInput)],
        });
        assert_eq!(effects.alerts.len(), 1);
        assert_eq!(effects.alerts[0].kind, AlertKind::NeedsInput);

        // Duplicate status update must not emit a second alert.
        let effects2 = store.apply_server_event(ServerEvent::ThreadsUpserted {
            threads: vec![sample_summary("claude:n1", ThreadStatus::AwaitingInput)],
        });
        assert!(effects2.alerts.is_empty());
    }
}
