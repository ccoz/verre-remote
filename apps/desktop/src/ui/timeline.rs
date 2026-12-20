use std::collections::{BTreeMap, HashMap, HashSet};

use cpui::{t, IconName, Key, ScrollMetrics, Ui};
use verre_client::ThreadTimeline;
use verre_proto::{
    rpc::ThreadFindMatch, AgentInfo, ContentBlock, InteractionRequest, Item, ItemKind, NoticeLevel,
    PermissionOptionKind, PlanStatus, RequestBody, RequestResolution, StopReason, ThreadStatus,
    ThreadSummary, ToolCall, ToolContent, ToolKind, ToolStatus,
};

use crate::{
    markdown::{render_markdown, render_unified_diff},
    theme::semantics,
    ui::{
        draw_agent_badge, draw_brain_icon, format_clock_time, format_duration,
        history_edit::{is_native_fork_turn_id, resolve_message_edit_actions, MessageEditAction},
        subagent::{subagent_activity, subagent_items},
    },
};

#[derive(Default)]
pub struct QuestionDrafts {
    pub selections: HashMap<String, BTreeMap<String, HashSet<String>>>,
    pub free_text: HashMap<String, BTreeMap<String, String>>,
    /// Tracks which grouped step-blocks are currently expanded (`first_item_id`).
    pub expanded_step_groups: HashSet<String>,
    /// Tracks which individual reasoning/tool rows inside a step-group are expanded (`item_id`).
    pub expanded_steps: HashSet<String>,
    /// Tracks which tool calls have their raw input/output JSON panel expanded (`item_id`).
    pub expanded_raw_io: HashSet<String>,
}

/// Manages in-thread find state (`Ctrl+F` / `threads.find`).
#[derive(Debug, Default)]
pub struct ThreadFindState {
    pub open: bool,
    pub thread_id: Option<String>,
    pub query: String,
    pub last_queried: String,
    pub matches: Vec<ThreadFindMatch>,
    pub active_index: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub focus_requested: bool,
}

impl ThreadFindState {
    pub fn reset_for_thread(&mut self, thread_id: &str) {
        if self.thread_id.as_deref() == Some(thread_id) {
            return;
        }
        self.thread_id = Some(thread_id.to_owned());
        self.open = false;
        self.query.clear();
        self.last_queried.clear();
        self.matches.clear();
        self.active_index = 0;
        self.loading = false;
        self.error = None;
        self.focus_requested = false;
    }

    pub fn open_for_thread(&mut self, thread_id: &str) {
        if self.thread_id.as_deref() != Some(thread_id) {
            self.reset_for_thread(thread_id);
        }
        self.open = true;
        self.focus_requested = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.focus_requested = false;
    }

    pub fn active_item_id(&self) -> Option<&str> {
        if !self.open || self.matches.is_empty() {
            return None;
        }
        self.matches
            .get(self.active_index)
            .map(|m| m.item_id.as_str())
    }

    pub fn matches_item(&self, item_id: &str) -> bool {
        self.open && self.matches.iter().any(|m| m.item_id == item_id)
    }

    pub fn step_next(&mut self) {
        if !self.matches.is_empty() {
            self.active_index = (self.active_index + 1) % self.matches.len();
        }
    }

    pub fn step_prev(&mut self) {
        if !self.matches.is_empty() {
            self.active_index = if self.active_index == 0 {
                self.matches.len() - 1
            } else {
                self.active_index - 1
            };
        }
    }
}

/// Distance from the top of the timeline (in logical px) at which older history automatically
/// starts loading while the user scrolls up.
const AUTO_LOAD_TOP_PX: f32 = 240.0;
/// Distance from the bottom (in logical px) within which the timeline sticks to the latest end.
const BOTTOM_SLACK_PX: f32 = 48.0;
/// Distance from the bottom (in logical px) before showing the "Jump to latest" pill.
const JUMP_PILL_SHOW_PX: f32 = 96.0;
/// Safety cap on consecutive automatic loads without the scroll offset moving past the top zone.
const MAX_CONSECUTIVE_AUTO_LOADS: u8 = 3;

#[derive(Debug, Clone, Copy)]
struct PrependAnchor {
    offset_before: f32,
    extent_before: f32,
    passes_waited: u8,
}

/// Manages seamless upward pagination and scroll-position anchoring for the active thread timeline.
#[derive(Debug, Default)]
pub struct TimelineScrollState {
    thread_id: Option<String>,
    loading_older: bool,
    load_older_error: Option<String>,
    prepend_anchor: Option<PrependAnchor>,
    last_metrics: Option<ScrollMetrics>,
    last_oldest_ordinal: Option<u64>,
    away_from_bottom: bool,
    show_jump_pill: bool,
    pending_scroll_to_end: bool,
    settle_frames: u8,
    auto_fill_count: u8,
}

impl TimelineScrollState {
    pub fn reset_for_thread(&mut self, thread_id: &str) {
        if self.thread_id.as_deref() == Some(thread_id) {
            return;
        }
        *self = Self {
            thread_id: Some(thread_id.to_owned()),
            pending_scroll_to_end: true,
            settle_frames: 3,
            ..Self::default()
        };
    }

    pub fn request_scroll_to_end(&mut self) {
        self.pending_scroll_to_end = true;
        self.away_from_bottom = false;
        self.show_jump_pill = false;
        self.prepend_anchor = None;
    }

    pub fn mark_loading_older(&mut self) {
        self.loading_older = true;
        self.load_older_error = None;
    }

    pub fn on_older_finished(&mut self, thread_id: &str, error: Option<String>) {
        if self.thread_id.as_deref() != Some(thread_id) {
            return;
        }
        self.loading_older = false;
        self.load_older_error = error;
    }
}

/// Computes the anchored scroll offset after older history is prepended above the viewport.
/// Returns `Some(new_offset)` when content grew above the current position.
pub fn anchored_offset_after_prepend(
    offset_before: f32,
    extent_before: f32,
    extent_after: f32,
    max_offset_after: f32,
) -> Option<f32> {
    let delta = extent_after - extent_before;
    if delta <= 0.5 {
        return None;
    }
    Some((offset_before + delta).clamp(0.0, max_offset_after.max(0.0)))
}

pub enum TimelineAction {
    LoadOlder,
    Respond {
        request_id: String,
        resolution: RequestResolution,
    },
    OpenChildThread(String),
    PreviewFile(String),
    ForkThread {
        turn_id: Option<String>,
    },
    RequestEditMessage {
        action: MessageEditAction,
        content: Vec<ContentBlock>,
        last_user_message_id: Option<String>,
    },
    RequestRewindFiles {
        user_message_id: String,
    },
    FindQuery(String),
}

struct TurnCapabilities<'a> {
    can_fork_at_turn: bool,
    can_fork_whole: bool,
    can_rewind: bool,
    last_turn_end_id: Option<&'a str>,
    last_user_message_id: Option<&'a str>,
    edit_actions: HashMap<String, MessageEditAction>,
}

impl TurnCapabilities<'_> {
    fn fork_for(&self, turn_end: &Item) -> Option<(Option<String>, String)> {
        if self.can_fork_at_turn && is_native_fork_turn_id(turn_end.turn_id.as_deref()) {
            return Some((
                turn_end.turn_id.clone(),
                t!("item-fork-from-here").to_string(),
            ));
        }
        let is_last_turn = self.last_turn_end_id == Some(turn_end.id.as_str());
        if self.can_fork_whole && is_last_turn {
            return Some((None, t!("thread-fork").to_string()));
        }
        None
    }
}

