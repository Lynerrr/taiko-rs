use super::lobby::Lobby;
use super::mp_wait::MpWait;
use super::screen::{Frame, Key, Screen};
use crate::{
    hit::Hit,
    last_man::{CHEER_INK, OPEN_COLOUR},
    style, *,
};
use taiko_proto::last_man::Standing;

const STOP_GRACE: Duration = Duration::from_millis(350);
const FINALE_TIME: Duration = Duration::from_millis(1800);

pub(crate) struct Finale {
    round: u8,
    frozen: Option<Box<Play>>,
    stopped_at: Option<Instant>,
    finished_at: Option<Instant>,
}

impl Finale {
    pub(crate) fn scene(round: u8, frozen: Option<Box<Play>>) -> Scene {
        Scene::Other(Box::new(Self {
            round,
            frozen,
            stopped_at: None,
            finished_at: None,
        }))
    }

    #[cfg(test)]
    pub(crate) fn frozen_time(&self) -> Option<f64> {
        self.frozen.as_ref().map(|play| play.time())
    }
}

impl Screen for Finale {
    #[cfg(test)]
    fn name(&self) -> &'static str {
        "LastManFinale"
    }

    fn activity(&self) -> &'static str {
        "event finale"
    }

    fn presence(&self, _state: &State) -> Option<(String, String)> {
        None
    }

    fn in_room(&self) -> bool {
        true
    }

    fn in_song(&self) -> bool {
        true
    }

    fn dims_background(&self) -> bool {
        true
    }

    fn key(&mut self, state: &mut State, key: Key) {
        if !key.repeat && key.code == KeyCode::Escape {
            state.scene = if self.finished_at.is_some() {
                Ceremony::scene()
            } else {
                Lobby::scene()
            };
        }
    }

    fn draw(&mut self, state: &mut State, c: &mut Canvas, frame: &Frame) -> Option<Scene> {
        let (room, event) = state
            .mp
            .as_ref()
            .and_then(|r| r.last_man.as_ref().map(|e| (r, e)))?;
        let local_id = room.client.id;
        let winners = event.winners();
        let winner = local_id.is_some_and(|id| winners.contains(&id));
        let shared = winners.len() > 1;
        let finished = event.snapshot.finished;
        let lost_last_life = self
            .frozen
            .as_ref()
            .and_then(|play| play.event_health())
            .is_some_and(|health| health.lives == 0)
            && event.life_loss_impact(frame.now);
        let elapsed = if finished {
            let since = *self.finished_at.get_or_insert(frame.now);
            frame.now.saturating_duration_since(since)
        } else {
            let eliminated = event.is_eliminated(local_id);
            // Who plays on waits for the next round on its card, not in the lobby.
            let between_rounds = || {
                if eliminated || room.me().is_none_or(|p| p.spectator) {
                    Lobby::scene()
                } else {
                    MpWait::fetching(event.snapshot.round.max(self.round + 1))
                }
            };
            if eliminated && !lost_last_life {
                return Some(Lobby::scene());
            }
            if event.snapshot.round > self.round {
                return Some(between_rounds());
            }
            // The stop can precede the final standings by a broadcast interval.
            if event.playing != Some(self.round) && !lost_last_life {
                let since = *self.stopped_at.get_or_insert(frame.now);
                if frame.now.saturating_duration_since(since) >= STOP_GRACE {
                    return Some(between_rounds());
                }
            }
            Duration::ZERO
        };
        if elapsed >= FINALE_TIME {
            return Some(Ceremony::scene());
        }
        if let Some(play) = &mut self.frozen {
            let scroll_speed = play.scroll_speed();
            let backdrop = state.area_backdrop(state.bg_brightness > 0.0);
            draw_game_area(
                c,
                &state.cfg,
                &mut state.frame_clip,
                &state.grip,
                &state.hover,
                backdrop,
                |c| {
                    if !state.cfg.calm_maps {
                        last_man::draw_life_loss_pulse(c, event.life_lost_pulse(frame.now));
                    }
                    play.draw_playfield(c, scroll_speed);
                },
            );
            play.draw_hud(c);
        }

        let progress = if render::animations() {
            elapsed.as_secs_f32() / FINALE_TIME.as_secs_f32()
        } else {
            1.0
        };
        c.rect(
            0.0,
            0.0,
            c.width,
            c.height,
            rgba(style::GROUND, 0.4 + 0.48 * progress),
        );
        let title = if !finished && lost_last_life {
            tr!("Last life lost: you're out").into()
        } else if !finished {
            tr!("Waiting for round results").into()
        } else if shared {
            tr!("Shared win").into()
        } else if winner {
            tr!("LAST ONE STANDING").into()
        } else if event.snapshot.players.len() == 1 {
            tr!("Solo run complete").into()
        } else {
            match event.placement(local_id) {
                Some((place, standing)) if standing.eliminated.is_some() => {
                    tr!("ELIMINATED · #{place}"; place)
                }
                Some((place, _)) => tr!("Placed #{place}"; place),
                None => tr!("Event complete").into(),
            }
        };
        let w = (c.width - 64.0).min(520.0);
        style::modal_frame(c, [(c.width - w) / 2.0, 170.0, w, 116.0], OPEN_COLOUR);
        if winner || shared {
            last_man::draw_crown(c, [c.width / 2.0, 200.0], 36.0);
        }
        let size = Canvas::fit_size(22.0, 12.0, w - 32.0, &title);
        c.text_centered(
            c.width / 2.0,
            if winner || shared { 231.0 } else { 216.0 },
            size,
            rgba(
                if winner || shared {
                    OPEN_COLOUR
                } else {
                    style::ink::PRIMARY
                },
                1.0,
            ),
            &Canvas::fit(size, w - 32.0, &title),
        );
        if shared {
            let names = event
                .snapshot
                .players
                .iter()
                .filter(|p| winners.contains(&p.id))
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            c.text_centered(
                c.width / 2.0,
                260.0,
                9.0,
                rgba(OPEN_COLOUR, 1.0),
                &Canvas::fit(9.0, w - 32.0, &names),
            );
        }
        None
    }
}

