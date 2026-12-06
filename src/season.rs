//! Seasonal New Year / Winter theming for the client: date-window activation, user preference
//! (`SeasonalTheme`), and shared pixel-art drawing helpers (Santa hat, falling pixel snow,
//! fairy-light garland bulbs for `menu_notes`, festive bursts, and the New Year greeting).
//!
//! All decorations stay out of active gameplay screens so playfield readability is untouched.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::hit::Canvas;
use crate::render::{self, Shape, art_pixel_size, rgba, snap_art_position};

/// Active seasonal look for the current frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Season {
    #[default]
    None,
    NewYear,
}

impl Season {
    pub fn is_new_year(self) -> bool {
        self == Season::NewYear
    }
}

/// Player preference for seasonal decorations (`Settings -> Video -> Seasonal theme`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SeasonalTheme {
    #[default]
    Auto,
    On,
    Off,
}

impl SeasonalTheme {
    pub const ALL: [SeasonalTheme; 3] =
        [SeasonalTheme::Auto, SeasonalTheme::On, SeasonalTheme::Off];

    pub fn name(self) -> &'static str {
        match self {
            SeasonalTheme::Auto => tr!("Auto", "自動", "Авто"),
            SeasonalTheme::On => tr!("On", "オン", "Вкл"),
            SeasonalTheme::Off => tr!("Off", "オフ", "Выкл"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            SeasonalTheme::Auto => "auto",
            SeasonalTheme::On => "on",
            SeasonalTheme::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<SeasonalTheme> {
        SeasonalTheme::ALL
            .into_iter()
            .find(|t| t.key().eq_ignore_ascii_case(s.trim()))
    }

    pub fn step(self, dir: i32) -> SeasonalTheme {
        let i = SeasonalTheme::ALL
            .iter()
            .position(|&t| t == self)
            .unwrap_or(0) as i32;
        SeasonalTheme::ALL[(i + dir).rem_euclid(SeasonalTheme::ALL.len() as i32) as usize]
    }
}

/// Converts Unix seconds (UTC) to `(month, day)` in `1..=12` and `1..=31`.
///
/// Uses Howard Hinnant's civil-from-days algorithm so no date crate is needed.
pub fn month_day_from_unix(secs: i64) -> (u8, u8) {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (m as u8, d as u8)
}

/// Whether `(month, day)` falls inside the automatic New Year / Winter window (Dec 15 - Jan 15).
pub fn in_new_year_window(month: u8, day: u8) -> bool {
    (month == 12 && day >= 15) || (month == 1 && day <= 15)
}

/// Whether `(month, day)` falls on New Year's Eve / New Year's days (Dec 31 - Jan 2).
pub fn is_new_year_days(month: u8, day: u8) -> bool {
    (month == 12 && day == 31) || (month == 1 && day <= 2)
}

/// Today's `(month, day)` cached once per process so drawing never queries the OS clock per frame.
pub fn today_month_day() -> (u8, u8) {
    static TODAY: OnceLock<(u8, u8)> = OnceLock::new();
    *TODAY.get_or_init(|| {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        month_day_from_unix(secs)
    })
}

/// Optional `TAIKO_SEASON` environment override (`new_year` / `none`), cached once per process.
fn env_override() -> Option<Season> {
    static OVERRIDE: OnceLock<Option<Season>> = OnceLock::new();
    *OVERRIDE.get_or_init(|| {
        let raw = std::env::var("TAIKO_SEASON").ok()?;
        match raw.trim().to_ascii_lowercase().as_str() {
            "new_year" | "newyear" | "winter" | "on" | "1" | "true" => Some(Season::NewYear),
            "none" | "off" | "0" | "false" => Some(Season::None),
            _ => None,
        }
    })
}

/// Resolves the active season for a frame.
///
/// When `date_override` is `Some((month, day))` (used by tests for determinism), `TAIKO_SEASON`
/// is skipped and the supplied date is evaluated through the same `SeasonalTheme` rules as prod.
pub fn resolve(pref: SeasonalTheme, date_override: Option<(u8, u8)>) -> Season {
    if date_override.is_none()
        && let Some(forced) = env_override()
    {
        return forced;
    }
    match pref {
        SeasonalTheme::Off => Season::None,
        SeasonalTheme::On => Season::NewYear,
        SeasonalTheme::Auto => {
            let (m, d) = date_override.unwrap_or_else(today_month_day);
            if in_new_year_window(m, d) {
                Season::NewYear
            } else {
                Season::None
            }
        }
    }
}

/// Whether the New Year's Eve / Day greeting subline should show on this frame.
pub fn greeting_for(pref: SeasonalTheme, date_override: Option<(u8, u8)>) -> bool {
    if !resolve(pref, date_override).is_new_year() {
        return false;
    }
    let (m, d) = date_override.unwrap_or_else(today_month_day);
    is_new_year_days(m, d)
}

/// Active season of the frame being built on this thread.
pub fn active() -> Season {
    render::theme().season
}

/// True when the New Year seasonal theme is active on the current frame.
pub fn is_new_year() -> bool {
    active().is_new_year()
}

/// True when the Dec 31 - Jan 2 greeting should show on the current frame.
pub fn show_greeting() -> bool {
    render::theme().new_year_greeting
}

/// 16x11 pixel-art Santa hat matching the client's pixel palette:
/// `.` transparent, `k` dark outline, `r` red cap, `h` lit red highlight, `s` shaded red,
/// `w` bright white fur/pom-pom, `c` cool shaded white.
const SANTA_HAT: [&str; 11] = [
    "......kkkk......",
    ".....khrrrk.....",
    "....khhrrrrk....",
    "...khrrrrrsskk..",
    "..khrrrrrssrkwk.",
    "..krrrrrssskwwk.",
    ".krrrrrsssk.kck.",
    ".kkkkkkkkk...kk.",
    "kwwwwwwwwwwk....",
    "kwwccccccwwk....",
    ".kkkkkkkkkk.....",
];

/// Draws the pixel-art Santa hat anchored with its cuff centred at `(cx, cuff_y)`, `width` units
/// wide, rotated by `angle` radians. Follows `style.rs` kiai red/cyan glitch when `kiai > 0`.
pub fn draw_santa_hat(
    c: &mut Canvas,
    cx: f32,
    cuff_y: f32,
    width: f32,
    angle: f32,
    alpha: f32,
    kiai: f32,
) {
    if alpha <= 0.01 || width <= 0.0 {
        return;
    }
    let cols = SANTA_HAT[0].len() as f32;
    let rows = SANTA_HAT.len() as f32;
    let px = width / cols;
    // Anchor around the fur cuff centre (col ~5.5, row ~9.0) so the hat sits naturally on a circle.
    let anchor_x = 5.5;
    let anchor_y = 9.0;
    let (sin_a, cos_a) = angle.sin_cos();

    let mut draw_pass = |dx: f32, dy: f32, tint: Option<u32>, pass_alpha: f32| {
        for (ry, line) in SANTA_HAT.iter().enumerate() {
            for (rx, ch) in line.bytes().enumerate() {
                let base_col = match ch {
                    b'k' => 0x11111a,
                    b'r' => 0xeb452c,
                    b'h' => 0xff705a,
                    b's' => 0xa32318,
                    b'w' => 0xf5f7ff,
                    b'c' => 0xbbc7de,
                    _ => continue,
                };
                let col = tint.unwrap_or(base_col);
                let lx = (rx as f32 + 0.5 - anchor_x) * px;
                let ly = (ry as f32 + 0.5 - anchor_y) * px;
                let wx = cx + lx * cos_a - ly * sin_a + dx;
                let wy = cuff_y + lx * sin_a + ly * cos_a + dy;
                c.shapes.push(Shape {
                    center: [wx, wy],
                    half: [px * 0.5 + 0.08, px * 0.5 + 0.08],
                    fill: rgba(col, pass_alpha),
                    border: [0.0; 4],
                    params: [0.0; 4],
                    angle,
                });
            }
        }
    };

    // Subtle kiai glitch ghost behind the hat, matching menu notes and style::title.
    if kiai > 0.15 && render::animations() {
        let split = (px * 0.85 * kiai).min(2.2);
        let ga = alpha * 0.28 * kiai;
        draw_pass(-split, 0.0, Some(0x2a9fb5), ga);
        draw_pass(split, 0.0, Some(0x9f2137), ga);
    }
    let _ = rows;
    draw_pass(0.0, 0.0, None, alpha);
}

/// Number of procedural pixel snowflakes in the fixed-size pool (zero heap allocations).
const SNOW_COUNT: usize = 110;

/// Draws multi-layer falling pixel snow across the screen behind UI panels.
///
/// `clock_ms` is a continuous monotonic clock (such as `menu_notes::Drift::clock` or screen age)
/// so transitions between main menu and song select keep flakes moving without popping.
pub fn draw_snow(c: &mut Canvas, clock_ms: f32, kiai: f32, alpha: f32) {
    if alpha <= 0.01 || c.width <= 0.0 {
        return;
    }
    let animated = render::animations();
    let secs = if animated { clock_ms / 1000.0 } else { 0.0 };
    let w = c.width + 24.0;
    let h = render::VIRTUAL_HEIGHT + 24.0;
    let unit = art_pixel_size(1.5);
    let kiai_lift = if animated { 1.0 + kiai * 0.25 } else { 1.0 };

    for i in 0..SNOW_COUNT {
        let h1 = hash_u32(i as u32 ^ 0x51a7_9c3d);
        let h2 = hash_u32(i as u32 ^ 0x9e37_79b9);
        let h3 = hash_u32(i as u32 ^ 0x2c1b_3c6d);

        // 3 depth layers: 0 = far 1.5u pixel, 1 = mid 2.5u pixel, 2 = near pixel-art snowflake cross.
        let layer = i % 3;
        let base_x = (h1 as f32 / u32::MAX as f32) * w;
        let base_y = (h2 as f32 / u32::MAX as f32) * h;
        let phase = (h3 as f32 / u32::MAX as f32) * std::f32::consts::TAU;

        let (speed_y, sway_amp, sway_freq, base_alpha) = match layer {
            0 => (14.0, 6.0, 0.45, 0.34),
            1 => (24.0, 11.0, 0.65, 0.56),
            _ => (36.0, 16.0, 0.85, 0.78),
        };

        let y = (base_y + secs * speed_y).rem_euclid(h) - 12.0;
        let wind = secs * (3.5 + layer as f32 * 2.5);
        let sway = (secs * sway_freq + phase).sin() * sway_amp;
        let x = (base_x + wind + sway).rem_euclid(w) - 12.0;

        let twinkle = if animated {
            0.84 + 0.16 * (secs * (1.8 + layer as f32 * 0.5) + phase).sin()
        } else {
            1.0
        };
        let a = (base_alpha * twinkle * kiai_lift * alpha).clamp(0.0, 0.92);
        let col = if layer == 2 && (h3 & 3) == 0 {
            rgba(0xd6f2ff, a)
        } else {
            rgba(0xf6f9ff, a)
        };

        let [sx, sy] = snap_art_position([x, y]);
        match layer {
            0 => c.rect(sx, sy, unit, unit, col),
            1 => c.rect(sx, sy, unit * 1.7, unit * 1.7, col),
            _ => {
                // Crisp pixel-art snowflake cross with subtle soft halo so it reads over any bg.
                let u = unit * 1.25;
                c.circle(
                    sx + u * 0.5,
                    sy + u * 0.5,
                    u * 2.4,
                    rgba(0xd9f0ff, a * 0.16),
                    [0.0; 4],
                    0.0,
                );
                c.rect(sx - u, sy, u * 3.0, u, col);
                c.rect(sx, sy - u, u, u * 3.0, col);
            }
        }
    }
}

/// Picks a fairy-light bulb colour directly from the note's Don/Kat colour so the garland keeps
/// the beatmap's real Don/Kat pattern readable instead of cycling random colours.
pub fn garland_bulb_colour(don: u32, kat_col: u32, kat: bool) -> u32 {
    if kat { kat_col } else { don }
}

/// Draws one segment of the dark fairy-light garland wire between `a` and `b`.
pub fn draw_garland_wire_segment(c: &mut Canvas, a: [f32; 2], b: [f32; 2], alpha: f32) {
    if alpha <= 0.005 {
        return;
    }
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 0.1 {
        return;
    }
    c.shapes.push(Shape {
        center: [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
        half: [len * 0.5 + 0.4, 0.9],
        fill: rgba(0x1b242c, alpha),
        border: [0.0; 4],
        params: [0.0; 4],
        angle: dy.atan2(dx),
    });
}

/// Draws a single background note as a glowing pixel-art fairy-light bulb hanging from the wire.
#[allow(clippy::too_many_arguments)]
pub fn draw_garland_bulb(
    c: &mut Canvas,
    x: f32,
    y: f32,
    r: f32,
    colour: u32,
    alpha: f32,
    kiai: f32,
    kick: f32,
) {
    if alpha <= 0.005 {
        return;
    }
    let glow_boost = 1.0 + kiai * 0.55 + kick * 0.35;
    let halo_r = r * (1.75 + kiai * 0.35);
    let bulb_y = y + r * 0.55;

    // Soft outer halo so bulbs feel warm and luminous without overpowering foreground text.
    c.circle(
        x,
        bulb_y,
        halo_r,
        rgba(colour, (alpha * 0.24 * glow_boost).min(0.45)),
        [0.0; 4],
        0.0,
    );
    // Tiny dark socket seated right on the wire.
    let sock_w = (r * 0.52).max(2.0);
    let sock_h = (r * 0.36).max(1.8);
    c.rect(
        x - sock_w * 0.5,
        y - sock_h * 0.35,
        sock_w,
        sock_h,
        rgba(0x161c22, (alpha * 1.4).min(0.85)),
    );
    // Glowing bulb body (slightly vertical teardrop/pill) + bright pixel specular highlight.
    let bw = r * 0.86;
    let bh = r * 1.12;
    c.round_rect(
        [x - bw * 0.5, bulb_y - bh * 0.48],
        [bw, bh],
        bw * 0.48,
        rgba(colour, (alpha * 1.15 * glow_boost).min(0.95)),
        [0.0; 4],
        0.0,
    );
    let spec = (r * 0.28).max(1.2);
    c.rect(
        x - bw * 0.24,
        bulb_y - bh * 0.22,
        spec,
        spec,
        rgba(0xffffff, (alpha * 0.85 * glow_boost).min(0.85)),
    );
}

/// Draws festive pixel snowflakes and warm gold sparkles bursting outward from `(cx, cy)`.
/// `progress` runs `0.0..=1.0`.
pub fn draw_festive_burst(
    c: &mut Canvas,
    cx: f32,
    cy: f32,
    progress: f32,
    radius: f32,
    alpha: f32,
) {
    if alpha <= 0.01 || !(0.0..=1.0).contains(&progress) {
        return;
    }
    let ease = 1.0 - (1.0 - progress).powi(3);
    let fade = (1.0 - progress).powf(1.4) * alpha;
    if fade <= 0.01 {
        return;
    }
    let px = art_pixel_size(1.6);
    const SPARKS: usize = 10;
    for i in 0..SPARKS {
        let angle = (i as f32 / SPARKS as f32) * std::f32::consts::TAU + 0.3;
        let reach = radius * (0.55 + 0.45 * ((i * 7 % 5) as f32 / 4.0)) * ease;
        let x = cx + angle.cos() * reach;
        let y = cy + angle.sin() * reach + progress * progress * 8.0;
        let [sx, sy] = snap_art_position([x, y]);
        let col = match i % 3 {
            0 => rgba(0xffd34d, fade),
            1 => rgba(0xe8f6ff, fade),
            _ => rgba(0x52d6f4, fade * 0.9),
        };
        if i % 2 == 0 {
            // Small pixel cross snowflake.
            c.rect(sx - px, sy, px * 3.0, px, col);
            c.rect(sx, sy - px, px, px * 3.0, col);
        } else {
            // Crisp gold/ice sparkle diamond pixel.
            c.rect(sx, sy, px * 1.4, px * 1.4, col);
        }
    }
}

/// Subtle celebratory subline shown on New Year's Eve / New Year's days (Dec 31 - Jan 2).
pub fn draw_greeting(c: &mut Canvas, cx: f32, y: f32, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    let label = tr!(
        "* HAPPY NEW YEAR! *",
        "* あけましておめでとう! *",
        "* С НОВЫМ ГОДОМ! *"
    );
    let size = 10.0;
    let w = Canvas::text_width(size, label);
    let x = cx - w * 0.5;
    let kiai = render::theme().kiai;
    if kiai > 0.15 && render::animations() {
        let dx = 1.5 * kiai;
        c.text(x - dx, y, size, rgba(0x2a9fb5, alpha * 0.45 * kiai), label);
        c.text(x + dx, y, size, rgba(0xeb452c, alpha * 0.45 * kiai), label);
    }
    c.text(x, y, size, rgba(0xffd34d, alpha), label);
}

/// Draws pixel-art accumulated snowdrifts, frosty corner ice, and hanging icicles on a panel
/// (used on the main menu playfield lane).
pub fn draw_panel_frost(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
    if w <= 24.0 || h <= 24.0 {
        return;
    }
    let px = art_pixel_size(2.0);
    let inset = 6.0;

    // 1. Subtle frosty ice sheen along the top inner border and corners of the panel.
    c.rect(x + 4.0, y + 1.0, w - 8.0, px * 1.5, rgba(0xa8dcff, 0.14));
    c.rect(
        x + 4.0,
        y + h - px * 1.5 - 1.0,
        w - 8.0,
        px * 1.5,
        rgba(0x7cb8e8, 0.12),
    );
    // Stepped pixel frost triangles tucked into the four corners.
    for &(cx, cy, sx, sy) in &[
        (x + 3.0, y + 3.0, 1.0_f32, 1.0_f32),
        (x + w - 3.0 - px, y + 3.0, -1.0, 1.0),
        (x + 3.0, y + h - 3.0 - px, 1.0, -1.0),
        (x + w - 3.0 - px, y + h - 3.0 - px, -1.0, -1.0),
    ] {
        for row in 0..5 {
            let len = 5 - row;
            let rx = if sx > 0.0 {
                cx
            } else {
                cx - (len - 1) as f32 * px
            };
            let ry = cy + sy * row as f32 * px;
            c.rect(
                rx,
                ry,
                len as f32 * px,
                px,
                rgba(0xbce4ff, 0.16 - row as f32 * 0.025),
            );
        }
    }

    // 2. Accumulated pixel snowdrifts along the top edge of the panel.
    let cols = ((w - 2.0 * inset) / px).floor().max(0.0) as usize;
    for col in 0..cols {
        let u = col as f32 / cols.max(1) as f32;
        // Taper smoothly near the left/right rounded corners.
        let edge = (u * 14.0).min((1.0 - u) * 14.0).clamp(0.0, 1.0);
        // Organic snowdrift mounds using layered low-frequency waves.
        let wave = 0.52
            + 0.28 * (u * std::f32::consts::TAU * 3.0 + 0.4).sin()
            + 0.20 * (u * std::f32::consts::TAU * 7.0 + 1.9).cos();
        let height_px = ((1.0 + wave * 3.4) * edge).round() as i32;
        if height_px <= 0 {
            continue;
        }
        let bx = x + inset + col as f32 * px;
        let top_y = y - height_px as f32 * px + px;

        // Crisp dark outline above the snow mound so it reads cleanly over light backgrounds.
        c.rect(
            bx,
            top_y - px * 0.6,
            px + 0.15,
            px * 0.65,
            rgba(0x111520, 0.55),
        );
        // Main bright white snow body.
        c.rect(
            bx,
            top_y,
            px + 0.15,
            height_px as f32 * px + 0.15,
            rgba(0xf4f8ff, 0.94),
        );
        // Cool icy-blue lower lip where the snow settles onto the panel edge.
        c.rect(bx, y, px + 0.15, px * 1.05, rgba(0xb4d3f2, 0.88));
        // Occasional small overhanging snow lip drooping onto the dark panel frame.
        if (hash_u32(col as u32 ^ 0x3141_5926) & 7) == 0 && edge > 0.7 {
            c.rect(bx, y + px, px + 0.15, px * 0.9, rgba(0xd8ecff, 0.75));
        }
    }

    // 3. Translucent pixel icicles hanging from the bottom edge of the panel (denser on the sides
    //    so the centre above the PLAY title stays clean).
    let icicle_step = px * 3.0;
    let slots = ((w - 24.0) / icicle_step).floor().max(0.0) as usize;
    for s in 0..slots {
        let u = (s as f32 + 0.5) / slots.max(1) as f32;
        let h_val = hash_u32(s as u32 ^ 0x9c4e_71a3);
        let centre_dist = (u - 0.5).abs() * 2.0; // 0 in middle, 1 at edges
        // Keep middle sparser and shorter so the PLAY title below is untouched.
        let threshold = if centre_dist < 0.32 { 2 } else { 5 };
        if (h_val % 10) >= threshold {
            continue;
        }
        let max_len = if centre_dist < 0.32 { 3 } else { 7 };
        let len_px = 2 + ((h_val >> 4) % max_len) as usize;
        let ix = x + 12.0 + s as f32 * icicle_step;
        let iy = y + h - 0.5;
        for row in 0..len_px {
            let taper = 1.0 - (row as f32 / len_px as f32);
            let iw = if taper > 0.62 {
                px * 2.0
            } else if taper > 0.25 {
                px * 1.35
            } else {
                px * 0.85
            };
            let a = (0.72 - row as f32 * 0.06).clamp(0.28, 0.75);
            c.rect(
                ix - iw * 0.5,
                iy + row as f32 * px,
                iw,
                px + 0.1,
                rgba(0x9bd6ff, a),
            );
            // Left-side icy specular glint.
            c.rect(
                ix - iw * 0.5,
                iy + row as f32 * px,
                (px * 0.55).min(iw),
                px + 0.1,
                rgba(0xf2faff, (a + 0.18).min(0.92)),
            );
        }
    }
}

fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_date_boundaries() {
        // 2026-12-14 12:00:00 UTC -> (12, 14)
        assert_eq!(month_day_from_unix(1_797_249_600), (12, 14));
        // 2026-12-15 00:00:00 UTC -> (12, 15)
        assert_eq!(month_day_from_unix(1_797_292_800), (12, 15));
        // 2026-12-31 23:59:59 UTC -> (12, 31)
        assert_eq!(month_day_from_unix(1_798_761_599), (12, 31));
        // 2027-01-01 00:00:00 UTC -> (1, 1)
        assert_eq!(month_day_from_unix(1_798_761_600), (1, 1));
        // 2027-01-15 23:59:59 UTC -> (1, 15)
        assert_eq!(month_day_from_unix(1_800_057_599), (1, 15));
        // 2027-01-16 00:00:00 UTC -> (1, 16)
        assert_eq!(month_day_from_unix(1_800_057_600), (1, 16));
        // Leap day: 2024-02-29 12:00:00 UTC -> (2, 29)
        assert_eq!(month_day_from_unix(1_709_208_000), (2, 29));
    }

    #[test]
    fn window_and_preference_resolution() {
        assert!(!in_new_year_window(12, 14));
        assert!(in_new_year_window(12, 15));
        assert!(in_new_year_window(12, 31));
        assert!(in_new_year_window(1, 1));
        assert!(in_new_year_window(1, 15));
        assert!(!in_new_year_window(1, 16));
        assert!(!in_new_year_window(6, 1));

        // Auto respects the window.
        assert_eq!(resolve(SeasonalTheme::Auto, Some((12, 14))), Season::None);
        assert_eq!(
            resolve(SeasonalTheme::Auto, Some((12, 15))),
            Season::NewYear
        );
        assert_eq!(resolve(SeasonalTheme::Auto, Some((1, 15))), Season::NewYear);
        assert_eq!(resolve(SeasonalTheme::Auto, Some((1, 16))), Season::None);

        // On / Off override the calendar window.
        assert_eq!(resolve(SeasonalTheme::On, Some((6, 1))), Season::NewYear);
        assert_eq!(resolve(SeasonalTheme::Off, Some((12, 31))), Season::None);

        // Greeting only on Dec 31 - Jan 2 while active.
        assert!(!greeting_for(SeasonalTheme::Auto, Some((12, 30))));
        assert!(greeting_for(SeasonalTheme::Auto, Some((12, 31))));
        assert!(greeting_for(SeasonalTheme::Auto, Some((1, 1))));
        assert!(greeting_for(SeasonalTheme::Auto, Some((1, 2))));
        assert!(!greeting_for(SeasonalTheme::Auto, Some((1, 3))));
        assert!(!greeting_for(SeasonalTheme::Off, Some((12, 31))));
    }

    #[test]
    fn seasonal_theme_roundtrip() {
        for pref in SeasonalTheme::ALL {
            assert_eq!(SeasonalTheme::parse(pref.key()), Some(pref));
        }
        assert_eq!(SeasonalTheme::Auto.step(1), SeasonalTheme::On);
        assert_eq!(SeasonalTheme::Auto.step(-1), SeasonalTheme::Off);
    }
}
