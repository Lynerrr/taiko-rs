use std::time::{Duration, Instant};

use taiko_proto::last_man::{FULL_HP, Report, RoundRules, Snapshot, Standing};

use crate::hit::{Canvas, Hit};
use crate::screens::{lobby::Lobby, mp_wait::MpWait};
use crate::{Game, State, multiplayer, net, render::rgba};

const REPORT_INTERVAL: Duration = Duration::from_millis(220);
const HIT_TIME: Duration = Duration::from_millis(1100);
const RED: u32 = 0xff5575;
const GREEN: u32 = 0x6fe0a0;
const LOCAL_NAME: u32 = 0xa3e8ff;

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
}

struct HitCue {
    at: Instant,
    other: u32,
    incoming: bool,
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
    ) {
        let Some(event) = self.mp.as_mut().and_then(|room| room.last_man.as_mut()) else {
            return;
        };
        if rules.combo_step == 0 || rules.lives == 0 || round < event.snapshot.round {
            return;
        }
        event.prepare(round, next_map);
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
        });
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
        now,
    );
}

pub(crate) fn draw_lobby(
    c: &mut Canvas,
    room: &multiplayer::Session,
    event: &Session,
    staff: bool,
    downloading: Option<(String, Option<f32>)>,
    now: Instant,
) {
    let w = c.width - crate::social::TAB_ROOM;
    let sidebar = (w * 0.34).clamp(106.0, 260.0);
    let board = w - sidebar - 38.0;
    draw_board(
        c,
        event,
        [12.0, 55.0, board, 335.0],
        room.client.id,
        None,
        now,
    );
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

fn draw_board(
    c: &mut Canvas,
    event: &Session,
    [x, y, width, height]: [f32; 4],
    local_id: Option<u32>,
    local_health: Option<(u16, u8)>,
    now: Instant,
) {
    let snapshot = &event.snapshot;
    let title = if snapshot.finished {
        "Final standings".to_string()
    } else if snapshot.started {
        format!("The Last Man  ·  {}/{}", snapshot.round, snapshot.rounds)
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
        let text = if hit.incoming {
            format!("Hit by {name}")
        } else {
            format!("Hit {name}")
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
        draw_row(
            c,
            row,
            rank,
            [left, top, col_width - 3.0, row_height],
            own,
            local_health.filter(|_| own),
            event.cue(now),
        );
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
