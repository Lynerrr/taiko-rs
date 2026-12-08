//! Every screen as it's drawn: the texts on it, where they are and what can be clicked, kept
//! golden. A moved button, a lost label or a new one shows up as a diff of the screen's file.
//!
//! Linux only: other systems name keys, folders and renderers differently.
#![cfg(target_os = "linux")]

use super::harness::{self, *};
use super::maps::{self, Player};
use super::snapshot::assert_snapshot;
use crate::*;

/// Texts that change by themselves and so aren't kept: the frame rate counter (the frames are
/// drawn at made-up instants, with animations off, so the rest stays put) and the build the
/// update setting and the changelog name (a local build has none, CI's is its commit).
pub(super) const VOLATILE: &[&str] = &[
    " fps",
    "local build (no updates)",
    ", Enter to check",
    "ローカルビルド",
    "Enterで確認",
    "локальная сборка",
    "Enter — проверить",
    "this build: ",
    "a local build: the latest changes",
    "このビルド: ",
    "эта сборка: ",
];

/// The screen `s` is on, drawn until fades settle, as text.
fn shot(s: &mut State, now: &mut Instant) -> String {
    frame(s, *now);
    s.scene_since = *now - Duration::from_secs(5);
    s.toast = None;
    settle(s, now);
    *now += Duration::from_millis(16);
    screen(&frame(s, *now), VOLATILE)
}

fn client(tag: &str) -> (State, Songs, Instant) {
    let songs = Songs::new(tag, &maps::all());
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    (s, songs, now)
}

#[test]
fn song_select() {
    let (mut s, _songs, mut now) = client("screen-select");
    assert_snapshot("screen-song-select", &shot(&mut s, &mut now));
    // The mod select over it.
    s.cfg.mods = Mods::parse("HD,HR");
    s.select.mods_label = s.cfg.mods.label();
    assert_snapshot("screen-song-select-with-mods", &shot(&mut s, &mut now));
}

/// Song select in the main menu's look (the Legacy setting off): the way back an arrow, sort and
/// collection bare icons, Mods and Random bare icons and Play the lit end of their lane.
/// Song select with Settings > System > Legacy menu on: as 1.0 drew it, the list's rows, the
/// details on their panel beside it, and Mods, Random and Play as buttons under them.
#[test]
fn song_select_in_the_legacy_look() {
    let songs = Songs::new("screen-select-legacy-look", &maps::all());
    let cfg = Config {
        main_menu: true,
        legacy_menu: true,
        ..harness::config()
    };
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    assert!(s.select.classic && !s.select.legacy && s.main_menu.is_none());
    assert_snapshot("screen-song-select-legacy-look", &shot(&mut s, &mut now));
}

#[test]
fn song_select_in_the_menus_look() {
    let songs = Songs::new("screen-select-menu-look", &maps::all());
    let cfg = Config {
        main_menu: true,
        ..harness::config()
    };
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    assert!(!s.select.legacy && s.main_menu.is_none());
    assert_snapshot("screen-song-select-menu-look", &shot(&mut s, &mut now));
    // Mods on: their letters after the word, the button lit.
    s.cfg.mods = Mods::parse("HD,HR");
    s.select.mods_label = s.cfg.mods.label();
    assert_snapshot(
        "screen-song-select-menu-look-with-mods",
        &shot(&mut s, &mut now),
    );
}

#[test]
fn song_select_sort_and_filter() {
    let (mut s, _songs, mut now) = client("screen-select-lens");
    // Ctrl+S: the sort and filter panel over the list.
    s.modifiers_ctrl = true;
    press(&mut s, KeyCode::KeyS, now);
    s.modifiers_ctrl = false;
    assert!(s.select.lens_ui.is_some());
    assert_snapshot("screen-song-select-lens", &shot(&mut s, &mut now));
    // A filter picked: its token in the search box, the button lit with how many are on.
    s.select.lens_pick(ui::LensItem::Unplayed, &s.library);
    s.select.lens_ui = None;
    assert_snapshot("screen-song-select-filtered", &shot(&mut s, &mut now));
    // Filters that leave nothing: how to get the maps back, not where to find maps.
    s.select.lens_pick(ui::LensItem::Status(0), &s.library);
    assert!(s.select.song_groups().is_empty());
    assert_snapshot("screen-song-select-filtered-out", &shot(&mut s, &mut now));
}

