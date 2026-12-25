use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use base64::Engine;
use cpui::{
    t, Bitmap, Color, FileDialog, FileDialogOutcome, IconName, Key, LineCap, LineJoin, Path, Rect,
    Shortcut, Side, Sizing, StrokeStyle, Ui,
};
use verre_proto::{
    AgentInfo, AuthState, ConfigCategory, ConfigChoice, ConfigOption, ContentBlock, MentionTarget,
    Project, QueuedMessage, RateLimit, SlashCommand, ThreadStatus, ThreadUsage,
};

use crate::hosts::now_ms;
use crate::theme::{semantics, SemanticColors};
use crate::ui::{
    draw_agent_badge, draw_brain_icon, draw_project_monogram, normalize_path, short_path,
    tilde_path,
};

const COMPOSER_FILE_DIALOG_KEY: &str = "composer-attach-files";
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ImageAttachment {
    pub label: String,
    pub mime_type: String,
    pub base64: String,
    pub preview: Option<Bitmap>,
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
    pub in_flight_message_id: Option<String>,
    pub composer_focused: bool,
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
        self.in_flight_message_id = None;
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

    /// Restores a previous message's content blocks back into the composer for editing.
    /// Returns `false` if any image block lacked inline data and could not be restored.
    pub fn restore_from_blocks(&mut self, content: &[ContentBlock]) -> bool {
        self.clear_after_send();
        let mut text_parts = Vec::new();
        let mut all_images_restored = true;
        for block in content {
            match block {
                ContentBlock::Text { text } => {
                    if !text.is_empty() {
                        text_parts.push(text.as_str());
                    }
                }
                ContentBlock::File { path, .. } => {
                    if !self.file_mentions.iter().any(|p| p == path) {
                        self.file_mentions.push(path.clone());
                    }
                }
                ContentBlock::Image {
                    mime_type, data, ..
                } => {
                    if let Some(b64) = data {
                        let preview = base64::engine::general_purpose::STANDARD
                            .decode(b64)
                            .ok()
                            .and_then(|bytes| match mime_type.as_str() {
                                "image/png" => Bitmap::from_png(&bytes).ok(),
                                "image/jpeg" | "image/jpg" => Bitmap::from_jpeg(&bytes).ok(),
                                "image/webp" => Bitmap::from_webp(&bytes).ok(),
                                _ => None,
                            });
                        let idx = self.images.len() + 1;
                        self.images.push(ImageAttachment {
                            label: format!("Image {idx}"),
                            mime_type: mime_type.clone(),
                            base64: b64.clone(),
                            preview,
                        });
                    } else {
                        all_images_restored = false;
                    }
                }
            }
        }
        self.draft = text_parts.join("\n");
        all_images_restored
    }
}

pub enum ComposerAction {
    Send,
    CancelSend,
    Interrupt,
    CancelQueued(String),
    RecoverSend,
    SendAnyway,
    DismissRecovery,
    SetOption { option_id: String, value: String },
    PrepareNewOptions,
    QueryFiles(String),
    SelectAgent(String),
    RefreshAgents,
    SelectProject(Option<String>),
    AddFolder,
}

/// Optional New Thread pickers embedded into the Composer matching Verre's `NewThread.tsx`:
/// leading `AgentPicker` inside the bottom toolbar + `ProjectPicker` below the composer card.
pub struct NewThreadComposerControls<'a> {
    pub agents: &'a [AgentInfo],
    pub selected_agent_id: &'a str,
    pub projects: &'a [Project],
    pub selected_cwd: Option<&'a str>,
    pub home_dir: Option<&'a str>,
    pub can_manage_host: bool,
    pub project_search: &'a mut String,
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
    pub usage: Option<&'a ThreadUsage>,
    pub rate_limits: &'a [RateLimit],
    pub active_model: Option<&'a str>,
    pub has_cwd: bool,
    pub new_thread: Option<NewThreadComposerControls<'a>>,
}

const DANGER_TERMS: &[&str] = &[
    "bypass",
    "yolo",
    "danger",
    "full-access",
    "full_access",
    "full access",
    "unrestricted",
    "autonomous",
    "dontask",
    "dont-ask",
    "skip-permissions",
    "skip_permissions",
    "trust-all",
    "allow-all",
    "turbo",
];

/// Mirrors native Verre's `isDangerChoice` so modes that relax safeguards (e.g. Turbo, Bypass,
/// Full Access) always surface the amber warning shield consistently across agents.
pub fn is_danger_choice(option: &ConfigOption, choice: &ConfigChoice) -> bool {
    if choice.danger {
        return true;
    }
    let key = format!("{} {}", option.id, option.name).to_ascii_lowercase();
    let governs = option.category == ConfigCategory::Mode
        || [
            "mode",
            "perm",
            "approval",
            "sandbox",
            "autopilot",
            "trust",
            "safety",
            "policy",
        ]
        .iter()
        .any(|kw| key.contains(kw));
    if !governs {
        return false;
    }
    let val = choice.value.trim().to_ascii_lowercase();
    let name = choice.name.trim().to_ascii_lowercase();
    if key.contains("approval") && val == "never" {
        return true;
    }
    if key.contains("autopilot")
        && [val.as_str(), name.as_str()]
            .iter()
            .any(|t| matches!(*t, "on" | "true" | "enabled" | "always"))
    {
        return true;
    }
    DANGER_TERMS
        .iter()
        .any(|term| val.contains(term) || name.contains(term))
}

fn readable_choice_label(choice: &ConfigChoice) -> String {
    let raw = choice.name.as_str();
    if raw != choice.value
        || raw.is_empty()
        || !raw.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return raw.to_owned();
    }
    let mut words = String::with_capacity(raw.len() + 4);
    let mut prev_lower_or_digit = false;
    for ch in raw.chars() {
        if ch == '_' || ch == '-' {
            if !words.ends_with(' ') {
                words.push(' ');
            }
            prev_lower_or_digit = false;
        } else if ch.is_ascii_uppercase() && prev_lower_or_digit {
            words.push(' ');
            words.push(ch.to_ascii_lowercase());
            prev_lower_or_digit = true;
        } else {
            words.push(ch.to_ascii_lowercase());
            prev_lower_or_digit = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        }
    }
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => raw.to_owned(),
    }
}

struct PreparedChoice<'a> {
    choice: &'a ConfigChoice,
    label: String,
    section: String,
    danger: bool,
}

fn prepare_choices(option: &ConfigOption) -> Vec<PreparedChoice<'_>> {
    let suffixed = option.choices.len() > 1
        && option
            .choices
            .iter()
            .all(|c| c.group.is_none() && c.name.contains(" · "));
    option
        .choices
        .iter()
        .map(|choice| {
            let danger = is_danger_choice(option, choice);
            if let Some(group) = &choice.group {
                PreparedChoice {
                    choice,
                    label: readable_choice_label(choice),
                    section: group.clone(),
                    danger,
                }
            } else if suffixed {
                if let Some((head, tail)) = choice.name.rsplit_once(" · ") {
                    PreparedChoice {
                        choice,
                        label: head.to_owned(),
                        section: tail.to_owned(),
                        danger,
                    }
                } else {
                    PreparedChoice {
                        choice,
                        label: readable_choice_label(choice),
                        section: String::new(),
                        danger,
                    }
                }
            } else {
                PreparedChoice {
                    choice,
                    label: readable_choice_label(choice),
                    section: String::new(),
                    danger,
                }
            }
        })
        .collect()
}

/// Orders composer options into Verre's fixed canonical primary slots:
/// `model -> thought_level -> primary mode -> approvalPolicy -> active danger`.
/// Remaining selectable options go into the overflow menu.
pub fn partition_options<'a>(
    options: &'a [ConfigOption],
    overrides: Option<&BTreeMap<String, String>>,
) -> (Vec<&'a ConfigOption>, Vec<&'a ConfigOption>) {
    let selectable: Vec<&ConfigOption> = options.iter().filter(|o| !o.choices.is_empty()).collect();
    let mut primary = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut push = |opt: Option<&'a ConfigOption>| {
        if let Some(opt) = opt {
            if seen.insert(opt.id.as_str()) {
                primary.push(opt);
            }
        }
    };

    let modes: Vec<&ConfigOption> = selectable
        .iter()
        .copied()
        .filter(|o| o.category == ConfigCategory::Mode)
        .collect();
    let primary_mode = modes
        .iter()
        .copied()
        .find(|o| {
            let id = o.id.to_ascii_lowercase();
            id.contains("permission") || id.contains("sandbox")
        })
        .or_else(|| modes.first().copied());
    let approval_mode = modes
        .iter()
        .copied()
        .find(|o| o.id == "approvalPolicy" && primary_mode.is_none_or(|pm| pm.id != o.id));

    push(
        selectable
            .iter()
            .copied()
            .find(|o| o.category == ConfigCategory::Model),
    );
    push(
        selectable
            .iter()
            .copied()
            .find(|o| o.category == ConfigCategory::ThoughtLevel),
    );
    push(primary_mode);
    push(approval_mode);

    for opt in &selectable {
        let current_val = overrides
            .and_then(|m| m.get(&opt.id))
            .map(String::as_str)
            .unwrap_or(opt.current_value.as_str());
        if opt
            .choices
            .iter()
            .any(|c| c.value == current_val && is_danger_choice(opt, c))
        {
            push(Some(*opt));
        }
    }

    let mut extra: Vec<&ConfigOption> = selectable
        .iter()
        .copied()
        .filter(|o| !seen.contains(o.id.as_str()))
        .collect();
    extra.sort_by_key(|o| {
        if o.category == ConfigCategory::Mode {
            0
        } else {
            1
        }
    });

    (primary, extra)
}

