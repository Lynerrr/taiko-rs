use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use taiko_proto::last_man::{
    CHEERS_FEATURE, CUT_FEATURE, FEATURE, FULL_HP, GHOSTS_FEATURE, Report, RoundRules, Snapshot,
    Standing, Twist,
};

use crate::hit::{Canvas, Hit};
use crate::render::{self, rgba};
use crate::screens::{lobby::Lobby, mp_wait::MpWait};
use crate::style::{self, Icon};
use crate::{Game, State, multiplayer, net};

const REPORT_INTERVAL: Duration = Duration::from_millis(220);
/// How long the game tries to join a running event again after its connection dropped: the
/// room keeps a contestant's run as long.
const REJOIN_FOR: Duration = Duration::from_secs(30);
const REJOIN_RETRY: Duration = Duration::from_secs(2);
const HIT_TIME: Duration = Duration::from_millis(1100);
const LIFE_LOST_TIME: Duration = Duration::from_millis(2200);
const LIFE_LOST_PULSE: Duration = Duration::from_millis(640);
const PLAY_ROWS: usize = 6;
const CHEER_COOLDOWN: Duration = Duration::from_millis(250);
const CHEER_TIME: Duration = Duration::from_millis(1000);
const CHEER_NAME_INTERVAL: Duration = Duration::from_secs(2);
pub(crate) const CHEER_INK: u32 = 0xff83b6;
const GHOST_INTRO_TIME: Duration = Duration::from_millis(3500);

const RED: u32 = 0xff5575;
const AMBER: u32 = 0xf5a95c;
const GREEN: u32 = 0x6fe0a0;
const LOCAL_NAME: u32 = 0xa3e8ff;
const GHOST: u32 = 0xb59cff;
const SILVER: u32 = 0xd6dceb;
const BRONZE: u32 = 0xd99b66;
pub(crate) const OPEN_COLOUR: u32 = 0xffcf76;

/// Saturday 15:00 UTC, when the event starts every week, in seconds into a Unix week (which
/// starts on a Thursday).
const WEEKLY_START: u64 = 2 * 86_400 + 15 * 3_600;
const WEEK: u64 = 7 * 86_400;
/// How long before the start the main menu counts down, how long the lobby stays open for joins,
/// and how long the banner shows the event as in progress.
const COUNTDOWN_LEAD: u64 = 86_400;
const LOBBY_OPEN_FOR: u64 = 10 * 60;
const LIVE_FOR: u64 = 45 * 60;

static BANNER_EPOCH: OnceLock<Instant> = OnceLock::new();

const ICON_CROWN: Icon = [
    "................",
    "................",
    ".......##.......",
    "..#...####...#..",
    ".##...####...##.",
    ".###..####..###.",
    ".####.####.####.",
    ".##############.",
    ".##############.",
    "..############..",
    "..############..",
    "..############..",
    "................",
    "..############..",
    "..############..",
    "................",
];

const ICON_HEART: Icon = [
    "................",
    "................",
    "..####....####..",
    ".######..######.",
    "################",
    "################",
    "################",
    "################",
    ".##############.",
    "..############..",
    "...##########...",
    "....########....",
    ".....######.....",
    "......####......",
    ".......##.......",
    "................",
];

const ICON_GHOST: Icon = [
    "................",
    ".....######.....",
    "...##########...",
    "..############..",
    "..############..",
    ".##############.",
    ".###..####..###.",
    ".###..####..###.",
    ".##############.",
    ".##############.",
    ".##############.",
    ".##############.",
    ".##############.",
    ".###..####..###.",
    ".##....##....##.",
    "................",
];

const ICON_SHIELD: Icon = [
    "................",
    "................",
    "..############..",
    "..##........##..",
    "..##........##..",
    "..##........##..",
    "..##........##..",
    "...##......##...",
    "...##......##...",
    "....##....##....",
    ".....##..##.....",
    "......####......",
    ".......##.......",
    "................",
    "................",
    "................",
];

const ICON_TARGET: Icon = [
    ".......##.......",
    ".......##.......",
    "....########....",
    "...###.##.###...",
    "..##...##...##..",
    "..##........##..",
    ".##..........##.",
    "#####..##..#####",
    "#####..##..#####",
    ".##..........##.",
    "..##........##..",
    "..##...##...##..",
    "...###.##.###...",
    "....########....",
    ".......##.......",
    ".......##.......",
];

const ICON_CRUMBLE: Icon = [
    "................",
    "................",
    "................",
    "######.#########",
    "######.#########",
    "######..########",
    ".......#........",
    "................",
    "..####..........",
    "..####...#####..",
    "..####...#####..",
    ".........#####..",
    ".....##.........",
    ".....##.........",
    "................",
    "................",
];

const ICON_SPRINT: Icon = [
    "........####....",
    ".......####.....",
    "......####......",
    ".....####.......",
    "....####........",
    "...###########..",
    "..############..",
    "..###########...",
    ".......####.....",
    "......####......",
    ".....####.......",
    "....####........",
    "...####.........",
    "..####..........",
    "..##............",
    "................",
];

