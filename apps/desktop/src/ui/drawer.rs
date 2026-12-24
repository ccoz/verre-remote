use std::collections::HashMap;

use base64::Engine;
use cpui::{t, Bitmap, Color, IconName, Sizing, Ui};
use verre_proto::{
    rpc::{FilePreviewContent, GitDiffResult, GitStatusResult, WorkspaceFileResult},
    RawDirection, RawEntry, SideAnswer,
};

use crate::{
    markdown::{render_markdown, render_unified_diff},
    theme::semantics,
    ui::format_clock_time,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerTab {
    Git,
    File,
    Raw,
    Side,
}

#[derive(Debug, Clone)]
pub struct SideQuestionEntry {
    pub id: u64,
    pub question: String,
    pub answer: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct DrawerState {
    pub open: bool,
    pub tab: Option<DrawerTab>,
    pub git_cwd: Option<String>,
    pub git_status: Option<Result<GitStatusResult, String>>,
    /// Why the latest read of the current folder's Git status failed; `git_status` keeps the
    /// previous snapshot if one existed for the same folder (matching Verre #41).
    pub git_status_error: Option<String>,
    pub selected_diff_path: Option<String>,
    pub git_diff: Option<Result<GitDiffResult, String>>,
    pub file_query: String,
    pub file_preview: Option<Result<WorkspaceFileResult, String>>,
    pub decoded_image: Option<(String, Bitmap)>,
    pub raw_thread_id: Option<String>,
    pub raw_entries: Option<Result<Vec<RawEntry>, String>>,
    pub raw_filter: String,
    pub raw_direction: Option<RawDirection>,
    pub side_questions: HashMap<String, Vec<SideQuestionEntry>>,
    pub side_drafts: HashMap<String, String>,
    pub next_side_id: u64,
}

impl DrawerState {
    pub fn active_tab(&self) -> DrawerTab {
        self.tab.unwrap_or(DrawerTab::Git)
    }

    pub fn open_tab(&mut self, tab: DrawerTab) {
        self.open = true;
        self.tab = Some(tab);
    }

    pub fn push_side_question(&mut self, thread_id: &str, question: String) -> u64 {
        self.next_side_id += 1;
        let id = self.next_side_id;
        self.side_questions
            .entry(thread_id.to_owned())
            .or_default()
            .push(SideQuestionEntry {
                id,
                question,
                answer: None,
                error: None,
            });
        id
    }

    pub fn apply_git_status(&mut self, cwd: String, result: Result<GitStatusResult, String>) {
        let same_cwd = self.git_cwd.as_deref() == Some(cwd.as_str());
        self.git_cwd = Some(cwd);
        match result {
            Ok(status) => {
                self.git_status_error = None;
                self.git_status = Some(Ok(status));
            }
            Err(err) => {
                self.git_status_error = Some(err.clone());
                if !same_cwd || self.git_status.is_none() {
                    self.git_status = Some(Err(err));
                }
            }
        }
    }

    pub fn settle_side_question(
        &mut self,
        thread_id: &str,
        question_id: u64,
        result: Result<String, String>,
    ) {
        if let Some(entries) = self.side_questions.get_mut(thread_id) {
            if let Some(entry) = entries.iter_mut().find(|e| e.id == question_id) {
                match result {
                    Ok(answer) => entry.answer = Some(answer),
                    Err(err) => entry.error = Some(err),
                }
            }
        }
    }

    /// Removes local settled side-question entries once the host broadcasts persisted `side_answers`.
    pub fn prune_persisted_side_questions(&mut self, thread_id: &str, persisted: &[SideAnswer]) {
        if persisted.is_empty() {
            return;
        }
        if let Some(entries) = self.side_questions.get_mut(thread_id) {
            entries.retain(|entry| {
                entry.error.is_some()
                    || entry.answer.is_none()
                    || !persisted.iter().any(|p| p.question == entry.question)
            });
            if entries.is_empty() {
                self.side_questions.remove(thread_id);
            }
        }
    }

    pub fn clear_side_questions(&mut self, thread_id: &str) {
        self.side_questions.remove(thread_id);
    }

    pub fn set_file_preview(&mut self, result: Result<WorkspaceFileResult, String>) {
        self.decoded_image = None;
        if let Ok(ref res) = result {
            if let FilePreviewContent::Image { mime_type, base64 } = &res.content {
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(base64) {
                    let bmp = match mime_type.as_str() {
                        "image/png" => Bitmap::from_png(&bytes).ok(),
                        "image/jpeg" | "image/jpg" => Bitmap::from_jpeg(&bytes).ok(),
                        "image/webp" => Bitmap::from_webp(&bytes).ok(),
                        _ => None,
                    };
                    if let Some(b) = bmp {
                        self.decoded_image = Some((res.path.clone(), b));
                    }
                }
            }
        }
        self.file_preview = Some(result);
    }
}

pub enum DrawerAction {
    Close,
    SwitchTab(DrawerTab),
    RefreshGit,
    SelectDiffFile(String),
    CollapseDiffFile,
    MentionFile(String),
    ReadFile(String),
    SavePdf(String),
    RefreshRaw,
    AskSideQuestion { thread_id: String, question: String },
    ClearSideQuestions(String),
}

pub fn show_drawer(
    ui: &mut Ui<'_>,
    state: &mut DrawerState,
    cwd: Option<&str>,
    thread_id: Option<&str>,
    can_side_question: bool,
    side_question_history: bool,
    persisted_side_answers: &[SideAnswer],
) -> Option<DrawerAction> {
    let mut action = None;
    let theme = ui.theme();
    let has_side_entries = !persisted_side_answers.is_empty()
        || thread_id
            .and_then(|tid| state.side_questions.get(tid))
            .is_some_and(|list| !list.is_empty());
    let show_side_tab =
        can_side_question || has_side_entries || state.active_tab() == DrawerTab::Side;

    ui.column()
        .fill()
        .min_w(0)
        .overflow_hidden()
        .bg(theme.surface)
        .children(|ui| {
            ui.row()
                .w_fill()
                .min_w(0)
                .px(12)
                .py(8)
                .gap(6)
                .items_center()
                .children(|ui| {
                    let mut tab = state.active_tab();
                    let mut tabs = vec![
                        (DrawerTab::Git, t!("drawer-tab-git").to_string()),
                        (DrawerTab::File, t!("drawer-tab-file").to_string()),
                        (DrawerTab::Raw, t!("drawer-tab-raw").to_string()),
                    ];
                    if show_side_tab {
                        tabs.push((DrawerTab::Side, t!("drawer-tab-side").to_string()));
                    }
                    if ui.tabs(&mut tab, &tabs).line().changed() {
                        state.tab = Some(tab);
                        action = Some(DrawerAction::SwitchTab(tab));
                    }
                    ui.spacer();
                    if ui
                        .button(t!("action-close"))
                        .icon(IconName::Close)
                        .icon_only()
                        .tooltip(t!("drawer-close-tooltip"))
                        .small()
                        .ghost()
                        .clicked()
                    {
                        state.open = false;
                        action = Some(DrawerAction::Close);
                    }
                });

            ui.separator();

            match state.active_tab() {
                DrawerTab::Git => {
                    if let Some(a) = render_git_tab(ui, state, cwd) {
                        action = Some(a);
                    }
                }
                DrawerTab::File => {
                    if let Some(a) = render_file_tab(ui, state, cwd) {
                        action = Some(a);
                    }
                }
                DrawerTab::Raw => {
                    if let Some(a) = render_raw_tab(ui, state, thread_id) {
                        action = Some(a);
                    }
                }
                DrawerTab::Side => {
                    if let Some(a) = render_side_tab(
                        ui,
                        state,
                        thread_id,
                        can_side_question,
                        side_question_history,
                        persisted_side_answers,
                    ) {
                        action = Some(a);
                    }
                }
            }
        });

    action
}

fn split_rel_path(path: &str) -> (&str, &str) {
    match path.rfind(['/', '\\']) {
        Some(idx) => (&path[..=idx], &path[idx + 1..]),
        None => ("", path),
    }
}

fn status_badge(
    status: &str,
    theme: &cpui::Theme,
    sem: &crate::theme::SemanticColors,
) -> (&'static str, Color) {
    match status.to_ascii_lowercase().as_str() {
        "modified" | "m" => ("M", sem.warning_fg),
        "added" | "a" => ("A", sem.diff_add_fg),
        "untracked" | "u" | "?" => ("U", sem.diff_add_fg),
        "deleted" | "d" => ("D", sem.diff_del_fg),
        "renamed" | "r" => ("R", theme.accent),
        _ => ("?", theme.muted_foreground),
    }
}

fn render_git_tab(
    ui: &mut Ui<'_>,
    state: &mut DrawerState,
    cwd: Option<&str>,
) -> Option<DrawerAction> {
    let mut action = None;
    let theme = ui.theme();
    let sem = semantics(&theme);

    let Some(cwd) = cwd else {
        ui.column()
            .fill()
            .items_center()
            .justify_center()
            .p(20)
            .children(|ui| {
                ui.empty(t!("drawer-no-workspace"))
                    .icon(IconName::GitBranch)
                    .description(t!("drawer-no-workspace-git"))
                    .children(|_| {});
            });
        return None;
    };

    let file_count = state
        .git_status
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map(|s| s.files.len())
        .unwrap_or(0);

    ui.row()
        .w_fill()
        .min_w(0)
        .px(12)
        .py(8)
        .gap(8)
        .items_center()
        .children(|ui| {
            ui.icon(IconName::GitBranch)
                .size(14)
                .text_color(theme.muted_foreground);
            let branch = state
                .git_status
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .and_then(|s| s.branch.as_deref())
                .unwrap_or("Git");
            ui.text(branch).font_medium().text_sm().truncate().w_fill();
            if file_count > 0 {
                ui.text(t!("drawer-git-files-count", count = file_count))
                    .text_sm()
                    .muted();
            }
            if ui
                .button(t!("action-refresh"))
                .icon(IconName::Refresh)
                .icon_only()
                .tooltip(t!("drawer-refresh-git-tooltip"))
                .small()
                .ghost()
                .clicked()
            {
                action = Some(DrawerAction::RefreshGit);
            }
        });

    ui.separator();

    ui.scroll().fill().min_w(0).px(8).py(8).children(|ui| {
        ui.column().w_fill().min_w(0).gap(4).children(|ui| {
            if let Some(err) = state.git_status_error.as_deref() {
                if matches!(state.git_status, Some(Ok(_))) {
                    ui.alert(err).danger();
                }
            }
            match &state.git_status {
                None => {
                    ui.row().p(8).gap(8).items_center().children(|ui| {
                        ui.spinner().size(14);
                        ui.text(t!("drawer-loading-git", cwd = cwd))
                            .text_sm()
                            .muted()
                            .truncate()
                            .w_fill();
                    });
                }
                Some(Err(err)) => {
                    ui.alert(err).danger();
                }
                Some(Ok(status)) if !status.is_repo => {
                    ui.text(t!("drawer-not-git")).text_sm().muted().m(8);
                }
                Some(Ok(status)) if status.files.is_empty() => {
                    ui.text(t!("drawer-git-clean")).text_sm().muted().m(8);
                }
                Some(Ok(status)) => {
                    for f in &status.files {
                        ui.key(&f.path, |ui| {
                            let selected =
                                state.selected_diff_path.as_deref() == Some(f.path.as_str());
                            let (letter, status_color) = status_badge(&f.status, &theme, &sem);
                            let (dir, name) = split_rel_path(&f.path);

                            let row_bg = if selected {
                                theme.muted
                            } else {
                                Color::hex(0).alpha(0.0)
                            };
                            let (_, row_resp) = ui
                                .row()
                                .w_fill()
                                .min_w(0)
                                .h(32)
                                .px(8)
                                .gap(6)
                                .items_center()
                                .rounded(6)
                                .bg(row_bg)
                                .hover(|s| s.bg(theme.muted))
                                .children_with_response(|ui| {
                                    ui.icon(if selected {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(12)
                                    .text_color(theme.muted_foreground);

                                    ui.text(letter)
                                        .mono()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(status_color)
                                        .w(12);

                                    // Left-aligned filename + muted directory, strictly truncated inside drawer
                                    ui.row().w_fill().min_w(0).gap(4).items_center().children(
                                        |ui| {
                                            ui.text(name).mono().text_sm().font_medium().truncate();
                                            if !dir.is_empty() {
                                                ui.text(dir)
                                                    .mono()
                                                    .text_sm()
                                                    .muted()
                                                    .truncate()
                                                    .w_fill();
                                            }
                                        },
                                    );

                                    // Right-aligned diff +/- counts
                                    if f.additions.unwrap_or(0) > 0 || f.deletions.unwrap_or(0) > 0
                                    {
                                        ui.row().gap(4).items_center().children(|ui| {
                                            if let Some(a) = f.additions.filter(|&n| n > 0) {
                                                ui.text(format!("+{a}"))
                                                    .mono()
                                                    .text_sm()
                                                    .text_color(sem.diff_add_fg);
                                            }
                                            if let Some(d) = f.deletions.filter(|&n| n > 0) {
                                                ui.text(format!("-{d}"))
                                                    .mono()
                                                    .text_sm()
                                                    .text_color(sem.diff_del_fg);
                                            }
                                        });
                                    }
                                });
                            ui.tooltip(&row_resp, &f.path);

                            if row_resp.clicked() {
                                if selected {
                                    action = Some(DrawerAction::CollapseDiffFile);
                                } else {
                                    action = Some(DrawerAction::SelectDiffFile(f.path.clone()));
                                }
                            }

                            // Inline expanded diff directly under the selected file (matches Verre ChangesPanel)
                            if selected {
                                ui.column()
                                    .w_fill()
                                    .min_w(0)
                                    .mx(4)
                                    .mb(6)
                                    .gap(6)
                                    .p(8)
                                    .bg(sem.code_bg)
                                    .bordered()
                                    .rounded(8)
                                    .children(|ui| {
                                        ui.row().w_fill().min_w(0).gap(4).items_center().children(
                                            |ui| {
                                                ui.text(&f.path)
                                                    .mono()
                                                    .text_sm()
                                                    .muted()
                                                    .truncate()
                                                    .w_fill();
                                                if ui
                                                    .button(t!("drawer-mention-file-tooltip"))
                                                    .icon(IconName::AtSign)
                                                    .icon_only()
                                                    .tooltip(t!("drawer-mention-file-tooltip"))
                                                    .small()
                                                    .ghost()
                                                    .clicked()
                                                {
                                                    action = Some(DrawerAction::MentionFile(
                                                        f.path.clone(),
                                                    ));
                                                }
                                                if ui
                                                    .button(t!("drawer-copy-path-tooltip"))
                                                    .icon(IconName::Copy)
                                                    .icon_only()
                                                    .tooltip(t!("drawer-copy-path-tooltip"))
                                                    .small()
                                                    .ghost()
                                                    .clicked()
                                                {
                                                    ui.copy_text(&f.path);
                                                    ui.toast(t!("drawer-copied-path"));
                                                }
                                                if ui
                                                    .button(t!("drawer-preview-file-tooltip"))
                                                    .icon(IconName::FileText)
                                                    .icon_only()
                                                    .tooltip(t!("drawer-preview-file-tooltip"))
                                                    .small()
                                                    .ghost()
                                                    .clicked()
                                                {
                                                    action = Some(DrawerAction::ReadFile(
                                                        f.path.clone(),
                                                    ));
                                                }
                                            },
                                        );

                                        match &state.git_diff {
                                            None => {
                                                ui.row().py(8).justify_center().children(|ui| {
                                                    ui.spinner().size(14);
                                                });
                                            }
                                            Some(Err(err)) => {
                                                ui.alert(err).danger();
                                            }
                                            Some(Ok(diff)) => {
                                                if diff.binary {
                                                    ui.text(t!("drawer-binary-diff"))
                                                        .text_sm()
                                                        .muted();
                                                } else if let Some(text) = &diff.diff {
                                                    ui.scroll()
                                                        .w_fill()
                                                        .max_h(340)
                                                        .both_axes()
                                                        .children(|ui| {
                                                            render_unified_diff(ui, text);
                                                        });
                                                } else {
                                                    ui.text(t!("drawer-no-diff")).text_sm().muted();
                                                }
                                                if diff.truncated {
                                                    ui.text(t!("drawer-diff-truncated"))
                                                        .text_sm()
                                                        .muted();
                                                }
                                            }
                                        }
                                    });
                            }
                        });
                    }
                }
            }
        });
    });

    action
}

fn render_file_tab(
    ui: &mut Ui<'_>,
    state: &mut DrawerState,
    cwd: Option<&str>,
) -> Option<DrawerAction> {
    let mut action = None;
    let theme = ui.theme();
    let sem = semantics(&theme);

    if cwd.is_none() {
        ui.column()
            .fill()
            .items_center()
            .justify_center()
            .p(20)
            .children(|ui| {
                ui.empty(t!("drawer-no-workspace"))
                    .icon(IconName::FileCode)
                    .description(t!("drawer-no-workspace-file"))
                    .children(|_| {});
            });
        return None;
    }

    ui.row()
        .w_fill()
        .min_w(0)
        .px(12)
        .py(8)
        .gap(6)
        .items_center()
        .children(|ui| {
            let res = ui
                .text_input(&mut state.file_query)
                .placeholder(t!("drawer-file-placeholder"))
                .small()
                .w_fill();
            if (res.submitted() || ui.button(t!("action-open")).small().outline().clicked())
                && !state.file_query.trim().is_empty()
            {
                action = Some(DrawerAction::ReadFile(state.file_query.trim().to_owned()));
            }
        });

    ui.separator();

    match &state.file_preview {
        None => {
            ui.column().fill().p(16).children(|ui| {
                ui.text(t!("drawer-file-empty")).text_sm().muted().w_fill();
            });
        }
        Some(Err(err)) => {
            ui.column().fill().p(12).children(|ui| {
                ui.alert(err).danger();
            });
        }
        Some(Ok(file)) => {
            ui.column()
                .fill()
                .min_w(0)
                .overflow_hidden()
                .children(|ui| {
                    ui.row()
                        .w_fill()
                        .min_w(0)
                        .px(12)
                        .py(8)
                        .gap(6)
                        .items_center()
                        .bg(sem.code_header_bg)
                        .children(|ui| {
                            ui.text(&file.path)
                                .mono()
                                .text_sm()
                                .font_semibold()
                                .truncate()
                                .w_fill();
                            ui.text(format!("{} B", file.size_bytes)).text_sm().muted();
                            if let FilePreviewContent::Text {
                                text,
                                language,
                                truncated,
                            } = &file.content
                            {
                                if let Some(lang) = language {
                                    ui.badge(lang);
                                }
                                if *truncated {
                                    ui.badge(t!("drawer-truncated")).warning();
                                }
                                if ui
                                    .button(t!("action-copy"))
                                    .icon(IconName::Copy)
                                    .icon_only()
                                    .tooltip(t!("action-copy"))
                                    .small()
                                    .ghost()
                                    .clicked()
                                {
                                    ui.copy_text(text);
                                    ui.toast(t!("drawer-copied-file"));
                                }
                            }
                        });
                    ui.separator();

                    match &file.content {
                        FilePreviewContent::Text { text, .. } => {
                            // Use both_axes so wide source lines scroll horizontally instead of stretching the drawer
                            ui.scroll()
                                .fill()
                                .both_axes()
                                .p(12)
                                .bg(sem.code_bg)
                                .children(|ui| {
                                    ui.text(text).mono().text_sm().selectable();
                                });
                        }
                        FilePreviewContent::Image { mime_type, .. } => {
                            ui.scroll().fill().p(12).children(|ui| {
                                if let Some((_, bmp)) = &state.decoded_image {
                                    ui.image(bmp).w(Sizing::Percent(1.0));
                                } else {
                                    ui.text(t!(
                                        "drawer-image-decode-failed",
                                        mime = mime_type.as_str()
                                    ))
                                    .text_sm()
                                    .muted();
                                }
                            });
                        }
                        FilePreviewContent::Pdf {} => {
                            ui.column().fill().p(16).gap(8).children(|ui| {
                                ui.text(t!("drawer-pdf-hint")).text_sm().muted().w_fill();
                                if ui
                                    .button(t!("drawer-download-pdf"))
                                    .icon(IconName::Download)
                                    .primary()
                                    .small()
                                    .clicked()
                                {
                                    action = Some(DrawerAction::SavePdf(file.path.clone()));
                                }
                            });
                        }
                        FilePreviewContent::Directory {} => {
                            ui.column().fill().p(16).children(|ui| {
                                ui.text(t!("drawer-is-dir")).text_sm().muted().w_fill();
                            });
                        }
                        FilePreviewContent::Unsupported { reason } => {
                            ui.column().fill().p(12).children(|ui| {
                                ui.alert(reason);
                            });
                        }
                    }
                });
        }
    }

    action
}

/// Inserts soft line breaks into long unbroken JSON/wire-log lines so every character remains
/// readable inside the right drawer without stretching or clipping past the right edge.
pub(crate) fn wrap_wire_payload(text: &str, max_cols: usize) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / max_cols.max(1));
    for (line_idx, line) in text.split('\n').enumerate() {
        if line_idx > 0 {
            out.push('\n');
        }
        let mut col = 0usize;
        for ch in line.chars() {
            out.push(ch);
            col += 1;
            let break_after = matches!(ch, ',' | ';' | '{' | '[');
            if col >= max_cols || (col >= max_cols.saturating_sub(14) && break_after) {
                out.push('\n');
                col = 0;
            }
        }
    }
    out
}

fn render_raw_tab(
    ui: &mut Ui<'_>,
    state: &mut DrawerState,
    thread_id: Option<&str>,
) -> Option<DrawerAction> {
    let mut action = None;
    let theme = ui.theme();
    let sem = semantics(&theme);

    if thread_id.is_none() {
        ui.column()
            .fill()
            .items_center()
            .justify_center()
            .p(20)
            .children(|ui| {
                ui.empty(t!("drawer-no-thread"))
                    .icon(IconName::Terminal)
                    .description(t!("drawer-no-thread-raw"))
                    .children(|_| {});
            });
        return None;
    }

    let needle = state.raw_filter.trim().to_lowercase();
    let filtered_indices: Vec<usize> = match &state.raw_entries {
        Some(Ok(entries)) => entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                state.raw_direction.is_none_or(|d| d == e.direction)
                    && (needle.is_empty() || e.text.to_lowercase().contains(&needle))
            })
            .map(|(i, _)| i)
            .collect(),
        _ => Vec::new(),
    };

    // Row 1: Search filter + Copy all + Refresh (strictly bounded inside drawer)
    ui.row()
        .w_fill()
        .min_w(0)
        .px(12)
        .pt(8)
        .pb(6)
        .gap(6)
        .items_center()
        .children(|ui| {
            ui.text_input(&mut state.raw_filter)
                .placeholder(t!("drawer-raw-filter"))
                .small()
                .clearable()
                .w_fill();
            if ui
                .button(t!("drawer-raw-copy-all"))
                .icon(IconName::Copy)
                .icon_only()
                .tooltip(t!("drawer-raw-copy-all"))
                .small()
                .ghost()
                .disabled(filtered_indices.is_empty())
                .clicked()
            {
                if let Some(Ok(entries)) = &state.raw_entries {
                    let dump: Vec<String> = filtered_indices
                        .iter()
                        .filter_map(|&idx| serde_json::to_string(&entries[idx]).ok())
                        .collect();
                    ui.copy_text(dump.join("\n"));
                    ui.toast(t!("drawer-raw-copied-all"));
                }
            }
            if ui
                .button(t!("action-refresh"))
                .icon(IconName::Refresh)
                .icon_only()
                .tooltip(t!("drawer-refresh-raw-tooltip"))
                .small()
                .ghost()
                .clicked()
            {
                action = Some(DrawerAction::RefreshRaw);
            }
        });

    // Row 2: Direction filter pills + entry count (matching native Verre RawLogPanel)
    ui.row()
        .w_fill()
        .min_w(0)
        .overflow_hidden()
        .px(12)
        .pb(8)
        .gap(3)
        .items_center()
        .children(|ui| {
            let filters: [(Option<RawDirection>, String); 5] = [
                (None, t!("drawer-raw-all").to_string()),
                (Some(RawDirection::Spawn), "SPAWN".into()),
                (Some(RawDirection::Sent), "SENT".into()),
                (Some(RawDirection::Received), "RECV".into()),
                (Some(RawDirection::Stderr), "STDERR".into()),
            ];
            for (dir_opt, label) in filters {
                let active = state.raw_direction == dir_opt;
                let bg = if active {
                    theme.muted
                } else {
                    Color::hex(0).alpha(0.0)
                };
                let fg = if active {
                    theme.foreground
                } else {
                    theme.muted_foreground
                };
                let (_, chip_resp) = ui
                    .row()
                    .h(24)
                    .px(7)
                    .rounded(6)
                    .bg(bg)
                    .items_center()
                    .hover(|s| s.bg(theme.muted))
                    .children_with_response(|ui| {
                        ui.text(label).text_sm().font_medium().text_color(fg);
                    });
                if chip_resp.clicked() {
                    state.raw_direction = dir_opt;
                }
            }
            ui.spacer();
            ui.text(t!("drawer-raw-entries", count = filtered_indices.len()))
                .text_sm()
                .muted();
        });

    ui.separator();

    ui.scroll()
        .fill()
        .min_w(0)
        .p(10)
        .children(|ui| match &state.raw_entries {
            None => {
                ui.row().p(8).gap(8).items_center().children(|ui| {
                    ui.spinner().size(14);
                    ui.text(t!("drawer-loading-raw")).text_sm().muted();
                });
            }
            Some(Err(err)) => {
                ui.alert(err).danger();
            }
            Some(Ok(entries)) if entries.is_empty() => {
                ui.text(t!("drawer-raw-empty"))
                    .text_sm()
                    .muted()
                    .w_fill()
                    .m(8);
            }
            Some(Ok(entries)) => {
                ui.column().w_fill().min_w(0).gap(6).children(|ui| {
                    for (pos, &idx) in filtered_indices.iter().take(250).enumerate() {
                        let entry = &entries[idx];
                        ui.key(pos, |ui| {
                            let (dir_label, dir_bg, dir_fg) = match entry.direction {
                                RawDirection::Spawn => {
                                    ("SPAWN", theme.border.alpha(0.5), theme.foreground)
                                }
                                RawDirection::Sent => {
                                    ("SENT", theme.accent.alpha(0.14), theme.accent)
                                }
                                RawDirection::Received => {
                                    ("RECV", sem.diff_add_bg, sem.diff_add_fg)
                                }
                                RawDirection::Stderr => {
                                    ("STDERR", theme.warning.alpha(0.16), sem.warning_fg)
                                }
                            };
                            let wrapped = wrap_wire_payload(&entry.text, 50);
                            ui.column()
                                .w_fill()
                                .min_w(0)
                                .p(8)
                                .gap(6)
                                .bg(theme.muted)
                                .rounded(8)
                                .children(|ui| {
                                    ui.row().w_fill().min_w(0).gap(6).items_center().children(
                                        |ui| {
                                            ui.row().px(6).py(2).rounded(4).bg(dir_bg).children(
                                                |ui| {
                                                    ui.text(dir_label)
                                                        .mono()
                                                        .text_sm()
                                                        .font_semibold()
                                                        .text_color(dir_fg);
                                                },
                                            );
                                            ui.text(format_clock_time(entry.ts))
                                                .mono()
                                                .text_sm()
                                                .muted();
                                            ui.spacer();
                                            if ui
                                                .button(t!("action-copy"))
                                                .icon(IconName::Copy)
                                                .icon_only()
                                                .tooltip(t!("action-copy"))
                                                .small()
                                                .ghost()
                                                .clicked()
                                            {
                                                ui.copy_text(&entry.text);
                                                ui.toast(t!("drawer-raw-copied-entry"));
                                            }
                                        },
                                    );
                                    ui.text(wrapped).mono().text_sm().selectable().w_fill();
                                });
                        });
                    }
                });
            }
        });

    action
}

