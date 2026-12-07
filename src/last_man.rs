use std::time::{Duration, Instant};

use taiko_proto::last_man::{
    FEATURE, FULL_HP, GHOSTS_FEATURE, Report, RoundRules, Snapshot, Standing, Twist,
};

use crate::hit::{Canvas, Hit};
use crate::screens::{lobby::Lobby, mp_wait::MpWait};
use crate::{Game, State, multiplayer, net, render::rgba};

const REPORT_INTERVAL: Duration = Duration::from_millis(220);
const HIT_TIME: Duration = Duration::from_millis(1100);
const RED: u32 = 0xff5575;
const GREEN: u32 = 0x6fe0a0;
const LOCAL_NAME: u32 = 0xa3e8ff;
const GHOST: u32 = 0xb59cff;
pub(crate) const OPEN_COLOUR: u32 = 0xffcf76;
/// Saturday 15:00 UTC, when the event starts every week, in seconds into a Unix week (which
/// starts on a Thursday).
const WEEKLY_START: u64 = 2 * 86_400 + 15 * 3_600;
const WEEK: u64 = 7 * 86_400;
/// How long before the start the main menu counts down, and how long after it says it's on.
const COUNTDOWN_LEAD: u64 = 86_400;
const LIVE_FOR: u64 = 45 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Countdown {
    /// Seconds to the start.
    Starts(u64),
    Live,
}

/// The main menu's countdown at `unix` seconds (UTC): none outside the day before the start
/// and the event's first 45 minutes.
pub(crate) fn countdown(unix: u64) -> Option<Countdown> {
    let since = (unix + WEEK - WEEKLY_START) % WEEK;
    if since < LIVE_FOR {
        return Some(Countdown::Live);
    }
    let left = WEEK - since;
    (left <= COUNTDOWN_LEAD).then_some(Countdown::Starts(left))
}

