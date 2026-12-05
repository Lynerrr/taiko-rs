//! The results screen as drawn: the score and its numbers, the pp breakdown and the vote on
//! the map, and what the screen works out in the background.

use super::*;

/// What a results screen works out in the background: a leaderboard score's whole stats (its
/// replay played through), the pp breakdown, and an online score's replay.
#[derive(Default)]
pub struct Detail {
    pub seed: Option<u64>,
    pub stats: Option<(Stats, Windows)>,
    pub breakdown: Option<crate::pp::Breakdown>,
    pub replay: Option<Result<std::path::PathBuf, String>>,
}

/// The player's online pp total after a play, and what it was before (unknown: no change
/// shown).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Total {
    pub before: Option<f64>,
    pub after: f64,
    /// Their place by pp.
    pub rank: Option<u32>,
    /// The server may not have counted the play yet: no change is shown as "..." for now.
    pub settling: bool,
}

/// A score opened from a leaderboard (not one just played).
pub struct Opened {
    pub player: String,
    /// Unix seconds.
    pub date: u64,
    pub online: bool,
}

pub struct Results {
    pub shown: std::time::Instant,
    pub title: String,
    pub stats: Stats,
    pub windows: Windows,
    /// The saved replay of this play (or the replay that was watched).
    pub replay: Option<std::path::PathBuf>,
    /// Place among this map's local scores (1-based) and how many there are.
    pub rank: Option<(usize, usize)>,
    /// Watching someone's replay rather than playing.
    pub watched: Option<String>,
    /// Failed: Sudden Death / Perfect, or the HP bar under half at the end.
    pub failed: bool,
    /// `replay` is a failed play's, overwritten by the next fail unless the player keeps it.
    pub keep_replay: bool,
    /// The play's performance points (kept plays only).
    pub pp: Option<f64>,
    /// The pp taken apart, like osu!'s performance breakdown (once worked out).
    pub breakdown: Option<crate::pp::Breakdown>,
    /// Why the play has no pp, said in the pp panel.
    pub no_pp: Option<&'static str>,
    /// Opened from a leaderboard: whose score it is.
    pub opened: Option<Opened>,
    /// Hit errors, drumrolls and big notes aren't known yet (a leaderboard score, until its
    /// replay has been played through).
    pub partial: bool,
    /// The song plays on, like osu!: the play's track, and the track ms it starts over at.
    pub music: Option<(std::sync::Arc<crate::audio::Track>, f64)>,
    pub job: Option<std::sync::mpsc::Receiver<Detail>>,
    /// Why an online score's replay couldn't be had.
    pub replay_error: Option<String>,
    /// What the play did to the player's online pp total, and whether the server is yet to say.
    pub total: Option<Total>,
    pub total_due: bool,
    /// How far the page is scrolled down (toward the pp), and where it's going.
    pub scroll: f32,
    pub scroll_to: f32,
    /// The mods played with, and the speed when it isn't theirs (DT / HT show as mods).
    pub mods: crate::mods::Mods,
    pub rate: Option<f64>,
    pub seed: Option<u64>,
    /// The map the player can like or dislike here (their own play, logged in), and what
    /// they said on this screen.
    pub vote_on: Option<crate::online::PlayedMap>,
    pub vote: Option<crate::online::MapVote>,
    /// When the player last voted here (the thumb's pop and burst).
    pub voted_at: Option<std::time::Instant>,
    /// Active Journey session: swaps the bottom action row to Next map / Save / Journey.
    pub journey: bool,
    pub journey_save: bool,
}

/// How far down the results scroll: the pp start a screen below them.
pub const RESULTS_SCROLL: f32 = 456.0;
/// The bottom of what scrolls (the buttons stay put under it).
const RESULTS_VIEW: f32 = 416.0;

impl Results {
    /// Says `vote` about the map, or takes it back when it's what was said already: the map
    /// and the player's say on it now (None: no say), or None when there's nothing to vote on.
    pub fn toggle_vote(
        &mut self,
        vote: crate::online::MapVote,
    ) -> Option<(crate::online::PlayedMap, Option<crate::online::MapVote>)> {
        let map = self.vote_on.clone()?;
        self.vote = (self.vote != Some(vote)).then_some(vote);
        self.voted_at = Some(std::time::Instant::now());
        Some((map, self.vote))
    }

    /// A results screen with nothing but the essentials filled in.
    pub fn new(title: String, stats: Stats, windows: Windows) -> Results {
        Results {
            shown: std::time::Instant::now(),
            title,
            stats,
            windows,
            replay: None,
            rank: None,
            watched: None,
            failed: false,
            keep_replay: false,
            pp: None,
            breakdown: None,
            no_pp: None,
            opened: None,
            partial: false,
            music: None,
            job: None,
            replay_error: None,
            total: None,
            total_due: false,
            scroll: 0.0,
            scroll_to: 0.0,
            mods: crate::mods::Mods::NONE,
            rate: None,
            seed: None,
            vote_on: None,
            vote: None,
            voted_at: None,
            journey: false,
            journey_save: false,
        }
    }

