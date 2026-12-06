//! Mods: osu!'s (EZ, HR, HD, FL, DT...), lazer's taiko extras and taiko.rs's own (scroll speed
//! tricks, SV experiments, visual tricks, note paths, playfield moves and copies). A set of them is a bit mask; each has a two-letter acronym used in
//! the config, replays and multiplayer.

/// How Half picks the notes it takes off.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum HalfRule {
    /// Off each stream, its finest subdivision (see `half_keeps`).
    #[default]
    OnTheBeat,
    /// Every other note, plays of pp version 1 and before, replay version 3 and before.
    EveryOther,
}

impl HalfRule {
    /// The rule of a play sent with `pp_version` (`online::PP_VERSION`).
    pub fn of_pp_version(pp_version: u32) -> HalfRule {
        if pp_version >= 2 {
            HalfRule::OnTheBeat
        } else {
            HalfRule::EveryOther
        }
    }
}

/// How far from a stream's grid still counts as on it, in ms (`.osu` times are whole ms).
const GRID_TOLERANCE: f64 = 3.0;
/// Notes closer than this are a stream whatever the beat says (a map with a made-up BPM), in ms.
const ALWAYS_THINNED: f64 = 100.0;

/// Which of the notes at `times` (ascending; dons and kats) Half keeps. `beat_at`: the beat a
/// time is in, as where it starts and its length.
///
/// A stream (notes evenly spaced under a beat apart) keeps the notes on the grid twice as coarse:
/// 1/4 becomes 1/2, 1/2 becomes 1/1, 1/6 becomes 1/3. Where that isn't a grid (1/3), it goes to
/// the beat; a stream off the beat keeps every other note. Notes a beat or more apart all stay,
/// so what's left is still on the music.
pub fn half_keeps(times: &[f64], rule: HalfRule, beat_at: &dyn Fn(f64) -> (f64, f64)) -> Vec<bool> {
    if rule == HalfRule::EveryOther {
        return (0..times.len()).map(|k| k % 2 == 0).collect();
    }
    let mut keep = vec![true; times.len()];
    let gap = |k: usize| times[k + 1] - times[k];
    let mut start = 0;
    while start + 1 < times.len() {
        let spacing = gap(start);
        let mut end = start + 1;
        while end + 1 < times.len()
            && (gap(end) - spacing).abs() <= GRID_TOLERANCE.max(spacing * 0.08)
        {
            end += 1;
        }
        let (origin, beat) = beat_at(times[start]);
        let steps = (beat / spacing).round() as i64;
        if spacing < beat * 0.98 || spacing < ALWAYS_THINNED {
            let step = beat / steps.max(1) as f64;
            // The notes' places on the stream's grid, if they're on it (a grid too fine to tell
            // isn't one).
            let places: Option<Vec<i64>> = times[start..=end]
                .iter()
                .map(|t| {
                    let place = (t - origin) / step;
                    (steps >= 2
                        && step > GRID_TOLERANCE * 2.0
                        && (place - place.round()).abs() * step <= GRID_TOLERANCE)
                        .then_some(place.round() as i64)
                })
                .collect();
            for k in start..=end {
                keep[k] &= match &places {
                    Some(p) if steps % 2 == 0 => p[k - start].rem_euclid(2) == 0,
                    Some(p) => p[k - start].rem_euclid(steps) == 0,
                    None => (k - start) % 2 == 0,
                };
            }
        }
        // The note between two streams is in both.
        start = end;
    }
    keep
}

/// Every mod, in the order the mod select shows them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mod {
    // Difficulty reduction.
    Easy,
    NoFail,
    HalfTime,
    Daycore,
    Half,
    NoFinishers,
    // Difficulty increase.
    HardRock,
    SuddenDeath,
    Perfect,
    ActiveHealth,
    DoubleTime,
    Nightcore,
    Hidden,
    Flashlight,
    Precise,
    GreatOrNothing,
    // Automation and conversion.
    Relax,
    Autoplay,
    Swap,
    Random,
    ConstantSpeed,
    Alternate,
    WindUp,
    WindDown,
    AllBig,
    // Scroll speed tricks.
    Accel,
    Brake,
    Wave,
    Pulse,
    Stutter,
    SvChaos,
    Crescendo,
    Drop,
    Gearbox,
    Roulette,
    Tact,
    OdOverride,
    // SV experiments.
    AntiSv,
    HyperSv,
    Even,
    Split,
    Swing,
    Leapfrog,
    Panic,
    Mercy,
    LagSpike,
    Moonwalk,
    SnapSpeed,
    // Visual tricks.
    Sudden,
    Blink,
    Blackout,
    Spotlight,
    Colorless,
    Memory,
    Decoy,
    Party,
    Overtime,
    Liar,
    Radar,
    Echo,
    // Rails: the lane bent into a shape.
    Zigzag,
    UTurn,
    Spiral,
    Loop,
    Elbow,
    Shapeshift,
    Snake,
    Maze,
    // Playfield moves.
    Mirror,
    Tilt,
    Spin,
    Mania,
    BarrelRoll,
    FlipFlop,
    Crossfire,
    Shatter,
    Cracked,
    Crumble,
    Portal,
    Multiverse,
}

use Mod::*;

pub const ALL: [Mod; 80] = [
    Easy,
    NoFail,
    HalfTime,
    Daycore,
    Half,
    NoFinishers,
    HardRock,
    SuddenDeath,
    Perfect,
    ActiveHealth,
    DoubleTime,
    Nightcore,
    Hidden,
    Flashlight,
    Precise,
    GreatOrNothing,
    Relax,
    Autoplay,
    Swap,
    Random,
    ConstantSpeed,
    Alternate,
    WindUp,
    WindDown,
    AllBig,
    Accel,
    Brake,
    Wave,
    Pulse,
    Stutter,
    SvChaos,
    Crescendo,
    Drop,
    Gearbox,
    Roulette,
    AntiSv,
    HyperSv,
    Even,
    Split,
    Swing,
    Leapfrog,
    Panic,
    Mercy,
    LagSpike,
    Moonwalk,
    SnapSpeed,
    Sudden,
    Blink,
    Blackout,
    Spotlight,
    Colorless,
    Memory,
    Decoy,
    Party,
    Overtime,
    Liar,
    Radar,
    Echo,
    Zigzag,
    UTurn,
    Spiral,
    Loop,
    Elbow,
    Shapeshift,
    Snake,
    Maze,
    Mirror,
    Tilt,
    Spin,
    Mania,
    BarrelRoll,
    FlipFlop,
    Crossfire,
    Shatter,
    Cracked,
    Crumble,
    Portal,
    Multiverse,
    // Added later: a mod's place in this list is its bit (`Mod::bit`), so new ones go last.
    Tact,
    OdOverride,
];

/// Each mod's place in `ALL`, by the mod's discriminant: `Mod::bit` without a search.
///
/// The build fails if a mod is missing from `ALL` (it would have no bit of its own) or listed
/// there twice (saved bits would move).
const BIT_INDEX: [u8; ALL.len()] = {
    const UNSET: u8 = u8::MAX;
    let mut index = [UNSET; ALL.len()];
    let mut i = 0;
    while i < ALL.len() {
        let mod_ = ALL[i] as usize;
        // As many places as `ALL` is long: a mod left out of it lands past the end here, or
        // leaves a place unset below.
        assert!(index[mod_] == UNSET, "a mod is in ALL twice");
        index[mod_] = i as u8;
        i += 1;
    }
    let mut i = 0;
    while i < index.len() {
        assert!(index[i] != UNSET, "a mod is missing from ALL");
        i += 1;
    }
    index
};

