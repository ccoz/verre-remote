use cpui::{t, IconName, Ui};
use verre_client::ConnectionState;
use verre_proto::{rpc::SearchHit, Project, ThreadStatus, ThreadSummary};

use crate::{
    hosts::{now_ms, HostProfile},
    ui::{format_relative_time, short_path},
};

pub enum SidebarAction {
    OpenHostsDialog,
    OpenSettingsDialog,
    SwitchHost(String),
    Reconnect,
    Refresh,
    NewThread,
    SelectProject(Option<String>),
    SelectThread(String),
    SearchSubmit(String),
    SearchClear,
    ToggleShowArchived,
}

pub struct SidebarView<'a> {
    pub hosts: &'a [HostProfile],
    pub active_host: Option<&'a HostProfile>,
    pub connection: &'a ConnectionState,
    pub projects: &'a [Project],
    pub selected_project: Option<&'a str>,
    pub threads: &'a [ThreadSummary],
    pub active_thread_id: Option<&'a str>,
    pub search_query: &'a mut String,
    pub search_hits: Option<&'a [SearchHit]>,
    pub show_archived: bool,
}

pub fn show_sidebar(ui: &mut Ui<'_>, view: SidebarView<'_>) -> Option<SidebarAction> {
    let mut action = None;
    let theme = ui.theme();
    let now = now_ms();

    ui.column().fill().bg(theme.surface).children(|ui| {
        // Top host bar
        ui.row()
            .w_fill()
            .px(12)
            .py(10)
            .gap(6)
            .items_center()
            .children(|ui| {
                let dot_color = match view.connection {
                    ConnectionState::Connected { .. } => theme.success,
                    ConnectionState::Connecting | ConnectionState::Reconnecting { .. } => {
                        theme.warning
                    }
                    ConnectionState::Unauthorized { .. } => theme.danger,
                    ConnectionState::Disconnected => theme.muted_foreground,
                };

                ui.row()
                    .w(8)
                    .h(8)
                    .rounded_full()
                    .bg(dot_color)
                    .children(|_| {});

                let host_title = view
                    .active_host
                    .map(|h| h.name.clone())
                    .unwrap_or_else(|| t!("sidebar-no-host").to_string());
                if ui.button(host_title).ghost().small().w_fill().clicked() {
                    action = Some(SidebarAction::OpenHostsDialog);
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
            });

        // Quick multi-host strip when more than one host is saved
        if view.hosts.len() > 1 {
            ui.flow().w_fill().px(12).pb(6).gap(4).children(|ui| {
                for host in view.hosts {
                    ui.key(&host.id, |ui| {
                        let selected = view.active_host.is_some_and(|a| a.id == host.id);
                        let btn = ui.button(&host.name).small();
                        let btn = if selected { btn.primary() } else { btn.ghost() };
                        if btn.clicked() && !selected {
                            action = Some(SidebarAction::SwitchHost(host.id.clone()));
                        }
                    });
                }
            });
        }

        ui.separator();

        // Search + New Chat row
        ui.column().w_fill().p(10).gap(8).children(|ui| {
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                let connected = matches!(view.connection, ConnectionState::Connected { .. });
                if ui
                    .button(t!("sidebar-new-chat"))
                    .icon(IconName::Plus)
                    .primary()
                    .small()
                    .w_fill()
                    .disabled(!connected)
                    .clicked()
                {
                    action = Some(SidebarAction::NewThread);
                }
            });

            let search_res = ui
                .text_input(view.search_query)
                .placeholder(t!("sidebar-search-placeholder"))
                .icon(IconName::Search)
                .small()
                .clearable()
                .w_fill()
                .response();
            if search_res.submitted() {
                let q = view.search_query.trim().to_owned();
                if q.is_empty() {
                    action = Some(SidebarAction::SearchClear);
                } else {
                    action = Some(SidebarAction::SearchSubmit(q));
                }
            } else if search_res.changed() && view.search_query.trim().is_empty() {
                action = Some(SidebarAction::SearchClear);
            }

            // Project filter dropdown
            let visible_projects: Vec<&Project> =
                view.projects.iter().filter(|p| !p.hidden).collect();
            if !visible_projects.is_empty() {
                let mut current_proj = view.selected_project.unwrap_or("").to_owned();
                let mut opts: Vec<(String, String)> =
                    vec![(String::new(), t!("sidebar-all-projects").to_string())];
                for proj in &visible_projects {
                    opts.push((
                        proj.path.clone(),
                        format!("{} ({})", proj.name, proj.root_thread_count),
                    ));
                }
                if ui
                    .select(&mut current_proj, &opts)
                    .small()
                    .w_fill()
                    .changed()
                {
                    action = Some(SidebarAction::SelectProject(
                        (!current_proj.is_empty()).then_some(current_proj),
                    ));
                }
            }
        });

        ui.separator();

        // Thread list or search results
        ui.scroll().fill().px(8).py(6).children(|ui| {
            if let Some(hits) = view.search_hits {
                ui.row().w_fill().px(6).pb(6).items_center().children(|ui| {
                    ui.text(t!("sidebar-search-results", count = hits.len()))
                        .text_sm()
                        .muted();
                    ui.spacer();
                    if ui.button(t!("action-clear")).small().ghost().clicked() {
                        action = Some(SidebarAction::SearchClear);
                    }
                });
                if hits.is_empty() {
                    ui.text(t!("sidebar-no-matches")).text_sm().muted().m(8);
                } else {
                    for hit in hits {
                        ui.key(&hit.thread.id, |ui| {
                            if render_thread_row(
                                ui,
                                &hit.thread,
                                view.active_thread_id == Some(hit.thread.id.as_str()),
                                now,
                                Some(&strip_mark_tags(&hit.snippet)),
                            ) {
                                action = Some(SidebarAction::SelectThread(hit.thread.id.clone()));
                            }
                        });
                    }
                }
                return;
            }

            let hidden_projects: std::collections::HashSet<&str> = view
                .projects
                .iter()
                .filter(|p| p.hidden)
                .map(|p| p.path.as_str())
                .collect();

            let filtered: Vec<&ThreadSummary> = view
                .threads
                .iter()
                .filter(|t| !t.internal && t.parent.is_none())
                .filter(|t| view.show_archived || !t.archived)
                .filter(|t| {
                    t.cwd
                        .as_deref()
                        .is_none_or(|cwd| !hidden_projects.contains(cwd))
                })
                .filter(|t| {
                    view.selected_project
                        .is_none_or(|p| t.cwd.as_deref() == Some(p))
                })
                .collect();

            let archived_count = view
                .threads
                .iter()
                .filter(|t| !t.internal && t.parent.is_none() && t.archived)
                .count();

            if filtered.is_empty() {
                ui.column().w_fill().p(16).gap(6).children(|ui| {
                    let msg = if view.active_host.is_none() {
                        t!("sidebar-empty-no-host")
                    } else {
                        t!("sidebar-empty-threads")
                    };
                    ui.text(msg).text_sm().muted().w_fill();
                });
            } else {
                let pinned: Vec<&&ThreadSummary> = filtered.iter().filter(|t| t.pinned).collect();
                let regular: Vec<&&ThreadSummary> = filtered.iter().filter(|t| !t.pinned).collect();

                if !pinned.is_empty() {
                    ui.sidebar_label(t!("sidebar-pinned"));
                    for t in &pinned {
                        ui.key(&t.id, |ui| {
                            if render_thread_row(
                                ui,
                                t,
                                view.active_thread_id == Some(t.id.as_str()),
                                now,
                                None,
                            ) {
                                action = Some(SidebarAction::SelectThread(t.id.clone()));
                            }
                        });
                    }
                }

                if !regular.is_empty() {
                    if !pinned.is_empty() {
                        ui.sidebar_label(t!("sidebar-recent"));
                    }
                    for t in regular {
                        ui.key(&t.id, |ui| {
                            if render_thread_row(
                                ui,
                                t,
                                view.active_thread_id == Some(t.id.as_str()),
                                now,
                                None,
                            ) {
                                action = Some(SidebarAction::SelectThread(t.id.clone()));
                            }
                        });
                    }
                }
            }

            if archived_count > 0 {
                ui.row().w_fill().pt(8).px(4).children(|ui| {
                    let label = if view.show_archived {
                        t!("sidebar-hide-archived", count = archived_count)
                    } else {
                        t!("sidebar-show-archived", count = archived_count)
                    };
                    if ui
                        .button(label)
                        .icon(IconName::Archive)
                        .small()
                        .ghost()
                        .w_fill()
                        .clicked()
                    {
                        action = Some(SidebarAction::ToggleShowArchived);
                    }
                });
            }
        });
    });

    action
}

