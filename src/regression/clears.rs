use super::{
    flows,
    harness::{self, *},
    maps::{self, Player},
};
use crate::{
    clears::{self, Lamp, Progress},
    *,
};

#[test]
fn clear_lamps_distinguish_failure_clear_combo_and_perfect() {
    assert_eq!(Lamp::of(true, 0, 0, 0), Some(Lamp::Failed));
    assert_eq!(Lamp::of(false, 20, 0, 1), Some(Lamp::Clear));
    assert_eq!(Lamp::of(false, 20, 1, 0), Some(Lamp::FullCombo));
    assert_eq!(Lamp::of(false, 20, 0, 0), Some(Lamp::Perfect));
    assert_eq!(Lamp::of(false, 0, 0, 0), None);
    for m in [
        mods::Mod::NoFail,
        mods::Mod::Relax,
        mods::Mod::Half,
        mods::Mod::Autoplay,
        mods::Mod::OdOverride,
    ] {
        assert!(!clears::eligible(Mods::NONE.flip(m)), "{}", m.acronym());
    }
    assert!(clears::eligible(Mods::parse("HD,HR,DT")));
}

#[test]
fn lamps_survive_reopening_and_never_downgrade() {
    let dir = std::env::temp_dir().join(format!("taiko-clears-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("taiko.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        for migration in [
            include_str!("../store/1.sql"),
            include_str!("../store/2.sql"),
            include_str!("../store/3.sql"),
        ] {
            conn.execute_batch(migration).unwrap();
        }
        conn.pragma_update(None, "user_version", 3).unwrap();
        conn.execute("INSERT INTO plays VALUES ('old.osu', 77)", [])
            .unwrap();
    }
    let store = store::Store::open(&path).unwrap();
    assert_eq!(store.version().unwrap(), store::VERSION);
    assert_eq!(
        store.plays().unwrap().get(&PathBuf::from("old.osu")),
        Some(&77)
    );
    assert!(store.clears().unwrap().is_empty());
    for lamp in [
        Lamp::Failed,
        Lamp::Clear,
        Lamp::FullCombo,
        Lamp::Perfect,
        Lamp::Failed,
    ] {
        store.add_clear(u64::MAX, lamp).unwrap();
    }
    store.add_clear(42, Lamp::Failed).unwrap();
    drop(store);
    let store = store::Store::open(&path).unwrap();
    assert_eq!(
        store.clears().unwrap(),
        [(u64::MAX, Lamp::Perfect), (42, Lamp::Failed)].into()
    );
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

fn score(hash: u64, accuracy: f64, miss: u32, mods: &str) -> scores::ScoreRow {
    scores::ScoreRow {
        map_hash: hash,
        date: 1,
        score: 100,
        accuracy,
        max_combo: 5,
        miss,
        rate: 1.0,
        player: "Player".into(),
        file: PathBuf::from("play.json"),
        mods: mods.into(),
        pp: None,
    }
}

#[test]
fn existing_scores_fill_lamps_without_accepting_assisted_plays() {
    let mut progress = Progress::default();
    let mut rows = vec![
        score(1, 0.9, 1, "HDHR"),
        score(2, 0.95, 0, ""),
        score(3, 1.0, 0, ""),
    ];
    for (i, m) in [
        mods::Mod::NoFail,
        mods::Mod::Relax,
        mods::Mod::Half,
        mods::Mod::Autoplay,
        mods::Mod::OdOverride,
    ]
    .into_iter()
    .enumerate()
    {
        rows.push(score(10 + i as u64, 1.0, 0, &format!("HD{}", m.acronym())));
    }
    progress.refresh(&rows);
    assert_eq!(progress.get(1), Some(Lamp::Clear));
    assert_eq!(progress.get(2), Some(Lamp::FullCombo));
    assert_eq!(progress.get(3), Some(Lamp::Perfect));
    for i in 10..15 {
        assert_eq!(progress.get(i), None);
    }
    progress.record(1, Lamp::Perfect);
    progress.record(1, Lamp::Failed);
    progress.refresh(&rows);
    assert_eq!(progress.get(1), Some(Lamp::Perfect));
    rows[1].accuracy = 1.0;
    progress.refresh(&rows);
    assert_eq!(progress.get(2), Some(Lamp::Perfect));
}

fn client(tag: &str) -> (State, Songs, Instant) {
    let songs = Songs::new(tag, &[maps::basics(), maps::stream(), maps::big_notes()]);
    let cfg = Config {
        clear_lamps: true,
        ..harness::config()
    };
    let mut state = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut state, &mut now);
    (state, songs, now)
}

#[test]
fn filtered_random_picks_the_exact_chart_and_keeps_back_history() {
    let (mut state, _songs, mut now) = client("clear-random");
    let rows = state.select.rows().to_vec();
    let failed = rows[0];
    let passed = rows[1];
    let unplayed = rows[2];
    state
        .select
        .clears
        .record(state.library[failed].hash(), Lamp::Failed);
    state
        .select
        .clears
        .record(state.library[passed].hash(), Lamp::Clear);
    assert!(state.select.random_clear(&state.library, false));
    assert_eq!(state.select.selected(), Some(unplayed));
    assert!(state.select.random_clear(&state.library, true));
    assert_eq!(state.select.selected(), Some(failed));
    state.select.random_back();
    assert_eq!(state.select.selected(), Some(unplayed));
    state.select.filter = state.library[passed].meta.title.clone();
    state.select.refilter(&state.library);
    let before = state.select.selected();
    assert!(!state.select.random_clear(&state.library, true));
    assert!(!state.select.random_clear(&state.library, false));
    assert_eq!(state.select.selected(), before);
    state.select.filter.clear();
    state.select.refilter(&state.library);
    state.modifiers_ctrl = true;
    press(&mut state, KeyCode::F2, now);
    assert_eq!(state.select.selected(), Some(unplayed));
    state.modifiers_shift = true;
    now += Duration::from_millis(16);
    press(&mut state, KeyCode::F2, now);
    assert_eq!(state.select.selected(), Some(failed));
}

#[test]
fn filtered_random_keeps_the_matching_difficulty_when_the_set_is_sorted() {
    let songs = Songs::new("clear-random-difficulty", &[maps::basics(), maps::stream()]);
    let mut library = songs.entries();
    let failed = library[0].hash();
    library[1].hash();
    library[1].path = library[0].path.with_file_name("harder.osu");
    let mut select = ui::Select::new(&library);
    assert_eq!(select.song_groups().len(), 1);
    select.clears.record(failed, Lamp::Failed);
    assert!(select.random_clear(&library, true));
    assert_eq!(select.selected(), Some(0));
    select.sort_selected_set(&library, &|i| Some(if i == 0 { 1.0 } else { 10.0 }));
    assert_eq!(select.selected(), Some(0));
}

#[test]
fn a_collapsed_song_shows_the_lowest_lamp_across_its_difficulties() {
    let songs = Songs::new(
        "clear-set-lamp",
        &[maps::basics(), maps::stream(), maps::big_notes()],
    );
    let entries = songs.entries();
    let hashes: Vec<_> = entries.iter().map(|entry| entry.hash()).collect();
    let mut progress = Progress::default();
    assert_eq!(progress.group(entries.iter()), None);
    progress.record(hashes[0], Lamp::Failed);
    progress.record(hashes[1], Lamp::Clear);
    assert_eq!(progress.group(entries.iter()), None);
    progress.record(hashes[2], Lamp::Perfect);
    assert_eq!(progress.group(entries.iter()), Some(Lamp::Failed));
    progress.record(hashes[0], Lamp::FullCombo);
    assert_eq!(progress.group(entries.iter()), Some(Lamp::Clear));
    progress.record(hashes[1], Lamp::Perfect);
    assert_eq!(progress.group(entries.iter()), Some(Lamp::FullCombo));
    progress.record(hashes[0], Lamp::Perfect);
    assert_eq!(progress.group(entries.iter()), Some(Lamp::Perfect));
    assert_eq!(progress.group(std::iter::empty()), None);
}

#[test]
fn finished_plays_record_lamps_but_practice_and_assistance_do_not() {
    for (tag, mods, player, expected) in [
        ("perfect", "", Player::Perfect, Some(Lamp::Perfect)),
        ("combo", "", Player::Jitter(30.0), Some(Lamp::FullCombo)),
        ("clear", "", Player::Skips(100), Some(Lamp::Clear)),
        ("fail", "", Player::Idle, Some(Lamp::Failed)),
        ("no-fail", "NF", Player::Perfect, None),
        ("relax", "RX", Player::Perfect, None),
    ] {
        let songs = Songs::new(&format!("clear-flow-{tag}"), &[maps::stream()]);
        let mut cfg = harness::config();
        cfg.mods = Mods::parse(mods);
        let mut state = state_with(cfg, songs.entries());
        let mut now = Instant::now();
        ready(&mut state, &mut now);
        let hash = state.library[0].hash();
        flows::start_selected(&mut state, &mut now);
        let map = game(&state).unwrap().map().clone();
        flows::play_out(&mut state, &mut now, &maps::presses(&map, player));
        assert_eq!(state.select.clears.get(hash), expected, "{tag}");
    }
    let (mut state, _songs, mut now) = client("clear-practice");
    let entry = state.select.selected().unwrap();
    state.start_loading_from(entry, Some(1000.0));
    assert!(wait_for(&mut state, &mut now, |s| scene_name(s) == "Play"));
    let map = game(&state).unwrap().map().clone();
    flows::play_out(&mut state, &mut now, &maps::presses(&map, Player::Perfect));
    assert_eq!(
        state
            .select
            .clears
            .get(state.library[state.select.selected().unwrap()].hash()),
        None
    );
}

#[test]
fn progress_controls_show_counts_and_offer_both_random_pools() {
    let (mut state, _songs, now) = client("clear-controls");
    let hashes: Vec<_> = state
        .select
        .rows()
        .iter()
        .map(|&i| state.library[i].hash())
        .collect();
    state.select.clears.record(hashes[0], Lamp::Perfect);
    state.select.clears.record(hashes[1], Lamp::Failed);
    state.select.clears_open = true;
    let c = frame(&mut state, now);
    assert!(
        c.texts
            .iter()
            .any(|(_, text)| text.contains("Cleared 1/3 · FC 1 · 100% 1"))
    );
    for failed in [false, true] {
        assert!(
            state
                .hits
                .iter()
                .any(|hit| hit.hit == hit::Hit::RandomClear(failed))
        );
    }
    let selected = state.select.selected();
    state.wheel(-1);
    press(&mut state, KeyCode::Enter, now);
    assert_eq!(scene_name(&state), "Select");
    assert_eq!(state.select.selected(), selected);
    state.click(hit::Hit::RandomClear(false), None);
    assert_eq!(
        state.select.selected().map(|i| state.library[i].hash()),
        Some(hashes[2])
    );
    assert!(!state.select.clears_open);
    state.select.searching = true;
    state.click(hit::Hit::ClearProgress, None);
    assert!(!state.select.searching);
    press(&mut state, KeyCode::Escape, now);
    assert!(!state.select.clears_open);
    let mut c = hit::Canvas {
        audit: true,
        ..Default::default()
    };
    for (i, lamp) in [Lamp::Failed, Lamp::Clear, Lamp::FullCombo, Lamp::Perfect]
        .into_iter()
        .enumerate()
    {
        clears::draw_lamp(&mut c, Some(lamp), [20.0, i as f32 * 30.0, 6.0, 20.0], 1.0);
        let colour = render::rgba(lamp.colour(), 1.0);
        assert!(
            c.shapes
                .iter()
                .any(|shape| shape.fill == colour && shape.half == [3.0, 10.0])
        );
    }
    assert!(c.texts.is_empty());
}

#[test]
fn a_watched_replay_keeps_the_chart_unplayed() {
    let (mut state, _songs, mut now) = client("clear-replay");
    flows::start_selected(&mut state, &mut now);
    let map = game(&state).unwrap().map().clone();
    let game = state.play.as_deref_mut().unwrap();
    game.set_record(false);
    game.set_replay(Some((maps::presses(&map, Player::Perfect), 0)));
    flows::play_out(&mut state, &mut now, &[]);
    assert_eq!(
        state
            .select
            .clears
            .get(state.library[state.select.selected().unwrap()].hash()),
        None
    );
}

#[test]
fn practice_end_marker_stops_early_restarts_slice_and_keeps_ranked_play_unaffected() {
    let mut chart = maps::stream();
    chart.name = "practice-end-slice";
    let songs = Songs::new("practice-end-marker", &[chart]);
    let mut cfg = harness::config();
    cfg.instant_restart = true;
    let mut state = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut state, &mut now);

    let entry = state.select.selected().expect("map selected");
    let hash = state.library[entry].hash();
    let map = crate::beatmap::load(&state.library[entry].path).expect("load map");
    let full_end = map.notes.last().unwrap().end_time;
    let from = map.notes[16].time - 10.0;
    let to = map.notes[31].time + 10.0;
    assert!(to + 2000.0 < full_end, "end marker is well before map end");

    // Prime preview with start + end markers, draw, and verify clearing via End button works.
    state
        .preview
        .prime_with_markers(&state.library, entry, Some(from), Some(to));
    now += Duration::from_millis(16);
    frame(&mut state, now);
    assert_eq!(state.preview.end_marker(&state.library[entry]), Some(to));

    let (ex, ey) = state
        .preview
        .end_button_virtual()
        .expect("clear-end button drawn");
    let k = state.window_h / crate::render::VIRTUAL_HEIGHT;
    state.mouse = (f64::from(ex * k), f64::from(ey * k));
    state.mouse_button(true, None);
    state.mouse_button(false, None);
    assert_eq!(
        state.preview.end_marker(&state.library[entry]),
        None,
        "clicking clear-end button clears the end marker"
    );

    // Right-clicking past start on the timeline sets an end marker; right-clicking at/before
    // start clears it.
    let [gx, gy, gw, gh] = state
        .preview
        .graph_rect_virtual()
        .expect("timeline rect drawn");
    state.mouse = (
        f64::from((gx + gw * 0.8) * k),
        f64::from((gy + gh / 2.0) * k),
    );
    state.right_button(true);
    state.right_button(false);
    assert!(
        state
            .preview
            .end_marker(&state.library[entry])
            .is_some_and(|t| t > from),
        "right-clicking timeline after start sets end marker"
    );
    state.mouse = (f64::from((gx + 1.0) * k), f64::from((gy + gh / 2.0) * k));
    state.right_button(true);
    state.right_button(false);
    assert_eq!(
        state.preview.end_marker(&state.library[entry]),
        None,
        "right-clicking timeline at/before start clears end marker"
    );

    // Re-set end marker and start practice play via the preview's Play button.
    state
        .preview
        .set_end_marker(&state.library[entry], to)
        .expect("set end marker");
    now += Duration::from_millis(16);
    frame(&mut state, now);
    let (px, py) = state
        .preview
        .play_button_virtual()
        .expect("preview play button drawn");
    state.mouse = (f64::from(px * k), f64::from(py * k));
    state.mouse_button(true, None);
    state.mouse_button(false, None);
    assert!(wait_for(&mut state, &mut now, |s| scene_name(s) == "Play"));

    assert_eq!(state.scene.song_play(), Some((entry, Some(from))));
    assert_eq!(state.scene.song_play_end(), Some(to));
    {
        let g = game(&state).expect("active game");
        assert!(!g.record(), "practice slice must be unranked");
        assert!(g.end_time() <= to, "game stops at the end marker");
    }

    // Quick-retry (Ctrl+R) restarts the exact same [start, end] slice.
    state.modifiers_ctrl = true;
    press(&mut state, KeyCode::KeyR, now);
    state.modifiers_ctrl = false;
    assert!(wait_for(&mut state, &mut now, |s| scene_name(s) == "Play"));
    assert_eq!(state.scene.song_play(), Some((entry, Some(from))));
    assert_eq!(state.scene.song_play_end(), Some(to));

    // Play through the slice: finishes at `to`, records no clear lamp, and no pp.
    flows::play_out(&mut state, &mut now, &maps::presses(&map, Player::Perfect));
    assert_eq!(scene_name(&state), "Results");
    assert_eq!(
        state.select.clears.get(hash),
        None,
        "practice slice does not record a clear lamp"
    );
    let r = state
        .scene
        .screen_as::<crate::screens::results::ResultsScreen>()
        .expect("results screen");
    assert_eq!(r.from, Some(from));
    assert_eq!(r.to, Some(to));
    assert!(r.results.no_pp.is_some(), "practice slice gives no pp");

    // Retrying from results (Enter) also preserves the [start, end] slice.
    press(&mut state, KeyCode::Enter, now);
    assert!(wait_for(&mut state, &mut now, |s| scene_name(s) == "Play"));
    assert_eq!(state.scene.song_play(), Some((entry, Some(from))));
    assert_eq!(state.scene.song_play_end(), Some(to));

    // Exiting to song select via Pause -> Quit and starting normally runs a full ranked play
    // unaffected by markers.
    press(&mut state, KeyCode::Escape, now);
    press(&mut state, KeyCode::ArrowUp, now);
    press(&mut state, KeyCode::Enter, now);
    assert_eq!(scene_name(&state), "Select");
    // Reset test clock to wall time before starting a fresh game so GameClock starts at 0.
    let mut now = Instant::now();
    flows::start_selected(&mut state, &mut now);
    assert_eq!(state.scene.song_play(), Some((entry, None)));
    assert_eq!(state.scene.song_play_end(), None);
    assert!(game(&state).unwrap().record(), "normal play is ranked");
    flows::play_out(&mut state, &mut now, &maps::presses(&map, Player::Perfect));
    assert_eq!(
        state.select.clears.get(hash),
        Some(Lamp::Perfect),
        "ranked full play records its clear lamp normally"
    );
}

