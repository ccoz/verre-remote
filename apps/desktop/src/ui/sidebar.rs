use std::collections::{HashMap, HashSet};

use cpui::{t, IconName, Side, Ui};
use verre_client::ConnectionState;
use verre_proto::{rpc::SearchHit, AgentInfo, Project, ThreadStatus, ThreadSummary};

use crate::{
    hosts::{now_ms, HostProfile},
    theme::semantics,
    ui::{
        composer::{format_snapshot_age, render_rate_limit_detail_row},
        draw_agent_badge, draw_verre_mark, format_relative_time, is_quick_chat, normalize_path,
    },
};

pub enum SidebarAction {
    CollapseSidebar,
    OpenHostsDialog,
    OpenSettingsDialog,
    SwitchHost(String),
    Reconnect,
    Refresh,
    NewThread(Option<String>),
    SelectThread(String),
    SearchSubmit(String),
    SearchClear,
    ToggleShowArchived,
    ToggleProjectCollapsed(String),
    TogglePinThread(String, bool),
    ToggleArchiveThread(String, bool),
    ToggleUnreadThread(String, bool),
    AttachThread(String),
    CopyThreadMarkdown(String),
    DeleteThread(Box<ThreadSummary>),
    TogglePinProject(String, bool),
    ArchiveProjectThreads(String),
    AddProject,
}

pub struct SidebarView<'a> {
    pub hosts: &'a [HostProfile],
    pub active_host: Option<&'a HostProfile>,
    pub connection: &'a ConnectionState,
    pub can_manage_host: bool,
    pub agents: &'a [AgentInfo],
    pub projects: &'a [Project],
    pub quick_chat_dirs: &'a [String],
    pub collapsed_projects: &'a HashSet<String>,
    pub threads: &'a [ThreadSummary],
    pub unread_threads: &'a HashSet<String>,
    pub attaching_threads: &'a HashSet<String>,
    pub active_thread_id: Option<&'a str>,
    pub search_open: &'a mut bool,
    pub search_query: &'a mut String,
    pub search_hits: Option<&'a [SearchHit]>,
    pub show_archived: bool,
}

