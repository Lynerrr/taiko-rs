//! Watching a multiplayer match in progress, `SPECTATE_DELAY` behind it: one game per player,
//! fed with their presses.

use super::event_chat::EventChat;
use super::lobby::Lobby;
use super::mp_results::MpResults;
use super::play::draw_spectate_lane;
use super::screen::{Frame, Key, Screen};
use crate::hit::Hit;
use crate::multiplayer::map_label;
use crate::*;
use taiko_proto::last_man::Standing;

/// How far behind the live match spectators watch, so players' presses arrive in time.
pub(crate) const SPECTATE_DELAY: Duration = Duration::from_millis(1500);
/// How long a Last Man round that stopped may still play out for its watchers.
const LAST_MAN_LINGER: Duration = Duration::from_secs(8);

enum WatchTile<'a> {
    Alive(&'a Standing),
    Knockout(f32),
}

const WATCH_TILE_ZOOM: f32 = 0.64;
const WATCH_GRID_TOP: f32 = 36.0;
const WATCH_GRID_BOTTOM: f32 = 424.0;

struct WatchGrid {
    columns: usize,
    rows: usize,
    tile_width: f32,
    tile_height: f32,
}

impl WatchGrid {
    const GAP: f32 = 4.0;
    const ASPECT: f32 = 2.2;

    fn fit(count: usize, width: f32, height: f32) -> Self {
        (1..=count)
            .map(|columns| {
                let rows = count.div_ceil(columns);
                let max_width = (width + Self::GAP) / columns as f32 - Self::GAP;
                let max_height = (height + Self::GAP) / rows as f32 - Self::GAP;
                let tile_width = max_width.min(max_height * Self::ASPECT);
                Self {
                    columns,
                    rows,
                    tile_width,
                    tile_height: tile_width / Self::ASPECT,
                }
            })
            .max_by(|a, b| a.tile_width.total_cmp(&b.tile_width))
            .unwrap()
    }

    fn rect(&self, index: usize, count: usize, screen_width: f32) -> [f32; 4] {
        let row = index / self.columns;
        let columns = (count - row * self.columns).min(self.columns);
        let step_x = self.tile_width + Self::GAP;
        let step_y = self.tile_height + Self::GAP;
        let x = (screen_width - (columns as f32 * step_x - Self::GAP)) / 2.0;
        let y =
            (WATCH_GRID_TOP + WATCH_GRID_BOTTOM - (self.rows as f32 * step_y - Self::GAP)) / 2.0;
        [
            x + (index % self.columns) as f32 * step_x,
            y + row as f32 * step_y,
            self.tile_width,
            self.tile_height,
        ]
    }
}

pub(crate) struct SpectateView {
    pub(crate) rx: Job<Loaded>,
    pub(crate) loaded: Option<(Beatmap, Arc<Track>)>,
    /// When the match started (local clock), its start point and speed.
    pub(crate) start: Instant,
    pub(crate) from: Option<f64>,
    pub(crate) rate: f64,
    pub(crate) mods: Mods,
    /// The match's map as the room named it, with the host's mod settings.
    pub(crate) map: net::MapInfo,
    pub(crate) players: Vec<(u32, String)>,
    /// One game per player, fed with their presses.
    pub(crate) games: Vec<(u32, Box<Play>)>,
    /// The player shown, or None for everyone at once.
    pub(crate) focus: Option<u32>,
    /// Presses that arrived before the games existed.
    pub(crate) pending: std::collections::HashMap<u32, Vec<(f64, u8)>>,
    /// Players who skipped the intro; once all have, so does the view.
    pub(crate) skipped: std::collections::HashSet<u32>,
    pub(crate) skip_done: bool,
    /// When the server says the intro was skipped (local clock); None: as it happens.
    pub(crate) skipped_at: Option<Instant>,
    /// Watching everyone: what each player's strip shows (see `draw_spectate_all`), and when it
    /// was last drawn.
    pub(crate) zones: Vec<[f32; 4]>,
    pub(crate) zones_at: Option<Instant>,
    /// The match is over (the results came); we're `SPECTATE_DELAY` behind, so the last seconds
    /// are still to be watched.
    pub(crate) ended: Option<Instant>,
    /// The Last Man round that stopped while we watched, whose results follow once we have.
    pub(crate) finale: Option<u8>,
}

