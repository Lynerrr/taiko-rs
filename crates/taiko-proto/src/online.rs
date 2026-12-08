//! The online server: accounts (used by multiplayer for now) and lobbies hosted on the server,
//! so nobody needs an open port. This is the protocol shared by the game and the server, plus
//! the game's side of it. A connection sends one request line and reads one reply line; after
//! `Reply::Joined` the same connection speaks the room protocol (`net.rs`). Direct play
//! (`net::host` / `net::Client::connect`) stays as the fallback when the server is down.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 1;
/// Most maps one `Request::SetStatuses` is answered for.
pub const MAX_STATUS_MAPS: usize = 500;
pub const DEFAULT_PORT: u16 = 7800;
/// The official server, dialed straight. It used to be `jashincraft.space:7800`, a box that only
/// forwarded to this one (`moved_off_the_forwarder`).
pub const DEFAULT_SERVER: &str = "tls://130.78.31.127:17801";
/// An address written `tls://host:port` is always encrypted and trusts only our certificate,
/// whatever its host: the official server wherever it runs (see `Reply::Account::server`).
pub const TLS_SCHEME: &str = "tls://";
/// The website (profiles at /u/<name>).
pub const WEBSITE: &str = "https://rstaiko.auneu.space";
static INSTALL_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Sets the random ID of this install (`Config::install_id`) that logins, session checks and
/// the social connection send as `device`, so the server can tell which accounts are played on
/// one install. Only the first call counts.
pub fn set_install_id(id: String) {
    let _ = INSTALL_ID.set(id);
}

/// None until `set_install_id`: tests and tools send no install ID.
pub fn install_id() -> Option<String> {
    INSTALL_ID.get().cloned()
}

/// Longest request or reply line (a lobby list of a few hundred rooms fits easily).
const MAX_LINE: u64 = 1 << 20;

#[derive(Serialize, Deserialize, Debug)]
pub struct Envelope {
    pub protocol: u32,
    pub request: Request,
}

#[derive(Serialize, Deserialize, Debug)]
pub enum Request {
    /// A new account. Where the server sends mail, it takes an `email`: asked without `code`, it
    /// mails one there (`Reply::CodeSent`); asked again with it, the account is made.
    Register {
        name: String,
        password: String,
        #[serde(default)]
        email: Option<String>,
        #[serde(default)]
        code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
    },
    Login {
        name: String,
        password: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
    },
    /// A forgotten password: `who` is the name or the email. Without `code` one is mailed to the
    /// account's email (`Reply::CodeSent`); with it and the new `password`, the password is
    /// changed, every other session logged out, and this one logged in (`Reply::Account`).
    ResetPassword {
        who: String,
        #[serde(default)]
        code: Option<String>,
        #[serde(default)]
        password: Option<String>,
    },
    /// Links `email` to an account without one (those from before emails; one that has an email
    /// keeps it): without `code` one is mailed there (`Reply::CodeSent`), with it the email is linked (`Reply::EmailLinked`).
    LinkEmail {
        token: String,
        email: String,
        #[serde(default)]
        code: Option<String>,
    },
    /// Checks a saved session token.
    WhoAmI {
        token: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
    },
    Logout {
        token: String,
    },
    /// The player agreed to this version of the terms. Only for servers that list
    /// [`TERMS_FEATURE`]; answered with the account, its `terms` now that version.
    AcceptTerms {
        token: String,
        version: u32,
    },
    ListRooms,
    /// Opens a lobby on the server and joins it as its host; `mapguessr`: one that plays
    /// mapguessr.
    CreateRoom {
        token: String,
        title: String,
        #[serde(default)]
        mapguessr: bool,
        /// Its password (None: open to all) and how many players it takes.
        #[serde(default)]
        settings: crate::net::RoomSettings,
    },
    CreateLastMan {
        token: String,
        feature: String,
        /// Further Last Man features this game takes, when the server lists them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        features: Vec<String>,
    },
    JoinLastMan {
        token: String,
        room: u32,
        feature: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        features: Vec<String>,
    },
    JoinRoom {
        token: String,
        room: u32,
    },
    /// The social connection (friends, chat, watching): after `Reply::Account` the connection
    /// stays open, the game sending `Up` lines and the server `Down` lines.
    Connect {
        token: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
    },
    /// A solo play of `map` at `rate` starting, to a server listing `PLAY_MARK_FEATURE`
    /// (`Reply::PlayMark`).
    PlayMark {
        token: String,
        map: u64,
        rate: f64,
    },
    /// A kept play for the online leaderboards (`Reply::Submitted`).
    SubmitScore {
        token: String,
        play: Box<ScoreSubmit>,
    },
    /// The best score of each player on a map, by its hash (`Reply::Scores`).
    MapScores {
        map: u64,
        /// The map's Relax board instead (servers from before it send the usual one).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        relax: bool,
    },
    /// A player's profile (`Reply::Profile`).
    Profile {
        name: String,
    },
    /// The presses of an online score, by its `OnlineScore::id` (`Reply::Replay`).
    Replay {
        id: u64,
    },
    /// One online score, by its `OnlineScore::id` (`Reply::Score`): what a score link opens.
    Score {
        id: u64,
    },
    /// The statuses on osu! of the sets the maps are of, each as (set ID, the ID of one of its
    /// maps): what the server knows now (`Reply::SetStatuses`), and it looks the rest up for
    /// the next time (when `token` is a logged-in player's).
    SetStatuses {
        token: String,
        maps: Vec<(u32, u32)>,
        /// Ask whether each set gives pp on the server too: the answer is then
        /// `Reply::SetVerdicts`. Servers from before ignore it and answer `SetStatuses`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pp: bool,
    },
    /// The map sets loved on the server (`Reply::LovedSets`): they give pp there. Builds that
    /// know of single loved difficulties ask `LovedMaps`.
    LovedSets,
    /// The map sets loved on the server and which of their difficulties (`Reply::LovedMaps`).
    LovedMaps,
    /// A loved nominator loves a map set on the server, or takes it back (`Reply::LovedSets`):
    /// the whole set, or just its difficulty `version` (servers from before ignore it).
    SetLoved {
        token: String,
        set: u32,
        loved: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    /// The maps marked EPIC on the server (`Reply::EpicMaps`): a mark the admins give maps
    /// that are simply great, on top of their status. It changes nothing about pp. A server from
    /// before it answers an error, and the game then shows no map as EPIC.
    EpicMaps,
    /// An admin marks a map EPIC, or takes the mark back (`Reply::EpicMaps`). The server checks
    /// the token is an admin's: nobody else may, loved nominators neither.
    SetEpic {
        token: String,
        map: EpicMap,
        epic: bool,
    },
    /// A play that isn't on the leaderboards (failed, quit, restarted, from a start point, in
    /// a lobby): it counts in the profile's play count, and `ms` of playing in its play time
    /// (`Reply::Counted`).
    Played {
        token: String,
        ms: u64,
        /// Which map, for the profile's most played (from games that send it).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        map: Option<PlayedMap>,
        /// How it ended and where, for map recommendations (sent with its map). A server that
        /// doesn't keep attempts ignores it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attempt: Option<PlayedAttempt>,
    },
    /// The player likes or dislikes a map they played, or takes their say back (`vote` None),
    /// for map recommendations (`Reply::Counted`). A server that doesn't know it answers an
    /// error.
    MapVote {
        token: String,
        map: PlayedMap,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vote: Option<MapVote>,
    },
    /// Every medal, and how `name` stands with them (`Reply::Medals`); no name: just the list.
    Medals {
        name: String,
    },
    /// Something only the game sees, for the secret medals: an easter egg found in its menus,
    /// or a habit (`ClientEvent::name`). Counted once per `key` (`Reply::Counted`); a medal it
    /// earns comes as `Down::Medals`. A server that doesn't know it answers an error.
    ClientEvent {
        token: String,
        event: String,
        key: String,
    },
    /// Collaborative mapping, only to a server that lists `mapping::FEATURE`: the host opens a
    /// session for a map set (or resumes their open one for it), `Reply::Mapping`, then the
    /// mapping stream (`mapping::MapUp` / `mapping::MapDown`) on the same connection.
    OpenMapping {
        token: String,
        set: crate::mapping::SetDescriptor,
        mode: crate::mapping::Mode,
    },
    /// Joins a session we were invited to (`Reply::Mapping`, then the mapping stream).
    JoinMapping {
        token: String,
        session: u64,
    },
    /// Back in a session after a lost connection, as the same join (`epoch`), having every op
    /// up to `last_seq`.
    ResumeMapping {
        token: String,
        session: u64,
        epoch: u32,
        last_seq: u64,
    },
    /// The game crashed last time: its report, sent on the next start (`Reply::Counted`),
    /// unless the player turned that off (Settings > Online > Send crash reports).
    CrashReport(Box<CrashReport>),
    /// Requests the next 1..=3 maps in a Journey v1 session (`Reply::Journey`).
    JourneyNext {
        token: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_stars: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scroll_speed: Option<f64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        exclude_md5s: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        exclude_sets: Vec<String>,
        #[serde(default)]
        step: u32,
        #[serde(default)]
        count: u8,
        /// The kind of maps asked for: `streams`, `long-streams`, `tech` or `sv` (none: any).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        focus: Option<String>,
        /// An easy session: maps below the player's level and no stretch maps.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        chill: bool,
        /// Optional inclusive bounds on chart length in milliseconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_length_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_length_ms: Option<u64>,
        /// Rate-scaled recommendation mode: `auto`, `off`, or `on`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rates: Option<String>,
    },
    /// Records that the player skipped a map in the Journey feed (`Reply::Counted`).
    JourneySkip {
        token: String,
        md5: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        map_hash: Option<u64>,
        #[serde(default)]
        preview_secs: f64,
    },
    /// Asks the server for recent ranked/loved osu!taiko `(set_id, md5)` pairs missing from the
    /// Journey chart pool (`Reply::WantedCharts`).
    WantedCharts {
        token: String,
    },
    /// Uploads a local `.osu` chart file (base64-encoded raw bytes) matching a wanted MD5
    /// (`Reply::ChartAccepted`).
    ContributeChart {
        token: String,
        md5: String,
        osu_b64: String,
    },
}

/// A crash, as the game sends it in: the build and system, and the report (the panic or the
/// exception, where it happened, and the end of the log), with the player's own folder names
/// taken out (`scrub_paths`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct CrashReport {
    pub build: String,
    pub os: String,
    pub report: String,
}

