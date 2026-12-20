use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::OnceLock;

use cpui::{Bitmap, Color, FillRule, LineCap, LineJoin, Painter, Path, Sizing, StrokeStyle, Ui};

const OPENAI_PATH: &str = "M252.794 108.802C289.191 99.0484 326.265 110.305 351.148 135.135C385.113 126.072 422.85 134.862 449.492 161.505C476.136 188.149 484.925 225.888 475.862 259.85V259.854C500.696 284.735 511.95 321.81 502.198 358.207C492.447 394.602 464.161 421.084 430.215 430.217C421.083 464.162 394.603 492.448 358.206 502.199C321.812 511.951 284.734 500.693 259.852 475.864C225.887 484.927 188.15 476.137 161.507 449.495C134.864 422.851 126.073 385.111 135.136 351.149C110.304 326.266 99.0496 289.192 108.801 252.795C118.552 216.4 146.84 189.918 180.784 180.785C189.917 146.841 216.396 118.553 252.794 108.802ZM374.292 407.145C374.292 411.271 372.092 415.086 368.517 417.148L283.723 466.102C302.487 480.585 327.555 486.459 352.217 479.852C386.997 470.532 410.068 439.312 410.555 405.006V317.717C410.555 315.08 409.125 312.621 406.843 311.303L374.292 292.509V407.145ZM251.868 415.897C248.296 417.959 243.893 417.959 240.317 415.897L155.526 366.942C152.366 390.436 159.811 415.08 177.866 433.136H177.863C203.325 458.594 241.896 462.962 271.85 446.232L347.449 402.586C349.735 401.268 351.148 398.8 351.148 396.163V358.579L251.868 415.897ZM368.602 220.628C366.319 219.309 363.474 219.318 361.191 220.637L328.641 239.431L427.921 296.749C431.496 298.811 433.697 302.627 433.697 306.752V404.661C455.622 395.654 473.244 376.881 479.851 352.218C489.169 317.442 473.668 281.85 444.201 264.274L368.602 220.628ZM177.303 206.34C155.377 215.348 137.756 234.122 131.148 258.783C121.832 293.561 137.331 329.153 166.799 346.727L242.398 390.373C244.68 391.692 247.525 391.684 249.807 390.366L282.357 371.572L183.078 314.253C179.504 312.189 177.303 308.375 177.303 304.251V206.34ZM259.849 279.145V331.858L305.5 358.213L351.15 331.858V279.145L305.5 252.789L259.849 279.145ZM327.276 144.9C308.512 130.418 283.445 124.543 258.782 131.15C224.002 140.471 200.931 171.691 200.445 205.995V293.286C200.445 295.923 201.875 298.381 204.158 299.7L236.707 318.493V203.856C236.707 199.731 238.909 195.916 242.483 193.853L327.276 144.9ZM433.137 177.867C407.675 152.407 369.103 148.038 339.149 164.769L263.55 208.415C261.265 209.734 259.852 212.202 259.852 214.838V252.423L359.132 195.105C362.703 193.041 367.108 193.041 370.682 195.105L455.473 244.06C458.635 220.567 451.189 195.922 433.135 177.867H433.137Z";