fn render_thread_row(
    ui: &mut Ui<'_>,
    thread: &ThreadSummary,
    selected: bool,
    now: i64,
    snippet: Option<&str>,
) -> bool {
    let theme = ui.theme();
    let bg = if selected { theme.muted } else { theme.surface };

    let (_, resp) = ui
        .column()
        .w_fill()
        .px(8)
        .py(7)
        .gap(3)
        .bg(bg)
        .rounded_md()
        .hover(|s| s.bg(theme.muted))
        .children_with_response(|ui| {
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                match thread.status {
                    ThreadStatus::Running => {
                        ui.spinner().size(12);
                    }
                    ThreadStatus::AwaitingInput => {
                        ui.icon(IconName::Warning)
                            .size(13)
                            .text_color(theme.warning);
                    }
                    ThreadStatus::Error => {
                        ui.icon(IconName::Alert).size(13).text_color(theme.danger);
                    }
                    ThreadStatus::Idle => {
                        if thread.live {
                            ui.row()
                                .w(6)
                                .h(6)
                                .rounded_full()
                                .bg(theme.success)
                                .children(|_| {});
                        }
                    }
                }

                if thread.title.trim().is_empty() {
                    ui.text(t!("sidebar-untitled"))
                        .font_medium()
                        .truncate()
                        .w_fill();
                } else {
                    ui.text(&thread.title).font_medium().truncate().w_fill();
                }
                ui.text(format_relative_time(thread.updated_at, now))
                    .text_sm()
                    .muted();
            });

            ui.row().w_fill().gap(6).items_center().children(|ui| {
                ui.text(&thread.agent_id).text_sm().muted();
                if let Some(cwd) = &thread.cwd {
                    ui.text("·").text_sm().muted();
                    ui.text(short_path(cwd))
                        .text_sm()
                        .muted()
                        .truncate()
                        .w_fill();
                } else {
                    ui.spacer();
                }
                if thread.archived {
                    ui.badge(t!("status-archived"));
                }
            });

            if let Some(snip) = snippet.filter(|s| !s.is_empty()) {
                ui.text(snip).text_sm().muted().line_clamp(2).w_fill();
            }
        });

    resp.clicked()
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