#[test]
fn main_menu_counts_down_to_the_last_man_and_opens_multiplayer() {
    let (mut s, _songs, mut now) = client("screen-menu-last-man");
    s.cfg.main_menu = true;
    s.main_menu = Some(menu::Menu::new());
    // Saturday 2026-12-12, 2h 14m before 15:00 UTC.
    s.event_clock = Some(1_797_087_600 - 8_040);
    let shown = shot(&mut s, &mut now);
    assert!(shown.contains("The Last Man in 2h 14m"), "{shown}");
    assert_snapshot("screen-main-menu-last-man", &shown);
    s.event_clock = Some(1_797_087_600 + 45 * 60);
    assert!(!shot(&mut s, &mut now).contains("The Last Man"));
    s.event_clock = Some(1_797_087_600 + 15 * 60);
    let underway = shot(&mut s, &mut now);
    assert!(
        underway.contains("The Last Man is in progress"),
        "{underway}"
    );
    assert!(underway.contains("IN PROGRESS"), "{underway}");
    // The start time alone doesn't open the lobby: staff open it.
    s.event_clock = Some(1_797_087_600 + 60);
    let soon = shot(&mut s, &mut now);
    assert!(soon.contains("The Last Man is starting soon"), "{soon}");
    assert!(!soon.contains("LOBBY OPEN"), "{soon}");
    s.click(crate::hit::Hit::LastManBanner, None);
    assert_eq!(scene_name(&s), "MpMenu");
}

#[test]
fn main_menu_says_the_last_man_lobby_is_open_once_it_has_seen_it() {
    let (mut s, _songs, mut now) = client("screen-menu-last-man-open");
    s.cfg.main_menu = true;
    s.main_menu = Some(menu::Menu::new());
    s.event_clock = Some(1_797_087_600 - 5 * 60);
    assert!(shot(&mut s, &mut now).contains("The Last Man in 5m"));
    s.social_down(crate::online::Down::LastManOpen {
        room: 7,
        title: "The Last Man".into(),
    });
    s.social.notes.clear();
    let open = shot(&mut s, &mut now);
    assert!(open.contains("The Last Man is on"), "{open}");
    assert!(open.contains("LOBBY OPEN"), "{open}");
    // The note goes stale once the lobby has had its time to fill.
    s.event_clock = Some(1_797_087_600 + 30 * 60);
    let later = shot(&mut s, &mut now);
    assert!(later.contains("The Last Man is in progress"), "{later}");
    // A Last Man room in the lobby list that hasn't started is an open lobby too.
    s.mp_menu.rooms = vec![crate::online::RoomInfo {
        id: 9,
        title: "The Last Man".into(),
        host: "staff".into(),
        players: 3,
        map: None,
        in_match: false,
        mapguessr: false,
        locked: false,
        slots: 64,
        defense: false,
        last_man: true,
    }];
    s.event_clock = Some(1_797_087_600 + 60);
    assert!(shot(&mut s, &mut now).contains("LOBBY OPEN"));
}

#[test]
fn main_menu() {
    let (mut s, _songs, mut now) = client("screen-menu");
    s.cfg.main_menu = true;
    s.main_menu = Some(menu::Menu::new());
    assert_snapshot("screen-main-menu", &shot(&mut s, &mut now));
    for (i, item) in menu::ITEMS.iter().enumerate() {
        let mut m = menu::Menu::new();
        m.pick(i);
        s.main_menu = Some(m);
        s.scene = SongSelect::scene();
        let name = format!("{item:?}").to_lowercase();
        assert_snapshot(&format!("screen-main-menu-{name}"), &shot(&mut s, &mut now));
    }
}

