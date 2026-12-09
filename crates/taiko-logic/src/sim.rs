//! The play: judging, scoring, HP, replays, Defense, and what the mods do to them. The client
//! draws it (`game::field`, `game::hud_draw` there) around this.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::beatmap::{self, Beatmap, Kind, Special};
use crate::calibrate;
use crate::clock::GameClock;
use crate::defense::{Defense, DefenseAct, DefenseItem, TOWER_BARS, TeamState};
use crate::mods::{Mod, Mods, Speed};
use crate::multiverse::{self, Universe};
use crate::scores::{CLOCK_SAMPLE_MS, Timeline};
use crate::shapeshift;

/// The song a play keeps time to: how long it is and how fast it was made to play. The client's
/// `audio::Track` is one; the sound it's handed to (`Audio::play`) takes it back as its own.
pub trait Song: Send + Sync {
    /// Its length in frames at the output's rate.
    fn frames(&self) -> usize;
    /// The rate it was made to play at (1.0 = the map's own speed).
    fn rate(&self) -> f64;
    /// Itself, for the sound to find its own kind of song in.
    fn into_any(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync>;
}

/// A song with no sound: what a play keeps time to where nothing is heard (tools, tests).
pub struct Silence;

impl Song for Silence {
    fn frames(&self) -> usize {
        0
    }

    fn rate(&self) -> f64 {
        1.0
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}

/// The sounds a play makes: the drum's, a broken combo, Overtime's scream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Don,
    Kat,
    BigDon,
    BigKat,
    /// A combo of 20 or more broken by a miss.
    ComboBreak,
    /// Overtime's jumpscare.
    Scream,
}

/// What the play needs from the sound: its song played from a point, paused and moved, how far it
/// has got, and hitsounds now or at a point of the song. The client's `audio::Engine` is one; a
/// play without sound (a replay worked out for its results) has none.
pub trait Audio {
    /// The output's sample rate.
    fn rate(&self) -> u32;
    fn play(&self, track: Arc<dyn Song>, start_ms: f64);
    fn seek(&self, ms: f64);
    fn set_paused(&self, paused: bool);
    fn sfx_at(&self, s: Sound, volume: f32);
    fn sfx_at_song(&self, s: Sound, volume: f32, song_ms: f64);
    /// The output latency (ms) the clock goes by, and what the stream reports.
    fn latencies_ms(&self) -> (f64, f64);
    /// Where the song has got at `now`, ms.
    fn position_ms(&self, now: Instant) -> Option<f64>;
}

mod branches;
mod control;
pub use branches::BranchNow;
mod rails;
mod read;
mod setup;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;

pub use self::{rails::*, setup::*};
/// Centre of the hit target: x = 160 of osu!'s 480-tall gamefield, as in stable and lazer.
pub const HIT_X: f32 = 160.0;
/// Centre of the lane: where osu! stable has it, a little above the middle of the screen.
pub const LANE_Y: f32 = 196.0;
pub const LANE_H: f32 = 118.0;
pub const NOTE_R: f32 = 31.0;
pub const BIG_R: f32 = 46.0;
/// Second key of a big note must land within this window of the first (ms). The client's menu
/// takes both rims as one hit by the same rule.
pub const STRONG_WINDOW: f64 = 30.0;
/// The combo break plays a little louder than a hitsound (about +1.6 dB): noticeable over the
/// music without being jarring.
pub(crate) const COMBO_BREAK_GAIN: f32 = 1.2;

pub const DON: u32 = 0xEB452C;
pub const KAT: u32 = 0x438EAD;

pub const PAUSE_ITEMS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Judge {
    Great,
    Ok,
    Miss,
}

impl Judge {
    #[inline]
    pub fn color(self) -> u32 {
        match self {
            Judge::Great => 0xFFD34D,
            Judge::Ok => 0x86E05A,
            Judge::Miss => 0xFF4B4B,
        }
    }
    #[inline]
    pub fn label(self) -> &'static str {
        match self {
            Judge::Great => "GREAT",
            Judge::Ok => "OK",
            Judge::Miss => "MISS",
        }
    }
}

#[derive(Default, Clone)]
pub struct NoteState {
    judged: Option<Judge>,
    judged_at: f64,
    hits: u32,
    finished: bool,
    last_was_kat: Option<bool>,
    ticks: Vec<bool>,
}

#[derive(Clone, Default)]
pub struct Stats {
    pub great: u32,
    pub ok: u32,
    pub miss: u32,
    pub combo: u32,
    pub max_combo: u32,
    pub score: u64,
    pub roll_ticks: u32,
    pub swells: u32,
    pub strong: u32,
    /// TJA ADLibs hit.
    pub adlib: u32,
    /// TJA bombs hit, and fuse balloons let blow up.
    pub bombs: u32,
    pub errors: Vec<f64>,
    /// Audio offset in effect when each error was measured, so suggestions stay right after the
    /// offset changes mid-song.
    pub error_offsets: Vec<f64>,
    /// Drum key presses during the play: `[LK, LD, RD, RK]` (keys 0..=3).
    pub key_presses: [u32; 4],
    /// Consecutive drum press pairs that switched hand (left <-> right).
    pub alternations: u32,
    /// Hand of the previous drum press (`Some(true)` = left, `Some(false)` = right).
    pub last_press_left: Option<bool>,
}

impl Stats {
    #[inline]
    pub fn record_press(&mut self, key: usize) {
        if key >= 4 {
            return;
        }
        self.key_presses[key] += 1;
        let left = key < 2;
        if let Some(prev_left) = self.last_press_left
            && prev_left != left
        {
            self.alternations += 1;
        }
        self.last_press_left = Some(left);
    }

    #[inline]
    pub fn total_presses(&self) -> u32 {
        self.key_presses.iter().sum()
    }

    /// Percentage (`0.0..=100.0`) of consecutive drum presses that alternated hand (left <-> right).
    /// `None` when fewer than 2 presses were recorded.
    #[inline]
    pub fn alternation_rate(&self) -> Option<f64> {
        let total = self.total_presses();
        if total < 2 {
            return None;
        }
        Some((self.alternations as f64 / (total - 1) as f64 * 100.0).clamp(0.0, 100.0))
    }

    #[inline]
    pub fn accuracy(&self) -> f64 {
        let n = self.great + self.ok + self.miss;
        if n == 0 {
            1.0
        } else {
            (self.great as f64 + 0.5 * self.ok as f64) / n as f64
        }
    }
    pub fn mean_error(&self) -> f64 {
        if self.errors.is_empty() {
            0.0
        } else {
            self.errors.iter().sum::<f64>() / self.errors.len() as f64
        }
    }
    /// osu!'s unstable rate: 10x the standard deviation of hit errors.
    #[inline]
    pub fn unstable_rate(&self) -> f64 {
        if self.errors.len() < 2 {
            return 0.0;
        }
        let mean = self.mean_error();
        let var =
            self.errors.iter().map(|e| (e - mean).powi(2)).sum::<f64>() / self.errors.len() as f64;
        var.sqrt() * 10.0
    }
}

impl Drop for Game {
    /// The audio log's line for a play, however it ended: the offset it really wanted, overall and
    /// by thirds of the hits (a clock drifting mid-song shows as thirds that differ).
    fn drop(&mut self) {
        let s = &self.stats;
        let Some(log) = self.log else {
            return;
        };
        if self.replay.is_some() || s.errors.len() < 30 {
            return;
        }
        // An error e under offset o would have been e + o under no offset at all.
        let wanted: Vec<f64> = s
            .errors
            .iter()
            .zip(&s.error_offsets)
            .map(|(e, o)| e + o)
            .collect();
        let robust = |part: &[f64]| calibrate::estimate(part, 0.0).map_or(f64::NAN, |e| e.error_ms);
        let third = |k: usize| robust(&wanted[k * wanted.len() / 3..(k + 1) * wanted.len() / 3]);
        let (sum, frames, most) = self.clock_vs_audio;
        log(&format!(
            "end {} - {} [{}] hits={} mean_error={:.1} wanted={:.1} thirds={:.1}/{:.1}/{:.1} ur={:.0} played_s={:.0} clock_vs_audio={:.3}/{:.1}",
            self.map.meta.artist,
            self.map.meta.title,
            self.map.meta.version,
            wanted.len(),
            s.mean_error(),
            robust(&wanted),
            third(0),
            third(1),
            third(2),
            s.unstable_rate(),
            self.played_ms / 1000.0,
            sum / frames.max(1) as f64,
            most,
        ));
    }
}

#[derive(Clone, Copy)]
pub struct Windows {
    pub great: f64,
    pub ok: f64,
    pub miss: f64,
}

/// A TJA chart's great/ok/miss windows in ms on Hard, Oni and Ura Oni (OpenTaiko's timing zones).
const ARCADE_NARROW: [f64; 3] = [25.0, 75.0, 108.0];
/// The same on Easy and Normal.
const ARCADE_WIDE: [f64; 3] = [42.0, 108.0, 125.0];

/// How wide the hit windows are made from the OD.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowRule {
    /// osu!'s: whole ms less a half (`beatmap::judged_window_ms`).
    #[default]
    Osu,
    /// Replays from before it (version 4 and below): the OD's widths as they come.
    Exact,
}

impl Windows {
    /// The windows plays are judged with.
    #[inline]
    pub fn new(od: f64) -> Windows {
        Windows::with_rule(od, WindowRule::Osu)
    }

    pub fn with_rule(od: f64, rule: WindowRule) -> Windows {
        let width = match rule {
            WindowRule::Osu => beatmap::judged_window_ms,
            WindowRule::Exact => beatmap::window_ms,
        };
        Windows {
            great: width(od, 50.0, 35.0, 20.0),
            ok: width(od, 120.0, 80.0, 50.0),
            miss: width(od, 135.0, 95.0, 70.0),
        }
    }

    /// The windows `map` is judged with under `mods` (`od_override` for OD Override): from its
    /// OD as `rule` makes them, or a TJA chart's arcade windows.
    pub fn for_map(
        meta: &beatmap::Meta,
        mods: Mods,
        od_override: f64,
        rule: WindowRule,
    ) -> Windows {
        match meta.windows {
            beatmap::WindowSource::Od => {
                Windows::with_rule(mods.od_with(meta.od, od_override), rule)
            }
            beatmap::WindowSource::Arcade { narrow } => {
                Windows::arcade(narrow, mods.od_with(5.0, od_override))
            }
        }
    }

    /// A TJA chart's windows, as OpenTaiko has them: great/ok/miss ±25/75/108 ms on Hard and up,
    /// ±42/108/125 on Easy and Normal. `od` is what the mods make of OD 5, and all three scale by
    /// what it does to osu!'s great window there (HR ×0.83, EZ ×1.21), so their ratios stay.
    /// OpenTaiko judges whole ms with the bounds in, so a window is its width and half a ms,
    /// compared with <=, as `judged_window_ms` does it for osu!.
    pub fn arcade(narrow: bool, od: f64) -> Windows {
        let [great, ok, miss] = if narrow { ARCADE_NARROW } else { ARCADE_WIDE };
        let scale = beatmap::great_ms(od) / beatmap::great_ms(5.0);
        let width = |w: f64| w * scale + 0.5;
        Windows {
            great: width(great),
            ok: width(ok),
            miss: width(miss),
        }
    }

    /// As wide as they are in real time at `rate`: they're timed in the song.
    pub fn at_rate(self, rate: f64) -> Windows {
        let rate = rate.max(0.01);
        Windows {
            great: self.great / rate,
            ok: self.ok / rate,
            miss: self.miss / rate,
        }
    }
}

/// Live offset suggestion during play.
pub struct OffsetHint {
    pub estimate: calibrate::Estimate,
    /// Hits wanted for the target confidence at the current UR.
    pub needed: usize,
    /// Whether the average error is clearly larger than its uncertainty.
    pub significant: bool,
}

/// How presses that don't make a hit are judged (the mash penalty).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mash {
    /// The rule: a press goes to the nearest note (see `judge_nearest`).
    Nearest,
    /// Replays from before it (version 1), judged the way they were played: such presses
    /// leave the note alone (`Ignore`), or always miss the next note (`Strict`, osu!'s).
    Ignore,
    Strict,
}

impl Mash {
    /// A version 1 replay's `anti_mash` setting.
    pub fn legacy(anti_mash: bool) -> Mash {
        if anti_mash {
            Mash::Strict
        } else {
            Mash::Ignore
        }
    }
}

/// How a play's score is worked out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scoring {
    /// Replays from before it (versions 1 and 2): points per hit that grow with the combo, plus
    /// drumrolls and swells, so a play's top score depended on the map.
    Classic,
    /// Replays of versions 3 to 5: like osu!'s ScoreV2, a clean play of any map with no mods is
    /// 1,000,000, and the mods multiply that. 700,000 comes from the hits weighted by the combo
    /// they were made at, 300,000 from accuracy (to the 10th power), each as far as the play has
    /// got. Drumrolls, swells and finishers don't count.
    Standard,
    /// osu!lazer's taiko scoring (TaikoScoreProcessor, MIT): 250,000 from the hits weighted by
    /// the combo after them (`lazer_combo_weight`), 750,000 from accuracy to the power of 3.6,
    /// each as far as the play has got, plus bonus on top: 10 per drumroll tick (160 on a big
    /// drumroll), 350 per finisher hit with both hands, 50 per swell cleared. The mods multiply
    /// the lot. Its HP rules come with it: a swell not cleared drains HP, and a map with no
    /// notes to fill HP can't fail on it.
    Lazer,
    /// Replays of version 6: `Lazer` as the game first had it, where every note judged, an OK
    /// or a miss too, added GREAT's 300 to the combo part, so missing still raised the score.
    /// Kept so those replays play back to the score they were sent with.
    LazerV6,
}

impl Scoring {
    /// osu!lazer's scoring and HP rules, as today or as version 6 had them.
    pub fn lazer(self) -> bool {
        matches!(self, Scoring::Lazer | Scoring::LazerV6)
    }
}

/// What a hit is worth in the combo part of `Scoring::Standard`: later hits in a combo more.
pub(crate) fn combo_weight(combo: u32) -> f64 {
    (combo as f64 + 1.0).sqrt()
}

/// What a hit is worth in the combo part of `Scoring::Lazer`, by the combo after it: log4 of it,
/// within 0.5 and log4(400). Like osu!lazer, a combo of 0 still counts the 0.5 (a miss then adds
/// nothing all the same: its base score is 0).
pub(crate) fn lazer_combo_weight(combo_after: u32) -> f64 {
    let log = if combo_after == 0 {
        f64::NEG_INFINITY
    } else {
        (combo_after as f64).ln() / 4f64.ln()
    };
    log.max(0.5).min(400f64.ln() / 4f64.ln())
}

/// `Scoring::Lazer`'s bonus points (osu!lazer's SmallBonus 10 and LargeBonus 50, finishers ×7
/// and big drumroll ticks' extra ×3).
pub(crate) const LAZER_ROLL_TICK: f64 = 10.0;
pub(crate) const LAZER_BIG_ROLL_TICK: f64 = 10.0 + 50.0 * 3.0;
pub(crate) const LAZER_STRONG: f64 = 50.0 * 7.0;
pub(crate) const LAZER_SWELL: f64 = 50.0;
/// osu!lazer's TaikoSwellJudgement: a swell not cleared takes this many `hp_miss` off.
const LAZER_SWELL_MISS_HP: f64 = 0.65;

pub(crate) struct StrongPending {
    pub(crate) note: usize,
    pub(crate) kat: bool,
    pub(crate) key: usize,
    pub(crate) at: f64,
}

pub struct NoteBlock {
    pub range: std::ops::Range<usize>,
    pub min_velocity: f64,
    pub last_end: f64,
    pub regular: bool,
}

