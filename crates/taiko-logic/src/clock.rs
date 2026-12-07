//! A continuous game clock slaved to the audio device.
//!
//! The audio callback position advances in steps (one step per buffer) and its timestamps
//! jitter by a fraction of a millisecond. Rendering notes straight from it produces visible
//! micro-stutter, so instead we free-run on the CPU's monotonic clock and steer gently toward
//! the audio position, snapping only on large errors (start, seek, underrun).

use std::time::{Duration, Instant};

const SNAP_THRESHOLD_MS: f64 = 40.0;
/// How quickly drift is corrected; long enough that buffer jitter is invisible.
const CORRECTION_TIME_CONSTANT_MS: f64 = 150.0;
/// Maximum time to hold at the start/seek position waiting for the first audio callback before
/// falling back to the CPU monotonic clock (prevents a permanent stall if audio output dies).
const AUDIO_WAIT_TIMEOUT_MS: f64 = 500.0;

pub struct GameClock {
    time: f64,
    at: Instant,
    synced: bool,
    /// Hold still until the first audio position arrives instead of running ahead and snapping back.
    wait_for_audio: bool,
    /// Time (ms) already spent holding for the first audio position.
    waited_ms: f64,
    /// The error of a reading too far off to steer toward, waiting for the next to confirm it. A
    /// lone bad timestamp (some Windows drivers report them) would otherwise throw the clock
    /// seconds ahead, and every note on the way would be missed before it came on screen.
    jump: Option<f64>,
}

impl GameClock {
    pub fn new(start_ms: f64, wait_for_audio: bool) -> Self {
        GameClock {
            time: start_ms,
            at: Instant::now(),
            synced: false,
            wait_for_audio,
            waited_ms: 0.0,
            jump: None,
        }
    }

    /// Advances to `now`, nudging toward the audio position if one is known.
    pub fn update(&mut self, now: Instant, audio_ms: Option<f64>) -> f64 {
        let dt = now.saturating_duration_since(self.at).as_secs_f64() * 1000.0;
        let predicted = self.time + dt;
        self.at = now;
        self.time = match audio_ms {
            Some(audio) => {
                let err = audio - predicted;
                let confirmed = self
                    .jump
                    .take()
                    .is_some_and(|e| (err - e).abs() <= SNAP_THRESHOLD_MS);
                if !self.synced {
                    self.synced = true;
                    // Never snap backwards by a small jitter on the first audio callback; let
                    // gentle steering absorb it over subsequent frames instead.
                    if audio < self.time && self.time - audio <= SNAP_THRESHOLD_MS {
                        self.time
                    } else {
                        audio
                    }
                } else if err.abs() > SNAP_THRESHOLD_MS && confirmed {
                    audio
                } else if err.abs() > SNAP_THRESHOLD_MS {
                    self.jump = Some(err);
                    predicted
                } else {
                    let k = 1.0 - (-dt / CORRECTION_TIME_CONSTANT_MS).exp();
                    // Never step backwards: a frame that shows notes moving the wrong way is worse
                    // than a few microseconds of extra drift.
                    (predicted + err * k).max(predicted - dt * 0.5)
                }
            }
            None if self.wait_for_audio && !self.synced => {
                self.waited_ms += dt;
                if self.waited_ms >= AUDIO_WAIT_TIMEOUT_MS {
                    self.wait_for_audio = false;
                    self.time + (self.waited_ms - AUDIO_WAIT_TIMEOUT_MS)
                } else {
                    self.time
                }
            }
            None => predicted,
        };
        self.time
    }

    /// Keeps the clock frozen (e.g. while paused): time stands still and `now` becomes the new
    /// reference so the pause duration is never counted.
    pub fn hold(&mut self, now: Instant) {
        self.at = now;
    }

    /// Clock reading at an arbitrary instant (e.g. when a key event arrived), without correction.
    pub fn at(&self, instant: Instant) -> f64 {
        let delta = if instant >= self.at {
            instant.duration_since(self.at).as_secs_f64()
        } else {
            -self.at.duration_since(instant).as_secs_f64()
        };
        self.time + delta * 1000.0
    }
}

