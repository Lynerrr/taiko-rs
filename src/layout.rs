//! The playfield area: gameplay renders inside a rectangle of the screen that behaves like a
//! window — drag inside it to move it, drag its edges or corners to resize it, wheel to scale it.
//! The lane inside is laid out as if that rectangle were the window. The HUD (score, accuracy,
//! hit error meter) stays on the screen unless attached to the playfield in the interface editor
//! (see `hud`); the pause menu always does.

use winit::window::CursorIcon;

use crate::config::Config;
use crate::hit::Canvas;
use crate::render::{VIRTUAL_HEIGHT, accent, rgba};

/// Smallest area, as a fraction of the screen in each direction.
const MIN_SIZE: f32 = 0.2;
/// How close (in pixels) the pointer must be to an edge to grab it.
const GRAB_PX: f64 = 10.0;

/// Position and size as fractions of the screen (0..1), so it survives resolution changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub const FULL: Area = Area {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    };

    pub fn is_full(&self) -> bool {
        self.w >= 0.999 && self.h >= 0.999
    }

    /// Keeps the area at least `MIN_SIZE` and fully on screen.
    pub fn clamped(mut self) -> Area {
        self.w = self.w.clamp(MIN_SIZE, 1.0);
        self.h = self.h.clamp(MIN_SIZE, 1.0);
        self.x = self.x.clamp(0.0, 1.0 - self.w);
        self.y = self.y.clamp(0.0, 1.0 - self.h);
        self
    }

    pub fn parse(s: &str) -> Option<Area> {
        let fields = s
            .split(',')
            .map(|field| field.trim().parse::<f32>())
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        let [x, y, w, h] = fields[..] else {
            return None;
        };
        if fields.iter().any(|value| !value.is_finite()) {
            return None;
        }
        Some(Area { x, y, w, h }.clamped())
    }

    pub fn to_config(self) -> String {
        format!("{:.3},{:.3},{:.3},{:.3}", self.x, self.y, self.w, self.h)
    }

    pub fn describe(&self) -> String {
        if self.is_full() {
            tr!("full screen", "全画面", "весь экран").into()
        } else {
            let (w, h, x, y) = (
                self.w * 100.0,
                self.h * 100.0,
                self.x * 100.0,
                self.y * 100.0,
            );
            tr!("{w:.0}% x {h:.0}% at {x:.0}%, {y:.0}%", "{w:.0}% x {h:.0}% 位置 {x:.0}%, {y:.0}%", "{w:.0}% x {h:.0}% в {x:.0}%, {y:.0}%"; [] [w, h, x, y])
        }
    }

    /// Scales about the centre by `factor`, keeping the shape (wheel).
    pub fn scaled(&self, factor: f32) -> Area {
        let (cx, cy) = (self.x + self.w / 2.0, self.y + self.h / 2.0);
        // Limit the factor so neither side leaves the allowed range and the aspect is kept.
        let max = (1.0 / self.w).min(1.0 / self.h);
        let min = (MIN_SIZE / self.w).max(MIN_SIZE / self.h);
        let f = factor.clamp(min.min(1.0), max.max(1.0));
        let (w, h) = (self.w * f, self.h * f);
        Area {
            x: cx - w / 2.0,
            y: cy - h / 2.0,
            w,
            h,
        }
        .clamped()
    }
}

/// What a press at some point grabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Move,
    Resize {
        left: bool,
        right: bool,
        top: bool,
        bottom: bool,
    },
}

impl Grip {
    pub fn cursor(&self) -> CursorIcon {
        match *self {
            Grip::Move => CursorIcon::Move,
            Grip::Resize {
                left,
                right,
                top,
                bottom,
            } => match (left || right, top || bottom) {
                (true, true) if (left && top) || (right && bottom) => CursorIcon::NwseResize,
                (true, true) => CursorIcon::NeswResize,
                (true, false) => CursorIcon::EwResize,
                _ => CursorIcon::NsResize,
            },
        }
    }
}