    /// Takes in what the background work found.
    pub fn poll(&mut self) {
        let Some(rx) = &self.job else { return };
        let d = match rx.try_recv() {
            Ok(d) => d,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.job = None;
                return;
            }
        };
        self.job = None;
        if let Some(seed) = d.seed {
            self.seed = Some(seed);
        }
        if let Some((st, windows)) = d.stats {
            // The counts stay the leaderboard's; the replay adds what it doesn't keep.
            let s = &mut self.stats;
            (
                s.errors,
                s.error_offsets,
                s.roll_ticks,
                s.swells,
                s.strong,
                s.key_presses,
                s.alternations,
                s.last_press_left,
            ) = (
                st.errors,
                st.error_offsets,
                st.roll_ticks,
                st.swells,
                st.strong,
                st.key_presses,
                st.alternations,
                st.last_press_left,
            );
            self.windows = windows;
            self.partial = false;
        }
        if let Some(b) = d.breakdown {
            self.breakdown = Some(b);
            self.pp.get_or_insert(b.pp);
        }
        match d.replay {
            Some(Ok(file)) => self.replay = Some(file),
            Some(Err(e)) => self.replay_error = Some(e),
            None => {}
        }
    }

    /// The mods a play had and its speed (shown on its own when the mods don't set it).
    pub fn set_mods(&mut self, mods: crate::mods::Mods, rate: f64) {
        self.mods = mods;
        self.rate = ((rate - 1.0).abs() > 1e-6 && mods.rate_override().is_none()).then_some(rate);
    }

    /// Scrolls all the way down to the pp (`down`) or back up to the results: there's no
    /// stopping in between.
    pub fn scroll(&mut self, down: bool) {
        self.scroll_to = if down { RESULTS_SCROLL } else { 0.0 };
    }

    /// Slides the page there, quickly.
    pub fn animate(&mut self, dt_ms: f32) {
        crate::render::approach(&mut self.scroll, self.scroll_to, dt_ms, 30.0);
    }

    pub fn draw(&self, c: &mut Canvas) {
        let w = c.width;
        let cx = w / 2.0;
        // The page scrolls under the buttons: the results, and a screen below them the pp.
        let page = c.shapes.len();
        let size = Canvas::fit_size(12.0, 9.0, w - 48.0, &self.title);
        // Above the friends chip (top right, from y 41).
        c.text_centered(
            cx,
            24.0 + (12.0 - size) / 2.0,
            size,
            rgba(0x9a9ab0, 1.0),
            &Canvas::fit(size, w - 48.0, &self.title),
        );
        let s = &self.stats;
        let acc = s.accuracy() * 100.0;
        let grade = crate::online::grade(s.great, s.ok, s.miss, s.accuracy());
        // A failed play gets F, and says so.
        let grade = if self.failed { "F" } else { grade };
        let count = progress(self.shown, 700.0);
        let pop = progress(self.shown + std::time::Duration::from_millis(450), 300.0);
        if pop > 0.0 {
            let size = 70.0 * (1.6 - 0.6 * pop);
            let col = if self.failed { 0xEB452C } else { 0xFFD34D };
            c.text_centered(cx, 80.0 + (70.0 - size) / 2.0, size, rgba(col, pop), grade);
        }
        self.draw_mods(c, cx, 44.0);
        if self.mods.has(crate::mods::Mod::Random)
            && let Some(seed) = self.seed
        {
            c.text_centered(
                cx,
                66.0,
                7.0,
                rgba(0x9a9ab0, 1.0),
                &format!("Random seed: {seed}"),
            );
        }
        c.text_centered(
            cx,
            170.0,
            28.0,
            rgba(0xffffff, 1.0),
            &format!("{:.2}%", acc * count as f64),
        );
        c.text_centered(
            cx,
            212.0,
            16.0,
            rgba(0xc8c8d8, 1.0),
            &format!("{:08}", (s.score as f64 * count as f64) as u64),
        );
        if let Some(pp) = self.pp {
            c.text_centered(
                cx,
                236.0,
                10.0,
                rgba(0xff8ad8, 1.0),
                &format!("{:.0} pp", pp * count as f64),
            );
        }

        let lines = [
            (0xFFD34D, format!("GREAT  {}", s.great)),
            (0x86E05A, format!("OK     {}", s.ok)),
            (0xFF4B4B, format!("MISS   {}", s.miss)),
            (0xffffff, format!("MAX COMBO  {}", s.max_combo)),
        ];
        for (i, (col, text)) in lines.iter().enumerate() {
            c.text(
                cx - 170.0,
                260.0 + i as f32 * 24.0,
                12.0,
                rgba(*col, 1.0),
                text,
            );
        }
        let right = if self.partial {
            [
                "UR      -".to_string(),
                "MEAN    -".into(),
                "DRUMROLL -".into(),
                "BIG x2  -".into(),
            ]
        } else {
            [
                format!("UR      {:.1}", s.unstable_rate()),
                format!("MEAN    {:+.1} ms", s.mean_error()),
                format!("DRUMROLL {}", s.roll_ticks),
                format!("BIG x2  {}", s.strong),
            ]
        };
        for (i, text) in right.iter().enumerate() {
            c.text(
                cx + 30.0,
                260.0 + i as f32 * 24.0,
                12.0,
                rgba(0xc8c8d8, 1.0),
                text,
            );
        }
        self.draw_alternation(c, cx);
        self.draw_vote(c, cx);
        let hint = if let Some(o) = &self.opened {
            let place = if o.online { "online" } else { "local" };
            format!(
                "{place} score by {}, {} ago",
                o.player,
                crate::scores::age(o.date)
            )
        } else if s.errors.len() >= 20 && s.mean_error().abs() > 5.0 {
            let dir = if s.mean_error() > 0.0 {
                "late"
            } else {
                "early"
            };
            format!(
                "You hit {:.0} ms {dir} on average; press {} a few times to adjust this map's offset.",
                s.mean_error().abs(),
                // As with the global offset: lower it when you hit late.
                if s.mean_error() > 0.0 { "-" } else { "=" }
            )
        } else {
            format!(
                "Windows: great +-{:.0}  ok +-{:.0} ms",
                self.windows.great, self.windows.ok
            )
        };
        c.text_centered(
            cx,
            380.0,
            9.0,
            rgba(0x8a8aa0, 1.0),
            &Canvas::fit(9.0, w - 48.0, &hint),
        );
        if let Some(e) = &self.replay_error {
            c.text_centered(
                cx,
                400.0,
                9.0,
                rgba(0xEB452C, 1.0),
                &Canvas::fit(9.0, w - 48.0, &format!("no replay: {e}")),
            );
        } else if self.opened.as_ref().is_some_and(|o| o.online) && self.replay.is_none() {
            c.text_centered(cx, 400.0, 9.0, rgba(0x4fb4ff, 1.0), "getting the replay...");
        } else if let Some(who) = &self.watched {
            c.text_centered(
                cx,
                400.0,
                9.0,
                rgba(0x4fb4ff, 1.0),
                &format!("replay of {who}"),
            );
        } else if let Some((rank, of)) = self.rank {
            c.text_centered(
                cx,
                400.0,
                9.0,
                rgba(0xFFD34D, 1.0),
                &format!("#{rank} of {of} local scores on this map"),
            );
        }
        self.draw_performance(c, count as f64);
        c.transform_since(page, [0.0, 0.0], 1.0, 0.0, -self.scroll);
        c.clip_since(page, 0.0, 0.0, w, RESULTS_VIEW);

        let mut buttons = Vec::new();
        if self.opened.is_none() {
            if self.journey {
                buttons.push(("Next map  (Enter)", Hit::JourneyNext, true));
                if self.journey_save {
                    buttons.push(("Save  (S)", Hit::JourneySave, false));
                }
            } else {
                buttons.push(("Retry  (Enter)", Hit::Key(KeyCode::Enter), true));
            }
        }
        if self.replay.is_some() {
            buttons.push((
                "Watch replay  (R)",
                Hit::Key(KeyCode::KeyR),
                self.opened.is_some(),
            ));
            buttons.push(("Export video  (V)", Hit::Key(KeyCode::KeyV), false));
        }
        if self.keep_replay {
            buttons.push(("Save replay  (K)", Hit::Key(KeyCode::KeyK), false));
        }
        let back = if self.opened.is_some() {
            "Back  (Esc)"
        } else if self.journey {
            "Journey  (Esc)"
        } else {
            "Song select  (Esc)"
        };
        buttons.push((back, Hit::Key(KeyCode::Escape), false));
        // Taller on a phone: clear of the pill under them.
        let row_y = if crate::mobile::active() {
            402.0
        } else {
            424.0
        };
        c.button_row(row_y, &buttons);
        // Where the pp went: one click (or the wheel) away, and back.
        // Where the pp went: a pill under the buttons, its arrows bobbing the way to go.
        let down = self.scroll_to < RESULTS_SCROLL / 2.0;
        let (cue, key) = match (down, self.pp) {
            (true, Some(pp)) => (
                format!("scroll down: {pp:.0} pp breakdown"),
                KeyCode::PageDown,
            ),
            (true, None) => ("scroll down: performance".to_string(), KeyCode::PageDown),
            (false, _) => ("scroll up: results".to_string(), KeyCode::PageUp),
        };
        let a = progress(self.shown + std::time::Duration::from_millis(600), 300.0);
        let (cw, ch, cy) = (Canvas::text_width(8.0, &cue) + 48.0, 18.0, 450.0);
        let x0 = cx - cw / 2.0;
        let hover = c.hovered(x0, cy, cw, ch);
        let pink = 0xff8ad8;
        c.round_rect(
            [x0, cy],
            [cw, ch],
            5.0,
            rgba(if hover { 0x2b1f2a } else { 0x1d1d27 }, 0.95 * a),
            rgba(pink, if hover { a } else { 0.75 * a }),
            1.5,
        );
        c.text_centered(
            cx,
            cy + (ch - 8.0) / 2.0,
            8.0,
            rgba(if hover { 0xffffff } else { pink }, a),
            &cue,
        );
        let t = self.shown.elapsed().as_secs_f32();
        let bob = 1.5 * (t * 4.0).sin() * if down { 1.0 } else { -1.0 };
        for ax in [x0 + 14.0, x0 + cw - 14.0] {
            chevron(c, ax, cy + ch / 2.0 + bob, down, rgba(pink, a));
        }
        c.hit(x0, cy, cw, ch, Hit::Key(key));
    }

    /// Alternation rate and per-key press counts (LK/LD/RD/RK) under the main stat columns.
    fn draw_alternation(&self, c: &mut Canvas, cx: f32) {
        let s = &self.stats;
        let alt = if self.partial {
            "ALT -".to_string()
        } else {
            match s.alternation_rate() {
                Some(pct) => format!("ALT {pct:.0}%"),
                None => "ALT -".to_string(),
            }
        };
        let key_label = |name: &str, count: u32| {
            if self.partial {
                format!("{name} -")
            } else {
                format!("{name} {count}")
            }
        };
        let items = [
            (0xc8c8d8, alt),
            (crate::game::KAT, key_label("LK", s.key_presses[0])),
            (crate::game::DON, key_label("LD", s.key_presses[1])),
            (crate::game::DON, key_label("RD", s.key_presses[2])),
            (crate::game::KAT, key_label("RK", s.key_presses[3])),
        ];
        let max_w = (c.width - 48.0).min(360.0);
        let mut size = 9.0_f32;
        let mut gap = 12.0_f32;
        let measure = |sz: f32, g: f32| -> f32 {
            items
                .iter()
                .map(|(_, text)| Canvas::text_width(sz, text))
                .sum::<f32>()
                + g * (items.len() - 1) as f32
        };
        let mut total = measure(size, gap);
        if total > max_w && total > 0.0 {
            let scale = max_w / total;
            size = (size * scale).max(6.0);
            gap = (gap * scale).max(4.0);
            total = measure(size, gap);
        }
        let mut x = cx - total / 2.0;
        let y = 356.0 + (9.0 - size) / 2.0;
        for (col, text) in &items {
            let w = c.text(x, y, size, rgba(*col, 1.0), text);
            x += w + gap;
        }
    }

    /// Like and Not for me, right of the stats, in the main menu's look: one panel, the two
    /// answers on it as rows, each a pixel thumb (outlined and white like the menu's notes, its
    /// cuff in the answer's colour) and its name. Under the pointer a row lights up faintly; the
    /// answer given gets the selector over a tint of its colour, its thumb pops and throws pixels
    /// out, and the other answer goes grey.
    fn draw_vote(&self, c: &mut Canvas, cx: f32) {
        use crate::online::MapVote::{Dislike, Like};
        if self.vote_on.is_none() {
            return;
        }
        let a = progress(self.shown + std::time::Duration::from_millis(800), 300.0);
        if a <= 0.0 {
            return;
        }
        let phone = crate::mobile::active();
        let (full_w, row_h, label): (f32, f32, f32) = if phone {
            (196.0, 44.0, 13.0)
        } else {
            (172.0, 34.0, 10.0)
        };
        // Right of the stats, level with them and kept on screen. Where the answers' names
        // would run into the stats (a narrow window), the thumbs and keys alone.
        let at = |w: f32| (cx + VOTE_FROM_MIDDLE).min(c.width - 16.0 - w);
        let named = at(full_w) >= cx + STATS_RIGHT_END;
        let pw = if named { full_w } else { 84.0 };
        let (x, y) = (at(pw), 250.0);
        let ph = 36.0 + 2.0 * row_h + 4.0;
        let start = c.shapes.len();
        crate::style::cold_panel(c, [x, y, pw, ph]);
        let title = tr!("Rate this map", "この譜面を評価", "Оценить карту");
        let size = Canvas::fit_size(8.5, 6.0, pw - 16.0, title);
        crate::style::title(
            c,
            x + pw / 2.0 - Canvas::text_width(size, title) / 2.0,
            y + 10.0 + (8.5 - size) / 2.0,
            size,
            0xffffff,
            title,
        );
        crate::style::rule(c, x + 12.0, y + 27.0, pw - 24.0);
        let since = self.voted_at.map(|v| v.elapsed().as_secs_f32() * 1000.0);
        let rows = [
            (Like, 0x5ee07a, "Like", "L", KeyCode::KeyL),
            (Dislike, 0xff5a5a, "Not for me", "N", KeyCode::KeyN),
        ];
        let (rx, rw) = (x + 8.0, pw - 16.0);
        let mut icons = Vec::new();
        for (i, (vote, col, name, key_name, key)) in rows.into_iter().enumerate() {
            let ry = y + 34.0 + i as f32 * row_h;
            let rh = row_h - 4.0;
            let chosen = self.vote == Some(vote);
            let other = self.vote.is_some() && !chosen;
            // The page may be scrolled: the pointer is over where the row is drawn.
            let hover = self.scroll < 1.0 && c.hovered(rx, ry - self.scroll, rw, rh);
            if chosen {
                c.round_rect(
                    [rx, ry],
                    [rw, rh],
                    7.0,
                    rgba(col, 0.14 + 0.05 * crate::style::pulse()),
                    rgba(0, 0.0),
                    0.0,
                );
                crate::style::selector(c, "vote", [rx - 3.0, ry - 3.0, rw + 6.0, rh + 6.0]);
            } else if hover {
                c.round_rect(
                    [rx, ry],
                    [rw, rh],
                    7.0,
                    rgba(0x262634, 0.6),
                    rgba(0, 0.0),
                    0.0,
                );
            }
            c.hit(rx, ry, rw, rh, Hit::Key(key));
            let mut unit = if chosen || hover { 1.0 } else { 0.85 };
            if phone {
                unit *= 1.3;
            }
            if chosen && let Some(ms) = since.filter(|ms| *ms < 320.0) {
                unit *= 1.0 + 0.35 * (1.0 - ms / 320.0).powi(2);
            }
            let look = if other { Look::Grey } else { Look::Colour(col) };
            let (ix, iy) = (rx + if phone { 24.0 } else { 18.0 }, ry + rh / 2.0);
            icons.push((ix, iy, unit, vote == Dislike, look, chosen.then_some(col)));
            let text_col = if other {
                0x5a5a6a
            } else if chosen || hover {
                0xffffff
            } else {
                0xa8a8bc
            };
            if named {
                let tx = rx + if phone { 50.0 } else { 38.0 };
                let room = rw - (tx - rx) - 16.0;
                c.text(
                    tx,
                    ry + (rh - label) / 2.0,
                    label,
                    rgba(text_col, 1.0),
                    &Canvas::fit(label, room, name),
                );
            }
            if !phone {
                let kw = Canvas::text_width(7.0, key_name);
                c.text(
                    rx + rw - 8.0 - kw,
                    ry + (rh - 7.0) / 2.0,
                    7.0,
                    rgba(0x6a6a80, 1.0),
                    key_name,
                );
            }
        }
        c.fade_since(start, a, 1.0);
        // The thumbs over their rows, drawn at the screen's own alpha (their pixels overlap a
        // little when solid, which a fade would show).
        for (ix, iy, unit, down, look, burst_col) in icons {
            pixel_thumb(c, ix, iy, crate::render::pixel_size(unit), down, look, a);
            if let (Some(col), Some(ms)) = (burst_col, since.filter(|ms| *ms < 600.0)) {
                burst(c, ix, iy, ms / 600.0, col);
            }
        }
    }

    /// The mods (and a speed of the player's own) as badges under the title, each in its mod
    /// select column's colour: up to two rows centred on `cx` from `y`, the rest counted.
    fn draw_mods(&self, c: &mut Canvas, cx: f32, y: f32) {
        let colour = |m: crate::mods::Mod| {
            crate::mods::GROUPS
                .iter()
                .find(|g| g.2.contains(&m))
                .map_or(0xc8c8d8, |g| g.1)
        };
        // A failed play says so first, in red.
        let failed = self.failed.then(|| ("FAILED".to_string(), 0xEB452C));
        let mut chips: Vec<(String, u32)> = failed
            .into_iter()
            .chain(
                self.mods
                    .iter()
                    .map(|m| (m.acronym().to_string(), colour(m))),
            )
            .collect();
        if let Some(rate) = self.rate {
            chips.push((format!("{rate:.2}x"), 0xc8c8d8));
        }
        if chips.is_empty() {
            return;
        }
        const SIZE: f32 = 8.0;
        const H: f32 = 14.0;
        const GAP: f32 = 4.0;
        // Clear of the friends chip in the top right (and the same on the left, to stay centred).
        let room = (c.width - 400.0).max(160.0);
        let width = |label: &str| Canvas::text_width(SIZE, label) + 12.0;
        // Rows as wide as fit; past two, the last badge says how many more.
        let mut rows: Vec<Vec<(String, u32)>> = vec![Vec::new()];
        let mut used = 0.0;
        for chip in &chips {
            let w = width(&chip.0);
            if used > 0.0 && used + GAP + w > room {
                if rows.len() == 2 {
                    // Room for the count of the rest (which grows with each badge given up).
                    loop {
                        let shown: usize = rows.iter().map(Vec::len).sum();
                        let more = format!("+{}", chips.len() - shown);
                        let last = rows.last_mut().unwrap();
                        if last.is_empty()
                            || last.iter().map(|(l, _)| width(l) + GAP).sum::<f32>() + width(&more)
                                <= room
                        {
                            last.push((more, 0x8a8aa0));
                            break;
                        }
                        last.pop();
                    }
                    break;
                }
                rows.push(Vec::new());
                used = 0.0;
            }
            used += if used > 0.0 { GAP } else { 0.0 } + w;
            rows.last_mut().unwrap().push(chip.clone());
        }
        for (r, row) in rows.iter().enumerate() {
            let total = row.iter().map(|(l, _)| width(l)).sum::<f32>()
                + GAP * row.len().saturating_sub(1) as f32;
            let (mut x, ry) = (cx - total / 2.0, y + r as f32 * (H + 3.0));
            for (label, col) in row {
                let w = width(label);
                c.round_rect([x, ry], [w, H], 4.0, rgba(*col, 0.2), rgba(*col, 0.9), 1.0);
                c.text_centered(
                    x + w / 2.0,
                    ry + (H - SIZE) / 2.0,
                    SIZE,
                    rgba(*col, 1.0),
                    label,
                );
                x += w + GAP;
            }
        }
    }

    /// The pp, a screen below the results, as osu!'s performance breakdown: the pp, the
    /// difficulty and accuracy parts measured against an SS's, what a full combo and an SS would
    /// give, and what the play did to the player's online total. `count` (0-1) counts it up.
    fn draw_performance(&self, c: &mut Canvas, count: f64) {
        let w = c.width;
        let pw = (w - 48.0).min(620.0);
        // Centred between the friends chip (top right, down to y 54) and the buttons.
        let h = if self.breakdown.is_some() {
            200.0
        } else {
            80.0
        };
        let (x, y) = (
            (w - pw) / 2.0,
            RESULTS_SCROLL + 64.0 + ((RESULTS_VIEW - 64.0 - h) / 2.0).max(0.0),
        );
        let (label, value) = (rgba(0x8a8aa0, 1.0), rgba(0xffffff, 1.0));
        let Some(b) = self.breakdown else {
            c.round_rect(
                [x, y],
                [pw, h],
                8.0,
                rgba(0x15151d, 0.9),
                rgba(0x2a2a38, 1.0),
                1.0,
            );
            c.text(x + 16.0, y + 12.0, 8.0, label, "PERFORMANCE");
            let note = if self.job.is_some() {
                "working it out..."
            } else {
                self.no_pp.unwrap_or("no pp for this play")
            };
            c.text_centered(
                x + pw / 2.0,
                y + 44.0,
                9.0,
                label,
                &Canvas::fit(9.0, pw - 32.0, note),
            );
            return;
        };
        c.round_rect(
            [x, y],
            [pw, h],
            8.0,
            rgba(0x15151d, 0.9),
            rgba(0x2a2a38, 1.0),
            1.0,
        );
        c.text(x + 16.0, y + 12.0, 8.0, label, "PERFORMANCE");
        crate::style::star_pill(c, x + pw - 14.0, y + 9.0, 8.0, Some(b.stars as f32));
        // Two columns: the pp and its parts, then what could have been and the total.
        let col_w = (pw - 48.0) / 2.0;
        let (lx, rx) = (x + 16.0, x + 32.0 + col_w);
        let big = c.text(
            lx,
            y + 34.0,
            26.0,
            rgba(0xff8ad8, 1.0),
            &format!("{:.0}", b.pp * count),
        );
        c.text(lx + 6.0 + big, y + 49.0, 10.0, rgba(0xff8ad8, 1.0), "pp");
        let of_ss = if b.if_ss > 0.0 {
            b.pp / b.if_ss * 100.0
        } else {
            0.0
        };
        c.text(lx, y + 72.0, 7.0, label, &format!("{of_ss:.0}% of an SS"));
        for (i, (name, v, max)) in [
            ("Difficulty", b.difficulty, b.ss_difficulty),
            ("Accuracy", b.accuracy, b.ss_accuracy),
        ]
        .into_iter()
        .enumerate()
        {
            let by = y + 100.0 + i as f32 * 40.0;
            c.text(lx, by, 8.0, rgba(0xc8c8d8, 1.0), name);
            c.text_right(lx + col_w, by, 8.0, value, &format!("{:.0}", v * count));
            c.round_rect(
                [lx, by + 15.0],
                [col_w, 6.0],
                3.0,
                rgba(0x2a2a38, 1.0),
                rgba(0, 0.0),
                0.0,
            );
            let f = if max > 0.0 {
                ((v / max).clamp(0.0, 1.0) * count) as f32
            } else {
                0.0
            };
            if f > 0.0 {
                c.round_rect(
                    [lx, by + 15.0],
                    [(col_w * f).max(6.0), 6.0],
                    3.0,
                    rgba(accent(), 1.0),
                    rgba(0, 0.0),
                    0.0,
                );
            }
        }
        let mut rows = vec![
            ("Full combo", format!("{:.0} pp", b.if_fc), 0xffffff),
            ("SS", format!("{:.0} pp", b.if_ss), 0xffffff),
            (
                "Combo",
                format!("{} / {}", self.stats.max_combo, b.max_combo),
                0xffffff,
            ),
        ];
        // What it did to the online total (sent plays only).
        match self.total {
            Some(t) => {
                let (change, col) = match t.before.map(|b| t.after - b) {
                    Some(g) if g >= 0.05 => (format!("+{g:.1} pp"), 0x86E05A),
                    Some(_) if t.settling => ("...".to_string(), 0x8a8aa0),
                    Some(_) => ("none".to_string(), 0x8a8aa0),
                    None => ("-".to_string(), 0x8a8aa0),
                };
                rows.push(("Total", format!("{:.0} pp", t.after), 0xffffff));
                rows.push(("Change", change, col));
                rows.push((
                    "Rank",
                    t.rank
                        .map(|r| format!("#{r}"))
                        .unwrap_or_else(|| "-".into()),
                    0xc8c8d8,
                ));
            }
            None if self.total_due => rows.push(("Total", "...".to_string(), 0x8a8aa0)),
            None => {}
        }
        for (i, (name, v, col)) in rows.iter().enumerate() {
            // The total under a line of its own.
            let ry = y + 36.0 + i as f32 * 24.0 + if i >= 3 { 12.0 } else { 0.0 };
            if i == 3 {
                c.rect(rx, ry - 13.0, col_w, 1.0, rgba(0x2a2a38, 1.0));
            }
            c.text(rx, ry, 8.0, label, name);
            c.text_right(rx + col_w, ry, 8.0, rgba(*col, 1.0), v);
        }
    }
}