/// Mod select columns: (title, accent colour, mods).
pub const GROUPS: [(&str, u32, &[Mod]); 8] = [
    (
        "REDUCTION",
        0x86E05A,
        &[Easy, NoFail, HalfTime, Daycore, Half, NoFinishers],
    ),
    (
        "INCREASE",
        0xEB452C,
        &[
            HardRock,
            SuddenDeath,
            Perfect,
            ActiveHealth,
            DoubleTime,
            Nightcore,
            Hidden,
            Flashlight,
            Precise,
            GreatOrNothing,
        ],
    ),
    (
        "CONVERSION",
        0x4fb4ff,
        &[
            Relax,
            Autoplay,
            Swap,
            Random,
            ConstantSpeed,
            Alternate,
            WindUp,
            WindDown,
            OdOverride,
        ],
    ),
    (
        "SCROLL",
        0xFFD34D,
        &[
            Accel, Brake, Wave, Pulse, Stutter, SvChaos, Crescendo, Gearbox, Roulette, Tact,
        ],
    ),
    (
        "SV LAB",
        0xFF8A3D,
        &[
            AntiSv, HyperSv, Even, Split, Swing, Leapfrog, Panic, Mercy, LagSpike, Moonwalk,
            SnapSpeed,
        ],
    ),
    (
        "VISUAL",
        0xc77dff,
        &[
            Sudden, Blink, Spotlight, Colorless, Decoy, Party, Overtime, Liar, Radar, Echo,
        ],
    ),
    (
        "RAILS",
        0x5ee6c8,
        &[
            Zigzag, UTurn, Spiral, Loop, Elbow, Maze, Shapeshift, Snake, Crossfire,
        ],
    ),
    (
        "PLAYFIELD",
        0xff5fa2,
        &[
            Mirror, Tilt, Spin, Mania, BarrelRoll, FlipFlop, Crumble, Portal, Multiverse,
        ],
    ),
];

/// Mods taken out of the game: no column has them, and settings, presets and lobbies drop them
/// (`Mods::playable`). Old plays and replays still read them, and pp count them as nothing.
pub const REMOVED: [Mod; 6] = [AllBig, Blackout, Memory, Shatter, Cracked, Drop];

/// Mods being reworked: they stay in the game, but a play with one gets no pp for now
/// (`Mods::in_rework`).
pub const REWORK: [Mod; 7] = [Portal, Multiverse, Mirror, Spin, SvChaos, Tact, Echo];

/// The mods with settings of their own, in the order of the mod customization's tabs.
const CUSTOMIZABLE: [Mod; 5] = [
    Mod::Random,
    Mod::Multiverse,
    Mod::Shapeshift,
    Mod::Tact,
    Mod::OdOverride,
];

/// The tabs of the mod customization: the mods with settings that are on (only those show).
pub fn customizable(mods: Mods) -> Vec<Mod> {
    CUSTOMIZABLE.into_iter().filter(|&m| mods.has(m)).collect()
}

/// Mod select keyboard navigation: the mod `dx` columns and `dy` rows from `index` (into `ALL`).
pub fn step(index: usize, dx: i32, dy: i32) -> usize {
    let m = ALL[index.min(ALL.len() - 1)];
    let (col, row) = GROUPS
        .iter()
        .enumerate()
        .find_map(|(c, g)| g.2.iter().position(|&x| x == m).map(|r| (c, r)))
        .unwrap_or((0, 0));
    let col = (col as i32 + dx).rem_euclid(GROUPS.len() as i32) as usize;
    let list = GROUPS[col].2;
    let row = (row as i32 + dy).clamp(0, list.len() as i32 - 1) as usize;
    ALL.iter().position(|&x| x == list[row]).unwrap_or(0)
}