const CLAUDE_PATH: &str = "m50.228 170.321 50.357-28.257.843-2.463-.843-1.361h-2.462l-8.426-.518-28.775-.778-24.952-1.037-24.175-1.296-6.092-1.297L0 125.796l.583-3.759 5.12-3.434 7.324.648 16.202 1.101 24.304 1.685 17.629 1.037 26.118 2.722h4.148l.583-1.685-1.426-1.037-1.101-1.037-25.147-17.045-27.22-18.017-14.258-10.37-7.713-5.25-3.888-4.925-1.685-10.758 7-7.713 9.397.649 2.398.648 9.527 7.323 20.35 15.75L94.817 91.9l3.889 3.24 1.555-1.102.195-.777-1.75-2.917-14.453-26.118-15.425-26.572-6.87-11.018-1.814-6.61c-.648-2.723-1.102-4.991-1.102-7.778l7.972-10.823L71.42 0 82.05 1.426l4.472 3.888 6.61 15.101 10.694 23.786 16.591 32.34 4.861 9.592 2.592 8.879.973 2.722h1.685v-1.556l1.36-18.211 2.528-22.36 2.463-28.776.843-8.1 4.018-9.722 7.971-5.25 6.222 2.981 5.12 7.324-.713 4.73-3.046 19.768-5.962 30.98-3.889 20.739h2.268l2.593-2.593 10.499-13.934 17.628-22.036 7.778-8.749 9.073-9.657 5.833-4.601h11.018l8.1 12.055-3.628 12.443-11.342 14.388-9.398 12.184-13.48 18.147-8.426 14.518.778 1.166 2.01-.194 30.46-6.481 16.462-2.982 19.637-3.37 8.88 4.148.971 4.213-3.5 8.62-20.998 5.184-24.628 4.926-36.682 8.685-.454.324.519.648 16.526 1.555 7.065.389h17.304l32.21 2.398 8.426 5.574 5.055 6.805-.843 5.184-12.962 6.611-17.498-4.148-40.83-9.721-14-3.5h-1.944v1.167l11.666 11.406 21.387 19.314 26.767 24.887 1.36 6.157-3.434 4.86-3.63-.518-23.526-17.693-9.073-7.972-20.545-17.304h-1.36v1.814l4.73 6.935 25.017 37.59 1.296 11.536-1.814 3.76-6.481 2.268-7.13-1.297-14.647-20.544-15.1-23.138-12.185-20.739-1.49.843-7.194 77.448-3.37 3.953-7.778 2.981-6.48-4.925-3.436-7.972 3.435-15.749 4.148-20.544 3.37-16.333 3.046-20.285 1.815-6.74-.13-.454-1.49.194-15.295 20.999-23.267 31.433-18.406 19.702-4.407 1.75-7.648-3.954.713-7.064 4.277-6.286 25.47-32.405 15.36-20.092 9.917-11.6-.065-1.686h-.583L44.07 198.125l-12.055 1.555-5.185-4.86.648-7.972 2.463-2.593 20.35-13.999-.064.065Z";

fn antigravity_bitmap() -> Option<&'static Bitmap> {
    static BITMAP: OnceLock<Option<Bitmap>> = OnceLock::new();
    BITMAP
        .get_or_init(|| Bitmap::from_png(include_bytes!("../../assets/antigravity.png")).ok())
        .as_ref()
}