const ICON_PRECISION: Icon = [
    ".......##.......",
    "......####......",
    ".....######.....",
    "....###..###....",
    "...###....###...",
    "..###..##..###..",
    ".###..####..###.",
    "###..######..###",
    "###..######..###",
    ".###..####..###.",
    "..###..##..###..",
    "...###....###...",
    "....###..###....",
    ".....######.....",
    "......####......",
    ".......##.......",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Countdown {
    /// Seconds to the start.
    Starts(u64),
    /// First 10 minutes after start: lobby open for players to join Round 1.
    Live,
    /// Rounds already underway: latecomers cannot join the roster.
    InProgress,
    /// The start time has come but no open lobby has been seen yet.
    Soon,
}

#[derive(Clone, Copy)]
pub(crate) enum Featured {
    Scheduled(Countdown),
    Open { room: u32, players: Option<u32> },
    Watching(u32),
}

impl Featured {
    pub(crate) fn room(self) -> Option<u32> {
        match self {
            Self::Scheduled(_) => None,
            Self::Open { room, .. } | Self::Watching(room) => Some(room),
        }
    }
}

pub(crate) const FEATURED_HEIGHT: f32 = 66.0;

pub(crate) fn draw_crown(c: &mut Canvas, center: [f32; 2], size: f32) {
    style::icon(c, &ICON_CROWN, center, size, OPEN_COLOUR, 1.0);
}

pub(crate) fn draw_featured(
    c: &mut Canvas,
    [x, y, w]: [f32; 3],
    event: Featured,
    selection: Option<(usize, bool)>,
) {
    let h = FEATURED_HEIGHT;
    let selected = selection.is_some_and(|(_, selected)| selected)
        || (selection.is_some() && c.hovered(x, y, w, h));
    c.round_rect(
        [x, y],
        [w, h],
        8.0,
        rgba(if selected { 0x47311f } else { 0x2c201c }, 1.0),
        rgba(OPEN_COLOUR, if selected { 0.95 } else { 0.45 }),
        if selected { 1.5 } else { 1.0 },
    );
    c.circle(
        x + 33.0,
        y + h / 2.0,
        21.0,
        rgba(OPEN_COLOUR, 0.12),
        rgba(OPEN_COLOUR, 0.45),
        1.0,
    );
    style::icon(
        c,
        &ICON_CROWN,
        [x + 33.0, y + h / 2.0],
        26.0,
        OPEN_COLOUR,
        1.0,
    );
    style::title(
        c,
        x + 64.0,
        y + 13.0,
        13.0,
        style::ink::PRIMARY,
        tr!("The Last Man"),
    );
    let status = match event {
        Featured::Scheduled(Countdown::Starts(left)) => {
            let minutes = left.div_ceil(60);
            let (hours, minutes) = (minutes / 60, minutes % 60);
            if hours > 0 {
                tr!("Starts in {hours}h {minutes}m"; hours, minutes)
            } else {
                tr!("Starts in {minutes}m"; minutes)
            }
        }
        Featured::Scheduled(Countdown::Live | Countdown::Soon) => tr!("Coming soon").to_string(),
        Featured::Scheduled(Countdown::InProgress) => tr!("In progress").to_string(),
        Featured::Open {
            players: Some(1), ..
        } => tr!("Open · 1 player").to_string(),
        Featured::Open {
            players: Some(players),
            ..
        } => tr!("Open · {players} players"; players),
        Featured::Open { players: None, .. } => tr!("Lobby is open").to_string(),
        Featured::Watching(_) => tr!("In progress").to_string(),
    };
    let action = match (selection, event) {
        (Some(_), Featured::Open { .. }) => tr!("Join"),
        (Some(_), Featured::Watching(_)) => tr!("Watch"),
        (None, Featured::Open { .. } | Featured::Watching(_)) => tr!("Sign in to join"),
        _ => "",
    };
    let action_w = if action.is_empty() {
        0.0
    } else {
        let width = Canvas::text_width(7.0, action) + 18.0;
        let left = x + w - width - 12.0;
        c.round_rect(
            [left, y + 35.0],
            [width, 18.0],
            4.0,
            rgba(OPEN_COLOUR, 0.13),
            rgba(OPEN_COLOUR, 0.5),
            1.0,
        );
        c.text_centered(
            left + width / 2.0,
            y + 40.0,
            7.0,
            rgba(OPEN_COLOUR, 1.0),
            action,
        );
        width + 10.0
    };
    c.text(
        x + 64.0,
        y + 40.0,
        8.0,
        rgba(OPEN_COLOUR, 1.0),
        &Canvas::fit(8.0, w - 76.0 - action_w, &status),
    );
    if let Some((row, _)) = selection {
        c.hit(x, y, w, h, Hit::MpRow(row));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PlayOverlay {
    #[default]
    Compact,
    Minimal,
    Hidden,
}

/// The main menu's countdown at `unix` seconds (UTC): none outside the day before the start
/// and the event's first 45 minutes.
pub(crate) fn countdown(unix: u64) -> Option<Countdown> {
    let since = (unix + WEEK - WEEKLY_START) % WEEK;
    if since < LOBBY_OPEN_FOR {
        return Some(Countdown::Live);
    }
    if since < LIVE_FOR {
        return Some(Countdown::InProgress);
    }
    let left = WEEK - since;
    (left <= COUNTDOWN_LEAD).then_some(Countdown::Starts(left))
}

/// The main menu's card at `unix`: "lobby open" only once the game has seen an open Last Man
/// lobby, whatever the clock says, and only inside the event's window.
pub(crate) fn banner(unix: u64, lobby_open: bool) -> Option<Countdown> {
    Some(match countdown(unix)? {
        _ if lobby_open => Countdown::Live,
        Countdown::Live => Countdown::Soon,
        other => other,
    })
}

pub(crate) fn countdown_text(countdown: Countdown) -> String {
    match countdown {
        Countdown::Soon => tr!("The Last Man is starting soon").to_string(),
        Countdown::Live => tr!("The Last Man is on: join it from Multiplayer").to_string(),
        Countdown::InProgress => tr!("The Last Man is in progress").to_string(),
        Countdown::Starts(left) => {
            let minutes = left.div_ceil(60);
            let (hours, minutes) = (minutes / 60, minutes % 60);
            if hours > 0 {
                tr!("The Last Man in {hours}h {minutes}m"; hours, minutes)
            } else {
                tr!("The Last Man in {minutes}m"; minutes)
            }
        }
    }
}

/// The countdown card at the top of the main menu; a click opens Multiplayer.
pub(crate) fn draw_banner(c: &mut Canvas, countdown: Countdown) {
    let text = countdown_text(countdown);
    let live = matches!(countdown, Countdown::Live);
    let in_progress = matches!(countdown, Countdown::InProgress);
    let animate = render::animations();
    let pulse = style::pulse();
    let kiai = style::kiai();

    let badge = match countdown {
        Countdown::Live => tr!("LOBBY OPEN"),
        Countdown::InProgress => tr!("IN PROGRESS"),
        Countdown::Soon => tr!("STARTING SOON"),
        Countdown::Starts(_) => tr!("WEEKLY EVENT"),
    };
    let action = if live {
        tr!("JOIN >")
    } else if in_progress {
        tr!("VIEW >")
    } else {
        "SAT 15:00 UTC"
    };
    let text_size = 8.0;
    let badge_size = 6.0;
    let text_w = Canvas::text_width(text_size, &text);
    let top_w =
        Canvas::text_width(badge_size, badge) + Canvas::text_width(badge_size, action) + 24.0;
    let icon_pad = 36.0;
    let right_pad = 14.0;
    // Between the menu's logo and the window's right edge, centred when there's room.
    let left = crate::settings::brand_end() + 12.0;
    let right = c.width - 10.0;
    let width = (text_w.max(top_w) + icon_pad + right_pad).clamp(224.0, (right - left).max(224.0));
    let height = 34.0;
    // Clear of the account buttons at the top right, which it can reach on a narrow window.
    let [x, y] = [((c.width - width) / 2.0).max(left).min(right - width), 20.0];
    let hover = c.hovered(x, y, width, height);

    let accent = if live {
        RED
    } else if in_progress {
        GHOST
    } else {
        OPEN_COLOUR
    };
    let fill_col = if hover { 0x241d29 } else { style::tone::PANEL };
    let edge_alpha = if hover {
        1.0
    } else if live {
        0.78 + 0.22 * pulse
    } else {
        0.55 + 0.25 * pulse
    };

    c.round_rect(
        [x, y],
        [width, height],
        style::radius::PANEL,
        rgba(fill_col, 0.95),
        rgba(accent, edge_alpha),
        if hover { 1.5 } else { 1.0 },
    );

    // Subtle sweeping sheen across the card while the event is live.
    if live && animate {
        let now = render::frame_now();
        let epoch = *BANNER_EPOCH.get_or_init(|| now);
        let cycle = 3.2;
        let phase = (now.saturating_duration_since(epoch).as_secs_f32() % cycle) / 0.85;
        if phase < 1.0 {
            let band = 48.0;
            let mid = x - band + phase * (width + band * 2.0);
            let start = c.shapes.len();
            const STEPS: usize = 6;
            let step = band / STEPS as f32;
            for k in 0..STEPS {
                let d = (k as f32 + 0.5) / STEPS as f32 * 2.0 - 1.0;
                let a = 0.11 * (1.0 - d.abs());
                c.rect(
                    mid - band / 2.0 + k as f32 * step,
                    y,
                    step,
                    height,
                    rgba(OPEN_COLOUR, a),
                );
            }
            c.clip_since(start, x, y, width, height);
        }
    }

    // Left accent stripe.
    c.round_rect(
        [x + 1.0, y + 4.0],
        [3.0, height - 8.0],
        1.5,
        rgba(accent, if hover { 1.0 } else { 0.85 + 0.15 * pulse }),
        rgba(0, 0.0),
        0.0,
    );

    // Left pixel-art crown tile with subtle kiai glitch split.
    let tile_x = x + 9.0;
    let tile_y = y + 6.0;
    let tile_s = 22.0;
    c.round_rect(
        [tile_x, tile_y],
        [tile_s, tile_s],
        style::radius::SMALL,
        rgba(
            if live {
                0x351822
            } else if in_progress {
                0x221b33
            } else {
                0x2b2218
            },
            0.95,
        ),
        rgba(accent, 0.45),
        1.0,
    );
    let [icx, icy] = [tile_x + tile_s / 2.0, tile_y + tile_s / 2.0];
    let split = if animate { kiai * pulse * 1.4 } else { 0.0 };
    if split > 0.2 {
        style::icon(c, &ICON_CROWN, [icx - split, icy], 14.0, 0x9f2137, 0.85);
        style::icon(c, &ICON_CROWN, [icx + split, icy], 14.0, 0x2a9fb5, 0.85);
    }
    style::icon(c, &ICON_CROWN, [icx, icy], 14.0, OPEN_COLOUR, 1.0);

    // Top metadata line: badge + schedule/action hint.
    let tx = x + icon_pad;
    let max_text_w = width - icon_pad - right_pad;
    let top_y = y + 6.0;
    if live {
        let dot_alpha = if animate {
            let now = render::frame_now();
            let epoch = *BANNER_EPOCH.get_or_init(|| now);
            0.45 + 0.55
                * (now.saturating_duration_since(epoch).as_secs_f32() * 4.5)
                    .sin()
                    .abs()
        } else {
            1.0
        };
        c.round_rect(
            [tx, top_y + 1.0],
            [4.5, 4.5],
            2.25,
            rgba(RED, dot_alpha),
            rgba(0, 0.0),
            0.0,
        );
        c.text(tx + 8.0, top_y, badge_size, rgba(RED, 1.0), badge);
    } else {
        c.text(
            tx,
            top_y,
            badge_size,
            rgba(if in_progress { GHOST } else { OPEN_COLOUR }, 0.88),
            badge,
        );
    }
    c.text_right(
        x + width - right_pad,
        top_y,
        badge_size,
        rgba(
            if live || hover {
                OPEN_COLOUR
            } else {
                style::ink::CAPTION
            },
            1.0,
        ),
        action,
    );

    // Main countdown text.
    let fitted = Canvas::fit(text_size, max_text_w, &text);
    style::title(
        c,
        tx,
        y + 17.5,
        text_size,
        if live || hover {
            style::ink::PRIMARY
        } else {
            OPEN_COLOUR
        },
        &fitted,
    );

    if hover {
        style::brackets_in(
            c,
            [x - 2.0, y - 2.0, width + 4.0, height + 4.0],
            1.0,
            accent,
        );
    }

    c.hit(x, y, width, height, Hit::LastManBanner);
}

pub(crate) fn create_request(token: String) -> crate::online::Request {
    crate::online::Request::CreateLastMan {
        token,
        feature: FEATURE.into(),
        features: event_features(),
    }
}

fn event_features() -> Vec<String> {
    [GHOSTS_FEATURE, CHEERS_FEATURE, CUT_FEATURE]
        .map(String::from)
        .to_vec()
}

pub(crate) fn join_request(token: String, room: u32) -> crate::online::Request {
    crate::online::Request::JoinLastMan {
        token,
        room,
        feature: FEATURE.into(),
        features: event_features(),
    }
}

fn twist_name(twist: Twist) -> &'static str {
    match twist {
        Twist::Crumble => tr!("Crumble"),
        Twist::Sprint => tr!("Sprint"),
        Twist::Precision => tr!("Precision"),
    }
}

fn twist_meta(twist: Twist) -> (&'static Icon, u32, &'static str) {
    match twist {
        Twist::Crumble => (&ICON_CRUMBLE, AMBER, tr!("lane breaks")),
        Twist::Sprint => (&ICON_SPRINT, AMBER, tr!("speed up")),
        Twist::Precision => (&ICON_PRECISION, LOCAL_NAME, tr!("tight OD")),
    }
}

/// The Last Man lobby being joined again, until when, the next try, and when a try got in.
pub(crate) struct Rejoin {
    room: u32,
    until: Option<Instant>,
    next: Option<Instant>,
    joined_at: Option<Instant>,
}

impl Rejoin {
    pub(crate) fn joined(&mut self, now: Instant) {
        self.until.get_or_insert(now + REJOIN_FOR);
        self.joined_at = Some(now);
    }
}

/// The online lobby of `room` if it runs an event that hasn't finished: worth joining again
/// when its connection drops.
pub(crate) fn rejoin_room(room: &multiplayer::Session) -> Option<u32> {
    let event = room.last_man.as_ref()?;
    (!event.snapshot.finished)
        .then_some(room.online_room)
        .flatten()
}

/// A round is being played in the room (a ghost's strike counts only then).
fn round_live(room: &multiplayer::Session) -> bool {
    room.players
        .iter()
        .any(|p| p.status == net::Status::Playing)
}

#[derive(Default)]
pub(crate) struct Session {
    pub snapshot: Snapshot,
    pub playing: Option<u8>,
    pub(crate) watch_when_ready: bool,
    last_sent: Option<Instant>,
    pending: Option<Report>,
    round_map: Option<net::MapInfo>,
    next_map: Option<net::MapInfo>,
    next_entry: Option<usize>,
    sequence: u32,
    strikes: HashSet<(u8, u32, u32)>,
    received_strikes: usize,
    pub(crate) medals: Vec<crate::online::MedalNote>,
    loading_hits: Vec<u16>,
    hit: Option<HitCue>,
    row_hits: HashMap<u32, RowHit>,
    play_rows: HashMap<u32, f32>,
    knockouts: HashMap<u32, Knockout>,
    pub(crate) stopped_round: Option<u8>,
    last_cheer_sent: Option<Instant>,
    last_cheer_name: Option<Instant>,
    cheers: HashMap<u32, VecDeque<Cheer>>,
    /// Our ghost vote: its round and twist.
    voted: Option<(u8, Twist)>,
    /// In-game overlay density, cycled with Tab.
    overlay: PlayOverlay,
    /// Per-player smoothed HP and damage trail `(current, trail)` in `0.0..=1.0`.
    visual_hp: HashMap<u32, (f32, f32)>,
    /// When the local player became a ghost during an active event.
    ghost_since: Option<Instant>,
    /// The chart's load time left as the last state said, until `anchor_clock` turns it into
    /// `load_until`, when loading ends on this game's clock.
    load_pending: Option<Duration>,
    load_until: Option<Instant>,
    /// The local player's lives at the last frame, and when one was last lost.
    lives_seen: Option<u8>,
    life_lost: Option<Instant>,
}

struct HitCue {
    at: Instant,
    other: u32,
    incoming: bool,
    amount: u16,
}

struct RowHit {
    at: Instant,
    incoming: bool,
}

struct Cheer {
    at: Instant,
    sender: Option<String>,
}

const KNOCKOUT_DURATION: Duration = Duration::from_millis(900);

struct Knockout {
    at: Instant,
    lost: u32,
}

fn knockout_progress(at: Instant, now: Instant, animate: bool) -> Option<f32> {
    let elapsed = now.saturating_duration_since(at);
    (animate && elapsed < KNOCKOUT_DURATION)
        .then(|| elapsed.as_secs_f32() / KNOCKOUT_DURATION.as_secs_f32())
}

pub(crate) fn fraction(hp: u16) -> f64 {
    f64::from(hp.min(FULL_HP)) / f64::from(FULL_HP)
}

impl Session {
    pub(crate) fn joining(watch: bool) -> Self {
        Self {
            watch_when_ready: watch,
            ..Self::default()
        }
    }

    fn prepare(
        &mut self,
        round: u8,
        map: net::MapInfo,
        lives: u8,
        next_map: Option<net::MapInfo>,
        library: &[crate::library::Entry],
    ) {
        self.playing = Some(round);
        self.watch_when_ready = false;
        self.last_sent = None;
        self.pending = None;
        self.round_map = Some(map);
        self.next_map = next_map;
        self.find_next_map(library);
        self.sequence = 0;
        self.loading_hits.clear();
        self.hit = None;
        self.row_hits.clear();
        self.play_rows.clear();
        self.knockouts.clear();
        self.cheers.clear();
        self.lives_seen = Some(lives);
        self.life_lost = None;
    }

    pub(crate) fn find_next_map(&mut self, library: &[crate::library::Entry]) {
        self.next_entry = self
            .next_map
            .as_ref()
            .and_then(|map| crate::library::find_map(library, map));
    }

    pub(crate) fn lobby_map<'a>(
        &'a self,
        room: &'a multiplayer::Session,
    ) -> Option<(&'a net::MapInfo, Option<usize>)> {
        if self.snapshot.finished {
            return None;
        }
        if self.playing.is_none()
            && let Some(next) = &self.next_map
            && room
                .map
                .as_ref()
                .zip(self.round_map.as_ref())
                .is_none_or(|(room, previous)| room.hash == previous.hash)
        {
            return Some((next, self.next_entry));
        }
        room.map.as_ref().map(|map| (map, room.map_entry))
    }

    pub(crate) fn placement(&self, id: Option<u32>) -> Option<(usize, &Standing)> {
        let players = &self.snapshot.players;
        let (index, player) = players
            .iter()
            .enumerate()
            .find(|(_, player)| Some(player.id) == id)?;
        let winners = self.winners();
        let rank = if winners.is_empty() {
            index + 1
        } else if winners.contains(&player.id) {
            1
        } else {
            players.iter().filter(|p| winners.contains(&p.id)).count()
                + players[..index]
                    .iter()
                    .filter(|p| !winners.contains(&p.id))
                    .count()
                + 1
        };
        Some((rank, player))
    }

    pub(crate) fn winners(&self) -> &[u32] {
        if self.snapshot.finished {
            &self.snapshot.winners
        } else {
            &[]
        }
    }

    pub(crate) fn final_roster(&self) -> Vec<&Standing> {
        let winners = self.winners();
        let mut roster: Vec<_> = self.snapshot.players.iter().collect();
        roster.sort_by_key(|p| !winners.contains(&p.id));
        roster
    }

    pub(crate) fn is_eliminated(&self, id: Option<u32>) -> bool {
        self.placement(id)
            .is_some_and(|(_, player)| player.eliminated.is_some())
    }

    pub(crate) fn observed_strikes(&self) -> Option<(usize, usize)> {
        (!self.strikes.is_empty()).then(|| {
            (
                self.strikes.len() - self.received_strikes,
                self.received_strikes,
            )
        })
    }

    pub fn cycle_overlay(&mut self) -> &'static str {
        self.overlay = match self.overlay {
            PlayOverlay::Compact => PlayOverlay::Minimal,
            PlayOverlay::Minimal => PlayOverlay::Hidden,
            PlayOverlay::Hidden => PlayOverlay::Compact,
        };
        match self.overlay {
            PlayOverlay::Compact => tr!("event overlay: compact (Tab)"),
            PlayOverlay::Minimal => tr!("event overlay: minimal (Tab)"),
            PlayOverlay::Hidden => tr!("event overlay: hidden (Tab)"),
        }
    }

    pub fn overlay_visible(&self) -> bool {
        self.overlay != PlayOverlay::Hidden
    }

    #[cfg(test)]
    pub(crate) fn overlay_mode(&self) -> PlayOverlay {
        self.overlay
    }

    pub fn tick_visuals(
        &mut self,
        dt_ms: f32,
        local_id: Option<u32>,
        local_health: Option<(u16, u8)>,
    ) {
        if let Some((_, lives)) = local_health {
            self.observe_lives(lives);
        }
        let animate = render::animations();
        let fast = 1.0 - (-dt_ms / 60.0).exp();
        let slow = 1.0 - (-dt_ms / 340.0).exp();
        for p in &self.snapshot.players {
            let raw_hp = if Some(p.id) == local_id {
                local_health.map_or(p.hp, |(hp, _)| hp)
            } else {
                p.hp
            };
            let target = fraction(raw_hp) as f32;
            let entry = self.visual_hp.entry(p.id).or_insert((target, target));
            if !animate {
                *entry = (target, target);
            } else {
                entry.0 += (target - entry.0) * fast;
                if target > entry.1 {
                    entry.1 = entry.0;
                } else {
                    entry.1 += (target - entry.1) * slow;
                }
            }
        }
    }

    fn observe_lives(&mut self, lives: u8) {
        if self.lives_seen.is_some_and(|seen| lives < seen) {
            self.life_lost = Some(render::frame_now());
        }
        self.lives_seen = Some(lives);
    }

    fn move_play_rows(
        positions: &mut HashMap<u32, f32>,
        dt_ms: f32,
        visible: &[u32],
        knocked_out: &[u32],
    ) {
        let animate = render::animations();
        let follow = if animate {
            1.0 - (-dt_ms / 200.0).exp()
        } else {
            1.0
        };
        positions.retain(|id, _| visible.contains(id) || knocked_out.contains(id));
        let reserved: Vec<_> = knocked_out
            .iter()
            .filter_map(|id| positions.get(id).map(|slot| slot.round() as usize))
            .collect();
        let slots = (0..).filter(|slot| !reserved.contains(slot));
        for (id, slot) in visible.iter().zip(slots) {
            let slot = slot as f32;
            let current = positions.entry(*id).or_insert(slot);
            *current += (slot - *current) * follow;
        }
    }

    fn observe_knockouts(&mut self, next: &Snapshot, now: Instant) {
        if next.round != self.snapshot.round || next.finished {
            self.knockouts.clear();
            return;
        }
        self.knockouts.retain(|id, knockout| {
            now.saturating_duration_since(knockout.at) < KNOCKOUT_DURATION
                && !next.players.iter().any(|p| p.id == *id && is_alive(p))
        });
        if self.snapshot.started && render::animations() {
            for player in self.snapshot.players.iter().filter(|p| is_alive(p)) {
                if next
                    .players
                    .iter()
                    .any(|p| p.id == player.id && !is_alive(p))
                {
                    self.knockouts.insert(
                        player.id,
                        Knockout {
                            at: now,
                            lost: player.lost,
                        },
                    );
                }
            }
        }
    }

    pub(crate) fn knockouts(&self, now: Instant) -> impl Iterator<Item = (u32, u32, f32)> + '_ {
        self.knockouts.iter().filter_map(move |(&id, knockout)| {
            Some((
                id,
                knockout.lost,
                knockout_progress(knockout.at, now, render::animations())?,
            ))
        })
    }

    fn smoothed_hp(&self, id: u32, raw_hp: u16) -> (f32, f32) {
        let raw = fraction(raw_hp) as f32;
        if !render::animations() {
            return (raw, raw);
        }
        self.visual_hp.get(&id).copied().unwrap_or((raw, raw))
    }

    pub fn apply_loading_hits(&mut self, game: &mut Game) {
        for hp in self.loading_hits.drain(..) {
            game.take_event_hit(fraction(hp));
        }
    }

    pub fn report(&mut self, game: &Game, finished: bool, forfeit: bool) {
        let (Some(round), Some(health)) = (self.playing, game.event_health()) else {
            return;
        };
        let stats = game.stats();
        self.pending = Some(Report {
            round,
            hp: if forfeit {
                0
            } else {
                (game.hp() * f64::from(FULL_HP)).round() as u16
            },
            losses: if forfeit {
                health.losses + health.lives
            } else {
                health.losses
            },
            received: self.sequence,
            combo: stats.combo,
            streak_hits: health.streak_hits,
            great: stats.great,
            ok: stats.ok,
            miss: stats.miss,
            miss_damage: (health.miss_damage * f64::from(FULL_HP)).round() as u32,
            finished: finished || forfeit,
        });
    }

    pub fn flush_report(&mut self, client: &net::Client, now: Instant) {
        if let Some(report) = self.pending
            && self
                .last_sent
                .is_none_or(|last| now.saturating_duration_since(last) >= REPORT_INTERVAL)
        {
            client.send(net::ClientMsg::LastManReport(report));
            self.last_sent = Some(now);
            if !report.finished {
                self.pending = None;
            }
        }
    }

    /// Puts the load time a state brought on the frame clock.
    pub fn anchor_clock(&mut self, now: Instant) {
        if let Some(left) = self.load_pending.take() {
            self.load_until = Some(now + left);
        }
    }

    pub(crate) fn load_left(&self, now: Instant) -> Option<Duration> {
        self.load_until
            .map(|until| until.saturating_duration_since(now))
    }

    /// The lives left while a life just lost is called out.
    fn life_lost(&self, now: Instant, local_health: Option<(u16, u8)>) -> Option<u8> {
        let at = self.life_lost?;
        let (_, lives) = local_health?;
        (now.saturating_duration_since(at) < LIFE_LOST_TIME).then_some(lives)
    }

    pub(crate) fn life_lost_pulse(&self, now: Instant) -> f32 {
        let Some(at) = self.life_lost.filter(|_| render::animations()) else {
            return 0.0;
        };
        let progress =
            now.saturating_duration_since(at).as_secs_f32() / LIFE_LOST_PULSE.as_secs_f32();
        if progress >= 1.0 {
            return 0.0;
        }
        (2.0 * std::f32::consts::PI * progress).sin().powi(2) * (1.0 - progress) * 0.24
    }

    pub(crate) fn life_loss_impact(&self, now: Instant) -> bool {
        self.life_lost
            .is_some_and(|at| now.saturating_duration_since(at) < LIFE_LOST_PULSE)
    }

    fn cue(&self, now: Instant) -> Option<&HitCue> {
        self.hit
            .as_ref()
            .filter(|hit| now.saturating_duration_since(hit.at) < HIT_TIME)
    }

    fn row_hit(&self, id: u32, now: Instant) -> Option<(&RowHit, f32)> {
        let hit = self.row_hits.get(&id)?;
        let progress = now.saturating_duration_since(hit.at).as_secs_f32() / HIT_TIME.as_secs_f32();
        (progress < 1.0).then_some((hit, 1.0 - progress))
    }

    fn record_row_hit(&mut self, at: Instant, from: u32, target: u32) {
        self.row_hits
            .retain(|_, hit| at.saturating_duration_since(hit.at) < HIT_TIME);
        for (id, incoming) in [(from, false), (target, true)] {
            self.row_hits.insert(id, RowHit { at, incoming });
        }
    }

    pub(crate) fn draw_cheers(
        &self,
        c: &mut Canvas,
        target: u32,
        [right, bottom]: [f32; 2],
        width: f32,
        now: Instant,
    ) {
        let Some(cheers) = self.cheers.get(&target) else {
            return;
        };
        for (index, cheer) in cheers.iter().enumerate() {
            let progress =
                now.saturating_duration_since(cheer.at).as_secs_f32() / CHEER_TIME.as_secs_f32();
            if progress >= 1.0 {
                continue;
            }
            let spread = ((index % 4) + 1) as f32 * (width / 5.0).min(9.0);
            let (rise, drift) = if render::animations() {
                (
                    progress * 18.0,
                    (progress * std::f32::consts::PI).sin() * 5.0,
                )
            } else {
                (4.0, 0.0)
            };
            let y = bottom - rise;
            let alpha = (1.0 - progress).min(0.8);
            draw_heart(c, [right - spread + drift, y], 6.0, CHEER_INK, alpha);
            if let Some(name) = &cheer.sender {
                draw_heart(
                    c,
                    [right - spread + drift - 6.0, y + 3.0],
                    4.0,
                    CHEER_INK,
                    alpha * 0.8,
                );
                c.text_right(
                    right - 4.0,
                    bottom + 5.0,
                    6.5,
                    rgba(CHEER_INK, alpha),
                    &Canvas::fit(6.5, width - 4.0, name),
                );
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn has_recent_cheer(&self, target: u32) -> bool {
        self.cheers.contains_key(&target)
    }

    /// Out of the game while it goes on: a ghost, who strikes and votes.
    fn ghost(&self, me: Option<u32>) -> bool {
        let snapshot = &self.snapshot;
        snapshot.started
            && !snapshot.finished
            && snapshot
                .players
                .iter()
                .any(|p| Some(p.id) == me && p.eliminated.is_some())
    }

    fn can_strike(&self, me: Option<u32>, live: bool) -> bool {
        live && self.ghost(me)
            && !self
                .snapshot
                .players
                .iter()
                .any(|p| Some(p.id) == me && p.struck)
    }

    pub fn hp_flash(&self, now: Instant) -> f32 {
        self.cue(now).filter(|hit| hit.incoming).map_or(0.0, |hit| {
            1.0 - now.saturating_duration_since(hit.at).as_secs_f32() / HIT_TIME.as_secs_f32()
        })
    }

    pub fn hit_delta(&self, now: Instant) -> Option<(u8, f32)> {
        let hit = self.cue(now).filter(|hit| hit.incoming)?;
        let progress = (now.saturating_duration_since(hit.at).as_secs_f32()
            / HIT_TIME.as_secs_f32())
        .clamp(0.0, 1.0);
        let pct = (fraction(hit.amount) * 100.0).round().clamp(1.0, 100.0) as u8;
        Some((pct, progress))
    }
}

impl State {
    pub(crate) fn last_man_preview_map(&self) -> Option<(&net::MapInfo, Option<usize>)> {
        let room = self.mp.as_ref()?;
        let event = room.last_man.as_ref()?;
        if let Some(wait) = self
            .scene
            .screen_as::<MpWait>()
            .filter(|wait| !wait.is_fetching())
            && let Some(map) = event.round_map.as_ref()
        {
            return Some((map, (!wait.gone).then_some(wait.entry)));
        }
        event.lobby_map(room)
    }

    pub(crate) fn draw_last_man_map(
        &mut self,
        c: &mut Canvas,
        [x, y, w]: [f32; 3],
        waiting: Option<&MpWait>,
    ) {
        let Some(room) = self.mp.as_ref() else { return };
        let Some(event) = room.last_man.as_ref() else {
            return;
        };
        let selected = if let Some(wait) = waiting.filter(|wait| !wait.is_fetching()) {
            event
                .round_map
                .as_ref()
                .map(|map| (map, (!wait.gone).then_some(wait.entry)))
        } else {
            event.lobby_map(room)
        };
        let Some((map, entry)) = selected else { return };
        let notes = entry
            .and_then(|entry| self.preview.loaded_stats_for(entry))
            .map(|stats| stats.dons + stats.kats);
        let mut stats = entry.and_then(|entry| self.map_stats(entry));
        if let (Some(st), Some(remote)) = (&mut stats, &map.stats) {
            if st.stars < 0.0 {
                st.stars = remote.stars;
            }
            if st.bpm <= 0.0 {
                st.bpm = remote.bpm;
            }
            if st.length_ms < 0.0 {
                st.length_ms = remote.length_ms;
            }
        }
        let shown = entry.and_then(|index| {
            self.library
                .get(index)
                .map(|entry| multiplayer::LobbyPreview {
                    entry,
                    playing: index,
                    preview: &mut self.preview,
                    scroll_speed: self.cfg.scroll_speed,
                    difficulties: Vec::new(),
                    own: Some((map.version.clone(), stats.or_else(|| map.stats.clone()))),
                })
        });
        let download = crate::download::map_download(&self.downloads, map)
            .map(|done| (crate::download::download_text(done), done));
        multiplayer::draw_map_card(
            c,
            room,
            [x, y, w, multiplayer::EVENT_MAP_CARD_HEIGHT],
            multiplayer::MapCard::Event { notes },
            Some(map),
            download.as_ref(),
            shown,
        );
    }

    pub(crate) fn last_man_prepare(
        &mut self,
        round: u8,
        map: net::MapInfo,
        rules: RoundRules,
        next_map: Option<net::MapInfo>,
        twist: Option<Twist>,
    ) {
        let Some(event) = self.mp.as_mut().and_then(|room| room.last_man.as_mut()) else {
            return;
        };
        if event.snapshot.finished
            || rules.combo_step == 0
            || rules.lives == 0
            || round < event.snapshot.round
        {
            return;
        }
        event.prepare(round, map.clone(), rules.lives, next_map, &self.library);
        event.snapshot.twist = twist;
        self.prepare_room_map(map, Some((round, rules)));
    }

    pub(crate) fn last_man_start(&mut self, round: u8, at: f64) {
        let Some(room) = &self.mp else { return };
        let Some(wait) = self.scene.screen_mut::<MpWait>() else {
            return;
        };
        if wait.event_round() != Some(round) || wait.start.is_some() {
            return;
        }
        wait.start = Some(room.client.local_instant(at));
        // No fetch of the next round's chart here: unpacking it mid-round stutters the play, and
        // its "downloaded" notice gives the next chart away. The load window between rounds is
        // long enough to get it then.
        self.want_attention |= self.cfg.lobby_alerts && !self.focused;
    }

    pub(crate) fn last_man_stop(&mut self, round: u8) {
        use crate::screens::{last_man_results::Finale, spectate::Spectate};

        let chat_open = self.event_chat_open();
        let Some(room) = &mut self.mp else { return };
        let Some(event) = &mut room.last_man else {
            return;
        };
        let playing = event.playing == Some(round);
        if playing {
            event.playing = None;
            event.pending = None;
        }
        let in_play = self.scene.screen_is::<crate::MpPlay>();
        let spectate = self
            .scene
            .screen_mut::<Spectate>()
            .filter(|_| event.snapshot.round <= round);
        let watching = spectate.is_some();
        if chat_open && (watching || playing) {
            room.chat_input = None;
        }
        let frozen = if playing && in_play {
            self.play.take()
        } else {
            if let Some(watch) = spectate.filter(|watch| !watch.view.games.is_empty()) {
                // The watch plays out the round's last seconds, then shows these results.
                watch.view.finale = Some(round);
                watch.view.ended.get_or_insert(render::frame_now());
                return;
            }
            None
        };
        if let Some(frozen) = frozen {
            self.stop_audio();
            self.clear_pending_play();
            self.scene = Finale::scene(round, Some(frozen));
        } else if watching || (playing && self.scene.screen_is::<MpWait>()) {
            self.stop_audio();
            self.clear_pending_play();
            self.scene = Lobby::scene();
        }
    }

    pub(crate) fn last_man_state(&mut self, snapshot: Snapshot) {
        let Some(room) = &mut self.mp else { return };
        let Some(event) = &mut room.last_man else {
            return;
        };
        if snapshot.round < event.snapshot.round || (event.snapshot.finished && !snapshot.finished)
        {
            return;
        }
        let finishing = snapshot.finished && !event.snapshot.finished;
        let final_round = snapshot.round;
        event.load_pending = snapshot.load_left_ms.map(Duration::from_millis);
        if event.load_pending.is_none() {
            event.load_until = None;
        }
        let was_ghost = event.ghost(room.client.id);
        let me = snapshot
            .players
            .iter()
            .find(|p| Some(p.id) == room.client.id);
        if me.is_some_and(|p| p.done) {
            event.pending = None;
        }
        let stop = event.playing.filter(|&round| {
            snapshot.finished
                || snapshot.round > round
                || me.is_some_and(|p| p.eliminated.is_some())
        });
        event.observe_knockouts(&snapshot, render::frame_now());
        event.snapshot = snapshot;
        if !was_ghost && event.ghost(room.client.id) {
            event.ghost_since = Some(Instant::now());
        } else if event.snapshot.finished {
            event.ghost_since = None;
        }
        if let Some(round) = stop {
            self.last_man_stop(round);
        } else if finishing {
            self.last_man_stop(final_round);
        }
        if finishing
            && self.scene.screen().is_some_and(|screen| screen.in_room())
            && !self
                .scene
                .screen_is::<crate::screens::last_man_results::Finale>()
        {
            self.stop_audio();
            self.scene = crate::screens::last_man_results::Finale::scene(final_round, None);
        }
    }

    pub(crate) fn last_man_hit(
        &mut self,
        round: u8,
        from: u32,
        target: u32,
        amount: u16,
        sequence: u32,
    ) {
        let Some(room) = &mut self.mp else { return };
        let Some(event) = &mut room.last_man else {
            return;
        };
        if event.playing != Some(round) && event.snapshot.round != round {
            return;
        }
        let incoming = room.client.id == Some(target);
        if incoming {
            if sequence <= event.sequence {
                return;
            }
            event.sequence = sequence;
            if event.playing == Some(round) {
                if let Some(game) = self
                    .play
                    .as_deref_mut()
                    .filter(|game| game.event_health().is_some())
                {
                    game.take_event_hit(fraction(amount));
                    if let Some(health) = game.event_health() {
                        event.observe_lives(health.lives);
                    }
                } else if self.scene.screen_is::<MpWait>() {
                    event.loading_hits.push(amount);
                }
            }
        }
        let at = render::frame_now();
        if !incoming && room.client.id != Some(from) {
            event.record_row_hit(at, from, target);
            return;
        }
        if !event.strikes.insert((round, target, sequence)) {
            return;
        }
        if incoming {
            event.received_strikes += 1;
        }
        event.hit = Some(HitCue {
            at,
            other: if incoming { from } else { target },
            incoming,
            amount,
        });
        event.record_row_hit(at, from, target);
    }

    pub(crate) fn last_man_strike(&mut self, target: u32) {
        let Some(room) = self.mp.as_mut().filter(|_| self.last_man_ghosts) else {
            return;
        };
        let (me, live) = (room.client.id, round_live(room));
        let Some(event) = &room.last_man else { return };
        if event.can_strike(me, live)
            && event
                .snapshot
                .players
                .iter()
                .any(|p| p.id == target && p.eliminated.is_none())
        {
            let round = event.snapshot.round;
            room.client
                .send(net::ClientMsg::LastManStrike { round, target });
        }
    }

    pub(crate) fn last_man_cheer(&mut self, target: u32, now: Instant) {
        let Some(room) = &mut self.mp else { return };
        let Some(event) = &room.last_man else { return };
        if can_cheer(room, event, self.last_man_cheers)
            && event
                .placement(Some(target))
                .is_some_and(|(_, player)| is_alive(player))
            && event
                .last_cheer_sent
                .is_none_or(|last| now.saturating_duration_since(last) >= CHEER_COOLDOWN)
        {
            room.client.send(net::ClientMsg::LastManCheer { target });
            room.last_man.as_mut().unwrap().last_cheer_sent = Some(now);
        }
    }

    pub(crate) fn last_man_received_cheer(&mut self, from: String, target: u32) {
        let Some(room) = &mut self.mp else { return };
        let Some(event) = &mut room.last_man else {
            return;
        };
        if event.snapshot.finished {
            return;
        }
        let at = render::frame_now();
        let sender = if room.client.id == Some(target)
            && event
                .last_cheer_name
                .is_none_or(|last| at.saturating_duration_since(last) >= CHEER_NAME_INTERVAL)
        {
            let name: String = from
                .chars()
                .filter(|&ch| net::drawable_char(ch))
                .take(24)
                .collect();
            event.last_cheer_name = Some(at);
            Some(name)
        } else {
            None
        };
        event.cheers.retain(|_, cheers| {
            cheers.retain(|cheer| at.saturating_duration_since(cheer.at) < CHEER_TIME);
            !cheers.is_empty()
        });
        let cheers = event.cheers.entry(target).or_default();
        if cheers.len() == 32 {
            cheers.pop_front();
        }
        cheers.push_back(Cheer { at, sender });
    }

    pub(crate) fn last_man_vote(&mut self, choice: usize) {
        let Some(room) = self.mp.as_mut().filter(|_| self.last_man_ghosts) else {
            return;
        };
        let me = room.client.id;
        let Some(event) = &mut room.last_man else {
            return;
        };
        if let Some(&twist) = event.snapshot.twists.get(choice)
            && event.ghost(me)
        {
            let round = event.snapshot.round;
            event.voted = Some((round, twist));
            room.client
                .send(net::ClientMsg::LastManVote { round, twist });
        }
    }

    pub(crate) fn featured_last_man(&self) -> Option<Featured> {
        let clock = self.event_clock.unwrap_or_else(crate::discord::unix_now);
        if let Some(room) = self.mp_menu.rooms.iter().find(|room| room.last_man) {
            return Some(if room.in_match {
                Featured::Watching(room.id)
            } else {
                Featured::Open {
                    room: room.id,
                    players: Some(room.players),
                }
            });
        }
        let schedule = countdown(clock)?;
        if let Some(room) = self.open_last_man_lobby(clock) {
            return Some(Featured::Open {
                room,
                players: None,
            });
        }
        Some(Featured::Scheduled(schedule))
    }

    /// An open Last Man lobby the game has seen at `clock` (unix seconds): one in the lobby list
    /// that hasn't started, or the server's lobby-open note from the last `LOBBY_OPEN_FOR`.
    pub(crate) fn open_last_man_lobby(&self, clock: u64) -> Option<u32> {
        let listed = self
            .mp_menu
            .rooms
            .iter()
            .find(|r| r.last_man && !r.in_match)
            .map(|r| r.id);
        listed.or_else(|| {
            self.last_man_open
                .filter(|&(_, at)| clock.saturating_sub(at) < LOBBY_OPEN_FOR)
                .map(|(room, _)| room)
        })
    }

    /// Joins `room` again without leaving the screen the player is on. A drop soon after a
    /// rejoin got in keeps the first drop's deadline: a lobby that takes the join and closes the
    /// link again is not joined forever.
    pub(crate) fn rejoin_last_man(&mut self, room: u32) {
        let again = self
            .last_man_rejoin
            .as_ref()
            .filter(|rejoin| rejoin.room == room && rejoin.joined_at.is_some())
            .map(|rejoin| rejoin.until);
        self.last_man_rejoin = Some(Rejoin {
            room,
            until: again.flatten(),
            next: None,
            joined_at: None,
        });
        if again.is_none() && self.connect_last_man(room, false) {
            self.mp_status = tr!("rejoining The Last Man...").into();
        }
    }

    pub(crate) fn retry_last_man_rejoin(&mut self, now: Instant) {
        let Some(rejoin) = &mut self.last_man_rejoin else {
            return;
        };
        if let Some(joined_at) = rejoin.joined_at {
            if now >= joined_at + REJOIN_FOR {
                self.last_man_rejoin = None;
            }
            return;
        }
        if self.mp.is_some() || now >= *rejoin.until.get_or_insert(now + REJOIN_FOR) {
            self.last_man_rejoin = None;
            return;
        }
        if self.mp_connecting.is_some() {
            return;
        }
        let next = *rejoin.next.get_or_insert(now + REJOIN_RETRY);
        if now >= next {
            let room = rejoin.room;
            rejoin.next = None;
            if self.connect_last_man(room, false) {
                self.mp_status = tr!("rejoining The Last Man...").into();
            }
        }
    }

    /// Joins The Last Man lobby `room` from wherever the player is (the lobby-open note).
    pub(crate) fn join_last_man(&mut self, room: u32) {
        self.join_last_man_with_watch(room, false);
    }

    pub(crate) fn join_last_man_with_watch(&mut self, room: u32, watch: bool) {
        let token = self.cfg.online_token.clone();
        if self.mp.is_some() || self.mp_connecting.is_some() || token.is_empty() {
            if self.mp.as_ref().is_some_and(|s| s.last_man.is_none()) {
                self.toast(tr!("leave this lobby first to join The Last Man").into());
            }
            self.open_multiplayer();
            return;
        }
        self.connect_last_man(room, watch);
        self.mp_status = tr!("joining The Last Man...").into();
        self.open_multiplayer();
    }

    pub(crate) fn watch_last_man_when_ready(&mut self) {
        if !self.scene.screen_is::<Lobby>() {
            return;
        }
        let Some(room) = &mut self.mp else { return };
        if room.have_map
            && room
                .last_man
                .as_ref()
                .is_some_and(|event| event.watch_when_ready && can_watch(room, event))
        {
            room.last_man.as_mut().unwrap().watch_when_ready = false;
            room.client.send(net::ClientMsg::Spectate(true));
        }
    }

    fn connect_last_man(&mut self, room: u32, watch: bool) -> bool {
        let token = self.cfg.online_token.clone();
        if self.mp.is_some() || self.mp_connecting.is_some() || token.is_empty() {
            return false;
        }
        let server = self.cfg.online_server.clone();
        let account = self.mp_menu.account.clone().unwrap_or_default();
        self.mp_connecting = Some(multiplayer::start_online_with_watch(
            server,
            join_request(token, room),
            account,
            None,
            watch,
        ));
        true
    }
}

/// The sidebar header's callout: who hit whom, and the damage, which keeps its place at the
/// right however long the name.
fn draw_hit_cue(c: &mut Canvas, snapshot: &Snapshot, hit: &HitCue, [x, y, w]: [f32; 3]) {
    let name = snapshot
        .players
        .iter()
        .find(|p| p.id == hit.other)
        .map_or("player", |p| p.name.as_str());
    let percent = fraction(hit.amount) * 100.0;
    let text = if hit.incoming {
        tr!("Hit by {name}"; name)
    } else {
        tr!("Hit {name}"; name)
    };
    let ink = if hit.incoming { RED } else { OPEN_COLOUR };
    let amount = format!("-{percent:.0}%");
    let amount_w = Canvas::text_width(7.0, &amount);
    c.text_right(x + w, y, 7.0, rgba(ink, 0.98), &amount);
    c.text(
        x,
        y,
        7.0,
        rgba(ink, 0.98),
        &Canvas::fit(7.0, (w - amount_w - 6.0).max(16.0), &text),
    );
}

pub(crate) fn draw_life_loss_pulse(c: &mut Canvas, alpha: f32) {
    if alpha > 0.0 {
        c.rect(0.0, 0.0, c.width, c.height, rgba(0xff3055, alpha));
    }
}

/// The callout for a life just lost, in place of the header while `LIFE_LOST_TIME` lasts.
fn draw_life_lost(c: &mut Canvas, lives: u8, [x, y, w]: [f32; 3]) {
    let text = if lives == 0 {
        tr!("Last life lost: you're out").to_string()
    } else {
        tr!("Life lost: {lives} left"; lives)
    };
    c.text(x, y, 7.0, rgba(RED, 1.0), &Canvas::fit(7.0, w, &text));
}

fn alive_count(snapshot: &Snapshot) -> (usize, usize) {
    let total = snapshot.players.len();
    let alive = snapshot.players.iter().filter(|p| is_alive(p)).count();
    (alive, total)
}

fn is_alive(player: &Standing) -> bool {
    player.eliminated.is_none() && player.lives > 0
}

/// The round's table, as the server ranks it for strikes: fewest points lost first, ties on
/// the lower id.
pub(crate) fn alive_in_table(players: &[Standing]) -> Vec<&Standing> {
    let mut alive: Vec<_> = players.iter().filter(|p| is_alive(p)).collect();
    alive.sort_unstable_by_key(|p| (p.lost, p.id));
    alive
}

pub(crate) fn draw_knockout(c: &mut Canvas, [x, y, w, h]: [f32; 4], id: u32, t: f32) {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let fade = (1.0 - t).min(0.2) / 0.2;
    let flash = (1.0 - t / 0.25).max(0.0);
    let height = 1.5 + (h - 1.5) * (1.0 - (t / 0.34).min(1.0)).powi(3);
    let width = 2.0 + (w - 2.0) * (1.0 - ((t - 0.34) / 0.48).clamp(0.0, 1.0)).powi(2);
    c.round_rect(
        [cx - width / 2.0, cy - height / 2.0],
        [width, height],
        height.min(4.0) / 2.0,
        rgba(0xffe4ef, fade * (0.72 + 0.28 * flash)),
        rgba(RED, fade),
        0.8,
    );
    if flash > 0.0 {
        let frame = (t * 55.0) as u32;
        for line in 0..6 {
            let noise = id
                .wrapping_add(frame * 17 + line)
                .wrapping_mul(2_654_435_761);
            let x_offset = (noise >> 24) as f32 / 255.0;
            let y_offset = ((noise >> 16) & 255) as f32 / 255.0;
            c.rect(
                x + w * 0.75 * x_offset,
                y + (h - 1.0) * y_offset,
                w * 0.25,
                1.0,
                rgba(if line % 2 == 0 { RED } else { 0x88efff }, flash * 0.7),
            );
        }
    }
    let label = tr!("OUT");
    let size = (h * 0.55).clamp(7.0, 20.0);
    let label_w = Canvas::text_width(size, label) + 10.0;
    c.round_rect(
        [cx - label_w / 2.0, cy - (size + 4.0) / 2.0],
        [label_w, size + 4.0],
        2.0,
        rgba(0x231019, 0.94 * fade),
        rgba(RED, fade),
        1.0,
    );
    c.text_centered(cx, cy - size / 2.0, size, rgba(RED, fade), label);
}

/// At the top of the standings, the server falls back to striking down.
fn strike_target(players: &[&Standing], from: u32) -> Option<u32> {
    let index = players.iter().position(|p| p.id == from)?;
    players[..index]
        .iter()
        .rev()
        .chain(&players[index + 1..])
        .find(|p| !p.shielded)
        .map(|p| p.id)
}

fn play_neighborhood(
    alive: &[&Standing],
    local_id: Option<u32>,
    nearby: [Option<u32>; 3],
) -> Vec<u32> {
    let own = alive
        .iter()
        .position(|p| Some(p.id) == local_id)
        .unwrap_or(0);
    let mut indices: Vec<_> = (0..alive.len()).collect();
    indices.sort_by_key(|&index| {
        let id = Some(alive[index].id);
        (id != local_id && !nearby.contains(&id), index.abs_diff(own))
    });
    indices.truncate(PLAY_ROWS);
    indices.sort_unstable();
    indices.iter().map(|&index| alive[index].id).collect()
}

/// Compact, translucent in-game event overlay anchored to `Part::Scoreboard` (`[12, 276]`) so it
/// never crowds the playfield or obscures notes.
pub(crate) fn draw_play(
    c: &mut Canvas,
    event: &mut Session,
    local_id: Option<u32>,
    local_health: Option<(u16, u8)>,
    now: Instant,
) {
    let snapshot = &event.snapshot;
    let (alive, total) = alive_count(snapshot);
    let (x, y) = (12.0, 276.0);
    let width = 168.0;

    if event.overlay == PlayOverlay::Minimal {
        let height = 22.0;
        c.round_rect(
            [x, y],
            [width, height],
            style::radius::CONTROL,
            rgba(style::PANEL_COLD, 0.56),
            rgba(style::tone::EDGE, 0.42),
            1.0,
        );
        if let Some(lives) = event.life_lost(now, local_health) {
            draw_life_lost(c, lives, [x + 7.0, y + 7.0, width - 14.0]);
        } else if let Some(hit) = event.cue(now) {
            draw_hit_cue(c, snapshot, hit, [x + 7.0, y + 7.0, width - 14.0]);
        } else {
            let left = format!(
                "R{}/{}  ·  {alive}/{total}",
                snapshot.round, snapshot.rounds
            );
            c.text(x + 7.0, y + 7.0, 7.0, rgba(0xf1f1fa, 0.9), &left);
            if let Some(twist) = snapshot.twist {
                let (_, col, _) = twist_meta(twist);
                c.text_right(
                    x + width - 7.0,
                    y + 7.0,
                    6.5,
                    rgba(col, 0.95),
                    twist_name(twist),
                );
            }
        }
        return;
    }

    let ranked = alive_in_table(&snapshot.players);
    let target = local_id.and_then(|id| strike_target(&ranked, id));
    let attacker = local_id.and_then(|id| {
        let own = ranked.iter().position(|p| p.id == id)?;
        ranked[own + 1..]
            .iter()
            .chain(ranked[..own].iter().rev())
            .find(|p| strike_target(&ranked, p.id) == Some(id))
            .map(|p| p.id)
    });
    let visible = play_neighborhood(
        &ranked,
        local_id,
        [target, attacker, event.cue(now).map(|hit| hit.other)],
    );
    let mut knockouts: Vec<_> = event.knockouts(now).collect();
    knockouts.sort_unstable_by_key(|&(id, _, _)| id);
    let knocked_out: Vec<_> = knockouts.iter().map(|&(id, _, _)| id).collect();
    Session::move_play_rows(&mut event.play_rows, c.dt_ms, &visible, &knocked_out);
    let row_count = event
        .play_rows
        .values()
        .map(|slot| slot + 1.0)
        .fold(visible.len() as f32, f32::max);
    let out = total - alive;
    let row_h = 17.0;
    let header_h = 20.0;
    let minimap_h = if alive > visible.len() { 12.0 } else { 0.0 };
    let out_h = if out > 0 { 13.0 } else { 0.0 };
    let cut_note = cut_note(snapshot, &ranked, local_id);
    let note_h = if cut_note.is_some() { 12.0 } else { 0.0 };
    let rows_bottom = y + header_h + row_count * row_h;
    let height = rows_bottom - y + minimap_h + note_h + out_h + 3.0;

    c.round_rect(
        [x, y],
        [width, height],
        style::radius::PANEL,
        rgba(style::PANEL_COLD, 0.56),
        rgba(style::tone::EDGE, 0.38),
        1.0,
    );

    // Header: round + alive count + twist badge (or active hit callout).
    if let Some(lives) = event.life_lost(now, local_health) {
        draw_life_lost(c, lives, [x + 7.0, y + 6.0, width - 14.0]);
    } else if let Some(hit) = event.cue(now) {
        draw_hit_cue(c, snapshot, hit, [x + 7.0, y + 6.0, width - 14.0]);
    } else {
        let (round_str, round_ink) = if snapshot.duel {
            (tr!("FINAL DUEL").to_string(), RED)
        } else {
            (
                format!("R{}/{}", snapshot.round, snapshot.rounds),
                OPEN_COLOUR,
            )
        };
        c.text(x + 7.0, y + 6.0, 7.0, rgba(round_ink, 0.92), &round_str);
        let alive_str = format!("{alive}/{total}");
        let rx = x + 12.0 + Canvas::text_width(7.0, &round_str);
        c.text(rx, y + 6.0, 6.5, rgba(GREEN, 0.85), &alive_str);
        if let Some(twist) = snapshot.twist {
            let (icon, col, _) = twist_meta(twist);
            let name = twist_name(twist);
            let nw = Canvas::text_width(6.0, name);
            style::icon(c, icon, [x + width - nw - 14.0, y + 9.5], 8.0, col, 0.9);
            c.text_right(x + width - 7.0, y + 6.5, 6.0, rgba(col, 0.95), name);
        }
    }
    c.rect(
        x + 6.0,
        y + header_h - 1.0,
        width - 12.0,
        1.0,
        rgba(style::tone::EDGE, 0.35),
    );

    for (id, _, progress) in knockouts {
        if let Some(slot) = event.play_rows.get(&id) {
            let ry = y + header_h + 2.0 + slot * row_h;
            let exit = (progress * KNOCKOUT_DURATION.as_millis() as f32 + c.dt_ms.max(1.0)) / 250.0;
            if exit < 1.0
                && let Some(row) = snapshot.players.iter().find(|row| row.id == id)
            {
                let start = c.shapes.len();
                draw_play_row(
                    c,
                    event,
                    row,
                    [x + 5.0 + exit * width, ry, width - 10.0, row_h - 2.0],
                    false,
                    ("", OPEN_COLOUR),
                    None,
                    None,
                );
                c.clip_since(start, x + 5.0, ry, width - 10.0, row_h - 2.0);
            }
            draw_knockout(c, [x + 5.0, ry, width - 10.0, row_h - 2.0], id, progress);
        }
    }
    for row in ranked.iter().copied() {
        let Some(slot) = event.play_rows.get(&row.id) else {
            continue;
        };
        let ry = y + header_h + 2.0 + slot * row_h;
        let own = Some(row.id) == local_id;
        let marker = match (target == Some(row.id), attacker == Some(row.id)) {
            (true, true) => (tr!("Trade strikes"), OPEN_COLOUR),
            (true, false) => (tr!("You strike"), OPEN_COLOUR),
            (false, true) => (tr!("Strikes you"), OPEN_COLOUR),
            _ if row.danger => (tr!("Cut zone"), RED),
            _ => ("", OPEN_COLOUR),
        };
        draw_play_row(
            c,
            event,
            row,
            [x + 5.0, ry, width - 10.0, row_h - 2.0],
            own,
            marker,
            local_health.filter(|_| own),
            event.row_hit(row.id, now),
        );
        if !own {
            let start = c.shapes.len();
            event.draw_cheers(c, row.id, [x + width - 4.0, ry + 9.0], 42.0, now);
            c.clip_since(start, x, y + header_h, width, rows_bottom - y - header_h);
        }
    }

    if minimap_h > 0.0 {
        draw_minimap_strip(
            c,
            event,
            ranked.iter().copied(),
            local_id,
            [x + 6.0, rows_bottom + 3.0, width - 12.0, 8.0],
        );
    }
    if let Some((note, ink)) = cut_note {
        c.text(
            x + 8.0,
            rows_bottom + minimap_h + 3.0,
            6.5,
            rgba(ink, 0.95),
            &Canvas::fit(6.5, width - 16.0, &note),
        );
    }
    if out > 0 {
        let gy = rows_bottom + minimap_h + note_h + 4.0;
        let icons = out.min(3);
        for i in 0..icons {
            style::icon(
                c,
                &ICON_GHOST,
                [x + 11.0 + i as f32 * 9.0, gy + 3.5],
                7.5,
                GHOST,
                0.85,
            );
        }
        c.text(
            x + 9.0 + icons as f32 * 9.0,
            gy,
            7.0,
            rgba(GHOST, 0.95),
            &tr!("{out} out"; out),
        );
    }
}

/// Where the local player stands against the cut: places above it, or in it.
fn cut_note(
    snapshot: &Snapshot,
    table: &[&Standing],
    local_id: Option<u32>,
) -> Option<(String, u32)> {
    if snapshot.duel {
        return None;
    }
    if !snapshot.cut {
        return Some((tr!("No cut this round").into(), style::ink::SECONDARY));
    }
    let first = table.iter().position(|p| p.danger)?;
    match local_id.and_then(|id| table.iter().position(|p| p.id == id)) {
        Some(own) if table[own].danger => Some((tr!("You're in the cut zone").into(), RED)),
        Some(own) if own < first => {
            let places = table[own + 1..first].iter().filter(|p| !p.danger).count() + 1;
            Some((tr!("{places} above the cut"; places).to_string(), GREEN))
        }
        _ => {
            let zone = table.iter().filter(|p| p.danger).count();
            Some((tr!("{zone} in the cut zone"; zone).to_string(), RED))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_play_row(
    c: &mut Canvas,
    event: &Session,
    row: &Standing,
    rect: [f32; 4],
    own: bool,
    (marker, marker_ink): (&str, u32),
    local_health: Option<(u16, u8)>,
    hit: Option<(&RowHit, f32)>,
) {
    let [x, y, width, height] = rect;
    let (hp, lives) = local_health.unwrap_or((row.hp, row.lives));
    let hit_ink = hit.map_or(RED, |(hit, _)| if hit.incoming { RED } else { OPEN_COLOUR });
    if own {
        c.round_rect(
            [x, y],
            [width, height],
            3.0,
            rgba(LOCAL_NAME, 0.11),
            rgba(0, 0.0),
            0.0,
        );
        c.rect(x, y + 2.0, 2.0, height - 4.0, rgba(LOCAL_NAME, 0.9));
    }
    if row.danger {
        c.round_rect(
            [x, y],
            [width, height],
            3.0,
            rgba(RED, 0.12),
            rgba(RED, 0.55),
            0.75,
        );
    }
    if let Some((_, fade)) = hit {
        c.round_rect(
            [x, y],
            [width, height],
            3.0,
            rgba(hit_ink, 0.18 * fade),
            rgba(hit_ink, 0.65 * fade),
            0.75,
        );
    }

    let mut name_x = x + 5.0;
    if row.shielded {
        style::icon(
            c,
            &ICON_SHIELD,
            [name_x + 4.5, y + 5.0],
            8.5,
            LOCAL_NAME,
            1.0,
        );
        name_x += 10.0;
    }
    if row.curse.is_some_and(|round| Some(round) == event.playing) {
        style::icon(c, &ICON_GHOST, [name_x + 4.0, y + 5.0], 7.5, GHOST, 0.95);
        name_x += 9.0;
    }
    let label = if own {
        format!("> {}", row.name)
    } else {
        row.name.clone()
    };
    let size = 6.5;
    let heart = 5.0;
    let hearts_w = f32::from(lives.clamp(3, 5)) * (heart + 1.5);
    let right = x + width - 4.0;
    draw_hearts(c, right - hearts_w + 1.5, y + 2.0, lives, heart, 1.5);
    let name_right = right - hearts_w - 3.0;
    c.text(
        name_x,
        y + 1.5,
        size,
        rgba(if own { LOCAL_NAME } else { style::ink::PRIMARY }, 0.95),
        &Canvas::fit(size, (name_right - name_x - 5.0).max(0.0), &label),
    );
    let marker_width = if marker.is_empty() {
        0.0
    } else {
        c.text_right(right, y + 9.0, 5.5, rgba(marker_ink, 0.95), marker);
        Canvas::text_width(5.5, marker) + 4.0
    };
    draw_row_bar(
        c,
        event,
        row.id,
        hp,
        [x, y + 1.0, width - marker_width, height + 1.0],
        hit.is_some_and(|(hit, _)| hit.incoming),
    );
}

fn draw_minimap_strip<'a>(
    c: &mut Canvas,
    event: &Session,
    players: impl ExactSizeIterator<Item = &'a Standing>,
    local_id: Option<u32>,
    [x, y, w, h]: [f32; 4],
) {
    let count = players.len().min(48);
    if count == 0 {
        return;
    }
    let gap = 1.5;
    let bar_w = ((w - gap * (count.saturating_sub(1)) as f32) / count as f32).clamp(1.5, 8.0);
    let used_w = bar_w * count as f32 + gap * (count.saturating_sub(1)) as f32;
    let start_x = x + (w - used_w) / 2.0;
    for (i, p) in players.take(count).enumerate() {
        let bx = start_x + i as f32 * (bar_w + gap);
        let own = Some(p.id) == local_id;
        let out = p.eliminated.is_some() || p.lives == 0;
        c.rect(bx, y, bar_w, h, rgba(0x232638, 0.65));
        if out {
            c.rect(bx, y + h - 1.5, bar_w, 1.5, rgba(GHOST, 0.45));
        } else {
            let (cur, _) = event.smoothed_hp(p.id, p.hp);
            let fill_h = (h * cur.clamp(0.08, 1.0)).max(1.5);
            let col = if own {
                LOCAL_NAME
            } else if p.danger {
                RED
            } else if cur < 0.25 {
                AMBER
            } else {
                GREEN
            };
            c.rect(
                bx,
                y + h - fill_h,
                bar_w,
                fill_h,
                rgba(col, if own { 1.0 } else { 0.8 }),
            );
        }
    }
}

#[derive(Default)]
pub(crate) struct WaitingVisuals {
    spectrum: crate::player::Spectrum,
    since: Option<Instant>,
    elapsed: f32,
}

impl WaitingVisuals {
    pub(crate) fn update(&mut self, state: &State, now: Instant, dt_ms: f32) {
        let since = *self.since.get_or_insert(now);
        let animate = render::animations();
        self.elapsed = if animate {
            now.saturating_duration_since(since).as_secs_f32()
        } else {
            0.0
        };
        let engine = state.audio.as_ref();
        let sounding = animate
            && !state.music_paused
            && state
                .preview
                .sounding(engine, now, &mut self.spectrum.samples);
        self.spectrum
            .update(dt_ms, sounding, engine.map_or(48_000, |a| a.rate));
    }

    fn draw_notes(&self, c: &mut Canvas) {
        const NOTES: u32 = 13;
        let start = c.shapes.len();
        let span = render::VIRTUAL_HEIGHT + 64.0;
        for i in 0..NOTES {
            let x = c.width * (i as f32 + 0.5) / NOTES as f32;
            let r = 9.0 + (i * 11 % 8) as f32 * 1.9;
            let speed = 11.0 + (i * 7 % 13) as f32;
            let offset = (i * 7 % NOTES) as f32 * span / NOTES as f32;
            let y = (offset + self.elapsed * speed).rem_euclid(span) - 32.0;
            crate::menu::draw_drum_note(c, i % 2 == 0, [x, y], r, 0.13);
        }
        c.clip_since(start, 0.0, 0.0, c.width, render::VIRTUAL_HEIGHT);
    }

    fn draw_spectrum(&self, c: &mut Canvas, [x, y]: [f32; 2]) {
        let bass = self.spectrum.bands()[..3].iter().sum::<f32>() / 3.0;
        let radius = 19.0 + 2.6 * bass + 0.8 * (self.elapsed * 1.8).sin();
        let start = c.shapes.len();
        let scale = 0.31;
        self.spectrum.draw_rays(c, x, y, radius / scale, 0.82);
        c.transform_since(start, [x, y], scale, 0.0, 0.0);
        crate::player::draw_disc_sized(c, x, y, radius, self.elapsed * 0.72, false, 0.86);
    }
}

/// Round intro / waiting screen before a Last Man round begins.
pub(crate) struct WaitingCard<'a> {
    pub(crate) map_area: [f32; 3],
    /// The local player's rules for the round, from the room's prepare.
    pub(crate) rules: Option<&'a RoundRules>,
    pub(crate) remaining: Option<Duration>,
    pub(crate) loaded: bool,
    /// How the round's map download goes, while it isn't here yet.
    pub(crate) download: Option<String>,
    pub(crate) now: Instant,
}

/// The countdown ticks its last seconds: the server's ten-second lead, not the bit more a
/// clock offset adds to it.
pub(crate) const TICKED_SECONDS: u32 = 10;

pub(crate) fn round_seconds(remaining: Duration) -> u32 {
    remaining.as_secs_f64().ceil() as u32
}

pub(crate) fn draw_waiting(
    c: &mut Canvas,
    room: &multiplayer::Session,
    event: &Session,
    visual: Option<&WaitingVisuals>,
    card: WaitingCard<'_>,
) {
    let WaitingCard {
        map_area: [card_x, map_y, card_w],
        rules,
        remaining,
        loaded,
        download,
        now,
    } = card;
    let snapshot = &event.snapshot;
    let (alive, total) = alive_count(snapshot);
    let hints = waiting_hints(snapshot, room.client.id, event.playing, rules);
    let card_h = (164.0 + 15.0 * hints.len() as f32).max(200.0);
    let card_y = map_y + multiplayer::EVENT_MAP_CARD_HEIGHT + 10.0;
    let center = card_x + card_w / 2.0;

    if let Some(visual) = visual {
        visual.draw_notes(c);
    }
    style::panel(c, card_x, card_y, card_w, card_h);

    let px = card_x + 14.0;
    let py = card_y + 14.0;
    let round_num = event.playing.unwrap_or(snapshot.round).max(1);
    let round_label = if snapshot.rounds > 0 {
        let rounds = snapshot.rounds;
        tr!("ROUND {round_num}/{rounds}"; round_num, rounds)
    } else {
        tr!("ROUND {round_num}"; round_num)
    };
    let next_x = px + draw_status_pill(c, px, py, &round_label, OPEN_COLOUR, None) + 6.0;
    if snapshot.duel {
        draw_status_pill(c, next_x, py, tr!("FINAL DUEL"), RED, None);
    }

    if total > 0 {
        let alive_label = tr!("{alive}/{total} ALIVE"; alive, total);
        let aw = Canvas::text_width(6.5, &alive_label) + 12.0;
        draw_status_pill(
            c,
            card_x + card_w - 14.0 - aw,
            py,
            &alive_label,
            GREEN,
            None,
        );
    }

    style::rule(c, card_x + 14.0, card_y + 38.0, card_w - 28.0);

    let disc_y = card_y + 83.0;
    if let Some(visual) = visual {
        visual.draw_spectrum(c, [center, disc_y]);
    }

    // Countdown or loading status.
    let (big, size, col, split) = match remaining {
        Some(remaining) => {
            let secs = round_seconds(remaining);
            let frac = remaining.as_secs_f64().fract() as f32;
            let pop = if render::animations() {
                (1.0 - frac).powi(3) * 3.0
            } else {
                0.0
            };
            (format!("{secs}"), 32.0 + pop * 2.0, OPEN_COLOUR, pop * 1.2)
        }
        None if loaded => (
            tr!("waiting for players...").into(),
            12.0,
            style::ink::PRIMARY,
            0.0,
        ),
        None => (
            download.unwrap_or_else(|| tr!("loading the map...").into()),
            12.0,
            style::ink::SECONDARY,
            0.0,
        ),
    };
    let text_w = Canvas::text_width(size, &big);
    style::glitch_text(
        c,
        center - text_w / 2.0,
        if remaining.is_some() {
            disc_y - size / 2.0
        } else {
            card_y + 127.0
        },
        size,
        col,
        &big,
        split,
    );
    if remaining.is_none()
        && let Some(left) = event.load_left(now)
    {
        c.text_centered(
            center,
            card_y + 144.0,
            7.5,
            rgba(style::ink::CAPTION, 1.0),
            &load_time_text(left),
        );
    }

    style::rule(c, card_x + 14.0, card_y + 154.0, card_w - 28.0);
    for (index, hint) in hints.iter().enumerate() {
        let row_y = card_y + 159.0 + index as f32 * 15.0;
        let text_width = card_w - 53.0;
        let size = Canvas::fit_size(8.0, 6.5, text_width, &hint.text);
        style::icon(
            c,
            hint.icon,
            [card_x + 22.0, row_y + 7.5],
            11.0,
            hint.ink,
            0.96,
        );
        c.text(
            card_x + 35.0,
            row_y + (15.0 - size) / 2.0,
            size,
            rgba(style::ink::PRIMARY, 1.0),
            &Canvas::fit(size, text_width, &hint.text),
        );
    }

    // Compact lobby HP strip below the intro card.
    if !snapshot.players.is_empty() {
        let strip_w = card_w.min(340.0);
        let strip_x = center - strip_w / 2.0;
        let strip_y = card_y + card_h + 14.0;
        c.round_rect(
            [strip_x, strip_y],
            [strip_w, 26.0],
            style::radius::CONTROL,
            rgba(style::PANEL_COLD, 0.72),
            rgba(style::tone::EDGE, 0.5),
            1.0,
        );
        draw_minimap_strip(
            c,
            event,
            snapshot.players.iter(),
            room.client.id,
            [strip_x + 10.0, strip_y + 7.0, strip_w - 20.0, 12.0],
        );
    }
}

fn load_time_text(left: Duration) -> String {
    let seconds = left.as_secs();
    tr!("{seconds}s left to load the map"; seconds)
}

struct RoundHint {
    icon: &'static Icon,
    ink: u32,
    text: String,
}

impl RoundHint {
    fn new(icon: &'static Icon, ink: u32, text: impl Into<String>) -> Self {
        Self {
            icon,
            ink,
            text: text.into(),
        }
    }
}

fn waiting_hints(
    snapshot: &Snapshot,
    me: Option<u32>,
    playing: Option<u8>,
    rules: Option<&RoundRules>,
) -> Vec<RoundHint> {
    let survival = if snapshot.duel {
        tr!("One life · No HP recovery")
    } else {
        tr!("Run out of HP and you lose a life")
    };
    let step = rules.map_or(100, |rules| rules.combo_step);
    let mut hints = vec![
        RoundHint::new(&ICON_HEART, RED, survival),
        RoundHint::new(
            &ICON_TARGET,
            OPEN_COLOUR,
            tr!("Strike the player above every {step} combo"; step),
        ),
    ];
    if snapshot.cut && !snapshot.duel {
        hints.push(RoundHint::new(
            &ICON_CRUMBLE,
            RED,
            tr!("Cut · Bottom players lose a life"),
        ));
    }
    if let Some(twist) = snapshot.twist {
        let (icon, ink, hint) = twist_meta(twist);
        let name = twist_name(twist);
        let hint = if twist == Twist::Precision {
            tr!("stricter timing")
        } else {
            hint
        };
        hints.push(RoundHint::new(
            icon,
            ink,
            tr!("{name} · {hint}"; name, hint),
        ));
    }
    if let Some(rules) = rules.filter(|rules| rules.grace_ms > 0) {
        let seconds = format!("{:.3}", f64::from(rules.grace_ms) / 1000.0);
        let seconds = seconds.trim_end_matches('0').trim_end_matches('.');
        hints.push(RoundHint::new(
            &ICON_SHIELD,
            LOCAL_NAME,
            tr!("After losing a life · {seconds}s safe"; seconds),
        ));
    }
    hints.extend(round_note(snapshot, me, playing));
    hints
}

fn round_note(snapshot: &Snapshot, me: Option<u32>, playing: Option<u8>) -> Option<RoundHint> {
    let player = snapshot
        .players
        .iter()
        .find(|p| Some(p.id) == me && is_alive(p))?;
    let round = playing.unwrap_or(snapshot.round);
    if player.cut.and_then(|cut| cut.checked_add(1)) == Some(round) {
        return Some(RoundHint::new(
            &ICON_CRUMBLE,
            RED,
            tr!("Last cut cost you a life"),
        ));
    }
    let cursed = player.curse == Some(round);
    let most = snapshot
        .players
        .iter()
        .filter(|p| is_alive(p))
        .map(|p| p.lives)
        .max()?;
    let behind = most.saturating_sub(player.lives);
    match (cursed, behind) {
        (true, 0) => Some(RoundHint::new(
            &ICON_GHOST,
            GHOST,
            tr!("Ghost curse · Misses hurt more"),
        )),
        (true, _) => Some(RoundHint::new(
            &ICON_GHOST,
            GHOST,
            tr!("Curse raises miss damage · Catch-up lowers it"),
        )),
        (false, 0) => None,
        (false, behind) => Some(RoundHint::new(
            &ICON_SHIELD,
            GREEN,
            tr!("{behind} lives behind · Misses hurt less"; behind),
        )),
    }
}

/// Whether the local player can spectate the round currently in progress.
pub(crate) fn can_watch(room: &multiplayer::Session, event: &Session) -> bool {
    round_live(room)
        && !event.snapshot.finished
        && (event.ghost(room.client.id) || room.me().is_some_and(|p| p.spectator))
}

pub(crate) fn can_cheer(room: &multiplayer::Session, event: &Session, enabled: bool) -> bool {
    enabled
        && room.client.id.is_some()
        && event.snapshot.started
        && event.stopped_round != Some(event.snapshot.round)
        && can_watch(room, event)
        && event
            .placement(room.client.id)
            .is_none_or(|(_, player)| !is_alive(player))
}

pub(crate) fn draw_cheer_button(c: &mut Canvas, target: u32, [x, y, w, h]: [f32; 4]) {
    let hover = c.hovered(x, y, w, h);
    c.round_rect(
        [x, y],
        [w, h],
        3.0,
        rgba(if hover { 0x63364c } else { 0x3a2436 }, 0.96),
        rgba(CHEER_INK, if hover { 0.95 } else { 0.45 }),
        0.75,
    );
    draw_heart(
        c,
        [x + w / 2.0, y + h / 2.0],
        h.min(10.0) - 2.0,
        CHEER_INK,
        1.0,
    );
    c.hit(x, y, w, h, Hit::LastManCheer(target));
}

pub(crate) fn draw_spectate_standing(
    c: &mut Canvas,
    player: &Standing,
    combo: u32,
    [x, y, width, height]: [f32; 4],
) {
    let size = (height - 7.0).clamp(5.5, 8.0);
    let combo = format!("{combo}x");
    let combo_width = Canvas::text_width(size, &combo);
    let hearts_width = f32::from(player.lives.clamp(3, 5)) * 6.5;
    let shield_width = if player.shielded { 9.0 } else { 0.0 };
    let right = x + width - 4.0;
    if player.danger {
        c.round_rect(
            [x, y],
            [width, height],
            3.0,
            rgba(RED, 0.14),
            rgba(RED, 0.6),
            0.75,
        );
    }
    if player.shielded {
        style::icon(
            c,
            &ICON_SHIELD,
            [x + 7.0, y + 2.0 + size / 2.0],
            8.0,
            LOCAL_NAME,
            1.0,
        );
    }
    c.text(
        x + 4.0 + shield_width,
        y + 2.0,
        size,
        rgba(style::ink::PRIMARY, 1.0),
        &Canvas::fit(
            size,
            (width - shield_width - hearts_width - combo_width - 16.0).max(0.0),
            &player.name,
        ),
    );
    c.text_right(
        right,
        y + 2.0,
        size,
        rgba(style::ink::SECONDARY, 1.0),
        &combo,
    );
    draw_hearts(
        c,
        right - combo_width - hearts_width - 3.0,
        y + 3.0,
        player.lives,
        4.5,
        2.0,
    );
    let hp = fraction(player.hp) as f32;
    c.rect(
        x + 4.0,
        y + height - 3.0,
        width - 8.0,
        2.0,
        rgba(0x2a2e42, 0.9),
    );
    c.rect(
        x + 4.0,
        y + height - 3.0,
        (width - 8.0) * hp,
        2.0,
        rgba(if hp < 0.25 { AMBER } else { GREEN }, 0.95),
    );
}

/// Compact ghost control bar drawn at the bottom of the `Spectate` screen during a Last Man round:
/// shows round/alive status, lets a ghost strike the currently watched player, and vote for the
/// next round's twist without leaving spectate.
pub(crate) fn draw_spectate_bar(
    c: &mut Canvas,
    room: &multiplayer::Session,
    event: &Session,
    watched_id: Option<u32>,
    ghosts: bool,
    now: Instant,
) {
    let snapshot = &event.snapshot;
    let me = room.client.id;
    let is_ghost = ghosts && event.ghost(me);
    let can_strike = is_ghost
        && event.can_strike(me, true)
        && watched_id.is_some_and(|id| {
            Some(id) != me
                && snapshot
                    .players
                    .iter()
                    .any(|p| p.id == id && p.eliminated.is_none())
        });
    let show_votes = is_ghost && !snapshot.twists.is_empty();

    let bar_w = (c.width - 32.0).min(620.0);
    let bar_h = 30.0;
    let x = (c.width - bar_w) / 2.0;
    let y = 432.0;

    c.round_rect(
        [x, y],
        [bar_w, bar_h],
        style::radius::PANEL,
        rgba(style::PANEL_COLD, 0.88),
        rgba(if is_ghost { GHOST } else { style::tone::EDGE }, 0.65),
        1.0,
    );

    let (alive, total) = alive_count(snapshot);
    let mut cx = x + 10.0;
    let py = y + 7.5;
    let round_str = format!("R{}/{}", snapshot.round, snapshot.rounds);
    cx += draw_status_pill(c, cx, py, &round_str, OPEN_COLOUR, None) + 5.0;
    let alive_str = format!("{alive}/{total}");
    cx += draw_status_pill(c, cx, py, &alive_str, GREEN, None) + 8.0;

    if let Some(hit) = event.cue(now) {
        draw_hit_cue(c, snapshot, hit, [cx, y + 11.5, 150.0]);
    } else if can_strike && let Some(target_id) = watched_id {
        let label = tr!("STRIKE  (S)");
        let bw = Canvas::text_width(7.0, label) + 26.0;
        let bh = 18.0;
        let by = y + 6.0;
        let hover = c.hovered(cx, by, bw, bh);
        c.round_rect(
            [cx, by],
            [bw, bh],
            style::radius::CONTROL,
            rgba(if hover { 0x452460 } else { 0x2f1c45 }, 0.96),
            rgba(GHOST, if hover { 1.0 } else { 0.85 }),
            1.25,
        );
        style::icon(c, &ICON_TARGET, [cx + 10.0, by + bh / 2.0], 9.0, GHOST, 1.0);
        c.text(
            cx + 18.0,
            by + 5.5,
            7.0,
            rgba(style::ink::PRIMARY, 1.0),
            label,
        );
        c.hit(cx, by, bw, bh, Hit::LastManStrike(target_id));
    } else if is_ghost {
        c.text(cx, y + 11.5, 6.5, rgba(GHOST, 0.8), tr!("Ghost mode"));
    }

    if show_votes {
        let round = snapshot.round;
        let mut rx = x + bar_w - 8.0;
        for (index, &twist) in snapshot.twists.iter().enumerate().rev() {
            let chosen = event.voted == Some((round, twist));
            let (_, col, _) = twist_meta(twist);
            let name = twist_name(twist);
            let tw = Canvas::text_width(6.5, name) + 14.0;
            let th = 18.0;
            let tx = rx - tw;
            let ty = y + 6.0;
            let hover = c.hovered(tx, ty, tw, th);
            c.round_rect(
                [tx, ty],
                [tw, th],
                style::radius::CONTROL,
                rgba(
                    if chosen {
                        0x2a2140
                    } else if hover {
                        style::tone::CONTROL_HOVER
                    } else {
                        style::tone::CONTROL
                    },
                    0.95,
                ),
                rgba(if chosen { col } else { style::tone::EDGE }, 0.9),
                if chosen { 1.25 } else { 1.0 },
            );
            c.text_centered(
                tx + tw / 2.0,
                ty + 5.5,
                6.5,
                rgba(if chosen { style::ink::PRIMARY } else { col }, 1.0),
                name,
            );
            c.hit(tx, ty, tw, th, Hit::LastManVote(index));
            rx = tx - 5.0;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_lobby(
    c: &mut Canvas,
    room: &multiplayer::Session,
    event: &Session,
    staff: bool,
    downloading: bool,
    ghosts: bool,
    cheers: bool,
    now: Instant,
) {
    let w = c.width - crate::social::TAB_ROOM;
    let sidebar = (w * 0.33).clamp(112.0, 252.0);
    let board_w = w - sidebar - 36.0;
    let me = room.client.id;
    let ghost = ghosts && event.ghost(me);
    let strike = ghost && event.can_strike(me, round_live(room));
    let cheer = can_cheer(room, event, cheers);
    let show_vote = ghost && !event.snapshot.twists.is_empty();
    let hint = ghost.then(|| {
        if strike {
            tr!("You're a ghost: click a player to strike them once this round")
        } else {
            tr!("You're a ghost: you strike once in each round")
        }
    });

    let top = 46.0
        + if event.lobby_map(room).is_some() {
            multiplayer::EVENT_MAP_CARD_HEIGHT + 8.0
        } else {
            0.0
        };
    let total_h = 382.0 - top;
    let vote_h = if show_vote { 48.0 } else { 0.0 };
    let board_h = if show_vote {
        total_h - vote_h - 6.0
    } else {
        total_h
    };

    let maps: Vec<u32> = room
        .players
        .iter()
        .filter(|p| p.has_map)
        .map(|p| p.id)
        .collect();
    draw_board(
        c,
        event,
        [12.0, top, board_w, board_h],
        me,
        None,
        Ghost {
            hint,
            strike,
            cheer,
        },
        (!event.snapshot.started).then_some(maps.as_slice()),
        now,
    );

    if show_vote {
        draw_vote(c, event, [12.0, top + board_h + 6.0, board_w, vote_h]);
    }

    multiplayer::draw_room_chat(c, room, [24.0 + board_w, top, sidebar, total_h]);
    if cheer {
        c.text(
            14.0,
            393.0,
            7.0,
            rgba(CHEER_INK, 1.0),
            tr!("Click a heart to cheer"),
        );
    }

    let leave = (tr!("Leave  (Esc)"), Hit::Key(crate::KeyCode::Escape), false);
    let btn_y = 420.0;
    let alive = event
        .snapshot
        .players
        .iter()
        .any(|p| Some(p.id) == me && p.eliminated.is_none());
    let load_left = event.load_left(now).filter(|_| alive && !room.have_map);
    if let Some(left) = load_left {
        c.text_centered(
            w / 2.0,
            btn_y - 12.0,
            7.0,
            rgba(AMBER, 0.95),
            &load_time_text(left),
        );
    }
    let mut buttons = Vec::new();
    if event.snapshot.finished {
        buttons.push((
            tr!("View results  (Enter)"),
            Hit::Key(crate::KeyCode::Enter),
            true,
        ));
    } else if (room.is_host() || staff) && !room.in_match && !event.snapshot.started {
        buttons.push((
            tr!("Start event  (Enter)"),
            Hit::Key(crate::KeyCode::Enter),
            true,
        ));
    } else if can_watch(room, event) && room.have_map {
        buttons.push((tr!("Watch live  (W)"), Hit::Key(crate::KeyCode::KeyW), true));
    }
    if let Some((_, None)) = event.lobby_map(room)
        && !downloading
    {
        let label = if load_left.is_some() {
            tr!("Retry download  (D)")
        } else {
            tr!("Download map  (D)")
        };
        buttons.push((label, Hit::Key(crate::KeyCode::KeyD), buttons.is_empty()));
    }
    buttons.push(leave);
    c.button_row(btn_y, &buttons);
}

#[derive(Default)]
struct Ghost {
    hint: Option<&'static str>,
    strike: bool,
    cheer: bool,
}

/// Dedicated ghost vote panel for the next round's twist.
fn draw_vote(c: &mut Canvas, event: &Session, [x, y, w, h]: [f32; 4]) {
    style::panel(c, x, y, w, h);
    let label = tr!("Next round's twist:");
    let count = event.snapshot.twists.len().max(1);
    let gap = 6.0;
    let card_width = |cards_x: f32| {
        let avail = (x + w - 10.0 - cards_x).max(60.0);
        ((avail - gap * (count - 1) as f32) / count as f32).clamp(48.0, 118.0)
    };
    let inline_x = x + 32.0 + Canvas::text_width(7.0, label);
    // Too narrow for the cards beside the label: the label goes above them, so the twists'
    // names keep their letters.
    let stacked = card_width(inline_x) < 76.0;
    let (cards_x, card_y, card_h) = if stacked {
        style::icon(c, &ICON_GHOST, [x + 14.0, y + 8.5], 8.0, GHOST, 0.95);
        c.text(x + 21.0, y + 5.5, 6.0, rgba(GHOST, 1.0), label);
        (x + 10.0, y + 15.0, h - 20.0)
    } else {
        style::icon(c, &ICON_GHOST, [x + 15.0, y + h / 2.0], 11.0, GHOST, 0.95);
        c.text(x + 25.0, y + (h - 7.0) / 2.0, 7.0, rgba(GHOST, 1.0), label);
        (inline_x, y + 6.0, h - 12.0)
    };
    let card_w = card_width(cards_x);
    let round = event.snapshot.round;

    for (index, &twist) in event.snapshot.twists.iter().enumerate() {
        let cx = cards_x + index as f32 * (card_w + gap);
        let chosen = event.voted == Some((round, twist));
        let hover = c.hovered(cx, card_y, card_w, card_h);
        let (icon, col, desc) = twist_meta(twist);

        let bg = if chosen {
            0x2a2140
        } else if hover {
            style::tone::CONTROL_HOVER
        } else {
            style::tone::CONTROL
        };
        let edge = if chosen {
            col
        } else if hover {
            style::tone::EDGE_HOVER
        } else {
            style::tone::EDGE
        };
        c.round_rect(
            [cx, card_y],
            [card_w, card_h],
            style::radius::CONTROL,
            rgba(bg, 0.96),
            rgba(edge, if chosen { 1.0 } else { 0.8 }),
            if chosen { 1.5 } else { 1.0 },
        );

        let show_icon = card_w >= 68.0;
        let tx = if show_icon {
            style::icon(c, icon, [cx + 12.0, card_y + card_h / 2.0], 10.0, col, 0.95);
            cx + 22.0
        } else {
            cx + 6.0
        };
        let max_tw = (cx + card_w - tx - 5.0).max(16.0);
        c.text(
            tx,
            card_y + 7.0,
            7.0,
            rgba(if chosen { style::ink::PRIMARY } else { col }, 1.0),
            &Canvas::fit(7.0, max_tw, twist_name(twist)),
        );
        if card_w >= 76.0 && card_h >= 26.0 {
            c.text(
                tx,
                card_y + 19.0,
                5.8,
                rgba(style::ink::CAPTION, 0.95),
                &Canvas::fit(5.8, max_tw, desc),
            );
        }
        if chosen {
            style::brackets_in(
                c,
                [cx - 1.0, card_y - 1.0, card_w + 2.0, card_h + 2.0],
                0.95,
                col,
            );
        }
        c.hit(cx, card_y, card_w, card_h, Hit::LastManVote(index));
    }
}

fn draw_status_pill(
    c: &mut Canvas,
    x: f32,
    y: f32,
    text: &str,
    col: u32,
    icon: Option<&'static Icon>,
) -> f32 {
    let size = 6.5;
    let icon_w = if icon.is_some() { 11.0 } else { 0.0 };
    let w = Canvas::text_width(size, text) + icon_w + 12.0;
    let h = 15.0;
    style::pill(c, x, y, w, h, col);
    if let Some(ic) = icon {
        style::icon(
            c,
            ic,
            [x + 8.5, y + h / 2.0],
            8.5,
            style::badge_ink(col),
            0.95,
        );
    }
    c.text(
        x + 6.0 + icon_w,
        y + (h - size) / 2.0,
        size,
        rgba(style::badge_ink(col), 1.0),
        text,
    );
    w
}

/// `maps`: before the start, the players whose game has the first map.
#[allow(clippy::too_many_arguments)]
fn draw_board(
    c: &mut Canvas,
    event: &Session,
    [x, y, width, height]: [f32; 4],
    local_id: Option<u32>,
    local_health: Option<(u16, u8)>,
    ghost: Ghost,
    maps: Option<&[u32]>,
    now: Instant,
) {
    let snapshot = &event.snapshot;
    style::panel(c, x, y, width, height);

    // Hero header.
    let title = if event.winners().len() > 1 {
        tr!("Shared win").to_string()
    } else if snapshot.finished {
        tr!("Final standings").to_string()
    } else {
        "The Last Man".to_string()
    };
    style::icon(
        c,
        &ICON_CROWN,
        [x + 17.0, y + 17.0],
        13.0,
        OPEN_COLOUR,
        0.95,
    );
    style::title(
        c,
        x + 28.0,
        y + 12.0,
        10.0,
        style::ink::PRIMARY,
        &Canvas::fit(10.0, (width - 140.0).max(80.0), &title),
    );

    // Right-aligned header pills.
    let mut rx = x + width - 10.0;
    let py = y + 9.5;
    if snapshot.started && !snapshot.finished {
        let (alive, total) = alive_count(snapshot);
        let ghosts_n = total.saturating_sub(alive);
        if let Some(twist) = snapshot.twist {
            let (icon, col, _) = twist_meta(twist);
            let pw = Canvas::text_width(6.5, twist_name(twist)) + 23.0;
            if rx - pw > x + 130.0 {
                rx -= pw;
                draw_status_pill(c, rx, py, twist_name(twist), col, Some(icon));
                rx -= 5.0;
            }
        }
        if ghosts_n > 0 {
            let gl = format!("{ghosts_n}");
            let pw = Canvas::text_width(6.5, &gl) + 23.0;
            if rx - pw > x + 120.0 {
                rx -= pw;
                draw_status_pill(c, rx, py, &gl, GHOST, Some(&ICON_GHOST));
                rx -= 5.0;
            }
        }
        let al = tr!("{alive} ALIVE"; alive);
        let pw = Canvas::text_width(6.5, &al) + 12.0;
        if rx - pw > x + 110.0 {
            rx -= pw;
            draw_status_pill(c, rx, py, &al, GREEN, None);
            rx -= 5.0;
        }
        let rl = format!("R{}/{}", snapshot.round, snapshot.rounds);
        let pw = Canvas::text_width(6.5, &rl) + 12.0;
        if rx - pw > x + 100.0 {
            rx -= pw;
            draw_status_pill(c, rx, py, &rl, OPEN_COLOUR, None);
        }
    } else if let Some(maps) = maps {
        let total = snapshot.players.len();
        let have = snapshot
            .players
            .iter()
            .filter(|p| maps.contains(&p.id))
            .count();
        let count_label = tr!("{have}/{total} have the map"; have, total);
        let pw = Canvas::text_width(6.5, &count_label) + 12.0;
        if rx - pw > x + 110.0 {
            draw_status_pill(c, rx - pw, py, &count_label, LOCAL_NAME, None);
        }
    }

    // Sub-header line (hit cue, schedule minimum, or ghost hint).
    let sub_y = y + 29.0;
    if let Some(hit) = event.cue(now) {
        draw_hit_cue(c, snapshot, hit, [x + 12.0, sub_y, width - 24.0]);
    } else if !snapshot.started {
        c.text(
            x + 12.0,
            sub_y,
            7.0,
            rgba(style::ink::SECONDARY, 0.9),
            &Canvas::fit(
                7.0,
                width - 24.0,
                if snapshot.players.len() > 1 {
                    tr!("Saturday 15:00 UTC")
                } else {
                    tr!("Saturday 15:00 UTC · alone: a solo run, no winner")
                },
            ),
        );
    } else if let Some(hint) = ghost.hint {
        c.text(
            x + 12.0,
            sub_y,
            7.0,
            rgba(GHOST, 1.0),
            &Canvas::fit(7.0, width - 24.0, hint),
        );
    }

    let mut content_y = y + 42.0;
    style::rule(c, x + 10.0, content_y - 3.0, width - 20.0);

    // Animated ghost transition banner right after local player is eliminated.
    if let Some(since) = event.ghost_since
        && render::animations()
        && !snapshot.finished
    {
        let elapsed = now.saturating_duration_since(since);
        if elapsed < GHOST_INTRO_TIME {
            let t = elapsed.as_secs_f32() / GHOST_INTRO_TIME.as_secs_f32();
            let enter = style::motion::out_quint((t / 0.12).min(1.0));
            let fade = if t > 0.8 {
                ((1.0 - t) / 0.2).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let bh = 22.0 * enter;
            let bx = x + 10.0;
            let bw = width - 20.0;
            c.round_rect(
                [bx, content_y],
                [bw, bh],
                style::radius::SMALL,
                rgba(0x281c3f, 0.92 * fade),
                rgba(GHOST, 0.85 * fade),
                1.0,
            );
            if t < 0.16 {
                style::glitch_bars(c, [bx, content_y, bw, bh], t / 0.16);
            }
            if enter > 0.5 {
                style::icon(
                    c,
                    &ICON_GHOST,
                    [bx + 12.0, content_y + bh / 2.0],
                    10.0,
                    GHOST,
                    fade,
                );
                c.text(
                    bx + 22.0,
                    content_y + (bh - 7.0) / 2.0,
                    7.0,
                    rgba(style::ink::PRIMARY, fade),
                    &Canvas::fit(
                        7.0,
                        bw - 30.0,
                        tr!("ELIMINATED  ·  You're now a ghost: strike & vote!"),
                    ),
                );
            }
            content_y += bh + 5.0;
        }
    }

    let avail_h = (y + height - content_y - 8.0).max(24.0);

    // Final standings podium for Top-3 + remaining rows below.
    if snapshot.finished && !snapshot.players.is_empty() && avail_h >= 120.0 {
        let podium_h = (avail_h * 0.42).clamp(78.0, 102.0);
        let roster = event.final_roster();
        let on_podium = draw_podium(
            c,
            &roster,
            event.winners(),
            local_id,
            [x + 10.0, content_y, width - 20.0, podium_h],
        );
        let rest = &roster[on_podium..];
        if !rest.is_empty() {
            let list_y = content_y + podium_h + 6.0;
            let list_h = (y + height - list_y - 8.0).max(20.0);
            draw_player_grid(
                c,
                event,
                rest.iter().copied(),
                on_podium,
                [x + 8.0, list_y, width - 16.0, list_h],
                local_id,
                local_health,
                Ghost::default(),
                None,
                true,
                now,
            );
        }
        return;
    }

    draw_player_grid(
        c,
        event,
        snapshot.players.iter(),
        0,
        [x + 8.0, content_y, width - 16.0, avail_h],
        local_id,
        local_health,
        ghost,
        maps,
        snapshot.finished,
        now,
    );
}

pub(crate) fn draw_podium(
    c: &mut Canvas,
    players: &[&Standing],
    winners: &[u32],
    local_id: Option<u32>,
    [x, y, w, h]: [f32; 4],
) -> usize {
    let winner_count = players
        .iter()
        .take_while(|p| winners.contains(&p.id))
        .count();
    if winner_count > 3 {
        let columns = winner_count.div_ceil((h / 14.0).max(1.0) as usize);
        let rows = winner_count.div_ceil(columns);
        let width = w / columns as f32;
        let height = (h / rows as f32).min(22.0);
        for (i, p) in players[..winner_count].iter().enumerate() {
            let left = x + (i / rows) as f32 * width;
            let top = y + (i % rows) as f32 * height;
            style::panel(c, left + 2.0, top, width - 4.0, height - 2.0);
            draw_crown(c, [left + 11.0, top + (height - 2.0) / 2.0], 10.0);
            let own = local_id == Some(p.id);
            let marker = if own { "> " } else { "" };
            let label = format!("{marker}1. {}", p.name);
            c.text(
                left + 20.0,
                top + (height - 9.0) / 2.0,
                7.0,
                rgba(if own { LOCAL_NAME } else { OPEN_COLOUR }, 1.0),
                &Canvas::fit(7.0, width - 26.0, &label),
            );
        }
        return winner_count;
    }

    // Visual order: 2nd (left), 1st (center, taller), 3rd (right).
    let slots = [
        (1, 12.0, SILVER),
        (
            0,
            0.0,
            if winners.is_empty() {
                SILVER
            } else {
                OPEN_COLOUR
            },
        ),
        (2, 18.0, BRONZE),
    ];
    let present: Vec<_> = slots
        .into_iter()
        .filter(|(idx, _, _)| *idx < players.len())
        .collect();
    let count = present.len();
    if count == 0 {
        return 0;
    }
    let gap = 8.0;
    let card_w = ((w - gap * (count - 1) as f32) / count as f32).max(60.0);

    for (slot_i, (rank_idx, top_drop, col)) in present.into_iter().enumerate() {
        let row = players[rank_idx];
        let own = Some(row.id) == local_id;
        let winner = winners.contains(&row.id);
        let top_drop = if winner { 0.0 } else { top_drop };
        let col = if winner { OPEN_COLOUR } else { col };
        let cx = x + slot_i as f32 * (card_w + gap);
        let cy = y + top_drop;
        let ch = (h - top_drop).max(48.0);
        let rank = if winner { 1 } else { rank_idx + 1 };

        let fill = if winner {
            0x241f18
        } else if own {
            0x192332
        } else {
            style::tone::CONTROL
        };
        c.round_rect(
            [cx, cy],
            [card_w, ch],
            style::radius::CONTROL,
            rgba(fill, 0.96),
            rgba(
                if own { LOCAL_NAME } else { col },
                if winner { 0.95 } else { 0.65 },
            ),
            if winner || own { 1.5 } else { 1.0 },
        );

        // Top color bar.
        c.round_rect(
            [cx + 6.0, cy + 1.0],
            [card_w - 12.0, 2.5],
            1.25,
            rgba(col, 0.9),
            rgba(0, 0.0),
            0.0,
        );

        if winner {
            draw_crown(c, [cx + card_w / 2.0, cy + 15.0], 13.0);
        }

        let name_y = cy + if winner { 26.0 } else { 11.0 };
        let marker = if own { "> " } else { "" };
        let label = if players.len() > 1 {
            format!("{marker}{rank}. {}", row.name)
        } else {
            row.name.clone()
        };
        c.text_centered(
            cx + card_w / 2.0,
            name_y,
            if winner { 8.5 } else { 7.5 },
            rgba(if own { LOCAL_NAME } else { style::ink::PRIMARY }, 1.0),
            &Canvas::fit(if winner { 8.5 } else { 7.5 }, card_w - 12.0, &label),
        );

        let stat = match row.eliminated {
            Some(r) => format!("R{r} OUT · {:.1}%", fraction(row.accuracy) * 100.0),
            None if ch >= 66.0 => format!(
                "{:.0}% HP · {:.1}%",
                fraction(row.hp) * 100.0,
                fraction(row.accuracy) * 100.0
            ),
            None => format!(
                "{}L · {:.0}% · {:.1}%",
                row.lives,
                fraction(row.hp) * 100.0,
                fraction(row.accuracy) * 100.0
            ),
        };
        c.text_centered(
            cx + card_w / 2.0,
            name_y + 15.0,
            6.5,
            rgba(
                if row.eliminated.is_some() {
                    style::ink::CAPTION
                } else {
                    col
                },
                0.95,
            ),
            &Canvas::fit(6.5, card_w - 8.0, &stat),
        );

        // Lives hearts row on podium card if alive.
        if row.eliminated.is_none() && ch >= 66.0 {
            draw_hearts(
                c,
                cx + card_w / 2.0 - 15.0,
                cy + ch - 14.0,
                row.lives,
                8.0,
                2.0,
            );
        }
    }
    count
}

#[allow(clippy::too_many_arguments)]
fn draw_player_grid<'a>(
    c: &mut Canvas,
    event: &Session,
    players: impl ExactSizeIterator<Item = &'a Standing>,
    rank_offset: usize,
    [x, y, width, height]: [f32; 4],
    local_id: Option<u32>,
    local_health: Option<(u16, u8)>,
    ghost: Ghost,
    maps: Option<&[u32]>,
    finished: bool,
    now: Instant,
) {
    let rows = players.len().min(50);
    if rows == 0 {
        return;
    }
    let rows_per_column = (height / 14.0).floor().clamp(1.0, 13.0) as usize;
    let columns = rows.div_ceil(rows_per_column).max(1);
    let per_column = rows.div_ceil(columns).max(1);
    let col_gap = 6.0;
    let col_width = (width - col_gap * (columns - 1) as f32) / columns as f32;
    let row_height = ((height) / per_column as f32).min(24.0);
    let cue = event.cue(now);

    for (index, row) in players.take(rows).enumerate() {
        let col = index / per_column;
        let left = x + (col_width + col_gap) * col as f32;
        let top = y + row_height * (index % per_column) as f32;
        let rank = finished.then_some(rank_offset + index + 1);
        let own = Some(row.id) == local_id;
        let area = [left, top, col_width, (row_height - 2.0).max(12.0)];
        let can_strike_row = ghost.strike && !own && is_alive(row);
        let can_cheer_row = ghost.cheer && !own && is_alive(row);
        let row_width = if can_cheer_row {
            area[2] - 18.0
        } else {
            area[2]
        };
        draw_lobby_row(
            c,
            event,
            row,
            rank,
            [area[0], area[1], row_width, area[3]],
            own,
            local_health.filter(|_| own),
            cue,
            can_strike_row,
            maps.map(|maps| maps.contains(&row.id)),
            now,
        );
        if can_strike_row {
            c.hit(
                area[0],
                area[1],
                row_width,
                area[3],
                Hit::LastManStrike(row.id),
            );
        }
        if can_cheer_row {
            draw_cheer_button(c, row.id, [left + row_width + 2.0, top, 16.0, area[3]]);
        }
        if !finished {
            event.draw_cheers(c, row.id, [left + row_width - 4.0, top + 10.0], 42.0, now);
        }
    }
}

/// A row of the final standings: the rank, the name and stat columns that keep their place
/// row to row, as many as the column's width holds (lives or the round out, then HP, then
/// accuracy).
fn draw_standing_text(
    c: &mut Canvas,
    row: &Standing,
    rank: usize,
    [x, y, width, height]: [f32; 4],
    own: bool,
    (hp, lives): (u16, u8),
    out: bool,
) {
    let size = (height - 9.0).clamp(6.0, 7.5);
    let text_y = if out {
        y + (height - size) / 2.0
    } else {
        y + 2.5
    };
    let (ink, stat_ink) = if own {
        (LOCAL_NAME, LOCAL_NAME)
    } else if out {
        (0x7f849c, RED)
    } else {
        (0xf1f1fa, 0xc8d2e8)
    };
    let state = match row.eliminated {
        Some(round) => format!("R{round}"),
        None => format!("{lives}L"),
    };
    let health = if out {
        tr!("OUT").to_string()
    } else {
        format!("{:.0}%", fraction(hp) * 100.0)
    };
    let accuracy = format!("{:.1}%", fraction(row.accuracy) * 100.0);
    let gap = 6.0;
    let mut columns = vec![(state, Canvas::text_width(size, "R10"))];
    if width >= 150.0 {
        columns.push((health, Canvas::text_width(size, "100%")));
    }
    if width >= 215.0 {
        columns.push((accuracy, Canvas::text_width(size, "100.0%")));
    }
    let mut right = x + width - 5.0;
    for (text, column_w) in columns.iter().rev() {
        c.text_right(right, text_y, size, rgba(stat_ink, 0.95), text);
        right -= column_w + gap;
    }

    let rank_w = Canvas::text_width(size, "30.");
    let left = x + 6.0;
    let marker_w = if own {
        c.text(left, text_y, size, rgba(LOCAL_NAME, 1.0), ">");
        Canvas::text_width(size, "> ")
    } else {
        0.0
    };
    c.text_right(
        left + marker_w + rank_w,
        text_y,
        size,
        rgba(ink, 0.8),
        &format!("{rank}."),
    );
    let name_x = left + marker_w + rank_w + 4.0;
    c.text(
        name_x,
        text_y,
        size,
        rgba(ink, 1.0),
        &Canvas::fit(size, (right + gap - name_x - 4.0).max(12.0), &row.name),
    );
}

pub(crate) fn draw_heart(c: &mut Canvas, center: [f32; 2], size: f32, ink: u32, alpha: f32) {
    style::icon(c, &ICON_HEART, center, size, ink, alpha);
}

fn draw_hearts(c: &mut Canvas, x: f32, y: f32, lives: u8, size: f32, gap: f32) {
    let total = lives.clamp(3, 5);
    let step = size + gap;
    for i in 0..total {
        let alive = i < lives;
        let col = if alive {
            if lives == 1 { RED } else { OPEN_COLOUR }
        } else {
            0x36394e
        };
        draw_heart(
            c,
            [x + i as f32 * step + size / 2.0, y + size / 2.0],
            size,
            col,
            if alive { 0.95 } else { 0.55 },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_lobby_row(
    c: &mut Canvas,
    event: &Session,
    row: &Standing,
    rank: Option<usize>,
    [x, y, width, height]: [f32; 4],
    own: bool,
    local_health: Option<(u16, u8)>,
    cue: Option<&HitCue>,
    strikeable: bool,
    has_map: Option<bool>,
    now: Instant,
) {
    let (hp, lives) = local_health.unwrap_or((row.hp, row.lives));
    let out = row.eliminated.is_some() || lives == 0;
    let flash = cue.is_some_and(|hit| {
        if hit.incoming {
            own
        } else {
            hit.other == row.id
        }
    });
    let hover = strikeable && c.hovered(x, y, width, height);

    let shake = if flash && render::animations() {
        cue.map_or(0.0, |hit| {
            let t = now.saturating_duration_since(hit.at).as_secs_f32();
            (t * 48.0).sin() * 2.0 * (1.0 - t / HIT_TIME.as_secs_f32()).max(0.0)
        })
    } else {
        0.0
    };
    let rx = x + shake;

    // Row card background.
    let bg = if flash {
        rgba(RED, 0.22)
    } else if hover {
        rgba(GHOST, 0.22)
    } else if own {
        rgba(LOCAL_NAME, 0.12)
    } else if out {
        rgba(0x131520, 0.55)
    } else {
        rgba(style::tone::CONTROL, 0.62)
    };
    let edge = if hover {
        rgba(GHOST, 0.95)
    } else if row.danger && !out {
        rgba(RED, 0.7)
    } else if strikeable {
        rgba(GHOST, 0.42)
    } else if own {
        rgba(LOCAL_NAME, 0.45)
    } else {
        rgba(0, 0.0)
    };
    c.round_rect(
        [rx, y],
        [width, height],
        4.0,
        bg,
        edge,
        if hover { 1.25 } else { 0.75 },
    );

    if own {
        c.rect(rx + 1.0, y + 3.0, 2.5, height - 6.0, rgba(LOCAL_NAME, 0.95));
    }
    if hover {
        style::brackets_in(
            c,
            [rx - 1.0, y - 1.0, width + 2.0, height + 2.0],
            0.95,
            GHOST,
        );
    }

    if let Some(rank) = rank {
        draw_standing_text(c, row, rank, [rx, y, width, height], own, (hp, lives), out);
        if !out {
            draw_row_bar(c, event, row.id, hp, [rx, y, width, height], flash);
        }
        return;
    }
    let marker = if own { "> " } else { "" };
    let label = format!("{marker}{}", row.name);
    let name_ink = if own {
        LOCAL_NAME
    } else if out {
        0x7f849c
    } else {
        0xf1f1fa
    };

    let size = (height - 9.0).clamp(5.5, 7.8);
    let mut name_x = rx + 6.0;
    if out {
        style::icon(
            c,
            &ICON_GHOST,
            [rx + 10.0, y + height / 2.0],
            8.5,
            GHOST,
            0.75,
        );
        name_x = rx + 18.0;
    } else if hover {
        style::icon(
            c,
            &ICON_TARGET,
            [rx + 10.0, y + size / 2.0 + 2.5],
            8.5,
            GHOST,
            1.0,
        );
        name_x = rx + 18.0;
    }

    let detail = match row.eliminated {
        Some(round) => tr!("R{round} OUT"; round),
        None if out => tr!("OUT").to_string(),
        None if hover => tr!("STRIKE").to_string(),
        None => match has_map {
            Some(true) => tr!("MAP").to_string(),
            Some(false) => "--".to_string(),
            None => format!("{:.0}%", fraction(hp) * 100.0),
        },
    };

    let show_hearts = !out && !hover && has_map.is_none() && width >= 120.0;
    let hearts_w = if show_hearts { 28.0 } else { 0.0 };
    let detail_w = Canvas::text_width(size, &detail).min(width * 0.55);

    let text_y = if out {
        y + (height - size) / 2.0
    } else {
        y + 2.5
    };
    c.text(
        name_x,
        text_y,
        size,
        rgba(name_ink, 1.0),
        &Canvas::fit(
            size,
            (width - (name_x - rx) - detail_w - hearts_w - 10.0).max(16.0),
            &label,
        ),
    );
    if show_hearts {
        draw_hearts(
            c,
            rx + width - detail_w - hearts_w - 6.0,
            text_y,
            lives,
            6.5,
            2.0,
        );
    }
    c.text_right(
        rx + width - 5.0,
        text_y,
        size,
        rgba(
            if hover {
                GHOST
            } else if out || flash {
                RED
            } else {
                match has_map {
                    Some(true) => GREEN,
                    Some(false) => style::ink::CAPTION,
                    None => 0xc8d2e8,
                }
            },
            1.0,
        ),
        &Canvas::fit(size, detail_w + 0.1, &detail),
    );

    // Before the start every bar would be full: the map is what is worth showing.
    if !out && has_map.is_none() {
        draw_row_bar(c, event, row.id, hp, [rx, y, width, height], flash);
    }
}

fn draw_row_bar(
    c: &mut Canvas,
    event: &Session,
    id: u32,
    hp: u16,
    [rx, y, width, height]: [f32; 4],
    flash: bool,
) {
    let bar_y = y + height - 5.0;
    let bar_h = 3.0;
    let bar_w = width - 10.0;
    c.round_rect(
        [rx + 5.0, bar_y],
        [bar_w, bar_h],
        1.5,
        rgba(0x2a2e42, 0.9),
        rgba(0, 0.0),
        0.0,
    );
    let (cur, trail) = event.smoothed_hp(id, hp);
    if trail > cur + 0.005 {
        c.round_rect(
            [rx + 5.0, bar_y],
            [bar_w * trail.clamp(0.0, 1.0), bar_h],
            1.5,
            rgba(RED, 0.8),
            rgba(0, 0.0),
            0.0,
        );
    }
    let bar_col = if flash {
        RED
    } else if cur < 0.25 {
        AMBER
    } else {
        GREEN
    };
    if cur > 0.0 {
        c.round_rect(
            [rx + 5.0, bar_y],
            [bar_w * cur.clamp(0.0, 1.0), bar_h],
            1.5,
            rgba(bar_col, 1.0),
            rgba(0, 0.0),
            0.0,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knockout_timing_ends_at_nine_tenths_and_obeys_animations() {
        let at = Instant::now();
        assert_eq!(knockout_progress(at, at, true), Some(0.0));
        assert_eq!(
            knockout_progress(at, at + KNOCKOUT_DURATION / 2, true),
            Some(0.5)
        );
        assert_eq!(knockout_progress(at, at + KNOCKOUT_DURATION, true), None);
        assert_eq!(knockout_progress(at, at, false), None);
    }

    /// Saturday 2026-12-12 15:00:00 UTC.
    const START: u64 = 1_797_087_600;

    #[test]
    fn the_countdown_runs_the_day_before_saturday_15_utc_and_ends_45_minutes_in() {
        assert_eq!(countdown(START - 86_401), None);
        assert_eq!(countdown(START - 86_400), Some(Countdown::Starts(86_400)));
        assert_eq!(countdown(START - 8_040), Some(Countdown::Starts(8_040)));
        assert_eq!(countdown(START), Some(Countdown::Live));
        assert_eq!(countdown(START + 10 * 60 - 1), Some(Countdown::Live));
        assert_eq!(countdown(START + 10 * 60), Some(Countdown::InProgress));
        assert_eq!(countdown(START + 45 * 60 - 1), Some(Countdown::InProgress));
        assert_eq!(countdown(START + 45 * 60), None);
        assert_eq!(
            countdown(START + 7 * 86_400 - 60),
            Some(Countdown::Starts(60))
        );
    }

    #[test]
    fn the_countdown_reads_in_hours_and_minutes() {
        crate::lang::with(crate::lang::Lang::En, || {
            assert_eq!(
                countdown_text(Countdown::Starts(8_040)),
                "The Last Man in 2h 14m"
            );
            assert_eq!(countdown_text(Countdown::Starts(61)), "The Last Man in 2m");
        });
    }

    #[test]
    fn the_strike_target_is_the_nearest_above_in_the_table_past_the_shielded() {
        let mk = |id: u32, lost: u32, shielded: bool| Standing {
            cheers: 0,
            id,
            name: format!("P{id}"),
            hp: 9_000,
            lives: 3,
            accuracy: 9500,
            eliminated: None,
            done: false,
            struck: false,
            shielded,
            curse: None,
            lost,
            danger: false,
            cut: None,
        };
        // Listed out of table order, as a join order would put them.
        let players = vec![
            mk(1, 12, false),
            mk(2, 0, false),
            mk(3, 4, false),
            mk(4, 4, false),
            mk(5, 2, true),
        ];
        let table = alive_in_table(&players);
        // Tied with P3 on 4 lost: the lower id ranks higher, so P3 is above P4.
        assert_eq!(strike_target(&table, 4), Some(3));
        // P5 above P3 is shielded: the strike goes on to P2.
        assert_eq!(strike_target(&table, 3), Some(2));
        // The top player strikes down.
        assert_eq!(strike_target(&table, 2), Some(3));
    }

    #[test]
    fn overlay_cycles_compact_minimal_hidden_and_back() {
        let mut s = Session::default();
        assert_eq!(s.overlay_mode(), PlayOverlay::Compact);
        assert!(s.overlay_visible());
        s.cycle_overlay();
        assert_eq!(s.overlay_mode(), PlayOverlay::Minimal);
        assert!(s.overlay_visible());
        s.cycle_overlay();
        assert_eq!(s.overlay_mode(), PlayOverlay::Hidden);
        assert!(!s.overlay_visible());
        s.cycle_overlay();
        assert_eq!(s.overlay_mode(), PlayOverlay::Compact);
    }
}