impl Mod {
    pub fn acronym(self) -> &'static str {
        match self {
            Easy => "EZ",
            NoFail => "NF",
            HalfTime => "HT",
            Daycore => "DC",
            Half => "HA",
            NoFinishers => "NB",
            HardRock => "HR",
            SuddenDeath => "SD",
            Perfect => "PF",
            ActiveHealth => "AH",
            DoubleTime => "DT",
            Nightcore => "NC",
            Hidden => "HD",
            Flashlight => "FL",
            Precise => "PR",
            GreatOrNothing => "GN",
            Relax => "RX",
            Autoplay => "AT",
            Swap => "SW",
            Random => "RD",
            ConstantSpeed => "CS",
            Alternate => "AL",
            WindUp => "WU",
            WindDown => "WD",
            AllBig => "AB",
            Accel => "AC",
            Brake => "BR",
            Wave => "WV",
            Pulse => "PU",
            Stutter => "ST",
            SvChaos => "CH",
            Crescendo => "CC",
            Drop => "DR",
            Gearbox => "GB",
            Roulette => "RL",
            Tact => "TC",
            OdOverride => "OV",
            AntiSv => "AS",
            HyperSv => "HS",
            Even => "EV",
            Split => "SL",
            Swing => "SG",
            Leapfrog => "LF",
            Panic => "PN",
            Mercy => "MC",
            LagSpike => "LG",
            Moonwalk => "MW",
            SnapSpeed => "SR",
            Sudden => "SU",
            Blink => "BL",
            Blackout => "BO",
            Spotlight => "SP",
            Colorless => "CL",
            Memory => "MM",
            Decoy => "DY",
            Party => "PY",
            Overtime => "OT",
            Liar => "LI",
            Radar => "RA",
            Echo => "EC",
            Zigzag => "ZZ",
            UTurn => "UT",
            Spiral => "SI",
            Loop => "LP",
            Elbow => "EB",
            Shapeshift => "SS",
            Snake => "SK",
            Maze => "MZ",
            Mirror => "MR",
            Tilt => "TL",
            Spin => "SN",
            Mania => "MN",
            BarrelRoll => "BA",
            FlipFlop => "FF",
            Crossfire => "XF",
            Shatter => "SH",
            Cracked => "CK",
            Crumble => "CR",
            Portal => "PT",
            Multiverse => "MV",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Easy => "Easy",
            NoFail => "No Fail",
            HalfTime => "Half Time",
            Daycore => "Daycore",
            Half => "Half Notes",
            NoFinishers => "No Finishers",
            HardRock => "Hard Rock",
            SuddenDeath => "Sudden Death",
            Perfect => "Perfect",
            ActiveHealth => "Active Health",
            DoubleTime => "Double Time",
            Nightcore => "Nightcore",
            Hidden => "Hidden",
            Flashlight => "Flashlight",
            Precise => "Precise",
            GreatOrNothing => "Great or Nothing",
            Relax => "Relax",
            Autoplay => "Autoplay",
            Swap => "Swap",
            Random => "Random",
            ConstantSpeed => "Constant Speed",
            Alternate => "Alternate",
            WindUp => "Wind Up",
            WindDown => "Wind Down",
            AllBig => "All Big",
            Accel => "Accel",
            Brake => "Brake",
            Wave => "Wave",
            Pulse => "Pulse",
            Stutter => "Stutter",
            SvChaos => "SV Chaos",
            Crescendo => "Crescendo",
            Drop => "Drop",
            Gearbox => "Gearbox",
            Roulette => "Roulette",
            Tact => "Tact",
            OdOverride => "OD Override",
            AntiSv => "Anti-SV",
            HyperSv => "Hyper SV",
            Even => "Even",
            Split => "Split",
            Swing => "Swing",
            Leapfrog => "Leapfrog",
            Panic => "Panic",
            Mercy => "Mercy",
            LagSpike => "Lag Spike",
            Moonwalk => "Moonwalk",
            SnapSpeed => "Snap Speed",
            Sudden => "Sudden",
            Blink => "Blink",
            Blackout => "Blackout",
            Spotlight => "Spotlight",
            Colorless => "Colorless",
            Memory => "Memory",
            Decoy => "Decoy",
            Party => "Party",
            Overtime => "Overtime",
            Liar => "Liar",
            Radar => "Radar",
            Echo => "Echo",
            Zigzag => "Zigzag",
            UTurn => "U-Turn",
            Spiral => "Spiral",
            Loop => "Loop",
            Elbow => "Elbow",
            Shapeshift => "Shapeshift",
            Snake => "Snake",
            Maze => "Maze",
            Mirror => "Mirror",
            Tilt => "Tilt",
            Spin => "Spin",
            Mania => "Mania",
            BarrelRoll => "Barrel Roll",
            FlipFlop => "Flip Flop",
            Crossfire => "Crossfire",
            Shatter => "Shatter",
            Cracked => "Cracked",
            Crumble => "Crumble",
            Portal => "Portal",
            Multiverse => "Multiverse",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Easy => "Wider timing windows (OD x0.5), slower notes, a kinder HP bar.",
            NoFail => "You can't fail, whatever the HP bar says.",
            HalfTime => "0.75x speed, same pitch.",
            Daycore => "0.75x speed, lower pitch.",
            Half => "Streams lose their finest notes, on the beat. For learning hard maps.",
            NoFinishers => "Big notes become normal ones.",
            HardRock => "Tighter windows (OD x1.4), much faster notes, a stricter HP bar.",
            SuddenDeath => "The first miss fails the play.",
            Perfect => "Anything but a GREAT fails the play.",
            ActiveHealth => "Start at full HP. Misses drain it and hitting 0% fails immediately.",
            DoubleTime => "1.5x speed, same pitch.",
            Nightcore => "1.5x speed, higher pitch.",
            Hidden => "Notes fade out long before they reach the drum.",
            Flashlight => "Only a circle around the drum is lit; it shrinks at 100 and 200 combo.",
            Precise => "OD +2.",
            GreatOrNothing => "An OK counts as a miss (but doesn't fail you).",
            Relax => {
                "Colours don't matter: any key hits any note. Has its own leaderboards and pp."
            }
            Autoplay => "Watch the map play itself.",
            Swap => "Dons become kats and kats become dons.",
            Random => "Every note gets a random colour.",
            ConstantSpeed => "All notes scroll at one speed: no SV changes.",
            Alternate => "Hands must alternate; either may follow a finisher, drumroll or swell.",
            WindUp => "The song speeds up from 1.0x to 1.5x of your speed.",
            WindDown => "The song slows down from 1.0x to 0.75x of your speed.",
            AllBig => "Every don and kat is a big note.",
            Accel => "Notes start slow and rush in near the drum.",
            Brake => "Notes fly in fast and brake near the drum.",
            Wave => "Note speed swells and falls along the song.",
            Pulse => "Notes jump forward on every beat.",
            Stutter => "Notes freeze for half a beat, then catch up.",
            SvChaos => "Every note gets its own speed (+-30%): they overtake each other.",
            Crescendo => "Notes speed up steadily over the map, from 0.8x to 1.6x.",
            Drop => "Notes freeze two beats before every kiai, then slam in 1.4x faster.",
            Gearbox => "Every beat of a bar shifts up a gear (+15%); the next bar starts over.",
            Roulette => "Every 4 bars a random speed (0.5x-2x); a marker shows where it changes.",
            Tact => "Notes crawl through each bar, then rush to where they belong (C: how often).",
            OdOverride => "Play at the OD you pick, 0 to 20 (C: which). Not saved.",
            AntiSv => "The map's speed changes are turned upside down: 2x becomes 0.5x.",
            HyperSv => "The map's speed changes are exaggerated: 1.5x becomes 2.25x.",
            Even => "Notes are evenly spaced: bursts fly in fast, slow parts crawl. Play by ear.",
            Split => "Dons are 20% faster and kats 15% slower: colours overtake each other.",
            Swing => "Notes on the beat are faster, notes between beats slower.",
            Leapfrog => "Every other note is faster: pairs swap places on the way in.",
            Panic => "Every miss makes notes 15% faster for 4 seconds; misses stack.",
            Mercy => "Every miss slows notes down for a few seconds.",
            LagSpike => "The lane freezes now and then, then skips ahead. Like a bad stream.",
            Moonwalk => "On every bar the notes slide backwards for a moment.",
            SnapSpeed => {
                "Speed by rhythm: 1/3s slower, 1/6s faster, 1/8s a bit faster than the rest."
            }
            Sudden => "Notes only show up close to the drum.",
            Blink => "Approaching notes vanish on the second half of every beat.",
            Blackout => "Kiai time turns the lights off: only the drum stays lit.",
            Spotlight => "Flashlight whose circle breathes with the beat.",
            Colorless => "Dons and kats look the same. Play by ear and memory.",
            Memory => "Notes are only shown for the first 15 seconds.",
            Decoy => {
                "See-through fake notes fly in between the real ones and vanish before the drum."
            }
            Overtime => "It's me.",
            Liar => {
                "Far off, triplets are spaced like 1/4s; their real spacing shows near the drum."
            }
            Radar => {
                "The lane is dark: a beam sweeps it every other beat and lights notes up as it passes."
            }
            Echo => {
                "Notes are grey; the next bar shows in colour under the lane, a cursor running along it."
            }
            Party => {
                "Everything flashy at once; notes pulse to their own rhythm, 1/4s four times a beat."
            }
            Zigzag => "The lane zigzags across the screen.",
            UTurn => "Notes come in along the top, make a U-turn and come back to the drum.",
            Spiral => "The lane coils into a spiral; notes wind their way in.",
            Loop => "The lane has a loop-the-loop in the middle.",
            Elbow => "Notes fall from the top and turn into the lane at a corner.",
            Shapeshift => {
                "Every few bars the lane bends into another rails shape (C: how often, which order)."
            }
            Snake => {
                "Streams slither along the lane, triplets the other way; 1/1 notes fly straight."
            }
            Maze => "The lane winds round corner after corner across the whole screen to the drum.",
            Mirror => "The lane is flipped: notes come from the left.",
            Tilt => "The lane rocks from side to side with the beat.",
            Spin => "The lane moves to the middle and turns full circle every 24 seconds.",
            Mania => "The lane stands up: notes fall down onto the drum.",
            BarrelRoll => "Every kiai starts with a full spin of the lane.",
            FlipFlop => "Every 8 bars the lane flips over to the other side.",
            Crossfire => {
                "The drum sits in the middle: kats come from the left, dons from the right."
            }
            Shatter => {
                "The lane breaks into pieces that slide apart and back; further where streams are."
            }
            Cracked => {
                "Every miss cracks the lane and knocks a piece out of line; 50 hits mend it."
            }
            Crumble => {
                "Hits knock pieces out of the lane, harder as the combo grows; a miss puts them back."
            }
            Portal => "Notes dive into one portal and come out of another; they move every 8 bars.",
            Multiverse => {
                "Eight playfields circle about, each with its own look and mods (C sets them up)."
            }
        }
    }

    /// Score multiplier: osu!'s for its mods, and on the same scale for taiko.rs's own by how
    /// much harder they make a map to read or play (HR's 1.06 is "clearly harder", DT's 1.12
    /// "a lot"). Mods that help score below 1; ones that only look different stay at 1.
    pub fn multiplier(self) -> f64 {
        match self {
            Easy | NoFail => 0.5,
            HalfTime | Daycore => 0.3,
            Half => 0.5,
            NoFinishers | ConstantSpeed | Mercy => 0.9,
            WindDown => 0.85,
            HardRock | Hidden | Precise => 1.06,
            DoubleTime | Nightcore | Flashlight | Multiverse => 1.12,
            Spotlight | Blackout | Memory | Colorless => 1.1,
            // Hard to read or to play: notes that lie about where or when they'll arrive.
            SvChaos | Even => 1.08,
            Sudden | Blink | Decoy | Liar | Radar | Echo | Alternate | WindUp | Stutter
            | Roulette | HyperSv | Split | Leapfrog | LagSpike | Moonwalk | Tact => 1.06,
            Spiral | Maze | Shapeshift | Spin | Portal => 1.06,
            // Noticeably harder.
            GreatOrNothing | Random | Accel | Brake | Pulse | Crescendo | Drop | Gearbox
            | AntiSv | Swing | Panic | SnapSpeed => 1.04,
            UTurn | Loop | Snake | FlipFlop | Crossfire | Shatter | Crumble => 1.04,
            // A little harder: the lane moves or bends, the notes read as usual.
            AllBig | Wave | Zigzag | Elbow | Mirror | Tilt | Mania | BarrelRoll | Cracked
            | Party => 1.02,
            _ => 1.0,
        }
    }

    /// Mods this one can't be combined with.
    fn conflicts(self) -> &'static [Mod] {
        match self {
            Easy => &[HardRock],
            HardRock => &[Easy],
            NoFail => &[SuddenDeath, Perfect, ActiveHealth, Relax, Autoplay],
            SuddenDeath => &[NoFail, Perfect, ActiveHealth, Relax, Autoplay],
            Perfect => &[NoFail, SuddenDeath, ActiveHealth, Relax, Autoplay],
            ActiveHealth => &[NoFail, SuddenDeath, Perfect, Relax, Autoplay],
            HalfTime | Daycore | DoubleTime | Nightcore => {
                &[HalfTime, Daycore, DoubleTime, Nightcore, WindUp, WindDown]
            }
            WindUp | WindDown => &[HalfTime, Daycore, DoubleTime, Nightcore, WindUp, WindDown],
            Relax => &[
                Autoplay,
                NoFail,
                SuddenDeath,
                Perfect,
                ActiveHealth,
                Alternate,
            ],
            Autoplay => &[Relax, NoFail, SuddenDeath, Perfect, ActiveHealth, Alternate],
            Alternate => &[Relax, Autoplay],
            Swap => &[Random],
            Random => &[Swap],
            NoFinishers => &[AllBig],
            AllBig => &[NoFinishers],
            Accel => &[Brake],
            Brake => &[Accel],
            // They all move notes in steps with the beat: one at a time.
            Pulse => &[Stutter, Tact],
            Stutter => &[Pulse, Tact],
            Tact => &[Pulse, Stutter],
            Hidden => &[Sudden, Memory, Radar],
            Sudden => &[Hidden, Memory, Radar],
            Memory => &[Hidden, Sudden, Radar],
            Flashlight => &[Spotlight, Multiverse, Radar],
            Spotlight => &[Flashlight, Multiverse, Radar],
            // Radar decides when far notes show and lights the whole lane: nothing else may hide
            // them or keep the light to one spot. Its window-sized lanes are Multiverse's own.
            Radar => &[
                Hidden, Sudden, Memory, Flashlight, Spotlight, Blackout, Multiverse,
            ],
            // Echo's bar sits under the lane: nothing may move the lane over it. Colorless does
            // its grey already, and Multiverse's colours are what the windows go by.
            Echo => &[
                Colorless, Multiverse, Spin, Mania, Zigzag, UTurn, Spiral, Loop, Elbow, Maze,
                Shapeshift,
            ],
            // The map's own speeds are what these bend, so they don't mix with each other or
            // with one speed for everything.
            ConstantSpeed => &[AntiSv, HyperSv],
            AntiSv => &[HyperSv, ConstantSpeed],
            HyperSv => &[AntiSv, ConstantSpeed],
            Panic => &[Mercy],
            Mercy => &[Panic],
            Spin => &[
                Mania, Zigzag, UTurn, Spiral, Loop, Elbow, Maze, Shapeshift, Multiverse, Crossfire,
                Echo,
            ],
            Mania => &[
                Spin, Zigzag, UTurn, Spiral, Loop, Elbow, Maze, Shapeshift, Multiverse, Crossfire,
                Echo,
            ],
            Zigzag | UTurn | Spiral | Loop | Elbow | Maze | Shapeshift => &[
                Zigzag, UTurn, Spiral, Loop, Elbow, Maze, Shapeshift, Mania, Spin, Multiverse,
                Crossfire, Echo,
            ],
            // The drum in the middle, a lane each way: nothing else may move the drum, bend the
            // lane or break it into pieces.
            Crossfire => &[
                Spin, Mania, Zigzag, UTurn, Spiral, Loop, Elbow, Maze, Shapeshift, Multiverse,
                Shatter, Cracked, Crumble, Portal,
            ],
            Shatter | Portal => &[Crossfire],
            // Its playfields are small windows side by side: nothing may move them off their
            // spots, light only one of them or take its colours away.
            Tilt | BarrelRoll => &[Multiverse],
            Colorless => &[Multiverse, Echo],
            Blackout => &[Multiverse, Radar],
            Multiverse => &[
                Spin, Mania, Tilt, BarrelRoll, Zigzag, UTurn, Spiral, Loop, Elbow, Maze,
                Shapeshift, Colorless, Flashlight, Spotlight, Blackout, Crossfire, Radar, Echo,
            ],
            Cracked => &[Crumble, Crossfire],
            Crumble => &[Cracked, Crossfire],
            _ => &[],
        }
    }

    /// How much harder this mod makes a map to play, for the shuffle (`Mods::shuffle`): easier
    /// mods count against the rest. `None`: never shuffled in (nobody plays, the play just ends
    /// early, or there's nothing left to read).
    fn shuffle_cost(self) -> Option<i32> {
        Some(match self {
            Autoplay | Relax | SuddenDeath | Perfect | ActiveHealth | GreatOrNothing | Memory
            | Overtime | OdOverride => {
                return None;
            }
            Half => -3,
            Easy | HalfTime | Daycore => -2,
            NoFail | NoFinishers | ConstantSpeed | WindDown | Mercy => 0,
            DoubleTime | Nightcore | Flashlight | Spotlight | Colorless => 3,
            HardRock | Hidden | Sudden | Blink | Decoy | Radar | Echo | Random | Alternate
            | WindUp => 2,
            Stutter | SvChaos | Roulette | HyperSv | Even | Split | Leapfrog | Panic | LagSpike
            | Moonwalk | Tact => 2,
            Spiral | Maze | Shapeshift | Spin | FlipFlop | Portal | Multiverse => 2,
            _ => 1,
        })
    }

    /// Mods that hide or disguise notes: one of them at a time is plenty.
    fn obscures(self) -> bool {
        matches!(
            self,
            Hidden
                | Sudden
                | Flashlight
                | Spotlight
                | Blink
                | Colorless
                | Decoy
                | Liar
                | Radar
                | Echo
                | Multiverse
        )
    }

    /// Mods that change where and how fast notes travel.
    fn moves_notes(self) -> bool {
        GROUPS
            .iter()
            .filter(|g| ["SCROLL", "SV LAB", "RAILS", "PLAYFIELD"].contains(&g.0))
            .any(|g| g.2.contains(&self))
    }

    /// The mod's bit in `Mods`: its place in `ALL`. Looked up in a table made at compile time,
    /// since the drawing asks `Mods::has` many times a frame.
    #[inline]
    fn bit(self) -> u128 {
        1 << BIT_INDEX[self as usize]
    }

    pub fn from_acronym(s: &str) -> Option<Mod> {
        ALL.iter()
            .copied()
            .find(|m| m.acronym().eq_ignore_ascii_case(s.trim()))
    }
}