#[test]
fn settings_sections() {
    let (mut s, _songs, mut now) = client("screen-settings");
    s.open_settings();
    for sec in 0..settings::SECTIONS.len() {
        s.settings_ui.cursor = settings::section_start(sec);
        let name = settings::section_name(sec).to_lowercase();
        assert_snapshot(&format!("screen-settings-{name}"), &shot(&mut s, &mut now));
    }
}

#[test]
fn multiplayer_menu_download_and_editor_home() {
    let (mut s, _songs, mut now) = client("screen-tabs");
    s.open_multiplayer();
    assert_snapshot("screen-multiplayer-menu", &shot(&mut s, &mut now));
    // The download tab without asking the mirrors (nothing searched yet).
    s.scene = crate::screens::download::Download::scene();
    assert_snapshot("screen-download", &shot(&mut s, &mut now));
    s.scene =
        crate::screens::editor_home::EditorHome::scene(editor::home::Home::new(&[], "tester"));
    assert_snapshot("screen-editor-home", &shot(&mut s, &mut now));
    s.scene = SongSelect::scene();
    s.open_hud_editor();
    assert_snapshot("screen-interface-editor", &shot(&mut s, &mut now));
    s.scene = SongSelect::scene();
    s.open_layout_editor();
    assert_snapshot("screen-playfield-editor", &shot(&mut s, &mut now));
}