/// How far right of the screen's middle the vote panel starts, and where the stats' right column
/// ends (its widest line, "MEAN    +0.0 ms", drawn from 30 right of the middle).
const VOTE_FROM_MIDDLE: f32 = 205.0;
const STATS_RIGHT_END: f32 = 195.0;

/// A thumbs up in pixels: `O` the outline, `H` light, `Y` the hand, `S` its shade, `D` the
/// creases between the fingers, `h` / `C` / `c` the cuff lit, plain and shaded (in the vote's
/// colour). Turned half a turn it is the thumbs down.
const THUMB: [&str; 24] = [
    "..........OOOO............",
    ".........OHHHSO...........",
    "........OHYYYSO...........",
    "........OHYYYSO...........",
    "........OHYYYSO...........",
    ".......OHYYYYSO...........",
    ".......OHYYYYSO...........",
    ".......OHYYYYSOOOOOOOOO...",
    ".OOOOOOHYYYYYYHHHHHHHHSO..",
    "OhhhhOHYYYYYYYYYYYYYYYSO..",
    "OhCCCOYYYYYYYYYYYYYYYYSO..",
    "OhCCCOYYYYYDDDDDDDDDDOOO..",
    "OhCCCOYYYYYYYYYYYYYYYYHSO.",
    "OhCCCOYYYYYYYYYYYYYYYYYSO.",
    "OhCCCOYYYYYYYYYYYYYYYYSSO.",
    "OhCCCOYYYYYDDDDDDDDDDOOO..",
    "OhCCCOYYYYYYYYYYYYYYYYSO..",
    "OhCCCOYYYYYYYYYYYYYYYYSO..",
    "OhCCCOYYYYYYYYYYYYYYYSSO..",
    "OhCCCOYYYYYDDDDDDDDDOOO...",
    "OhCCCOYYYYYYYYYYYYYYYSO...",
    "OhCCCOSYYYYYYYYYYYYYYSO...",
    "OhccccOHSSSSSSSSSSSSSSO...",
    ".OOOOO.OOOOOOOOOOOOOOO....",
];

