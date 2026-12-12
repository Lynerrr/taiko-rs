//! Whole journeys through the client, as a player makes them with the keyboard: song select,
//! loading, playing with the drum keys, pausing, retrying, the results, the settings and back.

use super::harness::{self, *};
use super::maps::{self, Player};
use super::snapshot::assert_snapshot;
use crate::*;
use std::fmt::Write as _;

const FRAME: Duration = Duration::from_millis(4);

/// A client whose library is `charts`, on song select with the first one selected.
fn client(tag: &str, charts: Vec<maps::Chart>) -> (State, Songs, Instant) {
    let songs = Songs::new(tag, &charts);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    assert_eq!(s.library.len(), charts.len(), "the library is taken in");
    assert_eq!(scene_name(&s), "Select");
    (s, songs, now)
}

/// From song select: Enter, then waits for the map to load.
pub(super) fn start_selected(s: &mut State, now: &mut Instant) {
    press(s, KeyCode::Enter, *now);
    assert!(
        matches!(scene_name(s), "Loading" | "Play"),
        "Enter on song select starts the map, not {}",
        scene_name(s)
    );
    assert!(
        wait_for(s, now, |s| scene_name(s) == "Play"),
        "the map loads"
    );
}

/// Plays the rest of the map in `Play` with `presses` (map time, drum key 0-3) on the keyboard,
/// frame by frame, until the scene changes.
pub(super) fn play_out(s: &mut State, now: &mut Instant, presses: &[(f64, u8)]) {
    let keys = s.cfg.keys;
    let mut next = 0;
    for _ in 0..200_000 {
        if harness::game(s).is_none() {
            return;
        }
        let horizon = *now + FRAME;
        // Presses due before the next frame, each at its own instant.
        while let Some(&(t, k)) = presses.get(next) {
            let at = instant_of(s, *now, t);
            if at > horizon {
                break;
            }
            press(s, keys[k as usize], at.max(*now));
            next += 1;
        }
        *now = horizon;
        frame(s, *now);
    }
    panic!("the play never ended");
}

fn results_stats(s: &State) -> game::Stats {
    match s
        .scene
        .screen_as::<crate::screens::results::ResultsScreen>()
    {
        Some(r) => r.results.stats.clone(),
        _ => panic!("not on the results screen but {}", scene_name(s)),
    }
}

fn line(st: &game::Stats) -> String {
    format!(
        "great {} ok {} miss {} max combo {} score {} rolls {} swells {} strong {}",
        st.great, st.ok, st.miss, st.max_combo, st.score, st.roll_ticks, st.swells, st.strong
    )
}

#[test]
fn tapping_intro_skip_jumps_without_hitting_the_drum() {
    let mut chart = maps::basics();
    chart.objects = vec![maps::Obj::Don(8_000), maps::Obj::Kat(9_000)];
    let (mut s, _songs, mut now) = client("touch-intro-skip", vec![chart]);
    start_selected(&mut s, &mut now);
    s.touch_used = true;
    frame(&mut s, now);
    let [x, y, w, h] = s
        .hits
        .iter()
        .find(|area| area.hit == crate::hit::Hit::SkipIntro)
        .expect("a long intro offers a skip button on touch")
        .rect;
    let scale = f64::from(s.window_h / render::VIRTUAL_HEIGHT);
    s.touch(
        1,
        TouchPhase::Started,
        f64::from(x + w / 2.0) * scale,
        f64::from(y + h / 2.0) * scale,
        now,
        None,
    );
    assert_eq!(s.touch_flash, [None; 4]);
    frame(&mut s, now + FRAME);
    assert!(!harness::game(&s).unwrap().can_skip());
    assert!(
        !s.hits
            .iter()
            .any(|area| area.hit == crate::hit::Hit::SkipIntro)
    );
}

/// Space holds a replay or autoplay instead of skipping its intro, so neither says it skips;
/// a live play of the same map does.
#[test]
fn a_replay_or_autoplay_never_says_space_skips_its_intro() {
    let mut chart = maps::basics();
    chart.objects = vec![maps::Obj::Don(8_000), maps::Obj::Kat(9_000)];
    let (mut s, songs, mut now) = client("replay-intro-prompt", vec![chart]);
    const PROMPT: &str = "SPACE to skip intro";
    start_selected(&mut s, &mut now);
    now += FRAME;
    assert!(shows(&frame(&mut s, now), PROMPT), "a live play offers it");

    let (file, _) = saved_replay(&songs, scores::new_version());
    s.scene = SongSelect::scene();
    s.play = None;
    s.watch_replay(&file);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    now += FRAME;
    let c = frame(&mut s, now);
    assert!(harness::game(&s).unwrap().can_skip(), "still in its intro");
    assert!(!shows(&c, PROMPT), "a replay doesn't offer it");
    press(&mut s, KeyCode::Space, now);
    assert!(
        harness::game(&s).unwrap().can_skip(),
        "Space held the replay, it didn't skip"
    );

    s.scene = SongSelect::scene();
    s.play = None;
    s.cfg.mods = Mods::parse("AT");
    start_selected(&mut s, &mut now);
    now += FRAME;
    let c = frame(&mut s, now);
    assert!(harness::game(&s).unwrap().can_skip());
    assert!(!shows(&c, PROMPT), "autoplay doesn't offer it");
}

/// The main menu keeps Exit as a note on its lane (asking first, as Esc does), while Medals
/// and how long the game has been running live on the player's own profile only.
#[test]
fn the_main_menu_keeps_exit_on_the_lane_and_the_session_in_the_profile() {
    let (mut s, _songs, mut now) = client("main-menu-exit-note", vec![maps::basics()]);
    s.cfg.main_menu = true;
    s.main_menu = Some(menu::Menu::new());
    now += FRAME;
    let c = frame(&mut s, now);
    for gone in ["MEDALS", "Running", "In songs"] {
        assert!(!shows(&c, gone), "{gone} isn't on the main menu");
    }
    assert!(shows(&c, "EXIT"), "Exit is on the main menu lane");
    let exit_idx = menu::ITEMS
        .iter()
        .position(|&i| i == menu::Item::Exit)
        .expect("Exit item");
    assert!(
        s.hits
            .iter()
            .any(|h| h.hit == crate::hit::Hit::MenuItem(exit_idx)),
        "Exit note is clickable"
    );
    s.menu_open(menu::Item::Exit);
    assert!(s.quit_asked, "Exit asks first");
    s.quit_asked = false;
    press(&mut s, KeyCode::Escape, now);
    assert!(s.quit_asked, "so does Esc");
    s.quit_asked = false;

    let profile = |name: &str| profile::View {
        name: name.into(),
        state: profile::State::Loaded(Box::new(online::Profile {
            name: name.into(),
            ..Default::default()
        })),
        relax: false,
    };
    s.mp_menu.account = Some("tester".into());
    s.profile = Some(profile("tester"));
    now += FRAME;
    let c = frame(&mut s, now);
    assert!(
        shows(&c, "Running") && shows(&c, "In songs"),
        "their own profile"
    );
    assert!(
        s.hits
            .iter()
            .any(|h| h.hit == crate::hit::Hit::Key(KeyCode::KeyM)),
        "with its Medals"
    );
    s.profile = Some(profile("someone"));
    now += FRAME;
    assert!(!shows(&frame(&mut s, now), "Running"), "not someone else's");
}

/// Settings in seven sections, each row under the heading it belongs to (Instant restart not
/// under Autoplay, the effects not under Background, Discord and crash reports not under
/// Notifications), the rarely needed rows in a section's Advanced group, closed at first and
/// opened by its row, and every row still found by the search, a found row's group opening.
#[test]
fn settings_have_seven_sections_with_their_rows_under_the_right_headings() {
    use settings::{ITEMS, Item, Listed, SECTIONS};
    let (mut s, _songs, _now) = client("settings-sections", vec![maps::basics()]);
    s.open_settings();
    assert_eq!(SECTIONS.len(), 7);
    let mut seen = std::collections::HashSet::new();
    for (_, item) in ITEMS {
        assert!(seen.insert(format!("{item:?}")), "{item:?} listed once");
    }
    let heading_of = |s: &State, item: Item| {
        let at = ITEMS.iter().position(|(_, it)| *it == item).unwrap();
        let mut heading = None;
        for line in s.settings_ui.listed(settings::section_of(at)) {
            match line {
                Listed::Heading(h) => heading = Some(h),
                Listed::Row(i) if i == at => return heading,
                Listed::Row(_) => {}
            }
        }
        panic!("{item:?} isn't listed")
    };
    assert_eq!(
        heading_of(&s, Item::InstantRestart),
        Some("Pause and retry")
    );
    for item in [
        Item::KiaiEffects,
        Item::HitFlyStyle,
        Item::PreviewDrum,
        Item::BlackLane,
    ] {
        assert_eq!(heading_of(&s, item), Some("Effects"), "{item:?}");
    }
    assert_eq!(heading_of(&s, Item::MenuGlitch), Some("Main menu"));
    for item in [Item::DiscordPresence, Item::CrashReports] {
        assert_eq!(heading_of(&s, item), Some("Privacy"), "{item:?}");
    }
    // A hidden row shown doesn't move the headings around it.
    let headings = |s: &State| {
        s.settings_ui
            .listed(SECTIONS.len() - 1)
            .into_iter()
            .filter_map(|l| match l {
                Listed::Heading(h) => Some(h),
                Listed::Row(_) => None,
            })
            .collect::<Vec<_>>()
    };
    let before = headings(&s);
    s.settings_ui.krokodil = true;
    assert_eq!(headings(&s), before);
    assert_eq!(heading_of(&s, Item::KrokodilKoban), Some("Online"));
    s.settings_ui.krokodil = false;

    // Advanced: closed at first, its row opens it.
    let audio = SECTIONS.iter().position(|(n, _)| *n == "AUDIO").unwrap();
    let row = |item: Item| ITEMS.iter().position(|(_, it)| *it == item).unwrap();
    let listed = |s: &State, item: Item| {
        s.settings_ui
            .listed(audio)
            .into_iter()
            .any(|l| matches!(l, Listed::Row(i) if i == row(item)))
    };
    assert!(listed(&s, Item::Advanced(audio)));
    assert!(!listed(&s, Item::AudioBuffer), "closed at first");
    s.settings_ui.cursor = row(Item::Advanced(audio));
    press(&mut s, KeyCode::Enter, Instant::now());
    assert!(listed(&s, Item::AudioBuffer), "Enter on its row opens it");
    press(&mut s, KeyCode::ArrowDown, Instant::now());
    assert_eq!(
        s.settings_ui.item(),
        Item::AudioBuffer,
        "the arrows walk into it"
    );
    s.settings_ui.cursor = row(Item::Advanced(audio));
    press(&mut s, KeyCode::Enter, Instant::now());
    assert!(!listed(&s, Item::AudioBuffer), "and closes it");
    assert!(
        !s.cfg.to_text().contains("advanced"),
        "never saved: closed on every start"
    );

    // Every row is found by its name, closed groups or not; the one found shows once the
    // search is left, and its group stays open when the cursor moves out of it.
    for (i, (_, item)) in ITEMS.iter().enumerate() {
        if !s.settings_ui.shows(*item) {
            continue;
        }
        s.settings_ui.advanced = Default::default();
        s.settings_ui
            .set_search(item.label().to_string(), &|_| String::new());
        s.settings_ui.cursor = i;
        s.settings_ui.clear_search();
        assert!(s.settings_ui.lists(i), "{item:?} found and shown");
        s.settings_ui.move_cursor(-1);
        assert!(s.settings_ui.lists(i), "{item:?} still shown after moving");
    }
    for (i, (_, item)) in ITEMS.iter().enumerate() {
        if s.settings_ui.shows(*item) {
            let found = crate::settings_search::find(item.label(), &|_| String::new(), &|it| {
                s.settings_ui.shows(it)
            });
            assert!(found.contains(&i), "{item:?} found by its name");
        }
    }
}

#[test]
fn picture_copies_made_ahead_wait_while_a_map_is_played() {
    // Song select's cards make copies of every set's picture in the background, and its hasher
    // hashes maps; decoding/hashing takes cores, which a low-end CPU can't spare mid-song.
    let (mut s, _songs, mut now) = client("prewarm-hold", vec![maps::rolls_and_swells()]);
    let held = |s: &State| (s.pictures.held(), s.card_pictures.held(), s.hasher.held());
    assert_eq!(held(&s), (false, false, false), "song select: they go on");
    start_selected(&mut s, &mut now);
    now += FRAME;
    frame(&mut s, now);
    assert_eq!(held(&s), (true, true, true), "playing: they wait");
    let map = harness::game(&s).unwrap().map().clone();
    play_out(&mut s, &mut now, &maps::presses(&map, Player::Perfect));
    assert!(
        wait_for(&mut s, &mut now, |s| scene_name(s) == "Results"),
        "the results come after the map"
    );
    // The hold follows the scene a frame behind (set as a frame starts).
    now += FRAME;
    frame(&mut s, now);
    assert_eq!(held(&s), (false, false, false), "the song over: they go on");
}

#[test]
fn a_map_is_played_with_the_keyboard_from_song_select_to_the_results_and_back() {
    let (mut s, _songs, mut now) = client("journey", vec![maps::rolls_and_swells()]);
    start_selected(&mut s, &mut now);
    let map = harness::game(&s).unwrap().map().clone();
    play_out(&mut s, &mut now, &maps::presses(&map, Player::Perfect));
    assert!(
        wait_for(&mut s, &mut now, |s| scene_name(s) == "Results"),
        "the results come after the map"
    );
    let st = results_stats(&s);
    assert_eq!((st.ok, st.miss), (0, 0), "{}", line(&st));
    assert_eq!(
        st.great as usize,
        map.notes
            .iter()
            .filter(|n| n.kind == beatmap::Kind::Don || n.kind == beatmap::Kind::Kat)
            .count()
    );
    assert_snapshot("flows-keyboard-play-perfect", &line(&st));
    // Back to song select.
    press(&mut s, KeyCode::Escape, now);
    run_until(&mut s, &mut now, FRAME, 50, |s| scene_name(s) == "Select");
    assert_eq!(scene_name(&s), "Select");
}

#[test]
fn a_play_on_a_downloaded_custom_map_reports_nothing_of_its_own() {
    // A set from the site keeps its number in its folder, uploaded by this player or not: only
    // the server can tell whose it is, from the play it's sent.
    let (mut s, songs, mut now) = client("custom-not-own", vec![maps::basics()]);
    std::fs::write(
        songs.paths[0]
            .parent()
            .unwrap()
            .join(crate::custom::SIDECAR),
        "{\"id\": 12}\n",
    )
    .unwrap();
    s.cfg.online_token = "t".into();
    crate::ura::take_reported();
    start_selected(&mut s, &mut now);
    let map = harness::game(&s).unwrap().map().clone();
    play_out(&mut s, &mut now, &maps::presses(&map, Player::Perfect));
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Results"));
    // Tests play muted, which is all the game itself has to tell.
    assert_eq!(crate::ura::take_reported(), vec![crate::ura::Event::Deaf]);
}