fn render_side_tab(
    ui: &mut Ui<'_>,
    state: &mut DrawerState,
    thread_id: Option<&str>,
    can_side_question: bool,
    side_question_history: bool,
    persisted_answers: &[SideAnswer],
) -> Option<DrawerAction> {
    let mut action = None;
    let theme = ui.theme();
    let sem = semantics(&theme);

    let Some(tid) = thread_id else {
        ui.column()
            .fill()
            .items_center()
            .justify_center()
            .p(20)
            .children(|ui| {
                ui.empty(t!("drawer-no-thread"))
                    .icon(IconName::MessageCircle)
                    .description(t!("side-empty"))
                    .children(|_| {});
            });
        return None;
    };

    let local_entries = state.side_questions.get(tid).cloned().unwrap_or_default();
    let pending = local_entries
        .iter()
        .any(|e| e.answer.is_none() && e.error.is_none());
    let has_any = !persisted_answers.is_empty() || !local_entries.is_empty();

    ui.row()
        .w_fill()
        .min_w(0)
        .px(12)
        .py(8)
        .gap(8)
        .items_center()
        .children(|ui| {
            ui.icon(IconName::MessageCircle)
                .size(14)
                .text_color(theme.muted_foreground);
            ui.text(t!("side-title"))
                .font_medium()
                .text_sm()
                .truncate()
                .w_fill();
            if has_any
                && ui
                    .button(t!("side-clear"))
                    .icon(IconName::Trash)
                    .icon_only()
                    .tooltip(t!("side-clear"))
                    .small()
                    .ghost()
                    .disabled(pending)
                    .clicked()
            {
                action = Some(DrawerAction::ClearSideQuestions(tid.to_owned()));
            }
        });

    ui.separator();

    ui.scroll()
        .fill()
        .min_w(0)
        .stick_to_end()
        .p(12)
        .children(|ui| {
            if !has_any {
                ui.column()
                    .w_fill()
                    .py(32)
                    .px(12)
                    .items_center()
                    .justify_center()
                    .gap(8)
                    .children(|ui| {
                        ui.text(if can_side_question {
                            t!("side-empty").to_string()
                        } else {
                            t!("side-unsupported").to_string()
                        })
                        .text_sm()
                        .muted()
                        .w_fill();
                        if can_side_question && !side_question_history {
                            ui.text(t!("side-separate")).text_sm().muted().w_fill();
                        }
                    });
            } else {
                ui.column().w_fill().min_w(0).gap(14).children(|ui| {
                    if !side_question_history {
                        ui.text(t!("side-separate")).text_sm().muted().w_fill();
                    }
                    for entry in persisted_answers {
                        ui.key(("persisted", &entry.id), |ui| {
                            ui.column().w_fill().min_w(0).gap(8).children(|ui| {
                                ui.row().w_fill().min_w(0).children(|ui| {
                                    ui.spacer();
                                    ui.column()
                                        .max_w(280)
                                        .px(12)
                                        .py(8)
                                        .bg(sem.user_bubble_bg)
                                        .rounded(14)
                                        .children(|ui| {
                                            ui.text(&entry.question)
                                                .text_sm()
                                                .text_color(sem.user_bubble_fg)
                                                .w_fill()
                                                .selectable();
                                        });
                                });
                                ui.column().w_fill().min_w(0).children(|ui| {
                                    render_markdown(ui, &entry.answer);
                                });
                            });
                        });
                    }
                    for entry in &local_entries {
                        // Skip local settled entries already mirrored into persisted_answers.
                        if entry.error.is_none()
                            && entry.answer.is_some()
                            && persisted_answers
                                .iter()
                                .any(|p| p.question == entry.question)
                        {
                            continue;
                        }
                        ui.key(("local", entry.id), |ui| {
                            ui.column().w_fill().min_w(0).gap(8).children(|ui| {
                                ui.row().w_fill().min_w(0).children(|ui| {
                                    ui.spacer();
                                    ui.column()
                                        .max_w(280)
                                        .px(12)
                                        .py(8)
                                        .bg(sem.user_bubble_bg)
                                        .rounded(14)
                                        .children(|ui| {
                                            ui.text(&entry.question)
                                                .text_sm()
                                                .text_color(sem.user_bubble_fg)
                                                .w_fill()
                                                .selectable();
                                        });
                                });

                                if let Some(answer) = &entry.answer {
                                    ui.column().w_fill().min_w(0).children(|ui| {
                                        render_markdown(ui, answer);
                                    });
                                } else if let Some(err) = &entry.error {
                                    ui.alert(err).danger();
                                } else {
                                    ui.row().gap(6).items_center().children(|ui| {
                                        ui.spinner().size(13);
                                        ui.text(t!("status-streaming")).text_sm().muted();
                                    });
                                }
                            });
                        });
                    }
                });
            }
        });

    ui.separator();

    let draft = state.side_drafts.entry(tid.to_owned()).or_default();
    let can_ask = can_side_question && !pending && !draft.trim().is_empty();
    let mut trigger_ask = false;

    ui.row()
        .w_fill()
        .min_w(0)
        .p(10)
        .gap(6)
        .items_center()
        .children(|ui| {
            let placeholder = t!("side-placeholder").to_string();
            let input = ui
                .text_input(draft)
                .placeholder(&placeholder)
                .small()
                .disabled(!can_side_question)
                .w_fill();
            if input.submitted() && can_ask {
                trigger_ask = true;
            }
            if ui
                .button(t!("side-ask"))
                .icon(IconName::ArrowUp)
                .icon_only()
                .tooltip(t!("side-ask"))
                .small()
                .primary()
                .disabled(!can_ask)
                .clicked()
            {
                trigger_ask = true;
            }
        });

    if trigger_ask {
        let question = draft.trim().to_owned();
        draft.clear();
        if !question.is_empty() {
            action = Some(DrawerAction::AskSideQuestion {
                thread_id: tid.to_owned(),
                question,
            });
        }
    }

    action
}