/// A set of mods.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Mods(u128);

/// Mods that change the song's speed: everyone in a lobby plays the host's, so the song stays
/// in step for all. The rest each player picks for themselves.
const SPEED: [Mod; 6] = [
    Mod::DoubleTime,
    Mod::Nightcore,
    Mod::HalfTime,
    Mod::Daycore,
    Mod::WindUp,
    Mod::WindDown,
];

impl Mod {
    /// A lobby's host picks it for everyone (it changes the song's speed).
    pub fn shared(self) -> bool {
        SPEED.contains(&self)
    }

    /// Whether it can be on in a Defense match. A team shares its lives and gold, so nothing
    /// may play for a player, spare a player the misses or end one player's run alone.
    pub fn defense_ok(self) -> bool {
        !DEFENSE_BANNED.contains(&self)
    }
}

/// Mods a Defense match can't have (see `Mod::defense_ok`).
pub const DEFENSE_BANNED: [Mod; 7] = [
    Mod::Autoplay,
    Mod::Relax,
    Mod::NoFail,
    Mod::SuddenDeath,
    Mod::Perfect,
    Mod::ActiveHealth,
    Mod::OdOverride,
];

impl Mods {
    pub const NONE: Mods = Mods(0);

    /// The mods everyone in a lobby plays with (the host's): the speed's.
    pub fn shared(self) -> Mods {
        Mods(self.0 & SPEED.iter().fold(0, |bits, m| bits | m.bit()))
    }

