pub mod agent_icons;
pub mod composer;
pub mod drawer;
pub mod history_edit;
pub mod hosts_dialog;
pub mod settings_dialog;
pub mod sidebar;
pub mod timeline;

use cpui::{Color, LineCap, LineJoin, Path, Rect, StrokeStyle, Ui};
use verre_proto::ThreadStatus;

/// Formats a Unix millisecond timestamp as local wall-clock `HH:MM:SS` (matching Verre WorkLog).
pub fn format_clock_time(ts_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ts_ms)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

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

/// Lucide-style symmetric brain outline shared by the composer thinking-level picker and WorkLog reasoning rows.
pub fn draw_brain_icon(ui: &mut Ui<'_>, size: f32, color: Color) {
    ui.canvas(size, size).paint(move |p| {
        let (w, h) = p.size();
        let sx = w / 24.0;
        let sy = h / 24.0;
        let pt = |x: f32, y: f32| (x * sx, y * sy);
        let style = StrokeStyle::new((1.65 * sx).max(1.2))
            .cap(LineCap::Round)
            .join(LineJoin::Round);

        let mut center = Path::new();
        let (x0, y0) = pt(12.0, 5.0);
        let (x1, y1) = pt(12.0, 19.0);
        center.move_to(x0, y0).line_to(x1, y1);
        p.stroke_path(&center, style, color);

        let mut left = Path::new();
        left.move_to(12.0 * sx, 5.5 * sy)
            .cubic_to(12.0 * sx, 3.0 * sy, 7.5 * sx, 3.0 * sy, 7.2 * sx, 6.0 * sy)
            .cubic_to(4.2 * sx, 6.2 * sy, 3.2 * sx, 9.8 * sy, 5.2 * sx, 12.0 * sy)
            .cubic_to(
                3.0 * sx,
                14.0 * sy,
                4.4 * sx,
                17.8 * sy,
                7.4 * sx,
                17.8 * sy,
            )
            .cubic_to(
                7.8 * sx,
                20.6 * sy,
                12.0 * sx,
                20.8 * sy,
                12.0 * sx,
                18.4 * sy,
            );
        p.stroke_path(&left, style, color);

        let mut right = Path::new();
        right
            .move_to(12.0 * sx, 5.5 * sy)
            .cubic_to(
                12.0 * sx,
                3.0 * sy,
                16.5 * sx,
                3.0 * sy,
                16.8 * sx,
                6.0 * sy,
            )
            .cubic_to(
                19.8 * sx,
                6.2 * sy,
                20.8 * sx,
                9.8 * sy,
                18.8 * sx,
                12.0 * sy,
            )
            .cubic_to(
                21.0 * sx,
                14.0 * sy,
                19.6 * sx,
                17.8 * sy,
                16.6 * sx,
                17.8 * sy,
            )
            .cubic_to(
                16.2 * sx,
                20.6 * sy,
                12.0 * sx,
                20.8 * sy,
                12.0 * sx,
                18.4 * sy,
            );
        p.stroke_path(&right, style, color);

        let mut creases = Path::new();
        creases
            .move_to(7.8 * sx, 9.2 * sy)
            .quad_to(9.5 * sx, 9.5 * sy, 9.8 * sx, 11.2 * sy)
            .move_to(16.2 * sx, 9.2 * sy)
            .quad_to(14.5 * sx, 9.5 * sy, 14.2 * sx, 11.2 * sy)
            .move_to(7.6 * sx, 14.6 * sy)
            .quad_to(9.4 * sx, 14.4 * sy, 9.8 * sx, 13.0 * sy)
            .move_to(16.4 * sx, 14.6 * sy)
            .quad_to(14.6 * sx, 14.4 * sy, 14.2 * sx, 13.0 * sy);
        p.stroke_path(&creases, style, color);
    });
}