/// Edge/corner within `GRAB_PX` of the pointer, else `Move` inside, else nothing.
pub fn hit(area: Area, px: f64, py: f64, screen_w: f64, screen_h: f64) -> Option<Grip> {
    let (x0, y0) = (area.x as f64 * screen_w, area.y as f64 * screen_h);
    let (x1, y1) = (x0 + area.w as f64 * screen_w, y0 + area.h as f64 * screen_h);
    let in_x = px >= x0 - GRAB_PX && px <= x1 + GRAB_PX;
    let in_y = py >= y0 - GRAB_PX && py <= y1 + GRAB_PX;
    if !(in_x && in_y) {
        return None;
    }
    let left = (px - x0).abs() <= GRAB_PX;
    let right = (px - x1).abs() <= GRAB_PX && !left;
    let top = (py - y0).abs() <= GRAB_PX;
    let bottom = (py - y1).abs() <= GRAB_PX && !top;
    if left || right || top || bottom {
        Some(Grip::Resize {
            left,
            right,
            top,
            bottom,
        })
    } else if px > x0 && px < x1 && py > y0 && py < y1 {
        Some(Grip::Move)
    } else {
        None
    }
}

/// Applies a drag of (`dx`, `dy`) screen fractions with `grip`, from the area at drag start.
pub fn drag(from: Area, grip: Grip, dx: f32, dy: f32) -> Area {
    let mut a = from;
    match grip {
        Grip::Move => {
            a.x += dx;
            a.y += dy;
        }
        Grip::Resize {
            left,
            right,
            top,
            bottom,
        } => {
            // Move the grabbed edges, but never past the opposite edge minus the minimum size
            // or off screen, so the far edge stays put like a real window.
            let (r, b) = (from.x + from.w, from.y + from.h);
            if left {
                a.x = (from.x + dx).clamp(0.0, r - MIN_SIZE);
                a.w = r - a.x;
            }
            if right {
                a.w = (from.w + dx).clamp(MIN_SIZE, 1.0 - from.x);
            }
            if top {
                a.y = (from.y + dy).clamp(0.0, b - MIN_SIZE);
                a.h = b - a.y;
            }
            if bottom {
                a.h = (from.h + dy).clamp(MIN_SIZE, 1.0 - from.y);
            }
        }
    }
    a.clamped()
}

/// A snap guide line: vertical (`x` = position) or horizontal, in screen fractions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Guide {
    Vertical(f32),
    Horizontal(f32),
}

/// Snaps the area's edges and centre to the screen's edges and centre lines when within
/// `tol_x`/`tol_y` (fractions), like guides in an image editor. Only edges the grip moves snap,
/// so a resize never shifts the opposite edge.
pub fn snap(a: Area, grip: Grip, tol_x: f32, tol_y: f32) -> (Area, Vec<Guide>) {
    let mut a = a;
    let mut guides = Vec::new();
    // Best (smallest) correction among candidate (feature position, target line) pairs.
    fn best(pairs: &[(f32, f32)], tol: f32) -> Option<(f32, f32)> {
        pairs
            .iter()
            .map(|&(pos, line)| (line - pos, line))
            .filter(|(d, _)| d.abs() <= tol)
            .min_by(|x, y| x.0.abs().total_cmp(&y.0.abs()))
    }
    match grip {
        Grip::Move => {
            let xs = [
                (a.x, 0.0),
                (a.x, 0.5),
                (a.x + a.w, 0.5),
                (a.x + a.w, 1.0),
                (a.x + a.w / 2.0, 0.5),
            ];
            if let Some((d, line)) = best(&xs, tol_x) {
                a.x += d;
                guides.push(Guide::Vertical(line));
            }
            let ys = [
                (a.y, 0.0),
                (a.y, 0.5),
                (a.y + a.h, 0.5),
                (a.y + a.h, 1.0),
                (a.y + a.h / 2.0, 0.5),
            ];
            if let Some((d, line)) = best(&ys, tol_y) {
                a.y += d;
                guides.push(Guide::Horizontal(line));
            }
        }
        Grip::Resize {
            left,
            right,
            top,
            bottom,
        } => {
            let (r, b) = (a.x + a.w, a.y + a.h);
            if left && let Some((d, line)) = best(&[(a.x, 0.0), (a.x, 0.5)], tol_x) {
                a.x += d;
                a.w = r - a.x;
                guides.push(Guide::Vertical(line));
            }
            if right && let Some((d, line)) = best(&[(r, 0.5), (r, 1.0)], tol_x) {
                a.w += d;
                guides.push(Guide::Vertical(line));
            }
            if top && let Some((d, line)) = best(&[(a.y, 0.0), (a.y, 0.5)], tol_y) {
                a.y += d;
                a.h = b - a.y;
                guides.push(Guide::Horizontal(line));
            }
            if bottom && let Some((d, line)) = best(&[(b, 0.5), (b, 1.0)], tol_y) {
                a.h += d;
                guides.push(Guide::Horizontal(line));
            }
        }
    }
    (a.clamped(), guides)
}

