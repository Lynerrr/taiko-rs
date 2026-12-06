//! The admin's moderation tools in the F9 panel, against a scripted server that logs the game in
//! as an admin and keeps every message the game sends on its social link: each action reaches
//! the player, map or play it was started on, whatever happens to the lists meanwhile.

use super::harness::{self, *};
use super::maps;
use crate::hit::Hit;
use crate::online::{self, AdminOp, Envelope, Reply, Request, Up};
use crate::social::{Action, Row, Tab};
use crate::*;
use std::sync::mpsc;

/// The scripted server's address, what the game sent on its social link, and the other
/// requests it made.
struct AdminServer {
    address: String,
    admin: bool,
    ups: mpsc::Receiver<Up>,
    requests: mpsc::Receiver<Request>,
}

/// A server that answers every account check and social link as the admin "mod", the loved and
/// EPIC lists as empty, and every other request with an error, keeping it.
fn admin_server() -> AdminServer {
    scripted_server(true)
}

/// `admin_server`, its account an admin's or not.
fn scripted_server(admin: bool) -> AdminServer {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (tx, ups) = mpsc::channel::<Up>();
    let (asked, requests) = mpsc::channel::<Request>();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let Ok(line) = online::read_line(&mut reader) else {
                continue;
            };
            let Ok(request) = serde_json::from_str::<Envelope>(&line).map(|env| env.request) else {
                continue;
            };
            let social = matches!(request, Request::Connect { .. });
            if social || matches!(request, Request::WhoAmI { .. }) {
                let _ = online::write_line(
                    &mut out,
                    &Reply::Account {
                        name: "mod".into(),
                        token: "t".into(),
                        nominator: false,
                        admin,
                        email: Some(true),
                        features: Vec::new(),
                        terms: crate::terms::VERSION,
                        server: None,
                    },
                );
            }
            // The lists every game asks for: none loved or EPIC.
            let list = match request {
                Request::LovedMaps => Some(Reply::LovedMaps(Vec::new())),
                Request::LovedSets => Some(Reply::LovedSets(Vec::new())),
                Request::EpicMaps => Some(Reply::EpicMaps(online::EpicList::default())),
                _ => None,
            };
            if let Some(list) = list {
                let _ = online::write_line(&mut out, &list);
            } else if !social && !matches!(request, Request::WhoAmI { .. }) {
                let _ = online::write_line(&mut out, &Reply::Error("scripted".into()));
                let _ = asked.send(request);
            } else if social {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    while let Ok(line) = online::read_line(&mut reader) {
                        if let Ok(up) = serde_json::from_str::<Up>(&line) {
                            let _ = tx.send(up);
                        }
                    }
                });
            }
            held.push(out);
        }
    });
    AdminServer {
        address,
        admin,
        ups,
        requests,
    }
}

/// A game logged in on `server` (as an admin when it says so), its F9 panel open on `tab`.
fn admin_game(server: &AdminServer, tab: Tab) -> (State, Instant) {
    admin_game_on(server, tab, Vec::new())
}

/// `admin_game` with `library` in song select.
fn admin_game_on(server: &AdminServer, tab: Tab, library: Vec<Entry>) -> (State, Instant) {
    let mut cfg = harness::config();
    cfg.online_server = server.address.clone();
    cfg.online_user = "mod".into();
    cfg.online_token = "t".into();
    cfg.terms_version = crate::terms::VERSION;
    let mut s = state_with(cfg, library);
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let admin = server.admin;
    assert!(
        wait_for(&mut s, &mut now, |s| s.admin == admin && s.social.connected),
        "the game logs in"
    );
    if admin {
        staff_mode_key(&mut s, now);
        assert!(s.staff_mode, "an admin turns their tools on");
    }
    s.open_social();
    s.social.set_tab(tab);
    frame(&mut s, now);
    (s, now)
}