/// With vsync, frames are shown exactly one refresh apart (or whole refreshes, when one came
/// too late), however unevenly the swapchain hands out images to draw them in: a little late or
/// early around each refresh, and right away after a slow frame (an image was free). Notes drawn
/// for the moment the image was handed out move by uneven steps on even refreshes: stutter.
/// This gives each frame a time on the refresh grid instead: one refresh after the last, whole
/// refreshes more when it really came late, following the real clock slowly.
///
/// The refresh it goes by is the one it sees, not the one it's told: the window system can name
/// another screen's (60 Hz while the window is on a 180 Hz one) or none at all (Wayland before
/// the window is shown: 60), and a grid of the wrong refresh makes notes leap and snap back.
pub struct VsyncPacer {
    /// The refresh interval (ms): the told one at first, then what the images show (and 59.94 Hz
    /// isn't 60).
    period: f64,
    /// The refresh it was told last (another one starts over).
    told_hz: f64,
    /// The last frame's time and when it got its image.
    last: Option<(Instant, Instant)>,
    /// The latest steps (ms) between images.
    steps: std::collections::VecDeque<f64>,
}

impl Default for VsyncPacer {
    fn default() -> Self {
        VsyncPacer {
            period: 1000.0 / 60.0,
            told_hz: 0.0,
            last: None,
            steps: Default::default(),
        }
    }
}

/// How many steps between images it takes to judge the refresh, and how many it's judged by once
/// there are (more average the jitter out finer).
const PACE_STEPS: usize = 24;
const PACE_STEPS_KEPT: usize = 120;

impl VsyncPacer {
    /// The time to draw a frame for that got its image at `acquired`, on a screen the window
    /// system says is `refresh_hz`.
    pub fn frame_time(&mut self, acquired: Instant, refresh_hz: f64) -> Instant {
        if refresh_hz != self.told_hz {
            // Another screen or mode: start over.
            self.told_hz = refresh_hz;
            self.period = 1000.0 / refresh_hz.clamp(24.0, 1000.0);
            self.last = None;
            self.steps.clear();
        }
        let ms = |a: Instant, b: Instant| {
            if a >= b {
                (a - b).as_secs_f64() * 1000.0
            } else {
                -((b - a).as_secs_f64() * 1000.0)
            }
        };
        let shift = |t: Instant, by: f64| {
            if by >= 0.0 {
                t + Duration::from_secs_f64(by / 1000.0)
            } else {
                t - Duration::from_secs_f64(-by / 1000.0)
            }
        };
        let Some((prev, prev_acquired)) = self.last else {
            self.last = Some((acquired, acquired));
            return acquired;
        };
        let step = ms(acquired, prev_acquired);
        if (0.5..250.0).contains(&step) {
            self.steps.push_back(step);
            if self.steps.len() > PACE_STEPS_KEPT {
                self.steps.pop_front();
            }
        }
        if let Some(seen) = self.seen_refresh() {
            if (seen - self.period).abs() > 0.15 * self.period {
                // The images come at another refresh than the one told: go by theirs, from
                // here.
                self.period = seen;
                self.last = Some((acquired, acquired));
                return acquired;
            }
            // And to the fraction of a millisecond (59.94 Hz isn't 60), gliding: what's seen
            // moves a little with each image's jitter.
            self.period += (seen - self.period) * 0.05;
        }
        let p = self.period;
        let mut t = shift(prev, p);
        let mut err = ms(acquired, t);
        if err > 0.5 * p {
            // Came late: the frame before stayed on screen for whole refreshes more.
            let n = (err / p).round();
            if n > 8.0 {
                // A stall (or the window was hidden): pick up from now.
                self.last = Some((acquired, acquired));
                return acquired;
            }
            t = shift(t, n * p);
            err -= n * p;
        }
        if err.abs() < 0.5 * p {
            // Near the grid: drift toward the real clock, slowly enough that its jitter doesn't
            // show. (An image handed out right away, after a slow frame, is still shown a refresh
            // after the one before: no pull toward it.)
            t = shift(t, 0.05 * err);
        } else if err < -2.0 * p {
            // Far ahead of the real clock: lost track.
            t = acquired;
        }
        self.last = Some((t, acquired));
        t
    }