/// Shortens rate-limit labels the same way native Verre's `shortLimitLabel` does:
/// `"Gemini Models (7d)"` -> `"Gemini 7d"`, `"codex (5h)"` -> `"5h"`, `"weekly"` -> `"7d"`.
pub fn short_limit_label(label: &str, siblings: &[&str]) -> String {
    let parts = short_parts(label);
    let Some(group) = parts.group else {
        return parts.window;
    };
    let clash = siblings
        .iter()
        .any(|&other| other != label && short_parts(other).short == parts.short);
    if clash {
        format!("{group} {}", parts.window)
    } else {
        parts.short
    }
}

struct ShortParts {
    window: String,
    group: Option<String>,
    short: String,
}

fn short_parts(label: &str) -> ShortParts {
    let trimmed = label.trim();
    if let Some(open) = trimmed.rfind('(') {
        if trimmed.ends_with(')') && open > 0 {
            let group = trimmed[..open].trim();
            let inner = trimmed[open + 1..trimmed.len() - 1].trim();
            let window = short_window(inner);
            if !group.is_empty() {
                let short = if group.contains(char::is_whitespace) {
                    let first = group.split_whitespace().next().unwrap_or(group);
                    format!("{first} {window}")
                } else {
                    window.clone()
                };
                return ShortParts {
                    window,
                    group: Some(group.to_owned()),
                    short,
                };
            }
        }
    }
    let window = short_window(trimmed);
    ShortParts {
        short: window.clone(),
        window,
        group: None,
    }
}

fn short_window(inner: &str) -> String {
    let lower = inner.trim().to_ascii_lowercase();
    if lower == "weekly" {
        return "7d".into();
    }
    if lower == "daily" {
        return "1d".into();
    }
    let normalized = lower.replace(['_', '-'], " ");
    let mut parts = normalized.split_whitespace();
    if let Some(first) = parts.next() {
        let rest: Vec<&str> = parts.collect();
        if let Some(num) = parse_word_or_number(first) {
            if let Some(&unit) = rest.first() {
                let suffix = match unit {
                    "m" | "min" | "mins" | "minute" | "minutes" => Some('m'),
                    "h" | "hr" | "hrs" | "hour" | "hours" => Some('h'),
                    "d" | "day" | "days" => Some('d'),
                    "w" | "wk" | "wks" | "week" | "weeks" => Some('w'),
                    _ => None,
                };
                if let Some(s) = suffix {
                    if rest.len() > 1 {
                        return format!("{num}{s} {}", rest[1..].join(" "));
                    }
                    return format!("{num}{s}");
                }
            }
        }
        // Compact forms like "5h", "7d", "5hours"
        let digits: String = first.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && rest.is_empty() {
            let unit = &first[digits.len()..];
            let suffix = match unit {
                "m" | "min" | "mins" | "minute" | "minutes" => Some('m'),
                "h" | "hr" | "hrs" | "hour" | "hours" => Some('h'),
                "d" | "day" | "days" => Some('d'),
                "w" | "wk" | "wks" | "week" | "weeks" => Some('w'),
                _ => None,
            };
            if let Some(s) = suffix {
                return format!("{digits}{s}");
            }
        }
    }
    inner.trim().to_owned()
}

fn parse_word_or_number(s: &str) -> Option<u32> {
    match s {
        "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        "eight" => Some(8),
        "nine" => Some(9),
        "ten" => Some(10),
        "twelve" => Some(12),
        other => other.parse::<u32>().ok(),
    }
}

/// The two most constrained rate-limit windows, preserved in the order reported by the agent.
fn headline_limits<'a>(limits: &[&'a RateLimit]) -> Vec<&'a RateLimit> {
    if limits.len() <= 2 {
        return limits.to_vec();
    }
    let mut ranked: Vec<(usize, f64)> = limits
        .iter()
        .enumerate()
        .map(|(i, l)| (i, l.used_percent))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut keep: Vec<usize> = ranked.into_iter().take(2).map(|(i, _)| i).collect();
    keep.sort_unstable();
    keep.into_iter().map(|i| limits[i]).collect()
}

const MODEL_TIER_TOKENS: &[&str] = &[
    "pro", "flash", "lite", "ultra", "opus", "sonnet", "haiku", "spark", "mini",
];

fn tokenize_model_text(text: &str) -> Vec<String> {
    text.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|tok| !tok.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn extract_model_families(text: &str) -> HashSet<&'static str> {
    let mut families = HashSet::new();
    for tok in tokenize_model_text(text) {
        if tok == "gemini" || tok.starts_with("gemini") {
            families.insert("gemini");
        } else if tok == "claude"
            || tok.starts_with("claude")
            || matches!(tok.as_str(), "opus" | "sonnet" | "haiku")
        {
            families.insert("claude");
        } else if tok == "gpt"
            || tok.starts_with("gpt")
            || matches!(tok.as_str(), "codex" | "openai" | "o1" | "o3" | "o4")
        {
            families.insert("gpt");
        } else if tok == "deepseek" {
            families.insert("deepseek");
        } else if tok == "qwen" {
            families.insert("qwen");
        } else if matches!(tok.as_str(), "kimi" | "moonshot") {
            families.insert("kimi");
        } else if matches!(tok.as_str(), "glm" | "zhipu") {
            families.insert("glm");
        } else if tok == "minimax" {
            families.insert("minimax");
        } else if tok == "llama" {
            families.insert("llama");
        } else if tok == "mistral" {
            families.insert("mistral");
        } else if tok == "grok" {
            families.insert("grok");
        }
    }
    families
}

fn extract_model_tiers(text: &str) -> HashSet<String> {
    tokenize_model_text(text)
        .into_iter()
        .filter(|tok| MODEL_TIER_TOKENS.contains(&tok.as_str()))
        .collect()
}