/// Longest crash report the server takes (and the game sends).
pub const MAX_CRASH_REPORT: usize = 24_000;

/// `text` without the player's user folder in its paths: `C:\Users\Name\...` and
/// `/home/name/...` become `~\...`, so a crash report says nothing about who sent it. Windows
/// paths come in any case (`c:\users\name`), so the folders are found in any case too.
pub fn scrub_paths(text: &str) -> String {
    let mut out = text.to_string();
    for marker in ["\\users\\", "/users/", "/home/"] {
        // ASCII lowercasing keeps every byte where it was, so its offsets fit `out`.
        let lower = out.to_ascii_lowercase();
        let mut cleaned = String::with_capacity(out.len());
        let mut from = 0;
        while let Some(found) = lower[from..].find(marker) {
            let i = from + found;
            let name = i + marker.len();
            let end = name
                + out[name..]
                    .find(['\\', '/', '\n', '"', '\''])
                    .unwrap_or(out.len() - name);
            // The drive before it goes too ("C:" of "C:\Users\...").
            let mut head = &out[from..i];
            if head.len() >= 2 && head.ends_with(':') {
                head = &head[..head.len() - 2];
            }
            cleaned.push_str(head);
            cleaned.push('~');
            from = end;
        }
        cleaned.push_str(&out[from..]);
        out = cleaned;
    }
    out
}

/// `text` without the system's user name anywhere it stands as a word of its own, in any case:
/// it can still show outside the user folder (`D:\anna\taiko`, a log line). Names shorter than
/// three letters are left alone, as they'd also hit ordinary words.
pub fn scrub_user_name(text: &str, user: &str) -> String {
    let user = user.trim();
    if user.chars().count() < 3 {
        return text.to_string();
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let starts_word = text[..i].chars().next_back().is_none_or(|c| !word(c));
        if starts_word
            && let Some(len) = starts_with_caseless(rest, user)
            && rest[len..].chars().next().is_none_or(|c| !word(c))
        {
            out.push_str("<user>");
            i += len;
            continue;
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// How many bytes of `text` spell `prefix` at its start, letters compared in any case.
fn starts_with_caseless(text: &str, prefix: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    for p in prefix.chars() {
        let (_, c) = chars.next()?;
        if !c.to_lowercase().eq(p.to_lowercase()) {
            return None;
        }
    }
    Some(chars.next().map_or(text.len(), |(at, _)| at))
}

/// What a replay's presses can't say about a play's timing: with it, how far off a play was can
/// be told from where it asked for the offset to be. Kept with the replay and shown to no one.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct PlayTiming {
    pub os: String,
    pub present: String,
    /// The offset in effect (the global one and the map's).
    pub offset_ms: f64,
    /// How far ahead the notes were drawn: the visual offset and any vsync compensation.
    pub visual_lead_ms: f64,
    /// The output latency the clock took off, and what the stream itself said it was.
    pub latency_ms: f64,
    pub reported_latency_ms: f64,
}

/// What a player said about a map they played (`Request::MapVote`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MapVote {
    Like,
    Dislike,
}

/// Compact 5-axis profile (0..=1 each) describing a chart or a player's comfort taste.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
pub struct JourneyProfile {
    #[serde(default)]
    pub density: f64,
    #[serde(default)]
    pub streams: f64,
    #[serde(default)]
    pub rhythm: f64,
    #[serde(default)]
    pub sv: f64,
    #[serde(default)]
    pub scroll: f64,
}

/// One recommended map returned by `Request::JourneyNext`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JourneyItem {
    pub md5: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_hash: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_id: Option<u32>,
    pub title: String,
    pub artist: String,
    pub creator: String,
    pub version: String,
    pub stars: f64,
    pub bpm: f64,
    pub length_ms: u64,
    /// Recommended playback rate when not 1.0x (e.g. `Some(1.25)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    pub role: String,
    pub reason: String,
    #[serde(default)]
    pub scroll_velocity: f64,
    #[serde(default)]
    pub profile: JourneyProfile,
}

/// Batch of upcoming maps for a Journey v1 session (`Reply::Journey`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct JourneyBatch {
    #[serde(default)]
    pub needs_level: bool,
    #[serde(default)]
    pub comfort_stars: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comfort_scroll: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_profile: Option<JourneyProfile>,
    #[serde(default)]
    pub items: Vec<JourneyItem>,
}

/// The map of a play off the leaderboards: nobody may have sent a score on it yet, so its name
/// comes along.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlayedMap {
    pub hash: u64,
    /// "Artist - Title [Version]".
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_id: Option<u32>,
}

/// How a play off the leaderboards ended, and how far it got (`Request::Played`): what map
/// recommendations learn from (maps given up on, failed or started over, and where).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PlayedAttempt {
    pub ended: AttemptEnd,
    /// Map time reached when it ended (ms).
    pub at_ms: u64,
    /// Map time of the map's end (ms): how far `at_ms` is into it.
    pub length_ms: u64,
    /// The start point it was played from, if not the beginning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_ms: Option<u64>,
    pub great: u32,
    pub ok: u32,
    pub miss: u32,
    pub max_combo: u32,
    pub mods: Vec<String>,
    pub rate: f64,
    pub scroll_speed: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_journey: bool,
}

/// What ended a play off the leaderboards.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AttemptEnd {
    /// Played to the end, but not kept (unranked mods, a start point...).
    Finished,
    Failed,
    /// Left before the end.
    Quit,
    /// Started over: the retry key, or retry from the pause menu.
    Restarted,
    /// A multiplayer match, finished or left.
    Match,
}

/// A play sent to the server: what the leaderboards show, and the replay's presses (kept so
/// plays can be watched and checked later).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ScoreSubmit {
    /// The map (its hash, names and set), with the rate and mods played.
    pub map: crate::net::MapInfo,
    pub score: u64,
    pub accuracy: f64,
    pub max_combo: u32,
    pub great: u32,
    pub ok: u32,
    pub miss: u32,
    pub pp: Option<f64>,
    /// Unix seconds.
    pub date: u64,
    pub replay_version: u32,
    pub inputs: Vec<(f64, u8)>,
    /// Star rating at the rate played.
    #[serde(default)]
    pub stars: Option<f64>,
    /// Real milliseconds spent playing it (pauses left out), for the profile's play time.
    #[serde(default)]
    pub play_ms: Option<u64>,
    /// The scroll speed setting played at (pp count it).
    #[serde(default)]
    pub scroll_speed: Option<f64>,
    /// MD5 of the `.osu` played: a difficulty edited from a ranked one (OD changed, a rate
    /// baked in) isn't osu!'s and gives no pp.
    #[serde(default)]
    pub md5: Option<String>,
    /// How the game worked out `pp` and `stars` (`PP_VERSION`; 0: before it said).
    #[serde(default)]
    pub pp_version: u32,
    /// How the game's timing was set up (none from older games).
    #[serde(default)]
    pub timing: Option<PlayTiming>,
    /// Drumroll hits (none from older games).
    #[serde(default)]
    pub rolls: Option<u32>,
    /// The same for every send of this play: a server listing `SUBMIT_KEY_FEATURE` stores it
    /// once and answers a resend as it answered the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_key: Option<String>,
    /// A TJA chart's play, to a server listing `TJA_BOARDS_FEATURE`: the course's chart as its
    /// board knows it (notes and timing only, no file), which the server checks against
    /// `map.hash` and plays the replay back on, then forgets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tja: Option<taiko_logic::tja::BoardChart>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_journey: bool,
    /// `scores::Replay::timeline`. Left out when it would make the play too long to send
    /// (`ScoreSubmit::fit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<taiko_logic::scores::Timeline>,
    /// What `Request::PlayMark` got as the play started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_mark: Option<String>,
}

impl ScoreSubmit {
    /// Drops the timeline when the play would come near the server's line limit with it: the
    /// play must get through even when the timeline can't.
    pub fn fit(mut self) -> ScoreSubmit {
        if self.timeline.is_some()
            && serde_json::to_vec(&self).map_or(true, |line| line.len() as u64 > MAX_LINE * 3 / 4)
        {
            self.timeline = None;
        }
        self
    }
}

/// 1: on the notes `NOTE_MODS` leave, not the whole map. 2: Half keeps to the beat. 3: what
/// stacked mods add has a ceiling. 4: the pp lab's rules (`pp::rules`): each mod's own value,
/// memory, SV mods and rails as note speeds, stacked notes as one, mods being reworked unranked.
pub const PP_VERSION: u32 = 4;
/// From this one on, `NOTE_MODS` were worked out right.
pub const NOTE_MODS_VERSION: u32 = 2;
/// Mods that add nothing to pp by their multiplier: osu!'s the formula knows, and those that only
/// change the speed or the notes.
pub const NO_FACTOR_MODS: [&str; 12] = [
    "EZ", "HD", "HR", "FL", "NF", "SD", "PF", "DT", "NC", "HT", "DC", "HA",
];
/// How many other mods can't reach the ceiling whatever they are.
pub const MODS_BELOW_CAP: usize = 3;