pub fn draw_guides(c: &mut Canvas, guides: &[Guide]) {
    for g in guides {
        match *g {
            Guide::Vertical(x) => c.rect(
                x * c.width - 0.6,
                0.0,
                1.2,
                VIRTUAL_HEIGHT,
                rgba(0x4fc3f7, 0.85),
            ),
            Guide::Horizontal(y) => c.rect(
                0.0,
                y * VIRTUAL_HEIGHT - 0.6,
                c.width,
                1.2,
                rgba(0x4fc3f7, 0.85),
            ),
        }
    }
}

/// Resolutions offered as playfield presets: the monitor's own modes plus common ones, keeping
/// those that fit in a `screen_w` x `screen_h` window, smallest first.
pub fn presets(monitor_modes: &[(u32, u32)], screen_w: u32, screen_h: u32) -> Vec<(u32, u32)> {
    const COMMON: [(u32, u32); 18] = [
        (640, 480),
        (800, 600),
        (1024, 576),
        (1024, 768),
        (1152, 864),
        (1280, 720),
        (1280, 800),
        (1280, 960),
        (1280, 1024),
        (1366, 768),
        (1440, 900),
        (1600, 900),
        (1600, 1200),
        (1680, 1050),
        (1920, 1080),
        (1920, 1200),
        (2560, 1080),
        (2560, 1440),
    ];
    let mut out: Vec<(u32, u32)> = monitor_modes
        .iter()
        .chain(COMMON.iter())
        .copied()
        .filter(|&(w, h)| {
            w >= 320
                && h >= 240
                && w <= screen_w
                && h <= screen_h
                && !(w == screen_w && h == screen_h)
        })
        .collect();
    out.sort_by_key(|&(w, h)| (w * h, w));
    out.dedup();
    out
}

/// Aspect-ratio name for a resolution ("16:9", "4:3", ...), or "Other".
pub fn aspect_name(w: u32, h: u32) -> &'static str {
    let r = w as f32 / h.max(1) as f32;
    const NAMES: [(&str, f32); 6] = [
        ("16:9", 16.0 / 9.0),
        ("16:10", 1.6),
        ("4:3", 4.0 / 3.0),
        ("5:4", 1.25),
        ("3:2", 1.5),
        ("21:9", 2.37),
    ];
    NAMES
        .iter()
        .find(|(_, a)| (r - a).abs() < if *a > 2.0 { 0.06 } else { 0.02 })
        .map(|(n, _)| *n)
        .unwrap_or("Other")
}

/// Presets grouped by aspect ratio like a display-settings list: the screen's own ratio first,
/// then the usual order, largest resolution first within each group.
pub fn group_presets(
    presets: &[(u32, u32)],
    screen: (u32, u32),
) -> Vec<(&'static str, Vec<(u32, u32)>)> {
    const ORDER: [&str; 7] = ["16:9", "16:10", "4:3", "5:4", "3:2", "21:9", "Other"];
    let native = aspect_name(screen.0, screen.1);
    let mut names: Vec<&str> = vec![native];
    names.extend(ORDER.iter().copied().filter(|n| *n != native));
    names
        .into_iter()
        .filter_map(|name| {
            let mut list: Vec<(u32, u32)> = presets
                .iter()
                .copied()
                .filter(|&(w, h)| aspect_name(w, h) == name)
                .collect();
            list.sort_by_key(|&(w, h)| std::cmp::Reverse((w * h, w)));
            (!list.is_empty()).then_some((name, list))
        })
        .collect()
}

/// A playfield size typed or saved as `1280x720` (also `1280 720`, `1280*720`), within sane limits.
pub fn parse_size(s: &str) -> Option<(u32, u32)> {
    let mut parts = s
        .split(|c: char| c == 'x' || c == 'X' || c == '*' || c.is_whitespace())
        .filter(|p| !p.is_empty());
    let (w, h) = (
        parts.next()?.parse::<u32>().ok()?,
        parts.next()?.parse::<u32>().ok()?,
    );
    (parts.next().is_none() && (320..=7680).contains(&w) && (240..=4320).contains(&h))
        .then_some((w, h))
}

