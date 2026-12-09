//! A song played on its own (`PlayScreen`), and drawing around a play: the replay bar and its
//! pause button, watching everyone, and the quick restarts after a fail.

use super::results::{ResultsScreen, map_gives_pp, results_job, results_title, submit_score};
use super::screen::{Frame, Key, Screen};
use crate::*;
use std::sync::mpsc::{self, Receiver};

/// The Discord status line for a map played from Journey says so: loading, playing and its
/// results read "Journey: ..." so friends see the session, not a lone map.
pub(crate) fn journey_presence(state: &State, doing: String) -> String {
    if state.playing_journey() {
        tr!("Journey: {doing}", "ジャーニー: {doing}", "Journey: {doing}"; [] [doing])
    } else {
        doing
    }
}

/// A pause button's label, `held` or going.
pub(crate) fn pause_label(held: bool) -> &'static str {
    if held {
        tr!("Play", "再生", "Играть")
    } else {
        tr!("Pause", "ポーズ", "Пауза")
    }
}

/// A pause button's width: the same with either label, so nothing moves when it's pressed.
pub(crate) fn pause_width() -> f32 {
    Canvas::text_width(7.0, pause_label(true)).max(Canvas::text_width(7.0, pause_label(false)))
        + 12.0
}

/// Replays: a timeline along the bottom of the screen to click or drag through, over the
/// map's difficulty with the replay's misses marked. Returns the bar's rect (virtual units) for
/// `replay_seek_at`.
/// `grow`: how far it has grown towards its hovered height (0 to 1), kept between frames.
pub(crate) fn draw_replay_bar(
    c: &mut Canvas,
    game: &Game,
    active: bool,
    speed: f64,
    grow: &mut f32,
) -> [f32; 4] {
    let w = c.width;
    let (start, end) = game.span();
    let label = format!("{} / {}", fmt_time(game.time()), fmt_time(end));
    let y = 456.0;
    // Its buttons, then the time and the timeline.
    let mut left = 18.0;
    for (text, bw, hit) in [
        (pause_label(game.held()), pause_width(), KeyCode::Space),
        ("-", 20.0, KeyCode::ArrowDown),
        ("+", 20.0, KeyCode::ArrowUp),
    ] {
        c.button(
            left,
            y - 8.0,
            bw,
            16.0,
            text,
            7.0,
            hit::Hit::Key(hit),
            false,
        );
        left += bw + 4.0;
    }
    let shown = format!("{speed:.2}x");
    c.text(left + 2.0, y - 3.5, 7.0, rgba(0xc8c8d8, 1.0), &shown);
    left += Canvas::text_width(7.0, "0.00x") + 12.0;
    // Sized for the longest label so the bar doesn't twitch as the time changes.
    let lw = Canvas::text_width(7.0, &format!("{} / {}", fmt_time(end), fmt_time(end)));
    let (x, bw) = (left + lw + 10.0, w - 18.0 - (left + lw + 10.0));
    // The strip: difficulty bars standing on `base`, misses over them. Hovered or dragged, it
    // grows upwards to show more.
    let base = y + 1.0;
    let hover_at = |gh: f32| [x, base - gh, bw, gh + 2.0];
    let now_rect = hover_at(17.0 + *grow * 13.0);
    let hover = active
        || c.hovered(
            now_rect[0] - 6.0,
            now_rect[1],
            now_rect[2] + 12.0,
            now_rect[3],
        );
    render::approach(grow, if hover { 1.0 } else { 0.0 }, c.dt_ms, 60.0);
    let gh = 17.0 + *grow * 13.0;
    let rect = hover_at(gh);
    let top = base - gh;
    let span = (end - start).max(1.0);
    let x_of = |t: f64| x + (((t - start) / span).clamp(0.0, 1.0) as f32) * bw;
    let f = ((game.time() - start) / span).clamp(0.0, 1.0) as f32;
    c.text(left, y - 3.5, 7.0, rgba(0xc8c8d8, 1.0), &label);
    c.round_rect(
        [x - 2.0, top - 2.0],
        [bw + 4.0, gh + 4.0],
        4.0,
        rgba(0x0c0c12, 0.8),
        rgba(0x2a2a38, 1.0),
        1.0,
    );
    if let Some((graph, misses)) = game.replay_timeline() {
        // Kiai tinted, as on song select's graph.
        for &(s, e) in &graph.kiai {
            let (kx0, kx1) = (x_of(s), x_of(e));
            c.rect(kx0, top, (kx1 - kx0).max(1.0), gh, rgba(0xff8a3d, 0.12));
        }
        let (bx0, bx1) = (
            x_of(graph.peaks_start),
            x_of(graph.peaks_start + graph.peaks.len() as f64 * graph.section),
        );
        let n = (((bx1 - bx0) / 2.5) as usize).max(1);
        let bar_w = (bx1 - bx0) / n as f32;
        let now_x = x + bw * f;
        for (i, v) in graph.bins(n).into_iter().enumerate() {
            let bh = 1.0 + v * (gh - 3.0);
            let bx = bx0 + i as f32 * bar_w;
            let played = bx + bar_w / 2.0 <= now_x;
            let colour = rgba(preview::strain_colour(v), if played { 1.0 } else { 0.55 });
            c.rect(bx, base - 1.0 - bh, (bar_w - 0.5).max(0.5), bh, colour);
        }
        // Each miss: a glowing dot on the strip's top edge and a fine line down to the bars;
        // the ones still ahead are dimmed, like the bars.
        const MISS: u32 = 0xff4d6a;
        for &t in misses {
            let mx = x_of(t);
            let a = if mx <= now_x { 1.0 } else { 0.5 };
            c.rect(mx - 0.5, top + 2.0, 1.0, gh - 3.0, rgba(MISS, 0.35 * a));
            c.circle(mx, top - 1.0, 4.0, rgba(MISS, 0.18 * a), rgba(0, 0.0), 0.0);
            c.circle(
                mx,
                top - 1.0,
                2.0,
                rgba(MISS, a),
                rgba(0xffffff, 0.8 * a),
                0.75,
            );
        }
    }
    c.text(
        x,
        y + 10.0,
        6.0,
        rgba(0x6f6f86, 1.0),
        tr!(
            "Left/Right or drag: seek   Space: pause   Up/Down: speed",
            "左右かドラッグ: シーク   Space: ポーズ   上下: 速度",
            "Влево/вправо или тяните: перемотка   Пробел: пауза   Вверх/вниз: скорость"
        ),
    );
    // The playhead: a white line a little taller than the strip.
    let hx = x + bw * f;
    c.rect(hx - 0.75, top - 2.0, 1.5, gh + 4.0, rgba(0xffffff, 0.95));
    rect
}