/// Whether a play from a game before the ceiling could have gone past it.
pub fn past_the_cap(mods: &[String]) -> bool {
    mods.iter()
        .filter(|m| !NO_FACTOR_MODS.contains(&m.as_str()))
        .count()
        > MODS_BELOW_CAP
}

/// The mods that change the notes: older games' pp of plays with them are wrong.
pub const NOTE_MODS: [&str; 3] = ["HA", "SW", "RD"];

/// A score on a leaderboard or a profile.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct OnlineScore {
    pub player: String,
    /// "Artist - Title [Version]".
    pub map: String,
    pub map_hash: u64,
    pub score: u64,
    pub accuracy: f64,
    pub max_combo: u32,
    pub miss: u32,
    pub rate: f64,
    pub mods: Vec<String>,
    /// Random colouring; absent in scores from before seed metadata.
    #[serde(default)]
    pub seed: Option<u64>,
    pub pp: Option<f64>,
    pub date: u64,
    #[serde(default)]
    pub great: u32,
    #[serde(default)]
    pub ok: u32,
    /// The map's osu! set (for its cover), and its star rating at the rate played.
    #[serde(default)]
    pub set_id: Option<u32>,
    #[serde(default)]
    pub stars: Option<f64>,
    /// The server's number for the play, to ask for its replay by (0 from servers before
    /// replays).
    #[serde(default)]
    pub id: u64,
    /// The scroll speed setting it was played at (None: sent before that was).
    #[serde(default)]
    pub scroll_speed: Option<f64>,
    /// `ScoreSubmit::pp_version`.
    #[serde(default)]
    pub pp_version: u32,
    /// `ScoreSubmit::rolls`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rolls: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// An online score's replay: its presses, the map they were played on and how they are judged
/// (`scores::Replay::version`).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct OnlineReplay {
    pub version: u32,
    pub map: crate::net::MapInfo,
    pub inputs: Vec<(f64, u8)>,
}

impl OnlineScore {
    pub fn grade(&self) -> &'static str {
        grade(self.great, self.ok, self.miss, self.accuracy)
    }
}

/// A play's letter, as the results screen gives it.
pub fn grade(great: u32, ok: u32, miss: u32, accuracy: f64) -> &'static str {
    let acc = accuracy * 100.0;
    match () {
        _ if miss == 0 && ok == 0 && great > 0 => "SS",
        _ if acc >= 95.0 && miss == 0 => "S",
        _ if acc >= 90.0 => "A",
        _ if acc >= 80.0 => "B",
        _ if acc >= 70.0 => "C",
        _ => "D",
    }
}

/// A player as the server sees them.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Profile {
    pub name: String,
    /// Unix seconds.
    pub joined: u64,
    /// Plays (sent to the leaderboards, and the others: failed, quit...), and their pp total
    /// (best per map, weighted like osu!).
    pub plays: u32,
    pub pp: f64,
    /// Place among everyone by pp (1-based; None without pp yet).
    pub rank: Option<u32>,
    /// Their best plays by pp, and the latest ones.
    pub top: Vec<OnlineScore>,
    pub recent: Vec<OnlineScore>,
    #[serde(default)]
    pub stats: Stats,
    /// Maps where theirs is the best score.
    #[serde(default)]
    pub firsts: Vec<OnlineScore>,
    #[serde(default)]
    pub online: bool,
    /// Time spent playing (real milliseconds, pauses left out), counted since this was added.
    #[serde(default)]
    pub play_ms: u64,
    #[serde(default)]
    pub medals: MedalSummary,
    /// How they stand with Relax, which counts apart: none of the above but `recent` and `plays`
    /// has their Relax plays in it.
    #[serde(default)]
    pub relax: RelaxStanding,
}

/// A player's Relax plays: a total, a place and best plays of their own.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct RelaxStanding {
    pub plays: u32,
    pub pp: f64,
    /// Place among everyone by Relax pp (1-based; None without any yet).
    pub rank: Option<u32>,
    pub top: Vec<OnlineScore>,
}

/// A player's totals, like osu!'s profile.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Stats {
    /// Their best score on each map, added up; and every score.
    pub ranked_score: u64,
    pub total_score: u64,
    /// Accuracy of their best plays, weighted like pp.
    pub accuracy: f64,
    pub total_hits: u64,
    pub max_combo: u32,
    /// Best plays per map graded SS, S and A.
    pub ss: u32,
    pub s: u32,
    pub a: u32,
}

/// osu!'s level for a total score, with the part of the way to the next.
pub fn level(total_score: u64) -> f64 {
    let needed = |n: f64| -> f64 {
        if n <= 100.0 {
            5000.0 / 3.0 * (4.0 * n.powi(3) - 3.0 * n.powi(2) - n) + 1.25 * 1.8f64.powf(n - 60.0)
        } else {
            26_931_190_827.0 + 99_999_999_999.0 * (n - 100.0)
        }
    };
    let score = total_score as f64;
    let mut n = 1.0;
    while needed(n + 1.0) <= score && n < 200.0 {
        n += 1.0;
    }
    let (lo, hi) = (needed(n), needed(n + 1.0));
    n + ((score - lo) / (hi - lo)).clamp(0.0, 0.999)
}

/// Leaderboard rows a map's scores reply holds at most.
pub const MAP_SCORES: usize = 50;

/// A player's pp total from their pp on each map (best per map): highest first, each counting
/// 5% less than the one before, like osu!.
pub fn weighted_pp(mut best: Vec<f64>) -> f64 {
    best.sort_by(|a, b| b.total_cmp(a));
    // A fold from 0: `sum` of no floats is -0.0, which a new player's profile showed as "-0pp".
    best.iter()
        .enumerate()
        .fold(0.0, |total, (i, pp)| total + pp * 0.95f64.powi(i as i32))
}

/// What a player is doing, for their friends.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum Activity {
    Menus,
    /// A solo play (friends can watch it).
    Playing {
        map: String,
    },
    Lobby {
        room: Option<u32>,
        title: String,
    },
    Match {
        map: String,
    },
    Watching {
        name: String,
    },
    /// In the map editor. `map` is empty on its start screen. Older builds don't know this
    /// variant (their parse of the whole message would fail), so it never goes on the wire to
    /// other players as is: see [`downgrade`].
    Editing {
        map: String,
    },
}

/// What older builds understand of an activity: `Editing` shows to them as the menus, with the
/// map in a separate field they ignore (newer builds put it back with [`upgrade`]).
fn downgrade(a: Activity) -> (Activity, Option<String>) {
    match a {
        Activity::Editing { map } => (Activity::Menus, Some(map)),
        a => (a, None),
    }
}

fn upgrade(a: Activity, editing: Option<String>) -> Activity {
    match (a, editing) {
        (Activity::Menus, Some(map)) => Activity::Editing { map },
        (a, _) => a,
    }
}