/// Where a game of `size` pixels goes on a black `screen`: `[x, y, w, h]` in pixels. `pos` moves it
/// from the centre towards the edges, -100 to 100 percent of the room there is each way. None if
/// it fills the screen. Never bigger than the screen, nor uselessly small whatever the config says.
pub fn letterbox(screen: (u32, u32), size: (u32, u32), pos: (f32, f32)) -> Option<[u32; 4]> {
    if screen.0 == 0 || screen.1 == 0 {
        return None;
    }
    let (w, h) = (
        size.0.clamp(320.min(screen.0), screen.0),
        size.1.clamp(240.min(screen.1), screen.1),
    );
    if (w, h) == screen {
        return None;
    }
    let at = |room: u32, pos: f32| {
        (room as f32 * (0.5 + pos.clamp(-100.0, 100.0) / 200.0)).round() as u32
    };
    Some([at(screen.0 - w, pos.0), at(screen.1 - h, pos.1), w, h])
}

/// A centred area the size of a `w` x `h` window on a `screen_w` x `screen_h` screen.
pub fn preset_area(w: u32, h: u32, screen_w: f32, screen_h: f32) -> Area {
    let (fw, fh) = (w as f32 / screen_w.max(1.0), h as f32 / screen_h.max(1.0));
    Area {
        x: (1.0 - fw) / 2.0,
        y: (1.0 - fh) / 2.0,
        w: fw,
        h: fh,
    }
    .clamped()
}

/// How `begin` prepares the backdrop behind the playfield area and around it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AreaBackdrop {
    /// A background shows behind the playfield (`bg_brightness > 0`); dim the whole screen evenly
    /// when framed so the playfield area does not stand out as a bright box.
    SeeThrough,
    /// The render pass already cleared the whole target to the inside colour (`dims_background`
    /// with `bg_brightness == 0`); skip the inside rect and any outside bars that match it.
    Cleared,
    /// Cover whatever is drawn behind (editors over the menu background). The dim spans the
    /// whole screen under the inside rect: bars meeting it edge to edge would leave a seam of
    /// anti-aliasing the menu shows through. Off the hot path, so the overdraw doesn't matter.
    CoverBg,
}

fn draw_outside_bars(c: &mut Canvas, area: Area, full: f32, colour: [f32; 4]) {
    let ax = area.x * full;
    let ay = area.y * VIRTUAL_HEIGHT;
    let aw = area.w * full;
    let ah = area.h * VIRTUAL_HEIGHT;
    let ax1 = ax + aw;
    let ay1 = ay + ah;
    if ay > 0.0 {
        c.rect(0.0, 0.0, full, ay, colour);
    }
    if ay1 < VIRTUAL_HEIGHT {
        c.rect(0.0, ay1, full, VIRTUAL_HEIGHT - ay1, colour);
    }
    if ah > 0.0 && ax > 0.0 {
        c.rect(0.0, ay, ax, ah, colour);
    }
    if ah > 0.0 && ax1 < full {
        c.rect(ax1, ay, full - ax1, ah, colour);
    }
}

/// Starts drawing into `area`: darkens the rest of the screen and switches the canvas to the
/// area's own coordinate space (480 units tall, width from its aspect). Returns the first shape
/// index and the full-screen width for `end`.
pub fn begin(c: &mut Canvas, area: Area, backdrop: AreaBackdrop, black: bool) -> (usize, f32) {
    let full = c.width;
    // `black`: the dim and the area behind the playfield are black, not the interface's greys.
    let (outside, inside) = if black {
        (0x000000, 0x000000)
    } else {
        (0x08080b, 0x121219)
    };
    match backdrop {
        AreaBackdrop::SeeThrough => {
            if !area.is_full() {
                c.rect(0.0, 0.0, full, VIRTUAL_HEIGHT, rgba(outside, 0.85));
            }
            let start = c.shapes.len();
            c.width = full * area.w / area.h;
            (start, full)
        }
        AreaBackdrop::Cleared => {
            if !area.is_full() && !black {
                draw_outside_bars(c, area, full, rgba(outside, 1.0));
            }
            let start = c.shapes.len();
            c.width = full * area.w / area.h;
            (start, full)
        }
        AreaBackdrop::CoverBg => {
            if !area.is_full() {
                c.rect(0.0, 0.0, full, VIRTUAL_HEIGHT, rgba(outside, 1.0));
            }
            let start = c.shapes.len();
            c.width = full * area.w / area.h;
            c.rect(0.0, 0.0, c.width, VIRTUAL_HEIGHT, rgba(inside, 1.0));
            (start, full)
        }
    }
}