/// Resolves the active session's model name/value string for filtering inline rate-limit chips.
pub fn resolve_active_model_text(
    options: &[ConfigOption],
    selected_overrides: Option<&BTreeMap<String, String>>,
    fallback_model: Option<&str>,
) -> Option<String> {
    if let Some(model_opt) = options.iter().find(|o| o.category == ConfigCategory::Model) {
        let cur_val = selected_overrides
            .and_then(|m| m.get(&model_opt.id))
            .map(String::as_str)
            .unwrap_or(model_opt.current_value.as_str());
        let choice_name = model_opt
            .choices
            .iter()
            .find(|c| c.value == cur_val)
            .map(|c| c.name.as_str());
        let combined = match (choice_name, (!cur_val.trim().is_empty()).then_some(cur_val)) {
            (Some(name), Some(val)) if name != val => format!("{name} {val}"),
            (Some(name), _) => name.to_owned(),
            (None, Some(val)) => val.to_owned(),
            (None, None) => String::new(),
        };
        let trimmed = combined.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    fallback_model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(ToOwned::to_owned)
}

/// Filters rate-limit buckets to those relevant to the active session's model family (e.g. Gemini),
/// falling back to all limits when limits are model-agnostic or no bucket matches.
pub fn filter_limits_for_model<'a>(
    limits: &'a [RateLimit],
    active_model: Option<&str>,
) -> Vec<&'a RateLimit> {
    if limits.len() <= 1 {
        return limits.iter().collect();
    }
    let Some(model) = active_model.map(str::trim).filter(|m| !m.is_empty()) else {
        return limits.iter().collect();
    };
    let active_families = extract_model_families(model);
    let active_tiers = extract_model_tiers(model);
    if active_families.is_empty() && active_tiers.is_empty() {
        return limits.iter().collect();
    }

    let annotated: Vec<(&RateLimit, HashSet<&'static str>, HashSet<String>)> = limits
        .iter()
        .map(|rl| {
            let hay = format!("{} {}", rl.label, rl.detail.as_deref().unwrap_or(""));
            (rl, extract_model_families(&hay), extract_model_tiers(&hay))
        })
        .collect();
    let has_model_tagged = annotated
        .iter()
        .any(|(_, fams, tiers)| !fams.is_empty() || !tiers.is_empty());
    if !has_model_tagged {
        return limits.iter().collect();
    }

    let family_matched: Vec<(&RateLimit, HashSet<&'static str>, HashSet<String>)> = annotated
        .into_iter()
        .filter(|(_, fams, tiers)| {
            if !fams.is_empty() {
                fams.iter().any(|f| active_families.contains(f))
            } else if !tiers.is_empty() {
                tiers.iter().any(|t| active_tiers.contains(t))
            } else {
                true
            }
        })
        .collect();
    if family_matched.is_empty() {
        return limits.iter().collect();
    }

    let has_tier_match = !active_tiers.is_empty()
        && family_matched
            .iter()
            .any(|(_, _, tiers)| tiers.iter().any(|t| active_tiers.contains(t)));
    let refined: Vec<&RateLimit> = if has_tier_match {
        family_matched
            .iter()
            .filter(|(_, _, tiers)| {
                tiers.is_empty() || tiers.iter().any(|t| active_tiers.contains(t))
            })
            .map(|(rl, _, _)| *rl)
            .collect()
    } else {
        family_matched.iter().map(|(rl, _, _)| *rl).collect()
    };
    if refined.is_empty() {
        limits.iter().collect()
    } else {
        refined
    }
}

pub fn show_composer(ui: &mut Ui<'_>, view: ComposerView<'_>) -> Option<ComposerAction> {
    let mut action = None;
    let theme = ui.theme();
    let sem = semantics(&theme);
    let is_running = view.status == Some(ThreadStatus::Running);
    let can_steer = view.agent.is_some_and(|a| a.capabilities.mid_turn_input);
    let can_attach_image = view.agent.is_some_and(|a| a.capabilities.image_input);
    let agent_name = view.agent.map(|a| a.name.as_str()).unwrap_or("Agent");

    // Process results from the native OS file picker opened by '+'
    match ui.file_dialog_outcome(COMPOSER_FILE_DIALOG_KEY) {
        Some(FileDialogOutcome::Chosen(paths)) => {
            let owned = paths.to_vec();
            attach_local_files(&owned, view.state, can_attach_image, agent_name, ui);
        }
        Some(FileDialogOutcome::Unavailable) => {
            ui.toast(t!("composer-file-dialog-unavailable")).warning();
        }
        _ => {}
    }

    // Accept image files dropped onto the window while a resumable composer is active
    if view.resumable && !ui.input().dropped.is_empty() {
        let dropped = ui.input().dropped.clone();
        attach_local_files(&dropped, view.state, can_attach_image, agent_name, ui);
    }

    ui.column()
        .w_fill()
        .items_center()
        .px(24)
        .pb(10)
        .pt(4)
        .bg(theme.background)
        .children(|ui| {
            // Centered column matching timeline's max_w(760)
            ui.column().w_fill().max_w(760).gap(6).children(|ui| {
                if !view.queue.is_empty() {
                    ui.column()
                        .w_fill()
                        .p(8)
                        .gap(4)
                        .bg(theme.muted)
                        .rounded_md()
                        .children(|ui| {
                            let header = if is_running {
                                t!("composer-queued", count = view.queue.len())
                            } else {
                                t!("composer-queue-held", count = view.queue.len())
                            };
                            ui.text(header).text_sm().font_semibold().muted();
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

                let slash_matches: Vec<&SlashCommand> = if !view.commands.is_empty() {
                    if let Some(q) = slash_command_query(&view.state.draft) {
                        let q_lower = q.to_lowercase();
                        view.commands
                            .iter()
                            .filter(|c| c.leaves_thread != Some(true))
                            .filter(|c| {
                                q_lower.is_empty()
                                    || c.name.to_lowercase().contains(&q_lower)
                                    || c.description
                                        .as_deref()
                                        .is_some_and(|d| d.to_lowercase().contains(&q_lower))
                            })
                            .take(8)
                            .collect()
                    } else {
                        Vec::new()
                    }
                } else {
                    Vec::new()
                };
                let completing_slash = !slash_matches.is_empty();
                let leaving_cmd = leaving_slash_command(&view.state.draft, view.commands);
                let send_blocked_by_command = leaving_cmd.is_some();

                if let Some(cmd_name) = leaving_cmd {
                    ui.alert(t!("composer-leaves-thread", name = cmd_name))
                        .warning();
                } else if !completing_slash {
                    if let Some(unknown_cmd) =
                        unrecognized_slash_command(&view.state.draft, view.commands)
                    {
                        ui.alert(t!("composer-unknown-command", name = unknown_cmd))
                            .warning();
                    }
                }

                if completing_slash {
                    ui.column()
                        .w_fill()
                        .p(6)
                        .gap(2)
                        .bg_surface()
                        .bordered()
                        .rounded(12)
                        .children(|ui| {
                            ui.row().w_fill().px(6).py(2).items_center().children(|ui| {
                                ui.text(t!("composer-commands-header"))
                                    .text_sm()
                                    .muted()
                                    .font_medium();
                            });
                            for cmd in slash_matches {
                                ui.key(("cmd", &cmd.name), |ui| {
                                    let (_, resp) = ui
                                        .row()
                                        .w_fill()
                                        .min_w(0)
                                        .px(8)
                                        .py(5)
                                        .gap(8)
                                        .rounded(6)
                                        .items_center()
                                        .hover(|s| s.bg(theme.muted))
                                        .children_with_response(|ui| {
                                            ui.text(format!("/{}", cmd.name))
                                                .mono()
                                                .text_sm()
                                                .font_medium();
                                            if let Some(hint) = cmd
                                                .input_hint
                                                .as_deref()
                                                .filter(|s| !s.trim().is_empty())
                                            {
                                                ui.text(hint).mono().text_sm().muted();
                                            }
                                            if let Some(desc) = cmd
                                                .description
                                                .as_deref()
                                                .filter(|s| !s.trim().is_empty())
                                            {
                                                ui.text(desc).text_sm().muted().truncate().w_fill();
                                            }
                                        });
                                    if resp.clicked() {
                                        view.state.draft = format!("/{} ", cmd.name);
                                    }
                                });
                            }
                        });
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

                // Native Verre floating rounded composer card (rounded-2xl, hairline border, soft shadow)
                ui.column()
                    .w_fill()
                    .bg(sem.composer_bg)
                    .border(1.0, sem.composer_border)
                    .rounded(20)
                    .shadow(4, 1, theme.shadow)
                    .children(|ui| {
                        // Attached files / images sit inside the top of the card like native Verre
                        if !view.state.file_mentions.is_empty() || !view.state.images.is_empty() {
                            ui.flow().w_fill().px(14).pt(12).gap(6).children(|ui| {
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
                                        ui.row()
                                            .gap(6)
                                            .px(6)
                                            .py(4)
                                            .bg(theme.muted)
                                            .rounded(8)
                                            .items_center()
                                            .children(|ui| {
                                                if let Some(bmp) = &img.preview {
                                                    ui.image(bmp)
                                                        .w(Sizing::Fixed(28.0))
                                                        .h(Sizing::Fixed(28.0));
                                                } else {
                                                    ui.icon(IconName::Image)
                                                        .size(14)
                                                        .text_color(theme.muted_foreground);
                                                }
                                                ui.text(&img.label).text_sm().truncate();
                                                if ui
                                                    .button(t!("action-close"))
                                                    .icon(IconName::Close)
                                                    .icon_only()
                                                    .tooltip(t!("action-close"))
                                                    .small()
                                                    .ghost()
                                                    .clicked()
                                                {
                                                    remove_img = Some(idx);
                                                }
                                            });
                                    });
                                }
                                if let Some(idx) = remove_img {
                                    view.state.images.remove(idx);
                                }
                            });
                        }

                        // Borderless multiline input area (px-4 pt-3.5 pb-1)
                        ui.column().w_fill().px(16).pt(14).pb(6).children(|ui| {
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

                            // Enter sends the message; Ctrl+Enter / Cmd+Enter / Shift+Enter
                            // passes through to the multiline textarea to insert a newline.
                            let plain_enter =
                                ui.input().shortcuts.contains(&Shortcut::new(Key::Enter));
                            let newline_enter = ui
                                .input()
                                .shortcuts
                                .contains(&Shortcut::new(Key::Enter).ctrl())
                                || ui
                                    .input()
                                    .shortcuts
                                    .contains(&Shortcut::command(Key::Enter))
                                || ui
                                    .input()
                                    .shortcuts
                                    .contains(&Shortcut::new(Key::Enter).shift());
                            if view.state.composer_focused
                                && ui.input().preedit.is_empty()
                                && plain_enter
                                && !newline_enter
                            {
                                ui.take_key(Key::Enter);
                                if view.connected
                                    && view.state.can_send()
                                    && !view.state.sending
                                    && !send_blocked_by_command
                                {
                                    action = Some(ComposerAction::Send);
                                }
                            }

                            let input_res = ui
                                .textarea(&mut view.state.draft)
                                .placeholder(&placeholder)
                                .aria_label(&placeholder)
                                .multiline(2)
                                .max_rows(8)
                                .unframed()
                                .w_fill()
                                .response();

                            view.state.composer_focused = input_res.focused();

                            // Direct Ctrl+V / Cmd+V clipboard image paste inside the input box
                            if input_res.pasted() {
                                if let Some(clip) = ui.clipboard_image() {
                                    if !can_attach_image {
                                        ui.toast(t!("composer-no-images", agent = agent_name));
                                    } else if clip.png().len() <= MAX_IMAGE_BYTES {
                                        let b64 = base64::engine::general_purpose::STANDARD
                                            .encode(clip.png());
                                        let preview = Bitmap::from_png(clip.png()).ok();
                                        let n = view.state.images.len() + 1;
                                        view.state.images.push(ImageAttachment {
                                            label: format!("clipboard-{n}.png"),
                                            mime_type: "image/png".into(),
                                            base64: b64,
                                            preview,
                                        });
                                        ui.toast(t!("composer-attached-image"));
                                    } else {
                                        ui.toast(t!("composer-image-too-large")).warning();
                                    }
                                }
                            }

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
                        });

                        // Bottom controls row: [+] [Model v] [Brain High v] [ShieldOff Turbo v] ... [(↑)]
                        ui.row()
                            .w_fill()
                            .px(10)
                            .pt(2)
                            .pb(10)
                            .gap(4)
                            .items_center()
                            .children(|ui| {
                                // '+' directly opens the native OS file picker dialog
                                let (_, plus_resp) = ui
                                    .row()
                                    .w(28)
                                    .h(28)
                                    .rounded(8)
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(theme.muted))
                                    .children_with_response(|ui| {
                                        ui.icon(IconName::Plus)
                                            .size(16)
                                            .text_color(theme.muted_foreground);
                                    });
                                ui.tooltip_with(&plus_resp, t!("composer-add-tooltip"))
                                    .side(Side::Top);
                                if plus_resp.clicked() {
                                    if !can_attach_image {
                                        ui.toast(t!("composer-no-images", agent = agent_name));
                                    } else {
                                        let dialog = FileDialog::open_files()
                                            .title(t!("composer-pick-files-title").to_string())
                                            .filter(
                                                t!("composer-filter-images").to_string(),
                                                &["png", "jpg", "jpeg", "gif", "webp"],
                                            );
                                        ui.show_file_dialog(COMPOSER_FILE_DIALOG_KEY, dialog);
                                    }
                                }

                                // Leading AgentPicker on New Thread (matches Verre's NewThread.tsx)
                                if let Some(ctrl) = view.new_thread.as_ref() {
                                    render_agent_picker(ui, ctrl, view.agent, &mut action);
                                }

                                // Borderless inline option pickers matching native Verre OptionPicker
                                let (primary_opts, extra_opts) =
                                    partition_options(view.options, view.selected_overrides);

                                for opt in primary_opts {
                                    ui.key(&opt.id, |ui| {
                                        if let Some(val) = render_option_picker(
                                            ui,
                                            opt,
                                            view.selected_overrides,
                                            &sem,
                                        ) {
                                            action = Some(ComposerAction::SetOption {
                                                option_id: opt.id.clone(),
                                                value: val,
                                            });
                                        }
                                    });
                                }

                                if !extra_opts.is_empty() {
                                    let (_, more_resp) = ui
                                        .row()
                                        .w(28)
                                        .h(28)
                                        .rounded(8)
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(theme.muted))
                                        .children_with_response(|ui| {
                                            ui.icon(IconName::Settings)
                                                .size(15)
                                                .text_color(theme.muted_foreground);
                                        });
                                    ui.tooltip_with(&more_resp, t!("composer-more-options"))
                                        .side(Side::Top);
                                    ui.dropdown_menu(&more_resp).side(Side::Top).children(|ui| {
                                        for opt in &extra_opts {
                                            ui.key(&opt.id, |ui| {
                                                let current_val = view
                                                    .selected_overrides
                                                    .and_then(|m| m.get(&opt.id))
                                                    .map(String::as_str)
                                                    .unwrap_or(opt.current_value.as_str());
                                                let prepared = prepare_choices(opt);
                                                ui.submenu(&opt.name).children(|ui| {
                                                    for choice in &prepared {
                                                        let selected =
                                                            choice.choice.value == current_val;
                                                        let mut item = ui
                                                            .menu_item(&choice.label)
                                                            .checked(selected);
                                                        if let Some(desc) =
                                                            &choice.choice.description
                                                        {
                                                            item = item.description(desc);
                                                        }
                                                        if choice.danger {
                                                            item = item.icon(IconName::Warning);
                                                        }
                                                        if item.clicked() {
                                                            action =
                                                                Some(ComposerAction::SetOption {
                                                                    option_id: opt.id.clone(),
                                                                    value: choice
                                                                        .choice
                                                                        .value
                                                                        .clone(),
                                                                });
                                                        }
                                                    }
                                                });
                                            });
                                        }
                                    });
                                }

                                if view.needs_session_for_options {
                                    let (_, load_resp) = ui
                                        .row()
                                        .h(28)
                                        .px(8)
                                        .gap(5)
                                        .rounded(8)
                                        .items_center()
                                        .hover(|s| s.bg(theme.muted))
                                        .children_with_response(|ui| {
                                            ui.icon(IconName::Settings)
                                                .size(14)
                                                .text_color(theme.muted_foreground);
                                            ui.text(t!("composer-load-options")).text_sm().muted();
                                        });
                                    if load_resp.clicked() {
                                        action = Some(ComposerAction::PrepareNewOptions);
                                    }
                                }

                                ui.spacer();

                                // Right-side circular stop / cancel-send & send buttons matching native Verre
                                ui.row().gap(6).items_center().children(|ui| {
                                    let can_cancel_send = view.state.sending
                                        && view.state.in_flight_message_id.is_some();
                                    if can_cancel_send || is_running {
                                        let (_, stop_resp) = ui
                                            .row()
                                            .w(34)
                                            .h(34)
                                            .rounded(17)
                                            .bg(theme.danger)
                                            .items_center()
                                            .justify_center()
                                            .children_with_response(|ui| {
                                                ui.canvas(12, 12).paint(|p| {
                                                    p.rounded(
                                                        Rect::new(2.0, 2.0, 8.0, 8.0),
                                                        1.5,
                                                        Color::hex(0xffffff),
                                                    );
                                                });
                                            });
                                        let tip = if can_cancel_send {
                                            t!("composer-cancel-send")
                                        } else {
                                            t!("composer-stop")
                                        };
                                        ui.tooltip_with(&stop_resp, tip).side(Side::Top);
                                        if stop_resp.clicked() {
                                            action = Some(if can_cancel_send {
                                                ComposerAction::CancelSend
                                            } else {
                                                ComposerAction::Interrupt
                                            });
                                        }
                                    }

                                    let has_content = view.state.can_send();
                                    if (!is_running && !can_cancel_send) || has_content {
                                        let send_label = if is_running && can_steer {
                                            t!("composer-steer")
                                        } else if is_running {
                                            t!("composer-queue")
                                        } else {
                                            t!("composer-send")
                                        };
                                        let ready = view.connected
                                            && has_content
                                            && !view.state.sending
                                            && !send_blocked_by_command;
                                        let bg = if ready {
                                            theme.accent
                                        } else {
                                            sem.send_idle_bg
                                        };
                                        let fg = if ready {
                                            Color::hex(0xffffff)
                                        } else {
                                            sem.send_idle_fg
                                        };
                                        let hover_bg = if ready {
                                            theme.accent_hover
                                        } else {
                                            sem.send_idle_bg
                                        };
                                        let (_, send_resp) = ui
                                            .row()
                                            .w(34)
                                            .h(34)
                                            .rounded(17)
                                            .bg(bg)
                                            .hover(|s| s.bg(hover_bg))
                                            .items_center()
                                            .justify_center()
                                            .children_with_response(|ui| {
                                                if view.state.sending {
                                                    ui.spinner().size(14);
                                                } else {
                                                    ui.icon(IconName::ArrowUp)
                                                        .size(16)
                                                        .text_color(fg);
                                                }
                                            });
                                        ui.tooltip_with(&send_resp, send_label).side(Side::Top);
                                        if ready && send_resp.clicked() {
                                            action = Some(ComposerAction::Send);
                                        }
                                    }
                                });
                            });
                    });

                // Bottom footer strip: left ProjectPicker (on New Thread) + right context size & rate-limits popovers
                let context_stats = context_meter_stats(view.usage);
                if view.new_thread.is_some()
                    || context_stats.is_some()
                    || !view.rate_limits.is_empty()
                {
                    let active_model_text = resolve_active_model_text(
                        view.options,
                        view.selected_overrides,
                        view.active_model,
                    );
                    let model_filtered =
                        filter_limits_for_model(view.rate_limits, active_model_text.as_deref());
                    let all_labels: Vec<&str> =
                        view.rate_limits.iter().map(|r| r.label.as_str()).collect();
                    let shown = headline_limits(&model_filtered);
                    let hidden_count = view.rate_limits.len().saturating_sub(shown.len());
                    let filtered_subset = model_filtered.len() < view.rate_limits.len();
                    let active_limit_labels: HashSet<&str> = if filtered_subset {
                        model_filtered.iter().map(|r| r.label.as_str()).collect()
                    } else {
                        HashSet::new()
                    };
                    ui.row()
                        .w_fill()
                        .px(4)
                        .pt(2)
                        .gap(10)
                        .items_center()
                        .children(|ui| {
                            if let Some(ctrl) = view.new_thread {
                                render_project_picker(ui, ctrl, &mut action);
                            }
                            ui.spacer();
                            if let Some(ctx) = context_stats {
                                let percent = ctx.percent;
                                let ratio = (percent.unwrap_or(0) as f32 / 100.0).clamp(0.0, 1.0);
                                let track_ring = theme.muted_foreground.alpha(0.28);
                                let (ring_color, val_color) = match percent {
                                    Some(p) if p >= 90 => (theme.danger, theme.danger),
                                    Some(p) if p >= 80 => (theme.warning, sem.warning_fg),
                                    _ => (theme.muted_foreground, theme.foreground.alpha(0.84)),
                                };
                                let inline_value =
                                    match (percent, ctx.used_tokens, ctx.window_tokens) {
                                        (Some(p), Some(u), Some(w)) => {
                                            format!(
                                                "{p}% · {}/{}",
                                                format_tokens(u),
                                                format_tokens(w)
                                            )
                                        }
                                        (Some(p), _, _) => format!("{p}%"),
                                        (None, Some(u), _) => format_tokens(u),
                                        (None, None, _) => String::new(),
                                    };
                                let (_, ctx_resp) = ui
                                    .row()
                                    .px(6)
                                    .py(3)
                                    .gap(5)
                                    .rounded_md()
                                    .items_center()
                                    .hover(|s| s.bg(theme.muted))
                                    .children_with_response(|ui| {
                                        ui.canvas(14, 14).paint(move |p| {
                                            let (w, h) = p.size();
                                            let cx = w * 0.5;
                                            let cy = h * 0.5;
                                            let r = (w.min(h) * 0.5 - 1.5).max(3.0);
                                            let sw = 2.1;
                                            p.circle((cx, cy), r, sw, track_ring);
                                            if ratio > 0.0 {
                                                let sweep = ratio * std::f32::consts::TAU;
                                                let steps = ((24.0 * ratio).ceil() as usize).max(2);
                                                let mut path = Path::new();
                                                for i in 0..=steps {
                                                    let angle = -std::f32::consts::FRAC_PI_2
                                                        + sweep * (i as f32 / steps as f32);
                                                    let x = cx + r * angle.cos();
                                                    let y = cy + r * angle.sin();
                                                    if i == 0 {
                                                        path.move_to(x, y);
                                                    } else {
                                                        path.line_to(x, y);
                                                    }
                                                }
                                                p.stroke_path(
                                                    &path,
                                                    StrokeStyle::new(sw)
                                                        .cap(LineCap::Round)
                                                        .join(LineJoin::Round),
                                                    ring_color,
                                                );
                                            }
                                        });
                                        ui.text(t!("composer-context-short")).text_sm().muted();
                                        if !inline_value.is_empty() {
                                            ui.text(&inline_value)
                                                .text_sm()
                                                .font_medium()
                                                .text_color(val_color);
                                        }
                                    });
                                let tooltip_text =
                                    match (percent, ctx.used_tokens, ctx.window_tokens) {
                                        (Some(p), Some(used_tokens), Some(window_tokens)) => {
                                            let used_fmt = format_tokens(used_tokens);
                                            let win_fmt = format_tokens(window_tokens);
                                            format!(
                                                "{} · {}",
                                                t!("composer-context-used", n = p),
                                                t!(
                                                    "composer-context-tokens",
                                                    used = used_fmt.as_str(),
                                                    window = win_fmt.as_str()
                                                ),
                                            )
                                        }
                                        (Some(p), _, _) => {
                                            t!("composer-context-used", n = p).to_string()
                                        }
                                        (None, Some(used_tokens), _) => {
                                            let used_fmt = format_tokens(used_tokens);
                                            t!(
                                                "composer-context-tokens-only",
                                                used = used_fmt.as_str()
                                            )
                                            .to_string()
                                        }
                                        (None, None, _) => t!("composer-context-short").to_string(),
                                    };
                                ui.tooltip_with(&ctx_resp, tooltip_text).side(Side::Top);
                                ui.popover(&ctx_resp).side(Side::Top).w(240).children(|ui| {
                                    ui.column().w_fill().gap(4).children(|ui| {
                                        let heading = match (percent, ctx.used_tokens) {
                                            (Some(p), _) => {
                                                t!("composer-context-used", n = p).to_string()
                                            }
                                            (None, Some(u)) => {
                                                let u_fmt = format_tokens(u);
                                                t!(
                                                    "composer-context-tokens-only",
                                                    used = u_fmt.as_str()
                                                )
                                                .to_string()
                                            }
                                            (None, None) => {
                                                t!("composer-context-short").to_string()
                                            }
                                        };
                                        ui.text(heading)
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(val_color);
                                        if let (Some(u), Some(w)) =
                                            (ctx.used_tokens, ctx.window_tokens)
                                        {
                                            let u_fmt = format_tokens(u);
                                            let w_fmt = format_tokens(w);
                                            ui.text(t!(
                                                "composer-context-tokens",
                                                used = u_fmt.as_str(),
                                                window = w_fmt.as_str()
                                            ))
                                            .mono()
                                            .text_sm()
                                            .muted();
                                        }
                                        if let Some(last) =
                                            view.usage.and_then(|u| u.last_turn.as_ref())
                                        {
                                            if last.input.is_some() || last.output.is_some() {
                                                let inp = format_tokens(last.input.unwrap_or(0));
                                                let out = format_tokens(last.output.unwrap_or(0));
                                                ui.text(t!(
                                                    "item-turn-tokens",
                                                    input = inp.as_str(),
                                                    output = out.as_str()
                                                ))
                                                .text_sm()
                                                .muted();
                                            }
                                        }
                                    });
                                });
                            }

                            if !shown.is_empty() {
                                let (_, limits_resp) = ui
                                    .row()
                                    .px(6)
                                    .py(3)
                                    .gap(10)
                                    .rounded_md()
                                    .items_center()
                                    .hover(|s| s.bg(theme.muted))
                                    .children_with_response(|ui| {
                                        for (idx, rl) in shown.iter().enumerate() {
                                            ui.key(("rl", idx), |ui| {
                                                let used = rl.used_percent.clamp(0.0, 100.0);
                                                let remaining =
                                                    (100.0 - used).clamp(0.0, 100.0).round() as u32;
                                                let short =
                                                    short_limit_label(&rl.label, &all_labels);
                                                let track = sem.rate_track_bg;
                                                let (fill, val_color) = if used >= 100.0 {
                                                    (theme.danger, theme.danger)
                                                } else if used >= 80.0 {
                                                    (theme.warning, sem.warning_fg)
                                                } else {
                                                    (sem.rate_fill_fg, theme.foreground.alpha(0.84))
                                                };
                                                ui.row().gap(6).items_center().children(|ui| {
                                                    ui.text(&short).text_sm().muted();
                                                    ui.canvas(22, 6).paint(move |p| {
                                                        let (w, h) = p.size();
                                                        let bar_h = 3.5;
                                                        let y = (h - bar_h) * 0.5;
                                                        p.rounded(
                                                            Rect::new(0.0, y, w, bar_h),
                                                            bar_h * 0.5,
                                                            track,
                                                        );
                                                        if remaining > 0 {
                                                            let fw = (w
                                                                * (remaining as f32 / 100.0))
                                                                .max(3.0);
                                                            p.rounded(
                                                                Rect::new(0.0, y, fw, bar_h),
                                                                bar_h * 0.5,
                                                                fill,
                                                            );
                                                        }
                                                    });
                                                    ui.text(format!("{remaining}%"))
                                                        .text_sm()
                                                        .font_medium()
                                                        .text_color(val_color);
                                                });
                                            });
                                        }
                                        if hidden_count > 0 {
                                            ui.text(format!("+{hidden_count}")).text_sm().muted();
                                        }
                                    });

                                ui.popover(&limits_resp)
                                    .side(Side::Top)
                                    .w(340)
                                    .children(|ui| {
                                        let now = now_ms();
                                        let external =
                                            view.agent.is_some_and(|a| a.rate_limits_external);
                                        let from_live = !external
                                            && view
                                                .usage
                                                .is_some_and(|u| !u.rate_limits.is_empty());
                                        let updated_at = if from_live {
                                            None
                                        } else {
                                            view.agent.and_then(|a| a.rate_limits_updated_at)
                                        };
                                        let source_label = if external {
                                            view.agent.and_then(|a| a.rate_limits_source.as_deref())
                                        } else {
                                            None
                                        };
                                        let provider_label = if !external {
                                            view.agent.and_then(|a| a.auth.provider.as_deref())
                                        } else {
                                            None
                                        };

                                        ui.column().w_fill().gap(8).children(|ui| {
                                            ui.row().w_fill().items_center().children(|ui| {
                                                ui.text(t!("usage-limits-title"))
                                                    .text_sm()
                                                    .font_semibold()
                                                    .w_fill();
                                                ui.text(view.rate_limits.len().to_string())
                                                    .text_sm()
                                                    .muted();
                                            });
                                            ui.separator();
                                            ui.scroll().w_fill().max_h(280).children(|ui| {
                                                ui.column().w_fill().gap(8).children(|ui| {
                                                    for (idx, rl) in
                                                        view.rate_limits.iter().enumerate()
                                                    {
                                                        let is_current_model = active_limit_labels
                                                            .contains(rl.label.as_str());
                                                        ui.key(("rl-pop", idx), |ui| {
                                                            render_rate_limit_detail_row_with_badge(
                                                                ui,
                                                                rl,
                                                                now,
                                                                &sem,
                                                                is_current_model,
                                                            );
                                                        });
                                                    }
                                                });
                                            });

                                            let age_text = format_snapshot_age(updated_at, now);
                                            let has_meta = source_label
                                                .is_some_and(|s| !s.is_empty())
                                                || age_text.is_some()
                                                || (source_label.is_none()
                                                    && provider_label
                                                        .is_some_and(|p| !p.is_empty()));
                                            if has_meta {
                                                ui.separator();
                                                ui.column().w_fill().gap(2).children(|ui| {
                                                    if let Some(src) =
                                                        source_label.filter(|s| !s.is_empty())
                                                    {
                                                        ui.text(src).text_sm().muted();
                                                    }
                                                    if let Some(age) = age_text {
                                                        ui.text(age).text_sm().muted();
                                                    }
                                                    if source_label.is_none() {
                                                        if let Some(prov) =
                                                            provider_label.filter(|p| !p.is_empty())
                                                        {
                                                            ui.text(t!(
                                                                "usage-routed-via",
                                                                provider = prov
                                                            ))
                                                            .text_sm()
                                                            .muted();
                                                        }
                                                    }
                                                });
                                            }
                                        });
                                    });
                            }
                        });
                }
            });
        });

    action
}

