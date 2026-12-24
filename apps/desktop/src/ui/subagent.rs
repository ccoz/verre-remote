use verre_proto::{Item, ItemKind, ToolCall, ToolContent, ToolStatus};

/// Summary left on a collapsed tool call whose full body was omitted from a history page.
pub struct OmittedBody {
    pub exit_code: Option<i32>,
    pub subagent: bool,
}

/// Returns the omitted-body summary if `call` had its finished output left out by the host.
pub fn omitted_body(call: &ToolCall) -> Option<OmittedBody> {
    match call.content.first()? {
        ToolContent::Omitted {
            exit_code,
            subagent,
            ..
        } => Some(OmittedBody {
            exit_code: *exit_code,
            subagent: *subagent,
        }),
        _ => None,
    }
}

fn is_shown(item: &Item) -> bool {
    match &item.kind {
        ItemKind::AgentMessage { text, .. } | ItemKind::Reasoning { text, .. } => {
            !text.trim().is_empty()
        }
        ItemKind::ToolCall(_) | ItemKind::Notice { .. } => true,
        _ => false,
    }
}

/// Extracts the nested steps of a subagent that ran inside `call`, for agents (such as Claude Code)
/// that embed subagent steps inside `call.output.subagentItems` instead of spawning a separate
/// child thread.
///
/// Returns `None` when the call is not such a subagent; returns `Some(vec![])` when it has
/// `subagentItems` but none of them are user-visible yet (or its body was omitted).
pub fn subagent_items(call: &ToolCall, call_ordinal: u64) -> Option<Vec<Item>> {
    if let Some(omitted) = omitted_body(call) {
        return omitted.subagent.then(Vec::new);
    }
    let output = call.output.as_ref()?.as_object()?;
    let nested = output.get("subagentItems")?.as_array()?;
    if nested.is_empty() {
        return None;
    }

    // A step is live only while the enclosing call is in progress: stopping or failing the call
    // leaves its open steps settled instead of spinning forever.
    let live = call.status == ToolStatus::InProgress;
    let ordinal = if live { call_ordinal } else { 0 };

    let mut steps = Vec::with_capacity(nested.len());
    for raw in nested {
        let Some(obj) = raw.as_object() else {
            continue;
        };
        let Some(id) = obj.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(kind_val) = obj.get("kind").filter(|v| v.is_object()) else {
            continue;
        };
        let Ok(kind) = serde_json::from_value::<ItemKind>(kind_val.clone()) else {
            continue;
        };
        let ts = obj.get("ts").and_then(|v| v.as_i64());
        let turn_id = obj
            .get("turnId")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let item = Item {
            id: id.to_owned(),
            ordinal,
            ts,
            turn_id,
            kind,
        };
        if is_shown(&item) {
            steps.push(item);
        }
    }
    Some(steps)
}

/// One-line summary of what the subagent did most recently (matching Verre's `subagentActivity`).
pub fn subagent_activity(items: &[Item]) -> String {
    for item in items.iter().rev() {
        match &item.kind {
            ItemKind::ToolCall(call) => {
                let title = call.title.trim();
                if !title.is_empty() {
                    return title.to_owned();
                }
                if let Some(name) = call
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return name.to_owned();
                }
            }
            ItemKind::AgentMessage { text, .. } | ItemKind::Reasoning { text, .. } => {
                if let Some(first) = text.trim().lines().next() {
                    return first.to_owned();
                }
            }
            _ => {}
        }
    }
    String::new()
}