/// How a thumb is drawn: white like the menu's notes with its cuff in `colour`, or all grey.
#[derive(Clone, Copy, PartialEq)]
enum Look {
    Colour(u32),
    Grey,
}

/// The colour of the sprite letter `ch` in `look`; the main menu's notes' palette: a dark
/// outline, white lit top left and shaded bottom right.
fn thumb_colour(ch: u8, look: Look) -> u32 {
    use crate::menu::tint;
    match (ch, look) {
        (b'O', _) => 0x0f0f16,
        (b'H', Look::Colour(_)) => 0xffffff,
        (b'Y', Look::Colour(_)) => 0xececf4,
        (b'S', Look::Colour(_)) => 0xc8c8d8,
        (b'D', Look::Colour(_)) => 0x9a9ab0,
        (b'C', Look::Colour(cuff)) => cuff,
        (b'h', Look::Colour(cuff)) => tint(cuff, 0xffffff, 0.3),
        (b'c', Look::Colour(cuff)) => tint(cuff, 0x000000, 0.28),
        (b'H' | b'h', Look::Grey) => 0x6a6a7a,
        (b'Y' | b'C', Look::Grey) => 0x5a5a6a,
        _ => 0x46465a,
    }
}

/// The rows of the thumb glitched like the menu's notes: (row, how many pixels the red goes out
/// on the left and the cyan on the right).
const THUMB_GLITCH: [(usize, usize); 3] = [(9, 1), (13, 2), (19, 1)];

