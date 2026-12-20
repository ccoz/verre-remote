use cpui::{t, IconName, Ui};
use verre_proto::rpc::FsListResult;

pub const FOLDER_BROWSER_DIALOG_KEY: &str = "folder-browser-dialog";

/// Tracks where the user initiated the folder browser so the app knows what to do
/// once `projects.add` succeeds (matching Verre's `Sidebar` vs `NewThread` flows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FolderBrowserTarget {
    /// Opened from the sidebar `+` ("Add project") button: expand the project and navigate
    /// to New Thread with it selected.
    #[default]
    Sidebar,
    /// Opened from `ProjectPicker`'s "Add folder…" button on the New Thread screen: select the
    /// newly added project as the new conversation's workspace and refresh agent options.
    NewThread,
    /// Opened from Settings -> Host Projects: add the project and stay in Settings.
    Settings,
}

#[derive(Debug, Default)]
pub struct FolderBrowserState {
    pub target: FolderBrowserTarget,
    pub loading: bool,
    pub adding: bool,
    pub request_id: u64,
    pub typed_path: String,
    pub listing: Option<Result<FsListResult, String>>,
    pub error: Option<String>,
}

impl FolderBrowserState {
    pub fn begin_open(&mut self, target: FolderBrowserTarget) -> u64 {
        self.request_id = self.request_id.wrapping_add(1).max(1);
        self.target = target;
        self.loading = true;
        self.adding = false;
        self.typed_path.clear();
        self.listing = None;
        self.error = None;
        self.request_id
    }

    pub fn begin_navigate(&mut self, path: Option<&str>) -> u64 {
        self.request_id = self.request_id.wrapping_add(1).max(1);
        self.loading = true;
        self.error = None;
        if let Some(p) = path {
            self.typed_path = p.to_owned();
        }
        self.request_id
    }

    pub fn apply_listing(&mut self, request_id: u64, result: Result<FsListResult, String>) {
        if request_id != self.request_id {
            return;
        }
        self.loading = false;
        if let Ok(ref listing) = result {
            self.typed_path = listing.path.clone();
        }
        self.listing = Some(result);
    }

    pub fn current_listing(&self) -> Option<&FsListResult> {
        self.listing.as_ref().and_then(|r| r.as_ref().ok())
    }
}

pub enum FolderBrowserAction {
    /// Request `fs.list` for a host path (`None` = host home dir; `Some("")` = Windows drive roots).
    Navigate(Option<String>),
    /// Add the chosen host folder via `projects.add`.
    Choose(String),
    Cancel,
}