#[test]
fn the_pp_of_a_play_comes_from_the_map_read_while_it_was_played() {
    // Saving the play is where its pp shows; tests have no data folder of their own.
    let data = std::env::temp_dir().join(format!("taiko-rs-pp-prepared-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    config::set_data_folder(Some(data.clone()));
    let (mut s, _songs, mut now) = client("pp-prepared", vec![maps::basics()]);
    start_selected(&mut s, &mut now);
    assert!(s.pp_prepared.is_busy(), "the map is read for its pp");
    let map = harness::game(&s).unwrap().map().clone();
    play_out(&mut s, &mut now, &maps::presses(&map, Player::Jitter(30.0)));
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Results"));
    assert!(s.pp_prepared.is_idle(), "the end of the play took it");
    let st = results_stats(&s);
    let fresh = pp::play_pp(
        &s.library[0].path,
        &pp::Play {
            great: st.great,
            ok: st.ok,
            miss: st.miss,
            max_combo: st.max_combo,
            rate: 1.0,
            mods: Mods::NONE,
            scroll_speed: s.cfg.scroll_speed,
            seed: 0,
            half: Default::default(),
        },
    );
    assert!(fresh.is_some());
    assert_eq!(s.scores.last().unwrap().pp, fresh, "the saved play's pp");
    config::set_data_folder(None);
    let _ = std::fs::remove_dir_all(data);
}

#[test]
fn a_play_that_gets_no_pp_reads_no_map_for_it() {
    let (mut s, _songs, mut now) = client("pp-not-prepared", vec![maps::basics()]);
    s.cfg.mods = Mods::parse("AT");
    start_selected(&mut s, &mut now);
    assert!(s.pp_prepared.is_idle());
}

#[test]
fn keyboard_play_judges_like_the_replay_of_it() {
    // The same presses, live on the keyboard and played back as a replay: the same results.
    for (chart, player) in [
        (maps::basics(), Player::Jitter(50.0)),
        (maps::big_notes(), Player::WrongColour(3)),
        (maps::sv_and_kiai(), Player::Skips(4)),
    ] {
        let name = chart.name;
        let beatmap = chart.beatmap();
        let presses = maps::presses(&beatmap, player);
        let replayed = super::gameplay::play(&beatmap, player, &[]);
        let (mut s, _songs, mut now) = client(&format!("vs-replay-{name}"), vec![chart]);
        start_selected(&mut s, &mut now);
        play_out(&mut s, &mut now, &presses);
        assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Results"));
        let live = results_stats(&s);
        assert_eq!(
            line(&live),
            line(replayed.stats()),
            "{name}: live vs replay"
        );
    }
}

fn settings_skin_archive(tag: &str) -> (Songs, PathBuf) {
    use std::io::Write as _;
    let scratch = Songs::new(tag, &[]);
    config::set_data_folder(Some(scratch.dir.clone()));
    let skins = skin::own_dir().unwrap();
    std::fs::create_dir_all(&skins).unwrap();
    let path = skins.join("New skin.osk");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    zip.start_file("skin.ini", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"[General]\nVersion: latest\n").unwrap();
    zip.finish().unwrap();
    (scratch, path.with_extension(""))
}

#[test]
fn opening_skin_choices_does_not_wait_for_archive_extraction() {
    let (_scratch, installed) = settings_skin_archive("skin-list-worker");
    let mut s = state_with(harness::config(), Vec::new());
    let mut now = Instant::now();
    s.open_settings();
    s.open_choices(Item::Skin);
    assert_eq!(
        s.settings_ui.choices.as_ref().unwrap().names,
        [built_in_text()]
    );
    assert!(s.skin_names_job.is_busy());
    assert!(wait_for(&mut s, &mut now, |s| {
        s.settings_ui
            .choices
            .as_ref()
            .unwrap()
            .names
            .iter()
            .any(|n| n == "New skin")
    }));
    assert!(installed.join("skin.ini").is_file());
    config::set_data_folder(None);
}

#[test]
fn a_changed_skin_previews_its_don_after_installing_the_new_hitsounds() {
    let (_scratch, _) = settings_skin_archive("skin-don-preview");
    let mut s = state_with(harness::config(), Vec::new());
    let mut now = Instant::now();
    s.open_settings();
    s.open_choices(Item::Skin);
    assert!(wait_for(&mut s, &mut now, |s| !s.skin_names_job.is_busy()));
    let audio = audio::Engine::silent_for_tests(48_000);
    let commands = audio.commands_for_tests();
    s.audio = Some(audio);
    let index = s
        .settings_ui
        .choices
        .as_ref()
        .unwrap()
        .names
        .iter()
        .position(|n| n == "New skin")
        .unwrap();
    s.pick_choice(index);
    assert!(
        commands
            .try_iter()
            .all(|cmd| !matches!(cmd, audio::Cmd::Sfx(audio::Sfx::Don, _)))
    );
    let until = Instant::now() + Duration::from_secs(3);
    while s.skin_preview_pending && Instant::now() < until {
        s.poll_skin();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(commands.try_recv(), Ok(audio::Cmd::Sounds(_))));
    assert!(matches!(
        commands.try_recv(),
        Ok(audio::Cmd::Sfx(audio::Sfx::Don, _))
    ));
    config::set_data_folder(None);
}

fn saved_replay(songs: &Songs, version: u32) -> (PathBuf, scores::Replay) {
    let entry = songs.entries().remove(0);
    let map = beatmap::load(&entry.path).unwrap();
    let mut replay = super::gameplay::replay(maps::presses(&map, Player::Perfect), &[], version);
    replay.map_hash = entry.hash();
    replay.map_path = entry.path.to_string_lossy().into_owned();
    replay.map_label = entry.label();
    let file = songs.dir.join("replay.json");
    std::fs::write(&file, replay.to_json().unwrap()).unwrap();
    (file, replay)
}

#[test]
fn watching_an_old_replay_uses_its_scoring_rule() {
    let (mut s, songs, mut now) = client("old-replay-scoring", vec![maps::basics()]);
    let (file, replay) = saved_replay(&songs, 2);
    let map = beatmap::load(&songs.paths[0]).unwrap();
    let mut expected = scores::replay_game(&map, &super::gameplay::silent_track(1.0), &replay);
    expected.set_time(5_000.0);
    s.watch_replay(&file);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    let game = s.play.as_deref_mut().unwrap();
    game.set_time(5_000.0);
    assert!(expected.stats().great > 0);
    assert_eq!(game.stats().score, expected.stats().score);
}

#[test]
fn replay_live_pp_uses_the_recorded_scroll_speed() {
    let (mut s, songs, mut now) = client("replay-scroll-pp", vec![maps::basics()]);
    let (file, mut replay) = saved_replay(&songs, scores::new_version());
    replay.scroll_speed = 0.6;
    s.cfg.scroll_speed = 1.1;
    std::fs::write(&file, replay.to_json().unwrap()).unwrap();
    s.watch_replay(&file);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    let game = s.play.as_deref_mut().unwrap();
    game.seek(5_000.0, None, 0.0);
    let at = Instant::now();
    game.update(at, None, 0.0);
    let st = game.stats();
    let counts = (st.great, st.ok, st.miss, st.max_combo);
    assert!(counts.0 > 0);
    let mut expected = pp::Live::start(
        songs.paths[0].clone(),
        stars::read,
        replay.rate,
        Mods::NONE,
        replay.scroll_speed,
        replay.seed,
        replay.half_rule(),
    )
    .unwrap();
    let mut reference = None;
    for _ in 0..200 {
        game.update(at, None, 0.0);
        reference = expected.update(counts.0, counts.1, counts.2, counts.3);
        if !game.live_pp_busy() && expected.is_current() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let expected = reference.unwrap();
    assert!(expected > 0.0);
    assert_eq!(game.live_pp_value(), Some(expected));
}

#[test]
fn replay_speed_changes_the_silent_clock_without_an_audio_device() {
    let (mut s, songs, mut now) = client("replay-silent-speed", vec![maps::basics()]);
    let (file, replay) = saved_replay(&songs, scores::new_version());
    s.watch_replay(&file);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    assert!(s.audio.is_none());

    press(&mut s, KeyCode::ArrowUp, now);
    now += FRAME;
    frame(&mut s, now);
    let speed = s.replay_speed_wanted;
    assert!(speed > 1.0);
    assert_eq!(s.replay_speed, speed);
    let game = harness::game(&s).unwrap();
    assert_eq!(game.track().frames(), 0);
    assert_eq!(game.track().rate(), replay.rate * speed);
    let before = game.time();
    now += Duration::from_millis(100);
    frame(&mut s, now);
    let elapsed = harness::game(&s).unwrap().time() - before;
    assert!((elapsed - 100.0 * replay.rate * speed).abs() < 0.001);

    press(&mut s, KeyCode::ArrowDown, now);
    frame(&mut s, now + FRAME);
    assert_eq!(s.replay_speed, 1.0);
    assert_eq!(harness::game(&s).unwrap().track().rate(), replay.rate);
}

#[test]
fn replay_music_keeps_its_pitch_setting_when_watched_edited_and_sped_up() {
    let songs = Songs::new("replay-pitch", &[maps::basics()]);
    let path = songs.paths[0].with_file_name("audio.wav");
    let chart = std::fs::read_to_string(&songs.paths[0]).unwrap();
    std::fs::write(&songs.paths[0], chart.replace("audio.mp3", "audio.wav")).unwrap();
    let samples: Vec<i16> = (0..48_000 * 2)
        .flat_map(|i| [if i % 213 < 98 { 9_000 } else { -7_000 }; 2])
        .collect();
    video::write_wav(&path, &samples, 48_000).unwrap();
    let (file, mut replay) = saved_replay(&songs, scores::new_version());
    replay.rate = 1.3;
    replay.keep_pitch = false;
    std::fs::write(&file, replay.to_json().unwrap()).unwrap();
    let mut s = state_with(harness::config(), songs.entries());
    s.cfg.rate_keep_pitch = true;
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    s.audio = Some(audio::Engine::silent_for_tests(48_000));
    let source = audio::decode_shared(&path, 48_000).unwrap();
    let expected = |rate| audio::with_rate(source.clone(), 48_000, rate, false);
    let playing = |s: &State| {
        s.game()
            .unwrap()
            .track()
            .clone()
            .into_any()
            .downcast::<Track>()
            .unwrap()
    };
    s.watch_replay(&file);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    assert!(
        playing(&s).samples == expected(replay.rate).samples,
        "watch pitch"
    );
    press(&mut s, KeyCode::ArrowUp, now);
    assert!(wait_for(&mut s, &mut now, |s| s.replay_speed > 1.0));
    assert!(
        playing(&s).samples == expected(replay.rate * s.replay_speed).samples,
        "watch pitch after a speed change",
    );
    s.open_video_editor(&file);
    assert!(wait_for(&mut s, &mut now, |s| {
        s.scene
            .screen_as::<screens::video_edit::VideoEdit>()
            .is_some_and(|v| v.ed.map.is_some())
    }));
    let editor = s
        .scene
        .screen_as::<screens::video_edit::VideoEdit>()
        .unwrap();
    let (_, track) = editor.ed.map.as_ref().unwrap();
    assert!(
        track.samples == expected(replay.rate).samples,
        "video pitch"
    );
}

#[test]
fn silent_playback_uses_the_map_speed() {
    let (mut s, _songs, mut now) = client("silent-speed", vec![maps::basics()]);
    s.cfg.mods = Mods::parse("DT");
    start_selected(&mut s, &mut now);
    assert_eq!(s.game().unwrap().rate(), 1.5);
    let (editor_track, _) = s.spawn_track_loader(0, 0.75);
    let editor_track = editor_track
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    assert_eq!(editor_track.rate, 0.75);
}

#[test]
fn restart_from_results_does_not_load_a_map_that_is_gone() {
    let (mut s, _songs, mut now) = client("restart-missing-map", vec![maps::basics()]);
    finish_selected(&mut s, &mut now);
    s.scene.screen_mut::<ResultsScreen>().unwrap().gone = true;
    s.restart_map();
    assert_eq!(scene_name(&s), "Results");
    assert!(s.pending_restart.is_none());
}

#[test]
fn calibration_does_not_autoplay_with_autoplay_enabled() {
    let mut s = state_with(harness::config(), Vec::new());
    s.auto = true;
    s.start_calibration_as(true);
    let mut now = Instant::now();
    for _ in 0..65 {
        frame(&mut s, now);
        now += Duration::from_millis(100);
    }
    let game = s.game().unwrap();
    assert!(game.stats().miss > 0);
    assert_eq!((game.stats().great, game.stats().ok), (0, 0));
}

#[test]
fn the_mod_header_leaves_room_for_the_score_and_shows_basic_hotkeys() {
    let (mut s, _songs, now) = client("mod-header-hint", vec![maps::basics()]);
    press(&mut s, KeyCode::F1, now);
    let c = frame_on(&mut s, now + FRAME, 640.0);
    assert!(shows(&c, "Arrows move"));
    assert!(shows(&c, "Space toggles"));
    assert!(shows(&c, "Esc closes"));
    assert!(shows(&c, "score x"));
}

#[test]
fn multiverse_shows_which_value_the_player_is_editing() {
    let (mut s, _songs, now) = client("multiverse-input-hint", vec![maps::basics()]);
    s.cfg.mods = Mods::parse("MV");
    press(&mut s, KeyCode::F1, now);
    press(&mut s, KeyCode::KeyC, now);
    assert_eq!(s.customization_tab(), Some(mods::Mod::Multiverse));
    press(&mut s, KeyCode::KeyE, now);
    assert!(shows(&frame(&mut s, now + FRAME), "Don and kat colours"));
    press(&mut s, KeyCode::Escape, now);
    press(&mut s, KeyCode::KeyS, now);
    assert!(shows(&frame(&mut s, now + FRAME), "Preset name"));
}

#[test]
fn od_override_default_button_resets_the_value() {
    let (mut s, _songs, now) = client("od-override-default-button", vec![maps::basics()]);
    s.cfg.mods = Mods::parse("OV");
    s.cfg.od_override = 3.0;
    press(&mut s, KeyCode::F1, now);
    press(&mut s, KeyCode::KeyC, now);
    assert_eq!(s.customization_tab(), Some(mods::Mod::OdOverride));
    let c = frame(&mut s, now + FRAME);
    assert!(shows(&c, "Default"));
    let [x, y, w, h] = s
        .hits
        .iter()
        .find(|area| area.hit == hit::Hit::Key(KeyCode::KeyD))
        .expect("the Default action")
        .rect;
    let scale = f64::from(s.window_h / render::VIRTUAL_HEIGHT);
    s.mouse_moved(
        f64::from(x + w / 2.0) * scale,
        f64::from(y + h / 2.0) * scale,
    );
    s.mouse_button(true, None);
    s.mouse_button(false, None);
    assert_eq!(s.cfg.od_override, od_override::DEFAULT);
}

#[test]
fn f12_takes_a_screenshot_over_the_mod_select_and_its_panels() {
    let (mut s, _songs, now) = client("shot-over-mods", vec![maps::rolls_and_swells()]);
    press(&mut s, KeyCode::F1, now);
    assert!(s.mod_select.is_some(), "F1 opens the mod select");
    press(&mut s, KeyCode::F12, now);
    assert!(s.screenshot_due, "F12 over the mod select");
    assert!(s.mod_select.is_some(), "and the mod select stays open");

    s.screenshot_due = false;
    s.open_customization(crate::mods::Mod::OdOverride);
    assert!(s.customization_tab().is_some());
    press(&mut s, KeyCode::F12, now);
    assert!(s.screenshot_due, "F12 over a mod's customization");
    assert!(s.customization_tab().is_some(), "which stays open");
    s.od_setup = None;

    s.screenshot_due = false;
    press(&mut s, KeyCode::KeyS, now);
    assert!(s.preset_naming.is_some(), "S names a preset");
    press(&mut s, KeyCode::F12, now);
    assert!(s.screenshot_due, "F12 while a preset is being named");
    assert!(s.preset_naming.is_some(), "which goes on");
}

#[test]
fn pausing_resuming_retrying_and_quitting() {
    let (mut s, _songs, mut now) = client("pause", vec![maps::basics()]);
    let mut log = String::new();
    start_selected(&mut s, &mut now);
    run_until(&mut s, &mut now, FRAME, 300, |_| false);
    // Escape pauses: the menu shows and the clock stops.
    press(&mut s, KeyCode::Escape, now);
    let c = frame(&mut s, now);
    let paused = harness::game(&s).unwrap().paused();
    let _ = writeln!(log, "after Escape: {} paused {:?}", scene_name(&s), paused);
    assert!(paused.is_some(), "Escape pauses");
    let t = harness::game(&s).unwrap().time();
    run_until(&mut s, &mut now, FRAME, 200, |_| false);
    assert_eq!(
        harness::game(&s).unwrap().time(),
        t,
        "paused, the map time stands still"
    );
    let _ = writeln!(log, "pause menu says: {:?}", pause_menu(&c));
    // Escape again resumes (after a countdown).
    press(&mut s, KeyCode::Escape, now);
    run_until(&mut s, &mut now, FRAME, 2000, |s| {
        harness::game(s).is_some_and(|g| g.paused().is_none() && g.resuming().is_none())
    });
    let g = harness::game(&s).unwrap();
    let _ = writeln!(
        log,
        "after the second Escape: paused {:?} resuming {}",
        g.paused(),
        g.resuming().is_some()
    );
    run_until(&mut s, &mut now, FRAME, 100, |_| false);
    assert!(harness::game(&s).unwrap().time() > t, "playing again");
    // Retry from the pause menu: the map starts over.
    press(&mut s, KeyCode::Escape, now);
    press(&mut s, KeyCode::ArrowDown, now);
    press(&mut s, KeyCode::Enter, now);
    let _ = writeln!(log, "retry: {}", scene_name(&s));
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    let restarted = harness::game(&s).unwrap();
    assert_eq!(
        restarted.stats().great + restarted.stats().miss,
        0,
        "a fresh play"
    );
    // Quit to song select from the pause menu (its last item).
    press(&mut s, KeyCode::Escape, now);
    for _ in 1..game::PAUSE_ITEMS {
        press(&mut s, KeyCode::ArrowDown, now);
    }
    press(&mut s, KeyCode::Enter, now);
    run_until(&mut s, &mut now, FRAME, 50, |s| scene_name(s) == "Select");
    let _ = writeln!(log, "quit: {}", scene_name(&s));
    assert_eq!(scene_name(&s), "Select");
    assert_snapshot("flows-pause-retry-quit", &log);
}

/// The pause menu's items as drawn.
fn pause_menu(c: &crate::hit::Canvas) -> Vec<&'static str> {
    let mut v = vec![
        "Continue",
        "Retry",
        "Playfield size",
        "Settings",
        "Quit to song select",
    ];
    assert_eq!(v.len(), game::PAUSE_ITEMS);
    v.retain(|l| shows(c, l));
    v
}

#[test]
fn a_failed_play_ends_on_the_results_as_failed() {
    let mut cfg = harness::config();
    cfg.mods = Mods::parse("SD");
    let songs = Songs::new("failed", &[maps::basics()]);
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    start_selected(&mut s, &mut now);
    let map = harness::game(&s).unwrap().map().clone();
    play_out(&mut s, &mut now, &maps::presses(&map, Player::Skips(10)));
    let failed_early = scene_name(&s);
    let _ = wait_for(&mut s, &mut now, |s| scene_name(s) != "Play");
    let mut log = format!("after the miss: {failed_early} -> {}\n", scene_name(&s));
    if let Some(r) = s
        .scene
        .screen_as::<crate::screens::results::ResultsScreen>()
    {
        let _ = writeln!(
            log,
            "failed {} {}",
            r.results.failed,
            line(&r.results.stats)
        );
    }
    assert_snapshot("flows-sudden-death-fail", &log);
}

#[test]
fn a_toast_lasts_by_the_frames_clock_not_the_wall_clocks() {
    let (mut s, _songs, mut now) = client("toast-clock", vec![maps::basics()]);
    // Frames far ahead of the wall clock, as a slow machine's catching-up test frames are.
    now += Duration::from_secs(10);
    frame(&mut s, now);
    s.toast("saved".into());
    let c = frame(&mut s, now);
    assert!(shows(&c, "saved"), "shown as it comes");
    now += Duration::from_millis(1400);
    let c = frame(&mut s, now);
    assert!(shows(&c, "saved"), "still up 1.4 s later");
    now += Duration::from_millis(200);
    frame(&mut s, now);
    assert!(s.toast.is_none(), "gone after 1.5 s of frames");
}

#[test]
fn japanese_song_select_dialogs_and_layout_use_localized_labels() {
    let (mut s, _songs, mut now) = client("japanese-select-dialogs", vec![maps::basics()]);
    s.cfg.language = crate::lang::Lang::Ja;
    frame(&mut s, now);
    s.click(hit::Hit::SortList, None);
    now += FRAME;
    assert!(shows(&frame(&mut s, now), "絞り込み"));
    press(&mut s, KeyCode::Escape, now);
    press(&mut s, KeyCode::F1, now);
    now += FRAME;
    assert!(shows(&frame(&mut s, now), "プリセット"));
    press(&mut s, KeyCode::KeyS, now);
    now += FRAME;
    assert!(shows(&frame(&mut s, now), "プリセットに名前を付ける"));
    press(&mut s, KeyCode::Escape, now);
    press(&mut s, KeyCode::Escape, now);

    s.click(hit::Hit::CollectionPick, None);
    s.click(hit::Hit::PickRow(1), None);
    now += FRAME;
    assert!(shows(&frame(&mut s, now), "新しいコレクション名を入力"));
    press(&mut s, KeyCode::Escape, now);
    s.open_layout_editor();
    assert!(shows(&frame(&mut s, now + FRAME), "プレイフィールド領域"));
}

#[test]
fn the_vsync_calibration_title_and_instructions_use_the_selected_language() {
    let map = maps::basics().beatmap();
    let track = super::gameplay::silent_track(1.0);
    let replay = super::gameplay::replay(Vec::new(), &[], scores::new_version());
    let sample = scores::replay_game(&map, &track, &replay);
    let c = crate::lang::with(crate::lang::Lang::ZhCn, || {
        let mut c = Canvas {
            audit: true,
            ..Canvas::default()
        };
        c.clear(WIDTH);
        calibrate::draw_by_sight(&mut c, &sample, 0.0);
        c
    });
    assert!(shows(&c, "垂直同步校准"));
    assert!(shows(&c, "按任意鼓键"));
    assert!(shows(&c, "等待击打"));
}

#[test]
fn a_long_setting_label_stays_clear_of_its_slider() {
    let (mut s, _songs, now) = client("narrow-setting-label", vec![maps::basics()]);
    s.cfg.language = crate::lang::Lang::Ru;
    s.open_settings();
    let index = settings::ITEMS
        .iter()
        .position(|&(_, item)| item == Item::MenuNotesDim)
        .unwrap();
    s.settings_ui.cursor = index;
    let c = harness::frame_on(&mut s, now + FRAME, 420.0);
    let track = s
        .hits
        .iter()
        .find(|area| area.hit == hit::Hit::SettingLevel(index))
        .expect("the level slider");
    let (range, _) = c
        .texts
        .iter()
        .find(|(range, text)| {
            text.starts_with("За")
                && c.shapes[range.clone()].iter().any(|shape| {
                    (track.rect[1]..track.rect[1] + track.rect[3]).contains(&shape.center[1])
                })
        })
        .expect("the setting label");
    let right = c.shapes[range.clone()]
        .iter()
        .map(|shape| shape.center[0] + shape.half[0])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        right < track.rect[0],
        "label ends at {right}, slider starts at {}",
        track.rect[0]
    );
}

#[test]
fn a_long_hud_preset_name_stays_inside_the_editor_panel() {
    let (mut s, _songs, now) = client("hud-preset-name-width", vec![maps::basics()]);
    s.open_hud_editor();
    s.click(hit::Hit::HudButton(hud_edit::Button::NewPreset), None);
    type_text(&mut s, &"名字很长".repeat(8), now);
    let c = frame(&mut s, now + FRAME);
    let panel = s
        .hits
        .iter()
        .find(|area| area.hit == hit::Hit::HudPanel)
        .expect("the editor panel");
    let right = panel.rect[0] + panel.rect[2];
    let (range, _) = c
        .texts
        .iter()
        .find(|(_, t)| t.contains("名字"))
        .expect("the edited name");
    assert!(
        c.shapes[range.clone()]
            .iter()
            .all(|shape| shape.center[0] + shape.half[0] <= right)
    );
}

#[test]
fn the_shared_dialogs_use_the_same_frame_palette() {
    let mut c = Canvas {
        audit: true,
        ..Canvas::default()
    };
    let check = |c: &Canvas| {
        let frame = &c.shapes[1];
        assert_eq!(frame.params[0], style::radius::MODAL);
        assert_eq!(
            frame.fill,
            render::rgba(style::tone::PANEL, style::tone::OVERLAY_ALPHA)
        );
    };
    c.clear(WIDTH);
    terms::View::new(terms::Purpose::Register).draw(&mut c);
    check(&c);
    c.clear(WIDTH);
    changelog::View::loaded(Vec::new()).draw(&mut c);
    check(&c);
    c.clear(WIDTH);
    screens::select::presets::draw_preset_naming(&mut c, "A preset");
    check(&c);
    c.clear(WIDTH);
    guide::draw(&mut c, 0, None, &Config::default());
    check(&c);
}

#[test]
fn settings_localizes_its_keyboard_and_value_editing_hints() {
    let (mut s, _songs, mut now) = client("localized-settings-hints", vec![maps::basics()]);
    s.cfg.language = crate::lang::Lang::Ru;
    s.open_settings();
    s.settings_ui.cursor = settings::ITEMS
        .iter()
        .position(|&(_, item)| item == Item::ScrollSpeed)
        .unwrap();
    now += FRAME;
    assert!(shows(&frame(&mut s, now), "Введите запрос"));
    press(&mut s, KeyCode::Enter, now);
    assert!(shows(&frame(&mut s, now + FRAME), "Введите значение"));
}

#[test]
fn a_minimum_size_scroll_thumb_stays_inside_the_changelog_track() {
    let (mut s, _songs, now) = client("changelog-scrollbar", vec![maps::basics()]);
    s.changelog = Some(changelog::View::loaded(
        (0..1_000)
            .map(|i| changelog::Change {
                title: format!("change #{i}"),
                date: "2000-01-01".into(),
                points: Vec::new(),
            })
            .collect(),
    ));
    let scrollbar = |c: &Canvas| {
        let [track, thumb] = &c.shapes[c.shapes.len() - 2..] else {
            unreachable!();
        };
        assert_eq!(thumb.center[0], track.center[0]);
        assert_eq!(thumb.half[0], track.half[0]);
        (
            track.center[1],
            track.half[1],
            thumb.center[1],
            thumb.half[1],
        )
    };
    let draw = |s: &State| {
        let mut c = Canvas {
            audit: true,
            ..Default::default()
        };
        c.clear(WIDTH);
        s.changelog.as_ref().unwrap().draw(&mut c);
        c
    };
    let (track_y, track_half, top_y, thumb_half) = scrollbar(&draw(&s));
    assert_eq!(thumb_half, 6.0);
    assert_eq!(top_y - thumb_half, track_y - track_half);

    press(&mut s, KeyCode::End, now);
    let last = draw(&s);
    let (_, _, bottom_y, thumb_half) = scrollbar(&last);
    assert_eq!(bottom_y + thumb_half, track_y + track_half);
    assert!(shows(&last, "change #999"));
}

#[test]
fn settings_open_change_and_close_with_the_keyboard() {
    let (mut s, _songs, mut now) = client("settings", vec![maps::basics()]);
    let mut log = String::new();
    s.open_settings();
    frame(&mut s, now);
    let _ = writeln!(
        log,
        "open: {} cursor {}",
        scene_name(&s),
        s.settings_ui.cursor
    );
    // Walking down the list moves through the sections.
    let mut sections = Vec::new();
    for _ in 0..settings::ITEMS.len() + 2 {
        let sec = s.settings_ui.section();
        if sections.last() != Some(&sec) {
            sections.push(sec);
        }
        press(&mut s, KeyCode::ArrowDown, now);
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    let names: Vec<&str> = sections
        .iter()
        .map(|&i| settings::section_name(i))
        .collect();
    let _ = writeln!(log, "sections walked: {}", names.join(", "));
    assert_eq!(
        sections.len(),
        settings::SECTIONS.len(),
        "every section is reachable"
    );
    // Escape closes the settings and goes back where they were opened from.
    press(&mut s, KeyCode::Escape, now);
    frame(&mut s, now);
    let _ = writeln!(log, "after Escape: {}", scene_name(&s));
    assert_eq!(scene_name(&s), "Select");
    assert_snapshot("flows-settings-keyboard", &log);
}

#[test]
fn song_select_searches_sorts_and_moves_through_the_list() {
    let charts = maps::all();
    let n = charts.len();
    let (mut s, _songs, mut now) = client("select", charts);
    let mut log = String::new();
    let selected = |s: &State| {
        s.library[s.select.selected().unwrap_or(0)]
            .meta
            .version
            .clone()
    };
    let _ = writeln!(log, "first: {}", selected(&s));
    for _ in 0..n + 1 {
        press(&mut s, KeyCode::ArrowDown, now);
        now += Duration::from_millis(16);
        frame(&mut s, now);
        let _ = writeln!(log, "down: {}", selected(&s));
    }
    press(&mut s, KeyCode::ArrowUp, now);
    frame(&mut s, now);
    let _ = writeln!(log, "up: {}", selected(&s));
    // Typing searches.
    s.select.searching = true;
    type_text(&mut s, "stream", now);
    now += Duration::from_millis(16);
    frame(&mut s, now);
    let _ = writeln!(log, "search {:?}: {}", s.select.filter, selected(&s));
    assert!(selected(&s).contains("stream"));
    assert_snapshot("flows-song-select", &log);
}

#[test]
fn tabs_stay_with_the_active_screen_when_drum_navigation_is_on() {
    let (mut s, _songs, mut now) = client("drum-nav-tab-owner", vec![maps::basics()]);
    press(&mut s, KeyCode::Tab, now);
    assert_eq!(scene_name(&s), "Settings");

    let mut cfg = harness::config();
    cfg.drum_menus = true;
    let songs = Songs::new("drum-tab-select", &[maps::basics()]);
    let mut s = state_with(cfg, songs.entries());
    ready(&mut s, &mut now);
    assert!(s.select_rows.get(false, 0).is_some());
    assert_eq!(s.select_zone, drum_nav::Zone::List);
    press(&mut s, KeyCode::Tab, now);
    let row = s.select_zone;
    assert!(matches!(row, drum_nav::Zone::Row { .. }));
    assert_eq!(scene_name(&s), "Select");
    s.modifiers_shift = true;
    press(&mut s, KeyCode::Tab, now);
    s.modifiers_shift = false;
    assert_eq!(s.select_zone, drum_nav::Zone::List);
    assert_eq!(scene_name(&s), "Select");

    s.modifiers_ctrl = true;
    press(&mut s, KeyCode::KeyO, now);
    s.modifiers_ctrl = false;
    assert_eq!(scene_name(&s), "Settings");
    press(&mut s, KeyCode::Tab, now);
    assert_eq!(scene_name(&s), "Select");
    assert_eq!(s.select_zone, drum_nav::Zone::List);
}

#[test]
fn the_top_tabs_lead_to_every_part_of_the_game() {
    let (mut s, _songs, mut now) = client("tabs", vec![maps::basics()]);
    let mut log = String::new();
    for tab in 0..3 {
        s.click(crate::hit::Hit::Tab(tab), None);
        now += Duration::from_millis(16);
        frame(&mut s, now);
        let _ = writeln!(log, "tab {tab}: {}", scene_name(&s));
        press(&mut s, KeyCode::Escape, now);
        now += Duration::from_millis(16);
        frame(&mut s, now);
        let _ = writeln!(log, "  Escape: {}", scene_name(&s));
        s.scene = SongSelect::scene();
    }
    assert_snapshot("flows-top-tabs", &log);
}

#[test]
fn selecting_simplified_chinese_localizes_settings_and_formatted_text() {
    let (mut s, _songs, now) = client("simplified-chinese", vec![maps::basics()]);
    s.cfg.language = crate::lang::Lang::ZhCn;
    s.open_settings();
    let canvas = frame(&mut s, now);
    assert!(canvas.texts.iter().any(|(_, text)| text == "设置"));
    let n = 2;
    let name = "Don";
    assert_eq!(
        tr!("{n} local plays now show as {name}", "{n} 曲: {name}", "{n} игры: {name}"; [] [n, name]),
        "2 条本地成绩现已显示为 Don"
    );
}

// ---------------------------------------------------------------------------------------------
// The terms.

/// An account server that passes on each request it gets: a sign-up's first step is answered
/// with a mailed code, a saved login with the account, and the rest are hung up on.
fn terms_server() -> (String, std::sync::mpsc::Receiver<online::Request>) {
    terms_server_keeping(None)
}

/// `terms_server`, keeping the agreement to the terms when `kept` is the version it starts
/// with: it lists `online::TERMS_FEATURE` and answers `AcceptTerms` with the account.
fn terms_server_keeping(kept: Option<u32>) -> (String, std::sync::mpsc::Receiver<online::Request>) {
    use crate::online::{Envelope, Reply, Request};
    let kept = std::sync::Arc::new(std::sync::Mutex::new(kept));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (tx, rx) = std::sync::mpsc::channel();
    let account = |token: &String, kept: Option<u32>| Reply::Account {
        name: "me".into(),
        token: token.clone(),
        nominator: false,
        admin: false,
        email: Some(true),
        features: kept
            .map(|_| vec![online::TERMS_FEATURE.into()])
            .unwrap_or_default(),
        terms: kept.unwrap_or(0),
        server: None,
    };
    std::thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let Ok(line) = online::read_line(&mut reader) else {
                continue;
            };
            let Ok(env) = serde_json::from_str::<Envelope>(&line) else {
                continue;
            };
            let reply = match &env.request {
                Request::Register { email, .. } => {
                    Some(Reply::CodeSent(email.clone().unwrap_or_default()))
                }
                Request::WhoAmI { token, .. } => Some(account(token, *kept.lock().unwrap())),
                Request::AcceptTerms { token, version } if kept.lock().unwrap().is_some() => {
                    *kept.lock().unwrap() = Some(*version);
                    Some(account(token, Some(*version)))
                }
                _ => None,
            };
            let _ = tx.send(env.request);
            if let Some(r) = reply {
                let _ = online::write_line(&mut out, &r);
            }
        }
    });
    (addr, rx)
}