/// Draws `THUMB` centred on (`x`, `y`) in `px`-sized pixels, upside down for a thumbs down, at
/// `alpha`. In colour it has the logo's red and cyan glitch down its sides.
fn pixel_thumb(c: &mut Canvas, x: f32, y: f32, px: f32, down: bool, look: Look, alpha: f32) {
    let (w, h) = (THUMB[0].len(), THUMB.len());
    let (x0, y0) = (
        crate::render::snap_to_grid(x - w as f32 * px / 2.0),
        crate::render::snap_to_grid(y - h as f32 * px / 2.0),
    );
    // Each row in runs of one colour, one strip each. Solid strips overlap a little so no seams
    // show at any size; see-through ones can't (the overlaps would show darker).
    let seal = if alpha >= 0.99 { 0.5 } else { 0.0 };
    let row_at = |r: usize| -> Vec<u8> {
        let row = THUMB[if down { h - 1 - r } else { r }].as_bytes();
        if down {
            row.iter().rev().copied().collect()
        } else {
            row.to_vec()
        }
    };
    for r in 0..h {
        let row = row_at(r);
        let mut k0 = 0;
        while k0 < w {
            let k1 = k0 + row[k0..].iter().take_while(|&&ch| ch == row[k0]).count();
            if row[k0] != b'.' {
                c.rect(
                    x0 + k0 as f32 * px,
                    y0 + r as f32 * px,
                    (k1 - k0) as f32 * px + seal,
                    px + seal,
                    rgba(thumb_colour(row[k0], look), alpha),
                );
            }
            k0 = k1;
        }
    }
    if look == Look::Grey {
        return;
    }
    for (r, out) in THUMB_GLITCH {
        let r = if down { h - 1 - r } else { r };
        let row = row_at(r);
        let (Some(left), Some(right)) = (
            row.iter().position(|&ch| ch != b'.'),
            row.iter().rposition(|&ch| ch != b'.'),
        ) else {
            continue;
        };
        let yy = y0 + r as f32 * px;
        c.rect(
            x0 + (left as f32 - out as f32) * px,
            yy,
            out as f32 * px,
            px,
            rgba(0x9f2137, alpha),
        );
        c.rect(
            x0 + (right + 1) as f32 * px,
            yy,
            out as f32 * px,
            px,
            rgba(0x2a9fb5, alpha),
        );
    }
}