/// Every spectated player at once: one lane per player, stacked, with their numbers.
/// Each player's strip shows where they play: the lane, or wherever the mods take it (rails,
/// Multiverse's playfield in focus...), fitted in and followed smoothly. `zones` keeps what each
/// strip shows between frames; `dt` is the time since the last one (s).
pub(crate) fn draw_spectate_all(
    c: &mut Canvas,
    games: &mut [(u32, Box<Play>)],
    players: &[(u32, String)],
    scroll: f64,
    zones: &mut Vec<[f32; 4]>,
    dt: f32,
) {
    let n = games.len().max(1) as f32;
    let (top, bottom) = (40.0, 470.0);
    let strip = ((bottom - top) / n).min(120.0);
    let full_w = c.width;
    zones.resize(games.len(), [f32::NAN; 4]);
    let head = tr!(
        "SPECTATING  -  everyone   Left/Right or A: one player   Esc leave",
        "観戦中  -  全員   左右かA: 一人   Esc 退出",
        "НАБЛЮДЕНИЕ  -  все   Влево/вправо или A: один игрок   Esc выйти"
    );
    c.text_centered(
        full_w / 2.0,
        16.0,
        9.0,
        rgba(0x4fb4ff, 1.0),
        &Canvas::fit(9.0, full_w - 16.0, head),
    );
    for (i, (id, g)) in games.iter_mut().enumerate() {
        let y = top + i as f32 * strip;
        draw_spectate_lane(
            c,
            g,
            scroll,
            [0.0, y, full_w, strip],
            &mut zones[i],
            dt,
            1.0,
        );
        let name = players
            .iter()
            .find(|(p, _)| p == id)
            .map(|(_, n)| n.as_str())
            .unwrap_or("?");
        let st = g.stats();
        let line = format!(
            "{name}   {:08}   {:.2}%   {}x",
            st.score,
            st.accuracy() * 100.0,
            st.combo
        );
        let tw = Canvas::text_width(8.0, &line);
        c.round_rect(
            [full_w - tw - 28.0, y + 4.0],
            [tw + 16.0, 16.0],
            6.0,
            rgba(0x000000, 0.6),
            rgba(0, 0.0),
            0.0,
        );
        c.text_right(full_w - 20.0, y + 8.0, 8.0, rgba(0xffffff, 1.0), &line);
    }
}