fn render_option_picker(
    ui: &mut Ui<'_>,
    option: &ConfigOption,
    selected_overrides: Option<&BTreeMap<String, String>>,
    sem: &SemanticColors,
) -> Option<String> {
    let theme = ui.theme();
    let choices = prepare_choices(option);
    if choices.is_empty() {
        return None;
    }

    let current_val = selected_overrides
        .and_then(|m| m.get(&option.id))
        .map(String::as_str)
        .unwrap_or(option.current_value.as_str());
    let current = choices.iter().find(|c| c.choice.value == current_val);
    let danger = current.is_some_and(|c| c.danger);
    let label = current
        .map(|c| c.label.as_str())
        .unwrap_or(option.name.as_str());
    let tooltip = match current.and_then(|c| c.choice.description.as_deref()) {
        Some(desc) => format!("{}: {label} — {desc}", option.name),
        None => format!("{}: {label}", option.name),
    };

    let text_color = if danger {
        theme.foreground
    } else if current.is_some() {
        theme.foreground.alpha(0.86)
    } else {
        theme.muted_foreground
    };
    let icon_color = if danger {
        sem.warning_fg
    } else {
        theme.muted_foreground
    };
    let chevron_color = if danger {
        sem.warning_fg.alpha(0.9)
    } else {
        theme.muted_foreground.alpha(0.7)
    };

    let (_, trigger) = ui
        .row()
        .h(28)
        .px(8)
        .gap(5)
        .rounded(8)
        .items_center()
        .hover(|s| s.bg(theme.muted))
        .children_with_response(|ui| {
            if danger {
                draw_shield_off_icon(ui, 15.0, icon_color);
            } else {
                match option.category {
                    ConfigCategory::Model => {}
                    ConfigCategory::ThoughtLevel => draw_brain_icon(ui, 15.0, icon_color),
                    ConfigCategory::Mode => {
                        ui.icon(IconName::Shield).size(14).text_color(icon_color);
                    }
                    ConfigCategory::Other => {
                        ui.icon(IconName::Settings).size(14).text_color(icon_color);
                    }
                }
            }
            ui.text(label)
                .font_medium()
                .text_color(text_color)
                .truncate();
            ui.icon(IconName::ChevronDown)
                .size(11)
                .text_color(chevron_color);
        });
    ui.tooltip_with(&trigger, tooltip).side(Side::Top);

    let mut chosen = None;
    let safe_default = choices
        .iter()
        .find(|c| !c.danger)
        .map(|c| c.choice.value.as_str());

    ui.dropdown_menu(&trigger).side(Side::Top).children(|ui| {
        ui.menu_label(&option.name);
        let mut last_section: Option<&str> = None;
        for entry in &choices {
            if !entry.section.is_empty() && last_section != Some(entry.section.as_str()) {
                if last_section.is_some() {
                    ui.menu_separator();
                }
                ui.menu_label(&entry.section);
                last_section = Some(entry.section.as_str());
            }
            let selected = entry.choice.value == current_val;
            let mut item = ui.menu_item(&entry.label).checked(selected);
            if let Some(desc) = &entry.choice.description {
                item = item.description(desc);
            }
            if entry.danger {
                item = item.icon(IconName::Warning);
            }
            if item.clicked() {
                chosen = Some(entry.choice.value.clone());
            }
        }
        if danger {
            if let Some(default_val) = safe_default {
                if default_val != current_val {
                    ui.menu_separator();
                    if ui
                        .menu_item(t!("composer-reset-default"))
                        .icon(IconName::RotateCcw)
                        .clicked()
                    {
                        chosen = Some(default_val.to_owned());
                    }
                }
            }
        }
    });

    chosen
}