impl Activity {
    pub fn describe(&self) -> String {
        match self {
            Activity::Menus => tr!("in the menus", "メニュー中", "в меню").into(),
            Activity::Playing { map } => {
                tr!("playing {map}", "プレイ中: {map}", "играет: {map}"; [] [map])
            }
            Activity::Lobby { title, .. } => {
                tr!("in lobby {title}", "ロビー: {title}", "в лобби {title}"; [] [title])
            }
            Activity::Match { map } => {
                tr!("in a match: {map}", "対戦中: {map}", "в матче: {map}"; [] [map])
            }
            Activity::Watching { name } => {
                tr!("watching {name}", "{name}を観戦中", "смотрит {name}"; [] [name])
            }
            Activity::Editing { map } if map.is_empty() => {
                tr!("in the editor", "エディター中", "в редакторе").into()
            }
            Activity::Editing { map } => {
                tr!("editing {map}", "編集中: {map}", "редактирует {map}"; [] [map])
            }
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(from = "FriendWire", into = "FriendWire")]
pub struct Friend {
    pub name: String,
    /// None when offline.
    pub activity: Option<Activity>,
}

/// `Friend` as sent: an editing friend is `Menus` plus `editing` (see [`downgrade`]).
#[derive(Serialize, Deserialize)]
struct FriendWire {
    name: String,
    activity: Option<Activity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    editing: Option<String>,
}

impl From<Friend> for FriendWire {
    fn from(f: Friend) -> Self {
        let (activity, editing) = match f.activity.map(downgrade) {
            Some((a, e)) => (Some(a), e),
            None => (None, None),
        };
        FriendWire {
            name: f.name,
            activity,
            editing,
        }
    }
}

impl From<FriendWire> for Friend {
    fn from(f: FriendWire) -> Self {
        Friend {
            name: f.name,
            activity: f.activity.map(|a| upgrade(a, f.editing)),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ChatLine {
    pub from: String,
    pub to: String,
    pub text: String,
    /// Unix seconds.
    pub at: u64,
    /// A medal the server is announcing (`SERVER_NAME` says it): `text` is the same in English,
    /// for games from before medals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub medal: Option<ChatMedal>,
}

/// Who the server's own lines in the chat are from: a dot can't be in an account's name.
pub const SERVER_NAME: &str = "taiko.rs";

/// Text in each of the game's languages: English, Japanese, Russian.
pub type Said = [String; 3];

/// The side of `text` for the language the game is in.
pub fn said(text: &Said) -> &str {
    match crate::lang::current() {
        crate::lang::Lang::En | crate::lang::Lang::ZhCn | crate::lang::Lang::El => &text[0],
        crate::lang::Lang::Ja => &text[1],
        crate::lang::Lang::Ru => &text[2],
    }
}

/// Medal tiers, named after taiko's difficulties (the colours are the website's).
pub const TIER_COLOURS: [u32; 4] = [0x86E05A, 0x4fb4ff, 0xFFD34D, 0xEB452C];
/// A secret medal's colour, whatever its tier: Ura, taiko's hidden difficulty.
pub const SECRET_COLOUR: u32 = 0xc77dff;

/// A medal's colour: `tier` is 1 to 4.
pub fn medal_colour(tier: u8, secret: bool) -> u32 {
    if secret {
        SECRET_COLOUR
    } else {
        TIER_COLOURS[usize::from(tier.clamp(1, 4)) - 1]
    }
}

/// A medal someone has just earned, as the game shows it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct MedalNote {
    pub id: String,
    pub name: Said,
    /// How it was earned; a secret's stays a hint.
    pub about: Said,
    pub tier: u8,
    pub secret: bool,
    /// Its picture, for `medal_badge`.
    pub art: Vec<String>,
}

/// The server's line about a medal, for games to say it in their own language.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct ChatMedal {
    pub player: String,
    pub name: Said,
    pub tier: u8,
    pub secret: bool,
    /// Nobody had it before them.
    pub first: bool,
    /// How many players have it now, of how many.
    pub holders: u32,
    pub players: u32,
}

impl ChatLine {
    /// What the line says, in the game's language.
    pub fn shown(&self) -> String {
        let Some(m) = &self.medal else {
            return self.text.clone();
        };
        let (player, name, holders, players) = (&m.player, said(&m.name), m.holders, m.players);
        let line = match m.secret {
            true => {
                tr!("{player} found the secret {name}", "{player}が秘密のメダル「{name}」を見つけた", "{player} находит секрет «{name}»"; [] [player, name])
            }
            false => {
                tr!("{player} earned {name}", "{player}がメダル「{name}」を獲得", "{player} получает «{name}»"; [] [player, name])
            }
        };
        let rarity = match m.first {
            true => tr!("first on the server", "サーバー初", "первым на сервере").to_string(),
            false => {
                tr!("{holders} of {players} have it", "{players}人中{holders}人", "есть у {holders} из {players}"; [] [holders, players])
            }
        };
        format!("{line} · {rarity}")
    }
}

/// How one medal stands.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct MedalRow {
    pub id: String,
    /// The section it's in, the same order as the game's and the website's lists.
    pub section: u8,
    pub tier: u8,
    pub secret: bool,
    /// None: a secret nobody has found yet.
    pub name: Option<Said>,
    /// How to earn it; None for secrets.
    pub how: Option<Said>,
    /// A secret's hint, once somebody has found it.
    pub hint: Option<Said>,
    pub art: Vec<String>,
    /// When the player earned it (Unix seconds).
    pub at: Option<u64>,
    /// How many players have it.
    pub holders: u32,
    /// How far along the player is, where that can be counted (`need` 0: it can't).
    pub have: u64,
    pub need: u64,
}

/// `Reply::Medals`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct MedalsView {
    /// Players with a medal, what rarity is out of: some have one without having played.
    pub players: u32,
    /// The player's medals; 0 without a player.
    pub earned: u32,
    pub medals: Vec<MedalRow>,
    /// The mods in their collection, by acronym.
    pub collection: Vec<String>,
    /// The mods a collection can have.
    pub collection_size: u32,
}

/// What a profile says of a player's medals.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct MedalSummary {
    pub earned: u32,
    pub total: u32,
    /// Their highest dan.
    pub dan: Option<Said>,
    /// Their rarest medals.
    pub rarest: Vec<MedalNote>,
}

/// A medal picture is this many pixels square, and a badge this many.
pub const ART: usize = 16;
pub const BADGE: usize = 28;

/// A medal's badge as colours (`None`: nothing there), the same in the game and on the website:
/// a ring in its tier's colour, more ornate the higher the tier, around its picture, whose
/// pixels are `.` nothing, `#` white, `x` the medal's colour and `o` a dark shade of it. `lit`:
/// earned; otherwise it's greyed out.
pub fn medal_badge(
    art: &[String],
    tier: u8,
    secret: bool,
    lit: bool,
) -> [[Option<u32>; BADGE]; BADGE] {
    let colour = medal_colour(tier, secret);
    let mix = |a: u32, b: u32, t: f32| {
        let part = |shift: u32| {
            let (x, y) = (((a >> shift) & 255) as f32, ((b >> shift) & 255) as f32);
            ((x + (y - x) * t) as u32) << shift
        };
        part(16) | part(8) | part(0)
    };
    let shade = |c: u32| {
        if lit {
            c
        } else {
            mix(mix(c, 0x8a8aa0, 0.85), 0x000000, 0.45)
        }
    };
    let points = [0.0, 4.0, 8.0, 12.0][usize::from(tier.clamp(1, 4)) - 1];
    let mut out = [[None; BADGE]; BADGE];
    let mid = (BADGE as f32 - 1.0) / 2.0;
    for (y, row) in out.iter_mut().enumerate() {
        for (x, px) in row.iter_mut().enumerate() {
            let (dx, dy) = (x as f32 - mid, y as f32 - mid);
            let d = dx.hypot(dy);
            // Each tier up adds points around the ring.
            let turn = (dy.atan2(dx) + std::f32::consts::FRAC_PI_4) / std::f32::consts::TAU;
            let spike =
                points > 0.0 && d <= 13.9 && ((turn * points).rem_euclid(1.0) - 0.5).abs() < 0.11;
            *px = if d <= 10.6 {
                Some(0x15151d)
            } else if d <= 12.4 {
                Some(shade(if dx + dy < 0.0 {
                    mix(colour, 0xffffff, 0.35)
                } else {
                    colour
                }))
            } else if d <= 13.4 || spike {
                Some(shade(mix(colour, 0x000000, 0.45)))
            } else {
                None
            };
        }
    }
    let inset = (BADGE - ART) / 2;
    for (y, row) in art.iter().take(ART).enumerate() {
        for (x, ink) in row.chars().take(ART).enumerate() {
            let c = match ink {
                '#' => 0xffffff,
                'x' => colour,
                'o' => mix(colour, 0x000000, 0.55),
                _ => continue,
            };
            out[y + inset][x + inset] = Some(shade(c));
        }
    }
    out
}

/// Someone connected to the server right now.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(from = "OnlinePlayerWire", into = "OnlinePlayerWire")]
pub struct OnlinePlayer {
    pub name: String,
    pub activity: Activity,
}

/// `OnlinePlayer` as sent (see [`downgrade`]).
#[derive(Serialize, Deserialize)]
struct OnlinePlayerWire {
    name: String,
    activity: Activity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    editing: Option<String>,
}

impl From<OnlinePlayer> for OnlinePlayerWire {
    fn from(p: OnlinePlayer) -> Self {
        let (activity, editing) = downgrade(p.activity);
        OnlinePlayerWire {
            name: p.name,
            activity,
            editing,
        }
    }
}

impl From<OnlinePlayerWire> for OnlinePlayer {
    fn from(p: OnlinePlayerWire) -> Self {
        OnlinePlayer {
            name: p.name,
            activity: upgrade(p.activity, p.editing),
        }
    }
}

/// The most players `Down::Players` lists (its count is everyone).
pub const MAX_LISTED: usize = 300;

/// A solo play being streamed to friends.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SoloPlay {
    pub map: crate::net::MapInfo,
    /// Older builds' mash penalty setting; always sent on (judging is `Mash::Nearest` now).
    pub anti_mash: bool,
}

/// Game -> server on the social connection.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Up {
    Status(Activity),
    /// Sends a friend request, or accepts theirs.
    AddFriend(String),
    /// Unfriends, or declines / withdraws a request.
    RemoveFriend(String),
    Chat {
        to: String,
        text: String,
    },
    Watch(String),
    StopWatching,
    PlayStart(SoloPlay),
    /// Every ~100 ms of a solo play: its map time, whether it's paused, presses since the last.
    PlayFrame {
        t: f64,
        paused: bool,
        inputs: Vec<(f64, u8)>,
    },
    PlayEnd,
    Ping,
    /// A line in the global chat (everyone online sees it).
    GlobalChat(String),
    /// What an admin does from the game; anyone else is refused. The outcome comes back as a
    /// `Down::Notice`, or for questions as `Down::AdminOverview` / `Down::AdminLookup`.
    Admin(AdminOp),
    /// What this game can take beyond the protocol every game speaks (such as
    /// `mapping::FEATURE`), right after connecting. Sent only to a server that listed the
    /// feature in `Reply::Account::features`; the server sends the messages a feature brings
    /// only to connections that declared it.
    Features(Vec<String>),
}

/// An admin's tools on the social connection (`Up::Admin`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum AdminOp {
    /// Bans `name` (logged out everywhere, off the boards), or lets them back.
    Ban {
        name: String,
        on: bool,
    },
    Rename {
        name: String,
        new: String,
    },
    /// Makes `name` a loved nominator, or not any more.
    Nominator {
        name: String,
        on: bool,
    },
    /// Takes `name`'s profile picture off.
    RemoveAvatar {
        name: String,
    },
    /// Disconnects `name` (every connection), and keeps them out for a couple of minutes.
    Kick {
        name: String,
    },
    /// Keeps `name` out of the global chat for `minutes` (0: lets them back).
    Mute {
        name: String,
        minutes: u32,
    },
    /// A message to everyone online: a card, and a line in the global chat.
    Announce(String),
    /// Takes a global chat line down (by who said it and when).
    DeleteGlobal {
        from: String,
        at: u64,
    },
    /// Takes every global chat line of `name` down.
    PurgeGlobal {
        name: String,
    },
    /// Who's on, what they're doing and the lobbies (`Down::AdminOverview`).
    Overview,
    /// An account and the others that log in from the same places (`Down::AdminLookup`).
    Lookup {
        name: String,
    },
    /// Deletes a play from the boards, by its `OnlineScore::id`.
    DeletePlay {
        id: u64,
    },
    /// Deletes every play on map `map`'s board (a TJA chart's made up under a real song, say).
    DeleteBoard {
        map: u64,
    },
    /// Sets a play's pp (None: back to what it was sent with).
    SetPp {
        id: u64,
        pp: Option<f64>,
    },
    /// Takes `name` out of lobby `room`.
    KickFromRoom {
        room: u32,
        name: String,
    },
    /// Closes lobby `room` (everyone in it is dropped).
    CloseRoom {
        room: u32,
    },
}

