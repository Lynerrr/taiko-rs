//! The results screen, and its work: its title, whether the map gives pp, submitting the
//! score and fetching a replay to show.

use super::screen::{Frame, Key, Screen};
use crate::*;

/// A play's results: the score, its numbers, and keys to play again, watch the replay or
/// make a video of it. Also a score opened from a leaderboard or a link (`results.opened`).
pub(crate) struct ResultsScreen {
    pub(crate) results: Box<Results>,
    pub(crate) submit_key: Option<String>,
    /// The map played.
    pub(crate) entry: usize,
    /// The map is no longer in the library (e.g. Songs folder changed in Settings).
    pub(crate) gone: bool,
    /// The map time the play started from (played again from there).
    pub(crate) from: Option<f64>,
    /// Optional practice end timestamp (played again up to there).
    pub(crate) to: Option<f64>,
    /// Journey's Non-stop holds on these results: the player is reading them.
    pub(crate) held: bool,
    /// When Non-stop's countdown last started over: a medal being shown holds it, and it
    /// counts from the medal's going (else from when the results came up).
    pub(crate) count_from: Option<Instant>,
}

impl ResultsScreen {
    pub(crate) fn scene(results: Box<Results>, entry: usize, from: Option<f64>) -> Scene {
        Self::scene_slice(results, entry, from, None, None)
    }

    pub(crate) fn scene_slice(
        results: Box<Results>,
        entry: usize,
        from: Option<f64>,
        to: Option<f64>,
        submit_key: Option<String>,
    ) -> Scene {
        Scene::Other(Box::new(ResultsScreen {
            results,
            submit_key,
            entry,
            gone: false,
            from,
            to,
            held: false,
            count_from: None,
        }))
    }
}