    /// The refresh (ms) the images come at, once there are enough steps between them: the
    /// longest step most of the others are whole numbers of, refined to their mean. Below the
    /// screen's rate frames come one, two or more refreshes apart, and neither the median nor the
    /// mean of those is a refresh (40 fps on 60 Hz made a 25 ms grid that ran ahead of the clock
    /// and snapped back: notes stopping and stepping backwards). A slow frame and the quick image
    /// after it are multiples of nothing, and drop out.
    fn seen_refresh(&self) -> Option<f64> {
        if self.steps.len() < PACE_STEPS {
            return None;
        }
        let mut sorted: Vec<f64> = self.steps.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);
        // How many refreshes of `p` a step is, if it's close to a whole number of them.
        let whole = |s: f64, p: f64| {
            let n = (s / p).round();
            (n >= 1.0 && (s - n * p).abs() < 0.3 * p).then_some(n)
        };
        let need = sorted.len() * 3 / 4;
        let base = sorted
            .iter()
            .rev()
            .copied()
            .find(|&p| sorted.iter().filter(|&&s| whole(s, p).is_some()).count() >= need)?;
        // All of their time over the refreshes it took, each step's rounded: one image's jitter
        // is the next one's the other way and cancels, and a slow frame with the quick image
        // after it adds up to its whole refreshes.
        // The first guess can be the long end of jittery steps (a two-refresh step then reads
        // as one): count again by the better one until it settles.
        let time: f64 = sorted.iter().sum();
        let mut p = base;
        for _ in 0..4 {
            let refreshes: f64 = sorted.iter().map(|&s| (s / p).round()).sum();
            p = time / refreshes.max(1.0);
        }
        Some(p)
    }

    /// The refresh interval (ms) frames are paced to, once it's been seen (for the vsync
    /// compensation: the told one can be wrong).
    pub fn refresh_ms(&self) -> Option<f64> {
        self.seen_refresh().map(|_| self.period)
    }

    /// Out of vsync (a song in mailbox, menus in vsync): starts over at the next frame, still
    /// knowing the refresh it saw.
    pub fn reset(&mut self) {
        self.last = None;
    }
}

/// Frames a second, counted with the queue, from which a frame in it costs next to nothing.
const FAST_FPS: f64 = 2000.0;
/// Below this it's no longer fast, and without the queue a rate worth trying it from. Without
/// it the CPU and the GPU take turns every frame, so the rate there says little about the rate
/// queued: a DX12 fullscreen window at 1,900 fps without it ran at 4,700 with it.
const NOT_FAST_FPS: f64 = 1000.0;
/// How long a rate is counted over before it's believed.
const RATE_WINDOW: Duration = Duration::from_millis(500);
/// Whether frames are coming very fast, for the renderer's queue of them. Not with vsync: that has
/// a queue of its own.
#[derive(Default)]
pub struct FrameRate {
    /// Since when frames are counted, and how many so far.
    window: Option<(Instant, u32)>,
    fast: bool,
    /// The queue is on for a trial in this screen kind (`in_play`) and its rate isn't counted yet.
    trying: Option<bool>,
    /// Whether the queue has already been tried outside gameplay (`[0]`) or in gameplay (`[1]`)
    /// for the current window/cap configuration. Keeping this per screen kind (not per map start)
    /// avoids rebuilding the swapchain on every map entry or retry when a try didn't pay off.
    tried: [bool; 2],
    /// The frame cap of the last frame. A change of it earns a new try: the rate under a cap turns
    /// the queue off without saying it doesn't pay.
    cap: u32,
}

impl FrameRate {
    /// Allows a fresh queue trial after the window surface, size or resolution scale changes.
    pub fn on_surface_change(&mut self) {
        self.window = None;
        self.tried = [false; 2];
    }

