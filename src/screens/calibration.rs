use super::screen::{Frame, Key, Screen};
use crate::game::Audio;
use crate::*;

const CHART_BEATS: u32 = 64;

pub(crate) struct Calibration {
    back: Box<Scene>,
    offset: Option<OffsetRun>,
}

struct OffsetRun {
    beat_ms: f64,
    hitsounds: bool,
    measure: calibrate::Measurement,
    first_beat: i64,
    checked_beat: i64,
    needs_more: bool,
    phase: Phase,
}

#[derive(Default)]
enum Phase {
    #[default]
    Measure,
    Pending {
        at: f64,
        offset_delta: f64,
    },
    Verify {
        offset_delta: f64,
        visual_delta: f64,
        original: bool,
    },
}

impl OffsetRun {
    fn new(beat_ms: f64) -> Self {
        Self {
            beat_ms,
            hitsounds: false,
            measure: calibrate::Measurement::default(),
            first_beat: i64::from(calibrate::COUNT_IN_BEATS),
            checked_beat: i64::MIN,
            needs_more: false,
            phase: Phase::Measure,
        }
    }

    fn reset_measure(&mut self, game: &Game, time: f64) {
        self.measure = calibrate::Measurement::default();
        self.first_beat = self
            .first_beat
            .max((time / self.beat_ms).floor() as i64 + 1);
        for (note, state) in game.map().notes.iter().zip(game.state()) {
            let beat = (note.time / self.beat_ms).round() as i64;
            if beat >= self.first_beat && state.judged().is_none() {
                self.first_beat = beat;
                break;
            }
        }
        self.checked_beat = i64::MIN;
        self.needs_more = false;
        self.phase = Phase::Measure;
    }

    fn offsets(&self) -> (f64, f64) {
        match self.phase {
            Phase::Verify {
                offset_delta,
                visual_delta,
                original: false,
            } => (offset_delta, visual_delta),
            _ => (0.0, 0.0),
        }
    }

    fn check_measurement(&mut self, game: &Game, now: Instant, play_offset: f64, early: bool) {
        if !matches!(self.phase, Phase::Measure) {
            return;
        }
        // Close the beat after its input window, including the chance to double-tap late.
        let close_ms = game.windows().miss.min(self.beat_ms / 2.0);
        let time = game.input_time(now, play_offset);
        let beat = if early {
            (time / self.beat_ms).round()
        } else {
            ((time - close_ms) / self.beat_ms).floor()
        } as i64;
        if !early {
            if self.checked_beat == beat {
                return;
            }
            self.checked_beat = beat;
        }
        let (beats, _, estimate) = self.measure.window(beat, play_offset);
        if early || beats == calibrate::MEASURE_BEATS {
            if let Some(estimate) = estimate {
                let phrase_ms = self.beat_ms * f64::from(calibrate::PHRASE_BEATS);
                self.phase = Phase::Pending {
                    at: (((time + play_offset) / phrase_ms).floor() + 1.0) * phrase_ms,
                    offset_delta: estimate.error_ms,
                };
            } else {
                self.needs_more = true;
            }
        }
    }

    fn press(
        &mut self,
        game: &mut Game,
        key: usize,
        at: Instant,
        audio: Option<&dyn Audio>,
        offset: f64,
    ) {
        let time = game.input_time(at, offset);
        let beat = (time / self.beat_ms).round() as i64;
        let hits = game.stats().errors.len();
        game.press(key, at, audio, offset);
        if matches!(self.phase, Phase::Measure)
            && beat >= self.first_beat
            && (time - beat as f64 * self.beat_ms).abs()
                < game.windows().miss.min(self.beat_ms / 2.0)
        {
            let stats = game.stats();
            let sample = (stats.errors.len() > hits)
                .then(|| (stats.errors[hits], stats.error_offsets[hits]));
            self.measure.press(beat, sample);
        }
    }