impl NoteBlock {
    pub fn index(notes: &[beatmap::Note]) -> Vec<Self> {
        notes
            .chunks(128)
            .enumerate()
            .map(|(i, notes)| Self {
                range: i * 128..i * 128 + notes.len(),
                min_velocity: notes
                    .iter()
                    .map(|n| n.velocity.abs())
                    .fold(f64::INFINITY, f64::min)
                    .max(1e-6),
                last_end: notes
                    .iter()
                    .map(|n| n.end_time)
                    .fold(f64::NEG_INFINITY, f64::max),
                regular: notes.iter().all(|n| {
                    matches!(n.kind, Kind::Don | Kind::Kat)
                        && n.fake_len == 0.0
                        && n.velocity.is_finite()
                        && n.velocity > 0.0
                        && n.end_time.is_finite()
                }),
            })
            .collect()
    }
}

/// The player's settings a play is made with (`Game::with_settings`), from the client's
/// config: the crate keeps no process-wide settings.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub shapeshift: shapeshift::Config,
    pub tact: crate::tact::Step,
    pub od_override: f64,
    /// Where the play's diagnostic line goes at its end (the client's audio log); None: it
    /// isn't even written.
    pub log: Option<fn(&str)>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            shapeshift: shapeshift::Config::default(),
            tact: crate::tact::step(crate::tact::DEFAULT),
            od_override: crate::od_override::DEFAULT,
            log: None,
        }
    }
}

/// Timeline ms are kept to the µs: more digits would only make the replay bigger. Presses keep
/// every digit, as playback needs them.
fn to_micros(ms: f64) -> f64 {
    (ms * 1e3).round() / 1e3
}

struct TimelineLog {
    origin: Instant,
    /// None: sample on the next frame played.
    sampled: Option<Instant>,
    /// When the pause going on began (monotonic ms).
    paused: Option<f64>,
    timeline: Timeline,
}

impl TimelineLog {
    fn new() -> TimelineLog {
        TimelineLog {
            origin: Instant::now(),
            sampled: None,
            paused: None,
            timeline: Timeline::default(),
        }
    }

    fn ms(&self, at: Instant) -> f64 {
        to_micros(at.saturating_duration_since(self.origin).as_secs_f64() * 1e3)
    }

    fn sample(&mut self, at: Instant, map_time: f64) {
        let ms = self.ms(at);
        self.timeline.clock.push((ms, to_micros(map_time)));
        self.sampled = Some(at);
    }
}

#[derive(Clone, Copy)]
pub struct EventHealthRules {
    pub respawn_hp: f64,
    pub regen_scale: f64,
    pub miss_scale: f64,
    pub combo_step: u32,
    /// Real milliseconds after a life is lost in which nothing costs HP.
    pub grace_ms: f64,
}

#[derive(Clone, Copy)]
pub struct EventHealth {
    rules: EventHealthRules,
    pub lives: u8,
    pub losses: u8,
    pub streak_hits: u32,
    /// What the misses cost, as a fraction of full HP; none during a grace.
    pub miss_damage: f64,
    /// Map time the grace after the last life lost runs to.
    grace_until: f64,
}

impl EventHealth {
    pub fn combo_step(self) -> u32 {
        self.rules.combo_step
    }
}

pub struct Game {
    /// Random's configured colouring, kept with the replay so it plays back the same;
    /// 0 is the one per map from before seeds.
    seed: u64,
    /// Which notes Half took off.
    half: crate::mods::HalfRule,
    map: Beatmap,
    clock: GameClock,
    state: Vec<NoteState>,
    cursor: usize,
    /// `expire` has looked at every note before this one: those still in play (a long roll
    /// holding the cursor back, a note in its hit window) are in `expire_open`, in order.
    expire_scan: usize,
    expire_open: Vec<usize>,
    stats: Stats,
    windows: Windows,
    /// Gameplay time (ms) of the current frame.
    time: f64,
    /// Map time play starts at (before the first note, or the lead-in).
    start: f64,
    end_time: f64,
    track_ms: f64,
    /// The song as it plays (the results screen plays it on).
    track: Arc<dyn Song>,
    /// The player asked for the results as soon as the last note was judged.
    outro_skipped: bool,
    first_note: f64,
    /// Game time of the last press per key: left rim, left centre, right centre, right rim.
    presses: [f64; 4],
    last_judge: Option<(Judge, f64)>,
    recent_errors: VecDeque<(f64, f64, Judge)>,
    strong: Option<StrongPending>,
    /// The beat length covering the most map time: what pop-up fake sliders fade in by.
    main_beat: f64,
    /// The client gimmick of a `.tko` map: visual motion only, never read by judging.
    tko: Option<crate::tko::runtime::Runtime>,
    /// Raw audio position seen by the last update, for diagnostics.
    last_audio_ms: Option<f64>,
    /// Over the frames with an audio position: how far the clock was from it (sum, frames, most
    /// either way).
    clock_vs_audio: (f64, u64, f64),
    raw_time: f64,
    /// How autoplay hits (Settings → Gameplay), and the keys that gives each note (by note index,
    /// empty for all but dons and kats), worked out once for those settings.
    autoplay_style: crate::autoplay::Settings,
    auto_plan: Option<(crate::autoplay::Settings, Vec<Vec<usize>>)>,
    /// Autoplay sounds already handed to the audio engine ahead of their hit: (note, key slot or
    /// roll tick). The hit itself then stays quiet.
    auto_sched: BTreeSet<(usize, usize)>,
    /// Pause menu cursor while paused.
    paused: Option<usize>,
    paused_at: Instant,
    /// Counting down to unpause: (started, ends). The menu is hidden meanwhile.
    resuming: Option<(Instant, Instant)>,
    /// Real milliseconds spent playing (not paused, nor counting down to resume, nor failed),
    /// for the profile's play time; and the frame they were last counted at.
    played_ms: f64,
    played_at: Option<Instant>,
    /// The map time of the frame before this one: a frame only lets notes go up to there (see
    /// `update`).
    last_frame_time: f64,
    /// The scroll speed setting this play is at: fixed when it starts (it counts for pp), and
    /// a replay's own.
    scroll_speed: f64,
    /// Calibration: play no hitsounds on presses.
    mute_hits: bool,
    /// How presses that don't make a hit are judged.
    mash: Mash,
    scoring: Scoring,
    /// Standard scoring: the combo points a clean play of the part played gives, and how many
    /// notes it has. Worked out at the first hit (after the part skipped is known).
    score_basis: Option<(f64, u32)>,
    /// Standard and lazer scoring: the combo points made so far.
    combo_points: f64,
    /// Lazer scoring: the bonus points made so far (drumrolls, finishers, swells).
    bonus_points: f64,
    /// Presses let off as extra hits since a note was last judged (`judge_nearest`).
    extra_taps: u32,
    /// Record presses (map time judged at, key) for a replay.
    record: bool,
    /// Also keep `inputs` without saving a replay (a solo play streamed to watching friends).
    log_inputs: bool,
    /// A replay stopped where it is, with no pause menu (`toggle_held`).
    held: bool,
    inputs: Vec<(f64, u8)>,
    /// Some while recording (`set_record`).
    timeline: Option<TimelineLog>,
    /// Playing a replay back: its presses and the next one due; and whose it is.
    replay: Option<(Vec<(f64, u8)>, usize)>,
    replay_of: Option<String>,
    /// The pp counter: works out the play's pp so far (`pp::Live`), and its latest answer.
    live_pp: Option<crate::pp::Live>,
    live_pp_value: Option<f64>,
    /// When set, every hitsound played is logged (map time, sound, volume), e.g. for video audio.
    sfx_log: Option<Vec<(f64, Sound, f32)>>,
    /// A miss broke a combo of 20 or more at this map time: the combo break sound is due.
    combo_break: Option<f64>,
    /// Scale the suggestion to current UR; off = plain average of the last 40 hits.
    ur_scaled_hint: bool,
    /// Offset used for the current frame / last press.
    offset: f64,
    /// The global offset as the player has it, on their scale (`Config::shown_offset`); set by
    /// the app every frame, for the advice to be given in it.
    shown_offset: f64,
    /// The output latency (ms) the play offset was worked out with (`Config::offset_latency_ms`);
    /// set by the app every frame. Autoplay hitsounds go this much later in the song than the
    /// clock's note time, so that they sound with the music as in osu!.
    latency: f64,
    /// Speed modifier: map milliseconds per real millisecond (1.5 = DT). Taken from the track,
    /// which was prepared at this rate. The game clock runs in track time; map time is
    /// `speed.map(track - offset)`, so the offset stays in real milliseconds.
    rate: f64,
    /// Map time ↔ song time: `rate` throughout, or ramping from it (Wind Up / Down).
    speed: Speed,
    /// Defense: our turns at the notes and the team's lives (None: playing alone).
    defense: Option<DefenseRun>,
    mods: Mods,
    score_mult: f64,
    /// HP (0-1), like osu!lazer's taiko: starts empty, hits fill it, misses drain it, and the
    /// play fails if it's under half at the end.
    hp: f64,
    /// HP per GREAT / OK (×3.0 / ×1.1 of this) and per miss (passive HP).
    hp_hit: f64,
    hp_miss: f64,
    /// Active Health mod: HP gained per GREAT (OK is 0.4×) and lost per miss/bomb.
    active_hp_great: f64,
    active_hp_miss: f64,
    event_health: Option<EventHealth>,
    /// Started mid-map (a start point): too few notes to judge HP by, so only SD/PF fail.
    hp_exempt: bool,
    /// The map has notes that fill HP. Lazer scoring: without any, HP can't fail the play.
    hp_objects: bool,
    /// Failed by Sudden Death / Perfect: map time and when (the play ends a moment later).
    failed: Option<(f64, Instant)>,
    /// Seconds the FAILED sign stays before the play ends (shorter when it starts over by itself).
    fail_linger: f64,
    /// Alternate: the hand of the last accepted press (true = left) and when; None while either
    /// hand may hit (after a finisher, a drumroll or a swell, until a press hits a note).
    last_hand: Option<(bool, f64)>,
    /// Party: map time of the last big hit (the lane shakes).
    quake_at: f64,
    /// Cracked: the misses that cracked the lane (map time) and how many notes had been hit
    /// then (it mends over the next 50).
    cracks: Vec<(f64, u32)>,
    /// Crumble: the pieces of the lane hits have knocked out, until they settle back.
    crumbs: Vec<Crumb>,
    /// Panic / Mercy: map times of the latest misses.
    misses: VecDeque<f64>,
    /// Replays: the seek bar's difficulty graph and the map time of every miss, worked out the
    /// first time the bar is drawn.
    replay_timeline: Option<(crate::difficulty::Graph, Vec<f64>)>,
    /// Drop / Barrel Roll: where each kiai starts (map ms) and the beat length there.
    kiai_starts: Vec<(f64, f64)>,
    /// Each note's rhythm: the stream it's part of (see `flows`).
    flows: Vec<u8>,
    /// Overtime: when (map ms) he shows up, and the next one due.
    scares: Vec<f64>,
    next_scare: usize,
    /// Shapeshift: its setup and the shape of each section (index into `SHAPESHIFT`).
    shapeshift: shapeshift::Config,
    /// Tact: how often notes move.
    tact: crate::tact::Step,
    /// The OD OD Override plays at (`Settings::od_override`).
    od_override: f64,
    /// Where the play's diagnostic line goes (`Settings::log`).
    log: Option<fn(&str)>,
    shape_order: Vec<u8>,
    /// Multiverse's universes when the play brought its own (a lobby host's); None: the
    /// player's, as they set them up.
    universes: Option<[Universe; multiverse::COUNT]>,
    /// Multiverse's active playfield count override (2..=8); None uses the client setting.
    universe_count: Option<usize>,
    /// A branching chart's branches as played (see `branches`).
    branches: Option<branches::BranchRun>,
}

/// Overtime: how long (ms) he stays on screen.
pub const SCARE_MS: f64 = 900.0;

/// Multiverse: how many playfields there are.
pub const FIELD_COUNT: usize = 8;
/// Multiverse: where each playfield circles about, all over the screen and over each other: the
/// left edge (a part of the screen's width), the middle of the lane (virtual units) and how far
/// it leans out of focus (radians).
pub const HOMES: [(f32, f32, f32); FIELD_COUNT] = [
    (0.02, 70.0, -0.04),
    (0.46, 105.0, 0.05),
    (0.18, 150.0, 0.03),
    (0.5, 205.0, -0.05),
    (0.05, 235.0, -0.03),
    (0.34, 285.0, 0.04),
    (0.12, 330.0, 0.035),
    (0.48, 365.0, -0.04),
];
/// Multiverse: how much of the screen's width a playfield spans in focus.
pub const FIELD_W: f32 = 0.78;
/// Multiverse: the playfield that has the focus first (near the middle).
pub const FIRST_FOCUS: usize = 4;

/// Multiverse: how a playfield looks this frame.
#[derive(Clone, Copy, Default)]
pub struct Focus {
    /// How much it has the focus (0-1): brightness, steadiness.
    pub focus: f32,
    /// How much its dons and kats have their colours (0-1): ahead of the focus, so there's time
    /// to look over before it lands.
    pub colour: f32,
    /// How far it has grown to its size in focus (overshooting as it takes it).
    pub grow: f32,
    /// It's next: a flash on each of the two beats before it takes the focus.
    pub call: f32,
    /// How far its burst has spread (0-1), just after it took the focus.
    pub burst: Option<f32>,
    /// How still it is: 0 circling its home, 1 parked where it's played (it parks as it's
    /// called).
    pub settle: f32,
    /// The focus is heading for it (0-1, over the two beats before it takes it): it lights up,
    /// pings, and sparks run to it from the one in focus.
    pub aim: f32,
}

impl Focus {
    /// The one playfield there is without Multiverse.
    pub const FULL: Focus = Focus {
        focus: 1.0,
        colour: 1.0,
        grow: 1.0,
        call: 0.0,
        burst: None,
        settle: 1.0,
        aim: 0.0,
    };
}

/// What bends note positions this frame: drawing only, judging always uses real time.
pub struct Scroll {
    pub t: f64,
    /// Virtual units per (osu!pixel per ms × ms): scroll speed setting × EZ/HR.
    pub speed: f64,
    /// Length of the lane ahead of the hit target.
    pub lane: f64,
    pub mods: Mods,
    /// Pulse, Stutter, Drop, Lag Spike...: how far (ms) far-away notes are shifted in time right
    /// now.
    pub warp: f64,
    /// Speed factor of every note right now (Panic, Mercy).
    pub live: f64,
    /// A .tko map's shared scroll (mania-style SV), how far the game's clock is ahead of the
    /// chart's, and how far it has scrolled by now: notes go by how far the song scrolls before
    /// their hit instead of how long.
    pub shared: Option<(std::sync::Arc<crate::tko::scroll::ScrollTable>, f64, f64)>,
}

impl Scroll {
    /// Speed factor of a note at map time `time` from the scroll mods.
    pub(crate) fn factor(&self, time: f64) -> f64 {
        let mut k = self.live;
        if self.mods.has(Mod::Wave) {
            k *= 1.0 + 0.35 * (std::f64::consts::TAU * time / 4000.0).sin();
        }
        if self.mods.has(Mod::SvChaos) {
            k *= 0.7 + 0.6 * hash01(time);
        }
        k
    }

    /// The smallest factor `factor` can give, to know how far ahead notes may still be on screen.
    #[inline]
    pub fn min_factor(&self) -> f64 {
        let mut k = self.live.min(1.0);
        if self.mods.has(Mod::Wave) {
            k *= 0.65;
        }
        if self.mods.has(Mod::SvChaos) {
            k *= 0.7;
        }
        k
    }

    /// Screen x of something at map time `time` scrolling at `velocity`.
    #[inline]
    pub fn x(&self, time: f64, velocity: f64) -> f32 {
        let ahead = match &self.shared {
            Some((table, shift, now)) => table.x(time - shift) - now,
            None => time - self.t,
        };
        self.x_ahead(time, velocity, ahead)
    }

