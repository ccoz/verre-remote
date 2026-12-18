use std::collections::BTreeMap;

use base64::Engine;
use cpui::{t, IconName, Key, Shortcut, Ui};
use verre_proto::{
    AgentInfo, ConfigOption, ContentBlock, MentionTarget, QueuedMessage, SlashCommand, ThreadStatus,
};

use crate::ui::ordered_options;

#[derive(Debug, Clone)]
pub struct ImageAttachment {
    pub label: String,
    pub mime_type: String,
    pub base64: String,
}

#[derive(Debug, Clone)]
pub struct PendingRecovery {
    pub client_message_id: String,
    pub content: Vec<ContentBlock>,
    pub reason: String,
}

#[derive(Default)]
pub struct ComposerState {
    pub draft: String,
    pub file_mentions: Vec<String>,
    pub images: Vec<ImageAttachment>,
    pub active_at_query: Option<String>,
    pub file_suggestions: Vec<String>,
    pub agent_mentions: Vec<MentionTarget>,
    pub recovery: Option<PendingRecovery>,
    pub sending: bool,
}

impl ComposerState {
    pub fn clear_after_send(&mut self) {
        self.draft.clear();
        self.file_mentions.clear();
        self.images.clear();
        self.active_at_query = None;
        self.file_suggestions.clear();
        self.recovery = None;
        self.sending = false;
    }

    pub fn build_content(&self) -> Vec<ContentBlock> {
        let mut blocks = Vec::new();
        if !self.draft.is_empty() {
            blocks.push(ContentBlock::Text {
                text: self.draft.clone(),
            });
        }
        for path in &self.file_mentions {
            blocks.push(ContentBlock::File {
                path: path.clone(),
                name: None,
            });
        }
        for img in &self.images {
            blocks.push(ContentBlock::Image {
                mime_type: img.mime_type.clone(),
                data: Some(img.base64.clone()),
                uri: None,
            });
        }
        blocks
    }

    pub fn can_send(&self) -> bool {
        !self.draft.trim().is_empty() || !self.images.is_empty()
    }
}

pub enum ComposerAction {
    Send,
    Interrupt,
    CancelQueued(String),
    RecoverSend,
    SendAnyway,
    DismissRecovery,
    SetOption { option_id: String, value: String },
    PrepareNewOptions,
    QueryFiles(String),
}

pub struct ComposerView<'a> {
    pub state: &'a mut ComposerState,
    pub agent: Option<&'a AgentInfo>,
    pub status: Option<ThreadStatus>,
    pub resumable: bool,
    pub connected: bool,
    pub options: &'a [ConfigOption],
    pub selected_overrides: Option<&'a BTreeMap<String, String>>,
    pub needs_session_for_options: bool,
    pub commands: &'a [SlashCommand],
    pub queue: &'a [QueuedMessage],
    pub has_cwd: bool,
}