/// The map editor's screen on a small map, alone and in a mapping session (the participants'
/// panel, another player's playhead and selection, collab parts on the ruler).
#[test]
fn map_editor_alone_and_in_a_mapping_session() {
    use crate::editor::collab::session::tests::session;
    use taiko_proto::mapping::{MapDown, Part};
    let dir =
        std::env::temp_dir().join(format!("taiko-rs-screen-map-editor-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("map.osu");
    std::fs::write(&path, crate::editor::chart::tests::MAP).unwrap();
    let draw = |v: &mut editor::view::View| {
        let mut c = Canvas {
            audit: true,
            ..Default::default()
        };
        c.clear(WIDTH);
        v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
        screen(&c, VOLATILE)
    };
    let mut v = editor::view::View::open(path.clone(), 0).unwrap();
    assert_snapshot("screen-map-editor", &draw(&mut v));
    // On a server that runs sessions: the menu bar's button, and the window it opens.
    let mut offered = editor::view::View::open(path.clone(), 0).unwrap();
    offered.sessions = true;
    draw(&mut offered);
    offered.open_session_window();
    assert_snapshot("screen-map-editor-session-window", &draw(&mut offered));
    let (mut session, mut ed) = session();
    ed.path = path;
    session.state.documents[0].parts = vec![
        Part {
            from: 0.0,
            to: 2000.0,
            assignee: Some(2),
        },
        Part {
            from: 2000.0,
            to: 12000.0,
            assignee: None,
        },
    ];
    let id = ed.chart.objects[1].id;
    let now = session.now();
    session.handle(
        &mut ed,
        MapDown::Presence {
            who: 2,
            diff: 0,
            time: 1500.0,
            cursor: Some(2000.0),
            selection: vec![id],
        },
        now,
    );
    session.handle(
        &mut ed,
        MapDown::Presence {
            who: 3,
            diff: 1,
            time: 500.0,
            cursor: None,
            selection: Vec::new(),
        },
        now,
    );
    session.by_author = true;
    v.ed = ed;
    v.collab = Some(Box::new(session));
    // The session's panel is shut: only its menu-bar button, nothing over the preview.
    assert_snapshot("screen-map-editor-session", &draw(&mut v));
    // Opened from that button: people, the host's buttons and the toggle that lets everyone
    // map anywhere, hanging under the menu bar.
    v.open_session_window();
    assert_snapshot("screen-map-editor-session-panel", &draw(&mut v));
    // Who maps what: each guest difficulty with its mapper and state, and the host's list of
    // mappers open under a difficulty's "Give" button.
    use crate::editor::collab::session::Tab;
    use crate::editor::view::collab::{CollabAct, GivePick};
    v.press_session(CollabAct::Tab(Tab::Work));
    v.press_session(CollabAct::Picker(GivePick::Diff(0)));
    assert_snapshot("screen-map-editor-session-difficulties", &draw(&mut v));
    // A collab: the open difficulty's parts, the button that gives the next one (with its
    // list of mappers) and the switches for mapping anywhere and locking.
    v.collab.as_mut().unwrap().state.mode = taiko_proto::mapping::Mode::Collab;
    v.press_session(CollabAct::Picker(GivePick::Part));
    assert_snapshot("screen-map-editor-session-parts", &draw(&mut v));
    // The same seen by a mapper: what they may do, and no host's buttons.
    v.collab.as_mut().unwrap().me = 2;
    assert_snapshot("screen-map-editor-session-parts-mapper", &draw(&mut v));
    // A mapper the host gave no part yet, with the panel shut: the card over the timeline
    // that says so, and its button that asks the host.
    v.collab.as_mut().unwrap().state.documents[0].parts.clear();
    v.press_session(CollabAct::Start);
    assert_snapshot("screen-map-editor-session-no-part", &draw(&mut v));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn guide_pages() {
    let (mut s, _songs, mut now) = client("screen-guide");
    // A first start's short guide.
    s.cfg.guide_seen = false;
    for (k, page) in guide::ONBOARDING.into_iter().enumerate() {
        s.guide.page = Some(page);
        assert_snapshot(&format!("screen-guide-start-{k}"), &shot(&mut s, &mut now));
    }
    // The whole guide, from Settings.
    s.cfg.guide_seen = true;
    for page in 0..guide::PAGES {
        s.guide.page = Some(page);
        assert_snapshot(&format!("screen-guide-{page}"), &shot(&mut s, &mut now));
    }
}

#[test]
fn playing_paused_and_the_results() {
    let songs = Songs::new("screen-play", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    press(&mut s, KeyCode::Enter, now);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
    // Halfway through, every note so far hit.
    let map = harness::game(&s).unwrap().map().clone();
    let presses = maps::presses(&map, Player::Jitter(30.0));
    let half = map.notes[map.notes.len() / 2].time;
    let keys = s.cfg.keys;
    let mut next = 0;
    while harness::game(&s).is_some_and(|g| g.time() < half) {
        let horizon = now + Duration::from_millis(4);
        while let Some(&(t, k)) = presses.get(next) {
            let at = instant_of(&s, now, t);
            if at > horizon {
                break;
            }
            press(&mut s, keys[k as usize], at.max(now));
            next += 1;
        }
        now = horizon;
        frame(&mut s, now);
    }
    // The pp counter's answer for the notes so far, worked out on its own thread.
    wait_idle(&mut s, now);
    let c = frame(&mut s, now);
    assert_snapshot("screen-play", &screen(&c, VOLATILE));
    press(&mut s, KeyCode::Escape, now);
    let c = frame(&mut s, now);
    assert_snapshot("screen-pause", &screen(&c, VOLATILE));
    // Results of a finished play.
    let stats = game::Stats {
        great: 60,
        ok: 3,
        miss: 1,
        max_combo: 50,
        score: 912_345,
        roll_ticks: 4,
        ..Default::default()
    };
    let mut r = ui::Results::new(s.library[0].label(), stats.clone(), game::Windows::new(5.0));
    r.shown = now - Duration::from_secs(10);
    r.pp = Some(123.4);
    s.scene = crate::screens::results::ResultsScreen::scene(Box::new(r), 0, None);
    assert_snapshot("screen-results", &shot(&mut s, &mut now));
    let mut r = ui::Results::new(
        s.library[0].label(),
        game::Stats::default(),
        game::Windows::new(5.0),
    );
    r.shown = now - Duration::from_secs(10);
    r.failed = true;
    r.no_pp = Some("failed plays get no pp");
    s.scene = crate::screens::results::ResultsScreen::scene(Box::new(r), 0, None);
    assert_snapshot("screen-results-failed", &shot(&mut s, &mut now));
    // A play of their own, logged in: they can like the map or say it isn't for them.
    let mut r = ui::Results::new(s.library[0].label(), stats, game::Windows::new(5.0));
    r.shown = now - Duration::from_secs(10);
    r.vote_on = Some(online::PlayedMap {
        hash: s.library[0].hash(),
        name: s.library[0].label(),
        set_id: None,
    });
    r.vote = Some(online::MapVote::Like);
    s.scene = crate::screens::results::ResultsScreen::scene(Box::new(r), 0, None);
    assert_snapshot("screen-results-vote", &shot(&mut s, &mut now));
}

#[test]
fn every_screen_names_its_parts_in_every_language() {
    // The same screens in Japanese and Russian: every label is there (no English left over
    // where a translation is expected, nothing missing).
    for lang in [lang::Lang::Ja, lang::Lang::Ru] {
        let mut cfg = harness::config();
        cfg.language = lang;
        let songs = Songs::new(&format!("screen-lang-{lang:?}"), &[maps::basics()]);
        let mut s = state_with(cfg, songs.entries());
        let mut now = Instant::now();
        ready(&mut s, &mut now);
        let name = format!("{lang:?}").to_lowercase();
        assert_snapshot(
            &format!("screen-{name}-song-select"),
            &shot(&mut s, &mut now),
        );
        s.open_settings();
        assert_snapshot(&format!("screen-{name}-settings"), &shot(&mut s, &mut now));
        s.close_settings();
        s.open_multiplayer();
        assert_snapshot(
            &format!("screen-{name}-multiplayer-menu"),
            &shot(&mut s, &mut now),
        );
    }
    lang::set(lang::Lang::En);
}

/// The map editor copies and pastes map times as osu! does: Ctrl+C with nothing selected puts
/// the playhead's time on the clipboard (`01:02:345 - `), a mapper's stamp pasted with Ctrl+V
/// moves the playhead there, and copied notes still paste as notes.
#[test]
fn the_map_editor_copies_and_pastes_map_times_like_osu() {
    use crate::clipboard;
    use editor::view::{Keys, View};
    clipboard::fake_for_this_thread();
    let dir = std::env::temp_dir().join(format!(
        "taiko-rs-editor-time-stamps-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("map.osu");
    std::fs::write(&path, crate::editor::chart::tests::MAP).unwrap();
    let mut v = View::open(path, 0).unwrap();
    let ctrl = Keys {
        ctrl: true,
        ..Keys::default()
    };
    let notes = v.ed.chart.objects.len();
    v.set_time(62_345.0);
    v.key(KeyCode::KeyC, false, ctrl, None);
    assert_eq!(clipboard::get().as_deref(), Some("01:02:345 - "));
    clipboard::set("00:02:000 (3) - too loud");
    v.key(KeyCode::KeyV, false, ctrl, None);
    assert_eq!(v.ed.time, 2000.0);
    assert_eq!(v.ed.chart.objects.len(), notes, "a stamp pastes no notes");
    v.ed.select_all();
    v.key(KeyCode::KeyC, false, ctrl, None);
    assert_eq!(clipboard::get().as_deref(), Some("00:01:000 - "));
    v.set_time(60_000.0);
    v.key(KeyCode::KeyV, false, ctrl, None);
    assert_eq!(
        v.ed.chart.objects.len(),
        notes * 2,
        "copied notes still paste"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Song setup of a map that came from osu! (`BeatmapSetID`) has a box for the original mapper,
/// whose name lets the mapper's edit be sent to taiko.rs; the mapper's own map has none.
#[test]
fn song_setup_asks_an_osu_maps_edit_for_its_original_mapper() {
    let dir = std::env::temp_dir().join(format!("taiko-rs-screen-based-on-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let draw = |v: &mut editor::view::View| {
        let mut c = Canvas {
            audit: true,
            ..Default::default()
        };
        c.clear(WIDTH);
        v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
        screen(&c, VOLATILE)
    };
    let own = dir.join("own.osu");
    std::fs::write(&own, crate::editor::chart::tests::MAP).unwrap();
    let mut v = editor::view::View::open(own, 0).unwrap();
    v.song_setup_for_tests();
    assert!(!draw(&mut v).contains("Original mapper"));
    let edit = dir.join("edit.osu");
    std::fs::write(
        &edit,
        crate::editor::chart::tests::MAP.replace(
            "Version:Oni\r\n",
            "Version:Oni\r\nBeatmapSetID:123\r\nTaikoRsBasedOn:Original Mapper\r\n",
        ),
    )
    .unwrap();
    let mut v = editor::view::View::open(edit, 0).unwrap();
    v.song_setup_for_tests();
    assert_snapshot("screen-map-editor-song-setup-based-on", &draw(&mut v));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A picture dropped on the editor asks before it becomes the background: set it, only copy it
/// into the folder (for the effects' picture blocks), or cancel.
#[test]
fn a_picture_dropped_on_the_editor_asks_to_be_the_background() {
    let dir = std::env::temp_dir().join(format!("taiko-rs-screen-bg-ask-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("from")).unwrap();
    let map = dir.join("map.osu");
    std::fs::write(&map, crate::editor::chart::tests::MAP).unwrap();
    std::fs::write(dir.join("from").join("cover.jpg"), b"jpeg").unwrap();
    let mut v = editor::view::View::open(map, 0).unwrap();
    v.drop_picture(&dir.join("from").join("cover.jpg"));
    let mut c = Canvas {
        audit: true,
        ..Default::default()
    };
    c.clear(WIDTH);
    v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
    assert_snapshot(
        "screen-map-editor-background-question",
        &screen(&c, VOLATILE),
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The preview point shows on the timeline as a green P (and on the whole-song bar).
#[test]
fn the_preview_point_shows_on_the_editor_timeline() {
    let dir = std::env::temp_dir().join(format!("taiko-rs-screen-preview-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = dir.join("map.osu");
    std::fs::write(
        &map,
        crate::editor::chart::tests::MAP.replace("Mode: 1\r\n", "PreviewTime: 1750\r\nMode: 1\r\n"),
    )
    .unwrap();
    let mut v = editor::view::View::open(map, 0).unwrap();
    let mut c = Canvas {
        audit: true,
        ..Default::default()
    };
    c.clear(WIDTH);
    v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
    assert_snapshot("screen-map-editor-preview-point", &screen(&c, VOLATILE));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Updating a set whose approved difficulty was changed: the upload window names it, offers to
/// keep the changes as a new difficulty or to ask an admin, and can't send; a refusal from the
/// server is shown whole, not cut to one line.
#[test]
fn the_upload_window_guards_approved_difficulties() {
    use crate::custom::approved::{Approved, Kept};
    let dir = std::env::temp_dir().join(format!("taiko-rs-screen-upload-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("map.osu");
    std::fs::write(&path, crate::editor::chart::tests::MAP).unwrap();
    let draw = |v: &mut editor::view::View| {
        let mut c = Canvas {
            audit: true,
            ..Default::default()
        };
        c.clear(WIDTH);
        v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
        screen(&c, VOLATILE)
    };
    let approved = |version: &str, hash| Approved {
        version: version.into(),
        hash,
    };
    let mut v = editor::view::View::open(path.clone(), 0).unwrap();
    v.upload_window_for_tests(
        12,
        vec![
            (approved("Oni", 1), Kept::Same),
            (approved("Inscribed", 2), Kept::Changed(path.clone())),
            (approved("Kantan", 3), Kept::Missing),
        ],
        None,
    );
    assert!(v.upload.approved_changed());
    assert_snapshot("screen-map-editor-upload-approved", &draw(&mut v));
    let mut refused = editor::view::View::open(path, 0).unwrap();
    refused.upload_window_for_tests(
        12,
        vec![(approved("Oni", 1), Kept::Same)],
        Some(Err("Inscribed is approved, so it has to stay as it was: send your changes as a new difficulty (File > New difficulty), or ask an admin or a loved nominator to take the approval back first".into())),
    );
    assert!(!refused.upload.approved_changed());
    assert_snapshot("screen-map-editor-upload-refused", &draw(&mut refused));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fps_overlay_cycles_through_simple_detailed_and_off() {
    let (mut s, _songs, now) = client("fps-overlay-modes");
    assert_eq!(s.cfg.show_fps, config::FpsOverlay::Simple);

    let has = |c: &Canvas, needle: &str| c.texts.iter().any(|(_, t)| t.contains(needle));

    // Default Simple mode: FPS only, no frame time or worst spike.
    let c = frame(&mut s, now);
    assert!(has(&c, " fps"), "Simple mode must show FPS");
    assert!(!has(&c, " ms"), "Simple mode must not show ms");
    assert!(!has(&c, "worst "), "Simple mode must not show worst ms");

    // F10 -> Detailed: shows FPS, frame time and worst frame.
    press(&mut s, KeyCode::F10, now);
    assert_eq!(s.cfg.show_fps, config::FpsOverlay::Detailed);
    let c = frame(&mut s, now);
    assert!(has(&c, " fps"), "Detailed mode must show FPS");
    assert!(has(&c, " ms"), "Detailed mode must show frame time");
    assert!(has(&c, "worst "), "Detailed mode must show worst ms");

    // F10 -> Off: nothing drawn.
    press(&mut s, KeyCode::F10, now);
    assert_eq!(s.cfg.show_fps, config::FpsOverlay::Off);
    let c = frame(&mut s, now);
    assert!(!has(&c, " fps"), "Off mode must hide FPS");
    assert!(!has(&c, "worst "), "Off mode must hide worst ms");

    // F10 -> back to Simple.
    press(&mut s, KeyCode::F10, now);
    assert_eq!(s.cfg.show_fps, config::FpsOverlay::Simple);
}

#[test]
fn the_last_man_banner_fits_the_main_menu_at_every_width_and_language() {
    use crate::lang::Lang;

    let (mut s, _songs, mut now) = client("screen-menu-last-man-widths");
    s.cfg.main_menu = true;
    s.main_menu = Some(menu::Menu::new());
    shot(&mut s, &mut now);
    s.event_clock = Some(1_797_087_600);
    s.social_down(crate::online::Down::LastManOpen {
        room: 7,
        title: "The Last Man".into(),
    });
    s.social.notes.clear();
    let mut problems = Vec::new();
    for (label, clock) in [
        ("open", 1_797_087_600 + 60),
        ("countdown", 1_797_087_600 - 8_040),
    ] {
        s.event_clock = Some(clock);
        for language in [Lang::En, Lang::Ru, Lang::ZhCn] {
            s.cfg.language = language;
            for width in crate::layout_tests::WIDTHS {
                s.scene_since = now - Duration::from_secs(5);
                harness::frame_on(&mut s, now, width);
                let c = harness::frame_on(&mut s, now + Duration::from_millis(16), width);
                let name = format!("lm-banner-{label}-{}", language.code());
                if let Some(dir) = std::env::var_os("TAIKO_LAYOUT_SHOTS") {
                    let (w, h, rgb) = crate::debug::rasterize(&c, 2.0);
                    let path = std::path::Path::new(&dir).join(format!("{name}-{width:.0}.png"));
                    crate::debug::write_png(&path, w, h, &rgb).unwrap();
                }
                problems.extend(
                    crate::debug::layout_problems(&c)
                        .into_iter()
                        .map(|p| format!("[{name} @{width:.0}] {p}")),
                );
                let banner = c
                    .hits
                    .iter()
                    .find(|h| h.hit == crate::hit::Hit::LastManBanner)
                    .expect("the banner is drawn");
                let [x, _, w, _] = banner.rect;
                if x < crate::settings::brand_end() || x + w > width {
                    problems.push(format!("[{name} @{width:.0}] the banner covers the logo"));
                }
                let texts = screen(&c, &[]);
                if texts
                    .lines()
                    .any(|l| l.contains("The Last Man") && l.ends_with("..."))
                {
                    problems.push(format!("[{name} @{width:.0}] the banner's text is cut"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