    /// The same, `timed`: by its own time even under the shared scroll (see
    /// `NoteMotion::timed`).
    #[inline]
    pub fn x_of(&self, time: f64, velocity: f64, timed: bool) -> f32 {
        if timed {
            self.x_ahead(time, velocity, time - self.t)
        } else {
            self.x(time, velocity)
        }
    }

    /// The same as it was at game time `then` (a note waiting to start moving holds that
    /// place); the mods bend it as they do now.
    #[inline]
    pub fn x_as_of(&self, time: f64, velocity: f64, then: f64, timed: bool) -> f32 {
        let ahead = match &self.shared {
            Some((table, shift, _)) if !timed => table.x(time - shift) - table.x(then - shift),
            _ => time - then,
        };
        self.x_ahead(time, velocity, ahead)
    }

    /// Screen x of something at map time `time` scrolling at `velocity` that is `ahead` ms
    /// (as far as the song scrolls) from the drum.
    #[inline]
    fn x_ahead(&self, time: f64, velocity: f64, ahead: f64) -> f32 {
        let v = velocity * self.speed * self.factor(time);
        // Pulse / Stutter shift the time of far notes; near the drum the shift fades out, so
        // a note always reaches it exactly on time.
        let near = (ahead * v / self.lane).clamp(0.0, 1.0);
        let u = (ahead - self.warp * near) * v / self.lane;
        let u = if !(0.0..=1.0).contains(&u) {
            u
        } else if self.mods.has(Mod::Accel) {
            1.6 * u - 0.6 * u * u
        } else if self.mods.has(Mod::Brake) {
            0.4 * u + 0.6 * u * u
        } else {
            u
        };
        HIT_X + (u * self.lane) as f32
    }
}

/// The mods that change how fast notes scroll by themselves (not where they show): the ones
/// `note_speed_factors` works out per note.
pub const SPEED_MODS: [Mod; 14] = [
    Mod::ConstantSpeed,
    Mod::AntiSv,
    Mod::HyperSv,
    Mod::Crescendo,
    Mod::Drop,
    Mod::Gearbox,
    Mod::Roulette,
    Mod::Swing,
    Mod::SnapSpeed,
    Mod::Split,
    Mod::Leapfrog,
    Mod::Even,
    Mod::Wave,
    Mod::SvChaos,
];

/// How many times as fast as the map has it each don and kat scrolls with `mods`, by the note's
/// map time: what `setup::bake_speeds` does to the notes' own velocities, times the speed
/// `Scroll::factor` gives them by time. Lets a pp calculator read a play's SV mods like the
/// scroll speeds of osu!'s HR and EZ.
pub fn note_speed_factors(map: &Beatmap, mods: Mods) -> Vec<(f64, f64)> {
    let mut baked = map.clone();
    setup::bake_speeds(&mut baked, mods);
    let scroll = Scroll {
        t: 0.0,
        speed: 1.0,
        lane: 1.0,
        mods,
        warp: 0.0,
        live: 1.0,
        shared: None,
    };
    map.notes
        .iter()
        .zip(&baked.notes)
        .filter(|(n, _)| matches!(n.kind, Kind::Don | Kind::Kat))
        .map(|(n, b)| {
            (
                n.time,
                b.velocity / n.velocity.max(1e-9) * scroll.factor(n.time),
            )
        })
        .collect()
}

/// 0 below `e0`, 1 above `e1`, smoothly in between.
#[inline]
pub fn smooth(e0: f64, e1: f64, x: f64) -> f64 {
    let x = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The bar map time `t` is in: its barline's index, start and length (the last bar is
/// `fallback` long). None before the first barline.
#[inline]
pub fn bar_at(bars: &[beatmap::Barline], t: f64, fallback: f64) -> Option<(usize, f64, f64)> {
    let i = bars.partition_point(|b| b.time <= t + 1.0).checked_sub(1)?;
    let start = bars[i].time;
    let len = bars
        .get(i + 1)
        .map_or(fallback, |b| b.time - start)
        .max(1.0);
    Some((i, start, len))
}
/// How far ahead of the clock (ms of song) autoplay hands a hitsound to the audio engine, on top
/// of the output latency: an audio buffer and a frame or two.
pub const AUTO_SOUND_LEAD_MS: f64 = 80.0;

/// Defense (a co-op lobby match): the team takes turns at the map's notes, `bars` bars each,
/// and every note one of them lets through costs the team one of its `lives`. What the team
/// does in the match (towers, slows, tag-ins, spotting) comes from the room in the same order
/// for everyone, and picks its notes by map time alone, so every player's game agrees.
pub struct DefenseRun {
    /// The team in turn order: (player id, name).
    pub team: Vec<(u32, String)>,
    /// Which of them we are.
    pub me: usize,
    pub lives: u32,
    pub(crate) bars: u32,
    /// The host's rules (tag-ins each, the shop...).
    pub rules: Defense,
    /// Whose turn each note is (into `team`).
    pub owner: Vec<u8>,
    /// Notes the map itself leaves unhittable (before a NaN slider): nobody's.
    pub map_unhittable: Vec<bool>,
    /// The room's numbers for the team (None until they first come).
    pub state: Option<TeamState>,
    /// Turns someone else took over: (turn, from bar, who).
    pub(crate) tags: Vec<(usize, usize, usize)>,
    pub towers: Vec<Tower>,
    /// Per note: the tower that takes it.
    pub shot: Vec<Option<u8>>,
    /// Map times slows were bought at.
    pub slows: Vec<f64>,
    /// What the team did lately: (map time, who, what).
    pub feed: Vec<(f64, usize, Done)>,
    /// When the team last lost a life (map time).
    pub lost_at: f64,
}

/// Defense: something a player of the team did, for the drawing to put in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    Bought(DefenseItem),
    /// Took over the rest of a turn.
    TaggedIn,
}

/// Defense: a tower on a corner of the maze near the drum (`s` along the lane, in the middle of
/// the turn), shooting down every note of one colour due between `from` and `to`.
pub struct Tower {
    s: f32,
    side: f32,
    who: usize,
    kat: bool,
    from: f64,
    to: f64,
    /// The notes it takes.
    notes: Vec<usize>,
}

/// Defense: where the towers stand: beside the Maze's long straight into the drum (this far
/// out along it), a don tower above the lane and a kat tower below, where the player on turn
/// (zoomed in) sees them shoot.
pub(crate) const DON_TOWER_S: f32 = 250.0;
pub(crate) const KAT_TOWER_S: f32 = 470.0;
pub(crate) const TOWER_SIDE: f32 = LANE_H / 2.0 + 24.0;
/// Defense: a tower starts shooting at the first barline this long after it's bought, so the
/// notes it takes are still out on the lane before it.
pub const TOWER_LEAD_MS: f64 = 1500.0;
/// Defense: a tag-in takes over from the first barline this long after it (if that's still in
/// the turn), so the player before isn't cut off in the middle of a note.
pub(crate) const TAG_LEAD_MS: f64 = 1000.0;

/// Most ticks one roll keeps (`NoteState::ticks`): a tick every 10 ms for an hour.
pub(crate) const MAX_ROLL_TICKS: usize = 360_000;

/// Crumble: a piece of the lane a hit knocked out of line.
#[derive(Clone, Copy, Debug)]
pub struct Crumb {
    /// Map time of the hit.
    at: f64,
    /// How long it stays out (ms).
    life: f64,
    /// 1 for a 1/1 note at 200 combo; smaller for faster rhythms and lower combos.
    size: f32,
    /// Where it starts, as a part of the lane's length, and how long it is (px).
    start: f32,
    len: f32,
    /// Sideways shift at its furthest.
    shift: f32,
}

/// Crumble: pieces only break off this part of the lane (as parts of its length), so notes
/// reach the drum where they're expected.
pub(crate) const CRUMBLE_SPAN: (f32, f32) = (0.25, 0.92);
/// Crumble: the most the knocked-out pieces at one spot add up to sideways.
pub(crate) const CRUMBLE_MAX_SHIFT: f32 = 55.0;
/// Crumble: how hard a hit knocks the lane apart at `combo`: a quarter as hard as at 200 combo
/// to begin with, then on up to 1.4x by 400.
pub(crate) fn crumble_power(combo: u32) -> f32 {
    let c = combo as f32;
    0.25 + 0.75 * (c / 200.0).min(1.0) + 0.4 * ((c - 200.0) / 200.0).clamp(0.0, 1.0)
}

/// How long (ms) Crumble's pieces take to snap back into line after a miss.
pub(crate) const CRUMBLE_MEND_MS: f64 = 250.0;

/// Where things on the lane go this frame: the rail, and how Shatter and Cracked knock pieces
/// of it sideways. `s` is the distance ahead of the hit target.
pub struct LaneGeo {
    pub rail: Option<Rail>,
    pub len: f32,
    /// Shatter: the sideways shift of each quarter of the lane (the first stays put).
    pub shatter: [f32; 4],
    /// Cracked and Crumble: (start, length, sideways shift, seam opacity) of each knocked-out
    /// piece.
    pub cracks: Vec<(f32, f32, f32, f32)>,
}

impl LaneGeo {
    /// Whether the lane is more than one straight rect.
    #[inline]
    pub fn bent(&self) -> bool {
        self.rail.is_some() || self.shatter.iter().any(|&d| d != 0.0) || !self.cracks.is_empty()
    }

    pub(crate) fn shift(&self, s: f32) -> f32 {
        let mut d = 0.0;
        if s > 0.0 {
            d += self.shatter[((s / self.len * 4.0) as usize).min(3)];
        }
        let mut cracks = 0.0;
        for &(a, l, o, _) in &self.cracks {
            if (a..a + l).contains(&s) {
                cracks += o;
            }
        }
        d + cracks.clamp(-CRUMBLE_MAX_SHIFT, CRUMBLE_MAX_SHIFT)
    }

    /// Point and heading `s` along the lane, `side` units off its middle (down on a plain lane).
    #[inline]
    pub fn at(&self, s: f32, side: f32) -> (f32, f32, f32) {
        let side = side + self.shift(s);
        let (x, y, a) = match &self.rail {
            Some(r) => r.at(s),
            None => (HIT_X + s, LANE_Y, 0.0),
        };
        (x + a.sin() * side, y + a.cos() * side, a)
    }
}

/// `a` mixed `t` of the way to `b`.
#[inline]
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |hex: u32, s: u32| ((hex >> s) & 0xff) as f32;
    [16, 8, 0].into_iter().fold(0, |out, s| {
        out | (((ch(a, s) + (ch(b, s) - ch(a, s)) * t).round() as u32) << s)
    })
}

/// Multiverse: where a playfield parks to be played (see `Game::draw_multiverse`): its left edge
/// (a part of the screen's width) and the middle of its lane, fully on screen and clear of the
/// score and HP bar.
#[inline]
pub fn parked(f: usize) -> (f32, f32) {
    (
        HOMES[f].0.min(0.97 - FIELD_W),
        HOMES[f].1.clamp(140.0, 350.0),
    )
}

/// Home orbit anchor `(left_frac, mid_y, lean)` for playfield `f` when `count` fields are active.
/// Matches `HOMES[f]` identically at `count == FIELD_COUNT`.
pub fn home_for(f: usize, count: usize) -> (f32, f32, f32) {
    let count = multiverse::clamp_count(count);
    if count == FIELD_COUNT {
        return HOMES[f];
    }
    let slot = (f * (FIELD_COUNT - 1) + (count - 1) / 2) / (count - 1);
    let y = 140.0 + (350.0 - 140.0) * (f as f32 / (count - 1) as f32);
    (HOMES[slot].0, y, HOMES[slot].2)
}

/// Parked position `(left_frac, y)` for playfield `f` when `count` fields are active.
/// At `count < FIELD_COUNT`, fields spread evenly across `140..=350` so switches span the screen
/// and at least one field is always >= 80 units away vertically.
pub fn parked_for(f: usize, count: usize) -> (f32, f32) {
    let count = multiverse::clamp_count(count);
    if count == FIELD_COUNT {
        return parked(f);
    }
    let (left, mid, _) = home_for(f, count);
    (left.min(0.97 - FIELD_W), mid.clamp(140.0, 350.0))
}

/// Whether Random makes the note at `time` a don.
pub(crate) fn random_don(time: f64, seed: u64) -> bool {
    let salt = if seed == 0 {
        0.0
    } else {
        ((seed % 1_000_003) as f64 + 1.0) * 1.618
    };
    hash01(time + 0.5 + salt) < 0.5
}

/// Audible song position (ms) that `Audio::position_ms` will report on the first callback after
/// starting or seeking to `target`: the mixer writes from `target`, which reaches the speakers
/// `latency` ms later.
fn audio_start_raw(target: f64, audio: Option<&dyn Audio>) -> f64 {
    target - audio.map_or(0.0, |a| a.latencies_ms().0.max(0.0))
}

impl Game {
    #[inline]
    pub fn new(map: Beatmap, track: Arc<dyn Song>, audio: Option<&dyn Audio>) -> Game {
        Game::with_mods(map, track, audio, Mods::NONE)
    }

    /// A play with `mods` (the track is already at their speed, see `audio::change_speed`).
    #[inline]
    pub fn with_mods(
        map: Beatmap,
        track: Arc<dyn Song>,
        audio: Option<&dyn Audio>,
        mods: Mods,
    ) -> Game {
        Game::with_seed(map, track, audio, mods, 0)
    }

    /// The same, with Random colouring the notes by `seed` (see `Game::seed`).
    pub fn with_seed(
        map: Beatmap,
        track: Arc<dyn Song>,
        audio: Option<&dyn Audio>,
        mods: Mods,
        seed: u64,
    ) -> Game {
        Game::with_half(map, track, audio, mods, seed, Default::default())
    }