    fn renew_chart(
        &self,
        game: &mut Play,
        now: Instant,
        audio: Option<&dyn Audio>,
        offset: f64,
        verify_start_visual_offset: Option<f64>,
    ) {
        let time = game.raw_time() - offset;
        let close_ms = game.windows().miss.min(self.beat_ms / 2.0);
        let skip_before = if let Some(visual_offset) = verify_start_visual_offset {
            time + visual_offset.max(0.0) + self.beat_ms
        } else {
            let last_judged = game
                .map()
                .notes
                .iter()
                .zip(game.state())
                .rfind(|(_, state)| state.judged().is_some())
                .map_or(f64::NEG_INFINITY, |(note, _)| note.time);
            // Skip past the last judgement even when it lies exactly on the old cutoff.
            (time - close_ms).max(last_judged + self.beat_ms / 2.0)
        };
        let phrase = f64::from(calibrate::PHRASE_BEATS);
        let first = (time / (self.beat_ms * phrase)).floor().max(0.0) * phrase;
        let mut map = beatmap::calibration_map(self.beat_ms, 0, CHART_BEATS);
        map.shift(first * self.beat_ms);
        let mut next = Play::new(Game::with_mods(
            map,
            game.track().clone(),
            None,
            Mods::parse("NF"),
        ));
        next.continue_clock(game);
        if verify_start_visual_offset.is_none() && matches!(self.phase, Phase::Verify { .. }) {
            next.keep_hit_errors(game);
        }
        next.skip_to(skip_before);
        next.set_mute_hits(!self.hitsounds);
        next.view.show_hp = false;
        next.update(now, audio, offset);
        *game = next;
    }
}

impl Calibration {
    pub(crate) fn take_back(&mut self) -> Box<Scene> {
        std::mem::replace(&mut self.back, Box::new(SongSelect::scene()))
    }

    fn leave(&mut self, state: &mut State) {
        state.stop_audio();
        state.play = None;
        state.scene = *self.take_back();
    }
}

impl State {
    pub(crate) fn start_calibration_as(&mut self, vsync: bool) {
        if self.behind_settings().is_some_and(|prev| prev.is_play()) {
            self.toast(
                tr!(
                    "quit the song first to calibrate",
                    "調整するには先に曲をやめてください",
                    "сначала выйдите из песни"
                )
                .into(),
            );
            return;
        }
        self.stop_audio();
        let back = std::mem::replace(&mut self.scene, SongSelect::scene());
        let rate = self.audio.as_ref().map_or(48000, |audio| audio.rate);
        let beat_frames = audio::metronome_beat_frames(rate, 60000.0 / self.cfg.calibration_bpm);
        let beat_ms = beat_frames as f64 * 1000.0 / f64::from(rate);
        let beats = if vsync {
            calibrate::total_beats(beat_ms)
        } else {
            CHART_BEATS
        };
        let map = beatmap::calibration_map(beat_ms, calibrate::COUNT_IN_BEATS, beats);
        let mut track = audio::metronome(rate, beat_frames);
        if vsync {
            track.samples.fill(0.0);
        }
        let track = Arc::new(track);
        let mut game = Play::new(Game::with_mods(map, track.clone(), None, Mods::parse("NF")));
        if let Some(audio) = &self.audio {
            audio.play_loop(track, game.raw_time());
        }
        game.set_mute_hits(true);
        game.view.show_hp = false;
        self.play = Some(Box::new(game));
        self.scene = Scene::Other(Box::new(Calibration {
            back: Box::new(back),
            offset: (!vsync).then(|| OffsetRun::new(beat_ms)),
        }));
        self.refresh_play_offset();
    }

    pub(crate) fn finish_calibration(&mut self) {
        let Some(run) = self.scene.screen_mut::<Calibration>() else {
            return;
        };
        if run.offset.is_none() {
            let back = run.take_back();
            self.finish_vsync_calibration(back);
        }
    }