impl SpectateView {
    /// When every player has skipped the intro, skips it too, staying `SPECTATE_DELAY` behind.
    pub(crate) fn follow_skip(&mut self, audio: Option<&audio::Engine>, offset: f64, now: Instant) {
        if self.skip_done
            || self.games.is_empty()
            || !self.players.iter().all(|(id, _)| self.skipped.contains(id))
        {
            return;
        }
        self.skip_done = true;
        // The players jumped to the skip target then and have played on since.
        let since = self
            .skipped_at
            .map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
        let behind = since.as_secs_f64() - SPECTATE_DELAY.as_secs_f64();
        let target = self.games[0].1.skip_target() + behind * 1000.0 * self.rate;
        if self.games[0].1.time() < target {
            for (_, g) in &mut self.games {
                g.seek(target, audio.map(|a| a as &dyn game::Audio), offset);
            }
        }
    }
    fn watch_dt(&mut self, now: Instant) -> f32 {
        self.zones_at
            .replace(now)
            .map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f32())
    }

    fn combo(&self, room: &multiplayer::Session, id: u32) -> u32 {
        self.games
            .iter()
            .find(|(player, _)| *player == id)
            .map(|(_, game)| game.stats().combo)
            .or_else(|| {
                room.players
                    .iter()
                    .find(|player| player.id == id)
                    .map(|player| player.live.combo)
            })
            .unwrap_or(0)
    }

    fn draw_last_man_grid(
        &mut self,
        c: &mut Canvas,
        room: &multiplayer::Session,
        alive: &[&Standing],
        scroll: f64,
        now: Instant,
        cheer: bool,
    ) {
        let event = room.last_man.as_ref().unwrap();
        let mut tiles: Vec<_> = alive
            .iter()
            .map(|&p| ((p.lost, p.id), WatchTile::Alive(p)))
            .chain(
                event
                    .knockouts(now)
                    .map(|(id, lost, progress)| ((lost, id), WatchTile::Knockout(progress))),
            )
            .collect();
        if tiles.is_empty() {
            return;
        }
        tiles.sort_unstable_by_key(|(rank, _)| *rank);
        let count = tiles.len();
        let grid = WatchGrid::fit(count, c.width - 20.0, WATCH_GRID_BOTTOM - WATCH_GRID_TOP);
        let header = tr!("Watch all · Click a player or use ←/→ to focus");
        let header_width = c.width - 96.0;
        let header_size = Canvas::fit_size(9.0, 6.0, header_width, header);
        c.text_centered(
            c.width / 2.0 + 40.0,
            15.0,
            header_size,
            rgba(last_man::OPEN_COLOUR, 1.0),
            &Canvas::fit(header_size, header_width, header),
        );
        if cheer {
            c.text_centered(
                c.width / 2.0,
                26.0,
                6.5,
                rgba(style::ink::SECONDARY, 1.0),
                tr!("Click a heart to cheer"),
            );
        }
        let dt = self.watch_dt(now);
        self.zones.resize(self.games.len(), [f32::NAN; 4]);
        for (i, ((_, id), tile)) in tiles.into_iter().enumerate() {
            let [x, y, width, height] = grid.rect(i, count, c.width);
            let player = match tile {
                WatchTile::Alive(player) => player,
                WatchTile::Knockout(progress) => {
                    last_man::draw_knockout(c, [x, y, width, height], id, progress);
                    continue;
                }
            };
            let heading = (height * 0.34).clamp(12.0, 18.0);
            let hover = c.hovered(x, y, width, height);
            style::panel(c, x, y, width, height);
            let combo = self.combo(room, player.id);
            let stats_width = if cheer { width - 18.0 } else { width };
            last_man::draw_spectate_standing(c, player, combo, [x, y, stats_width, heading]);
            if let Some(index) = self.games.iter().position(|(id, _)| *id == player.id) {
                draw_spectate_lane(
                    c,
                    &mut self.games[index].1,
                    scroll,
                    [x + 2.0, y + heading, width - 4.0, height - heading],
                    &mut self.zones[index],
                    dt,
                    WATCH_TILE_ZOOM,
                );
            }
            if hover {
                style::brackets_in(c, [x, y, width, height], 1.0, last_man::OPEN_COLOUR);
            }
            c.hit(x, y, width, height, Hit::LastManWatch(player.id));
            if cheer {
                last_man::draw_cheer_button(
                    c,
                    player.id,
                    [x + width - 17.0, y + 1.0, 16.0, heading - 2.0],
                );
            }
            let start = c.shapes.len();
            event.draw_cheers(
                c,
                player.id,
                [x + width - 5.0, y + heading + 14.0],
                42.0,
                now,
            );
            c.clip_since(start, x, y, width, height);
        }
    }
}