impl Screen for ResultsScreen {
    #[cfg(test)]
    fn name(&self) -> &'static str {
        "Results"
    }

    fn activity(&self) -> &'static str {
        "results"
    }

    fn presence(&self, state: &State) -> Option<(String, String)> {
        if self.gone {
            return None;
        }
        Some((
            state.library.get(self.entry)?.label(),
            super::play::journey_presence(
                state,
                tr!(
                    "Looking at the results",
                    "リザルトを見ています",
                    "Смотрит итоги"
                )
                .into(),
            ),
        ))
    }

    fn presence_first(&self) -> bool {
        true
    }

    fn top_bar(&self) -> bool {
        true
    }

    fn account_corner(&self) -> bool {
        true
    }

    fn closes_main_menu(&self) -> bool {
        true
    }

    fn idle_allowed(&self) -> bool {
        true
    }

    fn allows_settings(&self) -> bool {
        true
    }

    fn menu_screen(&self) -> Option<u8> {
        Some(2)
    }

    fn map_entry(&self) -> Option<usize> {
        (!self.gone).then_some(self.entry)
    }

    fn key_place(&self) -> Option<keys::Place> {
        Some(keys::Place::Results)
    }

    fn shows_own_background(&self) -> bool {
        true
    }

    fn opens_score_links(&self) -> bool {
        true
    }

    fn mouse_button(&mut self, state: &mut State, pressed: bool) -> bool {
        if !pressed
            || self.results.entrance_settled()
            || state.on_menu()
            || state.settings_ui.dropdown.is_some()
        {
            return false;
        }
        let (vx, vy) = state.mouse_virtual();
        if state
            .readout_rect
            .is_some_and(|r| vx >= r[0] && vx <= r[0] + r[2] && vy >= r[1] && vy <= r[1] + r[3])
        {
            return false;
        }
        if state.hit_at(vx, vy).is_none() {
            self.results.skip_entrance();
            return true;
        }
        false
    }

    fn key(&mut self, state: &mut State, key: Key) {
        let Key {
            code,
            repeat,
            window,
            ..
        } = key;
        if repeat && code != KeyCode::Backspace {
            return;
        }
        if state.handle_global_key(code, window) {
            return;
        }
        let results = &mut self.results;
        // Non-stop: looking through the results holds them up; Esc stops the run of maps.
        if !matches!(
            code,
            KeyCode::Enter
                | KeyCode::NumpadEnter
                | KeyCode::Escape
                | KeyCode::KeyL
                | KeyCode::KeyN
                | KeyCode::KeyS
        ) {
            self.held = true;
        }
        match code {
            KeyCode::Tab => results.next_tab(),
            KeyCode::KeyR if state.modifiers_ctrl => {
                if !self.gone && self.entry < state.library.len() {
                    state.retry_slice(self.entry, self.from, self.to);
                }
            }
            KeyCode::KeyL | KeyCode::KeyN if results.vote_on.is_some() => {
                let vote = if code == KeyCode::KeyL {
                    online::MapVote::Like
                } else {
                    online::MapVote::Dislike
                };
                if let Some((map, vote)) = results.toggle_vote(vote) {
                    state.send_vote(map, vote);
                    if vote == Some(online::MapVote::Like)
                        && state.playing_journey()
                        && state.cfg.journey_save_on_like
                        && state.journey.playing_cached.is_some()
                    {
                        state.journey_save_current();
                    }
                }
            }
            KeyCode::KeyS if state.playing_journey() => {
                state.journey_save_current();
            }
            KeyCode::KeyK if results.keep_replay => {
                if let Some(last) = results.replay.clone() {
                    match scores::keep_failed(&last) {
                        Ok(file) => {
                            results.replay = Some(file);
                            results.keep_replay = false;
                            state.toast(
                                tr!("replay saved", "リプレイを保存しました", "повтор сохранён").into(),
                            );
                        }
                        Err(e) => state.toast(tr!("can't save the replay: {e}", "リプレイを保存できません: {e}", "не удаётся сохранить повтор: {e}"; [] [e])),
                    }
                }
            }
            KeyCode::KeyV if results.replay.is_some() => {
                if let Some(file) = results.replay.clone() {
                    state.open_video_editor(&file);
                }
            }
            // A leaderboard score's results: Enter watches it too.
            _ if results.replay.is_some()
                && (code == KeyCode::KeyR
                    || (results.opened.is_some()
                        && matches!(code, KeyCode::Enter | KeyCode::NumpadEnter))) =>
            {
                if let Some(file) = results.replay.clone() {
                    state.watch_replay(&file);
                }
            }
            // Back to song select, the music playing on.
            _ if results.opened.is_some() => {
                if matches!(code, KeyCode::Escape | KeyCode::Backspace) {
                    state.scene = SongSelect::scene();
                }
            }
            KeyCode::Enter | KeyCode::NumpadEnter => {
                if state.playing_journey() {
                    state.journey_next_from_results(results.failed);
                    state.journey.autostart =
                        state.cfg.journey_flow == crate::config::JourneyFlow::Nonstop;
                } else if !self.gone && self.entry < state.library.len() {
                    state.retry_slice(self.entry, self.from, self.to);
                } else {
                    state.show_select();
                }
            }
            KeyCode::Escape => {
                // The map was played: leaving its results goes on with Journey, as Next does,
                // so it isn't left up to be skipped.
                if state.playing_journey() {
                    state.journey_next_from_results(results.failed);
                } else {
                    let path = (!self.gone)
                        .then(|| state.library.get(self.entry).map(|e| e.path.clone()))
                        .flatten();
                    state.show_select();
                    if let Some(path) = path {
                        state.select.select_path(&state.library, &path);
                    }
                }
            }
            _ => {}
        }
    }

    fn draw(&mut self, state: &mut State, canvas: &mut Canvas, frame: &Frame) -> Option<Scene> {
        let results = &mut self.results;
        results.poll();
        // Back to the preview point when the song ends, like osu!.
        if let (Some((track, again)), Some(a)) = (&results.music, &state.audio) {
            let end = track.frames() as f64 / a.rate as f64 * 1000.0;
            if a.position_ms(frame.now).is_some_and(|p| p > end - 30.0) {
                a.play(track.clone(), *again);
            }
        }
        results.journey = state.playing_journey();
        results.journey_save = state.journey.playing_cached.is_some();
        results.gone = self.gone;
        results.head = (!self.gone)
            .then(|| state.library.get(self.entry))
            .flatten()
            .map(|e| {
                let rate = results
                    .mods
                    .rate_override()
                    .map_or(results.rate.unwrap_or(1.0), |(r, _)| r);
                ui::Head {
                    title: e.title().to_string(),
                    artist: e.artist().to_string(),
                    version: e.meta.version.clone(),
                    creator: e.meta.creator.clone(),
                    level: e.meta.level,
                    // The played mods' and speed's, once the breakdown has them.
                    stars: results
                        .breakdown
                        .map(|b| b.stars as f32)
                        .or_else(|| state.stars.get(self.entry, rate)),
                    status: state.map_status(self.entry),
                    liked: state.select.is_liked(e),
                    picture: preview::background_path(e),
                }
            });
        results.part = results_part(self.from, self.to);
        results.nonstop = None;
        let mut next = false;
        if results.journey
            && state.cfg.journey_flow == crate::config::JourneyFlow::Nonstop
            && !self.held
            && results.opened.is_none()
        {
            // A medal earned by the play is shown whole before the next map: started over it,
            // the map had it hiding the notes and taking the drum keys.
            if state.unlock.busy() {
                self.count_from = Some(frame.now);
            }
            let from = self.count_from.unwrap_or(results.shown);
            let waited = frame.now.saturating_duration_since(from);
            let left = NONSTOP_RESULTS.saturating_sub(waited);
            next = left.is_zero();
            let done = waited.as_secs_f32() / NONSTOP_RESULTS.as_secs_f32();
            results.nonstop = Some((done.min(1.0), left.as_secs_f32().ceil() as u32));
        }
        if crate::season::is_new_year() {
            let elapsed_ms = frame
                .now
                .saturating_duration_since(results.shown)
                .as_secs_f32()
                * 1000.0;
            crate::season::draw_snow(canvas, elapsed_ms, 0.0, 0.65);
        }
        results.draw(canvas);
        if crate::season::is_new_year() && !results.failed && results.stats.miss == 0 {
            let k = frame
                .now
                .saturating_duration_since(results.shown)
                .as_secs_f32()
                / 1.2;
            if k < 1.0 && render::animations() {
                crate::season::draw_festive_burst(
                    canvas,
                    canvas.width * 0.24,
                    render::VIRTUAL_HEIGHT * 0.34,
                    k,
                    72.0,
                    0.9,
                );
            }
        }
        if next {
            let failed = results.failed;
            state.journey_next_from_results(failed);
            state.journey.autostart = true;
        }
        None
    }
}

