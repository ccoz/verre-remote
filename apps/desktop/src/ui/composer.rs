use std::collections::BTreeMap;

use base64::Engine;
use cpui::{t, IconName, Key, Rect, Shortcut, Ui};
use verre_proto::{
    AgentInfo, ConfigOption, ContentBlock, MentionTarget, QueuedMessage, RateLimit, SlashCommand,
    ThreadStatus,
};

use crate::{theme::semantics, ui::ordered_options};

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
    pub rate_limits: &'a [RateLimit],
    pub has_cwd: bool,
}

pub fn show_composer(ui: &mut Ui<'_>, view: ComposerView<'_>) -> Option<ComposerAction> {
    let mut action = None;
    let theme = ui.theme();
    let sem = semantics(&theme);
    let is_running = view.status == Some(ThreadStatus::Running);
    let can_steer = view.agent.is_some_and(|a| a.capabilities.mid_turn_input);
    let can_attach_image = view.agent.is_some_and(|a| a.capabilities.image_input);

    ui.column()
        .w_fill()
        .items_center()
        .px(24)
        .pb(12)
        .pt(6)
        .bg(theme.background)
        .children(|ui| {
            // Centered column matching timeline's max_w(760)
            ui.column().w_fill().max_w(760).gap(8).children(|ui| {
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
                                            action =
                                                Some(ComposerAction::CancelQueued(q.id.clone()));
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

                if let Some(unknown_cmd) =
                    unrecognized_slash_command(&view.state.draft, view.commands)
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
                            query.is_empty()
                                || t.name.to_lowercase().contains(&query.to_lowercase())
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
                                            .button(format!(
                                                "{}  —  {}",
                                                target.name, target.insert
                                            ))
                                            .icon(IconName::Sparkle)
                                            .small()
                                            .ghost()
                                            .w_fill()
                                            .clicked()
                                        {
                                            replace_trailing_at(
                                                &mut view.state.draft,
                                                &target.insert,
                                            );
                                            view.state.active_at_query = None;
                                        }
                                    });
                                }

                                for path in view.state.file_suggestions.clone().into_iter().take(8)
                                {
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

                // Verre-style rounded floating composer card
                ui.column()
                    .w_fill()
                    .px(14)
                    .pt(12)
                    .pb(10)
                    .gap(8)
                    .bg(sem.composer_bg)
                    .border(1.0, sem.composer_border)
                    .rounded(16)
                    .children(|ui| {
                        let placeholder = if !view.connected {
                            t!("composer-placeholder-disconnected").to_string()
                        } else if is_running && can_steer {
                            t!("composer-placeholder-steer").to_string()
                        } else if is_running {
                            t!("composer-placeholder-queue").to_string()
                        } else if let Some(agent) = view.agent {
                            t!("composer-placeholder-default", agent = agent.name.as_str())
                                .to_string()
                        } else {
                            t!("composer-placeholder-generic").to_string()
                        };

                        let input_res = ui
                            .textarea(&mut view.state.draft)
                            .placeholder(placeholder)
                            .multiline(2)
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

                        // Compact bottom toolbar inside the composer card: [+] [model v] [thinking v] [mode v] ... [↑]
                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                            if can_attach_image
                                && ui
                                    .button(t!("composer-paste-image"))
                                    .icon(IconName::Plus)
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

                            if is_running
                                && ui
                                    .button(t!("composer-stop"))
                                    .icon(IconName::Stop)
                                    .icon_only()
                                    .tooltip(t!("composer-stop"))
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
                            let ready =
                                view.connected && view.state.can_send() && !view.state.sending;
                            let send_btn = ui
                                .button(send_label.to_string())
                                .icon(IconName::ArrowUp)
                                .icon_only()
                                .tooltip(send_label)
                                .small()
                                .loading(view.state.sending)
                                .disabled(!ready);
                            let send_btn = if ready {
                                send_btn.primary()
                            } else {
                                send_btn.outline()
                            };
                            if send_btn.clicked() {
                                action = Some(ComposerAction::Send);
                            }
                        });
                    });

                // Bottom-right rate-limit progress strip (exact match with Verre desktop footer)
                if !view.rate_limits.is_empty() {
                    ui.row()
                        .w_fill()
                        .px(4)
                        .gap(12)
                        .items_center()
                        .children(|ui| {
                            ui.spacer();
                            for (idx, rl) in view.rate_limits.iter().take(3).enumerate() {
                                ui.key(("rl", idx), |ui| {
                                    let pct = rl.used_percent.clamp(0.0, 100.0);
                                    let track = sem.rate_track_bg;
                                    let fill = if pct >= 90.0 {
                                        theme.danger
                                    } else if pct >= 75.0 {
                                        theme.warning
                                    } else {
                                        sem.rate_fill_fg
                                    };
                                    ui.row().gap(6).items_center().children(|ui| {
                                        ui.text(&rl.label).text_sm().muted();
                                        ui.canvas(28, 6).paint(move |p| {
                                            let (w, h) = p.size();
                                            let bar_h = 3.5;
                                            let y = (h - bar_h) * 0.5;
                                            p.rounded(
                                                Rect::new(0.0, y, w, bar_h),
                                                bar_h * 0.5,
                                                track,
                                            );
                                            let fw = (w * (pct as f32 / 100.0)).max(2.0);
                                            p.rounded(
                                                Rect::new(0.0, y, fw, bar_h),
                                                bar_h * 0.5,
                                                fill,
                                            );
                                        });
                                        ui.text(format!("{pct:.0}%")).text_sm().muted().mono();
                                    });
                                });
                            }
                        });
                }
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
