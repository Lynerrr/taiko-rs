//! Waiting for a multiplayer match to start: the room's map loads, the server is told it
//! did, and at the start time the server set the match begins (`screens::mp_play`).

use super::event_chat::EventChat;
use super::screen::{Frame, Key, Screen};
use crate::*;

/// The match's map loading, then the count to its start.
pub(crate) struct MpWait {
    rx: Job<Loaded>,
    loaded: Option<Box<(Beatmap, Arc<Track>)>>,
    /// When the match starts, once the server has said.
    pub(crate) start: Option<Instant>,
    last_tick: Option<u32>,
    /// The library entry actually loaded for this match (picked freestyle difficulty or host map).
    pub(crate) entry: usize,
    /// The map left the library while waiting (e.g. library refreshed).
    pub(crate) gone: bool,
    /// Map time the match starts at.
    from: Option<f64>,
    /// Defense co-op match (never ranked or saved).
    defense: bool,
    event: Option<(u8, taiko_proto::last_man::RoundRules)>,
    /// The Last Man round whose map is still on its way here: the card waits on it, without a
    /// map to load, until the server prepares the round (`MpWait::scene` takes over).
    fetching: Option<u8>,
    waiting_visuals: Option<last_man::WaitingVisuals>,
    pub(crate) chat: EventChat,
}

impl MpWait {
    /// Waiting for the match on `entry` (`rx` loading it), from map time `from`.
    pub(crate) fn scene(
        rx: Job<Loaded>,
        entry: usize,
        from: Option<f64>,
        defense: bool,
        event: Option<(u8, taiko_proto::last_man::RoundRules)>,
    ) -> Scene {
        Scene::Other(Box::new(MpWait {
            rx,
            loaded: None,
            start: None,
            last_tick: None,
            entry,
            gone: false,
            from,
            defense,
            event,
            fetching: None,
            waiting_visuals: event.map(|_| last_man::WaitingVisuals::default()),
            chat: EventChat::default(),
        }))
    }

    /// The Last Man's card between rounds, before round `round` is prepared for us.
    pub(crate) fn fetching(round: u8) -> Scene {
        Scene::Other(Box::new(MpWait {
            rx: Job::default(),
            loaded: None,
            start: None,
            last_tick: None,
            entry: 0,
            gone: true,
            from: None,
            defense: false,
            event: None,
            fetching: Some(round),
            waiting_visuals: Some(last_man::WaitingVisuals::default()),
            chat: EventChat::default(),
        }))
    }

    pub(crate) fn event_round(&self) -> Option<u8> {
        self.event.map(|(round, _)| round)
    }

    pub(crate) fn is_fetching(&self) -> bool {
        self.fetching.is_some()
    }

    pub(crate) fn is_event(&self) -> bool {
        self.event.is_some() || self.fetching.is_some()
    }

    /// Hands the card's chat and backdrop on to the screen that waits for the prepared round.
    pub(crate) fn carry_over(&mut self, from: &mut MpWait) {
        self.chat = std::mem::take(&mut from.chat);
        if let Some(visuals) = from.waiting_visuals.take() {
            self.waiting_visuals = Some(visuals);
        }
    }
}

pub(crate) fn report_loaded(session: &multiplayer::Session, round: Option<u8>, ok: bool) {
    session.client.send(match round {
        Some(round) => net::ClientMsg::LastManLoaded { round, ok },
        None => net::ClientMsg::Loaded(ok),
    });
}