    /// Counts a frame (`in_play` = gameplay vs menus), drawn under frame cap `cap` (0 = none);
    /// `held` is true while a temporary cap (pause menu, unfocused window) is holding the rate
    /// down. Returns the new answer when it changes.
    pub fn frame(
        &mut self,
        now: Instant,
        uncapped: bool,
        in_play: bool,
        cap: u32,
        held: bool,
    ) -> Option<bool> {
        if !uncapped {
            self.window = None;
            if let Some(slot) = self.trying.take() {
                // Left uncapped mode before the trial finished: drop the unproven queue and allow
                // a fresh try next time.
                self.fast = false;
                self.tried[usize::from(slot)] = false;
                return Some(false);
            }
            // In Fifo the swapchain already uses its own queue (`swapchain_frame_latency` ignores
            // `fast_frames`), so keeping a proven `fast` avoids rebuilding the swapchain 500 ms
            // into the next uncapped map.
            return None;
        }
        if held {
            // A temporary cap (pause menu or unfocused window) shouldn't tear down the frame
            // queue or re-arm a swapchain rebuild when gameplay resumes.
            self.window = None;
            return None;
        }
        if cap != self.cap {
            self.cap = cap;
            self.window = None;
            self.tried = [false; 2];
        }
        if cap > 0 && (cap as f64) < FAST_FPS {
            self.window = None;
            self.trying = None;
            return std::mem::take(&mut self.fast).then_some(false);
        }
        let (start, frames) = self.window.get_or_insert((now, 0));
        *frames += 1;
        let span = now.saturating_duration_since(*start);
        if span < RATE_WINDOW {
            return None;
        }
        let fps = *frames as f64 / span.as_secs_f64();
        self.window = None;
        let limit = if self.trying.take().is_some() {
            FAST_FPS
        } else {
            NOT_FAST_FPS
        };
        if self.fast {
            if fps < limit {
                self.fast = false;
                return Some(false);
            }
            return None;
        }
        let slot = usize::from(in_play);
        if fps >= NOT_FAST_FPS && !self.tried[slot] {
            self.tried[slot] = true;
            self.fast = true;
            self.trying = Some(in_play);
            return Some(true);
        }
        None
    }
}

