pub mod composer;
pub mod drawer;
pub mod hosts_dialog;
pub mod settings_dialog;
pub mod sidebar;
pub mod timeline;

use verre_proto::{ConfigCategory, ConfigOption, ThreadStatus};

/// Fixed capability slot ordering across all agents (`model -> thinking -> mode -> other`),
/// following Verre's capability-driven design rule.
pub fn ordered_options(options: &[ConfigOption]) -> Vec<&ConfigOption> {
    let rank = |cat: ConfigCategory| match cat {
        ConfigCategory::Model => 0,
        ConfigCategory::ThoughtLevel => 1,
        ConfigCategory::Mode => 2,
        ConfigCategory::Other => 3,
    };
    let mut list: Vec<&ConfigOption> = options.iter().collect();
    list.sort_by_key(|opt| rank(opt.category));
    list
}

pub fn format_relative_time(ts_ms: i64, now_ms: i64) -> String {
    let diff_secs = ((now_ms - ts_ms) / 1000).max(0);
    if diff_secs < 60 {
        "now".into()
    } else if diff_secs < 3600 {
        format!("{}m", diff_secs / 60)
    } else if diff_secs < 86_400 {
        format!("{}h", diff_secs / 3600)
    } else if diff_secs < 86_400 * 30 {
        format!("{}d", diff_secs / 86_400)
    } else {
        format!("{}mo", diff_secs / (86_400 * 30))
    }
}

pub fn status_label(status: ThreadStatus) -> cpui::i18n::Message<'static> {
    match status {
        ThreadStatus::Idle => cpui::t!("status-idle"),
        ThreadStatus::Running => cpui::t!("status-running"),
        ThreadStatus::AwaitingInput => cpui::t!("status-awaiting-input"),
        ThreadStatus::Error => cpui::t!("status-error"),
    }
}

pub fn short_path(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|seg| !seg.is_empty())
        .unwrap_or(path)
}