/// Pixels thrown out from (`x`, `y`) when a vote is cast, `t` from 0 to 1 over their flight:
/// in the vote's colour and white, slowing and fading as they go.
fn burst(c: &mut Canvas, x: f32, y: f32, t: f32, col: u32) {
    let e = 1.0 - (1.0 - t).powi(3);
    for k in 0..10 {
        let angle = k as f32 * std::f32::consts::TAU / 10.0 + 0.26;
        let dist = 16.0 + 18.0 * e + if k % 2 == 0 { 4.0 } else { 0.0 };
        let size = 3.0 * (1.0 - 0.5 * t);
        let hex = if k % 3 == 0 { 0xffffff } else { col };
        c.rect(
            x + angle.cos() * dist - size / 2.0,
            y + angle.sin() * dist - size / 2.0,
            size,
            size,
            rgba(hex, 1.0 - t),
        );
    }
}

/// A small arrow head at (`x`, `y`), pointing down (`down`) or up.
fn chevron(c: &mut Canvas, x: f32, y: f32, down: bool, col: [f32; 4]) {
    let tip = if down { -1.0 } else { 1.0 };
    for side in [-1.0f32, 1.0] {
        c.rect(x + side * 2.0 - 3.0, y - 0.9, 6.0, 1.8, col);
        if let Some(sh) = c.shapes.last_mut() {
            sh.angle = side * tip * std::f32::consts::FRAC_PI_4;
        }
    }
}