/// Renders the exact native Verre provider mark for every Verre-supported agent
/// (matching `apps/web/src/components/AgentIcon.tsx` 1:1).
pub fn draw_agent_icon(ui: &mut Ui<'_>, agent_id: &str, size: f32) {
    let lower = agent_id.to_ascii_lowercase();
    let theme = ui.theme();
    let dark = theme.is_dark();
    let fg = theme.foreground;
    let muted = theme.muted_foreground;

    if matches!(lower.as_str(), "antigravity" | "agy") {
        if let Some(bmp) = antigravity_bitmap() {
            ui.image(bmp).w(Sizing::Fixed(size)).h(Sizing::Fixed(size));
            return;
        }
    }

    ui.canvas(size, size).paint(move |p| {
        let (w, h) = p.size();
        let stroke = |sw: f32| {
            StrokeStyle::new((sw * w / 24.0).max(1.1))
                .cap(LineCap::Round)
                .join(LineJoin::Round)
        };
        let fill_24 = |p: &mut Painter<'_>, d: &str, color: Color, rule: FillRule| {
            let path = parse_svg_path(d, (0.0, 0.0, 24.0, 24.0), (w, h));
            p.fill_path(&path, rule, color);
        };
        let stroke_24 = |p: &mut Painter<'_>, d: &str, sw: f32, color: Color| {
            let path = parse_svg_path(d, (0.0, 0.0, 24.0, 24.0), (w, h));
            p.stroke_path(&path, stroke(sw), color);
        };
        let fill_ellipse_24 =
            |p: &mut Painter<'_>, cx: f32, cy: f32, rx: f32, ry: f32, color: Color| {
                let path = ellipse_path_24(cx, cy, rx, ry, (w, h));
                p.fill_path(&path, FillRule::NonZero, color);
            };
        let rounded_rect_24 = |p: &mut Painter<'_>,
                               x: f32,
                               y: f32,
                               rw: f32,
                               rh: f32,
                               r: f32,
                               sw: f32,
                               color: Color| {
            let path = rounded_rect_path_24(x, y, rw, rh, r, (w, h));
            p.stroke_path(&path, stroke(sw), color);
        };

        match lower.as_str() {
            "codex" | "openai" => {
                let path = parse_svg_path(OPENAI_PATH, (100.0, 100.0, 411.0, 411.0), (w, h));
                p.fill_path(&path, FillRule::EvenOdd, fg);
            }
            "claude" | "claude-code" => {
                let path = parse_svg_path(CLAUDE_PATH, (0.0, 0.0, 256.0, 257.0), (w, h));
                p.fill_path(&path, FillRule::NonZero, Color::hex(0xd97757));
            }
            "devin" => {
                let c = if dark {
                    Color::hex(0x60a5fa)
                } else {
                    Color::hex(0x3b82f6)
                };
                stroke_24(p, "M12 2.8 19.9 7.4v9.2L12 21.2 4.1 16.6V7.4Z", 2.0, c);
                stroke_24(p, "M8.6 9.2h3.1a2.8 2.8 0 0 1 0 5.6H8.6Z", 2.0, c);
            }
            "kiro" => {
                let c = if dark {
                    Color::hex(0xa370ff)
                } else {
                    Color::hex(0x9046ff)
                };
                fill_24(
                    p,
                    "M5 11a7 7 0 0 1 14 0v8.6c0 .9-1.1 1.3-1.7.7L16 19l-1.6 1.6a1 1 0 0 1-1.4 0L12 19.6l-1 1a1 1 0 0 1-1.4 0L8 19l-1.3 1.3c-.6.6-1.7.2-1.7-.7Z",
                    c,
                    FillRule::NonZero,
                );
                fill_ellipse_24(p, 10.0, 11.2, 1.1, 1.6, Color::hex(0xffffff));
                fill_ellipse_24(p, 14.2, 11.2, 1.1, 1.6, Color::hex(0xffffff));
            }
            "gemini" => {
                let c = if dark {
                    Color::hex(0x669df6)
                } else {
                    Color::hex(0x4285f4)
                };
                fill_24(
                    p,
                    "M12 2c.7 5.2 4.8 9.3 10 10-5.2.7-9.3 4.8-10 10-.7-5.2-4.8-9.3-10-10 5.2-.7 9.3-4.8 10-10Z",
                    c,
                    FillRule::NonZero,
                );
            }
            "opencode" => {
                rounded_rect_24(p, 4.0, 4.0, 16.0, 16.0, 4.0, 2.1, fg);
                stroke_24(p, "M9.5 9.5 7 12l2.5 2.5M14.5 9.5 17 12l-2.5 2.5", 2.1, fg);
            }
            "cursor" => {
                fill_24(p, "M5 3.8 19.2 10.6l-6.1 2.1-2.2 6.1Z", fg, FillRule::NonZero);
            }
            "copilot" => {
                stroke_24(
                    p,
                    "M4.5 11.5C4.5 7.9 7.8 5 12 5s7.5 2.9 7.5 6.5V16a2.5 2.5 0 0 1-2.5 2.5H7A2.5 2.5 0 0 1 4.5 16Z",
                    1.9,
                    fg,
                );
                fill_ellipse_24(p, 9.5, 12.0, 1.1, 1.1, fg);
                fill_ellipse_24(p, 14.5, 12.0, 1.1, 1.1, fg);
            }
            "goose" => {
                stroke_24(
                    p,
                    "M6 18c0-3.5 2.8-6 6-6h2.2a2.8 2.8 0 0 0 2.6-1.8l1.2-3.4a2 2 0 0 0-3.5-1.8L11 9.5",
                    2.0,
                    fg,
                );
                stroke_24(p, "M17.5 6.5h2.2", 2.0, fg);
            }
            "cline" => {
                stroke_24(p, "M17.5 7.5a6.8 6.8 0 1 0 0 9", 2.1, fg);
                stroke_24(p, "m11 12 4.5-3M11 12l4.5 3", 2.1, fg);
            }
            "kimi" => {
                stroke_24(p, "M7 5v14M16.5 5 9 12l7.5 7", 2.1, fg);
            }
            "qwen-code" | "qwen" => {
                let c = if dark {
                    Color::hex(0x8b7eff)
                } else {
                    Color::hex(0x6d5dfc)
                };
                stroke_24(
                    p,
                    "M12 3.5 19.5 7.8 19.5 16.2 12 20.5 4.5 16.2 4.5 7.8Z",
                    2.1,
                    c,
                );
                stroke_24(p, "m13.5 14 4 3.5", 2.1, c);
            }
            "droid" => {
                rounded_rect_24(p, 5.0, 7.0, 14.0, 11.0, 3.0, 2.0, fg);
                stroke_24(p, "M9 4.5v2.5M15 4.5v2.5", 2.0, fg);
                fill_ellipse_24(p, 9.5, 12.0, 1.0, 1.0, fg);
                fill_ellipse_24(p, 14.5, 12.0, 1.0, 1.0, fg);
            }
            "amp" => {
                let c = if dark {
                    Color::hex(0xfb923c)
                } else {
                    Color::hex(0xea580c)
                };
                stroke_24(p, "M13 3 6.5 13h5l-1 8L17.5 11h-5Z", 2.1, c);
            }
            "auggie" => {
                stroke_24(p, "M5.5 18.5 12 4.5l6.5 14M8.2 13.5h7.6", 2.1, fg);
            }
            "vibe" => {
                let c = if dark {
                    Color::hex(0xfbbf24)
                } else {
                    Color::hex(0xf59e0b)
                };
                stroke_24(p, "m5 6 7 12L19 6", 2.2, c);
            }
            "kilo" => {
                stroke_24(p, "M6 6v12M13 6l-5 6 5 6M15.5 12h3.5", 2.1, fg);
            }
            "grok" => {
                let r = 7.5 * w / 24.0;
                p.circle((w * 0.5, h * 0.5), r, (2.1 * w / 24.0).max(1.1), fg);
                stroke_24(p, "M6 18 18 6", 2.1, fg);
            }
            "deepseek" | "dsh" => {
                let c = if dark {
                    Color::hex(0x6b87ff)
                } else {
                    Color::hex(0x4d6bfe)
                };
                stroke_24(
                    p,
                    "M4.5 14.5c2 3 5.5 4 9.5 3 3-.8 5-3 5.5-5.5-2.5-.5-4.2-2-4.8-4.5-3.2.8-5.7 2.5-7.7 5-1-.5-1.8-.3-2.5 2Z",
                    2.0,
                    c,
                );
                fill_ellipse_24(p, 13.5, 12.5, 0.9, 0.9, c);
            }
            "codebuddy" => {
                let c = if dark {
                    Color::hex(0x34d399)
                } else {
                    Color::hex(0x10b981)
                };
                rounded_rect_24(p, 4.0, 4.5, 16.0, 15.0, 4.5, 2.0, c);
                stroke_24(
                    p,
                    "M9.5 9.5 7.5 12l2 2.5M14.5 9.5l2 2.5-2 2.5M12.6 9l-1.2 6",
                    2.0,
                    c,
                );
            }
            "pi" => {
                stroke_24(p, "M4.5 7.5h15M9 7.5v9.5M15 7.5v9.5", 2.0, fg);
            }
            "trae" => {
                let c = if dark {
                    Color::hex(0xf87171)
                } else {
                    Color::hex(0xef4444)
                };
                rounded_rect_24(p, 4.0, 4.0, 16.0, 16.0, 4.0, 2.1, c);
                stroke_24(p, "M8.5 9h7M12 9v6.5", 2.1, c);
            }
            "rovo" => {
                stroke_24(p, "M6 20V4h7a4.5 4.5 0 0 1 0 9H6m6 0 6 7", 2.2, fg);
            }
            _ => {
                // Lucide BotIcon fallback for custom ACP commands
                stroke_24(p, "M12 8V4H8", 2.0, muted);
                rounded_rect_24(p, 4.0, 8.0, 16.0, 12.0, 2.5, 2.0, muted);
                stroke_24(p, "M2 14h2M20 14h2", 2.0, muted);
                fill_ellipse_24(p, 9.0, 14.0, 1.0, 1.0, muted);
                fill_ellipse_24(p, 15.0, 14.0, 1.0, 1.0, muted);
            }
        }
    });
}