pub(crate) struct Ceremony {
    since: Option<Instant>,
    show_cheers: bool,
}

impl Ceremony {
    pub(crate) fn scene() -> Scene {
        Scene::Other(Box::new(Self {
            since: None,
            show_cheers: false,
        }))
    }
}

impl Screen for Ceremony {
    #[cfg(test)]
    fn name(&self) -> &'static str {
        "LastManResults"
    }

    fn activity(&self) -> &'static str {
        "event results"
    }

    fn presence(&self, _state: &State) -> Option<(String, String)> {
        None
    }

    fn in_room(&self) -> bool {
        true
    }

    fn key(&mut self, state: &mut State, key: Key) {
        if key.repeat {
            return;
        }
        match key.code {
            KeyCode::Enter | KeyCode::NumpadEnter => state.scene = Lobby::scene(),
            KeyCode::Escape => state.leave_room(tr!("Left The Last Man")),
            KeyCode::KeyC => self.show_cheers = !self.show_cheers,
            _ => {}
        }
    }

    fn draw(&mut self, state: &mut State, c: &mut Canvas, frame: &Frame) -> Option<Scene> {
        let (room, event) = state
            .mp
            .as_ref()
            .and_then(|r| r.last_man.as_ref().map(|e| (r, e)))?;
        let local_id = room.client.id;
        let roster = &event.snapshot.players;
        let w = (c.width - 48.0).min(650.0);
        let (x, cx) = ((c.width - w) / 2.0, c.width / 2.0);
        c.rect(0.0, 0.0, c.width, c.height, rgba(style::GROUND, 0.9));
        let elapsed = frame
            .now
            .saturating_duration_since(*self.since.get_or_insert(frame.now));
        let winners = event.winners();
        if !winners.is_empty() && render::animations() {
            draw_celebration(c, elapsed);
        }

        let title = match roster.len() {
            0 => tr!("Event complete"),
            1 => tr!("Solo run complete"),
            _ if winners.len() > 1 => tr!("Shared win"),
            _ if winners.is_empty() => tr!("No winner"),
            _ => tr!("Final standings"),
        };
        c.text_centered(cx, 55.0, 9.0, rgba(OPEN_COLOUR, 1.0), tr!("The Last Man"));
        c.text_centered(cx, 76.0, 19.0, rgba(style::ink::PRIMARY, 1.0), title);
        let most_cheers = roster.iter().map(|player| player.cheers).max().unwrap_or(0);
        if most_cheers > 0 {
            let names = roster
                .iter()
                .filter(|player| player.cheers == most_cheers)
                .map(|player| player.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let label = tr!("Crowd favourite · {names}"; names);
            c.text_centered(
                cx,
                100.0,
                8.0,
                rgba(CHEER_INK, 1.0),
                &Canvas::fit(8.0, w, &label),
            );
        }
        let sections = [
            (
                if self.show_cheers {
                    tr!("Standings  (C)")
                } else {
                    tr!("Cheers  (C)")
                },
                Hit::Key(KeyCode::KeyC),
                false,
            ),
            (
                tr!("Stay in lobby  (Enter)"),
                Hit::Key(KeyCode::Enter),
                true,
            ),
            (tr!("Leave  (Esc)"), Hit::Key(KeyCode::Escape), false),
        ];
        if self.show_cheers && !roster.is_empty() {
            draw_cheer_roster(c, roster, most_cheers, [x, 116.0, w, 304.0]);
            c.button_row(434.0, &sections);
            return None;
        }
        last_man::draw_podium(
            c,
            &event.final_roster(),
            winners,
            local_id,
            [x, 116.0, w, 102.0],
        );

        style::panel(c, x, 234.0, w, 72.0);
        let heading = match event.placement(local_id) {
            Some((place, _)) if roster.len() > 1 => tr!("Placed #{place}"; place),
            Some(_) => tr!("Your run").into(),
            None => tr!("Spectator").into(),
        };
        c.text_centered(cx, 244.0, 10.0, rgba(style::ink::PRIMARY, 1.0), &heading);
        if let Some((_, standing)) = event.placement(local_id) {
            let played = event.snapshot.round;
            let survived = standing
                .eliminated
                .map_or(played, |round| round.saturating_sub(1))
                .min(played);
            let accuracy = f32::from(standing.accuracy) / 100.0;
            let summary = tr!("Rounds survived {survived}/{played} · Accuracy {accuracy:.2}%"; survived, played, accuracy);
            c.text_centered(
                cx,
                265.0,
                8.0,
                rgba(style::ink::SECONDARY, 1.0),
                &Canvas::fit(8.0, w - 24.0, &summary),
            );
        }
        if let Some((dealt, received)) = event.observed_strikes() {
            let strikes =
                tr!("Strikes observed · {dealt} dealt · {received} received"; dealt, received);
            c.text_centered(
                cx,
                285.0,
                7.5,
                rgba(style::ink::SECONDARY, 1.0),
                &Canvas::fit(7.5, w - 24.0, &strikes),
            );
        }
        draw_medals(c, [x, 318.0, w], &event.medals);
        c.button_row(
            434.0,
            if roster.is_empty() {
                &sections[1..]
            } else {
                &sections
            },
        );
        None
    }
}