/// Someone online, as an admin sees them.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(from = "AdminPlayerWire", into = "AdminPlayerWire")]
pub struct AdminPlayer {
    pub name: String,
    /// What they're really doing (an admin watching someone shows as in the menus to others).
    pub activity: Option<Activity>,
    pub connections: u32,
    /// Whose solo play they're watching.
    pub watching: Option<String>,
    /// Unix seconds their global chat mute lasts until.
    pub muted_until: Option<u64>,
}

/// `AdminPlayer` as sent (see [`downgrade`]).
#[derive(Serialize, Deserialize)]
struct AdminPlayerWire {
    name: String,
    activity: Option<Activity>,
    connections: u32,
    watching: Option<String>,
    muted_until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    editing: Option<String>,
}

impl From<AdminPlayer> for AdminPlayerWire {
    fn from(p: AdminPlayer) -> Self {
        let (activity, editing) = match p.activity.map(downgrade) {
            Some((a, e)) => (Some(a), e),
            None => (None, None),
        };
        AdminPlayerWire {
            name: p.name,
            activity,
            connections: p.connections,
            watching: p.watching,
            muted_until: p.muted_until,
            editing,
        }
    }
}

impl From<AdminPlayerWire> for AdminPlayer {
    fn from(p: AdminPlayerWire) -> Self {
        AdminPlayer {
            name: p.name,
            activity: p.activity.map(|a| upgrade(a, p.editing)),
            connections: p.connections,
            watching: p.watching,
            muted_until: p.muted_until,
        }
    }
}

/// The server right now, for admins (`AdminOp::Overview`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct AdminOverview {
    pub uptime_secs: u64,
    pub accounts: u32,
    pub sessions: u32,
    pub players: Vec<AdminPlayer>,
    pub rooms: Vec<RoomInfo>,
    /// The latest admin actions, newest last ("12:30 auneu banned troll").
    pub log: Vec<String>,
}

/// One account, for admins (`AdminOp::Lookup`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct AdminLookup {
    pub name: String,
    /// Unix seconds.
    pub created: u64,
    pub banned: bool,
    pub nominator: bool,
    pub has_email: bool,
    pub muted_until: Option<u64>,
    pub online: bool,
    /// Plays on the boards.
    pub plays: u32,
    /// Other accounts seen at one of the same addresses (the addresses themselves aren't sent).
    pub alts: Vec<String>,
}

/// Server -> game on the social connection.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Down {
    /// Friends (with what they're doing), requests to us, and ours still waiting.
    Friends {
        friends: Vec<Friend>,
        requests: Vec<String>,
        sent: Vec<String>,
    },
    Chat(ChatLine),
    Notice(String),
    /// The watched friend is playing: the play, where they are and every press so far.
    WatchStart {
        player: String,
        play: SoloPlay,
        t: f64,
        paused: bool,
        inputs: Vec<(f64, u8)>,
    },
    WatchFrame {
        t: f64,
        paused: bool,
        inputs: Vec<(f64, u8)>,
    },
    /// The watched friend's play ended (we keep watching for their next one).
    WatchEnd {
        player: String,
    },
    /// Watching isn't possible (any more): why.
    WatchStopped(String),
    Pong,
    /// Everyone online (sorted by name, at most `MAX_LISTED`) and how many that is. Sent on
    /// connecting and then whenever it changes (at most every couple of seconds, less often
    /// with thousands online).
    Players {
        count: u32,
        players: Vec<OnlinePlayer>,
    },
    /// A global chat line (the recent ones again on connecting).
    /// Medals earned away from a play.
    Medals(Vec<MedalNote>),
    GlobalChat(ChatLine),
    /// A global chat line was taken down by an admin: drop it.
    GlobalChatDeleted {
        from: String,
        at: u64,
    },
    /// Players in a group, for the tag by their name in chats: (name as written, its groups'
    /// tags, such as "DEV", "LOVED" and "200"). Sent on connecting and whenever a group
    /// changes; games from before it skip it, and a tag a game doesn't know is shown plain.
    Groups(Vec<(String, Vec<String>)>),
    /// For admins: the answer to `AdminOp::Overview`.
    AdminOverview(Box<AdminOverview>),
    /// For admins: the answer to `AdminOp::Lookup`.
    AdminLookup(Box<AdminLookup>),
    /// `from` invites us to their mapping session (`Request::JoinMapping` to join). Only to
    /// connections that declared `mapping::FEATURE`; the others get a chat line instead.
    MappingInvite {
        from: String,
        session: u64,
        title: String,
        mode: crate::mapping::Mode,
    },
    /// Staff opened The Last Man lobby `room` (`Request::JoinLastMan` to join). Only to
    /// connections that declared `last_man::GHOSTS_FEATURE`; the others get a notice instead.
    LastManOpen {
        room: u32,
        title: String,
    },
    /// A session we were invited to is over (or the invite was taken back).
    MappingClosed {
        session: u64,
    },
    /// The server is being updated and closes this connection next: reconnect at once, to the
    /// server that now takes connections, without calling it a lost connection. Only to
    /// connections that declared `MOVING_FEATURE`.
    Moving,
}

/// What a server that says when it moves a connection (`Down::Moving`) lists in
/// `Reply::Account::features`; the game declares it back with `Up::Features`.
pub const MOVING_FEATURE: &str = "moving/1";

/// What a server that stores a play once per `ScoreSubmit::operation_key` lists in
/// `Reply::Account::features`: a play it never answered can be sent to it again.
pub const SUBMIT_KEY_FEATURE: &str = "submit-key/1";

/// What a server with leaderboards for TJA charts lists in `Reply::Account::features`: it takes
/// plays with `ScoreSubmit::tja`, keyed by the chart's hash (`BoardChart::hash`). TJA plays
/// stay on this computer with a server that doesn't.
pub const TJA_BOARDS_FEATURE: &str = "tja-boards/1";

/// Listed in `Reply::Account::features` when the server serves Journey v1 playlists.
pub const JOURNEY_FEATURE: &str = "journey/1";

/// Listed in `Reply::Account::features` when the server accepts background `.osu` chart
/// contributions (`Request::WantedCharts` / `Request::ContributeChart`).
pub const WANTED_CHARTS_FEATURE: &str = "wanted-charts/1";

/// Listed in `Reply::Account::features` when the server takes `Request::PlayMark` as a solo
/// play starts, and its answer back with the play's score.
pub const PLAY_MARK_FEATURE: &str = "play-mark/1";

/// What a server lists in `Reply::Account::features` when lobby hosts may send a local TJA
/// chart, with the music and pictures it names, to the players of their room (the room relays
/// `MapFile` parts as for map sets). A host on a server that doesn't list it sends none: it's
/// the server's switch for TJA charts going through it.
pub const TJA_LOBBY_FILES_FEATURE: &str = "tja-lobby-files/1";

/// The errors a server answers a play with when it can't take it just now, not because of the
/// play: its database was briefly out of reach (as during a deploy), or too many plays came at
/// once. taiko-rs/web words its `ProgressionError::Unavailable` and `Throttled` so.
const TRY_LATER_ERRORS: [&str; 2] = [
    "progression is temporarily unavailable",
    "too many plays at once, slow down",
];

/// Whether `Reply::Error(error)` to a `SubmitScore` means the play can go again later, with the
/// same `operation_key`, rather than that the server refused it.
pub fn try_later(error: &str) -> bool {
    TRY_LATER_ERRORS.contains(&error)
}

/// What a server that keeps the players' agreement to the terms lists in
/// `Reply::Account::features`; only those get `Request::AcceptTerms`.
pub const TERMS_FEATURE: &str = "terms/1";

/// Whether a server's features include keeping the agreement to the terms.
pub fn keeps_terms(features: &[String]) -> bool {
    features.iter().any(|f| f == TERMS_FEATURE)
}

/// What `Request::SetEpic` marks: an osu! set (the whole of it, or its difficulty `version`),
/// or a set of taiko.rs custom maps (by its number there).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum EpicMap {
    Set {
        set: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    Custom(u32),
}

/// `Reply::EpicMaps`: the osu! sets marked EPIC, each with the difficulties marked (names; none:
/// the whole set), and the custom sets marked (all their difficulties).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct EpicList {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<(u32, Vec<String>)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<u32>,
}

/// One set of `Reply::SetVerdicts`: `{"set":1,"status":"ranked","pp":"yes"}`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct SetVerdict {
    pub set: u32,
    /// Its status on osu!, as in `Reply::SetStatuses` ("missing" when osu! doesn't have it);
    /// empty while the server doesn't know it.
    #[serde(default)]
    pub status: String,
    /// "yes", "no", or "checking" (the server is looking the set up).
    #[serde(default)]
    pub pp: String,
}

