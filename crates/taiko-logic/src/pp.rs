//! Performance points: osu!lazer's taiko pp (via rosu-pp) for a play's hits, speed, osu!'s
//! difficulty mods and scroll speed, times the score multipliers of taiko.rs's own mods.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use rosu_pp::Difficulty;
use rosu_pp::taiko::{TaikoGradualPerformance, TaikoScoreState};

use crate::mods::{Mod, Mods};

mod rules;
use rules::Hits;
pub use rules::{Bonus, bonus, rail_factor};

/// A finished play, as far as pp go.
#[derive(Clone, Copy, Debug)]
pub struct Play {
    pub great: u32,
    pub ok: u32,
    pub miss: u32,
    pub max_combo: u32,
    /// Speed, DT/HT included.
    pub rate: f64,
    pub mods: Mods,
    /// The scroll speed setting played at (1 = osu!'s): notes moving slower are easier to read
    /// and give less pp, faster ones more (lazer's Difficulty Adjust). HR's faster notes slowed
    /// back down don't count as HR's.
    pub scroll_speed: f64,
    /// Random's colouring (`Game::seed`).
    pub seed: u64,
    /// Which notes Half took off.
    pub half: crate::mods::HalfRule,
}

/// The mods pp is worked out with: osu!'s that change the formula (`FORMULA`), and a scroll
/// speed other than the usual as lazer's Difficulty Adjust. At the usual speed, osu!'s plain mod
/// bits (the same numbers either way).
pub fn formula_mods(mods: Mods, scroll_speed: f64) -> rosu_pp::model::mods::GameMods {
    let bits: u32 = FORMULA.iter().filter(|f| mods.has(f.0)).map(|f| f.1).sum();
    if !scroll_speed.is_finite() || scroll_speed <= 0.0 || (scroll_speed - 1.0).abs() < 1e-6 {
        return bits.into();
    }
    use rosu_pp::model::mods::rosu_mods::generated_mods::DifficultyAdjustTaiko;
    use rosu_pp::model::mods::rosu_mods::{GameMod, GameMods};
    let mut lazer = GameMods::new();
    for (m, gm) in [
        (Mod::Easy, GameMod::EasyTaiko(Default::default())),
        (Mod::Hidden, GameMod::HiddenTaiko(Default::default())),
        (Mod::HardRock, GameMod::HardRockTaiko(Default::default())),
        (Mod::Relax, GameMod::RelaxTaiko(Default::default())),
        (
            Mod::Flashlight,
            GameMod::FlashlightTaiko(Default::default()),
        ),
    ] {
        if mods.has(m) {
            lazer.insert(gm);
        }
    }
    lazer.insert(GameMod::DifficultyAdjustTaiko(DifficultyAdjustTaiko {
        scroll_speed: Some(scroll_speed),
        ..Default::default()
    }));
    lazer.into()
}

/// osu!'s mods that change the pp formula itself, with their (legacy) bits.
const FORMULA: [(Mod, u32); 5] = [
    (Mod::Easy, 2),
    (Mod::Hidden, 8),
    (Mod::HardRock, 16),
    (Mod::Relax, 128),
    (Mod::Flashlight, 1024),
];
/// Mods whose only effect on pp is the speed or the notes (`stars::load_played`), or none.
const NEUTRAL: [Mod; 9] = [
    Mod::NoFail,
    Mod::SuddenDeath,
    Mod::Perfect,
    Mod::ActiveHealth,
    Mod::DoubleTime,
    Mod::Nightcore,
    Mod::HalfTime,
    Mod::Daycore,
    Mod::Half,
];

/// The most a play's other mods can add to its pp: stacked up, a map learned by heart came to
/// five times what it's worth.
pub const MAX_CUSTOM_FACTOR: f64 = 1.5;

/// What the play's other mods (taiko.rs's own, and osu!'s that pp doesn't know) do to its pp:
/// their score multipliers, up to `MAX_CUSTOM_FACTOR`.
pub fn custom_factor(mods: Mods) -> f64 {
    mods.iter()
        .filter(|m| !FORMULA.iter().any(|f| f.0 == *m) && !NEUTRAL.contains(m))
        .map(|m| m.multiplier())
        .product::<f64>()
        .min(MAX_CUSTOM_FACTOR)
}

/// Whether plays with `mods` get pp at all: not Autoplay or OD Override, nor a mod being
/// reworked.
pub fn gives_pp(mods: Mods) -> bool {
    !mods.unranked() && !mods.in_rework()
}