#[cfg(test)]
mod thumb_tests {
    use super::*;

    /// The vote panel is right of the stats, clear of every line of them, and on screen: on a
    /// wide screen, a 16:9 one and the narrowest window (where it shows the thumbs alone).
    #[test]
    fn the_vote_stays_clear_of_the_stats_on_every_width() {
        let stats = crate::game::Stats {
            great: 1234,
            ok: 567,
            miss: 89,
            max_combo: 1890,
            roll_ticks: 321,
            strong: 456,
            ..Default::default()
        };
        for width in [1066.0, 853.3, 640.0] {
            let mut r = Results::new("map".into(), stats.clone(), crate::game::Windows::new(5.0));
            r.shown = std::time::Instant::now() - std::time::Duration::from_secs(10);
            r.vote_on = Some(crate::online::PlayedMap {
                hash: 1,
                name: "map".into(),
                set_id: None,
            });
            let mut c = Canvas {
                width,
                audit: true,
                ..Default::default()
            };
            r.draw(&mut c);
            let votes: Vec<[f32; 4]> = c
                .hits
                .iter()
                .filter(|h| matches!(h.hit, Hit::Key(KeyCode::KeyL | KeyCode::KeyN)))
                .map(|h| h.rect)
                .collect();
            assert_eq!(votes.len(), 2, "at {width}");
            let lines = [
                "GREAT",
                "OK ",
                "MISS",
                "MAX COMBO",
                "UR ",
                "MEAN",
                "DRUMROLL",
                "BIG x2",
            ];
            for (range, text) in &c.texts {
                if !lines.iter().any(|l| text.starts_with(l)) {
                    continue;
                }
                let right = c.shapes[range.clone()]
                    .iter()
                    .map(|s| s.center[0] + s.half[0])
                    .fold(f32::MIN, f32::max);
                for v in &votes {
                    assert!(
                        right < v[0],
                        "at {width}: {text:?} runs to {right}, the vote from {}",
                        v[0]
                    );
                    assert!(v[0] + v[2] <= width, "at {width}: the vote off screen");
                }
            }
        }
    }

    /// The vote thumb is drawn row by row from the first row's width: every row has it, and
    /// only the sprite's letters are in it; the glitched rows are in it.
    #[test]
    fn the_vote_thumb_is_a_whole_sprite() {
        let w = THUMB[0].len();
        for row in THUMB {
            assert_eq!(row.len(), w, "{row}");
            assert!(row.bytes().all(|ch| b".OHYSDChc".contains(&ch)), "{row}");
        }
        assert!(THUMB_GLITCH.iter().all(|&(r, _)| r < THUMB.len()));
    }
}