fn ellipse_path_24(cx: f32, cy: f32, rx: f32, ry: f32, (w, h): (f32, f32)) -> Path {
    let sx = w / 24.0;
    let sy = h / 24.0;
    let (cx, cy, rx, ry) = (cx * sx, cy * sy, rx * sx, ry * sy);
    let k = 0.552_284_8;
    let mut path = Path::new();
    path.move_to(cx + rx, cy)
        .cubic_to(cx + rx, cy + k * ry, cx + k * rx, cy + ry, cx, cy + ry)
        .cubic_to(cx - k * rx, cy + ry, cx - rx, cy + k * ry, cx - rx, cy)
        .cubic_to(cx - rx, cy - k * ry, cx - k * rx, cy - ry, cx, cy - ry)
        .cubic_to(cx + k * rx, cy - ry, cx + rx, cy - k * ry, cx + rx, cy)
        .close();
    path
}

fn rounded_rect_path_24(x: f32, y: f32, rw: f32, rh: f32, r: f32, (w, h): (f32, f32)) -> Path {
    let sx = w / 24.0;
    let sy = h / 24.0;
    let (x, y, rw, rh) = (x * sx, y * sy, rw * sx, rh * sy);
    let r = (r * sx).min(rw * 0.5).min(rh * 0.5);
    let k = r * 0.552_284_8;
    let mut path = Path::new();
    path.move_to(x + r, y)
        .line_to(x + rw - r, y)
        .cubic_to(x + rw - r + k, y, x + rw, y + r - k, x + rw, y + r)
        .line_to(x + rw, y + rh - r)
        .cubic_to(
            x + rw,
            y + rh - r + k,
            x + rw - r + k,
            y + rh,
            x + rw - r,
            y + rh,
        )
        .line_to(x + r, y + rh)
        .cubic_to(x + r - k, y + rh, x, y + rh - r + k, x, y + rh - r)
        .line_to(x, y + r)
        .cubic_to(x, y + r - k, x + r - k, y, x + r, y)
        .close();
    path
}

