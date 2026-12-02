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

#[test]
fn the_note_reads_goal_from_the_server_and_falls_back_to_boosty_for_older_servers() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    use std::time::Duration;

    struct FakeHttp {
        url: String,
        hits: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl FakeHttp {
        fn start(body: &'static str) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let addr = listener.local_addr().unwrap();
            let hits = Arc::new(AtomicUsize::new(0));
            let stop = Arc::new(AtomicBool::new(false));
            let hits_bg = Arc::clone(&hits);
            let stop_bg = Arc::clone(&stop);
            let handle = std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(5);
                while !stop_bg.load(Ordering::Relaxed) && Instant::now() < deadline {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            hits_bg.fetch_add(1, Ordering::SeqCst);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                            let mut buf = [0u8; 1024];
                            let _ = stream.read(&mut buf);
                            let response = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = stream.write_all(response.as_bytes());
                            return;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => return,
                    }
                }
            });
            Self {
                url: format!("http://{addr}/"),
                hits,
                stop,
                handle: Some(handle),
            }
        }

        fn hits(&self) -> usize {
            self.hits.load(Ordering::SeqCst)
        }
    }

    impl Drop for FakeHttp {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn wait_loaded(note: &mut support::Note) -> Option<support::Goal> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            note.poll();
            if let Some(goal) = note.goal() {
                return goal;
            }
            assert!(Instant::now() < deadline, "support note timed out loading");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    // Current server returns both names and goal; Boosty endpoint is not contacted.
    let server =
        FakeHttp::start(r#"{"names":["Alice","Bob"],"goal":{"raised":9.67,"target":43.0}}"#);
    let boosty = FakeHttp::start(
        r#"{"data":[{"type":"money","currencyCurrentSums":{"USD":2.0},"currencyTargetSums":{"USD":43.0}}]}"#,
    );
    let mut note = support::Note::open_from(server.url.clone(), boosty.url.clone(), Instant::now());
    let goal = wait_loaded(&mut note);
    assert_eq!(server.hits(), 1);
    assert_eq!(boosty.hits(), 0);
    assert_eq!(note.supporters(), &["Alice", "Bob"]);
    assert_eq!(
        goal,
        Some(support::Goal {
            raised: 9.67,
            target: 43.0,
        })
    );

    // Older server omits goal; client falls back to Boosty while keeping server supporter names.
    let legacy = FakeHttp::start(r#"{"names":["Alice"]}"#);
    let fallback = FakeHttp::start(
        r#"{"data":[{"type":"money","currencyCurrentSums":{"USD":12.5},"currencyTargetSums":{"USD":43.0}}]}"#,
    );
    let mut legacy_note =
        support::Note::open_from(legacy.url.clone(), fallback.url.clone(), Instant::now());
    let fallback_goal = wait_loaded(&mut legacy_note);
    assert_eq!(legacy.hits(), 1);
    assert_eq!(fallback.hits(), 1);
    assert_eq!(legacy_note.supporters(), &["Alice"]);
    assert_eq!(
        fallback_goal,
        Some(support::Goal {
            raised: 12.5,
            target: 43.0,
        })
    );
}
