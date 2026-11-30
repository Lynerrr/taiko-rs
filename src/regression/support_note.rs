use std::time::Instant;

use winit::keyboard::KeyCode;

use super::harness::*;
use crate::support;
use crate::*;

#[test]
fn the_heart_explains_supporting_before_it_opens_boosty() {
    let mut s = state_with(config(), Vec::new());
    let now = Instant::now();
    s.click(hit::Hit::Support, None);
    assert!(s.support_shown(), "the heart opens its note first");
    assert!(s.toast.is_none(), "and doesn't go to Boosty yet");
    s.click(hit::Hit::MenuItem(0), None);
    assert!(s.support_shown(), "the menu under the note takes no clicks");
    press(&mut s, KeyCode::Escape, now);
    assert!(!s.support_shown(), "Esc closes it");
    assert!(s.toast.is_none(), "without opening anything");
    s.click(hit::Hit::Support, None);
    press(&mut s, KeyCode::Enter, now);
    assert!(!s.support_shown());
    assert_eq!(
        s.toast.as_ref().map(|t| t.text.as_str()),
        Some(support::URL),
        "Enter opens Boosty (its link, where no browser can open)"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn the_months_goal_fills_a_gauge_and_glitches_once_met() {
    use super::{screens::VOLATILE, snapshot::assert_snapshot};
    use crate::support::{Goal, Note};
    use std::time::Duration;
    let cases = [
        (
            "support-note-progress",
            Some(Goal {
                raised: 12.5,
                target: 43.0,
            }),
            "This month: $12 / $43",
        ),
        (
            "support-note-met",
            Some(Goal {
                raised: 50.0,
                target: 43.0,
            }),
            "This month is covered. Thank you!",
        ),
        (
            "support-note-no-goal",
            None,
            "If you'd like to help with that, it's on Boosty.",
        ),
    ];
    for (name, goal, line) in cases {
        let mut s = state_with(config(), Vec::new());
        let now = Instant::now();
        s.support = Some(Note::with_goal(goal, now));
        let c = frame_on(&mut s, now + Duration::from_millis(500), WIDTH);
        assert!(
            c.texts.iter().any(|(_, text)| text == line),
            "{name}: no {line:?} in {:?}",
            c.texts
        );
        if goal.is_none() {
            assert!(
                !c.texts
                    .iter()
                    .any(|(_, text)| text.contains('$') && text.contains('/')),
                "{name}: no gauge without a goal"
            );
        }
        if let Some(dir) = std::env::var_os("TAIKO_LAYOUT_SHOTS") {
            let (w, h, rgb) = crate::debug::rasterize(&c, 2.0);
            crate::debug::write_png(
                &std::path::Path::new(&dir).join(format!("{name}.png")),
                w,
                h,
                &rgb,
            )
            .unwrap();
        }
        assert_snapshot(name, &screen(&c, VOLATILE));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_note_thanks_the_supporters_under_its_text() {
    use super::{screens::VOLATILE, snapshot::assert_snapshot};
    use crate::support::{Goal, Note};
    use std::time::Duration;
    let mut s = state_with(config(), Vec::new());
    let now = Instant::now();
    let goal = Goal {
        raised: 12.5,
        target: 43.0,
    };
    s.support = Some(Note::with_goal(Some(goal), now).with_supporters(&["Alice", "Bob"]));
    let c = frame_on(&mut s, now + Duration::from_millis(500), WIDTH);
    assert!(
        c.texts
            .iter()
            .any(|(_, text)| text == "Thanks to: Alice, Bob"),
        "{:?}",
        c.texts
    );
    if let Some(dir) = std::env::var_os("TAIKO_LAYOUT_SHOTS") {
        let (w, h, rgb) = crate::debug::rasterize(&c, 2.0);
        crate::debug::write_png(
            &std::path::Path::new(&dir).join("support-note-thanks.png"),
            w,
            h,
            &rgb,
        )
        .unwrap();
    }
    assert_snapshot("support-note-thanks", &screen(&c, VOLATILE));
}