/// Lucide-style struck-through shield for danger/bypass modes (e.g. Turbo).
fn draw_shield_off_icon(ui: &mut Ui<'_>, size: f32, color: Color) {
    ui.canvas(size, size).paint(move |p| {
        let (w, h) = p.size();
        let sx = w / 24.0;
        let sy = h / 24.0;
        let style = StrokeStyle::new((1.8 * sx).max(1.25))
            .cap(LineCap::Round)
            .join(LineJoin::Round);

        // Upper-right portion of shield (above diagonal slash)
        let mut upper = Path::new();
        upper
            .move_to(8.8 * sx, 4.7 * sy)
            .line_to(12.0 * sx, 3.0 * sy)
            .line_to(19.5 * sx, 6.2 * sy)
            .line_to(19.5 * sx, 11.8 * sy)
            .cubic_to(
                19.5 * sx,
                13.8 * sy,
                18.7 * sx,
                15.6 * sy,
                17.5 * sx,
                17.0 * sy,
            );
        p.stroke_path(&upper, style, color);

        // Lower-left portion of shield (below diagonal slash)
        let mut lower = Path::new();
        lower
            .move_to(4.5 * sx, 7.6 * sy)
            .line_to(4.5 * sx, 11.8 * sy)
            .cubic_to(
                4.5 * sx,
                16.5 * sy,
                8.2 * sx,
                19.6 * sy,
                12.0 * sx,
                21.0 * sy,
            )
            .cubic_to(
                13.5 * sx,
                20.4 * sy,
                15.0 * sx,
                19.5 * sy,
                16.2 * sx,
                18.3 * sy,
            );
        p.stroke_path(&lower, style, color);

        // Diagonal strike-through
        p.line(
            (2.5 * sx, 2.5 * sy),
            (21.5 * sx, 21.5 * sy),
            (1.8 * sx).max(1.25),
            color,
        );
    });
}

