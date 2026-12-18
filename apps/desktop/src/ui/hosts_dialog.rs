use cpui::{t, IconName, Ui};
use verre_client::{new_proposed_session, parse_pairing_input};

use crate::hosts::{default_device_name, HostProfile};

pub const HOSTS_DIALOG_KEY: &str = "hosts-dialog";

#[derive(Debug, Clone)]
pub struct PairFormState {
    pub address: String,
    pub code: String,
    pub device_name: String,
    pub proposed_session: Option<String>,
    pub busy: bool,
    pub error: Option<String>,
}

impl Default for PairFormState {
    fn default() -> Self {
        Self {
            address: String::new(),
            code: String::new(),
            device_name: default_device_name(),
            proposed_session: None,
            busy: false,
            error: None,
        }
    }
}

impl PairFormState {
    pub fn reset_on_success(&mut self) {
        self.address.clear();
        self.code.clear();
        self.proposed_session = None;
        self.busy = false;
        self.error = None;
    }

    pub fn prefill_input(&mut self, raw: &str) {
        self.address = raw.trim().to_owned();
        if let Ok(parsed) = parse_pairing_input(raw) {
            if let Some(code) = parsed.code {
                self.code = code;
                self.address = parsed.server.origin().to_owned();
            }
        }
        self.proposed_session = None;
        self.error = None;
    }
}

pub enum HostsDialogAction {
    Connect(String),
    Remove(String),
    Pair {
        address: String,
        code: String,
        device_name: String,
        proposed_session: String,
    },
}

pub fn show_hosts_dialog(
    ui: &mut Ui<'_>,
    hosts: &[HostProfile],
    active_host_id: Option<&str>,
    form: &mut PairFormState,
) -> Option<HostsDialogAction> {
    let mut action = None;

    ui.dialog(HOSTS_DIALOG_KEY)
        .title(t!("hosts-dialog-title"))
        .children(|ui| {
            ui.column().w_fill().gap(14).children(|ui| {
                if !hosts.is_empty() {
                    ui.text(t!("hosts-paired")).font_semibold().text_sm();
                    ui.column().w_fill().gap(6).children(|ui| {
                        for host in hosts {
                            ui.key(&host.id, |ui| {
                                let is_active = active_host_id == Some(host.id.as_str());
                                ui.row()
                                    .w_fill()
                                    .p(10)
                                    .gap(8)
                                    .items_center()
                                    .bg_surface()
                                    .bordered()
                                    .rounded_md()
                                    .children(|ui| {
                                        ui.icon(if host.is_https() {
                                            IconName::Lock
                                        } else {
                                            IconName::Server
                                        })
                                        .size(15);
                                        ui.column().w_fill().gap(2).children(|ui| {
                                            ui.row().gap(6).items_center().children(|ui| {
                                                ui.text(&host.name).font_medium();
                                                if is_active {
                                                    ui.badge(t!("hosts-active")).primary();
                                                }
                                                if host.manage_host {
                                                    ui.badge(t!("hosts-admin")).warning();
                                                }
                                            });
                                            ui.text(&host.url).text_sm().muted().mono();
                                        });
                                        if !is_active
                                            && ui
                                                .button(t!("action-connect"))
                                                .small()
                                                .primary()
                                                .clicked()
                                        {
                                            action =
                                                Some(HostsDialogAction::Connect(host.id.clone()));
                                        }
                                        if ui
                                            .button(t!("action-remove"))
                                            .icon(IconName::Trash)
                                            .icon_only()
                                            .tooltip(t!("hosts-remove-tooltip"))
                                            .small()
                                            .ghost()
                                            .clicked()
                                        {
                                            action =
                                                Some(HostsDialogAction::Remove(host.id.clone()));
                                        }
                                    });
                            });
                        }
                    });
                    ui.separator();
                }

                ui.text(t!("hosts-pair-new")).font_semibold().text_sm();
                ui.text(t!("hosts-pair-hint")).text_sm().muted().w_fill();

                ui.column().w_fill().gap(8).children(|ui| {
                    ui.text(t!("hosts-address-label")).text_sm().font_medium();
                    let addr_res = ui
                        .text_input(&mut form.address)
                        .placeholder(t!("hosts-address-placeholder"))
                        .w_fill()
                        .clearable();
                    if addr_res.changed() {
                        if form.address.contains("#pair=") {
                            if let Ok(parsed) = parse_pairing_input(&form.address) {
                                if let Some(code) = parsed.code {
                                    form.code = code;
                                    form.address = parsed.server.origin().to_owned();
                                }
                            }
                        }
                        form.proposed_session = None;
                    }

                    ui.row().w_fill().gap(8).children(|ui| {
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.text(t!("hosts-code-label")).text_sm().font_medium();
                            let code_res = ui
                                .text_input(&mut form.code)
                                .placeholder(t!("hosts-code-placeholder"))
                                .mono()
                                .w_fill();
                            if code_res.changed() {
                                form.proposed_session = None;
                            }
                        });
                        ui.column().w_fill().gap(4).children(|ui| {
                            ui.text(t!("hosts-device-label")).text_sm().font_medium();
                            ui.text_input(&mut form.device_name)
                                .placeholder(t!("hosts-device-placeholder"))
                                .w_fill();
                        });
                    });
                });

                if let Some(err) = &form.error {
                    ui.alert(err).danger();
                }

                if form.proposed_session.is_some() && form.error.is_some() {
                    ui.text(t!("hosts-retry-tip")).text_sm().muted().w_fill();
                }

                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    ui.spacer();
                    if ui.button(t!("action-close")).outline().clicked() {
                        ui.close_dialog(HOSTS_DIALOG_KEY);
                    }
                    let can_submit = !form.busy
                        && !form.address.trim().is_empty()
                        && (!form.code.trim().is_empty() || form.address.contains("#pair="))
                        && !form.device_name.trim().is_empty();
                    let submit_label = if form.busy {
                        t!("hosts-pairing")
                    } else {
                        t!("hosts-pair-connect")
                    };
                    if ui
                        .button(submit_label)
                        .icon(IconName::Plug)
                        .primary()
                        .loading(form.busy)
                        .disabled(!can_submit)
                        .clicked()
                    {
                        let proposal = form
                            .proposed_session
                            .clone()
                            .or_else(|| new_proposed_session().ok())
                            .unwrap_or_default();
                        form.proposed_session = Some(proposal.clone());
                        form.error = None;
                        form.busy = true;
                        action = Some(HostsDialogAction::Pair {
                            address: form.address.clone(),
                            code: form.code.clone(),
                            device_name: form.device_name.clone(),
                            proposed_session: proposal,
                        });
                    }
                });
            });
        });

    action
}