    /// The same, with Half taking off the notes it did then (a replay's).
    pub fn with_half(
        mut map: Beatmap,
        track: Arc<dyn Song>,
        audio: Option<&dyn Audio>,
        mods: Mods,
        seed: u64,
        half: crate::mods::HalfRule,
    ) -> Game {
        // A gimmick on the map's own clock (a TJA chart's) isn't read OSU_TIMING_MS early.
        let shift = match &map.gimmick {
            Some(g) if g.motion.map_clock => 0.0,
            _ => beatmap::OSU_TIMING_MS,
        };
        if let Some(g) = map.gimmick.clone() {
            g.motion.apply(&mut map, shift);
        }
        apply_to_map(&mut map, mods, seed, half);
        let tko = map.gimmick.clone().map(|g| {
            let beats: Vec<crate::tko::runtime::BeatSection> = map
                .control_points
                .iter()
                .map(|c| crate::tko::runtime::BeatSection {
                    start: c.time,
                    origin: c.beat_origin,
                    length: c.beat_length,
                    kiai: c.kiai,
                })
                .collect();
            crate::tko::runtime::Runtime::with_beats(
                g,
                map.notes.iter().map(|n| crate::tko::runtime::NoteInfo {
                    time: n.time,
                    class: match n.kind {
                        Kind::Don => crate::tko::runtime::NoteClass::Don,
                        Kind::Kat => crate::tko::runtime::NoteClass::Kat,
                        _ => crate::tko::runtime::NoteClass::Long,
                    },
                    big: n.big,
                }),
                shift,
                &beats,
            )
        });
        let first_note = map.notes.first().map(|n| n.time).unwrap_or(0.0);
        let end_time = map.notes.iter().map(|n| n.end_time).fold(0.0, f64::max);
        let start = beatmap::play_start(first_note, map.meta.audio_lead_in);
        let rate = track.rate().clamp(0.25, 4.0);
        let speed = Speed::for_play(mods, rate, first_note, end_time);
        let track_ms = audio
            .map(|a| track.frames() as f64 / a.rate() as f64 * 1000.0)
            .unwrap_or(f64::INFINITY);
        // The pre-roll is in map time; the track plays `rate` map-ms per ms.
        let track_start = speed.track(start);
        if let Some(a) = audio {
            a.play(track.clone(), track_start);
        }
        let clock_start = audio_start_raw(track_start, audio);
        let initial_time = if clock_start == track_start {
            start
        } else {
            speed.map(clock_start)
        };
        let state = map
            .notes
            .iter()
            .map(|n| NoteState {
                // A fake slider has none (taiko_arranger's `drumroll_tick_times`).
                ticks: if n.kind == Kind::Roll && n.tick_spacing > 0.0 && !n.tiny {
                    // Capped at `MAX_ROLL_TICKS`: a tick spacing of next to nothing (a tiny
                    // beat length) mustn't ask for more than can be counted.
                    vec![
                        false;
                        (((n.end_time - n.time) / n.tick_spacing + 0.5).floor() as usize)
                            .min(MAX_ROLL_TICKS)
                            + 1
                    ]
                } else {
                    Vec::new()
                },
                ..Default::default()
            })
            .collect();
        let main_beat = {
            let cps = &map.control_points;
            let mut spans: Vec<(f64, f64)> = Vec::new();
            for (i, cp) in cps.iter().enumerate() {
                let ms = (cps.get(i + 1).map_or(end_time, |n| n.time) - cp.time).max(0.0);
                match spans
                    .iter_mut()
                    .find(|s| (s.0 - cp.beat_length).abs() < 0.01)
                {
                    Some(s) => s.1 += ms,
                    None => spans.push((cp.beat_length, ms)),
                }
            }
            spans
                .into_iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(500.0, |s| s.0)
        };
        // osu!lazer's TaikoHealthProcessor.
        // A branching chart's on the Normal branch, which plays the fewest.
        let hit_count = (map.notes.iter().enumerate())
            .filter(|&(i, n)| {
                n.judged() && map.branching.as_ref().is_none_or(|b| b.plays(i, |_| 0))
            })
            .count();
        let hits = hit_count.max(1) as f64;
        let hp_drain = mods.hp(map.meta.hp);
        let hp_hit = 1.0 / (3.0 * hits * beatmap::difficulty_range(hp_drain, 0.5, 0.75, 0.98));
        let hp_miss = beatmap::difficulty_range(hp_drain, 0.0018, 0.0075, 0.0120);
        let active_hp_great = beatmap::difficulty_range(hp_drain, 0.025, 0.015, 0.008);
        let active_hp_miss = beatmap::difficulty_range(hp_drain, 0.04, 0.08, 0.13);
        let mut kiai_starts = Vec::new();
        let mut was_kiai = false;
        for cp in &map.control_points {
            if cp.kiai && !was_kiai {
                kiai_starts.push((cp.time, cp.beat_length));
            }
            was_kiai = cp.kiai;
        }
        let flows = flows(&map);
        // Overtime: once, plus once more per 75 s of map (at most 4), anywhere from 8 s in to 4 s
        // before the end.
        let scares = if mods.has(Mod::Overtime) {
            let span = (end_time - first_note - 12_000.0).max(0.0);
            let n = (1 + (span / 75_000.0) as usize).min(4);
            let mut at: Vec<f64> = (0..n)
                .map(|k| first_note + 8000.0 + span * hash01(first_note + k as f64 * 13.7 + 0.9))
                .collect();
            at.sort_by(f64::total_cmp);
            at
        } else {
            Vec::new()
        };
        let shapeshift = shapeshift::Config::default();
        let shape_order = shape_order(&map, mods, shapeshift);
        let mut game = Game {
            seed,
            half,
            windows: Windows::for_map(
                &map.meta,
                mods,
                crate::od_override::DEFAULT,
                WindowRule::Osu,
            ),
            map,
            clock: GameClock::new(clock_start, audio.is_some()),
            state,
            cursor: 0,
            expire_scan: 0,
            expire_open: Vec::new(),
            stats: Stats::default(),
            time: initial_time,
            start,
            end_time,
            track_ms,
            track,
            outro_skipped: false,
            first_note,
            presses: [f64::NEG_INFINITY; 4],
            last_judge: None,
            recent_errors: VecDeque::new(),
            strong: None,
            main_beat,
            tko,
            last_audio_ms: None,
            clock_vs_audio: (0.0, 0, 0.0),
            raw_time: clock_start,
            autoplay_style: crate::autoplay::Settings::default(),
            auto_plan: None,
            auto_sched: BTreeSet::new(),
            paused: None,
            paused_at: Instant::now(),
            resuming: None,
            played_ms: 0.0,
            played_at: None,
            last_frame_time: f64::NEG_INFINITY,
            scroll_speed: 1.0,
            mute_hits: false,
            mash: Mash::Nearest,
            scoring: Scoring::Lazer,
            score_basis: None,
            combo_points: 0.0,
            bonus_points: 0.0,
            extra_taps: 0,
            record: false,
            log_inputs: false,
            held: false,
            inputs: Vec::new(),
            timeline: None,
            replay: None,
            replay_of: None,
            live_pp: None,
            live_pp_value: None,
            sfx_log: None,
            combo_break: None,
            ur_scaled_hint: true,
            offset: 0.0,
            shown_offset: 0.0,
            latency: 0.0,
            rate,
            speed,
            mods,
            score_mult: mods.multiplier(),
            hp: if mods.has(Mod::ActiveHealth) {
                1.0
            } else {
                0.0
            },
            hp_hit,
            hp_miss,
            active_hp_great,
            active_hp_miss,
            event_health: None,
            hp_exempt: false,
            hp_objects: hit_count > 0,
            failed: None,
            fail_linger: 1.6,
            last_hand: None,
            quake_at: f64::NEG_INFINITY,
            cracks: Vec::new(),
            crumbs: Vec::new(),
            misses: VecDeque::new(),
            replay_timeline: None,
            kiai_starts,
            flows,
            scares,
            next_scare: 0,
            shapeshift,
            tact: crate::tact::step(crate::tact::DEFAULT),
            od_override: crate::od_override::DEFAULT,
            log: None,
            shape_order,
            universes: None,
            universe_count: None,
            defense: None,
            branches: None,
        };
        game.start_branches();
        game
    }

    /// Plays with the player's own settings: what Shapeshift and Tact play with and the OD
    /// OD Override picks (`Settings`). Right after the play is made, before anything else
    /// changes it.
    pub fn with_settings(mut self, s: &Settings) -> Game {
        self.shapeshift = s.shapeshift;
        self.shape_order = shape_order(&self.map, self.mods, s.shapeshift);
        self.tact = s.tact;
        self.od_override = s.od_override;
        self.log = s.log;
        self.windows = Windows::for_map(&self.map.meta, self.mods, s.od_override, WindowRule::Osu);
        self
    }

    /// Plays with someone else's mod settings (a lobby host's): Multiverse's universes and
    /// Shapeshift's setup, each when given. The player's own config is left alone.
    pub fn use_mod_settings(
        &mut self,
        universes: Option<[Universe; multiverse::COUNT]>,
        shapeshift: Option<shapeshift::Config>,
    ) {
        if universes.is_some() {
            self.universes = universes;
        }
        if let Some(s) = shapeshift {
            self.shapeshift = s;
            self.shape_order = shape_order(&self.map, self.mods, s);
        }
    }

    /// Overrides the active Multiverse playfield count (`2..=8`) for this play.
    pub fn set_universe_count(&mut self, count: Option<usize>) {
        self.universe_count = count.map(multiverse::clamp_count);
    }

    /// Plays this map as one of a Defense team (`team` in turn order, we're `me`): the notes of
    /// the others' turns pass by without taking our presses or counting as our misses, and the
    /// team's lives (the room's), not HP, decide whether it fails.
    pub fn set_defense(&mut self, team: Vec<(u32, String)>, me: usize, rules: Defense) {
        let (lives, bars) = (rules.lives, rules.bars);
        let n = self.map.notes.len();
        let map_unhittable = self.map.notes.iter().map(|n| n.unhittable).collect();
        self.hp_exempt = true;
        self.defense = Some(DefenseRun {
            team,
            me,
            lives,
            bars,
            rules,
            owner: vec![0; n],
            map_unhittable,
            state: None,
            tags: Vec::new(),
            towers: Vec::new(),
            shot: vec![None; n],
            slows: Vec::new(),
            feed: Vec::new(),
            lost_at: f64::NEG_INFINITY,
        });
        self.refresh_defense();
    }

    /// Defense: whose turn bar `bar` is (a tag-in's, or the next in line).
    #[inline]
    pub fn turn_of_bar(&self, bar: usize) -> usize {
        let Some(d) = &self.defense else { return 0 };
        let bars = d.bars.max(1) as usize;
        let turn = bar / bars;
        d.tags
            .iter()
            .find(|&&(t, from, _)| t == turn && bar >= from)
            .map_or(turn % d.team.len().max(1), |t| t.2)
    }

    /// The bar map time `t` is in (0 before the first barline; a note on a barline is the new
    /// bar's).
    #[inline]
    pub fn bar_at(&self, t: f64) -> usize {
        self.map
            .barlines
            .partition_point(|b| b.time <= t + 1.0)
            .saturating_sub(1)
    }

    /// Defense: works out every note's owner again, and which ones take our presses: our own,
    /// unless a tower takes them.
    pub(crate) fn refresh_defense(&mut self) {
        let owners: Vec<u8> = self
            .map
            .notes
            .iter()
            .map(|n| self.turn_of_bar(self.bar_at(n.time)) as u8)
            .collect();
        let Some(d) = &mut self.defense else { return };
        d.owner = owners;
        for (i, n) in self.map.notes.iter_mut().enumerate() {
            if matches!(n.kind, Kind::Don | Kind::Kat) {
                n.unhittable =
                    d.map_unhittable[i] || d.owner[i] as usize != d.me || d.shot[i].is_some();
            }
        }
        self.score_basis = None;
    }

    /// Defense: whether note `i` is ours to hit (always, playing alone).
    #[inline]
    pub(crate) fn mine(&self, i: usize) -> bool {
        self.defense
            .as_ref()
            .is_none_or(|d| d.owner[i] as usize == d.me)
    }

    /// Defense: a tower takes our note `i`, still to be judged: it counts as a GREAT for us.
    pub(crate) fn tower_takes(&self, i: usize) -> bool {
        self.defense
            .as_ref()
            .is_some_and(|d| d.shot[i].is_some() && d.owner[i] as usize == d.me)
            && self.state[i].judged.is_none()
    }

    /// Defense: the room's latest numbers for the team; it fails once its lives are gone.
    pub fn set_team(&mut self, state: TeamState) {
        let Some(d) = &mut self.defense else { return };
        if d.state.is_some_and(|old| state.lives < old.lives) {
            d.lost_at = self.time;
        }
        d.state = Some(state);
        if state.lives == 0 {
            self.fail(self.time);
        }
    }

    /// Defense: the team's lives left.
    #[inline]
    pub fn lives_left(&self) -> Option<u32> {
        self.defense
            .as_ref()
            .map(|d| d.state.map_or(d.lives, |s| s.lives))
    }

    /// Defense: whose turn it is at map time `t` (into the team), and how many bars until ours
    /// next starts (0: it's ours now; past the end of the map, the bars left in it).
    #[inline]
    pub fn defense_turn_at(&self, t: f64) -> Option<(usize, usize)> {
        let d = self.defense.as_ref()?;
        let bar = self.bar_at(t);
        let turn = self.turn_of_bar(bar);
        let reach = 2 * d.bars.max(1) as usize * d.team.len().max(1);
        let wait = (0..reach)
            .find(|&k| self.turn_of_bar(bar + k) == d.me)
            .unwrap_or(reach);
        Some((turn, wait))
    }

    /// Defense: we can take the turn being played at `t` over (it's someone else's, nobody took
    /// it over yet, and it has a barline left to start from).
    #[inline]
    pub fn can_tag_in(&self, t: f64) -> bool {
        let Some(d) = &self.defense else { return false };
        let bars = d.bars.max(1) as usize;
        let (bar, from) = (self.bar_at(t), self.bar_at(t + TAG_LEAD_MS) + 1);
        self.turn_of_bar(bar) != d.me
            && from / bars == bar / bars
            && from < self.map.barlines.len()
            && !d.tags.iter().any(|g| g.0 == bar / bars)
            && self.tag_ins_left() > 0
    }

    /// Defense: the turns we may still take over this map.
    #[inline]
    pub fn tag_ins_left(&self) -> u32 {
        self.defense.as_ref().map_or(0, |d| {
            let used = d.tags.iter().filter(|g| g.2 == d.me).count() as u32;
            d.rules.tag_ins.saturating_sub(used)
        })
    }

    /// Defense: the map time a tower bought at `at` stops shooting at (it starts at the first
    /// barline `TOWER_LEAD_MS` on and runs `TOWER_BARS` bars; infinity when the map runs out).
    pub fn tower_until(&self, at: f64) -> f64 {
        let bars = &self.map.barlines;
        let first = bars.partition_point(|b| b.time < at + TOWER_LEAD_MS);
        bars.get(first + TOWER_BARS)
            .map_or(f64::INFINITY, |b| b.time)
    }

    /// Defense: a tower is up (building or shooting) at map time `t`.
    #[inline]
    pub fn tower_active(&self, t: f64) -> bool {
        self.defense
            .as_ref()
            .is_some_and(|d| d.towers.iter().any(|tw| t < tw.to))
    }

    /// Defense: something player `from` did, from the room (in the order it took them).
    pub fn defense_act(&mut self, from: u32, act: DefenseAct) {
        let Some(who) = self
            .defense
            .as_ref()
            .and_then(|d| d.team.iter().position(|p| p.0 == from))
        else {
            return;
        };
        let bars = self.defense.as_ref().map_or(1, |d| d.bars.max(1) as usize);
        let (at, done) = match act {
            DefenseAct::Buy { item, at, .. } => {
                match item {
                    DefenseItem::Slow => {
                        if let Some(d) = &mut self.defense {
                            d.slows.push(at);
                        }
                    }
                    DefenseItem::DonTower | DefenseItem::KatTower => {
                        let kat = item == DefenseItem::KatTower;
                        // `TOWER_BARS` bars from the first barline after the lead.
                        let bars = &self.map.barlines;
                        let first = bars.partition_point(|b| b.time < at + TOWER_LEAD_MS);
                        let from = bars.get(first).map_or(f64::INFINITY, |b| b.time);
                        let to = self.tower_until(at);
                        let notes = &self.map.notes;
                        let Some(d) = &mut self.defense else { return };
                        let k = d.towers.len() as u8;
                        let mut taken = Vec::new();
                        for (i, n) in notes.iter().enumerate() {
                            let colour = if kat { Kind::Kat } else { Kind::Don };
                            if n.kind == colour
                                && (from..to).contains(&n.time)
                                && !d.map_unhittable[i]
                                && d.shot[i].is_none()
                            {
                                d.shot[i] = Some(k);
                                taken.push(i);
                            }
                        }
                        // Beside the straight into the drum: dons above, kats below.
                        let side = if kat { TOWER_SIDE } else { -TOWER_SIDE };
                        d.towers.push(Tower {
                            s: if kat { KAT_TOWER_S } else { DON_TOWER_S },
                            side,
                            who,
                            kat,
                            from,
                            to,
                            notes: taken,
                        });
                        self.refresh_defense();
                    }
                    DefenseItem::Shield | DefenseItem::Heal => {}
                }
                (at, Done::Bought(item))
            }
            DefenseAct::TagIn { at } => {
                let (bar, from_bar) = (self.bar_at(at), self.bar_at(at + TAG_LEAD_MS) + 1);
                let Some(d) = &mut self.defense else { return };
                let turn = bar / bars;
                let used = d.tags.iter().filter(|g| g.2 == who).count();
                if from_bar / bars != turn
                    || d.tags.iter().any(|g| g.0 == turn)
                    || used >= d.rules.tag_ins as usize
                {
                    return;
                }
                d.tags.push((turn, from_bar, who));
                self.refresh_defense();
                (at, Done::TaggedIn)
            }
        };
        if let Some(d) = &mut self.defense {
            d.feed.push((at, who, done));
            if d.feed.len() > 4 {
                d.feed.remove(0);
            }
        }
    }