/// The next request of `kind` the server got, within a few seconds.
fn next_request(
    rx: &std::sync::mpsc::Receiver<online::Request>,
    want: impl Fn(&online::Request) -> bool,
) -> Option<online::Request> {
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if let Ok(r) = rx.recv_timeout(Duration::from_millis(50))
            && want(&r)
        {
            return Some(r);
        }
    }
    None
}

#[test]
fn signing_up_shows_the_terms_and_goes_on_once_they_are_agreed_to() {
    use crate::multiplayer::{CodeFor, Form, Row};
    let (server, rx) = terms_server();
    let is_register = |r: &online::Request| matches!(r, online::Request::Register { .. });
    let mut cfg = harness::config();
    cfg.online_server = server;
    let mut s = state_with(cfg, Vec::new());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    s.scene = crate::screens::mp_menu::MpMenu::scene();
    s.mp_menu.open(Form::Register);
    s.mp_menu.user = "newplayer".into();
    s.mp_menu.password = "secret1".into();
    s.mp_menu.email = "new@example.com".into();
    s.mp_menu.select(Row::Register);

    // SEND CODE: the terms come first, and nothing goes to the server.
    press(&mut s, KeyCode::Enter, now);
    assert_eq!(
        s.terms.as_ref().map(|t| t.purpose),
        Some(terms::Purpose::Register)
    );
    assert!(s.mp_menu.account_request.is_none(), "no sign-up sent yet");
    now += FRAME;
    let c = frame(&mut s, now);
    assert!(
        shows(&c, "taiko.rs: terms and your data"),
        "the terms are drawn"
    );
    assert!(shows(&c, "I agree") && shows(&c, "Not now"));

    // Enter still held from the form doesn't agree.
    s.key(KeyCode::Enter, true, None, now, None);
    assert!(s.terms.is_some(), "a held Enter doesn't answer");

    // Not now: still no sign-up, and the way back is said.
    press(&mut s, KeyCode::Escape, now);
    assert!(s.terms.is_none());
    assert_eq!(s.mp_menu.form, Form::Register, "the form stays");
    assert!(s.mp_status.contains("SEND CODE shows them again"));
    assert_eq!(s.cfg.terms_version, 0);
    assert!(s.mp_menu.account_request.is_none());

    // Again, and agreed: remembered, and the code is asked for at once.
    press(&mut s, KeyCode::Enter, now);
    assert!(s.terms.is_some(), "SEND CODE shows them again");
    press(&mut s, KeyCode::Enter, now);
    assert!(s.terms.is_none());
    assert_eq!(s.cfg.terms_version, terms::VERSION);
    let sent = next_request(&rx, is_register).expect("the sign-up went out");
    assert!(matches!(
        sent,
        online::Request::Register { ref name, code: None, .. } if name == "newplayer"
    ));
    assert!(
        wait_for(&mut s, &mut now, |s| s.mp_menu.code_for
            == Some(CodeFor::Register)),
        "the code was sent"
    );

    // Making the account with the code doesn't ask again.
    s.mp_menu.code = "123456".into();
    s.mp_menu.select(Row::Register);
    press(&mut s, KeyCode::Enter, now);
    assert!(s.terms.is_none(), "agreed already");
    assert!(next_request(&rx, is_register).is_some());
}