/// The pp of a play on the map at `path`. None for Autoplay, a mod being reworked, or a map that
/// can't be read.
pub fn play_pp(map: &[u8], p: &Play) -> Option<f64> {
    breakdown(map, p).map(|b| b.pp)
}

/// The pp of a play, taken apart like osu!'s results screen does: the parts it is made of, and
/// what it would have been as a full combo and as an SS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Breakdown {
    pub pp: f64,
    /// The difficulty (strain) part and the accuracy part, before they are combined.
    pub difficulty: f64,
    pub accuracy: f64,
    /// The misses turned into GREATs (and the whole combo), and every note GREAT.
    pub if_fc: f64,
    pub if_ss: f64,
    /// The SS's difficulty and accuracy parts (what the play's are measured against).
    pub ss_difficulty: f64,
    pub ss_accuracy: f64,
    pub stars: f64,
    pub max_combo: u32,
}

/// The breakdown of a play's pp (None where `play_pp` is None): osu!'s formula on its map with
/// stacked notes merged, as taiko.rs's rules have it (`rules`), times its mods' multiplier.
pub fn breakdown(map: &[u8], p: &Play) -> Option<Breakdown> {
    prepare(map, p)?.breakdown(p)
}

/// A map read for the pp of plays with one set of mods, rate, scroll speed, seed and Half rule:
/// the expensive part (parsing, merging stacks, the difficulty), worked out before the play is
/// over so that its counts only go through osu!'s formula.
pub struct Prepared {
    play: Play,
    bonus: Bonus,
    sheet: rules::Sheet,
    /// The share of the notes left once stacks are merged.
    kept: Option<f64>,
    /// The combo the map has as it's played, stacks and all, when they were merged.
    played_combo: Option<u32>,
}

/// `Prepared` for plays like `p` (its counts don't matter). None where `play_pp` is None.
pub fn prepare(map: &[u8], p: &Play) -> Option<Prepared> {
    if !gives_pp(p.mods) {
        return None;
    }
    let bonus = bonus(p.mods);
    let merged = rules::unstacked(map);
    let (bytes, kept) = match &merged {
        Some((bytes, kept)) => (&bytes[..], Some(*kept)),
        None => (map, None),
    };
    let sheet = rules::Sheet::new(bytes, p, &bonus)?;
    let played_combo = match kept {
        Some(_) => {
            let map = crate::stars::load_played(map, p.mods, p.seed, p.half)?;
            Some(
                Difficulty::new()
                    .clock_rate(p.rate)
                    .calculate(&map)
                    .max_combo(),
            )
        }
        None => None,
    };
    Some(Prepared {
        play: *p,
        bonus,
        sheet,
        kept,
        played_combo,
    })
}

impl Prepared {
    /// Whether `p` is a play this was prepared for (everything but its counts).
    pub fn is_for(&self, p: &Play) -> bool {
        let q = &self.play;
        (q.mods, q.rate, q.scroll_speed, q.seed, q.half)
            == (p.mods, p.rate, p.scroll_speed, p.seed, p.half)
    }

    /// The breakdown of `p`, which must be one it `is_for`.
    pub fn breakdown(&self, p: &Play) -> Option<Breakdown> {
        debug_assert!(self.is_for(p));
        let play = match self.kept {
            Some(kept) => rules::scaled(*p, kept),
            None => *p,
        };
        let hits = Hits::Counts {
            great: play.great,
            ok: play.ok,
            miss: play.miss,
            combo: play.max_combo,
        };
        let full_combo = Hits::FullCombo {
            great: play.great,
            ok: play.ok,
            miss: play.miss,
        };
        let both = self.sheet.parts(&[hits, full_combo])?;
        let (parts, stars, combo) = both[0];
        let fc = both[1].0;
        let max_combo = self.played_combo.unwrap_or(combo);
        let k = self.bonus.factor;
        Some(Breakdown {
            pp: (parts[0] + parts[1]) * k,
            difficulty: parts[0] * k,
            accuracy: parts[1] * k,
            if_fc: (fc[0] + fc[1]) * k,
            if_ss: (parts[2] + parts[3]) * k,
            ss_difficulty: parts[2] * k,
            ss_accuracy: parts[3] * k,
            stars,
            max_combo,
        })
    }
}

/// The accuracies song select tells the pp of, full combo, before a play.
pub const POTENTIAL: [f64; 3] = [100.0, 99.0, 98.0];

