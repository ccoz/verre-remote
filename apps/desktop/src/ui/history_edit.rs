use std::collections::{HashMap, HashSet};

use verre_proto::{ContentBlock, Item, ItemKind, StopReason};

/// Native edit operation available for a historical user message, matching Verre's `historyEdit.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageEditAction {
    Rollback { turn_id: String },
    Fork { turn_id: String },
    NewThread,
}

/// Rejects empty or synthetic `acp:` / `replay:` turn IDs (matching ACP backend fork validation).
pub fn is_native_fork_turn_id(turn_id: Option<&str>) -> bool {
    let Some(raw) = turn_id else {
        return false;
    };
    let trimmed = raw.trim();
    !trimmed.is_empty() && !trimmed.starts_with("acp:") && !trimmed.starts_with("replay:")
}

/// A message that joined a running turn cannot be taken back alone, so only the one that opened
/// the turn can be edited. The oldest loaded turn may open on a page that is not loaded yet.
pub fn turn_openers(items: &[Item], has_more: bool) -> HashSet<String> {
    let mut opened = HashSet::new();
    if has_more {
        if let Some(tid) = items.first().and_then(|i| i.turn_id.as_deref()) {
            opened.insert(tid.to_owned());
        }
    }
    let mut openers = HashSet::new();
    for item in items {
        if !matches!(item.kind, ItemKind::UserMessage { .. }) {
            continue;
        }
        let Some(tid) = item.turn_id.as_deref() else {
            continue;
        };
        if !opened.insert(tid.to_owned()) {
            continue;
        }
        openers.insert(item.id.clone());
    }
    openers
}

/// Maps each editable user message ID in `items` to the native edit action supported by the agent.
pub fn resolve_message_edit_actions(
    items: &[Item],
    has_more: bool,
    can_rollback: bool,
    can_fork_at_turn: bool,
    last_user_message_id: Option<&str>,
) -> HashMap<String, MessageEditAction> {
    let mut actions = HashMap::new();
    if can_rollback {
        if last_user_message_id.is_none() {
            return actions;
        }
        let openers = turn_openers(items, has_more);
        for item in items {
            if matches!(item.kind, ItemKind::UserMessage { .. }) {
                if let Some(tid) = item.turn_id.as_deref() {
                    if openers.contains(&item.id) {
                        actions.insert(
                            item.id.clone(),
                            MessageEditAction::Rollback {
                                turn_id: tid.to_owned(),
                            },
                        );
                    }
                }
            }
        }
        return actions;
    }

    if !can_fork_at_turn {
        return actions;
    }

    let mut opened_turns = HashSet::new();
    if has_more {
        if let Some(tid) = items.first().and_then(|i| i.turn_id.as_deref()) {
            opened_turns.insert(tid.to_owned());
        }
    }
    let mut seen_conversation = has_more;
    let mut in_turn = has_more;
    let mut prev_turn_fork_id: Option<String> = None;

    for item in items {
        match &item.kind {
            ItemKind::TurnEnd { stop_reason, .. } => {
                seen_conversation = true;
                in_turn = false;
                prev_turn_fork_id =
                    if !matches!(stop_reason, StopReason::Cancelled | StopReason::Error)
                        && is_native_fork_turn_id(item.turn_id.as_deref())
                    {
                        item.turn_id.clone()
                    } else {
                        None
                    };
            }
            ItemKind::UserMessage { .. } => {
                let opens_turn = match item.turn_id.as_deref() {
                    Some(tid) => opened_turns.insert(tid.to_owned()),
                    None => !in_turn,
                };
                if opens_turn {
                    if !seen_conversation {
                        actions.insert(item.id.clone(), MessageEditAction::NewThread);
                    } else if let Some(fork_id) = prev_turn_fork_id.take() {
                        actions.insert(
                            item.id.clone(),
                            MessageEditAction::Fork { turn_id: fork_id },
                        );
                    }
                }
                seen_conversation = true;
                in_turn = true;
                prev_turn_fork_id = None;
            }
            ItemKind::Notice { .. } => {}
            _ => {
                seen_conversation = true;
                in_turn = true;
                prev_turn_fork_id = None;
            }
        }
    }

    actions
}

/// Extracts the question behind a `/btw` command in composer blocks, or `None` for any other message.
pub fn side_question_of(content: &[ContentBlock]) -> Option<String> {
    let text = content.iter().find_map(|b| match b {
        ContentBlock::Text { text } => Some(text.as_str()),
        _ => None,
    })?;
    let trimmed = text.trim();
    let rest = trimmed.strip_prefix("/btw")?;
    if rest.is_empty() {
        Some(String::new())
    } else if rest.chars().next().is_some_and(char::is_whitespace) {
        Some(rest.trim_start().to_owned())
    } else {
        None
    }
}