pub(crate) fn draw_spectate_lane(
    c: &mut Canvas,
    game: &mut Play,
    scroll: f64,
    [x, y, width, height]: [f32; 4],
    zone: &mut [f32; 4],
    dt: f32,
    zoom: f32,
) {
    let (band_top, band_h) = game::lane_band();
    let full_width = c.width;
    let start = c.shapes.len();
    let camera_width = width * band_h / height;
    c.width = camera_width / zoom;
    // Widening the viewport also speeds up osu! scroll. Keep the original note spacing so
    // shrinking the lane shows more of the chart ahead.
    let scroll = scroll * (game::osu_speed_scale(camera_width) / game::osu_speed_scale(c.width));
    game.draw_playfield(c, scroll);
    let plain = [0.0, band_top, c.width, band_h];
    c.width = full_width;
    let mut target = game
        .play_zone()
        .filter(|z| z[2] > 1.0 && z[3] > 1.0)
        .unwrap_or(plain);
    if zoom < 1.0 {
        let padding = (band_h / zoom - target[3]).max(0.0);
        target[1] -= padding / 2.0;
        target[3] += padding;
    }
    if zone[0].is_nan() {
        *zone = target;
    } else {
        let follow = 1.0 - (-dt / 0.15).exp();
        for (current, next) in zone.iter_mut().zip(target) {
            *current += (next - *current) * follow;
        }
    }
    let [zx, zy, zw, zh] = *zone;
    let scale = (width / zw).min(height / zh);
    let dx = x + (width - zw * scale) / 2.0 - zx * scale;
    let dy = y + (height - zh * scale) / 2.0 - zy * scale;
    c.transform_since(start, [0.0, 0.0], scale, dx, dy);
    c.clip_since(start, x, y, width, height - 2.0);
}

/// Seconds the FAILED sign shows before a Sudden Death / Perfect fail starts the map over.
pub(crate) const FAIL_RESTART_LINGER: f64 = 0.6;

/// Whether a play that just ended starts over instead of showing results: one of the player's own
/// (not a replay) failed by Sudden Death / Perfect, with `Config::fail_restart` on.
pub(crate) fn fail_restarts(cfg: &Config, game: &Game) -> bool {
    cfg.fail_restart && game.failed_early() && game.replay().is_none()
}

/// What a play's frame asks for, done once the frame is drawn.
#[derive(Default)]
pub(crate) struct Out {
    /// A screenshot of this frame, by name.
    pub(crate) capture: Option<String>,
    /// A test play from the editor is over: back to the editor.
    pub(crate) test_over: bool,
    /// A failed play starts over at once.
    pub(crate) fail_restart: bool,
}

/// A song played on its own (by the player, a replay or autoplay); its game is `State::play`.
/// How long a marathon lets a song go on past its last note.
const MARATHON_OUTRO_MS: f64 = 1000.0;

pub(crate) struct PlayScreen {
    pub(crate) entry: usize,
    /// Where the play started (map time), None: from the start.
    pub(crate) from: Option<f64>,
    /// Optional practice end timestamp (map time), None: to the end.
    pub(crate) to: Option<f64>,
    pub(crate) out: Out,
}

impl PlayScreen {
    #[cfg(test)]
    pub(crate) fn scene(entry: usize, from: Option<f64>) -> Scene {
        Self::scene_slice(entry, from, None)
    }

    pub(crate) fn scene_slice(entry: usize, from: Option<f64>, to: Option<f64>) -> Scene {
        Scene::Other(Box::new(PlayScreen {
            entry,
            from,
            to,
            out: Out::default(),
        }))
    }
}

