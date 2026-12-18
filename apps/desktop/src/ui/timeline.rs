use std::collections::{BTreeMap, HashMap, HashSet};

use cpui::{t, IconName, Ui};
use verre_client::ThreadTimeline;
use verre_proto::{
    ContentBlock, InteractionRequest, Item, ItemKind, NoticeLevel, PermissionOptionKind,
    PlanStatus, RequestBody, RequestResolution, StopReason, ToolCall, ToolContent, ToolKind,
    ToolStatus,
};

use crate::{
    markdown::{render_markdown, render_unified_diff},
    theme::semantics,
    ui::format_duration,
};

#[derive(Default)]
pub struct QuestionDrafts {
    pub selections: HashMap<String, BTreeMap<String, HashSet<String>>>,
    pub free_text: HashMap<String, BTreeMap<String, String>>,
    /// Tracks which grouped step-blocks are currently expanded (`first_item_id`).
    pub expanded_step_groups: HashSet<String>,
}

pub enum TimelineAction {
    LoadOlder,
    Respond {
        request_id: String,
        resolution: RequestResolution,
    },
    OpenChildThread(String),
    PreviewFile(String),
    OpenRawLog,
}

enum TimelineBlock<'a> {
    Single(&'a Item),
    /// Consecutive Reasoning + ToolCall items folded into one calm Verre progress row
    /// (e.g. `已执行 2 步 · 运行 1 条命令 >`), expandable on click.
    StepGroup(Vec<&'a Item>),
    /// AgentMessage paired with its immediately following TurnEnd metadata so the compact
    /// `[Copy] [Raw] 15s` footer sits directly beneath the answer, matching Verre desktop.
    AgentTurn {
        message: &'a Item,
        turn_end: Option<&'a Item>,
    },
}

fn group_items(items: &[Item]) -> Vec<TimelineBlock<'_>> {
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < items.len() {
        match &items[i].kind {
            ItemKind::Reasoning { .. } | ItemKind::ToolCall(_) => {
                let mut group = Vec::new();
                while i < items.len()
                    && matches!(
                        items[i].kind,
                        ItemKind::Reasoning { .. } | ItemKind::ToolCall(_)
                    )
                {
                    group.push(&items[i]);
                    i += 1;
                }
                blocks.push(TimelineBlock::StepGroup(group));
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
    blocks
}

pub fn show_timeline(
    ui: &mut Ui<'_>,
    timeline: &ThreadTimeline,
    drafts: &mut QuestionDrafts,
) -> Option<TimelineAction> {
    let mut action = None;
    let blocks = group_items(&timeline.items);

    ui.scroll()
        .fill()
        .stick_to_end()
        .px(24)
        .py(20)
        .children(|ui| {
            // Centered reading column (max 760px, matching Verre's --chat-content-max-width)
            ui.column().w_fill().items_center().children(|ui| {
                ui.column().w_fill().max_w(760).gap(16).children(|ui| {
                    if timeline.has_more {
                        ui.row().w_fill().children(|ui| {
                            ui.spacer();
                            if ui
                                .button(t!("timeline-load-earlier"))
                                .icon(IconName::History)
                                .outline()
                                .small()
                                .clicked()
                            {
                                action = Some(TimelineAction::LoadOlder);
                            }
                            ui.spacer();
                        });
                    }

                    if timeline.items.is_empty() {
                        ui.empty(t!("timeline-empty-title"))
                            .icon(IconName::MessageSquare)
                            .description(t!("timeline-empty-desc"))
                            .children(|_| {});
                    }

                    for block in blocks {
                        match block {
                            TimelineBlock::StepGroup(steps) => {
                                let group_key = steps[0].id.clone();
                                ui.key(("steps", &group_key), |ui| {
                                    if let Some(a) =
                                        render_step_group(ui, &group_key, &steps, drafts)
                                    {
                                        action = Some(a);
                                    }
                                });
                            }
                            TimelineBlock::AgentTurn { message, turn_end } => {
                                ui.key(&message.id, |ui| {
                                    if let Some(a) = render_agent_turn(ui, message, turn_end) {
                                        action = Some(a);
                                    }
                                });
                            }
                            TimelineBlock::Single(item) => {
                                ui.key(&item.id, |ui| {
                                    if let Some(a) = render_single_item(ui, item, drafts) {
                                        action = Some(a);
                                    }
                                });
                            }
                        }
                    }
                });
            });
        });

    action
}

fn render_step_group(
    ui: &mut Ui<'_>,
    group_key: &str,
    steps: &[&Item],
    drafts: &mut QuestionDrafts,
) -> Option<TimelineAction> {
    let mut action = None;
    let theme = ui.theme();
    let expanded = drafts.expanded_step_groups.contains(group_key);

    let mut cmd_count = 0usize;
    let mut any_running = false;
    for item in steps {
        match &item.kind {
            ItemKind::Reasoning { streaming, .. } => {
                if *streaming {
                    any_running = true;
                }
            }
            ItemKind::ToolCall(call) => {
                if matches!(call.kind, ToolKind::Execute) {
                    cmd_count += 1;
                }
                if matches!(call.status, ToolStatus::Pending | ToolStatus::InProgress) {
                    any_running = true;
                }
            }
            _ => {}
        }
    }

    let summary_text = if any_running {
        t!("timeline-steps-running", steps = steps.len()).to_string()
    } else if cmd_count > 0 {
        t!(
            "timeline-steps-with-cmds",
            steps = steps.len(),
            cmds = cmd_count,
        )
        .to_string()
    } else {
        t!("timeline-steps-summary", steps = steps.len()).to_string()
    };

    ui.column().w_fill().gap(6).children(|ui| {
        let (_, row_resp) = ui
            .row()
            .w_fill()
            .py(6)
            .px(4)
            .gap(8)
            .items_center()
            .rounded_md()
            .hover(|s| s.bg(theme.muted))
            .children_with_response(|ui| {
                if any_running {
                    ui.spinner().size(14);
                } else {
                    ui.icon(IconName::Layers)
                        .size(15)
                        .text_color(theme.muted_foreground);
                }
                ui.text(&summary_text).muted().w_fill();
                ui.icon(if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .size(14)
                .text_color(theme.muted_foreground);
            });

        if row_resp.clicked() {
            if expanded {
                drafts.expanded_step_groups.remove(group_key);
            } else {
                drafts.expanded_step_groups.insert(group_key.to_owned());
            }
        }

        if expanded {
            ui.column().w_fill().pl(14).gap(8).children(|ui| {
                for item in steps {
                    ui.key(&item.id, |ui| match &item.kind {
                        ItemKind::Reasoning { text, streaming } => {
                            let label = if *streaming {
                                t!("timeline-thinking").to_string()
                            } else {
                                t!("timeline-reasoning", chars = text.chars().count()).to_string()
                            };
                            ui.collapsible(label).default_open(false).children(|ui| {
                                ui.column()
                                    .w_fill()
                                    .p(10)
                                    .bg(theme.muted)
                                    .rounded_md()
                                    .children(|ui| {
                                        ui.text(text).text_sm().muted().w_fill().selectable();
                                    });
                            });
                        }
                        ItemKind::ToolCall(call) => {
                            if let Some(a) = render_tool_call(ui, call) {
                                action = Some(a);
                            }
                        }
                        _ => {}
                    });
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
            // Subtle muted action row matching Verre desktop: [Copy] [Raw] 15s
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

                if ui
                    .button(t!("header-raw"))
                    .icon(IconName::GitBranch)
                    .icon_only()
                    .tooltip(t!("drawer-tab-raw"))
                    .small()
                    .ghost()
                    .clicked()
                {
                    action = Some(TimelineAction::OpenRawLog);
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
    drafts: &mut QuestionDrafts,
) -> Option<TimelineAction> {
    let theme = ui.theme();
    let sem = semantics(&theme);
    let mut action = None;

    match &item.kind {
        ItemKind::UserMessage { content } => {
            // Right-aligned soft sky-blue pill matching Verre desktop
            ui.row().w_fill().py(4).children(|ui| {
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
                                        action = Some(TimelineAction::PreviewFile(path.clone()));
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
            if !parts.is_empty() {
                ui.row().w_fill().py(2).children(|ui| {
                    ui.text(parts.join(" · ")).text_sm().muted();
                });
            }
        }

        _ => {}
    }

    action
}

fn render_tool_call(ui: &mut Ui<'_>, call: &ToolCall) -> Option<TimelineAction> {
    let mut action = None;
    let theme = ui.theme();
    let status_tag = match call.status {
        ToolStatus::Pending => "pending",
        ToolStatus::InProgress => "running",
        ToolStatus::Completed => "done",
        ToolStatus::Failed => "failed",
        ToolStatus::Cancelled => "cancelled",
    };
    let raw_label = match &call.name {
        Some(name) if !call.title.is_empty() && call.title != *name => {
            format!("[{status_tag}] {name}: {}", call.title)
        }
        Some(name) => format!("[{status_tag}] {name}"),
        None => format!("[{status_tag}] {}", call.title),
    };
    // Keep tool summary single-line and bounded so long bash commands never overflow horizontally
    let label = if raw_label.chars().count() > 86 {
        let mut s: String = raw_label.chars().take(85).collect();
        s.push('…');
        s
    } else {
        raw_label
    };

    ui.collapsible(label).default_open(false).children(|ui| {
        ui.column()
            .w_fill()
            .p(10)
            .gap(8)
            .bg(theme.muted)
            .rounded_md()
            .children(|ui| {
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
                                    action = Some(TimelineAction::PreviewFile(loc.path.clone()));
                                }
                            });
                        }
                    });
                }

                for (idx, content) in call.content.iter().enumerate() {
                    ui.key(idx, |ui| match content {
                        ToolContent::Text { text } => {
                            ui.text(text).mono().text_sm().w_fill().selectable();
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
                                    .w_fill();
                            }
                            if !output.is_empty() {
                                ui.scroll().w_fill().max_h(220).both_axes().children(|ui| {
                                    ui.text(output).mono().text_sm().selectable();
                                });
                            }
                            if let Some(code) = exit_code {
                                ui.text(format!("exit {code}")).text_sm().muted().mono();
                            }
                        }
                        ToolContent::Diff {
                            path,
                            unified,
                            old_text,
                            new_text,
                        } => {
                            ui.text(path).mono().text_sm().font_semibold();
                            if let Some(diff) = unified {
                                render_unified_diff(ui, diff);
                            } else {
                                if let Some(old) = old_text {
                                    ui.text(format!("- {old}")).mono().text_sm().muted();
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

                if call.content.is_empty() {
                    if let Some(input) = &call.input {
                        if let Ok(pretty) = serde_json::to_string_pretty(input) {
                            ui.text("Input").text_sm().muted();
                            ui.text(pretty).mono().text_sm().selectable().w_fill();
                        }
                    }
                    if let Some(output) = &call.output {
                        if let Ok(pretty) = serde_json::to_string_pretty(output) {
                            ui.text("Output").text_sm().muted();
                            ui.text(pretty).mono().text_sm().selectable().w_fill();
                        }
                    }
                }

                if !call.child_thread_ids.is_empty() {
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        ui.text(t!("timeline-child-sessions")).text_sm().muted();
                        for child_id in &call.child_thread_ids {
                            ui.key(child_id, |ui| {
                                if ui
                                    .button(child_id)
                                    .icon(IconName::Link)
                                    .small()
                                    .outline()
                                    .clicked()
                                {
                                    action =
                                        Some(TimelineAction::OpenChildThread(child_id.clone()));
                                }
                            });
                        }
                    });
                }
            });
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
