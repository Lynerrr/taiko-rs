//! The results screen as drawn: the map in a header as song select shows it, then cards for the
//! score, the judgements with the timing and the hands, and the pp breakdown with the vote on the
//! map, all on one screen in song select's own space; and what the screen works out in the
//! background.

use std::cell::Cell;
use std::time::{Duration, Instant};

use super::*;
use crate::style::{self, Surface, ink, text};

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

/// The map played as song select's details show it, for the header (the screen fills it in
/// each frame while the map is in the library).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    pub title: String,
    pub artist: String,
    pub version: String,
    pub creator: String,
    /// A TJA course's level, shown in place of the stars.
    pub level: Option<f32>,
    pub stars: Option<f32>,
    /// Its status on osu! or here (label, colour), as song select's badge.
    pub status: Option<(&'static str, u32)>,
    /// One of the player's favourites (song select's heart).
    pub liked: bool,
    pub picture: Option<std::path::PathBuf>,
}

/// What the right column shows. On 16:9 and wider it holds only the pp breakdown with no row of
/// tabs; narrower, the timing and the hands move into it, and on a phone the vote too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Performance,
    Timing,
    Rate,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Performance, Tab::Timing, Tab::Rate];

    /// Its place in `Tab::ALL` (what `Hit::ResultsTab` carries).
    pub fn index(self) -> u8 {
        Self::ALL.iter().position(|&t| t == self).unwrap_or(0) as u8
    }

    pub fn from_index(i: u8) -> Tab {
        Self::ALL.get(usize::from(i)).copied().unwrap_or_default()
    }

    fn label(self) -> &'static str {
        match self {
            Tab::Performance => tr!("Performance", "パフォーマンス", "PP"),
            Tab::Timing => tr!("Timing", "タイミング", "Тайминг"),
            Tab::Rate => tr!("Rate", "評価", "Оценка"),
        }
    }
}

pub struct Results {
    pub shown: std::time::Instant,
    /// The map's name as one line: the header's when the map has left the library.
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
    /// The map has left the library: nothing to play again (Enter goes back to song select).
    pub gone: bool,
    /// The map for the header (None: it has left the library; `title` stands in).
    pub head: Option<Head>,
    /// The part of the map practised ("1:23 - 2:40"), a badge in the header.
    pub part: Option<String>,
    /// Journey's Non-stop counting down to the next map: how far it has gone (0 to 1) and the
    /// whole seconds left.
    pub nonstop: Option<(f32, u32)>,
    /// The right column's tab the player picked (narrow screens and phones show the others);
    /// None: the breakdown, or the timing when there's no pp to break down.
    pub tab: Option<Tab>,
    /// The tabs drawn last frame, for Tab to step through (none on a wide screen).
    tabs_shown: Cell<[Option<Tab>; 3]>,
    /// When the header's picture was first drawn (it fades in from then).
    banner_seen: Cell<Option<Instant>>,
}

/// Margins of the screen in song select's space: left as its list's, right clear of the friends
/// tab; the room between two cards and inside one.
const LEFT: f32 = 24.0;
const GAP: f32 = 12.0;
const PAD: f32 = 16.0;
/// The header: its top (under the fps readout and the profile pill) and height; on a phone,
/// one line under the phone's top bar.
const HEAD_TOP: f32 = 44.0;
const HEAD_H: f32 = 96.0;
const PHONE_BAR: f32 = 72.0;
const PHONE_HEAD_H: f32 = 48.0;
/// The row of buttons at the foot: song select's lane of actions; on a phone, blocks a thumb
/// can hit (44 of the screen's 480 units).
const FOOT_H: f32 = crate::ui::FOOT_ROW_H;
const FOOT_INSET: f32 = crate::ui::FOOT_ROW_INSET;
const PHONE_BUTTON_H: f32 = 66.0;
/// Below this width to height the cards go into two columns, the right one with tabs (4:3, 5:4).
const NARROW_ASPECT: f32 = 1.45;
/// The share of the lane the main button takes, and the least it gets on a crowded one.
const MAIN_SHARE: f32 = 0.16;
const MAIN_MIN_W: f32 = 90.0;
/// Room for Non-stop's countdown line between the cards and the buttons.
const COUNTDOWN_ROOM: f32 = 18.0;
/// Text sizes beyond the shared ones: a judgement's count, the accuracy, the score, the letter
/// and the pp in the breakdown.
const COUNT: f32 = 20.0;
const ACCURACY: f32 = 40.0;
const SCORE: f32 = 18.0;
const LETTER: f32 = 112.0;
const PP: f32 = 34.0;
/// The judgements' colours.
const GREAT: u32 = 0xFFD34D;
const OK: u32 = 0x86E05A;
const MISS: u32 = 0xFF4B4B;
const PP_INK: u32 = 0xff8ad8;
/// A line of caption-over-value cells (the timing's), and the room between sections of a card.
const LINE_H: f32 = 30.0;
const SECTION: f32 = 12.0;
/// Between the rows above a line and the line.
const RULE_AIR: f32 = 12.0;
/// The vote's buttons: each one's height and the gap between them.
const VOTE_H: f32 = 34.0;
const VOTE_GAP: f32 = 6.0;
/// The tabs' band at the top of the right column.
const TABS_H: f32 = 30.0;
const PHONE_TABS_H: f32 = 66.0;

/// How the screen is laid out for its shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// Three columns: the score, the judgements with the timing and hands, the pp and the vote.
    Wide,
    /// Two: the score over the judgements, and the rest behind tabs with the vote under them.
    Narrow,
    /// Two as narrow, the vote a tab too, everything big enough for a thumb.
    Phone,
}

/// Where everything goes, in the space's units.
struct Layout {
    form: Form,
    head: [f32; 4],
    /// Wide: the score's, the middle and the right column; else the left and the right.
    cols: [[f32; 4]; 3],
    /// The buttons' row: their left, top, the row's width and the buttons' height.
    foot: [f32; 4],
}

impl Layout {
    /// `right`: the room kept clear at the right end (the friends tab's, when it reaches in).
    fn new(w: f32, h: f32, right: f32, phone: bool, countdown: bool) -> Layout {
        let (x0, cw) = (LEFT, (w - LEFT - right.max(LEFT)).max(1.0));
        let (head, foot) = if phone {
            let y = PHONE_BAR + GAP;
            let foot_y = h - 8.0 - PHONE_BUTTON_H;
            ([x0, y, cw, PHONE_HEAD_H], [x0, foot_y, cw, PHONE_BUTTON_H])
        } else {
            let foot_y = h - 22.0 - FOOT_H + FOOT_INSET;
            (
                [x0, HEAD_TOP, cw, HEAD_H],
                [x0, foot_y, cw, FOOT_H - 2.0 * FOOT_INSET],
            )
        };
        let top = head[1] + head[3] + GAP;
        let bottom = foot[1] - GAP - if countdown { COUNTDOWN_ROOM } else { 0.0 };
        let ch = (bottom - top).max(1.0);
        let form = if phone {
            Form::Phone
        } else if w / h >= NARROW_ASPECT {
            Form::Wide
        } else {
            Form::Narrow
        };
        let mut cols = [[0.0; 4]; 3];
        let shares: &[f32] = if form == Form::Wide {
            &[0.30, 0.36, 0.34]
        } else {
            &[0.45, 0.55]
        };
        let room = cw - GAP * (shares.len() - 1) as f32;
        let mut x = x0;
        for (k, share) in shares.iter().enumerate() {
            let w = (room * share).floor();
            // The last column ends exactly at the margin.
            let w = if k + 1 == shares.len() {
                x0 + cw - x
            } else {
                w
            };
            cols[k] = [x, top, w, ch];
            x += w + GAP;
        }
        Layout {
            form,
            head,
            cols,
            foot,
        }
    }
}

fn line(size: f32) -> f32 {
    Canvas::text_height(size)
}

/// `text` as an all-capitals section caption at `[x, y]` (its top).
fn caption(c: &mut Canvas, x: f32, y: f32, label: &str) -> f32 {
    let size = text::CAPTION;
    c.text(
        x,
        Canvas::text_y_at(y, size),
        size,
        rgba(ink::CAPTION, 1.0),
        &label.to_uppercase(),
    )
}

