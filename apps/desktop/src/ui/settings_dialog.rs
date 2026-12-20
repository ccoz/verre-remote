use cpui::{t, IconName, Ui};
use verre_proto::{
    rpc::{AppInfo, RemoteStatus},
    Project,
};

use crate::{
    hosts::{AppConfig, AppearancePref, HostProfile},
    i18n::LanguagePref,
};

pub const SETTINGS_DIALOG_KEY: &str = "settings-dialog";

#[derive(Default)]
pub struct SettingsState {
    pub remote_status: Option<Result<RemoteStatus, String>>,
    pub custom_project_path: String,
}

pub enum SettingsAction {
    AppearanceChanged(AppearancePref),
    LanguageChanged(LanguagePref),
    NotificationsToggled,
    CloseToTrayToggled,
    RefreshRemoteStatus,
    RevokeSelf(String),
    OpenFolderBrowser,
    AddProject(String),
    RemoveProject(String),
}

pub fn show_settings_dialog(
    ui: &mut Ui<'_>,
    config: &mut AppConfig,
    active_host: Option<&HostProfile>,
    app_info: Option<&AppInfo>,
    projects: &[Project],
    state: &mut SettingsState,
) -> Option<SettingsAction> {
    let mut action = None;

    ui.dialog(SETTINGS_DIALOG_KEY)
        .title(t!("settings-title"))
        .children(|ui| {
            ui.scroll().w_fill().max_h(520).children(|ui| {
                ui.column().w_fill().gap(16).children(|ui| {
                    // Appearance & Language section
                    ui.row().w_fill().gap(16).children(|ui| {
                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.text(t!("settings-appearance")).font_semibold();
                            let mut app_pref = config.appearance;
                            let opts = [
                                (
                                    AppearancePref::System,
                                    t!("settings-theme-system").to_string(),
                                ),
                                (
                                    AppearancePref::Light,
                                    t!("settings-theme-light").to_string(),
                                ),
                                (AppearancePref::Dark, t!("settings-theme-dark").to_string()),
                            ];
                            if ui.select(&mut app_pref, &opts).small().w_fill().changed() {
                                config.appearance = app_pref;
                                action = Some(SettingsAction::AppearanceChanged(app_pref));
                            }
                        });

                        ui.column().w_fill().gap(6).children(|ui| {
                            ui.text(t!("settings-language")).font_semibold();
                            let mut lang_pref = config.language;
                            let lang_opts = [
                                (LanguagePref::System, t!("settings-lang-system").to_string()),
                                (LanguagePref::ZhCn, "简体中文".to_owned()),
                                (LanguagePref::EnUs, "English".to_owned()),
                            ];
                            if ui
                                .select(&mut lang_pref, &lang_opts)
                                .small()
                                .w_fill()
                                .changed()
                            {
                                config.language = lang_pref;
                                action = Some(SettingsAction::LanguageChanged(lang_pref));
                            }
                        });
                    });

                    ui.separator();

                    // Desktop behavior section
                    ui.column().w_fill().gap(8).children(|ui| {
                        ui.text(t!("settings-notifications-section"))
                            .font_semibold();
                        let mut notif = config.notifications_enabled;
                        if ui
                            .switch(&mut notif, t!("settings-notifications-toggle"))
                            .changed()
                        {
                            config.notifications_enabled = notif;
                            action = Some(SettingsAction::NotificationsToggled);
                        }

                        let mut tray = config.close_to_tray;
                        if ui.switch(&mut tray, t!("settings-tray-toggle")).changed() {
                            config.close_to_tray = tray;
                            action = Some(SettingsAction::CloseToTrayToggled);
                        }
                    });

                    // Connected host info
                    if let Some(host) = active_host {
                        ui.separator();
                        ui.column().w_fill().gap(8).children(|ui| {
                            ui.row().w_fill().items_center().children(|ui| {
                                ui.text(t!("settings-connected-host")).font_semibold();
                                ui.spacer();
                                if ui
                                    .button(t!("action-refresh"))
                                    .icon(IconName::Refresh)
                                    .small()
                                    .ghost()
                                    .clicked()
                                {
                                    action = Some(SettingsAction::RefreshRemoteStatus);
                                }
                            });

                            ui.column()
                                .w_fill()
                                .p(10)
                                .gap(4)
                                .bg_surface()
                                .bordered()
                                .rounded_md()
                                .children(|ui| {
                                    ui.text(&host.name).font_medium();
                                    ui.text(&host.url).text_sm().mono().muted();
                                    if let Some(info) = app_info {
                                        let meta = if info.manage_host {
                                            t!(
                                                "settings-host-meta-admin",
                                                version = info.version.as_str(),
                                                hostname = info.hostname.as_str(),
                                                platform = info.platform.as_str(),
                                            )
                                        } else {
                                            t!(
                                                "settings-host-meta-standard",
                                                version = info.version.as_str(),
                                                hostname = info.hostname.as_str(),
                                                platform = info.platform.as_str(),
                                            )
                                        };
                                        ui.text(meta).text_sm().muted();
                                    }
                                    if let Some(dev_id) = host.device_id() {
                                        ui.row().pt(4).children(|ui| {
                                            if ui
                                                .button(t!("settings-revoke-self"))
                                                .icon(IconName::Unlink)
                                                .danger()
                                                .small()
                                                .clicked()
                                            {
                                                action = Some(SettingsAction::RevokeSelf(
                                                    dev_id.to_owned(),
                                                ));
                                            }
                                        });
                                    }
                                });
                        });

                        // Remote projects management
                        let can_manage = app_info.is_some_and(|i| i.manage_host);
                        ui.separator();
                        ui.column().w_fill().gap(8).children(|ui| {
                            ui.text(t!("settings-host-projects")).font_semibold();
                            if can_manage {
                                ui.row().w_fill().gap(6).children(|ui| {
                                    ui.text_input(&mut state.custom_project_path)
                                        .placeholder(t!("settings-project-path-placeholder"))
                                        .small()
                                        .w_fill();
                                    if ui
                                        .button(t!("action-add"))
                                        .icon(IconName::FolderPlus)
                                        .small()
                                        .primary()
                                        .disabled(state.custom_project_path.trim().is_empty())
                                        .clicked()
                                    {
                                        let p = state.custom_project_path.trim().to_owned();
                                        state.custom_project_path.clear();
                                        action = Some(SettingsAction::AddProject(p));
                                    }
                                    if ui
                                        .button(t!("action-browse"))
                                        .icon(IconName::FolderOpen)
                                        .small()
                                        .outline()
                                        .clicked()
                                    {
                                        action = Some(SettingsAction::OpenFolderBrowser);
                                    }
                                });
                            } else {
                                ui.text(t!("settings-manage-host-hint"))
                                    .text_sm()
                                    .muted()
                                    .w_fill();
                            }

                            let removable: Vec<&Project> = projects
                                .iter()
                                .filter(|p| p.added && p.thread_count == 0)
                                .collect();
                            for proj in removable {
                                ui.key(&proj.path, |ui| {
                                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                                        ui.text(&proj.path).mono().text_sm().truncate().w_fill();
                                        if ui.button(t!("action-remove")).small().ghost().clicked()
                                        {
                                            action = Some(SettingsAction::RemoveProject(
                                                proj.path.clone(),
                                            ));
                                        }
                                    });
                                });
                            }
                        });
                    }

                    ui.row().w_fill().pt(6).children(|ui| {
                        ui.spacer();
                        if ui.button(t!("action-done")).primary().clicked() {
                            ui.close_dialog(SETTINGS_DIALOG_KEY);
                        }
                    });
                });
            });
        });

    action
}