/// Parses an SVG `d` attribute string into a scaled CPUI `Path`.
/// Supports M/m, L/l, H/h, V/v, C/c, S/s, Q/q, A/a, Z/z.
pub(crate) fn parse_svg_path(d: &str, viewbox: (f32, f32, f32, f32), size: (f32, f32)) -> Path {
    let (vx, vy, vw, vh) = viewbox;
    let sx = size.0 / vw;
    let sy = size.1 / vh;
    let map = |x: f32, y: f32| ((x - vx) * sx, (y - vy) * sy);

    let mut path = Path::new();
    let bytes = d.as_bytes();
    let mut i = 0usize;
    let mut cmd = b' ';
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    let mut start_x = 0.0f32;
    let mut start_y = 0.0f32;
    let mut prev_c2: Option<(f32, f32)> = None;

    let skip_sep = |bytes: &[u8], i: &mut usize| {
        while *i < bytes.len() && (bytes[*i].is_ascii_whitespace() || bytes[*i] == b',') {
            *i += 1;
        }
    };

    let next_num = |bytes: &[u8], i: &mut usize| -> Option<f32> {
        skip_sep(bytes, i);
        let start = *i;
        if *i < bytes.len() && (bytes[*i] == b'+' || bytes[*i] == b'-') {
            *i += 1;
        }
        let mut saw_digit = false;
        while *i < bytes.len() && bytes[*i].is_ascii_digit() {
            saw_digit = true;
            *i += 1;
        }
        if *i < bytes.len() && bytes[*i] == b'.' {
            *i += 1;
            while *i < bytes.len() && bytes[*i].is_ascii_digit() {
                saw_digit = true;
                *i += 1;
            }
        }
        if !saw_digit {
            *i = start;
            return None;
        }
        if *i < bytes.len() && (bytes[*i] == b'e' || bytes[*i] == b'E') {
            let exp_start = *i;
            *i += 1;
            if *i < bytes.len() && (bytes[*i] == b'+' || bytes[*i] == b'-') {
                *i += 1;
            }
            let mut exp_digits = false;
            while *i < bytes.len() && bytes[*i].is_ascii_digit() {
                exp_digits = true;
                *i += 1;
            }
            if !exp_digits {
                *i = exp_start;
            }
        }
        std::str::from_utf8(&bytes[start..*i]).ok()?.parse().ok()
    };

    let next_flag = |bytes: &[u8], i: &mut usize| -> Option<bool> {
        skip_sep(bytes, i);
        if *i >= bytes.len() {
            return None;
        }
        match bytes[*i] {
            b'0' => {
                *i += 1;
                Some(false)
            }
            b'1' => {
                *i += 1;
                Some(true)
            }
            _ => None,
        }
    };

    while i < bytes.len() {
        skip_sep(bytes, &mut i);
        if i >= bytes.len() {
            break;
        }
        if bytes[i].is_ascii_alphabetic() {
            cmd = bytes[i];
            i += 1;
        }
        match cmd {
            b'M' | b'm' => {
                let (Some(x), Some(y)) = (next_num(bytes, &mut i), next_num(bytes, &mut i)) else {
                    break;
                };
                if cmd == b'm' {
                    cx += x;
                    cy += y;
                } else {
                    cx = x;
                    cy = y;
                }
                start_x = cx;
                start_y = cy;
                let (mx, my) = map(cx, cy);
                path.move_to(mx, my);
                prev_c2 = None;
                // Subsequent coordinate pairs after M/m are implicit L/l
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (next_num(bytes, &mut i), next_num(bytes, &mut i)) else {
                    break;
                };
                if cmd == b'l' {
                    cx += x;
                    cy += y;
                } else {
                    cx = x;
                    cy = y;
                }
                let (lx, ly) = map(cx, cy);
                path.line_to(lx, ly);
                prev_c2 = None;
            }
            b'H' | b'h' => {
                let Some(x) = next_num(bytes, &mut i) else {
                    break;
                };
                cx = if cmd == b'h' { cx + x } else { x };
                let (lx, ly) = map(cx, cy);
                path.line_to(lx, ly);
                prev_c2 = None;
            }
            b'V' | b'v' => {
                let Some(y) = next_num(bytes, &mut i) else {
                    break;
                };
                cy = if cmd == b'v' { cy + y } else { y };
                let (lx, ly) = map(cx, cy);
                path.line_to(lx, ly);
                prev_c2 = None;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                ) else {
                    break;
                };
                let (ax1, ay1, ax2, ay2, ax, ay) = if cmd == b'c' {
                    (cx + x1, cy + y1, cx + x2, cy + y2, cx + x, cy + y)
                } else {
                    (x1, y1, x2, y2, x, y)
                };
                let (p1x, p1y) = map(ax1, ay1);
                let (p2x, p2y) = map(ax2, ay2);
                let (px, py) = map(ax, ay);
                path.cubic_to(p1x, p1y, p2x, p2y, px, py);
                prev_c2 = Some((ax2, ay2));
                cx = ax;
                cy = ay;
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                ) else {
                    break;
                };
                let (ax1, ay1) = match prev_c2 {
                    Some((px2, py2)) => (2.0 * cx - px2, 2.0 * cy - py2),
                    None => (cx, cy),
                };
                let (ax2, ay2, ax, ay) = if cmd == b's' {
                    (cx + x2, cy + y2, cx + x, cy + y)
                } else {
                    (x2, y2, x, y)
                };
                let (p1x, p1y) = map(ax1, ay1);
                let (p2x, p2y) = map(ax2, ay2);
                let (px, py) = map(ax, ay);
                path.cubic_to(p1x, p1y, p2x, p2y, px, py);
                prev_c2 = Some((ax2, ay2));
                cx = ax;
                cy = ay;
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                ) else {
                    break;
                };
                let (ax1, ay1, ax, ay) = if cmd == b'q' {
                    (cx + x1, cy + y1, cx + x, cy + y)
                } else {
                    (x1, y1, x, y)
                };
                let (p1x, p1y) = map(ax1, ay1);
                let (px, py) = map(ax, ay);
                path.quad_to(p1x, p1y, px, py);
                prev_c2 = None;
                cx = ax;
                cy = ay;
            }
            b'A' | b'a' => {
                let (
                    Some(rx),
                    Some(ry),
                    Some(rot_deg),
                    Some(large_arc),
                    Some(sweep),
                    Some(x),
                    Some(y),
                ) = (
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_flag(bytes, &mut i),
                    next_flag(bytes, &mut i),
                    next_num(bytes, &mut i),
                    next_num(bytes, &mut i),
                )
                else {
                    break;
                };
                let (ax, ay) = if cmd == b'a' {
                    (cx + x, cy + y)
                } else {
                    (x, y)
                };
                arc_to_cubics(
                    &mut path,
                    (cx, cy),
                    (ax, ay),
                    (rx, ry),
                    rot_deg,
                    large_arc,
                    sweep,
                    &map,
                );
                prev_c2 = None;
                cx = ax;
                cy = ay;
            }
            b'Z' | b'z' => {
                path.close();
                cx = start_x;
                cy = start_y;
                prev_c2 = None;
            }
            _ => break,
        }
    }
    path
}

