//! Opt-in, headless measurements of real client paths. No performance assertions depend on
//! wall-clock thresholds; correctness assertions check the compared offset estimates.

use super::*;
use crate::app::run_loop::lock;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

struct CountingAlloc;

thread_local! {
    static ALLOCS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

fn count(bytes: usize) {
    // `try_with`: allocations made while the thread is being torn down are not counted.
    let _ = ALLOCS.try_with(|c| {
        let (n, b) = c.get();
        c.set((n + 1, b + bytes));
    });
}

// SAFETY: forwards every call unchanged to the system allocator; only counts.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

// Per thread, so frames built by tests running side by side don't count each other's.
#[global_allocator]
static COUNTING: CountingAlloc = CountingAlloc;

/// Heap allocations and bytes requested on this thread while `f` runs.
fn count_allocs(f: impl FnOnce()) -> (usize, usize) {
    let before = ALLOCS.get();
    f();
    let after = ALLOCS.get();
    (after.0 - before.0, after.1 - before.1)
}

fn report(name: &str, mut samples: Vec<f64>) {
    samples.sort_by(f64::total_cmp);
    println!(
        "AUDIT {name}: p50_us={:.3} p95_us={:.3}",
        samples[samples.len() / 2],
        samples[samples.len() * 95 / 100]
    );
}

fn measure(name: &str, batch: usize, mut f: impl FnMut()) {
    for _ in 0..3 {
        f();
    }
    let samples = (0..21)
        .map(|_| {
            let at = Instant::now();
            for _ in 0..batch {
                f();
            }
            at.elapsed().as_secs_f64() * 1e6 / batch as f64
        })
        .collect();
    report(name, samples);
}

fn map(notes: usize, slow: bool) -> beatmap::Beatmap {
    let mut map = beatmap::calibration_map(500.0, 0, 64);
    let template = map.notes[0].clone();
    map.notes = (0..notes)
        .map(|i| {
            let time = 2000.0 + i as f64 * 100.0;
            beatmap::Note {
                time,
                end_time: time,
                velocity: if slow && i == notes - 1 { 1e-5 } else { 0.4 },
                ..template.clone()
            }
        })
        .collect();
    map
}

fn game(notes: usize, slow: bool, mods: &str) -> Play {
    Play::new(Game::with_mods(
        map(notes, slow),
        Arc::new(audio::Track {
            samples: Vec::new(),
            rate: 1.0,
            stream: None,
        }),
        None,
        Mods::parse(mods),
    ))
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn offset_hint_history() {
    for n in [200usize, 10_000, 100_000] {
        let mut full = game(64, false, "");
        full.stats_mut().errors = (0..n).map(|i| 8.0 + (i % 41) as f64 - 20.0).collect();
        full.stats_mut().error_offsets = (0..n).map(|i| (i % 5) as f64).collect();
        let mut tail = game(64, false, "");
        tail.stats_mut().errors = full.stats().errors[n.saturating_sub(200)..].to_vec();
        tail.stats_mut().error_offsets =
            full.stats().error_offsets[n.saturating_sub(200)..].to_vec();
        for scaled in [false, true] {
            full.set_ur_scaled_hint(scaled);
            tail.set_ur_scaled_hint(scaled);
            let a = full.offset_suggestion(3.0).unwrap();
            let b = tail.offset_suggestion(3.0).unwrap();
            assert_eq!(
                (a.needed, a.significant, a.estimate.hits),
                (b.needed, b.significant, b.estimate.hits)
            );
            assert_eq!(
                (
                    a.estimate.error_ms,
                    a.estimate.ur,
                    a.estimate.margin_ms,
                    a.estimate.suggested_offset
                ),
                (
                    b.estimate.error_ms,
                    b.estimate.ur,
                    b.estimate.margin_ms,
                    b.estimate.suggested_offset
                )
            );
            measure(&format!("offset/full/{n}/scaled={scaled}"), 100, || {
                black_box(full.offset_suggestion(black_box(3.0)));
            });
            measure(&format!("offset/tail200/{n}/scaled={scaled}"), 100, || {
                black_box(tail.offset_suggestion(black_box(3.0)));
            });
        }
    }
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn rare_slow_note() {
    render::set_frame_theme(Some(render::Theme {
        animations: false,
        ..render::Theme::default()
    }));
    for n in [2_000, 10_000] {
        for (slow, mods) in [(false, ""), (true, ""), (false, "MV"), (true, "MV")] {
            let mut game = game(n, slow, mods);
            game.put_at(3000.0);
            let mut canvas = Canvas::default();
            measure(&format!("draw/{n}/slow={slow}/mods={mods}"), 10, || {
                canvas.clear(853.3);
                game.draw_playfield(&mut canvas, 1.0);
                black_box(canvas.shapes.len());
            });
            println!(
                "AUDIT shapes/{n}/slow={slow}/mods={mods}: {}",
                canvas.shapes.len()
            );
        }
    }
}

fn library(size: usize) -> Vec<Entry> {
    (0..size)
        .map(|i| {
            Entry::new(
                PathBuf::from(format!("/nonexistent/{i} set/map.osu")),
                beatmap::Meta {
                    title: format!("Song {i}"),
                    artist: "Artist".into(),
                    version: "Oni".into(),
                    mode: 1,
                    ..Default::default()
                },
            )
        })
        .collect()
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn library_draw_and_filter() {
    render::set_frame_theme(Some(render::Theme {
        animations: false,
        ..render::Theme::default()
    }));
    for size in [100, 10_000, 50_000] {
        let library = library(size);
        let mut select = Select::new(&library);
        let mut canvas = Canvas::default();
        measure(&format!("select/draw/{size}"), 5, || {
            canvas.clear(853.3);
            select.draw(&mut canvas, &library, 8.33, "", &|_| None, &|_| None);
            black_box(canvas.shapes.len());
        });
        println!("AUDIT select/shapes/{size}: {}", canvas.shapes.len());
        measure(&format!("select/refilter/{size}"), 1, || {
            select.refilter(black_box(&library));
        });
        select.filter = "artist".into();
        measure(&format!("select/search/{size}"), 1, || {
            select.refilter(black_box(&library));
        });
        select.filter.clear();
        select.sort = ui::SortMode::Title;
        measure(&format!("select/title-sort/{size}"), 1, || {
            select.refilter(black_box(&library));
        });
    }
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn skin_and_builtin_sounds() {
    measure("sounds/rebuild/48000", 1, || {
        black_box(audio::hitsound_set(48_000, audio::Custom::default()));
    });
    measure("sounds/medals-only/48000", 1, || {
        black_box(crate::medal_sound::sounds(48_000));
    });
    let dir = std::env::temp_dir().join(format!("taiko-perf-skin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for size in [512, 2048] {
        image::RgbaImage::from_fn(size, size, |x, y| {
            image::Rgba([(x % 251) as u8, (y % 251) as u8, ((x ^ y) % 251) as u8, 255])
        })
        .save(dir.join("taikohitcircle.png"))
        .unwrap();
        measure(&format!("skin/load/{size}px"), 1, || {
            black_box(skin::load("", &skin::Sources::default(), None, Some(&dir)));
        });
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn async_skin_handoff() {
    let dir = std::env::temp_dir().join(format!("taiko-perf-async-skin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    image::RgbaImage::from_fn(2048, 2048, |x, y| {
        image::Rgba([(x % 251) as u8, (y % 251) as u8, ((x ^ y) % 251) as u8, 255])
    })
    .save(dir.join("taikohitcircle.png"))
    .unwrap();
    let loader = skin::Loader::new();
    let key = skin::Key {
        main: String::new(),
        parts: skin::Sources::default(),
        rate: Some(48_000),
        map_dir: Some(dir.clone()),
    };
    let mut requests = Vec::new();
    let mut completions = Vec::new();
    let mut handoffs = Vec::new();
    for _ in 0..21 {
        let at = Instant::now();
        loader.request(key.clone(), true);
        requests.push(at.elapsed().as_secs_f64() * 1e6);
        let deadline = at + Duration::from_secs(10);
        let ready = loop {
            if let Some(ready) = loader.poll() {
                break ready;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        };
        completions.push(at.elapsed().as_secs_f64() * 1e6);
        let at = Instant::now();
        black_box(ready.assets.images.clone());
        black_box(ready.assets.sounds.clone());
        handoffs.push(at.elapsed().as_secs_f64() * 1e6);
        assert!(ready.assets.images.sprites[render::Sprite::HitCircle as usize].is_some());
    }
    report("skin/async/request/2048px", requests);
    report("skin/async/worker-completion/2048px", completions);
    report("skin/async/arc-handoff/2048px", handoffs);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn input_mutex_contention() {
    // A contention probe, not an end-to-end input measurement: run the exact sounds rebuild
    // while holding the same State mutex used by rendering and window event handling.
    let state = Arc::new(Mutex::new(layout_tests::state()));
    let mut samples = Vec::new();
    for _ in 0..21 {
        let shared = state.clone();
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let guard = lock(&shared);
            tx.send(()).unwrap();
            black_box(audio::hitsound_set(48_000, audio::Custom::default()));
            drop(guard);
        });
        rx.recv().unwrap();
        let at = Instant::now();
        drop(lock(&state));
        samples.push(at.elapsed().as_secs_f64() * 1e6);
        worker.join().unwrap();
    }
    report("mutex/sounds-rebuild/wait", samples);
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn result_stars() {
    let dir = std::env::temp_dir().join(format!("taiko-perf-stars-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("map.osu");
    for size in [2_000, 10_000] {
        let mut text = "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:5\nOverallDifficulty:6\nApproachRate:5\nSliderMultiplier:1.4\nSliderTickRate:1\n\n[TimingPoints]\n0,500,4,1,0,100,1,0\n\n[HitObjects]\n".to_string();
        for i in 0..size {
            text.push_str(&format!(
                "256,192,{},1,{},0:0:0:0:\n",
                2000 + i * 100,
                if i % 3 == 0 { 2 } else { 0 }
            ));
        }
        std::fs::write(&path, text).unwrap();
        measure(&format!("results/star-rating/{size}"), 1, || {
            let stars =
                stars::star_rating_played(&path, 1.0, Mods::NONE, 1.0, 0, Default::default());
            assert!(stars.is_some());
            black_box(stars);
        });
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn game_preparation_and_expiry() {
    for n in [2_000, 10_000] {
        let template = map(n, false);
        let track = Arc::new(audio::Track {
            samples: Vec::new(),
            rate: 1.0,
            stream: None,
        });
        let mut samples = Vec::new();
        for _ in 0..21 {
            let map = template.clone();
            let at = Instant::now();
            let game = Play::new(Game::with_mods(map, track.clone(), None, Mods::NONE));
            samples.push(at.elapsed().as_secs_f64() * 1e6);
            black_box(game);
        }
        report(&format!("game/prepare/{n}"), samples);
        for long_roll in [false, true] {
            let mut map = template.clone();
            if long_roll {
                let first = map.notes[0].clone();
                map.notes.insert(
                    0,
                    beatmap::Note {
                        time: 1999.0,
                        end_time: 2000.0 + n as f64 * 100.0,
                        kind: beatmap::Kind::Roll,
                        tick_spacing: 100.0,
                        ..first
                    },
                );
            }
            let mut game = Play::new(Game::with_mods(map, track.clone(), None, Mods::parse("NF")));
            let time = 2000.0 + n as f64 * 50.0;
            game.set_time(time);
            let missed = game.stats().miss;
            measure(
                &format!("game/expiry/{n}/long-roll={long_roll}"),
                100,
                || {
                    game.set_time(black_box(time));
                },
            );
            assert_eq!(game.stats().miss, missed);
        }
    }
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn lazy_map_hash() {
    let dir = std::env::temp_dir().join(format!("taiko-perf-hash-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("map.osu");
    let mut state = layout_tests::state();
    state.scene = SongSelect::scene();
    state.map_offsets.clear();
    state.library = vec![Entry::new(path.clone(), Default::default())];
    state.select = Select::new(&state.library);
    for size in [65_536, 1_048_576, 8_388_608] {
        std::fs::write(&path, vec![b'x'; size]).unwrap();
        black_box(std::fs::read(&path).unwrap()); // Warm filesystem cache, not cold disk claims.
        let mut times = Vec::new();
        for _ in 0..21 {
            let entry = Entry::new(path.clone(), Default::default());
            let at = Instant::now();
            black_box(entry.hash());
            times.push(at.elapsed().as_secs_f64() * 1e6);
        }
        report(&format!("hash/first/{size}"), times);
        let mut times = Vec::new();
        for _ in 0..21 {
            state.library[0] = Entry::new(
                path.clone(),
                beatmap::Meta {
                    mode: 1,
                    ..Default::default()
                },
            );
            let at = Instant::now();
            state.refresh_play_offset();
            times.push(at.elapsed().as_secs_f64() * 1e6);
            assert_eq!(state.play_offset, state.cfg.offset_ms);
        }
        report(&format!("offset-lookup/empty-cache/first/{size}"), times);
        let entry = Entry::new(path.clone(), Default::default());
        entry.hash();
        measure(&format!("hash/cached/{size}"), 1000, || {
            black_box(entry.hash());
        });
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// A stream: `notes` notes `spacing` ms apart, dons and kats, every 8th one big.
fn stream(notes: usize, spacing: f64) -> beatmap::Beatmap {
    let mut m = map(notes, false);
    for (i, n) in m.notes.iter_mut().enumerate() {
        n.time = 2000.0 + i as f64 * spacing;
        n.end_time = n.time;
        n.kind = if i % 3 == 1 {
            beatmap::Kind::Kat
        } else {
            beatmap::Kind::Don
        };
        n.big = i % 8 == 7;
    }
    m
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn dense_playfield() {
    // About 33 and 67 notes a second: far more on screen than `rare_slow_note`'s 10.
    render::set_frame_theme(Some(render::Theme {
        animations: false,
        ..render::Theme::default()
    }));
    let track = Arc::new(audio::Track {
        samples: Vec::new(),
        rate: 1.0,
        stream: None,
    });
    for spacing in [30.0, 15.0] {
        for mods in ["", "HD", "HR,DT", "MV"] {
            let mut game = Play::new(Game::with_mods(
                stream(4_000, spacing),
                track.clone(),
                None,
                Mods::parse(mods),
            ));
            game.put_at(2000.0 + 1000.0 * spacing);
            let mut canvas = Canvas::default();
            measure(&format!("draw/dense/{spacing}ms/mods={mods}"), 10, || {
                canvas.clear(853.3);
                game.draw_playfield(&mut canvas, 1.0);
                black_box(canvas.shapes.len());
            });
            println!(
                "AUDIT shapes/dense/{spacing}ms/mods={mods}: {}",
                canvas.shapes.len()
            );
        }
    }
}

/// Whole frames (`State::build_frame`, the work done under the state lock every frame) on the
/// screens the refactor reshapes, each frame 4 ms after the last.
fn frames(name: &str, s: &mut State, now: &mut Instant) {
    let mut canvas = Canvas::default();
    measure(&format!("frame/{name}"), 5, || {
        *now += Duration::from_millis(4);
        render::set_frame_time(Some(*now));
        canvas.clear(853.3);
        black_box(s.build_frame(&mut canvas, *now, 853.3));
        black_box(canvas.shapes.len());
    });
    let frames = 20;
    let (allocs, bytes) = count_allocs(|| {
        for _ in 0..frames {
            *now += Duration::from_millis(4);
            render::set_frame_time(Some(*now));
            canvas.clear(853.3);
            black_box(s.build_frame(&mut canvas, *now, 853.3));
        }
    });
    println!(
        "AUDIT allocs/frame/{name}: count={} bytes={} shapes={}",
        allocs / frames,
        bytes / frames,
        canvas.shapes.len()
    );
    render::set_frame_time(None);
    cover_report(name, &canvas);
}

/// A chart of `notes` notes `spacing` ms apart, for a client to load and play.
fn stream_chart(notes: i64, spacing: i64) -> regression::maps::Chart {
    use regression::maps::{Chart, Obj};
    Chart {
        name: "perf-stream",
        od: 8.0,
        hp: 5.0,
        slider_multiplier: 1.4,
        tick_rate: 1.0,
        timing: vec!["1000,333.333,4,1,0,100,1,0".into()],
        objects: (0..notes)
            .map(|k| {
                let t = 1000 + k * spacing;
                match k % 8 {
                    7 => Obj::BigDon(t),
                    1 | 4 => Obj::Kat(t),
                    _ => Obj::Don(t),
                }
            })
            .collect(),
    }
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn whole_frames() {
    use regression::harness::{self, *};
    let songs = Songs::new("perf-frames", &[stream_chart(4_000, 30)]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    frames("select", &mut s, &mut now);
    s.open_settings();
    frames("settings", &mut s, &mut now);
    s.close_settings();
    s.open_multiplayer();
    frames("multiplayer-menu", &mut s, &mut now);
    s.scene = SongSelect::scene();
    s.cfg.main_menu = true;
    s.main_menu = Some(menu::Menu::new());
    frames("main-menu", &mut s, &mut now);
    s.main_menu = None;
    s.cfg.main_menu = false;
    s.scene = SongSelect::scene();
    s.open_social();
    frames("select+friends-overlay", &mut s, &mut now);
    s.social.close();
    // No Fail: nothing is hit here, and a failed play would leave the play screen.
    s.cfg.mods = Mods::parse("NF");
    press(&mut s, KeyCode::Enter, now);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    // Into the stream, then a frame every 4 ms (the notes keep coming, nothing is hit).
    let into = instant_of(&s, now, 2_000.0);
    while now < into {
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    frames("play/dense-30ms", &mut s, &mut now);
    assert_eq!(scene_name(&s), "Play", "measured in play, not after it");
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn drum_press_in_play() {
    // A drum key in play through the whole keyboard path (`State::key`: bindings, judging, the
    // hitsound request), each press right on its note; headless: no sound card, so no mixer
    // time is included.
    use regression::harness::{self, *};
    use regression::maps::{self, Player};
    let songs = Songs::new("perf-press", &[stream_chart(4_000, 30)]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    press(&mut s, KeyCode::Enter, now);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    let keys = s.cfg.keys;
    let map = harness::game(&s).unwrap().map().clone();
    let presses = maps::presses(&map, Player::Perfect);
    let mut samples = Vec::new();
    for &(t, k) in presses.iter().take(3 + 201) {
        let at = instant_of(&s, now, t).max(now);
        while now + Duration::from_millis(4) <= at {
            now += Duration::from_millis(4);
            frame(&mut s, now);
        }
        let started = Instant::now();
        s.key(keys[k as usize], false, None, at, None);
        samples.push(started.elapsed().as_secs_f64() * 1e6);
    }
    let stats = &harness::game(&s).expect("still playing").stats();
    assert!(
        stats.great + stats.ok >= 170,
        "the presses were judged as hits: {} great, {} ok, {} miss",
        stats.great,
        stats.ok,
        stats.miss
    );
    report("input/drum-press", samples.split_off(3));
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn journey_large_library_frame() {
    use crate::journey::{MapSource, QueuedMap};
    use regression::harness::{self, *};
    let songs = Songs::new("perf-journey", &[stream_chart(200, 120)]);
    let base = songs.entries().remove(0);
    let n = 20_000usize;
    let mut entries = Vec::with_capacity(n);
    for i in 0..n {
        let path = if i == 0 || i == n - 1 {
            base.path.clone()
        } else {
            PathBuf::from(format!(
                "/home/player/.local/share/osu/Songs/{i} Artist {i} - Song Title {i}/Artist - Song [Oni {i}].osu"
            ))
        };
        // Give index n - 1 its own distinct path so find/position reaches the very end.
        let path = if i == n - 1 {
            PathBuf::from(format!(
                "/home/player/.local/share/osu/Songs/{i} Last Artist - Last Song/Last [Oni].osu"
            ))
        } else {
            path
        };
        let mut meta = base.meta.clone();
        meta.set_id = Some(100_000 + i as u32);
        entries.push(library::Entry::from_parts(
            path,
            meta,
            base.size,
            base.modified,
        ));
    }
    let mut s = state_with(harness::config(), entries);
    let mut now = Instant::now();
    frame(&mut s, now);
    now += Duration::from_millis(16);
    frame(&mut s, now);
    s.mapinfo = None;
    assert_eq!(s.library.len(), n);
    s.open_journey();
    s.journey.gate = None;
    s.journey.needs_level = false;
    s.journey.local_mode = true;
    s.journey.pool_exhausted = true;

    let make_item = |set_id: u32| online::JourneyItem {
        md5: format!("{set_id:032}"),
        map_hash: None,
        set_id: Some(set_id),
        custom_id: None,
        title: "Perf Song".into(),
        artist: "Perf Artist".into(),
        creator: "Mapper".into(),
        version: "Oni".into(),
        stars: 5.5,
        bpm: 180.0,
        length_ms: 90_000,
        rate: None,
        role: "main".into(),
        reason: "Fits your comfort level".into(),
        scroll_velocity: 0.5,
        profile: Default::default(),
    };
    let mut canvas = Canvas::default();

    for (label, source) in [
        ("idx=0", MapSource::Local(s.library[0].path.clone())),
        ("idx=19999", MapSource::Local(s.library[n - 1].path.clone())),
        (
            "cached",
            MapSource::Cached {
                folder: base.path.parent().unwrap().to_path_buf(),
                entry: Box::new(library::Entry::from_parts(
                    PathBuf::from("/tmp/taiko-rs-journey-cache-0/999999 Cached/chart.osu"),
                    base.meta.clone(),
                    base.size,
                    base.modified,
                )),
            },
        ),
    ] {
        s.journey.queue.clear();
        s.journey.queue.push_back(QueuedMap {
            item: make_item(900_000),
            source,
        });
        // Prime one frame so one-time cache misses settle; measure steady-state frames.
        now += Duration::from_millis(16);
        s.build_frame(&mut canvas, now, 853.3);
        measure(&format!("journey/frame-20k/{label}"), 20, || {
            now += Duration::from_millis(16);
            black_box(s.build_frame(&mut canvas, now, 853.3));
        });
    }
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn menu_pixel_rings() {
    // The main menu's drum and the shadows under its notes: discs in 2-unit pixels, every frame.
    render::set_frame_theme(Some(render::Theme::default()));
    let mut canvas = Canvas::default();
    for (name, r, width, px) in [
        ("drum-face", 44.0, 44.0, 2.0),
        ("drum-rim", 44.0, 4.0, 2.0),
        ("note-shadow", 31.0, 31.0, 2.0),
        ("fine-pixels", 44.0, 44.0, 0.5),
    ] {
        measure(&format!("draw/pixel-ring/{name}"), 100, || {
            canvas.clear(853.3);
            menu::pixel_ring(
                &mut canvas,
                [100.0, 100.0],
                r,
                width,
                0,
                px,
                render::rgba(0x23232f, 1.0),
            );
            black_box(canvas.shapes.len());
        });
        println!("AUDIT shapes/pixel-ring/{name}: {}", canvas.shapes.len());
    }
}

/// `State::build_frame` then the real renderer's `submit` (into an image, no window) on a GPU, 1920x1080:
/// what the render thread spends on a frame beyond building it.
#[cfg(feature = "gpu-tests")]
fn gpu_frames(name: &str, s: &mut State, now: &mut Instant, renderer: &mut render::Renderer) {
    gpu_run(name, s, now, renderer);
    // Nearly every map has a picture behind the interface.
    let side = 256u32;
    let picture: Vec<u8> = (0..side * side)
        .flat_map(|i| [(i % side) as u8, (i / side) as u8, 90, 255])
        .collect();
    renderer.set_background(Some(render::BgImage::from_rgba(side, side, &picture)));
    renderer.bg_brightness = 0.5;
    gpu_run(&format!("{name}+background"), s, now, renderer);
    renderer.set_background(None);
    renderer.bg_brightness = 0.0;
}

#[cfg(feature = "gpu-tests")]
fn gpu_run(name: &str, s: &mut State, now: &mut Instant, renderer: &mut render::Renderer) {
    let mut canvas = Canvas::default();
    let mut submit_us = Vec::new();
    let mut build_us = Vec::new();
    let mut writes = (0, 0);
    let mut shapes = 0;
    for i in 0..80 {
        *now += Duration::from_millis(4);
        let started = Instant::now();
        render::set_text_grid(renderer.text_grid());
        render::set_art_grid(Some(renderer.art_grid()));
        render::set_text_bias(renderer.text_bias());
        render::set_frame_time(Some(*now));
        s.build_frame(&mut canvas, *now, renderer.virtual_width());
        render::set_frame_time(None);
        render::set_text_grid(None);
        render::set_art_grid(None);
        let built = started.elapsed();
        let vw = canvas.width.max(1.0);
        let fraction = |[x, y, w, h]: [f32; 4]| {
            [
                x / vw,
                y / render::VIRTUAL_HEIGHT,
                w / vw,
                h / render::VIRTUAL_HEIGHT,
            ]
        };
        let opaque = canvas
            .opaque_rect(None)
            .and_then(|r| canvas.opaque.map(|i| (i, fraction(r))));
        let clips: Vec<_> = canvas
            .clips
            .drain(..)
            .map(|(range, r)| (range, fraction(r)))
            .collect();
        renderer.disc = canvas.disc.map(|d| (d, vw));
        renderer.blur = canvas.blur.clone();
        renderer.glitch = canvas.glitch;
        renderer.take_written();
        let image = renderer.new_image();
        let submitted = Instant::now();
        renderer.submit_image(image, &canvas.shapes, [0.07, 0.07, 0.1], clips, opaque);
        let took = submitted.elapsed();
        renderer.wait_idle();
        if i >= 20 {
            build_us.push(built.as_secs_f64() * 1e6);
            submit_us.push(took.as_secs_f64() * 1e6);
            writes = renderer.take_written();
            shapes = canvas.shapes.len();
            if i == 79 {
                let clear = canvas
                    .shapes
                    .iter()
                    .filter(|sh| sh.fill[3] <= 0.0 && sh.border[3] <= 0.0)
                    .count();
                let off = canvas
                    .shapes
                    .iter()
                    .filter(|sh| {
                        let pad = 64.0 + sh.half[0].max(sh.half[1]);
                        sh.center[0] < -pad
                            || sh.center[0] > vw + pad
                            || sh.center[1] < -pad
                            || sh.center[1] > render::VIRTUAL_HEIGHT + pad
                    })
                    .count();
                println!("AUDIT gpu/{name}/waste: clear={clear} offscreen={off} of {shapes}");
            }
        }
    }
    report(&format!("gpu/{name}/build"), build_us);
    report(&format!("gpu/{name}/submit"), submit_us);
    println!(
        "AUDIT gpu/{name}/writes: calls={} bytes={} shapes={shapes}",
        writes.0, writes.1
    );
}

#[test]
#[ignore = "opt-in performance audit; needs a GPU; run with --features gpu-tests"]
#[cfg(feature = "gpu-tests")]
fn gpu_whole_frames() {
    use regression::harness::{self, *};
    let mut renderer = render::Renderer::headless(1920, 1080);
    let floor = (0..80)
        .map(|_| {
            let image = renderer.new_image();
            let started = Instant::now();
            renderer.empty_frame(&image);
            let took = started.elapsed().as_secs_f64() * 1e6;
            renderer.wait_idle();
            took
        })
        .skip(20)
        .collect();
    report("gpu/empty-frame/submit", floor);
    let songs = Songs::new("perf-gpu", &[stream_chart(4_000, 30)]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    gpu_frames("select", &mut s, &mut now, &mut renderer);
    s.open_settings();
    gpu_frames("settings", &mut s, &mut now, &mut renderer);
    s.close_settings();
    s.scene = SongSelect::scene();
    s.cfg.main_menu = true;
    s.main_menu = Some(menu::Menu::new());
    gpu_frames("main-menu", &mut s, &mut now, &mut renderer);
    s.main_menu = None;
    s.cfg.main_menu = false;
    s.scene = SongSelect::scene();
    s.cfg.mods = Mods::parse("NF");
    press(&mut s, KeyCode::Enter, now);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    let into = instant_of(&s, now, 2_000.0);
    while now < into {
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    gpu_frames("play/dense-30ms", &mut s, &mut now, &mut renderer);
    assert_eq!(scene_name(&s), "Play", "measured in play, not after it");
}

/// Allocations per frame of a dense play, the screen where a weak machine has the least time
/// to spare: pinned so a per-frame `format!` or `clone` doesn't creep back in.
#[test]
fn a_play_frame_allocates_little() {
    use regression::harness::{self, *};
    let songs = Songs::new("perf-allocs", &[stream_chart(400, 30)]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    s.cfg.mods = Mods::parse("NF");
    press(&mut s, KeyCode::Enter, now);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    let into = instant_of(&s, now, 2_000.0);
    while now < into {
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    assert_eq!(scene_name(&s), "Play");
    let mut canvas = Canvas::default();
    for _ in 0..5 {
        now += Duration::from_millis(4);
        canvas.clear(853.3);
        s.build_frame(&mut canvas, now, 853.3);
    }
    let frames = 20;
    let (allocs, _) = count_allocs(|| {
        for _ in 0..frames {
            now += Duration::from_millis(4);
            canvas.clear(853.3);
            black_box(s.build_frame(&mut canvas, now, 853.3));
        }
    });
    let per_frame = allocs / frames;
    println!("allocations per play frame: {per_frame}");
    assert!(per_frame <= 26, "{per_frame} allocations per play frame");
}


fn frame_cost_report(name: &str, rows: &[(&'static str, f64)]) {
    let mut scenes: Vec<&'static str> = Vec::new();
    for (scene, _) in rows {
        if !scenes.contains(scene) {
            scenes.push(scene);
        }
    }
    for scene in scenes {
        let mut costs: Vec<f64> = rows
            .iter()
            .filter(|(s, _)| *s == scene)
            .map(|(_, us)| *us)
            .collect();
        costs.sort_by(f64::total_cmp);
        println!(
            "AUDIT {name}/{scene}: frames={} p50_us={:.1} p99_us={:.1} max_us={:.1}",
            costs.len(),
            costs[costs.len() / 2],
            costs[costs.len() * 99 / 100],
            costs[costs.len() - 1]
        );
    }
    let mut worst: Vec<(usize, &'static str, f64)> = rows
        .iter()
        .enumerate()
        .map(|(i, (scene, us))| (i, *scene, *us))
        .collect();
    worst.sort_by(|a, b| b.2.total_cmp(&a.2));
    for (i, scene, us) in worst.into_iter().take(6) {
        println!("AUDIT {name}/worst: frame={i} scene={scene} us={us:.1}");
    }
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn session_hitches() {
    // Song select -> load -> a perfect play -> results -> song select, every frame timed and
    // labelled by the scene that drew it, so a transition shows as the worst frame of the
    // scene it leaves.
    use regression::harness::{self, *};
    use regression::maps::{self, Player};
    let data = std::env::temp_dir().join(format!("taiko-perf-session-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    config::set_data_folder(Some(data.clone()));
    let mut charts = vec![stream_chart(1_500, 100)];
    charts.extend((0..300).map(|i| maps::Chart {
        name: Box::leak(format!("perf-filler-{i}").into_boxed_str()),
        ..stream_chart(40, 200)
    }));
    let songs = Songs::new("perf-session", &charts);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let mut rows: Vec<(&'static str, f64)> = Vec::new();
    let mut timed = |s: &mut State, now: &mut Instant| {
        let scene = scene_name(s);
        let at = Instant::now();
        frame(s, *now);
        rows.push((scene, at.elapsed().as_secs_f64() * 1e6));
    };
    let started = Instant::now();
    press(&mut s, KeyCode::Enter, now);
    let enter_us = started.elapsed().as_secs_f64() * 1e6;
    println!("AUDIT session/enter-key: us={enter_us:.1}");
    while scene_name(&s) != "Play" {
        std::thread::sleep(Duration::from_millis(1));
        now += Duration::from_millis(8);
        timed(&mut s, &mut now);
    }
    let keys = s.cfg.keys;
    let map = harness::game(&s).unwrap().map().clone();
    let presses = maps::presses(&map, Player::Perfect);
    for &(t, k) in &presses {
        let at = instant_of(&s, now, t).max(now);
        while now + Duration::from_millis(8) <= at {
            now += Duration::from_millis(8);
            timed(&mut s, &mut now);
        }
        s.key(keys[k as usize], false, None, at, None);
    }
    let mut guard = 0;
    while scene_name(&s) == "Play" && guard < 20_000 {
        now += Duration::from_millis(8);
        timed(&mut s, &mut now);
        guard += 1;
    }
    assert_eq!(scene_name(&s), "Results");
    for _ in 0..120 {
        now += Duration::from_millis(8);
        timed(&mut s, &mut now);
    }
    press(&mut s, KeyCode::Escape, now);
    for _ in 0..120 {
        now += Duration::from_millis(8);
        timed(&mut s, &mut now);
    }
    frame_cost_report("session", &rows);
    config::set_data_folder(None);
    std::fs::remove_dir_all(data).unwrap();
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn play_end_pp() {
    // What the play's last frame waits for before the results show: the pp of the finished
    // play, which reads and works the map out on the state thread.
    let dir = std::env::temp_dir().join(format!("taiko-perf-play-pp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("map.osu");
    for size in [1_500usize, 10_000] {
        let mut text = "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:5\nOverallDifficulty:6\nApproachRate:5\nSliderMultiplier:1.4\nSliderTickRate:1\n\n[TimingPoints]\n0,500,4,1,0,100,1,0\n\n[HitObjects]\n".to_string();
        for i in 0..size {
            text.push_str(&format!(
                "256,192,{},1,{},0:0:0:0:\n",
                2000 + i * 100,
                if i % 3 == 0 { 2 } else { 0 }
            ));
        }
        std::fs::write(&path, text).unwrap();
        for mods in ["", "DT"] {
            let mods = Mods::parse(mods);
            let play = pp::Play {
                great: size as u32 - 40,
                ok: 30,
                miss: 10,
                max_combo: size as u32 / 2,
                rate: if mods.has(mods::Mod::DoubleTime) {
                    1.5
                } else {
                    1.0
                },
                mods,
                scroll_speed: 1.0,
                seed: 0,
                half: Default::default(),
            };
            let name = format!("results/play-pp/{size}/{}", mods.list().join("+"));
            let asked = pp::play_pp(&path, &play);
            assert!(asked.is_some());
            measure(&name, 1, || {
                black_box(pp::play_pp(&path, &play));
            });
            let breakdown = pp::breakdown(&path, &play).unwrap();
            println!(
                "AUDIT {name}: pp={:?} if_fc={:?}",
                breakdown.pp, breakdown.if_fc
            );
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn large_frees() {
    // What dropping a song's samples costs the thread that does it: until the audio engine
    // freed them on a thread of its own, that was the render thread, from `position_ms`.
    for minutes in [3usize, 8] {
        let frames = minutes * 60 * 48_000;
        let mut samples = Vec::new();
        for _ in 0..21 {
            let track = Arc::new(audio::Track {
                samples: vec![0.25f32; frames * 2],
                rate: 1.0,
                stream: None,
            });
            let at = Instant::now();
            drop(black_box(track));
            samples.push(at.elapsed().as_secs_f64() * 1e6);
        }
        report(&format!("free/song-{minutes}min"), samples);
    }
    let mut samples = Vec::new();
    for _ in 0..21 {
        let play = game(10_000, false, "");
        let at = Instant::now();
        drop(black_box(play));
        samples.push(at.elapsed().as_secs_f64() * 1e6);
    }
    report("free/play-10000-notes", samples);
}

/// Peak resident memory (kB) since `reset_peak_memory`, from /proc (Linux only).
fn peak_memory_kb() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap_or(0)
}

fn reset_peak_memory() {
    let _ = std::fs::write("/proc/self/clear_refs", "5");
}

fn silent_wav(path: &Path, secs: usize, rate: u32) {
    let frames = secs * rate as usize;
    let mut out = Vec::with_capacity(44 + frames * 4);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + frames * 4) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&((frames * 4) as u32).to_le_bytes());
    for i in 0..frames {
        let t = i as f64 / rate as f64;
        let v = ((t * 220.0 * std::f64::consts::TAU).sin() * 9000.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn song_memory() {
    // The memory a 3 minute song takes to load for a play: what is kept, and the most it
    // takes while it's being prepared (decode, then the speed change).
    let dir = std::env::temp_dir().join(format!("taiko-perf-song-memory-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (source_rate, name) in [(48_000u32, "48k-file"), (44_100, "44.1k-file")] {
        let path = dir.join(format!("song-{name}.wav"));
        silent_wav(&path, 180, source_rate);
        for (speed, keep_pitch) in [(1.0, true), (1.5, true), (0.75, true), (1.5, false)] {
            let before = peak_memory_kb();
            reset_peak_memory();
            let base = peak_memory_kb();
            let track = audio::decode_shared(&path, 48_000).unwrap();
            let track = audio::with_rate(track, 48_000, speed, keep_pitch);
            let peak = peak_memory_kb();
            let kept = track.samples.capacity() * 4;
            println!(
                "AUDIT memory/{name}/speed={speed}/keep_pitch={keep_pitch}: kept_mb={:.1} peak_over_base_mb={:.1}",
                kept as f64 / 1e6,
                (peak.saturating_sub(base)) as f64 / 1e3
            );
            black_box((before, track));
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}


/// What a frame's quads ask of the fragment stage on a 1080p target, in screens: the part of each
/// quad inside its scissor and the screen (`quads`), and of that what a plain shape's outline
/// actually covers (`inked`, the rest is shader work that ends in a discard).
#[derive(Default, Debug, Clone, Copy, PartialEq)]
struct Cover {
    quads: f32,
    inked: f32,
}

const COVER_H: u32 = 1080;

fn cover_of(canvas: &Canvas) -> (Cover, Vec<(f32, Cover, render::Shape)>) {
    let ppu = COVER_H as f32 / render::VIRTUAL_HEIGHT;
    let screen_units = [0.0, 0.0, canvas.width, render::VIRTUAL_HEIGHT];
    let screen_px = canvas.width * ppu * COVER_H as f32;
    let mut total = Cover::default();
    let mut each = Vec::new();
    for (i, sh) in canvas.shapes.iter().enumerate() {
        let quad_px = render::shape_pixels(sh, COVER_H);
        if quad_px == 0.0 {
            continue;
        }
        let mut seen = screen_units;
        for (range, rect) in &canvas.clips {
            if range.contains(&i) {
                let (x0, y0) = (seen[0].max(rect[0]), seen[1].max(rect[1]));
                let (x1, y1) = (
                    (seen[0] + seen[2]).min(rect[0] + rect[2]),
                    (seen[1] + seen[3]).min(rect[1] + rect[3]),
                );
                seen = [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)];
            }
        }
        let pad = render::quad_pad_px(sh.params, ppu) / ppu;
        let quad = [
            sh.center[0] - sh.half[0] - pad,
            sh.center[1] - sh.half[1] - pad,
            2.0 * (sh.half[0] + pad),
            2.0 * (sh.half[1] + pad),
        ];
        let x0 = quad[0].max(seen[0]);
        let y0 = quad[1].max(seen[1]);
        let x1 = (quad[0] + quad[2]).min(seen[0] + seen[2]);
        let y1 = (quad[1] + quad[3]).min(seen[1] + seen[3]);
        let kept = ((x1 - x0).max(0.0) * (y1 - y0).max(0.0)) / (quad[2] * quad[3]);
        let quads = quad_px * kept / screen_px;
        let plain = (-0.5..=9.5).contains(&sh.params[3]) && sh.params[2] <= 0.0;
        let inked = if plain {
            let r = sh.params[0].clamp(0.0, sh.half[0].min(sh.half[1]));
            let area = 4.0 * sh.half[0] * sh.half[1] - (4.0 - std::f32::consts::PI) * r * r;
            if sh.fill[3] <= 0.0 && sh.border[3] > 0.0 {
                // Only the outline's ring.
                let bw = sh.params[1].clamp(0.0, r.max(1.0));
                let (ix, iy) = ((sh.half[0] - bw).max(0.0), (sh.half[1] - bw).max(0.0));
                let ir = (r - bw).max(0.0);
                let inner = 4.0 * ix * iy - (4.0 - std::f32::consts::PI) * ir * ir;
                (area - inner.max(0.0)).max(0.0) * ppu * ppu * kept / screen_px
            } else {
                area * ppu * ppu * kept / screen_px
            }
        } else {
            quads
        };
        let c = Cover {
            quads,
            inked: inked.min(quads),
        };
        total.quads += c.quads;
        total.inked += c.inked;
        each.push((c.quads, c, *sh));
    }
    (total, each)
}

fn cover_report(name: &str, canvas: &Canvas) {
    let (total, mut each) = cover_of(canvas);
    println!(
        "AUDIT cover/{name}: shapes={} quads={:.3} inked={:.3} wasted={:.3}",
        canvas.shapes.len(),
        total.quads,
        total.inked,
        total.quads - total.inked
    );
    each.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (q, c, sh) in each.iter().take(6) {
        println!(
            "AUDIT cover/{name}/top: quad {q:.3} inked {:.3} half {:?} fill {:?} border {:?} p {:?}",
            c.inked, sh.half, sh.fill[3], sh.border[3], sh.params
        );
    }
}

/// One frame of a dense stream (a note every 30 ms) in play, as the GPU is asked to draw it.
fn dense_play_frame() -> Canvas {
    use regression::harness::{self, *};
    let songs = Songs::new("perf-cover", &[stream_chart(4_000, 30)]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    s.cfg.mods = Mods::parse("NF");
    press(&mut s, KeyCode::Enter, now);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    let into = instant_of(&s, now, 2_000.0);
    while now < into {
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    let mut canvas = Canvas::default();
    now += Duration::from_millis(4);
    render::set_frame_time(Some(now));
    canvas.clear(853.3);
    s.build_frame(&mut canvas, now, 853.3);
    render::set_frame_time(None);
    canvas
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn gameplay_cover() {
    cover_report("play/dense-30ms", &dense_play_frame());
}

/// Fill-rate budget of a gameplay frame at 1080p, in screens of pixels the quads cover: no layer
/// the size of the screen sneaks in, and the quads stay close to the shapes inside them.
#[test]
fn a_dense_gameplay_frame_keeps_its_overdraw_in_budget() {
    let canvas = dense_play_frame();
    let (total, each) = cover_of(&canvas);
    let biggest = each.iter().map(|e| e.0).fold(0.0, f32::max);
    println!(
        "quads {:.3} inked {:.3} biggest {biggest:.3}",
        total.quads, total.inked
    );
    assert!(biggest < 0.3, "one quad covers {biggest:.2} screens");
    assert!(total.quads < 1.4, "{:.2} screens of quads", total.quads);
    assert!(
        total.quads - total.inked < 0.12,
        "{:.2} screens of quad outside the shapes",
        total.quads - total.inked
    );
}

#[test]
#[ignore = "opt-in performance audit; run with the perf-audit profile"]
fn picture_textures() {
    // Bytes the media and card textures take: the whole 4096 x 4096 pair before, now what has
    // been filled (a menu: none; song select: the cards in view and a few pictures; a long browse).
    let full = 4 * 4096u64 * 4096 * 2;
    for (what, pictures, cards) in [
        ("startup", 0, 0),
        ("menu", 0, 0),
        ("song-select", 6, 24),
        ("song-select-browsed", 12, 100),
        ("whole-library-browsed", 24, 256),
    ] {
        let now = render::picture_texture_bytes_after(pictures, cards);
        println!(
            "AUDIT textures/{what}: before_mb={} after_mb={:.1}",
            full >> 20,
            now as f64 / 1048576.0
        );
    }
}