pub fn show_sidebar(ui: &mut Ui<'_>, view: SidebarView<'_>) -> Option<SidebarAction> {
    let mut action = None;
    let theme = ui.theme();
    let sem = semantics(&theme);
    let now = now_ms();
    let insets = ui.title_bar_insets();
    let connected = matches!(view.connection, ConnectionState::Connected { .. });

    ui.column().fill().bg(sem.sidebar_bg).children(|ui| {
        // 48px integrated top bar matching Verre desktop
        let bar_h = insets.height.max(46.0);
        ui.row()
            .w_fill()
            .h(bar_h)
            .pl(if insets.left > 0.0 {
                insets.left + 8.0
            } else {
                14.0
            })
            .pr(10)
            .gap(8)
            .items_center()
            .drag_window()
            .children(|ui| {
                draw_verre_mark(ui, 16.0);
                ui.text("Verre").font_semibold();
                ui.spacer();
                if ui
                    .button(t!("sidebar-collapse-tooltip"))
                    .icon(IconName::Sidebar)
                    .icon_only()
                    .tooltip(t!("sidebar-collapse-tooltip"))
                    .small()
                    .ghost()
                    .clicked()
                {
                    action = Some(SidebarAction::CollapseSidebar);
                }
            });

        // Search + New chat action row (matches Verre's calm search/compose row)
        ui.row()
            .w_fill()
            .px(10)
            .pb(6)
            .gap(4)
            .items_center()
            .children(|ui| {
                if *view.search_open || !view.search_query.is_empty() {
                    let res = ui
                        .text_input(view.search_query)
                        .placeholder(t!("sidebar-search-placeholder"))
                        .icon(IconName::Search)
                        .small()
                        .clearable()
                        .autofocus()
                        .w_fill()
                        .response();
                    if res.submitted() {
                        let q = view.search_query.trim().to_owned();
                        if q.is_empty() {
                            *view.search_open = false;
                            action = Some(SidebarAction::SearchClear);
                        } else {
                            action = Some(SidebarAction::SearchSubmit(q));
                        }
                    } else if res.changed() && view.search_query.trim().is_empty() {
                        action = Some(SidebarAction::SearchClear);
                    }
                    if ui
                        .button(t!("action-close"))
                        .icon(IconName::Close)
                        .icon_only()
                        .tooltip(t!("action-close"))
                        .small()
                        .ghost()
                        .clicked()
                    {
                        *view.search_open = false;
                        action = Some(SidebarAction::SearchClear);
                    }
                } else {
                    let (_, resp) = ui
                        .row()
                        .w_fill()
                        .px(8)
                        .py(6)
                        .gap(8)
                        .items_center()
                        .rounded_md()
                        .hover(|s| s.bg(sem.sidebar_row_hover))
                        .children_with_response(|ui| {
                            ui.icon(IconName::Search)
                                .size(14)
                                .text_color(theme.muted_foreground);
                            ui.text(t!("sidebar-search")).muted();
                        });
                    if resp.clicked() {
                        *view.search_open = true;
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
                        action = Some(SidebarAction::NewThread(None));
                    }
                }
            });

        // Main scrollable Projects + Quick Chats area
        ui.scroll().fill().px(8).py(4).children(|ui| {
            // Search results mode
            if let Some(hits) = view.search_hits {
                ui.row().w_fill().px(6).pb(6).items_center().children(|ui| {
                    ui.text(t!("sidebar-search-results", count = hits.len()))
                        .text_sm()
                        .muted();
                    ui.spacer();
                    if ui.button(t!("action-clear")).small().ghost().clicked() {
                        *view.search_open = false;
                        action = Some(SidebarAction::SearchClear);
                    }
                });
                if hits.is_empty() {
                    ui.text(t!("sidebar-no-matches")).text_sm().muted().m(8);
                } else {
                    for hit in hits {
                        ui.key(&hit.thread.id, |ui| {
                            if let Some(a) = render_thread_row(
                                ui,
                                &hit.thread,
                                view.active_thread_id == Some(hit.thread.id.as_str()),
                                view.unread_threads.contains(&hit.thread.id),
                                view.attaching_threads.contains(&hit.thread.id),
                                now,
                                Some(&strip_mark_tags(&hit.snippet)),
                                view.agents,
                                view.can_manage_host,
                            ) {
                                action = Some(a);
                            }
                        });
                    }
                }
                return;
            }

            if view.active_host.is_none() {
                ui.column().w_fill().p(12).gap(6).children(|ui| {
                    ui.text(t!("sidebar-empty-no-host"))
                        .text_sm()
                        .muted()
                        .w_fill();
                });
                return;
            }

            let hidden_keys: HashSet<String> = view
                .projects
                .iter()
                .filter(|p| p.hidden)
                .map(|p| normalize_path(&p.path))
                .collect();

            let mut visible_projects: Vec<&Project> = view
                .projects
                .iter()
                .filter(|p| !p.hidden && !is_quick_chat(Some(&p.path), view.quick_chat_dirs))
                .collect();
            visible_projects.sort_by_key(|a| std::cmp::Reverse(a.pinned));

            let project_key_set: HashSet<String> = visible_projects
                .iter()
                .map(|p| normalize_path(&p.path))
                .collect();

            let root_threads: Vec<&ThreadSummary> = view
                .threads
                .iter()
                .filter(|t| !t.internal && t.parent.is_none())
                .filter(|t| view.show_archived || !t.archived)
                .filter(|t| {
                    t.cwd
                        .as_deref()
                        .is_none_or(|c| !hidden_keys.contains(&normalize_path(c)))
                })
                .collect();

            let archived_count = view
                .threads
                .iter()
                .filter(|t| !t.internal && t.parent.is_none() && t.archived)
                .count();

            // Partition threads into project groups vs quick chats
            let mut by_project: HashMap<String, Vec<&ThreadSummary>> = HashMap::new();
            let mut quick_threads: Vec<&ThreadSummary> = Vec::new();
            let mut pinned_threads: Vec<&ThreadSummary> = Vec::new();

            for th in &root_threads {
                if th.pinned {
                    pinned_threads.push(*th);
                    continue;
                }
                if is_quick_chat(th.cwd.as_deref(), view.quick_chat_dirs) {
                    quick_threads.push(*th);
                } else if let Some(cwd) = th.cwd.as_deref() {
                    let k = normalize_path(cwd);
                    if project_key_set.contains(&k) {
                        by_project.entry(k).or_default().push(*th);
                    } else {
                        quick_threads.push(*th);
                    }
                } else {
                    quick_threads.push(*th);
                }
            }

            // Pinned section (only when pinned threads exist)
            if !pinned_threads.is_empty() {
                ui.row()
                    .w_fill()
                    .px(6)
                    .pt(4)
                    .pb(4)
                    .items_center()
                    .children(|ui| {
                        ui.text(t!("sidebar-pinned"))
                            .text_sm()
                            .muted()
                            .font_medium();
                    });
                for th in &pinned_threads {
                    ui.key(("pin", &th.id), |ui| {
                        if let Some(a) = render_thread_row(
                            ui,
                            th,
                            view.active_thread_id == Some(th.id.as_str()),
                            view.unread_threads.contains(&th.id),
                            view.attaching_threads.contains(&th.id),
                            now,
                            None,
                            view.agents,
                            view.can_manage_host,
                        ) {
                            action = Some(a);
                        }
                    });
                }
            }

            // Section 1: Projects (项目)
            ui.row()
                .w_fill()
                .px(6)
                .pt(8)
                .pb(4)
                .gap(4)
                .items_center()
                .children(|ui| {
                    ui.text(t!("sidebar-projects"))
                        .text_sm()
                        .muted()
                        .font_medium();
                    ui.spacer();
                    if archived_count > 0
                        && ui
                            .button(if view.show_archived {
                                t!("sidebar-hide-archived", count = archived_count)
                            } else {
                                t!("sidebar-show-archived", count = archived_count)
                            })
                            .icon(IconName::Filter)
                            .icon_only()
                            .tooltip(if view.show_archived {
                                t!("sidebar-hide-archived", count = archived_count)
                            } else {
                                t!("sidebar-show-archived", count = archived_count)
                            })
                            .small()
                            .ghost()
                            .clicked()
                    {
                        action = Some(SidebarAction::ToggleShowArchived);
                    }
                    if ui
                        .button(t!("sidebar-add-project"))
                        .icon(IconName::FolderPlus)
                        .icon_only()
                        .tooltip(t!("sidebar-add-project"))
                        .small()
                        .ghost()
                        .disabled(!connected)
                        .clicked()
                    {
                        action = Some(SidebarAction::AddProject);
                    }
                });

            if visible_projects.is_empty() {
                ui.column().w_fill().px(10).py(4).children(|ui| {
                    ui.text(t!("sidebar-no-projects"))
                        .text_sm()
                        .muted()
                        .w_fill();
                });
            } else {
                for proj in &visible_projects {
                    let key = normalize_path(&proj.path);
                    let collapsed = view.collapsed_projects.contains(&key);
                    let proj_threads = by_project.get(&key).map(Vec::as_slice).unwrap_or(&[]);

                    ui.key(("proj", &proj.path), |ui| {
                        ui.row()
                            .w_fill()
                            .px(6)
                            .py(4)
                            .gap(6)
                            .items_center()
                            .rounded_md()
                            .hover(|s| s.bg(sem.sidebar_row_hover))
                            .children(|ui| {
                                let (_, header_resp) = ui
                                    .row()
                                    .w_fill()
                                    .gap(6)
                                    .items_center()
                                    .children_with_response(|ui| {
                                        ui.icon(if collapsed {
                                            IconName::ChevronRight
                                        } else {
                                            IconName::ChevronDown
                                        })
                                        .size(12)
                                        .text_color(theme.muted_foreground);
                                        ui.icon(if collapsed {
                                            IconName::Folder
                                        } else {
                                            IconName::FolderOpen
                                        })
                                        .size(14)
                                        .text_color(theme.muted_foreground);
                                        ui.text(&proj.name).font_medium().truncate().w_fill();
                                        if proj.pinned {
                                            ui.icon(IconName::Pin)
                                                .size(11)
                                                .text_color(theme.muted_foreground);
                                        }
                                        ui.text(proj_threads.len()).text_sm().muted();
                                    });
                                if header_resp.clicked() {
                                    action =
                                        Some(SidebarAction::ToggleProjectCollapsed(key.clone()));
                                }
                                ui.context_menu(&header_resp).children(|ui| {
                                    if ui
                                        .menu_item(t!("sidebar-new-chat"))
                                        .icon(IconName::Plus)
                                        .disabled(!connected)
                                        .clicked()
                                    {
                                        action =
                                            Some(SidebarAction::NewThread(Some(proj.path.clone())));
                                    }
                                    let pin_lbl = if proj.pinned {
                                        t!("sidebar-unpin-project")
                                    } else {
                                        t!("sidebar-pin-project")
                                    };
                                    if ui
                                        .menu_item(pin_lbl)
                                        .icon(if proj.pinned {
                                            IconName::PinOff
                                        } else {
                                            IconName::Pin
                                        })
                                        .clicked()
                                    {
                                        action = Some(SidebarAction::TogglePinProject(
                                            proj.path.clone(),
                                            !proj.pinned,
                                        ));
                                    }
                                    if !proj_threads.is_empty()
                                        && ui
                                            .menu_item(t!("sidebar-archive-all-project"))
                                            .icon(IconName::Archive)
                                            .clicked()
                                    {
                                        action = Some(SidebarAction::ArchiveProjectThreads(
                                            proj.path.clone(),
                                        ));
                                    }
                                });
                                if ui
                                    .button(t!("sidebar-new-chat"))
                                    .icon(IconName::Plus)
                                    .icon_only()
                                    .tooltip(t!("sidebar-new-chat"))
                                    .small()
                                    .ghost()
                                    .disabled(!connected)
                                    .clicked()
                                {
                                    action =
                                        Some(SidebarAction::NewThread(Some(proj.path.clone())));
                                }
                            });

                        if !collapsed {
                            ui.column().w_fill().pl(12).gap(1).children(|ui| {
                                for th in proj_threads {
                                    ui.key(&th.id, |ui| {
                                        if let Some(a) = render_thread_row(
                                            ui,
                                            th,
                                            view.active_thread_id == Some(th.id.as_str()),
                                            view.unread_threads.contains(&th.id),
                                            view.attaching_threads.contains(&th.id),
                                            now,
                                            None,
                                            view.agents,
                                            view.can_manage_host,
                                        ) {
                                            action = Some(a);
                                        }
                                    });
                                }
                            });
                        }
                    });
                }
            }

            // Section 2: Quick chats (快速对话)
            ui.row()
                .w_fill()
                .px(6)
                .pt(12)
                .pb(4)
                .gap(6)
                .items_center()
                .children(|ui| {
                    ui.text(t!("sidebar-quick-chats"))
                        .text_sm()
                        .muted()
                        .font_medium();
                    ui.spacer();
                    if !quick_threads.is_empty() {
                        ui.text(quick_threads.len()).text_sm().muted();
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
                        action = Some(SidebarAction::NewThread(None));
                    }
                });

            if quick_threads.is_empty() && visible_projects.is_empty() {
                ui.column().w_fill().px(10).py(4).children(|ui| {
                    ui.text(t!("sidebar-empty-threads"))
                        .text_sm()
                        .muted()
                        .w_fill();
                });
            } else {
                ui.column().w_fill().gap(1).children(|ui| {
                    for th in &quick_threads {
                        ui.key(&th.id, |ui| {
                            if let Some(a) = render_thread_row(
                                ui,
                                th,
                                view.active_thread_id == Some(th.id.as_str()),
                                view.unread_threads.contains(&th.id),
                                view.attaching_threads.contains(&th.id),
                                now,
                                None,
                                view.agents,
                                view.can_manage_host,
                            ) {
                                action = Some(a);
                            }
                        });
                    }
                });
            }
        });

        // Bottom footer bar (matches Verre desktop bottom-left: Settings, Rate limits, Remote host status)
        ui.row()
            .w_fill()
            .h(42)
            .px(10)
            .gap(4)
            .items_center()
            .children(|ui| {
                if ui
                    .button(t!("action-settings"))
                    .icon(IconName::Settings)
                    .icon_only()
                    .tooltip(t!("sidebar-tooltip-settings"))
                    .small()
                    .ghost()
                    .clicked()
                {
                    action = Some(SidebarAction::OpenSettingsDialog);
                }

                // Rate-limits / usage popover button (matches Verre's gauge icon)
                let usage_btn = ui
                    .button(t!("sidebar-usage-tooltip"))
                    .icon(IconName::Timer)
                    .icon_only()
                    .tooltip(t!("sidebar-usage-tooltip"))
                    .small()
                    .ghost()
                    .response();
                ui.popover(&usage_btn)
                    .side(Side::Top)
                    .w(340)
                    .children(|ui| {
                        ui.column().w_fill().gap(8).children(|ui| {
                            ui.text(t!("sidebar-usage-tooltip"))
                                .font_semibold()
                                .text_sm();
                            let with_limits: Vec<&AgentInfo> = view
                                .agents
                                .iter()
                                .filter(|a| !a.rate_limits.is_empty())
                                .collect();
                            if with_limits.is_empty() {
                                ui.text(t!("sidebar-no-rate-limits"))
                                    .text_sm()
                                    .muted()
                                    .w_fill();
                            } else {
                                ui.scroll().w_fill().max_h(320).children(|ui| {
                                    ui.column().w_fill().gap(10).children(|ui| {
                                        for (a_idx, agent) in with_limits.iter().enumerate() {
                                            if a_idx > 0 {
                                                ui.separator();
                                            }
                                            ui.key(&agent.id, |ui| {
                                                ui.column().w_fill().gap(6).children(|ui| {
                                                    ui.row()
                                                        .w_fill()
                                                        .gap(6)
                                                        .items_center()
                                                        .children(|ui| {
                                                            draw_agent_badge(ui, &agent.id, 14.0);
                                                            ui.text(&agent.name)
                                                                .text_sm()
                                                                .font_medium()
                                                                .w_fill();
                                                            if let Some(age) = format_snapshot_age(
                                                                agent.rate_limits_updated_at,
                                                                now,
                                                            ) {
                                                                ui.text(age).text_sm().muted();
                                                            }
                                                        });
                                                    for (r_idx, rl) in
                                                        agent.rate_limits.iter().enumerate()
                                                    {
                                                        ui.key(("sb-rl", r_idx), |ui| {
                                                            render_rate_limit_detail_row(
                                                                ui, rl, now, &sem,
                                                            );
                                                        });
                                                    }
                                                });
                                            });
                                        }
                                    });
                                });
                            }
                        });
                    });

                ui.spacer();

                // Subtle remote host indicator pill (click to switch/pair hosts)
                let dot_color = match view.connection {
                    ConnectionState::Connected { .. } => theme.success,
                    ConnectionState::Connecting | ConnectionState::Reconnecting { .. } => {
                        theme.warning
                    }
                    ConnectionState::Unauthorized { .. } => theme.danger,
                    ConnectionState::Disconnected => theme.muted_foreground,
                };
                let host_label = view
                    .active_host
                    .map(|h| h.name.clone())
                    .unwrap_or_else(|| t!("sidebar-no-host").to_string());

                let (_, host_resp) = ui
                    .row()
                    .max_w(140)
                    .px(8)
                    .py(4)
                    .gap(6)
                    .items_center()
                    .rounded_md()
                    .hover(|s| s.bg(sem.sidebar_row_hover))
                    .children_with_response(|ui| {
                        ui.row()
                            .w(7)
                            .h(7)
                            .rounded_full()
                            .bg(dot_color)
                            .children(|_| {});
                        ui.text(host_label).text_sm().muted().truncate();
                    });
                if host_resp.clicked() {
                    action = Some(SidebarAction::OpenHostsDialog);
                }

                // Quick host switcher dropdown when multiple hosts exist
                if view.hosts.len() > 1 {
                    let more_hosts = ui
                        .button(t!("sidebar-hosts-tooltip"))
                        .icon(IconName::ChevronUpDown)
                        .icon_only()
                        .tooltip(t!("sidebar-hosts-tooltip"))
                        .small()
                        .ghost()
                        .response();
                    ui.dropdown_menu(&more_hosts)
                        .side(Side::Top)
                        .children(|ui| {
                            for host in view.hosts {
                                ui.key(&host.id, |ui| {
                                    if ui.menu_item(&host.name).clicked() {
                                        action = Some(SidebarAction::SwitchHost(host.id.clone()));
                                    }
                                });
                            }
                        });
                }

                if matches!(
                    view.connection,
                    ConnectionState::Reconnecting { .. }
                        | ConnectionState::Disconnected
                        | ConnectionState::Unauthorized { .. }
                ) && view.active_host.is_some()
                {
                    if ui
                        .button(t!("action-reconnect"))
                        .icon(IconName::Refresh)
                        .icon_only()
                        .tooltip(t!("sidebar-tooltip-reconnect"))
                        .small()
                        .ghost()
                        .clicked()
                    {
                        action = Some(SidebarAction::Reconnect);
                    }
                } else if view.active_host.is_some()
                    && ui
                        .button(t!("action-refresh"))
                        .icon(IconName::Refresh)
                        .icon_only()
                        .tooltip(t!("sidebar-tooltip-refresh"))
                        .small()
                        .ghost()
                        .clicked()
                {
                    action = Some(SidebarAction::Refresh);
                }
            });
    });

    action
}

