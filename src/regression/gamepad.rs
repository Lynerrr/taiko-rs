//! Gamepads and drum controllers: their buttons play the drum keys they're bound to, and are
//! bound like those keys, in Settings and in the guide.
use super::harness;
use crate::pad::PadButton;
use crate::settings::Item;
use crate::*;

const L2: PadButton = PadButton::Named("L2");
const DRUM_BUTTON: PadButton = PadButton::Raw(305);

fn bind_from_settings(s: &mut State, slot: usize, now: Instant) {
    s.open_settings();
    s.settings_ui.cursor = settings::ITEMS
        .iter()
        .position(|(_, it)| *it == Item::Key(slot))
        .unwrap();
    s.key(KeyCode::Enter, false, None, now, None);
}

#[test]
fn a_pad_button_plays_its_drum_in_a_song_until_it_is_let_go() {
    let mut s = crate::settings_tests::in_a_song(false);
    let at = Instant::now();
    let before = s.game().unwrap().presses();
    s.pad_button(L2, true, at, None);
    let pressed = s.game().unwrap().presses();
    assert_ne!(pressed, before, "L2 is the left centre by default");
    s.pad_button(L2, false, at + Duration::from_millis(50), None);
    s.pad_button(
        PadButton::Named("South"),
        true,
        at + Duration::from_millis(100),
        None,
    );
    assert_eq!(
        s.game().unwrap().presses(),
        pressed,
        "a button no drum has does nothing"
    );
}

#[test]
fn the_pads_do_not_play_a_window_in_the_background() {
    let mut s = crate::settings_tests::in_a_song(false);
    s.focused = false;
    let before = s.game().unwrap().presses();
    s.pad_button(L2, true, Instant::now(), None);
    assert_eq!(s.game().unwrap().presses(), before);
}

#[test]
fn an_unbound_keyboard_key_does_not_disable_the_matching_pad_drum() {
    let mut s = crate::settings_tests::in_a_song(false);
    s.cfg.keys[0] = config::NO_KEY;
    s.cfg.keys[1] = config::NO_KEY;
    s.cfg.preset_keys = [keys::Chord::plain(config::NO_KEY); 2];
    let before = s.game().unwrap().presses();
    s.pad_button(L2, true, Instant::now(), None);
    let after = s.game().unwrap().presses();
    assert_ne!(after[1], before[1], "L2 still plays the left centre");
    assert_eq!(
        after[0], before[0],
        "the other unbound drum receives no press"
    );
}

#[test]
fn a_pad_button_pressed_while_binding_a_drum_becomes_its_button() {
    let mut s = harness::state_with(harness::config(), Vec::new());
    let now = Instant::now();
    let keys = s.cfg.keys;
    bind_from_settings(&mut s, 2, now);
    s.pad_button(DRUM_BUTTON, true, now, None);
    assert_eq!(s.cfg.pad_keys[2], Some(DRUM_BUTTON));
    assert_eq!(s.cfg.keys, keys, "the keyboard keys stay");
    assert_eq!(s.settings_ui.binding, None, "bound: not waiting any more");
    // A button another drum has swaps with it, as keys do.
    bind_from_settings(&mut s, 0, now);
    s.pad_button(DRUM_BUTTON, true, now, None);
    assert_eq!(s.cfg.pad_keys[0], Some(DRUM_BUTTON));
    assert_eq!(s.cfg.pad_keys[2], pad::DEFAULT_KEYS[0]);
    // Its release, and a press with nothing being bound, bind nothing.
    s.pad_button(DRUM_BUTTON, false, now, None);
    s.pad_button(L2, true, now, None);
    assert_eq!(s.cfg.pad_keys[0], Some(DRUM_BUTTON));
}

#[test]
fn delete_takes_the_pad_button_away_with_the_key_and_backspace_brings_both_back() {
    let mut s = harness::state_with(harness::config(), Vec::new());
    let now = Instant::now();
    bind_from_settings(&mut s, 1, now);
    s.key(KeyCode::Delete, false, None, now, None);
    assert_eq!((s.cfg.keys[1], s.cfg.pad_keys[1]), (config::NO_KEY, None));
    s.key(KeyCode::Backspace, false, None, now, None);
    assert_eq!(
        (s.cfg.keys[1], s.cfg.pad_keys[1]),
        (KeyCode::KeyF, Some(L2))
    );
}

#[test]
fn the_guide_takes_a_pad_button_for_the_drum_it_binds() {
    let mut s = harness::state_with(harness::config(), Vec::new());
    s.guide.page = Some(0);
    s.guide.binding = Some(3);
    s.pad_button(DRUM_BUTTON, true, Instant::now(), None);
    assert_eq!(s.cfg.pad_keys[3], Some(DRUM_BUTTON));
    assert_eq!(s.guide.binding, None);
    assert_eq!(s.guide.page, Some(0), "still on its page");
}

#[test]
fn the_drum_settings_show_the_pad_buttons_only_with_a_pad_plugged_in() {
    let mut s = harness::state_with(harness::config(), Vec::new());
    assert_eq!(s.setting_value(Item::Key(1)), "F");
    s.pad_event(
        pad::PadEvent::Pads {
            count: 1,
            plugged: Some("Taiko drum".into()),
        },
        None,
    );
    assert_eq!(s.setting_value(Item::Key(1)), "F · L2");
    s.pad_event(
        pad::PadEvent::Pads {
            count: 0,
            plugged: None,
        },
        None,
    );
    assert_eq!(s.setting_value(Item::Key(1)), "F");
}

#[test]
fn the_pad_buttons_survive_the_config_file() {
    let mut cfg = harness::config();
    cfg.pad_keys = [
        None,
        Some(DRUM_BUTTON),
        Some(L2),
        Some(PadButton::Named("Left")),
    ];
    let read = Config::parse_text(&cfg.to_text());
    assert_eq!(read.pad_keys, cfg.pad_keys);
    assert_eq!(
        Config::parse_text("pad_keys = L1, L2\n").pad_keys,
        pad::DEFAULT_KEYS,
        "a broken line keeps the defaults"
    );
}