fn draw_cheer_roster(c: &mut Canvas, roster: &[Standing], most: u32, [x, y, w, h]: [f32; 4]) {
    style::panel(c, x, y, w, h);
    c.text_centered(
        x + w / 2.0,
        y + 10.0,
        9.0,
        rgba(style::ink::PRIMARY, 1.0),
        tr!("Cheers received"),
    );
    let columns = roster.len().div_ceil(14);
    let rows = roster.len().div_ceil(columns);
    let width = (w - 16.0) / columns as f32;
    let height = ((h - 32.0) / rows as f32).min(23.0);
    for (index, player) in roster.iter().enumerate() {
        let left = x + 8.0 + (index / rows) as f32 * width;
        let top = y + 26.0 + (index % rows) as f32 * height;
        let favourite = most > 0 && player.cheers == most;
        let ink = if favourite {
            CHEER_INK
        } else {
            style::ink::SECONDARY
        };
        let count = player.cheers.to_string();
        let right = left + width - 7.0;
        let heart_x = right - Canvas::text_width(8.0, &count) - 7.0;
        let mid = top + height / 2.0;
        let name = Canvas::fit(8.0, (heart_x - left - 14.0).max(0.0), &player.name);
        c.text(
            left + 5.0,
            mid - 4.0,
            8.0,
            rgba(style::ink::PRIMARY, 1.0),
            &name,
        );
        last_man::draw_heart(c, [heart_x, mid], 7.0, ink, 0.95);
        c.text_right(right, mid - 4.0, 8.0, rgba(ink, 1.0), &count);
        style::rule(c, left + 5.0, top + height - 1.0, width - 12.0);
    }
}

fn draw_medals(c: &mut Canvas, [x, y, w]: [f32; 3], medals: &[online::MedalNote]) {
    if medals.is_empty() {
        return;
    }
    c.text(
        x + 8.0,
        y,
        8.0,
        rgba(OPEN_COLOUR, 1.0),
        tr!("Medals earned"),
    );
    let columns = medals.len().clamp(1, 2);
    let width = (w - 8.0 * (columns - 1) as f32) / columns as f32;
    for (i, medal) in medals.iter().enumerate() {
        let x = x + (i % columns) as f32 * (width + 8.0);
        let y = y + 16.0 + (i / columns) as f32 * 44.0;
        style::panel(c, x, y, width, 38.0);
        crate::medals::small_badge(c, x + 19.0, y + 19.0, medal);
        let name = online::said(&medal.name);
        let size = Canvas::fit_size(9.0, 7.0, width - 48.0, name);
        c.text(
            x + 39.0,
            y + 19.0 - size / 2.0,
            size,
            rgba(style::ink::PRIMARY, 1.0),
            &Canvas::fit(size, width - 48.0, name),
        );
    }
}

fn draw_celebration(c: &mut Canvas, elapsed: Duration) {
    let t = elapsed.as_secs_f32() / 2.6;
    if t >= 1.0 {
        return;
    }
    for i in 0..54 {
        let x = c.width * ((i * 67 % 109) as f32 / 109.0);
        let y = -90.0 + (i * 29 % 193) as f32 + 300.0 * t;
        let drift = 25.0 * (i as f32 + 3.0 * t).sin();
        let ink = [OPEN_COLOUR, 0xe89a69, 0xb59cff][i % 3];
        c.rect(x + drift, y, 2.0, 3.5, rgba(ink, (1.0 - t) * 0.85));
    }
}