    /// The rest: each player's own in a lobby. OD Override too: a play with it isn't saved
    /// (see `unranked`), and the room lists it with the player's mods.
    pub fn free(self) -> Mods {
        Mods(self.0 & !self.shared().0)
    }

    /// What the host's mods make of the lobby's match: in an ordinary one just the speed's (the
    /// others are each player's own); with `host_picks` (the host took the mods for everyone)
    /// all of them but Autoplay. In Defense all of them but the ones a team can't have, for
    /// everyone, so the whole team plays the same notes. With the Maze lane on, Maze is one of
    /// them and any other rail it clashes with is dropped.
    pub fn lobby(self, defense: Option<crate::defense::Defense>, host_picks: bool) -> Mods {
        let Some(d) = defense else {
            return if host_picks {
                Mods(self.0 & !Mod::Autoplay.bit())
            } else {
                self.shared()
            };
        };
        let banned = DEFENSE_BANNED.iter().fold(0, |bits, m| bits | m.bit());
        let mut out = Mods(self.0 & !banned);
        if d.maze && !out.has(Mod::Maze) {
            out.toggle(Mod::Maze);
        }
        out
    }

    #[inline]
    pub fn has(self, m: Mod) -> bool {
        self.0 & m.bit() != 0
    }

    #[inline]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub fn iter(self) -> impl Iterator<Item = Mod> {
        ALL.into_iter().filter(move |&m| self.has(m))
    }

    /// Whether selecting `m` would switch off an active mod. Active mods stay highlighted.
    pub fn incompatible(self, m: Mod) -> bool {
        !self.has(m) && m.conflicts().iter().any(|&c| self.has(c))
    }

    /// Turns `m` on (switching off what it conflicts with) or off.
    pub fn toggle(&mut self, m: Mod) {
        if self.has(m) {
            self.0 &= !m.bit();
        } else {
            for &c in m.conflicts() {
                self.0 &= !c.bit();
            }
            self.0 |= m.bit();
        }
    }

    /// `self` with `extra`'s mods added, but not those that clash with one of `self`'s (a
    /// Multiverse universe's mods on top of the play's).
    #[inline]
    pub fn plus(self, extra: Mods) -> Mods {
        let mut out = self;
        for m in extra.iter() {
            if !m.conflicts().iter().any(|&c| self.has(c)) {
                out.0 |= m.bit();
            }
        }
        out
    }

    /// From "HD,HR" (unknown acronyms are skipped, conflicts resolved in order).
    pub fn parse(s: &str) -> Mods {
        let mut out = Mods::NONE;
        for m in s.split([',', ' ']).filter_map(Mod::from_acronym) {
            if !out.has(m) {
                out.toggle(m);
            }
        }
        out
    }

    /// Just a set of mods, conflicting ones too (the favourites): "HD,HR,EZ".
    pub fn parse_set(s: &str) -> Mods {
        Mods(
            s.split([',', ' '])
                .filter_map(Mod::from_acronym)
                .fold(0, |bits, m| bits | m.bit()),
        )
    }

    /// `self` with `m` added or taken out, conflicts or not.
    pub fn flip(self, m: Mod) -> Mods {
        Mods(self.0 ^ m.bit())
    }

    pub fn from_list(list: &[String]) -> Mods {
        Mods::parse(&list.join(","))
    }

    pub fn list(self) -> Vec<String> {
        self.iter().map(|m| m.acronym().to_string()).collect()
    }

    /// A random set of two to five mods that stays playable (R in the mod select): they add up to
    /// a difficulty of 3-6 (`shuffle_cost`, so an easier mod makes room for more), come from
    /// different mod select columns, at most one hides notes and at most three move them. A heavy
    /// set gets No Fail on top. `seed` picks the set.
    pub fn shuffle(seed: u64) -> Mods {
        // xorshift64*, like the song select's F2.
        let mut rng = seed | 1;
        let mut next = |n: usize| {
            rng ^= rng >> 12;
            rng ^= rng << 25;
            rng ^= rng >> 27;
            (rng.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % n
        };
        let budget = 3 + next(4) as i32;
        let want = 2 + next(4);
        let mut columns: Vec<usize> = (0..GROUPS.len()).collect();
        for i in (1..columns.len()).rev() {
            columns.swap(i, next(i + 1));
        }
        let (mut out, mut cost, mut count) = (Mods::NONE, 0, 0);
        for g in columns {
            // Making it easier is the exception, not half the shuffles.
            if count == want || (g == 0 && next(2) == 0) {
                continue;
            }
            let fits: Vec<Mod> = GROUPS[g]
                .2
                .iter()
                .copied()
                .filter(|&m| {
                    let Some(c) = m.shuffle_cost() else {
                        return false;
                    };
                    m != NoFail
                        && cost + c <= budget
                        && !m.conflicts().iter().any(|&x| out.has(x))
                        && !(m.obscures() && out.iter().any(Mod::obscures))
                        && !(m.moves_notes() && out.iter().filter(|x| x.moves_notes()).count() >= 3)
                })
                .collect();
            if fits.is_empty() {
                continue;
            }
            let m = fits[next(fits.len())];
            out.toggle(m);
            cost += m.shuffle_cost().unwrap_or(0);
            count += 1;
        }
        if cost >= 5 {
            out.toggle(NoFail);
        }
        out
    }

    /// "HD,HR" (config, replays).
    pub fn to_config(self) -> String {
        self.list().join(",")
    }

    /// "HDHR", or "" without mods.
    pub fn label(self) -> String {
        self.iter().map(|m| m.acronym()).collect()
    }

    pub fn multiplier(self) -> f64 {
        self.iter().map(|m| m.multiplier()).product()
    }

    /// Speed and pitch the mod forces: DT/NC 1.5x, HT/DC 0.75x (keep pitch or not).
    pub fn rate_override(self) -> Option<(f64, bool)> {
        if self.has(DoubleTime) {
            Some((1.5, true))
        } else if self.has(Nightcore) {
            Some((1.5, false))
        } else if self.has(HalfTime) {
            Some((0.75, true))
        } else if self.has(Daycore) {
            Some((0.75, false))
        } else {
            None
        }
    }

    /// The speed a play runs at, from the selected speed (`rate`, `keep_pitch`) and the mods.
    #[inline]
    pub fn speed(self, rate: f64, keep_pitch: bool) -> (f64, bool) {
        self.rate_override().unwrap_or((rate, keep_pitch))
    }

    /// Wind Up / Down: the factor the speed reaches by the last note.
    pub fn wind(self) -> Option<f64> {
        if self.has(WindUp) {
            Some(1.5)
        } else if self.has(WindDown) {
            Some(0.75)
        } else {
            None
        }
    }

    /// OD after EZ / HR / Precise, or OD Override's default instead of all of them
    /// (`od_with` for the one a player picked).
    #[inline]
    pub fn od(self, od: f64) -> f64 {
        self.od_with(od, crate::od_override::DEFAULT)
    }

    /// OD after EZ / HR / Precise, or `override_od` for OD Override instead of all of them.
    #[inline]
    pub fn od_with(self, od: f64, override_od: f64) -> f64 {
        if self.has(OdOverride) {
            return crate::od_override::clamped(override_od);
        }
        let mut od = od;
        if self.has(Easy) {
            od *= 0.5;
        }
        if self.has(HardRock) {
            od = (od * 1.4).min(10.0);
        }
        if self.has(Precise) {
            od = (od + 2.0).min(10.0);
        }
        od
    }

    /// HP drain after EZ / HR.
    pub fn hp(self, hp: f64) -> f64 {
        if self.has(Easy) {
            hp * 0.5
        } else if self.has(HardRock) {
            (hp * 1.4).min(10.0)
        } else {
            hp
        }
    }

    /// Scroll speed factor of EZ / HR (osu!lazer's taiko slider multipliers).
    #[inline]
    pub fn scroll(self) -> f64 {
        if self.has(Easy) {
            0.8
        } else if self.has(HardRock) {
            1.4 * 4.0 / 3.0
        } else {
            1.0
        }
    }

    /// Mods that make a play's score not count (no local score, replay or leaderboard row).
    /// Relax counts, on boards and a pp total of its own (`relax`). OD Override's value isn't in
    /// the mods, so a saved play couldn't be judged again, and OD 0 would be free accuracy.
    pub fn unranked(self) -> bool {
        self.has(Autoplay) || self.has(OdOverride)
    }

    /// Whether a play gets no pp while some of its mods are being reworked (`REWORK`). Unlike
    /// `unranked`, it is still saved and sent.
    pub fn in_rework(self) -> bool {
        REWORK.iter().any(|&m| self.has(m))
    }

    /// The mods without those taken out of the game (`REMOVED`): what a player can still pick.
    pub fn playable(self) -> Mods {
        REMOVED
            .iter()
            .fold(self, |all, &m| if all.has(m) { all.flip(m) } else { all })
    }

    /// Whether a play goes on the Relax boards instead of the usual ones.
    pub fn relax(self) -> bool {
        self.has(Relax)
    }
}