impl Screen for PlayScreen {
    #[cfg(test)]
    fn name(&self) -> &'static str {
        "Play"
    }

    fn activity(&self) -> &'static str {
        "playing"
    }

    fn presence(&self, state: &State) -> Option<(String, String)> {
        let game = state.play.as_deref()?;
        let label = state.library.get(self.entry)?.label();
        let doing = if let Some(who) = game.replay_of() {
            tr!("Watching {who}'s replay", "{who}のリプレイを観戦中", "Смотрит повтор {who}"; [] [who])
        } else if game.paused().is_some() {
            tr!("Paused", "ポーズ中", "Пауза").into()
        } else {
            let stars = state
                .stars
                .get(self.entry, game.rate())
                .map(|s| format!("  {s:.2}*"))
                .unwrap_or_default();
            let rate = if (game.rate() - 1.0).abs() > 1e-6 {
                format!("  {:.2}x", game.rate())
            } else {
                String::new()
            };
            tr!("Playing{stars}{rate}", "プレイ中{stars}{rate}", "Играет{stars}{rate}"; [] [stars, rate])
        };
        let doing = if game.replay_of().is_none() {
            journey_presence(state, doing)
        } else {
            doing
        };
        Some((label, doing))
    }

    fn presence_first(&self) -> bool {
        true
    }

    fn song_play(&self) -> Option<(usize, Option<f64>)> {
        Some((self.entry, self.from))
    }

    fn song_play_end(&self) -> Option<f64> {
        self.to
    }

    fn holds_game(&self) -> bool {
        true
    }

    fn map_entry(&self) -> Option<usize> {
        Some(self.entry)
    }

    fn in_song(&self) -> bool {
        true
    }

    fn dims_background(&self) -> bool {
        true
    }

    fn closes_main_menu(&self) -> bool {
        true
    }

    fn shows_own_background(&self) -> bool {
        true
    }

    fn key(&mut self, state: &mut State, key: Key) {
        let Key {
            code,
            repeat,
            window,
            ..
        } = key;
        let watching = state
            .play
            .as_deref()
            .is_some_and(|g| state.watching_play(g));
        if let Some(game) = state.play.as_deref() {
            if game.paused().is_some() {
                if !repeat
                    && !state.cfg.keys.contains(&code)
                    && !state.handle_global_key(code, window)
                {
                    state.pause_key(code);
                }
                return;
            }
            // Drum keys never come here: `State::key_inner` gives them to the game first.
            if watching && matches!(code, KeyCode::ArrowUp | KeyCode::ArrowDown) {
                state.step_replay_speed(if code == KeyCode::ArrowUp { 1 } else { -1 });
                return;
            }
            if watching && matches!(code, KeyCode::ArrowLeft | KeyCode::ArrowRight) {
                let step = if state.modifiers_shift {
                    15_000.0
                } else {
                    5_000.0
                };
                let t = game.time()
                    + if code == KeyCode::ArrowRight {
                        step
                    } else {
                        -step
                    };
                state.seek_play(t);
                return;
            }
        }
        if repeat
            && !matches!(
                code,
                KeyCode::ArrowUp
                    | KeyCode::ArrowDown
                    | KeyCode::Backspace
                    | KeyCode::PageUp
                    | KeyCode::PageDown
            )
        {
            return;
        }
        if state.handle_global_key(code, window) {
            return;
        }
        match code {
            KeyCode::KeyO => state.apply_live_offset(),
            KeyCode::Tab => state.toggle_map_info(),
            KeyCode::Escape | KeyCode::Space => {
                let Some(game) = state.play.as_deref_mut() else {
                    return;
                };
                match code {
                    // After the last note there's nothing left to pause: straight to the
                    // results.
                    KeyCode::Escape if game.skip_outro() => {}
                    KeyCode::Escape => game.pause(sound(&state.audio)),
                    KeyCode::Space if watching => game.toggle_held(sound(&state.audio)),
                    _ => {
                        game.skip(sound(&state.audio), state.play_offset);
                    }
                }
            }
            KeyCode::Backquote => {
                if !(state.journey.marathon.is_some()
                    && state.journey.in_play
                    && state.cfg.journey_hardcore)
                {
                    state.hold_retry();
                }
            }
            KeyCode::KeyR if state.modifiers_ctrl => {
                if !(state.journey.marathon.is_some()
                    && state.journey.in_play
                    && state.cfg.journey_hardcore)
                {
                    state.restart_map();
                }
            }
            // Journey's Non-stop / Marathon: veto the map up next, only while the up-next card is
            // actually visible (during breaks or near the end of the map).
            KeyCode::KeyN
                if state.playing_journey()
                    && state.cfg.journey_flow != crate::config::JourneyFlow::Off
                    && state.cfg.journey_up_next
                    && state.play.as_deref().is_some_and(|g| {
                        g.replay().is_none()
                            && g.paused().is_none()
                            && crate::screens::journey::up_next_due(&g.map().notes, g.time())
                    }) =>
            {
                state.journey_skip_upcoming()
            }
            _ => {}
        }
    }

    fn draw(&mut self, state: &mut State, canvas: &mut Canvas, frame: &Frame) -> Option<Scene> {
        let area_backdrop = state.area_backdrop(state.bg_brightness > 0.0);
        let marathon = state.journey.marathon.is_some() && state.journey.in_play;
        if marathon {
            // The maps after this one keep coming in (and downloading) meanwhile, and the next
            // one loads towards the end of this one.
            state.journey_tick_quiet();
            let near = state
                .play
                .as_deref()
                .filter(|g| g.replay().is_none())
                .and_then(|g| {
                    let last = g.map().notes.last()?;
                    Some((g.time(), last.end_time.max(last.time)))
                });
            if let Some((time, last)) = near {
                state.marathon_preload(time, last);
            }
        }
        // The speed the map after this one plays at, for its "Up next" card.
        let up_next_speed = state.journey_play_speed(1).0;
        let watching = state
            .play
            .as_deref()
            .is_some_and(|g| state.watching_play(g));
        let game = state.play.as_deref_mut()?;
        // A marathon doesn't wait out a song past its last note.
        if marathon
            && game.replay().is_none()
            && game.can_skip_outro()
            && game
                .map()
                .notes
                .last()
                .is_some_and(|n| game.time() >= n.end_time.max(n.time) + MARATHON_OUTRO_MS)
        {
            game.skip_outro();
        }
        let done = game.update(frame.now, sound(&state.audio), state.play_offset);
        if (state.auto || game.mods().has(mods::Mod::Autoplay)) && game.replay().is_none() {
            game.set_autoplay_style(state.cfg.autoplay);
            game.autoplay(sound(&state.audio));
        }
        if let Some(sm) = &mut state.smooth {
            if game.paused().is_some() {
                // A frozen clock isn't jitter; restart the frame-to-frame comparison on resume.
                sm.break_sequence();
            } else {
                let wall = frame.now.duration_since(state.started).as_secs_f64() * 1000.0;
                let shown = state
                    .frame_acquired
                    .unwrap_or(frame.now)
                    .duration_since(state.started)
                    .as_secs_f64()
                    * 1000.0;
                sm.sample(
                    wall,
                    game.raw_time(),
                    game.last_audio_ms(),
                    shown,
                    game.raw_time() + frame.visual_offset,
                );
            }
        }
        // Offset advice is for live play (and its line would sit on the replay timeline).
        game.view.show_offset_hint =
            state.cfg.show_offset_hint && state.cfg.show_map_info && !watching;
        game.view.replaying = watching;
        game.view.offset_key = state
            .cfg
            .hotkeys
            .get(keys::Hotkey::ApplyOffset)
            .map(keys::Chord::name);
        game.view.kiai_effects = state.cfg.kiai_effects;
        game.view.hidden = frame.hidden;
        game.view.hud = state.cfg.hud;
        game.view.hud_area = state.cfg.playfield_area;
        game.set_ur_scaled_hint(state.cfg.offset_hint_ur_scaled);
        game.set_visual_offset(frame.visual_offset);
        draw_game_area(
            canvas,
            &state.cfg,
            &mut state.frame_clip,
            &state.grip,
            &state.hover,
            area_backdrop,
            |c| {
                game.draw_playfield(c, game.scroll_speed());
            },
        );
        game.draw_hud_with_intro(canvas, state.touch_used || mobile::active());
        let up_next_target = if state.journey.active
            && state.journey.in_play
            && state.cfg.journey_flow != crate::config::JourneyFlow::Off
            && state.cfg.journey_up_next
            && game.replay().is_none()
            && game.paused().is_none()
            && crate::screens::journey::up_next_due(&game.map().notes, game.time())
        {
            1.0
        } else {
            0.0
        };
        if render::animations() {
            render::approach(
                &mut state.journey.up_next_alpha,
                up_next_target,
                canvas.dt_ms,
                65.0,
            );
            if (state.journey.up_next_alpha - up_next_target).abs() < 0.01 {
                state.journey.up_next_alpha = up_next_target;
            }
        } else {
            state.journey.up_next_alpha = up_next_target;
        }
        let up_next_alpha = state.journey.up_next_alpha;
        if up_next_alpha > 0.01 && game.paused().is_none() {
            let next = state.journey.queue.get(1).map(|q| &q.item);
            crate::screens::journey::draw_up_next(canvas, next, up_next_speed, up_next_alpha);
        }
        // A marathon's combo goes on from map to map. Keep the chip steadily visible during live
        // play (even at x0 after a miss) so it never flickers in and out.
        if marathon && let Some(m) = &mut state.journey.marathon {
            let st = game.stats();
            let own = game.replay().is_none()
                && !state.auto
                && !game.mods().has(mods::Mod::Autoplay)
                && !game.mods().unranked();
            let (before, now) = m.track_combo(st.combo, st.miss, own);
            crate::ura::marathon_combo(&state.cfg, before, now);
            if own && game.paused().is_none() {
                crate::screens::marathon::draw_combo_chip(canvas, now, up_next_alpha);
            }
        }
        if game.replay().is_none()
            && game.paused().is_none()
            && !frame.hidden.has(hud::Part::Spectators)
        {
            let names = state.social.spectators();
            game.placed_from(canvas, hud::Part::Spectators, [12.0, 276.0], |c| {
                social::draw_spectators(c, &names);
            });
        }
        if watching && game.paused().is_none() {
            if game.replay_timeline().is_none() {
                let misses = game.replay_misses();
                let replay_timeline = Some((difficulty::analyze(game.map()), misses));
                game.set_replay_timeline(replay_timeline);
            }
            state.replay_bar = Some(draw_replay_bar(
                canvas,
                game,
                state.replay_scrub.is_some(),
                state.replay_speed_wanted,
                &mut state.replay_bar_grow,
            ));
        }
        if let Some(plan) = &mut state.shots
            && plan.times.last().is_some_and(|&t| game.time() >= t)
        {
            let t = plan.times.pop().unwrap();
            self.out.capture = Some(format!("play-{t:.0}.png"));
        }
        if done
            && game.record()
            && self.from.is_none()
            && self.to.is_none()
            && !state.auto
            && game.replay().is_none()
            && state.editor_back.is_none()
        {
            record_clear_lamp(state, self.entry);
        }
        let game = state.play.as_deref_mut()?;
        if done && state.editor_back.is_some() {
            // A test play has no results: back to the editor.
            self.out.test_over = true;
        } else if done && !marathon && fail_restarts(&state.cfg, game) {
            // Failed plays aren't kept anyway: straight into the next try.
            self.out.fail_restart = true;
        } else if done {
            // Auto-save a cached Marathon map before recording the replay and spawning background
            // jobs (results_job, submit_score) so every path points to the permanent library folder
            // with no race on the temporary cache directory.
            let mut marathon_auto_saved = false;
            if marathon && state.cfg.journey_marathon_save && state.journey.playing_cached.is_some()
            {
                state.journey_save_current_with(false);
                marathon_auto_saved = state.journey.playing_cached.is_none();
            }
            let game = state.play.as_deref_mut()?;
            let title = results_title(&game.map().meta, self.from, self.to);
            let failed = game.failed();
            if game.failed_early() {
                if let Some(a) = &state.audio {
                    a.stop();
                }
                state.preview.invalidate_audio();
            }
            let mut results = Results::new(title, game.stats().clone(), game.windows());
            results.set_mods(game.mods(), game.rate());
            results.seed = Some(game.seed());
            results.watched = game.replay_of().clone();
            results.failed = failed;
            // The player's own play, logged in: they can say whether the map is for them.
            let own = game.replay().is_none()
                && !state.auto
                && !game.mods().has(mods::Mod::Autoplay)
                && state.editor_back.is_none();
            // TJA charts stay on this computer: nobody to tell.
            if own && !state.cfg.online_token.is_empty() && !state.library[self.entry].is_tja() {
                let e = &state.library[self.entry];
                results.vote_on = Some(online::PlayedMap {
                    hash: e.hash(),
                    name: e.label(),
                    set_id: e.set_id(),
                });
            }
            // The song plays on under the results (not after a fail that stopped it),
            // from the preview point again once it ends.
            if !game.failed_early() && state.audio.is_some() {
                let preview = game.map().meta.preview_time;
                let again = if preview >= 0.0 {
                    game.track_at(preview)
                } else {
                    game.track_at(game.end_time()) * 0.4
                };
                results.music = game::Song::into_any(game.track().clone())
                    .downcast::<audio::Track>()
                    .ok()
                    .map(|t| (t, again.max(0.0)));
            }
            let e = &state.library[self.entry];
            let play = pp::Play {
                great: game.stats().great,
                ok: game.stats().ok,
                miss: game.stats().miss,
                max_combo: game.stats().max_combo,
                rate: game.rate(),
                mods: game.mods(),
                scroll_speed: game.scroll_speed(),
                seed: game.seed(),
                half: game.half(),
            };
            results.no_pp = if state.library[self.entry].is_tja() {
                Some("TJA charts give no pp")
            } else if game.mods().has(mods::Mod::OdOverride) {
                Some("OD Override gets no pp")
            } else if game.mods().unranked() {
                Some("Autoplay gets no pp")
            } else if game.mods().in_rework() {
                Some("mods being reworked give no pp for now")
            } else if failed {
                Some("failed plays get no pp")
            } else if self.from.is_some() || self.to.is_some() {
                Some("practice plays get no pp")
            } else if map_gives_pp(
                &state.library[self.entry],
                &state.pp_verdict,
                &state.set_status,
                &state.db_status,
                &state.select.server_loved,
            ) == Some(false)
            {
                Some("only ranked and loved maps give pp")
            } else {
                results.job = Some(results_job(e.path.clone(), play, None, None));
                None
            };
            let mut submit_key = None;
            if game.record() {
                if failed {
                    let e = &state.library[self.entry];
                    let replay =
                        build_replay(&state.cfg.mp_name, state.cfg.rate_keep_pitch, e, game);
                    // Only until the next fail, unless the player keeps it: a failed play never
                    // ranks or goes online.
                    match scores::save_last_failed(&replay) {
                        Ok(file) => {
                            results.replay = Some(file);
                            results.keep_replay = true;
                        }
                        Err(e) => eprintln!("couldn't save the failed play's replay: {e}"),
                    }
                } else {
                    let ranked_play =
                        self.from.is_none() && self.to.is_none() && !game.mods().unranked();
                    if let Some(settled) = settle_passed_play(
                        state,
                        self.entry,
                        frame.visual_offset,
                        state.journey.in_play,
                        ranked_play,
                    ) {
                        results.pp = settled.pp.filter(|_| results.no_pp.is_none());
                        if settled.pp.is_none() && results.no_pp.is_none() {
                            results.no_pp = Some("the map couldn't be rated");
                        }
                        results.total_due = settled.submit_key.is_some();
                        submit_key = settled.submit_key;
                        results.replay = settled.replay_file;
                        results.rank = settled.rank;
                    }
                }
            }
            // A marathon has no results: on to the next map.
            if marathon {
                let game = state.play.as_deref()?;
                let st = game.stats();
                let item = state.journey.current().map(|q| q.item.clone());
                let play = item.map(|item| crate::journey::MarathonPlay {
                    item,
                    outcome: if failed {
                        crate::journey::MarathonOutcome::Failed
                    } else {
                        crate::journey::MarathonOutcome::Passed
                    },
                    accuracy: st.accuracy(),
                    max_combo: st.max_combo,
                    misses: st.miss,
                    pp: results.pp,
                    vote_on: results.vote_on.clone(),
                    vote: None,
                    cached: state.journey.playing_cached.clone(),
                    saved: marathon_auto_saved,
                });
                return Some(state.marathon_after_play(play, failed));
            }
            return Some(ResultsScreen::scene_slice(
                Box::new(results),
                self.entry,
                self.from,
                self.to,
                submit_key,
            ));
        }
        None
    }
}