/// How long Journey's Non-stop shows a play's results before the next map.
const NONSTOP_RESULTS: std::time::Duration = std::time::Duration::from_secs(5);

pub(crate) enum Sent {
    Answered(Result<online::Reply, String>),
    Unanswered(String),
}

pub(crate) struct Submission {
    pub(crate) key: String,
    pub(crate) again: bool,
    stage: SubmitStage,
}

enum SubmitStage {
    Preparing(Receiver<score_outbox::Unsent>, String),
    Sending(Receiver<Sent>),
}

impl Submission {
    #[cfg(test)]
    pub(crate) fn disconnected_retry(key: String) -> Self {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        Self {
            key,
            again: true,
            stage: SubmitStage::Sending(rx),
        }
    }

    pub(crate) fn poll(
        &mut self,
        outbox: &mut score_outbox::Outbox,
    ) -> Result<Sent, mpsc::TryRecvError> {
        match &self.stage {
            SubmitStage::Preparing(rx, token) => {
                let unsent = rx.try_recv()?;
                outbox.prepared(unsent.clone());
                self.stage = SubmitStage::Sending(send_play(unsent, token.clone()));
                Err(mpsc::TryRecvError::Empty)
            }
            SubmitStage::Sending(rx) => rx.try_recv(),
        }
    }
}