/// How map time relates to song (track) time: `r0` map ms per ms until map time `m0`, then
/// changing linearly to `r1` at `m1`, `r1` after. A constant speed has `r0 == r1`. Wind Up/Down
/// ramp it from the first note to the last; everything else plays at one speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed {
    pub r0: f64,
    pub r1: f64,
    pub m0: f64,
    pub m1: f64,
}

impl Speed {
    pub fn constant(rate: f64) -> Speed {
        Speed {
            r0: rate,
            r1: rate,
            m0: 0.0,
            m1: 0.0,
        }
    }

    /// For a play of `mods` at base `rate` whose notes run from `first` to `last` (map ms).
    #[inline]
    pub fn for_play(mods: Mods, rate: f64, first: f64, last: f64) -> Speed {
        match mods.wind() {
            Some(f) if last > first => Speed {
                r0: rate,
                r1: rate * f,
                m0: first,
                m1: last,
            },
            _ => Speed::constant(rate),
        }
    }

    pub fn is_constant(&self) -> bool {
        self.r0 == self.r1 || self.m1 <= self.m0
    }

    fn slope(&self) -> f64 {
        (self.r1 - self.r0) / (self.m1 - self.m0)
    }

    /// Map ms per song ms at map time `m`.
    pub fn rate_at(&self, m: f64) -> f64 {
        if self.is_constant() || m <= self.m0 {
            self.r0
        } else if m >= self.m1 {
            self.r1
        } else {
            self.r0 + self.slope() * (m - self.m0)
        }
    }

    /// Song ms at map ms `m`.
    pub fn track(&self, m: f64) -> f64 {
        if self.is_constant() || m <= self.m0 {
            return m / self.r0;
        }
        let ramp_end = m.min(self.m1);
        // Within the ramp the speed is linear in map time: ∫ dm / r(m) = ln(r(m) / r0) / slope.
        let ramp = (self.rate_at(ramp_end) / self.r0).ln() / self.slope();
        self.m0 / self.r0 + ramp + (m - ramp_end).max(0.0) / self.r1
    }

    /// Map ms at song ms `t` (the inverse of `track`).
    #[inline]
    pub fn map(&self, t: f64) -> f64 {
        let t0 = self.m0 / self.r0;
        if self.is_constant() || t <= t0 {
            return t * self.r0;
        }
        let t1 = self.track(self.m1);
        if t >= t1 {
            return self.m1 + (t - t1) * self.r1;
        }
        let s = self.slope();
        self.m0 + self.r0 * ((s * (t - t0)).exp() - 1.0) / s
    }
}

/// How many mod presets the player can keep (1-9 apply them in the mod select).
pub const MAX_PRESETS: usize = 9;

/// A saved set of mods and the song speed to go with it (the mod select's PRESETS row).
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub mods: Mods,
    pub rate: f64,
}

impl Preset {
    /// What a preset is called until the player names it: its mods and speed, "HDHR 1.20x".
    pub fn auto_name(mods: Mods, rate: f64) -> String {
        let speed = ((rate - 1.0).abs() > 1e-6).then(|| format!("{rate:.2}x"));
        let label = Some(mods.label()).filter(|l| !l.is_empty());
        match [label, speed].into_iter().flatten().collect::<Vec<_>>() {
            parts if parts.is_empty() => "No mod".to_string(),
            parts => parts.join(" "),
        }
    }

    /// The config's "1.2|HD,HR|name" (the name last: it may hold anything).
    pub fn parse(s: &str) -> Option<Preset> {
        let mut f = s.splitn(3, '|');
        let rate: f64 = f.next()?.trim().parse().ok()?;
        let mods = Mods::parse(f.next()?);
        let name = f.next()?.trim().to_string();
        (rate.is_finite() && !name.is_empty()).then_some(Preset { name, mods, rate })
    }

    pub fn format(&self) -> String {
        format!("{}|{}|{}", self.rate, self.mods.to_config(), self.name)
    }

    /// What the mod select shows for it: its mods, and the speed when it isn't 1x.
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = self
            .mods
            .iter()
            .map(|m| format!("{} {}", m.acronym(), m.name()))
            .collect();
        if parts.is_empty() {
            parts.push("no mods".into());
        }
        if (self.rate - 1.0).abs() > 1e-6 {
            parts.push(format!("speed {:.2}x", self.rate));
        }
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    /// A mod's bit is its place in `ALL` (saved presets and scores keep these bits), and every
    /// mod has a bit of its own.
    #[test]
    fn each_mod_s_bit_is_its_place_in_the_list() {
        use super::{ALL, Mods};
        let mut seen = 0u128;
        for (i, &m) in ALL.iter().enumerate() {
            assert_eq!(m.bit(), 1 << i, "{m:?}");
            assert_eq!(seen & m.bit(), 0, "{m:?} shares a bit");
            seen |= m.bit();
            assert!(Mods::default().flip(m).has(m), "{m:?}");
        }
    }

