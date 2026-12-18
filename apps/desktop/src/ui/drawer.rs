use base64::Engine;
use cpui::{t, Bitmap, IconName, Sizing, Ui};
use verre_proto::{
    rpc::{FilePreviewContent, GitDiffResult, GitStatusResult, WorkspaceFileResult},
    RawDirection, RawEntry,
};

use crate::markdown::render_unified_diff;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerTab {
    Git,
    File,
    Raw,
}

#[derive(Default)]
pub struct DrawerState {
    pub open: bool,
    pub tab: Option<DrawerTab>,
    pub git_cwd: Option<String>,
    pub git_status: Option<Result<GitStatusResult, String>>,
    pub selected_diff_path: Option<String>,
    pub git_diff: Option<Result<GitDiffResult, String>>,
    pub file_query: String,
    pub file_preview: Option<Result<WorkspaceFileResult, String>>,
    pub decoded_image: Option<(String, Bitmap)>,
    pub raw_thread_id: Option<String>,
    pub raw_entries: Option<Result<Vec<RawEntry>, String>>,
    pub raw_filter: String,
}

impl DrawerState {
    pub fn active_tab(&self) -> DrawerTab {
        self.tab.unwrap_or(DrawerTab::Git)
    }

    pub fn open_tab(&mut self, tab: DrawerTab) {
        self.open = true;
        self.tab = Some(tab);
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
    ReadFile(String),
    SavePdf(String),
    RefreshRaw,
}

pub fn show_drawer(
    ui: &mut Ui<'_>,
    state: &mut DrawerState,
    cwd: Option<&str>,
    thread_id: Option<&str>,
) -> Option<DrawerAction> {
    let mut action = None;
    let theme = ui.theme();

    ui.column().fill().bg(theme.surface).children(|ui| {
        ui.row()
            .w_fill()
            .px(12)
            .py(8)
            .gap(6)
            .items_center()
            .children(|ui| {
                let mut tab = state.active_tab();
                let tabs = [
                    (DrawerTab::Git, t!("drawer-tab-git").to_string()),
                    (DrawerTab::File, t!("drawer-tab-file").to_string()),
                    (DrawerTab::Raw, t!("drawer-tab-raw").to_string()),
                ];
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
        }
    });

    action
}

fn render_git_tab(
    ui: &mut Ui<'_>,
    state: &mut DrawerState,
    cwd: Option<&str>,
) -> Option<DrawerAction> {
    let mut action = None;
    let Some(cwd) = cwd else {
        ui.empty(t!("drawer-no-workspace"))
            .icon(IconName::GitBranch)
            .description(t!("drawer-no-workspace-git"))
            .children(|_| {});
        return None;
    };

    ui.row()
        .w_fill()
        .px(12)
        .py(8)
        .gap(8)
        .items_center()
        .children(|ui| {
            ui.icon(IconName::GitBranch).size(14);
            let branch = state
                .git_status
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .and_then(|s| s.branch.as_deref())
                .unwrap_or("Git");
            ui.text(branch).font_medium().truncate().w_fill();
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

    ui.scroll().fill().p(12).children(|ui| {
        ui.column()
            .w_fill()
            .gap(10)
            .children(|ui| match &state.git_status {
                None => {
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.spinner().size(14);
                        ui.text(t!("drawer-loading-git", cwd = cwd))
                            .text_sm()
                            .muted();
                    });
                }
                Some(Err(err)) => {
                    ui.alert(err).danger();
                }
                Some(Ok(status)) if !status.is_repo => {
                    ui.text(t!("drawer-not-git")).text_sm().muted();
                }
                Some(Ok(status)) if status.files.is_empty() => {
                    ui.text(t!("drawer-git-clean")).text_sm().muted();
                }
                Some(Ok(status)) => {
                    ui.column().w_fill().gap(4).children(|ui| {
                        for f in &status.files {
                            ui.key(&f.path, |ui| {
                                let selected =
                                    state.selected_diff_path.as_deref() == Some(f.path.as_str());
                                let stats = match (f.additions, f.deletions) {
                                    (Some(a), Some(d)) => format!(" +{a} -{d}"),
                                    _ => String::new(),
                                };
                                let label = format!("[{}] {}{}", f.status, f.path, stats);
                                let btn = ui.button(label).small().w_fill();
                                let btn = if selected { btn.primary() } else { btn.ghost() };
                                if btn.clicked() {
                                    action = Some(DrawerAction::SelectDiffFile(f.path.clone()));
                                }
                            });
                        }
                    });

                    if let Some(diff_res) = &state.git_diff {
                        ui.separator();
                        match diff_res {
                            Err(err) => {
                                ui.alert(err).danger();
                            }
                            Ok(diff) => {
                                ui.row().w_fill().items_center().gap(6).children(|ui| {
                                    ui.text(&diff.path)
                                        .mono()
                                        .text_sm()
                                        .font_semibold()
                                        .w_fill();
                                    if ui
                                        .button(t!("drawer-preview-file"))
                                        .icon(IconName::FileText)
                                        .small()
                                        .ghost()
                                        .clicked()
                                    {
                                        action = Some(DrawerAction::ReadFile(diff.path.clone()));
                                    }
                                });
                                if diff.binary {
                                    ui.text(t!("drawer-binary-diff")).text_sm().muted();
                                } else if let Some(text) = &diff.diff {
                                    render_unified_diff(ui, text);
                                } else {
                                    ui.text(t!("drawer-no-diff")).text_sm().muted();
                                }
                                if diff.truncated {
                                    ui.text(t!("drawer-diff-truncated")).text_sm().muted();
                                }
                            }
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
    if cwd.is_none() {
        ui.empty(t!("drawer-no-workspace"))
            .icon(IconName::FileCode)
            .description(t!("drawer-no-workspace-file"))
            .children(|_| {});
        return None;
    }

    ui.row()
        .w_fill()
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

    ui.scroll()
        .fill()
        .p(12)
        .children(|ui| match &state.file_preview {
            None => {
                ui.text(t!("drawer-file-empty")).text_sm().muted().w_fill();
            }
            Some(Err(err)) => {
                ui.alert(err).danger();
            }
            Some(Ok(file)) => {
                ui.column().w_fill().gap(8).children(|ui| {
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        ui.text(&file.path)
                            .mono()
                            .text_sm()
                            .font_semibold()
                            .w_fill();
                        ui.text(format!("{} B", file.size_bytes)).text_sm().muted();
                    });

                    match &file.content {
                        FilePreviewContent::Text {
                            text,
                            language,
                            truncated,
                        } => {
                            ui.row().w_fill().items_center().gap(6).children(|ui| {
                                if let Some(lang) = language {
                                    ui.badge(lang);
                                }
                                if *truncated {
                                    ui.badge(t!("drawer-truncated")).warning();
                                }
                                ui.spacer();
                                if ui
                                    .button(t!("action-copy"))
                                    .icon(IconName::Copy)
                                    .small()
                                    .ghost()
                                    .clicked()
                                {
                                    ui.copy_text(text);
                                    ui.toast(t!("drawer-copied-file"));
                                }
                            });
                            ui.text(text).mono().text_sm().selectable().w_fill();
                        }
                        FilePreviewContent::Image { mime_type, .. } => {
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
                        }
                        FilePreviewContent::Pdf {} => {
                            ui.column().w_fill().gap(8).children(|ui| {
                                ui.text(t!("drawer-pdf-hint")).text_sm().muted();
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
                            ui.text(t!("drawer-is-dir")).text_sm().muted();
                        }
                        FilePreviewContent::Unsupported { reason } => {
                            ui.alert(reason);
                        }
                    }
                });
            }
        });

    action
}

fn render_raw_tab(
    ui: &mut Ui<'_>,
    state: &mut DrawerState,
    thread_id: Option<&str>,
) -> Option<DrawerAction> {
    let mut action = None;
    if thread_id.is_none() {
        ui.empty(t!("drawer-no-thread"))
            .icon(IconName::Terminal)
            .description(t!("drawer-no-thread-raw"))
            .children(|_| {});
        return None;
    }

    ui.row()
        .w_fill()
        .px(12)
        .py(8)
        .gap(6)
        .items_center()
        .children(|ui| {
            ui.text_input(&mut state.raw_filter)
                .placeholder(t!("drawer-raw-filter"))
                .small()
                .clearable()
                .w_fill();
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

    ui.separator();

    ui.scroll()
        .fill()
        .p(12)
        .children(|ui| match &state.raw_entries {
            None => {
                ui.row().gap(8).items_center().children(|ui| {
                    ui.spinner().size(14);
                    ui.text(t!("drawer-loading-raw")).text_sm().muted();
                });
            }
            Some(Err(err)) => {
                ui.alert(err).danger();
            }
            Some(Ok(entries)) if entries.is_empty() => {
                ui.text(t!("drawer-raw-empty")).text_sm().muted();
            }
            Some(Ok(entries)) => {
                let needle = state.raw_filter.trim().to_lowercase();
                let theme = ui.theme();
                ui.column().w_fill().gap(6).children(|ui| {
                    for (idx, entry) in entries
                        .iter()
                        .filter(|e| needle.is_empty() || e.text.to_lowercase().contains(&needle))
                        .take(250)
                        .enumerate()
                    {
                        ui.key(idx, |ui| {
                            let dir_label = match entry.direction {
                                RawDirection::Spawn => "SPAWN",
                                RawDirection::Sent => "SENT",
                                RawDirection::Received => "RECV",
                                RawDirection::Stderr => "STDERR",
                            };
                            ui.column()
                                .w_fill()
                                .p(8)
                                .gap(4)
                                .bg(theme.muted)
                                .rounded_sm()
                                .children(|ui| {
                                    ui.text(dir_label).mono().text_sm().font_semibold().muted();
                                    ui.text(&entry.text).mono().text_sm().selectable().w_fill();
                                });
                        });
                    }
                });
            }
        });

    action
}