/// What a full combo of the map at `path` gives at each of `POTENTIAL`'s accuracies, with
/// `mods` at `rate` and `scroll_speed` (None where `play_pp` would be None).
pub fn potential(map: &[u8], rate: f64, mods: Mods, scroll_speed: f64) -> Option<[f64; 3]> {
    if !gives_pp(mods) {
        return None;
    }
    let b = bonus(mods);
    let play = Play {
        great: 0,
        ok: 0,
        miss: 0,
        max_combo: 0,
        rate,
        mods,
        scroll_speed,
        seed: 0,
        half: Default::default(),
    };
    let merged = rules::unstacked(map);
    let bytes = merged.as_ref().map_or(map, |m| &m.0[..]);
    let mut out = [0.0; 3];
    let asked = POTENTIAL.map(Hits::Accuracy);
    for (pp, (parts, ..)) in out.iter_mut().zip(rules::parts(bytes, &play, &b, &asked)?) {
        *pp = (parts[0] + parts[1]) * b.factor;
    }
    Some(out)
}

/// Computed full-combo pp and effective star rating for one `(map, rate, mods, scroll_speed)` key.
type PotentialResult = (Option<[f64; 3]>, Option<f64>);

/// `potential` (and the matching star rating) for the selected map, worked out on a thread of its
/// own and kept per map, speed, mods and scroll speed, so changing them back and forth costs
/// nothing. Only the latest map asked about is worked out: the ones a run of selections passed by
/// while it was busy are dropped, not worked through one after another.
pub struct Potentials {
    tx: Sender<(PotentialKey, PathBuf)>,
    /// Each answer, or none for a map dropped before its turn (asked again if it's wanted again).
    rx: Receiver<(PotentialKey, Option<PotentialResult>)>,
    known: std::collections::HashMap<PotentialKey, PotentialResult>,
    /// Asked for and not answered yet.
    waiting: usize,
}

/// The map, the speed (in hundredths), the mods and the scroll speed (in hundredths).
type PotentialKey = (PathBuf, u32, String, u32);

impl Potentials {
    /// The worker reads the maps it is asked about with `read`.
    pub fn new(read: crate::ReadFile) -> Self {
        let (tx, jobs) = mpsc::channel::<(PotentialKey, PathBuf)>();
        let (done, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("pp-potential".into())
            .spawn(move || {
                while let Ok(mut job) = jobs.recv() {
                    // Asked about since: those before the latest aren't wanted any more.
                    while let Ok(newer) = jobs.try_recv() {
                        if done.send((job.0, None)).is_err() {
                            return;
                        }
                        job = newer;
                    }
                    let (key, path) = job;
                    let (rate, scroll) = (key.1 as f64 / 100.0, key.3 as f64 / 100.0);
                    let mods = Mods::parse_set(&key.2);
                    let res = std::panic::catch_unwind(|| {
                        read(&path).map(|map| {
                            let pp = potential(&map, rate, mods, scroll);
                            let stars = crate::stars::star_rating_for(&map, rate, mods, scroll);
                            (pp, stars)
                        })
                    })
                    .ok()
                    .flatten()
                    .unwrap_or((None, None));
                    if done.send((key, Some(res))).is_err() {
                        return;
                    }
                }
            })
            .expect("spawn pp worker");
        Potentials {
            tx,
            rx,
            known: std::collections::HashMap::new(),
            waiting: 0,
        }
    }
}

impl Potentials {
    /// The answer for these, once it's there (asked for the first time it isn't).
    pub fn get(
        &mut self,
        path: &Path,
        rate: f64,
        mods: Mods,
        scroll_speed: f64,
    ) -> Option<[f64; 3]> {
        self.get_with_stars(path, rate, mods, scroll_speed).0
    }

    /// Both full-combo pp and effective star rating for these, once worked out.
    pub fn get_with_stars(
        &mut self,
        path: &Path,
        rate: f64,
        mods: Mods,
        scroll_speed: f64,
    ) -> (Option<[f64; 3]>, Option<f64>) {
        let key = self.take_in(path, rate, mods, scroll_speed);
        match self.known.get(&key) {
            Some(res) => *res,
            None => {
                self.known.insert(key.clone(), (None, None));
                self.waiting += 1;
                let _ = self.tx.send((key, path.to_path_buf()));
                (None, None)
            }
        }
    }

