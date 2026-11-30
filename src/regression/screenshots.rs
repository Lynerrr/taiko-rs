use super::{harness::*, maps};
use crate::screens::select::song_select::{background_arrive, background_lean};
use crate::*;

fn receive_shot(state: &mut State) {
    let (sender, receiver) = mpsc::channel();
    sender.send(Ok((2, 2, vec![255; 16]))).unwrap();
    state.shot_view = Some(ShotView {
        rx: Job::from_receiver(receiver),
    });
    state.poll_shots();
    assert!(!state.shot_view.as_ref().unwrap().rx.is_busy());
    assert!(state.preview.bg_upload.as_ref().unwrap().is_some());
}

#[test]
fn chat_screenshots_stay_sharp_and_still_over_song_select() {
    let songs = Songs::new("screenshot-select", &[maps::basics()]);
    let cfg = Config {
        animations: true,
        ..config()
    };
    let mut state = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut state, &mut now);
    frame(&mut state, now);
    state.select.legacy = false;
    state.select.classic = false;
    state.select.parallax = [12.0, -8.0];
    let blur = state.background_blur();
    let pan = background_lean(&state);
    let arrive = background_arrive(&state);
    assert_eq!(blur, 1.0);
    assert_ne!(pan, [0.0; 3]);
    assert!(arrive > 0.0);
    receive_shot(&mut state);
    let mut canvas = Canvas::default();
    state.draw_shot_view(&mut canvas);
    assert_eq!(state.bg_brightness, 1.0);
    assert_eq!(
        state.background_blur(),
        0.0,
        "the screenshot uses the sharp image planes"
    );
    assert_eq!(
        background_lean(&state),
        [0.0; 3],
        "the screenshot must not follow the pointer"
    );
    assert_eq!(
        background_arrive(&state),
        0.0,
        "the screenshot must not inherit song-select zoom"
    );
    assert!(canvas.blur.is_none());
    assert!(state.frame_clip.is_none());
    state.close_shot();
    assert_eq!(state.background_blur(), blur);
    assert_eq!(background_lean(&state), pan);
    assert_eq!(background_arrive(&state), arrive);
}

#[test]
fn screenshots_ignore_idle_blur_in_every_song_list_layout() {
    let songs = Songs::new("screenshot-idle", &[maps::basics()]);
    let mut state = state_with(config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut state, &mut now);
    state
        .idle
        .update(now + Duration::from_secs(120), 1600.0, true, 1);
    assert_eq!(state.idle.amount(), 1.0);
    for (legacy, classic) in [(false, false), (true, false), (false, true)] {
        state.select.legacy = legacy;
        state.select.classic = classic;
        assert_eq!(state.background_blur(), 1.0);
        receive_shot(&mut state);
        assert_eq!(state.background_blur(), 0.0);
        state.close_shot();
        assert_eq!(state.background_blur(), 1.0);
    }
}