pub(crate) fn countdown_text(countdown: Countdown) -> String {
    match countdown {
        Countdown::Live => tr!("The Last Man is on: join it from Multiplayer").to_string(),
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

/// The countdown at the top of the main menu; a click opens Multiplayer.
pub(crate) fn draw_banner(c: &mut Canvas, countdown: Countdown) {
    let text = countdown_text(countdown);
    let size = 8.0;
    let width = Canvas::text_width(size, &text) + 24.0;
    let [x, y, height] = [(c.width - width) / 2.0, 24.0, 18.0];
    let hover = c.hovered(x, y, width, height);
    c.round_rect(
        [x, y],
        [width, height],
        5.0,
        rgba(0x2b1a17, if hover { 1.0 } else { 0.9 }),
        rgba(OPEN_COLOUR, if hover { 1.0 } else { 0.75 }),
        1.0,
    );
    c.text_centered(
        x + width / 2.0,
        y + (height - size) / 2.0,
        size,
        rgba(OPEN_COLOUR, 1.0),
        &text,
    );
    c.hit(x, y, width, height, Hit::LastManBanner);
}

pub(crate) fn create_request(token: String) -> crate::online::Request {
    crate::online::Request::CreateLastMan {
        token,
        feature: FEATURE.into(),
        features: vec![GHOSTS_FEATURE.into()],
    }
}

pub(crate) fn join_request(token: String, room: u32) -> crate::online::Request {
    crate::online::Request::JoinLastMan {
        token,
        room,
        feature: FEATURE.into(),
        features: vec![GHOSTS_FEATURE.into()],
    }
}

fn twist_name(twist: Twist) -> &'static str {
    match twist {
        Twist::Hidden => tr!("Hidden"),
        Twist::Sprint => tr!("Sprint"),
        Twist::Precision => tr!("Precision"),
    }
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
    last_sent: Option<Instant>,
    pending: Option<Report>,
    next_map: Option<net::MapInfo>,
    sequence: u32,
    loading_hits: Vec<u16>,
    hit: Option<HitCue>,
    /// Our ghost vote: its round and twist.
    voted: Option<(u8, Twist)>,
}

struct HitCue {
    at: Instant,
    other: u32,
    incoming: bool,
    amount: u16,
}

pub(crate) fn fraction(hp: u16) -> f64 {
    f64::from(hp.min(FULL_HP)) / f64::from(FULL_HP)
}

impl Session {
    fn prepare(&mut self, round: u8, next_map: Option<net::MapInfo>) {
        self.playing = Some(round);
        self.last_sent = None;
        self.pending = None;
        self.next_map = next_map;
        self.sequence = 0;
        self.loading_hits.clear();
        self.hit = None;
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

    fn cue(&self, now: Instant) -> Option<&HitCue> {
        self.hit
            .as_ref()
            .filter(|hit| now.saturating_duration_since(hit.at) < HIT_TIME)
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
}

impl State {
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
        if rules.combo_step == 0 || rules.lives == 0 || round < event.snapshot.round {
            return;
        }
        event.prepare(round, next_map);
        event.snapshot.twist = twist;
        self.prepare_room_map(map, Some((round, rules)));
    }

    pub(crate) fn last_man_start(&mut self, round: u8, at: f64) {
        if let Some(room) = &mut self.mp
            && let Some(wait) = self.scene.screen_mut::<MpWait>()
            && wait.event_round() == Some(round)
        {
            wait.start = Some(room.client.local_instant(at));
            if let Some(map) = room
                .last_man
                .as_mut()
                .and_then(|event| event.next_map.take())
                && map.set_id.is_some()
                && crate::library::find_map(&self.library, &map).is_none()
                && crate::download::map_download(&self.downloads, &map).is_none()
            {
                self.fetch_map(map);
            }
        }
    }

    pub(crate) fn last_man_stop(&mut self, round: u8) {
        let Some(event) = self.mp.as_mut().and_then(|room| room.last_man.as_mut()) else {
            return;
        };
        if event.playing != Some(round) {
            return;
        }
        event.playing = None;
        event.pending = None;
        event.next_map = None;
        if self.scene.screen_is::<MpWait>() || self.scene.screen_is::<crate::MpPlay>() {
            self.stop_audio();
            self.clear_pending_play();
            self.play = None;
            self.scene = Lobby::scene();
        }
    }

    pub(crate) fn last_man_state(&mut self, snapshot: Snapshot) {
        let Some(room) = &mut self.mp else { return };
        let Some(event) = &mut room.last_man else {
            return;
        };
        if snapshot.round < event.snapshot.round {
            return;
        }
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
        event.snapshot = snapshot;
        if let Some(round) = stop {
            self.last_man_stop(round);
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
                } else if self.scene.screen_is::<MpWait>() {
                    event.loading_hits.push(amount);
                }
            }
        } else if room.client.id != Some(from) {
            return;
        }
        event.hit = Some(HitCue {
            at: Instant::now(),
            other: if incoming { from } else { target },
            incoming,
            amount,
        });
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

    /// Joins The Last Man lobby `room` from wherever the player is (the lobby-open note).
    pub(crate) fn join_last_man(&mut self, room: u32) {
        let token = self.cfg.online_token.clone();
        if self.mp.is_some() || self.mp_connecting.is_some() || token.is_empty() {
            if self.mp.as_ref().is_some_and(|s| s.last_man.is_none()) {
                self.toast(tr!("leave this lobby first to join The Last Man").into());
            }
            self.open_multiplayer();
            return;
        }
        let server = self.cfg.online_server.clone();
        let account = self.mp_menu.account.clone().unwrap_or_default();
        self.mp_status = tr!("joining The Last Man...").into();
        self.mp_connecting = Some(multiplayer::start_online(
            server,
            join_request(token, room),
            account,
            None,
        ));
        self.open_multiplayer();
    }
}

pub(crate) fn draw_play(
    c: &mut Canvas,
    event: &Session,
    local_id: Option<u32>,
    local_health: Option<(u16, u8)>,
    now: Instant,
) {
    let columns = event.snapshot.players.len().clamp(1, 30).div_ceil(12);
    let width = (164.0 * columns as f32).min(c.width * 0.62);
    draw_board(
        c,
        event,
        [c.width - width - 12.0, 264.0, width, 150.0],
        local_id,
        local_health,
        Ghost::default(),
        now,
    );
}

pub(crate) fn draw_lobby(
    c: &mut Canvas,
    room: &multiplayer::Session,
    event: &Session,
    staff: bool,
    downloading: Option<(String, Option<f32>)>,
    ghosts: bool,
    now: Instant,
) {
    let w = c.width - crate::social::TAB_ROOM;
    let sidebar = (w * 0.34).clamp(106.0, 260.0);
    let board = w - sidebar - 38.0;
    let me = room.client.id;
    let ghost = ghosts && event.ghost(me);
    let strike = ghost && event.can_strike(me, round_live(room));
    let hint = ghost.then(|| {
        if strike {
            tr!("You're a ghost: click a player to strike them once this round")
        } else {
            tr!("You're a ghost: you strike once in each round")
        }
    });
    draw_board(
        c,
        event,
        [12.0, 55.0, board, 335.0],
        me,
        None,
        Ghost { hint, strike },
        now,
    );
    if ghost && !event.snapshot.twists.is_empty() {
        draw_vote(c, event, w);
    }
    multiplayer::draw_room_chat(c, room, [24.0 + board, 55.0, sidebar, 335.0]);
    let y = 402.0;
    if let Some((status, progress)) = downloading {
        c.text(
            16.0,
            y,
            7.0,
            rgba(0xbcbecf, 1.0),
            &Canvas::fit(7.0, w - 28.0, &status),
        );
        multiplayer::draw_fetch_bar(c, 16.0, y + 12.0, (w - 28.0).min(250.0), progress);
    } else if let Some(map) = &room.map
        && !event.snapshot.finished
    {
        let label = format!(
            "{} - {} [{}]  ·  {:.2}x",
            map.artist, map.title, map.version, map.rate
        );
        c.text(
            16.0,
            y,
            8.0,
            rgba(0xbcbecf, 1.0),
            &Canvas::fit(8.0, w - 28.0, &label),
        );
    }
    let leave = ("Leave  (Esc)", Hit::Key(crate::KeyCode::Escape), false);
    if (room.is_host() || staff) && !room.in_match && !event.snapshot.started {
        c.button_row(
            432.0,
            &[
                (
                    "Start event  (Enter)",
                    Hit::Key(crate::KeyCode::Enter),
                    true,
                ),
                leave,
            ],
        );
    } else {
        c.button_row(432.0, &[leave]);
    }
}

/// The ghost's line under the board's title, and whether alive rows take a strike.
#[derive(Default)]
struct Ghost {
    hint: Option<&'static str>,
    strike: bool,
}

/// The ghosts' vote for the next round's twist, above the lobby's buttons.
fn draw_vote(c: &mut Canvas, event: &Session, w: f32) {
    let y = 413.0;
    let label = tr!("Next round's twist:");
    c.text(16.0, y + 4.0, 7.0, rgba(GHOST, 1.0), label);
    let mut x = 24.0 + Canvas::text_width(7.0, label);
    let width = ((w - x - 16.0) / event.snapshot.twists.len() as f32 - 6.0).min(70.0);
    let round = event.snapshot.round;
    for (index, &twist) in event.snapshot.twists.iter().enumerate() {
        let chosen = event.voted == Some((round, twist));
        c.button(
            x,
            y,
            width,
            15.0,
            twist_name(twist),
            7.0,
            Hit::LastManVote(index),
            chosen,
        );
        x += width + 6.0;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_board(
    c: &mut Canvas,
    event: &Session,
    [x, y, width, height]: [f32; 4],
    local_id: Option<u32>,
    local_health: Option<(u16, u8)>,
    ghost: Ghost,
    now: Instant,
) {
    let snapshot = &event.snapshot;
    let title = if snapshot.finished {
        "Final standings".to_string()
    } else if snapshot.started {
        let round = format!("The Last Man  ·  {}/{}", snapshot.round, snapshot.rounds);
        match snapshot.twist {
            Some(twist) => format!("{round}  ·  {}", twist_name(twist)),
            None => round,
        }
    } else {
        "The Last Man".to_string()
    };
    c.round_rect(
        [x, y],
        [width, height],
        7.0,
        rgba(0x11131e, 0.94),
        rgba(0x59627a, 0.85),
        1.0,
    );
    c.text(
        x + 8.0,
        y + 8.0,
        8.0,
        rgba(0xf4f5fd, 1.0),
        &Canvas::fit(8.0, width - 16.0, &title),
    );
    if let Some(hit) = event.cue(now) {
        let name = snapshot
            .players
            .iter()
            .find(|p| p.id == hit.other)
            .map_or("player", |p| p.name.as_str());
        let percent = fraction(hit.amount) * 100.0;
        let text = if hit.incoming {
            format!("Hit by {name}  -{percent:.0}%")
        } else {
            format!("Hit {name}  -{percent:.0}%")
        };
        let ink = if hit.incoming { RED } else { 0xffcf76 };
        c.text_right(
            x + width - 8.0,
            y + 20.0,
            7.0,
            rgba(ink, 1.0),
            &Canvas::fit(7.0, width - 16.0, &text),
        );
    } else if !snapshot.started {
        c.text(
            x + 8.0,
            y + 20.0,
            7.0,
            rgba(0xa6abc4, 1.0),
            &Canvas::fit(
                7.0,
                width - 16.0,
                tr!("Saturday 15:00 UTC · 2 players minimum"),
            ),
        );
    } else if let Some(hint) = ghost.hint {
        c.text(
            x + 8.0,
            y + 20.0,
            7.0,
            rgba(GHOST, 1.0),
            &Canvas::fit(7.0, width - 16.0, hint),
        );
    }
    let rows = snapshot.players.len().min(30);
    let rows_per_column = if height < 200.0 { 12 } else { 15 };
    let columns = rows.div_ceil(rows_per_column).max(1);
    let per_column = rows.div_ceil(columns).max(1);
    let col_width = (width - 12.0) / columns as f32;
    let row_height = ((height - 32.0) / per_column as f32).min(21.0);
    for (index, row) in snapshot.players.iter().take(rows).enumerate() {
        let col = index / per_column;
        let left = x + 6.0 + col_width * col as f32;
        let top = y + 30.0 + row_height * (index % per_column) as f32;
        let rank = snapshot.finished.then_some(index + 1);
        let own = Some(row.id) == local_id;
        let area = [left, top, col_width - 3.0, row_height];
        draw_row(
            c,
            row,
            rank,
            area,
            own,
            local_health.filter(|_| own),
            event.cue(now),
        );
        if ghost.strike && !own && row.eliminated.is_none() {
            let [left, top, w, h] = area;
            let hover = c.hovered(left, top, w, h);
            c.round_rect(
                [left - 1.0, top - 1.0],
                [w + 2.0, h + 1.0],
                3.0,
                rgba(GHOST, if hover { 0.18 } else { 0.0 }),
                rgba(GHOST, if hover { 1.0 } else { 0.45 }),
                1.0,
            );
            c.hit(left, top, w, h, Hit::LastManStrike(row.id));
        }
    }
}

fn draw_row(
    c: &mut Canvas,
    row: &Standing,
    rank: Option<usize>,
    [x, y, width, height]: [f32; 4],
    own: bool,
    local_health: Option<(u16, u8)>,
    cue: Option<&HitCue>,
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
    let bar = if flash {
        RED
    } else if hp < FULL_HP / 4 {
        0xf5a95c
    } else {
        GREEN
    };
    let marker = if own { "> " } else { "" };
    let label = match rank {
        Some(rank) => format!("{marker}{rank}. {}", row.name),
        None => format!("{marker}{}", row.name),
    };
    let name_ink = if own {
        LOCAL_NAME
    } else if out {
        0x9da1b6
    } else {
        0xf1f1fa
    };
    let detail = match (rank, row.eliminated) {
        (Some(_), Some(round)) => format!("R{round} OUT  {:.1}%", fraction(row.accuracy) * 100.0),
        (Some(_), None) => format!(
            "{lives}L  {:.0}% HP  {:.1}%",
            fraction(hp) * 100.0,
            fraction(row.accuracy) * 100.0
        ),
        (_, _) if out => "OUT".into(),
        _ => format!("{lives}L  {:.0}%", fraction(hp) * 100.0),
    };
    let size = (height - 4.0).clamp(5.0, 8.0);
    let detail_width = Canvas::text_width(size, &detail).min(width * 0.57);
    c.text(
        x + 2.0,
        y,
        size,
        rgba(name_ink, 1.0),
        &Canvas::fit(size, width - detail_width - 8.0, &label),
    );
    c.text_right(
        x + width - 2.0,
        y,
        size,
        rgba(if out || flash { RED } else { 0xc8d2e8 }, 1.0),
        &Canvas::fit(size, detail_width + 0.1, &detail),
    );
    let bar_y = y + size + 1.5;
    let bar_h = (height - size - 2.5).clamp(1.0, 3.0);
    c.rect(x + 2.0, bar_y, width - 4.0, bar_h, rgba(0x35394e, 1.0));
    if !out {
        c.rect(
            x + 2.0,
            bar_y,
            (width - 4.0) * fraction(hp) as f32,
            bar_h,
            rgba(bar, 1.0),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saturday 2026-12-12 15:00:00 UTC.
    const START: u64 = 1_797_087_600;

    #[test]
    fn the_countdown_runs_the_day_before_saturday_15_utc_and_ends_45_minutes_in() {
        assert_eq!(countdown(START - 86_401), None);
        assert_eq!(countdown(START - 86_400), Some(Countdown::Starts(86_400)));
        assert_eq!(countdown(START - 8_040), Some(Countdown::Starts(8_040)));
        assert_eq!(countdown(START), Some(Countdown::Live));
        assert_eq!(countdown(START + 45 * 60 - 1), Some(Countdown::Live));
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
}
