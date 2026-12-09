//! Regression coverage for the New Year / Winter seasonal theme:
//! date window activation, `seasonal_theme` (`Auto` / `On` / `Off`), menu note fairy-light
//! garlands, Santa hat, falling pixel snow, New Year greeting, `animations = false` stability,
//! and zero playfield interference during active gameplay.

use std::time::{Duration, Instant};

use winit::keyboard::KeyCode;

use crate::regression::harness::{
    self, Songs, frame, press, ready, scene_name, settle, state_with, wait_for,
};
use crate::regression::maps;
use crate::season::SeasonalTheme;

#[test]
fn auto_activates_inside_dec15_to_jan15_and_off_matches_summer() {
    let songs = Songs::new("season-window", &maps::all());
    let mut now = Instant::now();

    let mut cfg = harness::config();
    cfg.seasonal_theme = SeasonalTheme::Auto;
    cfg.main_menu = true;
    let mut s = state_with(cfg, songs.entries());
    ready(&mut s, &mut now);
    s.toast = None;

    let at = now + Duration::from_millis(16);

    // Dec 14 (outside window) -> no seasonal decorations.
    s.season_date = Some((12, 14));
    let dec14 = frame(&mut s, at);

    // Dec 15 (start of window) -> Santa hat + snow + garland add shapes.
    s.season_date = Some((12, 15));
    let dec15 = frame(&mut s, at);
    assert!(
        dec15.shapes.len() > dec14.shapes.len() + 50,
        "expected New Year theme shapes on Dec 15 (dec14={}, dec15={})",
        dec14.shapes.len(),
        dec15.shapes.len()
    );

    // Jan 15 (last day of window) -> still active.
    s.season_date = Some((1, 15));
    let jan15 = frame(&mut s, at);
    assert_eq!(jan15.shapes.len(), dec15.shapes.len());

    // Jan 16 (after window) -> back to normal.
    s.season_date = Some((1, 16));
    let jan16 = frame(&mut s, at);
    assert_eq!(jan16.shapes.len(), dec14.shapes.len());

    // Explicit Off on Dec 31 matches Dec 14 exactly.
    s.cfg.seasonal_theme = SeasonalTheme::Off;
    s.season_date = Some((12, 31));
    let dec31_off = frame(&mut s, at);
    assert_eq!(dec31_off.shapes.len(), dec14.shapes.len());
}

#[test]
fn greeting_only_shows_on_dec31_to_jan2() {
    let songs = Songs::new("season-greeting", &maps::all());
    let mut now = Instant::now();
    let mut cfg = harness::config();
    cfg.seasonal_theme = SeasonalTheme::Auto;
    cfg.main_menu = true;
    let mut s = state_with(cfg, songs.entries());
    ready(&mut s, &mut now);
    // Open the main menu (Esc from song select).
    press(&mut s, KeyCode::Escape, now);
    settle(&mut s, &mut now);
    assert!(s.on_menu(), "expected main menu to be open");

    let at = now + Duration::from_millis(16);
    s.season_date = Some((12, 20));
    let c20 = frame(&mut s, at);
    assert!(!c20.texts.iter().any(|(_, t)| t.contains("HAPPY NEW YEAR")));

    s.season_date = Some((12, 31));
    let c31 = frame(&mut s, at);
    assert!(c31.texts.iter().any(|(_, t)| t.contains("HAPPY NEW YEAR")));

    s.season_date = Some((1, 3));
    let c3 = frame(&mut s, at);
    assert!(!c3.texts.iter().any(|(_, t)| t.contains("HAPPY NEW YEAR")));
}

