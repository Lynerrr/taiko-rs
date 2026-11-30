//! The main menu's heart: what supporting the game means, with this month's goal on Boosty as a
//! gauge like the play's HP bar, before Boosty itself opens.

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use crate::hit::Canvas;
use crate::online::WEBSITE;
use crate::render::rgba;

pub const URL: &str = "https://boosty.to/taiko.rs";
const GOAL_API: &str = "https://api.boosty.to/v1/target/taiko.rs/";

/// This month's goal, in US dollars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    pub raised: f64,
    pub target: f64,
}

impl Goal {
    pub fn filled(&self) -> f32 {
        if self.target <= 0.0 {
            return 0.0;
        }
        (self.raised / self.target).clamp(0.0, 1.0) as f32
    }

    pub fn met(&self) -> bool {
        self.target > 0.0 && self.raised >= self.target
    }
}

/// What a background request brings back: `Done(None)` when it failed or had nothing.
enum Fetched<T> {
    Loading(Receiver<Option<T>>),
    Done(Option<T>),
}

impl<T: Send + 'static> Fetched<T> {
    fn start(fetch: impl FnOnce() -> Option<T> + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(fetch());
        });
        Fetched::Loading(rx)
    }

    fn poll(&mut self) {
        if let Fetched::Loading(rx) = self {
            match rx.try_recv() {
                Ok(value) => *self = Fetched::Done(value),
                Err(mpsc::TryRecvError::Disconnected) => *self = Fetched::Done(None),
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    fn get(&self) -> Option<Option<&T>> {
        match self {
            Fetched::Loading(_) => None,
            Fetched::Done(value) => Some(value.as_ref()),
        }
    }
}

pub struct Note {
    goal: Fetched<Goal>,
    supporters: Fetched<Vec<String>>,
    pub opened: Instant,
}

impl Note {
    pub fn open(now: Instant) -> Note {
        Note {
            goal: Fetched::start(|| fetch_goal().ok().flatten()),
            supporters: Fetched::start(|| fetch_supporters().ok()),
            opened: now,
        }
    }

    pub fn poll(&mut self) {
        self.goal.poll();
        self.supporters.poll();
    }

    /// None while loading; Some(None) when there's no gauge to show.
    fn goal(&self) -> Option<Option<Goal>> {
        self.goal.get().map(|goal| goal.copied())
    }

    /// Supporters' names, longest-standing first; empty while loading or unreachable.
    pub fn supporters(&self) -> &[String] {
        self.supporters.get().flatten().map_or(&[], Vec::as_slice)
    }

    /// For the support note's screen goldens, which are Linux only.
    #[cfg(all(test, target_os = "linux"))]
    pub fn with_goal(goal: Option<Goal>, now: Instant) -> Note {
        Note {
            goal: Fetched::Done(goal),
            supporters: Fetched::Done(None),
            opened: now,
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn with_supporters(mut self, names: &[&str]) -> Note {
        self.supporters = Fetched::Done(Some(names.iter().map(|n| n.to_string()).collect()));
        self
    }
}

/// "Thanks to: A, B and C" in `room` at `size`: as many names as fit, longest-standing first,
/// and how many more there are. None without supporters.
pub fn thanks_line(names: &[String], size: f32, room: f32) -> Option<String> {
    if names.is_empty() {
        return None;
    }
    let prefix = tr!("Thanks to:", "感謝:", "Спасибо:");
    let line = |shown: usize| {
        let mut line = format!("{prefix} {}", names[..shown].join(", "));
        if shown < names.len() {
            let more = tr!("and {} more", "ほか{}人", "и ещё {}"; [names.len() - shown] []);
            line = format!("{line} {more}");
        }
        line
    };
    (1..=names.len())
        .rev()
        .map(line)
        .find(|text| Canvas::text_width(size, text) <= room)
        .or_else(|| Some(Canvas::fit(size, room, &line(1))))
}

fn fetch_goal() -> Result<Option<Goal>, String> {
    crate::offline::internet()?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    let text = agent
        .get(GOAL_API)
        .header(
            "User-Agent",
            concat!("taiko-rs/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    Ok(parse_goal(&text))
}

fn fetch_supporters() -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    struct Supporters {
        names: Vec<String>,
    }
    crate::offline::internet()?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    let text = agent
        .get(format!("{WEBSITE}/api/v1/supporters"))
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let list: Supporters = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(list.names)
}

/// The first money goal of Boosty's answer, in dollars.
pub fn parse_goal(text: &str) -> Option<Goal> {
    #[derive(serde::Deserialize)]
    struct Sums {
        #[serde(rename = "USD")]
        usd: f64,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Target {
        #[serde(rename = "type")]
        kind: String,
        currency_current_sums: Sums,
        currency_target_sums: Sums,
    }
    #[derive(serde::Deserialize)]
    struct Targets {
        data: Vec<Target>,
    }
    let targets: Targets = serde_json::from_str(text).ok()?;
    targets
        .data
        .into_iter()
        .find(|t| t.kind == "money")
        .map(|t| Goal {
            raised: t.currency_current_sums.usd,
            target: t.currency_target_sums.usd,
        })
}

const RED: u32 = 0xEB452C;
const BLUE: u32 = 0x4FB4FF;
const GOLD: u32 = 0xFFD34D;

/// The goal's gauge across `w` from (`x`, `y`): its line of text above an HP-like bar, which
/// glitches once the month is covered. `t`: seconds since the note opened.
pub fn draw_gauge(c: &mut Canvas, note: &Note, x: f32, y: f32, w: f32, t: f32) {
    let goal = match note.goal() {
        None => {
            c.text_centered(
                x + w / 2.0,
                y,
                7.0,
                rgba(0x8a8aa0, 1.0),
                tr!(
                    "This month's goal...",
                    "今月の目標...",
                    "Цель этого месяца..."
                ),
            );
            return;
        }
        Some(None) => return,
        Some(Some(goal)) => goal,
    };
    let bar_y = y + 12.0;
    if goal.met() {
        draw_glitched(c, x, bar_y, w, t);
        let line = tr!(
            "This month is covered. Thank you!",
            "今月分は達成! ありがとう!",
            "Этот месяц закрыт. Спасибо!"
        );
        // Every fifth of a second the colours jump by a pixel or two, like the bar under them.
        let step = (t * 5.0) as u32;
        let jitter = (hash(step) % 3) as f32 - 1.0;
        let cx = x + w / 2.0;
        c.text_centered(cx - 1.0 + jitter, y - 1.0, 9.0, rgba(RED, 0.8), line);
        c.text_centered(cx + 1.0 - jitter, y - 1.0, 9.0, rgba(BLUE, 0.8), line);
        c.text_centered(cx, y - 1.0, 9.0, rgba(0xffffff, 1.0), line);
        return;
    }
    let line = format!(
        "{} ${:.0} / ${:.0}",
        tr!("This month:", "今月:", "Этот месяц:"),
        goal.raised.floor(),
        goal.target.ceil()
    );
    c.text_centered(x + w / 2.0, y, 7.0, rgba(0xc8c8d8, 1.0), &line);
    draw_bar(
        c,
        x,
        bar_y,
        w,
        goal.filled(),
        if goal.filled() >= 0.5 { GOLD } else { RED },
        0.95,
    );
}

fn draw_bar(c: &mut Canvas, x: f32, y: f32, w: f32, filled: f32, colour: u32, alpha: f32) {
    c.round_rect(
        [x, y],
        [w, 8.0],
        3.0,
        rgba(0x15151d, 0.85),
        rgba(0x3a3a4e, 1.0),
        1.0,
    );
    if filled > 0.0 {
        c.round_rect(
            [x + 1.0, y + 1.0],
            [(w - 2.0) * filled, 6.0],
            2.5,
            rgba(colour, alpha),
            rgba(0, 0.0),
            0.0,
        );
    }
}

fn draw_glitched(c: &mut Canvas, x: f32, y: f32, w: f32, t: f32) {
    let step = (t * 11.0) as u32;
    let split = 2.0 + (hash(step) % 3) as f32;
    let lift = (hash(step ^ 0x55) % 3) as f32 - 1.0;
    draw_bar(c, x - split, y - lift, w, 1.0, RED, 0.7);
    draw_bar(c, x + split, y + lift, w, 1.0, BLUE, 0.7);
    draw_bar(c, x, y, w, 1.0, GOLD, 0.95);
    // A couple of torn slices that move every step.
    for k in 0..2 {
        let h = hash(step.wrapping_mul(7).wrapping_add(k));
        let from = (h % 1000) as f32 / 1000.0 * (w - 30.0);
        let len = 10.0 + (h / 1000 % 30) as f32;
        let shift = (h / 30_000 % 9) as f32 - 4.0;
        let row = (h / 300_000 % 3) as f32 * 2.0;
        c.rect(
            x + from + shift,
            y + 1.0 + row,
            len,
            2.0,
            rgba(if k == 0 { 0xffffff } else { BLUE }, 0.85),
        );
    }
}

fn hash(n: u32) -> u32 {
    let mut h = n.wrapping_mul(0x9E37_79B9) ^ 0x85EB_CA6B;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thanks_line_names_as_many_supporters_as_fit_and_counts_the_rest() {
        let names: Vec<String> = ["Alice", "Bob", "Bartholomew"].map(String::from).into();
        assert_eq!(thanks_line(&[], 8.0, 400.0), None);
        assert_eq!(
            thanks_line(&names, 8.0, 400.0).as_deref(),
            Some("Thanks to: Alice, Bob, Bartholomew")
        );
        let narrow = Canvas::text_width(8.0, "Thanks to: Alice, Bob and 1 more") + 1.0;
        assert_eq!(
            thanks_line(&names, 8.0, narrow).as_deref(),
            Some("Thanks to: Alice, Bob and 1 more")
        );
        let tiny = thanks_line(&names, 8.0, 20.0).unwrap();
        assert!(Canvas::text_width(8.0, &tiny) <= 20.0 + 0.5, "{tiny:?}");
    }

    #[test]
    fn the_goal_is_read_in_dollars_from_boostys_answer() {
        let answer = r#"{"data":[{"description":"Server","type":"money","currencyCurrentSums":{"USD":12.5,"RUB":960,"EUR":11},"currencyTargetSums":{"USD":43,"RUB":3300,"EUR":39},"targetSum":43,"currentSum":0}]}"#;
        let goal = parse_goal(answer).unwrap();
        assert_eq!(
            goal,
            Goal {
                raised: 12.5,
                target: 43.0
            }
        );
        assert!(!goal.met());
        assert!((goal.filled() - 12.5 / 43.0).abs() < 1e-6);
        assert_eq!(parse_goal(r#"{"data":[]}"#), None);
        assert_eq!(parse_goal("not json"), None);
    }

    #[test]
    fn a_goal_reached_or_passed_is_met_and_full() {
        let over = Goal {
            raised: 50.0,
            target: 43.0,
        };
        assert!(over.met());
        assert_eq!(over.filled(), 1.0);
        assert!(
            !Goal {
                raised: 0.0,
                target: 0.0
            }
            .met()
        );
    }
}