    /// Defense: the room's latest numbers for the team (all zero before the first).
    pub fn team_state(&self) -> Option<TeamState> {
        self.defense.as_ref().map(|d| {
            d.state.unwrap_or(TeamState {
                lives: d.lives,
                max: d.lives,
                ..TeamState::default()
            })
        })
    }

    /// Song (track) ms at map ms `m`, before the offset.
    pub fn track_at(&self, m: f64) -> f64 {
        self.speed.track(m)
    }

    /// How map time relates to song time in this play.
    #[inline]
    pub fn speed(&self) -> Speed {
        self.speed
    }

    /// The play failed: Sudden Death / Perfect, or (at the end) HP under half without No Fail.
    pub fn failed(&self) -> bool {
        self.failed.is_some()
            || (!self.mods.has(Mod::NoFail)
                && !self.mods.has(Mod::Autoplay)
                && !self.mods.has(Mod::ActiveHealth)
                && !self.hp_exempt
                && !(self.scoring.lazer() && !self.hp_objects)
                && self.hp < 0.5)
    }

    /// Failed by Sudden Death / Perfect (the play stops early).
    pub fn failed_early(&self) -> bool {
        self.failed.is_some()
    }

    pub(crate) fn add_score(&mut self, base: f64) {
        if self.scoring == Scoring::Classic {
            self.stats.score += (base * self.score_mult) as u64;
        }
    }

    /// Standard and lazer scoring: the combo points a clean play of the part played gives, and
    /// how many notes it has.
    fn score_basis(&mut self) -> (f64, u32) {
        let scoring = self.scoring;
        *self.score_basis.get_or_insert_with(|| {
            // Notes skipped by `skip_to` aren't part of the play.
            let n = self
                .map
                .notes
                .iter()
                .zip(&self.state)
                .filter(|(n, st)| n.judged() && st.judged_at != f64::NEG_INFINITY)
                .count() as u32;
            let max = if scoring.lazer() {
                300.0 * (1..=n).map(lazer_combo_weight).sum::<f64>()
            } else {
                300.0 * (0..n).map(combo_weight).sum::<f64>()
            };
            (max, n)
        })
    }

    /// Lazer scoring after a hit or miss: like osu!lazer's TaikoScoreProcessor, the note adds
    /// its base score (GREAT 300, OK 150, miss 0) times the weight of the combo after it to the
    /// combo part. Version 6 added GREAT's 300 for every note (`Scoring::LazerV6`).
    fn rescore_lazer(&mut self, judge: Judge) {
        let base = match (self.scoring, judge) {
            (Scoring::LazerV6, _) | (_, Judge::Great) => 300.0,
            (_, Judge::Ok) => 150.0,
            (_, Judge::Miss) => 0.0,
        };
        self.combo_points += base * lazer_combo_weight(self.stats.combo);
        self.lazer_total();
    }

    /// Lazer scoring: bonus points (a drumroll tick, a finisher, a swell). Nothing counts after
    /// failing.
    pub(crate) fn add_bonus(&mut self, points: f64) {
        if self.scoring.lazer() && self.failed.is_none() {
            self.bonus_points += points;
            self.lazer_total();
        }
    }

    /// Lazer scoring: the score of the play so far (osu!lazer's TaikoScoreProcessor), rounded
    /// before and after the mods' multiplier as there.
    fn lazer_total(&mut self) {
        let (max_points, notes) = self.score_basis();
        let s = &self.stats;
        let judged = (s.great + s.ok + s.miss).min(notes);
        let combo_progress = if max_points > 0.0 {
            (self.combo_points / max_points).min(1.0)
        } else {
            1.0
        };
        let accuracy_progress = if notes > 0 {
            judged as f64 / notes as f64
        } else {
            1.0
        };
        let total = 250_000.0 * combo_progress
            + 750_000.0 * s.accuracy().powf(3.6) * accuracy_progress
            + self.bonus_points;
        self.stats.score = (total.round() * self.score_mult).round() as u64;
    }

    /// Standard scoring after a hit or miss: the score of the play so far, mods included. `combo`
    /// is the combo the note was judged at.
    pub(crate) fn rescore(&mut self, judge: Judge, combo: u32) {
        let (max_points, notes) = self.score_basis();
        self.combo_points += match judge {
            Judge::Great => 300.0 * combo_weight(combo),
            Judge::Ok => 150.0 * combo_weight(combo),
            Judge::Miss => 0.0,
        };
        let s = &self.stats;
        let judged = (s.great + s.ok + s.miss).min(notes);
        if max_points > 0.0 && notes > 0 {
            let combo_part = 700_000.0 * (self.combo_points / max_points).min(1.0);
            let accuracy_part = 300_000.0 * s.accuracy().powi(10) * judged as f64 / notes as f64;
            self.stats.score = ((combo_part + accuracy_part) * self.score_mult).round() as u64;
        }
    }

    pub fn set_event_health(&mut self, hp: f64, lives: u8, rules: EventHealthRules) {
        self.hp = hp.clamp(0.0, 1.0);
        self.event_health = Some(EventHealth {
            rules,
            lives,
            losses: 0,
            streak_hits: 0,
            miss_damage: 0.0,
            grace_until: f64::NEG_INFINITY,
        });
    }

    /// Real milliseconds left of the grace after a life lost (0 when there is none).
    pub fn event_grace_left_ms(&self) -> f64 {
        self.event_health.map_or(0.0, |event| {
            ((event.grace_until - self.time) / self.speed.rate_at(self.time)).max(0.0)
        })
    }

    pub fn event_health(&self) -> Option<EventHealth> {
        self.event_health
    }

    pub fn take_event_hit(&mut self, hp: f64) {
        if self.event_health.is_some() && self.failed.is_none() {
            self.change_active_health(-hp.clamp(0.0, 1.0), self.time);
        }
    }

    fn change_active_health(&mut self, delta: f64, time: f64) {
        if delta < 0.0
            && self
                .event_health
                .is_some_and(|event| time < event.grace_until)
        {
            return;
        }
        self.hp = (self.hp + delta).clamp(0.0, 1.0);
        if delta >= 0.0 || self.hp > 0.0 {
            return;
        }
        if let Some(event) = &mut self.event_health {
            event.lives = event.lives.saturating_sub(1);
            event.losses += 1;
            if event.lives > 0 {
                self.hp = event.rules.respawn_hp;
                event.grace_until = time + event.rules.grace_ms * self.speed.rate_at(time);
                return;
            }
            self.fail(time);
        } else if !self.hp_exempt && !self.mods.has(Mod::Autoplay) {
            self.fail(time);
        }
    }

    fn active_drain(&self) -> f64 {
        self.active_hp_miss
            * self
                .event_health
                .map_or(1.0, |event| event.rules.miss_scale)
    }

    pub(crate) fn fail(&mut self, t: f64) {
        if self.failed.is_none() {
            self.failed = Some((t, Instant::now()));
        }
    }

    /// Advances the clock. Returns true once the map is over.
    pub fn update(&mut self, now: Instant, audio: Option<&dyn Audio>, offset: f64) -> bool {
        self.offset = offset;
        let playing = self.paused.is_none() && self.resuming.is_none() && self.failed.is_none();
        if let Some(at) = self.played_at.filter(|_| playing) {
            // A long stall (the window dragged, the machine asleep) counts as a second at most.
            self.played_ms += now.saturating_duration_since(at).as_secs_f64().min(1.0) * 1000.0;
        }
        self.played_at = playing.then_some(now);
        if let Some(live) = &mut self.live_pp {
            let st = &self.stats;
            self.live_pp_value = live.update(st.great, st.ok, st.miss, st.max_combo);
        }
        if self.resuming.is_some_and(|(_, end)| now >= end) {
            self.resume(audio);
        }
        if self.paused.is_some() || self.held {
            self.clock.hold(now);
            self.time = self.speed.map(self.raw_time - offset);
            return false;
        }
        let audio_ms = audio.and_then(|a| a.position_ms(now));
        let raw = self.clock.update(now, audio_ms);
        self.last_audio_ms = audio_ms;
        if let Some(a) = audio_ms {
            let off = raw - a;
            self.clock_vs_audio = (
                self.clock_vs_audio.0 + off,
                self.clock_vs_audio.1 + 1,
                self.clock_vs_audio.2.max(off.abs()),
            );
        }
        self.raw_time = raw;
        self.time = self.speed.map(raw - offset);
        // Failed: the lane keeps scrolling under the FAILED sign, but nothing more is judged.
        if let Some((_, at)) = self.failed {
            return now.duration_since(at).as_secs_f64() > self.fail_linger;
        }
        if let Some(log) = &mut self.timeline
            && log.sampled.is_none_or(|at| {
                now.saturating_duration_since(at) >= Duration::from_millis(CLOCK_SAMPLE_MS)
            })
        {
            log.sample(now, self.time);
        }
        self.feed_replay(audio);
        // Up to the frame before only: a press stamped before this frame may still be waiting for
        // the state lock while it's built, and it has to find its note still there. Presses let
        // notes go at their own time (`judge_press`), so they're judged exactly either way.
        let upto = self.last_frame_time.min(self.time);
        self.last_frame_time = self.time;
        self.expire(upto);
        self.pick_branches(upto);
        self.play_combo_break(audio);
        self.play_scares(audio);
        self.outro_skipped
            || self.time > self.end_time + 1500.0
            || (raw > self.track_ms + 500.0
                && self.time >= self.end_time
                && self.cursor >= self.map.notes.len())
    }

    /// Whether every note has been judged, so all that's left is the wait for the results. Not in
    /// a replay, which plays out, or a failed play, which has its own ending.
    pub fn can_skip_outro(&self) -> bool {
        self.cursor >= self.map.notes.len()
            && !self.map.notes.is_empty()
            && self.replay.is_none()
            && self.failed.is_none()
    }

    /// Tests: every note goes by, as if nothing was hit.
    #[cfg(any(test, feature = "testing"))]
    pub fn run_out_of_notes(&mut self) {
        self.expire(self.end_time + 1000.0);
    }

    /// Ends the play on the next update instead of waiting out the last moments of the song; true
    /// when it did.
    pub fn skip_outro(&mut self) -> bool {
        let skipped = self.can_skip_outro();
        self.outro_skipped |= skipped;
        skipped
    }

    /// The keys autoplay hits each note with (`autoplay::note_keys`), worked out again only when
    /// its settings change. Groups and rests are judged against the map's main beat: a gimmick's
    /// 60000 BPM line would make every gap a rest. Unhittable notes aren't played.
    pub(crate) fn auto_keys(&mut self) -> &[Vec<usize>] {
        let style = self.autoplay_style;
        if self.auto_plan.as_ref().is_none_or(|(s, _)| *s != style) {
            // Autoplay lets ADLibs and bombs be.
            let hits: Vec<usize> = (0..self.map.notes.len())
                .filter(|&i| self.map.notes[i].judged())
                .collect();
            let notes: Vec<(f64, bool, bool)> = hits
                .iter()
                .map(|&i| {
                    (
                        self.map.notes[i].time,
                        self.map.notes[i].kind == Kind::Kat,
                        self.map.notes[i].big,
                    )
                })
                .collect();
            let mut plan = vec![Vec::new(); self.map.notes.len()];
            for (&i, mut keys) in
                hits.iter()
                    .zip(crate::autoplay::note_keys(&notes, self.main_beat, style))
            {
                // A Kadon is played as written: a rim, then a centre with the other hand.
                if self.map.notes[i].special == Special::Kadon && keys.len() == 2 {
                    if keys[0] < 2 {
                        keys[0] = 0;
                        keys[1] = 2;
                    } else {
                        keys[0] = 3;
                        keys[1] = 1;
                    }
                }
                plan[i] = keys;
            }
            self.auto_plan = Some((style, plan));
        }
        &self.auto_plan.as_ref().unwrap().1
    }

    /// Autoplay: hits every object exactly on time, with the hands its playstyle says.
    pub fn autoplay(&mut self, audio: Option<&dyn Audio>) {
        let t = self.time;
        let running =
            self.paused.is_none() && self.resuming.is_none() && !self.held && self.failed.is_none();
        if !running {
            self.auto_sched.clear();
            return;
        }
        if let Some(a) = audio.filter(|_| !self.mute_hits) {
            // The hitsound goes into the stream where its note is in the music: that moment is
            // `latency` ahead of what's audible now (and the clock), plus a buffer and a frame.
            let lead = a.latencies_ms().0 + AUTO_SOUND_LEAD_MS;
            for (song_ms, sfx, volume) in self.plan_auto_sounds(lead) {
                a.sfx_at_song(sfx, volume, song_ms);
            }
        }
        for i in self.cursor..self.map.notes.len() {
            let n = &self.map.notes[i];
            if n.time > t {
                break;
            }
            let (time, kind) = (n.time, n.kind);
            let st = &self.state[i];
            match kind {
                Kind::Don | Kind::Kat if st.judged.is_none() && n.judged() => {
                    for (j, key) in self.auto_keys()[i].clone().into_iter().enumerate() {
                        self.auto_hit(key, time, audio, (i, j));
                    }
                }
                // A roll mapped across notes is played as the notes alone (owner, 2026-10-28):
                // a tick press would land in a note's window and hit it early, or miss a kat.
                // A fake slider (written under 0.1 long, any negative) isn't played at all (owner,
                // 2026-10-28).
                Kind::Roll if !st.finished && !n.tiny && !self.roll_over_notes(i) => {
                    let spacing = self.map.notes[i].tick_spacing;
                    let k = ((t - time) / spacing).floor().max(0.0) as usize;
                    if self.state[i].ticks.get(k).is_some_and(|hit| !hit) {
                        let key = crate::autoplay::roll_key(k, self.autoplay_style.left_handed);
                        self.auto_hit(key, time + k as f64 * spacing, audio, (i, k));
                    }
                }
                // One swell at a time (`judge_press` gives the earliest every press), at most every
                // 40 ms: a swell too rapid for that goes unfinished (owner, 2026-10-28). A press
                // that would take a note under it early waits for the note's own hit instead.
                Kind::Swell if !st.finished => {
                    let next_kat = st.last_was_kat != Some(true);
                    if t - self
                        .presses
                        .iter()
                        .cloned()
                        .fold(f64::NEG_INFINITY, f64::max)
                        > 40.0
                        && self.note_under_swell(t, Some(next_kat)).is_none()
                    {
                        self.auto_hit(if next_kat { 0 } else { 1 }, t, audio, (i, usize::MAX));
                    }
                }
                _ => {}
            }
        }
    }

