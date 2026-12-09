//! Multiplayer networking: a host-authoritative room over TCP, one JSON message per line.
//!
//! Gameplay never crosses the network — everyone plays the same map locally with their own audio
//! clock — so this only carries lobby state, a synchronised start time and live scores. The host
//! runs the room on a background thread and joins it through localhost like any other player.

use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 7;
pub const DEFAULT_PORT: u16 = 7777;
/// Countdown between everyone having loaded and the song starting.
const START_LEAD_MS: f64 = 3000.0;
/// Players who haven't loaded the map by then are left out of the match.
const LOAD_TIMEOUT: Duration = Duration::from_secs(20);
/// The longest difficulty name a room passes on (in characters).
const MAX_DIFFICULTY_NAME: usize = 80;
/// Live score broadcasts during a match.
const MATCH_BROADCAST: Duration = Duration::from_millis(100);
/// Longest accepted message; anything bigger drops the connection.
const MAX_LINE: u64 = 256 * 1024;
/// Mapguessr: how long a round lasts, how long its answer shows before the next, and guesses
/// per round.
pub const GUESS_ROUND: Duration = Duration::from_secs(45);
const GUESS_REVEAL: Duration = if cfg!(test) {
    Duration::from_millis(200)
} else {
    Duration::from_secs(6)
};
pub const GUESS_TRIES: u8 = 3;
/// Mapguessr: map list entries per `Library` message (well under `MAX_LINE`), and the most kept.
pub const LIBRARY_CHUNK: usize = 4000;
const MAX_LIBRARY: usize = 200_000;
/// Who mapguessr's notices in the lobby chat are from (not a name anyone can have).
pub const GUESSR_NAME: &str = "[mapguessr]";

/// Reads one newline-terminated message, refusing oversized ones. `Ok(None)` at end of stream.
fn read_message(reader: &mut impl BufRead, buf: &mut String) -> std::io::Result<Option<()>> {
    buf.clear();
    let n = std::io::Read::take(&mut *reader, MAX_LINE).read_line(buf)?;
    if n == 0 {
        return Ok(None);
    }
    if !buf.ends_with('\n') && n as u64 >= MAX_LINE {
        return Err(std::io::Error::other("message too large"));
    }
    Ok(Some(()))
}

/// Identifies a difficulty across machines (taiko-logic).
pub use taiko_logic::beatmap::map_hash;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MapInfo {
    pub hash: u64,
    pub artist: String,
    pub title: String,
    pub version: String,
    /// Speed modifier the host picked for the match.
    #[serde(default = "one")]
    pub rate: f64,
    /// Map time the match starts at (picked by the host in the preview); None = the beginning.
    #[serde(default)]
    pub from: Option<f64>,
    /// osu! beatmap set, so players without the map can download it.
    #[serde(default)]
    pub set_id: Option<u32>,
    /// Mods the host picked for the match (acronyms, e.g. "HD"); `rate` already includes DT/HT.
    #[serde(default)]
    pub mods: Vec<String>,
    /// The host's settings of the mods that have them, as the config writes them, while those
    /// mods are on: Multiverse's universes and Shapeshift's setup. Everyone plays the match with
    /// them; their own setups and presets stay as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiverse: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shapeshift: Option<String>,
    /// Random's colouring for this play (`Game::seed`; a lobby map always has one); None: the one per
    /// map from before seeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Defense: the room plays the map together. The players take turns every `bars` bars, and
    /// every note one of them lets through costs the team a life. None: an ordinary match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defense: Option<Defense>,
    /// What the host's game knows about the map (stars, length...), so players without it see
    /// them too. None: an older host, or one still working them out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<Box<MapStats>>,
    /// The host picks the mods for everyone: `mods` are all of the host's, and the players'
    /// own don't play. False: free mods (each player's own, the speed the host's). Servers from
    /// before drop it, and their rooms stay on free mods.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub host_mods: bool,
    /// Freestyle: each player picks a difficulty of the set to play (`PlayerInfo::difficulty`),
    /// on the host's rate and speed mods, and the match is won on accuracy. Games from before
    /// play the host's difficulty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub freestyle: bool,
}

/// A lobby map's numbers, as the host's game has them: taiko stars and length and BPM at 1.0x
/// (the match rate changes the last two), OD, HP and who mapped it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MapStats {
    pub stars: f32,
    pub length_ms: f32,
    pub bpm: f32,
    pub od: f32,
    pub hp: f32,
    #[serde(default)]
    pub creator: String,
}

impl MapStats {
    /// The same with every number that isn't one (a map without notes has an endless BPM) as
    /// -1, "unknown": JSON has no such numbers, and the room drops a `SelectMap` it can't read.
    pub fn finite(self) -> MapStats {
        let known = |v: f32| if v.is_finite() { v } else { -1.0 };
        MapStats {
            stars: known(self.stars),
            length_ms: known(self.length_ms),
            bpm: known(self.bpm),
            od: known(self.od),
            hp: known(self.hp),
            creator: self.creator,
        }
    }
}

/// Defense: the rules the host can change in the lobby, in the settings panel's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefenseOption {
    Lives,
    Bars,
    TagIns,
    Shop,
    Maze,
}

impl DefenseOption {
    pub const ALL: [DefenseOption; 5] = [
        DefenseOption::Lives,
        DefenseOption::Bars,
        DefenseOption::TagIns,
        DefenseOption::Shop,
        DefenseOption::Maze,
    ];

    pub fn name(self) -> &'static str {
        match self {
            DefenseOption::Lives => tr!("Team lives", "チームのライフ", "Жизни команды"),
            DefenseOption::Bars => tr!("Turn length", "交代の長さ", "Длина хода"),
            DefenseOption::TagIns => tr!(
                "Tag-ins per player",
                "1人あたりの交代割込み",
                "Перехватов на игрока"
            ),
            DefenseOption::Shop => tr!(
                "Shop (gold, towers...)",
                "ショップ (ゴールド・タワー)",
                "Магазин (золото, башни...)"
            ),
            DefenseOption::Maze => tr!("Maze lane", "迷路レーン", "Дорожка-лабиринт"),
        }
    }

    pub fn value(self, d: &Defense) -> String {
        let on = |b: bool| {
            if b {
                tr!("on", "オン", "вкл")
            } else {
                tr!("off", "オフ", "выкл")
            }
            .to_string()
        };
        match self {
            DefenseOption::Lives => d.lives.to_string(),
            DefenseOption::Bars => {
                let bars = d.bars;
                tr!("{bars} bars", "{bars}小節", "{bars} тактов"; [] [bars])
            }
            DefenseOption::TagIns if d.tag_ins == 0 => on(false),
            DefenseOption::TagIns => d.tag_ins.to_string(),
            DefenseOption::Shop => on(d.shop),
            DefenseOption::Maze => on(d.maze),
        }
    }

    /// The rules with this one stepped on to its next value (round to the first).
    pub fn step(self, d: Defense) -> Defense {
        let next = |list: &[u32], v: u32| {
            let i = list
                .iter()
                .position(|&x| x == v)
                .map_or(0, |i| (i + 1) % list.len());
            list[i]
        };
        match self {
            DefenseOption::Lives => Defense {
                lives: next(&Defense::LIVES, d.lives),
                ..d
            },
            DefenseOption::Bars => Defense {
                bars: next(&Defense::BARS, d.bars),
                ..d
            },
            DefenseOption::TagIns => Defense {
                tag_ins: next(&Defense::TAG_INS, d.tag_ins),
                ..d
            },
            DefenseOption::Shop => Defense { shop: !d.shop, ..d },
            DefenseOption::Maze => Defense { maze: !d.maze, ..d },
        }
    }
}

/// Defense's rules, the team's items and its acts are the game's (taiko-logic); their words are
/// the client's.
pub use taiko_logic::defense::*;

/// Defense's items in words: what the shop and the banners call them, and what they do.
pub trait ItemText {
    fn name(self) -> &'static str;
    fn about(self) -> &'static str;
}

impl ItemText for DefenseItem {
    fn name(self) -> &'static str {
        match self {
            DefenseItem::Slow => tr!("Slow", "スロー", "Замедление"),
            DefenseItem::Shield => tr!("Shield", "シールド", "Щит"),
            DefenseItem::Heal => tr!("Heal", "回復", "Лечение"),
            DefenseItem::DonTower => tr!("Don tower", "ドンタワー", "Башня дон"),
            DefenseItem::KatTower => tr!("Kat tower", "カツタワー", "Башня кат"),
        }
    }

    /// What it does, for the banner when someone buys it.
    fn about(self) -> &'static str {
        match self {
            DefenseItem::Slow => tr!(
                "the lane crawls at half speed for 6 seconds",
                "6秒間レーンが半分の速さに",
                "6 секунд дорожка ползёт вдвое медленнее"
            ),
            DefenseItem::Shield => tr!(
                "the next 3 notes that get through cost no lives (every shield costs more)",
                "次に抜けた3ノーツはライフが減らない (買うたび高くなる)",
                "следующие 3 прорыва не отнимут жизни (каждый щит дороже)"
            ),
            DefenseItem::Heal => tr!(
                "one life back (every heal costs more)",
                "ライフ1回復 (回復するたび高くなる)",
                "одна жизнь назад (каждое лечение дороже)"
            ),
            DefenseItem::DonTower => tr!(
                "every red don for 4 bars is shot down: just hit the kats (one tower at a time)",
                "4小節の間ドンを全部撃ち落とす: カツだけ叩こう (タワーは同時に1つ)",
                "4 такта сбивает все красные доны: бей только каты (только одна башня)"
            ),
            DefenseItem::KatTower => tr!(
                "every blue kat for 4 bars is shot down: just hit the dons (one tower at a time)",
                "4小節の間カツを全部撃ち落とす: ドンだけ叩こう (タワーは同時に1つ)",
                "4 такта сбивает все синие каты: бей только доны (только одна башня)"
            ),
        }
    }
}

/// Defense, in the room: the team's state and what it has paid for so far.
struct TeamRun {
    rules: Defense,
    state: TeamState,
    spent: u32,
    misses: u32,
    /// Map time the tower standing now stops shooting at: no other one until then.
    tower_until: f64,
    /// Tag-ins each player has used this map.
    tag_ins: std::collections::HashMap<u32, u32>,
}

impl TeamRun {
    fn new(d: Defense) -> TeamRun {
        TeamRun {
            rules: d,
            state: TeamState {
                lives: d.lives,
                max: d.lives,
                ..TeamState::default()
            },
            spent: 0,
            misses: 0,
            tower_until: f64::NEG_INFINITY,
            tag_ins: std::collections::HashMap::new(),
        }
    }

    /// Player `id` takes a turn over, if they have a tag-in left this map: whether they did.
    fn tag_in(&mut self, id: u32) -> bool {
        let used = self.tag_ins.entry(id).or_default();
        if *used >= self.rules.tag_ins {
            return false;
        }
        *used += 1;
        true
    }

    /// Catches up with the team's GREATs (gold) and misses (notes through: the shield takes
    /// them first, then they cost lives). A player who quit keeps what they had.
    fn update<'a>(&mut self, team: impl Iterator<Item = &'a PlayerInfo>) {
        let (mut greats, mut misses) = (0u32, 0u32);
        for p in team {
            let (g, m) = p
                .result
                .as_ref()
                .filter(|r| !r.quit)
                .map_or((p.live.great, p.live.miss), |r| (r.great, r.miss));
            greats += g;
            misses += m;
        }
        if misses > self.misses {
            let through = misses - self.misses;
            let blocked = through.min(self.state.shield);
            self.state.shield -= blocked;
            self.state.lives = self.state.lives.saturating_sub(through - blocked);
            self.misses = misses;
        }
        self.state.gold = greats.saturating_sub(self.spent);
    }

    /// Pays for `item`, bought at map time `at` (a tower shooting until `until`), if the team can
    /// (alive, the gold, a life to win back, no other tower up): whether it did.
    fn buy(&mut self, item: DefenseItem, at: f64, until: f64) -> bool {
        let price = item.price(&self.state);
        let tower = matches!(item, DefenseItem::DonTower | DefenseItem::KatTower);
        let s = &mut self.state;
        let can = s.lives > 0
            && s.gold >= price
            && (item != DefenseItem::Heal || s.lives < s.max)
            && (!tower || at >= self.tower_until);
        if !can {
            return false;
        }
        match item {
            DefenseItem::Shield => {
                s.shield += SHIELD_CHARGES;
                s.shields += 1;
            }
            DefenseItem::Heal => {
                s.lives += 1;
                s.heals += 1;
            }
            DefenseItem::DonTower | DefenseItem::KatTower => {
                s.towers += 1;
                s.tower_buys += 1;
                self.tower_until = until;
            }
            DefenseItem::Slow => {}
        }
        s.gold -= price;
        self.spent += price;
        true
    }
}

/// A lobby's settings, the host's to change: a password to join it (None: open to all) and how
/// many players it takes (spectators included).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RoomSettings {
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default = "sixteen")]
    pub slots: u32,
}

/// The players a lobby can take: `RoomSettings::SLOTS` lists the choices.
fn sixteen() -> u32 {
    16
}

impl Default for RoomSettings {
    fn default() -> RoomSettings {
        RoomSettings {
            password: None,
            slots: sixteen(),
        }
    }
}

impl RoomSettings {
    pub const SLOTS: [u32; 7] = [2, 4, 6, 8, 10, 12, 16];
    pub const MAX_SLOTS: u32 = 16;

    /// As the room keeps it: a password of what the font draws, at most 32 characters (empty:
    /// none), and between 2 and `MAX_SLOTS` players.
    pub fn clean(self) -> RoomSettings {
        let password = self
            .password
            .map(|p| {
                p.chars()
                    .filter(|c| drawable_char(*c) && *c != ' ')
                    .take(32)
                    .collect::<String>()
            })
            .filter(|p| !p.is_empty());
        RoomSettings {
            password,
            slots: self.slots.clamp(2, RoomSettings::MAX_SLOTS),
        }
    }
}

fn one() -> f64 {
    1.0
}