const PLAY_MARK_WAIT: Duration = Duration::from_secs(5);

/// Sends a play to the online leaderboards on a background thread, with a key of its own so
/// it can go again should the server not answer.
pub(crate) fn submit_score(
    mut unsent: score_outbox::Unsent,
    token: String,
    play_mark: Option<Receiver<Option<String>>>,
    again: bool,
) -> Submission {
    let key = unsent.key().to_owned();
    let stage = if let Some(path) = unsent.prepare_from.take().map(PathBuf::from) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let play = &mut unsent.play;
            if let Some(answer) = play_mark {
                play.play_mark = answer.recv_timeout(PLAY_MARK_WAIT).ok().flatten();
            }
            if crate::tja_maps::is_course(&path) {
                play.tja = crate::tja_maps::board(&path);
            } else {
                play.stars = stars::star_rating_played(
                    &path,
                    play.map.rate,
                    mods::Mods::from_list(&play.map.mods),
                    play.scroll_speed.unwrap_or(1.0),
                    play.map.seed.unwrap_or(0),
                    mods::HalfRule::of_pp_version(play.pp_version),
                );
                play.md5 = std::fs::read(&path)
                    .ok()
                    .map(|bytes| download::md5_hex(&bytes));
            }
            let _ = tx.send(unsent);
        });
        SubmitStage::Preparing(rx, token)
    } else {
        SubmitStage::Sending(send_play(unsent, token))
    };
    Submission { key, again, stage }
}

fn send_play(unsent: score_outbox::Unsent, token: String) -> Receiver<Sent> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let request = online::Request::SubmitScore {
            token,
            play: Box::new(unsent.play),
        };
        let sent = match online::exchange(&unsent.server, request) {
            Ok((online::Reply::Error(error), _)) if online::try_later(&error) => {
                Sent::Unanswered(error)
            }
            Ok((online::Reply::Error(error), _)) => Sent::Answered(Err(error)),
            Ok((reply, _)) => Sent::Answered(Ok(reply)),
            Err(error) => Sent::Unanswered(error),
        };
        let _ = tx.send(sent);
    });
    rx
}

pub(crate) fn results_title(m: &beatmap::Meta, from: Option<f64>, to: Option<f64>) -> String {
    let part = results_part(from, to).map_or_else(String::new, |p| format!("  {p}"));
    // A TJA chart says so: its scores stay on this computer.
    let tja = if matches!(m.windows, beatmap::WindowSource::Arcade { .. }) {
        "  · TJA"
    } else {
        ""
    };
    format!("{} - {} [{}]{part}{tja}", m.artist, m.title, m.version)
}

/// The part of a map practised, from `from` to `to` (None: all of it).
pub(crate) fn results_part(from: Option<f64>, to: Option<f64>) -> Option<String> {
    match (from, to) {
        (Some(f), Some(t)) => Some(format!("{} - {}", fmt_time(f), fmt_time(t))),
        (Some(f), None) => Some(format!("from {}", fmt_time(f))),
        (None, Some(t)) => Some(format!("to {}", fmt_time(t))),
        (None, None) => None,
    }
}