/// Outcome of keeping and optionally submitting a passed play.
pub(crate) struct SettledPlay {
    pub(crate) pp: Option<f64>,
    pub(crate) replay_file: Option<PathBuf>,
    pub(crate) rank: Option<(usize, usize)>,
    pub(crate) submit_key: Option<String>,
}

/// Starts background play-mark and pp preparation for an eligible play, or clears any stale ones.
pub(crate) fn prepare_score_work(state: &mut State, entry: usize, game: &Play, eligible: bool) {
    state.play_mark = (eligible
        && state.play_marks
        && !state.cfg.online_token.is_empty()
        && entry < state.library.len())
    .then(|| {
        request_play_mark(
            state.cfg.online_server.clone(),
            state.cfg.online_token.clone(),
            state.library[entry].hash(),
            game.rate(),
        )
    });
    let mods = game.mods();
    state.pp_prepared = if eligible && pp::gives_pp(mods) && entry < state.library.len() {
        let path = state.library[entry].path.clone();
        let play = pp::Play {
            great: 0,
            ok: 0,
            miss: 0,
            max_combo: 0,
            rate: game.rate(),
            mods,
            scroll_speed: game.scroll_speed(),
            seed: game.seed(),
            half: game.half(),
        };
        Job::spawn_below_normal(move || pp::prepare(&path, &play))
    } else {
        Job::idle()
    };
}