impl SetVerdict {
    /// Whether plays on the set give pp on the server; None while it's checking.
    pub fn gives_pp(&self) -> Option<bool> {
        match self.pp.as_str() {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub enum Reply {
    /// Logged in (or the token checked out): the account's name and a session token, and
    /// whether it may love maps (a loved nominator or an admin).
    Account {
        name: String,
        token: String,
        #[serde(default)]
        nominator: bool,
        /// An admin: the game shows its admin tools (the server checks every one anyway).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        admin: bool,
        /// Whether the account has an email (None: a server from before emails).
        #[serde(default)]
        email: Option<bool>,
        /// What the server can do beyond the protocol every server speaks, such as
        /// `mapping::FEATURE`. Servers from before it send none, and the game then never sends
        /// them anything a feature brings.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        features: Vec<String>,
        /// The version of the terms the server has the player agreeing to (0: none, or a
        /// server that doesn't keep it: see [`TERMS_FEATURE`]).
        #[serde(default, skip_serializing_if = "is_zero")]
        terms: u32,
        /// Where the game should reach the server from now on, as the game writes its server
        /// (`online_server`): set when the server has moved. The game follows it only from an
        /// official server to an official address (`is_official`), and only once that address
        /// has answered. Servers from before it send none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server: Option<String>,
    },
    /// A code was mailed: where to ("g*****@gmail.com").
    CodeSent(String),
    /// The email is linked to the account.
    EmailLinked(String),
    /// The map sets loved on the server.
    LovedSets(Vec<u32>),
    /// The map sets loved on the server, each with the difficulties loved (names; none: the
    /// whole set).
    LovedMaps(Vec<(u32, Vec<String>)>),
    /// The maps marked EPIC on the server.
    EpicMaps(EpicList),
    /// (set ID, status on osu!) of the sets asked about that the server knows ("ranked",
    /// "loved", "graveyard"..., "missing" when osu! doesn't have it).
    SetStatuses(Vec<(u32, String)>),
    /// `SetStatuses` asked with `pp`: each set asked about once, with whether it gives pp.
    SetVerdicts(Vec<SetVerdict>),
    /// A `Played` play was counted.
    Counted,
    /// The mark of a play starting, sent back with its score (`ScoreSubmit::play_mark`).
    PlayMark {
        mark: String,
    },
    /// Recommended next maps for a Journey v1 session.
    Journey(JourneyBatch),
    /// Recent ranked/loved osu!taiko `(set_id, md5)` pairs the server is missing.
    WantedCharts(Vec<(u32, String)>),
    /// A contributed `.osu` chart was accepted (or already known).
    ChartAccepted,
    LoggedOut,
    Rooms(Vec<RoomInfo>),
    /// In the room: from here on this connection speaks the room protocol. Send Hello with
    /// `host_token` (set when we created the room).
    Joined {
        room: u32,
        title: String,
        host_token: Option<u64>,
    },
    Error(String),
    /// In a mapping session: which it is, our join (`epoch`, whose ids we make) and our id in it,
    /// the set's files the server still needs from the host (by sha256), and on a resume the last
    /// of our ops it took (`done`, by client sequence).
    Mapping {
        session: u64,
        epoch: u32,
        me: u32,
        #[serde(default)]
        needs: Vec<String>,
        #[serde(default)]
        done: u64,
    },
    /// The play is on the leaderboards: its place on the map (if it's the player's best there),
    /// and the player's pp total and rank now.
    Submitted {
        /// The play went on the Relax boards: `map_rank`, `pp` and `rank` are about those.
        #[serde(default)]
        relax: bool,
        map_rank: Option<u32>,
        pp: f64,
        rank: Option<u32>,
        /// The medals this play earned.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        medals: Vec<MedalNote>,
    },
    Medals(Box<MedalsView>),
    Scores(Vec<OnlineScore>),
    Profile(Box<Profile>),
    Replay(Box<OnlineReplay>),
    Score(Box<OnlineScore>),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct RoomInfo {
    pub id: u32,
    pub title: String,
    pub host: String,
    pub players: u32,
    pub map: Option<String>,
    pub in_match: bool,
    #[serde(default)]
    pub mapguessr: bool,
    /// It needs a password, and how many players it takes.
    #[serde(default)]
    pub locked: bool,
    #[serde(default = "sixteen")]
    pub slots: u32,
    /// Its map is played as Defense (co-op).
    #[serde(default)]
    pub defense: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last_man: bool,
}

fn sixteen() -> u32 {
    16
}

pub const NAME_RULES: &str = "3-16 letters, digits, _ or -";

pub fn valid_name(name: &str) -> bool {
    (3..=16).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// What logging in takes: an account's name, or its email.
pub fn valid_login(who: &str) -> bool {
    valid_name(who) || (who.contains('@') && who.len() <= 254)
}

pub fn valid_password(password: &str) -> bool {
    (6..=128).contains(&password.chars().count())
}

/// Text the built-in font draws (printable ASCII, Cyrillic and Japanese), at most `max`
/// characters.
pub fn clean_text(text: &str, max: usize) -> String {
    text.chars()
        .filter(|&c| {
            c.is_ascii_graphic()
                || c == ' '
                || (!c.is_control() && !c.is_ascii() && crate::font::drawable(c))
        })
        .take(max)
        .collect()
}

/// A lobby title, at most 32 characters.
/// `mapguessr`: the default title says it's a mapguessr lobby.
pub fn clean_title(title: &str, owner: &str, mapguessr: bool) -> String {
    let t = clean_text(title, 32);
    let t = t.trim();
    if !t.is_empty() {
        t.to_string()
    } else if mapguessr {
        format!("{owner}'s mapguessr")
    } else {
        format!("{owner}'s lobby")
    }
}

/// One line of JSON (without the newline), at most `MAX_LINE` bytes.
pub fn read_line(reader: &mut impl BufRead) -> Result<String, String> {
    let mut line = String::new();
    let n = reader
        .take(MAX_LINE)
        .read_line(&mut line)
        .map_err(|e| network_error(&e))?;
    if n == 0 {
        return Err(unreachable(tr!(
            "the connection dropped. Try again",
            "接続が切れました。もう一度試してください",
            "соединение оборвалось. Попробуй ещё раз"
        )));
    }
    if !line.ends_with('\n') {
        return Err("message too large".into());
    }
    Ok(line)
}

pub fn write_line<T: Serialize>(w: &mut impl Write, msg: &T) -> Result<(), String> {
    let mut line = serde_json::to_string(msg).map_err(|e| e.to_string())?;
    line.push('\n');
    w.write_all(line.as_bytes()).map_err(|e| network_error(&e))
}

/// Why the server couldn't be reached, as one line: every such reason starts the same
/// (`is_unreachable`).
fn unreachable(why: &str) -> String {
    format!("{}{why}", unreachable_lead())
}

fn unreachable_lead() -> &'static str {
    tr!(
        "can't reach the server: ",
        "サーバーに接続できません: ",
        "нет связи с сервером: "
    )
}

/// The request never got an answer (the network or the server is down), rather than the
/// server saying no.
pub fn is_unreachable(e: &str) -> bool {
    e.starts_with(unreachable_lead())
}

/// A failed connection in words a player gets. The system's own text says little, and comes in
/// the system's language, which the game's font may not draw (a Polish Windows' timeout came
/// out as "Pr?ba po??czenia...").
pub fn network_error(e: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    unreachable(&match e.kind() {
        K::TimedOut | K::WouldBlock => tr!(
            "it didn't answer in time. Check your internet and try again",
            "応答がありません。インターネット接続を確認してもう一度試してください",
            "он не ответил вовремя. Проверь интернет и попробуй ещё раз"
        )
        .to_string(),
        K::ConnectionRefused => tr!(
            "it's restarting or down. Try again in a minute",
            "再起動中か停止中です。少し待ってからもう一度",
            "он перезапускается или лежит. Попробуй через минуту"
        )
        .to_string(),
        K::ConnectionReset
        | K::ConnectionAborted
        | K::UnexpectedEof
        | K::BrokenPipe
        | K::NotConnected => tr!(
            "the connection dropped. Try again",
            "接続が切れました。もう一度試してください",
            "соединение оборвалось. Попробуй ещё раз"
        )
        .to_string(),
        K::HostUnreachable | K::NetworkUnreachable | K::NetworkDown | K::AddrNotAvailable => tr!(
            "no internet connection",
            "インターネットに接続されていません",
            "нет подключения к интернету"
        )
        .to_string(),
        // A TLS handshake that went wrong (something between rewrote it, or an old game).
        K::InvalidData => tr!(
            "the secure connection failed. Check your internet, or update taiko.rs",
            "安全な接続に失敗しました。インターネット接続を確認するか、taiko.rsを更新してください",
            "не удалось защищённое соединение. Проверь интернет или обнови taiko.rs"
        )
        .to_string(),
        _ => match e.raw_os_error() {
            Some(code) => {
                tr!("network error {code}. Try again", "ネットワークエラー {code}。もう一度試してください", "сетевая ошибка {code}. Попробуй ещё раз"; [] [code])
            }
            None => tr!(
                "network error. Try again",
                "ネットワークエラー。もう一度試してください",
                "сетевая ошибка. Попробуй ещё раз"
            )
            .to_string(),
        },
    })
}

/// `server` split into its host and port, when it has one.
fn host_and_port(server: &str) -> (&str, Option<u16>) {
    match server.rsplit_once(':') {
        Some((host, port)) => match port.parse::<u16>() {
            Ok(port) => (host, Some(port)),
            Err(_) => (server, None),
        },
        None => (server, None),
    }
}

/// Whether `server` is ours: a connection to it is encrypted and only our certificate gets
/// through, so the game's login, uploads and the server's word on where it moved are safe
/// with it. That's our host name (any port), or any address written `tls://host:port`.
pub fn is_official(server: &str) -> bool {
    let server = server.trim();
    match server.strip_prefix(TLS_SCHEME) {
        Some(address) => !host_and_port(address).0.is_empty(),
        None => host_and_port(server)
            .0
            .eq_ignore_ascii_case(crate::tls::SERVER_HOST),
    }
}

/// The address a saved `online_server` is used as. `jashincraft.space` (any port, with or
/// without `tls://`) was a box that only forwarded to the real server: some networks and VPNs
/// can't get through it, so it's swapped for `DEFAULT_SERVER`. It's the same server behind it,
/// so the saved login still holds. Any other address (a LAN server, one of your own) stays.
pub fn moved_off_the_forwarder(server: &str) -> String {
    let trimmed = server.trim();
    let address = trimmed.strip_prefix(TLS_SCHEME).unwrap_or(trimmed);
    if host_and_port(address)
        .0
        .eq_ignore_ascii_case(crate::tls::SERVER_HOST)
    {
        DEFAULT_SERVER.to_string()
    } else {
        server.to_string()
    }
}

/// Where a connection to `server` goes, and whether it's encrypted (and then only our
/// certificate is trusted, whatever the host).
fn dial(server: &str) -> (bool, String) {
    let server = server.trim();
    if let Some(address) = server.strip_prefix(TLS_SCHEME) {
        let (host, port) = host_and_port(address);
        return (true, format!("{host}:{}", port.unwrap_or(crate::tls::PORT)));
    }
    let (host, port) = host_and_port(server);
    // The real server only ever encrypted, whatever port an older config has for it.
    if host.eq_ignore_ascii_case(crate::tls::SERVER_HOST) {
        (true, format!("{host}:{}", crate::tls::PORT))
    } else {
        (false, format!("{host}:{}", port.unwrap_or(DEFAULT_PORT)))
    }
}

fn connect(server: &str) -> Result<TcpStream, String> {
    let (secure, with_port) = dial(server);
    let no_address = || {
        unreachable(tr!(
            "its address wasn't found. Check your internet",
            "アドレスが見つかりません。インターネット接続を確認してください",
            "не найден его адрес. Проверь интернет"
        ))
    };
    let addrs: Vec<_> = with_port
        .to_socket_addrs()
        .map_err(|_| no_address())?
        .collect();
    let mut last = no_address();
    for a in addrs {
        match TcpStream::connect_timeout(&a, Duration::from_secs(6)) {
            Ok(s) => {
                let s = if secure { crate::tls::connect(s)? } else { s };
                let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
                let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
                return Ok(s);
            }
            Err(e) => last = network_error(&e),
        }
    }
    Err(last)
}

/// Sends one request; returns the reply and the connection (still open).
pub fn exchange(server: &str, request: Request) -> Result<(Reply, BufReader<TcpStream>), String> {
    let mut stream = connect(server)?;
    write_line(
        &mut stream,
        &Envelope {
            protocol: PROTOCOL,
            request,
        },
    )?;
    let mut reader = BufReader::new(stream);
    let line = read_line(&mut reader)?;
    let reply: Reply = serde_json::from_str(&line).map_err(|_| {
        tr!(
            "the server answered something this version doesn't know: update taiko.rs",
            "サーバーの応答が読めません: taiko.rsを更新してください",
            "ответ сервера не понятен этой версии: обнови taiko.rs"
        )
        .to_string()
    })?;
    Ok((reply, reader))
}

/// What the social connection reports to the game.
pub enum SocialEvent {
    /// (Re)connected as this account, with the features the server listed in its reply:
    /// resend what we're doing.
    Connected(String, Vec<String>),
    Disconnected(String),
    /// The saved login is no longer valid.
    SessionExpired,
    Down(Box<Down>),
}

/// The game's social connection (friends, chat, watching). It reconnects by itself while the
/// server is away; dropping it disconnects.
pub struct Social {
    tx: std::sync::mpsc::Sender<Up>,
    rx: std::sync::mpsc::Receiver<SocialEvent>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Social {
    pub fn start(server: String, token: String) -> Social {
        use std::sync::atomic::Ordering;
        use std::sync::mpsc;
        let (tx, out) = mpsc::channel::<Up>();
        let (events, rx) = mpsc::channel();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            let mut announced_down = false;
            while !stopped.load(Ordering::Relaxed) {
                let (reply, reader) = match exchange(
                    &server,
                    Request::Connect {
                        token: token.clone(),
                        device: install_id(),
                    },
                ) {
                    Ok(r) => r,
                    Err(e) => {
                        if !announced_down {
                            announced_down = true;
                            let _ = events.send(SocialEvent::Disconnected(e));
                        }
                        for _ in 0..20 {
                            if stopped.load(Ordering::Relaxed) {
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(500));
                        }
                        continue;
                    }
                };
                let (name, features) = match reply {
                    Reply::Account { name, features, .. } => (name, features),
                    Reply::Error(e) if e.contains("session") => {
                        let _ = events.send(SocialEvent::SessionExpired);
                        return;
                    }
                    _ => {
                        std::thread::sleep(Duration::from_secs(10));
                        continue;
                    }
                };
                // Socket timeouts are per handle on Windows (shared on Linux): the reader's own
                // handle must lose the 10 s request timeout, or a quiet stretch drops the link.
                let _ = reader
                    .get_ref()
                    .set_read_timeout(Some(Duration::from_secs(70)));
                let _ = reader.get_ref().set_write_timeout(None);
                let Ok(mut stream) = reader.get_ref().try_clone() else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(70)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(20)));
                // Whatever piled up while away is stale: the game resends its state on Connected.
                while out.try_recv().is_ok() {}
                let _ = events.send(SocialEvent::Connected(name, features));
                announced_down = false;
                let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
                // Set by `Down::Moving`: the close that follows is the server's update, not a
                // lost connection.
                let moving = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                {
                    let (events, alive, moving) = (events.clone(), alive.clone(), moving.clone());
                    std::thread::spawn(move || {
                        let mut reader = reader;
                        while let Ok(line) = read_line(&mut reader) {
                            match serde_json::from_str::<Down>(&line) {
                                Ok(Down::Moving) => moving.store(true, Ordering::Relaxed),
                                Ok(d) => {
                                    if events.send(SocialEvent::Down(Box::new(d))).is_err() {
                                        break;
                                    }
                                }
                                Err(_) => {}
                            }
                        }
                        alive.store(false, Ordering::Relaxed);
                    });
                }
                let mut last_ping = std::time::Instant::now();
                loop {
                    if stopped.load(Ordering::Relaxed) {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        return;
                    }
                    if !alive.load(Ordering::Relaxed) {
                        break;
                    }
                    // Ping on a clock, not only when idle: a solo play streams a frame every
                    // 100 ms, and without pings the server has nothing to answer, so the reader
                    // timed out ~70 s into every map.
                    if last_ping.elapsed() > Duration::from_secs(25) {
                        last_ping = std::time::Instant::now();
                        if write_line(&mut stream, &Up::Ping).is_err() {
                            break;
                        }
                    }
                    let up = match out.recv_timeout(Duration::from_millis(300)) {
                        Ok(up) => up,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    };
                    if write_line(&mut stream, &up).is_err() {
                        break;
                    }
                }
                let _ = stream.shutdown(std::net::Shutdown::Both);
                // Moved by the server: reconnect at once and say nothing. Should that fail,
                // the failed attempt reports the connection as lost.
                if moving.load(Ordering::Relaxed) {
                    continue;
                }
                let _ = events.send(SocialEvent::Disconnected(
                    tr!(
                        "lost the connection",
                        "接続が切れました",
                        "соединение потеряно"
                    )
                    .into(),
                ));
                announced_down = true;
                std::thread::sleep(Duration::from_secs(2));
            }
        });
        Social { tx, rx, stop }
    }

    pub fn send(&self, up: Up) {
        let _ = self.tx.send(up);
    }

    pub fn poll(&self) -> Vec<SocialEvent> {
        self.rx.try_iter().collect()
    }
}

impl Drop for Social {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// One request and its reply; a `Reply::Error` comes back as `Err`.
pub fn call(server: &str, request: Request) -> Result<Reply, String> {
    match exchange(server, request)?.0 {
        Reply::Error(e) => Err(e),
        reply => Ok(reply),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_titles() {
        assert!(valid_name("Lynerrr") && valid_name("den4ik_228") && valid_name("a-b"));
        assert!(
            !valid_name("ab")
                && !valid_name("has space")
                && !valid_name("x".repeat(17).as_str())
                && !valid_name("ünï")
        );
        assert!(valid_login("Lynerrr") && valid_login("a.long.name+taiko@mail.ru"));
        assert!(!valid_login("ab") && !valid_login("no.at.sign") && !valid_name("me@mail.ru"));
        assert!(valid_password("hunter2") && !valid_password("short"));
        assert!(
            weighted_pp(Vec::new()).is_sign_positive(),
            "a new player has 0 pp, not -0"
        );
        let scrubbed = scrub_paths(
            "at C:\\Users\\Kowalski\\AppData\\taiko-rs\\x.osu and /home/anna/Songs/a b.osu\nthread main",
        );
        assert_eq!(
            scrubbed,
            "at ~\\AppData\\taiko-rs\\x.osu and ~/Songs/a b.osu\nthread main"
        );
        assert_eq!(clean_title("  ", "Lynerrr", false), "Lynerrr's lobby");
        assert_eq!(clean_title("", "Lynerrr", true), "Lynerrr's mapguessr");
        assert_eq!(clean_title("taiko\u{7}  night", "x", true), "taiko  night");
    }

    #[test]
    fn our_server_is_reached_encrypted_wherever_it_runs() {
        // Our host name: always the encrypted port, whatever port an older config has.
        assert_eq!(
            dial("jashincraft.space:7800"),
            (true, "jashincraft.space:7801".into())
        );
        assert_eq!(dial(DEFAULT_SERVER), (true, "130.78.31.127:17801".into()));
        assert_eq!(
            dial(" JashinCraft.space "),
            (true, "JashinCraft.space:7801".into())
        );
        // A `tls://` address keeps its own port, and is encrypted whatever the host.
        assert_eq!(
            dial("tls://130.78.31.127:17801"),
            (true, "130.78.31.127:17801".into())
        );
        assert_eq!(
            dial("tls://game.example"),
            (true, "game.example:7801".into())
        );
        // Anything else stays plain, on its own port or the default one.
        assert_eq!(dial("192.168.1.5"), (false, "192.168.1.5:7800".into()));
        assert_eq!(dial("example.org:9000"), (false, "example.org:9000".into()));

        for ours in [
            DEFAULT_SERVER,
            "jashincraft.space",
            "jashincraft.space:7801",
            "tls://130.78.31.127:17801",
            " tls://game.example ",
        ] {
            assert!(is_official(ours), "{ours} is ours");
        }
        for other in [
            "",
            "tls://",
            "tls://:7801",
            "127.0.0.1:7800",
            "jashincraft.space.evil.example:7800",
            "TLS://130.78.31.127:17801",
        ] {
            assert!(!is_official(other), "{other} isn't ours");
        }
    }

    #[test]
    fn the_forwarder_address_is_swapped_for_the_server_itself() {
        for forwarder in [
            "jashincraft.space:7800",
            "jashincraft.space",
            " JashinCraft.space:7801 ",
            "tls://jashincraft.space:7801",
        ] {
            assert_eq!(
                moved_off_the_forwarder(forwarder),
                DEFAULT_SERVER,
                "{forwarder}"
            );
        }
        for kept in [
            DEFAULT_SERVER,
            "tls://game.example:17801",
            "192.168.1.5",
            "example.org:7800",
            "jashincraft.space.evil.example:7800",
        ] {
            assert_eq!(moved_off_the_forwarder(kept), kept, "{kept}");
        }
        assert!(is_official(DEFAULT_SERVER));
    }

    #[test]
    fn a_moved_server_is_told_in_the_account_reply_and_older_ones_say_nothing() {
        // A server from before it: no address, and none is sent back.
        let old = r#"{"Account":{"name":"Lynerrr","token":"t","nominator":false}}"#;
        let Reply::Account { server, .. } = serde_json::from_str(old).unwrap() else {
            panic!("an account reply");
        };
        assert_eq!(server, None);
        let stays = Reply::Account {
            name: "Lynerrr".into(),
            token: "t".into(),
            nominator: false,
            admin: false,
            email: None,
            features: Vec::new(),
            terms: 0,
            server: None,
        };
        assert!(!serde_json::to_string(&stays).unwrap().contains("server"));

        let moved = Reply::Account {
            name: "Lynerrr".into(),
            token: "t".into(),
            nominator: false,
            admin: false,
            email: None,
            features: Vec::new(),
            terms: 0,
            server: Some("tls://130.78.31.127:17801".into()),
        };
        let line = serde_json::to_string(&moved).unwrap();
        assert!(line.contains(r#""server":"tls://130.78.31.127:17801""#));
        let Reply::Account { server, .. } = serde_json::from_str(&line).unwrap() else {
            panic!("an account reply");
        };
        assert_eq!(server.as_deref(), Some("tls://130.78.31.127:17801"));
    }

    #[test]
    fn messages_round_trip() {
        let env = Envelope {
            protocol: PROTOCOL,
            request: Request::JoinRoom {
                token: "t".into(),
                room: 3,
            },
        };
        let s = serde_json::to_string(&env).unwrap();
        let back: Envelope = serde_json::from_str(&s).unwrap();
        assert!(matches!(back.request, Request::JoinRoom { room: 3, .. }));
        let mut buf = Vec::new();
        write_line(
            &mut buf,
            &Reply::Joined {
                room: 3,
                title: "x".into(),
                host_token: Some(7),
            },
        )
        .unwrap();
        let line = read_line(&mut &buf[..]).unwrap();
        assert!(matches!(
            serde_json::from_str::<Reply>(&line).unwrap(),
            Reply::Joined {
                host_token: Some(7),
                ..
            }
        ));
        let d = Down::Players {
            count: 2,
            players: vec![OnlinePlayer {
                name: "a".into(),
                activity: Activity::Lobby {
                    room: Some(1),
                    title: "x".into(),
                },
            }],
        };
        let back: Down = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert!(matches!(back, Down::Players { count: 2, ref players } if players.len() == 1));
        assert!(
            matches!(serde_json::from_str::<Up>(&serde_json::to_string(&Up::GlobalChat("hi".into())).unwrap()).unwrap(), Up::GlobalChat(t) if t == "hi")
        );
    }
}

#[cfg(test)]
mod relax_wire_tests {
    use super::*;

    #[test]
    fn a_game_without_relax_boards_and_a_server_with_them_understand_each_other() {
        // The usual board is asked for as it always was, so a server from before still answers.
        let usual = serde_json::to_string(&Request::MapScores {
            map: 7,
            relax: false,
        })
        .unwrap();
        assert!(!usual.contains("relax"), "{usual}");
        // And an old game's request, with no such field, is for the usual board.
        match serde_json::from_str(&usual).unwrap() {
            Request::MapScores { map: 7, relax } => assert!(!relax),
            other => panic!("{other:?}"),
        }
        let relax = serde_json::to_string(&Request::MapScores {
            map: 7,
            relax: true,
        })
        .unwrap();
        match serde_json::from_str(&relax).unwrap() {
            Request::MapScores { map: 7, relax } => assert!(relax),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_profile_from_a_server_before_relax_boards_reads_as_none() {
        let mut p = serde_json::to_value(Profile {
            name: "a".into(),
            joined: 0,
            plays: 0,
            pp: 1.0,
            rank: None,
            top: Vec::new(),
            recent: Vec::new(),
            stats: Stats::default(),
            firsts: Vec::new(),
            online: false,
            play_ms: 0,
            medals: Default::default(),
            relax: RelaxStanding {
                plays: 3,
                ..Default::default()
            },
        })
        .unwrap();
        p.as_object_mut().unwrap().remove("relax");
        let p: Profile = serde_json::from_value(p).unwrap();
        assert_eq!(p.relax, RelaxStanding::default());
    }
}

#[cfg(test)]
mod editing_activity_tests {
    use super::*;

    fn editing(map: &str) -> Activity {
        Activity::Editing { map: map.into() }
    }

    /// The previous release's `Activity` (no `Editing`) and the rows holding it.
    #[derive(Deserialize, Debug, PartialEq)]
    enum OldActivity {
        Menus,
        Playing { map: String },
    }
    #[derive(Deserialize, Debug)]
    struct OldFriend {
        activity: Option<OldActivity>,
    }
    #[derive(Deserialize, Debug)]
    struct OldPlayer {
        activity: OldActivity,
    }
    /// The previous release's server `Up`.
    #[derive(Deserialize, Debug)]
    #[allow(dead_code)]
    enum OldUp {
        Status(OldActivity),
    }

    #[test]
    fn describes_with_and_without_a_map() {
        assert_eq!(editing("a - b [c]").describe(), "editing a - b [c]");
        assert_eq!(editing("").describe(), "in the editor");
    }

    #[test]
    fn activity_round_trips() {
        let s = serde_json::to_string(&editing("m")).unwrap();
        assert_eq!(s, r#"{"Editing":{"map":"m"}}"#);
        assert_eq!(serde_json::from_str::<Activity>(&s).unwrap(), editing("m"));
    }

    #[test]
    fn old_clients_parse_an_editing_friend_as_menus() {
        let d = Down::Friends {
            friends: vec![Friend {
                name: "a".into(),
                activity: Some(editing("m")),
            }],
            requests: vec![],
            sent: vec![],
        };
        let s = serde_json::to_string(&d).unwrap();
        assert!(!s.contains("Editing"), "{s}");
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        let old: OldFriend = serde_json::from_value(v["Friends"]["friends"][0].clone()).unwrap();
        assert_eq!(old.activity, Some(OldActivity::Menus));
        match serde_json::from_str::<Down>(&s).unwrap() {
            Down::Friends { friends, .. } => assert_eq!(friends[0].activity, Some(editing("m"))),
            _ => panic!("not friends"),
        }
    }

    #[test]
    fn old_clients_parse_an_editing_player_and_admin_row() {
        let p = OnlinePlayer {
            name: "a".into(),
            activity: editing(""),
        };
        let s = serde_json::to_string(&p).unwrap();
        let old: OldPlayer = serde_json::from_str(&s).unwrap();
        assert_eq!(old.activity, OldActivity::Menus);
        assert_eq!(serde_json::from_str::<OnlinePlayer>(&s).unwrap(), p);
        let a = AdminPlayer {
            name: "a".into(),
            activity: Some(editing("m")),
            ..Default::default()
        };
        let s = serde_json::to_string(&a).unwrap();
        assert!(!s.contains("Editing"), "{s}");
        assert_eq!(serde_json::from_str::<AdminPlayer>(&s).unwrap(), a);
    }

    #[test]
    fn old_server_rows_parse_and_other_activities_are_sent_unchanged() {
        let f: Friend =
            serde_json::from_str(r#"{"name":"a","activity":{"Playing":{"map":"m"}}}"#).unwrap();
        assert_eq!(f.activity, Some(Activity::Playing { map: "m".into() }));
        let p: OnlinePlayer = serde_json::from_str(r#"{"name":"a","activity":"Menus"}"#).unwrap();
        assert_eq!(p.activity, Activity::Menus);
        let s = serde_json::to_string(&Friend {
            name: "a".into(),
            activity: Some(Activity::Menus),
        })
        .unwrap();
        assert_eq!(s, r#"{"name":"a","activity":"Menus"}"#);
    }

    #[test]
    fn an_old_server_cannot_parse_an_editing_status() {
        // It skips a line that fails to parse (the server's read loop), so the
        // status it had stays: harmless.
        let s = serde_json::to_string(&Up::Status(editing("m"))).unwrap();
        assert!(serde_json::from_str::<OldUp>(&s).is_err());
        let s = serde_json::to_string(&Up::Status(Activity::Menus)).unwrap();
        assert!(serde_json::from_str::<OldUp>(&s).is_ok());
    }
}
