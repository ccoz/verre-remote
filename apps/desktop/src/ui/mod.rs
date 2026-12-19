pub mod agent_icons;
pub mod composer;
pub mod drawer;
pub mod hosts_dialog;
pub mod settings_dialog;
pub mod sidebar;
pub mod timeline;

use cpui::{Rect, Ui};
use verre_proto::ThreadStatus;

/// Relative time string localized for Chinese and English (e.g. `1天`, `2小时`, `6m`).
pub fn format_relative_time(ts_ms: i64, now_ms: i64) -> String {
    let diff_secs = ((now_ms - ts_ms) / 1000).max(0);
    let is_zh = cpui::i18n::language()
        .as_deref()
        .is_some_and(|l| l.starts_with("zh"));
    if is_zh {
        if diff_secs < 60 {
            "刚刚".into()
        } else if diff_secs < 3600 {
            format!("{}分", diff_secs / 60)
        } else if diff_secs < 86_400 {
            format!("{}时", diff_secs / 3600)
        } else if diff_secs < 86_400 * 30 {
            format!("{}天", diff_secs / 86_400)
        } else {
            format!("{}月", diff_secs / (86_400 * 30))
        }
    } else if diff_secs < 60 {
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

pub fn format_duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{}s", ms / 1000)
    } else {
        let mins = ms / 60_000;
        let secs = (ms % 60_000) / 1000;
        if secs == 0 {
            format!("{mins}m")
        } else {
            format!("{mins}m {secs}s")
        }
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

/// Checks whether a thread belongs to Verre's Quick Chats rather than a named project.
pub fn is_quick_chat(cwd: Option<&str>, quick_chat_dirs: &[String]) -> bool {
    let Some(cwd) = cwd.filter(|c| !c.trim().is_empty()) else {
        return true;
    };
    let norm = normalize_path(cwd);
    quick_chat_dirs.iter().any(|dir| {
        let base = normalize_path(dir);
        !base.is_empty() && (norm == base || norm.starts_with(&format!("{base}/")))
    })
}

pub fn normalize_path(p: &str) -> String {
    p.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

/// Renders Verre's minimalist glass-lens emblem in the sidebar header.
pub fn draw_verre_mark(ui: &mut Ui<'_>, size: f32) {
    let theme = ui.theme();
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    ui.canvas(size, size).paint(move |p| {
        let (w, h) = p.size();
        let outer = w.min(h);
        p.rounded(
            Rect::new(1.0, 1.0, outer - 2.0, outer - 2.0),
            outer / 2.0,
            muted.alpha(0.24),
        );
        let inner = outer * 0.56;
        let offset = (outer - inner) * 0.5;
        p.rounded(
            Rect::new(offset, offset, inner, inner),
            inner / 2.0,
            fg.alpha(0.85),
        );
    });
}

/// Renders the official Verre provider icon for every supported agent.
pub fn draw_agent_badge(ui: &mut Ui<'_>, agent_id: &str, size: f32) {
    agent_icons::draw_agent_icon(ui, agent_id, size);
}