    /// The answer for these if it's known already, without asking for it: while the selection
    /// hasn't settled on a map yet.
    pub fn known(
        &mut self,
        path: &Path,
        rate: f64,
        mods: Mods,
        scroll_speed: f64,
    ) -> Option<[f64; 3]> {
        let key = self.take_in(path, rate, mods, scroll_speed);
        self.known.get(&key).and_then(|(pp, _)| *pp)
    }

    /// Whether an answer is still on its way.
    pub fn is_busy(&self) -> bool {
        self.waiting > 0
    }

    /// Takes in the answers that came, and gives the key for these.
    fn take_in(&mut self, path: &Path, rate: f64, mods: Mods, scroll_speed: f64) -> PotentialKey {
        while let Ok((key, res)) = self.rx.try_recv() {
            self.waiting = self.waiting.saturating_sub(1);
            match res {
                Some(res) => {
                    self.known.insert(key, res);
                }
                None => {
                    self.known.remove(&key);
                }
            }
        }
        (
            path.to_path_buf(),
            (rate * 100.0).round() as u32,
            mods.list().join(","),
            (scroll_speed * 100.0).round() as u32,
        )
    }
}

/// The pp of a play while it is played, like osu!'s pp counter: what the notes judged so far
/// are worth. Worked out on a thread of its own (the map's difficulty is walked note by note),
/// so the game only hands it the counts and reads the latest answer.
pub struct Live {
    tx: Sender<Counts>,
    rx: Receiver<(Counts, f64)>,
    sent: Counts,
    /// The latest answer, and the counts it is for.
    pp: Option<(Counts, f64)>,
    /// The thread is gone (the map didn't load): no answer is coming.
    ended: bool,
}

/// GREATs, OKs, misses and the max combo.
type Counts = (u32, u32, u32, u32);

impl Live {
    /// None for plays that get no pp (`gives_pp`). Its thread reads the map at `path` with
    /// `read`. shortcut: it counts the notes of a stack apart and the note speeds' whole gain
    /// with Maze (`rules`), so a play's pp can end below the last it showed; walk the merged map
    /// and work the cut out alongside if that ever matters.
    pub fn start(
        path: PathBuf,
        read: crate::ReadFile,
        rate: f64,
        mods: Mods,
        scroll_speed: f64,
        seed: u64,
        half_rule: crate::mods::HalfRule,
    ) -> Option<Live> {
        if !gives_pp(mods) {
            return None;
        }
        let (tx, jobs) = mpsc::channel::<Counts>();
        let (done, rx) = mpsc::channel();
        let b = bonus(mods);
        let played = rules::formula_of(mods, &b.cancelled, b.memory);
        let formula = formula_mods(played, scroll_speed);
        let k = b.factor;
        let play = Play {
            great: 0,
            ok: 0,
            miss: 0,
            max_combo: 0,
            rate,
            mods,
            scroll_speed,
            seed,
            half: half_rule,
        };
        std::thread::Builder::new()
            .name("live pp".into())
            .spawn(move || {
                let Some(map) =
                    read(&path).and_then(|map| rules::formula_map(&map, &play, played, &b.sv))
                else {
                    return;
                };
                let fresh = || {
                    TaikoGradualPerformance::new(
                        Difficulty::new().mods(formula.clone()).clock_rate(rate),
                        &map,
                    )
                    .ok()
                };
                let Some(mut gradual) = fresh() else { return };
                // Notes the calculator has walked past.
                let mut walked = 0usize;
                let mut last = 0.0;
                while let Ok(mut c) = jobs.recv() {
                    // Only the latest counts matter.
                    while let Ok(newer) = jobs.try_recv() {
                        c = newer;
                    }
                    let judged = (c.0 + c.1 + c.2) as usize;
                    // A replay seeked back: walk the map again from the start.
                    if judged < walked {
                        let Some(g) = fresh() else { return };
                        gradual = g;
                        walked = 0;
                        last = 0.0;
                    }
                    let judged = judged.min(walked + gradual.len());
                    if judged == walked {
                        if done.send((c, last)).is_err() {
                            return;
                        }
                        continue;
                    }
                    let mut state = TaikoScoreState::new();
                    state.max_combo = c.3;
                    state.hitresults.n300 = c.0;
                    state.hitresults.n100 = c.1;
                    state.hitresults.misses = c.2;
                    let attrs = gradual.nth(state, judged - walked - 1);
                    walked = judged;
                    if let Some(a) = attrs {
                        last = a.pp * k;
                    }
                    if done.send((c, last)).is_err() {
                        return;
                    }
                }
            })
            .ok()?;
        Some(Live {
            tx,
            rx,
            sent: (u32::MAX, 0, 0, 0),
            pp: None,
            ended: false,
        })
    }

