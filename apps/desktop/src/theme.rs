use cpui::{Color, Theme};

/// Verre light theme matching the native Verre desktop interface.
pub fn light_theme() -> Theme {
    Theme {
        background: Color::hex(0xfcfcfd),
        surface: Color::hex(0xffffff),
        muted: Color::hex(0xf2f4f7),
        muted_foreground: Color::hex(0x6b7280),
        border: Color::hex(0xe5e7eb),
        border_strong: Color::hex(0xd1d5db),
        foreground: Color::hex(0x18181b),
        accent: Color::hex(0x2563eb),
        accent_hover: Color::hex(0x1d4ed8),
        accent_active: Color::hex(0x1e40af),
        radius_sm: 6.0,
        radius: 8.0,
        radius_lg: 14.0,
        ..Theme::light()
    }
}

/// Verre dark theme matching the native Verre dark interface.
pub fn dark_theme() -> Theme {
    Theme {
        background: Color::hex(0x0b0c0f),
        surface: Color::hex(0x12141a),
        muted: Color::hex(0x1a1d25),
        muted_foreground: Color::hex(0x9ca3af),
        border: Color::hex(0x242834),
        border_strong: Color::hex(0x363c4c),
        foreground: Color::hex(0xf3f4f6),
        accent: Color::hex(0x3b82f6),
        accent_hover: Color::hex(0x60a5fa),
        accent_active: Color::hex(0x2563eb),
        radius_sm: 6.0,
        radius: 8.0,
        radius_lg: 14.0,
        ..Theme::dark()
    }
}

pub struct SemanticColors {
    pub sidebar_bg: Color,
    pub sidebar_row_active: Color,
    pub sidebar_row_hover: Color,
    pub user_bubble_bg: Color,
    pub user_bubble_fg: Color,
    pub code_bg: Color,
    pub code_header_bg: Color,
    pub composer_bg: Color,
    pub composer_border: Color,
    pub warning_fg: Color,
    pub send_idle_bg: Color,
    pub send_idle_fg: Color,
    pub rate_track_bg: Color,
    pub rate_fill_fg: Color,
    pub diff_add_bg: Color,
    pub diff_add_fg: Color,
    pub diff_del_bg: Color,
    pub diff_del_fg: Color,
    pub diff_hunk_bg: Color,
    pub diff_hunk_fg: Color,
    pub request_border: Color,
    pub request_bg: Color,
}

pub fn semantics(theme: &Theme) -> SemanticColors {
    if theme.is_dark() {
        SemanticColors {
            sidebar_bg: Color::hex(0x11141b),
            sidebar_row_active: Color::hex(0x1f2a3d),
            sidebar_row_hover: Color::hex(0x191e29),
            user_bubble_bg: Color::hex(0x1e2c44),
            user_bubble_fg: Color::hex(0xf3f4f6),
            code_bg: Color::hex(0x13161d),
            code_header_bg: Color::hex(0x191d26),
            composer_bg: Color::hex(0x161922),
            composer_border: Color::hex(0x2a3040),
            warning_fg: Color::hex(0xfbbf24),
            send_idle_bg: Color::hex(0x2b303c),
            send_idle_fg: Color::hex(0x9ca3af),
            rate_track_bg: Color::hex(0x2b3140),
            rate_fill_fg: Color::hex(0xe5e7eb),
            diff_add_bg: Color::hex(0x112a1c),
            diff_add_fg: Color::hex(0x86efac),
            diff_del_bg: Color::hex(0x2e1518),
            diff_del_fg: Color::hex(0xfca5a5),
            diff_hunk_bg: Color::hex(0x162238),
            diff_hunk_fg: Color::hex(0x93c5fd),
            request_border: Color::hex(0xd97706),
            request_bg: Color::hex(0x1f1911),
        }
    } else {
        SemanticColors {
            sidebar_bg: Color::hex(0xeef2f7),
            sidebar_row_active: Color::hex(0xd8e4f5),
            sidebar_row_hover: Color::hex(0xe4ebf4),
            user_bubble_bg: Color::hex(0xd7e4f6),
            user_bubble_fg: Color::hex(0x18181b),
            code_bg: Color::hex(0xf7f8fa),
            code_header_bg: Color::hex(0xf2f4f7),
            composer_bg: Color::hex(0xffffff),
            composer_border: Color::hex(0xe5e7eb),
            warning_fg: Color::hex(0xb45309),
            send_idle_bg: Color::hex(0xe5e7eb),
            send_idle_fg: Color::hex(0x4b5563),
            rate_track_bg: Color::hex(0xd9dde5),
            rate_fill_fg: Color::hex(0x2c303a),
            diff_add_bg: Color::hex(0xecfdf5),
            diff_add_fg: Color::hex(0x166534),
            diff_del_bg: Color::hex(0xfef2f2),
            diff_del_fg: Color::hex(0x991b1b),
            diff_hunk_bg: Color::hex(0xeff6ff),
            diff_hunk_fg: Color::hex(0x1d4ed8),
            request_border: Color::hex(0xd97706),
            request_bg: Color::hex(0xfffbeb),
        }
    }
}