/// Advances a fixed-grid frame deadline by one `period` (1 / cap) after finishing a frame at
/// `now`. If the frame already ran past the next slot (`next < now`), resyncs to `now` instead of
/// skipping ahead by an extra period (which turned a slight overrun into a 2x frame stall).
pub fn next_frame_deadline(last: Instant, now: Instant, period: Duration) -> Instant {
    let next = last + period;
    if next < now { now } else { next }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Frame times (ms from the first) for images handed out at `acquired` (ms).
    fn paced(acquired: &[f64]) -> Vec<f64> {
        let start = Instant::now();
        let mut p = VsyncPacer::default();
        acquired
            .iter()
            .map(|&a| {
                (p.frame_time(start + Duration::from_secs_f64(a / 1000.0), 60.0) - start)
                    .as_secs_f64()
                    * 1000.0
            })
            .collect()
    }

    #[test]
    fn frames_land_on_the_refresh_grid_however_unevenly_images_come() {
        let r = 1000.0 / 60.0;
        // Images handed out up to 3 ms either side of each refresh.
        let jitter = [0.0, 2.1, -1.4, 2.9, -2.6, 0.7, -0.3, 1.8, -2.9, 2.2];
        let acquired: Vec<f64> = (0..200)
            .map(|k| k as f64 * r + jitter[k % jitter.len()])
            .collect();
        let t = paced(&acquired);
        for w in t.windows(2).skip(1) {
            assert!((w[1] - w[0] - r).abs() < 0.25, "step {}", w[1] - w[0]);
        }
        // And still with the real clock.
        assert!((t[199] - acquired[199]).abs() < 3.0);
    }

    #[test]
    fn a_slow_frame_costs_one_refresh_and_the_quick_one_after_it_none() {
        let r = 1000.0 / 60.0;
        // Frame 10 comes a refresh and a half late; the next image is free at once.
        let mut acquired: Vec<f64> = (0..40).map(|k| k as f64 * r).collect();
        acquired[10] += 1.5 * r;
        for a in &mut acquired[11..] {
            *a += r;
        }
        acquired[11] = acquired[10] + 1.0;
        let t = paced(&acquired);
        let steps: Vec<f64> = t
            .windows(2)
            .map(|w| ((w[1] - w[0]) / r * 100.0).round() / 100.0)
            .collect();
        // One step of two refreshes (the frame shown twice), all the rest one.
        assert_eq!(
            steps.iter().filter(|&&s| (s - 2.0).abs() < 0.05).count(),
            1,
            "{steps:?}"
        );
        assert!(
            steps
                .iter()
                .all(|&s| (s - 1.0).abs() < 0.05 || (s - 2.0).abs() < 0.05),
            "{steps:?}"
        );
    }

    /// Frame times (ms from the first) for images handed out at `acquired` (ms), told the screen
    /// is `told_hz`.
    fn paced_told(acquired: &[f64], told_hz: f64) -> (Vec<f64>, VsyncPacer) {
        let start = Instant::now();
        let mut p = VsyncPacer::default();
        let t = acquired
            .iter()
            .map(|&a| {
                (p.frame_time(start + Duration::from_secs_f64(a / 1000.0), told_hz) - start)
                    .as_secs_f64()
                    * 1000.0
            })
            .collect();
        (t, p)
    }

    #[test]
    fn a_screen_other_than_the_one_told_still_steps_evenly() {
        // The window on a 180 Hz screen, told 60 Hz (another screen's, or none read: 60), and
        // the other way round: it used to leap a 60 Hz refresh a frame and snap back.
        for (real, told) in [(180.0, 60.0), (60.0, 180.0), (144.0, 60.0), (240.0, 144.0)] {
            let r = 1000.0 / real;
            let jitter = [0.0, 0.4, -0.3, 0.6, -0.5, 0.2];
            let acquired: Vec<f64> = (0..600)
                .map(|k| k as f64 * r + jitter[k % jitter.len()])
                .collect();
            let (t, p) = paced_told(&acquired, told);
            // Once it has seen a few dozen frames, every step is one of its refreshes.
            for (k, w) in t.windows(2).enumerate().skip(40) {
                assert!(
                    (w[1] - w[0] - r).abs() < 0.2,
                    "{real} Hz told {told}: step {k} is {}",
                    w[1] - w[0]
                );
            }
            assert!(
                (t[599] - acquired[599]).abs() < 2.0,
                "{real} Hz told {told}: drifted off"
            );
            assert!(
                (p.refresh_ms().unwrap() - r).abs() < 0.05,
                "{real} Hz told {told}"
            );
        }
    }

    #[test]
    fn a_game_drawing_every_other_refresh_still_steps_evenly() {
        // A 240 Hz screen, frames every second refresh: shown 2 refreshes apart, evenly.
        let r = 2.0 * 1000.0 / 240.0;
        let acquired: Vec<f64> = (0..400)
            .map(|k| k as f64 * r + if k % 2 == 0 { 0.3 } else { -0.3 })
            .collect();
        let (t, _) = paced_told(&acquired, 240.0);
        for w in t.windows(2).skip(40) {
            assert!((w[1] - w[0] - r).abs() < 0.2, "step {}", w[1] - w[0]);
        }
    }

    #[test]
    fn the_refresh_it_saw_outlasts_a_spell_out_of_vsync() {
        let r = 1000.0 / 180.0;
        let start = Instant::now();
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
        let mut p = VsyncPacer::default();
        for k in 0..60 {
            p.frame_time(at(k as f64 * r), 60.0);
        }
        // A song in mailbox, then vsync again: straight back on the 180 Hz grid.
        p.reset();
        let t0 = 10_000.0;
        let t: Vec<f64> = (0..10)
            .map(|k| (p.frame_time(at(t0 + k as f64 * r), 60.0) - start).as_secs_f64() * 1000.0)
            .collect();
        assert!(t.windows(2).all(|w| (w[1] - w[0] - r).abs() < 0.2), "{t:?}");
    }

    #[test]
    fn a_game_slower_than_the_screen_never_steps_back_or_runs_ahead() {
        // Below the refresh rate, frames come one or two refreshes apart, unevenly: 40 fps on
        // 60 Hz, 50 on 60, 100 on 144. The grid is the screen's refresh: times only go forward,
        // by whole refreshes, and stay with the real clock.
        for (hz, fps) in [(60.0, 40.0), (60.0, 50.0), (144.0, 100.0), (60.0, 45.0)] {
            let r = 1000.0 / hz;
            let jitter = [0.0, 0.6, -0.4, 0.9, -0.7, 0.3, -0.2];
            // Each frame is shown at the first refresh after it's ready.
            let mut acquired = Vec::new();
            let mut last: f64 = -r;
            for k in 0..900 {
                let ready = k as f64 * 1000.0 / fps;
                let shown = ((ready / r).ceil() * r).max(last + r);
                last = shown;
                acquired.push(shown + jitter[k % jitter.len()]);
            }
            let (t, p) = paced_told(&acquired, hz);
            for (k, w) in t.windows(2).enumerate().skip(40) {
                let step = (w[1] - w[0]) / r;
                assert!(
                    step > 0.9 && (step - step.round()).abs() < 0.1,
                    "{fps} fps on {hz} Hz: step {k} is {step:.2} refreshes"
                );
            }
            for (k, (a, b)) in t.iter().zip(&acquired).enumerate().skip(40) {
                assert!(
                    (a - b).abs() < 0.6 * r,
                    "{fps} fps on {hz} Hz: frame {k} {:.1} ms off",
                    a - b
                );
            }
            assert!(
                (p.refresh_ms().unwrap() - r).abs() < 0.05,
                "{fps} fps on {hz} Hz"
            );
        }
    }

    #[test]
    fn it_learns_a_refresh_a_little_off_the_nominal_one() {
        let r = 1000.0 / 59.94;
        let acquired: Vec<f64> = (0..3000).map(|k| k as f64 * r).collect();
        let t = paced(&acquired);
        assert!((t[2999] - t[2998] - r).abs() < 0.01);
        assert!((t[2999] - acquired[2999]).abs() < 1.0);
    }

    #[test]
    fn a_lone_bad_reading_is_ignored_but_a_real_jump_is_taken() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut c = GameClock::new(0.0, true);
        c.at = start;
        assert_eq!(c.update(at(10), Some(10.0)), 10.0);
        // One reading a minute ahead (e.g. the previous song's position): not believed.
        assert!((c.update(at(20), Some(60_000.0)) - 20.0).abs() < 1.0);
        assert!((c.update(at(30), Some(30.0)) - 30.0).abs() < 1.0);
        // Two that agree (a seek, or the audio carried on through a stall): snapped to.
        assert!((c.update(at(40), Some(5_040.0)) - 40.0).abs() < 1.0);
        assert_eq!(c.update(at(50), Some(5_050.0)), 5_050.0);
    }

    #[test]
    fn clock_falls_back_to_monotonic_time_when_audio_never_arrives_and_resyncs_later() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut c = GameClock::new(1_000.0, true);
        c.at = start;
        // Holds briefly while waiting for the first audio callback.
        assert_eq!(c.update(at(100), None), 1_000.0);
        assert_eq!(c.update(at(400), None), 1_000.0);
        // Once the wait timeout expires, advances smoothly instead of stalling forever.
        assert!((c.update(at(550), None) - 1_050.0).abs() < 0.1);
        assert!((c.update(at(650), None) - 1_150.0).abs() < 0.1);
        // If audio recovers later, the clock still syncs to the first audio position.
        assert_eq!(c.update(at(700), Some(1_220.0)), 1_220.0);
        assert!((c.update(at(750), Some(1_270.0)) - 1_270.0).abs() < 0.1);
    }

    #[test]
    fn first_audio_sync_does_not_step_backwards_on_small_jitter() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut c = GameClock::new(-1_532.0, true);
        c.at = start;
        assert_eq!(c.update(at(5), None), -1_532.0);
        // First audio reading arrives 2 ms behind the held start (e.g. small latency jitter):
        // must not snap backwards, then steers smoothly into sync.
        let mut prev = c.update(at(10), Some(-1_534.0));
        assert!(prev >= -1_532.0, "stepped backwards to {prev}");
        for step in 1..=20 {
            let t = c.update(at(10 + step * 5), Some(-1_534.0 + (step * 5) as f64));
            assert!(t >= prev, "stepped backwards: {prev} -> {t}");
            prev = t;
        }
        assert!((prev - (-1_534.0 + 100.0)).abs() < 1.5, "converged: {prev}");
    }

    /// `fps` frames a second for `secs`, from `t`, in gameplay: every answer it gave.
    fn run(r: &mut FrameRate, t: &mut Instant, fps: f64, secs: f64, uncapped: bool) -> Vec<bool> {
        on_screen(r, t, fps, secs, uncapped, true)
    }

    /// The same in gameplay (`in_play = true`) or menus (`in_play = false`).
    fn on_screen(
        r: &mut FrameRate,
        t: &mut Instant,
        fps: f64,
        secs: f64,
        uncapped: bool,
        in_play: bool,
    ) -> Vec<bool> {
        let step = Duration::from_secs_f64(1.0 / fps);
        (0..(fps * secs) as u32)
            .filter_map(|_| {
                *t += step;
                r.frame(*t, uncapped, in_play, 0, false)
            })
            .collect()
    }

    #[test]
    fn a_slow_rate_never_tries_the_queue() {
        let (mut r, mut t) = (FrameRate::default(), Instant::now());
        assert!(run(&mut r, &mut t, 500.0, 2.0, true).is_empty());
    }

    #[test]
    fn a_rate_held_back_without_the_queue_keeps_it_once_it_pays() {
        let (mut r, mut t) = (FrameRate::default(), Instant::now());
        assert_eq!(run(&mut r, &mut t, 1900.0, 0.6, true), [true]);
        assert!(run(&mut r, &mut t, 4700.0, 2.0, true).is_empty());
    }

    #[test]
    fn a_failed_try_in_play_does_not_retry_on_next_map_until_surface_changes() {
        let (mut r, mut t) = (FrameRate::default(), Instant::now());
        assert_eq!(
            on_screen(&mut r, &mut t, 1900.0, 1.2, true, true),
            [true, false]
        );
        // Subsequent maps and retries in gameplay don't rebuild the swapchain again.
        assert!(on_screen(&mut r, &mut t, 1900.0, 30.0, true, true).is_empty());
        // Menus still get their own single try if uncapped.
        assert_eq!(
            on_screen(&mut r, &mut t, 1900.0, 1.2, true, false),
            [true, false]
        );
        assert!(on_screen(&mut r, &mut t, 1900.0, 5.0, true, false).is_empty());
        // Returning to gameplay still does not retry until the surface/size/scale changes.
        assert!(on_screen(&mut r, &mut t, 1900.0, 5.0, true, true).is_empty());
        r.on_surface_change();
        assert_eq!(
            on_screen(&mut r, &mut t, 1900.0, 1.2, true, true),
            [true, false]
        );
    }

    #[test]
    fn a_cap_for_a_while_gives_the_queue_a_new_try() {
        let (mut r, mut t) = (FrameRate::default(), Instant::now());
        assert_eq!(on_screen(&mut r, &mut t, 5400.0, 1.2, true, true), [true]);
        let step = Duration::from_secs_f64(1.0 / 30.0);
        let unfocused: Vec<bool> = (0..60)
            .filter_map(|_| {
                t += step;
                r.frame(t, true, true, 30, false)
            })
            .collect();
        assert_eq!(unfocused, [false]);
        assert_eq!(on_screen(&mut r, &mut t, 4000.0, 1.2, true, true), [true]);
    }

    #[test]
    fn temporary_cap_pause_keeps_queue_without_rebuilding_on_resume() {
        let (mut r, mut t) = (FrameRate::default(), Instant::now());
        assert_eq!(on_screen(&mut r, &mut t, 5400.0, 1.2, true, true), [true]);
        let step = Duration::from_secs_f64(1.0 / 144.0);
        let paused: Vec<bool> = (0..288)
            .filter_map(|_| {
                t += step;
                r.frame(t, true, true, 144, true)
            })
            .collect();
        assert!(paused.is_empty());
        assert!(on_screen(&mut r, &mut t, 4000.0, 2.0, true, true).is_empty());
    }

    #[test]
    fn temporary_cap_after_failed_try_does_not_retry_on_resume() {
        let (mut r, mut t) = (FrameRate::default(), Instant::now());
        assert_eq!(
            on_screen(&mut r, &mut t, 1500.0, 1.2, true, true),
            [true, false]
        );
        let step = Duration::from_secs_f64(1.0 / 144.0);
        let paused: Vec<bool> = (0..288)
            .filter_map(|_| {
                t += step;
                r.frame(t, true, true, 144, true)
            })
            .collect();
        assert!(paused.is_empty());
        assert!(on_screen(&mut r, &mut t, 1500.0, 5.0, true, true).is_empty());
    }

    #[test]
    fn configured_cap_below_fast_fps_never_tries_queue() {
        let (mut r, mut t) = (FrameRate::default(), Instant::now());
        let step = Duration::from_secs_f64(1.0 / 1200.0);
        let changes: Vec<bool> = (0..3600)
            .filter_map(|_| {
                t += step;
                r.frame(t, true, true, 1200, false)
            })
            .collect();
        assert!(changes.is_empty());
    }

    #[test]
    fn a_rate_between_the_two_limits_keeps_the_queue() {
        let (mut r, mut t) = (FrameRate::default(), Instant::now());
        assert_eq!(run(&mut r, &mut t, 8000.0, 2.0, true), [true]);
        assert!(run(&mut r, &mut t, 1500.0, 2.0, true).is_empty());
        assert_eq!(run(&mut r, &mut t, 500.0, 2.0, true), [false]);
    }

    #[test]
    fn vsync_keeps_proven_queue_across_menu_and_next_map() {
        let (mut r, mut t) = (FrameRate::default(), Instant::now());
        assert_eq!(on_screen(&mut r, &mut t, 8000.0, 2.0, true, true), [true]);
        // Returning to song select with menu_vsync (Fifo) keeps the proven queue state.
        assert!(on_screen(&mut r, &mut t, 165.0, 1.0, false, false).is_empty());
        // Entering the next map starts with the queue already on, with no 500 ms rebuild.
        assert!(on_screen(&mut r, &mut t, 4000.0, 2.0, true, true).is_empty());
    }

    #[test]
    fn vsync_during_unproven_trial_drops_queue_and_rearms_try() {
        let (mut r, mut t) = (FrameRate::default(), Instant::now());
        // 0.6 s into map 1: trial starts, not yet confirmed.
        assert_eq!(on_screen(&mut r, &mut t, 1900.0, 0.6, true, true), [true]);
        // Quit to menu_vsync before the second 500 ms window finishes: drop unproven queue.
        assert_eq!(on_screen(&mut r, &mut t, 165.0, 0.2, false, false), [false]);
        // Next map gets a clean trial.
        assert_eq!(on_screen(&mut r, &mut t, 4000.0, 1.2, true, true), [true]);
    }

    #[test]
    fn frame_cap_keeps_grid_when_on_time() {
        let last = Instant::now();
        let period = Duration::from_secs_f64(1.0 / 340.0);
        let now = last + period / 2;
        assert_eq!(next_frame_deadline(last, now, period), last + period);
    }

    #[test]
    fn frame_cap_resyncs_without_extra_stall_when_late() {
        let last = Instant::now();
        let period = Duration::from_secs_f64(1.0 / 340.0);
        let now = last + period + Duration::from_micros(100);
        assert_eq!(next_frame_deadline(last, now, period), now);
    }
}