/// None when the server didn't answer with one.
fn request_play_mark(
    server: String,
    token: String,
    map: u64,
    rate: f64,
) -> Receiver<Option<String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mark = match online::call(&server, online::Request::PlayMark { token, map, rate }) {
            Ok(online::Reply::PlayMark { mark }) => Some(mark),
            _ => None,
        };
        let _ = tx.send(mark);
    });
    rx
}

/// Records the clear lamp for `State::play` on `entry` when its mods are clear-eligible.
pub(crate) fn record_clear_lamp(state: &mut State, entry: usize) {
    let Some(game) = state.play.as_deref() else {
        return;
    };
    let Some(e) = state.library.get(entry) else {
        return;
    };
    if crate::clears::eligible(game.mods())
        && let Some(lamp) = crate::clears::Lamp::of(
            game.failed(),
            game.stats().great,
            game.stats().ok,
            game.stats().miss,
        )
    {
        state.select.clears.record(e.hash(), lamp);
    }
}

fn build_replay(player: &str, keep_pitch: bool, e: &Entry, game: &mut Game) -> scores::Replay {
    let st = game.stats();
    scores::Replay {
        version: scores::new_version(),
        map_hash: e.hash(),
        map_path: e.path.to_string_lossy().into_owned(),
        map_label: e.label(),
        player: player.to_string(),
        date: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        rate: game.rate(),
        keep_pitch,
        anti_mash: true,
        mods: game.mods().list(),
        scroll_speed: game.scroll_speed(),
        score: st.score,
        accuracy: st.accuracy(),
        max_combo: st.max_combo,
        great: st.great,
        ok: st.ok,
        miss: st.miss,
        ur: st.unstable_rate(),
        inputs: game.take_inputs(),
        seed: game.seed(),
        timeline: game.take_timeline(),
    }
}