#[test]
fn an_account_from_before_the_terms_agrees_once_or_is_logged_out() {
    let start = |version: u32| {
        let (server, _rx) = terms_server();
        let mut cfg = harness::config();
        cfg.online_server = server;
        cfg.online_user = "me".into();
        cfg.online_token = "t".into();
        cfg.terms_version = version;
        let mut s = state_with(cfg, Vec::new());
        let mut now = Instant::now();
        ready(&mut s, &mut now);
        assert!(
            wait_for(&mut s, &mut now, |s| s.mp_menu.account_request.is_none()
                && s.mp_menu.online.is_some()),
            "the saved login is checked"
        );
        (s, now)
    };

    // Not agreed: logged out, the reason said.
    let (mut s, now) = start(0);
    assert_eq!(
        s.terms.as_ref().map(|t| t.purpose),
        Some(terms::Purpose::Account)
    );
    let c = frame(&mut s, now);
    assert!(shows(&c, "Log out"), "saying no logs out, and says so");
    press(&mut s, KeyCode::Escape, now);
    assert!(s.terms.is_none());
    assert!(s.mp_menu.account.is_none(), "logged out");
    assert!(s.cfg.online_token.is_empty(), "the saved login is gone");
    assert!(s.mp_status.contains("playing online needs the terms"));
    assert_eq!(s.cfg.terms_version, 0);

    // Agreed: stays logged in, and it's remembered.
    let (mut s, _) = start(0);
    assert!(s.terms.is_some());
    press(&mut s, KeyCode::Enter, Instant::now());
    assert!(s.terms.is_none());
    assert_eq!(s.cfg.terms_version, terms::VERSION);
    assert_eq!(s.mp_menu.account.as_deref(), Some("me"));
    assert_eq!(s.cfg.online_token, "t");

    // This version agreed to already: not asked again.
    let (s, _) = start(terms::VERSION);
    assert_eq!(s.mp_menu.account.as_deref(), Some("me"));
    assert!(s.terms.is_none(), "asked once per version");
}

#[test]
fn an_account_that_agreed_to_an_older_version_is_asked_again() {
    let (server, _rx) = terms_server();
    let mut cfg = harness::config();
    cfg.online_server = server;
    cfg.online_user = "me".into();
    cfg.online_token = "t".into();
    cfg.terms_version = 1;
    let mut s = state_with(cfg, Vec::new());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    assert!(
        wait_for(&mut s, &mut now, |s| s.mp_menu.account_request.is_none()
            && s.mp_menu.online.is_some()),
        "the saved login is checked"
    );
    const { assert!(terms::VERSION > 1) };
    assert_eq!(
        s.terms.as_ref().map(|t| t.purpose),
        Some(terms::Purpose::Account),
        "version 1 isn't enough any more"
    );
    press(&mut s, KeyCode::Enter, now);
    assert!(s.terms.is_none());
    assert_eq!(s.cfg.terms_version, terms::VERSION);
    assert_eq!(s.mp_menu.account.as_deref(), Some("me"));
}

#[test]
fn every_translation_of_the_terms_says_players_answer_for_what_they_share() {
    for (text, heading, affiliation) in [
        (
            terms::ALL[0],
            "## What you share",
            "isn't affiliated with ppy (osu!), Bandai Namco (Taiko no Tatsujin) or OpenTaiko",
        ),
        (
            terms::ALL[1],
            "## 共有するもの",
            "OpenTaiko とは関係ありません",
        ),
        (
            terms::ALL[2],
            "## Что ты отправляешь",
            "не связана с ppy (osu!), Bandai Namco (Taiko no Tatsujin) и OpenTaiko",
        ),
    ] {
        assert!(
            text.lines().nth(1).is_some_and(|l| l.contains('2')),
            "version 2"
        );
        let section = text.split(heading).nth(1).expect("the section is there");
        let section = section.split("\n## ").next().unwrap();
        assert_eq!(section.lines().filter(|l| l.starts_with("- ")).count(), 4);
        assert!(
            section.contains("postmaster@auneu.space"),
            "where rights holders write"
        );
        assert!(text.contains(affiliation));
    }
}

#[test]
fn a_server_that_keeps_the_terms_hears_of_the_agreement_and_it_counts_on_every_install() {
    let is_accept = |r: &online::Request| matches!(r, online::Request::AcceptTerms { .. });
    let start = |kept: Option<u32>, version: u32| {
        let (server, rx) = terms_server_keeping(kept);
        let mut cfg = harness::config();
        cfg.online_server = server;
        cfg.online_user = "me".into();
        cfg.online_token = "t".into();
        cfg.terms_version = version;
        let mut s = state_with(cfg, Vec::new());
        let mut now = Instant::now();
        ready(&mut s, &mut now);
        assert!(
            wait_for(&mut s, &mut now, |s| s.mp_menu.account_request.is_none()
                && s.mp_menu.online.is_some()),
            "the saved login is checked"
        );
        (s, rx)
    };

    // Agreed in the game: the server is told which version.
    let (mut s, rx) = start(Some(0), 0);
    assert!(
        s.terms.is_some(),
        "asked, as the server has no agreement either"
    );
    assert!(
        next_request(&rx, is_accept).is_none(),
        "nothing before an answer"
    );
    press(&mut s, KeyCode::Enter, Instant::now());
    assert!(matches!(
        next_request(&rx, is_accept),
        Some(online::Request::AcceptTerms { ref token, version }) if token == "t" && version == terms::VERSION
    ));

    // Agreed on another install: not asked again here, and remembered.
    let (s, rx) = start(Some(terms::VERSION), 0);
    assert!(s.terms.is_none(), "the server's agreement counts");
    assert_eq!(s.cfg.terms_version, terms::VERSION);
    assert!(next_request(&rx, is_accept).is_none(), "nothing to tell it");

    // Agreed here before the server kept it: told at the next login, without asking.
    let (s, rx) = start(Some(0), terms::VERSION);
    assert!(s.terms.is_none());
    assert!(next_request(&rx, is_accept).is_some());

    // A server that doesn't keep it (the legacy one) never gets the request.
    let (mut s, rx) = start(None, 0);
    press(&mut s, KeyCode::Enter, Instant::now());
    assert_eq!(s.cfg.terms_version, terms::VERSION);
    assert!(next_request(&rx, is_accept).is_none());
}

#[test]
fn the_terms_hold_up_in_every_language() {
    let shape = |text: &str| {
        terms::layout(text, 10_000.0)
            .iter()
            .map(|l| l.kind)
            .collect::<Vec<_>>()
    };
    let english = shape(terms::ALL[0]);
    assert_eq!(english.first(), Some(&terms::Kind::Title));
    for text in terms::ALL {
        assert_eq!(
            shape(text),
            english,
            "every translation has the same headings and points:\n{text}"
        );
        // Line by line, as drawn: a Windows checkout ends them with \r\n.
        let undrawable: String = text
            .lines()
            .flat_map(str::chars)
            .filter(|&c| !crate::font::drawable(c))
            .collect();
        assert!(
            undrawable.is_empty(),
            "every letter can be drawn: {undrawable:?}"
        );
        assert!(text.contains("postmaster@auneu.space"), "where to ask");
        assert!(
            text.contains(&format!(" {}", terms::VERSION)),
            "the version is in the text"
        );
    }
}

#[test]
fn the_terms_break_lines_between_words_and_anywhere_in_japanese() {
    let width = 20;
    let room = width * crate::font::advance(' ');
    let fits = |lines: &[String]| {
        lines
            .iter()
            .all(|l| l.chars().map(crate::font::advance).sum::<usize>() <= room)
    };
    let en = terms::wrap("Your name, avatar, profile and scores are public.", width);
    assert!(fits(&en), "{en:?}");
    assert!(
        en.iter().all(|l| !l.starts_with(' ') && !l.ends_with(' ')),
        "{en:?}"
    );
    assert_eq!(
        en.join(" "),
        "Your name, avatar, profile and scores are public.",
        "only spaces break English"
    );
    let ja = terms::wrap(
        "taiko.rs は小さなチームが作っている無料のゲームです。アカウントはオンラインで遊ぶときだけ必要です。",
        width,
    );
    assert!(fits(&ja), "{ja:?}");
    assert!(
        ja[0].starts_with("taiko.rs は"),
        "the Latin word stays on the line with the Japanese after it: {ja:?}"
    );
    assert!(
        ja.iter().skip(1).all(|l| !l.starts_with(['、', '。'])),
        "no line starts with a closing mark: {ja:?}"
    );
    assert_eq!(
        ja.concat().replace(' ', ""),
        "taiko.rsは小さなチームが作っている無料のゲームです。アカウントはオンラインで遊ぶときだけ必要です。"
    );
}

/// A close request as Alt+F4 sends it, with the key's modifier held.
fn alt_f4(s: &mut State, alt: bool) {
    s.modifiers_alt = alt;
    s.close_requested();
    s.modifiers_alt = false;
}