    fn finish_vsync_calibration(&mut self, back: Box<Scene>) {
        self.scene = SongSelect::scene();
        let Some(game) = self.play.take() else {
            return;
        };
        self.stop_audio();
        match calibrate::estimate(&game.stats().errors, self.cfg.vsync_tune_ms) {
            Some(estimate) if estimate.hits >= calibrate::MIN_HITS => {
                self.scene = screens::calibrate_done::CalibrateDone::scene(estimate, back);
            }
            _ => {
                self.scene = *back;
                self.toast(
                    tr!(
                        "calibration needs more hits",
                        "調整にはもっと叩く必要があります",
                        "для калибровки нужно больше ударов"
                    )
                    .into(),
                );
            }
        }
    }
}

impl Screen for Calibration {
    #[cfg(test)]
    fn name(&self) -> &'static str {
        "Calibrate"
    }

    fn activity(&self) -> &'static str {
        "calibration"
    }

    fn presence(&self, _state: &State) -> Option<(String, String)> {
        Some((
            tr!("Calibrating", "調整中", "Калибровка").into(),
            String::new(),
        ))
    }

    fn background_dim(&self) -> Option<f32> {
        Some(0.0)
    }

    fn top_bar(&self) -> bool {
        true
    }

    fn in_song(&self) -> bool {
        true
    }

    fn holds_game(&self) -> bool {
        true
    }

    fn calibration(&self) -> Option<bool> {
        Some(self.offset.is_none())
    }

    fn area_editable(&self) -> bool {
        true
    }

    fn keeps_preset_keys(&self) -> bool {
        true
    }

    fn key(&mut self, state: &mut State, key: Key) {
        let Key {
            code,
            repeat,
            at,
            window,
            ..
        } = key;
        let Some(game) = state.play.as_deref_mut() else {
            return;
        };
        let enter = matches!(code, KeyCode::Enter | KeyCode::NumpadEnter);
        if let Some(run) = &mut self.offset {
            let base = state.cfg.offset_ms;
            if !state.clicked_key
                && let Some(drum) = state.cfg.keys.iter().position(|&drum| drum == code)
            {
                if !repeat {
                    run.press(
                        game,
                        calibrate::centre_key(drum),
                        at,
                        sound(&state.audio),
                        base + run.offsets().0,
                    );
                }
                return;
            }
            if !repeat {
                match (&mut run.phase, code) {
                    (Phase::Measure | Phase::Pending { .. }, KeyCode::KeyM)
                        if state.cfg.volumes().1 > 0.0 =>
                    {
                        run.hitsounds = !run.hitsounds;
                        run.reset_measure(game, game.input_time(at, base));
                        game.set_mute_hits(!run.hitsounds);
                        game.clear_hit_errors();
                        return;
                    }
                    (Phase::Measure, _) if enter => {
                        run.check_measurement(game, at, base, true);
                        return;
                    }
                    (Phase::Pending { .. } | Phase::Verify { .. }, KeyCode::KeyR) => {
                        run.reset_measure(game, game.input_time(at, base));
                        game.clear_hit_errors();
                        return;
                    }
                    (Phase::Verify { original, .. }, KeyCode::Tab | KeyCode::Space) => {
                        *original = !*original;
                        game.clear_hit_errors();
                        return;
                    }
                    (
                        Phase::Verify {
                            offset_delta,
                            visual_delta,
                            original,
                        },
                        KeyCode::ArrowLeft | KeyCode::ArrowRight,
                    ) => {
                        let step = if code == KeyCode::ArrowRight {
                            1.0
                        } else {
                            -1.0
                        };
                        if state.modifiers_shift {
                            *visual_delta += step;
                        } else {
                            *offset_delta -= step;
                        }
                        *original = false;
                        game.clear_hit_errors();
                        return;
                    }
                    (
                        Phase::Verify {
                            offset_delta,
                            visual_delta,
                            ..
                        },
                        _,
                    ) if enter => {
                        let shown = state.cfg.shown_of_play(base + *offset_delta).round();
                        state.cfg.set_shown_offset(shown);
                        state.cfg.visual_offset_ms =
                            (state.cfg.visual_offset_ms + *visual_delta).clamp(-1000.0, 1000.0);
                        state.cfg.save();
                        self.leave(state);
                        state.refresh_play_offset();
                        state.toast(tr!(
                            "offset set to {:+.0} ms",
                            "オフセットを{:+.0} msにしました",
                            "смещение: {:+.0} мс";
                            [state.cfg.shown_offset() + 0.0] []
                        ));
                        return;
                    }
                    _ => {}
                }
            }
        } else if !state.clicked_key
            && let Some(drum) = state.cfg.keys.iter().position(|&drum| drum == code)
        {
            if !repeat {
                game.press(
                    calibrate::centre_key(drum),
                    at,
                    sound(&state.audio),
                    state.play_offset,
                );
            }
            return;
        }
        if repeat {
            return;
        }
        match code {
            KeyCode::Enter | KeyCode::NumpadEnter if self.offset.is_none() => {
                let back = self.take_back();
                state.finish_vsync_calibration(back);
            }
            KeyCode::Escape => self.leave(state),
            KeyCode::F11 => state.toggle_fullscreen(window),
            KeyCode::F12 => state.screenshot_due = true,
            KeyCode::KeyQ if state.modifiers_ctrl => state.ask_quit(),
            _ => {}
        }
    }

    fn draw(&mut self, state: &mut State, canvas: &mut Canvas, frame: &Frame) -> Option<Scene> {
        let backdrop = state.area_backdrop(state.bg_brightness > 0.0);
        let game = state.play.as_deref_mut()?;
        let audio = sound(&state.audio);
        let mut visual = frame.visual_offset;
        if let Some(run) = &mut self.offset {
            let base = state.cfg.offset_ms;
            game.update(frame.now, audio, base + run.offsets().0);
            run.check_measurement(game, frame.now, base, false);
            if let Phase::Pending { at, offset_delta } = run.phase
                && game.raw_time() >= at
            {
                run.phase = Phase::Verify {
                    offset_delta,
                    visual_delta: 0.0,
                    original: false,
                };
                run.renew_chart(game, frame.now, audio, base + offset_delta, Some(visual));
            } else if game.time() >= game.span().1 - run.beat_ms * 8.0
                && ((game.time() / run.beat_ms).fract() >= 0.5
                    || game.time() >= game.span().1 - run.beat_ms * 2.0)
            {
                run.renew_chart(game, frame.now, audio, base + run.offsets().0, None);
            }
            match run.phase {
                Phase::Measure | Phase::Pending { .. } => {
                    calibrate::draw_measure(
                        canvas,
                        game.time() >= (run.first_beat as f64 - 0.5) * run.beat_ms,
                        run.hitsounds && state.cfg.volumes().1 > 0.0,
                        run.measure.warmup_remaining(),
                        run.measure
                            .clean_hits((game.time() / run.beat_ms).round() as i64),
                        run.needs_more,
                        matches!(run.phase, Phase::Pending { .. }),
                    );
                    return None;
                }
                Phase::Verify { .. } => visual += run.offsets().1,
            }
        } else if game.update(frame.now, audio, state.play_offset) {
            state.calibration_over = true;
        }
        game.set_visual_offset(visual);
        draw_game_area(
            canvas,
            &state.cfg,
            &mut state.frame_clip,
            &state.grip,
            &state.hover,
            backdrop,
            |c| game.draw_playfield(c, state.cfg.scroll_speed),
        );
        if let Some(run) = &self.offset {
            let (offset, visual) = run.offsets();
            let current = state.cfg.shown_of_play(state.cfg.offset_ms + offset);
            let original = matches!(run.phase, Phase::Verify { original: true, .. });
            calibrate::draw_verify(
                canvas,
                game,
                current,
                state.cfg.visual_offset_ms + visual,
                original,
            );
        } else {
            game.draw_hud(canvas);
            calibrate::draw_by_sight(canvas, game, state.cfg.vsync_tune_ms);
        }
        None
    }
}