/// A match being watched.
pub(crate) struct Spectate {
    pub(crate) view: Box<SpectateView>,
    pub(crate) chat: EventChat,
}

impl Spectate {
    pub(crate) fn scene(view: Box<SpectateView>) -> Scene {
        Scene::Other(Box::new(Spectate {
            view,
            chat: EventChat::default(),
        }))
    }
}

impl Screen for Spectate {
    #[cfg(test)]
    fn name(&self) -> &'static str {
        "Spectate"
    }

    fn activity(&self) -> &'static str {
        "spectating"
    }

    fn presence(&self, state: &State) -> Option<(String, String)> {
        let label = state
            .mp
            .as_ref()
            .and_then(|s| s.map.as_ref())
            .map(map_label)
            .unwrap_or_default();
        let who = self.view.focus.and_then(|id| {
            state
                .mp
                .as_ref()
                .and_then(|room| {
                    room.last_man.as_ref().and_then(|event| {
                        event
                            .placement(Some(id))
                            .map(|(_, player)| player.name.clone())
                    })
                })
                .or_else(|| {
                    self.view
                        .players
                        .iter()
                        .find(|p| p.0 == id)
                        .map(|p| p.1.clone())
                })
        });
        let doing = match who {
            Some(w) => tr!("Spectating {w}", "{w}を観戦中", "Наблюдает за {w}"; [] [w]),
            None => tr!("Spectating everyone", "全員を観戦中", "Наблюдает за всеми").into(),
        };
        Some((label, doing))
    }

    fn presence_first(&self) -> bool {
        true
    }

    fn dims_background(&self) -> bool {
        true
    }

    fn in_song(&self) -> bool {
        true
    }

    fn watching(&self) -> bool {
        true
    }

    fn spectating(&self) -> bool {
        true
    }

    #[cfg(test)]
    fn loading(&self) -> bool {
        self.view.rx.is_busy()
    }

    fn key(&mut self, state: &mut State, key: Key) {
        if state
            .mp
            .as_ref()
            .is_some_and(|room| room.last_man.is_some())
            && self.chat.key(state, key)
        {
            return;
        }
        let Key {
            code,
            repeat,
            window,
            at,
            ..
        } = key;
        let v = &mut self.view;
        match code {
            KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::KeyA | KeyCode::Tab if !repeat => {
                let ids: Vec<_> = if let Some(event) =
                    state.mp.as_ref().and_then(|room| room.last_man.as_ref())
                {
                    last_man::alive_in_table(&event.snapshot.players)
                        .iter()
                        .map(|p| p.id)
                        .collect()
                } else {
                    v.players.iter().map(|p| p.0).collect()
                };
                let current = v
                    .focus
                    .and_then(|id| ids.iter().position(|&player| player == id));
                let next = match (code, current) {
                    (KeyCode::ArrowLeft, Some(index)) => Some((index + ids.len() - 1) % ids.len()),
                    (KeyCode::ArrowRight, Some(index)) => Some((index + 1) % ids.len()),
                    (KeyCode::KeyA | KeyCode::Tab, Some(_)) => None,
                    _ => Some(0),
                };
                v.focus = next.and_then(|index| ids.get(index)).copied();
            }
            KeyCode::KeyS if !repeat => {
                if let Some(target) = v.focus {
                    state.last_man_strike(target);
                }
            }
            KeyCode::KeyC
                if !repeat
                    && state
                        .mp
                        .as_ref()
                        .is_some_and(|room| room.last_man.is_some()) =>
            {
                if let Some(target) = v.focus {
                    state.last_man_cheer(target, at);
                }
            }
            KeyCode::Escape if !repeat => {
                if let Some(s) = &state.mp {
                    s.client.send(net::ClientMsg::Spectate(false));
                }
                state.stop_audio();
                state.scene = Lobby::scene();
            }
            _ => {
                if !repeat {
                    state.handle_global_key(code, window);
                }
            }
        }
    }

    fn draw(&mut self, state: &mut State, canvas: &mut Canvas, frame: &Frame) -> Option<Scene> {
        let v = &mut self.view;
        let mut next = None;
        match v.rx.poll_ended() {
            Some(Some(Ok(l))) => v.loaded = Some(l),
            Some(Some(Err(e))) => {
                state.status = format!("can't spectate: {e}");
                next = Some(Lobby::scene());
            }
            None => {}
            Some(None) => next = Some(Lobby::scene()),
        }
        let last_man = state.mp.as_ref().and_then(|s| s.last_man.as_ref());
        if last_man.is_some_and(|event| event.snapshot.finished) {
            v.ended.get_or_insert(frame.now);
        }
        let last_man = last_man.is_some();
        // The players finish the chart SPECTATE_DELAY ahead of us, and the event stops the round
        // as soon as they all have: we play out what's left before the results take over.
        let played_out = v
            .games
            .iter()
            .all(|(_, g)| g.time() >= g.end_time() + 500.0);
        let linger = if last_man {
            LAST_MAN_LINGER
        } else {
            SPECTATE_DELAY + Duration::from_millis(500)
        };
        if v.ended.is_some_and(|t| {
            frame.now >= t + linger
                || (last_man && played_out && frame.now >= t + Duration::from_millis(500))
        }) {
            state.stop_audio();
            next = Some(if !last_man {
                MpResults::scene()
            } else if let Some(round) = v.finale.take()
                && !v.games.is_empty()
            {
                let index = v
                    .focus
                    .and_then(|id| v.games.iter().position(|(player, _)| *player == id))
                    .unwrap_or(0);
                state.clear_pending_play();
                crate::screens::last_man_results::Finale::scene(
                    round,
                    Some(v.games.swap_remove(index).1),
                )
            } else {
                Lobby::scene()
            });
        }
        // Start once the map is ready and the delay has passed: the music where the
        // players were SPECTATE_DELAY ago, every player's game snapping to it.
        if v.games.is_empty()
            && frame.now >= v.start + SPECTATE_DELAY
            && let Some((map, track)) = v.loaded.take()
        {
            let probe = Game::with_mods(map.clone(), track.clone(), None, v.mods);
            let first_ms = match v.from {
                Some(t) => {
                    (probe.track_at(t) - 2000.0).max(probe.track_at(probe.time()))
                        + state.play_offset
                }
                None => probe.track_at(probe.time()),
            };
            let behind = (frame.now - v.start - SPECTATE_DELAY).as_secs_f64() * 1000.0;
            if let Some(audio) = &state.audio {
                audio.play(track.clone(), first_ms + behind);
            }
            let last_man = state
                .mp
                .as_ref()
                .is_some_and(|room| room.last_man.is_some());
            for (k, (id, name)) in v.players.iter().enumerate() {
                // The lobby's speed mods, and the player's own others.
                let own = state
                    .mp
                    .as_ref()
                    .and_then(|s| s.players.iter().find(|p| p.id == *id))
                    .map(|p| Mods::from_list(&p.mods).free())
                    .unwrap_or(Mods::NONE);
                let mut mods = if crate::multiplayer::host_picks_mods(&v.map) {
                    v.mods
                } else {
                    v.mods.shared().plus(own)
                };
                if last_man && mods.has(mods::Mod::ActiveHealth) {
                    // The event's standings own HP and elimination. An input replay alone
                    // cannot recover the strikes, respawns or grace that the contestants had.
                    mods = mods.flip(mods::Mod::ActiveHealth);
                }
                if v.map.defense.is_some_and(|d| d.maze) && !mods.has(mods::Mod::Maze) {
                    mods.toggle(mods::Mod::Maze);
                }
                let mut g = Play::new(
                    Game::with_seed(
                        map.clone(),
                        track.clone(),
                        None,
                        mods,
                        v.map.seed.unwrap_or(0),
                    )
                    .with_settings(&crate::game::settings()),
                );
                use_mod_settings(&mut g, &v.map);
                // Defense: each player's game takes only their turns' notes, as theirs did
                // (the team in the order the players have it: by id).
                if let Some(d) = v.map.defense {
                    let mut team = v.players.clone();
                    team.sort_by_key(|p| p.0);
                    let me = team.iter().position(|p| p.0 == *id).unwrap_or(0);
                    g.set_defense(team, me, d);
                }
                if let Some(t) = v.from {
                    g.skip_to(t);
                }
                let inputs = v.pending.remove(id).unwrap_or_default();
                g.set_replay(Some((inputs, 0)));
                if state.audio.is_none() {
                    let time = g.speed().map(first_ms + behind - state.play_offset);
                    g.seek(time, None, state.play_offset);
                }
                // The count first: a long name is what gets cut on a narrow window.
                g.view.banner = Some(format!(
                    "{}  ({}/{})  -  {name}",
                    tr!("SPECTATING"),
                    k + 1,
                    v.players.len()
                ));
                g.view.watched = true;
                if last_man {
                    g.view.show_hp = false;
                }
                v.games.push((*id, Box::new(g)));
            }
            // Players may have skipped the intro before the view was ready.
            v.follow_skip(state.audio.as_ref(), state.play_offset, frame.now);
        }
        let event_room = state.mp.as_ref().filter(|room| room.last_man.is_some());
        let alive = event_room
            .and_then(|room| room.last_man.as_ref())
            .map(|event| last_man::alive_in_table(&event.snapshot.players));
        if let Some(alive) = &alive {
            v.focus = v
                .focus
                .filter(|id| alive.iter().any(|player| player.id == *id));
        }
        let audible = v.focus.or_else(|| match &alive {
            Some(players) => players.first().map(|p| p.id),
            None => v.players.first().map(|p| p.0),
        });
        if v.games.is_empty() && alive.as_ref().is_none_or(Vec::is_empty) {
            canvas.text_centered(
                canvas.width / 2.0,
                220.0,
                12.0,
                rgba(0xffffff, 1.0),
                tr!("joining the match..."),
            );
        }
        let scroll = state.cfg.scroll_speed;
        for (id, g) in &mut v.games {
            if alive
                .as_ref()
                .is_some_and(|players| !players.is_empty() && !players.iter().any(|p| p.id == *id))
            {
                continue;
            }
            g.set_mute_hits(audible != Some(*id));
            g.view.kiai_effects = state.cfg.kiai_effects;
            g.view.hidden = frame.hidden;
            g.view.hud = state.cfg.hud;
            g.view.hud_area = state.cfg.playfield_area;
            g.set_visual_offset(frame.visual_offset);
            g.update(frame.now, sound(&state.audio), state.play_offset);
        }
        // Defense: the team's lives and gold, as the room has them.
        if let Some(team) = state.mp.as_ref().and_then(|s| s.team) {
            for (_, g) in v.games.iter_mut() {
                g.set_team(team);
            }
        }
        let focus = v
            .focus
            .and_then(|id| v.games.iter().position(|(player, _)| *player == id));
        let watched = v
            .focus
            .and_then(|id| alive.as_ref()?.iter().copied().find(|p| p.id == id));
        if let Some(index) = focus {
            let g = &mut v.games[index].1;
            let area_backdrop = state.area_backdrop(state.bg_brightness > 0.0);
            draw_game_area(
                canvas,
                &state.cfg,
                &mut state.frame_clip,
                &state.grip,
                &state.hover,
                area_backdrop,
                |c| g.draw_playfield(c, scroll),
            );
            g.draw_hud(canvas);
        }
        if let Some(room) = event_room {
            let event = room.last_man.as_ref().unwrap();
            let cheer = last_man::can_cheer(room, event, state.last_man_cheers);
            if let Some(player) = watched {
                let width = (canvas.width - 16.0).min(240.0);
                let x = (canvas.width - width) / 2.0;
                style::panel(canvas, x, 402.0, width, 22.0);
                let combo = v.combo(room, player.id);
                last_man::draw_spectate_standing(
                    canvas,
                    player,
                    combo,
                    [x + 4.0, 405.0, width - 8.0, 16.0],
                );
                event.draw_cheers(canvas, player.id, [x + width - 5.0, 422.0], 42.0, frame.now);
                let button_width = if cheer { width / 2.0 - 2.0 } else { width };
                canvas.button(
                    x,
                    464.0,
                    button_width,
                    14.0,
                    tr!("Watch all  (A)"),
                    7.0,
                    Hit::Key(KeyCode::KeyA),
                    true,
                );
                if cheer {
                    canvas.button(
                        x + button_width + 4.0,
                        464.0,
                        button_width,
                        14.0,
                        tr!("Cheer  (C)"),
                        7.0,
                        Hit::LastManCheer(player.id),
                        false,
                    );
                }
            } else if let Some(alive) = &alive {
                v.draw_last_man_grid(canvas, room, alive, scroll, frame.now, cheer);
            }
            last_man::draw_spectate_bar(
                canvas,
                room,
                event,
                v.focus,
                state.last_man_ghosts,
                frame.now,
            );
        } else if focus.is_some() {
            canvas.text_centered(
                canvas.width / 2.0,
                470.0,
                7.0,
                rgba(0x9a9ab0, 1.0),
                tr!("Left/Right: other player   A: everyone   Esc: leave"),
            );
        } else if !v.games.is_empty() {
            let dt = v.watch_dt(frame.now);
            draw_spectate_all(canvas, &mut v.games, &v.players, scroll, &mut v.zones, dt);
        }
        if let Some(room) = state.mp.as_mut().filter(|room| room.last_man.is_some()) {
            self.chat.draw(
                canvas,
                room,
                [6.0, 6.0, (canvas.width - 12.0).min(320.0), 120.0],
            );
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_grid_stacks_on_narrow_screens_and_puts_duellists_side_by_side_on_wide_screens() {
        let narrow = WatchGrid::fit(2, 580.0, 388.0);
        assert_eq!((narrow.columns, narrow.rows), (1, 2));
        let wide = WatchGrid::fit(2, 1100.0, 388.0);
        assert_eq!((wide.columns, wide.rows), (2, 1));
        let solo = WatchGrid::fit(1, 1100.0, 388.0);
        assert_eq!(solo.tile_height, 388.0);
    }
}