pub fn leaving_slash_command<'a>(draft: &'a str, commands: &[SlashCommand]) -> Option<&'a str> {
    let trimmed = draft.trim_start();
    let rest = trimmed.strip_prefix('/')?;
    let name = rest.split_whitespace().next()?;
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let matches = commands.iter().any(|cmd| {
        cmd.leaves_thread == Some(true)
            && if cmd.native == Some(true) {
                cmd.name == name
            } else {
                cmd.name.eq_ignore_ascii_case(name)
            }
    });
    matches.then_some(name)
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

fn attach_local_files(
    paths: &[PathBuf],
    state: &mut ComposerState,
    can_attach_image: bool,
    agent_name: &str,
    ui: &mut Ui<'_>,
) {
    if paths.is_empty() {
        return;
    }
    if !can_attach_image {
        ui.toast(t!("composer-no-images", agent = agent_name));
        return;
    }

    let mut attached = 0usize;
    let mut skipped_non_image = 0usize;

    for path in paths {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let mime_type = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            _ => {
                skipped_non_image += 1;
                continue;
            }
        };

        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(err) => {
                ui.toast(t!("composer-attach-failed", error = err.to_string()))
                    .danger();
                continue;
            }
        };
        if bytes.len() > MAX_IMAGE_BYTES {
            ui.toast(t!("composer-image-too-large")).warning();
            continue;
        }
        let preview = match mime_type {
            "image/png" => Bitmap::from_png(&bytes).ok(),
            "image/jpeg" => Bitmap::from_jpeg(&bytes).ok(),
            "image/webp" => Bitmap::from_webp(&bytes).ok(),
            _ => None,
        };
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image")
            .to_owned();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        state.images.push(ImageAttachment {
            label,
            mime_type: mime_type.into(),
            base64: b64,
            preview,
        });
        attached += 1;
    }

    if attached > 0 {
        ui.toast(t!("composer-attached-files", count = attached));
    }
    if skipped_non_image > 0 {
        ui.toast(t!("composer-images-only")).warning();
    }
}