#[test]
fn automatic_retry_keeps_the_failure_before_loading_the_next_attempt() {
    let songs = Songs::new("clear-auto-retry", &[maps::stream()]);
    let mut cfg = harness::config();
    cfg.mods = Mods::parse("SD");
    cfg.fail_restart = true;
    let mut state = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut state, &mut now);
    let hash = state.library[0].hash();
    flows::start_selected(&mut state, &mut now);
    assert!(run_until(
        &mut state,
        &mut now,
        Duration::from_millis(4),
        10_000,
        |s| s.select.clears.get(hash) == Some(Lamp::Failed)
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn lamps_and_progress_are_visible_in_every_song_select_layout() {
    use super::{screens::VOLATILE, snapshot::assert_snapshot};
    for (name, main_menu, legacy_menu, phone) in [
        ("clears-legacy", false, false, false),
        ("clears-menu", true, false, false),
        ("clears-classic", true, true, false),
        ("clears-phone", false, false, true),
    ] {
        mobile::phone_for_tests::set(phone);
        let mut songs = Songs::new(
            name,
            &[
                maps::basics(),
                maps::stream(),
                maps::big_notes(),
                maps::low_od(),
                maps::high_od(),
            ],
        );
        let folder = songs.paths[0].parent().unwrap().to_path_buf();
        for path in &mut songs.paths[1..] {
            let to = folder.join(path.file_name().unwrap());
            std::fs::rename(&*path, &to).unwrap();
            *path = to;
        }
        let cfg = Config {
            main_menu,
            legacy_menu,
            clear_lamps: true,
            ..harness::config()
        };
        let mut state = state_with(cfg, songs.entries());
        let mut now = Instant::now();
        ready(&mut state, &mut now);
        for entry in &state.library {
            entry.hash();
        }
        for (path, lamp) in songs.paths.iter().zip([
            Some(Lamp::Perfect),
            None,
            Some(Lamp::Clear),
            Some(Lamp::Failed),
            Some(Lamp::FullCombo),
        ]) {
            if let Some(lamp) = lamp {
                let hash = state
                    .library
                    .iter()
                    .find(|entry| entry.path == *path)
                    .unwrap()
                    .hash();
                state.select.clears.record(hash, lamp);
            }
        }
        let width = if phone { 480.0 * 20.0 / 9.0 } else { WIDTH };
        state.select.select_path(&state.library, &songs.paths[0]);
        state.select.remember_selection(&state.library);
        settle_on(&mut state, &mut now, width);
        let c = frame_on(&mut state, now, width);
        for label in ["FAIL", "CLEAR", "FC", "100%"] {
            assert!(
                !c.texts.iter().any(|(_, text)| text == label),
                "{name}: a lamp must be a light, not a {label} text badge"
            );
        }
        for lamp in [Lamp::Failed, Lamp::Clear, Lamp::FullCombo, Lamp::Perfect] {
            let expected = render::rgba(lamp.colour(), 1.0);
            let expected_max = expected[..3].iter().copied().fold(0.0f32, f32::max);
            assert!(
                c.shapes.iter().any(|shape| {
                    if shape.half[1] < shape.half[0] * 1.5
                        || shape.half[0] > 8.0
                        || shape.params[0] == 0.0
                        || shape.fill[3] < 0.1
                    {
                        return false;
                    }
                    let actual_max = shape.fill[..3].iter().copied().fold(0.0f32, f32::max);
                    actual_max > 0.1
                        && (0..3).all(|i| {
                            (shape.fill[i] / actual_max - expected[i] / expected_max).abs() < 0.01
                        })
                }),
                "{name}: no visible coloured lamp for {lamp:?}"
            );
        }
        assert_snapshot(name, &screen(&c, VOLATILE));
        state.select.clears_open = true;
        settle_on(&mut state, &mut now, width);
        let popup = frame_on(&mut state, now, width);
        assert_snapshot(&format!("{name}-progress"), &screen(&popup, VOLATILE));
        if let Some(dir) = std::env::var_os("TAIKO_LAYOUT_SHOTS") {
            let dir = PathBuf::from(dir);
            let (width, height, pixels) = crate::debug::rasterize(&c, 2.0);
            crate::debug::write_png(&dir.join(format!("{name}.png")), width, height, &pixels)
                .unwrap();
            let (width, height, pixels) = crate::debug::rasterize(&popup, 2.0);
            crate::debug::write_png(
                &dir.join(format!("{name}-progress.png")),
                width,
                height,
                &pixels,
            )
            .unwrap();
        }
    }
    mobile::phone_for_tests::set(false);
}

#[test]
fn lamps_and_progress_stay_hidden_until_turned_on_in_settings() {
    let songs = Songs::new(
        "clear-off",
        &[maps::basics(), maps::stream(), maps::big_notes()],
    );
    let mut state = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut state, &mut now);
    assert!(!state.cfg.clear_lamps);
    let rows = state.select.rows().to_vec();
    for &i in &rows[..2] {
        let hash = state.library[i].hash();
        state.select.clears.record(hash, Lamp::Perfect);
    }
    let failed = rows[2];
    let hash = state.library[failed].hash();
    state.select.clears.record(hash, Lamp::Failed);
    let perfect = render::rgba(Lamp::Perfect.colour(), 1.0);
    let lamp_shapes = |c: &hit::Canvas| c.shapes.iter().filter(|s| s.fill == perfect).count();
    let progress_button = |state: &State| {
        state
            .hits
            .iter()
            .any(|hit| hit.hit == hit::Hit::ClearProgress)
    };

    let c = frame(&mut state, now);
    assert_eq!(lamp_shapes(&c), 0);
    assert!(!progress_button(&state));
    state.dice_roll = None;
    state.modifiers_ctrl = true;
    press(&mut state, KeyCode::F2, now);
    assert!(
        state.dice_roll.is_some(),
        "with lamps off, Ctrl+F2 is the plain random"
    );
    state.modifiers_shift = true;

    state.cfg.clear_lamps = true;
    now += Duration::from_millis(16);
    let c = frame(&mut state, now);
    assert!(lamp_shapes(&c) > 0);
    assert!(progress_button(&state));
    press(&mut state, KeyCode::F2, now);
    assert_eq!(state.select.selected(), Some(failed));
}