/// The next admin action the game sends (not the overview it keeps asking for), drawing frames
/// meanwhile; None when none comes within a few seconds.
fn next_action(server: &AdminServer, s: &mut State, now: &mut Instant) -> Option<AdminOp> {
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < until {
        while let Ok(up) = server.ups.try_recv() {
            if let Up::Admin(op) = up
                && op != AdminOp::Overview
            {
                return Some(op);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
        *now += Duration::from_millis(16);
        frame(s, *now);
    }
    None
}

/// The next request `want` takes that the game makes beside its social link, drawing frames
/// meanwhile.
fn next_request(
    server: &AdminServer,
    s: &mut State,
    now: &mut Instant,
    want: impl Fn(&Request) -> bool,
) -> Option<Request> {
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < until {
        while let Ok(request) = server.requests.try_recv() {
            if want(&request) {
                return Some(request);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
        *now += Duration::from_millis(16);
        frame(s, *now);
    }
    None
}

fn overview(names: &[&str]) -> online::AdminOverview {
    online::AdminOverview {
        players: names
            .iter()
            .map(|name| online::AdminPlayer {
                name: name.to_string(),
                connections: 1,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn the_moderation_log_scrolls_without_moving_the_selected_player() {
    let server = admin_server();
    let (mut s, mut now) = admin_game(&server, Tab::Admin);
    let mut report = overview(&["player"]);
    report.log = (0..100).map(|i| format!("audit row #{i:03}")).collect();
    s.social_down(online::Down::AdminOverview(Box::new(report)));
    press(&mut s, KeyCode::ArrowDown, now);
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    let newest = "audit row #099";
    let (text_shapes, _) = c
        .texts
        .iter()
        .find(|(_, text)| text == newest)
        .expect("latest entry");
    let [x, y] = c.shapes[text_shapes.start].center;
    let scale = f64::from(s.window_h / render::VIRTUAL_HEIGHT);
    s.mouse_moved(f64::from(x) * scale, f64::from(y) * scale);
    s.wheel(-3);
    let c = frame(&mut s, now);
    assert_eq!(s.social.row(false), Row::AdminPlayer(0));
    assert!(!shows(&c, newest));
    for _ in 0..25 {
        press(&mut s, KeyCode::PageDown, now);
    }
    let c = frame(&mut s, now);
    assert_eq!(s.social.row(false), Row::AdminPlayer(0));
    assert!(shows(&c, "audit row #000"));
}

#[test]
fn the_moderation_command_uses_the_shared_input_and_sends_the_edited_text() {
    let server = admin_server();
    let (mut s, mut now) = admin_game(&server, Tab::Admin);
    type_text(&mut s, "/unban alce", now);
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    let input = c
        .input_regions
        .iter()
        .find(|region| region.field == crate::text_input::Field::Social);
    let input = input.expect("the command has a shared input region");
    let x = input
        .stops
        .iter()
        .find(|(i, _)| *i == "/unban al".len())
        .unwrap()
        .1;
    let y = input.rect[1] + input.rect[3] / 2.0;
    let scale = f64::from(s.window_h / render::VIRTUAL_HEIGHT);
    s.mouse_moved(f64::from(x) * scale, f64::from(y) * scale);
    s.mouse_button(true, None);
    s.mouse_button(false, None);
    type_text(&mut s, "i", now);
    assert_eq!(s.social.input, "/unban alice");
    press(&mut s, KeyCode::Enter, now);
    assert!(matches!(
        next_action(&server, &mut s, &mut now),
        Some(AdminOp::Ban { name, on: false }) if name == "alice"
    ));
}

/// Puts the admin tab's cursor on `name`'s row.
fn select_player(s: &mut State, name: &str) {
    let rows = s.social.rows(false);
    s.social.cursor = rows
        .iter()
        .position(|row| match *row {
            Row::AdminPlayer(k) => s
                .social
                .overview
                .as_ref()
                .is_some_and(|o| o.players[k].name == name),
            _ => false,
        })
        .unwrap_or_else(|| panic!("{name} isn't listed"));
}

/// The middle of the first hit area that `want` takes on a frame drawn with the pointer away
/// from the panel (a row under it shows its buttons too).
#[track_caller]
fn hit_middle(s: &mut State, now: Instant, want: impl Fn(&Hit) -> bool) -> (f32, f32) {
    point(s, (0.0, 0.0));
    frame(s, now);
    let [x, y, w, h] = s
        .hits
        .iter()
        .find(|h| want(&h.hit))
        .expect("the frame drew no such button")
        .rect;
    (x + w / 2.0, y + h / 2.0)
}

/// Moves the pointer to virtual `(x, y)`.
fn point(s: &mut State, (x, y): (f32, f32)) {
    let k = f64::from(s.window_h / render::VIRTUAL_HEIGHT);
    let (px, py) = (f64::from(x) * k, f64::from(y) * k);
    s.mouse_moved(px, py);
    s.mouse = (px, py);
}

fn click(s: &mut State) {
    s.mouse_button(true, None);
    s.mouse_button(false, None);
}

/// Ctrl+Shift+F9: staff mode on or off.
fn staff_mode_key(s: &mut State, now: Instant) {
    s.modifiers_ctrl = true;
    s.modifiers_shift = true;
    press(s, KeyCode::F9, now);
    s.modifiers_ctrl = false;
    s.modifiers_shift = false;
}

fn ctrl(s: &mut State, code: KeyCode, now: Instant) {
    s.modifiers_ctrl = true;
    press(s, code, now);
    s.modifiers_ctrl = false;
}

/// A player's button drawn before the overview changed still acts on that player: one listed
/// above them doesn't hand the click to their neighbour, and once they're gone the click does
/// nothing and the selection leaves their row, so a shortcut doesn't reach whoever took it.
#[test]
fn a_players_button_acts_on_that_player_after_the_list_changes() {
    let server = admin_server();
    let (mut s, mut now) = admin_game(&server, Tab::Admin);
    s.social
        .set_overview(overview(&["alice", "bob", "carol"]), false);
    select_player(&mut s, "bob");
    frame(&mut s, now);
    let info = hit_middle(&mut s, now, |h| {
        matches!(h, Hit::SocialAction(_, Action::Lookup))
    });
    // Someone new is listed above bob before the click lands.
    s.social
        .set_overview(overview(&["aaron", "alice", "bob", "carol"]), false);
    point(&mut s, info);
    click(&mut s);
    assert_eq!(
        next_action(&server, &mut s, &mut now),
        Some(AdminOp::Lookup { name: "bob".into() })
    );

    select_player(&mut s, "bob");
    frame(&mut s, now);
    let info = hit_middle(&mut s, now, |h| {
        matches!(h, Hit::SocialAction(_, Action::Lookup))
    });
    // Bob leaves before the click lands.
    s.social
        .set_overview(overview(&["aaron", "alice", "carol"]), false);
    point(&mut s, info);
    click(&mut s);
    ctrl(&mut s, KeyCode::KeyL, now);
    select_player(&mut s, "aaron");
    ctrl(&mut s, KeyCode::KeyL, now);
    assert_eq!(
        next_action(&server, &mut s, &mut now),
        Some(AdminOp::Lookup {
            name: "aaron".into()
        }),
        "nothing reached carol, who took bob's row"
    );
}

/// The delete button on a global chat line takes down that line, even when a line above it
/// went first.
#[test]
fn a_chat_lines_delete_button_takes_down_that_line_after_the_chat_changes() {
    let server = admin_server();
    let (mut s, mut now) = admin_game(&server, Tab::Chat);
    let line = |from: &str, text: &str, at: u64| online::ChatLine {
        from: from.into(),
        to: String::new(),
        text: text.into(),
        at,
        medal: None,
    };
    s.social.global = vec![
        line("ann", "first line", 100),
        line("ben", "second line", 200),
        line("cid", "third line", 300),
    ];
    let c = frame(&mut s, now);
    let (glyphs, _) = c
        .texts
        .iter()
        .find(|(_, t)| t.contains("second line"))
        .expect("the chat shows the second line");
    point(
        &mut s,
        (
            c.shapes[glyphs.start].center[0],
            c.shapes[glyphs.start].center[1],
        ),
    );
    frame(&mut s, now);
    let [x, y, w, h] = s
        .hits
        .iter()
        .find(|h| format!("{:?}", h.hit).starts_with("SocialDeleteChat"))
        .expect("the hovered line has a delete button")
        .rect;
    let delete = (x + w / 2.0, y + h / 2.0);
    // Another admin takes the first line down before the click lands.
    s.social.delete_global("ann", 100);
    point(&mut s, delete);
    click(&mut s);
    assert_eq!(
        next_action(&server, &mut s, &mut now),
        Some(AdminOp::DeleteGlobal {
            from: "ben".into(),
            at: 200
        })
    );
}

/// Ctrl+P on a player in the admin tab opens that player's profile, not the admin's own.
#[test]
fn ctrl_p_on_an_admin_tab_player_opens_their_profile() {
    let server = admin_server();
    let (mut s, now) = admin_game(&server, Tab::Admin);
    s.social.set_overview(overview(&["alice", "bob"]), false);
    select_player(&mut s, "bob");
    ctrl(&mut s, KeyCode::KeyP, now);
    assert_eq!(s.profile.as_ref().map(|p| p.name.as_str()), Some("bob"));
}
/// Types `command` into the admin tab's command box and presses Enter.
fn run_command(s: &mut State, command: &str, now: Instant) {
    s.social.cursor = 0;
    type_text(s, command, now);
    press(s, KeyCode::Enter, now);
}

/// The question's target, or a failure naming what was asked.
#[track_caller]
fn asked_about(s: &State, what: &str) -> String {
    s.confirm
        .as_ref()
        .unwrap_or_else(|| panic!("{what} asks first"))
        .target
        .clone()
}

/// Every destructive command asks first and names its target; Enter right away and Esc both
/// cancel, and only the confirmed action reaches the server.
#[test]
fn every_destructive_command_asks_first_and_runs_only_once_confirmed() {
    let server = admin_server();
    let (mut s, mut now) = admin_game(&server, Tab::Admin);
    let troll = || "troll".to_string();
    let cases = [
        (
            "/ban troll",
            "troll",
            AdminOp::Ban {
                name: troll(),
                on: true,
            },
        ),
        ("/kick troll", "troll", AdminOp::Kick { name: troll() }),
        (
            "/mute troll 2h",
            "troll",
            AdminOp::Mute {
                name: troll(),
                minutes: 120,
            },
        ),
        (
            "/rmpfp troll",
            "troll",
            AdminOp::RemoveAvatar { name: troll() },
        ),
        (
            "/purge troll",
            "troll",
            AdminOp::PurgeGlobal { name: troll() },
        ),
        ("/delplay 42", "#42", AdminOp::DeletePlay { id: 42 }),
        (
            "/delboard 00ab12cd34ef5678",
            "00ab12cd34ef5678",
            AdminOp::DeleteBoard {
                map: 0x00ab_12cd_34ef_5678,
            },
        ),
        ("/closeroom 7", "#7", AdminOp::CloseRoom { room: 7 }),
        (
            "/roomkick 7 troll",
            "troll",
            AdminOp::KickFromRoom {
                room: 7,
                name: troll(),
            },
        ),
    ];
    for (command, target, op) in cases {
        for cancel in [KeyCode::Enter, KeyCode::Escape] {
            run_command(&mut s, command, now);
            let asked = asked_about(&s, command);
            assert!(asked.contains(target), "{command} names {target}: {asked}");
            press(&mut s, cancel, now);
            assert!(s.confirm.is_none(), "{cancel:?} cancels {command}");
        }
        run_command(&mut s, command, now);
        press(&mut s, KeyCode::ArrowRight, now);
        press(&mut s, KeyCode::Enter, now);
        assert!(s.confirm.is_none());
        assert_eq!(
            next_action(&server, &mut s, &mut now),
            Some(op),
            "{command}: only the confirmed action is sent"
        );
    }
    // What can be undone at once goes without asking.
    run_command(&mut s, "/unban troll", now);
    assert!(s.confirm.is_none());
    assert_eq!(
        next_action(&server, &mut s, &mut now),
        Some(AdminOp::Ban {
            name: troll(),
            on: false
        })
    );
}

/// The panel's kick, mute and close buttons ask first, naming the player or lobby; while asked,
/// nothing behind the question takes a click or a key, and its own buttons cancel or confirm.
#[test]
fn panel_actions_ask_first_and_the_question_blocks_whats_behind_it() {
    let server = admin_server();
    let (mut s, mut now) = admin_game(&server, Tab::Admin);
    let mut o = overview(&["alice", "bob"]);
    o.rooms.push(online::RoomInfo {
        id: 7,
        title: "fun room".into(),
        host: "alice".into(),
        players: 2,
        map: None,
        in_match: false,
        mapguessr: false,
        locked: false,
        slots: 16,
        defense: false,
    });
    s.social.set_overview(o, false);
    select_player(&mut s, "bob");
    let kick = hit_middle(&mut s, now, |h| {
        matches!(h, Hit::SocialAction(_, Action::Kick))
    });
    let info = hit_middle(&mut s, now, |h| {
        matches!(h, Hit::SocialAction(_, Action::Lookup))
    });
    point(&mut s, kick);
    click(&mut s);
    assert_eq!(asked_about(&s, "kick"), "bob");
    // What a frame draws is clicked on the next one.
    let c = frame(&mut s, now);
    let others: Vec<_> = s
        .hits
        .iter()
        .filter(|h| !matches!(h.hit, Hit::Overlay | Hit::Confirm(_)))
        .map(|h| (h.hit, h.rect))
        .collect();
    assert!(
        others.is_empty(),
        "only the question's own buttons take the pointer: {others:?}"
    );
    assert!(shows(&c, "Kick this player?") && shows(&c, "bob"));
    // Behind it: a click on the info button, the wheel and a shortcut do nothing.
    point(&mut s, info);
    click(&mut s);
    s.wheel(-1);
    ctrl(&mut s, KeyCode::KeyL, now);
    assert_eq!(asked_about(&s, "kick"), "bob", "still asked");
    let cancel = hit_middle(&mut s, now, |h| *h == Hit::Confirm(false));
    point(&mut s, cancel);
    click(&mut s);
    assert!(s.confirm.is_none(), "Cancel closes the question");
    frame(&mut s, now);
    point(&mut s, kick);
    click(&mut s);
    let yes = hit_middle(&mut s, now, |h| *h == Hit::Confirm(true));
    point(&mut s, yes);
    click(&mut s);
    assert_eq!(
        next_action(&server, &mut s, &mut now),
        Some(AdminOp::Kick { name: "bob".into() }),
        "nothing behind the question went, and the kick did once confirmed"
    );

    select_player(&mut s, "bob");
    ctrl(&mut s, KeyCode::KeyM, now);
    assert_eq!(asked_about(&s, "mute"), "bob");
    let detail = s.confirm.as_ref().and_then(|m| m.detail.clone());
    assert!(
        detail.is_some_and(|d| d.contains("30m")),
        "says for how long"
    );
    press(&mut s, KeyCode::Tab, now);
    press(&mut s, KeyCode::Enter, now);
    assert_eq!(
        next_action(&server, &mut s, &mut now),
        Some(AdminOp::Mute {
            name: "bob".into(),
            minutes: 30
        })
    );

    s.social.cursor = s
        .social
        .rows(false)
        .iter()
        .position(|r| matches!(r, Row::AdminRoom(_)))
        .unwrap();
    press(&mut s, KeyCode::Delete, now);
    assert_eq!(asked_about(&s, "closing a lobby"), "#7  fun room");
    press(&mut s, KeyCode::ArrowRight, now);
    press(&mut s, KeyCode::Enter, now);
    assert_eq!(
        next_action(&server, &mut s, &mut now),
        Some(AdminOp::CloseRoom { room: 7 })
    );
}

/// /delboard with no hash asks about the map selected in song select, by its title.
#[test]
fn delboard_without_a_hash_names_the_selected_map() {
    let songs = Songs::new("moderation-delboard", &[maps::basics()]);
    let server = admin_server();
    let (mut s, mut now) = admin_game_on(&server, Tab::Admin, songs.entries());
    let i = s.select.selected().expect("a map is selected");
    let (title, hash) = (s.library[i].shown_label(), s.library[i].hash());
    run_command(&mut s, "/delboard", now);
    assert_eq!(asked_about(&s, "/delboard"), title);
    let c = frame(&mut s, now);
    assert!(shows(&c, &title), "the question shows the map's title");
    press(&mut s, KeyCode::ArrowRight, now);
    press(&mut s, KeyCode::Enter, now);
    assert_eq!(
        next_action(&server, &mut s, &mut now),
        Some(AdminOp::DeleteBoard { map: hash })
    );
}

/// Loving from the song menu asks first, naming the set or the difficulty; cancelled, the
/// server hears nothing, and confirmed it hears the request.
#[test]
fn loving_a_map_from_the_song_menu_asks_first() {
    let songs = Songs::new("moderation-love", &[maps::basics()]);
    let server = admin_server();
    let (mut s, mut now) = admin_game_on(&server, Tab::Friends, songs.entries());
    s.social.close();
    let i = s.select.selected().expect("a map is selected");
    s.library[i].meta.set_id = Some(42);
    s.select.nominator = true;
    let title = s.library[i].shown_label();
    let love = |s: &mut State, one: bool| {
        s.select.menu = Some(ui::SongMenu {
            cursor: None,
            previous: None,
            row: s.select.cursor(),
            header: false,
            skin: false,
            x: 100.0,
            y: 100.0,
        });
        let k = s
            .select
            .menu_items(&s.library)
            .iter()
            .position(|it| it.action == ui::MenuAction::Love(42, true, one))
            .expect("the menu offers to love the difficulty and its set");
        s.click(Hit::SongMenu(k), None);
    };
    love(&mut s, false);
    let set = format!("{} - {}", s.library[i].artist(), s.library[i].title());
    assert_eq!(asked_about(&s, "loving a set"), set);
    press(&mut s, KeyCode::Escape, now);
    love(&mut s, true);
    assert_eq!(asked_about(&s, "loving a difficulty"), title);
    press(&mut s, KeyCode::ArrowRight, now);
    press(&mut s, KeyCode::Enter, now);
    // The set's, cancelled, never went: the first the server hears is the difficulty's.
    let heard = next_request(&server, &mut s, &mut now, |r| {
        matches!(r, Request::SetLoved { .. })
    });
    match heard {
        Some(Request::SetLoved {
            set: 42,
            loved: true,
            version,
            ..
        }) => assert_eq!(version, Some(s.library[i].meta.version.clone())),
        other => panic!("the server heard {other:?}"),
    }
}
/// An admin's tools are out only in staff mode, off at every start: no ADMIN tab, no delete
/// buttons on chat lines, no Love or EPIC in the song menu, and admin commands only in the ADMIN
/// tab's own box. Ctrl+Shift+F9 or Settings > Online turns it on, a thin line along the top
/// showing it is. A player sees nothing of it: no setting, and Ctrl+Shift+F9 is F9.
#[test]
fn staff_tools_show_only_in_staff_mode() {
    let songs = Songs::new("moderation-staff-mode", &[maps::basics()]);
    let server = admin_server();
    let mut cfg = harness::config();
    cfg.online_server = server.address.clone();
    cfg.online_user = "mod".into();
    cfg.online_token = "t".into();
    cfg.terms_version = crate::terms::VERSION;
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    assert!(wait_for(&mut s, &mut now, |s| s.admin && s.social.connected));
    let i = s.select.selected().expect("a map is selected");
    s.library[i].meta.set_id = Some(42);
    s.social.global = vec![online::ChatLine {
        from: "ann".into(),
        to: String::new(),
        text: "a line".into(),
        at: 100,
        medal: None,
    }];
    let menu_offers = |s: &mut State| {
        s.select.menu = Some(ui::SongMenu {
            cursor: None,
            previous: None,
            row: s.select.cursor(),
            header: false,
            skin: false,
            x: 100.0,
            y: 100.0,
        });
        let staff = s.select.menu_items(&s.library).iter().any(|it| {
            matches!(
                it.action,
                ui::MenuAction::Love(..) | ui::MenuAction::Epic(..)
            )
        });
        s.select.menu = None;
        staff
    };
    let chat_deletes = |s: &mut State, now: Instant| {
        s.open_social();
        s.social.set_tab(Tab::Chat);
        let c = frame(s, now);
        let line = c
            .texts
            .iter()
            .find(|(_, t)| t.contains("a line"))
            .map(|(g, _)| (c.shapes[g.start].center[0], c.shapes[g.start].center[1]))
            .expect("the chat shows the line");
        point(s, line);
        frame(s, now);
        let deletes = s
            .hits
            .iter()
            .any(|h| matches!(h.hit, Hit::SocialDeleteChat { .. }));
        s.social.close();
        s.mouse = (-1000.0, -1000.0);
        deletes
    };
    let tools_out = |s: &mut State, now: Instant| {
        let shown = (
            s.social.tabs().contains(&Tab::Admin),
            menu_offers(s),
            chat_deletes(s, now),
        );
        assert!(
            shown == (true, true, true) || shown == (false, false, false),
            "all or none of the tools: {shown:?}"
        );
        shown.0
    };

    assert!(!s.staff_mode, "off at the start");
    assert!(!tools_out(&mut s, now));
    assert!(!shows(&frame(&mut s, now), "STAFF"));
    // An admin command outside the ADMIN tab isn't run (nor sent as chat).
    s.open_social();
    s.social.set_tab(Tab::Chat);
    s.social.cursor = 0;
    type_text(&mut s, "/purge bob", now);
    press(&mut s, KeyCode::Enter, now);
    assert!(s.confirm.is_none(), "nothing asked: the command didn't run");
    let hint = s.toast.as_ref().map(|t| t.text.clone()).unwrap_or_default();
    assert!(hint.contains("ADMIN tab"), "{hint}");
    s.social.input.clear();
    s.social.close();

    staff_mode_key(&mut s, now);
    assert!(s.staff_mode);
    assert!(tools_out(&mut s, now));
    assert!(shows(&frame(&mut s, now), "STAFF"), "a line shows it's on");
    // Still not from the global chat's box, only the ADMIN tab's.
    s.open_social();
    s.social.set_tab(Tab::Chat);
    s.social.cursor = 0;
    type_text(&mut s, "/purge bob", now);
    press(&mut s, KeyCode::Enter, now);
    assert!(s.confirm.is_none());
    s.social.input.clear();
    s.social.set_tab(Tab::Admin);
    run_command(&mut s, "/purge bob", now);
    assert!(
        s.confirm.is_some(),
        "the ADMIN tab's box runs it (asking first)"
    );
    s.confirm = None;
    s.social.close();

    staff_mode_key(&mut s, now);
    assert!(!s.staff_mode);
    assert!(!tools_out(&mut s, now));

    // Settings > Online has the switch.
    s.open_settings();
    assert!(s.settings_ui.shows(settings::Item::StaffMode));
    s.adjust_setting(settings::Item::StaffMode, 1, None);
    assert!(s.staff_mode);
    assert!(
        !s.cfg.to_text().contains("staff"),
        "never saved, so the next start is off"
    );

    // Signed out: off, and the switch goes.
    s.sign_out("test");
    assert!(!s.staff_mode && !s.select.admin && !s.social.admin);
}

#[test]
fn a_player_sees_nothing_of_staff_mode() {
    let server = scripted_server(false);
    let (mut s, now) = admin_game(&server, Tab::Friends);
    s.social.close();
    staff_mode_key(&mut s, now);
    assert!(!s.staff_mode);
    assert!(s.social.open, "Ctrl+Shift+F9 is F9 for a player");
    s.social.close();
    assert!(!shows(&frame(&mut s, now), "STAFF"));
    s.open_settings();
    assert!(!s.settings_ui.shows(settings::Item::StaffMode));
    s.adjust_setting(settings::Item::StaffMode, 1, None);
    assert!(!s.staff_mode, "nothing to turn on");
}

/// The next line the game sends to the global chat, drawing frames meanwhile.
fn next_chat(server: &AdminServer, s: &mut State, now: &mut Instant) -> Option<String> {
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < until {
        while let Ok(up) = server.ups.try_recv() {
            if let Up::GlobalChat(text) = up {
                return Some(text);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
        *now += Duration::from_millis(16);
        frame(s, *now);
    }
    None
}

/// A mistyped /command in the global chat isn't sent as a message, for an admin or anyone: it
/// stays in the box with a hint, and the next real line is the first the chat gets.
#[test]
fn a_mistyped_command_stays_out_of_the_chat() {
    for admin in [true, false] {
        let server = scripted_server(admin);
        let (mut s, mut now) = admin_game(&server, Tab::Chat);
        s.social.cursor = 0;
        type_text(&mut s, "/bna troll", now);
        press(&mut s, KeyCode::Enter, now);
        let hint = s.toast.as_ref().map(|t| t.text.clone()).unwrap_or_default();
        assert!(hint.contains("no such command: /bna"), "{hint}");
        assert_eq!(s.social.input, "/bna troll", "kept to be put right");
        s.social.input.clear();
        type_text(&mut s, "hello", now);
        press(&mut s, KeyCode::Enter, now);
        assert_eq!(
            next_chat(&server, &mut s, &mut now).as_deref(),
            Some("hello"),
            "admin {admin}: the typo never reached the chat"
        );
    }
}

/// /help shows every admin command, /overview included, none cut off.
#[test]
fn help_shows_every_admin_command() {
    let server = admin_server();
    let (mut s, now) = admin_game(&server, Tab::Admin);
    run_command(&mut s, "/help", now);
    let c = frame(&mut s, now);
    let shown: String = c.texts.iter().map(|(_, t)| format!("{t} ")).collect();
    for command in admin::HELP
        .split_whitespace()
        .filter(|w| w.starts_with('/'))
    {
        assert!(
            shown.split_whitespace().any(|w| w == command),
            "/help leaves out {command}"
        );
    }
    assert!(shown.contains("/overview"));
}
