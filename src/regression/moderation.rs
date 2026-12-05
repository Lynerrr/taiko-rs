//! The admin's moderation tools in the F9 panel, against a scripted server that logs the game in
//! as an admin and keeps every message the game sends on its social link: each action reaches
//! the player, map or play it was started on, whatever happens to the lists meanwhile.

use super::harness::{self, *};
use crate::hit::Hit;
use crate::online::{self, AdminOp, Envelope, Reply, Request, Up};
use crate::social::{Action, Row, Tab};
use crate::*;
use std::sync::mpsc;

/// The scripted server's address, and what the game sent on its social link.
struct AdminServer {
    address: String,
    ups: mpsc::Receiver<Up>,
}

/// A server that answers every account check and social link as the admin "mod", and holds
/// every other connection open unanswered.
fn admin_server() -> AdminServer {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (tx, ups) = mpsc::channel::<Up>();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let Ok(line) = online::read_line(&mut reader) else {
                continue;
            };
            let request = serde_json::from_str::<Envelope>(&line).map(|env| env.request);
            let social = matches!(request, Ok(Request::Connect { .. }));
            if social || matches!(request, Ok(Request::WhoAmI { .. })) {
                let _ = online::write_line(
                    &mut out,
                    &Reply::Account {
                        name: "mod".into(),
                        token: "t".into(),
                        nominator: false,
                        admin: true,
                        email: Some(true),
                        features: Vec::new(),
                        terms: crate::terms::VERSION,
                        server: None,
                    },
                );
            }
            if social {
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
    AdminServer { address, ups }
}

/// A game logged in as the admin on `server`, its F9 panel open on `tab`.
fn admin_game(server: &AdminServer, tab: Tab) -> (State, Instant) {
    let mut cfg = harness::config();
    cfg.online_server = server.address.clone();
    cfg.online_user = "mod".into();
    cfg.online_token = "t".into();
    cfg.terms_version = crate::terms::VERSION;
    let mut s = state_with(cfg, Vec::new());
    let mut now = Instant::now();
    assert!(
        wait_for(&mut s, &mut now, |s| s.admin && s.social.connected),
        "the game logs in as an admin"
    );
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
