use cpui::{Color, Theme};

/// Calm light theme tuned to Verre's glass-like thin-client aesthetic.
pub fn light_theme() -> Theme {
    Theme {
        background: Color::hex(0xfafafa),
        surface: Color::hex(0xffffff),
        muted: Color::hex(0xf3f4f6),
        muted_foreground: Color::hex(0x6b7280),
        border: Color::hex(0xe5e7eb),
        border_strong: Color::hex(0xd1d5db),
        foreground: Color::hex(0x111827),
        accent: Color::hex(0x2563eb),
        accent_hover: Color::hex(0x1d4ed8),
        accent_active: Color::hex(0x1e40af),
        radius_sm: 5.0,
        radius: 8.0,
        radius_lg: 11.0,
        ..Theme::light()
    }
}

/// Calm dark theme tuned to Verre / T3 Code's low-glare neutral charcoal palette.
pub fn dark_theme() -> Theme {
    Theme {
        background: Color::hex(0x0d0e11),
        surface: Color::hex(0x14161b),
        muted: Color::hex(0x1b1e26),
        muted_foreground: Color::hex(0x9ca3af),
        border: Color::hex(0x262a34),
        border_strong: Color::hex(0x3a404f),
        foreground: Color::hex(0xf3f4f6),
        accent: Color::hex(0x3b82f6),
        accent_hover: Color::hex(0x60a5fa),
        accent_active: Color::hex(0x2563eb),
        radius_sm: 5.0,
        radius: 8.0,
        radius_lg: 11.0,
        ..Theme::dark()
    }
}

pub struct SemanticColors {
    pub user_bubble_bg: Color,
    pub code_bg: Color,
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
            user_bubble_bg: Color::hex(0x1b2234),
            code_bg: Color::hex(0x101217),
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
            user_bubble_bg: Color::hex(0xeff6ff),
            code_bg: Color::hex(0xf3f4f6),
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