enum TimelineBlock<'a> {
    Single(&'a Item),
    /// A tool call that spawned one or more delegated child threads; stays top-level with its
    /// Verre delegation card (`委派给 Antigravity ... 查看 →`) right beneath it.
    DelegatedCall(&'a Item),
    /// Consecutive Reasoning / ToolCall / Info Notice / folded preamble narration items folded
    /// into one calm Verre WorkLog group with a left hairline guide when expanded.
    StepGroup(Vec<&'a Item>),
    /// AgentMessage paired with its immediately following TurnEnd metadata so the compact
    /// `[Copy] [Raw] 15s` footer sits directly beneath the answer, matching Verre desktop.
    AgentTurn {
        message: &'a Item,
        turn_end: Option<&'a Item>,
    },
}

/// Identifies intermediate agent narration superseded by later work in the same turn,
/// mirroring native Verre's `foldedPreambleIds`.
fn folded_preamble_ids(items: &[Item], running: bool) -> HashSet<&str> {
    let mut folded = HashSet::new();
    let mut spans: Vec<Vec<&Item>> = Vec::new();
    let mut seen_turns: HashSet<&str> = HashSet::new();
    let mut current: Vec<&Item> = Vec::new();

    for item in items {
        match &item.kind {
            ItemKind::UserMessage { .. } => {
                let opens_turn = match item.turn_id.as_deref() {
                    Some(tid) => seen_turns.insert(tid),
                    None => true,
                };
                if opens_turn && !current.is_empty() {
                    spans.push(std::mem::take(&mut current));
                }
                current.push(item);
            }
            ItemKind::TurnEnd { .. } => {
                current.push(item);
                spans.push(std::mem::take(&mut current));
            }
            _ => current.push(item),
        }
    }
    if !current.is_empty() {
        spans.push(current);
    }

    let last_span_idx = spans.len().saturating_sub(1);
    for (s_idx, span) in spans.iter().enumerate() {
        if running
            && s_idx == last_span_idx
            && !span
                .iter()
                .any(|it| matches!(it.kind, ItemKind::TurnEnd { .. }))
        {
            continue;
        }
        let mut last_msg_idx: Option<usize> = None;
        let mut last_work_idx: Option<usize> = None;
        for (i, it) in span.iter().enumerate() {
            match &it.kind {
                ItemKind::AgentMessage { text, streaming }
                    if *streaming || !text.trim().is_empty() =>
                {
                    last_msg_idx = Some(i);
                }
                ItemKind::Reasoning { .. } | ItemKind::ToolCall(_) => {
                    last_work_idx = Some(i);
                }
                _ => {}
            }
        }
        if let (Some(lw), Some(lm)) = (last_work_idx, last_msg_idx) {
            for (i, it) in span.iter().enumerate() {
                if let ItemKind::AgentMessage {
                    streaming: false, ..
                } = &it.kind
                {
                    if i < lw && i < lm {
                        folded.insert(it.id.as_str());
                    }
                }
            }
        }
    }
    folded
}

fn is_foldable(item: &Item, preambles: &HashSet<&str>) -> bool {
    match &item.kind {
        ItemKind::Reasoning { .. } => true,
        ItemKind::ToolCall(call) => {
            call.child_thread_ids.is_empty() && subagent_items(call, item.ordinal).is_none()
        }
        ItemKind::Notice {
            level: NoticeLevel::Info,
            ..
        } => true,
        ItemKind::AgentMessage { .. } => preambles.contains(item.id.as_str()),
        _ => false,
    }
}

fn group_items(items: &[Item], running: bool) -> Vec<TimelineBlock<'_>> {
    let preambles = folded_preamble_ids(items, running);
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < items.len() {
        if is_foldable(&items[i], &preambles) {
            let mut group = Vec::new();
            while i < items.len() && is_foldable(&items[i], &preambles) {
                group.push(&items[i]);
                i += 1;
            }
            blocks.push(TimelineBlock::StepGroup(group));
        } else {
            match &items[i].kind {
                ItemKind::ToolCall(call)
                    if !call.child_thread_ids.is_empty()
                        || subagent_items(call, items[i].ordinal).is_some() =>
                {
                    blocks.push(TimelineBlock::DelegatedCall(&items[i]));
                    i += 1;
                }
                ItemKind::AgentMessage { .. } => {
                    let message = &items[i];
                    let turn_end = if i + 1 < items.len()
                        && matches!(items[i + 1].kind, ItemKind::TurnEnd { .. })
                    {
                        i += 2;
                        Some(&items[i - 1])
                    } else {
                        i += 1;
                        None
                    };
                    blocks.push(TimelineBlock::AgentTurn { message, turn_end });
                }
                _ => {
                    blocks.push(TimelineBlock::Single(&items[i]));
                    i += 1;
                }
            }
        }
    }
    blocks
}

pub fn show_timeline(
    ui: &mut Ui<'_>,
    timeline: &ThreadTimeline,
    threads: &[ThreadSummary],
    agents: &[AgentInfo],
    drafts: &mut QuestionDrafts,
    scroll: &mut TimelineScrollState,
    find: &mut ThreadFindState,
) -> Option<TimelineAction> {
    let mut action = None;
    let theme = ui.theme();
    scroll.reset_for_thread(&timeline.thread.id);
    find.reset_for_thread(&timeline.thread.id);

    // Floating in-thread find bar (`Ctrl+F` / `threads.find`), matching Verre's ThreadFindBar
    if find.open {
        if ui.key_pressed(Key::Escape) {
            find.close();
        } else {
            ui.row()
                .w_fill()
                .px(24)
                .pt(8)
                .pb(2)
                .justify_center()
                .children(|ui| {
                    ui.row().w_fill().max_w(760).justify_end().children(|ui| {
                        ui.row()
                            .px(10)
                            .py(6)
                            .gap(6)
                            .items_center()
                            .bg(theme.surface)
                            .border(1.0, theme.border)
                            .rounded(10)
                            .shadow_sm()
                            .children(|ui| {
                                ui.icon(IconName::Search)
                                    .size(13)
                                    .text_color(theme.muted_foreground);
                                let mut input = ui
                                    .text_input(&mut find.query)
                                    .placeholder(t!("find-placeholder"))
                                    .small()
                                    .clearable()
                                    .w(220);
                                if std::mem::take(&mut find.focus_requested) {
                                    input = input.autofocus();
                                }
                                if input.submitted() {
                                    find.step_next();
                                }

                                let trimmed = find.query.trim().to_owned();
                                if trimmed != find.last_queried {
                                    find.last_queried = trimmed.clone();
                                    find.active_index = 0;
                                    find.error = None;
                                    if trimmed.is_empty() {
                                        find.matches.clear();
                                        find.loading = false;
                                    } else {
                                        find.loading = true;
                                        action = Some(TimelineAction::FindQuery(trimmed));
                                    }
                                }

                                if find.loading {
                                    ui.spinner().size(12);
                                } else if let Some(err) = &find.error {
                                    ui.text(err).text_sm().text_color(theme.danger).truncate();
                                } else if !find.query.trim().is_empty() {
                                    if find.matches.is_empty() {
                                        ui.text(t!("find-no-results")).text_sm().muted();
                                    } else {
                                        ui.text(format!(
                                            "{} / {}",
                                            find.active_index + 1,
                                            find.matches.len()
                                        ))
                                        .mono()
                                        .text_sm()
                                        .muted();
                                    }
                                }

                                let no_matches = find.matches.is_empty();
                                if ui
                                    .button(t!("find-previous"))
                                    .icon(IconName::ChevronUp)
                                    .icon_only()
                                    .tooltip(t!("find-previous"))
                                    .small()
                                    .ghost()
                                    .disabled(no_matches)
                                    .clicked()
                                {
                                    find.step_prev();
                                }
                                if ui
                                    .button(t!("find-next"))
                                    .icon(IconName::ChevronDown)
                                    .icon_only()
                                    .tooltip(t!("find-next"))
                                    .small()
                                    .ghost()
                                    .disabled(no_matches)
                                    .clicked()
                                {
                                    find.step_next();
                                }
                                if ui
                                    .button(t!("find-close"))
                                    .icon(IconName::Close)
                                    .icon_only()
                                    .tooltip(t!("find-close"))
                                    .small()
                                    .ghost()
                                    .clicked()
                                {
                                    find.close();
                                }
                            });
                    });
                });
        }
    }

    let oldest_ordinal = timeline.oldest_ordinal();
    let older_prepended = matches!(
        (oldest_ordinal, scroll.last_oldest_ordinal),
        (Some(curr), Some(prev)) if curr < prev
    );
    if older_prepended {
        scroll.loading_older = false;
    }

    // Only keep stick_to_end enabled when reading at the latest end and NOT in the middle of
    // prepending older history; otherwise CPUI's sticky pass would jump back to the bottom.
    let stick_to_end = !older_prepended
        && scroll.prepend_anchor.is_none()
        && !scroll.loading_older
        && !scroll.away_from_bottom;

    let is_running = timeline.thread.status == ThreadStatus::Running;
    let blocks = group_items(&timeline.items, is_running);

    let agent = agents.iter().find(|a| a.id == timeline.thread.agent_id);
    let idle_and_editable = timeline.thread.resumable
        && !matches!(
            timeline.thread.status,
            ThreadStatus::Running | ThreadStatus::AwaitingInput
        )
        && timeline.queue.is_empty()
        && agent.is_some_and(|a| a.installed && a.error.is_none());
    let can_fork_at_turn = idle_and_editable && agent.is_some_and(|a| a.capabilities.fork.at_turn);
    let can_fork_whole = idle_and_editable && agent.is_some_and(|a| a.capabilities.fork.whole);
    let can_rollback = idle_and_editable
        && agent.is_some_and(|a| a.capabilities.history_edit.rollback_conversation);
    let can_branch_edit = !can_rollback && can_fork_at_turn;
    let can_rewind =
        idle_and_editable && agent.is_some_and(|a| a.capabilities.history_edit.rewind_files);
    let last_user_message_id = if can_rollback {
        timeline
            .items
            .iter()
            .rev()
            .find(|i| matches!(i.kind, ItemKind::UserMessage { .. }))
            .map(|i| i.id.as_str())
    } else {
        None
    };
    let last_turn_end_id = timeline
        .items
        .iter()
        .rev()
        .find(|i| matches!(i.kind, ItemKind::TurnEnd { .. }))
        .map(|i| i.id.as_str());
    let edit_actions = resolve_message_edit_actions(
        &timeline.items,
        timeline.has_more,
        can_rollback,
        can_branch_edit,
        last_user_message_id,
    );
    let caps = TurnCapabilities {
        can_fork_at_turn,
        can_fork_whole,
        can_rewind,
        last_turn_end_id,
        last_user_message_id,
        edit_actions,
    };

    let scroll_resp = ui.key(("timeline-scroll", &timeline.thread.id), |ui| {
        let mut scroller = ui.scroll().fill().px(24).py(20);
        if stick_to_end {
            scroller = scroller.stick_to_end();
        }
        let (_, resp) = scroller.children_with_response(|ui| {
            // Centered reading column (max 760px, matching Verre's --chat-content-max-width)
            ui.column().w_fill().items_center().children(|ui| {
                ui.column().w_fill().max_w(760).gap(16).children(|ui| {
                    if scroll.loading_older {
                        ui.row()
                            .w_fill()
                            .py(6)
                            .gap(8)
                            .items_center()
                            .justify_center()
                            .children(|ui| {
                                ui.spinner().size(13);
                                ui.text(t!("timeline-loading-earlier")).text_sm().muted();
                            });
                    } else if let Some(err) = scroll.load_older_error.clone() {
                        ui.row()
                            .w_fill()
                            .py(6)
                            .gap(8)
                            .items_center()
                            .justify_center()
                            .children(|ui| {
                                ui.text(t!("timeline-load-earlier-failed", error = err.as_str()))
                                    .text_sm()
                                    .text_color(theme.danger);
                                if ui
                                    .button(t!("timeline-retry-earlier"))
                                    .icon(IconName::Refresh)
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    scroll.load_older_error = None;
                                    scroll.auto_fill_count = 0;
                                    action = Some(TimelineAction::LoadOlder);
                                }
                            });
                    }

                    if timeline.items.is_empty() {
                        ui.empty(t!("timeline-empty-title"))
                            .icon(IconName::MessageSquare)
                            .description(t!("timeline-empty-desc"))
                            .children(|_| {});
                    }

                    let active_find_id = find.active_item_id().map(ToOwned::to_owned);

                    for block in blocks {
                        match block {
                            TimelineBlock::StepGroup(steps) => {
                                let group_key = steps[0].id.clone();
                                if let Some(target_id) = active_find_id.as_deref() {
                                    if steps.iter().any(|s| s.id == target_id) {
                                        drafts.expanded_step_groups.insert(group_key.clone());
                                    }
                                }
                                ui.key(("steps", &group_key), |ui| {
                                    if let Some(a) =
                                        render_step_group(ui, &group_key, &steps, drafts)
                                    {
                                        action = Some(a);
                                    }
                                });
                            }
                            TimelineBlock::DelegatedCall(item) => {
                                ui.key(("delegated", &item.id), |ui| {
                                    if let Some(a) =
                                        render_delegated_call(ui, item, threads, agents, drafts)
                                    {
                                        action = Some(a);
                                    }
                                });
                            }
                            TimelineBlock::AgentTurn { message, turn_end } => {
                                let is_active_match =
                                    active_find_id.as_deref() == Some(message.id.as_str());
                                let is_any_match = find.matches_item(&message.id);
                                ui.key(&message.id, |ui| {
                                    if is_active_match || is_any_match {
                                        let tint = if is_active_match {
                                            theme.accent.alpha(0.10)
                                        } else {
                                            theme.accent.alpha(0.04)
                                        };
                                        ui.column().w_fill().p(8).bg(tint).rounded(10).children(
                                            |ui| {
                                                if let Some(a) =
                                                    render_agent_turn(ui, message, turn_end, &caps)
                                                {
                                                    action = Some(a);
                                                }
                                            },
                                        );
                                    } else if let Some(a) =
                                        render_agent_turn(ui, message, turn_end, &caps)
                                    {
                                        action = Some(a);
                                    }
                                });
                            }
                            TimelineBlock::Single(item) => {
                                let is_active_match =
                                    active_find_id.as_deref() == Some(item.id.as_str());
                                let is_any_match = find.matches_item(&item.id);
                                ui.key(&item.id, |ui| {
                                    if is_active_match || is_any_match {
                                        let tint = if is_active_match {
                                            theme.accent.alpha(0.10)
                                        } else {
                                            theme.accent.alpha(0.04)
                                        };
                                        ui.column().w_fill().p(6).bg(tint).rounded(10).children(
                                            |ui| {
                                                if let Some(a) =
                                                    render_single_item(ui, item, &caps, drafts)
                                                {
                                                    action = Some(a);
                                                }
                                            },
                                        );
                                    } else if let Some(a) =
                                        render_single_item(ui, item, &caps, drafts)
                                    {
                                        action = Some(a);
                                    }
                                });
                            }
                        }
                    }

                    // Live "Working…" indicator when a turn is running without an active streaming item
                    let last_end_pos = timeline
                        .items
                        .iter()
                        .rposition(|i| matches!(i.kind, ItemKind::TurnEnd { .. }));
                    let tail = match last_end_pos {
                        Some(pos) => &timeline.items[pos + 1..],
                        None => &timeline.items[..],
                    };
                    let has_visible_live = tail.iter().any(|item| match &item.kind {
                        ItemKind::AgentMessage { streaming, .. }
                        | ItemKind::Reasoning { streaming, .. } => *streaming,
                        ItemKind::ToolCall(call) => {
                            matches!(call.status, ToolStatus::Pending | ToolStatus::InProgress)
                        }
                        ItemKind::Request(req) => req.resolution.is_none(),
                        _ => false,
                    });
                    if is_running && !has_visible_live {
                        ui.row()
                            .w_fill()
                            .py(6)
                            .gap(8)
                            .items_center()
                            .children(|ui| {
                                ui.spinner().size(13);
                                ui.text(t!("timeline-working")).text_sm().muted();
                            });
                    }
                });
            });
        });
        resp
    });

    // Apply scroll anchoring and automatic upward pagination using CPUI's layout metrics.
    let metrics = ui.scroll_metrics(&scroll_resp);
    if older_prepended {
        if let Some(m) = metrics.or(scroll.last_metrics) {
            scroll.prepend_anchor = Some(PrependAnchor {
                offset_before: m.offset,
                extent_before: m.extent,
                passes_waited: 0,
            });
        }
        scroll.last_oldest_ordinal = oldest_ordinal;
    } else if let Some(mut anchor) = scroll.prepend_anchor.take() {
        if let Some(m) = metrics {
            if let Some(target) = anchored_offset_after_prepend(
                anchor.offset_before,
                anchor.extent_before,
                m.extent,
                m.max_offset(),
            ) {
                ui.set_scroll_offset(&scroll_resp, target);
                let dist = (m.max_offset() - target).max(0.0);
                scroll.away_from_bottom = dist > BOTTOM_SLACK_PX;
                scroll.show_jump_pill = dist > JUMP_PILL_SHOW_PX;
                if target > AUTO_LOAD_TOP_PX {
                    scroll.auto_fill_count = 0;
                }
            } else if anchor.passes_waited < 2 {
                anchor.passes_waited += 1;
                scroll.prepend_anchor = Some(anchor);
            }
            scroll.last_metrics = Some(m);
        } else if anchor.passes_waited < 2 {
            anchor.passes_waited += 1;
            scroll.prepend_anchor = Some(anchor);
        }
        scroll.last_oldest_ordinal = oldest_ordinal;
    } else {
        scroll.last_oldest_ordinal = oldest_ordinal;
        if scroll.pending_scroll_to_end {
            ui.scroll_to_end(&scroll_resp);
            scroll.pending_scroll_to_end = false;
            scroll.away_from_bottom = false;
        } else if let Some(m) = metrics {
            scroll.last_metrics = Some(m);
            let dist_from_bottom = (m.max_offset() - m.offset).max(0.0);
            if scroll.settle_frames > 0 {
                scroll.settle_frames -= 1;
                if m.max_offset() > 0.0 && dist_from_bottom > BOTTOM_SLACK_PX {
                    ui.scroll_to_end(&scroll_resp);
                }
            } else {
                scroll.away_from_bottom = dist_from_bottom > BOTTOM_SLACK_PX;
                if dist_from_bottom > JUMP_PILL_SHOW_PX {
                    scroll.show_jump_pill = true;
                } else if dist_from_bottom <= BOTTOM_SLACK_PX {
                    scroll.show_jump_pill = false;
                }
                if m.offset > AUTO_LOAD_TOP_PX {
                    scroll.auto_fill_count = 0;
                }
                if timeline.has_more
                    && !scroll.loading_older
                    && scroll.load_older_error.is_none()
                    && action.is_none()
                    && m.offset <= AUTO_LOAD_TOP_PX
                    && scroll.auto_fill_count < MAX_CONSECUTIVE_AUTO_LOADS
                {
                    scroll.auto_fill_count += 1;
                    action = Some(TimelineAction::LoadOlder);
                }
            }
        }
    }

    // Subtle jump-to-latest bar when scrolled up in history so returning to live output is 1 click.
    if scroll.show_jump_pill {
        ui.row()
            .w_fill()
            .px(24)
            .pb(4)
            .justify_center()
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .max_w(760)
                    .justify_center()
                    .children(|ui| {
                        let (_, jump_resp) = ui
                            .row()
                            .h(28)
                            .px(12)
                            .gap(5)
                            .rounded(14)
                            .bg(theme.surface)
                            .border(1.0, theme.border)
                            .shadow_sm()
                            .items_center()
                            .hover(|s| s.bg(theme.muted))
                            .children_with_response(|ui| {
                                ui.icon(IconName::ArrowDown)
                                    .size(13)
                                    .text_color(theme.muted_foreground);
                                ui.text(t!("timeline-jump-latest")).text_sm().font_medium();
                            });
                        if jump_resp.clicked() {
                            scroll.request_scroll_to_end();
                            ui.scroll_to_end(&scroll_resp);
                        }
                    });
            });
    }

    action
}

