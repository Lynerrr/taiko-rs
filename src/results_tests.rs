//! A score's results screen worked out in the background: from a local replay, and from an
//! online one fetched from a server.

use super::*;

/// A map of 400 notes (every third a kat), 150 ms apart, in a folder of its own.
fn map(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("taiko-rs-results-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("map.osu");
    let mut text = String::from(
        "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:5\nOverallDifficulty:6\nApproachRate:5\nSliderMultiplier:1.4\nSliderTickRate:1\n\n[TimingPoints]\n0,300,4,1,0,100,1,0\n\n[HitObjects]\n",
    );
    for k in 0..400 {
        let sound = if k % 3 == 0 { 2 } else { 0 };
        text += &format!("256,192,{},1,{sound},0:0:0:0:\n", 1000 + k * 150);
    }
    std::fs::write(&path, text).unwrap();
    (dir, path)
}

/// Every note hit `late` ms late, the right colour (in map time, which loading moves later by
/// `OSU_TIMING_MS`).
fn inputs(late: f64) -> Vec<(f64, u8)> {
    (0..400)
        .map(|k| {
            (
                (1000 + k * 150) as f64 + beatmap::OSU_TIMING_MS + late,
                if k % 3 == 0 { 0 } else { 1 },
            )
        })
        .collect()
}

fn wait(rx: &Receiver<ui::Detail>) -> ui::Detail {
    rx.recv_timeout(Duration::from_secs(60))
        .expect("the results' background work")
}

fn replay(path: &std::path::Path, inputs: Vec<(f64, u8)>) -> scores::Replay {
    scores::Replay {
        version: scores::new_version(),
        map_hash: 1,
        map_path: path.to_string_lossy().into_owned(),
        map_label: "map".into(),
        player: "someone".into(),
        date: 0,
        rate: 1.0,
        keep_pitch: true,
        anti_mash: true,
        mods: Vec::new(),
        scroll_speed: 1.0,
        score: 1_000_000,
        accuracy: 1.0,
        max_combo: 400,
        great: 400,
        ok: 0,
        miss: 0,
        ur: 0.0,
        inputs,
        seed: 0,
        timeline: None,
    }
}

#[test]
fn a_local_score_gets_its_stats_and_pp_from_its_replay() {
    let (dir, path) = map("local");
    let file = dir.join("replay.json");
    let r = replay(&path, inputs(12.0));
    std::fs::write(&file, serde_json::to_vec(&r).unwrap()).unwrap();
    let d = wait(&results_job(path.clone(), r.pp_play(), Some(file), None));
    let (stats, _) = d.stats.expect("played through");
    assert_eq!((stats.great, stats.ok, stats.miss), (400, 0, 0));
    assert!(
        (stats.mean_error() - 12.0).abs() < 1.0,
        "{}",
        stats.mean_error()
    );
    let b = d.breakdown.expect("pp");
    assert!(
        b.pp > 0.0 && (b.pp - b.if_ss).abs() < 1e-6,
        "an SS is its own SS: {b:?}"
    );
    assert!(d.replay.is_none(), "a local replay is already there");

    // On the results screen: the counts stay, the replay adds the rest.
    let mut results = ui::Results::new(
        "map".into(),
        game::Stats {
            great: 400,
            max_combo: 400,
            ..Default::default()
        },
        game::Windows::new(5.0),
    );
    results.partial = true;
    let (tx, rx) = mpsc::channel();
    tx.send(ui::Detail {
        stats: Some((stats, game::Windows::new(6.0))),
        breakdown: Some(b),
        replay: None,
        seed: Some(42),
    })
    .unwrap();
    results.job = Some(rx);
    results.poll();
    assert!(!results.partial && results.job.is_none());
    assert_eq!(results.stats.errors.len(), 400);
    assert_eq!(results.pp, Some(b.pp));
    assert_eq!(results.seed, Some(42));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_online_score_fetches_its_replay() {
    use std::io::{BufRead, Write};
    let (dir, path) = map("online");
    // A server that answers one request with the replay.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server = listener.local_addr().unwrap().to_string();
    let presses = inputs(-8.0);
    let sent = presses.clone();
    let serve = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let asked: online::Envelope = serde_json::from_str(&line).unwrap();
        let id = match asked.request {
            online::Request::Replay { id } => id,
            other => panic!("asked for {other:?}"),
        };
        let map = net::MapInfo {
            hash: 1,
            artist: String::new(),
            title: String::new(),
            version: String::new(),
            rate: 1.0,
            from: None,
            set_id: None,
            mods: Vec::new(),
            multiverse: None,
            shapeshift: None,
            seed: None,
            defense: None,

            stats: None,
            host_mods: false,
            freestyle: false,
        };
        let reply = online::Reply::Replay(Box::new(online::OnlineReplay {
            version: 2,
            map,
            inputs: sent,
        }));
        let mut out = serde_json::to_string(&reply).unwrap();
        out.push('\n');
        reader.get_mut().write_all(out.as_bytes()).unwrap();
        id
    });
    let id = 4_000_000_000 + std::process::id() as u64;
    let _ = std::fs::remove_file(scores::online_replay_path(id).unwrap());
    let score = online::OnlineScore {
        player: "friend".into(),
        map_hash: 1,
        score: 1_000_000,
        accuracy: 1.0,
        max_combo: 400,
        great: 400,
        rate: 1.0,
        id,
        ..Default::default()
    };
    let play = pp::Play {
        great: 400,
        ok: 0,
        miss: 0,
        max_combo: 400,
        rate: 1.0,
        mods: Mods::NONE,
        scroll_speed: 1.0,
        seed: 0,
        half: Default::default(),
    };
    let d = wait(&results_job(
        path.clone(),
        play,
        None,
        Some((server, score, "map".into())),
    ));
    assert_eq!(serve.join().unwrap(), id);
    let file = d.replay.expect("fetched").expect("saved");
    let r = scores::load_replay(&file).unwrap();
    assert_eq!(
        (r.player.as_str(), r.inputs.len(), r.map_path.as_str()),
        ("friend", presses.len(), path.to_str().unwrap())
    );
    let (stats, _) = d.stats.expect("played through");
    assert!(
        (stats.mean_error() + 8.0).abs() < 1.0,
        "{}",
        stats.mean_error()
    );
    assert!(d.breakdown.is_some());
    let _ = std::fs::remove_file(&file);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn servers_without_replays_say_so() {
    let (dir, path) = map("old-server");
    let score = online::OnlineScore {
        player: "friend".into(),
        id: 0,
        ..Default::default()
    };
    let play = pp::Play {
        great: 400,
        ok: 0,
        miss: 0,
        max_combo: 400,
        rate: 1.0,
        mods: Mods::NONE,
        scroll_speed: 1.0,
        seed: 0,
        half: Default::default(),
    };
    let d = wait(&results_job(
        path,
        play,
        None,
        Some(("127.0.0.1:9".into(), score, "map".into())),
    ));
    assert_eq!(
        d.replay,
        Some(Err("the server doesn't keep replays yet".into()))
    );
    assert!(d.stats.is_none() && d.breakdown.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_score_link_opens_its_results_on_its_map() {
    use std::io::{BufRead, Write};
    let (dir, path) = map("link");
    let other = dir.join("other.osu");
    std::fs::write(&other, b"another difficulty").unwrap();
    let meta = |version: &str, set_id| beatmap::Meta {
        artist: "A".into(),
        title: "T".into(),
        version: version.into(),
        set_id,
        mode: 1,
        ..Default::default()
    };
    let library = vec![
        library::Entry::new(other, meta("Easy", Some(123))),
        library::Entry::new(path.clone(), meta("Oni", Some(123))),
    ];
    let hash = library[1].hash();
    // A server with two scores: one on that map, one on a map nobody has (and no set to fetch).
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = std::io::BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let asked: online::Envelope = serde_json::from_str(&line).unwrap();
            let reply = match asked.request {
                online::Request::Score { id: 41 } => {
                    online::Reply::Score(Box::new(online::OnlineScore {
                        player: "friend".into(),
                        map: "A - T [Oni]".into(),
                        map_hash: hash,
                        score: 900_000,
                        accuracy: 0.97,
                        great: 380,
                        ok: 20,
                        rate: 1.0,
                        set_id: Some(123),
                        id: 41,
                        ..Default::default()
                    }))
                }
                online::Request::Score { id: 42 } => {
                    online::Reply::Score(Box::new(online::OnlineScore {
                        map: "B - U [Hard]".into(),
                        map_hash: 5,
                        id: 42,
                        ..Default::default()
                    }))
                }
                _ => online::Reply::Error("nothing here".into()),
            };
            let mut out = serde_json::to_string(&reply).unwrap();
            out.push('\n');
            let _ = reader.get_mut().write_all(out.as_bytes());
        }
    });
    let mut s = crate::layout_tests::state();
    s.cfg.online_server = server;
    let (tx, rx) = mpsc::channel();
    tx.send(Scanned::Done(library)).unwrap();
    s.scan = library_refresh::LibraryScan::new(Some((rx, Arc::default())));
    // Song select, not straight into the first map (the test state's command-line map).
    s.play_when_scanned = false;
    s.poll_scan();
    let settle = |s: &mut State| {
        let until = Instant::now() + Duration::from_secs(10);
        while s.score_link.is_some() && Instant::now() < until {
            s.poll_score_link();
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    s.open_link(link::Link::Score(41));
    settle(&mut s);
    match s
        .scene
        .screen_as::<crate::screens::results::ResultsScreen>()
    {
        Some(crate::screens::results::ResultsScreen { results, entry, .. }) => {
            assert_eq!(*entry, 1);
            assert_eq!(
                results
                    .opened
                    .as_ref()
                    .map(|o| (o.player.as_str(), o.online)),
                Some(("friend", true))
            );
        }
        _ => panic!("not on the score's results"),
    }
    assert_eq!(s.select.selected(), Some(1));
    s.scene = SongSelect::scene();
    s.open_link(link::Link::Score(42));
    settle(&mut s);
    assert!(s.scene.is_select());
    assert_eq!(
        s.toast.as_ref().map(|t| t.text.as_str()),
        Some("you haven't got B - U [Hard]")
    );
    s.open_link(link::Link::Score(43));
    settle(&mut s);
    assert_eq!(
        s.toast.as_ref().map(|t| t.text.as_str()),
        Some("can't open that score: nothing here")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn replays_before_version_5_keep_the_windows_they_were_judged_with() {
    let mut r = replay(std::path::Path::new("x.osu"), Vec::new());
    r.version = 4;
    assert_eq!(r.window_rule(), crate::game::WindowRule::Exact);
    r.version = scores::new_version();
    assert_eq!(r.window_rule(), crate::game::WindowRule::Osu);
}

#[test]
fn an_old_replay_plays_back_with_the_windows_it_was_judged_with() {
    // OD 6: a great is 32 ms wide, 31.5 as osu! judges it. Every hit 31.8 ms late.
    let (dir, path) = map("old-windows");
    let mut r = replay(&path, inputs(31.8));
    r.version = 4;
    let (old, _) = scores::simulate(&path, &r).expect("played through");
    assert_eq!((old.great, old.ok), (400, 0), "judged as it was played");
    r.version = scores::new_version();
    let (new, windows) = scores::simulate(&path, &r).expect("played through");
    assert_eq!((new.great, new.ok), (0, 400));
    assert_eq!(windows.great, 31.5);
    let _ = std::fs::remove_dir_all(&dir);
}

/// With "Restart on SD/PF fail" on, a Sudden Death fail goes straight into a retry of the map
/// (after a shorter FAILED sign); off, it shows the failed results as before.
#[test]
fn a_sudden_death_fail_starts_the_map_over_when_asked() {
    let (dir, path) = map("fail-restart");
    for restart in [true, false] {
        let mut s = crate::layout_tests::state();
        s.cfg.mods = Mods::parse("SD");
        s.cfg.fail_restart = restart;
        let meta = beatmap::Meta {
            mode: 1,
            ..Default::default()
        };
        let (tx, rx) = mpsc::channel();
        tx.send(Scanned::Done(vec![library::Entry::new(path.clone(), meta)]))
            .unwrap();
        s.scan = library_refresh::LibraryScan::new(Some((rx, Arc::default())));
        s.play_when_scanned = false;
        s.poll_scan();
        s.start_loading_from(0, None);
        let frame = |s: &mut State| {
            let mut c = Canvas::default();
            s.build_frame(&mut c, Instant::now(), 853.0);
        };
        let until = Instant::now() + Duration::from_secs(10);
        while !s.scene.is_play() && Instant::now() < until {
            frame(&mut s);
            std::thread::sleep(Duration::from_millis(2));
        }
        let (true, Some(game)) = (s.scene.is_play(), s.play.as_deref_mut()) else {
            panic!("the play never started");
        };
        assert_eq!(
            game.fail_linger(),
            if restart { FAIL_RESTART_LINGER } else { 1.6 }
        );
        // Three notes go by unhit: the first miss fails the play.
        let t = game.map().notes[2].time + 500.0;
        game.set_time(t);
        assert!(game.failed_early());
        game.set_fail_linger(0.0);
        while s.scene.is_play() && Instant::now() < until {
            frame(&mut s);
            std::thread::sleep(Duration::from_millis(2));
        }
        match (
            s.scene.screen_as::<crate::screens::loading::Loading>(),
            s.scene
                .screen_as::<crate::screens::results::ResultsScreen>(),
        ) {
            (Some(l), _) if restart => assert!(l.retry && l.entry == 0),
            (_, Some(r)) if !restart => assert!(r.results.failed),
            _ => panic!("restart {restart}: ended up elsewhere"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The results of a Sudden Death play failed on its first miss, by a player logged in or not.
fn failed_results(name: &str, logged_in: bool) -> State {
    let (_dir, path) = map(name);
    let mut s = crate::layout_tests::state();
    s.cfg.mods = Mods::parse("SD");
    s.cfg.fail_restart = false;
    // Nothing reaches a real server from here.
    s.cfg.online_server = "127.0.0.1:9".into();
    if logged_in {
        s.cfg.online_token = "t".into();
    }
    let meta = beatmap::Meta {
        mode: 1,
        ..Default::default()
    };
    let (tx, rx) = mpsc::channel();
    tx.send(Scanned::Done(vec![library::Entry::new(path, meta)]))
        .unwrap();
    s.scan = library_refresh::LibraryScan::new(Some((rx, Arc::default())));
    s.play_when_scanned = false;
    s.poll_scan();
    s.start_loading_from(0, None);
    let frame = |s: &mut State| {
        let mut c = Canvas::default();
        s.build_frame(&mut c, Instant::now(), 853.0);
    };
    let until = Instant::now() + Duration::from_secs(10);
    while !s.scene.is_play() && Instant::now() < until {
        frame(&mut s);
        std::thread::sleep(Duration::from_millis(2));
    }
    let Some(game) = s.play.as_deref_mut() else {
        panic!("the play never started");
    };
    let t = game.map().notes[2].time + 500.0;
    game.set_time(t);
    game.set_fail_linger(0.0);
    while s.scene.is_play() && Instant::now() < until {
        frame(&mut s);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        s.scene
            .screen_is::<crate::screens::results::ResultsScreen>()
    );
    s
}

fn results_of(s: &mut State) -> &mut ui::Results {
    &mut s
        .scene
        .screen_mut::<crate::screens::results::ResultsScreen>()
        .expect("on the results")
        .results
}

#[test]
fn a_player_logged_in_can_like_or_dislike_the_map_they_just_played() {
    let mut s = failed_results("vote-logged-in", true);
    let label = s.library[0].label();
    let hash = s.library[0].hash();
    let r = results_of(&mut s);
    let on = r
        .vote_on
        .clone()
        .expect("their own play, even failed, can be voted on");
    assert_eq!((on.hash, on.name.as_str()), (hash, label.as_str()));
    use online::MapVote::{Dislike, Like};
    // Again takes it back; the other one replaces it.
    assert_eq!(r.toggle_vote(Like).map(|v| v.1), Some(Some(Like)));
    assert_eq!(r.toggle_vote(Like).map(|v| v.1), Some(None));
    assert_eq!(r.toggle_vote(Like).map(|v| v.1), Some(Some(Like)));
    assert_eq!(r.toggle_vote(Dislike).map(|v| v.1), Some(Some(Dislike)));
    assert_eq!(r.vote, Some(Dislike));
    // The thumb pops from the moment of the vote.
    assert!(
        r.voted_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
    );
    // N on the screen takes the dislike back, L likes.
    s.key(KeyCode::KeyN, false, None, Instant::now(), None);
    assert_eq!(results_of(&mut s).vote, None);
    s.key(KeyCode::KeyL, false, None, Instant::now(), None);
    assert_eq!(results_of(&mut s).vote, Some(Like));
    match s.vote_request(on.clone(), Some(Like)) {
        Some(online::Request::MapVote { token, map, vote }) => {
            assert_eq!((token.as_str(), map, vote), ("t", on, Some(Like)));
        }
        other => panic!("not a vote: {other:?}"),
    }
}

#[test]
fn a_player_logged_out_has_nobody_to_tell_what_they_think_of_the_map() {
    let mut s = failed_results("vote-logged-out", false);
    let r = results_of(&mut s);
    assert!(r.vote_on.is_none());
    assert!(r.toggle_vote(online::MapVote::Like).is_none());
    assert!(r.vote.is_none());
    let map = online::PlayedMap {
        hash: 1,
        name: "m".into(),
        set_id: None,
    };
    assert!(s.vote_request(map, None).is_none());
}

#[test]
fn the_music_player_keeps_its_song_when_the_library_is_reordered_to_the_same_length() {
    let mut s = crate::layout_tests::state();
    let (a, b) = (
        crate::layout_tests::entry(0, 0, false),
        crate::layout_tests::entry(1, 0, false),
    );
    let (pa, pb) = (a.path.clone(), b.path.clone());
    s.use_library(vec![a, b], None);
    s.player = Some(Box::new(crate::player::Player::new(&s.library, Some(1))));
    let playing = |s: &State| {
        let i = s.player.as_ref().and_then(|p| p.list.entry()).unwrap();
        s.library[i].path.clone()
    };
    assert_eq!(playing(&s), pb);
    // Same length, other order: the index 1 now names the other map.
    s.use_library(
        vec![
            crate::layout_tests::entry(1, 0, false),
            crate::layout_tests::entry(0, 0, false),
        ],
        None,
    );
    assert_eq!(playing(&s), pb, "still the same song");
    assert_ne!(playing(&s), pa);
}

#[test]
fn check_library_deletion_keeps_music_player_track_and_playback_settings() {
    let mut s = crate::layout_tests::state();
    s.play_when_scanned = false;
    let a = crate::layout_tests::entry(0, 0, false);
    let b = crate::layout_tests::entry(1, 0, false);
    let c = crate::layout_tests::entry(2, 0, false);
    let pc = c.path.clone();
    s.use_library(vec![a, b, c], None);
    s.scene = SongSelect::scene();
    s.mp = None;

    let mut player = crate::player::Player::new(&s.library, Some(2));
    player.list.repeat = crate::playlist::Repeat::One;
    player.list.toggle_shuffle(42);
    player.set_custom_rate(1.15, false);
    player.daycore = true;
    s.player = Some(Box::new(player));

    // Delete map 0 (its path is /nonexistent/..., so !is_file() triggers the !gone.is_empty()
    // branch in check_library that takes self.library before calling use_library).
    let remaining = vec![
        crate::layout_tests::entry(1, 0, false),
        crate::layout_tests::entry(2, 0, false),
    ];
    s.check_library(remaining, None);
    assert_eq!(s.library.len(), 2, "check_library replaced the library");

    let p = s.player.as_ref().expect("player stays open");
    let i = p.list.entry().expect("active track");
    assert_eq!(
        s.library[i].path, pc,
        "player must keep its active song across check_library deletion refresh"
    );
    assert_eq!(p.list.repeat, crate::playlist::Repeat::One);
    assert!(p.list.is_shuffled());
    assert!(p.daycore);
}

#[test]
fn changing_library_from_settings_over_results_re_resolves_or_guards_entry() {
    let mut s = crate::layout_tests::state();
    let e0 = crate::layout_tests::entry(0, 0, false);
    let e1 = crate::layout_tests::entry(1, 0, false);
    let target_path = e1.path.clone();
    s.use_library(vec![e0, e1], None);
    let r = Box::new(ui::Results::new(
        "A - T [Oni]".into(),
        game::Stats::default(),
        game::Windows::new(5.0),
    ));
    s.scene = crate::screens::results::ResultsScreen::scene(r, 1, None);
    s.open_settings();

    // Case 1: map shifts from index 1 to index 0 after use_library.
    let shifted = crate::layout_tests::entry(1, 0, false);
    assert_eq!(shifted.path, target_path);
    s.use_library(vec![shifted], None);
    s.close_settings();
    let rs = s
        .scene
        .screen_as::<crate::screens::results::ResultsScreen>()
        .expect("back on results");
    assert_eq!(rs.entry, 0);

    // Case 2: map disappears from the library completely (e.g. switched Songs folder).
    s.open_settings();
    s.use_library(Vec::new(), None);
    s.close_settings();

    // Ctrl+R does not panic OOB.
    s.modifiers_ctrl = true;
    s.key(KeyCode::KeyR, false, None, Instant::now(), None);
    s.modifiers_ctrl = false;
    assert!(
        s.scene
            .screen_is::<crate::screens::results::ResultsScreen>()
    );

    // Esc does not panic OOB and returns cleanly to Song Select.
    s.key(KeyCode::Escape, false, None, Instant::now(), None);
    assert!(s.scene.is_select());
}

#[test]
fn results_screen_draws_alternation_and_key_counts() {
    let draw_texts = |r: &ui::Results| -> Vec<String> {
        let mut c = Canvas {
            width: 853.3,
            audit: true,
            ..Default::default()
        };
        r.draw(&mut c);
        c.texts.iter().map(|(_, text)| text.clone()).collect()
    };

    // 0 hits: no NaN, shows dash for ALT and 0 for each key.
    let mut r = ui::Results::new(
        "A - T [Oni]".into(),
        game::Stats::default(),
        game::Windows::new(5.0),
    );
    r.shown = Instant::now() - Duration::from_secs(10);
    let texts = draw_texts(&r);
    for expected in ["ALT -", "LK 0", "LD 0", "RD 0", "RK 0"] {
        assert!(
            texts.iter().any(|t| t == expected),
            "missing {expected:?} in {texts:?}"
        );
    }
    assert!(texts.iter().all(|t| !t.contains("NaN")));

    // 1 hit: still no consecutive pair -> ALT -, LD 1.
    r.stats.record_press(1);
    let texts = draw_texts(&r);
    for expected in ["ALT -", "LK 0", "LD 1", "RD 0", "RK 0"] {
        assert!(
            texts.iter().any(|t| t == expected),
            "missing {expected:?} in {texts:?}"
        );
    }

    // Mixed play: LD, RD, LK, LD, RK => 4 pairs, 3 alternations = 75%.
    let mut stats = game::Stats::default();
    for key in [1, 2, 0, 1, 3] {
        stats.record_press(key);
    }
    r.stats = stats.clone();
    let texts = draw_texts(&r);
    for expected in ["ALT 75%", "LK 1", "LD 2", "RD 1", "RK 1"] {
        assert!(
            texts.iter().any(|t| t == expected),
            "missing {expected:?} in {texts:?}"
        );
    }

    // Partial leaderboard score before replay simulation completes shows dashes.
    let mut partial = ui::Results::new(
        "A - T [Oni]".into(),
        game::Stats::default(),
        game::Windows::new(5.0),
    );
    partial.shown = Instant::now() - Duration::from_secs(10);
    partial.partial = true;
    let texts = draw_texts(&partial);
    for expected in ["ALT -", "LK -", "LD -", "RD -", "RK -"] {
        assert!(
            texts.iter().any(|t| t == expected),
            "missing {expected:?} in {texts:?}"
        );
    }

    // Polling a finished replay job fills in alternation and key counts.
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(ui::Detail {
        stats: Some((stats, game::Windows::new(5.0))),
        ..Default::default()
    })
    .unwrap();
    partial.job = Some(rx);
    partial.poll();
    assert!(!partial.partial);
    let texts = draw_texts(&partial);
    for expected in ["ALT 75%", "LK 1", "LD 2", "RD 1", "RK 1"] {
        assert!(
            texts.iter().any(|t| t == expected),
            "missing {expected:?} after poll in {texts:?}"
        );
    }
}

/// The results show the player's profile top right as song select does, without what's new;
/// an update installed meanwhile still waits for song select before it restarts the game.
#[test]
fn the_results_show_the_profile_but_never_restart_to_update() {
    let mut s = crate::layout_tests::state();
    s.splash = None;
    s.mp_menu.account = Some("Player".into());
    s.me = Some((1234.5, Some(67)));
    s.me_for = "Player".into();
    // The library taken in first (song select comes up with it).
    s.build_frame(&mut Canvas::default(), Instant::now(), 853.3);
    let r = ui::Results::new(
        "A - T [Oni]".into(),
        game::Stats::default(),
        game::Windows::new(5.0),
    );
    s.scene = crate::screens::results::ResultsScreen::scene(Box::new(r), 0, None);
    s.build_frame(&mut Canvas::default(), Instant::now(), 853.3);
    let shown = |s: &State, hit: crate::hit::Hit| s.hits.iter().any(|h| h.hit == hit);
    assert!(shown(&s, crate::hit::Hit::Account), "the profile pill");
    assert!(!shown(&s, crate::hit::Hit::Changelog), "no what's new");
    assert!(!s.can_restart(), "no restart over the results");
    s.scene = SongSelect::scene();
    s.build_frame(&mut Canvas::default(), Instant::now(), 853.3);
    assert!(shown(&s, crate::hit::Hit::Changelog));
    assert!(s.can_restart(), "song select still restarts to update");
}

/// The results draw a play's letter in the colour song select's lists give it
/// (`style::role::grade`): an A green, not the gold of an S; a failed play's F red.
#[test]
fn the_results_letter_has_song_selects_colour() {
    let letter_colour = |r: &ui::Results, letter: &str| -> u32 {
        let mut c = Canvas {
            width: 853.3,
            audit: true,
            ..Default::default()
        };
        r.draw(&mut c);
        // The letter itself, over any copies of it drawn under it.
        let (range, _) = c
            .texts
            .iter()
            .rev()
            .find(|(_, text)| text == letter)
            .unwrap_or_else(|| panic!("no {letter} drawn"));
        let [red, green, blue, _] = c.shapes[range.start]
            .fill
            .map(|v| (v * 255.0).round() as u32);
        red << 16 | green << 8 | blue
    };
    for (great, ok, miss, failed, letter) in [
        (100, 0, 0, false, "SS"),
        (95, 5, 0, false, "S"),
        (90, 8, 2, false, "A"),
        (80, 10, 10, false, "B"),
        (70, 10, 20, false, "C"),
        (50, 0, 50, false, "D"),
        (90, 8, 2, true, "F"),
    ] {
        let stats = game::Stats {
            great,
            ok,
            miss,
            ..Default::default()
        };
        let mut r = ui::Results::new(
            "Artist - Title [Oni]".into(),
            stats,
            game::Windows::new(5.0),
        );
        r.shown = Instant::now() - Duration::from_secs(10);
        r.failed = failed;
        assert_eq!(
            letter_colour(&r, letter),
            crate::style::role::grade(letter),
            "{letter}"
        );
    }
}

/// A results screen with every number filled in, as the variants below start from.
fn full_results() -> ui::Results {
    let stats = game::Stats {
        great: 900,
        ok: 80,
        miss: 20,
        max_combo: 400,
        score: 812_345,
        roll_ticks: 12,
        strong: 34,
        errors: (0..980).map(|k| f64::from(k % 61) - 30.0).collect(),
        key_presses: [250, 260, 240, 230],
        ..Default::default()
    };
    let mut r = ui::Results::new(
        "Artist - Title [Oni]".into(),
        stats,
        game::Windows::new(5.0),
    );
    r.shown = Instant::now() - Duration::from_secs(10);
    r.replay = Some(PathBuf::from("/nonexistent/replay.json"));
    r
}

/// What `r` draws on a window `width` wide: its texts and what can be clicked.
fn drawn(r: &ui::Results, width: f32) -> (Vec<String>, Vec<crate::hit::Hit>) {
    let mut c = Canvas {
        width,
        audit: true,
        ..Default::default()
    };
    r.draw(&mut c);
    (
        c.texts.iter().map(|(_, t)| t.clone()).collect(),
        c.hits.iter().map(|h| h.hit).collect(),
    )
}

/// Every kind of results has its way back and its main action as buttons beside the keys: a
/// play's (Retry, Watch replay, Export video, the vote), a failed one's (Save replay too),
/// Journey's (Next map), a leaderboard score's (Watch replay as the main action, until its
/// replay is in), practice's, and one whose map has left the library (only the way back). And
/// none of them scrolls.
#[test]
fn every_kind_of_results_has_its_buttons() {
    use crate::hit::Hit;
    let key = Hit::Key;
    let vote_on = crate::online::PlayedMap {
        hash: 1,
        name: "map".into(),
        set_id: None,
    };
    let mut own = full_results();
    own.vote_on = Some(vote_on.clone());
    let mut failed = full_results();
    (failed.failed, failed.keep_replay) = (true, true);
    let mut journey = full_results();
    (journey.journey, journey.journey_save) = (true, true);
    let mut opened = full_results();
    opened.partial = true;
    opened.opened = Some(ui::Opened {
        player: "someone".into(),
        date: 0,
        online: true,
    });
    let mut fetching = full_results();
    fetching.replay = None;
    fetching.opened = Some(ui::Opened {
        player: "someone".into(),
        date: 0,
        online: true,
    });
    let mut practice = full_results();
    practice.part = Some("1:23 - 2:40".into());
    practice.no_pp = Some("practice gets no pp");
    let mut gone = full_results();
    (gone.gone, gone.replay) = (true, None);
    let enter = key(KeyCode::Enter);
    let (r, v, k) = (key(KeyCode::KeyR), key(KeyCode::KeyV), key(KeyCode::KeyK));
    let (like, not) = (key(KeyCode::KeyL), key(KeyCode::KeyN));
    let cases: [(&str, &ui::Results, Vec<Hit>, Vec<Hit>); 7] = [
        ("own", &own, vec![enter, r, v, like, not], vec![k]),
        ("failed", &failed, vec![enter, r, v, k], vec![like]),
        (
            "journey",
            &journey,
            vec![Hit::JourneyNext, Hit::JourneySave, r, v],
            vec![enter],
        ),
        ("opened", &opened, vec![enter, v], vec![r, k]),
        (
            "opened, replay on its way",
            &fetching,
            vec![],
            vec![enter, r, v],
        ),
        ("practice", &practice, vec![enter, r, v], vec![k]),
        ("gone", &gone, vec![], vec![enter, r, v]),
    ];
    for width in [853.3, 640.0] {
        for (name, results, has, lacks) in &cases {
            let (_, hits) = drawn(results, width);
            assert!(
                hits.contains(&key(KeyCode::Escape)),
                "{name} @{width}: no way back"
            );
            for hit in has {
                assert!(hits.contains(hit), "{name} @{width}: no {hit:?}");
            }
            for hit in lacks {
                assert!(!hits.contains(hit), "{name} @{width}: {hit:?}");
            }
            for scroll in [KeyCode::PageDown, KeyCode::PageUp] {
                assert!(!hits.contains(&key(scroll)), "{name} @{width}: scrolls");
            }
        }
    }
}

/// On 4:3 the right column has tabs: a click on one shows it, Tab steps through them and round
/// again. On 16:9 the timing is in the middle card and there are no tabs to click.
#[test]
fn the_results_tabs_show_the_timing_on_narrow_screens() {
    use crate::hit::Hit;
    let mut r = full_results();
    r.pp = Some(123.4);
    let (texts, hits) = drawn(&r, 853.3);
    assert!(texts.iter().any(|t| t == "TIMING"), "the timing on 16:9");
    assert!(!hits.iter().any(|h| matches!(h, Hit::ResultsTab(_))));
    let (texts, hits) = drawn(&r, 640.0);
    let timing = Hit::ResultsTab(ui::Tab::Timing.index());
    assert!(hits.contains(&timing), "a Timing tab on 4:3");
    assert!(!texts.iter().any(|t| t == "TIMING"), "the breakdown first");
    r.tab = Some(ui::Tab::Timing);
    let (texts, _) = drawn(&r, 640.0);
    assert!(texts.iter().any(|t| t == "TIMING"));
    r.next_tab();
    assert_eq!(r.tab, Some(ui::Tab::Performance), "round to the first");
    r.next_tab();
    assert_eq!(r.tab, Some(ui::Tab::Timing));
}

/// The hands' keys are in the note colours the player set (`game::note_colours`): the kats'
/// colour on the outer keys, the dons' on the inner ones.
#[test]
fn the_results_hands_are_in_the_note_colours() {
    game::set_frame_look(Some(game::Look {
        note_colours: multiverse::Colours::own(0x123456, 0x654321),
        ..game::Look::default()
    }));
    let notes = game::note_colours();
    let r = full_results();
    let mut c = Canvas {
        width: 853.3,
        audit: true,
        ..Default::default()
    };
    r.draw(&mut c);
    game::set_frame_look(None);
    let colour = |label: &str| {
        let (range, _) = c
            .texts
            .iter()
            .find(|(_, t)| t.starts_with(label))
            .unwrap_or_else(|| panic!("no {label}"));
        let [red, green, blue, _] = c.shapes[range.start]
            .fill
            .map(|v| (v * 255.0).round() as u32);
        red << 16 | green << 8 | blue
    };
    for (key, want) in [
        ("LK ", notes.kat()),
        ("LD ", notes.don()),
        ("RD ", notes.don()),
        ("RK ", notes.kat()),
    ] {
        assert_eq!(colour(key), want, "{key}");
    }
    assert_eq!(
        [notes.don(), notes.kat()],
        [0x123456, 0x654321],
        "the colours were set"
    );
}

/// The hit errors as a histogram, its axis marked at the hit windows' edges; a score without
/// them (an old one, or a leaderboard score until its replay is played through) says the windows
/// on a line instead, never an empty chart.
#[test]
fn the_timing_shows_the_windows_with_or_without_hit_errors() {
    let r = full_results();
    let great = format!("{:+.0}", r.windows.great);
    let ok = format!("{:+.0} ms", r.windows.ok);
    for width in [853.3, 640.0] {
        let mut r = full_results();
        r.tab = Some(ui::Tab::Timing);
        let (texts, _) = drawn(&r, width);
        assert!(
            texts.contains(&great) && texts.contains(&ok),
            "@{width}: {texts:?}"
        );
        assert!(!texts.iter().any(|t| t == "HIT WINDOWS"));
        r.stats.errors.clear();
        let (texts, _) = drawn(&r, width);
        assert!(
            !texts.contains(&great) && !texts.contains(&ok),
            "@{width}: a chart"
        );
        assert!(
            texts.iter().any(|t| t == "HIT WINDOWS"),
            "@{width}: {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.contains(&format!("±{:.0} ms", r.windows.great))),
            "@{width}: the windows"
        );
    }
}

/// Like and Not for me are buttons: each a box of the control tone that is its click, lighter
/// under the pointer while the other stays as it was.
#[test]
fn the_vote_buttons_light_up_under_the_pointer() {
    use crate::hit::Hit;
    use crate::style::tone;
    let mut r = full_results();
    r.vote_on = Some(crate::online::PlayedMap {
        hash: 1,
        name: "map".into(),
        set_id: None,
    });
    let (like, not) = (Hit::Key(KeyCode::KeyL), Hit::Key(KeyCode::KeyN));
    let draw = |mouse: (f32, f32)| {
        let mut c = Canvas {
            width: 853.3,
            audit: true,
            ..Default::default()
        };
        c.mouse = mouse;
        r.draw(&mut c);
        c
    };
    // The fill of the box under the click `hit`.
    let fill = |c: &Canvas, hit: Hit| {
        let rect = c
            .hits
            .iter()
            .find(|h| h.hit == hit)
            .expect("a vote button")
            .rect;
        let sh = c
            .boxes
            .iter()
            .map(|&b| &c.shapes[b])
            .find(|sh| {
                (sh.center[0] - sh.half[0].abs() - rect[0]).abs() < 0.5
                    && (sh.center[1] - sh.half[1].abs() - rect[1]).abs() < 0.5
                    && (sh.half[0].abs() * 2.0 - rect[2]).abs() < 0.5
            })
            .unwrap_or_else(|| panic!("no box under {hit:?}"));
        sh.fill
    };
    let rest = draw((-1000.0, -1000.0));
    for hit in [like, not] {
        assert_eq!(
            fill(&rest, hit),
            rgba(tone::CONTROL, 1.0),
            "{hit:?} at rest"
        );
    }
    let [x, y, w, h] = rest.hits.iter().find(|h| h.hit == like).unwrap().rect;
    let over = draw((x + w / 2.0, y + h / 2.0));
    assert_eq!(
        fill(&over, like),
        rgba(tone::CONTROL_HOVER, 1.0),
        "Like under the pointer"
    );
    assert_eq!(
        fill(&over, not),
        rgba(tone::CONTROL, 1.0),
        "Not for me stays"
    );
}

/// Fresh results with a deterministic entrance timeline starting at `t = 0`.
fn fresh_results() -> ui::Results {
    let mut r = full_results();
    r.shown = Instant::now();
    r.pp = Some(345.0);
    r.rank = Some((1, 8));
    r.total = Some(ui::Total {
        before: Some(1000.0),
        after: 1012.4,
        rank: Some(42),
        settling: false,
    });
    r.breakdown = Some(pp::Breakdown {
        pp: 345.0,
        difficulty: 200.0,
        accuracy: 145.0,
        if_fc: 380.0,
        if_ss: 420.0,
        ss_difficulty: 220.0,
        ss_accuracy: 200.0,
        stars: 5.5,
        max_combo: 1000,
    });
    r.vote_on = Some(crate::online::PlayedMap {
        hash: 1,
        name: "map".into(),
        set_id: None,
    });
    r
}

fn draw_step(r: &ui::Results, width: f32, dt_ms: f32) -> Canvas {
    render::set_animations(true);
    let mut c = Canvas {
        width,
        dt_ms,
        audit: true,
        ..Default::default()
    };
    r.draw(&mut c);
    c
}

#[test]
fn results_entrance_progresses_from_start_through_mid_timeline_to_settled() {
    let mut r = fresh_results();
    assert!(!r.is_fast_entrance());
    assert_eq!(r.entrance_duration_ms(), 600.0);

    // t = 0: numbers start at 0, grade letter not stamped yet, reward callouts hidden.
    let c0 = draw_step(&r, 853.3, 0.0);
    assert!(!r.entrance_settled());
    assert_eq!(r.entrance_ms(), 0.0);
    let t0: Vec<&str> = c0.texts.iter().map(|(_, s)| s.as_str()).collect();
    assert!(t0.contains(&"0.00%"), "acc starts at 0 at t=0: {t0:?}");
    assert!(t0.contains(&"00000000"), "score starts at 0 at t=0: {t0:?}");
    assert!(!t0.contains(&"A"), "grade letter waits until 120 ms");
    assert!(
        !t0.iter().any(|s| s.starts_with("+12.4")),
        "Change callout waits until 460 ms"
    );
    assert!(
        !t0.iter().any(|s| s.starts_with("#1 of 8")),
        "#1 PB callout waits until 460 ms"
    );
    // Vote buttons are interactive immediately from t = 0.
    assert!(
        c0.hits
            .iter()
            .any(|h| h.hit == hit::Hit::Key(KeyCode::KeyL)),
        "Like button clickable at t=0"
    );

    // t = 220 ms (mid-timeline): grade is visible, numbers are counting up, callouts still hidden.
    let c_mid = draw_step(&r, 853.3, 220.0);
    assert!(!r.entrance_settled());
    assert!((r.entrance_ms() - 220.0).abs() < 0.01);
    let t_mid: Vec<&str> = c_mid.texts.iter().map(|(_, s)| s.as_str()).collect();
    assert!(t_mid.contains(&"A"), "grade letter visible at 220 ms");
    assert!(
        !t_mid.contains(&"0.00%") && !t_mid.contains(&"94.00%"),
        "acc is mid-count-up at 220 ms: {t_mid:?}"
    );
    assert!(
        !t_mid.iter().any(|s| s.starts_with("+12.4")),
        "Change callout still hidden at 220 ms"
    );

    // t = 520 ms: numbers landed, reward callouts visible, still finishing up to 600 ms.
    let c_late = draw_step(&r, 853.3, 300.0);
    assert!(!r.entrance_settled());
    let t_late: Vec<&str> = c_late.texts.iter().map(|(_, s)| s.as_str()).collect();
    assert!(t_late.contains(&"94.00%"), "acc settled by 480 ms");
    assert!(
        t_late.iter().any(|s| s.starts_with("+12.4")),
        "Change callout visible at 520 ms"
    );
    assert!(
        t_late.iter().any(|s| s.starts_with("#1 of 8")),
        "#1 PB callout visible at 520 ms"
    );

    // t = 600 ms: fully settled.
    let c_done = draw_step(&r, 853.3, 80.0);
    assert!(r.entrance_settled());
    assert_eq!(r.entrance_ms(), 600.0);
    assert!(c_done.texts.iter().any(|(_, s)| s == "00812345"));

    // Switching tabs on a narrow layout must not replay the screen entrance.
    let _ = draw_step(&r, 640.0, 16.0);
    r.next_tab();
    assert!(r.entrance_settled());
    let _ = draw_step(&r, 640.0, 16.0);
    assert!(r.entrance_settled());
}

#[test]
fn results_fast_mode_skips_celebration_for_leaderboard_and_replay_scores() {
    for is_opened in [true, false] {
        let mut r = fresh_results();
        if is_opened {
            r.opened = Some(ui::Opened {
                player: "friend".into(),
                date: 0,
                online: true,
            });
        } else {
            r.watched = Some("friend".into());
        }
        assert!(r.is_fast_entrance());
        assert_eq!(r.entrance_duration_ms(), 120.0);

        // At t = 0: values and grade are already final (no count-up or delayed stamp).
        let c0 = draw_step(&r, 853.3, 0.0);
        assert!(!r.entrance_settled());
        let t0: Vec<&str> = c0.texts.iter().map(|(_, s)| s.as_str()).collect();
        assert!(t0.contains(&"94.00%"), "final acc immediately in fast mode");
        assert!(
            t0.contains(&"00812345"),
            "final score immediately in fast mode"
        );
        assert!(t0.contains(&"A"), "grade immediately visible in fast mode");

        // Mid fast-fade at 60 ms, settled by 120 ms.
        let _ = draw_step(&r, 853.3, 60.0);
        assert!(!r.entrance_settled());
        let _ = draw_step(&r, 853.3, 60.0);
        assert!(r.entrance_settled());
        assert_eq!(r.entrance_ms(), 120.0);
    }
}

#[test]
fn results_click_on_empty_space_skips_entrance_to_settled() {
    let mut s = crate::layout_tests::state();
    s.cfg.animations = true;
    s.splash = None;
    let e = crate::layout_tests::entry(0, 0, false);
    s.use_library(vec![e], None);
    let r = Box::new(fresh_results());
    s.scene = crate::screens::results::ResultsScreen::scene(r, 0, None);
    let now = Instant::now();
    s.build_frame(&mut Canvas::default(), now, 853.3);
    assert!(
        !results_of(&mut s).entrance_settled(),
        "fresh results start animating"
    );

    // Click empty non-interactive margin space at (4.0, 240.0) in virtual units.
    let k = (s.window_h / render::VIRTUAL_HEIGHT) as f64;
    let (px, py) = (4.0 * k, 240.0 * k);
    s.mouse_moved(px, py);
    s.mouse = (px, py);
    assert!(s.hit_at(4.0, 240.0).is_none(), "spot must be empty space");
    s.mouse_button(true, None);
    s.mouse_button(false, None);

    assert!(
        results_of(&mut s).entrance_settled(),
        "empty-space click snaps entrance to settled"
    );
}

#[test]
fn results_hotkeys_work_immediately_at_t0_during_entrance() {
    let setup = || {
        let mut s = crate::layout_tests::state();
        s.cfg.animations = true;
        s.splash = None;
        let e = crate::layout_tests::entry(0, 0, false);
        s.use_library(vec![e], None);
        let r = Box::new(fresh_results());
        s.scene = crate::screens::results::ResultsScreen::scene(r, 0, None);
        let now = Instant::now();
        s.build_frame(&mut Canvas::default(), now, 640.0);
        assert!(!results_of(&mut s).entrance_settled());
        (s, now)
    };

    // L / N vote hotkeys work at t = 0.
    let (mut s, now) = setup();
    s.key(KeyCode::KeyL, false, None, now, None);
    assert_eq!(results_of(&mut s).vote, Some(online::MapVote::Like));
    s.key(KeyCode::KeyN, false, None, now, None);
    assert_eq!(results_of(&mut s).vote, Some(online::MapVote::Dislike));

    // Tab switches tabs at t = 0 on 4:3.
    s.key(KeyCode::Tab, false, None, now, None);
    assert_eq!(results_of(&mut s).tab, Some(ui::Tab::Timing));

    // Esc leaves to Song Select immediately at t = 0.
    s.key(KeyCode::Escape, false, None, now, None);
    assert!(s.scene.is_select(), "Esc must work at t=0");

    // Enter starts retry immediately at t = 0.
    let (mut s, now) = setup();
    s.key(KeyCode::Enter, false, None, now, None);
    assert!(
        !s.scene
            .screen_is::<crate::screens::results::ResultsScreen>(),
        "Enter must leave Results immediately at t=0"
    );
}

#[test]
fn vote_button_hover_interpolates_smoothly_over_dt() {
    use crate::hit::Hit;
    use crate::style::tone;
    render::set_animations(true);
    let r = full_results();
    let mut r = r;
    r.vote_on = Some(crate::online::PlayedMap {
        hash: 1,
        name: "map".into(),
        set_id: None,
    });
    let like = Hit::Key(KeyCode::KeyL);
    let draw = |mouse: (f32, f32), dt_ms: f32| {
        let mut c = Canvas {
            width: 853.3,
            dt_ms,
            audit: true,
            ..Default::default()
        };
        c.mouse = mouse;
        r.draw(&mut c);
        c
    };
    let fill = |c: &Canvas| {
        let rect = c.hits.iter().find(|h| h.hit == like).unwrap().rect;
        c.boxes
            .iter()
            .map(|&b| &c.shapes[b])
            .find(|sh| {
                (sh.center[0] - sh.half[0].abs() - rect[0]).abs() < 0.5
                    && (sh.center[1] - sh.half[1].abs() - rect[1]).abs() < 0.5
                    && (sh.half[0].abs() * 2.0 - rect[2]).abs() < 0.5
            })
            .unwrap()
            .fill
    };
    let rest = draw((-1000.0, -1000.0), 16.0);
    let rest_fill = fill(&rest);
    assert_eq!(rest_fill, rgba(tone::CONTROL, 1.0));
    let [x, y, w, h] = rest.hits.iter().find(|h| h.hit == like).unwrap().rect;
    let mid = draw((x + w / 2.0, y + h / 2.0), 26.0);
    let mid_fill = fill(&mid);
    let target_fill = rgba(tone::CONTROL_HOVER, 1.0);
    assert!(
        mid_fill[0] > rest_fill[0] && mid_fill[0] < target_fill[0],
        "expected smooth mid-transition fill, got {mid_fill:?}"
    );
    let mut settled = mid;
    for _ in 0..10 {
        settled = draw((x + w / 2.0, y + h / 2.0), 30.0);
    }
    let end_fill = fill(&settled);
    assert!(
        (end_fill[0] - target_fill[0]).abs() < 0.01,
        "expected hover fill to converge, got {end_fill:?} vs {target_fill:?}"
    );
}