/// Saves a passed play's local replay, calculates its pp, and submits it online when ranked and
/// logged in.
pub(crate) fn settle_passed_play(
    state: &mut State,
    entry: usize,
    visual_offset: f64,
    from_journey: bool,
    ranked_play: bool,
) -> Option<SettledPlay> {
    let player = state.cfg.mp_name.clone();
    let keep_pitch = state.cfg.rate_keep_pitch;
    let (path, set_id, is_tja, replay, artist, title, version, roll_ticks, played_ms, game_mods) = {
        let e = state.library.get(entry)?;
        let game = state.play.as_deref_mut()?;
        let replay = build_replay(&player, keep_pitch, e, game);
        let m = &game.map().meta;
        (
            e.path.clone(),
            e.set_id(),
            e.is_tja(),
            replay,
            m.artist.clone(),
            m.title.clone(),
            m.version.clone(),
            game.stats().roll_ticks,
            game.played_ms() as u64,
            game.mods(),
        )
    };
    let finished = replay.pp_play();
    let prepared = state
        .pp_prepared
        .wait()
        .flatten()
        .filter(|ready| ready.is_for(&finished));
    let pp = match prepared {
        Some(ready) => ready.breakdown(&finished).map(|b| b.pp),
        None => pp::play_pp(&path, &finished),
    };
    if ranked_play {
        crate::ura::whole_play(&state.cfg, replay.accuracy);
    }
    // Whole plays go to the online leaderboards too, when logged in; TJA charts'
    // only to a server with TJA boards, else they stay on this computer.
    let submitted =
        ranked_play && !state.cfg.online_token.is_empty() && (!is_tja || state.tja_boards);
    let submit_key = if submitted {
        let key = score_outbox::new_key();
        let mut waiting_mark = state.play_mark.take();
        let play_mark = match waiting_mark.as_ref().map(Receiver::try_recv) {
            Some(Ok(mark)) => {
                waiting_mark = None;
                mark
            }
            _ => None,
        };
        let play = online::ScoreSubmit {
            map: net::MapInfo {
                hash: replay.map_hash,
                artist,
                title,
                version,
                rate: replay.rate,
                from: None,
                set_id,
                mods: replay.mods.clone(),
                multiverse: None,
                shapeshift: None,
                seed: (replay.seed != 0).then_some(replay.seed),
                defense: None,
                stats: None,
                host_mods: false,
                freestyle: false,
            },
            score: replay.score,
            accuracy: replay.accuracy,
            max_combo: replay.max_combo,
            great: replay.great,
            ok: replay.ok,
            miss: replay.miss,
            pp,
            date: replay.date,
            replay_version: replay.version,
            inputs: replay.inputs.clone(),
            rolls: Some(roll_ticks),
            operation_key: Some(key.clone()),
            tja: None,
            from_journey,
            timeline: replay.timeline.clone(),
            play_mark,
            stars: None,
            pp_version: online::PP_VERSION,
            scroll_speed: Some(replay.scroll_speed),
            play_ms: Some(played_ms),
            md5: None,
            timing: {
                let (latency_ms, reported_latency_ms) = state
                    .audio
                    .as_ref()
                    .map(|a| a.latencies_ms())
                    .unwrap_or_default();
                let pace = if state.cfg.vsync_compensation && state.present == PresentChoice::Fifo {
                    state.pace_shift_ms
                } else {
                    0.0
                };
                Some(online::PlayTiming {
                    os: std::env::consts::OS.into(),
                    present: state.present.name().into(),
                    offset_ms: state.play_offset,
                    visual_lead_ms: visual_offset - pace,
                    latency_ms,
                    reported_latency_ms,
                })
            },
        };
        let unsent = score_outbox::Unsent {
            server: state.cfg.online_server.clone(),
            player: state.cfg.online_user.clone(),
            queued: score_outbox::unix_now(),
            play: play.fit(),
            prepare_from: Some(path.into_os_string()),
        };
        state.score_outbox.push(unsent.clone());
        state.submits.push(submit_score(
            unsent,
            state.cfg.online_token.clone(),
            waiting_mark,
            false,
        ));
        // Counted with the play itself.
        state.playing = None;
        state
            .online_boards
            .remove(&(replay.map_hash, game_mods.relax()));
        Some(key)
    } else {
        state.play_mark = None;
        None
    };
    let mut replay_file = None;
    let mut rank = None;
    match scores::save(&replay, pp) {
        Ok(row) => {
            let file = row.file.clone();
            state.scores.push(row);
            let all = scores::top(
                &state.scores,
                replay.map_hash,
                usize::MAX,
                game_mods.relax(),
            );
            let pos = all.iter().position(|r| r.file == file).map(|p| p + 1);
            rank = pos.map(|r| (r, all.len()));
            replay_file = Some(file);
        }
        Err(e) => eprintln!("couldn't save the replay: {e}"),
    }
    Some(SettledPlay {
        pp,
        replay_file,
        rank,
        submit_key,
    })
}
