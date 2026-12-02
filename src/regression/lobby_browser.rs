//! The multiplayer menu's lobby browser, logged in: the account as one quiet row whose actions
//! still work, the empty list's Refresh buttons, and a header that says whether the server
//! answers without showing its address.

use super::harness::{self, *};
use crate::hit::Hit;
use crate::multiplayer::{Form, Row};
use crate::online::{self, Envelope, Reply, Request};
use crate::*;

/// A server that answers every lobby list with none and holds every other connection open
/// unanswered. Its address, and how many lists it was asked for.
fn empty_lobby_server() -> (String, Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let lists = Arc::new(AtomicUsize::new(0));
    let counted = lists.clone();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let Ok(line) = online::read_line(&mut reader) else {
                continue;
            };
            match serde_json::from_str::<Envelope>(&line).map(|env| env.request) {
                Ok(Request::ListRooms) => {
                    counted.fetch_add(1, Ordering::SeqCst);
                    let _ = online::write_line(&mut out, &Reply::Rooms(Vec::new()));
                }
                _ => held.push(out),
            }
        }
    });
    (address, lists)
}

/// The multiplayer menu on `server`, logged in as "me" (no saved session to check).
fn lobbies_on(server: &str) -> State {
    let mut cfg = harness::config();
    cfg.online_server = server.into();
    let mut s = state_with(cfg, Vec::new());
    s.mp_menu.account = Some("me".into());
    s.mp_menu.has_email = Some(true);
    s.scene = crate::screens::mp_menu::MpMenu::scene();
    s
}