/// Native CPUI replica of Verre's `FolderBrowser.tsx` modal dialog:
/// - Title: "选择文件夹" / "Select folder"
/// - Path bar: `[↑ Up]` button + editable monospace host path input (Enter navigates via `fs.list`)
/// - Scrollable host directory listing (`h=320`) with HardDrive / Folder / File icons & chevrons
/// - Footer: `[Cancel]` + `[Select folder]`
pub fn show_folder_browser(
    ui: &mut Ui<'_>,
    state: &mut FolderBrowserState,
    can_manage_host: bool,
) -> Option<FolderBrowserAction> {
    let mut action = None;
    let theme = ui.theme();

    ui.dialog(FOLDER_BROWSER_DIALOG_KEY)
        .title(t!("folder-title"))
        .children(|ui| {
            let listing_ok = state.current_listing().cloned();
            let at_roots = listing_ok.as_ref().is_some_and(|l| l.path.is_empty());
            let parent_path = listing_ok.as_ref().and_then(|l| l.parent.clone());

            ui.column().w_fill().gap(12).children(|ui| {
                if !can_manage_host {
                    ui.alert(t!("settings-manage-host-hint")).warning();
                }

                // Top path bar: [↑] [monospace path input]
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    if ui
                        .button(t!("folder-up"))
                        .icon(IconName::ArrowUp)
                        .icon_only()
                        .tooltip(t!("folder-up"))
                        .small()
                        .outline()
                        .disabled(!can_manage_host || state.loading || parent_path.is_none())
                        .clicked()
                    {
                        if let Some(parent) = parent_path.clone() {
                            action = Some(FolderBrowserAction::Navigate(Some(parent)));
                        }
                    }

                    let input_resp = ui
                        .text_input(&mut state.typed_path)
                        .placeholder(t!("folder-drives"))
                        .aria_label(t!("folder-path"))
                        .small()
                        .w_fill()
                        .disabled(!can_manage_host || state.adding)
                        .response();
                    if input_resp.submitted() && can_manage_host && !state.adding {
                        let trimmed = state.typed_path.trim().to_owned();
                        action = Some(FolderBrowserAction::Navigate(Some(trimmed)));
                    }
                });

                if let Some(err) = &state.error {
                    ui.alert(err).danger();
                }

                // Scrollable host folder list matching Verre's h-80 rounded-lg border container
                ui.column()
                    .w_fill()
                    .h(320)
                    .p(4)
                    .bg(theme.background)
                    .border(1.0, theme.border)
                    .rounded(8)
                    .children(|ui| {
                        if !can_manage_host {
                            ui.column()
                                .fill()
                                .items_center()
                                .justify_center()
                                .p(16)
                                .children(|ui| {
                                    ui.text(t!("remote-add-folder-local"))
                                        .text_sm()
                                        .muted()
                                        .w_fill();
                                });
                        } else if state.loading {
                            ui.column()
                                .fill()
                                .items_center()
                                .justify_center()
                                .children(|ui| {
                                    ui.spinner().size(18);
                                });
                        } else if let Some(Err(err)) = state.listing.as_ref().cloned() {
                            ui.column()
                                .fill()
                                .items_center()
                                .justify_center()
                                .p(16)
                                .gap(10)
                                .children(|ui| {
                                    ui.alert(&err).danger();
                                    if ui
                                        .button(t!("action-retry"))
                                        .icon(IconName::Refresh)
                                        .small()
                                        .outline()
                                        .clicked()
                                    {
                                        let retry_path = {
                                            let trimmed = state.typed_path.trim();
                                            if trimmed.is_empty() {
                                                None
                                            } else {
                                                Some(trimmed.to_owned())
                                            }
                                        };
                                        action = Some(FolderBrowserAction::Navigate(retry_path));
                                    }
                                });
                        } else if let Some(listing) = listing_ok.as_ref() {
                            if listing.entries.is_empty() {
                                ui.column()
                                    .fill()
                                    .items_center()
                                    .justify_center()
                                    .children(|ui| {
                                        ui.text(t!("folder-empty")).text_sm().muted();
                                    });
                            } else {
                                ui.scroll().fill().children(|ui| {
                                    ui.column().w_fill().gap(1).children(|ui| {
                                        for entry in &listing.entries {
                                            ui.key(&entry.path, |ui| {
                                                let icon = if at_roots {
                                                    IconName::HardDrive
                                                } else if entry.is_dir {
                                                    IconName::Folder
                                                } else {
                                                    IconName::File
                                                };
                                                let icon_color = if entry.is_dir {
                                                    theme.muted_foreground
                                                } else {
                                                    theme.muted_foreground.alpha(0.55)
                                                };
                                                let text_color = if entry.is_dir {
                                                    theme.foreground
                                                } else {
                                                    theme.muted_foreground.alpha(0.68)
                                                };
                                                let row_builder = ui
                                                    .row()
                                                    .w_fill()
                                                    .h(32)
                                                    .px(8)
                                                    .gap(8)
                                                    .items_center()
                                                    .rounded(6);
                                                let (_, resp) = if entry.is_dir {
                                                    row_builder
                                                        .hover(|s| s.bg(theme.muted))
                                                        .children_with_response(|ui| {
                                                            ui.icon(icon)
                                                                .size(15)
                                                                .text_color(icon_color);
                                                            ui.text(&entry.name)
                                                                .text_sm()
                                                                .text_color(text_color)
                                                                .truncate()
                                                                .w_fill();
                                                            ui.icon(IconName::ChevronRight)
                                                                .size(13)
                                                                .text_color(
                                                                    theme
                                                                        .muted_foreground
                                                                        .alpha(0.68),
                                                                );
                                                        })
                                                } else {
                                                    row_builder.children_with_response(|ui| {
                                                        ui.icon(icon)
                                                            .size(15)
                                                            .text_color(icon_color);
                                                        ui.text(&entry.name)
                                                            .text_sm()
                                                            .text_color(text_color)
                                                            .truncate()
                                                            .w_fill();
                                                    })
                                                };
                                                if entry.is_dir && resp.clicked() && !state.adding {
                                                    action = Some(FolderBrowserAction::Navigate(
                                                        Some(entry.path.clone()),
                                                    ));
                                                }
                                            });
                                        }
                                    });
                                });
                            }
                        } else {
                            ui.column()
                                .fill()
                                .items_center()
                                .justify_center()
                                .children(|ui| {
                                    ui.spinner().size(18);
                                });
                        }
                    });

                // Footer action bar matching Verre's FolderBrowser bottom bar
                ui.separator();
                let chosen_path = {
                    let typed = state.typed_path.trim();
                    if !typed.is_empty() {
                        Some(typed.to_owned())
                    } else {
                        listing_ok
                            .as_ref()
                            .map(|l| l.path.as_str())
                            .filter(|p| !p.is_empty())
                            .map(ToOwned::to_owned)
                    }
                };
                let can_choose = can_manage_host
                    && !state.loading
                    && !state.adding
                    && chosen_path.is_some()
                    && !(at_roots && state.typed_path.trim().is_empty());

                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.spacer();
                    if ui
                        .button(t!("action-cancel"))
                        .ghost()
                        .disabled(state.adding)
                        .clicked()
                    {
                        action = Some(FolderBrowserAction::Cancel);
                    }
                    let choose_label = if state.adding {
                        t!("action-loading").to_string()
                    } else {
                        t!("folder-choose").to_string()
                    };
                    if ui
                        .button(&choose_label)
                        .primary()
                        .disabled(!can_choose)
                        .clicked()
                    {
                        if let Some(path) = chosen_path {
                            action = Some(FolderBrowserAction::Choose(path));
                        }
                    }
                });
            });
        });

    action
}