pub fn show_composer(ui: &mut Ui<'_>, view: ComposerView<'_>) -> Option<ComposerAction> {
    let mut action = None;
    let theme = ui.theme();
    let is_running = view.status == Some(ThreadStatus::Running);
    let can_steer = view.agent.is_some_and(|a| a.capabilities.mid_turn_input);
    let can_attach_image = view.agent.is_some_and(|a| a.capabilities.image_input);

    ui.column()
        .w_fill()
        .px(16)
        .pb(14)
        .pt(8)
        .gap(8)
        .bg(theme.background)
        .children(|ui| {
            if !view.queue.is_empty() {
                ui.column()
                    .w_fill()
                    .p(8)
                    .gap(4)
                    .bg(theme.muted)
                    .rounded_md()
                    .children(|ui| {
                        ui.text(t!("composer-queued", count = view.queue.len()))
                            .text_sm()
                            .font_semibold()
                            .muted();
                        for q in view.queue {
                            ui.key(&q.id, |ui| {
                                let preview = q
                                    .content
                                    .iter()
                                    .find_map(|b| match b {
                                        ContentBlock::Text { text } => Some(text.as_str()),
                                        _ => None,
                                    })
                                    .unwrap_or("(attachment)");
                                ui.row().w_fill().gap(8).items_center().children(|ui| {
                                    ui.text(preview).text_sm().truncate().w_fill();
                                    if ui
                                        .button(t!("action-cancel"))
                                        .icon(IconName::Close)
                                        .icon_only()
                                        .tooltip(t!("composer-cancel-queued-tooltip"))
                                        .small()
                                        .ghost()
                                        .clicked()
                                    {
                                        action = Some(ComposerAction::CancelQueued(q.id.clone()));
                                    }
                                });
                            });
                        }
                    });
            }

            if let Some(rec) = view.state.recovery.clone() {
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(6)
                    .bg(theme.muted)
                    .bordered()
                    .rounded_md()
                    .children(|ui| {
                        ui.text(t!(
                            "composer-delivery-unconfirmed",
                            reason = rec.reason.as_str()
                        ))
                        .text_sm()
                        .font_medium();
                        ui.row().gap(6).children(|ui| {
                            if ui
                                .button(t!("composer-check-status"))
                                .small()
                                .primary()
                                .clicked()
                            {
                                action = Some(ComposerAction::RecoverSend);
                            }
                            if ui
                                .button(t!("composer-send-anyway"))
                                .small()
                                .outline()
                                .clicked()
                            {
                                action = Some(ComposerAction::SendAnyway);
                            }
                            if ui.button(t!("composer-dismiss")).small().ghost().clicked() {
                                action = Some(ComposerAction::DismissRecovery);
                            }
                        });
                    });
            }

            if !view.resumable {
                ui.alert(t!("composer-readonly"));
                return;
            }

            if let Some(unknown_cmd) = unrecognized_slash_command(&view.state.draft, view.commands)
            {
                ui.alert(t!("composer-unknown-command", name = unknown_cmd))
                    .warning();
            }

            if let Some(query) = view.state.active_at_query.clone() {
                let matching_targets: Vec<&MentionTarget> = view
                    .state
                    .agent_mentions
                    .iter()
                    .filter(|t| {
                        query.is_empty() || t.name.to_lowercase().contains(&query.to_lowercase())
                    })
                    .take(6)
                    .collect();

                if !matching_targets.is_empty() || !view.state.file_suggestions.is_empty() {
                    ui.column()
                        .w_fill()
                        .p(8)
                        .gap(4)
                        .bg_surface()
                        .bordered()
                        .rounded_md()
                        .children(|ui| {
                            ui.row().w_fill().items_center().children(|ui| {
                                ui.text(t!("composer-mentions-for", query = query.as_str()))
                                    .text_sm()
                                    .muted();
                                ui.spacer();
                                if ui
                                    .button(t!("action-close"))
                                    .icon(IconName::Close)
                                    .icon_only()
                                    .tooltip(t!("composer-close-mentions-tooltip"))
                                    .small()
                                    .ghost()
                                    .clicked()
                                {
                                    view.state.active_at_query = None;
                                }
                            });

                            for target in matching_targets {
                                ui.key(&target.name, |ui| {
                                    if ui
                                        .button(format!("{}  —  {}", target.name, target.insert))
                                        .icon(IconName::Sparkle)
                                        .small()
                                        .ghost()
                                        .w_fill()
                                        .clicked()
                                    {
                                        replace_trailing_at(&mut view.state.draft, &target.insert);
                                        view.state.active_at_query = None;
                                    }
                                });
                            }

                            for path in view.state.file_suggestions.clone().into_iter().take(8) {
                                let key = path.clone();
                                ui.key(key, |ui| {
                                    if ui
                                        .button(&path)
                                        .icon(IconName::FileCode)
                                        .small()
                                        .ghost()
                                        .w_fill()
                                        .clicked()
                                    {
                                        replace_trailing_at(
                                            &mut view.state.draft,
                                            &format!("@{path}"),
                                        );
                                        if !view.state.file_mentions.contains(&path) {
                                            view.state.file_mentions.push(path);
                                        }
                                        view.state.active_at_query = None;
                                    }
                                });
                            }
                        });
                }
            }

            if !view.state.file_mentions.is_empty() || !view.state.images.is_empty() {
                ui.flow().w_fill().gap(6).children(|ui| {
                    let mut remove_file = None;
                    for (idx, path) in view.state.file_mentions.iter().enumerate() {
                        ui.key(("file", idx), |ui| {
                            if ui.badge(format!("@{path}")).closable().closed() {
                                remove_file = Some(idx);
                            }
                        });
                    }
                    if let Some(idx) = remove_file {
                        view.state.file_mentions.remove(idx);
                    }

                    let mut remove_img = None;
                    for (idx, img) in view.state.images.iter().enumerate() {
                        ui.key(("img", idx), |ui| {
                            if ui
                                .badge(&img.label)
                                .icon(IconName::Image)
                                .closable()
                                .closed()
                            {
                                remove_img = Some(idx);
                            }
                        });
                    }
                    if let Some(idx) = remove_img {
                        view.state.images.remove(idx);
                    }
                });
            }

            ui.column()
                .w_fill()
                .p(10)
                .gap(8)
                .bg_surface()
                .bordered()
                .rounded_lg()
                .children(|ui| {
                    let placeholder = if !view.connected {
                        t!("composer-placeholder-disconnected")
                    } else if is_running && can_steer {
                        t!("composer-placeholder-steer")
                    } else if is_running {
                        t!("composer-placeholder-queue")
                    } else {
                        t!("composer-placeholder-default")
                    };

                    let input_res = ui
                        .textarea(&mut view.state.draft)
                        .placeholder(placeholder)
                        .multiline(3)
                        .max_rows(8)
                        .unframed()
                        .w_fill();

                    if input_res.changed() && view.has_cwd {
                        let new_query = extract_trailing_at(&view.state.draft);
                        if new_query != view.state.active_at_query {
                            view.state.active_at_query = new_query.clone();
                            if let Some(q) = new_query {
                                action = Some(ComposerAction::QueryFiles(q));
                            } else {
                                view.state.file_suggestions.clear();
                            }
                        }
                    }

                    let send_shortcut = ui.shortcut_pressed(Shortcut::command(Key::Enter))
                        || ui.shortcut_pressed(Shortcut::new(Key::Enter).ctrl());
                    if send_shortcut
                        && view.connected
                        && view.state.can_send()
                        && !view.state.sending
                    {
                        action = Some(ComposerAction::Send);
                    }

                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        ui.flow().w_fill().gap(6).items_center().children(|ui| {
                            for opt in ordered_options(view.options) {
                                ui.key(&opt.id, |ui| {
                                    let mut current = view
                                        .selected_overrides
                                        .and_then(|m| m.get(&opt.id))
                                        .cloned()
                                        .unwrap_or_else(|| opt.current_value.clone());
                                    let choices: Vec<(String, String)> = opt
                                        .choices
                                        .iter()
                                        .map(|c| (c.value.clone(), c.name.clone()))
                                        .collect();
                                    if !choices.is_empty()
                                        && ui.select(&mut current, &choices).small().changed()
                                    {
                                        action = Some(ComposerAction::SetOption {
                                            option_id: opt.id.clone(),
                                            value: current,
                                        });
                                    }
                                });
                            }

                            if view.needs_session_for_options
                                && ui
                                    .button(t!("composer-load-options"))
                                    .icon(IconName::Settings)
                                    .small()
                                    .ghost()
                                    .clicked()
                            {
                                action = Some(ComposerAction::PrepareNewOptions);
                            }
                        });

                        if can_attach_image
                            && ui
                                .button(t!("composer-paste-image"))
                                .icon(IconName::Paperclip)
                                .icon_only()
                                .tooltip(t!("composer-paste-image-tooltip"))
                                .small()
                                .ghost()
                                .clicked()
                        {
                            if let Some(clip) = ui.clipboard_image() {
                                if clip.png().len() <= 8 * 1024 * 1024 {
                                    let b64 = base64::engine::general_purpose::STANDARD
                                        .encode(clip.png());
                                    let n = view.state.images.len() + 1;
                                    view.state.images.push(ImageAttachment {
                                        label: format!("clipboard-{n}.png"),
                                        mime_type: "image/png".into(),
                                        base64: b64,
                                    });
                                    ui.toast(t!("composer-attached-image"));
                                } else {
                                    ui.toast(t!("composer-image-too-large")).warning();
                                }
                            } else {
                                ui.toast(t!("composer-no-clipboard-image"));
                            }
                        }

                        if is_running
                            && ui
                                .button(t!("composer-stop"))
                                .icon(IconName::Stop)
                                .danger()
                                .small()
                                .clicked()
                        {
                            action = Some(ComposerAction::Interrupt);
                        }

                        let send_label = if is_running && can_steer {
                            t!("composer-steer")
                        } else if is_running {
                            t!("composer-queue")
                        } else {
                            t!("composer-send")
                        };
                        if ui
                            .button(send_label)
                            .icon(IconName::Send)
                            .primary()
                            .small()
                            .loading(view.state.sending)
                            .disabled(
                                !view.connected || !view.state.can_send() || view.state.sending,
                            )
                            .clicked()
                        {
                            action = Some(ComposerAction::Send);
                        }
                    });
                });
        });

    action
}

pub fn unrecognized_slash_command<'a>(
    draft: &'a str,
    commands: &[SlashCommand],
) -> Option<&'a str> {
    let trimmed = draft.trim_start();
    let rest = trimmed.strip_prefix('/')?;
    let name = rest.split_whitespace().next()?;
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let known = commands.iter().any(|cmd| {
        if cmd.native == Some(true) {
            cmd.name == name
        } else {
            cmd.name.eq_ignore_ascii_case(name)
        }
    });
    (!known).then_some(name)
}

fn extract_trailing_at(draft: &str) -> Option<String> {
    let token = draft.split_whitespace().last()?;
    let query = token.strip_prefix('@')?;
    if draft.ends_with(char::is_whitespace) {
        return None;
    }
    Some(query.to_owned())
}

fn replace_trailing_at(draft: &mut String, replacement: &str) {
    if let Some(pos) = draft.rfind('@') {
        draft.truncate(pos);
        draft.push_str(replacement);
        draft.push(' ');
    }
}