/// Where `text` was drawn, as `[x0, y0, x1, y1]`.
fn text_rect(c: &crate::hit::Canvas, text: &str) -> Option<[f32; 4]> {
    let (range, _) = c.texts.iter().find(|(_, t)| t == text)?;
    Some(range.clone().map(|i| &c.shapes[i]).fold(
        [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        |a, sh| {
            [
                a[0].min(sh.center[0] - sh.half[0]),
                a[1].min(sh.center[1] - sh.half[1]),
                a[2].max(sh.center[0] + sh.half[0]),
                a[3].max(sh.center[1] + sh.half[1]),
            ]
        },
    ))
}

fn middle([x0, y0, x1, y1]: [f32; 4]) -> (f32, f32) {
    ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
}

/// Moves the pointer to virtual `(x, y)`.
fn point_at(s: &mut State, x: f32, y: f32) {
    let k = s.window_h / render::VIRTUAL_HEIGHT;
    s.mouse_moved(f64::from(x * k), f64::from(y * k));
}

/// Presses and lets go of the left button at virtual `(x, y)`.
fn click_at(s: &mut State, now: &mut Instant, (x, y): (f32, f32)) {
    point_at(s, x, y);
    s.mouse_button(true, None);
    *now += Duration::from_millis(16);
    frame(s, *now);
    s.mouse_button(false, None);
}

#[test]
fn the_logged_in_account_is_one_row_that_still_offers_its_actions() {
    let mut s = lobbies_on("127.0.0.1:9");
    let mut now = Instant::now();
    let c = frame(&mut s, now);
    for gone in ["LOG OUT", "CHANGE PASSWORD", "ACCOUNT"] {
        assert!(text_rect(&c, gone).is_none(), "no more {gone:?}");
    }
    let name = text_rect(&c, "me").expect("the account's name");
    let change = text_rect(&c, "Change password").expect("Change password");
    let log_out = text_rect(&c, "Log out").expect("Log out");
    for action in [change, log_out] {
        assert!(
            (middle(action).1 - middle(name).1).abs() < 1.5,
            "on the name's row: {action:?} {name:?}"
        );
        assert!(action[0] > name[2], "right of the name");
    }
    assert!(change[2] < log_out[0], "Change password, then Log out");
    let rows = s.mp_menu.rows();
    let (x, y) = middle(change);
    assert_eq!(
        s.hit_at(x, y),
        rows.iter()
            .position(|r| *r == Row::ChangePassword)
            .map(Hit::MpRow),
        "Change password is its row"
    );

    click_at(&mut s, &mut now, middle(change));
    assert_eq!(
        s.mp_menu.form,
        Form::Reset,
        "Change password opens its form"
    );
    press(&mut s, KeyCode::Escape, now);
    assert_eq!(s.mp_menu.form, Form::Main);
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    let log_out = text_rect(&c, "Log out").expect("Log out, back on the lobbies");
    click_at(&mut s, &mut now, middle(log_out));
    assert_eq!(s.mp_menu.account, None, "Log out logs out");
}

#[test]
fn the_empty_lobby_list_refreshes_from_its_buttons() {
    let (server, lists) = empty_lobby_server();
    let mut s = lobbies_on(&server);
    let mut now = Instant::now();
    assert!(
        wait_for(&mut s, &mut now, |s| s.mp_menu.online == Some(Ok(()))
            && s.mp_menu.rooms_request.is_none()),
        "the server's empty list came"
    );
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    let title = text_rect(&c, "No open lobbies").expect("the empty list's title");
    let subtitle = text_rect(&c, "Create one on the right or press F5 to refresh")
        .expect("the empty list's subtitle");
    assert!(subtitle[1] > title[3], "the subtitle under the title");
    // Centred in the list's panel, not near its top.
    let (tx, ty) = middle(title);
    let list = c
        .boxes
        .iter()
        .map(|&b| &c.shapes[b])
        .filter(|sh| {
            let ([x, y], [hw, hh]) = (sh.center, sh.half);
            hh < render::VIRTUAL_HEIGHT / 2.0
                && (x - hw..=x + hw).contains(&tx)
                && (y - hh..=y + hh).contains(&ty)
        })
        .max_by(|a, b| a.half[1].total_cmp(&b.half[1]))
        .expect("the lobbies' panel");
    assert!(
        (middle(title).1 - list.center[1]).abs() < 30.0,
        "centred in its panel: title at {:?}, panel middle {}",
        middle(title),
        list.center[1]
    );
    let refreshes: Vec<[f32; 4]> = s
        .hits
        .iter()
        .filter(|h| h.hit == Hit::Key(KeyCode::F5))
        .map(|h| h.rect)
        .collect();
    let button = refreshes
        .iter()
        .find(|r| r[1] > subtitle[3])
        .expect("a Refresh button under the subtitle");
    let chip = refreshes
        .iter()
        .find(|r| r[1] + r[3] < title[1])
        .expect("a Refresh button in the list's header");

    for (what, [x, y, w, h]) in [
        ("the empty list's button", *button),
        ("the header's", *chip),
    ] {
        let before = lists.load(Ordering::SeqCst);
        // No list asked for by itself meanwhile.
        s.mp_menu.last_refresh = Some(Instant::now());
        let asked = s.mp_menu.last_refresh;
        click_at(&mut s, &mut now, (x + w / 2.0, y + h / 2.0));
        assert_ne!(s.mp_menu.last_refresh, asked, "{what} asks for the list");
        assert!(
            wait_for(&mut s, &mut now, |_| lists.load(Ordering::SeqCst) > before),
            "{what}: the server was asked"
        );
        assert!(wait_for(&mut s, &mut now, |s| s
            .mp_menu
            .rooms_request
            .is_none()));
    }
}

#[test]
fn the_header_says_online_and_keeps_the_address_for_the_pointer() {
    let (server, _) = empty_lobby_server();
    let mut s = lobbies_on(&server);
    let mut now = Instant::now();
    assert!(wait_for(&mut s, &mut now, |s| s.mp_menu.online == Some(Ok(()))));
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    let online = text_rect(&c, "Online").expect("the header says Online");
    assert!(online[1] < 52.0, "in the header: {online:?}");
    let port = server.rsplit(':').next().unwrap();
    for (_, t) in &c.texts {
        assert!(
            !t.contains("127.0.0.1") && !t.contains(port),
            "no address on screen: {t:?}"
        );
    }
    let (x, y) = middle(online);
    point_at(&mut s, x, y);
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    assert!(
        c.texts.iter().any(|(_, t)| *t == server),
        "the address shows under the pointer"
    );
}

/// Logged out, the account's card ends a little under its last line, not at the foot of the
/// screen with nothing in between.
#[test]
fn the_logged_out_account_card_ends_under_its_last_line() {
    let (server, _) = empty_lobby_server();
    let mut s = lobbies_on(&server);
    s.mp_menu.account = None;
    let mut now = Instant::now();
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    let last = text_rect(&c, "No account yet? CREATE ACCOUNT takes a minute.")
        .expect("the steps under the login");
    // The card: the biggest box round that line.
    let card = c
        .shapes
        .iter()
        .filter(|sh| {
            sh.center[0] - sh.half[0] < last[0]
                && sh.center[0] + sh.half[0] > last[2]
                && sh.center[1] - sh.half[1] < last[1]
                && sh.center[1] + sh.half[1] > last[3]
        })
        .max_by(|a, b| a.half[1].total_cmp(&b.half[1]))
        .expect("a card round the account");
    let bottom = card.center[1] + card.half[1];
    assert!(
        bottom - last[3] < 30.0,
        "the card runs on {} under its last line",
        bottom - last[3]
    );
}