    /// Hands over the play's counts (when they changed) and returns the latest pp worked out.
    pub fn update(&mut self, great: u32, ok: u32, miss: u32, max_combo: u32) -> Option<f64> {
        let counts = (great, ok, miss, max_combo);
        if counts != self.sent {
            self.sent = counts;
            let _ = self.tx.send(counts);
        }
        loop {
            match self.rx.try_recv() {
                Ok(pp) => self.pp = Some(pp),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.ended = true;
                    break;
                }
            }
        }
        self.pp.map(|(_, pp)| pp)
    }

    /// Whether the pp returned is for the counts last handed over.
    #[cfg(any(test, feature = "testing"))]
    pub fn is_current(&self) -> bool {
        self.pp.is_some_and(|(c, _)| c == self.sent)
    }

    /// Whether an answer is still on its way: counts were handed over, the one returned isn't
    /// for them yet and the thread still works.
    #[cfg(any(test, feature = "testing"))]
    pub fn is_busy(&self) -> bool {
        self.sent.0 != u32::MAX && !self.is_current() && !self.ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosu_pp::taiko::TaikoPerformance;

    #[test]
    fn own_mods_scale_pp_and_osu_ones_go_to_the_formula() {
        assert_eq!(custom_factor(Mods::parse("HD,HR,DT,NF")), 1.0);
        assert!((custom_factor(Mods::parse("HD,CH")) - Mod::SvChaos.multiplier()).abs() < 1e-12);
        assert_eq!(
            custom_factor(Mods::parse("HA")),
            1.0,
            "Half's pp go by the notes it leaves"
        );
    }

    #[test]
    fn stacked_mods_stop_adding_pp() {
        let every = Mods::parse("BL,BO,CL,CH,DY,LI,LG,MW,PT,RL,SK,SN,SP");
        assert_eq!(custom_factor(every), MAX_CUSTOM_FACTOR);
        assert_eq!(
            custom_factor(Mods::parse("NB")),
            Mod::NoFinishers.multiplier(),
            "only adding has a ceiling"
        );
    }

    #[test]
    fn half_counts_the_notes_it_leaves() {
        let dir = std::env::temp_dir().join(format!("taiko-rs-pp-half-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("map.osu");
        let mut text = String::from(
            "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:5\nOverallDifficulty:5\nApproachRate:5\nSliderMultiplier:1.4\nSliderTickRate:1\n\n[TimingPoints]\n0,400,4,1,0,100,1,0\n\n[HitObjects]\n",
        );
        for k in 0..800 {
            text += &format!(
                "256,192,{},1,{},0:0:0:0:\n",
                1000 + k * 100,
                if k % 3 == 0 { 2 } else { 0 }
            );
        }
        std::fs::write(&path, text).unwrap();
        let (none, half) = (Mods::NONE, Mods::parse("HA"));
        let full =
            crate::stars::star_rating_for(&std::fs::read(&path).unwrap(), 1.0, none, 1.0).unwrap();
        let cut =
            crate::stars::star_rating_for(&std::fs::read(&path).unwrap(), 1.0, half, 1.0).unwrap();
        assert!(cut < full * 0.8, "{cut} of {full}");
        let play = Play {
            great: 400,
            ok: 0,
            miss: 0,
            max_combo: 400,
            rate: 1.0,
            mods: half,
            scroll_speed: 1.0,
            seed: 0,
            half: Default::default(),
        };
        let b = breakdown(&std::fs::read(&path).unwrap(), &play).unwrap();
        assert_eq!(b.max_combo, 400);
        // The game plays the same notes.
        let game = crate::sim::Game::with_mods(
            crate::beatmap::load_text(&std::fs::read_to_string(&path).unwrap(), false).unwrap(),
            std::sync::Arc::new(crate::sim::Silence),
            None,
            half,
        );
        assert_eq!(game.map().notes.len(), 400);
        assert!((b.stars - cut).abs() < 1e-9);
        assert!(
            (b.pp - b.if_ss).abs() < 1e-6,
            "400 GREATs are all of what's left"
        );
        assert!(
            b.pp < play_pp(
                &std::fs::read(&path).unwrap(),
                &Play {
                    great: 800,
                    max_combo: 800,
                    mods: none,
                    ..play
                }
            )
            .unwrap()
        );
        // Colours count too, and Random goes by its seed.
        let random = |seed| {
            crate::stars::star_rating_played(
                &std::fs::read(&path).unwrap(),
                1.0,
                Mods::parse("RD"),
                1.0,
                seed,
                Default::default(),
            )
            .unwrap()
        };
        assert!(random(1) != full && random(1) != random(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn relax_gets_pp_for_its_own_lesser_difficulty_and_autoplay_gets_none() {
        let dir = std::env::temp_dir().join(format!("taiko-rs-pp-rx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("map.osu");
        let mut text = String::from(
            "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:5\nOverallDifficulty:6\nApproachRate:5\nSliderMultiplier:1.4\nSliderTickRate:1\n\n[TimingPoints]\n0,300,4,1,0,100,1,0\n\n[HitObjects]\n",
        );
        for k in 0..400 {
            let sound = if k % 3 == 0 { 2 } else { 0 };
            text += &format!("256,192,{},1,{sound},0:0:0:0:\n", 1000 + k * 150);
        }
        std::fs::write(&path, text).unwrap();
        let play = |mods: &str, scroll_speed: f64| Play {
            great: 400,
            ok: 0,
            miss: 0,
            max_combo: 400,
            rate: 1.0,
            mods: Mods::parse(mods),
            scroll_speed,
            seed: 0,
            half: Default::default(),
        };
        let usual = play_pp(&std::fs::read(&path).unwrap(), &play("", 1.0)).unwrap();
        let relax = play_pp(&std::fs::read(&path).unwrap(), &play("RX", 1.0)).unwrap();
        assert!(relax > 0.0 && relax < usual, "{relax} against {usual}");
        // At another scroll speed too (the mods go another way into the formula).
        let slow = play_pp(&std::fs::read(&path).unwrap(), &play("RX", 0.8)).unwrap();
        let usual_slow = play_pp(&std::fs::read(&path).unwrap(), &play("", 0.8)).unwrap();
        assert!(
            slow > 0.0 && slow < usual_slow,
            "{slow} against {usual_slow}"
        );
        assert_eq!(
            play_pp(&std::fs::read(&path).unwrap(), &play("AT", 1.0)),
            None
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_prepared_map_gives_any_counts_what_a_fresh_one_would() {
        let mut text = String::from(
            "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:5\nOverallDifficulty:6\nApproachRate:5\nSliderMultiplier:1.4\nSliderTickRate:1\n\n[TimingPoints]\n0,300,4,1,0,100,1,0\n\n[HitObjects]\n",
        );
        for k in 0..300 {
            let sound = if k % 3 == 0 { 2 } else { 0 };
            text += &format!("256,192,{},1,{sound},0:0:0:0:\n", 1000 + k * 140);
            // A note on top of the last one: merged away as a stack.
            if k % 7 == 0 {
                text += &format!("256,192,{},1,0,0:0:0:0:\n", 1000 + k * 140 + 5);
            }
        }
        for (mods, rate) in [("", 1.0), ("DT", 1.5), ("SL,MZ", 1.0), ("HD,FL,HR", 1.2)] {
            let play = |great, ok, miss, max_combo| Play {
                great,
                ok,
                miss,
                max_combo,
                rate,
                mods: Mods::parse(mods),
                scroll_speed: 1.1,
                seed: 3,
                half: Default::default(),
            };
            let ready = prepare(text.as_bytes(), &play(0, 0, 0, 0)).expect(mods);
            for q in [
                play(340, 0, 0, 340),
                play(300, 25, 15, 90),
                play(0, 0, 340, 0),
            ] {
                assert!(ready.is_for(&q));
                assert_eq!(
                    ready.breakdown(&q),
                    breakdown(text.as_bytes(), &q),
                    "{mods} {}/{}/{}",
                    q.great,
                    q.ok,
                    q.miss
                );
            }
            assert!(!ready.is_for(&Play {
                rate: rate + 0.1,
                ..play(1, 0, 0, 1)
            }));
        }
    }

    #[test]
    fn a_play_gets_pp_from_its_map() {
        let dir = std::env::temp_dir().join(format!("taiko-rs-pp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("map.osu");
        let mut text = String::from(
            "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:5\nOverallDifficulty:6\nApproachRate:5\nSliderMultiplier:1.4\nSliderTickRate:1\n\n[TimingPoints]\n0,300,4,1,0,100,1,0\n\n[HitObjects]\n",
        );
        for k in 0..400 {
            let sound = if k % 3 == 0 { 2 } else { 0 };
            text += &format!("256,192,{},1,{sound},0:0:0:0:\n", 1000 + k * 150);
        }
        std::fs::write(&path, text).unwrap();
        let play = Play {
            great: 400,
            ok: 0,
            miss: 0,
            max_combo: 400,
            rate: 1.0,
            mods: Mods::NONE,
            scroll_speed: 1.0,
            seed: 0,
            half: Default::default(),
        };
        let ss = play_pp(&std::fs::read(&path).unwrap(), &play).unwrap();
        assert!(ss > 1.0, "{ss}");
        let worse = play_pp(
            &std::fs::read(&path).unwrap(),
            &Play {
                great: 360,
                ok: 30,
                miss: 10,
                max_combo: 200,
                ..play
            },
        )
        .unwrap();
        assert!(worse < ss);
        assert!(
            play_pp(
                &std::fs::read(&path).unwrap(),
                &Play {
                    mods: Mods::parse("HR"),
                    ..play
                }
            )
            .unwrap()
                > ss
        );
        assert!(play_pp(&std::fs::read(&path).unwrap(), &Play { rate: 1.5, ..play }).unwrap() > ss);
        assert!(
            play_pp(
                &std::fs::read(&path).unwrap(),
                &Play {
                    mods: Mods::parse("AT"),
                    ..play
                }
            )
            .is_none()
        );

        let b = breakdown(
            &std::fs::read(&path).unwrap(),
            &Play {
                great: 360,
                ok: 30,
                miss: 10,
                max_combo: 200,
                ..play
            },
        )
        .unwrap();
        assert!((b.pp - worse).abs() < 1e-9);
        assert!(
            b.pp < b.if_fc && b.if_fc < b.if_ss && (b.if_ss - ss).abs() < 1e-9,
            "{b:?}"
        );
        assert!(b.difficulty > 0.0 && b.accuracy > 0.0 && b.max_combo == 400);

        // Before a play: SS, 99% and 98% full combos, the SS the same as the play's.
        let [p100, p99, p98] =
            potential(&std::fs::read(&path).unwrap(), 1.0, Mods::NONE, 1.0).unwrap();
        assert!(
            (p100 - ss).abs() < 1e-6 && p100 > p99 && p99 > p98,
            "{p100} {p99} {p98}"
        );
        assert!(
            potential(
                &std::fs::read(&path).unwrap(),
                1.5,
                Mods::parse("HR,DT"),
                1.0
            )
            .unwrap()[1]
                > p99
        );
        assert!(potential(&std::fs::read(&path).unwrap(), 1.0, Mods::parse("AT"), 1.0).is_none());
        let mut worker = Potentials::new(|p| std::fs::read(p).ok());
        let got = (0..1000).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            worker.get(&path, 1.0, Mods::NONE, 1.0)
        });
        assert_eq!(got, Some([p100, p99, p98]));
        assert!(!worker.is_busy());

        // `get_with_stars` returns the matching star rating too, including for unranked mods.
        let bytes = std::fs::read(&path).unwrap();
        let nomod_stars = crate::stars::star_rating_for(&bytes, 1.0, Mods::NONE, 1.0).unwrap();
        let dt_stars = crate::stars::star_rating_for(&bytes, 1.5, Mods::NONE, 1.0).unwrap();
        let (pp_nomod, sr_nomod) = worker.get_with_stars(&path, 1.0, Mods::NONE, 1.0);
        assert_eq!(pp_nomod, Some([p100, p99, p98]));
        assert!((sr_nomod.unwrap() - nomod_stars).abs() < 1e-6);

        let dt_res = (0..1000).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let res = worker.get_with_stars(&path, 1.5, Mods::NONE, 1.0);
            res.1.map(|sr| (res.0, sr))
        });
        let (pp_dt, sr_dt) = dt_res.expect("DT potential and stars");
        assert!(pp_dt.is_some());
        assert!((sr_dt - dt_stars).abs() < 1e-6);
        assert!(sr_dt > sr_nomod.unwrap());

        let at_sr = (0..1000).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            worker.get_with_stars(&path, 1.0, Mods::parse("AT"), 1.0).1
        });
        assert!(at_sr.is_some(), "unranked mods still report stars");
        assert_eq!(
            worker.get_with_stars(&path, 1.0, Mods::parse("AT"), 1.0).0,
            None
        );

        // A run of selections: the ones passed by while the worker was busy are dropped, the
        // latest is worked out, and a dropped one is asked again when it's wanted again.
        // Hold the first load with a gate instead of a sleep so the worker can't finish 1.0 and
        // pick up 1.1 before 1.2 arrives on a slow runner.
        type Gate = (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);
        static GATE: std::sync::Mutex<Option<Gate>> = std::sync::Mutex::new(None);
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        *GATE.lock().unwrap() = Some((started_tx, release_rx));
        let mut slow = Potentials::new(|p| {
            if let Some((started, release)) = GATE.lock().unwrap().take() {
                let _ = started.send(());
                let _ = release.recv();
            }
            std::fs::read(p).ok()
        });
        assert_eq!(slow.get(&path, 1.0, Mods::NONE, 1.0), None);
        started_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the worker starts the first load");
        assert_eq!(slow.get(&path, 1.1, Mods::NONE, 1.0), None);
        assert_eq!(slow.get(&path, 1.2, Mods::NONE, 1.0), None);
        release_tx.send(()).unwrap();
        let latest = (0..1000).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            slow.get(&path, 1.2, Mods::NONE, 1.0)
        });
        assert!(latest.is_some(), "the latest worked out");
        for _ in 0..1000 {
            if !slow.is_busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            slow.known(&path, 1.0, Mods::NONE, 1.0);
        }
        // The first answered too: worked out, or dropped if the worker hadn't begun on it.
        assert!(!slow.is_busy());
        assert_eq!(
            slow.known(&path, 1.1, Mods::NONE, 1.0),
            None,
            "the one passed by was dropped"
        );
        let again = (0..1000).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            slow.get(&path, 1.1, Mods::NONE, 1.0)
        });
        assert!(again.is_some(), "asked again, worked out");

        // The live counter climbs as notes are hit and ends where the whole play's pp is.
        let mut live = Live::start(
            path.clone(),
            |p| std::fs::read(p).ok(),
            1.0,
            Mods::NONE,
            1.0,
            0,
            Default::default(),
        )
        .unwrap();
        let read = |live: &mut Live, n: u32| {
            for _ in 0..1000 {
                let pp = live.update(n, 0, 0, n);
                if live.is_current() {
                    return pp.unwrap();
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("no live pp");
        };
        let half = read(&mut live, 200);
        let all = read(&mut live, 400);
        assert!(half > 0.0 && half < all, "{half} {all}");
        assert!((all - ss).abs() / ss < 0.01, "{all} vs {ss}");
        // Seeking back (a replay) works it out again from the start.
        assert!((read(&mut live, 200) - half).abs() < 1e-9);
        assert!(
            Live::start(
                path.clone(),
                |p| std::fs::read(p).ok(),
                1.0,
                Mods::parse("AT"),
                1.0,
                0,
                Default::default()
            )
            .is_none()
        );

        // Scroll speed: HR's faster notes slowed back down are worth about nomod's reading, not
        // HR's; the usual speed is exactly what it always was; faster notes are worth more.
        let hr = Play {
            mods: Mods::parse("HR"),
            ..play
        };
        let hr_pp = play_pp(&std::fs::read(&path).unwrap(), &hr).unwrap();
        let hr_slow = play_pp(
            &std::fs::read(&path).unwrap(),
            &Play {
                scroll_speed: 0.5,
                ..hr
            },
        )
        .unwrap();
        assert!(hr_slow < hr_pp, "{hr_slow} vs {hr_pp}");
        assert!(
            play_pp(
                &std::fs::read(&path).unwrap(),
                &Play {
                    scroll_speed: 1.5,
                    ..play
                }
            )
            .unwrap()
                > ss
        );
        let bits =
            TaikoPerformance::new(crate::stars::load(&std::fs::read(&path).unwrap()).unwrap())
                .mods(16u32)
                .n300(400)
                .calculate()
                .unwrap()
                .pp;
        assert!(
            (hr_pp - bits).abs() < 1e-9,
            "the usual speed changes nothing"
        );
        // The lazer form of HR at a scroll speed of exactly 1 is HR.
        let lazer_one =
            TaikoPerformance::new(crate::stars::load(&std::fs::read(&path).unwrap()).unwrap())
                .mods(formula_mods(Mods::parse("HR"), 1.0 + 1e-3))
                .n300(400)
                .calculate()
                .unwrap()
                .pp;
        assert!(
            (lazer_one - bits).abs() / bits < 0.01,
            "{lazer_one} vs {bits}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