/// Whether plays on library map `e` give pp (only ranked, approved and loved ones do, as on
/// osu!): the online server's verdict (`pp_verdict`), else from the mirrors' status, else
/// osu!.db's; None when it isn't known.
pub(crate) fn map_gives_pp(
    e: &Entry,
    pp_verdict: &std::collections::HashMap<u32, bool>,
    set_status: &std::collections::HashMap<u32, Option<String>>,
    db_status: &std::collections::HashMap<PathBuf, u8>,
    server_loved: &ui::ServerLoved,
) -> Option<bool> {
    let Some(set) = e.set_id() else {
        return Some(false);
    };
    // Loved on the online server (the set, or this difficulty): it gives pp there.
    if ui::loved_here(server_loved, e) {
        return Some(true);
    }
    if let Some(&gives) = pp_verdict.get(&set) {
        return Some(gives);
    }
    if let Some(Some(s)) = set_status
        .get(&set)
        .filter(|s| s.as_deref() != Some(setstatus::MISSING))
    {
        return Some(matches!(s.as_str(), "ranked" | "approved" | "loved"));
    }
    db_status
        .get(&e.path)
        .filter(|&&s| s != 0)
        .map(|s| matches!(s, 4 | 5 | 7))
}

pub(crate) fn results_job(
    path: PathBuf,
    play: pp::Play,
    local: Option<PathBuf>,
    online: Option<(String, online::OnlineScore, String)>,
) -> Receiver<ui::Detail> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut d = ui::Detail {
            breakdown: pp::breakdown(&path, &play),
            ..Default::default()
        };
        let replay = match (local, online) {
            (Some(file), _) => scores::load_replay(&file).ok(),
            (None, Some((server, score, label))) => {
                match fetch_replay(&server, &score, &path, label) {
                    Ok((file, r)) => {
                        d.replay = Some(Ok(file));
                        Some(r)
                    }
                    Err(e) => {
                        d.replay = Some(Err(e));
                        None
                    }
                }
            }
            (None, None) => None,
        };
        if let Some(r) = &replay {
            d.seed = Some(r.seed);
            if r.seed != play.seed {
                d.breakdown = pp::breakdown(&path, &r.pp_play());
            }
        }
        d.stats = replay.and_then(|r| scores::simulate(&path, &r));
        let _ = tx.send(d);
    });
    rx
}

/// Gets an online score's replay from the server and keeps it as a replay file of our own.
fn fetch_replay(
    server: &str,
    score: &online::OnlineScore,
    map_path: &std::path::Path,
    map_label: String,
) -> Result<(PathBuf, scores::Replay), String> {
    if score.id == 0 {
        return Err(tr!(
            "the server doesn't keep replays yet",
            "このサーバーはまだリプレイを保存していません",
            "сервер пока не хранит повторы"
        )
        .into());
    }
    if let Some(file) = scores::online_replay_path(score.id).filter(|f| f.is_file())
        && let Ok(r) = scores::load_replay(&file)
    {
        return Ok((file, r));
    }
    let got = match online::call(server, online::Request::Replay { id: score.id }) {
        Ok(online::Reply::Replay(r)) => *r,
        Ok(_) => return Err(crate::lang::odd_reply()),
        // Servers from before replays don't know the request.
        Err(e) if e == "bad request" => {
            return Err(tr!(
                "the server doesn't hand out replays yet",
                "このサーバーはまだリプレイを配っていません",
                "сервер пока не отдаёт повторы"
            )
            .into());
        }
        Err(e) => return Err(e),
    };
    if got.version > scores::new_version() {
        return Err(tr!(
            "replay from a newer version",
            "新しいバージョンのリプレイです",
            "повтор из более новой версии"
        )
        .into());
    }
    let replay = scores::Replay {
        version: got.version,
        map_hash: score.map_hash,
        map_path: map_path.to_string_lossy().into_owned(),
        map_label,
        player: score.player.clone(),
        date: score.date,
        rate: score.rate,
        keep_pitch: true,
        anti_mash: true,
        mods: score.mods.clone(),
        scroll_speed: score.scroll_speed.unwrap_or(1.0),
        score: score.score,
        accuracy: score.accuracy,
        max_combo: score.max_combo,
        great: score.great,
        ok: score.ok,
        miss: score.miss,
        ur: 0.0,
        inputs: got.inputs,
        seed: got.map.seed.unwrap_or(0),
        timeline: None,
    };
    let file = scores::save_online(score.id, &replay)?;
    Ok((file, replay))
}