/// A line of cells across `[x, y, w]`, each a caption over its value (None: being worked out, a
/// skeleton in its place), `LINE_H` tall.
fn cells(c: &mut Canvas, [x, y, w]: [f32; 3], items: &[(&str, Option<String>)]) {
    let cell = w / items.len().max(1) as f32;
    let vy = y + line(text::CAPTION) + 4.0;
    for (k, (name, value)) in items.iter().enumerate() {
        let cx = x + k as f32 * cell;
        let room = (cell - 8.0).max(0.0);
        let name = Canvas::fit(text::CAPTION, room, &name.to_uppercase());
        c.text(
            cx,
            Canvas::text_y_at(y, text::CAPTION),
            text::CAPTION,
            rgba(ink::CAPTION, 1.0),
            &name,
        );
        match value {
            Some(v) => {
                let v = Canvas::fit(text::HEADING, room, v);
                c.text(
                    cx,
                    Canvas::text_y_at(vy, text::HEADING),
                    text::HEADING,
                    rgba(ink::PRIMARY, 1.0),
                    &v,
                );
            }
            None => {
                let vh = line(text::HEADING);
                style::skeleton(c, [cx, vy, room.min(48.0), vh], 2.0);
            }
        }
    }
}

/// A thin bar across `[x, y, w, h]`, `f` of it filled in `col` over the lifted surface.
fn meter(c: &mut Canvas, [x, y, w, h]: [f32; 4], f: f32, col: u32) {
    c.round_rect(
        [x, y],
        [w, h],
        h / 2.0,
        style::surface_fill(Surface::Lifted),
        rgba(0, 0.0),
        0.0,
    );
    let f = f.clamp(0.0, 1.0);
    if f > 0.0 {
        c.round_rect(
            [x, y],
            [(w * f).max(h), h],
            h / 2.0,
            rgba(col, 1.0),
            rgba(0, 0.0),
            0.0,
        );
    }
}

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
            mods: crate::mods::Mods::NONE,
            rate: None,
            seed: None,
            vote_on: None,
            vote: None,
            voted_at: None,
            journey: false,
            journey_save: false,
            gone: false,
            head: None,
            part: None,
            nonstop: None,
            tab: None,
            tabs_shown: Cell::new([None; 3]),
            banner_seen: Cell::new(None),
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

    /// The letter the play gets: F when it failed.
    fn grade(&self) -> &'static str {
        if self.failed {
            "F"
        } else {
            let s = &self.stats;
            crate::online::grade(s.great, s.ok, s.miss, s.accuracy())
        }
    }

    /// The next tab of those drawn (Tab), round to the first.
    pub fn next_tab(&mut self) {
        let shown: Vec<Tab> = self.tabs_shown.get().into_iter().flatten().collect();
        if shown.is_empty() {
            return;
        }
        let k = shown.iter().position(|&t| t == self.tab_in(&shown));
        self.tab = Some(shown[k.map_or(0, |k| (k + 1) % shown.len())]);
    }

    /// The tab the right column shows of `shown`: the one picked, else the breakdown unless
    /// there's no pp to break down.
    fn tab_in(&self, shown: &[Tab]) -> Tab {
        match self.tab {
            Some(t) if shown.contains(&t) => t,
            _ if self.breakdown.is_none()
                && self.pp.is_none()
                && self.job.is_none()
                && shown.contains(&Tab::Timing) =>
            {
                Tab::Timing
            }
            _ => shown[0],
        }
    }

    /// Hit errors and the like still being read from the replay: a skeleton where they go.
    fn reading(&self) -> bool {
        self.partial && self.job.is_some()
    }

    /// A value the replay tells (unknown on a leaderboard score until it's played through):
    /// None while it's being read, "-" when it can't be.
    fn known(&self, value: impl FnOnce() -> String) -> Option<String> {
        if self.reading() {
            None
        } else if self.partial {
            Some("-".into())
        } else {
            Some(value())
        }
    }

    pub fn draw(&self, c: &mut Canvas) {
        // The map's picture calmed as on song select, under everything.
        style::ground(c, 1.0);
        let phone = crate::mobile::active();
        let h = crate::render::ui_space_height(1.0);
        // As song select: at most twice as wide as tall, in the middle of a wider screen; a
        // phone uses all of its width.
        let max_w = if phone { f32::INFINITY } else { 2.0 * h };
        let screen_h = c.height.max(1.0);
        let space = c.begin_space_in(h, crate::render::TextSizes::UI, max_w);
        // The friends tab sits on the screen's right edge in the screen's units: past a space in
        // the middle of a wide screen it is clear of the cards already.
        let right = crate::social::tab_room() * h / screen_h - c.left;
        let l = Layout::new(c.width, c.height, right, phone, self.nonstop.is_some());
        let count = progress(self.shown, 700.0);
        let enter = |c: &mut Canvas, start: usize, k: u32| {
            let since = self.shown + Duration::from_millis(60 * u64::from(k));
            let p =
                style::motion::entrance(since, style::motion::CONTENT_MS, style::motion::out_quint);
            if p < 1.0 {
                c.transform_since(start, [0.0, 0.0], 1.0, 0.0, 12.0 * (1.0 - p));
                c.fade_since(start, p, 1.0);
            }
        };
        let start = c.shapes.len();
        self.draw_head(c, l.head, l.form == Form::Phone);
        enter(c, start, 0);
        let mut tabs = [None; 3];
        match l.form {
            Form::Wide => {
                let [score, middle, right] = l.cols;
                let start = c.shapes.len();
                style::cold_panel(c, score);
                self.draw_score(c, score, count, false);
                enter(c, start, 1);
                let start = c.shapes.len();
                style::cold_panel(c, middle);
                self.draw_middle(c, middle);
                enter(c, start, 2);
                let start = c.shapes.len();
                style::cold_panel(c, right);
                self.draw_right(c, right, &[Tab::Performance], count, false);
                enter(c, start, 3);
            }
            Form::Narrow | Form::Phone => {
                let [left, right, _] = l.cols;
                let start = c.shapes.len();
                style::cold_panel(c, left);
                let hands_left = self.draw_score(c, left, count, true);
                enter(c, start, 1);
                let start = c.shapes.len();
                style::cold_panel(c, right);
                let shown: &[Tab] = match (l.form, self.vote_on.is_some()) {
                    (Form::Phone, true) => &[Tab::Performance, Tab::Timing, Tab::Rate],
                    _ => &[Tab::Performance, Tab::Timing],
                };
                for (slot, &tab) in tabs.iter_mut().zip(shown) {
                    *slot = Some(tab);
                }
                self.draw_right(c, right, shown, count, !hands_left);
                enter(c, start, 2);
            }
        }
        self.tabs_shown.set(tabs);
        self.draw_foot(c, l.foot, l.form == Form::Phone);
        if let Some((_, secs)) = self.nonstop {
            let line = tr!(
                "Next map in {secs}...   Enter: now   Esc: stop",
                "{secs}秒後に次の譜面...   Enter: 今すぐ   Esc: 止める",
                "Следующая карта через {secs}...   Enter: сейчас   Esc: стоп";
                [] [secs]
            );
            let y = l.foot[1] - GAP / 2.0 - COUNTDOWN_ROOM / 2.0;
            c.text_centered(
                c.width / 2.0,
                Canvas::text_y_mid(y, text::BODY),
                text::BODY,
                rgba(0x22d4c0, 1.0),
                &line,
            );
        }
        c.end_space(space);
    }

    /// The map at the top as song select's details show it: its picture behind the title and the
    /// artist, the difficulty and who mapped it, its status, the heart and its stars; with the
    /// play's mods, its speed and the part practised as badges. On a phone, all on one line.
    fn draw_head(&self, c: &mut Canvas, rect: [f32; 4], phone: bool) {
        let [x, y, w, h] = rect;
        style::cold_panel(c, rect);
        if let Some(picture) = self.head.as_ref().and_then(|m| m.picture.as_deref()) {
            let since = self.banner_seen.get();
            let a = match since {
                Some(t) => progress(t, style::motion::CONTENT_MS),
                None if crate::render::animations() => 0.0,
                None => 1.0,
            };
            let drawn = crate::preview::banner(c, picture, rect, crate::preview::BANNER_LOOK, a);
            if drawn && since.is_none() {
                self.banner_seen.set(Some(crate::render::frame_now()));
            }
        }
        let (lx, rx) = (x + PAD, x + w - PAD);
        // The play's badges: failed first, the mods, the speed, the part practised.
        let mut chips: Vec<(String, u32)> = Vec::new();
        if self.failed {
            chips.push((tr!("FAILED", "失敗", "ПРОВАЛ").to_string(), 0xEB452C));
        }
        chips.extend(
            self.mods
                .iter()
                .map(|m| (m.acronym().to_string(), style::mod_colour(m))),
        );
        if let Some(rate) = self.rate {
            chips.push((format!("{rate:.2}x"), ink::SECONDARY));
        }
        if let (Some(part), true) = (&self.part, self.head.is_some()) {
            chips.push((part.clone(), 0x22d4c0));
        }
        let chips: Vec<(&str, u32)> = chips.iter().map(|(l, col)| (l.as_str(), *col)).collect();
        // A phone draws small text at the font's own size at its half resolution: its badges are
        // as tall as the difficulty's, to hold it.
        let (bsize, bh) = if phone {
            (text::BODY, 18.0)
        } else {
            (text::CAPTION, style::BADGE_ROW_H)
        };
        // The badges ending at `right` along `top`, within `room`: their width.
        let badges_to = |c: &mut Canvas, right: f32, top: f32, room: f32| {
            let start = c.shapes.len();
            let bw = style::badge_row_in(c, [0.0, top], &chips, room, usize::MAX, [bsize, bh]);
            c.transform_since(start, [0.0, 0.0], 1.0, right - bw, 0.0);
            bw
        };
        let Some(m) = &self.head else {
            // The map has left the library: its name as it was, the badges under it.
            let size = text::HEADING;
            let title = Canvas::fit(size, w - 2.0 * PAD, &self.title);
            let ty = if phone { y + h / 2.0 } else { y + 24.0 };
            c.text(
                lx,
                Canvas::text_y_mid(ty, size),
                size,
                rgba(ink::PRIMARY, 1.0),
                &title,
            );
            if !phone {
                style::badge_row(
                    c,
                    [lx, y + h - PAD - style::BADGE_ROW_H],
                    &chips,
                    w - 2.0 * PAD,
                    usize::MAX,
                );
            }
            return;
        };
        // At the right: the stars, the status and the heart, right to left.
        let mid = if phone {
            y + h / 2.0
        } else {
            y + PAD + line(text::TITLE) / 2.0
        };
        let mut right = rx;
        // As big as song select's, its box holding the text at half resolution too.
        let chip = text::HEADING;
        right -= style::star_chip(c, right, mid - chip / 2.0, chip, m.level, m.stars) + 8.0;
        if let Some((label, col)) = m.status.filter(|s| !s.0.is_empty()) {
            let cw = Canvas::text_width(bsize, label) + 12.0;
            right -= cw;
            style::badge(c, [right, mid - bh / 2.0, cw, bh], col);
            let ink = rgba(style::badge_ink(col), 1.0);
            c.text_centered(
                right + cw / 2.0,
                Canvas::text_y_mid(mid, bsize),
                bsize,
                ink,
                label,
            );
            right -= 8.0;
        }
        if m.liked {
            right -= 16.0;
            crate::player::draw_heart(c, right + 3.5, mid - 4.0, 1.0, 0xff5fa2);
            right -= 6.0;
        }
        let rating = style::role::rating(m.level, m.stars);
        let diff = |c: &mut Canvas, at: f32, top: f32, room: f32| -> f32 {
            let name = Canvas::fit(text::BODY, (room - 16.0).max(0.0), &m.version);
            if name.is_empty() {
                return 0.0;
            }
            let cw = Canvas::text_width(text::BODY, &name) + 16.0;
            style::badge(c, [at, top, cw, 18.0], rating);
            let ink = rgba(style::badge_ink(rating), 1.0);
            c.text(
                at + 8.0,
                Canvas::text_y_mid(top + 9.0, text::BODY),
                text::BODY,
                ink,
                &name,
            );
            cw
        };
        if phone {
            // One line: the badges left of the stars, the title and its difficulty before them.
            let bw = badges_to(c, right, mid - bh / 2.0, (right - lx) * 0.4);
            if bw > 0.0 {
                right -= bw + 10.0;
            }
            let room = (right - lx).max(0.0);
            let size = text::HEADING;
            let title = Canvas::fit(size, room * 0.6, &m.title);
            let tw = c.text(
                lx,
                Canvas::text_y_mid(mid, size),
                size,
                rgba(ink::PRIMARY, 1.0),
                &title,
            );
            let at = lx + tw + 10.0;
            diff(c, at, mid - 9.0, (right - at).max(0.0));
            return;
        }
        let room = (right - 12.0 - lx).max(0.0);
        let size = Canvas::fit_size(text::TITLE, text::HEADING, room, &m.title);
        let title = Canvas::fit(size, room, &m.title);
        c.text(
            lx,
            Canvas::text_y_mid(mid, size),
            size,
            rgba(ink::PRIMARY, 1.0),
            &title,
        );
        let ay = mid + line(text::TITLE) / 2.0 + 6.0;
        let artist = Canvas::fit(text::HEADING, w - 2.0 * PAD, &m.artist);
        c.text(
            lx,
            Canvas::text_y_at(ay, text::HEADING),
            text::HEADING,
            rgba(ink::SECONDARY, 1.0),
            &artist,
        );
        // The foot's row: the difficulty and its mapper at the left, the badges at the right.
        let row = y + h - PAD - 18.0;
        let bw = badges_to(c, rx, row + (18.0 - bh) / 2.0, (w - 2.0 * PAD) * 0.45);
        let room = (rx - bw - 16.0 - lx).max(0.0);
        let cw = diff(c, lx, row, room * 0.6);
        let mx = lx + cw + if cw > 0.0 { 10.0 } else { 0.0 };
        if !m.creator.trim().is_empty() && rx - bw - 16.0 - mx > 40.0 {
            let ty = Canvas::text_y_mid(row + 9.0, text::BODY);
            let by = tr!("by ", "譜面: ", "маппер: ");
            let byw = c.text(mx, ty, text::BODY, rgba(ink::CAPTION, 1.0), by);
            let name = Canvas::fit(text::BODY, (rx - bw - 16.0 - mx - byw).max(0.0), &m.creator);
            c.text(mx + byw, ty, text::BODY, rgba(ink::PRIMARY, 1.0), &name);
        }
    }

    /// The letter on a tile of its colour in `rect`, its corners bracketed (brighter on the beat);
    /// in a kiai it splits red and cyan as the main menu's titles do.
    fn draw_letter(&self, c: &mut Canvas, rect: [f32; 4], size: f32) {
        let [x, y, w, h] = rect;
        let grade = self.grade();
        let col = style::role::grade(grade);
        c.round_rect(
            [x, y],
            [w, h],
            style::radius::CARD,
            rgba(crate::menu::tint(col, 0x000000, 0.86), 0.9),
            rgba(0, 0.0),
            0.0,
        );
        style::brackets_in(c, rect, 1.0, col);
        let pop = progress(self.shown + Duration::from_millis(450), 300.0);
        if pop <= 0.0 {
            return;
        }
        let start = c.shapes.len();
        let size = size * (1.25 - 0.25 * pop);
        let (cx, ty) = (x + w / 2.0, Canvas::text_y_mid(y + h / 2.0, size));
        let lw = Canvas::text_width(size, grade);
        // SS in don and kat colours either side, as song select's lists show it.
        if grade == "SS" {
            let notes = crate::game::note_colours();
            c.text(cx - lw / 2.0 - 2.0, ty, size, rgba(notes.don(), 1.0), grade);
            c.text(cx - lw / 2.0 + 2.0, ty, size, rgba(notes.kat(), 1.0), grade);
        }
        style::glitch_text(c, cx - lw / 2.0, ty, size, col, grade, style::kiai() * 3.0);
        c.fade_since(start, pop, 1.0);
    }

    /// What's said under the score: whose score it is, the replay's state or the play's place
    /// among this map's scores, and the Random seed. Each in its colour.
    fn notes(&self) -> Vec<(String, u32)> {
        let mut notes = Vec::new();
        if let Some(o) = &self.opened {
            let (player, age) = (&o.player, crate::scores::age(o.date));
            let line = if o.online {
                tr!("online score by {player}, {age} ago", "{player} のオンラインスコア ({age}前)", "онлайн-результат {player}, {age} назад"; [] [player, age])
            } else {
                tr!("local score by {player}, {age} ago", "{player} のローカルスコア ({age}前)", "локальный результат {player}, {age} назад"; [] [player, age])
            };
            notes.push((line, ink::SECONDARY));
        }
        if let Some(e) = &self.replay_error {
            notes.push((
                tr!("no replay: {e}", "リプレイなし: {e}", "нет повтора: {e}"; [] [e]),
                0xEB452C,
            ));
        } else if self.opened.as_ref().is_some_and(|o| o.online) && self.replay.is_none() {
            let line = tr!(
                "getting the replay...",
                "リプレイを取得中...",
                "загружаю повтор..."
            );
            notes.push((line.to_string(), 0x4fb4ff));
        } else if let Some(who) = &self.watched {
            notes.push((
                tr!("replay of {who}", "{who} のリプレイ", "повтор {who}"; [] [who]),
                0x4fb4ff,
            ));
        } else if let Some((rank, of)) = self.rank {
            notes.push((
                tr!("#{rank} of {of} local scores on this map", "この譜面のローカルスコア {of} 件中 #{rank}", "#{rank} из {of} локальных результатов на карте"; [] [rank, of]),
                GREAT,
            ));
        }
        if self.mods.has(crate::mods::Mod::Random)
            && let Some(seed) = self.seed
        {
            notes.push((
                tr!("Random seed: {seed}  (Ctrl+C)", "ランダムシード: {seed}  (Ctrl+C)", "сид Random: {seed}  (Ctrl+C)"; [] [seed]),
                ink::CAPTION,
            ));
        }
        notes
    }

    /// The score card: the letter, the accuracy and the score counting up, what's said about
    /// the play under them. `narrow`: the letter left of the numbers (the pp among them, as the
    /// breakdown is behind a tab), the judgements under all of it and the hands where they fit
    /// (whether they did).
    fn draw_score(&self, c: &mut Canvas, [x, y, w, h]: [f32; 4], count: f32, narrow: bool) -> bool {
        let s = &self.stats;
        let (ix, iw) = (x + PAD, w - 2.0 * PAD);
        let acc = format!("{:.2}%", s.accuracy() * 100.0 * count as f64);
        let score = format!("{:08}", (s.score as f64 * count as f64) as u64);
        let notes = self.notes();
        let notes_h = if notes.is_empty() {
            0.0
        } else {
            SECTION + notes.len() as f32 * (line(text::BODY) + 7.0) + SECTION - 7.0
        };
        let mut cy;
        if narrow {
            let tile = (h * 0.26).clamp(96.0, 132.0).min(iw * 0.4);
            self.draw_letter(c, [ix, y + PAD, tile, tile], LETTER * tile / 150.0);
            let nx = ix + tile + 18.0;
            let room = (x + w - PAD - nx).max(0.0);
            let mut rows: Vec<(String, f32, u32)> = vec![
                (acc, ACCURACY, ink::PRIMARY),
                (score, SCORE, ink::SECONDARY),
            ];
            if let Some(pp) = self.pp {
                rows.push((
                    format!("{:.0} pp", pp * count as f64),
                    text::HEADING,
                    PP_INK,
                ));
            }
            let total: f32 =
                rows.iter().map(|r| line(r.1)).sum::<f32>() + 8.0 * (rows.len() - 1) as f32;
            let mut ry = y + PAD + (tile - total) / 2.0;
            for (label, size, col) in &rows {
                let size = Canvas::fit_size(*size, text::BODY, room, label);
                c.text(
                    nx,
                    Canvas::text_y_at(ry, size),
                    size,
                    rgba(*col, 1.0),
                    label,
                );
                ry += line(size) + 8.0;
            }
            cy = y + PAD + tile + SECTION;
        } else {
            let tile_w = iw.min(190.0);
            let tile_h = (h * 0.36).clamp(110.0, 170.0);
            let size = Canvas::fit_size(ACCURACY, text::HEADING, iw, &acc);
            let whole = tile_h + 18.0 + line(size) + 10.0 + line(SCORE) + SECTION + notes_h;
            // In the middle of the card, a little over it.
            let top = y + PAD + ((h - 2.0 * PAD - whole) * 0.4).max(0.0);
            self.draw_letter(
                c,
                [x + (w - tile_w) / 2.0, top, tile_w, tile_h],
                LETTER * tile_h / 150.0,
            );
            cy = top + tile_h + 18.0;
            c.text_centered(
                x + w / 2.0,
                Canvas::text_y_at(cy, size),
                size,
                rgba(ink::PRIMARY, 1.0),
                &acc,
            );
            cy += line(size) + 10.0;
            c.text_centered(
                x + w / 2.0,
                Canvas::text_y_at(cy, SCORE),
                SCORE,
                rgba(ink::SECONDARY, 1.0),
                &score,
            );
            cy += line(SCORE) + SECTION;
        }
        if !notes.is_empty() {
            style::rule(c, ix, cy, iw);
            cy += SECTION;
            for (note, col) in &notes {
                let size = Canvas::fit_size(text::BODY, text::CAPTION, iw, note);
                let note = Canvas::fit(size, iw, note);
                c.text(
                    ix,
                    Canvas::text_y_at(cy, size),
                    size,
                    rgba(*col, 1.0),
                    &note,
                );
                cy += line(text::BODY) + 7.0;
            }
            cy += SECTION - 7.0;
        }
        if !narrow {
            return false;
        }
        style::rule(c, ix, cy, iw);
        cy += SECTION + 4.0;
        cy += self.draw_judgements(c, [ix, cy, iw]);
        // The hands under them where there's room (else they go with the timing's tab).
        if cy + 2.0 * SECTION + self.hands_h() > y + h - PAD {
            return false;
        }
        let gap = ((y + h - PAD - cy - self.hands_h()) / 2.0).min(2.0 * SECTION);
        style::rule(c, ix, cy + gap, iw);
        self.draw_hands(c, [ix, cy + 2.0 * gap, iw]);
        true
    }

    /// The judgements' natural height (`draw_judgements`).
    fn judgements_h(&self) -> f32 {
        let combo = if self.breakdown.is_some() { 9.0 } else { 0.0 };
        line(text::CAPTION) * 2.0
            + 14.0
            + line(COUNT)
            + 10.0
            + 8.0
            + 16.0
            + line(text::BODY)
            + combo
    }

    /// GREAT, OK and MISS side by side, a bar of the three in proportion, and the longest combo
    /// (against the map's when it's known), across `[x, y, w]` from its top.
    fn draw_judgements(&self, c: &mut Canvas, [x, y, w]: [f32; 3]) -> f32 {
        let s = &self.stats;
        caption(c, x, y, tr!("Judgements", "判定", "Попадания"));
        let mut cy = y + line(text::CAPTION) + 10.0;
        let [great, ok, miss] = judgement_names();
        let counts = [
            (great, s.great, GREAT),
            (ok, s.ok, OK),
            (miss, s.miss, MISS),
        ];
        for (k, (name, n, col)) in counts.iter().enumerate() {
            let cx = x + k as f32 * w / 3.0;
            c.text(
                cx,
                Canvas::text_y_at(cy, text::CAPTION),
                text::CAPTION,
                rgba(*col, 1.0),
                name,
            );
            let vy = cy + line(text::CAPTION) + 4.0;
            c.text(
                cx,
                Canvas::text_y_at(vy, COUNT),
                COUNT,
                rgba(ink::PRIMARY, 1.0),
                &n.to_string(),
            );
        }
        cy += line(text::CAPTION) + 4.0 + line(COUNT) + 10.0;
        let parts = counts.map(|(_, n, col)| (n as f32, col));
        style::ratio_bar(c, [x, cy, w, 8.0], &parts, 1.0);
        cy += 8.0 + 16.0;
        let mid = cy + line(text::BODY) / 2.0;
        caption(
            c,
            x,
            mid - line(text::CAPTION) / 2.0,
            tr!("Max combo", "最大コンボ", "Макс. комбо"),
        );
        let of = self.breakdown.map(|b| b.max_combo);
        let mut right = x + w;
        if let Some(of) = of {
            let tail = format!(" / {of}");
            right -= Canvas::text_width(text::BODY, &tail);
            c.text(
                right,
                Canvas::text_y_mid(mid, text::BODY),
                text::BODY,
                rgba(ink::CAPTION, 1.0),
                &tail,
            );
        }
        c.text_right(
            right,
            Canvas::text_y_mid(mid, text::BODY),
            text::BODY,
            rgba(ink::PRIMARY, 1.0),
            &s.max_combo.to_string(),
        );
        cy += line(text::BODY);
        if let Some(of) = of.filter(|&of| of > 0) {
            meter(
                c,
                [x, cy + 6.0, w, 3.0],
                s.max_combo as f32 / of as f32,
                crate::render::accent(),
            );
            cy += 9.0;
        }
        cy - y
    }

    /// Whether the player hit far enough off on average to be told to move the map's offset.
    fn advice(&self) -> Option<String> {
        let s = &self.stats;
        if s.errors.len() < 20 || s.mean_error().abs() <= 5.0 {
            return None;
        }
        let ms = format!("{:.0}", s.mean_error().abs());
        // As with the global offset: lower it when you hit late.
        let key = if s.mean_error() > 0.0 { "-" } else { "=" };
        Some(if s.mean_error() > 0.0 {
            tr!("{ms} ms late on average: press {key} a few times to adjust this map's offset",
                "平均 {ms} ms 遅れています: {key} を何回か押して譜面のオフセットを調整",
                "в среднем на {ms} мс позже: нажми {key} пару раз, чтобы подстроить оффсет карты"; [] [ms, key])
        } else {
            tr!("{ms} ms early on average: press {key} a few times to adjust this map's offset",
                "平均 {ms} ms 早すぎます: {key} を何回か押して譜面のオフセットを調整",
                "в среднем на {ms} мс раньше: нажми {key} пару раз, чтобы подстроить оффсет карты"; [] [ms, key])
        })
    }

    /// The word on the offset as lines across `w` (the callout's inside), and their height.
    fn advice_lines(&self, w: f32) -> Option<(Vec<String>, f32)> {
        let advice = self.advice()?;
        let lines = Canvas::wrap_words(text::BODY, w - 20.0, &advice);
        let h = lines.len() as f32 * (line(text::BODY) + 5.0) - 5.0 + 16.0;
        Some((lines, h))
    }

    /// The timing's height across `w` without its histogram's bars.
    fn timing_h(&self, w: f32) -> f32 {
        let below = if self.stats.errors.is_empty() {
            line(text::BODY)
        } else {
            4.0 + line(text::CAPTION)
        };
        let advice = self.advice_lines(w).map_or(0.0, |(_, h)| 10.0 + h);
        line(text::CAPTION) + 10.0 + LINE_H + 12.0 + below + advice
    }

    /// The timing across `[x, y, w]`: UR, the mean, drumrolls and big notes on one line, the
    /// hit errors as a histogram `bars` tall with the hit windows on its axis (without the
    /// errors, an old or leaderboard score, the windows on a line), and a word on the offset
    /// when the player hit off on average.
    fn draw_timing(&self, c: &mut Canvas, [x, y, w]: [f32; 3], bars: f32) -> f32 {
        let s = &self.stats;
        caption(c, x, y, tr!("Timing", "タイミング", "Тайминг"));
        let mut cy = y + line(text::CAPTION) + 10.0;
        cells(
            c,
            [x, cy, w],
            &[
                ("UR", self.known(|| format!("{:.1}", s.unstable_rate()))),
                (
                    tr!("Mean", "平均", "Среднее"),
                    self.known(|| format!("{:+.1} ms", s.mean_error())),
                ),
                (
                    tr!("Drumroll", "連打", "Роллы"),
                    self.known(|| s.roll_ticks.to_string()),
                ),
                (
                    tr!("Big x2", "大音符 x2", "Большие x2"),
                    self.known(|| s.strong.to_string()),
                ),
            ],
        );
        cy += LINE_H + 12.0;
        let (great, ok) = (self.windows.great, self.windows.ok);
        if s.errors.is_empty() {
            let mid = cy + line(text::BODY) / 2.0;
            let cw = caption(
                c,
                x,
                mid - line(text::CAPTION) / 2.0,
                tr!("Hit windows", "判定幅", "Окна попадания"),
            );
            let windows = {
                let [g, o, _] = judgement_names();
                format!("{g} ±{great:.0} ms   {o} ±{ok:.0} ms")
            };
            let room = (w - cw - 10.0).max(0.0);
            c.text(
                x + cw + 10.0,
                Canvas::text_y_mid(mid, text::BODY),
                text::BODY,
                rgba(ink::SECONDARY, 1.0),
                &Canvas::fit(text::BODY, room, &windows),
            );
            cy += line(text::BODY);
        } else {
            self.draw_histogram(c, [x, cy, w, bars]);
            cy += bars + 4.0 + line(text::CAPTION);
        }
        if let Some((lines, h)) = self.advice_lines(w) {
            cy += 10.0;
            c.round_rect(
                [x, cy],
                [w, h],
                style::radius::SMALL,
                rgba(0x4fb4ff, 0.12),
                rgba(0x4fb4ff, 0.35),
                style::tone::LINE,
            );
            for (k, l) in lines.iter().enumerate() {
                let ly = cy + 8.0 + k as f32 * (line(text::BODY) + 5.0);
                c.text(
                    x + 10.0,
                    Canvas::text_y_at(ly, text::BODY),
                    text::BODY,
                    rgba(0xbfe3ff, 1.0),
                    l,
                );
            }
            cy += h;
        }
        cy - y
    }

    /// The hit errors as a histogram over `[x, y, w, h]`: early at the left, late at the right,
    /// over the great window's band and the ok window's; a line at none and one at the mean, and
    /// under it the windows' edges marked in ms.
    fn draw_histogram(&self, c: &mut Canvas, [x, y, w, h]: [f32; 4]) {
        let s = &self.stats;
        let (great, ok) = (self.windows.great.max(1.0), self.windows.ok.max(1.0));
        let span = ok.max(great) * 1.1;
        let at = |ms: f64| x + w * ((ms + span) / (2.0 * span)) as f32;
        c.rect(at(-ok), y, at(ok) - at(-ok), h, rgba(OK, 0.06));
        c.rect(at(-great), y, at(great) - at(-great), h, rgba(GREAT, 0.08));
        let bins = (((w / 6.0) as usize).clamp(15, 61)) | 1;
        let bin_ms = 2.0 * span / bins as f64;
        let mut counts = vec![0u32; bins];
        for e in &s.errors {
            let k = ((e + span) / bin_ms).floor().clamp(0.0, (bins - 1) as f64) as usize;
            counts[k] += 1;
        }
        let most = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
        let bw = w / bins as f32;
        for (k, &n) in counts.iter().enumerate() {
            if n == 0 {
                continue;
            }
            let mid_ms = -span + (k as f64 + 0.5) * bin_ms;
            let col = if mid_ms.abs() <= great { GREAT } else { OK };
            let bh = ((h - 2.0) * n as f32 / most).max(1.0);
            c.rect(
                x + k as f32 * bw + 0.5,
                y + h - bh,
                (bw - 1.0).max(1.0),
                bh,
                rgba(col, 0.9),
            );
        }
        c.rect(x, y + h, w, style::tone::LINE, rgba(style::tone::EDGE, 1.0));
        c.rect(at(0.0) - 0.5, y, 1.0, h, rgba(0xffffff, 0.45));
        c.rect(at(s.mean_error()) - 1.0, y, 2.0, h, rgba(0x4fb4ff, 0.9));
        let ty = Canvas::text_y_at(y + h + 4.0, text::CAPTION);
        for ms in [-ok, -great, 0.0, great, ok] {
            let label = if ms.abs() < 0.5 {
                "0".to_string()
            } else if (ms.abs() - ok).abs() < 0.5 {
                format!("{ms:+.0} ms")
            } else {
                format!("{ms:+.0}")
            };
            let lw = Canvas::text_width(text::CAPTION, &label);
            let lx = (at(ms) - lw / 2.0).clamp(x, x + w - lw);
            c.text(lx, ty, text::CAPTION, rgba(ink::CAPTION, 1.0), &label);
        }
    }

    /// The hands' height (`draw_hands`).
    fn hands_h(&self) -> f32 {
        line(text::CAPTION) + 10.0 + 10.0 + 6.0 + line(text::BODY)
    }

    /// The hands across `[x, y, w]`: one bar of the four keys' presses (the left hand's then the
    /// right's, in the notes' colours), each key's count under it, and how often the hands
    /// took turns.
    fn draw_hands(&self, c: &mut Canvas, [x, y, w]: [f32; 3]) -> f32 {
        let s = &self.stats;
        caption(c, x, y, tr!("Hands", "手", "Руки"));
        let alt = match (self.partial, s.alternation_rate()) {
            (false, Some(pct)) => format!("ALT {pct:.0}%"),
            _ => "ALT -".to_string(),
        };
        let mid = y + line(text::CAPTION) / 2.0;
        let mw = 44.0;
        if let (false, Some(pct)) = (self.partial, s.alternation_rate()) {
            meter(
                c,
                [x + w - mw, mid - 2.0, mw, 4.0],
                (pct / 100.0) as f32,
                crate::render::accent(),
            );
        } else {
            meter(c, [x + w - mw, mid - 2.0, mw, 4.0], 0.0, 0);
        }
        c.text_right(
            x + w - mw - 8.0,
            Canvas::text_y_mid(mid, text::BODY),
            text::BODY,
            rgba(ink::SECONDARY, 1.0),
            &alt,
        );
        let by = y + line(text::CAPTION) + 10.0;
        let notes = crate::game::note_colours();
        let keys = s
            .key_presses
            .map(|n| if self.partial { 0.0 } else { n as f32 });
        let (left, right) = (keys[0] + keys[1], keys[2] + keys[3]);
        let lw = if left + right > 0.0 {
            (w - 4.0) * left / (left + right)
        } else {
            (w - 4.0) / 2.0
        };
        style::ratio_bar(
            c,
            [x, by, lw, 10.0],
            &[(keys[0], notes.kat()), (keys[1], notes.don())],
            1.0,
        );
        style::ratio_bar(
            c,
            [x + lw + 4.0, by, w - 4.0 - lw, 10.0],
            &[(keys[2], notes.don()), (keys[3], notes.kat())],
            1.0,
        );
        let ly = Canvas::text_y_at(by + 16.0, text::BODY);
        let label = |name: &str, n: u32| {
            if self.partial {
                format!("{name} -")
            } else {
                format!("{name} {n}")
            }
        };
        let k = s.key_presses;
        let mut lx = x;
        for (name, n, col) in [("LK", k[0], notes.kat()), ("LD", k[1], notes.don())] {
            lx += c.text(lx, ly, text::BODY, rgba(col, 1.0), &label(name, n)) + 12.0;
        }
        let mut rx = x + w;
        for (name, n, col) in [("RK", k[3], notes.kat()), ("RD", k[2], notes.don())] {
            let t = label(name, n);
            rx -= Canvas::text_width(text::BODY, &t);
            c.text(rx, ly, text::BODY, rgba(col, 1.0), &t);
            rx -= 12.0;
        }
        16.0 + line(text::BODY) + by - y
    }

    /// The middle card (wide screens): the judgements, the timing and the hands as sections of one
    /// card, thin lines between them; the histogram takes the room left.
    fn draw_middle(&self, c: &mut Canvas, [x, y, w, h]: [f32; 4]) {
        let (ix, iw) = (x + PAD, w - 2.0 * PAD);
        self.draw_sections(c, [ix, y + PAD, iw, h - 2.0 * PAD], true, true);
    }

    /// The sections in `[x, y, w, h]`: the judgements (`judgements`), the timing and the hands
    /// (`hands`), a line between each two, spread over the room with the histogram as tall as is
    /// left.
    fn draw_sections(&self, c: &mut Canvas, [x, y, w, h]: [f32; 4], judgements: bool, hands: bool) {
        let mut fixed = self.timing_h(w);
        let mut gaps = 0.0;
        if judgements {
            fixed += self.judgements_h();
            gaps += 2.0;
        }
        if hands {
            fixed += self.hands_h();
            gaps += 2.0;
        }
        let free = (h - fixed - gaps * SECTION).max(0.0);
        let bars = if self.stats.errors.is_empty() {
            0.0
        } else {
            free.clamp(36.0, 160.0)
        };
        let gap = if gaps > 0.0 {
            SECTION + ((free - bars).max(0.0) / gaps).min(SECTION)
        } else {
            0.0
        };
        let mut cy = y;
        if judgements {
            cy += self.draw_judgements(c, [x, cy, w]) + gap;
            style::rule(c, x, cy, w);
            cy += gap;
        }
        cy += self.draw_timing(c, [x, cy, w], bars) + gap;
        if hands {
            style::rule(c, x, cy, w);
            cy += gap;
            self.draw_hands(c, [x, cy, w]);
        }
    }

    /// The right column in `rect` (its panel drawn): a row of the tabs `shown` when there's more
    /// than one, the tab picked under it, and the vote pinned at the bottom (unless it's a tab).
    /// `hands`: the timing's tab has the hands too (the left column had no room for them).
    fn draw_right(
        &self,
        c: &mut Canvas,
        [x, y, w, h]: [f32; 4],
        shown: &[Tab],
        count: f32,
        hands: bool,
    ) {
        let phone = crate::mobile::active();
        let tab = self.tab_in(shown);
        let (ix, iw) = (x + PAD, w - 2.0 * PAD);
        let mut top = y + PAD;
        if shown.len() > 1 {
            let band = if phone { PHONE_TABS_H } else { TABS_H };
            let size = if phone { 12.0 } else { 7.0 };
            let tabs: Vec<(&str, bool, Hit)> = shown
                .iter()
                .map(|&t| (t.label(), t == tab, Hit::ResultsTab(t.index())))
                .collect();
            let th = if phone { band } else { 18.0 };
            style::tab_row_in(c, [ix - 10.0, y + 4.0, band], 4.0, size, th, &tabs);
            top = y + 4.0 + band + 6.0;
            style::rule(c, ix, top, iw);
            top += SECTION;
        }
        let vote_h = if self.vote_on.is_some() && !shown.contains(&Tab::Rate) {
            self.vote_h()
        } else {
            0.0
        };
        let body_end = y + h
            - PAD
            - if vote_h > 0.0 {
                vote_h + 2.0 * SECTION
            } else {
                0.0
            };
        let body = [ix, top, iw, (body_end - top).max(0.0)];
        let end = match tab {
            // Under a row of tabs, the tab's name says what it is.
            Tab::Performance => Some(self.draw_performance(c, body, count, shown.len() == 1)),
            Tab::Timing => {
                self.draw_sections(c, body, false, hands);
                None
            }
            Tab::Rate => {
                self.draw_vote(c, body);
                None
            }
        };
        if vote_h > 0.0 {
            // Right under the pp with the card to itself; at the foot under tabs, so switching
            // them doesn't move it.
            let foot = y + h - PAD - vote_h;
            let vy = match end {
                Some(end) if shown.len() == 1 => (end + RULE_AIR + SECTION).min(foot),
                _ => foot,
            };
            style::rule(c, ix, vy - SECTION, iw);
            self.draw_vote(c, [ix, vy, iw, vote_h]);
        }
    }

    /// How tall the vote is pinned under the right column's tab.
    fn vote_h(&self) -> f32 {
        line(text::CAPTION) + 10.0 + 2.0 * VOTE_H + VOTE_GAP
    }

    /// The pp as osu!'s performance breakdown in `[x, y, w, h]`: the pp, how much of an SS's it
    /// is, the difficulty and accuracy parts against an SS's, what a full combo and an SS would
    /// give, and what the play did to the player's online total. `count` (0-1) counts it up.
    fn draw_performance(
        &self,
        c: &mut Canvas,
        [x, y, w, h]: [f32; 4],
        count: f32,
        captioned: bool,
    ) -> f32 {
        let count = f64::from(count);
        let mut cy = y;
        if captioned {
            caption(c, x, y, Tab::Performance.label());
            cy += line(text::CAPTION) + 12.0;
        }
        let quiet = rgba(ink::CAPTION, 1.0);
        let big_pp = |c: &mut Canvas, cy: f32, pp: f64| {
            let bw = c.text(
                x,
                Canvas::text_y_at(cy, PP),
                PP,
                rgba(PP_INK, 1.0),
                &format!("{:.0}", pp * count),
            );
            let unit_y = cy + line(PP) - line(text::HEADING);
            c.text(
                x + bw + 6.0,
                Canvas::text_y_at(unit_y, text::HEADING),
                text::HEADING,
                rgba(PP_INK, 1.0),
                "pp",
            );
        };
        let row = |c: &mut Canvas, cy: f32, name: &str, value: &str, col: u32| {
            let mid = cy + line(text::BODY) / 2.0;
            c.text(
                x,
                Canvas::text_y_mid(mid, text::BODY),
                text::BODY,
                rgba(ink::SECONDARY, 1.0),
                name,
            );
            c.text_right(
                x + w,
                Canvas::text_y_mid(mid, text::BODY),
                text::BODY,
                rgba(col, 1.0),
                value,
            );
        };
        let step = line(text::BODY) + 11.0;
        match self.breakdown {
            Some(b) => {
                big_pp(c, cy, b.pp);
                cy += line(PP) + 6.0;
                let of_ss = if b.if_ss > 0.0 {
                    b.pp / b.if_ss * 100.0
                } else {
                    0.0
                };
                let pct = format!("{of_ss:.0}");
                let of = tr!("{pct}% of an SS", "SSの{pct}%", "{pct}% от SS"; [] [pct]);
                c.text(
                    x,
                    Canvas::text_y_at(cy, text::CAPTION),
                    text::CAPTION,
                    quiet,
                    &of,
                );
                cy += line(text::CAPTION) + 16.0;
                for (name, v, max) in [
                    (
                        tr!("Difficulty", "難易度", "Сложность"),
                        b.difficulty,
                        b.ss_difficulty,
                    ),
                    (
                        tr!("Accuracy", "精度", "Точность"),
                        b.accuracy,
                        b.ss_accuracy,
                    ),
                ] {
                    row(c, cy, name, &format!("{:.0}", v * count), ink::PRIMARY);
                    cy += line(text::BODY) + 6.0;
                    let f = if max > 0.0 {
                        (v / max * count) as f32
                    } else {
                        0.0
                    };
                    meter(c, [x, cy, w, 5.0], f, crate::render::accent());
                    cy += 5.0 + 12.0;
                }
                cy += 2.0;
                let rows = [
                    (
                        tr!("Full combo", "フルコンボ", "Фулл комбо"),
                        format!("{:.0} pp", b.if_fc),
                    ),
                    ("SS", format!("{:.0} pp", b.if_ss)),
                ];
                for (name, value) in rows {
                    row(c, cy, name, &value, ink::PRIMARY);
                    cy += step;
                }
            }
            None => {
                if let Some(pp) = self.pp {
                    big_pp(c, cy, pp);
                    cy += line(PP) + 10.0;
                }
                // With the pp known and nothing more to come, the pp says it all.
                let note = if self.job.is_some() {
                    Some(tr!("working it out...", "計算中...", "считаю..."))
                } else if self.no_pp.is_some() || self.pp.is_none() {
                    Some(self.no_pp.unwrap_or(tr!(
                        "no pp for this play",
                        "このプレイにppはありません",
                        "за эту игру pp нет"
                    )))
                } else {
                    None
                };
                if let Some(note) = note {
                    let note = Canvas::fit(text::BODY, w, note);
                    c.text(
                        x,
                        Canvas::text_y_at(cy, text::BODY),
                        text::BODY,
                        rgba(ink::SECONDARY, 1.0),
                        &note,
                    );
                    cy += line(text::BODY) + 14.0;
                }
                if self.job.is_some() {
                    for k in 0..3 {
                        style::skeleton(
                            c,
                            [x, cy, w * (0.9 - 0.2 * k as f32), line(text::BODY)],
                            2.0,
                        );
                        cy += step;
                    }
                }
            }
        }
        // What it did to the online total (sent plays only).
        let total: Vec<(&str, String, u32)> = match self.total {
            Some(t) => {
                let (change, col) = match t.before.map(|b| t.after - b) {
                    Some(g) if g >= 0.05 => (format!("+{g:.1} pp"), OK),
                    Some(_) if t.settling => ("...".to_string(), ink::CAPTION),
                    Some(_) => (tr!("none", "なし", "нет").to_string(), ink::CAPTION),
                    None => ("-".to_string(), ink::CAPTION),
                };
                vec![
                    (
                        tr!("Total", "合計", "Всего"),
                        format!("{:.0} pp", t.after),
                        ink::PRIMARY,
                    ),
                    (tr!("Change", "変化", "Изменение"), change, col),
                    (
                        tr!("Rank", "順位", "Место"),
                        t.rank.map_or_else(|| "-".into(), |r| format!("#{r}")),
                        ink::SECONDARY,
                    ),
                ]
            }
            None if self.total_due => vec![(
                tr!("Total", "合計", "Всего"),
                "...".to_string(),
                ink::CAPTION,
            )],
            None => Vec::new(),
        };
        // The rows' gap under the last of them, which nothing follows.
        let end = cy - 11.0;
        if total.is_empty() {
            return end.min(y + h);
        }
        // Right under the rows, after a line of its own.
        let ty = end + RULE_AIR + SECTION / 2.0 + 4.0;
        style::rule(c, x, ty - SECTION / 2.0 - 4.0, w);
        for (k, (name, value, col)) in total.iter().enumerate() {
            row(c, ty + SECTION / 2.0 + k as f32 * step, name, value, *col);
        }
        ty + SECTION / 2.0 + (total.len() - 1) as f32 * step + line(text::BODY)
    }

    /// Like and Not for me in `[x, y, w, h]`, under a caption, in the main menu's look: each a row
    /// with a pixel thumb (outlined and white like the menu's notes, its cuff in the answer's
    /// colour) and its name. Under the pointer a row lights up faintly; the answer given gets the
    /// selector over a tint of its colour, its thumb pops and throws pixels out, and the other
    /// answer goes grey.
    fn draw_vote(&self, c: &mut Canvas, [x, y, w, h]: [f32; 4]) {
        use crate::online::MapVote::{Dislike, Like};
        if self.vote_on.is_none() {
            return;
        }
        let a = progress(self.shown + Duration::from_millis(800), 300.0);
        if a <= 0.0 {
            return;
        }
        let phone = crate::mobile::active();
        let start = c.shapes.len();
        caption(
            c,
            x,
            y,
            tr!("Rate this map", "この譜面を評価", "Оценить карту"),
        );
        let top = y + line(text::CAPTION) + 10.0;
        // A phone's are a thumb's `PHONE_BUTTON_H` tall.
        let rh = ((h - (top - y) - VOTE_GAP) / 2.0)
            .clamp(28.0, if phone { PHONE_BUTTON_H } else { VOTE_H });
        let label = if phone { 20.0 } else { 14.0 };
        let since = self.voted_at.map(|v| v.elapsed().as_secs_f32() * 1000.0);
        let rows = [
            (
                Like,
                0x5ee07a,
                tr!("Like", "いいね", "Нравится"),
                "L",
                KeyCode::KeyL,
            ),
            (
                Dislike,
                0xff5a5a,
                tr!("Not for me", "好みじゃない", "Не моё"),
                "N",
                KeyCode::KeyN,
            ),
        ];
        let mut icons = Vec::new();
        for (i, (vote, col, name, key_name, key)) in rows.into_iter().enumerate() {
            let (rx, ry, rw) = (x, top + i as f32 * (rh + VOTE_GAP), w);
            let chosen = self.vote == Some(vote);
            let other = self.vote.is_some() && !chosen;
            let hover = c.hovered(rx, ry, rw, rh);
            // A button as the foot's: the control tone, lighter under the pointer; the chosen
            // one in its own colour.
            let (fill, edge) = style::block_tones(hover, false);
            let (fill, edge) = if chosen {
                (
                    crate::menu::tint(fill, col, 0.16 + 0.05 * style::pulse()),
                    col,
                )
            } else {
                (fill, edge)
            };
            c.round_rect(
                [rx, ry],
                [rw, rh],
                style::radius::CONTROL,
                rgba(fill, 1.0),
                rgba(edge, 1.0),
                style::tone::LINE,
            );
            if chosen {
                style::selector(c, "vote", [rx - 3.0, ry - 3.0, rw + 6.0, rh + 6.0]);
            }
            c.hit(rx, ry, rw, rh, Hit::Key(key));
            // The thumb's pixels at the screen's 480 units' size, a little bigger on a phone.
            let mut unit = if chosen || hover { 1.25 } else { 1.1 };
            if phone {
                unit *= 1.3;
            }
            if chosen && let Some(ms) = since.filter(|ms| *ms < 320.0) {
                unit *= 1.0 + 0.35 * (1.0 - ms / 320.0).powi(2);
            }
            let look = if other { Look::Grey } else { Look::Colour(col) };
            let (ix, iy) = (rx + if phone { 36.0 } else { 24.0 }, ry + rh / 2.0);
            icons.push((ix, iy, unit, vote == Dislike, look, chosen.then_some(col)));
            let text_col = if other {
                0x5a5a6a
            } else if chosen || hover {
                0xffffff
            } else {
                0xc8c8d8
            };
            let tx = rx + if phone { 76.0 } else { 50.0 };
            let room = rw - (tx - rx) - 28.0;
            c.text(
                tx,
                Canvas::text_y_mid(ry + rh / 2.0, label),
                label,
                rgba(text_col, 1.0),
                &Canvas::fit(label, room, name),
            );
            if !phone {
                c.text_right(
                    rx + rw - 10.0,
                    Canvas::text_y_mid(ry + rh / 2.0, text::BODY),
                    text::BODY,
                    rgba(ink::CAPTION, 1.0),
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

    /// The row of buttons along `[x, y, w, h]` as song select's lane of actions: the way back at
    /// the left, the main action at the right where Play is (Retry; Next map in Journey; Watch
    /// replay for a leaderboard score), the others between. On a crowded row the words give way
    /// to the keys; on a phone there are no keys to name.
    fn draw_foot(&self, c: &mut Canvas, [x, y, w, h]: [f32; 4], phone: bool) {
        let mid = y + h / 2.0;
        let size = if phone { 14.0 } else { text::BODY };
        let key = |k: &'static str| (!phone).then_some(k);
        let enter = Hit::Key(KeyCode::Enter);
        let main = if self.opened.is_some() {
            self.replay.is_some().then(|| {
                (
                    tr!("Watch replay", "リプレイを見る", "Смотреть повтор"),
                    enter,
                )
            })
        } else if self.journey {
            Some((
                tr!("Next map", "次の譜面", "Следующая карта"),
                Hit::JourneyNext,
            ))
        } else if self.gone {
            None
        } else {
            Some((tr!("Retry", "リトライ", "Заново"), enter))
        };
        let back = if self.opened.is_some() {
            tr!("Back", "戻る", "Назад")
        } else if self.journey {
            tr!("Journey", "ジャーニー", "Journey")
        } else {
            tr!("Song select", "選曲", "Выбор песни")
        };
        let mut others: Vec<(&'static style::Icon, &str, &'static str, Hit)> = Vec::new();
        if self.journey && self.journey_save {
            others.push((
                crate::menu::Item::Download.icon_art(),
                tr!("Save", "保存", "Сохранить"),
                "S",
                Hit::JourneySave,
            ));
        }
        if self.replay.is_some() {
            if self.opened.is_none() {
                others.push((
                    &style::REPLAY,
                    tr!("Watch replay", "リプレイを見る", "Смотреть повтор"),
                    "R",
                    Hit::Key(KeyCode::KeyR),
                ));
            }
            others.push((
                &style::FILM,
                tr!("Export video", "動画を書き出す", "Экспорт видео"),
                "V",
                Hit::Key(KeyCode::KeyV),
            ));
        }
        if self.keep_replay {
            others.push((
                crate::menu::Item::Download.icon_art(),
                tr!("Save replay", "リプレイを保存", "Сохранить повтор"),
                "K",
                Hit::Key(KeyCode::KeyK),
            ));
        }
        // From the ends, and (a little more, so each reads as its own) between the buttons in
        // the middle.
        let (gap, between) = (8.0, 14.0);
        let back_w = style::keyed_button_width(back, key("Esc"), size);
        let mut main_w = match main {
            // Wide enough for the label and its key side by side.
            Some((label, _)) => (w * MAIN_SHARE)
                .clamp(
                    if phone { 160.0 } else { 120.0 },
                    if phone { 280.0 } else { 200.0 },
                )
                .max(style::lane_end_button_width(h, label, key("Enter"))),
            None => 0.0,
        };
        let widths = |compact: bool| -> f32 {
            others
                .iter()
                .map(|(_, label, k, _)| match (compact, phone) {
                    (false, _) => style::keyed_button_width(label, key(k), size),
                    (true, false) => style::keyed_button_width(k, None, size),
                    (true, true) => style::keyed_button_width("", None, size),
                })
                .sum::<f32>()
                + between * others.len().saturating_sub(1) as f32
        };
        let room = |main_w: f32| w - back_w - main_w - 4.0 * gap;
        let compact = widths(false) > room(main_w);
        if widths(compact) > room(main_w) && main_w > 0.0 {
            main_w = (w - back_w - widths(compact) - 4.0 * gap).max(MAIN_MIN_W);
        }
        style::keyed_block_button(
            c,
            [x + 6.0, mid],
            &style::BACK,
            back,
            key("Esc"),
            size,
            Hit::Key(KeyCode::Escape),
            h,
        );
        // Between the way back and the main action, in the middle of the room left.
        let span = widths(compact);
        let from = x + back_w + 2.0 * gap;
        let to = x + w - main_w - 2.0 * gap;
        let mut bx = (from + ((to - from) - span) / 2.0).max(from);
        for (icon, label, k, hit) in &others {
            let (label, cap): (&str, Option<&str>) = match (compact, phone) {
                (false, _) => (label, key(k)),
                (true, false) => (k, None),
                (true, true) => ("", None),
            };
            bx += style::keyed_block_button(c, [bx + 6.0, mid], icon, label, cap, size, *hit, h)
                + between;
        }
        if let Some((label, hit)) = main {
            let bar = [x + w - main_w, y, main_w, h];
            style::lane_end_button_keyed(c, "results-main", bar, label, key("Enter"), hit, true);
            if let Some((f, _)) = self.nonstop {
                c.round_rect(
                    [bar[0], bar[1]],
                    [bar[2] * f.clamp(0.0, 1.0), bar[3]],
                    style::radius::CONTROL,
                    rgba(0xffffff, 0.14),
                    rgba(0, 0.0),
                    0.0,
                );
            }
        }
    }
}

/// GREAT, OK and MISS as the results name them.
fn judgement_names() -> [&'static str; 3] {
    [
        tr!("GREAT", "良", "GREAT"),
        tr!("OK", "可", "OK"),
        tr!("MISS", "不可", "MISS"),
    ]
}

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

#[cfg(test)]
mod thumb_tests {
    use super::*;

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