#[test]
fn animations_off_keeps_snow_and_hat_static() {
    use crate::hit::Canvas;
    use crate::render::{self, Theme};
    use crate::season::{self, Season};

    render::set_frame_theme(Some(Theme {
        animations: false,
        season: Season::NewYear,
        kiai: 0.9,
        ..Theme::default()
    }));

    let draw_at = |clock_ms: f32| {
        let mut c = Canvas::default();
        c.clear(853.3);
        season::draw_snow(&mut c, clock_ms, 0.9, 1.0);
        season::draw_santa_hat(&mut c, 100.0, 60.0, 28.0, -0.18, 1.0, 0.9);
        c.shapes
    };

    let a = draw_at(100.0);
    let b = draw_at(9500.0);
    render::set_frame_theme(None);

    assert!(!a.is_empty());
    assert_eq!(a.len(), b.len());
    for (sa, sb) in a.iter().zip(b.iter()) {
        assert_eq!(sa.center, sb.center);
        assert_eq!(sa.half, sb.half);
        assert_eq!(sa.fill, sb.fill);
    }
}

#[test]
fn gameplay_playfield_is_untouched_by_seasonal_theme() {
    let songs = Songs::new("season-play", &maps::all());
    let mut now = Instant::now();
    let mut cfg = harness::config();
    cfg.seasonal_theme = SeasonalTheme::Off;
    cfg.show_fps = crate::config::FpsOverlay::Off;
    let mut s = state_with(cfg, songs.entries());
    ready(&mut s, &mut now);
    press(&mut s, KeyCode::Enter, now);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    s.toast = None;

    // Off, On and Off again at the same time: the play screen still finishes loading on its own
    // threads (slow runners), so a comparison counts only when both Off frames agree.
    let at = now + Duration::from_millis(16);
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        s.cfg.seasonal_theme = SeasonalTheme::Off;
        let off = frame(&mut s, at).shapes.len();
        s.cfg.seasonal_theme = SeasonalTheme::On;
        let on = frame(&mut s, at).shapes.len();
        s.cfg.seasonal_theme = SeasonalTheme::Off;
        let off_again = frame(&mut s, at).shapes.len();
        if off == off_again {
            assert_eq!(
                on, off,
                "seasonal theme must not draw shapes on the gameplay screen"
            );
            break;
        }
        assert!(Instant::now() < until, "the play screen never settled");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn menu_notes_turn_into_garland_and_preserve_stray_gold_note() {
    use crate::hit::Canvas;
    use crate::menu_notes::{self, Ghost, Gold, View};
    use crate::render::{self, Theme};
    use crate::season::Season;

    let notes = [
        Ghost {
            time: 500.0,
            kat: false,
            big: false,
        },
        Ghost {
            time: 1000.0,
            kat: true,
            big: true,
        },
        Ghost {
            time: 1500.0,
            kat: false,
            big: false,
        },
    ];
    let view = View::of(&notes, 200.0);

    let mut plain = Canvas::default();
    plain.clear(853.3);
    render::set_frame_theme(Some(Theme {
        season: Season::None,
        ..Theme::default()
    }));
    let mut gold_plain = Gold {
        want: None,
        note: Some((0, 500.0)),
        shown: true,
        at: None,
    };
    menu_notes::draw(&mut plain, &view, 1200.0, 0.5, 0.2, 0, &mut gold_plain);

    let mut garland = Canvas::default();
    garland.clear(853.3);
    render::set_frame_theme(Some(Theme {
        season: Season::NewYear,
        ..Theme::default()
    }));
    let mut gold_garland = Gold {
        want: None,
        note: Some((0, 500.0)),
        shown: true,
        at: None,
    };
    menu_notes::draw(&mut garland, &view, 1200.0, 0.5, 0.2, 0, &mut gold_garland);
    render::set_frame_theme(None);

    // Garland draws wire segments + bulb halo/socket/body/specular (distinct from plain dots/notes).
    assert_ne!(garland.shapes.len(), plain.shapes.len());
    // Stray gold note easter egg stays tracked in the same position.
    assert!(gold_plain.at.is_some());
    assert_eq!(gold_garland.at, gold_plain.at);
}

#[test]
fn pressing_play_detaches_santa_hat_and_drops_it_downward() {
    use crate::hit::Canvas;
    use crate::menu::{Frame, Menu};
    use crate::render::{self, Theme};
    use crate::season::Season;

    render::set_frame_theme(Some(Theme {
        animations: true,
        season: Season::NewYear,
        ..Theme::default()
    }));

    let mut menu = Menu::new();
    let mut eggs = crate::eggs::MenuEggs::new(1);
    let f = Frame {
        maps: 10,
        song: None,
        paused: false,
        beat: None,
        kiai: false,
        ghosts: None,
        lane_dim: 1.0,
        glitch: true,
        shifting: false,
        away: None,
    };

    // Draw one frame so the hat sits on the Play note and records its starting anchor.
    let mut c0 = Canvas::default();
    c0.clear(853.3);
    c0.dt_ms = 16.0;
    menu.draw(&mut c0, &f, &mut eggs);

    // Hit Play with FRAME_THEME cleared (as on the real input thread): must still detach the hat.
    render::set_frame_theme(None);
    menu.hit();

    render::set_frame_theme(Some(Theme {
        animations: true,
        season: Season::NewYear,
        ..Theme::default()
    }));

    let mut f_away = f;
    f_away.away = Some(crate::menu::Item::Play);
    f_away.shifting = true;

    let mut c_early = Canvas::default();
    c_early.clear(853.3);
    c_early.dt_ms = 50.0;
    menu.draw(&mut c_early, &f_away, &mut eggs);
    menu.draw_hat_fall(&mut c_early);

    let mut c_late = Canvas::default();
    c_late.clear(853.3);
    c_late.dt_ms = 450.0;
    menu.draw(&mut c_late, &f_away, &mut eggs);
    menu.draw_hat_fall(&mut c_late);

    render::set_frame_theme(None);

    // Both frames render the falling hat (in screen space via draw_hat_fall); the later frame has
    // rotated shapes further down.
    let max_y_early = c_early
        .shapes
        .iter()
        .filter(|s| s.angle.abs() > 0.01)
        .map(|s| s.center[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y_late = c_late
        .shapes
        .iter()
        .filter(|s| s.angle.abs() > 0.01)
        .map(|s| s.center[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_y_late > max_y_early + 40.0,
        "expected falling Santa hat to drop downward (early={max_y_early}, late={max_y_late})"
    );
}

#[test]
fn menu_santa_hat_draws_over_kiai_panel_frame() {
    use crate::hit::Canvas;
    use crate::menu::{Frame, Menu};
    use crate::render::{self, Theme};
    use crate::season::Season;

    render::set_frame_theme(Some(Theme {
        animations: true,
        season: Season::NewYear,
        ..Theme::default()
    }));

    let mut menu = Menu::new();
    let mut eggs = crate::eggs::MenuEggs::new(1);
    let f = Frame {
        maps: 10,
        song: None,
        paused: false,
        beat: Some((100.0, 500.0)),
        kiai: true,
        ghosts: None,
        lane_dim: 1.0,
        glitch: false,
        shifting: false,
        away: None,
    };

    let mut c = Canvas::default();
    c.clear(853.3);
    c.dt_ms = 120.0;
    menu.draw(&mut c, &f, &mut eggs);
    render::set_frame_theme(None);

    // Kiai draws a full-width gold-bordered panel frame (`params[1] == 2.0`, half-width > 300).
    let kiai_frame_idx = c
        .shapes
        .iter()
        .rposition(|s| s.half[0] > 300.0 && (s.params[1] - 2.0).abs() < 0.01 && s.border[0] > 0.9)
        .expect("expected kiai gold panel frame to be drawn");

    // The selected menu note's Santa hat sits around `lane_top()` (y > 100), well below the brand
    // logo hat (y < 60). Every rotated pixel of it must appear after the kiai frame.
    let first_menu_hat_idx = c
        .shapes
        .iter()
        .position(|s| s.angle.abs() > 0.01 && s.center[1] > 100.0)
        .expect("expected menu note Santa hat shapes to be drawn");

    assert!(
        first_menu_hat_idx > kiai_frame_idx,
        "menu note Santa hat (first shape {first_menu_hat_idx}) must draw after kiai panel frame ({kiai_frame_idx})"
    );
}
