use std::time::{Duration, Instant};

use winit::keyboard::KeyCode;

use super::harness::*;
use crate::update;
use crate::*;

#[test]
fn startup_update_gate_downloads_and_restarts_before_splash() {
    let mut s = state_with(config(), Vec::new());
    let t0 = Instant::now();
    s.splash = splash::Splash::new(None, true, false);
    s.startup_update = Some(StartupUpdate::checking(t0));
    s.updater
        .set_test_state(update::Status::Checking, true, 0, 0);

    // Before the label delay, only the dark ground is shown and the splash stays blocked.
    let c = frame_on(&mut s, t0 + Duration::from_millis(50), WIDTH);
    assert!(s.startup_blocking());
    assert!(s.splash.is_some());
    assert!(
        !c.texts.iter().any(|(_, t)| t.contains("Checking")),
        "label should wait past the delay so fast checks don't flash"
    );

    // After the label delay, the checking card appears while still holding back the splash.
    let c = frame_on(&mut s, t0 + Duration::from_millis(400), WIDTH);
    assert!(
        c.texts
            .iter()
            .any(|(_, t)| t.contains("Checking for updates")),
        "expected checking label in {:?}",
        c.texts
    );
    assert!(s.splash.is_some());

    // Simulate download in progress with real byte counts.
    let total = 28 * 1024 * 1024;
    let done = 12 * 1024 * 1024;
    s.startup_update = Some(StartupUpdate {
        phase: StartupUpdatePhase::Downloading {
            version: "1.6.1".into(),
        },
    });
    s.updater
        .set_test_state(update::Status::Downloading, false, done, total);
    let c = frame_on(&mut s, t0 + Duration::from_millis(500), WIDTH);
    assert!(
        c.texts.iter().any(|(_, t)| t == "Updating taiko.rs"),
        "expected heading in {:?}",
        c.texts
    );
    assert!(
        c.texts.iter().any(|(_, t)| t.contains("1.6.1")),
        "expected target version in {:?}",
        c.texts
    );
    assert!(
        c.texts.iter().any(|(_, t)| t.contains("MB")),
        "expected MB readout in {:?}",
        c.texts
    );
    assert!(
        c.texts.iter().any(|(_, t)| t.contains("Skip")),
        "expected Skip button in {:?}",
        c.texts
    );
    if let Some(dir) = std::env::var_os("TAIKO_LAYOUT_SHOTS") {
        let (w, h, rgb) = crate::debug::rasterize(&c, 2.0);
        crate::debug::write_png(
            &std::path::Path::new(&dir).join("startup-update-downloading.png"),
            w,
            h,
            &rgb,
        )
        .unwrap();
    }

    // Once installed, the startup gate transitions into the smooth restart overlay without
    // setting skip_splash (so the updated binary still plays the splash once).
    s.updater
        .set_test_state(update::Status::Installed, false, total, total);
    let c = frame_on(&mut s, t0 + Duration::from_millis(600), WIDTH);
    if let Some(dir) = std::env::var_os("TAIKO_LAYOUT_SHOTS") {
        let (w, h, rgb) = crate::debug::rasterize(&c, 2.0);
        crate::debug::write_png(
            &std::path::Path::new(&dir).join("startup-update-restarting.png"),
            w,
            h,
            &rgb,
        )
        .unwrap();
    }
    let r = s
        .restarting
        .as_ref()
        .expect("should enter restarting transition");
    assert!(!r.skip_splash, "startup update should keep the splash once");
    assert!(r.from_startup);
    assert!(
        !s.quit,
        "should show the restarting overlay before quitting"
    );
    assert!(
        c.texts.iter().any(|(_, t)| t == "Restarting taiko.rs..."),
        "expected restarting label in {:?}",
        c.texts
    );
}

#[test]
fn startup_update_skip_hands_off_without_auto_install() {
    let mut s = state_with(config(), Vec::new());
    let t0 = Instant::now();
    s.startup_update = Some(StartupUpdate::checking(t0));
    s.updater
        .set_test_state(update::Status::Checking, true, 0, 0);

    let _ = frame_on(&mut s, t0 + Duration::from_millis(300), WIDTH);
    press(&mut s, KeyCode::Escape, t0 + Duration::from_millis(350));
    assert!(
        s.startup_update.is_none(),
        "Esc should skip the startup gate"
    );
    assert!(
        !s.updater.is_at_launch(),
        "skipping must cancel launch auto-install"
    );
}

#[test]
fn startup_update_timeout_lets_game_continue() {
    let mut s = state_with(config(), Vec::new());
    let t0 = Instant::now();
    s.startup_update = Some(StartupUpdate::checking(t0));
    s.updater
        .set_test_state(update::Status::Checking, true, 0, 0);

    let _ = frame_on(
        &mut s,
        t0 + STARTUP_CHECK_TIMEOUT + Duration::from_millis(50),
        WIDTH,
    );
    assert!(
        s.startup_update.is_none(),
        "slow network must not block startup past the timeout"
    );
    assert!(!s.updater.is_at_launch());
}

#[test]
fn background_installed_update_waits_for_player_instead_of_kicking() {
    let mut s = state_with(config(), Vec::new());
    let t0 = Instant::now();
    s.updater
        .set_test_state(update::Status::Installed, false, 100, 100);

    // Drawing and ticking in the menu must NOT auto-restart the client.
    let c = frame_on(&mut s, t0 + Duration::from_millis(100), WIDTH);
    assert!(!s.quit, "must not kick the player out of the menu");
    assert!(s.restarting.is_none());
    assert!(
        c.texts.iter().any(|(_, t)| t.contains("restart to update")),
        "expected restart badge in {:?}",
        c.texts
    );
    assert!(
        s.hits.iter().any(|h| h.hit == hit::Hit::Update),
        "restart badge should be clickable"
    );
    assert!(
        s.toast
            .as_ref()
            .is_some_and(|t| t.text.contains("update ready")),
        "expected one-shot toast when background update finishes"
    );

    // Clicking the badge starts the smooth restart with skip_splash = true.
    s.click(hit::Hit::Update, None);
    let r = s
        .restarting
        .as_ref()
        .expect("clicking the badge should start the restart transition");
    assert!(
        r.skip_splash,
        "manual restart from menu should skip the splash on relaunch"
    );
    assert!(!r.from_startup);
    assert!(!s.quit, "should fade out before quitting");
}