fn replace_trailing_at(draft: &mut String, replacement: &str) {
    if let Some(pos) = draft.rfind('@') {
        draft.truncate(pos);
        draft.push_str(replacement);
        draft.push(' ');
    }
}

/// Context usage for the composer's ring meter, supporting token counts, direct
/// percentages (e.g. Kiro), and token-only display when context window is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextMeterStats {
    pub percent: Option<u32>,
    pub used_tokens: Option<u64>,
    pub window_tokens: Option<u64>,
}

/// Computes context level from `ThreadUsage`, supporting `context_used`, `context_percent`,
/// and `input` fallbacks across all agents.
pub fn context_meter_stats(usage: Option<&ThreadUsage>) -> Option<ContextMeterStats> {
    let usage = usage?;
    let last = usage.last_turn.as_ref().or(usage.total.as_ref())?;
    let window = last.context_window.filter(|&w| w > 0).or_else(|| {
        usage
            .total
            .as_ref()
            .and_then(|t| t.context_window)
            .filter(|&w| w > 0)
    });
    let explicit_used = last.context_used.filter(|&u| u > 0);
    let fallback_input = last.input.filter(|&u| u > 0);

    if let (Some(used), Some(win)) = (explicit_used, window) {
        let ratio = (used as f64 / win as f64).clamp(0.0, 1.0);
        let percent = (ratio * 100.0).round() as u32;
        return Some(ContextMeterStats {
            percent: Some(percent),
            used_tokens: Some(used),
            window_tokens: Some(win),
        });
    }
    if let Some(pct) = last.context_percent {
        return Some(ContextMeterStats {
            percent: Some(u32::from(pct.min(100))),
            used_tokens: explicit_used.or(fallback_input),
            window_tokens: window,
        });
    }
    if let (Some(used), Some(win)) = (fallback_input, window) {
        let ratio = (used as f64 / win as f64).clamp(0.0, 1.0);
        let percent = (ratio * 100.0).round() as u32;
        return Some(ContextMeterStats {
            percent: Some(percent),
            used_tokens: Some(used),
            window_tokens: Some(win),
        });
    }
    explicit_used
        .or(fallback_input)
        .map(|used| ContextMeterStats {
            percent: None,
            used_tokens: Some(used),
            window_tokens: window,
        })
}

fn format_span(ms: i64) -> String {
    let minutes = ((ms.max(0) + 30_000) / 60_000).max(1);
    if minutes < 60 {
        format!("{minutes}m")
    } else if minutes < 24 * 60 {
        format!("{}h", (minutes + 30) / 60)
    } else {
        format!("{}d", (minutes + 720) / (24 * 60))
    }
}

pub fn format_rate_limit_reset(resets_at: Option<i64>, now: i64) -> Option<String> {
    let ts = resets_at?;
    if ts <= now {
        Some(t!("usage-reset-done").to_string())
    } else {
        let span = format_span(ts - now);
        Some(t!("usage-resets-in", time = span.as_str()).to_string())
    }
}

pub fn format_snapshot_age(updated_at: Option<i64>, now: i64) -> Option<String> {
    let ts = updated_at?;
    let age = (now - ts).max(0);
    if age < 60_000 {
        Some(t!("usage-updated-now").to_string())
    } else {
        let span = format_span(age);
        Some(t!("usage-updated-ago", time = span.as_str()).to_string())
    }
}

pub fn render_rate_limit_detail_row(
    ui: &mut Ui<'_>,
    rl: &RateLimit,
    now: i64,
    sem: &SemanticColors,
) {
    render_rate_limit_detail_row_with_badge(ui, rl, now, sem, false);
}

fn render_rate_limit_detail_row_with_badge(
    ui: &mut Ui<'_>,
    rl: &RateLimit,
    now: i64,
    sem: &SemanticColors,
    highlight_current_model: bool,
) {
    let theme = ui.theme();
    let used = rl.used_percent.clamp(0.0, 100.0);
    let used_int = used.round() as u32;
    let remaining = (100.0 - used).clamp(0.0, 100.0).round() as u32;
    let track = sem.rate_track_bg;
    let (fill, val_color) = if used >= 100.0 {
        (theme.danger, theme.danger)
    } else if used >= 80.0 {
        (theme.warning, sem.warning_fg)
    } else {
        (sem.rate_fill_fg, theme.foreground.alpha(0.88))
    };
    let reset_text = format_rate_limit_reset(rl.resets_at, now);

    ui.column().w_fill().gap(3).children(|ui| {
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.text(&rl.label).text_sm().truncate().w_fill();
            if highlight_current_model {
                ui.row()
                    .px(5)
                    .py(1)
                    .rounded(4)
                    .bg(theme.accent.alpha(0.14))
                    .items_center()
                    .children(|ui| {
                        ui.text(t!("usage-current-model"))
                            .text_sm()
                            .font_medium()
                            .text_color(theme.accent);
                    });
            }
            ui.canvas(44, 6).paint(move |p| {
                let (w, h) = p.size();
                let bar_h = 3.5;
                let y = (h - bar_h) * 0.5;
                p.rounded(Rect::new(0.0, y, w, bar_h), bar_h * 0.5, track);
                if remaining > 0 {
                    let fw = (w * (remaining as f32 / 100.0)).max(3.0);
                    p.rounded(Rect::new(0.0, y, fw, bar_h), bar_h * 0.5, fill);
                }
            });
            ui.text(t!("usage-remaining", n = remaining))
                .text_sm()
                .font_medium()
                .text_color(val_color);
        });
        ui.row().w_fill().items_center().children(|ui| {
            ui.text(t!("usage-used", n = used_int)).text_sm().muted();
            ui.spacer();
            if let Some(reset) = reset_text {
                ui.text(reset).text_sm().muted();
            }
        });
        if let Some(detail) = rl.detail.as_deref().filter(|d| !d.trim().is_empty()) {
            ui.text(detail).text_sm().muted().truncate().w_fill();
        }
    });
}

/// Formats a token count cleanly (e.g. `420`, `14.6k`, `272k`, `1.0M`), matching Verre's `formatTokens`.
pub fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        let m = n as f64 / 1_000_000.0;
        if m >= 10.0 {
            format!("{m:.0}M")
        } else {
            format!("{m:.1}M")
        }
    } else if n >= 1_000 {
        let k = n as f64 / 1_000.0;
        if k >= 100.0 {
            format!("{k:.0}k")
        } else {
            format!("{k:.1}k")
        }
    } else {
        n.to_string()
    }
}

/// Returns the partial slash-command query while the user is typing a leading `/command` token.
pub fn slash_command_query(draft: &str) -> Option<&str> {
    let trimmed = draft.trim_start();
    let rest = trimmed.strip_prefix('/')?;
    if rest.chars().any(char::is_whitespace) {
        return None;
    }
    Some(rest)
}

fn render_agent_picker(
    ui: &mut Ui<'_>,
    ctrl: &NewThreadComposerControls<'_>,
    current: Option<&AgentInfo>,
    action: &mut Option<ComposerAction>,
) {
    let theme = ui.theme();
    let label = current
        .map(|a| a.name.clone())
        .unwrap_or_else(|| t!("new-thread-agent").to_string());

    let (_, trigger_resp) = ui
        .row()
        .h(28)
        .px(8)
        .gap(6)
        .rounded(8)
        .items_center()
        .hover(|s| s.bg(theme.muted))
        .children_with_response(|ui| {
            if let Some(a) = current {
                draw_agent_badge(ui, &a.id, 15.0);
            }
            ui.text(&label)
                .text_sm()
                .font_medium()
                .text_color(theme.foreground.alpha(0.88))
                .truncate();
            ui.icon(IconName::ChevronDown)
                .size(12)
                .text_color(theme.muted_foreground.alpha(0.75));
        });

    ui.dropdown_menu(&trigger_resp)
        .side(Side::Top)
        .children(|ui| {
            if ctrl.agents.is_empty() {
                ui.menu_item(t!("composer-no-agents")).disabled(true);
            } else {
                for agent in ctrl.agents {
                    let unavailable = !agent.installed || agent.error.is_some();
                    let selected = agent.id == ctrl.selected_agent_id;
                    let item_label = match agent.version.as_deref().filter(|v| !v.is_empty()) {
                        Some(v) => format!("{} ({v})", agent.name),
                        None => agent.name.clone(),
                    };
                    let mut item = ui
                        .menu_item(&item_label)
                        .checked(selected)
                        .disabled(unavailable);
                    if unavailable {
                        if let Some(err) = agent.error.as_deref() {
                            item = item.description(err);
                        }
                    } else if agent.auth.state == AuthState::Required {
                        item = item.description(t!("composer-needs-sign-in"));
                    } else if let Some(account) = agent.auth.account.as_deref() {
                        item = item.description(account);
                    }
                    if item.clicked() {
                        *action = Some(ComposerAction::SelectAgent(agent.id.clone()));
                    }
                }
            }
            ui.menu_separator();
            if ui
                .menu_item(t!("composer-refresh-agents"))
                .icon(IconName::Refresh)
                .clicked()
            {
                *action = Some(ComposerAction::RefreshAgents);
            }
        });
}