    #[test]
    fn presets_keep_their_mods_speed_and_name_through_the_config() {
        use super::{Mods, Preset};
        let p = Preset {
            name: "85 acc | fail".into(),
            mods: Mods::parse("HD,HR,PF"),
            rate: 1.24,
        };
        assert_eq!(Preset::parse(&p.format()), Some(p.clone()));
        assert_eq!(
            Preset::auto_name(p.mods, p.rate),
            format!("{} 1.24x", p.mods.label())
        );
        assert_eq!(Preset::auto_name(Mods::NONE, 1.0), "No mod");
        assert_eq!(Preset::auto_name(Mods::NONE, 0.9), "0.90x");
        assert!(p.summary().contains("speed 1.24x"));
        assert_eq!(Preset::parse("x|HD|a"), None);
        assert_eq!(Preset::parse("1|HD|  "), None);
    }

    use super::*;

    /// Half of notes at these divisions of a 500 ms beat: the numbers of the ones it keeps.
    fn kept(beats: &[f64]) -> Vec<f64> {
        let times: Vec<f64> = beats.iter().map(|b| (b * 500.0_f64).round()).collect();
        let keep = half_keeps(&times, HalfRule::OnTheBeat, &|_| (0.0, 500.0));
        beats
            .iter()
            .zip(keep)
            .filter(|(_, k)| *k)
            .map(|(b, _)| *b)
            .collect()
    }

    #[test]
    fn half_takes_the_finest_division_off_a_stream() {
        let quarters: Vec<f64> = (0..=8).map(|k| k as f64 / 4.0).collect();
        assert_eq!(kept(&quarters), [0.0, 0.5, 1.0, 1.5, 2.0]);
        let halves: Vec<f64> = (0..=4).map(|k| k as f64 / 2.0).collect();
        assert_eq!(kept(&halves), [0.0, 1.0, 2.0]);
        let sixths: Vec<f64> = (0..=6).map(|k| k as f64 / 6.0).collect();
        let thirds: Vec<f64> = (0..=3).map(|k| k as f64 * 2.0 / 6.0).collect();
        assert_eq!(kept(&sixths), thirds);
        // A triplet goes to the beat.
        assert_eq!(kept(&[0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]), [0.0, 1.0]);
        // Whatever the length of the stream, the beat stays.
        let odd: Vec<f64> = (0..=4)
            .map(|k| 1.0 + k as f64 / 4.0)
            .chain([3.0, 3.25, 3.5])
            .collect();
        assert_eq!(kept(&odd), [1.0, 1.5, 2.0, 3.0, 3.5]);
    }

    #[test]
    fn half_leaves_notes_a_beat_apart_alone() {
        assert_eq!(kept(&[0.0, 1.0, 2.0, 3.0, 5.0]), [0.0, 1.0, 2.0, 3.0, 5.0]);
        // A stream off the beat, all on one division, keeps every other one.
        assert_eq!(kept(&[0.25, 0.75, 1.25, 1.75]), [0.25, 1.25]);
    }

    #[test]
    fn half_thins_a_stream_with_no_grid_to_go_by() {
        // A made-up BPM: 1 ms apart, 30 ms apart a beat of 30 ms.
        let times: Vec<f64> = (0..100).map(|k| k as f64).collect();
        let keep = half_keeps(&times, HalfRule::OnTheBeat, &|_| (0.0, 60.0));
        assert_eq!(keep.iter().filter(|k| **k).count(), 50);
        let times: Vec<f64> = (0..100).map(|k| k as f64 * 30.0).collect();
        let keep = half_keeps(&times, HalfRule::OnTheBeat, &|_| (0.0, 30.0));
        assert_eq!(keep.iter().filter(|k| **k).count(), 50);
    }

    #[test]
    fn old_plays_keep_every_other_note() {
        let times = [0.0, 100.0, 300.0, 500.0, 700.0];
        assert_eq!(
            half_keeps(&times, HalfRule::EveryOther, &|_| (0.0, 500.0)),
            [true, false, true, false, true]
        );
        assert_eq!(HalfRule::of_pp_version(1), HalfRule::EveryOther);
        // That the server's pp version cuts on the beat: the client's mods_tests.
    }

    #[test]
    fn lobbies_share_the_speed_and_leave_the_rest_to_each_player() {
        let host = Mods::parse("DT,HD,HR");
        assert_eq!(host.shared(), Mods::parse("DT"));
        assert_eq!(host.free(), Mods::parse("HD,HR"));
        // A player's game: the host's speed, their own others (not the host's).
        let mine = Mods::parse("HT,EZ,FL");
        assert_eq!(host.shared().plus(mine.free()), Mods::parse("DT,EZ,FL"));
        assert!(
            Mod::WindUp.shared()
                && Mod::Nightcore.shared()
                && !Mod::Hidden.shared()
                && !Mod::Random.shared()
        );
    }

    #[test]
    fn acronyms_are_two_letters_for_a_label_to_be_read_back() {
        for m in ALL {
            assert_eq!(m.acronym().len(), 2, "{}", m.acronym());
        }
    }

    #[test]
    fn only_autoplay_keeps_a_play_off_the_boards() {
        assert!(Mods::parse("AT").unranked());
        assert!(Mods::parse("OV").unranked());
        assert!(!Mods::parse("RX").unranked());
        assert!(Mods::parse("RX").relax());
        assert!(!Mods::parse("HD").relax());
    }

    #[test]
    fn multipliers_follow_how_hard_a_mod_is() {
        for m in ALL {
            let x = m.multiplier();
            let ok = match m.shuffle_cost() {
                Some(c) if c < 0 => x < 1.0,
                Some(0) => x <= 1.0,
                Some(1) => (1.0..=1.1).contains(&x),
                Some(2) => (1.04..=1.12).contains(&x),
                Some(_) => x >= 1.1,
                None => true,
            };
            assert!(
                ok,
                "{}: x{x} for a shuffle cost of {:?}",
                m.name(),
                m.shuffle_cost()
            );
        }
        // A heavy custom set adds up, but stays in reach of osu!'s HDHRDTFL (x1.42).
        let set = Mods::parse("CH,EV,SS,SU,ST");
        assert!(
            (1.3..1.5).contains(&set.multiplier()),
            "{}",
            set.multiplier()
        );
    }

    #[test]
    fn favourites_keep_conflicting_mods_and_round_trip() {
        // Easy and Hard Rock conflict, but both can be favourites.
        let favs = Mods::NONE
            .flip(Mod::Easy)
            .flip(Mod::HardRock)
            .flip(Mod::Hidden);
        assert!(favs.has(Mod::Easy) && favs.has(Mod::HardRock));
        assert_eq!(Mods::parse_set(&favs.to_config()), favs);
        assert!(!favs.flip(Mod::Hidden).has(Mod::Hidden));
        assert_eq!(customizable(Mods::parse("SS")), [Mod::Shapeshift]);
        assert!(customizable(Mods::parse("HD")).is_empty());
    }