#[allow(clippy::too_many_arguments)]
fn arc_to_cubics(
    path: &mut Path,
    (x1, y1): (f32, f32),
    (x2, y2): (f32, f32),
    (rx_in, ry_in): (f32, f32),
    rot_deg: f32,
    large_arc: bool,
    sweep: bool,
    map: &impl Fn(f32, f32) -> (f32, f32),
) {
    let (mut rx, mut ry) = (rx_in.abs(), ry_in.abs());
    if rx < 1e-6 || ry < 1e-6 || ((x1 - x2).abs() < 1e-6 && (y1 - y2).abs() < 1e-6) {
        let (lx, ly) = map(x2, y2);
        path.line_to(lx, ly);
        return;
    }

    let phi = rot_deg.to_radians();
    let (sin_p, cos_p) = phi.sin_cos();
    let dx2 = (x1 - x2) * 0.5;
    let dy2 = (y1 - y2) * 0.5;
    let x1p = cos_p * dx2 + sin_p * dy2;
    let y1p = -sin_p * dx2 + cos_p * dy2;

    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }

    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = (rx2 * y1p2 + ry2 * x1p2).max(1e-12);
    let factor = (num / den).sqrt() * if large_arc == sweep { -1.0 } else { 1.0 };

    let cxp = factor * (rx * y1p / ry);
    let cyp = factor * (-ry * x1p / rx);
    let cx = cos_p * cxp - sin_p * cyp + (x1 + x2) * 0.5;
    let cy = sin_p * cxp + cos_p * cyp + (y1 + y2) * 0.5;

    let vec_angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let det = ux * vy - uy * vx;
        det.atan2(dot)
    };

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let theta1 = vec_angle(1.0, 0.0, ux, uy);
    let mut dtheta = vec_angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += TAU;
    }

    let segs = (dtheta.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let delta = dtheta / segs as f32;
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();
    let _ = PI;

    for s in 0..segs {
        let a1 = theta1 + delta * s as f32;
        let a2 = a1 + delta;
        let (sin1, cos1) = a1.sin_cos();
        let (sin2, cos2) = a2.sin_cos();

        let p1x = cos1 - alpha * sin1;
        let p1y = sin1 + alpha * cos1;
        let p2x = cos2 + alpha * sin2;
        let p2y = sin2 - alpha * cos2;

        let to_world = |ex: f32, ey: f32| {
            let wx = cos_p * (rx * ex) - sin_p * (ry * ey) + cx;
            let wy = sin_p * (rx * ex) + cos_p * (ry * ey) + cy;
            map(wx, wy)
        };

        let (c1x, c1y) = to_world(p1x, p1y);
        let (c2x, c2y) = to_world(p2x, p2y);
        let (ex, ey) = to_world(cos2, sin2);
        path.cubic_to(c1x, c1y, c2x, c2y, ex, ey);
    }
}