/// Maps everything drawn since `begin` into the area and restores full-screen drawing. Returns
/// the shape range to clip to the area.
pub fn end(c: &mut Canvas, area: Area, start: usize, full: f32) -> std::ops::Range<usize> {
    c.transform_since(
        start,
        [0.0, 0.0],
        area.h,
        area.x * full,
        area.y * VIRTUAL_HEIGHT,
    );
    c.width = full;
    start..c.shapes.len()
}

/// Outline and corner handles, shown while hovering an edge, dragging, or in the editor.
pub fn draw_frame(c: &mut Canvas, area: Area, strong: bool) {
    let (x, y) = (area.x * c.width, area.y * VIRTUAL_HEIGHT);
    let (w, h) = (area.w * c.width, area.h * VIRTUAL_HEIGHT);
    let a = if strong { 0.9 } else { 0.45 };
    c.round_rect([x, y], [w, h], 3.0, rgba(0, 0.0), rgba(accent(), a), 1.5);
    for (hx, hy) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
        c.round_rect(
            [hx - 4.0, hy - 4.0],
            [8.0, 8.0],
            2.0,
            rgba(accent(), a),
            rgba(0xffffff, a),
            1.0,
        );
    }
}

/// Draws gameplay (via `f`) into the playfield area, records the shapes to clip, and shows the
/// area's frame while it's being dragged or an edge is hovered.
pub(crate) fn draw_game_area(
    canvas: &mut Canvas,
    cfg: &Config,
    clip: &mut Option<(std::ops::Range<usize>, Area)>,
    grip: &Option<(Grip, (f64, f64), Area)>,
    hover: &Option<Grip>,
    backdrop: AreaBackdrop,
    f: impl FnOnce(&mut Canvas),
) {
    let area = cfg.playfield_area;
    let (start, full) = begin(canvas, area, backdrop, cfg.bg_dim_black);
    f(canvas);
    let range = end(canvas, area, start, full);
    *clip = Some((range, area));
    if grip.is_some() || matches!(hover, Some(Grip::Resize { .. })) {
        draw_frame(canvas, area, grip.is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterbox_centres_the_game_moves_it_and_stays_on_the_screen() {
        let screen = (1920, 1080);
        assert_eq!(
            letterbox(screen, (1280, 720), (0.0, 0.0)),
            Some([320, 180, 1280, 720])
        );
        assert_eq!(
            letterbox(screen, (1280, 720), (-100.0, 100.0)),
            Some([0, 360, 1280, 720])
        );
        assert_eq!(
            letterbox(screen, (1280, 720), (500.0, -500.0)),
            Some([640, 0, 1280, 720]),
            "held to the screen"
        );
        assert_eq!(
            letterbox(screen, (1920, 1080), (0.0, 0.0)),
            None,
            "nothing to put around it"
        );
        assert_eq!(
            letterbox(screen, (3840, 2160), (0.0, 0.0)),
            None,
            "too big: all of the screen"
        );
        assert_eq!(
            letterbox(screen, (3840, 720), (0.0, 0.0)),
            Some([0, 180, 1920, 720]),
            "bars one way only"
        );
        assert_eq!(
            letterbox(screen, (1, 1), (0.0, 0.0)),
            Some([800, 420, 320, 240])
        );
        assert_eq!(
            letterbox((0, 0), (1280, 720), (0.0, 0.0)),
            None,
            "a window with no size yet"
        );
    }

    const W: f64 = 1920.0;
    const H: f64 = 1080.0;

    #[test]
    fn grabs_edges_corners_and_inside() {
        let a = Area {
            x: 0.25,
            y: 0.25,
            w: 0.5,
            h: 0.5,
        };
        assert_eq!(hit(a, 960.0, 540.0, W, H), Some(Grip::Move));
        assert_eq!(
            hit(a, 480.0, 540.0, W, H),
            Some(Grip::Resize {
                left: true,
                right: false,
                top: false,
                bottom: false
            })
        );
        assert_eq!(
            hit(a, 1440.0, 810.0, W, H),
            Some(Grip::Resize {
                left: false,
                right: true,
                top: false,
                bottom: true
            })
        );
        assert_eq!(hit(a, 100.0, 100.0, W, H), None);
        assert_eq!(
            hit(a, 1440.0, 810.0, W, H).unwrap().cursor(),
            CursorIcon::NwseResize
        );
    }

    #[test]
    fn resizing_keeps_the_opposite_edge_and_limits() {
        let a = Area {
            x: 0.25,
            y: 0.25,
            w: 0.5,
            h: 0.5,
        };
        // Drag the left edge right: right edge stays at 0.75.
        let b = drag(
            a,
            Grip::Resize {
                left: true,
                right: false,
                top: false,
                bottom: false,
            },
            0.1,
            0.0,
        );
        assert!((b.x - 0.35).abs() < 1e-6 && (b.x + b.w - 0.75).abs() < 1e-6);
        // Can't shrink below the minimum, can't grow off screen.
        let c = drag(
            a,
            Grip::Resize {
                left: false,
                right: true,
                top: false,
                bottom: true,
            },
            -0.9,
            0.9,
        );
        assert!((c.w - MIN_SIZE).abs() < 1e-6);
        assert!((c.y + c.h - 1.0).abs() < 1e-6);
        // Moving stops at the screen edge.
        let d = drag(a, Grip::Move, -1.0, 0.0);
        assert_eq!(d.x, 0.0);
        assert_eq!(d.w, 0.5);
    }

    #[test]
    fn snaps_to_centre_and_edges() {
        // Area centre 0.003 left of the screen centre: moving snaps it onto 0.5.
        let a = Area {
            x: 0.247,
            y: 0.1,
            w: 0.5,
            h: 0.5,
        };
        let (s, g) = snap(a, Grip::Move, 0.01, 0.01);
        assert!((s.x + s.w / 2.0 - 0.5).abs() < 1e-6);
        assert!(g.contains(&Guide::Vertical(0.5)));
        // Far from any line: untouched.
        let b = Area {
            x: 0.1,
            y: 0.2,
            w: 0.3,
            h: 0.3,
        };
        assert_eq!(snap(b, Grip::Move, 0.01, 0.01).0, b);
        // Resizing the right edge near the screen edge snaps it to 1.0, left edge unchanged.
        let c = Area {
            x: 0.3,
            y: 0.3,
            w: 0.695,
            h: 0.4,
        };
        let (s, _) = snap(
            c,
            Grip::Resize {
                left: false,
                right: true,
                top: false,
                bottom: false,
            },
            0.01,
            0.01,
        );
        assert!((s.x - 0.3).abs() < 1e-6 && (s.x + s.w - 1.0).abs() < 1e-6);
    }

    #[test]
    fn presets_fit_the_screen_and_centre() {
        let p = presets(&[(1920, 1080), (1280, 720)], 1920, 1080);
        assert!(p.contains(&(1280, 720)) && p.contains(&(800, 600)));
        assert!(!p.contains(&(1920, 1080)) && !p.contains(&(2560, 1440)));
        assert!(p.windows(2).all(|w| w[0].0 * w[0].1 <= w[1].0 * w[1].1));
        let a = preset_area(1280, 720, 1920.0, 1080.0);
        assert!((a.w - 2.0 / 3.0).abs() < 1e-6 && (a.x - 1.0 / 6.0).abs() < 1e-6);
    }

    #[test]
    fn groups_by_aspect_with_native_first() {
        let p = presets(&[], 1920, 1200);
        let g = group_presets(&p, (1920, 1200));
        assert_eq!(g[0].0, "16:10");
        let names: Vec<&str> = g.iter().map(|(n, _)| *n).collect();
        assert!(names.contains(&"16:9") && names.contains(&"4:3") && names.contains(&"5:4"));
        for (_, list) in &g {
            assert!(
                list.windows(2).all(|w| w[0].0 * w[0].1 >= w[1].0 * w[1].1),
                "largest first"
            );
        }
        assert_eq!(aspect_name(1366, 768), "16:9");
        assert_eq!(aspect_name(2560, 1080), "21:9");
        assert_eq!(aspect_name(1280, 1024), "5:4");
    }

    #[test]
    fn parses_typed_sizes() {
        assert_eq!(parse_size("1280x720"), Some((1280, 720)));
        assert_eq!(parse_size(" 954 x 1028 "), Some((954, 1028)));
        assert_eq!(parse_size("1600*900"), Some((1600, 900)));
        assert_eq!(parse_size("1280"), None);
        assert_eq!(parse_size("1280x720x2"), None);
        assert_eq!(parse_size("10x10"), None);
        assert_eq!(parse_size("x720"), None);
    }

    #[test]
    fn wheel_scales_about_the_centre() {
        let a = Area {
            x: 0.25,
            y: 0.25,
            w: 0.5,
            h: 0.5,
        };
        let b = a.scaled(0.5);
        assert!((b.w - 0.25).abs() < 1e-6 && (b.x - 0.375).abs() < 1e-6);
        assert_eq!(Area::FULL.scaled(1.5), Area::FULL);
        assert_eq!(Area::parse(&a.to_config()), Some(a));
    }

    #[test]
    fn rejects_non_finite_or_malformed_saved_areas() {
        for invalid in ["NaN", "inf", "-inf", "bad"] {
            let mut fields = ["0.25", "0.25", "0.5", "0.5"];
            for index in 0..fields.len() {
                let original = std::mem::replace(&mut fields[index], invalid);
                let text = fields.join(",");
                assert_eq!(Area::parse(&text), None, "{text}");
                fields[index] = original;
            }
        }
        assert_eq!(Area::parse("0.25,bad,0.25,0.5,0.5"), None);
    }

    #[test]
    fn begin_skips_redundant_rects_when_target_is_cleared_or_see_through() {
        let mut c = Canvas::default();
        let framed = Area {
            x: 0.25,
            y: 0.25,
            w: 0.5,
            h: 0.5,
        };
        for black in [false, true] {
            c.clear(853.3);
            begin(&mut c, Area::FULL, AreaBackdrop::Cleared, black);
            assert!(
                c.shapes.is_empty(),
                "full cleared emits no rect (black={black})"
            );

            c.clear(853.3);
            begin(&mut c, Area::FULL, AreaBackdrop::SeeThrough, black);
            assert!(
                c.shapes.is_empty(),
                "full see-through emits no invisible inside rect"
            );
        }

        c.clear(853.3);
        begin(&mut c, framed, AreaBackdrop::Cleared, true);
        assert!(
            c.shapes.is_empty(),
            "framed cleared with black matches clear colour"
        );

        c.clear(853.3);
        begin(&mut c, framed, AreaBackdrop::Cleared, false);
        assert_eq!(
            c.shapes.len(),
            4,
            "four non-overlapping outer strips when outside grey != clear"
        );
        for sh in &c.shapes {
            let x0 = sh.center[0] - sh.half[0];
            let x1 = sh.center[0] + sh.half[0];
            let y0 = sh.center[1] - sh.half[1];
            let y1 = sh.center[1] + sh.half[1];
            let ix0 = framed.x * 853.3;
            let ix1 = ix0 + framed.w * 853.3;
            let iy0 = framed.y * VIRTUAL_HEIGHT;
            let iy1 = iy0 + framed.h * VIRTUAL_HEIGHT;
            let overlaps = x1 > ix0 + 1e-3 && x0 < ix1 - 1e-3 && y1 > iy0 + 1e-3 && y0 < iy1 - 1e-3;
            assert!(!overlaps, "outer bar must not overlap framed area");
        }

        c.clear(853.3);
        let (start, _) = begin(&mut c, framed, AreaBackdrop::CoverBg, true);
        assert_eq!(start, 1, "one full-screen dim before the area's shapes");
        assert_eq!(
            c.shapes.len(),
            2,
            "plus one inside rect when covering the menu background"
        );
        let dim = &c.shapes[0];
        assert_eq!(
            (dim.center, dim.half),
            (
                [853.3 / 2.0, VIRTUAL_HEIGHT / 2.0],
                [853.3 / 2.0, VIRTUAL_HEIGHT / 2.0]
            ),
            "the dim runs under the area: no seam where bars would meet the inside rect"
        );
    }
}