#[test]
fn alt_f4_leaves_the_map_only_when_asked_to() {
    // On: Alt+F4 in a map quits it to song select and the game keeps running.
    let (mut s, _songs, mut now) = client("altf4-on", vec![maps::basics()]);
    s.cfg.alt_f4_leaves_map = true;
    start_selected(&mut s, &mut now);
    run_until(&mut s, &mut now, FRAME, 300, |_| false);
    assert_eq!(scene_name(&s), "Play");
    // The window's X button, no Alt: asks to close as ever.
    alt_f4(&mut s, false);
    assert!(s.quit_asked && !s.quit, "X still asks to close");
    s.quit_asked = false;
    assert_eq!(scene_name(&s), "Play");
    alt_f4(&mut s, true);
    run_until(&mut s, &mut now, FRAME, 50, |s| scene_name(s) == "Select");
    assert_eq!(scene_name(&s), "Select");
    assert!(!s.quit && !s.quit_asked, "the game keeps running");
    // Outside a map the same request closes the game as before.
    alt_f4(&mut s, true);
    assert!(s.quit_asked, "song select: asks to close");

    // Off: Alt+F4 in a map asks to close as before.
    let (mut s, _songs, mut now) = client("altf4-off", vec![maps::basics()]);
    start_selected(&mut s, &mut now);
    run_until(&mut s, &mut now, FRAME, 300, |_| false);
    alt_f4(&mut s, true);
    assert!(s.quit_asked, "off: asks to close");
    assert_eq!(scene_name(&s), "Play");
}

/// What `updating_server` saw: the key of every play sent to it, the plays it stored (once per
/// key) and how many social links it took.
#[derive(Default)]
pub(super) struct Updating {
    pub(super) sent: Vec<Option<String>>,
    /// The pp each play was sent with.
    pub(super) pps: Vec<Option<f64>>,
    pub(super) stored: std::collections::HashSet<String>,
    pub(super) links: usize,
    /// The pp total its profile of the player says, and how many times it was asked for it.
    pub(super) profile_pp: f64,
    pub(super) profiles: usize,
    /// The total its answer to a play says (100 when not set).
    pub(super) answer_pp: Option<f64>,
    /// The (map, rate) of each `Request::PlayMark`, answered `mark-<n>`.
    pub(super) marks_given: Vec<(u64, f64)>,
    /// The mark each play was sent with.
    pub(super) play_marks: Vec<Option<String>>,
    /// Full submitted score payloads kept in arrival order.
    pub(super) submits: Vec<online::ScoreSubmit>,
    /// `Request::Played` events recorded as `(map_hash, attempt_end)`.
    pub(super) played: Vec<(Option<u64>, Option<online::AttemptEnd>)>,
    release_first_answer: bool,
}

/// What `score_server` does with the first play sent to it.
#[derive(Clone, Copy)]
pub(super) enum FirstPlay {
    /// Stores it and closes the connection without an answer, then moves the social link
    /// (`Down::Moving`): the server is being updated.
    Vanishes,
    /// Answers `Reply::Error` with this text and stores nothing.
    Refused(&'static str),
    /// Stores it and answers, like every later play.
    Kept,
    /// Stores the first play and waits for the test to release its reply.
    Held,
}

/// A server being updated as a play ends (`FirstPlay::Vanishes`).
fn updating_server() -> (String, std::sync::Arc<std::sync::Mutex<Updating>>) {
    score_server(FirstPlay::Vanishes)
}

/// A server that lists `SUBMIT_KEY_FEATURE`, `MOVING_FEATURE` and `PLAY_MARK_FEATURE` and does
/// `first_play` with the first play sent. Every later play is stored once per key and answered.
pub(super) fn score_server(
    first_play: FirstPlay,
) -> (String, std::sync::Arc<std::sync::Mutex<Updating>>) {
    use crate::online::{Down, Envelope, Reply, Request};
    use std::sync::{Arc, Mutex};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(Updating::default()));
    let first_link: Arc<Mutex<Option<std::net::TcpStream>>> = Arc::default();
    let shared = seen.clone();
    std::thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            let seen = shared.clone();
            let first_link = first_link.clone();
            std::thread::spawn(move || {
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut out = stream;
                let Ok(line) = online::read_line(&mut reader) else {
                    return;
                };
                let Ok(env) = serde_json::from_str::<Envelope>(&line) else {
                    return;
                };
                let account = Reply::Account {
                    name: "me".into(),
                    token: "t".into(),
                    nominator: false,
                    admin: false,
                    email: Some(true),
                    features: vec![
                        online::MOVING_FEATURE.into(),
                        online::SUBMIT_KEY_FEATURE.into(),
                        online::PLAY_MARK_FEATURE.into(),
                    ],
                    terms: 0,
                    server: None,
                };
                match env.request {
                    Request::PlayMark { map, rate, .. } => {
                        let mark = {
                            let mut seen = seen.lock().unwrap();
                            seen.marks_given.push((map, rate));
                            format!("mark-{}", seen.marks_given.len())
                        };
                        let _ = online::write_line(&mut out, &Reply::PlayMark { mark });
                    }
                    Request::Connect { .. } => {
                        let _ = online::write_line(&mut out, &account);
                        let first = {
                            let mut seen = seen.lock().unwrap();
                            seen.links += 1;
                            seen.links == 1
                        };
                        if first {
                            *first_link.lock().unwrap() = out.try_clone().ok();
                        }
                        // Held until the game or the server closes it.
                        while online::read_line(&mut reader).is_ok() {}
                    }
                    Request::WhoAmI { .. } => {
                        let _ = online::write_line(&mut out, &account);
                    }
                    Request::Profile { name } => {
                        let pp = {
                            let mut seen = seen.lock().unwrap();
                            seen.profiles += 1;
                            seen.profile_pp
                        };
                        let profile = online::Profile {
                            name,
                            pp,
                            rank: Some(7),
                            ..Default::default()
                        };
                        let _ = online::write_line(&mut out, &Reply::Profile(Box::new(profile)));
                    }
                    Request::Played { map, attempt, .. } => {
                        seen.lock()
                            .unwrap()
                            .played
                            .push((map.map(|m| m.hash), attempt.map(|a| a.ended)));
                        let _ = online::write_line(&mut out, &Reply::Counted);
                    }
                    Request::SubmitScore { play, .. } => {
                        let key = play.operation_key.clone();
                        let (number, answer_pp) = {
                            let mut seen = seen.lock().unwrap();
                            // Answered with 100 pp, settled at 140 once its replay is played
                            // back (the real server does that just after answering).
                            seen.profile_pp = 140.0;
                            seen.sent.push(key.clone());
                            seen.pps.push(play.pp);
                            seen.play_marks.push(play.play_mark.clone());
                            seen.submits.push(*play);
                            let number = seen.sent.len();
                            if let Some(k) = &key
                                && !(number == 1 && matches!(first_play, FirstPlay::Refused(_)))
                            {
                                seen.stored.insert(k.clone());
                            }
                            (number, seen.answer_pp.unwrap_or(100.0))
                        };
                        match first_play {
                            // Stored, then gone before answering: the old copy stops and
                            // moves the game to the new one.
                            FirstPlay::Vanishes if number == 1 => {
                                let _ = out.shutdown(std::net::Shutdown::Both);
                                if let Some(mut link) = first_link.lock().unwrap().take() {
                                    let _ = online::write_line(&mut link, &Down::Moving);
                                    let _ = link.shutdown(std::net::Shutdown::Both);
                                }
                                return;
                            }
                            FirstPlay::Refused(error) if number == 1 => {
                                let _ = online::write_line(&mut out, &Reply::Error(error.into()));
                                return;
                            }
                            FirstPlay::Held if number == 1 => {
                                let until = Instant::now() + Duration::from_secs(10);
                                while !seen.lock().unwrap().release_first_answer {
                                    if Instant::now() >= until {
                                        return;
                                    }
                                    std::thread::sleep(Duration::from_millis(5));
                                }
                            }
                            _ => {}
                        }
                        let _ = online::write_line(
                            &mut out,
                            &Reply::Submitted {
                                relax: false,
                                map_rank: Some(1),
                                pp: answer_pp,
                                rank: Some(7),
                                medals: Vec::new(),
                            },
                        );
                    }
                    _ => {
                        let _ = online::write_line(&mut out, &Reply::Error("bad request".into()));
                    }
                }
            });
        }
    });
    (addr, seen)
}