impl MapInfo {
    pub fn label(&self) -> String {
        let rate = if (self.rate - 1.0).abs() > 1e-6 {
            format!("  {:.2}x", self.rate)
        } else {
            String::new()
        };
        let from = self
            .from
            .map(|t| {
                let (m, s) = ((t / 1000.0) as u64 / 60, (t / 1000.0) as u64 % 60);
                tr!("  from {m}:{s:02}", "  {m}:{s:02}から", "  с {m}:{s:02}"; [] [m, s])
            })
            .unwrap_or_default();
        let mods = if self.mods.is_empty() {
            String::new()
        } else {
            format!("  +{}", self.mods.concat())
        };
        let defense = self
            .defense
            .map(|d| {
                let (lives, bars) = (d.lives, d.bars);
                tr!("  DEFENSE {lives} lives, {bars} bars a turn", "  ディフェンス ライフ{lives} {bars}小節交代", "  ОБОРОНА {lives} жизней, ход {bars} тактов"; [] [lives, bars])
            })
            .unwrap_or_default();
        format!(
            "{} - {} [{}]{rate}{mods}{from}{defense}",
            self.artist, self.title, self.version
        )
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Live {
    pub score: u64,
    pub combo: u32,
    pub accuracy: f64,
    pub miss: u32,
    pub progress: f64,
    /// GREATs so far (Defense pays the team a gold for each).
    #[serde(default)]
    pub great: u32,
    /// OKs so far.
    #[serde(default)]
    pub ok: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Final {
    pub score: u64,
    pub accuracy: f64,
    pub max_combo: u32,
    pub great: u32,
    pub ok: u32,
    pub miss: u32,
    pub ur: f64,
    pub quit: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Lobby,
    Loading,
    Playing,
    Finished,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PlayerInfo {
    pub id: u32,
    pub name: String,
    pub host: bool,
    pub ready: bool,
    pub has_map: bool,
    pub status: Status,
    pub live: Live,
    pub result: Option<Final>,
    /// Watches matches instead of playing them.
    #[serde(default)]
    pub spectator: bool,
    /// Mapguessr: points this game, whether they got this round's map, guesses left in it, and
    /// how many maps their list has (None: not sent yet).
    #[serde(default)]
    pub points: u32,
    #[serde(default)]
    pub guessed: bool,
    #[serde(default)]
    pub tries: u8,
    #[serde(default)]
    pub maps: Option<u32>,
    /// The mods they picked themselves (the speed ones are the host's, in the map).
    #[serde(default)]
    pub mods: Vec<String>,
    /// The host is in song select picking the next map.
    #[serde(default)]
    pub picking: bool,
    /// Freestyle: the difficulty of the set they play, by name. None: the host's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
pub enum ClientMsg {
    /// `host_token` is set only by the host's own client, proving it owns the room.
    Hello {
        name: String,
        protocol: u32,
        host_token: Option<u64>,
        /// The lobby's password, when it has one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        password: Option<String>,
    },
    Ping {
        t: f64,
    },
    SelectMap(MapInfo),
    /// Freestyle: the difficulty of the set we play, by name (None: the host's).
    Difficulty(Option<String>),
    HasMap(bool),
    Ready(bool),
    StartMatch,
    Loaded(bool),
    LastManHave {
        hash: u64,
        have: bool,
    },
    LastManLoaded {
        round: u8,
        ok: bool,
    },
    LastManReport(crate::last_man::Report),
    /// A ghost's one strike this round.
    LastManStrike {
        round: u8,
        target: u32,
    },
    /// A ghost's vote for the next round's twist.
    LastManVote {
        round: u8,
        twist: crate::last_man::Twist,
    },
    /// A spectator or ghost cheers a player on (rate-limited by the server).
    LastManCheer {
        target: u32,
    },
    Live(Live),
    Finished(Final),
    /// A player without the lobby map asks the host for it.
    RequestMap,
    /// Host: a piece of the map set archive for player `to`.
    MapFile {
        to: u32,
        part: MapPart,
    },
    /// During a match: presses judged since the last batch (map time, key). `anti_mash` is
    /// older builds' setting, always sent on (judging is `Mash::Nearest` now).
    Inputs {
        inputs: Vec<(f64, u8)>,
        anti_mash: bool,
    },
    /// Start / stop watching the match in progress.
    Spectate(bool),
    /// Lobby: be a spectator (watch every match from its start) or a player.
    Spectator(bool),
    /// Host: hand the host role (picking maps, starting) to another player.
    GiveHost(u32),
    /// During a match: skipped the intro (to just before the first note).
    Skipped,
    /// A line of lobby chat.
    Chat(String),
    /// The mods we picked ourselves (acronyms): everyone plays the host's speed mods, and their
    /// own others.
    Mods(Vec<String>),
    /// Mapguessr: part of our map list as (map hash, song key); `done` on the last part. A new
    /// list after a done one replaces it.
    Library {
        maps: Vec<(u64, u64)>,
        done: bool,
    },
    /// Mapguessr, host: start a game of this many rounds.
    StartGuessr {
        rounds: u32,
    },
    /// Mapguessr: it's this map (any difficulty of the song counts: `song` is its song key).
    Guess {
        hash: u64,
        song: u64,
    },
    /// Defense: something we did in the match (a purchase is only passed on if the team can pay).
    Defense(DefenseAct),
    /// Host: the lobby's password (None: open to all), and how many players it takes. Apart, so
    /// a host handed the role (who never knew the password) can change the one without the other.
    SetPassword(Option<String>),
    SetSlots(u32),
    /// Host: take a player out of the lobby (they can't come back to it).
    Kick(u32),
    /// Host: in song select picking the lobby's next map (true), or back (false). Rooms that
    /// don't know it ignore it.
    Picking(bool),
}

/// A piece of a map set archive sent from the host's Songs folder. `data` is base64; the
/// transfer is complete when `offset + data` reaches `total`. `error` instead of data when the
/// host can't send it.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MapPart {
    /// Folder name for the set.
    pub name: String,
    pub total: u64,
    pub offset: u64,
    pub data: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum ServerMsg {
    Welcome {
        id: u32,
    },
    Rejected(String),
    Pong {
        t: f64,
        server: f64,
    },
    /// `mapguessr`: the room plays mapguessr, where `common` maps are in every player's list
    /// (None while a list hasn't arrived).
    Room {
        players: Vec<PlayerInfo>,
        map: Option<MapInfo>,
        in_match: bool,
        #[serde(default)]
        mapguessr: bool,
        #[serde(default)]
        common: Option<u32>,
        /// Defense: the team's state in the match (and after it, until the next).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team: Option<TeamState>,
        /// The lobby needs a password to join, and how many players it takes.
        #[serde(default)]
        locked: bool,
        #[serde(default = "sixteen")]
        slots: u32,
    },
    Prepare(MapInfo),
    /// Start the song at this server time (ms).
    Start {
        at: f64,
    },
    Results(Vec<PlayerInfo>),
    LastManPrepare {
        round: u8,
        map: MapInfo,
        rules: crate::last_man::RoundRules,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next_map: Option<MapInfo>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        twist: Option<crate::last_man::Twist>,
    },
    LastManStart {
        round: u8,
        at: f64,
    },
    LastManStop {
        round: u8,
    },
    LastManState(crate::last_man::Snapshot),
    LastManHit {
        round: u8,
        from: u32,
        target: u32,
        amount: u16,
        sequence: u32,
    },
    /// Someone watching cheered `target` on; only to games that declared
    /// `last_man::CHEERS_FEATURE`.
    LastManCheer {
        from: String,
        target: u32,
    },
    /// To the host: player `from` wants the lobby map's files.
    MapRequested {
        from: u32,
    },
    /// From the host: part of the lobby map's files.
    MapFile(MapPart),
    /// Watching the match: its map, when it started (server ms) and who plays (id, name).
    Spectate {
        map: MapInfo,
        at: f64,
        players: Vec<(u32, String)>,
    },
    /// A player's presses, to spectators.
    Inputs {
        from: u32,
        inputs: Vec<(f64, u8)>,
        anti_mash: bool,
    },
    /// A player skipped the intro, to spectators.
    Skipped {
        from: u32,
        /// Server time the intro was skipped at, for a spectator who joins after it: the
        /// players are ahead of the round's start by what the skip jumped.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<f64>,
    },
    /// To the players: how many of them have asked to skip the intro (Space), of how many still
    /// playing. The intro is only skipped once they all have.
    SkipVotes {
        votes: u32,
        of: u32,
    },
    /// To the players: everyone asked; skip the intro now (all at once, so nobody's song runs
    /// ahead of the rest).
    SkipNow,
    /// Lobby chat (also the recent lines, to someone who just joined).
    Chat {
        from: String,
        text: String,
    },
    /// Mapguessr: round `round` of `rounds` shows map `hash` (in every player's list) from
    /// `from` (0-1, how far through its notes) for `seconds`.
    GuessRound {
        round: u32,
        rounds: u32,
        hash: u64,
        from: f64,
        seconds: u32,
    },
    /// Mapguessr: our guess was wrong; guesses left.
    GuessWrong {
        tries: u8,
    },
    /// Mapguessr: the round is over and it was `hash`; who got it and the points each got.
    /// `last`: the game ends with it.
    GuessReveal {
        hash: u64,
        got: Vec<(u32, u32)>,
        last: bool,
    },
    /// Defense: what player `from` did, to everyone in the match and watching it, in the order
    /// the room took it.
    Defense {
        from: u32,
        act: DefenseAct,
    },
    /// Synthesised locally when the connection drops.
    Disconnected(String),
}

fn send_line<T: Serialize>(w: &mut TcpStream, msg: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_string(msg).map_err(std::io::Error::other)?;
    line.push('\n');
    w.write_all(line.as_bytes())
}

/// Printable ASCII, Cyrillic and Japanese: what the built-in font draws.
pub fn drawable_char(c: char) -> bool {
    c.is_ascii_graphic()
        || c == ' '
        || (!c.is_ascii() && !c.is_control() && crate::font::drawable(c))
}

/// A chat line: what the font draws, at most 200 characters, trimmed.
pub fn clean_chat(text: &str) -> String {
    let t: String = text
        .chars()
        .filter(|c| drawable_char(*c))
        .take(200)
        .collect();
    t.trim().to_string()
}

/// A chat line with its swear words starred out (same length, so the line reads the same).
/// Catches Russian and English swearing and slurs, also spelled with look-alike Latin letters
/// or digits ("xуй", "6ля") or stretched out ("бляяя", "fuuuck"); leaves ordinary words that
/// happen to contain one ("корабля", "застрахую", "хлеб") alone.
pub fn censor(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if swear_word(word) {
            out.extend(word.chars().map(|_| '*'));
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in text.chars() {
        // Digits and a few symbols stand in for letters ("п1зда", "f*ck", "@ss").
        if c.is_alphanumeric() || matches!(c, '@' | '$' | '*') {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Whether one word (letters, digits and stand-ins) is a swear word.
fn swear_word(word: &str) -> bool {
    if word.chars().count() < 3 {
        return false;
    }
    let lower = word.to_lowercase().replace('ё', "е");
    // As Cyrillic: Latin look-alikes and digits turned into the letters they stand for.
    let cyr: String = lower
        .chars()
        .filter_map(|c| {
            Some(match c {
                'a' | '@' => 'а',
                'b' => 'в',
                'c' => 'с',
                'e' => 'е',
                'h' => 'н',
                'k' => 'к',
                'm' => 'м',
                'o' | '0' => 'о',
                'p' => 'р',
                't' => 'т',
                'x' => 'х',
                'y' | 'u' => 'у',
                '3' => 'з',
                '6' => 'б',
                '4' => 'ч',
                '1' | 'i' => 'и',
                '*' => return None,
                c => c,
            })
        })
        .collect();
    // As Latin: digits and symbols turned into letters.
    let lat: String = lower
        .chars()
        .filter_map(|c| {
            Some(match c {
                '@' | '4' => 'a',
                '$' | '5' => 's',
                '0' => 'o',
                '1' | '!' => 'i',
                '3' => 'e',
                '*' => return None,
                c => c,
            })
        })
        .collect();
    [cyr.clone(), squeeze(&cyr)]
        .iter()
        .any(|w| russian_swear(w))
        || [lat.clone(), squeeze(&lat)]
            .iter()
            .any(|w| english_swear(w))
}

/// Runs of three or more of one letter cut to one ("бляяя" -> "бля"); pairs stay ("shiite").
fn squeeze(w: &str) -> String {
    let chars: Vec<char> = w.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let run = chars[i..].iter().take_while(|&&c| c == chars[i]).count();
        let keep = if run >= 3 { 1 } else { run };
        out.extend(std::iter::repeat_n(chars[i], keep));
        i += run;
    }
    out
}

fn russian_swear(w: &str) -> bool {
    // Roots that are swearing wherever they turn up.
    const ANYWHERE: [&str; 7] = ["пизд", "пидор", "мудак", "мудил", "залуп", "гандон", "шлюх"];
    if ANYWHERE.iter().any(|r| w.contains(r)) {
        return true;
    }
    // At the start only: "скипидар", "спидран", "лапидарный" stay.
    if ["пидар", "пидр"].iter().any(|r| w.starts_with(r)) {
        return true;
    }
    // хуй, хуе, хуя, хуи anywhere but in "страхуй"; хую only at the start ("тихую", "плохую",
    // "психую").
    if ["хуй", "хуе", "хуя", "хуи"]
        .iter()
        .any(|r| w.match_indices(r).any(|(i, _)| !w[..i].ends_with("стра")))
        || w.starts_with("хую")
    {
        return true;
    }
    // бля, блядь, блять: at the start of a word only ("корабля", "рубля"), not "бляха", "бляшка",
    // "блямба".
    if w.strip_prefix("бля")
        .is_some_and(|rest| !rest.starts_with(['х', 'ш', 'м']))
    {
        return true;
    }
    // сука and сучка in their forms, not "сукно" or "сучок" (a knot).
    const FORMS: [&str; 16] = [
        "сука",
        "суки",
        "суке",
        "суку",
        "сукой",
        "сучий",
        "сукин",
        "сукины",
        "сучка",
        "сучки",
        "сучке",
        "сучку",
        "сучкой",
        "сучара",
        "сучары",
        "сучье",
    ];
    if FORMS.contains(&w) {
        return true;
    }
    // еб-: after a prefix ("заебал", "уебок", "долбоеб"), never inside a word ("хлеб", "небо",
    // "себе").
    const PREFIXES: [&str; 22] = [
        "",
        "за",
        "у",
        "вы",
        "на",
        "до",
        "от",
        "отъ",
        "про",
        "раз",
        "разъ",
        "рас",
        "по",
        "съ",
        "об",
        "объ",
        "подъ",
        "при",
        "пере",
        "недо",
        "долбо",
        "долба",
    ];
    PREFIXES.iter().any(|p| {
        w.strip_prefix(p)
            .is_some_and(|rest| rest.starts_with("еб") && !rest.starts_with("ебони"))
    })
}

fn english_swear(w: &str) -> bool {
    const ANYWHERE: [&str; 11] = [
        "fuck", "shit", "bitch", "cunt", "nigger", "faggot", "whore", "asshole", "motherf",
        "blyat", "pizd",
    ];
    const WHOLE: [&str; 18] = [
        "fck", "fuk", "fag", "fags", "slut", "sluts", "nigga", "niggas", "niggaz", "pussy",
        "retard", "retards", "suka", "huy", "hui", "xuy", "xyu", "xui",
    ];
    ANYWHERE.iter().any(|r| w.contains(r))
        || WHOLE.contains(&w)
        || ["nahui", "nahuy", "blyad", "ebat", "pidor", "pidar"]
            .iter()
            .any(|r| w.starts_with(r))
}

/// Keeps what the built-in font can draw and caps the length.
fn clean_name(name: &str) -> String {
    let n: String = name
        .chars()
        .filter(|c| drawable_char(*c))
        .take(20)
        .collect();
    let n = n.trim().to_string();
    // Mapguessr's notices are from a name nobody else gets.
    if n.is_empty() || n.eq_ignore_ascii_case(GUESSR_NAME) {
        "player".into()
    } else {
        n
    }
}

// ---------------------------------------------------------------------------------------------
// Host side

/// A running room. Dropping it closes the room and disconnects everyone.
pub struct Server {
    stop: Arc<AtomicBool>,
    pub token: u64,
    /// Port actually listened on (useful when 0 was requested).
    pub port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

enum Event {
    /// A connection: its id, where to send to it, and a name that overrides its Hello's (the
    /// account name in a room on the online server).
    Joined(u32, Sender<ServerMsg>, Option<String>),
    Msg(u32, ClientMsg),
    Left(u32),
    /// An admin takes the player called this out of the room.
    Kick(String),
}

/// `mapguessr`: the room plays mapguessr instead of matches.
pub fn host(port: u16, mapguessr: bool) -> Result<Server, String> {
    // Listen on IPv6 and IPv4. On Linux the `::` socket is dual-stack, so the IPv4 bind just
    // fails as "in use"; on Windows `::` is IPv6-only and both are needed, or IPv4 friends
    // would be refused.
    let mut listeners = Vec::new();
    let mut last_err = None;
    let mut port = port;
    for addr in ["::", "0.0.0.0"] {
        match TcpListener::bind((addr, port)) {
            Ok(l) => {
                // With port 0 the OS picks one; the second family must use the same port.
                port = l.local_addr().map(|a| a.port()).unwrap_or(port);
                listeners.push(l)
            }
            Err(e) => last_err = Some(e),
        }
    }
    if listeners.is_empty() {
        let e = last_err.map(|e| e.to_string()).unwrap_or_default();
        return Err(
            tr!("can't listen on port {port}: {e}", "ポート{port}で待ち受けできません: {e}", "не удаётся слушать порт {port}: {e}"; [] [port, e]),
        );
    }
    for l in &listeners {
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let token = new_token();
    let (events, rx) = mpsc::channel();
    {
        let stop = stop.clone();
        thread::Builder::new()
            .name("mp-accept".into())
            .spawn(move || {
                let mut next_id = 1;
                while !stop.load(Ordering::Relaxed) {
                    let mut accepted = false;
                    for listener in &listeners {
                        if let Ok((stream, _)) = listener.accept() {
                            let _ = stream.set_nonblocking(false);
                            spawn_connection(
                                BufReader::new(stream),
                                next_id,
                                events.clone(),
                                None,
                                (),
                            );
                            next_id += 1;
                            accepted = true;
                        }
                    }
                    if !accepted {
                        thread::sleep(Duration::from_millis(50));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
    }
    {
        let stop = stop.clone();
        thread::Builder::new()
            .name("mp-room".into())
            .spawn(move || room_loop(rx, stop, token, None, mapguessr, RoomSettings::default()))
            .map_err(|e| e.to_string())?;
    }
    Ok(Server { stop, token, port })
}

/// Proves who opened a room. RandomState is seeded from the OS per process: unguessable for this.
fn new_token() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    h.finish()
}

/// A number below `n` (which isn't 0), at random.
fn random_below(n: usize) -> usize {
    (new_token() % n as u64) as usize
}

/// What a lobby list shows about a room.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub players: u32,
    pub host: String,
    pub map: Option<String>,
    pub in_match: bool,
    pub mapguessr: bool,
    /// It needs a password, and how many players it takes.
    pub locked: bool,
    pub slots: u32,
    /// Its map is played as Defense (co-op).
    pub defense: bool,
}

/// A room run by the online server: connections are handed to it after their own handshake
/// there (account, which room). Dropping it closes the room.
pub struct Room {
    events: Sender<Event>,
    stop: Arc<AtomicBool>,
    next_id: AtomicU32,
    /// Given to whoever created the room, so it joins as host.
    pub token: u64,
    pub summary: Arc<Mutex<Summary>>,
}

impl Drop for Room {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What's told the results of a match.
pub type MatchHook = Box<dyn Fn(&[PlayerInfo]) + Send + Sync>;

/// Told the results of every match a room here finishes (the online server keeps count).
static MATCH_OVER: std::sync::OnceLock<MatchHook> = std::sync::OnceLock::new();

pub fn on_match(hook: MatchHook) {
    let _ = MATCH_OVER.set(hook);
}

pub fn open_room(mapguessr: bool, settings: RoomSettings) -> Room {
    let stop = Arc::new(AtomicBool::new(false));
    let token = new_token();
    let settings = settings.clean();
    let summary = Arc::new(Mutex::new(Summary {
        mapguessr,
        locked: settings.password.is_some(),
        slots: settings.slots,
        ..Summary::default()
    }));
    let (events, rx) = mpsc::channel();
    {
        let (stop, summary) = (stop.clone(), summary.clone());
        thread::spawn(move || room_loop(rx, stop, token, Some(summary), mapguessr, settings));
    }
    Room {
        events,
        stop,
        next_id: AtomicU32::new(1),
        token,
        summary,
    }
}

impl Room {
    /// Hands over a connection (its reader may already hold buffered input). `name` replaces
    /// the one the client sends in Hello.
    /// `keep` lives as long as the connection does.
    pub fn attach<K: Send + 'static>(
        &self,
        reader: BufReader<TcpStream>,
        name: Option<String>,
        keep: K,
    ) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        spawn_connection(reader, id, self.events.clone(), name, keep);
    }

    /// Takes the player called `name` (any case) out of the room, telling them why.
    pub fn kick(&self, name: &str) {
        let _ = self.events.send(Event::Kick(name.to_string()));
    }
}

fn spawn_connection<K: Send + 'static>(
    mut reader: BufReader<TcpStream>,
    id: u32,
    events: Sender<Event>,
    name: Option<String>,
    keep: K,
) {
    let _ = reader.get_ref().set_nodelay(true);
    let Ok(mut writer) = reader.get_ref().try_clone() else {
        return;
    };
    let (tx, rx) = mpsc::channel::<ServerMsg>();
    // Out of threads: this connection is turned away, not whoever is starting it.
    let writing = thread::Builder::new().spawn(move || {
        for msg in rx {
            if send_line(&mut writer, &msg).is_err() {
                break;
            }
        }
        // The room dropped this player (left, kicked or room closed): end the reader too.
        let _ = writer.shutdown(Shutdown::Both);
    });
    if writing.is_err() {
        return;
    }
    let _ = thread::Builder::new().spawn(move || {
        let _keep = keep;
        if events.send(Event::Joined(id, tx, name)).is_err() {
            return;
        }
        let mut line = String::new();
        while let Ok(Some(())) = read_message(&mut reader, &mut line) {
            if let Ok(msg) = serde_json::from_str::<ClientMsg>(&line)
                && events.send(Event::Msg(id, msg)).is_err()
            {
                break;
            }
        }
        let _ = events.send(Event::Left(id));
    });
}

struct Player {
    info: PlayerInfo,
    /// Overrides the name in Hello (see `Event::Joined`).
    forced_name: Option<String>,
    tx: Sender<ServerMsg>,
    hello: bool,
    in_match: bool,
    loaded: Option<bool>,
    spectating: bool,
}

/// A mapguessr game in progress.
struct GuessGame {
    rounds: u32,
    round: u32,
    /// Who plays it (everyone not spectating when it started).
    players: Vec<u32>,
    /// Songs already asked about.
    used: std::collections::HashSet<u64>,
    /// This round's map and its song key.
    answer: (u64, u64),
    ends: Instant,
    /// Showing the answer until then (or about to start the first round).
    reveal_until: Option<Instant>,
    /// Who got this round, with the points.
    got: Vec<(u32, u32)>,
    last: bool,
}

/// Each player's map list: map hash -> song key, and whether all of it has arrived.
type Libraries = std::collections::HashMap<u32, (std::collections::HashMap<u64, u64>, bool)>;

/// The maps (hash, song key) in every list of `ids`, leaving out songs in `used`.
fn common_maps(
    ids: &[u32],
    libraries: &Libraries,
    used: &std::collections::HashSet<u64>,
) -> Vec<(u64, u64)> {
    let lists: Option<Vec<&std::collections::HashMap<u64, u64>>> = ids
        .iter()
        .map(|id| libraries.get(id).map(|l| &l.0))
        .collect();
    let Some(mut lists) = lists.filter(|l| !l.is_empty()) else {
        return Vec::new();
    };
    lists.sort_by_key(|l| l.len());
    let mut out: Vec<(u64, u64)> = lists[0]
        .iter()
        .filter(|(h, song)| !used.contains(*song) && lists[1..].iter().all(|l| l.contains_key(*h)))
        .map(|(&h, &song)| (h, song))
        .collect();
    // The same order every time, so a pick doesn't depend on how the lists were stored.
    out.sort_unstable();
    out
}

/// A lobby chat line from mapguessr itself (not kept in the chat history).
fn notice(players: &[Player], text: String) {
    for p in players.iter().filter(|p| p.hello) {
        let _ = p.tx.send(ServerMsg::Chat {
            from: GUESSR_NAME.into(),
            text: text.clone(),
        });
    }
}

#[derive(PartialEq)]
enum Phase {
    Lobby,
    Loading { deadline: Instant },
    Playing,
}

/// Players who've joined the lobby (said hello), not counting `id`.
fn others_in(players: &[Player], id: u32) -> u32 {
    players
        .iter()
        .filter(|p| p.hello && p.info.id != id)
        .count() as u32
}

/// `summary`: kept up to date for the online server's lobby list. `mapguessr`: the room plays
/// mapguessr (see `GuessGame`) instead of matches.
fn room_loop(
    rx: Receiver<Event>,
    stop: Arc<AtomicBool>,
    token: u64,
    summary: Option<Arc<Mutex<Summary>>>,
    mapguessr: bool,
    settings: RoomSettings,
) {
    let mut settings = settings.clean();
    // Names the host took out of the lobby (lowercase): they can't come back.
    let mut kicked: std::collections::HashSet<String> = std::collections::HashSet::new();
    let epoch = Instant::now();
    let now_ms = || epoch.elapsed().as_secs_f64() * 1000.0;
    let mut players: Vec<Player> = Vec::new();
    let mut map: Option<MapInfo> = None;
    let mut phase = Phase::Lobby;
    let mut dirty = false;
    let mut last_broadcast = Instant::now();
    let mut host_id: Option<u32> = None;
    // Whoever opened the room (its machine runs the server); the host role can move around.
    let mut owner_id: Option<u32> = None;
    // The match in progress, for spectators: its map, start (server ms) and every player's
    // presses so far (with their mash setting).
    let mut match_map: Option<MapInfo> = None;
    let mut start_at: Option<f64> = None;
    let mut match_inputs: std::collections::HashMap<u32, (Vec<(f64, u8)>, bool)> =
        std::collections::HashMap::new();
    let mut match_skips: std::collections::HashSet<u32> = std::collections::HashSet::new();
    // Whether the intro skip went out to the players this match (once every player asked).
    let mut skip_sent = false;
    // Defense: the team's lives and gold in the match (kept after it for the results).
    let mut team: Option<TeamRun> = None;
    // Recent lobby chat (name, line) for whoever joins, and each player's last lines (flood limit).
    let mut chat: std::collections::VecDeque<(String, String)> = std::collections::VecDeque::new();
    let mut chat_times: std::collections::HashMap<u32, std::collections::VecDeque<Instant>> =
        std::collections::HashMap::new();
    // Mapguessr: everyone's map list, the game in progress, and how many maps all the players
    // have (None while a list is missing), worked out again when `common_dirty`.
    let mut libraries: Libraries = std::collections::HashMap::new();
    let mut guess: Option<GuessGame> = None;
    let mut common: Option<u32> = None;
    let mut common_dirty = false;

    while !stop.load(Ordering::Relaxed) {
        let event = match rx.recv_timeout(Duration::from_millis(50)) {
            // A kick is the player leaving, after a word to them (their link closes with it).
            Ok(Event::Kick(name)) => match players.iter().find(|p| {
                p.info.name.eq_ignore_ascii_case(&name)
                    || p.forced_name
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(&name))
            }) {
                Some(p) => {
                    let _ = p.tx.send(ServerMsg::Chat {
                        from: "taiko.rs".into(),
                        text: "an admin took you out of this lobby".into(),
                    });
                    Ok(Event::Left(p.info.id))
                }
                None => Err(RecvTimeoutError::Timeout),
            },
            other => other,
        };
        match event {
            Ok(Event::Kick(_)) => {}
            Ok(Event::Joined(id, tx, forced_name)) => {
                players.push(Player {
                    forced_name,
                    info: PlayerInfo {
                        id,
                        name: String::new(),
                        host: false,
                        ready: false,
                        has_map: false,
                        status: Status::Lobby,
                        live: Live::default(),
                        result: None,
                        spectator: false,
                        picking: false,
                        points: 0,
                        guessed: false,
                        tries: 0,
                        maps: None,
                        mods: Vec::new(),
                        difficulty: None,
                    },
                    tx,
                    hello: false,
                    in_match: false,
                    loaded: None,
                    spectating: false,
                });
            }
            Ok(Event::Left(id)) => {
                players.retain(|p| p.info.id != id);
                chat_times.remove(&id);
                libraries.remove(&id);
                common_dirty = true;
                // A handed-over host leaving gives it back to the room's owner (or anyone left).
                if host_id == Some(id) {
                    host_id = owner_id
                        .filter(|o| players.iter().any(|p| p.info.id == *o))
                        .or_else(|| players.iter().find(|p| p.hello).map(|p| p.info.id));
                    for p in &mut players {
                        p.info.host = Some(p.info.id) == host_id;
                        p.info.picking = false;
                    }
                }
                dirty = true;
            }
            Ok(Event::Msg(id, msg)) => {
                let is_host = host_id == Some(id);
                // Map transfers are relayed between the host and one player, lobby only.
                let msg = match msg {
                    ClientMsg::RequestMap => {
                        if let (Some(h), true, true) =
                            (host_id, phase == Phase::Lobby, map.is_some())
                            && let Some(host) = players.iter().find(|p| p.info.id == h)
                        {
                            let _ = host.tx.send(ServerMsg::MapRequested { from: id });
                        }
                        continue;
                    }
                    ClientMsg::MapFile { to, part } => {
                        if is_host && let Some(dest) = players.iter().find(|p| p.info.id == to) {
                            let _ = dest.tx.send(ServerMsg::MapFile(part));
                        }
                        continue;
                    }
                    ClientMsg::GiveHost(to) if is_host => {
                        if players.iter().any(|q| q.info.id == to && q.hello) {
                            host_id = Some(to);
                            for q in &mut players {
                                q.info.host = q.info.id == to;
                                q.info.picking = false;
                            }
                            dirty = true;
                        }
                        continue;
                    }
                    ClientMsg::SetPassword(password) => {
                        if is_host {
                            settings = RoomSettings {
                                password,
                                ..settings.clone()
                            }
                            .clean();
                            dirty = true;
                        }
                        continue;
                    }
                    ClientMsg::SetSlots(slots) => {
                        if is_host {
                            settings = RoomSettings {
                                slots,
                                ..settings.clone()
                            }
                            .clean();
                            dirty = true;
                        }
                        continue;
                    }
                    ClientMsg::Kick(who) => {
                        let target = players.iter().find(|q| q.info.id == who && !q.info.host);
                        if let (true, Some(q)) = (is_host, target) {
                            let _ = q.tx.send(ServerMsg::Rejected(
                                tr!(
                                    "the host took you out of this lobby",
                                    "このロビーからホストに外されました",
                                    "хост убрал тебя из этого лобби"
                                )
                                .to_string(),
                            ));
                            kicked.insert(q.info.name.to_lowercase());
                            let text =
                                format!("{} was taken out of the lobby by the host", q.info.name);
                            players.retain(|q| q.info.id != who);
                            chat_times.remove(&who);
                            libraries.remove(&who);
                            common_dirty = true;
                            for q in players.iter().filter(|q| q.hello) {
                                let _ = q.tx.send(ServerMsg::Chat {
                                    from: "taiko.rs".into(),
                                    text: text.clone(),
                                });
                            }
                            dirty = true;
                        }
                        continue;
                    }
                    ClientMsg::Defense(act) => {
                        let playing = phase == Phase::Playing
                            && players.iter().any(|p| p.info.id == id && p.in_match);
                        if let (true, Some(t)) = (playing, &mut team) {
                            // Their latest numbers first, so the gold is up to date.
                            t.update(players.iter().filter(|p| p.in_match).map(|p| &p.info));
                            let paid = match act {
                                DefenseAct::Buy { item, at, until } => {
                                    t.rules.shop && t.buy(item, at, until)
                                }
                                DefenseAct::TagIn { .. } => t.tag_in(id),
                            };
                            if paid {
                                let msg = ServerMsg::Defense { from: id, act };
                                for q in players.iter().filter(|q| q.in_match || q.spectating) {
                                    let _ = q.tx.send(msg.clone());
                                }
                                dirty = true;
                            }
                        }
                        continue;
                    }
                    ClientMsg::Inputs { inputs, anti_mash } => {
                        if players.iter().any(|p| p.info.id == id && p.in_match) {
                            let log = match_inputs.entry(id).or_default();
                            log.0.extend_from_slice(&inputs);
                            log.1 = anti_mash;
                            let msg = ServerMsg::Inputs {
                                from: id,
                                inputs,
                                anti_mash,
                            };
                            for s in players.iter().filter(|p| p.spectating) {
                                let _ = s.tx.send(msg.clone());
                            }
                        }
                        continue;
                    }
                    ClientMsg::Skipped => {
                        if players.iter().any(|p| p.info.id == id && p.in_match)
                            && match_skips.insert(id)
                        {
                            for s in players.iter().filter(|p| p.spectating) {
                                let _ = s.tx.send(ServerMsg::Skipped { from: id, at: None });
                            }
                            let playing = || {
                                players
                                    .iter()
                                    .filter(|p| p.in_match && p.info.status == Status::Playing)
                            };
                            let of = playing().count() as u32;
                            let votes = playing()
                                .filter(|p| match_skips.contains(&p.info.id))
                                .count() as u32;
                            for p in playing() {
                                let _ = p.tx.send(ServerMsg::SkipVotes { votes, of });
                            }
                        }
                        continue;
                    }
                    ClientMsg::Chat(text) => {
                        // A room's chat is public: starred out for everyone.
                        let text = censor(&clean_chat(&text));
                        let Some(name) = players
                            .iter()
                            .find(|p| p.info.id == id && p.hello)
                            .map(|p| p.info.name.clone())
                        else {
                            continue;
                        };
                        // At most 5 lines per 3 s each.
                        let times = chat_times.entry(id).or_default();
                        times.retain(|t| t.elapsed() < Duration::from_secs(3));
                        if text.is_empty() || times.len() >= 5 {
                            continue;
                        }
                        times.push_back(Instant::now());
                        chat.push_back((name.clone(), text.clone()));
                        if chat.len() > 30 {
                            chat.pop_front();
                        }
                        for p in players.iter().filter(|p| p.hello) {
                            let _ = p.tx.send(ServerMsg::Chat {
                                from: name.clone(),
                                text: text.clone(),
                            });
                        }
                        continue;
                    }
                    ClientMsg::Spectate(on) => {
                        let roster: Vec<(u32, String)> = players
                            .iter()
                            .filter(|p| p.in_match)
                            .map(|p| (p.info.id, p.info.name.clone()))
                            .collect();
                        let Some(p) = players.iter_mut().find(|p| p.info.id == id) else {
                            continue;
                        };
                        p.spectating = false;
                        if let (true, Phase::Playing, false, Some(m), Some(at)) =
                            (on, &phase, p.in_match, &match_map, start_at)
                        {
                            p.spectating = true;
                            let _ = p.tx.send(ServerMsg::Spectate {
                                map: m.clone(),
                                at,
                                players: roster,
                            });
                            // Everything played so far, so a late spectator catches up.
                            for (&from, (inputs, anti_mash)) in &match_inputs {
                                let _ = p.tx.send(ServerMsg::Inputs {
                                    from,
                                    inputs: inputs.clone(),
                                    anti_mash: *anti_mash,
                                });
                            }
                            for &from in &match_skips {
                                let _ = p.tx.send(ServerMsg::Skipped { from, at: None });
                            }
                        }
                        continue;
                    }
                    ClientMsg::Library { maps, done } if mapguessr => {
                        let list = libraries.entry(id).or_default();
                        if list.1 {
                            *list = Default::default();
                        }
                        let room = MAX_LIBRARY.saturating_sub(list.0.len());
                        list.0.extend(maps.into_iter().take(room));
                        if done {
                            list.1 = true;
                            let count = list.0.len() as u32;
                            if let Some(p) = players.iter_mut().find(|p| p.info.id == id) {
                                p.info.maps = Some(count);
                            }
                            common_dirty = true;
                            dirty = true;
                        }
                        continue;
                    }
                    ClientMsg::StartGuessr { rounds }
                        if mapguessr && is_host && guess.is_none() =>
                    {
                        let ids: Vec<u32> = players
                            .iter()
                            .filter(|p| p.hello && !p.info.spectator)
                            .map(|p| p.info.id)
                            .collect();
                        let waiting: Vec<String> = players
                            .iter()
                            .filter(|p| {
                                ids.contains(&p.info.id)
                                    && !libraries.get(&p.info.id).is_some_and(|l| l.1)
                            })
                            .map(|p| p.info.name.clone())
                            .collect();
                        if !waiting.is_empty() {
                            notice(
                                &players,
                                format!("waiting for the map list of {}", waiting.join(", ")),
                            );
                        } else if ids.is_empty() {
                            notice(&players, "nobody is playing: everyone's spectating".into());
                        } else if common_maps(&ids, &libraries, &Default::default()).is_empty() {
                            notice(&players, "there's no map that everyone has".into());
                        } else {
                            for p in players.iter_mut().filter(|p| ids.contains(&p.info.id)) {
                                p.info.points = 0;
                            }
                            // The first round starts right away (see below).
                            let now = Instant::now();
                            guess = Some(GuessGame {
                                rounds: rounds.clamp(1, 50),
                                round: 0,
                                players: ids,
                                used: Default::default(),
                                answer: (0, 0),
                                ends: now,
                                reveal_until: Some(now),
                                got: Vec::new(),
                                last: false,
                            });
                            dirty = true;
                        }
                        continue;
                    }
                    ClientMsg::Guess { song, .. } => {
                        let Some(g) = guess
                            .as_mut()
                            .filter(|g| g.reveal_until.is_none() && g.players.contains(&id))
                        else {
                            continue;
                        };
                        let Some(p) = players
                            .iter_mut()
                            .find(|p| p.info.id == id && !p.info.guessed && p.info.tries > 0)
                        else {
                            continue;
                        };
                        if song == g.answer.1 {
                            // 100 for getting it, up to 100 more for getting it fast.
                            let left = g
                                .ends
                                .saturating_duration_since(Instant::now())
                                .as_secs_f64()
                                / GUESS_ROUND.as_secs_f64();
                            let points = 100 + (100.0 * left).round() as u32;
                            p.info.guessed = true;
                            p.info.points += points;
                            g.got.push((id, points));
                            let name = p.info.name.clone();
                            notice(&players, format!("{name} got it! (+{points})"));
                        } else {
                            p.info.tries -= 1;
                            let _ = p.tx.send(ServerMsg::GuessWrong {
                                tries: p.info.tries,
                            });
                        }
                        dirty = true;
                        continue;
                    }
                    other => other,
                };
                let Some(p) = players.iter_mut().find(|p| p.info.id == id) else {
                    continue;
                };
                match msg {
                    ClientMsg::Hello {
                        name,
                        protocol,
                        host_token,
                        password,
                    } => {
                        // Only the client holding the room's token becomes host, however fast
                        // anyone else connects.
                        if host_token == Some(token) && host_id.is_none() {
                            host_id = Some(id);
                            owner_id = Some(id);
                            p.info.host = true;
                        }
                        if protocol != PROTOCOL {
                            let _ = p.tx.send(ServerMsg::Rejected(format!(
                                "version mismatch (host {PROTOCOL}, you {protocol})"
                            )));
                            players.retain(|p| p.info.id != id);
                            continue;
                        }
                        p.info.name = p.forced_name.clone().unwrap_or_else(|| clean_name(&name));
                        // Everyone but the host: not taken out before, the password, a free slot.
                        let (lower, joined_as_host) = (p.info.name.to_lowercase(), p.info.host);
                        if !joined_as_host {
                            let why = if kicked.contains(&lower) {
                                Some(tr!(
                                    "the host took you out of this lobby",
                                    "このロビーからホストに外されました",
                                    "хост убрал тебя из этого лобби"
                                ))
                            } else if settings.password.is_some() && password != settings.password {
                                Some(if password.is_none() {
                                    tr!(
                                        "this lobby needs a password",
                                        "このロビーはパスワードが必要です",
                                        "в это лобби нужен пароль"
                                    )
                                } else {
                                    tr!("wrong password", "パスワードが違います", "неверный пароль")
                                })
                            } else if others_in(&players, id) >= settings.slots {
                                Some(tr!(
                                    "the lobby is full",
                                    "ロビーは満員です",
                                    "лобби заполнено"
                                ))
                            } else {
                                None
                            };
                            if let Some(why) = why {
                                if let Some(p) = players.iter().find(|p| p.info.id == id) {
                                    let _ = p.tx.send(ServerMsg::Rejected(why.to_string()));
                                }
                                players.retain(|p| p.info.id != id);
                                continue;
                            }
                        }
                        let Some(p) = players.iter_mut().find(|p| p.info.id == id) else {
                            continue;
                        };
                        p.hello = true;
                        common_dirty = true;
                        let _ = p.tx.send(ServerMsg::Welcome { id });
                        for (from, text) in &chat {
                            let _ = p.tx.send(ServerMsg::Chat {
                                from: from.clone(),
                                text: text.clone(),
                            });
                        }
                        dirty = true;
                    }
                    ClientMsg::Ping { t } => {
                        let _ = p.tx.send(ServerMsg::Pong {
                            t,
                            server: now_ms(),
                        });
                    }
                    ClientMsg::SelectMap(m) if is_host && phase == Phase::Lobby && !mapguessr => {
                        // Same map at a new rate: everyone still has it, they just re-ready.
                        let same_map = map.as_ref().is_some_and(|old| old.hash == m.hash);
                        let freestyle = m.freestyle;
                        map = Some(m);
                        for p in &mut players {
                            if !same_map {
                                p.info.has_map = false;
                            }
                            if !same_map || !freestyle {
                                p.info.difficulty = None;
                            }
                            p.info.ready = false;
                        }
                        dirty = true;
                    }
                    ClientMsg::Difficulty(d) if phase == Phase::Lobby => {
                        let d = d
                            .filter(|_| map.as_ref().is_some_and(|m| m.freestyle))
                            .map(|v| v.chars().take(MAX_DIFFICULTY_NAME).collect::<String>());
                        if p.info.difficulty != d {
                            p.info.difficulty = d;
                            dirty = true;
                        }
                    }
                    ClientMsg::HasMap(has) => {
                        p.info.has_map = has;
                        p.info.ready &= has;
                        dirty = true;
                    }
                    ClientMsg::Ready(r) if phase == Phase::Lobby => {
                        p.info.ready = r && p.info.has_map && !p.info.spectator;
                        dirty = true;
                    }
                    ClientMsg::Spectator(on) => {
                        p.info.spectator = on;
                        if on {
                            p.info.ready = false;
                        }
                        common_dirty = true;
                        dirty = true;
                    }
                    ClientMsg::StartMatch if is_host && phase == Phase::Lobby && !mapguessr => {
                        if let Some(m) = &map {
                            let mut any = false;
                            for p in players
                                .iter_mut()
                                .filter(|p| p.hello && p.info.ready && p.info.has_map)
                            {
                                p.in_match = true;
                                p.loaded = None;
                                p.info.status = Status::Loading;
                                p.info.result = None;
                                p.info.live = Live::default();
                                let _ = p.tx.send(ServerMsg::Prepare(m.clone()));
                                any = true;
                            }
                            if any {
                                phase = Phase::Loading {
                                    deadline: Instant::now() + LOAD_TIMEOUT,
                                };
                                dirty = true;
                            }
                        }
                    }
                    ClientMsg::Loaded(ok) => {
                        p.loaded = Some(ok);
                    }
                    ClientMsg::Mods(list) => {
                        let list: Vec<String> = list
                            .into_iter()
                            .take(40)
                            .filter(|m| {
                                (1..=4).contains(&m.len())
                                    && m.chars().all(|c| c.is_ascii_alphanumeric())
                            })
                            .collect();
                        if p.info.mods != list {
                            p.info.mods = list;
                            dirty = true;
                        }
                    }
                    ClientMsg::Picking(on) => {
                        let on = on && is_host;
                        if p.info.picking != on {
                            p.info.picking = on;
                            dirty = true;
                        }
                    }
                    ClientMsg::Live(l) => {
                        if p.in_match {
                            p.info.live = l;
                            dirty = true;
                        }
                    }
                    ClientMsg::Finished(f) if p.in_match => {
                        p.info.result = Some(f);
                        p.info.status = Status::Finished;
                        dirty = true;
                    }
                    _ => {}
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        // Everyone loaded (or the wait timed out): schedule the start.
        if let Phase::Loading { deadline } = phase {
            let waiting = players.iter().any(|p| p.in_match && p.loaded.is_none());
            if !waiting || Instant::now() >= deadline {
                let at = now_ms() + START_LEAD_MS;
                start_at = Some(at);
                match_map = map.clone();
                match_inputs.clear();
                match_skips.clear();
                skip_sent = false;
                team = match_map.as_ref().and_then(|m| m.defense).map(TeamRun::new);
                let mut started = false;
                for p in players.iter_mut().filter(|p| p.in_match) {
                    if p.loaded == Some(true) {
                        p.info.status = Status::Playing;
                        let _ = p.tx.send(ServerMsg::Start { at });
                        started = true;
                    } else {
                        p.in_match = false;
                        p.info.status = Status::Lobby;
                    }
                }
                phase = if started {
                    Phase::Playing
                } else {
                    Phase::Lobby
                };
                // Spectators watch from the start.
                if let (true, Some(m)) = (started, &map) {
                    let roster: Vec<(u32, String)> = players
                        .iter()
                        .filter(|p| p.in_match)
                        .map(|p| (p.info.id, p.info.name.clone()))
                        .collect();
                    for p in players
                        .iter_mut()
                        .filter(|p| p.hello && p.info.spectator && !p.in_match)
                    {
                        p.spectating = true;
                        let _ = p.tx.send(ServerMsg::Spectate {
                            map: m.clone(),
                            at,
                            players: roster.clone(),
                        });
                    }
                }
                dirty = true;
            }
        }
        if phase == Phase::Playing
            && let Some(t) = &mut team
        {
            t.update(players.iter().filter(|p| p.in_match).map(|p| &p.info));
        }
        // Every player still playing asked to skip the intro: skip it for all of them at once.
        if phase == Phase::Playing && !skip_sent && !match_skips.is_empty() {
            let mut playing = players
                .iter()
                .filter(|p| p.in_match && p.info.status == Status::Playing)
                .peekable();
            if playing.peek().is_some() && playing.all(|p| match_skips.contains(&p.info.id)) {
                skip_sent = true;
                for p in players.iter().filter(|p| p.in_match) {
                    let _ = p.tx.send(ServerMsg::SkipNow);
                }
            }
        }
        // Everyone still in the match has finished (or left): publish results, back to the lobby.
        if phase == Phase::Playing
            && players
                .iter()
                .filter(|p| p.in_match)
                .all(|p| p.info.status == Status::Finished)
        {
            let results: Vec<PlayerInfo> = players
                .iter()
                .filter(|p| p.in_match)
                .map(|p| p.info.clone())
                .collect();
            if let Some(hook) = MATCH_OVER.get() {
                hook(&results);
            }
            for p in &mut players {
                let _ = p.tx.send(ServerMsg::Results(results.clone()));
                p.in_match = false;
                p.spectating = false;
                p.info.ready = false;
                p.info.status = Status::Lobby;
            }
            phase = Phase::Lobby;
            dirty = true;
        }

        // Mapguessr: once the answer has shown, start the next round (or end the game); show the
        // answer once everyone has it or is out of guesses, or the time is up.
        if let Some(g) = &mut guess {
            g.players
                .retain(|id| players.iter().any(|p| p.info.id == *id));
            let now = Instant::now();
            match g.reveal_until {
                Some(until) if now >= until => {
                    let maps = common_maps(&g.players, &libraries, &g.used);
                    if g.last || g.players.is_empty() || maps.is_empty() {
                        for p in &mut players {
                            p.info.status = Status::Lobby;
                            p.info.guessed = false;
                            p.info.tries = 0;
                        }
                        guess = None;
                    } else {
                        let (hash, song) = maps[random_below(maps.len())];
                        g.round += 1;
                        g.answer = (hash, song);
                        g.used.insert(song);
                        g.reveal_until = None;
                        g.got.clear();
                        g.ends = now + GUESS_ROUND;
                        // Somewhere between a tenth and two thirds of the way through.
                        let from = 0.1 + random_below(1000) as f64 / 1000.0 * 0.55;
                        let msg = ServerMsg::GuessRound {
                            round: g.round,
                            rounds: g.rounds,
                            hash,
                            from,
                            seconds: GUESS_ROUND.as_secs() as u32,
                        };
                        for p in players.iter_mut().filter(|p| p.hello) {
                            if g.players.contains(&p.info.id) {
                                p.info.guessed = false;
                                p.info.tries = GUESS_TRIES;
                                p.info.status = Status::Playing;
                            }
                            let _ = p.tx.send(msg.clone());
                        }
                    }
                    dirty = true;
                }
                Some(_) => {}
                None => {
                    let done = |id: &u32| {
                        players
                            .iter()
                            .find(|p| p.info.id == *id)
                            .is_none_or(|p| p.info.guessed || p.info.tries == 0)
                    };
                    if now >= g.ends || g.players.iter().all(done) {
                        g.last = g.round >= g.rounds
                            || common_maps(&g.players, &libraries, &g.used).is_empty();
                        g.reveal_until = Some(now + GUESS_REVEAL);
                        let msg = ServerMsg::GuessReveal {
                            hash: g.answer.0,
                            got: g.got.clone(),
                            last: g.last,
                        };
                        for p in players.iter().filter(|p| p.hello) {
                            let _ = p.tx.send(msg.clone());
                        }
                        dirty = true;
                    }
                }
            }
        }
        if mapguessr && std::mem::take(&mut common_dirty) {
            let ids: Vec<u32> = players
                .iter()
                .filter(|p| p.hello && !p.info.spectator)
                .map(|p| p.info.id)
                .collect();
            let all_in =
                !ids.is_empty() && ids.iter().all(|id| libraries.get(id).is_some_and(|l| l.1));
            common =
                all_in.then(|| common_maps(&ids, &libraries, &Default::default()).len() as u32);
            dirty = true;
        }

        let in_match = phase != Phase::Lobby || guess.is_some();
        let interval = if in_match {
            MATCH_BROADCAST
        } else {
            Duration::ZERO
        };
        if dirty && last_broadcast.elapsed() >= interval {
            let room = ServerMsg::Room {
                players: players
                    .iter()
                    .filter(|p| p.hello)
                    .map(|p| p.info.clone())
                    .collect(),
                map: map.clone(),
                in_match,
                mapguessr,
                common,
                team: team.as_ref().map(|t| t.state),
                locked: settings.password.is_some(),
                slots: settings.slots,
            };
            for p in players.iter().filter(|p| p.hello) {
                let _ = p.tx.send(room.clone());
            }
            if let Some(s) = &summary {
                let mut s = s.lock().unwrap();
                s.players = players.iter().filter(|p| p.hello).count() as u32;
                s.host = players
                    .iter()
                    .find(|p| p.info.host)
                    .map(|p| p.info.name.clone())
                    .unwrap_or_default();
                s.map = map.as_ref().map(MapInfo::label);
                s.in_match = in_match;
                s.locked = settings.password.is_some();
                s.slots = settings.slots;
                s.defense = map.as_ref().is_some_and(|m| m.defense.is_some());
            }
            dirty = false;
            last_broadcast = Instant::now();
        }
    }
    // Dropping `players` closes every writer, which shuts the sockets.
}

// ---------------------------------------------------------------------------------------------
// Client side

pub struct Client {
    tx: Sender<ClientMsg>,
    /// Big transfers (a map set's parts): they go out only while nothing else waits to.
    bulk: SyncSender<(u64, ClientMsg)>,
    /// Bumped when the lobby map we pick changes: what's still queued for the old one is dropped.
    generation: Arc<AtomicU64>,
    /// Messages tagged with when they arrived, so ping round trips don't include poll delay.
    rx: Receiver<(Instant, ServerMsg)>,
    stream: TcpStream,
    epoch: Instant,
    best_rtt: f64,
    /// server_ms - client_ms, from the lowest-latency ping seen.
    offset: f64,
    pub rtt_ms: f64,
    pub id: Option<u32>,
    /// Messages for `poll`.
    ready: std::collections::VecDeque<ServerMsg>,
    /// Waiting for the first clock sync: a message with a server time, and what came after it.
    held: Vec<ServerMsg>,
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// Accepts `host`, `host:port`, `[v6]:port`; the port defaults to 7777.
fn resolve(addr: &str) -> Result<std::net::SocketAddr, String> {
    let addr = addr.trim();
    let with_port = if addr.parse::<std::net::SocketAddr>().is_ok() {
        addr.to_string()
    } else if addr.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{addr}]:{DEFAULT_PORT}")
    } else if addr
        .rsplit_once(':')
        .is_some_and(|(_, p)| p.parse::<u16>().is_ok())
    {
        addr.to_string()
    } else {
        format!("{addr}:{DEFAULT_PORT}")
    };
    with_port
        .to_socket_addrs()
        .map_err(|e| tr!("can't resolve {addr}: {e}", "{addr}が見つかりません: {e}", "не удаётся найти {addr}: {e}"; [] [addr, e]))?
        .next()
        .ok_or_else(|| tr!("can't resolve {addr}", "{addr}が見つかりません", "не удаётся найти {addr}"; [] [addr]))
}

/// Parts of a big transfer queued ahead of the socket. Few, so a message sent meanwhile isn't
/// stuck behind many of them.
const BULK_QUEUE: usize = 2;
/// How long the writer waits for a message before looking at the big transfers again.
const BULK_POLL: Duration = Duration::from_millis(10);
/// Bytes the socket may hold that the network hasn't taken yet. Without a limit the system
/// queues megabytes of a map set there on a slow upload, and a message written after them waits
/// for all of it.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
const UNSENT_LIMIT: i32 = 64 * 1024;

/// Sends a big transfer's messages (see [`Client::bulk_sender`]).
#[derive(Clone)]
pub struct BulkSender {
    tx: SyncSender<(u64, ClientMsg)>,
    generation: Arc<AtomicU64>,
    mine: u64,
}

impl BulkSender {
    /// False once it's no use going on: the lobby map changed, or the connection is gone.
    pub fn send(&self, msg: ClientMsg) -> bool {
        self.is_current() && self.tx.send((self.mine, msg)).is_ok() && self.is_current()
    }

    fn is_current(&self) -> bool {
        self.generation.load(Ordering::SeqCst) == self.mine
    }
}

/// The connection's writer: everything sent goes out in order, a big transfer's parts only
/// while nothing else is waiting. Picking a map other than the last one picked drops the parts
/// still queued (they were for the old map).
fn write_loop(
    writer: &mut TcpStream,
    out: &Receiver<ClientMsg>,
    bulk: &Receiver<(u64, ClientMsg)>,
    generation: &AtomicU64,
) {
    let mut picked: Option<u64> = None;
    // Another handle on the socket, to ask how much it holds.
    let probe = writer.try_clone().ok();
    let mut write = |msg: &ClientMsg| {
        if let ClientMsg::SelectMap(m) = msg {
            if picked.is_some_and(|h| h != m.hash) {
                generation.fetch_add(1, Ordering::SeqCst);
            }
            picked = Some(m.hash);
        }
        send_line(writer, msg).is_ok()
    };
    loop {
        match out.try_recv() {
            Ok(msg) => {
                if !write(&msg) {
                    return;
                }
                continue;
            }
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {}
        }
        let room = probe.as_ref().is_none_or(|p| backlog(p) <= BULK_BACKLOG);
        if room && let Ok((made_for, msg)) = bulk.try_recv() {
            if made_for == generation.load(Ordering::SeqCst) && !write(&msg) {
                return;
            }
            continue;
        }
        match out.recv_timeout(BULK_POLL) {
            Ok(msg) => {
                if !write(&msg) {
                    return;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// macOS holds a blocking send back by the socket's whole buffer, not by TCP_NOTSENT_LOWAT
/// (that only tells when it's writable): there a big transfer's next part waits until the
/// socket holds at most this much (sent and not acknowledged yet, or not sent).
const BULK_BACKLOG: usize = 512 * 1024;

/// What the socket holds that the other end hasn't acknowledged, where only asking tells.
#[cfg(target_vendor = "apple")]
fn backlog(stream: &TcpStream) -> usize {
    use std::os::fd::AsRawFd;
    /// <sys/socket.h>'s SO_NWRITE.
    const SO_NWRITE: libc::c_int = 0x1024;
    let mut value: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: a valid socket, and a c_int option given with its size.
    let ok = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            SO_NWRITE,
            (&mut value as *mut libc::c_int).cast(),
            &mut len,
        )
    } == 0;
    if ok { value.max(0) as usize } else { 0 }
}

/// Elsewhere the system keeps it small by itself (see [`limit_unsent`]).
#[cfg(not(target_vendor = "apple"))]
fn backlog(_stream: &TcpStream) -> usize {
    0
}

/// The socket option for it: libc names it on Linux and Android only.
#[cfg(any(target_os = "linux", target_os = "android"))]
const NOTSENT_LOWAT: libc::c_int = libc::TCP_NOTSENT_LOWAT;
/// macOS's, from <netinet/tcp.h>.
#[cfg(target_vendor = "apple")]
const NOTSENT_LOWAT: libc::c_int = 0x201;

/// Keeps what the socket holds unsent small (see [`UNSENT_LIMIT`]), where the system can.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn limit_unsent(stream: &TcpStream) {
    use std::os::fd::AsRawFd;
    let value: libc::c_int = UNSENT_LIMIT;
    // SAFETY: a valid socket, and a c_int option given with its size.
    unsafe {
        libc::setsockopt(
            stream.as_raw_fd(),
            libc::IPPROTO_TCP,
            NOTSENT_LOWAT,
            (&value as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
}

/// Windows sizes its send buffer to what the connection carries in flight by itself.
#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn limit_unsent(_stream: &TcpStream) {}

impl Client {
    pub fn connect(addr: &str, name: &str, host_token: Option<u64>) -> Result<Client, String> {
        Client::connect_with(addr, name, host_token, None)
    }

    /// `connect`, giving the lobby's password.
    pub fn connect_with(
        addr: &str,
        name: &str,
        host_token: Option<u64>,
        password: Option<String>,
    ) -> Result<Client, String> {
        let sa = resolve(addr)?;
        let stream = TcpStream::connect_timeout(&sa, Duration::from_secs(5)).map_err(|e| tr!("can't connect to {sa}: {e}", "{sa}に接続できません: {e}", "не удаётся подключиться к {sa}: {e}"; [] [sa, e]))?;
        Client::over(BufReader::new(stream), name, host_token, password)
    }

    /// The room protocol over a connection that's already open (the online server's, after
    /// joining a room there; its reader may hold buffered input).
    pub fn over(
        reader: BufReader<TcpStream>,
        name: &str,
        host_token: Option<u64>,
        password: Option<String>,
    ) -> Result<Client, String> {
        // Timeouts are per handle on Windows: clear the request ones on the reader's own handle
        // too, not just the clone, or a quiet lobby drops after 10 s there.
        let _ = reader.get_ref().set_read_timeout(None);
        let _ = reader.get_ref().set_write_timeout(None);
        let stream = reader.get_ref().try_clone().map_err(|e| e.to_string())?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(None);
        let _ = stream.set_write_timeout(None);
        let mut writer = stream.try_clone().map_err(|e| e.to_string())?;
        let epoch = Instant::now();

        limit_unsent(&writer);
        let (tx, out) = mpsc::channel::<ClientMsg>();
        let (bulk, bulk_out) = mpsc::sync_channel::<(u64, ClientMsg)>(BULK_QUEUE);
        let generation = Arc::new(AtomicU64::new(0));
        let current = generation.clone();
        thread::spawn(move || write_loop(&mut writer, &out, &bulk_out, &current));
        let (inbox, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = reader;
            let mut line = String::new();
            while let Ok(Some(())) = read_message(&mut reader, &mut line) {
                if let Ok(msg) = serde_json::from_str::<ServerMsg>(&line)
                    && inbox.send((Instant::now(), msg)).is_err()
                {
                    return;
                }
            }
            let _ = inbox.send((
                Instant::now(),
                ServerMsg::Disconnected(
                    tr!(
                        "connection closed",
                        "接続が切れました",
                        "соединение закрыто"
                    )
                    .into(),
                ),
            ));
        });
        // Ping quickly at first to sync clocks, then once a second to track drift.
        let pinger = tx.clone();
        thread::spawn(move || {
            for i in 0u32.. {
                let t = epoch.elapsed().as_secs_f64() * 1000.0;
                if pinger.send(ClientMsg::Ping { t }).is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(if i < 10 { 100 } else { 1000 }));
            }
        });
        let _ = tx.send(ClientMsg::Hello {
            name: name.to_string(),
            protocol: PROTOCOL,
            host_token,
            password,
        });
        Ok(Client {
            tx,
            bulk,
            generation,
            rx,
            stream,
            epoch,
            best_rtt: f64::INFINITY,
            offset: 0.0,
            rtt_ms: 0.0,
            id: None,
            ready: std::collections::VecDeque::new(),
            held: Vec::new(),
        })
    }

    pub fn send(&self, msg: ClientMsg) {
        let _ = self.tx.send(msg);
    }

    /// For sending a big transfer from another thread: its messages wait for everything sent
    /// with [`Client::send`], and it stops when we pick another lobby map.
    pub fn bulk_sender(&self) -> BulkSender {
        BulkSender {
            tx: self.bulk.clone(),
            generation: self.generation.clone(),
            mine: self.generation.load(Ordering::SeqCst),
        }
    }

    /// Drains incoming messages, handling clock sync internally.
    pub fn poll(&mut self) -> Vec<ServerMsg> {
        while let Ok((arrived, msg)) = self.rx.try_recv() {
            self.take_in(arrived, msg);
        }
        self.ready.drain(..).collect()
    }

    fn synced(&self) -> bool {
        self.best_rtt.is_finite()
    }

    /// One incoming message, queued for `poll`; what the clock sync keeps for itself never comes
    /// out. Before the first sync a server time can't be placed on our clock (a late spectator
    /// would watch from the wrong point), so such a message waits for it, and in order, so does
    /// what came after it.
    fn take_in(&mut self, arrived: Instant, msg: ServerMsg) {
        let msg = match self.clock_sync(arrived, msg) {
            Some(msg) => msg,
            None => {
                if self.synced() {
                    self.ready.extend(self.held.drain(..));
                }
                return;
            }
        };
        // A dead link never syncs, so what waits for the sync would wait forever.
        if matches!(msg, ServerMsg::Disconnected(_) | ServerMsg::Rejected(_)) {
            self.held.clear();
            self.ready.push_back(msg);
            return;
        }
        let timed = matches!(
            msg,
            ServerMsg::Start { .. }
                | ServerMsg::Spectate { .. }
                | ServerMsg::LastManStart { .. }
                | ServerMsg::Skipped { at: Some(_), .. }
        );
        if !self.synced() && (timed || !self.held.is_empty()) {
            self.held.push(msg);
        } else {
            self.ready.push_back(msg);
        }
    }

    fn clock_sync(&mut self, arrived: Instant, msg: ServerMsg) -> Option<ServerMsg> {
        match msg {
            ServerMsg::Pong { t, server } => {
                let now = arrived.duration_since(self.epoch).as_secs_f64() * 1000.0;
                let rtt = now - t;
                self.rtt_ms = rtt;
                // Trust the fastest round trip; let the bar rise slowly so clock drift is tracked.
                self.best_rtt += 0.05;
                if rtt <= self.best_rtt {
                    self.best_rtt = rtt;
                    self.offset = server + rtt / 2.0 - now;
                }
                None
            }
            ServerMsg::Welcome { id } => {
                self.id = Some(id);
                Some(ServerMsg::Welcome { id })
            }
            other => Some(other),
        }
    }

    /// Local instant corresponding to a server timestamp.
    /// A server time from before this connection (a round a late spectator joins) maps to an
    /// instant before it.
    pub fn local_instant(&self, server_ms: f64) -> Instant {
        let local_ms = server_ms - self.offset;
        if !local_ms.is_finite() {
            return self.epoch;
        }
        let span = Duration::from_secs_f64(local_ms.abs() / 1000.0);
        if local_ms >= 0.0 {
            self.epoch + span
        } else {
            self.epoch.checked_sub(span).unwrap_or(self.epoch)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_map_without_notes_still_reaches_the_room() {
        use super::{ClientMsg, MapInfo, MapStats};
        let stats = MapStats {
            stars: f32::NAN,
            length_ms: 0.0,
            bpm: f32::INFINITY,
            od: 5.0,
            hp: f32::NEG_INFINITY,
            creator: "mapper".into(),
        };
        let pick = |stats: MapStats| {
            let msg = ClientMsg::SelectMap(MapInfo {
                hash: 1,
                artist: "A".into(),
                title: "T".into(),
                version: "V".into(),
                rate: 1.0,
                from: None,
                set_id: None,
                mods: Vec::new(),
                multiverse: None,
                shapeshift: None,
                seed: None,
                defense: None,
                stats: Some(Box::new(stats)),
                host_mods: false,
                freestyle: false,
            });
            serde_json::from_str::<ClientMsg>(&serde_json::to_string(&msg).unwrap()).is_ok()
        };
        assert!(
            !pick(stats.clone()),
            "JSON writes them as null, which doesn't read back"
        );
        assert!(pick(stats.clone().finite()));
        let known = stats.finite();
        assert_eq!(
            (known.stars, known.length_ms, known.bpm, known.od, known.hp),
            (-1.0, 0.0, -1.0, 5.0, -1.0)
        );
    }

    #[test]
    fn censor_stars_swearing_and_leaves_words_alone() {
        use super::censor;
        assert_eq!(censor("бля, ну ты и сука"), "***, ну ты и ****");
        assert_eq!(censor("ПИЗДЕЦ!!! нахуй это"), "******!!! ***** это");
        assert_eq!(censor("заебал уже, долбоёб"), "****** уже, *******");
        assert_eq!(censor("xуй 6ляяя п1зда"), "*** ***** *****");
        assert_eq!(censor("what the fuuuck, sh1t"), "what the ******, ****");
        assert_eq!(censor("f*ck you"), "**** you");
        // Ordinary words with a swear inside stay.
        for ok in [
            "корабля",
            "рубля",
            "застрахую",
            "хлеб",
            "небо",
            "себе",
            "сукно",
            "бляха",
            "бляшка",
            "спидран",
            "скипидар",
            "плохую",
            "тихую",
            "психую",
            "сучок",
            "оскорблять",
            "команда",
            "hello there",
            "shiitake",
        ] {
            assert_eq!(censor(ok), ok);
        }
        assert_eq!(censor(""), "");
        // `TAIKO_CENSOR_WORDS=<file>`: print the words of a word list (one a line) it stars out.
        if let Some(f) = std::env::var_os("TAIKO_CENSOR_WORDS") {
            for w in std::fs::read_to_string(f).unwrap().lines() {
                if censor(w) != w {
                    println!("starred: {w}");
                }
            }
        }
        assert_eq!(censor("gg wp 300x"), "gg wp 300x");
    }

    use super::*;

    #[test]
    fn resolves_addresses_with_default_port() {
        assert_eq!(resolve("127.0.0.1").unwrap().port(), DEFAULT_PORT);
        assert_eq!(resolve("127.0.0.1:9000").unwrap().port(), 9000);
        assert_eq!(resolve("::1").unwrap().port(), DEFAULT_PORT);
        assert_eq!(resolve("[::1]:9001").unwrap().port(), 9001);
    }

    /// The next message like `pred`, skipping the ones before it. What came after it stays
    /// queued: two messages can arrive together, and the next wait may want the second.
    fn wait_for<F: Fn(&ServerMsg) -> bool>(c: &mut Client, pred: F) -> ServerMsg {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            while let Ok((arrived, msg)) = c.rx.try_recv() {
                c.take_in(arrived, msg);
                while let Some(m) = c.ready.pop_front() {
                    if pred(&m) {
                        return m;
                    }
                }
            }
            assert!(Instant::now() < until, "timed out waiting for message");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_server_time_and_what_follows_it_wait_for_the_first_clock_sync() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut c =
            Client::connect(&listener.local_addr().unwrap().to_string(), "me", None).unwrap();
        let now = Instant::now();
        c.take_in(now, ServerMsg::Welcome { id: 3 });
        c.take_in(now, ServerMsg::Start { at: 5_000.0 });
        c.take_in(now, ServerMsg::SkipNow);
        assert_eq!(c.ready.len(), 1, "only the welcome is out");
        c.take_in(
            now,
            ServerMsg::Pong {
                t: 0.0,
                server: 1_000.0,
            },
        );
        let order: Vec<_> = c.ready.drain(..).collect();
        assert!(matches!(
            order[..],
            [
                ServerMsg::Welcome { id: 3 },
                ServerMsg::Start { .. },
                ServerMsg::SkipNow
            ]
        ));
        c.take_in(now, ServerMsg::Start { at: 9_000.0 });
        assert_eq!(c.ready.len(), 1, "synced: straight out");
    }

    #[test]
    fn room_accepts_ipv4_and_ipv6() {
        let server = host(0, false).unwrap();
        let port = server.port;
        let mut v4 = Client::connect(&format!("127.0.0.1:{port}"), "v4", None).unwrap();
        wait_for(&mut v4, |m| matches!(m, ServerMsg::Welcome { .. }));
        // IPv6 loopback may be disabled on some machines; only check it when it exists.
        if std::net::TcpListener::bind("[::1]:0").is_ok() {
            let mut v6 = Client::connect(&format!("[::1]:{port}"), "v6", None).unwrap();
            wait_for(&mut v6, |m| matches!(m, ServerMsg::Welcome { .. }));
        }
    }

    #[test]
    fn oversized_message_drops_the_connection() {
        let server = host(0, false).unwrap();
        let port = server.port;
        let mut raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let junk = vec![b'x'; (MAX_LINE as usize) + 10];
        let _ = raw.write_all(&junk);
        raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = [0u8; 16];
        // The host closes the socket: read returns 0 (EOF) or an error, rather than hanging.
        let res = std::io::Read::read(&mut raw, &mut buf);
        assert!(
            matches!(res, Ok(0) | Err(_)),
            "connection still open: {res:?}"
        );
    }

    #[test]
    fn mapguessr_game_over_localhost() {
        let server = host(0, true).unwrap();
        let addr = format!("127.0.0.1:{}", server.port);
        let mut a = Client::connect(&addr, "alice", Some(server.token)).unwrap();
        wait_for(&mut a, |m| matches!(m, ServerMsg::Welcome { .. }));
        let mut b = Client::connect(&addr, "bob", None).unwrap();
        wait_for(&mut b, |m| matches!(m, ServerMsg::Welcome { .. }));
        // Maps 2 and 3 (songs 20 and 30) are the ones both have; bob's list comes in two parts.
        a.send(ClientMsg::Library {
            maps: vec![(1, 10), (2, 20), (3, 30)],
            done: true,
        });
        b.send(ClientMsg::Library {
            maps: vec![(2, 20)],
            done: false,
        });
        b.send(ClientMsg::Library {
            maps: vec![(3, 30), (4, 40)],
            done: true,
        });
        wait_for(&mut a, |m| {
            matches!(
                m,
                ServerMsg::Room {
                    mapguessr: true,
                    common: Some(2),
                    ..
                }
            )
        });
        // Only the host starts it.
        b.send(ClientMsg::StartGuessr { rounds: 5 });
        thread::sleep(Duration::from_millis(100));
        a.send(ClientMsg::StartGuessr { rounds: 5 });
        let ServerMsg::GuessRound {
            round: 1,
            hash,
            from,
            ..
        } = wait_for(&mut a, |m| matches!(m, ServerMsg::GuessRound { .. }))
        else {
            unreachable!()
        };
        assert!([2, 3].contains(&hash) && (0.1..0.7).contains(&from));
        assert!(
            matches!(wait_for(&mut b, |m| matches!(m, ServerMsg::GuessRound { .. })), ServerMsg::GuessRound { hash: h, .. } if h == hash)
        );
        let song = hash * 10;
        // Alice gets it (any difficulty of the song: another hash, same song key); bob runs out.
        a.send(ClientMsg::Guess { hash: 99, song });
        for left in (0..GUESS_TRIES).rev() {
            b.send(ClientMsg::Guess { hash: 1, song: 10 });
            assert!(
                matches!(wait_for(&mut b, |m| matches!(m, ServerMsg::GuessWrong { .. })), ServerMsg::GuessWrong { tries } if tries == left)
            );
        }
        let ServerMsg::GuessReveal {
            hash: answer,
            got,
            last,
        } = wait_for(&mut b, |m| matches!(m, ServerMsg::GuessReveal { .. }))
        else {
            unreachable!()
        };
        assert_eq!(answer, hash);
        assert!(!last);
        assert!(
            got.len() == 1 && got[0].1 > 100 && got[0].1 <= 200,
            "{got:?}"
        );
        // The other map's song next, and then it's over: there's no third map everyone has.
        let ServerMsg::GuessRound {
            round: 2,
            hash: second,
            ..
        } = wait_for(&mut a, |m| matches!(m, ServerMsg::GuessRound { .. }))
        else {
            unreachable!()
        };
        assert_ne!(second, hash);
        a.send(ClientMsg::Guess {
            hash: second,
            song: second * 10,
        });
        b.send(ClientMsg::Guess {
            hash: second,
            song: second * 10,
        });
        assert!(
            matches!(wait_for(&mut a, |m| matches!(m, ServerMsg::GuessReveal { .. })), ServerMsg::GuessReveal { last: true, ref got, .. } if got.len() == 2)
        );
        let ServerMsg::Room { players, .. } = wait_for(
            &mut a,
            |m| matches!(m, ServerMsg::Room { in_match: false, players, .. } if players.iter().any(|p| p.points > 0)),
        ) else {
            unreachable!()
        };
        let points = |n: &str| {
            players
                .iter()
                .find(|p| p.name == n)
                .map(|p| p.points)
                .unwrap()
        };
        assert!(points("alice") > points("bob") && points("bob") > 100);
    }

    #[test]
    fn players_tell_the_room_their_own_mods() {
        let server = host(0, false).unwrap();
        let mut a = Client::connect(
            &format!("127.0.0.1:{}", server.port),
            "alice",
            Some(server.token),
        )
        .unwrap();
        wait_for(&mut a, |m| matches!(m, ServerMsg::Welcome { .. }));
        a.send(ClientMsg::Mods(vec![
            "HD".into(),
            "HR".into(),
            "<script>".into(),
        ]));
        let ServerMsg::Room { players, .. } = wait_for(
            &mut a,
            |m| matches!(m, ServerMsg::Room { players, .. } if !players.is_empty() && !players[0].mods.is_empty()),
        ) else {
            unreachable!()
        };
        assert_eq!(players[0].mods, ["HD", "HR"], "odd ones left out");
    }

    #[test]
    fn the_room_counts_each_players_tag_ins_for_the_map() {
        let mut t = TeamRun::new(Defense {
            tag_ins: 2,
            ..Defense::DEFAULT
        });
        assert!(t.tag_in(1) && t.tag_in(1));
        assert!(!t.tag_in(1), "player 1 has used both");
        assert!(t.tag_in(2), "player 2 has their own");
        let mut none = TeamRun::new(Defense {
            tag_ins: 0,
            ..Defense::DEFAULT
        });
        assert!(!none.tag_in(1));
    }

    #[test]
    fn the_room_pays_for_defense_from_greats_and_shields_take_misses_first() {
        let player = |great: u32, miss: u32| PlayerInfo {
            id: 1,
            name: String::new(),
            host: false,
            ready: false,
            has_map: true,
            status: Status::Playing,
            live: Live {
                great,
                miss,
                ..Live::default()
            },
            result: None,
            spectator: false,
            picking: false,
            points: 0,
            guessed: false,
            tries: 0,
            maps: None,
            mods: Vec::new(),
            difficulty: None,
        };
        // 10 lives: a life is dear (a heal 200, a shield 150).
        let mut t = TeamRun::new(Defense {
            lives: 10,
            bars: 8,
            ..Defense::DEFAULT
        });
        t.update([player(250, 0), player(50, 1)].iter());
        assert_eq!((t.state.gold, t.state.lives), (300, 9));
        assert_eq!(
            (
                DefenseItem::Heal.price(&t.state),
                DefenseItem::Shield.price(&t.state)
            ),
            (200, 150)
        );
        assert!(t.buy(DefenseItem::Heal, 0.0, 0.0));
        assert_eq!((t.state.gold, t.state.lives, t.state.heals), (100, 10, 1));
        assert_eq!(
            DefenseItem::Heal.price(&t.state),
            320,
            "every heal costs more"
        );
        assert!(!t.buy(DefenseItem::Heal, 0.0, 0.0), "full again");
        assert!(!t.buy(DefenseItem::Shield, 0.0, 0.0), "100 gold of 150");
        // A hundred more greats: it can.
        t.update([player(350, 0), player(50, 1)].iter());
        assert!(t.buy(DefenseItem::Shield, 0.0, 0.0));
        assert_eq!((t.state.gold, t.state.shield, t.state.shields), (50, 3, 1));
        assert_eq!(
            DefenseItem::Shield.price(&t.state),
            240,
            "every shield costs more"
        );
        // Four more through: the shield takes three, one costs a life.
        t.update([player(350, 3), player(50, 2)].iter());
        assert_eq!((t.state.shield, t.state.lives), (0, 9));
        assert!(!t.buy(DefenseItem::DonTower, 0.0, 1000.0), "50 gold of 120");
        // More greats pay for towers of both kinds, one at a time and dearer each time.
        t.update([player(2000, 3), player(50, 2)].iter());
        assert_eq!(DefenseItem::DonTower.price(&t.state), 120);
        assert!(t.buy(DefenseItem::DonTower, 0.0, 1000.0));
        assert_eq!(DefenseItem::KatTower.price(&t.state), 180);
        assert!(
            !t.buy(DefenseItem::KatTower, 500.0, 1500.0),
            "a tower is already up"
        );
        assert!(t.buy(DefenseItem::KatTower, 1000.0, 2000.0));
        assert_eq!((t.state.towers, t.state.tower_buys), (2, 2));
        assert_eq!(DefenseItem::DonTower.price(&t.state), 270);
        // With more lives to start with, lives are cheap.
        let lots = TeamState {
            max: 50,
            ..TeamState::default()
        };
        assert_eq!(
            (
                DefenseItem::Heal.price(&lots),
                DefenseItem::Shield.price(&lots)
            ),
            (40, 30)
        );
        let most = TeamState {
            max: 100,
            ..TeamState::default()
        };
        assert_eq!(
            (
                DefenseItem::Heal.price(&most),
                DefenseItem::Shield.price(&most)
            ),
            (20, 15)
        );
        // Wiped out: nothing more to buy.
        t.update([player(2000, 30), player(30, 2)].iter());
        assert_eq!(t.state.lives, 0);
        assert!(!t.buy(DefenseItem::Slow, 0.0, 0.0));
    }

    #[test]
    fn defense_rules_step_round_and_old_lobby_maps_still_parse() {
        // 1: 25 lives on to 50, 100, 10 and round; 2: 8 bars on to 16, 32, 4.
        let steps = |o: DefenseOption, f: fn(&Defense) -> u32| -> Vec<u32> {
            std::iter::successors(Some(Defense::DEFAULT), |&d| Some(o.step(d)))
                .skip(1)
                .take(4)
                .map(|d| f(&d))
                .collect()
        };
        assert_eq!(steps(DefenseOption::Lives, |d| d.lives), [50, 100, 10, 25]);
        assert_eq!(steps(DefenseOption::Bars, |d| d.bars), [16, 32, 4, 8]);
        // Rules from before the newer options get their defaults.
        let d: Defense = serde_json::from_str(r#"{"lives":10,"bars":4}"#).unwrap();
        assert_eq!((d.tag_ins, d.shop, d.maze), (2, true, true));
        // Each option in the settings panel steps round its values.
        let tag_ins: Vec<u32> =
            std::iter::successors(Some(d), |&d| Some(DefenseOption::TagIns.step(d)))
                .skip(1)
                .take(5)
                .map(|d| d.tag_ins)
                .collect();
        assert_eq!(tag_ins, [3, 5, 0, 1, 2]);
        let off = DefenseOption::Shop.step(DefenseOption::Maze.step(d));
        assert_eq!((off.shop, off.maze), (false, false));
        assert_eq!(
            DefenseOption::TagIns.value(&Defense { tag_ins: 0, ..d }),
            "off"
        );
        // A room on an older build leaves it out; it's an ordinary match then.
        let old = r#"{"hash":1,"artist":"a","title":"t","version":"v","rate":1.0}"#;
        assert_eq!(serde_json::from_str::<MapInfo>(old).unwrap().defense, None);
        let mut m: MapInfo = serde_json::from_str(old).unwrap();
        m.defense = Some(Defense {
            lives: 50,
            bars: 4,
            ..Defense::DEFAULT
        });
        let back: MapInfo = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back.defense, m.defense);
    }

    #[test]
    fn freestyle_keeps_each_players_difficulty_until_the_map_or_the_mode_changes() {
        let server = host(0, false).unwrap();
        let addr = format!("127.0.0.1:{}", server.port);
        let mut a = Client::connect(&addr, "alice", Some(server.token)).unwrap();
        wait_for(&mut a, |m| matches!(m, ServerMsg::Welcome { .. }));
        let mut b = Client::connect(&addr, "bob", None).unwrap();
        wait_for(&mut b, |m| matches!(m, ServerMsg::Welcome { .. }));
        let bobs = |m: &ServerMsg| match m {
            ServerMsg::Room { players, .. } => players
                .iter()
                .find(|p| p.name == "bob")
                .and_then(|p| p.difficulty.clone()),
            _ => None,
        };
        let map = |hash: u64, freestyle: bool| MapInfo {
            hash,
            artist: "a".into(),
            title: "t".into(),
            version: "Oni".into(),
            rate: 1.0,
            from: None,
            set_id: None,
            mods: Vec::new(),
            multiverse: None,
            shapeshift: None,
            seed: None,
            defense: None,
            stats: None,
            host_mods: false,
            freestyle,
        };
        a.send(ClientMsg::SelectMap(map(1, false)));
        wait_for(&mut b, |m| {
            matches!(m, ServerMsg::Room { map: Some(_), .. })
        });
        // Not freestyle: the host's difficulty for everyone.
        b.send(ClientMsg::Difficulty(Some("Hard".into())));
        b.send(ClientMsg::HasMap(true));
        let room = wait_for(
            &mut b,
            |m| matches!(m, ServerMsg::Room { players, .. } if players.iter().any(|p| p.has_map)),
        );
        assert_eq!(bobs(&room), None);

        a.send(ClientMsg::SelectMap(map(1, true)));
        wait_for(
            &mut b,
            |m| matches!(m, ServerMsg::Room { map: Some(m), .. } if m.freestyle),
        );
        b.send(ClientMsg::Difficulty(Some("Hard".into())));
        wait_for(&mut b, |m| bobs(m).as_deref() == Some("Hard"));
        // The same map at another rate keeps it; freestyle off, or another map, drops it.
        let mut faster = map(1, true);
        faster.rate = 1.2;
        a.send(ClientMsg::SelectMap(faster));
        wait_for(&mut b, |m| {
            matches!(m, ServerMsg::Room { map: Some(m), .. } if m.rate > 1.1)
                && bobs(m).as_deref() == Some("Hard")
        });
        a.send(ClientMsg::SelectMap(map(1, false)));
        wait_for(&mut b, |m| {
            matches!(m, ServerMsg::Room { map: Some(m), .. } if !m.freestyle) && bobs(m).is_none()
        });
        a.send(ClientMsg::SelectMap(map(1, true)));
        wait_for(
            &mut b,
            |m| matches!(m, ServerMsg::Room { map: Some(m), .. } if m.freestyle),
        );
        b.send(ClientMsg::Difficulty(Some("x".repeat(500))));
        let long = wait_for(&mut b, |m| bobs(m).is_some());
        assert_eq!(bobs(&long).unwrap().chars().count(), MAX_DIFFICULTY_NAME);
        a.send(ClientMsg::SelectMap(map(2, true)));
        wait_for(&mut b, |m| {
            matches!(m, ServerMsg::Room { map: Some(m), .. } if m.hash == 2) && bobs(m).is_none()
        });
    }

    #[test]
    fn full_match_over_localhost() {
        let server = host(0, false).unwrap();
        let port = server.port;
        let addr = format!("127.0.0.1:{port}");
        // An intruder racing in first must not become host.
        let mut b = Client::connect(&addr, "bob", None).unwrap();
        wait_for(&mut b, |m| matches!(m, ServerMsg::Welcome { .. }));
        let mut a = Client::connect(&addr, "alice", Some(server.token)).unwrap();
        wait_for(&mut a, |m| matches!(m, ServerMsg::Welcome { .. }));
        b.send(ClientMsg::SelectMap(MapInfo {
            hash: 7,
            artist: String::new(),
            title: String::new(),
            version: String::new(),
            rate: 1.0,
            from: None,
            set_id: None,
            mods: Vec::new(),
            multiverse: None,
            shapeshift: None,
            seed: None,
            defense: None,

            stats: None,
            host_mods: false,
            freestyle: false,
        }));
        thread::sleep(Duration::from_millis(100));
        // Any state change makes the room broadcast again, so we can inspect it.
        a.send(ClientMsg::HasMap(false));
        let ServerMsg::Room { players, map, .. } = wait_for(
            &mut a,
            |m| matches!(m, ServerMsg::Room { players, .. } if players.len() == 2),
        ) else {
            unreachable!()
        };
        assert!(map.is_none(), "non-host picked the map");
        assert!(players.iter().any(|p| p.name == "alice" && p.host));
        assert!(players.iter().any(|p| p.name == "bob" && !p.host));

        let map = MapInfo {
            hash: 42,
            artist: "a".into(),
            title: "t".into(),
            version: "v".into(),
            rate: 1.5,
            from: Some(30_000.0),
            set_id: Some(9),
            mods: vec!["HD".into()],
            multiverse: None,
            shapeshift: Some("every=4".into()),
            seed: None,
            defense: None,

            stats: None,
            host_mods: false,
            freestyle: false,
        };
        a.send(ClientMsg::SelectMap(map.clone()));
        wait_for(&mut a, |m| {
            matches!(m, ServerMsg::Room { map: Some(_), .. })
        });
        for c in [&a, &b] {
            c.send(ClientMsg::HasMap(true));
            c.send(ClientMsg::Ready(true));
        }
        wait_for(
            &mut a,
            |m| matches!(m, ServerMsg::Room { players, .. } if players.len() == 2 && players.iter().all(|p| p.has_map && p.ready)),
        );
        a.send(ClientMsg::StartMatch);
        for c in [&mut a, &mut b] {
            assert!(
                matches!(wait_for(c, |m| matches!(m, ServerMsg::Prepare(_))), ServerMsg::Prepare(m) if m.hash == 42 && m.rate == 1.5 && m.shapeshift.as_deref() == Some("every=4"))
            );
            c.send(ClientMsg::Loaded(true));
        }
        let ServerMsg::Start { at: at_a } =
            wait_for(&mut a, |m| matches!(m, ServerMsg::Start { .. }))
        else {
            unreachable!()
        };
        let ServerMsg::Start { at: at_b } =
            wait_for(&mut b, |m| matches!(m, ServerMsg::Start { .. }))
        else {
            unreachable!()
        };
        assert_eq!(at_a, at_b);
        // Both clocks map the start to (nearly) the same local instant.
        let (ia, ib) = (a.local_instant(at_a), b.local_instant(at_b));
        let diff = if ia > ib { ia - ib } else { ib - ia };
        assert!(
            diff < Duration::from_millis(5),
            "start instants differ by {diff:?}"
        );

        a.send(ClientMsg::Finished(Final {
            score: 900,
            ..Default::default()
        }));
        b.send(ClientMsg::Finished(Final {
            score: 1200,
            ..Default::default()
        }));
        let ServerMsg::Results(r) = wait_for(&mut a, |m| matches!(m, ServerMsg::Results(_))) else {
            unreachable!()
        };
        assert_eq!(r.len(), 2);
        assert!(
            r.iter()
                .any(|p| p.name == "bob" && p.result.as_ref().unwrap().score == 1200)
        );
    }

    #[test]
    fn defense_actions_reach_the_whole_team_and_only_what_it_can_pay_for() {
        let server = host(0, false).unwrap();
        let addr = format!("127.0.0.1:{}", server.port);
        let mut a = Client::connect(&addr, "alice", Some(server.token)).unwrap();
        wait_for(&mut a, |m| matches!(m, ServerMsg::Welcome { .. }));
        let mut b = Client::connect(&addr, "bob", None).unwrap();
        wait_for(&mut b, |m| matches!(m, ServerMsg::Welcome { .. }));
        let map = MapInfo {
            hash: 5,
            artist: "a".into(),
            title: "t".into(),
            version: "v".into(),
            rate: 1.0,
            from: None,
            set_id: None,
            mods: Vec::new(),
            multiverse: None,
            shapeshift: None,
            seed: None,
            defense: Some(Defense {
                lives: 10,
                bars: 4,
                ..Defense::DEFAULT
            }),
            stats: None,
            host_mods: false,
            freestyle: false,
        };
        a.send(ClientMsg::SelectMap(map));
        wait_for(&mut a, |m| {
            matches!(m, ServerMsg::Room { map: Some(_), .. })
        });
        for c in [&a, &b] {
            c.send(ClientMsg::HasMap(true));
            c.send(ClientMsg::Ready(true));
        }
        wait_for(
            &mut a,
            |m| matches!(m, ServerMsg::Room { players, .. } if players.len() == 2 && players.iter().all(|p| p.has_map && p.ready)),
        );
        a.send(ClientMsg::StartMatch);
        for c in [&mut a, &mut b] {
            wait_for(
                c,
                |m| matches!(m, ServerMsg::Prepare(m) if m.defense.is_some()),
            );
            c.send(ClientMsg::Loaded(true));
        }
        for c in [&mut a, &mut b] {
            wait_for(c, |m| matches!(m, ServerMsg::Start { .. }));
        }
        // No gold yet: the tower is turned down. Then 120 GREATs pay for it (the first tower costs 120).
        a.send(ClientMsg::Defense(DefenseAct::Buy {
            item: DefenseItem::DonTower,
            at: 1000.0,
            until: 5000.0,
        }));
        thread::sleep(Duration::from_millis(100));
        b.send(ClientMsg::Live(Live {
            great: 120,
            ..Live::default()
        }));
        thread::sleep(Duration::from_millis(100));
        a.send(ClientMsg::Defense(DefenseAct::Buy {
            item: DefenseItem::DonTower,
            at: 2000.0,
            until: 6000.0,
        }));
        // (Another connection: after a moment, so the room surely takes it second.)
        thread::sleep(Duration::from_millis(100));
        b.send(ClientMsg::Defense(DefenseAct::TagIn { at: 2100.0 }));
        for c in [&mut a, &mut b] {
            let ServerMsg::Defense { act, .. } =
                wait_for(c, |m| matches!(m, ServerMsg::Defense { .. }))
            else {
                unreachable!()
            };
            assert_eq!(
                act,
                DefenseAct::Buy {
                    item: DefenseItem::DonTower,
                    at: 2000.0,
                    until: 6000.0
                },
                "the first one never went out"
            );
            let ServerMsg::Defense { act, .. } =
                wait_for(c, |m| matches!(m, ServerMsg::Defense { .. }))
            else {
                unreachable!()
            };
            assert_eq!(act, DefenseAct::TagIn { at: 2100.0 });
        }
        let ServerMsg::Room { team, .. } = wait_for(
            &mut b,
            |m| matches!(m, ServerMsg::Room { team: Some(t), .. } if t.towers == 1),
        ) else {
            unreachable!()
        };
        assert_eq!(
            team,
            Some(TeamState {
                lives: 10,
                max: 10,
                gold: 0,
                shield: 0,
                towers: 1,
                heals: 0,
                shields: 0,
                tower_buys: 1
            })
        );
    }

    #[test]
    fn only_the_host_says_it_picks_a_map_and_handing_the_role_over_ends_it() {
        let server = host(0, false).unwrap();
        let addr = format!("127.0.0.1:{}", server.port);
        let mut a = Client::connect(&addr, "alice", Some(server.token)).unwrap();
        wait_for(&mut a, |m| matches!(m, ServerMsg::Welcome { .. }));
        let mut b = Client::connect(&addr, "bob", None).unwrap();
        wait_for(&mut b, |m| matches!(m, ServerMsg::Welcome { .. }));
        let picking = |m: &ServerMsg, name: &str| match m {
            ServerMsg::Room { players, .. } => players.iter().any(|p| p.name == name && p.picking),
            _ => false,
        };
        b.send(ClientMsg::Picking(true));
        a.send(ClientMsg::Picking(true));
        let room = wait_for(&mut b, |m| picking(m, "alice"));
        assert!(!picking(&room, "bob"), "only the host's is taken");
        let ServerMsg::Room { players, .. } = room else {
            unreachable!()
        };
        let bob = players.iter().find(|p| p.name == "bob").unwrap().id;
        a.send(ClientMsg::GiveHost(bob));
        wait_for(&mut b, |m| {
            matches!(m, ServerMsg::Room { players, .. }
                if players.iter().any(|p| p.name == "bob" && p.host)
                    && players.iter().all(|p| !p.picking))
        });
    }

    #[test]
    fn the_intro_is_only_skipped_once_every_player_asks() {
        let server = host(0, false).unwrap();
        let addr = format!("127.0.0.1:{}", server.port);
        let mut a = Client::connect(&addr, "alice", Some(server.token)).unwrap();
        wait_for(&mut a, |m| matches!(m, ServerMsg::Welcome { .. }));
        let mut b = Client::connect(&addr, "bob", None).unwrap();
        wait_for(&mut b, |m| matches!(m, ServerMsg::Welcome { .. }));
        let map = MapInfo {
            hash: 6,
            artist: "a".into(),
            title: "t".into(),
            version: "v".into(),
            rate: 1.0,
            from: None,
            set_id: None,
            mods: Vec::new(),
            multiverse: None,
            shapeshift: None,
            seed: None,
            defense: None,

            stats: None,
            host_mods: false,
            freestyle: false,
        };
        a.send(ClientMsg::SelectMap(map));
        wait_for(&mut a, |m| {
            matches!(m, ServerMsg::Room { map: Some(_), .. })
        });
        for c in [&a, &b] {
            c.send(ClientMsg::HasMap(true));
            c.send(ClientMsg::Ready(true));
        }
        wait_for(
            &mut a,
            |m| matches!(m, ServerMsg::Room { players, .. } if players.len() == 2 && players.iter().all(|p| p.has_map && p.ready)),
        );
        a.send(ClientMsg::StartMatch);
        for c in [&mut a, &mut b] {
            wait_for(c, |m| matches!(m, ServerMsg::Prepare(_)));
            c.send(ClientMsg::Loaded(true));
        }
        for c in [&mut a, &mut b] {
            wait_for(c, |m| matches!(m, ServerMsg::Start { .. }));
        }
        // Alice asks: both hear it's 1 of 2, and nobody skips yet.
        a.send(ClientMsg::Skipped);
        for c in [&mut a, &mut b] {
            let vote = wait_for(c, |m| {
                matches!(m, ServerMsg::SkipVotes { .. } | ServerMsg::SkipNow)
            });
            assert!(
                matches!(vote, ServerMsg::SkipVotes { votes: 1, of: 2 }),
                "{vote:?}"
            );
        }
        // Asking twice changes nothing; Bob asking skips it for both.
        a.send(ClientMsg::Skipped);
        thread::sleep(Duration::from_millis(100));
        b.send(ClientMsg::Skipped);
        for c in [&mut a, &mut b] {
            let vote = wait_for(c, |m| {
                matches!(m, ServerMsg::SkipVotes { .. } | ServerMsg::SkipNow)
            });
            assert!(
                matches!(vote, ServerMsg::SkipVotes { votes: 2, of: 2 }),
                "{vote:?}"
            );
            wait_for(c, |m| matches!(m, ServerMsg::SkipNow));
        }
    }

    #[test]
    fn a_locked_lobby_takes_the_password_its_slots_and_no_kicked_players() {
        let server = host(0, false).unwrap();
        let addr = format!("127.0.0.1:{}", server.port);
        let mut a = Client::connect(&addr, "alice", Some(server.token)).unwrap();
        wait_for(&mut a, |m| matches!(m, ServerMsg::Welcome { .. }));
        a.send(ClientMsg::SetPassword(Some("  hunter2 ".into())));
        a.send(ClientMsg::SetSlots(2));
        let ServerMsg::Room { locked, slots, .. } = wait_for(&mut a, |m| {
            matches!(
                m,
                ServerMsg::Room {
                    locked: true,
                    slots: 2,
                    ..
                }
            )
        }) else {
            unreachable!()
        };
        assert_eq!((locked, slots), (true, 2));
        let rejected = |name: &str, password: Option<&str>| {
            let mut c =
                Client::connect_with(&addr, name, None, password.map(String::from)).unwrap();
            match wait_for(&mut c, |m| {
                matches!(m, ServerMsg::Welcome { .. } | ServerMsg::Rejected(_))
            }) {
                ServerMsg::Rejected(why) => Some(why),
                _ => None,
            }
        };
        assert_eq!(
            rejected("bob", None).as_deref(),
            Some("this lobby needs a password")
        );
        assert_eq!(
            rejected("bob", Some("hunter3")).as_deref(),
            Some("wrong password")
        );
        // The right one (spaces trimmed off it) gets in, and fills the lobby.
        let mut b = Client::connect_with(&addr, "bob", None, Some("hunter2".into())).unwrap();
        wait_for(&mut b, |m| matches!(m, ServerMsg::Welcome { .. }));
        assert_eq!(
            rejected("carol", Some("hunter2")).as_deref(),
            Some("the lobby is full")
        );
        // The host takes Bob out: he's told, and can't come back.
        let bob = b.id.or_else(|| {
            let ServerMsg::Room { players, .. } = wait_for(
                &mut a,
                |m| matches!(m, ServerMsg::Room { players, .. } if players.len() == 2),
            ) else {
                unreachable!()
            };
            players.iter().find(|p| p.name == "bob").map(|p| p.id)
        });
        a.send(ClientMsg::Kick(bob.unwrap()));
        assert!(matches!(
            wait_for(&mut b, |m| matches!(m, ServerMsg::Rejected(_))),
            ServerMsg::Rejected(why) if why == "the host took you out of this lobby"
        ));
        thread::sleep(Duration::from_millis(100));
        assert_eq!(
            rejected("bob", Some("hunter2")).as_deref(),
            Some("the host took you out of this lobby")
        );
        // A player can't kick, and the slot Bob left is free again.
        let mut c = Client::connect_with(&addr, "carol", None, Some("hunter2".into())).unwrap();
        wait_for(&mut c, |m| matches!(m, ServerMsg::Welcome { .. }));
    }
}