    #[test]
    fn acronyms_are_unique_and_parse_back() {
        for (i, a) in ALL.iter().enumerate() {
            for b in &ALL[i + 1..] {
                assert_ne!(a.acronym(), b.acronym());
            }
            assert_eq!(Mod::from_acronym(a.acronym()), Some(*a));
        }
        let m = Mods::parse("hd, HR,xx");
        assert!(m.has(Hidden) && m.has(HardRock));
        assert_eq!(Mods::parse(&m.to_config()), m);
        // Every mod is in one column of the mod select, but those taken out of the game.
        let columns: Vec<Mod> = GROUPS.iter().flat_map(|g| g.2.iter().copied()).collect();
        assert_eq!(columns.len() + REMOVED.len(), ALL.len());
        assert!(REMOVED.iter().all(|m| !columns.contains(m)));
    }

    #[test]
    fn conflicts_go_both_ways_and_descriptions_fit_the_mod_select() {
        for m in ALL {
            for &c in m.conflicts() {
                assert!(
                    c == m || c.conflicts().contains(&m),
                    "{} -> {}",
                    m.acronym(),
                    c.acronym()
                );
            }
            // That its description fits the mod select: the client's mods_tests.
        }
    }

    #[test]
    fn incompatible_hints_match_what_toggling_removes() {
        for active in ALL {
            let selected = Mods::NONE.flip(active);
            assert!(!selected.incompatible(active));
            for candidate in ALL {
                if candidate == active {
                    continue;
                }
                let mut next = selected;
                next.toggle(candidate);
                assert_eq!(
                    selected.incompatible(candidate),
                    !next.has(active),
                    "{} -> {}",
                    active.acronym(),
                    candidate.acronym()
                );
                assert!(next.has(candidate));
            }
        }
        assert_eq!(customizable(Mods::parse("RD")), [Mod::Random]);
    }

    #[test]
    fn conflicts_switch_each_other_off() {
        let mut m = Mods::parse("EZ,DT");
        m.toggle(HardRock);
        assert!(m.has(HardRock) && !m.has(Easy));
        m.toggle(HalfTime);
        assert!(m.has(HalfTime) && !m.has(DoubleTime));
        assert_eq!(m.speed(1.2, true), (0.75, true));
        // DT plays at 1.5x whatever speed was picked: the two never multiply (nor their pp).
        assert_eq!(Mods::parse("DT").speed(2.0, true), (1.5, true));
        assert_eq!(Mods::parse("NC").speed(1.2, true), (1.5, false));
        m.toggle(WindUp);
        assert!(!m.has(HalfTime) && m.wind() == Some(1.5));
        assert!((Mods::parse("HD,HR").multiplier() - 1.06 * 1.06).abs() < 1e-9);
    }

    #[test]
    fn shuffles_stay_playable() {
        let mut seen = Mods::NONE;
        for seed in 0..5000u64 {
            let m = Mods::shuffle(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let picked: Vec<Mod> = m.iter().filter(|&x| x != NoFail).collect();
            assert!((2..=5).contains(&picked.len()), "{}", m.to_config());
            let cost: i32 = picked.iter().map(|x| x.shuffle_cost().unwrap()).sum();
            assert!(cost <= 6, "{}", m.to_config());
            assert_eq!(m.has(NoFail), cost >= 5, "{}", m.to_config());
            assert!(
                picked.iter().filter(|x| x.obscures()).count() <= 1,
                "{}",
                m.to_config()
            );
            assert!(
                picked.iter().filter(|x| x.moves_notes()).count() <= 3,
                "{}",
                m.to_config()
            );
            for g in GROUPS {
                assert!(
                    picked.iter().filter(|x| g.2.contains(x)).count() <= 1,
                    "{}",
                    m.to_config()
                );
            }
            for x in m.iter() {
                assert!(
                    !x.conflicts().iter().any(|&c| c != x && m.has(c)),
                    "{}",
                    m.to_config()
                );
            }
            seen = Mods(seen.0 | m.0);
        }
        // Every mod that can come up does, and the rest (those taken out of the game too) never do.
        for x in ALL {
            let can = x.shuffle_cost().is_some() && !REMOVED.contains(&x);
            assert_eq!(seen.has(x), can, "{}", x.name());
        }
    }

    #[test]
    fn speed_map_is_invertible_and_ramps() {
        let s = Speed::for_play(Mods::parse("WU"), 1.0, 1000.0, 61_000.0);
        assert_eq!(s.rate_at(0.0), 1.0);
        assert!((s.rate_at(31_000.0) - 1.25).abs() < 1e-9);
        assert_eq!(s.rate_at(90_000.0), 1.5);
        for m in [-2000.0, 0.0, 999.0, 5000.0, 30_000.0, 60_999.0, 80_000.0] {
            assert!((s.map(s.track(m)) - m).abs() < 1e-6, "map(track({m}))");
        }
        // Song time is shorter than map time once it speeds up; a 60 s ramp 1.0 -> 1.5 takes
        // 60 / 0.5 * ln 1.5 = 48.66 s.
        assert!((s.track(61_000.0) - s.track(1000.0) - 48_655.8).abs() < 1.0);
        let c = Speed::constant(1.5);
        assert_eq!(c.track(1500.0), 1000.0);
        assert_eq!(c.map(1000.0), 1500.0);
    }

    #[test]
    fn a_lobby_plays_the_hosts_speed_and_in_defense_all_of_their_mods_but_banned_ones() {
        use crate::defense::Defense;
        let host = Mods::parse("DT,HD,HR,AT,SD,ZZ");
        assert_eq!(
            host.lobby(None, false),
            Mods::parse("DT"),
            "ordinary: the speed's"
        );
        assert_eq!(
            host.lobby(None, true),
            Mods::parse("DT,HD,HR,SD,ZZ"),
            "the host's for everyone: all but Autoplay"
        );
        let lane = host.lobby(Some(Defense::DEFAULT), false);
        assert_eq!(host.lobby(Some(Defense::DEFAULT), true), lane);
        for m in [Mod::DoubleTime, Mod::Hidden, Mod::HardRock, Mod::Maze] {
            assert!(lane.has(m), "{} stays", m.acronym());
        }
        for m in [Mod::Autoplay, Mod::SuddenDeath, Mod::Zigzag] {
            assert!(
                !lane.has(m),
                "{} goes (a banned mod, or a rail Maze replaces)",
                m.acronym()
            );
        }
        let own = host.lobby(
            Some(Defense {
                maze: false,
                ..Defense::DEFAULT
            }),
            false,
        );
        assert!(
            own.has(Mod::Zigzag) && !own.has(Mod::Maze),
            "without the Maze lane the rail stays"
        );
        assert!(DEFENSE_BANNED.iter().all(|m| !m.defense_ok()));
    }

    #[test]
    fn od_override_replaces_the_od_and_is_a_players_own_in_lobbies() {
        let m = Mods::parse("OV");
        assert_eq!(m.od_with(3.0, 17.5), 17.5);
        // Over EZ, HR and Precise, and past the 10 they stop at.
        assert_eq!(Mods::parse("OV,HR,PR").od_with(3.0, 17.5), 17.5);
        assert_eq!(Mods::parse("OV,EZ").od_with(3.0, 17.5), 17.5);
        // Each player's own, never the host's for everyone; a play with it isn't saved.
        assert!(m.free().has(Mod::OdOverride) && !m.shared().has(Mod::OdOverride));
        assert!(m.unranked() && Mods::parse("OV,HD").free().unranked());
        assert!(!Mod::OdOverride.defense_ok());
        assert_eq!(m.multiplier(), 1.0);
        // A shuffle mustn't make a play unsaved by chance.
        assert!((0..5000).all(|seed| !Mods::shuffle(seed).has(Mod::OdOverride)));
        assert!(customizable(m).contains(&Mod::OdOverride));
        // Last in the list: every other mod keeps its bit.
        assert_eq!(ALL[ALL.len() - 1], Mod::OdOverride);
        assert_eq!(ALL[ALL.len() - 2], Mod::Tact);
    }
}