fn tool_diff_counts(content: &[ToolContent]) -> (usize, usize) {
    let mut additions = 0usize;
    let mut deletions = 0usize;
    for block in content {
        if let ToolContent::Diff {
            unified,
            old_text,
            new_text,
            ..
        } = block
        {
            if let Some(diff) = unified {
                for line in diff.lines() {
                    if line.starts_with('+') && !line.starts_with("+++") {
                        additions += 1;
                    } else if line.starts_with('-') && !line.starts_with("---") {
                        deletions += 1;
                    }
                }
            } else {
                if let Some(old) = old_text {
                    deletions += old.lines().count();
                }
                if let Some(new) = new_text {
                    additions += new.lines().count();
                }
            }
        }
    }
    (additions, deletions)
}

fn first_line_preview(text: &str) -> String {
    let trimmed = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    trimmed.replace('\t', " ")
}

fn render_step_group(
    ui: &mut Ui<'_>,
    group_key: &str,
    steps: &[&Item],
    drafts: &mut QuestionDrafts,
) -> Option<TimelineAction> {
    let mut action = None;
    let theme = ui.theme();
    let sem = semantics(&theme);
    let expanded = drafts.expanded_step_groups.contains(group_key);

    let mut step_count = 0usize;
    let mut failed_count = 0usize;
    let mut read_count = 0usize;
    let mut edit_count = 0usize;
    let mut cmd_count = 0usize;
    let mut diff_add = 0usize;
    let mut diff_del = 0usize;
    let mut any_running = false;

    for item in steps {
        match &item.kind {
            ItemKind::Reasoning { streaming, .. } => {
                step_count += 1;
                if *streaming {
                    any_running = true;
                }
            }
            ItemKind::ToolCall(call) => {
                step_count += 1;
                match call.kind {
                    ToolKind::Read => read_count += 1,
                    ToolKind::Edit | ToolKind::Delete | ToolKind::Move => {
                        edit_count += 1;
                        let (a, d) = tool_diff_counts(&call.content);
                        diff_add += a;
                        diff_del += d;
                    }
                    ToolKind::Execute => cmd_count += 1,
                    _ => {}
                }
                match call.status {
                    ToolStatus::Pending | ToolStatus::InProgress => any_running = true,
                    ToolStatus::Failed => failed_count += 1,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let display_steps = step_count.max(steps.len());

    ui.column().w_fill().gap(4).children(|ui| {
        let (_, row_resp) = ui
            .row()
            .w_fill()
            .py(5)
            .px(4)
            .gap(8)
            .items_center()
            .rounded(6)
            .hover(|s| s.bg(theme.muted))
            .children_with_response(|ui| {
                if any_running {
                    ui.spinner().size(14);
                } else {
                    let layers_color = if failed_count > 0 {
                        theme.danger
                    } else {
                        theme.muted_foreground
                    };
                    ui.icon(IconName::Layers).size(15).text_color(layers_color);
                }

                // Native Verre rich summary strip:
                // `已执行 94 步 · 失败 1 次 · 读取 39 个文件 · 修改 17 个文件 (+946 -866) · 运行 10 条命令`
                ui.flow().w_fill().gap(5).items_center().children(|ui| {
                    let head = if any_running {
                        t!("timeline-steps-running", steps = display_steps).to_string()
                    } else {
                        t!("timeline-steps-summary", steps = display_steps).to_string()
                    };
                    ui.text(head).text_sm().muted();

                    if failed_count > 0 {
                        ui.text("·").text_sm().muted();
                        ui.text(t!("timeline-steps-failed", count = failed_count))
                            .text_sm()
                            .text_color(theme.danger)
                            .font_medium();
                    }
                    if read_count > 0 {
                        ui.text("·").text_sm().muted();
                        ui.text(t!("timeline-steps-reads", count = read_count))
                            .text_sm()
                            .muted();
                    }
                    if edit_count > 0 {
                        ui.text("·").text_sm().muted();
                        ui.text(t!("timeline-steps-edits", count = edit_count))
                            .text_sm()
                            .muted();
                        if diff_add > 0 || diff_del > 0 {
                            ui.row().gap(3).items_center().children(|ui| {
                                ui.text("(").text_sm().muted();
                                if diff_add > 0 {
                                    ui.text(format!("+{diff_add}"))
                                        .text_sm()
                                        .mono()
                                        .text_color(sem.diff_add_fg);
                                }
                                if diff_del > 0 {
                                    ui.text(format!("-{diff_del}"))
                                        .text_sm()
                                        .mono()
                                        .text_color(sem.diff_del_fg);
                                }
                                ui.text(")").text_sm().muted();
                            });
                        }
                    }
                    if cmd_count > 0 {
                        ui.text("·").text_sm().muted();
                        ui.text(t!("timeline-steps-cmds", count = cmd_count))
                            .text_sm()
                            .muted();
                    }
                });

                ui.icon(if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(13)
                .text_color(theme.muted_foreground.alpha(0.75));
            });

        if row_resp.clicked() {
            if expanded {
                drafts.expanded_step_groups.remove(group_key);
            } else {
                drafts.expanded_step_groups.insert(group_key.to_owned());
            }
        }

        if expanded {
            // Left vertical hairline guide directly beneath the Layers icon (matches native Verre)
            ui.row().w_fill().pl(10).gap(10).children(|ui| {
                ui.column().w(1).h_fill().bg(theme.border).children(|_| {});
                ui.column().w_fill().gap(2).children(|ui| {
                    for item in steps {
                        ui.key(&item.id, |ui| match &item.kind {
                            ItemKind::Reasoning { text, streaming } => {
                                render_reasoning_row(ui, &item.id, item, text, *streaming, drafts);
                            }
                            ItemKind::ToolCall(call) => {
                                if let Some(a) = render_worklog_tool_row(
                                    ui, &item.id, item, call, drafts, true, 0,
                                ) {
                                    action = Some(a);
                                }
                            }
                            ItemKind::AgentMessage { text, .. } => {
                                ui.column().w_fill().px(6).py(4).muted().children(|ui| {
                                    render_markdown(ui, text);
                                });
                            }
                            ItemKind::Notice { text, .. } => {
                                ui.row()
                                    .w_fill()
                                    .px(6)
                                    .py(4)
                                    .gap(8)
                                    .items_center()
                                    .children(|ui| {
                                        ui.icon(IconName::Info).size(14).text_color(theme.accent);
                                        ui.text(text).text_sm().muted().truncate().w_fill();
                                        if let Some(ts) = item.ts {
                                            ui.text(format_clock_time(ts))
                                                .text_sm()
                                                .mono()
                                                .text_color(theme.muted_foreground.alpha(0.6));
                                        }
                                    });
                            }
                            _ => {}
                        });
                    }
                });
            });
        }
    });

    action
}

fn render_reasoning_row(
    ui: &mut Ui<'_>,
    state_key: &str,
    item: &Item,
    text: &str,
    streaming: bool,
    drafts: &mut QuestionDrafts,
) {
    let theme = ui.theme();
    let expanded = drafts.expanded_steps.contains(state_key);
    let preview = first_line_preview(text);

    ui.column().w_fill().gap(4).children(|ui| {
        let (_, resp) = ui
            .row()
            .w_fill()
            .px(6)
            .py(4)
            .gap(8)
            .items_center()
            .rounded(6)
            .hover(|s| s.bg(theme.muted))
            .children_with_response(|ui| {
                if streaming {
                    ui.spinner().size(13);
                } else {
                    draw_brain_icon(ui, 15.0, theme.muted_foreground);
                }
                ui.text(t!("timeline-thinking-label"))
                    .text_sm()
                    .font_medium()
                    .text_color(theme.foreground.alpha(0.82));
                if !preview.is_empty() {
                    ui.text(&preview).text_sm().muted().truncate().w_fill();
                } else {
                    ui.spacer();
                }
                if let Some(ts) = item.ts {
                    ui.text(format_clock_time(ts))
                        .text_sm()
                        .mono()
                        .text_color(theme.muted_foreground.alpha(0.58));
                }
                ui.icon(if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(12)
                .text_color(theme.muted_foreground.alpha(0.65));
            });

        if resp.clicked() {
            if expanded {
                drafts.expanded_steps.remove(state_key);
            } else {
                drafts.expanded_steps.insert(state_key.to_owned());
            }
        }

        if expanded {
            ui.column().w_fill().pl(24).pr(6).pb(6).children(|ui| {
                ui.column()
                    .w_fill()
                    .p(10)
                    .bg(theme.muted)
                    .rounded(8)
                    .children(|ui| {
                        ui.text(text).text_sm().muted().w_fill().selectable();
                    });
            });
        }
    });
}

fn render_delegated_call(
    ui: &mut Ui<'_>,
    item: &Item,
    threads: &[ThreadSummary],
    agents: &[AgentInfo],
    drafts: &mut QuestionDrafts,
) -> Option<TimelineAction> {
    let mut action = None;
    let theme = ui.theme();
    let ItemKind::ToolCall(call) = &item.kind else {
        return None;
    };

    ui.column().w_fill().gap(6).children(|ui| {
        if let Some(a) = render_worklog_tool_row(ui, &item.id, item, call, drafts, true, 0) {
            action = Some(a);
        }

        for child_id in &call.child_thread_ids {
            ui.key(child_id, |ui| {
                let child = threads.iter().find(|t| t.id == *child_id);
                let agent_id = child
                    .map(|t| t.agent_id.as_str())
                    .or_else(|| child_id.split(':').next())
                    .unwrap_or("agent");
                let agent_name = agents
                    .iter()
                    .find(|a| a.id == agent_id)
                    .map(|a| a.name.as_str())
                    .unwrap_or(agent_id);
                let child_title = child
                    .map(|t| t.title.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(call.title.as_str());
                let status = child.map(|t| t.status);

                let (_, card_resp) = ui
                    .row()
                    .w_fill()
                    .ml(20)
                    .px(12)
                    .py(8)
                    .gap(8)
                    .items_center()
                    .bg(theme.surface)
                    .border(1.0, theme.border)
                    .rounded(10)
                    .hover(|s| s.bg(theme.muted))
                    .children_with_response(|ui| {
                        draw_agent_badge(ui, agent_id, 16.0);
                        ui.text(t!("timeline-delegated-to", agent = agent_name))
                            .text_sm()
                            .font_medium();
                        ui.text(child_title).text_sm().muted().truncate().w_fill();
                        match status {
                            Some(ThreadStatus::Running) => {
                                ui.spinner().size(13);
                            }
                            Some(ThreadStatus::Error) => {
                                ui.icon(IconName::Alert).size(14).text_color(theme.danger);
                            }
                            Some(ThreadStatus::AwaitingInput) => {
                                ui.icon(IconName::Warning)
                                    .size(14)
                                    .text_color(theme.warning);
                            }
                            _ => {
                                ui.icon(IconName::Check).size(14).text_color(theme.success);
                            }
                        }
                        ui.text(t!("timeline-view-child")).text_sm().muted();
                    });
                if card_resp.clicked() {
                    action = Some(TimelineAction::OpenChildThread(child_id.clone()));
                }
            });
        }
    });

    action
}

fn render_agent_turn(
    ui: &mut Ui<'_>,
    message: &Item,
    turn_end: Option<&Item>,
    caps: &TurnCapabilities<'_>,
) -> Option<TimelineAction> {
    let mut action = None;
    let ItemKind::AgentMessage { text, streaming } = &message.kind else {
        return None;
    };

    ui.column().w_fill().gap(8).children(|ui| {
        render_markdown(ui, text);

        if *streaming {
            ui.row().gap(6).items_center().children(|ui| {
                ui.spinner().size(12);
                ui.text(t!("status-streaming")).text_sm().muted();
            });
        } else {
            // Subtle muted action row matching Verre desktop: [Copy] [Fork] 15s
            ui.row().w_fill().gap(4).items_center().children(|ui| {
                if !text.trim().is_empty()
                    && ui
                        .button(t!("action-copy"))
                        .icon(IconName::Copy)
                        .icon_only()
                        .tooltip(t!("action-copy"))
                        .small()
                        .ghost()
                        .clicked()
                {
                    ui.copy_text(text);
                    ui.toast(t!("timeline-copied-response"));
                }

                if let Some(end_item) = turn_end {
                    if let Some((turn_id, label)) = caps.fork_for(end_item) {
                        if ui
                            .button(&label)
                            .icon(IconName::GitFork)
                            .icon_only()
                            .tooltip(&label)
                            .small()
                            .ghost()
                            .clicked()
                        {
                            action = Some(TimelineAction::ForkThread { turn_id });
                        }
                    }
                }

                if let Some(Item {
                    kind:
                        ItemKind::TurnEnd {
                            stop_reason,
                            duration_ms,
                            ..
                        },
                    ..
                }) = turn_end
                {
                    let mut meta = Vec::new();
                    match stop_reason {
                        StopReason::EndTurn => {}
                        StopReason::Cancelled => meta.push(t!("timeline-cancelled").to_string()),
                        StopReason::MaxTokens => meta.push("Max tokens".into()),
                        StopReason::Refusal => meta.push("Refused".into()),
                        StopReason::Error => meta.push(t!("status-error").to_string()),
                    }
                    if let Some(ms) = duration_ms {
                        meta.push(format_duration(*ms));
                    }
                    if !meta.is_empty() {
                        ui.text(meta.join(" · ")).text_sm().muted().ml(4);
                    }
                }
            });
        }
    });

    action
}

fn render_single_item(
    ui: &mut Ui<'_>,
    item: &Item,
    caps: &TurnCapabilities<'_>,
    drafts: &mut QuestionDrafts,
) -> Option<TimelineAction> {
    let theme = ui.theme();
    let sem = semantics(&theme);
    let mut action = None;

    match &item.kind {
        ItemKind::UserMessage { content } => {
            // Right-aligned soft sky-blue pill + calm action bar matching Verre desktop
            let plain_text: String = content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            let edit_action = caps.edit_actions.get(&item.id);
            let show_actions =
                !plain_text.trim().is_empty() || caps.can_rewind || edit_action.is_some();

            ui.column().w_fill().py(4).gap(3).children(|ui| {
                ui.row().w_fill().children(|ui| {
                    ui.spacer();
                    ui.column()
                        .max_w(580)
                        .px(16)
                        .py(10)
                        .gap(6)
                        .bg(sem.user_bubble_bg)
                        .rounded(16)
                        .children(|ui| {
                            for (idx, block) in content.iter().enumerate() {
                                ui.key(idx, |ui| match block {
                                    ContentBlock::Text { text } => {
                                        ui.text(text)
                                            .text_color(sem.user_bubble_fg)
                                            .w_fill()
                                            .selectable();
                                    }
                                    ContentBlock::File { path, name } => {
                                        let label = name.as_deref().unwrap_or(path.as_str());
                                        if ui
                                            .button(format!("@{label}"))
                                            .icon(IconName::FileText)
                                            .small()
                                            .outline()
                                            .clicked()
                                        {
                                            action =
                                                Some(TimelineAction::PreviewFile(path.clone()));
                                        }
                                    }
                                    ContentBlock::Image { mime_type, .. } => {
                                        ui.badge(format!("Image ({mime_type})"))
                                            .icon(IconName::Image);
                                    }
                                });
                            }
                        });
                });

                if show_actions {
                    ui.row().w_fill().gap(2).items_center().children(|ui| {
                        ui.spacer();
                        if !plain_text.trim().is_empty()
                            && ui
                                .button(t!("action-copy"))
                                .icon(IconName::Copy)
                                .icon_only()
                                .tooltip(t!("action-copy"))
                                .small()
                                .ghost()
                                .clicked()
                        {
                            ui.copy_text(&plain_text);
                            ui.toast(t!("timeline-copied-message"));
                        }
                        if caps.can_rewind
                            && ui
                                .button(t!("history-rewind-files"))
                                .icon(IconName::History)
                                .icon_only()
                                .tooltip(t!("history-rewind-files"))
                                .small()
                                .ghost()
                                .clicked()
                        {
                            action = Some(TimelineAction::RequestRewindFiles {
                                user_message_id: item.id.clone(),
                            });
                        }
                        if let Some(edit_act) = edit_action {
                            let label = match edit_act {
                                MessageEditAction::Rollback { .. } => {
                                    t!("history-rollback").to_string()
                                }
                                MessageEditAction::Fork { .. } => {
                                    t!("history-edit-in-branch").to_string()
                                }
                                MessageEditAction::NewThread => {
                                    t!("history-edit-in-new-chat").to_string()
                                }
                            };
                            if ui
                                .button(&label)
                                .icon(IconName::Edit)
                                .icon_only()
                                .tooltip(&label)
                                .small()
                                .ghost()
                                .clicked()
                            {
                                action = Some(TimelineAction::RequestEditMessage {
                                    action: edit_act.clone(),
                                    content: content.clone(),
                                    last_user_message_id: caps
                                        .last_user_message_id
                                        .map(ToOwned::to_owned),
                                });
                            }
                        }
                    });
                }
            });
        }

        ItemKind::Plan { entries } => {
            ui.column()
                .w_fill()
                .p(12)
                .gap(6)
                .bg_surface()
                .bordered()
                .rounded_md()
                .children(|ui| {
                    ui.row().gap(6).items_center().children(|ui| {
                        ui.icon(IconName::Checklist).size(14);
                        ui.text(t!("timeline-plan")).font_semibold().text_sm();
                    });
                    for (idx, entry) in entries.iter().enumerate() {
                        ui.key(idx, |ui| {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                match entry.status {
                                    PlanStatus::Completed => {
                                        ui.icon(IconName::Check).size(13).text_color(theme.success);
                                    }
                                    PlanStatus::InProgress => {
                                        ui.spinner().size(12);
                                    }
                                    PlanStatus::Pending => {
                                        ui.icon(IconName::Circle)
                                            .size(12)
                                            .text_color(theme.muted_foreground);
                                    }
                                }
                                ui.text(&entry.content).text_sm().w_fill();
                            });
                        });
                    }
                });
        }

        ItemKind::Request(req) => {
            if let Some(a) = render_request(ui, req, drafts) {
                action = Some(a);
            }
        }

        ItemKind::Notice { level, text, .. } => {
            let alert = ui.alert(text);
            match level {
                NoticeLevel::Info => {
                    alert.primary();
                }
                NoticeLevel::Warning => {
                    alert.warning();
                }
                NoticeLevel::Error => {
                    alert.danger();
                }
            }
        }

        ItemKind::TurnEnd {
            stop_reason,
            duration_ms,
            ..
        } => {
            let mut parts = Vec::new();
            match stop_reason {
                StopReason::EndTurn => {}
                StopReason::Cancelled => parts.push(t!("timeline-cancelled").to_string()),
                StopReason::MaxTokens => parts.push("Max tokens".into()),
                StopReason::Refusal => parts.push("Refused".into()),
                StopReason::Error => parts.push(t!("status-error").to_string()),
            }
            if let Some(ms) = duration_ms {
                parts.push(format_duration(*ms));
            }
            let fork_info = caps.fork_for(item);
            if !parts.is_empty() || fork_info.is_some() {
                ui.row()
                    .w_fill()
                    .py(2)
                    .gap(4)
                    .items_center()
                    .children(|ui| {
                        if let Some((turn_id, label)) = fork_info {
                            if ui
                                .button(&label)
                                .icon(IconName::GitFork)
                                .icon_only()
                                .tooltip(&label)
                                .small()
                                .ghost()
                                .clicked()
                            {
                                action = Some(TimelineAction::ForkThread { turn_id });
                            }
                        }
                        if !parts.is_empty() {
                            ui.text(parts.join(" · ")).text_sm().muted();
                        }
                    });
            }
        }

        _ => {}
    }

    action
}

fn render_worklog_tool_row(
    ui: &mut Ui<'_>,
    state_key: &str,
    item: &Item,
    call: &ToolCall,
    drafts: &mut QuestionDrafts,
    allow_live: bool,
    depth: u8,
) -> Option<TimelineAction> {
    let mut action = None;
    let theme = ui.theme();
    let sem = semantics(&theme);
    let expanded = drafts.expanded_steps.contains(state_key);
    let running = allow_live && matches!(call.status, ToolStatus::Pending | ToolStatus::InProgress);
    let failed = matches!(call.status, ToolStatus::Failed);
    let steps = if depth < 4 {
        subagent_items(call, item.ordinal)
    } else {
        None
    };
    let activity = if let Some(ref s) = steps {
        if !expanded && running {
            subagent_activity(s)
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let expandable = !call.content.is_empty()
        || !call.locations.is_empty()
        || call.input.is_some()
        || call.output.is_some();

    let title = if !call.title.trim().is_empty() {
        call.title.trim()
    } else {
        call.name.as_deref().unwrap_or("Tool call")
    };
    let (diff_add, diff_del) = tool_diff_counts(&call.content);
    let icon_color = if failed {
        theme.danger
    } else {
        theme.muted_foreground
    };
    let label_color = if failed {
        theme.danger
    } else {
        theme.foreground.alpha(0.78)
    };

    ui.column().w_fill().gap(4).children(|ui| {
        let (_, resp) = ui
            .row()
            .w_fill()
            .px(6)
            .py(4)
            .gap(8)
            .items_center()
            .rounded(6)
            .hover(|s| s.bg(theme.muted))
            .children_with_response(|ui| {
                if running {
                    ui.spinner().size(13);
                } else if matches!(call.kind, ToolKind::Think) {
                    draw_brain_icon(ui, 15.0, icon_color);
                } else {
                    let icon = match call.kind {
                        ToolKind::Read => IconName::FileText,
                        ToolKind::Edit => IconName::FileDiff,
                        ToolKind::Delete => IconName::Trash,
                        ToolKind::Move => IconName::Folder,
                        ToolKind::Search => IconName::Search,
                        ToolKind::Execute => IconName::Terminal,
                        ToolKind::Fetch => IconName::Globe,
                        ToolKind::Agent => IconName::Cpu,
                        ToolKind::Think | ToolKind::Mcp | ToolKind::Other => IconName::Wrench,
                    };
                    ui.icon(icon).size(14).text_color(icon_color);
                }

                if steps.is_some() {
                    ui.text(t!("item-subagent"))
                        .text_sm()
                        .font_medium()
                        .text_color(theme.foreground.alpha(0.85));
                }

                if activity.is_empty() {
                    ui.text(title)
                        .text_sm()
                        .text_color(label_color)
                        .truncate()
                        .w_fill();
                } else {
                    ui.row()
                        .w_fill()
                        .min_w(0)
                        .gap(6)
                        .items_center()
                        .children(|ui| {
                            ui.text(title).text_sm().text_color(label_color).truncate();
                            ui.text(&activity).text_sm().muted().truncate().w_fill();
                        });
                }

                if diff_add > 0 || diff_del > 0 {
                    ui.row().gap(3).items_center().children(|ui| {
                        if diff_add > 0 {
                            ui.text(format!("+{diff_add}"))
                                .text_sm()
                                .mono()
                                .text_color(sem.diff_add_fg);
                        }
                        if diff_del > 0 {
                            ui.text(format!("-{diff_del}"))
                                .text_sm()
                                .mono()
                                .text_color(sem.diff_del_fg);
                        }
                    });
                }

                if matches!(call.status, ToolStatus::Cancelled) {
                    ui.text(t!("timeline-cancelled")).text_sm().muted();
                } else if failed {
                    ui.icon(IconName::Close).size(12).text_color(theme.danger);
                }

                if let Some(ts) = item.ts {
                    ui.text(format_clock_time(ts))
                        .text_sm()
                        .mono()
                        .text_color(theme.muted_foreground.alpha(0.58));
                }

                if expandable {
                    ui.icon(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .size(12)
                    .text_color(theme.muted_foreground.alpha(0.65));
                }
            });

        if expandable && resp.clicked() {
            if expanded {
                drafts.expanded_steps.remove(state_key);
            } else {
                drafts.expanded_steps.insert(state_key.to_owned());
            }
        }

        if expanded && expandable {
            let has_subagent_steps = steps.as_ref().is_some_and(|s| !s.is_empty());
            // Hide duplicate call.content when nested subagent steps are shown, UNLESS the call
            // failed (so the user still sees why the subagent failed, matching Verre v0.7.7).
            let show_content = !has_subagent_steps || failed;
            let show_raw = drafts.expanded_raw_io.contains(state_key);

            ui.column().w_fill().pl(24).pr(6).pb(6).children(|ui| {
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(8)
                    .bg(theme.muted)
                    .rounded(8)
                    .children(|ui| {
                        if let Some(ref nested_steps) = steps {
                            if !nested_steps.is_empty() {
                                let subagent_live =
                                    allow_live && call.status == ToolStatus::InProgress;
                                ui.scroll().w_fill().max_h(384).children(|ui| {
                                    ui.row().w_fill().gap(8).children(|ui| {
                                        ui.column().w(1).h_fill().bg(theme.border).children(|_| {});
                                        ui.column().w_fill().gap(2).children(|ui| {
                                            for step in nested_steps {
                                                let nested_key =
                                                    format!("{state_key}::{}", step.id);
                                                ui.key(&nested_key, |ui| match &step.kind {
                                                    ItemKind::AgentMessage { text, .. } => {
                                                        ui.column().w_fill().px(4).py(3).children(
                                                            |ui| {
                                                                render_markdown(ui, text);
                                                            },
                                                        );
                                                    }
                                                    ItemKind::Reasoning { text, streaming } => {
                                                        render_reasoning_row(
                                                            ui,
                                                            &nested_key,
                                                            step,
                                                            text,
                                                            subagent_live && *streaming,
                                                            drafts,
                                                        );
                                                    }
                                                    ItemKind::ToolCall(nested_call) => {
                                                        if let Some(a) = render_worklog_tool_row(
                                                            ui,
                                                            &nested_key,
                                                            step,
                                                            nested_call,
                                                            drafts,
                                                            subagent_live,
                                                            depth + 1,
                                                        ) {
                                                            action = Some(a);
                                                        }
                                                    }
                                                    ItemKind::Notice { level, text, .. } => {
                                                        let alert = ui.alert(text);
                                                        match level {
                                                            NoticeLevel::Info => {
                                                                alert.primary();
                                                            }
                                                            NoticeLevel::Warning => {
                                                                alert.warning();
                                                            }
                                                            NoticeLevel::Error => {
                                                                alert.danger();
                                                            }
                                                        }
                                                    }
                                                    _ => {}
                                                });
                                            }
                                        });
                                    });
                                });
                            }
                        }

                        if !call.locations.is_empty() {
                            ui.flow().w_fill().gap(6).children(|ui| {
                                for (idx, loc) in call.locations.iter().enumerate() {
                                    ui.key(idx, |ui| {
                                        let text = match loc.line {
                                            Some(line) => format!("{}:{line}", loc.path),
                                            None => loc.path.clone(),
                                        };
                                        if ui
                                            .button(text)
                                            .icon(IconName::FileCode)
                                            .small()
                                            .outline()
                                            .clicked()
                                        {
                                            action =
                                                Some(TimelineAction::PreviewFile(loc.path.clone()));
                                        }
                                    });
                                }
                            });
                        }

                        if show_content {
                            for (idx, content) in call.content.iter().enumerate() {
                                ui.key(idx, |ui| match content {
                                    ToolContent::Text { text } => {
                                        ui.scroll().w_fill().max_h(220).both_axes().children(
                                            |ui| {
                                                ui.text(text).mono().text_sm().selectable();
                                            },
                                        );
                                    }
                                    ToolContent::Terminal {
                                        command,
                                        output,
                                        exit_code,
                                        ..
                                    } => {
                                        if let Some(cmd) = command {
                                            ui.text(format!("$ {cmd}"))
                                                .mono()
                                                .text_sm()
                                                .font_semibold()
                                                .w_fill()
                                                .selectable();
                                        }
                                        if !output.is_empty() {
                                            ui.scroll().w_fill().max_h(220).both_axes().children(
                                                |ui| {
                                                    ui.text(output).mono().text_sm().selectable();
                                                },
                                            );
                                        }
                                        if let Some(code) = exit_code {
                                            ui.text(format!("exit {code}"))
                                                .text_sm()
                                                .muted()
                                                .mono();
                                        }
                                    }
                                    ToolContent::Diff {
                                        path,
                                        unified,
                                        old_text,
                                        new_text,
                                    } => {
                                        ui.text(path).mono().text_sm().font_semibold().truncate();
                                        if let Some(diff) = unified {
                                            ui.scroll().w_fill().max_h(260).both_axes().children(
                                                |ui| {
                                                    render_unified_diff(ui, diff);
                                                },
                                            );
                                        } else {
                                            if let Some(old) = old_text {
                                                ui.text(format!("- {old}"))
                                                    .mono()
                                                    .text_sm()
                                                    .muted();
                                            }
                                            if let Some(new) = new_text {
                                                ui.text(format!("+ {new}")).mono().text_sm();
                                            }
                                        }
                                    }
                                    ToolContent::Image { mime_type, .. } => {
                                        ui.badge(format!("Tool image ({mime_type})"));
                                    }
                                });
                            }
                        }

                        if call.input.is_some() || call.output.is_some() {
                            let auto_show_raw = call.content.is_empty() && !has_subagent_steps;
                            if show_raw || auto_show_raw {
                                if let Some(input) = &call.input {
                                    if let Ok(pretty) = serde_json::to_string_pretty(input) {
                                        ui.text("Input").text_sm().muted();
                                        ui.scroll().w_fill().max_h(180).both_axes().children(
                                            |ui| {
                                                ui.text(pretty).mono().text_sm().selectable();
                                            },
                                        );
                                    }
                                }
                                if let Some(output) = &call.output {
                                    if let Ok(pretty) = serde_json::to_string_pretty(output) {
                                        ui.text("Output").text_sm().muted();
                                        ui.scroll().w_fill().max_h(180).both_axes().children(
                                            |ui| {
                                                ui.text(pretty).mono().text_sm().selectable();
                                            },
                                        );
                                    }
                                }
                            } else {
                                let tool_label = call.name.as_deref().unwrap_or("tool");
                                if ui
                                    .button(t!("item-raw-tool", name = tool_label))
                                    .small()
                                    .ghost()
                                    .clicked()
                                {
                                    drafts.expanded_raw_io.insert(state_key.to_owned());
                                }
                            }
                        }
                    });
            });
        }
    });

    action
}

fn render_request(
    ui: &mut Ui<'_>,
    req: &InteractionRequest,
    drafts: &mut QuestionDrafts,
) -> Option<TimelineAction> {
    let mut action = None;
    let theme = ui.theme();
    let sem = semantics(&theme);

    if let Some(resolution) = &req.resolution {
        let summary = match resolution {
            RequestResolution::Selected { option_id } => {
                t!("timeline-approved", id = option_id.as_str()).to_string()
            }
            RequestResolution::Answered { answers } => {
                t!("timeline-answered", count = answers.len()).to_string()
            }
            RequestResolution::Cancelled => t!("timeline-cancelled").to_string(),
        };
        ui.row()
            .w_fill()
            .px(10)
            .py(6)
            .gap(8)
            .items_center()
            .bg(theme.muted)
            .rounded_md()
            .children(|ui| {
                ui.icon(IconName::ShieldCheck)
                    .size(14)
                    .text_color(theme.success);
                ui.text(&req.title).text_sm().font_medium();
                ui.spacer();
                ui.badge(summary);
            });
        return None;
    }

    ui.column()
        .w_fill()
        .p(14)
        .gap(10)
        .bg(sem.request_bg)
        .border(1.5, sem.request_border)
        .rounded_lg()
        .children(|ui| {
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.icon(IconName::Warning)
                    .size(16)
                    .text_color(theme.warning);
                ui.text(&req.title).font_semibold().w_fill();
                ui.badge(t!("timeline-action-needed")).warning();
            });

            if let Some(detail) = &req.detail {
                ui.text(detail).text_sm().mono().w_fill().selectable();
            }

            match &req.body {
                RequestBody::Permission { options } => {
                    ui.flow().w_fill().gap(8).children(|ui| {
                        for opt in options {
                            ui.key(&opt.id, |ui| {
                                let btn = ui.button(&opt.label).small();
                                let btn = match opt.kind {
                                    PermissionOptionKind::AllowOnce => btn.primary(),
                                    PermissionOptionKind::AllowAlways => btn.outline(),
                                    PermissionOptionKind::RejectOnce
                                    | PermissionOptionKind::RejectAlways => btn.danger(),
                                };
                                if btn.clicked() {
                                    action = Some(TimelineAction::Respond {
                                        request_id: req.request_id.clone(),
                                        resolution: RequestResolution::Selected {
                                            option_id: opt.id.clone(),
                                        },
                                    });
                                }
                            });
                        }
                        if ui.button(t!("action-cancel")).small().ghost().clicked() {
                            action = Some(TimelineAction::Respond {
                                request_id: req.request_id.clone(),
                                resolution: RequestResolution::Cancelled,
                            });
                        }
                    });
                }

                RequestBody::Questions { questions } => {
                    let sel_map = drafts.selections.entry(req.request_id.clone()).or_default();
                    let text_map = drafts.free_text.entry(req.request_id.clone()).or_default();

                    for q in questions {
                        ui.key(&q.id, |ui| {
                            ui.column().w_fill().gap(6).children(|ui| {
                                if let Some(h) = &q.header {
                                    ui.text(h).text_sm().font_semibold();
                                }
                                ui.text(&q.text).w_fill();

                                let chosen = sel_map.entry(q.id.clone()).or_default();
                                if !q.choices.is_empty() {
                                    ui.flow().w_fill().gap(6).children(|ui| {
                                        for (idx, ch) in q.choices.iter().enumerate() {
                                            ui.key(idx, |ui| {
                                                let active = chosen.contains(&ch.label);
                                                let btn = ui.button(&ch.label).small();
                                                let btn = if active {
                                                    btn.primary()
                                                } else {
                                                    btn.outline()
                                                };
                                                if btn.clicked() {
                                                    if q.multi_select {
                                                        if active {
                                                            chosen.remove(&ch.label);
                                                        } else {
                                                            chosen.insert(ch.label.clone());
                                                        }
                                                    } else {
                                                        chosen.clear();
                                                        chosen.insert(ch.label.clone());
                                                    }
                                                }
                                            });
                                        }
                                    });
                                }

                                if q.allow_free_text || q.choices.is_empty() {
                                    let buf = text_map.entry(q.id.clone()).or_default();
                                    ui.text_input(buf)
                                        .placeholder(t!("timeline-answer-placeholder"))
                                        .small()
                                        .w_fill();
                                }
                            });
                        });
                    }

                    ui.row().w_fill().gap(8).children(|ui| {
                        let ready = questions.iter().all(|q| {
                            if !q.required {
                                return true;
                            }
                            let has_sel = sel_map.get(&q.id).is_some_and(|set| !set.is_empty());
                            let has_txt = text_map.get(&q.id).is_some_and(|s| !s.trim().is_empty());
                            has_sel || has_txt
                        });
                        if ui
                            .button(t!("timeline-submit-answers"))
                            .primary()
                            .small()
                            .disabled(!ready)
                            .clicked()
                        {
                            let mut answers = BTreeMap::new();
                            for q in questions {
                                let mut vals: Vec<String> = sel_map
                                    .get(&q.id)
                                    .map(|s| s.iter().cloned().collect())
                                    .unwrap_or_default();
                                if let Some(txt) = text_map.get(&q.id) {
                                    let t = txt.trim();
                                    if !t.is_empty() {
                                        vals.push(t.to_owned());
                                    }
                                }
                                answers.insert(q.id.clone(), vals);
                            }
                            action = Some(TimelineAction::Respond {
                                request_id: req.request_id.clone(),
                                resolution: RequestResolution::Answered { answers },
                            });
                        }
                        if ui.button(t!("action-cancel")).ghost().small().clicked() {
                            action = Some(TimelineAction::Respond {
                                request_id: req.request_id.clone(),
                                resolution: RequestResolution::Cancelled,
                            });
                        }
                    });
                }
            }
        });

    action
}

/// Formats an open conversation cleanly as Markdown (matching Verre's copy/export Markdown).
pub fn format_thread_as_markdown(timeline: &ThreadTimeline, agent_name: &str) -> String {
    let mut out = String::new();
    let title = timeline.thread.title.trim();
    if !title.is_empty() {
        out.push_str("# ");
        out.push_str(title);
        out.push_str("\n\n");
    }
    for item in &timeline.items {
        match &item.kind {
            ItemKind::UserMessage { content } => {
                let mut parts = Vec::new();
                for b in content {
                    match b {
                        ContentBlock::Text { text } if !text.trim().is_empty() => {
                            parts.push(text.trim().to_owned());
                        }
                        ContentBlock::File { path, name } => {
                            parts.push(format!("`@{}`", name.as_deref().unwrap_or(path.as_str())));
                        }
                        ContentBlock::Image { mime_type, .. } => {
                            parts.push(format!("_[Image: {mime_type}]_"));
                        }
                        _ => {}
                    }
                }
                if !parts.is_empty() {
                    out.push_str("## User\n\n");
                    out.push_str(&parts.join("\n\n"));
                    out.push_str("\n\n");
                }
            }
            ItemKind::AgentMessage { text, .. } if !text.trim().is_empty() => {
                out.push_str("## ");
                out.push_str(agent_name);
                out.push_str("\n\n");
                out.push_str(text.trim());
                out.push_str("\n\n");
            }
            _ => {}
        }
    }
    out.trim_end().to_owned()
}

/// Formats an agent's native CLI resume command template (`["claude", "--resume", "{id}"]`)
/// with shell-safe quoting for `native_id`.
pub fn format_resume_command(template: &[String], native_id: &str) -> Option<String> {
    if template.is_empty() || native_id.trim().is_empty() {
        return None;
    }
    let parts: Vec<String> = template
        .iter()
        .map(|arg| {
            let replaced = arg.replace("{id}", native_id);
            if replaced.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '@' | '=')
            }) && !replaced.is_empty()
            {
                replaced
            } else {
                format!("'{}'", replaced.replace('\'', "'\\''"))
            }
        })
        .collect();
    Some(parts.join(" "))
}