    /// Autoplay sounds to start ahead of their hits: every hit within `lead` ms of song time of
    /// the clock, once, as (song ms to start at, sound, volume). Swell presses are decided on the
    /// fly and aren't planned. Judging is untouched: each hit still lands at its note's time.
    pub fn plan_auto_sounds(&mut self, lead: f64) -> Vec<(f64, Sound, f32)> {
        let mut out = Vec::new();
        let horizon = self.speed.track(self.time) + lead;
        self.auto_sched.retain(|&(i, _)| i >= self.cursor);
        for i in self.cursor..self.map.notes.len() {
            let n = &self.map.notes[i];
            if self.speed.track(n.time) > horizon {
                break;
            }
            let (time, kind, big) = (n.time, n.kind, n.big);
            let st = &self.state[i];
            match kind {
                Kind::Don | Kind::Kat if st.judged.is_none() && n.judged() => {
                    let keys = self.auto_keys()[i].clone();
                    for (j, &key) in keys.iter().enumerate() {
                        if !self.auto_sched.insert((i, j)) {
                            continue;
                        }
                        // The second hand's press of a big note is the finisher (`judge_press`).
                        let finisher = big && j > 0 && (keys[j - 1] < 2) != (key < 2);
                        let sfx = match (kind == Kind::Kat, finisher) {
                            (false, false) => Sound::Don,
                            (false, true) => Sound::BigDon,
                            (true, false) => Sound::Kat,
                            (true, true) => Sound::BigKat,
                        };
                        out.push((
                            self.speed.track(time) + self.offset + self.latency,
                            sfx,
                            self.volume_at(time),
                        ));
                    }
                }
                Kind::Roll if !st.finished && !n.tiny && !self.roll_over_notes(i) => {
                    let spacing = self.map.notes[i].tick_spacing;
                    // Too rapid to queue ticks for; they sound as they are hit.
                    if spacing < 10.0 {
                        continue;
                    }
                    let first = ((self.time - time) / spacing).floor().max(0.0) as usize;
                    for k in first..first + 16 {
                        let at = time + k as f64 * spacing;
                        if self.speed.track(at) > horizon
                            || self.state[i].ticks.get(k).is_none_or(|&hit| hit)
                        {
                            break;
                        }
                        if self.auto_sched.insert((i, k)) {
                            let key = crate::autoplay::roll_key(k, self.autoplay_style.left_handed);
                            let sfx = if key == 0 || key == 3 {
                                Sound::Kat
                            } else {
                                Sound::Don
                            };
                            let song_ms = self.speed.track(at) + self.offset + self.latency;
                            out.push((song_ms, sfx, self.volume_at(at)));
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Forgets the autoplay sounds handed to the audio engine (it drops them when the song moves
    /// or pauses), so that they are planned again.
    pub(crate) fn drop_scheduled(&mut self) {
        self.auto_sched.clear();
    }

    /// Whether roll `i` has a hittable don/kat anywhere in its span.
    pub(crate) fn roll_over_notes(&self, i: usize) -> bool {
        let notes = &self.map.notes;
        let n = &notes[i];
        notes[notes.partition_point(|m| m.time < n.time)..]
            .iter()
            .take_while(|m| m.time <= n.end_time)
            .any(|m| m.judged())
    }

    /// `id`: the note and key slot (or roll tick) this press is, to tell whether its sound went
    /// to the engine ahead of time.
    pub(crate) fn auto_hit(
        &mut self,
        key: usize,
        t: f64,
        audio: Option<&dyn Audio>,
        id: (usize, usize),
    ) {
        if self.record || self.log_inputs {
            self.inputs.push((t, key as u8));
        }
        self.presses[key] = t;
        let sfx = self.judge_press(key, key == 0 || key == 3, t);
        let planned = self.auto_sched.remove(&id);
        if let Some(a) = audio.filter(|_| !planned && !self.mute_hits) {
            a.sfx_at(sfx, self.volume_at(t));
        }
    }

    /// Hitsound volume at map time `t`: the timing point's, like osu!.
    pub(crate) fn volume_at(&self, t: f64) -> f32 {
        beatmap::control_point_at(&self.map.control_points, t).volume
    }

    /// Plays (and logs) the combo break sound when a miss just broke a long combo.
    pub(crate) fn play_combo_break(&mut self, audio: Option<&dyn Audio>) {
        let Some(t) = self.combo_break.take() else {
            return;
        };
        if let Some(log) = &mut self.sfx_log {
            log.push((t, Sound::ComboBreak, COMBO_BREAK_GAIN));
        }
        if let Some(a) = audio.filter(|_| !self.mute_hits) {
            a.sfx_at(Sound::ComboBreak, COMBO_BREAK_GAIN);
        }
    }

    /// Overtime: screams for each scare whose time has come (and logs it).
    pub(crate) fn play_scares(&mut self, audio: Option<&dyn Audio>) {
        while let Some(&at) = self
            .scares
            .get(self.next_scare)
            .filter(|&&at| at <= self.time)
        {
            self.next_scare += 1;
            // One skipped over (a seek) stays quiet.
            if self.time - at > SCARE_MS {
                continue;
            }
            if let Some(log) = &mut self.sfx_log {
                log.push((at, Sound::Scream, 1.0));
            }
            if let Some(a) = audio.filter(|_| !self.mute_hits) {
                a.sfx_at(Sound::Scream, 1.0);
            }
        }
    }

    /// Stops a replay where it is, or sets it going again.
    pub fn toggle_held(&mut self, audio: Option<&dyn Audio>) {
        self.held = !self.held;
        self.drop_scheduled();
        if let Some(a) = audio {
            a.set_paused(self.held);
        }
    }

    /// Whether the music can be swapped for one at another constant speed.
    pub fn has_constant_speed(&self) -> bool {
        self.speed.is_constant()
    }

    /// Plays on from where it is with `track`, made at `rate`. Everything is judged in map time,
    /// so this changes how fast it goes by and nothing else.
    pub fn change_speed(
        &mut self,
        track: Arc<dyn Song>,
        rate: f64,
        audio: Option<&dyn Audio>,
        offset: f64,
    ) {
        self.speed = Speed::constant(rate);
        let target = self.speed.track(self.time) + offset;
        if let Some(a) = audio {
            self.track_ms = track.frames() as f64 / a.rate() as f64 * 1000.0;
            a.play(track.clone(), target);
            a.set_paused(self.held || self.paused.is_some());
        }
        let clock_start = audio_start_raw(target, audio);
        self.drop_scheduled();
        self.track = track;
        self.clock = GameClock::new(clock_start, audio.is_some());
        self.raw_time = clock_start;
    }

    pub fn pause(&mut self, audio: Option<&dyn Audio>) {
        self.drop_scheduled();
        // Pausing again (e.g. losing focus) during the resume countdown shows the menu again.
        self.cancel_resume();
        // The menu's Continue is what sets it going now.
        self.held = false;
        if self.paused.is_none() {
            self.paused = Some(0);
            self.paused_at = Instant::now();
            if let Some(a) = audio {
                a.set_paused(true);
            }
            if let Some(log) = &mut self.timeline {
                log.sample(self.paused_at, self.time);
                log.paused = Some(log.ms(self.paused_at));
            }
        }
    }

    pub fn resume(&mut self, audio: Option<&dyn Audio>) {
        self.drop_scheduled();
        self.resuming = None;
        if self.paused.take().is_none() {
            return;
        }
        if let Some(a) = audio {
            a.set_paused(false);
        }
        if let Some(log) = &mut self.timeline {
            if let Some(from) = log.paused.take() {
                let to = log.ms(Instant::now());
                log.timeline.pauses.push((from, to));
            }
            log.sampled = None;
        }
    }

    /// Leaves the pause menu: unpauses after `delay` (a countdown over the frozen playfield), or
    /// at once with no delay.
    pub fn resume_after(&mut self, delay: std::time::Duration, audio: Option<&dyn Audio>) {
        if delay.is_zero() {
            self.resume(audio);
        } else if self.paused.is_some() {
            let now = Instant::now();
            self.resuming = Some((now, now + delay));
        }
    }

    /// Back to the pause menu from the resume countdown.
    pub fn cancel_resume(&mut self) {
        if self.resuming.take().is_some() {
            self.paused_at = Instant::now();
        }
    }

    /// Offset suggestion from recent hits, re-expressed relative to `current_offset` and scaled to
    /// how consistent the player currently is (UR): noisier hitting uses more hits, only counts as
    /// off when the error exceeds its confidence margin, and suggests a more cautious change.
    pub fn offset_suggestion(&self, current_offset: f64) -> Option<OffsetHint> {
        const MIN_HITS: usize = 10;
        const MAX_HITS: usize = 200;
        /// Aim to know the average error to within this (95% confidence half-width).
        const TARGET_MARGIN_MS: f64 = 3.0;
        /// Typical size of a real offset error; sets how strongly noisy estimates are shrunk.
        const PRIOR_MS: f64 = 10.0;

        let s = &self.stats;
        if s.errors.len() < MIN_HITS {
            return None;
        }
        // An error measured under offset `o` would have been `e - (current - o)` under the current one.
        let from = s.errors.len().saturating_sub(MAX_HITS);
        let corrected: Vec<f64> = s.errors[from..]
            .iter()
            .zip(&s.error_offsets[from..])
            .map(|(e, o)| e - (current_offset - o))
            .collect();
        let n = corrected.len();
        if !self.ur_scaled_hint {
            // Simple mode: average of the last 40 hits, applied in full.
            let estimate = calibrate::estimate(&corrected[n.saturating_sub(40)..], current_offset)?;
            let significant = estimate.error_ms.abs() >= 3.0;
            return Some(OffsetHint {
                estimate,
                needed: MIN_HITS,
                significant,
            });
        }
        // Current consistency from the latest 40 hits sizes the window.
        let probe = calibrate::estimate(&corrected[n.saturating_sub(40)..], current_offset)?;
        let sigma = probe.ur / 10.0;
        let needed = ((1.96 * sigma / TARGET_MARGIN_MS).powi(2).ceil() as usize)
            .clamp(MIN_HITS * 2, MAX_HITS);
        let mut estimate =
            calibrate::estimate(&corrected[n.saturating_sub(needed)..], current_offset)?;
        let se = estimate.margin_ms / 1.96;
        let shrink = PRIOR_MS.powi(2) / (PRIOR_MS.powi(2) + se.powi(2));
        estimate.suggested_offset = (current_offset + estimate.error_ms * shrink).round();
        let significant = estimate.error_ms.abs() > estimate.margin_ms.max(2.0);
        Some(OffsetHint {
            estimate,
            needed,
            significant,
        })
    }

    /// The global offset, on the player's scale, that makes up for `suggested`, an `OffsetHint`'s
    /// offset (the one the clock takes off, global and map's): positive ones bring the notes
    /// earlier, so wanting the clock's offset lowered by e means raising this one by e.
    #[inline]
    pub fn suggested_shown_offset(&self, suggested: f64) -> f64 {
        (self.shown_offset - (suggested - self.offset)).round()
    }

    /// Marks everything ending before `t` as already played, without scoring or animations (the
    /// song select preview jumps into the middle of the song).
    pub fn skip_to(&mut self, t: f64) {
        for (n, st) in self.map.notes.iter().zip(self.state.iter_mut()) {
            if n.end_time < t {
                st.judged = Some(Judge::Great);
                st.judged_at = f64::NEG_INFINITY;
                st.finished = true;
            }
        }
        while self.cursor < self.map.notes.len() && self.state[self.cursor].finished {
            self.cursor += 1;
        }
        self.score_basis = None;
        self.next_scare = self.scares.partition_point(|&at| at < t);
    }

    /// Starts play at map time `t` instead of the beginning: the music starts two seconds
    /// before it, and everything that ends earlier counts as not played (no score, no misses).
    pub fn start_from(&mut self, t: f64, audio: Option<&dyn Audio>, offset: f64) {
        let start = self.speed.map(self.speed.track(t) - 2000.0).max(self.time);
        let target = self.speed.track(start) + offset;
        self.hp_exempt = true;
        self.drop_scheduled();
        if let Some(a) = audio {
            a.seek(target);
        }
        let clock_start = audio_start_raw(target, audio);
        self.clock = GameClock::new(clock_start, audio.is_some());
        self.raw_time = clock_start;
        self.time = if clock_start == target {
            start
        } else {
            self.speed.map(clock_start - offset)
        };
        self.skip_to(t);
    }

    /// Ends play at map time `t` instead of the end of the song: notes starting after `t` count
    /// as not played (no score, no misses) and the play finishes once `t` is passed.
    pub fn stop_at(&mut self, t: f64) {
        self.hp_exempt = true;
        for (n, st) in self.map.notes.iter().zip(self.state.iter_mut()) {
            if n.time > t {
                st.judged = Some(Judge::Great);
                st.judged_at = f64::NEG_INFINITY;
                st.finished = true;
            }
        }
        while self.cursor < self.map.notes.len() && self.state[self.cursor].finished {
            self.cursor += 1;
        }
        self.end_time = self.end_time.min(t);
        self.scares.retain(|&at| at <= t);
        self.score_basis = None;
    }

    /// Replays and autoplay: jumps to map time `t`, backwards or forwards. Everything before `t`
    /// is judged again, silently, from the recorded presses (or autoplay), and the music carries
    /// on from there.
    pub fn seek(&mut self, t: f64, audio: Option<&dyn Audio>, offset: f64) {
        if self.replay.is_none() && self.mods.has(Mod::Autoplay) {
            self.seek_autoplay(t, audio, offset);
            return;
        }
        let t = t.clamp(self.start, self.end_time);
        if t < self.time {
            self.rewind();
        }
        self.offset = offset;
        self.set_time(t);
        self.last_frame_time = t;
        let target = self.speed.track(t) + offset;
        self.drop_scheduled();
        if let Some(a) = audio {
            a.seek(target);
        }
        let clock_start = audio_start_raw(target, audio);
        self.clock = GameClock::new(clock_start, audio.is_some());
        self.raw_time = clock_start;
    }

    /// Autoplay: jumps to map time `t`, backwards or forwards. Everything before `t` is autoplayed
    /// silently so score, combo and accuracy match playing up to `t`, and the music carries on
    /// from there.
    pub fn seek_autoplay(&mut self, t: f64, audio: Option<&dyn Audio>, offset: f64) {
        let t = t.clamp(self.start, self.end_time);
        if t < self.time {
            self.rewind();
        }
        self.offset = offset;
        self.set_time_autoplay(t);
        let target = self.speed.track(t) + offset;
        self.drop_scheduled();
        if let Some(a) = audio {
            a.seek(target);
        }
        let clock_start = audio_start_raw(target, audio);
        self.clock = GameClock::new(clock_start, audio.is_some());
        self.raw_time = clock_start;
    }

    /// Back to the state before the first note: nothing judged, no score, the replay from its
    /// first press.
    pub(crate) fn rewind(&mut self) {
        for st in &mut self.state {
            *st = NoteState {
                ticks: vec![false; st.ticks.len()],
                ..Default::default()
            };
        }
        self.cursor = 0;
        self.rescan_expiry();
        self.stats = Stats::default();
        self.score_basis = None;
        self.combo_points = 0.0;
        self.bonus_points = 0.0;
        self.presses = [f64::NEG_INFINITY; 4];
        self.last_judge = None;
        self.recent_errors.clear();
        self.strong = None;
        self.combo_break = None;
        self.hp = if self.mods.has(Mod::ActiveHealth) {
            1.0
        } else {
            0.0
        };
        self.failed = None;
        self.misses.clear();
        self.cracks.clear();
        self.crumbs.clear();
        self.next_scare = 0;
        if let Some(tko) = &mut self.tko {
            tko.reset();
        }
        if let Some((_, next)) = &mut self.replay {
            *next = 0;
        }
        self.time = self.start;
        self.start_branches();
    }

    /// Replays: the map time of every note the whole replay misses, judged ahead from the
    /// recorded presses; play is put back where it was.
    pub fn replay_misses(&mut self) -> Vec<f64> {
        if self.replay.is_none() {
            return Vec::new();
        }
        let now = self.time;
        self.rewind();
        self.set_time(self.end_time);
        let misses = (self.map.notes.iter().zip(&self.state))
            .filter(|(_, st)| st.judged == Some(Judge::Miss))
            .map(|(n, _)| n.time)
            .collect();
        self.rewind();
        self.set_time(now);
        misses
    }

    /// Map time of the start and end of play, for a timeline.
    pub fn span(&self) -> (f64, f64) {
        (self.start, self.end_time)
    }

    #[inline]
    pub fn can_skip(&self) -> bool {
        self.first_note - self.time > 3000.0
    }

    /// Skips the intro; true when it did.
    #[inline]
    pub fn skip(&mut self, audio: Option<&dyn Audio>, offset: f64) -> bool {
        let skipped = self.can_skip();
        if skipped {
            if let Some(log) = &mut self.timeline {
                log.sample(Instant::now(), self.time);
                log.sampled = None;
            }
            let target = self.speed.track(self.skip_target()) + offset;
            self.drop_scheduled();
            if let Some(a) = audio {
                a.seek(target);
            }
            let clock_start = audio_start_raw(target, audio);
            self.clock = GameClock::new(clock_start, audio.is_some());
            self.raw_time = clock_start;
        }
        skipped
    }

    /// Map time skipping the intro jumps to (just before the first note).
    pub fn skip_target(&self) -> f64 {
        self.first_note - 2000.0
    }

    #[inline]
    pub fn progress(&self) -> f64 {
        ((self.time - self.first_note) / (self.end_time - self.first_note).max(1.0)).clamp(0.0, 1.0)
    }

    /// How long ago (ms) a `.tko` graph's trigger node last fired, for the editor to light it.
    pub fn tko_fired_ago(&self, id: u32) -> Option<f64> {
        self.tko.as_ref()?.fired_ago(id, self.time)
    }

    pub fn expire(&mut self, t: f64) {
        // Each note up to `t` once, then only those still in play: a long roll holds the cursor
        // back for its whole length, and the notes under it are not looked at again every frame.
        let mut open = std::mem::take(&mut self.expire_open);
        open.retain(|&i| {
            self.expire_note(i, t);
            !self.expired(i, t)
        });
        let mut i = self.expire_scan.max(self.cursor);
        while i < self.map.notes.len() && self.map.notes[i].time <= t {
            self.expire_note(i, t);
            if !self.expired(i, t) {
                open.push(i);
            }
            i += 1;
        }
        self.expire_scan = i;
        self.expire_open = open;
        if self
            .strong
            .as_ref()
            .is_some_and(|s| t - s.at > STRONG_WINDOW)
        {
            self.strong = None;
        }
        while self.cursor < self.map.notes.len() && self.expired(self.cursor, t) {
            self.cursor += 1;
        }
    }

    /// `expire` looks at every note from the cursor again (notes came back into play).
    pub(crate) fn rescan_expiry(&mut self) {
        self.expire_scan = self.cursor;
        self.expire_open.clear();
    }

    /// Note `i` has nothing more to happen at `t`: the cursor passes it, `expire` lets it be.
    fn expired(&self, i: usize, t: f64) -> bool {
        let (n, st) = (&self.map.notes[i], &self.state[i]);
        match n.kind {
            Kind::Don | Kind::Kat => {
                st.judged.is_some()
                    || st.finished
                    || ((n.unhittable || n.extra()) && t - n.time > self.windows.ok)
            }
            Kind::Roll | Kind::Swell => st.finished,
        }
    }

    /// What `t` does to note `i` (at or before it): a miss, a roll or swell over.
    fn expire_note(&mut self, i: usize, t: f64) {
        let n = &self.map.notes[i];
        // A tower takes it for us: a GREAT, on time.
        if self.tower_takes(i) {
            let at = n.time;
            self.apply(i, Judge::Great, at, None);
            return;
        }
        let st = &mut self.state[i];
        match n.kind {
            // An ADLib or a bomb let by is no miss: it's just gone.
            Kind::Don | Kind::Kat if n.extra() => {
                if t - n.time > self.windows.ok {
                    st.finished = true;
                }
            }
            // One before a NaN slider is never judged, not even a miss (owner, 2026-10-28).
            Kind::Don | Kind::Kat => {
                if st.judged.is_none() && !n.unhittable && t - n.time > self.windows.ok {
                    self.apply(i, Judge::Miss, t, None);
                }
            }
            Kind::Roll => {
                if t > n.end_time + n.tick_spacing / 2.0 {
                    st.finished = true;
                }
            }
            Kind::Swell => {
                if !st.finished && t > n.end_time {
                    st.finished = true;
                    let (fuse, end) = (n.special == Special::Fuse && !n.unhittable, n.end_time);
                    if fuse {
                        // A fuse balloon not popped blows up.
                        st.judged = Some(Judge::Miss);
                        st.judged_at = end;
                        self.explode(end);
                    } else if self.scoring.lazer() && self.failed.is_none() {
                        // osu!lazer: a swell not cleared drains HP.
                        if self.mods.has(Mod::ActiveHealth) {
                            self.change_active_health(
                                -LAZER_SWELL_MISS_HP * self.active_drain(),
                                end,
                            );
                        } else {
                            self.hp = (self.hp - LAZER_SWELL_MISS_HP * self.hp_miss).max(0.0);
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn apply(&mut self, i: usize, judge: Judge, t: f64, error: Option<f64>) {
        // Great or Nothing: an OK is as good as a miss.
        let judge = if judge == Judge::Ok && self.mods.has(Mod::GreatOrNothing) {
            Judge::Miss
        } else {
            judge
        };
        self.extra_taps = 0;
        let st = &mut self.state[i];
        st.judged = Some(judge);
        st.judged_at = t;
        // After failing (Sudden Death / Perfect) nothing counts any more.
        if self.failed.is_some() {
            return;
        }
        // A note let go by counts when its last chance went, however late the frame saw it.
        let counted_at = match error {
            None if judge == Judge::Miss => t.min(self.map.notes[i].time + self.windows.ok),
            _ => t,
        };
        self.count_for_branches(counted_at, i, Some(judge));
        let combo_mult = 1.0 + self.stats.combo.min(100) as f64 / 100.0;
        let combo_before = self.stats.combo;
        match judge {
            Judge::Great => self.add_score(300.0 * combo_mult),
            Judge::Ok => self.add_score(150.0 * combo_mult),
            Judge::Miss => {}
        }
        if self.failed.is_none() {
            if self.mods.has(Mod::ActiveHealth) {
                let great = self.active_hp_great
                    * self
                        .event_health
                        .map_or(1.0, |event| event.rules.regen_scale);
                let delta = match judge {
                    Judge::Great => great,
                    Judge::Ok => great * 0.4,
                    Judge::Miss => -self.active_drain(),
                };
                if let Some(event) = &mut self.event_health
                    && delta < 0.0
                    && t >= event.grace_until
                {
                    event.miss_damage -= delta;
                }
                self.change_active_health(delta, t);
            } else {
                self.hp = (self.hp
                    + if judge == Judge::Miss {
                        -self.hp_miss
                    } else {
                        self.hp_hit * if judge == Judge::Great { 3.0 } else { 1.1 }
                    })
                .clamp(0.0, 1.0);
            }
        }
        if (judge == Judge::Miss && self.mods.has(Mod::SuddenDeath))
            || (judge != Judge::Great && self.mods.has(Mod::Perfect))
        {
            self.fail(t);
        }
        if judge != Judge::Miss && self.map.notes[i].big {
            self.quake_at = t;
        }
        if self.mods.has(Mod::Crumble) {
            self.crumble(i, judge, t);
        }
        let s = &mut self.stats;
        match judge {
            Judge::Great => {
                s.great += 1;
                s.combo += 1;
            }
            Judge::Ok => {
                s.ok += 1;
                s.combo += 1;
            }
            Judge::Miss => {
                s.miss += 1;
                self.misses.push_back(t);
                if self.misses.len() > 32 {
                    self.misses.pop_front();
                }
                if self.mods.has(Mod::Cracked) {
                    self.cracks.push((t, s.great + s.ok));
                    if self.cracks.len() > 8 {
                        self.cracks.remove(0);
                    }
                }
                // Like osu!, losing a combo of 20 or more gets the combo break sound.
                if s.combo >= 20 {
                    self.combo_break = Some(t);
                }
                s.combo = 0;
            }
        }
        if s.combo > 0
            && let Some(event) = &mut self.event_health
            && s.combo.is_multiple_of(event.rules.combo_step)
        {
            event.streak_hits += 1;
        }
        s.max_combo = s.max_combo.max(s.combo);
        if let Some(e) = error.filter(|_| judge != Judge::Miss) {
            // Stats are kept in real milliseconds, so UR and offset advice mean the same at any rate.
            s.errors.push(e / self.speed.rate_at(t));
            s.error_offsets.push(self.offset);
            self.recent_errors.push_back((e, t, judge));
            if self.recent_errors.len() > 64 {
                self.recent_errors.pop_front();
            }
        }
        self.last_judge = Some((judge, t));
        // Tell a .tko graph what happened; it only ever draws from it.
        if let Some(r) = self.tko.as_mut() {
            use crate::tko::runtime::Verdict;
            r.event(
                t,
                i,
                match judge {
                    Judge::Great => Verdict::Great,
                    Judge::Ok => Verdict::Ok,
                    Judge::Miss => Verdict::Miss,
                },
                self.stats.combo,
                self.stats.accuracy(),
            );
        }
        match self.scoring {
            Scoring::Standard => self.rescore(judge, combo_before),
            Scoring::Lazer | Scoring::LazerV6 => self.rescore_lazer(judge),
            Scoring::Classic => {}
        }
    }

    pub fn input_time(&self, at: Instant, offset: f64) -> f64 {
        self.speed.map(self.clock.at(at) - offset)
    }

    /// Keeps the running audio clock when replacing a calibration chart over the same loop.
    pub fn continue_clock(&mut self, previous: &mut Self) {
        std::mem::swap(&mut self.clock, &mut previous.clock);
        self.raw_time = previous.raw_time;
    }

    pub fn clear_hit_errors(&mut self) {
        self.stats.errors.clear();
        self.stats.error_offsets.clear();
        self.recent_errors.clear();
    }

    pub fn keep_hit_errors(&mut self, previous: &mut Self) {
        std::mem::swap(&mut self.stats.errors, &mut previous.stats.errors);
        std::mem::swap(
            &mut self.stats.error_offsets,
            &mut previous.stats.error_offsets,
        );
        std::mem::swap(&mut self.recent_errors, &mut previous.recent_errors);
    }

    /// Handles a drum key (0 = left rim, 1 = left centre, 2 = right centre, 3 = right rim).
    pub fn press(&mut self, key: usize, at: Instant, audio: Option<&dyn Audio>, offset: f64) {
        let t = self.input_time(at, offset);
        self.offset = offset;
        self.press_time(key, t, audio);
    }

    /// A drum key let go (keys as `press`). Only kept for the replay: nothing is judged on it.
    pub fn release(&mut self, key: usize, at: Instant, offset: f64) {
        if self.paused.is_some() || self.failed.is_some() || self.replay.is_some() {
            return;
        }
        let t = self.speed.map(self.clock.at(at) - offset);
        if let Some(log) = &mut self.timeline {
            log.timeline.releases.push((to_micros(t), key as u8));
        }
    }

    /// A live press at map time `t`.
    pub(crate) fn press_time(&mut self, key: usize, t: f64, audio: Option<&dyn Audio>) {
        if self.failed.is_some() {
            return;
        }
        // Alternate: the same hand twice in a row doesn't count (after a 2 s pause either may
        // start). Drumrolls and swells take either hand, as fast as you like.
        let alternate = self.mods.has(Mod::Alternate);
        let left = key < 2;
        let free_run = alternate
            && (self.find_active(t, Kind::Roll).is_some()
                || self.find_active(t, Kind::Swell).is_some());
        if alternate
            && !free_run
            && self
                .last_hand
                .is_some_and(|(hand, at)| hand == left && t - at < 2000.0)
        {
            return;
        }
        if self.record || self.log_inputs {
            self.inputs.push((t, key as u8));
        }
        let hits = self.stats.great + self.stats.ok;
        let sfx = self.press_at(key, t, audio);
        if alternate {
            let hit = self.stats.great + self.stats.ok > hits;
            let finisher = hit && matches!(sfx, Sound::BigDon | Sound::BigKat);
            // A finisher counts as two notes, so either hand may hit next; after a drumroll or
            // a swell, either hand may until one hits a note.
            self.last_hand = if free_run || finisher || (self.last_hand.is_none() && !hit) {
                None
            } else {
                Some((left, t))
            };
        }
    }

    /// A press judged at map time `t` (live, or from a replay); the sound it makes.
    pub fn press_at(&mut self, key: usize, t: f64, audio: Option<&dyn Audio>) -> Sound {
        let kat = if self.mods.has(Mod::Relax) {
            self.relax_colour(t, key == 0 || key == 3)
        } else {
            key == 0 || key == 3
        };
        self.presses[key] = t;
        let sfx = self.judge_press(key, kat, t);
        let volume = self.volume_at(t);
        if let Some(log) = &mut self.sfx_log {
            log.push((t, sfx, volume));
        }
        if let Some(a) = audio.filter(|_| !self.mute_hits) {
            a.sfx_at(sfx, volume);
        }
        self.play_combo_break(audio);
        sfx
    }

    /// Judges with the hit windows `rule` makes (a replay's own, see `Replay::window_rule`).
    pub fn set_window_rule(&mut self, rule: WindowRule) {
        self.windows = Windows::for_map(&self.map.meta, self.mods, self.od_override, rule);
    }

    /// Replays without audio: jumps to map time `t` (forwards only), judging the recorded presses
    /// on the way, e.g. to render a replay frame by frame.
    pub fn set_time(&mut self, t: f64) {
        self.time = t;
        self.raw_time = self.speed.track(t) + self.offset;
        if self.failed.is_some() {
            return;
        }
        self.feed_replay(None);
        self.expire(t);
        self.pick_branches(t);
        self.play_combo_break(None);
        self.play_scares(None);
    }

    /// Autoplay without audio: jumps to map time `t` (forwards only), autoplaying every object up
    /// to `t` silently.
    pub fn set_time_autoplay(&mut self, t: f64) {
        self.time = t;
        self.raw_time = self.speed.track(t) + self.offset;
        if self.failed.is_some() {
            return;
        }
        self.feed_autoplay(t);
        self.expire(t);
        self.pick_branches(t);
        self.play_combo_break(None);
        self.play_scares(None);
        self.last_frame_time = t;
    }

    fn feed_autoplay(&mut self, upto: f64) {
        let len = self.map.notes.len();
        for i in self.cursor..len {
            let time = self.map.notes[i].time;
            if time > upto {
                break;
            }
            self.pick_branches(time);
            let kind = self.map.notes[i].kind;
            let judged = self.map.notes[i].judged();
            let tiny = self.map.notes[i].tiny;
            let end_time = self.map.notes[i].end_time;
            let spacing = self.map.notes[i].tick_spacing;
            match kind {
                Kind::Don | Kind::Kat if self.state[i].judged.is_none() && judged => {
                    for (j, key) in self.auto_keys()[i].clone().into_iter().enumerate() {
                        self.auto_hit(key, time, None, (i, j));
                    }
                }
                Kind::Roll if !self.state[i].finished && !tiny && !self.roll_over_notes(i) => {
                    let limit = upto.min(end_time);
                    let ticks = self.state[i].ticks.len();
                    for k in 0..ticks {
                        let tick_t = time + k as f64 * spacing;
                        if tick_t > limit {
                            break;
                        }
                        if !self.state[i].ticks[k] {
                            let key = crate::autoplay::roll_key(k, self.autoplay_style.left_handed);
                            self.auto_hit(key, tick_t, None, (i, k));
                        }
                    }
                }
                Kind::Swell if !self.state[i].finished => {
                    let limit = self
                        .map
                        .notes
                        .get(i + 1)
                        .map_or(upto.min(end_time), |next| {
                            upto.min(end_time).min(next.time - 1.0)
                        });
                    let mut press_t = time.max(
                        self.presses
                            .iter()
                            .copied()
                            .fold(f64::NEG_INFINITY, f64::max)
                            + 41.0,
                    );
                    while !self.state[i].finished && press_t <= limit {
                        let next_kat = self.state[i].last_was_kat != Some(true);
                        if self.note_under_swell(press_t, Some(next_kat)).is_none() {
                            self.auto_hit(
                                if next_kat { 0 } else { 1 },
                                press_t,
                                None,
                                (i, usize::MAX),
                            );
                        }
                        press_t += 41.0;
                    }
                }
                _ => {}
            }
        }
    }

    /// The last moment anything happens in the map (map ms).
    pub fn end_time(&self) -> f64 {
        self.end_time
    }

    /// Replays: the recorded presses up to now, before anything expires, so each is judged
    /// exactly as it was.
    pub(crate) fn feed_replay(&mut self, audio: Option<&dyn Audio>) {
        let Some((inputs, mut next)) = self.replay.take() else {
            return;
        };
        while let Some(&(t, key)) = inputs.get(next) {
            if t > self.time {
                break;
            }
            self.press_at((key as usize).min(3), t, audio);
            next += 1;
        }
        self.replay = Some((inputs, next));
    }

    /// Relax: the colour a press counts as, whatever key it was: the big note's second hit, the
    /// other colour in a swell, else the next note's.
    pub(crate) fn relax_colour(&mut self, t: f64, pressed: bool) -> bool {
        self.expire(t);
        if let Some(s) = self
            .strong
            .as_ref()
            .filter(|s| (t - s.at).abs() <= STRONG_WINDOW)
        {
            return s.kat;
        }
        if let Some(i) = self.find_active(t, Kind::Swell) {
            if let Some(j) = self.note_under_swell(t, None) {
                return self.map.notes[j].kind == Kind::Kat;
            }
            return self.state[i].last_was_kat != Some(true);
        }
        match self.next_hittable(t) {
            Some(i) => self.map.notes[i].kind == Kind::Kat,
            None => pressed,
        }
    }

    pub(crate) fn judge_press(&mut self, key: usize, kat: bool, t: f64) -> Sound {
        self.stats.record_press(key);
        let normal = if kat { Sound::Kat } else { Sound::Don };
        let big = if kat { Sound::BigKat } else { Sound::BigDon };
        self.expire(t);
        // Branch points before the press are passed first, live or played back at any pace.
        self.pick_branches(t);

        if let Some(s) = &self.strong {
            let other_hand = (s.key < 2) != (key < 2);
            // A Kadon's second hit is the other colour, either hand.
            let second = if self.map.notes[s.note].special == Special::Kadon {
                s.kat != kat
            } else {
                s.kat == kat && other_hand
            };
            if second && (t - s.at).abs() <= STRONG_WINDOW && self.state[s.note].judged.is_some() {
                self.strong = None;
                self.stats.strong += 1;
                self.add_score(300.0);
                self.add_bonus(LAZER_STRONG);
                self.quake_at = t;
                return big;
            }
        }

        // An active swell (the earliest, one at a time) takes every hit alternated centre/rim and
        // swallows the rest, except one that hits a note under it: that one goes on to the note,
        // and counts for the swell too if it swaps colour (owner, 2026-10-28).
        if let Some(i) = self.find_active(t, Kind::Swell) {
            let to_note = self.note_under_swell(t, Some(kat)).is_some();
            let required = self.map.notes[i].required_hits;
            let st = &mut self.state[i];
            if st.last_was_kat != Some(kat) {
                st.last_was_kat = Some(kat);
                st.hits += 1;
                let done = st.hits >= required;
                if done {
                    st.finished = true;
                    st.judged = Some(Judge::Great);
                    st.judged_at = t;
                    self.stats.swells += 1;
                }
                self.add_score(if done { 1100.0 } else { 100.0 });
                if done {
                    self.add_bonus(LAZER_SWELL);
                }
                self.count_for_branches(t, i, None);
            }
            if !to_note {
                return normal;
            }
        }

        // An ADLib or a bomb nearer the press than the next note takes it, either colour.
        if let Some(e) = self.extra_near(t) {
            let at = self.map.notes[e].time;
            let nearer = self
                .next_hittable(t)
                .is_none_or(|i| (t - at).abs() < (t - self.map.notes[i].time).abs());
            if nearer {
                self.hit_extra(e, t);
                return normal;
            }
        }

        if let Some(i) = self.next_hittable(t) {
            let hit = match self.mash {
                Mash::Nearest => self.judge_nearest(i, kat, t),
                legacy => {
                    let n = &self.map.notes[i];
                    let wrong = !n.takes(kat);
                    let judge = if wrong {
                        Judge::Miss
                    } else {
                        self.timing(t - n.time)
                    };
                    (judge != Judge::Miss || legacy == Mash::Strict).then_some((i, judge))
                }
            };
            if let Some((i, judge)) = hit {
                let n = &self.map.notes[i];
                let is_big = n.big;
                self.apply(i, judge, t, Some(t - n.time));
                if judge != Judge::Miss && is_big {
                    self.strong = Some(StrongPending {
                        note: i,
                        kat,
                        key,
                        at: t,
                    });
                    return big;
                }
                return normal;
            }
        }

        if let Some(i) = self.find_active(t, Kind::Roll) {
            let n = &self.map.notes[i];
            let k = ((t - n.time) / n.tick_spacing).round().max(0.0) as usize;
            if let Some(tick) = self.state[i].ticks.get_mut(k)
                && !*tick
            {
                *tick = true;
                self.stats.roll_ticks += 1;
                let points = if n.big { 200.0 } else { 100.0 };
                let bonus = if n.big {
                    LAZER_BIG_ROLL_TICK
                } else {
                    LAZER_ROLL_TICK
                };
                self.add_score(points);
                self.add_bonus(bonus);
            }
            // A branch condition counts every hit, as the arcade does, not just the ticks.
            self.count_for_branches(t, i, None);
        }
        normal
    }

    /// Great, OK or Miss for a press `err` ms off its note, whatever the colour.
    pub(crate) fn timing(&self, err: f64) -> Judge {
        if err.abs() <= self.windows.great {
            Judge::Great
        } else if err.abs() <= self.windows.ok {
            Judge::Ok
        } else {
            Judge::Miss
        }
    }

    /// The mash penalty, made so one slip in a stream costs one note: the note this press is
    /// judged on and how, or None when it leaves the notes alone. `i` is the next note.
    ///
    /// - A press that hits `i` (its colour, inside the OK window) counts for it.
    /// - A press that would hit the note after it instead, and is nearer that one, means `i`
    ///   was skipped: `i` misses and the press counts for the later note.
    /// - Else a press nearer a note already judged is an extra hit on that one: ignored, once
    ///   between two notes (a slip). Mashing presses more than that, and the rest count.
    /// - Else it was aimed at `i`: the wrong colour inside the OK window, or the right colour
    ///   too early, misses it. A wrong colour further off is a stray and is ignored.
    ///
    /// osu! gives every press to the next note, so after one extra or skipped hit every press
    /// after it is a note off, and alternating colours turn the rest of a stream into misses.
    pub(crate) fn judge_nearest(&mut self, i: usize, kat: bool, t: f64) -> Option<(usize, Judge)> {
        let notes = &self.map.notes;
        let colour = |k: usize| notes[k].takes(kat);
        let err = |k: usize| t - notes[k].time;
        let ok = self.windows.ok;
        if colour(i) && err(i).abs() <= ok {
            return Some((i, self.timing(err(i))));
        }
        let skipped_to = self
            .next_unjudged(i, t)
            .filter(|&j| colour(j) && err(j).abs() <= ok && err(j).abs() < err(i).abs());
        let extra = self
            .prev_judged(i, t)
            .is_some_and(|p| err(p).abs() < err(i).abs());
        let aimed = colour(i) || err(i).abs() <= ok;
        if let Some(j) = skipped_to {
            let judge = self.timing(err(j));
            self.apply(i, Judge::Miss, t, None);
            return Some((j, judge));
        }
        if extra && self.extra_taps == 0 {
            self.extra_taps += 1;
            return None;
        }
        aimed.then_some((i, Judge::Miss))
    }

    /// The ADLib or bomb nearest `t` still there to hit, within the OK window of it.
    pub(crate) fn extra_near(&self, t: f64) -> Option<usize> {
        let ok = self.windows.ok;
        let mut best: Option<usize> = None;
        for i in self.cursor..self.map.notes.len() {
            let n = &self.map.notes[i];
            if n.time - t > ok {
                break;
            }
            let st = &self.state[i];
            if n.extra()
                && !n.unhittable
                && !st.finished
                && st.judged.is_none()
                && (t - n.time).abs() <= ok
                && best.is_none_or(|b| (t - n.time).abs() < (t - self.map.notes[b].time).abs())
            {
                best = Some(i);
            }
        }
        best
    }

    /// A press at `t` on ADLib or bomb `i`: an ADLib's bonus, or a bomb going off.
    pub(crate) fn hit_extra(&mut self, i: usize, t: f64) {
        let bomb = self.map.notes[i].special == Special::Bomb;
        let st = &mut self.state[i];
        st.finished = true;
        st.judged = Some(if bomb { Judge::Miss } else { Judge::Great });
        st.judged_at = t;
        if self.failed.is_some() {
            return;
        }
        if bomb {
            self.explode(t);
        } else {
            self.stats.adlib += 1;
            self.add_score(300.0);
            self.add_bonus(LAZER_STRONG);
        }
    }

    /// A bomb going off at `t` (hit, or a fuse balloon not popped): the combo breaks, with its
    /// sound whatever its length, and HP drains as for a miss. Accuracy is untouched: a bomb is
    /// no note to hit.
    pub(crate) fn explode(&mut self, t: f64) {
        if self.failed.is_some() {
            return;
        }
        self.stats.bombs += 1;
        self.stats.combo = 0;
        self.combo_break = Some(t);
        if self.mods.has(Mod::ActiveHealth) {
            self.change_active_health(-self.active_drain(), t);
        } else {
            self.hp = (self.hp - self.hp_miss).clamp(0.0, 1.0);
        }
        if self.mods.has(Mod::SuddenDeath) || self.mods.has(Mod::Perfect) {
            self.fail(t);
        }
    }

    /// The first unjudged don/kat after note `i` whose miss window has opened.
    pub(crate) fn next_unjudged(&self, i: usize, t: f64) -> Option<usize> {
        for k in i + 1..self.map.notes.len() {
            let n = &self.map.notes[k];
            if n.time - t > self.windows.miss {
                return None;
            }
            if n.judged() && self.state[k].judged.is_none() {
                return Some(k);
            }
        }
        None
    }

    /// The last judged don/kat before note `i`, if it was recent enough to matter.
    pub(crate) fn prev_judged(&self, i: usize, t: f64) -> Option<usize> {
        for k in (0..i).rev() {
            let n = &self.map.notes[k];
            if t - n.time > 2.0 * self.windows.miss {
                return None;
            }
            if n.judged() && self.state[k].judged.is_some() {
                return Some(k);
            }
        }
        None
    }

    /// First unjudged don/kat whose miss window has opened.
    pub(crate) fn next_hittable(&self, t: f64) -> Option<usize> {
        for i in self.cursor..self.map.notes.len() {
            let n = &self.map.notes[i];
            if n.time - t > self.windows.miss {
                return None;
            }
            // An unhittable note (before a NaN slider) lets presses through and is never judged;
            // ADLibs and bombs are `extra_near`'s.
            if n.judged() && self.state[i].judged.is_none() {
                return Some(i);
            }
        }
        None
    }

    /// The next note, if a press at `t` (of colour `kat`, or either) would hit it: what a swell
    /// over it lets through.
    pub(crate) fn note_under_swell(&self, t: f64, kat: Option<bool>) -> Option<usize> {
        self.next_hittable(t).filter(|&i| {
            let n = &self.map.notes[i];
            kat.is_none_or(|k| n.takes(k)) && self.timing(t - n.time) != Judge::Miss
        })
    }

    pub(crate) fn find_active(&self, t: f64, kind: Kind) -> Option<usize> {
        for i in self.cursor..self.map.notes.len() {
            let n = &self.map.notes[i];
            let slack = if kind == Kind::Roll {
                n.tick_spacing / 2.0
            } else {
                0.0
            };
            if n.time - slack > t {
                return None;
            }
            if n.kind == kind && !self.state[i].finished && t <= n.end_time + slack && self.mine(i)
            {
                return Some(i);
            }
        }
        None
    }

    /// Crumble: note `i` hit at `t` knocks a piece out of the lane. The slower its rhythm and the
    /// higher the combo, the bigger the piece, the further out and the longer it stays; it goes
    /// where it overlaps the pieces still out the least. A miss knocks nothing out: the combo is
    /// gone, and the pieces still out snap back (`crumbs_at`).
    pub(crate) fn crumble(&mut self, i: usize, judge: Judge, t: f64) {
        if judge == Judge::Miss {
            return;
        }
        let n = &self.map.notes[i];
        let rhythm = (self.flows[i].max(1) as f32).powf(-0.75) * if n.big { 1.25 } else { 1.0 };
        let size = rhythm * crumble_power(self.stats.combo);
        self.crumbs.retain(|c| c.at <= t && t < c.at + c.life);
        if self.crumbs.len() >= 24 {
            self.crumbs.remove(0);
        }
        // Lengths as parts of a typical lane, to compare with where the others start.
        let len = 20.0 + 110.0 * size;
        let part = len / 900.0;
        let (lo, hi) = CRUMBLE_SPAN;
        let overlap = |a: f32| -> f32 {
            self.crumbs
                .iter()
                .map(|c| ((a + part).min(c.start + c.len / 900.0) - a.max(c.start)).max(0.0))
                .sum()
        };
        let start = (0..5)
            .map(|k| lo + (hi - lo - part).max(0.0) * hash01(n.time + k as f64 * 3.7 + 0.19) as f32)
            .min_by(|&a, &b| overlap(a).total_cmp(&overlap(b)))
            .unwrap_or(lo);
        let side = if hash01(n.time + 0.71) < 0.5 {
            -1.0
        } else {
            1.0
        };
        let shift = side * (4.0 + 30.0 * size) * (0.8 + 0.2 * hash01(n.time + 0.53) as f32);
        self.crumbs.push(Crumb {
            at: t,
            life: 350.0 + 1850.0 * size as f64,
            size,
            start,
            len,
            shift,
        });
    }

    /// Crumble's knocked-out pieces at map time `t` on a lane `len` long, like `cracks_at`'s:
    /// each snaps out and holds, then settles back over the rest of its life, or all at once
    /// when a miss breaks the combo.
    pub(crate) fn crumbs_at(
        &self,
        t: f64,
        len: f32,
    ) -> impl Iterator<Item = (f32, f32, f32, f32)> + '_ {
        let miss = self.misses.iter().rev().copied().find(|&m| m <= t);
        self.crumbs
            .iter()
            .filter(move |c| c.at <= t && t < c.at + c.life)
            .map(move |c| {
                let x = (t - c.at) / c.life;
                let mend = miss
                    .filter(|&m| m > c.at)
                    .map_or(1.0, |m| 1.0 - smooth(m, m + CRUMBLE_MEND_MS, t));
                let m =
                    (smooth(0.0, 70.0 / c.life, x) * (1.0 - smooth(0.35, 1.0, x)) * mend) as f32;
                (c.start * len, c.len, c.shift * m, 0.9 * m)
            })
    }

    /// Cracked's knocked-out pieces at map time `t` on a lane `len` long: (start, length,
    /// sideways shift, seam opacity), each fading back as the next 50 notes are hit.
    #[inline]
    pub fn cracks_at(&self, t: f64, len: f32) -> Vec<(f32, f32, f32, f32)> {
        let hit = self.stats.great + self.stats.ok;
        self.cracks
            .iter()
            .filter(|&&(at, _)| at <= t)
            .filter_map(|&(at, hits_then)| {
                let mend = 1.0 - hit.saturating_sub(hits_then) as f32 / 50.0;
                if mend <= 0.0 {
                    return None;
                }
                let snap = ((t - at) / 120.0).min(1.0) as f32;
                let side = if hash01(at + 0.37) < 0.5 { -1.0 } else { 1.0 };
                let shift = side * (18.0 + 22.0 * hash01(at + 0.41) as f32) * mend * snap;
                Some((
                    len * (0.3 + 0.55 * hash01(at + 0.11) as f32),
                    50.0 + 80.0 * hash01(at + 0.23) as f32,
                    shift,
                    0.9,
                ))
            })
            .chain(self.crumbs_at(t, len))
            .collect()
    }
}