/// The server is updated as a play ends and never answers it: the game keeps the play and,
/// once its social link is on the updated server, sends it again with the same key. The
/// server stores it once, the player hears it counted, and nothing is left to send.
#[test]
fn a_score_the_server_never_answered_goes_again_once_it_is_back_and_counts_once() {
    let (server, seen) = updating_server();
    let songs = Songs::new("score-resend", &[maps::basics()]);
    let mut cfg = harness::config();
    cfg.online_server = server;
    cfg.online_user = "me".into();
    cfg.online_token = "t".into();
    cfg.terms_version = terms::VERSION;
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    assert!(
        wait_for(&mut s, &mut now, |s| s.social.connected && s.submit_keys),
        "the social link connects to a server that keeps plays once per key"
    );
    start_selected(&mut s, &mut now);
    let map = harness::game(&s).unwrap().map().clone();
    play_out(&mut s, &mut now, &maps::presses(&map, Player::Perfect));

    // Takes in the social link and the scores' answers until `done`, keeping what they toast
    // (a frame on the made-up clock, ahead of the real one, would drop a toast as it draws).
    let mut toasts: Vec<String> = Vec::new();
    let mut noting = |s: &mut State, done: &dyn Fn(&State) -> bool| {
        let until = Instant::now() + Duration::from_secs(30);
        while !done(s) && Instant::now() < until {
            s.poll_social();
            s.poll_online_scores();
            if let Some(t) = s.toast.take() {
                toasts.push(t.text);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        done(s)
    };
    assert!(
        noting(&mut s, &|s| scene_name(s) == "Results"),
        "the results come after the map"
    );
    let twice = |s: &State| seen.lock().unwrap().sent.len() >= 2 && s.submits.is_empty();
    assert!(
        noting(&mut s, &twice),
        "the play goes again: {:?}",
        seen.lock().unwrap().sent
    );
    // A while longer: it doesn't go a third time.
    let started = Instant::now();
    noting(&mut s, &|_| started.elapsed() > Duration::from_secs(1));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.sent.len(), 2, "sent twice: {:?}", seen.sent);
    assert!(seen.sent[0].is_some(), "with a key");
    assert_eq!(seen.sent[0], seen.sent[1], "the same key both times");
    assert_eq!(seen.stored.len(), 1, "stored once");
    assert!(
        seen.links >= 2,
        "the social link moved to the updated server"
    );
    assert!(s.score_outbox.is_empty(), "nothing left to send");
    assert!(
        toasts
            .iter()
            .any(|t| t.starts_with("online: score not sent yet")),
        "the player hears the score will go again: {toasts:?}"
    );
    assert!(
        toasts
            .iter()
            .any(|t| t == "online: an earlier score #1 on this map  |  100 pp, #7 overall"),
        "and that it counted: {toasts:?}"
    );
}

/// Logs in to `server`, plays the map out without a miss and waits for the results.
fn play_to_server(server: String, songs: &Songs) -> State {
    play_to_server_with(server, songs, crate::mods::Mods::NONE)
}

/// `play_to_server` with `mods` on.
fn play_to_server_with(server: String, songs: &Songs, mods: crate::mods::Mods) -> State {
    let (mut s, mut now) = score_client(server, songs, mods);
    finish_selected(&mut s, &mut now);
    s
}

fn score_client(server: String, songs: &Songs, mods: crate::mods::Mods) -> (State, Instant) {
    let mut cfg = harness::config();
    cfg.mods = mods;
    cfg.online_server = server;
    cfg.online_user = "me".into();
    cfg.online_token = "t".into();
    cfg.terms_version = terms::VERSION;
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    assert!(
        wait_for(&mut s, &mut now, |s| s.social.connected && s.submit_keys),
        "the social link connects to a server that keeps plays once per key"
    );
    (s, now)
}

fn finish_selected(s: &mut State, now: &mut Instant) {
    start_selected(s, now);
    let map = harness::game(s).unwrap().map().clone();
    play_out(s, now, &maps::presses(&map, Player::Perfect));
    assert_eq!(scene_name(s), "Results");
}

/// Takes in the social link and the scores' answers until `done` (30 s at most), keeping what
/// they toast (a frame on the made-up clock, ahead of the real one, would drop a toast as it
/// draws).
fn note_answers(s: &mut State, toasts: &mut Vec<String>, done: &dyn Fn(&State) -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(30);
    while !done(s) && Instant::now() < until {
        s.poll_social();
        s.poll_online_scores();
        if let Some(t) = s.toast.take() {
            toasts.push(t.text);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    done(s)
}

#[test]
fn a_finished_score_survives_quitting_before_upload_starts() {
    let (server, seen) = score_server(FirstPlay::Kept);
    let songs = Songs::new("score-quit-before-upload", &[maps::basics()]);
    let file = songs.dir.join("outbox.jsonl");
    let (mut s, mut now) = score_client(server.clone(), &songs, mods::Mods::NONE);
    s.score_outbox = score_outbox::Outbox::at(Some(file.clone()));
    finish_selected(&mut s, &mut now);
    assert!(seen.lock().unwrap().sent.is_empty());
    drop(s);

    let mut outbox = score_outbox::Outbox::at(Some(file.clone()));
    let queued = outbox.due(&server, "me");
    assert_eq!(queued.len(), 1, "the finished play is already on disk");
    let (mut restarted, _) = score_client(server, &songs, mods::Mods::NONE);
    restarted.score_outbox = outbox;
    assert!(note_answers(&mut restarted, &mut Vec::new(), &|s| {
        !seen.lock().unwrap().sent.is_empty() && s.submits.is_empty()
    }));
    assert!(!file.exists(), "an answered play is removed from disk");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.sent, [Some(queued[0].key().to_owned())]);
    assert!(seen.submits[0].stars.is_some());
    assert!(seen.submits[0].md5.is_some());
}

#[test]
fn a_disconnected_retry_does_not_block_sending_the_score_again() {
    let (server, seen) = score_server(FirstPlay::Kept);
    let songs = Songs::new("score-retry-disconnected", &[maps::basics()]);
    let mut s = play_to_server(server.clone(), &songs);
    let key = s.score_outbox.due(&server, "me")[0].key().to_owned();
    s.submits.clear();
    s.submits
        .push(screens::results::Submission::disconnected_retry(
            key.clone(),
        ));
    s.resend_at = Instant::now();
    s.poll_online_scores();
    assert!(s.resend_at > Instant::now(), "a new retry is scheduled");
    assert!(note_answers(&mut s, &mut Vec::new(), &|s| {
        !seen.lock().unwrap().sent.is_empty() && s.submits.is_empty()
    }));
    assert!(s.score_outbox.is_empty());
    assert_eq!(seen.lock().unwrap().sent, [Some(key)]);
}

#[test]
fn a_late_score_answer_leaves_the_next_plays_results_alone() {
    let (server, seen) = score_server(FirstPlay::Held);
    let songs = Songs::new("score-late-answer", &[maps::basics()]);
    let (mut s, mut now) = score_client(server, &songs, mods::Mods::NONE);
    finish_selected(&mut s, &mut now);
    assert!(note_answers(&mut s, &mut Vec::new(), &|_| {
        seen.lock().unwrap().sent.len() == 1
    }));
    press(&mut s, KeyCode::Escape, now);
    start_selected(&mut s, &mut now);
    play_out(&mut s, &mut now, &[]);
    assert!(s.scene.screen_as::<ResultsScreen>().unwrap().results.failed);
    // Tests keep no replay files: the results of a play just made have one.
    s.scene
        .screen_mut::<ResultsScreen>()
        .unwrap()
        .results
        .replay = Some(PathBuf::from("second-play.json"));
    seen.lock().unwrap().release_first_answer = true;
    assert!(note_answers(&mut s, &mut Vec::new(), &|s| s
        .submits
        .is_empty()));
    assert_eq!(s.me, Some((100.0, Some(7))));
    assert!(
        s.scene
            .screen_as::<ResultsScreen>()
            .unwrap()
            .results
            .total
            .is_none(),
        "the earlier play's reply belongs to its own results"
    );
}

/// The server's database is briefly out of reach as a play ends (as during a deploy), and it
/// answers "temporarily unavailable": the game keeps the play and sends it again with the same
/// key. The server stores it once, the player hears it counted, and nothing is left to send.
#[test]
fn a_score_the_server_could_not_take_just_now_goes_again_and_counts_once() {
    let (server, seen) = score_server(FirstPlay::Refused("progression is temporarily unavailable"));
    let songs = Songs::new("score-try-later", &[maps::basics()]);
    let mut s = play_to_server(server, &songs);
    let mut toasts = Vec::new();
    assert!(
        note_answers(&mut s, &mut toasts, &|s| scene_name(s) == "Results"),
        "the results come after the map"
    );
    let twice = |s: &State| seen.lock().unwrap().sent.len() >= 2 && s.submits.is_empty();
    assert!(
        note_answers(&mut s, &mut toasts, &twice),
        "the play goes again: {:?}",
        seen.lock().unwrap().sent
    );
    // A while longer: it doesn't go a third time.
    let started = Instant::now();
    note_answers(&mut s, &mut toasts, &|_| {
        started.elapsed() > Duration::from_secs(1)
    });
    let seen = seen.lock().unwrap();
    assert_eq!(seen.sent.len(), 2, "sent twice: {:?}", seen.sent);
    assert!(seen.sent[0].is_some(), "with a key");
    assert_eq!(seen.sent[0], seen.sent[1], "the same key both times");
    assert_eq!(seen.stored.len(), 1, "stored once");
    assert!(s.score_outbox.is_empty(), "nothing left to send");
    assert!(
        toasts.iter().any(|t| t
            == "online: score not sent yet (progression is temporarily unavailable), \
                it goes again once the server is back"),
        "the player hears the score will go again: {toasts:?}"
    );
    assert!(
        toasts
            .iter()
            .any(|t| t == "online: an earlier score #1 on this map  |  100 pp, #7 overall"),
        "and that it counted: {toasts:?}"
    );
}

/// Polls what keeps the player's own pp (the social link, the scores' answers and the profile
/// fetches) until `done`, `secs` at most.
fn poll_own_pp(s: &mut State, secs: u64, done: &dyn Fn(&State) -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(secs);
    while !done(s) && Instant::now() < until {
        s.poll_social();
        s.poll_online_scores();
        s.poll_me();
        std::thread::sleep(Duration::from_millis(5));
    }
    done(s)
}

/// The server answers a play with the player's pp total at once and settles the play's pp a
/// moment later (its replay is played back): the game asks again shortly after, so the total
/// it shows is the website's without logging in again.
#[test]
fn the_own_pp_total_follows_the_server_after_a_play_settles() {
    let (server, seen) = score_server(FirstPlay::Kept);
    seen.lock().unwrap().profile_pp = 50.0;
    let songs = Songs::new("own-pp-settles", &[maps::basics()]);
    let mut s = play_to_server(server, &songs);
    let answered = |s: &State| !seen.lock().unwrap().sent.is_empty() && s.submits.is_empty();
    assert!(
        poll_own_pp(&mut s, 30, &answered),
        "the play is sent and answered"
    );
    // Without asking again it would stay at the answer's 100 until the next login.
    assert!(
        poll_own_pp(&mut s, 10, &|s| s.me == Some((140.0, Some(7)))),
        "the settled total comes in after the play: {:?}",
        s.me
    );
    assert!(
        seen.lock().unwrap().profiles >= 2,
        "asked on login and after the play"
    );
}

/// A server that lists `PLAY_MARK_FEATURE` is asked for a mark as a solo play starts, and gets
/// it back with the play.
#[test]
fn a_play_goes_to_the_server_with_the_mark_its_start_got() {
    let (server, seen) = score_server(FirstPlay::Kept);
    let songs = Songs::new("play-mark", &[maps::basics()]);
    let mut s = play_to_server(server, &songs);
    let answered = |s: &State| !seen.lock().unwrap().sent.is_empty() && s.submits.is_empty();
    assert!(
        poll_own_pp(&mut s, 30, &answered),
        "the play is sent and answered"
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen.marks_given, [(s.library[0].hash(), 1.0)]);
    assert_eq!(seen.play_marks, [Some("mark-1".to_owned())]);
}

/// The server answers a play before its pp counts (the replay is checked just after), so the
/// answer's total is the one from before the play. The results show "..." for the change, and
/// the gain once the settled total comes in, instead of "none" (Discord: "PP Change not
/// showing the increase").
#[test]
fn the_results_show_the_pp_gain_once_the_server_settles_the_play() {
    let (server, seen) = score_server(FirstPlay::Kept);
    {
        let mut seen = seen.lock().unwrap();
        seen.profile_pp = 50.0;
        seen.answer_pp = Some(50.0);
    }
    let songs = Songs::new("results-pp-settles", &[maps::basics()]);
    let mut s = play_to_server(server, &songs);
    // Tests keep no replay files: the results of a play just made have one.
    s.scene
        .screen_mut::<ResultsScreen>()
        .expect("the results come after the map")
        .results
        .replay = Some(PathBuf::from("played.json"));
    assert!(!s.submits.is_empty(), "the answer isn't in yet");
    let total = |s: &State| {
        s.scene
            .screen_as::<ResultsScreen>()
            .and_then(|r| r.results.total)
    };
    assert!(
        poll_own_pp(&mut s, 30, &|s| total(s).is_some()),
        "the play is sent and answered"
    );
    let answered = total(&s).unwrap();
    assert_eq!(
        (answered.before, answered.after, answered.settling),
        (Some(50.0), 50.0, true),
        "not counted yet: the change waits"
    );
    assert!(
        poll_own_pp(&mut s, 15, &|s| total(s).is_some_and(|t| !t.settling)),
        "the settled total comes in: {:?}",
        total(&s)
    );
    let settled = total(&s).unwrap();
    assert_eq!(
        (settled.before, settled.after, settled.rank),
        (Some(50.0), 140.0, Some(7))
    );
}

/// The total changes on the server with no play from this game (a recalculation, an admin, a
/// play on another device): the game asks again every `ME_REFRESH`.
#[test]
fn the_own_pp_total_is_fetched_again_every_minute() {
    let (server, seen) = score_server(FirstPlay::Kept);
    seen.lock().unwrap().profile_pp = 50.0;
    let mut cfg = harness::config();
    cfg.online_server = server;
    cfg.online_user = "me".into();
    cfg.online_token = "t".into();
    cfg.terms_version = terms::VERSION;
    let songs = Songs::new("own-pp-refresh", &[maps::basics()]);
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    assert!(
        poll_own_pp(&mut s, 30, &|s| s.me == Some((50.0, Some(7)))),
        "the total on login: {:?}",
        s.me
    );
    let due = s.me_due.expect("asked for again later");
    let wait = due.saturating_duration_since(Instant::now());
    assert!(
        wait > ME_REFRESH - Duration::from_secs(10) && wait <= ME_REFRESH,
        "in about a minute: {wait:?}"
    );
    seen.lock().unwrap().profile_pp = 75.0;
    // Not before then.
    poll_own_pp(&mut s, 1, &|_| false);
    assert_eq!(s.me, Some((50.0, Some(7))), "kept until it is due");
    // A minute on.
    s.me_due = Some(Instant::now());
    assert!(
        poll_own_pp(&mut s, 10, &|s| s.me == Some((75.0, Some(7)))),
        "the new total comes in: {:?}",
        s.me
    );
}

/// A server that refuses the play itself: the game tells the player and doesn't send it again.
#[test]
fn a_score_the_server_refuses_is_not_sent_again() {
    let (server, seen) = score_server(FirstPlay::Refused("that play doesn't add up"));
    let songs = Songs::new("score-refused", &[maps::basics()]);
    let mut s = play_to_server(server, &songs);
    let mut toasts = Vec::new();
    let answered = |s: &State| !seen.lock().unwrap().sent.is_empty() && s.submits.is_empty();
    assert!(
        note_answers(&mut s, &mut toasts, &answered),
        "the play is sent and answered"
    );
    let started = Instant::now();
    note_answers(&mut s, &mut toasts, &|_| {
        started.elapsed() > Duration::from_secs(1)
    });
    assert_eq!(seen.lock().unwrap().sent.len(), 1, "sent once");
    assert!(s.score_outbox.is_empty(), "nothing kept to send again");
    assert!(
        toasts
            .iter()
            .any(|t| t == "online: score not sent (that play doesn't add up)"),
        "the player hears why: {toasts:?}"
    );
}

/// A play with a mod being reworked is sent like any other, without pp, and the results tell
/// the player why it has none.
#[test]
fn a_play_with_a_mod_being_reworked_is_sent_without_pp() {
    let (server, seen) = score_server(FirstPlay::Kept);
    let songs = Songs::new("score-rework", &[maps::basics()]);
    let mut s = play_to_server_with(server, &songs, crate::mods::Mods::parse("TC"));
    let mut toasts = Vec::new();
    let answered = |s: &State| !seen.lock().unwrap().sent.is_empty() && s.submits.is_empty();
    assert!(
        note_answers(&mut s, &mut toasts, &answered),
        "the play is sent and answered"
    );
    assert_eq!(seen.lock().unwrap().pps, [None], "sent without pp");
    let results = match s
        .scene
        .screen_as::<crate::screens::results::ResultsScreen>()
    {
        Some(r) => &r.results,
        None => panic!("not on the results screen but {}", scene_name(&s)),
    };
    assert_eq!(results.pp, None);
    assert_eq!(
        results.no_pp,
        Some("mods being reworked give no pp for now")
    );
}

/// Play (and clicking the selected difficulty) starts the song even with a control on Enter, as
/// an older build let a preset key go: it used to change the playfield's size instead.
#[test]
fn play_starts_the_song_whatever_is_on_enter() {
    let (mut s, _songs, mut now) = client("play-over-enter", vec![maps::basics()]);
    s.cfg.preset_keys[1] = keys::Chord::plain(KeyCode::Enter);
    let area = s.cfg.playfield_area;
    s.click(hit::Hit::Key(KeyCode::Enter), None);
    assert_eq!(s.cfg.playfield_area, area, "the playfield keeps its size");
    assert!(
        wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"),
        "Play starts the map, not {}",
        scene_name(&s)
    );
}

/// Song select's pp row (the full-combo chips, the simulator's pp) is of its own map: the
/// download tab's panel, showing a set to download, doesn't carry it over (Discord: "Maps in
/// the Download tab show PP info of the previously selected map in the Play tab").
#[test]
fn the_download_tab_shows_no_pp_of_song_selects_map() {
    let songs = Songs::new("download-no-pp", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    // What song select's map gave, the simulator open.
    s.preview.potential = Some([321.0, 300.0, 280.0]);
    s.preview.sim = Some(preview::PpSim {
        accuracy: 0.98,
        misses: 0,
    });
    s.preview.sim_pp = Some(250.0);
    s.open_download();
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    assert!(
        !shows(&c, "321") && !shows(&c, "250pp"),
        "no pp of another map"
    );
    assert_eq!((s.preview.potential, s.preview.sim_pp), (None, None));
    assert!(
        s.preview.sim.is_some(),
        "the simulator stays open for song select"
    );
}

/// Discord idea: the download tab can leave out the maps already installed. The switch is kept
/// in the config; a map downloaded from the list stays in it until the next search.
#[test]
fn the_download_tab_can_hide_the_installed_maps() {
    let mut s = state_with(harness::config(), Vec::new());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    s.open_download();
    let set = |id: u32| download::SetInfo {
        id,
        title: format!("set {id}"),
        ..Default::default()
    };
    s.browse.results = vec![set(1), set(2), set(3)];
    s.browse.cursor = 2;
    s.library_indices
        .record_install(&s.library, &s.select.gone, 2);
    now += Duration::from_millis(16);
    frame(&mut s, now);
    assert_eq!(
        s.browse.results.len(),
        3,
        "all listed until it's switched on"
    );
    let switch = s
        .hits
        .iter()
        .find(|h| h.hit == hit::Hit::DlHideInstalled)
        .map(|h| h.rect)
        .expect("the filter row has the switch");
    let k = s.window_h / crate::render::VIRTUAL_HEIGHT;
    s.mouse = (
        f64::from((switch[0] + switch[2] / 2.0) * k),
        f64::from((switch[1] + switch[3] / 2.0) * k),
    );
    s.mouse_button(true, None);
    s.mouse_button(false, None);
    assert!(s.cfg.download_hide_installed);
    now += Duration::from_millis(16);
    frame(&mut s, now);
    let ids = |s: &State| s.browse.results.iter().map(|r| r.id).collect::<Vec<_>>();
    assert_eq!(ids(&s), [1, 3], "the installed set is left out");
    assert_eq!(s.browse.cursor, 1, "the selection stays on set 3");
    // Set 3 downloaded from the list: it briefly shows "installed", slides out, and collapses away.
    s.library_indices
        .record_install(&s.library, &s.select.gone, 3);
    now += Duration::from_millis(16);
    frame(&mut s, now);
    assert_eq!(ids(&s), [1, 3], "set 3 stays briefly while animating out");
    for _ in 0..70 {
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    assert_eq!(ids(&s), [1], "set 3 leaves the list once its exit finishes");
    assert_eq!(s.browse.cursor, 0);
    // The config keeps the switch.
    let text = s.cfg.to_text();
    assert!(text.contains("download_hide_installed = true"), "{text}");
}

/// Discord ideas: the speed can be changed with the mouse in song select (a - / + beside it, as
/// etterna has), and in the fullscreen preview, which plays at it, with [ and ] or the same
/// buttons.
#[test]
fn the_speed_steps_from_song_select_and_the_preview() {
    let songs = Songs::new("rate-buttons", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    // The main menu's look (the default), where the actions lane has room for the speed.
    s.cfg.main_menu = true;
    now += Duration::from_millis(16);
    frame(&mut s, now);
    let click = |s: &mut State, key: KeyCode| {
        let r = s
            .hits
            .iter()
            .find(|h| h.hit == hit::Hit::Key(key))
            .map(|h| h.rect)
            .unwrap_or_else(|| panic!("a button for {key:?}"));
        let k = s.window_h / crate::render::VIRTUAL_HEIGHT;
        s.mouse = (
            f64::from((r[0] + r[2] / 2.0) * k),
            f64::from((r[1] + r[3] / 2.0) * k),
        );
        s.mouse_button(true, None);
        s.mouse_button(false, None);
    };
    let c = frame(&mut s, now);
    assert!(shows(&c, "1.00x"), "song select shows the speed");
    click(&mut s, KeyCode::BracketRight);
    assert!(
        (s.cfg.rate - 1.05).abs() < 1e-9,
        "+ steps it up: {}",
        s.cfg.rate
    );
    // The fullscreen preview: [ steps it down, its + up again, and it shows what it is.
    s.open_preview();
    now += Duration::from_millis(16);
    frame(&mut s, now);
    press(&mut s, KeyCode::BracketLeft, now);
    press(&mut s, KeyCode::BracketLeft, now);
    assert!(
        (s.cfg.rate - 0.95).abs() < 1e-9,
        "[ in the preview: {}",
        s.cfg.rate
    );
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    assert!(shows(&c, "0.95x"), "the preview shows the speed");
    click(&mut s, KeyCode::BracketRight);
    assert!((s.cfg.rate - 1.0).abs() < 1e-9, "its + : {}", s.cfg.rate);
}

#[test]
fn video_editor_target_size_and_quality_stay_clickable() {
    let songs = Songs::new("video-target-click", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);

    let replay: scores::Replay = serde_json::from_str(
        r#"{"version":1,"map_hash":1,"map_path":"","map_label":"m","player":"p","date":0,"rate":1.0,"anti_mash":false,"score":0,"accuracy":1.0,"max_combo":0,"great":0,"ok":0,"miss":0,"ur":0.0,"inputs":[]}"#,
    )
    .unwrap();
    let (_tx, rx) = std::sync::mpsc::channel();
    s.scene = screens::video_edit::VideoEdit::scene(
        video::Editor::new(replay, rx, video::Settings::default()),
        String::new(),
    );

    let click_rect = |s: &mut State, r: [f32; 4]| {
        let k = s.window_h / crate::render::VIRTUAL_HEIGHT;
        s.mouse = (
            f64::from((r[0] + r[2] / 2.0) * k),
            f64::from((r[1] + r[3] / 2.0) * k),
        );
        s.mouse_button(true, None);
        s.mouse_button(false, None);
    };
    let click_key = |s: &mut State, key: KeyCode| {
        let r = s
            .hits
            .iter()
            .find(|h| h.hit == hit::Hit::Key(key))
            .map(|h| h.rect)
            .unwrap_or_else(|| panic!("a button for {key:?}"));
        click_rect(s, r);
    };
    fn editor(s: &State) -> &video::Editor {
        &s.scene
            .screen_as::<screens::video_edit::VideoEdit>()
            .expect("on VideoEdit")
            .ed
    }

    // Start on default quality ("high"), cycle by clicking Quality (Q) to "target size".
    now += Duration::from_millis(16);
    frame(&mut s, now);
    click_key(&mut s, KeyCode::KeyQ);
    now += Duration::from_millis(16);
    frame(&mut s, now);
    click_key(&mut s, KeyCode::KeyQ);
    assert!(
        editor(&s).settings.crf().is_none(),
        "cycled to target size quality"
    );

    // In target size mode, both Quality (Q) and the MB value (T) have their own clickable buttons.
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    assert!(shows(&c, "Quality: target size  (Q)"));
    assert!(shows(&c, "10 MB  (T)"));
    assert!(
        s.hits.iter().any(|h| h.hit == hit::Hit::Key(KeyCode::KeyQ)),
        "Quality button stays clickable in target size mode"
    );
    assert!(
        s.hits.iter().any(|h| h.hit == hit::Hit::Key(KeyCode::KeyT)),
        "Target MB button is clickable in target size mode"
    );

    // Click the target MB button, type a new size, and confirm by clicking its Enter button.
    click_key(&mut s, KeyCode::KeyT);
    assert_eq!(editor(&s).typing.as_deref(), Some(""));
    press(&mut s, KeyCode::Digit2, now);
    press(&mut s, KeyCode::Digit5, now);
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    assert!(shows(&c, "25_ MB  (Enter)"));
    let target_enter = s
        .hits
        .iter()
        .filter(|h| h.hit == hit::Hit::Key(KeyCode::Enter))
        .min_by(|a, b| a.rect[1].total_cmp(&b.rect[1]))
        .expect("target size confirm button")
        .rect;
    click_rect(&mut s, target_enter);
    assert!(editor(&s).typing.is_none());
    assert!((editor(&s).settings.target_mb - 25.0).abs() < 1e-9);

    // Click Quality (Q) to leave target size mode with the mouse.
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    assert!(shows(&c, "25 MB  (T)"));
    click_key(&mut s, KeyCode::KeyQ);
    assert!(editor(&s).typing.is_none());
    assert!(
        editor(&s).settings.crf().is_some(),
        "clicking Quality leaves target size mode"
    );
    now += Duration::from_millis(16);
    frame(&mut s, now);
    assert!(
        !s.hits.iter().any(|h| h.hit == hit::Hit::Key(KeyCode::KeyT)),
        "Target MB button hides on CRF presets"
    );

    // Even while typing a target size, clicking Quality (Q) exits typing and switches preset.
    press(&mut s, KeyCode::KeyT, now);
    assert!(editor(&s).typing.is_some());
    now += Duration::from_millis(16);
    frame(&mut s, now);
    click_key(&mut s, KeyCode::KeyQ);
    assert!(editor(&s).typing.is_none());
    assert!(editor(&s).settings.crf().is_some());
}

#[test]
fn autoplay_shows_seek_bar_seeks_pauses_and_keeps_normal_play_untouched() {
    let mut chart = maps::basics();
    chart.objects = (0..40)
        .map(|i| {
            let t = 1_000 + i * 500;
            if i % 2 == 0 {
                maps::Obj::Don(t)
            } else {
                maps::Obj::Kat(t)
            }
        })
        .collect();
    let (mut s, _songs, mut now) = client("autoplay-seek-bar", vec![chart]);

    // Normal gameplay (no Autoplay, no replay): no seek bar, Space/arrows do not hold/seek/change speed.
    start_selected(&mut s, &mut now);
    now += FRAME;
    frame(&mut s, now);
    assert!(
        s.replay_bar.is_none(),
        "normal gameplay has no seek/scrub bar"
    );
    assert!(s.touch_drums(), "normal gameplay uses touch drums");
    let normal_t = harness::game(&s).unwrap().time();
    press(&mut s, KeyCode::Space, now);
    assert!(
        !harness::game(&s).unwrap().held(),
        "Space does not hold normal gameplay"
    );
    press(&mut s, KeyCode::ArrowRight, now);
    assert!(
        (harness::game(&s).unwrap().time() - normal_t).abs() < 50.0,
        "ArrowRight does not seek normal gameplay"
    );
    press(&mut s, KeyCode::ArrowUp, now);
    assert_eq!(
        s.replay_speed_wanted, 1.0,
        "ArrowUp does not change speed in normal gameplay"
    );
    // Quit normal play via pause menu (Esc, Up -> Quit, Enter).
    press(&mut s, KeyCode::Escape, now);
    press(&mut s, KeyCode::ArrowUp, now);
    press(&mut s, KeyCode::Enter, now);
    assert_eq!(scene_name(&s), "Select");

    // Autoplay: seek bar is shown, Space and Pause button hold/resume, arrows and bar seek cleanly.
    s.cfg.mods.toggle(mods::Mod::Autoplay);
    start_selected(&mut s, &mut now);
    now += FRAME;
    frame(&mut s, now);
    let bar = s
        .replay_bar
        .expect("autoplay draws the seek/scrub bar on PlayScreen");
    assert!(
        !s.touch_drums(),
        "autoplay routes touch to the seek bar and controls"
    );
    assert!(
        !harness::game(&s).unwrap().record(),
        "autoplay never records or submits scores"
    );
    assert!(
        !s.play.as_deref().unwrap().view.show_offset_hint,
        "offset hint is hidden over the autoplay seek bar"
    );

    // Space pauses (holds) in place; advancing frames does not move time.
    press(&mut s, KeyCode::Space, now);
    assert!(harness::game(&s).unwrap().held(), "Space pauses autoplay");
    let held_t = harness::game(&s).unwrap().time();
    for _ in 0..10 {
        now += FRAME;
        frame(&mut s, now);
    }
    assert!(
        (harness::game(&s).unwrap().time() - held_t).abs() < 1e-6,
        "time stays frozen while autoplay is held"
    );

    // Space again resumes; advancing frames moves time forward.
    press(&mut s, KeyCode::Space, now);
    assert!(!harness::game(&s).unwrap().held(), "Space resumes autoplay");
    for _ in 0..10 {
        now += FRAME;
        frame(&mut s, now);
    }
    assert!(
        harness::game(&s).unwrap().time() > held_t,
        "time advances again after resuming autoplay"
    );

    // Clicking the Pause button on the bar holds autoplay too.
    let click_rect = |s: &mut State, r: [f32; 4], frac_x: f32| {
        let k = s.window_h / crate::render::VIRTUAL_HEIGHT;
        s.mouse = (
            f64::from((r[0] + r[2] * frac_x) * k),
            f64::from((r[1] + r[3] / 2.0) * k),
        );
        s.mouse_button(true, None);
        s.mouse_button(false, None);
    };
    let pause_btn = s
        .hits
        .iter()
        .find(|h| h.hit == hit::Hit::Key(KeyCode::Space))
        .expect("autoplay bar draws a Pause/Play button")
        .rect;
    click_rect(&mut s, pause_btn, 0.5);
    assert!(
        harness::game(&s).unwrap().held(),
        "clicking the Pause button holds autoplay"
    );

    // ArrowRight seeks forward 5s with zero misses and autoplayed greats.
    let before_right = harness::game(&s).unwrap().time();
    press(&mut s, KeyCode::ArrowRight, now);
    let after_right = harness::game(&s).unwrap().time();
    assert!(
        after_right >= before_right + 4_900.0,
        "ArrowRight seeks forward in autoplay ({before_right} -> {after_right})"
    );
    assert_eq!(
        harness::game(&s).unwrap().stats().miss,
        0,
        "seeking forward in autoplay produces no misses"
    );
    assert!(
        harness::game(&s).unwrap().stats().great > 0,
        "seeking forward in autoplay scores skipped notes"
    );

    // ArrowLeft seeks backward 5s cleanly.
    press(&mut s, KeyCode::ArrowLeft, now);
    let after_left = harness::game(&s).unwrap().time();
    assert!(
        after_left <= after_right - 4_900.0,
        "ArrowLeft seeks backward in autoplay ({after_right} -> {after_left})"
    );
    assert_eq!(harness::game(&s).unwrap().stats().miss, 0);

    // Clicking 75% along the scrub bar jumps there with zero misses.
    let (start, end) = harness::game(&s).unwrap().span();
    let expected = start + 0.75 * (end - start);
    click_rect(&mut s, bar, 0.75);
    let after_click = harness::game(&s).unwrap().time();
    assert!(
        (after_click - expected).abs() < 250.0,
        "clicking scrub bar at 75% jumps near {expected}, got {after_click}"
    );
    assert_eq!(harness::game(&s).unwrap().stats().miss, 0);
    assert!(harness::game(&s).unwrap().stats().great > 0);

    // ArrowUp / ArrowDown step playback speed in autoplay.
    press(&mut s, KeyCode::ArrowUp, now);
    assert!(
        s.replay_speed_wanted > 1.0,
        "ArrowUp increases autoplay playback speed"
    );
    press(&mut s, KeyCode::ArrowDown, now);
    assert_eq!(
        s.replay_speed_wanted, 1.0,
        "ArrowDown decreases autoplay playback speed back to 1.0x"
    );
}

#[test]
fn stepping_to_the_last_hud_preset_keeps_it_visible_with_the_counter_selected() {
    let (mut s, _songs, now) = client("hud-preset-scroll", vec![maps::basics()]);
    let first = hud::builtin_presets()[0].1;
    s.cfg.hud = first;
    let mut custom = first;
    let counter = hud::Part::Counts;
    custom.set_place(
        counter,
        Some(hud::Place::new(
            hud::on_screen(0.25, 0.0),
            hud::on_screen(0.25, 0.0),
        )),
    );
    s.cfg.hud_presets.push(("My counter".into(), custom));
    s.open_hud_editor();
    frame(&mut s, now);
    let row = hud::Part::PLACED
        .iter()
        .position(|&part| part == counter)
        .unwrap();
    let select = hit::Hit::HudRow(row);
    assert!(s.hits.iter().any(|area| area.hit == select));
    s.click(select, None);
    press(&mut s, KeyCode::BracketLeft, now);
    frame(&mut s, now + FRAME);
    assert_eq!(s.cfg.hud, custom);
    assert!(
        s.hits
            .iter()
            .any(|area| area.hit == hit::Hit::HudPreset(hud::builtin_presets().len()))
    );
    let reset = hit::Hit::HudButton(hud_edit::Button::ResetPart);
    assert!(s.hits.iter().any(|area| area.hit == reset));
    s.click(reset, None);
    assert_eq!(s.cfg.hud.place(counter), None);
}

#[test]
fn a_failed_plays_replay_is_kept_only_when_the_player_saves_it() {
    let data = std::env::temp_dir().join(format!("taiko-rs-failed-replay-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    config::set_data_folder(Some(data.clone()));
    let mut cfg = harness::config();
    cfg.mods = Mods::parse("SD");
    let songs = Songs::new("failed-replay", &[maps::basics()]);
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let scores_before = s.scores.len();
    start_selected(&mut s, &mut now);
    let map = harness::game(&s).unwrap().map().clone();
    play_out(&mut s, &mut now, &maps::presses(&map, Player::Skips(10)));
    let _ = wait_for(&mut s, &mut now, |s| scene_name(s) != "Play");
    let results = |s: &State| {
        s.scene
            .screen_as::<crate::screens::results::ResultsScreen>()
            .map(|r| {
                (
                    r.results.failed,
                    r.results.replay.clone(),
                    r.results.keep_replay,
                )
            })
    };
    let (failed, last, keep) = results(&s).expect("the failed play ends on the results");
    assert!(failed && keep);
    let last = last.expect("a failed play's replay is there to watch");
    assert!(last.is_file(), "{}", last.display());
    let kept_dir = data
        .join(crate::scores::REPLAYS)
        .join(crate::scores::FAILED);
    assert!(!kept_dir.exists(), "nothing kept until the player asks");
    assert_eq!(s.scores.len(), scores_before, "a failed play is no score");
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    let button = |s: &State, c: &Canvas, label: &str, key: KeyCode| {
        shows(c, label) && s.hits.iter().any(|h| h.hit == hit::Hit::Key(key))
    };
    assert!(button(&s, &c, "Watch replay", KeyCode::KeyR));
    assert!(button(&s, &c, "Export video", KeyCode::KeyV));
    assert!(button(&s, &c, "Save replay", KeyCode::KeyK));

    press(&mut s, KeyCode::KeyK, now);
    let (_, kept, keep) = results(&s).unwrap();
    let kept = kept.unwrap();
    assert!(!keep, "saved once");
    assert_eq!(kept.parent(), Some(kept_dir.as_path()));
    assert!(kept.is_file(), "{}", kept.display());
    assert_eq!(s.scores.len(), scores_before, "kept, still no score");
    assert!(
        !crate::scores::load_index()
            .iter()
            .any(|row| row.file == kept),
        "a kept failed play stays out of the score index"
    );
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    assert!(!shows(&c, "Save replay"));
    assert!(!s.hits.iter().any(|h| h.hit == hit::Hit::Key(KeyCode::KeyK)));

    // Watched, it fails where the play did.
    press(&mut s, KeyCode::KeyR, now);
    assert!(wait_for(&mut s, &mut now, |s| {
        harness::game(s).is_some_and(|g| g.replay().is_some())
    }));
    assert!(wait_for(&mut s, &mut now, |s| {
        harness::game(s).is_some_and(|g| g.failed_early())
    }));
    config::set_data_folder(None);
    let _ = std::fs::remove_dir_all(data);
}

#[test]
fn offset_calibration_keeps_the_loop_and_applies_only_on_save() {
    let mut cfg = harness::config();
    cfg.calibration_bpm = 120.0;
    cfg.master_volume = 1.0;
    cfg.fx_volume = 0.5;
    cfg.set_osu_offset(0.0);
    let mut state = harness::state_with(cfg, Vec::new());
    state.play_when_scanned = false;
    state.auto = true;
    let mut now = Instant::now();
    harness::frame(&mut state, now);
    state.start_calibration_as(false);
    now = Instant::now();
    harness::frame(&mut state, now);
    let game = state.play.as_deref().unwrap();
    let start = now - Duration::from_secs_f64(game.raw_time().max(0.0) / 1000.0);
    let track = game.track().clone();
    let at = |ms| start + Duration::from_millis(ms);
    let drum = state.cfg.keys[0];
    assert!(game.mute_hits());

    harness::frame(&mut state, at(3900));
    harness::press(&mut state, KeyCode::KeyM, at(3900));
    assert!(!state.play.as_deref().unwrap().mute_hits());
    let [x, y, w, h] = state
        .hits
        .iter()
        .find(|area| area.hit == hit::Hit::Key(KeyCode::KeyM))
        .unwrap()
        .rect;
    let scale = f64::from(state.window_h / render::VIRTUAL_HEIGHT);
    state.touch(
        1,
        TouchPhase::Started,
        f64::from(x + w / 2.0) * scale,
        f64::from(y + h / 2.0) * scale,
        at(3950),
        None,
    );
    assert_eq!(state.touch_flash, [None; 4]);
    assert!(state.play.as_deref().unwrap().mute_hits());
    state.touch_used = false;
    harness::frame(&mut state, at(4100));
    assert!(
        state.play.as_deref().unwrap().stats().errors.is_empty(),
        "autoplay cannot calibrate"
    );
    let measure = harness::frame(&mut state, at(4200));
    assert!(
        measure
            .texts
            .iter()
            .any(|(_, text)| text == "MEASURE OFFSET")
    );
    #[cfg(target_os = "linux")]
    super::snapshot::assert_snapshot(
        "calibration-measure",
        &harness::screen(&measure, super::screens::VOLATILE),
    );

    harness::press(&mut state, KeyCode::Enter, at(4200));
    harness::frame(&mut state, at(4300));
    assert_eq!(state.play.as_deref().unwrap().offset(), 0.0);

    // Start at beat 9: the first beat already passed while testing controls.
    for beat in 9..38 {
        let press_time = at(beat * 500 + 12);
        harness::press(&mut state, drum, press_time);
        if beat == 9 || beat == 13 {
            let frame = harness::frame(&mut state, press_time + Duration::from_millis(1));
            let expected = if beat == 9 {
                "Warm-up: 3 hits left"
            } else {
                "Clean hits: 1"
            };
            assert!(frame.texts.iter().any(|(_, text)| text == expected));
        }
        if beat == 13 {
            harness::press(&mut state, drum, press_time + Duration::from_millis(10));
            let frame = harness::frame(&mut state, press_time + Duration::from_millis(11));
            assert!(frame.texts.iter().any(|(_, text)| text == "Clean hits: 0"));
        }
        harness::frame(&mut state, press_time + Duration::from_millis(180));
    }
    harness::press(&mut state, KeyCode::Enter, at(18700));
    harness::frame(&mut state, at(19900));
    assert_eq!(
        state.play.as_deref().unwrap().offset(),
        0.0,
        "wait for the phrase"
    );
    harness::frame(&mut state, at(20100));
    let verify = harness::frame(&mut state, at(20101));
    assert!(verify.texts.iter().any(|(_, text)| text == "VERIFY OFFSET"));
    let game = state.play.as_deref().unwrap();
    assert!(std::sync::Arc::ptr_eq(game.track(), &track));
    assert!((game.offset() - 12.0).abs() < 0.001);
    assert!(
        game.stats().errors.is_empty(),
        "verification starts with fresh stats"
    );
    assert_eq!(state.cfg.shown_offset(), 0.0, "verification is temporary");
    #[cfg(target_os = "linux")]
    super::snapshot::assert_snapshot(
        "calibration-verify",
        &harness::screen(&verify, super::screens::VOLATILE),
    );

    harness::press(&mut state, KeyCode::Tab, at(20101));
    harness::frame(&mut state, at(20110));
    assert_eq!(state.play.as_deref().unwrap().offset(), 0.0);
    harness::press(&mut state, KeyCode::Space, at(20110));
    harness::press(&mut state, KeyCode::ArrowRight, at(20120));
    state.modifiers_shift = true;
    harness::press(&mut state, KeyCode::ArrowRight, at(20130));
    state.modifiers_shift = false;
    harness::frame(&mut state, at(20140));
    let game = state.play.as_deref().unwrap();
    assert!((game.offset() - 11.0).abs() < 0.001);
    assert_eq!(game.view.visual_offset, state.visual_offset() + 1.0);
    assert_eq!(state.cfg.visual_offset_ms, 0.0);

    harness::press(&mut state, KeyCode::KeyR, at(20140));
    let measure = harness::frame(&mut state, at(20200));
    assert!(
        measure
            .texts
            .iter()
            .any(|(_, text)| text == "MEASURE OFFSET")
    );
    assert_eq!(state.play.as_deref().unwrap().offset(), 0.0);
    assert!(
        measure
            .texts
            .iter()
            .any(|(_, text)| text == "Listen to the beat")
    );
    for beat in 42..86 {
        let press_time = at(beat * 500 + 12);
        harness::press(&mut state, drum, press_time);
        harness::frame(&mut state, press_time + Duration::from_millis(180));
    }
    let verify = harness::frame(&mut state, at(44100));
    assert!(verify.texts.iter().any(|(_, text)| text == "VERIFY OFFSET"));
    let game = state.play.as_deref().unwrap();
    assert!(std::sync::Arc::ptr_eq(game.track(), &track));
    assert!((game.offset() - 12.0).abs() < 0.001);

    harness::press(&mut state, KeyCode::ArrowRight, at(44110));
    state.modifiers_shift = true;
    harness::press(&mut state, KeyCode::ArrowRight, at(44120));
    state.modifiers_shift = false;
    harness::press(&mut state, KeyCode::Enter, at(44130));
    assert!(state.calibration_run().is_none());
    assert!(state.play.is_none());
    assert!((state.cfg.shown_offset() + 11.0).abs() < 0.001);
    assert_eq!(state.cfg.visual_offset_ms, 1.0);
}

#[test]
fn offset_calibration_escape_discards_verify_adjustments() {
    let mut cfg = harness::config();
    cfg.calibration_bpm = 120.0;
    cfg.master_volume = 1.0;
    cfg.fx_volume = 0.5;
    cfg.set_osu_offset(0.0);
    let mut state = harness::state_with(cfg, Vec::new());
    state.play_when_scanned = false;
    let mut now = Instant::now();
    harness::frame(&mut state, now);
    state.start_calibration_as(false);
    now = Instant::now();
    harness::frame(&mut state, now);
    let game = state.play.as_deref().unwrap();
    let start = now - Duration::from_secs_f64(game.raw_time().max(0.0) / 1000.0);
    let at = |ms| start + Duration::from_millis(ms);
    let drum = state.cfg.keys[0];

    for beat in 8..36 {
        let press_time = at(beat * 500 + 12);
        harness::press(&mut state, drum, press_time);
        harness::frame(&mut state, press_time + Duration::from_millis(180));
    }
    harness::press(&mut state, KeyCode::Enter, at(17700));
    let verify = harness::frame(&mut state, at(18100));
    assert!(verify.texts.iter().any(|(_, text)| text == "VERIFY OFFSET"));

    harness::press(&mut state, KeyCode::ArrowRight, at(18110));
    state.modifiers_shift = true;
    harness::press(&mut state, KeyCode::ArrowRight, at(18120));
    state.modifiers_shift = false;
    harness::frame(&mut state, at(18130));
    assert!((state.play.as_deref().unwrap().offset() - 11.0).abs() < 0.001);

    harness::press(&mut state, KeyCode::Escape, at(18140));
    assert!(state.calibration_run().is_none());
    assert!(state.play.is_none());
    assert_eq!(state.cfg.shown_offset(), 0.0);
    assert_eq!(state.cfg.visual_offset_ms, 0.0);
}

#[test]
fn offset_calibration_drum_keys_take_precedence_over_hotkeys_but_clicks_work() {
    let mut cfg = harness::config();
    cfg.calibration_bpm = 120.0;
    cfg.master_volume = 1.0;
    cfg.fx_volume = 0.5;
    cfg.set_osu_offset(0.0);
    cfg.keys = [
        KeyCode::KeyM,
        KeyCode::KeyR,
        KeyCode::Space,
        KeyCode::ArrowRight,
    ];
    let mut state = harness::state_with(cfg, Vec::new());
    state.play_when_scanned = false;
    let mut now = Instant::now();
    harness::frame(&mut state, now);
    state.start_calibration_as(false);
    now = Instant::now();
    harness::frame(&mut state, now);
    let game = state.play.as_deref().unwrap();
    let start = now - Duration::from_secs_f64(game.raw_time().max(0.0) / 1000.0);
    let at = |ms| start + Duration::from_millis(ms);

    // Physical KeyM bound as a drum key hits the drum instead of toggling hitsounds.
    harness::frame(&mut state, at(4000));
    harness::press(&mut state, KeyCode::KeyM, at(4012));
    harness::frame(&mut state, at(4100));
    assert!(state.play.as_deref().unwrap().mute_hits());
    assert_eq!(state.play.as_deref().unwrap().stats().errors.len(), 1);

    // Clicking the Hitsounds (M) UI button still toggles hitsounds.
    let [x, y, w, h] = state
        .hits
        .iter()
        .find(|area| area.hit == hit::Hit::Key(KeyCode::KeyM))
        .unwrap()
        .rect;
    let scale = f64::from(state.window_h / render::VIRTUAL_HEIGHT);
    state.mouse = (
        f64::from(x + w / 2.0) * scale,
        f64::from(y + h / 2.0) * scale,
    );
    state.mouse_button(true, None);
    state.mouse_button(false, None);
    assert!(!state.play.as_deref().unwrap().mute_hits());

    // Measure 28 beats using drum keys (M, R, Space, ArrowRight).
    for beat in 10..38 {
        let key = state.cfg.keys[(beat as usize) % 4];
        let press_time = at(beat * 500 + 12);
        harness::press(&mut state, key, press_time);
        harness::frame(&mut state, press_time + Duration::from_millis(180));
    }
    harness::press(&mut state, KeyCode::Enter, at(19200));
    let verify = harness::frame(&mut state, at(20100));
    assert!(verify.texts.iter().any(|(_, text)| text == "VERIFY OFFSET"));
    let expected_offset = state.play.as_deref().unwrap().offset();

    // Physical R, Space, ArrowRight bound as drums must not trigger Retry, A/B, or Offset nudge.
    harness::press(&mut state, KeyCode::KeyR, at(20512));
    harness::press(&mut state, KeyCode::Space, at(21012));
    harness::press(&mut state, KeyCode::ArrowRight, at(21512));
    let still_verify = harness::frame(&mut state, at(21600));
    assert!(
        still_verify
            .texts
            .iter()
            .any(|(_, text)| text == "VERIFY OFFSET")
    );
    assert!((state.play.as_deref().unwrap().offset() - expected_offset).abs() < 0.001);

    // Clicking the Retry (R) UI button still resets to Measure.
    let [rx, ry, rw, rh] = state
        .hits
        .iter()
        .find(|area| area.hit == hit::Hit::Key(KeyCode::KeyR))
        .unwrap()
        .rect;
    state.mouse = (
        f64::from(rx + rw / 2.0) * scale,
        f64::from(ry + rh / 2.0) * scale,
    );
    state.mouse_button(true, None);
    state.mouse_button(false, None);
    let back_to_measure = harness::frame(&mut state, at(21700));
    assert!(
        back_to_measure
            .texts
            .iter()
            .any(|(_, text)| text == "MEASURE OFFSET")
    );
}

#[test]
fn offset_calibration_verify_has_a_lead_in_and_renewal_keeps_judgements_at_240_bpm() {
    let mut cfg = harness::config();
    cfg.calibration_bpm = 240.0;
    cfg.master_volume = 1.0;
    cfg.fx_volume = 0.5;
    cfg.set_osu_offset(0.0);
    let mut state = harness::state_with(cfg, Vec::new());
    state.play_when_scanned = false;
    let mut now = Instant::now();
    harness::frame(&mut state, now);
    state.start_calibration_as(false);
    now = Instant::now();
    harness::frame(&mut state, now);
    let game = state.play.as_deref().unwrap();
    let start = now - Duration::from_secs_f64(game.raw_time().max(0.0) / 1000.0);
    let at = |ms| start + Duration::from_millis(ms);
    let drum = state.cfg.keys[0];

    for beat in 8..36 {
        let press_time = at(beat * 250 - 12);
        harness::press(&mut state, drum, press_time);
        harness::frame(&mut state, press_time + Duration::from_millis(140));
    }
    harness::press(&mut state, KeyCode::Enter, at(8900));

    let verify = harness::frame(&mut state, at(9005));
    assert!(verify.texts.iter().any(|(_, text)| text == "VERIFY OFFSET"));
    let game = state.play.as_deref().unwrap();
    assert!(game.offset() < 0.0);
    assert_eq!(game.windows().miss.min(125.0), 125.0);
    let first_note = game
        .map()
        .notes
        .iter()
        .zip(game.state())
        .find(|(_, note)| note.judged().is_none())
        .unwrap()
        .0;
    assert!(
        first_note.time - game.time() >= 250.0,
        "the first playable note has a full beat to approach"
    );
    assert_eq!(first_note.time, 9500.0);
    harness::frame(&mut state, at(9350));
    harness::frame(&mut state, at(9380));
    assert_eq!(state.play.as_deref().unwrap().stats().miss, 0);

    // Stay close to the beat on each frame so the chart waits for its final renewal threshold.
    for beat in 38..97 {
        let jitter = if beat % 2 == 0 { 3 } else { -3 };
        let press_ms = (beat * 250 - 12 + jitter) as u64;
        harness::press(&mut state, drum, at(press_ms));
        harness::frame(&mut state, at((beat * 250 - 12 + 4) as u64));
    }
    harness::press(&mut state, drum, at(97 * 250 - 12));
    let game = state.play.as_deref().unwrap();
    let before_span = game.span();
    let before_errors = game.stats().errors.clone();
    let before_recent = game.recent_errors().len();
    assert_eq!(before_errors.len(), 60);
    assert!(before_recent >= 4);
    assert_eq!(game.stats().miss, 0);

    // Renew just inside the half-beat cutoff, where the old chart resurrected beat 97.
    harness::frame(&mut state, at(97 * 250 - 12 + 124));
    let game = state.play.as_deref().unwrap();
    assert!(
        game.span().1 > before_span.1,
        "Verify chart renewed seamlessly (before={before_span:?}, after={:?})",
        game.span()
    );
    let renewed_note = game
        .map()
        .notes
        .iter()
        .position(|note| note.time == 97.0 * 250.0)
        .unwrap();
    assert!(game.state()[renewed_note].judged().is_some());
    assert_eq!(
        game.stats().errors,
        before_errors,
        "Verify UR error history survives renew_chart"
    );
    assert_eq!(
        game.recent_errors().len(),
        before_recent,
        "Verify hit-error bar history survives renew_chart"
    );

    harness::frame(&mut state, at(98 * 250 - 30));
    harness::press(&mut state, drum, at(98 * 250 - 12));
    harness::frame(&mut state, at(98 * 250 + 10));
    let game = state.play.as_deref().unwrap();
    assert_eq!(game.stats().miss, 0);
    assert_eq!(game.stats().errors.len(), before_errors.len() + 1);
}