fn render_project_picker(
    ui: &mut Ui<'_>,
    ctrl: NewThreadComposerControls<'_>,
    action: &mut Option<ComposerAction>,
) {
    let theme = ui.theme();
    let selected_norm = ctrl.selected_cwd.map(normalize_path);
    let current_project = selected_norm.as_deref().and_then(|norm| {
        ctrl.projects
            .iter()
            .find(|p| normalize_path(&p.path) == norm)
    });
    let current_name = match (ctrl.selected_cwd, current_project) {
        (Some(_), Some(p)) => p.name.clone(),
        (Some(cwd), None) => {
            let base = short_path(cwd);
            if base.is_empty() {
                tilde_path(cwd, ctrl.home_dir)
            } else {
                base.to_owned()
            }
        }
        (None, _) => t!("composer-quick-chat").to_string(),
    };

    let (_, trigger_resp) = ui
        .row()
        .h(28)
        .max_w(420)
        .px(8)
        .gap(6)
        .rounded(8)
        .items_center()
        .hover(|s| s.bg(theme.muted))
        .children_with_response(|ui| {
            if let Some(cwd) = ctrl.selected_cwd {
                if current_project.is_some_and(|p| !p.exists) {
                    ui.icon(IconName::Folder)
                        .size(14)
                        .text_color(theme.muted_foreground.alpha(0.7));
                } else {
                    draw_project_monogram(ui, &current_name, 16.0);
                }
                ui.text(&current_name)
                    .text_sm()
                    .font_medium()
                    .text_color(theme.foreground.alpha(0.88))
                    .truncate();
                ui.text(tilde_path(cwd, ctrl.home_dir))
                    .text_sm()
                    .mono()
                    .text_color(theme.muted_foreground.alpha(0.72))
                    .truncate();
            } else {
                ui.icon(IconName::MessageSquare)
                    .size(14)
                    .text_color(theme.muted_foreground);
                ui.text(&current_name).text_sm().muted().truncate();
            }
            ui.icon(IconName::ChevronDown)
                .size(12)
                .text_color(theme.muted_foreground.alpha(0.7));
        });

    ui.popover(&trigger_resp)
        .side(Side::Top)
        .w(360)
        .children(|ui| {
            ui.column().w_fill().gap(6).children(|ui| {
                // Search box matching Verre's ProjectPicker Combobox.Input
                ui.text_input(ctrl.project_search)
                    .placeholder(t!("composer-project-search"))
                    .icon(IconName::Search)
                    .small()
                    .clearable()
                    .w_fill();

                ui.separator();

                let terms: Vec<String> = ctrl
                    .project_search
                    .trim()
                    .to_lowercase()
                    .split_whitespace()
                    .map(ToOwned::to_owned)
                    .collect();
                let quick_hay =
                    format!("{} quick scratch", t!("composer-quick-chat")).to_lowercase();
                let show_quick =
                    terms.is_empty() || terms.iter().all(|term| quick_hay.contains(term));

                let mut matched_projects: Vec<&Project> = ctrl
                    .projects
                    .iter()
                    .filter(|p| p.exists && !p.hidden)
                    .filter(|p| {
                        if terms.is_empty() {
                            return true;
                        }
                        let hay = format!(
                            "{} {} {}",
                            p.name,
                            p.path,
                            tilde_path(&p.path, ctrl.home_dir)
                        )
                        .to_lowercase();
                        terms.iter().all(|term| hay.contains(term))
                    })
                    .collect();
                matched_projects.sort_by(|a, b| {
                    b.pinned
                        .cmp(&a.pinned)
                        .then_with(|| {
                            let a_act = if a.thread_count == 0 {
                                a.last_activity_at
                            } else {
                                a.last_root_activity_at
                            };
                            let b_act = if b.thread_count == 0 {
                                b.last_activity_at
                            } else {
                                b.last_root_activity_at
                            };
                            b_act.unwrap_or(0).cmp(&a_act.unwrap_or(0))
                        })
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });

                ui.scroll().w_fill().max_h(260).children(|ui| {
                    ui.column().w_fill().gap(2).children(|ui| {
                        if !show_quick && matched_projects.is_empty() {
                            ui.row().w_fill().py(14).justify_center().children(|ui| {
                                ui.text(t!("composer-no-projects")).text_sm().muted();
                            });
                        } else {
                            if show_quick {
                                let is_quick_selected = ctrl.selected_cwd.is_none();
                                let (_, q_resp) = ui
                                    .row()
                                    .w_fill()
                                    .px(8)
                                    .py(6)
                                    .gap(8)
                                    .items_center()
                                    .rounded(6)
                                    .hover(|s| s.bg(theme.muted))
                                    .children_with_response(|ui| {
                                        ui.icon(IconName::MessageSquare)
                                            .size(15)
                                            .text_color(theme.muted_foreground);
                                        ui.text(t!("composer-quick-chat"))
                                            .text_sm()
                                            .truncate()
                                            .w_fill();
                                        if is_quick_selected {
                                            ui.icon(IconName::Check)
                                                .size(14)
                                                .text_color(theme.foreground);
                                        }
                                    });
                                if q_resp.clicked() {
                                    ctrl.project_search.clear();
                                    *action = Some(ComposerAction::SelectProject(None));
                                    ui.close_popover();
                                }
                            }

                            if show_quick && !matched_projects.is_empty() {
                                ui.separator();
                            }

                            for proj in matched_projects {
                                let is_selected = selected_norm.as_deref()
                                    == Some(normalize_path(&proj.path).as_str());
                                ui.key(("pick-proj", &proj.path), |ui| {
                                    let (_, p_resp) = ui
                                        .row()
                                        .w_fill()
                                        .px(8)
                                        .py(6)
                                        .gap(8)
                                        .items_center()
                                        .rounded(6)
                                        .hover(|s| s.bg(theme.muted))
                                        .children_with_response(|ui| {
                                            draw_project_monogram(ui, &proj.name, 18.0);
                                            ui.column().w_fill().min_w(0).gap(1).children(|ui| {
                                                ui.text(&proj.name)
                                                    .text_sm()
                                                    .font_medium()
                                                    .truncate()
                                                    .w_fill();
                                                ui.text(tilde_path(&proj.path, ctrl.home_dir))
                                                    .text_sm()
                                                    .mono()
                                                    .muted()
                                                    .truncate()
                                                    .w_fill();
                                            });
                                            if proj.pinned {
                                                ui.icon(IconName::Pin)
                                                    .size(12)
                                                    .text_color(theme.muted_foreground.alpha(0.65));
                                            }
                                            if is_selected {
                                                ui.icon(IconName::Check)
                                                    .size(14)
                                                    .text_color(theme.foreground);
                                            }
                                        });
                                    if p_resp.clicked() {
                                        ctrl.project_search.clear();
                                        *action = Some(ComposerAction::SelectProject(Some(
                                            proj.path.clone(),
                                        )));
                                        ui.close_popover();
                                    }
                                });
                            }
                        }
                    });
                });

                // Pinned bottom "Add folder…" button matching Verre's ProjectPicker
                ui.separator();
                if ctrl.can_manage_host {
                    if ui
                        .button(t!("composer-add-folder"))
                        .icon(IconName::FolderPlus)
                        .small()
                        .ghost()
                        .w_fill()
                        .clicked()
                    {
                        ctrl.project_search.clear();
                        *action = Some(ComposerAction::AddFolder);
                        ui.close_popover();
                    }
                } else {
                    ui.column().w_fill().px(8).py(4).gap(2).children(|ui| {
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.icon(IconName::FolderPlus)
                                .size(15)
                                .text_color(theme.muted_foreground.alpha(0.6));
                            ui.text(t!("composer-add-folder"))
                                .text_sm()
                                .text_color(theme.muted_foreground.alpha(0.7));
                        });
                        ui.text(t!("remote-add-folder-local"))
                            .text_sm()
                            .muted()
                            .w_fill();
                    });
                }
            });
        });
}