impl Screen for MpWait {
    #[cfg(test)]
    fn name(&self) -> &'static str {
        "MpWait"
    }

    fn activity(&self) -> &'static str {
        "multiplayer match"
    }

    /// The match's own (`State::presence_text` asks `in_match`, as for the match itself).
    fn presence(&self, _state: &State) -> Option<(String, String)> {
        None
    }

    fn dims_background(&self) -> bool {
        true
    }

    fn in_room(&self) -> bool {
        true
    }

    fn in_song(&self) -> bool {
        true
    }

    fn in_match(&self) -> bool {
        true
    }

    fn map_entry(&self) -> Option<usize> {
        (!self.gone).then_some(self.entry)
    }

    #[cfg(test)]
    fn loading(&self) -> bool {
        self.rx.is_busy()
    }

    fn key(&mut self, state: &mut State, key: Key) {
        if self.is_event() && self.chat.key(state, key) {
            return;
        }
        let Key {
            code,
            repeat,
            window,
            ..
        } = key;
        if repeat || state.handle_global_key(code, window) {
            return;
        }
        if code == KeyCode::Escape && (self.event.is_none() || self.loaded.is_none()) {
            if let Some(s) = &state.mp
                && self.fetching.is_none()
            {
                report_loaded(s, self.event_round(), false);
                if self.event.is_none() {
                    s.client.send(net::ClientMsg::Finished(net::Final {
                        quit: true,
                        ..Default::default()
                    }));
                }
            }
            state.clear_pending_play();
            state.scene = super::lobby::Lobby::scene();
        }
    }

    fn draw(&mut self, state: &mut State, canvas: &mut Canvas, frame: &Frame) -> Option<Scene> {
        let mut next = None;
        match self.rx.poll_ended().filter(|_| self.fetching.is_none()) {
            Some(Some(Ok(l))) => {
                self.loaded = Some(Box::new(l));
                if let Some(s) = &state.mp {
                    report_loaded(s, self.event_round(), true);
                }
            }
            Some(Some(Err(e))) => {
                if let Some(s) = &state.mp {
                    report_loaded(s, self.event_round(), false);
                }
                state.status = format!("failed to load map: {e}");
                state.clear_pending_play();
                next = Some(super::lobby::Lobby::scene());
            }
            None => {}
            Some(None) => {
                state.clear_pending_play();
                next = Some(super::lobby::Lobby::scene());
            }
        }
        let remaining = self
            .start
            .filter(|&at| at > frame.now)
            .map(|at| at - frame.now);
        let contestant = self.event_round().is_some_and(|round| {
            let Some(room) = &state.mp else { return false };
            room.me().is_some_and(|p| !p.spectator)
                && room.last_man.as_ref().is_some_and(|event| {
                    event.playing == Some(round)
                        && !event.snapshot.finished
                        && !event.is_eliminated(room.client.id)
                })
        });
        if contestant
            && let Some(seconds) = remaining.map(last_man::round_seconds)
            && seconds <= last_man::TICKED_SECONDS
            && self.last_tick.is_none_or(|last| seconds < last)
        {
            self.last_tick = Some(seconds);
            state.sfx(audio::Sfx::LastManTick);
        }
        if self.start.is_some()
            && remaining.is_none()
            && let Some(loaded) = self.loaded.take()
        {
            if self.event.is_some() {
                state.stop_audio();
                if contestant {
                    state.sfx(audio::Sfx::LastManGo);
                }
            }
            let (map, track) = *loaded;
            let seed = state
                .mp
                .as_ref()
                .and_then(|s| s.map.as_ref())
                .and_then(|m| m.seed)
                .unwrap_or(0);
            let defense = state
                .mp
                .as_ref()
                .and_then(|s| s.map.as_ref())
                .and_then(|m| m.defense);
            // Defense is played on the Maze, whatever else bent the lane.
            let mut mods = std::mem::take(&mut state.pending_mods);
            if defense.is_some_and(|d| d.maze) && !mods.has(mods::Mod::Maze) {
                mods.toggle(mods::Mod::Maze);
            }
            let mut game = Play::new(
                Game::with_seed(map, track, sound(&state.audio), mods, seed)
                    .with_settings(&crate::game::settings()),
            );
            if let (Some(d), Some(s)) = (defense, &state.mp) {
                let (team, me) = multiplayer::defense_team(s);
                game.set_defense(team, me, d);
            }
            if let Some((_, rules)) = self.event {
                game.set_event_health(
                    last_man::fraction(rules.hp),
                    rules.lives,
                    game::EventHealthRules {
                        respawn_hp: last_man::fraction(rules.respawn_hp),
                        regen_scale: rules.regen_scale,
                        miss_scale: rules.miss_scale,
                        combo_step: rules.combo_step,
                        grace_ms: f64::from(rules.grace_ms),
                    },
                );
            }
            if let Some(event) = state.mp.as_mut().and_then(|room| room.last_man.as_mut()) {
                event.apply_loading_hits(&mut game);
            }
            game.set_scroll_speed(state.cfg.scroll_speed);
            let played_path = (!self.gone)
                .then(|| state.library.get(self.entry))
                .flatten()
                .or_else(|| {
                    state
                        .mp
                        .as_ref()
                        .and_then(|s| s.playing_entry())
                        .and_then(|i| state.library.get(i))
                })
                .map(|e| e.path.clone());
            if self.event.is_none()
                && let Some(path) = &played_path
            {
                let live_pp = pp::Live::start(
                    path.clone(),
                    stars::read,
                    game.rate(),
                    mods,
                    game.scroll_speed(),
                    game.seed(),
                    game.half(),
                );
                game.set_live_pp(live_pp);
            }
            if let Some(m) = state.mp.as_ref().and_then(|s| s.map.as_ref()) {
                use_mod_settings(&mut game, m);
            }
            if let Some(t) = self.from {
                game.start_from(t, sound(&state.audio), state.play_offset);
            }
            game.set_record(true);
            let defense_match = self.defense || defense.is_some();
            let eligible = self.event.is_none()
                && !self.gone
                && self.entry < state.library.len()
                && self.from.is_none()
                && !defense_match
                && !state.auto
                && !mods.unranked();
            super::play::prepare_score_work(state, self.entry, &game, eligible);
            if let Some(s) = &mut state.mp {
                s.inputs_sent = 0;
                s.skip_asked = false;
                s.skip_votes = None;
            }
            if let Some(dir) = played_path.as_deref().and_then(|p| p.parent())
                && let Some(tko) = game.tko()
            {
                let preload = tko.pictures_from(game.time(), render::PICTURE_SLOTS as usize);
                state.pictures.preload(dir, &preload);
            }
            state.play = Some(Box::new(game));
            next = Some(super::mp_play::MpPlay::scene(
                self.entry,
                self.gone,
                self.from,
                defense_match,
            ));
        }
        let chat_width = (canvas.width * 0.35).clamp(106.0, 260.0);
        let mut width = (canvas.width - 48.0).clamp(280.0, 420.0);
        let mut left = (canvas.width - width) / 2.0;
        if self.chat.open {
            width = width.min(canvas.width - chat_width - 34.0);
            left = ((canvas.width - width) / 2.0).min(canvas.width - width - chat_width - 22.0);
        }
        let map_area = [left, 50.0, width];
        if let Some(visuals) = &mut self.waiting_visuals {
            visuals.update(state, frame.now, canvas.dt_ms);
        }
        if let Some(s) = &state.mp {
            if let Some(event) = &s.last_man {
                last_man::draw_waiting(
                    canvas,
                    s,
                    event,
                    self.waiting_visuals.as_ref(),
                    last_man::WaitingCard {
                        map_area,
                        rules: self.event.as_ref().map(|(_, rules)| rules),
                        remaining,
                        loaded: self.loaded.is_some(),
                        download: self
                            .fetching
                            .and_then(|_| state.lobby_download_status())
                            .map(|(text, _)| text),
                        now: frame.now,
                    },
                );
            } else {
                multiplayer::draw_waiting(canvas, s, self.start, self.loaded.is_some(), frame.now);
            }
        }

        if self.is_event() {
            state.draw_last_man_map(canvas, map_area, Some(self));
            if let Some(room) = &mut state.mp {
                if next.is_some() {
                    if self.chat.open {
                        self.chat.toggle(room);
                    }
                } else {
                    let chat_left = if self.chat.open {
                        left + width + 10.0
                    } else {
                        left + width - 72.0
                    };
                    self.chat
                        .draw(canvas, room, [chat_left, 28.0, chat_width, 144.0]);
                }
            }
        }
        next
    }
}