#[allow(clippy::too_many_arguments)]
fn render_thread_row(
    ui: &mut Ui<'_>,
    thread: &ThreadSummary,
    selected: bool,
    unread: bool,
    attaching: bool,
    now: i64,
    snippet: Option<&str>,
    agents: &[AgentInfo],
    can_manage_host: bool,
) -> Option<SidebarAction> {
    let theme = ui.theme();
    let sem = semantics(&theme);
    let bg = if selected {
        sem.sidebar_row_active
    } else {
        sem.sidebar_bg
    };
    let needs_input = thread.status == ThreadStatus::AwaitingInput || thread.open_question;

    let (_, resp) = ui
        .column()
        .w_fill()
        .px(8)
        .py(7)
        .gap(2)
        .bg(bg)
        .rounded_md()
        .hover(|s| {
            s.bg(if selected {
                sem.sidebar_row_active
            } else {
                sem.sidebar_row_hover
            })
        })
        .children_with_response(|ui| {
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                // Status indicator or crisp colored agent mark (exact Verre sidebar style)
                if attaching || thread.status == ThreadStatus::Running {
                    ui.spinner().size(14);
                } else if needs_input {
                    ui.icon(IconName::Warning)
                        .size(14)
                        .text_color(theme.warning);
                } else if thread.status == ThreadStatus::Error {
                    ui.icon(IconName::Alert).size(14).text_color(theme.danger);
                } else {
                    draw_agent_badge(ui, &thread.agent_id, 15.0);
                }

                if thread.title.trim().is_empty() {
                    ui.text(t!("sidebar-untitled")).truncate().w_fill();
                } else if selected || unread {
                    ui.text(&thread.title).font_medium().truncate().w_fill();
                } else {
                    ui.text(&thread.title).truncate().w_fill();
                }

                if unread && !needs_input && thread.status == ThreadStatus::Idle {
                    ui.row()
                        .w(6)
                        .h(6)
                        .rounded_full()
                        .bg(theme.accent)
                        .children(|_| {});
                }

                ui.text(format_relative_time(thread.updated_at, now))
                    .text_sm()
                    .muted();
            });

            if let Some(snip) = snippet.filter(|s| !s.is_empty()) {
                ui.text(snip).text_sm().muted().line_clamp(2).w_fill();
            }
        });

    let mut row_action = if resp.clicked() {
        Some(SidebarAction::SelectThread(thread.id.clone()))
    } else {
        None
    };

    ui.context_menu(&resp).children(|ui| {
        if !thread.archived {
            let unread_label = if unread {
                t!("thread-mark-read")
            } else {
                t!("thread-mark-unread")
            };
            if ui
                .menu_item(unread_label)
                .icon(if unread {
                    IconName::Check
                } else {
                    IconName::Circle
                })
                .clicked()
            {
                row_action = Some(SidebarAction::ToggleUnreadThread(
                    thread.id.clone(),
                    !unread,
                ));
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
            row_action = Some(SidebarAction::TogglePinThread(
                thread.id.clone(),
                !thread.pinned,
            ));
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
            row_action = Some(SidebarAction::ToggleArchiveThread(
                thread.id.clone(),
                !thread.archived,
            ));
        }

        if !thread.live && thread.resumable && !thread.archived {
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
                row_action = Some(SidebarAction::AttachThread(thread.id.clone()));
            }
        }

        ui.menu_separator();
        if ui
            .menu_item(t!("thread-copy-markdown"))
            .icon(IconName::Copy)
            .clicked()
        {
            row_action = Some(SidebarAction::CopyThreadMarkdown(thread.id.clone()));
        }
        if ui
            .menu_item(t!("thread-copy-id"))
            .icon(IconName::Copy)
            .clicked()
        {
            ui.copy_text(&thread.native_id);
            ui.toast(t!("thread-copied-id"));
        }

        if can_manage_host {
            let agent = agents.iter().find(|a| a.id == thread.agent_id);
            let agent_name = agent
                .map(|a| a.name.as_str())
                .unwrap_or(thread.agent_id.as_str());
            let can_delete = agent.is_some_and(|a| a.capabilities.session_management.delete);
            ui.menu_separator();
            let mut del_item = ui
                .menu_item(t!("thread-delete"))
                .icon(IconName::Trash)
                .danger()
                .disabled(!can_delete);
            if !can_delete {
                del_item =
                    del_item.description(t!("thread-delete-unsupported", agent = agent_name));
            }
            if del_item.clicked() {
                row_action = Some(SidebarAction::DeleteThread(Box::new(thread.clone())));
            }
        }
    });

    row_action
}

fn strip_mark_tags(input: &str) -> String {
    input
        .replace("<mark>", "")
        .replace("</mark>", "")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
}
