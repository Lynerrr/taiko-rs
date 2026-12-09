//! Multiplayer session state and screens: host/join menu, lobby, in-match scoreboard, results.

use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use crate::config::fresh_seed;
use crate::game::{Game, Stats};
use crate::hit::{Canvas, Hit};
use crate::library::Entry;
use crate::mods::{self, Mods};
use crate::net::{self, Client, Final, Live, MapInfo, PlayerInfo, Server, Status};
use crate::online;
use crate::render::{accent, rgba};
use crate::{multiverse, shapeshift};
use unicode_segmentation::UnicodeSegmentation;
use winit::keyboard::KeyCode;

pub struct Session {
    pub last_man: Option<crate::last_man::Session>,
    pub client: Client,
    /// Present when we host the room.
    pub server: Option<Server>,
    pub players: Vec<PlayerInfo>,
    pub map: Option<MapInfo>,
    pub in_match: bool,
    pub results: Option<Vec<PlayerInfo>>,
    pub ready: bool,
    pub last_live: Instant,
    pub label: String,
    /// Last map hash we reported HasMap for, and whether we have it.
    pub reported_map: Option<u64>,
    pub have_map: bool,
    /// Our library entry for the lobby map.
    pub map_entry: Option<usize>,
    /// Freestyle: the difficulty of the set we picked to play (library index). None: the host's.
    pub difficulty: Option<usize>,
    /// Freestyle: the open scrollable difficulty picker popover.
    pub difficulty_menu: Option<DifficultyMenu>,
    /// Presses of the current match already sent to the room.
    pub inputs_sent: usize,
    /// Lobby chat: (name, line), oldest first; and lines not seen yet.
    pub chat: Vec<(String, String)>,
    pub chat_unread: usize,
    /// A chat line being typed in the lobby (T or a click on its line), and its caret.
    pub chat_input: Option<String>,
    pub chat_caret: usize,
    /// The lobby's id on the online server (friends can join it from their list).
    pub online_room: Option<u32>,
    /// The room plays mapguessr; how many maps every player has (None: a list is missing).
    pub mapguessr: bool,
    pub common: Option<u32>,
    /// Defense: the team's lives, gold, shield and towers, as the room keeps them.
    pub team: Option<net::TeamState>,
    /// Defense: what each player did for the team this match, as (shop buys, tag-ins).
    pub contrib: std::collections::HashMap<u32, (u32, u32)>,
    /// The lobby needs a password, and how many players it takes.
    pub locked: bool,
    pub slots: u32,
    /// Host: a new password being typed in the lobby (K).
    pub edit_password: Option<String>,
    /// In a match: we asked to skip the intro, and how many players have (of how many).
    pub skip_asked: bool,
    pub skip_votes: Option<(u32, u32)>,
    /// What the lobby last called the player back for: called again only once it changes.
    pub called: Option<LobbyCall>,
    /// Host: what the room was last told of us picking a map in song select.
    pub picking_sent: bool,
}

/// Freestyle: state of the open scrollable difficulty picker popover in the lobby.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DifficultyMenu {
    /// First visible row index in the sorted difficulty list.
    pub scroll: usize,
    /// Highlighted row index for keyboard navigation.
    pub cursor: usize,
}

impl DifficultyMenu {
    /// Opens centred on `cursor` when the list is taller than `visible`.
    pub fn open(cursor: usize, total: usize, visible: usize) -> Self {
        let cursor = cursor.min(total.saturating_sub(1));
        let max_scroll = total.saturating_sub(visible);
        let scroll = cursor.saturating_sub(visible / 2).min(max_scroll);
        Self { scroll, cursor }
    }

    /// Scrolls the viewport by `delta` rows (negative up, positive down).
    pub fn scroll_by(&mut self, delta: i32, total: usize, visible: usize) {
        let max_scroll = total.saturating_sub(visible) as i32;
        self.scroll = (self.scroll as i32 + delta).clamp(0, max_scroll) as usize;
    }

    /// Moves the keyboard cursor by `delta` rows and scrolls just enough to keep it visible.
    pub fn step_cursor(&mut self, delta: i32, total: usize, visible: usize) {
        if total == 0 {
            self.cursor = 0;
            self.scroll = 0;
            return;
        }
        let max_idx = (total - 1) as i32;
        self.cursor = (self.cursor as i32 + delta).clamp(0, max_idx) as usize;
        let visible = visible.max(1);
        let max_scroll = total.saturating_sub(visible);
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + visible {
            self.scroll = (self.cursor + 1 - visible).min(max_scroll);
        }
        self.scroll = self.scroll.min(max_scroll);
    }
}

/// How many difficulty rows the freestyle popover shows at once.
pub fn difficulty_menu_visible_rows(phone: bool) -> usize {
    const HEADER_H: f32 = 18.0;
    const PAD: f32 = 4.0;
    let row_h = if phone { 22.0 } else { 20.0 };
    let max_pop_h = 240.0_f32;
    ((max_pop_h - HEADER_H - PAD * 2.0) / row_h)
        .floor()
        .max(1.0) as usize
}

/// Why the lobby calls the player back (a sound, and the taskbar while the game is in the
/// background).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LobbyCall {
    /// To the host: every other player is ready to start.
    AllReady,
    /// Every other player is ready, and only we aren't.
    WaitingForYou,
}

impl Session {
    pub(crate) fn focus_chat(&mut self) {
        let typed = self.chat_input.get_or_insert_with(String::new);
        self.chat_caret = typed.chars().count();
    }

    fn new(client: Client, server: Option<Server>, label: String) -> Session {
        Session {
            last_man: None,
            client,
            server,
            players: Vec::new(),
            map: None,
            in_match: false,
            results: None,
            ready: false,
            last_live: Instant::now(),
            label,
            reported_map: None,
            have_map: false,
            map_entry: None,
            difficulty: None,
            difficulty_menu: None,
            inputs_sent: 0,
            chat: Vec::new(),
            chat_unread: 0,
            chat_input: None,
            chat_caret: 0,
            online_room: None,
            mapguessr: false,
            common: None,
            team: None,
            contrib: std::collections::HashMap::new(),
            locked: false,
            slots: net::RoomSettings::MAX_SLOTS,
            edit_password: None,
            skip_asked: false,
            skip_votes: None,
            called: None,
            picking_sent: false,
        }
    }

    pub fn report_map(&self, hash: Option<u64>) {
        if self.last_man.is_some() {
            if let Some(hash) = hash {
                self.client.send(net::ClientMsg::LastManHave {
                    hash,
                    have: self.have_map,
                });
            }
        } else {
            self.client.send(net::ClientMsg::HasMap(self.have_map));
        }
    }

    pub fn me(&self) -> Option<&PlayerInfo> {
        let id = self.client.id?;
        self.players.iter().find(|p| p.id == id)
    }

    pub fn ask_to_skip(&mut self) {
        if !self.skip_asked {
            self.skip_asked = true;
            self.client.send(net::ClientMsg::Skipped);
        }
    }

    /// What the lobby calls us for now, if anything (not during a match, nor in mapguessr).
    pub fn lobby_call(&self) -> Option<LobbyCall> {
        if self.in_match || self.mapguessr || self.last_man.is_some() {
            return None;
        }
        let me = self.me()?;
        let mut others = self
            .players
            .iter()
            .filter(|p| p.id != me.id && !p.spectator)
            .peekable();
        others.peek()?;
        if !others.all(|p| p.ready && p.has_map) {
            return None;
        }
        if me.host {
            Some(LobbyCall::AllReady)
        } else if !me.spectator && !(me.ready && me.has_map) {
            Some(LobbyCall::WaitingForYou)
        } else {
            None
        }
    }

    /// The host is in song select picking the next map (rooms that don't pass it on: never).
    pub fn host_picking(&self) -> bool {
        self.players.iter().any(|p| p.host && p.picking)
    }

    /// Has the host role: picks maps and starts matches (it can be handed over).
    pub fn is_host(&self) -> bool {
        self.me().is_some_and(|p| p.host)
    }

    /// This machine runs the room (closing it ends it for everyone).
    pub fn owns_room(&self) -> bool {
        self.server.is_some()
    }

    /// The library entry the player plays or previews in the lobby: their picked freestyle
    /// difficulty when freestyle is active, else the host's map.
    pub fn playing_entry(&self) -> Option<usize> {
        let freestyle = self.map.as_ref().is_some_and(|m| m.freestyle);
        self.difficulty.filter(|_| freestyle).or(self.map_entry)
    }
}

pub type Connecting = Receiver<Result<Session, String>>;

/// Opens a room on a port of this machine and joins it ourselves (`mapguessr`: one playing
/// mapguessr): the layout tests' lobbies (the menu only opens them on the server now).
#[cfg(test)]
pub fn start_host(port: u16, name: String, mapguessr: bool) -> Connecting {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = (|| {
            let server = net::host(port, mapguessr)?;
            let client = Client::connect(&format!("127.0.0.1:{port}"), &name, Some(server.token))?;
            Ok(Session::new(
                client,
                Some(server),
                format!("hosting on port {}", port),
            ))
        })();
        let _ = tx.send(result);
    });
    rx
}

pub fn live_from(game: &Game) -> Live {
    let s = game.stats();
    Live {
        score: s.score,
        combo: s.combo,
        accuracy: s.accuracy(),
        miss: s.miss,
        progress: game.progress(),
        great: s.great,
        ok: s.ok,
    }
}

/// Defense: the team for the match starting (everyone playing it, by id so every player has
/// it in the same order) with their names, and which of them we are.
pub fn defense_team(s: &Session) -> (Vec<(u32, String)>, usize) {
    let mut team: Vec<(u32, String)> = s
        .players
        .iter()
        .filter(|p| p.status != Status::Lobby && !p.spectator)
        .map(|p| (p.id, p.name.clone()))
        .collect();
    if let Some(id) = s.client.id
        && !team.iter().any(|p| p.0 == id)
    {
        team.push((id, s.me().map_or_else(String::new, |p| p.name.clone())));
    }
    team.sort_by_key(|p| p.0);
    let me = s
        .client
        .id
        .and_then(|id| team.iter().position(|p| p.0 == id))
        .unwrap_or(0);
    (team, me)
}

/// Defense, after the match: how the team did (the room's lives, else from everyone's misses).
fn defense_verdict(
    defense: net::Defense,
    team: Option<net::TeamState>,
    rows: &[PlayerInfo],
) -> (String, u32) {
    let leaked: u32 = rows
        .iter()
        .map(|p| p.result.as_ref().map_or(p.live.miss, |r| r.miss))
        .sum();
    let lives = team.map_or(defense.lives, |t| t.max);
    let left = team.map_or(lives.saturating_sub(leaked), |t| t.lives);
    if left == 0 {
        (
            tr!("THE TEAM FELL  ({leaked} notes got through)", "チーム敗北  ({leaked}ノーツ突破)", "КОМАНДА ПАЛА  (прорвалось {leaked})"; [] [leaked]),
            0xEB452C,
        )
    } else {
        (
            tr!("DEFENDED  ({left}/{lives} lives left)", "防衛成功  (ライフ {left}/{lives})", "ОБОРОНА УСТОЯЛА  ({left}/{lives} жизней)"; [] [left, lives]),
            0x86E05A,
        )
    }
}

pub fn final_from(stats: &Stats, quit: bool) -> Final {
    Final {
        score: stats.score,
        accuracy: stats.accuracy(),
        max_combo: stats.max_combo,
        great: stats.great,
        ok: stats.ok,
        miss: stats.miss,
        ur: stats.unstable_rate(),
        quit,
    }
}

// ---------------------------------------------------------------------------------------------
// Host / join menu

/// The multiplayer menu's rows, top to bottom: an account (its forms), then once logged in the
/// server's lobbies and a new lobby's settings, or the password of a locked lobby being joined.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    User,
    Password,
    /// For a new account (where codes go), or an old one's to link.
    Email,
    /// The code mailed (`Menu::code_for`).
    Code,
    LogIn,
    /// On the login form it opens `Form::Register`; there it sends the code, then makes the
    /// account.
    Register,
    /// Forgot the password: on the login form it opens `Form::Reset`; there it sends a code to
    /// the account's email, then sets the new password.
    Forgot,
    /// Logged in: a new password, by a code to the account's email (`Form::Reset`).
    ChangePassword,
    /// Logged in without an email: link one (opens `Form::Link`, then sends the code and
    /// checks it).
    LinkEmail,
    /// Out of a form, back to logging in (or the lobbies).
    Back,
    /// Opens a lobby with the settings above it (mode, password, slots).
    HostOnline,
    /// The new lobby: a match or mapguessr, its password (empty: open to all), how many it takes.
    NewMode,
    NewPassword,
    NewSlots,
    LastMan,
    Lobby(usize),
    LogOut,
    /// Joining a locked lobby: its password, then join or not.
    JoinPassword,
    JoinLocked,
    CancelJoin,
}

impl Row {
    /// Enter (or a click) does something; other rows are text fields.
    pub fn is_action(self) -> bool {
        !matches!(
            self,
            Row::User
                | Row::Password
                | Row::Email
                | Row::Code
                | Row::NewPassword
                | Row::JoinPassword
        )
    }
}

/// What the account side of the menu shows: the login form (or the lobbies, logged in), or one
/// of the steps around it, each on its own so no field means two things.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Form {
    #[default]
    Main,
    Register,
    /// A forgotten password, or (logged in) a changed one: both by a code to the email.
    Reset,
    Link,
}

/// What a mailed code is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeFor {
    Register,
    Reset,
    Link,
}

#[derive(Default)]
pub struct Menu {
    pub cursor: usize,
    /// The login form.
    pub user: String,
    pub password: String,
    pub email: String,
    pub code: String,
    /// A code was mailed for this (the Code row shows), and the one asked for, until answered.
    pub code_for: Option<CodeFor>,
    pub asking: Option<CodeFor>,
    /// Logged in as (a saved session).
    pub account: Option<String>,
    /// Whether the account has an email (None: the server doesn't say).
    pub has_email: Option<bool>,
    /// The form shown in place of the login (or the lobbies).
    pub form: Form,
    pub rooms: Vec<online::RoomInfo>,
    pub featured_last_man: bool,
    /// Whether the server answered the last request (None: not asked yet).
    pub online: Option<Result<(), String>>,
    pub account_request: Option<Receiver<Result<online::Reply, String>>>,
    pub rooms_request: Option<Receiver<Result<Vec<online::RoomInfo>, String>>>,
    pub last_refresh: Option<Instant>,
    /// The saved session was loaded from the config (and is being checked).
    pub session_loaded: bool,
    /// The lobby to open: mapguessr (or a match), its password, and how many players it takes
    /// (0: the most).
    pub new_guessr: bool,
    pub new_last_man: bool,
    pub can_host_last_man: bool,
    pub new_password: String,
    pub new_slots: u32,
    /// A locked lobby being joined, and the password typed for it.
    pub joining: Option<online::RoomInfo>,
    pub join_password: String,
}

impl Menu {
    pub fn step_mode(&mut self, direction: i32) {
        let modes = if self.can_host_last_man { 3 } else { 2 };
        let current = if self.new_last_man {
            2
        } else {
            i32::from(self.new_guessr)
        };
        let next = (current + direction).rem_euclid(modes);
        self.new_guessr = next == 1;
        self.new_last_man = next == 2;
    }

    /// The new lobby's player limit.
    pub fn slots(&self) -> u32 {
        if self.new_slots == 0 {
            net::RoomSettings::MAX_SLOTS
        } else {
            self.new_slots
        }
    }

    /// The new lobby's player limit stepped `dir` along the choices.
    pub fn step_slots(&mut self, dir: i32) {
        let list = net::RoomSettings::SLOTS;
        let at = list
            .iter()
            .position(|&n| n == self.slots())
            .unwrap_or(list.len() - 1) as i32;
        self.new_slots = list[(at + dir).clamp(0, list.len() as i32 - 1) as usize];
    }

    /// The new lobby's settings, to open it with.
    pub fn new_settings(&self) -> net::RoomSettings {
        let password = Some(self.new_password.clone()).filter(|p| !p.is_empty());
        net::RoomSettings {
            password,
            slots: self.slots(),
        }
        .clean()
    }
}

impl Menu {
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let sent = |f| self.code_for == Some(f);
        match (self.account.is_some(), self.form) {
            (true, Form::Link) => {
                rows.push(Row::Email);
                if sent(CodeFor::Link) {
                    rows.push(Row::Code);
                }
                rows.extend([Row::LinkEmail, Row::Back]);
            }
            (logged_in, Form::Reset) => {
                if !logged_in {
                    rows.push(Row::User);
                }
                if sent(CodeFor::Reset) {
                    rows.extend([Row::Code, Row::Password]);
                }
                rows.extend([Row::Forgot, Row::Back]);
            }
            (false, Form::Register) => {
                rows.extend([Row::User, Row::Password, Row::Email]);
                if sent(CodeFor::Register) {
                    rows.push(Row::Code);
                }
                rows.extend([Row::Register, Row::Back]);
            }
            (true, _) if self.joining.is_some() => {
                rows.extend([Row::JoinPassword, Row::JoinLocked, Row::CancelJoin])
            }
            (true, _) => {
                if self.featured_last_man {
                    rows.push(Row::LastMan);
                }
                rows.extend(
                    self.rooms
                        .iter()
                        .enumerate()
                        .filter(|(_, room)| !room.last_man)
                        .map(|(i, _)| Row::Lobby(i)),
                );
                rows.push(Row::NewMode);
                if !self.new_last_man {
                    rows.extend([Row::NewPassword, Row::NewSlots]);
                }
                rows.push(Row::HostOnline);
                if self.has_email == Some(false) {
                    rows.push(Row::LinkEmail);
                }
                rows.extend([Row::ChangePassword, Row::LogOut]);
            }
            (false, _) => rows.extend([
                Row::User,
                Row::Password,
                Row::LogIn,
                Row::Register,
                Row::Forgot,
            ]),
        }
        rows
    }

    /// Shows `form`, from its start (what was typed for another one stays, but codes don't).
    pub fn open(&mut self, form: Form) {
        self.form = form;
        self.code_for = None;
        self.asking = None;
        self.code.clear();
        self.password.clear();
        self.cursor = 0;
    }

    /// A text field's label, as this form means it.
    pub fn field_label(&self, row: Row) -> Option<&'static str> {
        Some(match row {
            Row::User if self.form == Form::Register => tr!("Name", "名前", "Ник"),
            Row::User => tr!("Name or email", "名前かメール", "Ник или почта"),
            Row::Password if self.form == Form::Reset => {
                tr!("New password", "新しいパスワード", "Новый пароль")
            }
            Row::Password => tr!("Password", "パスワード", "Пароль"),
            Row::Email => tr!("Email", "メール", "Почта"),
            Row::Code => tr!("Code from the email", "メールのコード", "Код из письма"),
            _ => return None,
        })
    }

    /// Above the form: what it's for.
    fn title(&self) -> Option<&'static str> {
        Some(match self.form {
            Form::Register => tr!("NEW ACCOUNT", "新規アカウント", "НОВЫЙ АККАУНТ"),
            Form::Reset if self.account.is_some() => {
                tr!("CHANGE PASSWORD", "パスワード変更", "СМЕНА ПАРОЛЯ")
            }
            Form::Reset => tr!(
                "FORGOT PASSWORD",
                "パスワードを忘れた",
                "ВОССТАНОВЛЕНИЕ ПАРОЛЯ"
            ),
            Form::Link => tr!("LINK AN EMAIL", "メールを登録", "ПРИВЯЗКА ПОЧТЫ"),
            Form::Main => return None,
        })
    }

    /// Under the form: what to do, step by step.
    fn steps(&self) -> [&'static str; 2] {
        let sent = self.code_for.is_some();
        match self.form {
            Form::Register if sent => [
                tr!(
                    "The code is in your email (look in spam too).",
                    "コードはメールにあります(迷惑メールも確認)。",
                    "Код пришёл на почту (загляни и в спам)."
                ),
                tr!(
                    "Type it above, then CREATE ACCOUNT.",
                    "上に入力して「アカウント作成」。",
                    "Введи его выше и нажми СОЗДАТЬ АККАУНТ."
                ),
            ],
            Form::Register => [
                tr!(
                    "Pick a name and a password, type your email,",
                    "名前とパスワードを決め、メールを入力して",
                    "Придумай ник и пароль, впиши почту"
                ),
                tr!(
                    "then SEND CODE: it comes to that email.",
                    "「コードを送信」。そのメールに届きます。",
                    "и нажми ОТПРАВИТЬ КОД: он придёт туда."
                ),
            ],
            Form::Reset if sent => [
                tr!(
                    "The code is in your email (look in spam too).",
                    "コードはメールにあります(迷惑メールも確認)。",
                    "Код пришёл на почту (загляни и в спам)."
                ),
                tr!(
                    "Type it and a new password, then SET PASSWORD.",
                    "コードと新しいパスワードを入力して「設定」。",
                    "Введи его и новый пароль, затем СОХРАНИТЬ."
                ),
            ],
            Form::Reset if self.account.is_some() => [
                tr!(
                    "SEND CODE: it goes to your account's email.",
                    "「コードを送信」: アカウントのメールに届きます。",
                    "ОТПРАВИТЬ КОД: он придёт на почту аккаунта."
                ),
                tr!(
                    "Then you type it with the new password.",
                    "そのコードと新しいパスワードを入力します。",
                    "Потом вводишь его и новый пароль."
                ),
            ],
            Form::Reset => [
                tr!(
                    "Type your name or email, then SEND CODE:",
                    "名前かメールを入力して「コードを送信」:",
                    "Впиши ник или почту и нажми ОТПРАВИТЬ КОД:"
                ),
                tr!(
                    "it goes to the account's email.",
                    "アカウントのメールに届きます。",
                    "он придёт на почту аккаунта."
                ),
            ],
            Form::Link => [
                tr!(
                    "A code goes to the email: type it, then LINK.",
                    "メールにコードが届きます: 入力して「登録」。",
                    "На почту придёт код: введи его и нажми ПРИВЯЗАТЬ."
                ),
                tr!(
                    "With it, a lost password can be reset.",
                    "これでパスワードを忘れても再設定できます。",
                    "С ней можно восстановить забытый пароль."
                ),
            ],
            Form::Main => [
                tr!(
                    "An account plays online: lobbies, friends, leaderboards.",
                    "アカウントでオンライン: ロビー・フレンド・ランキング。",
                    "С аккаунтом играешь онлайн: лобби, друзья, рейтинги."
                ),
                tr!(
                    "No account yet? CREATE ACCOUNT takes a minute.",
                    "まだない? 「アカウント作成」はすぐです。",
                    "Нет аккаунта? РЕГИСТРАЦИЯ займёт минуту."
                ),
            ],
        }
    }

    pub fn row(&self) -> Row {
        let rows = self.rows();
        rows[self.cursor.min(rows.len() - 1)]
    }

    pub fn select(&mut self, row: Row) {
        if let Some(i) = self.rows().iter().position(|r| *r == row) {
            self.cursor = i;
        }
    }

    /// Asks the server for its lobbies (in the background).
    pub fn refresh(&mut self, server: &str) {
        if self.rooms_request.is_some() {
            return;
        }
        self.last_refresh = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        let server = server.to_string();
        std::thread::spawn(move || {
            let result = online::call(&server, online::Request::ListRooms).and_then(|r| match r {
                online::Reply::Rooms(rooms) => Ok(rooms),
                _ => Err(crate::lang::odd_reply()),
            });
            let _ = tx.send(result);
        });
        self.rooms_request = Some(rx);
    }

    /// Sends an account request (log in, register, log out, check a session) in the background.
    pub fn account_call(&mut self, server: &str, request: online::Request) {
        let (tx, rx) = mpsc::channel();
        let server = server.to_string();
        std::thread::spawn(move || {
            let _ = tx.send(online::call(&server, request));
        });
        self.account_request = Some(rx);
    }
}

/// Creates or joins a lobby on the online server; the connection then becomes the room's.
/// Opens or joins a lobby on the online server; `password` is the lobby's, when it has one.
/// A session over a room connection made by the caller (the regression tests' scripted rooms).
#[cfg(test)]
pub fn joined(client: Client, label: &str) -> Session {
    Session::new(client, None, label.into())
}

pub fn start_online(
    server: String,
    request: online::Request,
    name: String,
    password: Option<String>,
) -> Connecting {
    start_online_with_watch(server, request, name, password, false)
}

pub(crate) fn start_online_with_watch(
    server: String,
    request: online::Request,
    name: String,
    password: Option<String>,
    watch: bool,
) -> Connecting {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let last_man = matches!(
            request,
            online::Request::CreateLastMan { .. } | online::Request::JoinLastMan { .. }
        );
        let result = (|| match online::exchange(&server, request)? {
            (
                online::Reply::Joined {
                    room,
                    title,
                    host_token,
                },
                reader,
            ) => {
                let client = Client::over(reader, &name, host_token, password)?;
                let mut s = Session::new(client, None, format!("online: {title}"));
                s.online_room = Some(room);
                s.last_man = last_man.then(|| crate::last_man::Session::joining(watch));
                Ok(s)
            }
            (online::Reply::Error(e), _) => Err(e),
            _ => Err(crate::lang::odd_reply()),
        })();
        let _ = tx.send(result);
    });
    rx
}

/// Text shown for the server in the menu, without the default port.
fn server_label(server: &str) -> &str {
    server
        .strip_suffix(&format!(":{}", online::DEFAULT_PORT))
        .unwrap_or(server)
}

/// What a menu row shows: a text field (label left, its value or a placeholder after it, a caret
/// when selected), the same with the value against the right edge as a stepper's, a stepper
/// (label left, `< value >` right), an action (its label centred) or the card's main action.
enum RowLook<'a> {
    Field(crate::text_input::Field, &'a str, &'a str, bool),
    FieldRight(crate::text_input::Field, &'a str, &'a str, bool),
    Stepper(&'a str),
    Action,
    Primary,
}

/// One row of the multiplayer menu, `h` tall.
#[allow(clippy::too_many_arguments)]
fn menu_row(
    c: &mut Canvas,
    sel: bool,
    i: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    look: RowLook,
) {
    let hover = c.hovered(x, y, w, h);
    let primary = matches!(look, RowLook::Primary);
    let (fill, border) = if primary {
        // A tint of the accent under white text reads whatever accent the player picked.
        let strength = if sel {
            0.34
        } else if hover {
            0.28
        } else {
            0.22
        };
        (rgba(accent(), strength), rgba(accent(), 1.0))
    } else {
        let bg = if sel {
            0x34344a
        } else if hover {
            0x262634
        } else {
            0x1d1d27
        };
        (rgba(bg, 1.0), rgba(0x2a2a38, 1.0))
    };
    c.round_rect([x, y], [w, h], 7.0, fill, border, 1.0);
    if sel {
        crate::style::selector(c, "multiplayer", [x - 3.0, y - 3.0, w + 6.0, h + 6.0]);
    }
    c.hit(x, y, w, h, Hit::MpRow(i));
    let ty = y + h / 2.0 - 4.5;
    let value_right = matches!(look, RowLook::FieldRight(..));
    match look {
        RowLook::Field(field, value, hint, secret)
        | RowLook::FieldRight(field, value, hint, secret) => {
            c.text(x + 12.0, ty, 9.0, rgba(0x9a9ab0, 1.0), label);
            let room = w - 34.0 - Canvas::text_width(9.0, label);
            let span = if value_right {
                let shown = if value.is_empty() {
                    Canvas::fit(9.0, room, hint)
                } else if secret {
                    "*".repeat(value.graphemes(true).count())
                } else {
                    value.to_string()
                };
                // Room for the caret after the last character.
                (Canvas::text_width(9.0, &shown) + 2.0).min(room)
            } else {
                room
            };
            c.input(
                field,
                [x + w - 12.0 - span, ty, span, 11.0],
                9.0,
                value,
                hint,
                rgba(0xffffff, 1.0),
                secret,
                sel,
            );
        }
        RowLook::Stepper(value) => {
            c.text(x + 12.0, ty, 9.0, rgba(0x9a9ab0, 1.0), label);
            let arrows = if sel { 0xffffff } else { 0x55556a };
            let vw = Canvas::text_width(9.0, value);
            c.text_right(x + w - 12.0, ty, 9.0, rgba(arrows, 1.0), ">");
            c.text_right(x + w - 26.0, ty, 9.0, rgba(0xffffff, 1.0), value);
            c.text_right(x + w - 34.0 - vw, ty, 9.0, rgba(arrows, 1.0), "<");
        }
        RowLook::Action | RowLook::Primary => {
            let size = Canvas::fit_size(11.0, 7.0, w - 16.0, label);
            c.text_centered(
                x + w / 2.0,
                y + h / 2.0 - size / 2.0,
                size,
                rgba(if sel || primary { 0xffffff } else { 0xc8c8d8 }, 1.0),
                label,
            );
        }
    }
}

/// A card of the menu, as the room's panels: deep enough that a busy background doesn't muddy
/// its text, with a hairline edge.
fn card(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32) {
    c.round_rect(
        [x, y],
        [w, h],
        8.0,
        rgba(PANEL_FILL, PANEL_ALPHA),
        PANEL_EDGE,
        1.0,
    );
}

/// A card's heading: quiet, so the accent is left for the screen's title, the selection and the
/// main button.
fn card_heading(c: &mut Canvas, x: f32, y: f32, text: &str) {
    c.text(x, y + 1.0, HEADER_SIZE, HEADER_INK, text);
}

/// A small button for what F5 does, its right edge at `right`; hands back its width.
fn refresh_chip(c: &mut Canvas, right: f32, y: f32) -> f32 {
    let (h, size) = (
        crate::mobile::pick(13.0, 20.0),
        crate::mobile::pick(6.5, 8.0),
    );
    let label = tr!("Refresh", "更新", "Обновить");
    let w = Canvas::text_width(size, label) + 12.0;
    let x = right - w;
    let hover = c.hovered(x, y, w, h);
    c.round_rect(
        [x, y],
        [w, h],
        4.0,
        [1.0, 1.0, 1.0, if hover { 0.1 } else { 0.04 }],
        [1.0, 1.0, 1.0, if hover { 0.3 } else { 0.14 }],
        1.0,
    );
    c.hit(x, y, w, h, Hit::Key(KeyCode::F5));
    c.text(
        x + 6.0,
        y + (h - size) / 2.0,
        size,
        rgba(if hover { 0xffffff } else { 0x9a9ab0 }, 1.0),
        label,
    );
    w
}

/// The empty list's Refresh button, with its key on a keycap, centred on `cx`: what F5 does.
fn refresh_button(c: &mut Canvas, cx: f32, y: f32, h: f32) {
    let size = crate::mobile::pick(7.5, 9.0);
    let key_size = (size * 0.85).round();
    let label = tr!("Refresh", "更新", "Обновить");
    let label_w = Canvas::text_width(size, label);
    let key_w = Canvas::text_width(key_size, "F5") + 8.0;
    let w = 12.0 + label_w + 7.0 + key_w + 5.0;
    let x = (cx - w / 2.0).round();
    let hover = c.hovered(x, y, w, h);
    c.round_rect(
        [x, y],
        [w, h],
        5.0,
        [1.0, 1.0, 1.0, if hover { 0.1 } else { 0.04 }],
        [1.0, 1.0, 1.0, if hover { 0.3 } else { 0.14 }],
        1.0,
    );
    c.hit(x, y, w, h, Hit::Key(KeyCode::F5));
    c.text(
        x + 12.0,
        y + (h - size) / 2.0,
        size,
        rgba(if hover { 0xffffff } else { 0xc8c8d8 }, 1.0),
        label,
    );
    let kx = x + 12.0 + label_w + 7.0;
    c.round_rect(
        [kx, y + 4.0],
        [key_w, h - 8.0],
        3.0,
        [1.0, 1.0, 1.0, 0.06],
        [1.0, 1.0, 1.0, 0.25],
        1.0,
    );
    c.text_centered(
        kx + key_w / 2.0,
        y + (h - key_size) / 2.0,
        key_size,
        rgba(0x9a9ab0, 1.0),
        "F5",
    );
}

/// A dark fade in from the bottom edge (and the top's, `top`), so the key hints and the
/// buttons there (and the header) stay readable over a bright background.
fn edge_scrims(c: &mut Canvas, top: bool) {
    const BANDS: usize = 12;
    const BAND_H: f32 = 6.0;
    let bottom = c.height;
    for k in 0..BANDS {
        let t = 1.0 - k as f32 / BANDS as f32;
        let ink = rgba(0x07080d, 0.5 * t * t);
        c.rect(0.0, bottom - (k + 1) as f32 * BAND_H, c.width, BAND_H, ink);
        if top {
            c.rect(0.0, k as f32 * BAND_H, c.width, BAND_H, ink);
        }
    }
}

/// Key hints centred along `y` as compact pairs, the key bright and what it does muted; smaller
/// when they don't fit in `room`.
fn key_hints(c: &mut Canvas, y: f32, room: f32, pairs: &[(&str, &str)]) {
    const GAP: &str = "  ·  ";
    let line = pairs
        .iter()
        .map(|(key, action)| format!("{key} {action}"))
        .collect::<Vec<_>>()
        .join(GAP);
    let size = Canvas::fit_size(8.0, 6.0, room, &line);
    let width = Canvas::text_width(size, &line);
    if width > room {
        c.text_centered(
            c.width / 2.0,
            y,
            size,
            rgba(0x6f6f86, 1.0),
            &Canvas::fit(size, room, &line),
        );
        return;
    }
    let mut x = c.width / 2.0 - width / 2.0;
    for (n, (key, action)) in pairs.iter().enumerate() {
        if n > 0 {
            x += c.text(x, y, size, rgba(0x55556a, 1.0), GAP);
        }
        x += c.text(x, y, size, rgba(0xc8c8d8, 1.0), key);
        x += c.text(x, y, size, rgba(0x6f6f86, 1.0), &format!(" {action}"));
    }
}

/// A small padlock (a locked lobby), `size` tall at (x, y).
fn padlock(c: &mut Canvas, x: f32, y: f32, size: f32, colour: u32) {
    let k = size / 10.0;
    c.ring(
        x + 4.5 * k,
        y + 4.0 * k,
        2.8 * k,
        rgba(colour, 1.0),
        1.4 * k,
    );
    c.round_rect(
        [x, y + 4.0 * k],
        [9.0 * k, 6.0 * k],
        1.5 * k,
        rgba(colour, 1.0),
        rgba(0, 0.0),
        0.0,
    );
}

/// The multiplayer menu. Logged out, the account's card (log in, or a form to make one, get a
/// lost password back...). Logged in, the server's lobbies on the left (a padlock on the ones
/// with a password, how full they are) and the account and a new lobby's settings on the
/// right; joining a locked lobby asks for its password first. The header says whether the
/// server answers; its address shows only under the pointer.
pub fn draw_menu(
    c: &mut Canvas,
    menu: &Menu,
    server: &str,
    status: &str,
    busy: bool,
    event: Option<crate::last_man::Featured>,
) {
    let w = c.width;
    let (state, light) = match &menu.online {
        Some(Ok(())) => (tr!("Online", "オンライン", "Онлайн"), 0x86E05A),
        Some(Err(_)) => (tr!("Offline", "オフライン", "Не в сети"), 0xE5484D),
        None => (
            tr!("Connecting...", "接続中...", "Подключение..."),
            0xFFD34D,
        ),
    };
    let [sx, sy, sw, sh] = crate::settings::tab_bar(c, 2, state);
    let dot = (sh * 0.3).max(2.0);
    c.circle(
        sx - dot - 4.0,
        sy + sh / 2.0 - 0.5,
        dot,
        rgba(light, 1.0),
        rgba(light, 1.0),
        0.0,
    );
    let status_hovered = c.hovered(
        sx - 2.0 * dot - 8.0,
        sy - 4.0,
        sw + 2.0 * dot + 12.0,
        sh + 8.0,
    );
    let rows = menu.rows();
    let cursor = menu.cursor.min(rows.len() - 1);
    let in_lobbies = menu.account.is_some() && menu.form == Form::Main;
    match (in_lobbies, &menu.joining) {
        (true, Some(room)) => draw_join_prompt(c, menu, room, &rows, cursor),
        (true, None) => draw_lobbies(c, menu, &rows, cursor, event),
        (false, _) => draw_account(
            c,
            menu,
            &rows,
            cursor,
            event.filter(|_| menu.form == Form::Main),
        ),
    }

    edge_scrims(c, false);
    let room = w - 48.0;
    let msg = if busy { "connecting..." } else { status };
    let size = Canvas::fit_size(9.0, 6.5, room, msg);
    c.text_centered(
        w / 2.0,
        crate::mobile::pick(440.0, 460.0) + (9.0 - size) / 2.0,
        size,
        rgba(0xFFD34D, 1.0),
        &Canvas::fit(size, room, msg),
    );
    let navigate = ("↑↓", tr!("Navigate", "移動", "Навигация"));
    let select = ("Enter", tr!("Select", "決定", "Выбрать"));
    let back = ("Esc", tr!("Back", "戻る", "Назад"));
    let hints = match (in_lobbies, menu.joining.is_some()) {
        (true, true) => vec![
            ("Enter", tr!("Join", "参加", "Войти")),
            ("Esc", tr!("Cancel", "キャンセル", "Отмена")),
        ],
        (true, false) => vec![
            navigate,
            select,
            ("F5", tr!("Refresh", "更新", "Обновить")),
            back,
        ],
        _ => vec![navigate, select, back],
    };
    key_hints(c, 462.0, room, &hints);

    if status_hovered {
        let address = server_label(server);
        let tw = Canvas::text_width(7.0, address);
        let (bw, bh) = (tw + 12.0, 15.0);
        let bx = (sx + sw - bw).max(4.0);
        let by = sy + sh + 6.0;
        c.round_rect(
            [bx, by],
            [bw, bh],
            4.0,
            rgba(PANEL_FILL, 0.96),
            [1.0, 1.0, 1.0, 0.14],
            1.0,
        );
        c.text(bx + 6.0, by + 4.0, 7.0, rgba(0xc8c8d8, 1.0), address);
    }
}

/// Logged out (or in one of the account's forms): its card, in the middle.
fn draw_account(
    c: &mut Canvas,
    menu: &Menu,
    rows: &[Row],
    cursor: usize,
    event: Option<crate::last_man::Featured>,
) {
    let w = c.width;
    let col = (w - 48.0).min(crate::mobile::pick(420.0, 640.0));
    let x = (w - col) / 2.0;
    let (mut top, bottom) = (crate::mobile::pick(52.0, 54.0), 432.0);
    if let Some(event) = event {
        crate::last_man::draw_featured(c, [x - 14.0, top, col + 28.0], event, None);
        top += crate::last_man::FEATURED_HEIGHT + 8.0;
    }
    let (rh, step) = (
        crate::mobile::pick(30.0, 46.0),
        crate::mobile::pick(38.0, 52.0),
    );
    // Drawn first to sit under the rows, sized to them once they're laid out below.
    let card_shape = c.shapes.len();
    card(c, x - 14.0, top, col + 28.0, bottom - top);
    let heading = menu.title().unwrap_or(tr!(
        "ONLINE ACCOUNT",
        "オンラインアカウント",
        "ОНЛАЙН-АККАУНТ"
    ));
    card_heading(c, x, top + 12.0, heading);
    let mut y = top + 32.0;
    let mut steps_end = 0.0f32;
    let steps = |c: &mut Canvas, y: f32| {
        for (k, line) in menu.steps().iter().enumerate() {
            let size = Canvas::fit_size(7.0, 6.0, col, line);
            c.text_centered(
                x + col / 2.0,
                y + 4.0 + crate::mobile::pick(14.0, 20.0) * k as f32,
                size,
                rgba(0x8a8aa0, 1.0),
                &Canvas::fit(size, col, line),
            );
        }
    };
    for (i, r) in rows.iter().enumerate() {
        let sel = i == cursor;
        let label = menu.field_label(*r).unwrap_or("");
        match *r {
            Row::User => {
                let hint = if menu.form == Form::Register {
                    online::NAME_RULES
                } else {
                    ""
                };
                menu_row(
                    c,
                    sel,
                    i,
                    x,
                    y,
                    col,
                    rh,
                    label,
                    RowLook::Field(
                        crate::text_input::Field::Account(0),
                        &menu.user,
                        hint,
                        false,
                    ),
                );
                y += step;
            }
            Row::Password => {
                let hint = if menu.form == Form::Main {
                    ""
                } else {
                    tr!("6 characters or more", "6文字以上", "от 6 символов")
                };
                menu_row(
                    c,
                    sel,
                    i,
                    x,
                    y,
                    col,
                    rh,
                    label,
                    RowLook::Field(
                        crate::text_input::Field::Account(1),
                        &menu.password,
                        hint,
                        true,
                    ),
                );
                y += step;
            }
            Row::Email => {
                let hint = if menu.form == Form::Register {
                    tr!("the code comes here", "コードの送り先", "сюда придёт код")
                } else {
                    tr!("your email", "あなたのメール", "твоя почта")
                };
                menu_row(
                    c,
                    sel,
                    i,
                    x,
                    y,
                    col,
                    rh,
                    label,
                    RowLook::Field(
                        crate::text_input::Field::Account(2),
                        &menu.email,
                        hint,
                        false,
                    ),
                );
                y += step;
            }
            Row::Code => {
                menu_row(
                    c,
                    sel,
                    i,
                    x,
                    y,
                    col,
                    rh,
                    label,
                    RowLook::Field(
                        crate::text_input::Field::Account(3),
                        &menu.code,
                        tr!("6 digits", "6桁", "6 цифр"),
                        false,
                    ),
                );
                y += step;
            }
            Row::LogIn => {
                menu_row(
                    c,
                    sel,
                    i,
                    x,
                    y,
                    col,
                    rh,
                    tr!("LOG IN", "ログイン", "ВОЙТИ"),
                    RowLook::Primary,
                );
                y += step;
            }
            // On the login form, the ways to its other forms, side by side.
            Row::Register if menu.form == Form::Main => {
                let half = (col - 8.0) / 2.0;
                half_row(
                    c,
                    sel,
                    i,
                    x,
                    y,
                    half,
                    tr!("CREATE ACCOUNT", "アカウント作成", "РЕГИСТРАЦИЯ"),
                );
                half_row(
                    c,
                    i + 1 == cursor,
                    i + 1,
                    x + half + 8.0,
                    y,
                    half,
                    tr!("FORGOT PASSWORD?", "パスワードを忘れた?", "ЗАБЫЛ ПАРОЛЬ?"),
                );
                y += crate::mobile::pick(34.0, 52.0);
                steps(c, y);
                steps_end = y + 4.0 + crate::mobile::pick(14.0, 20.0) + 8.0;
                y += crate::mobile::pick(34.0, 48.0);
            }
            Row::Forgot if menu.form == Form::Main => {}
            Row::Register => {
                let label = if menu.code_for == Some(CodeFor::Register) {
                    tr!("CREATE ACCOUNT", "アカウント作成", "СОЗДАТЬ АККАУНТ")
                } else {
                    tr!("SEND CODE", "コードを送信", "ОТПРАВИТЬ КОД")
                };
                menu_row(c, sel, i, x, y, col, rh, label, RowLook::Action);
                y += step;
            }
            Row::Forgot => {
                let label = if menu.code_for == Some(CodeFor::Reset) {
                    tr!("SET PASSWORD", "設定", "СОХРАНИТЬ")
                } else {
                    tr!("SEND CODE", "コードを送信", "ОТПРАВИТЬ КОД")
                };
                menu_row(c, sel, i, x, y, col, rh, label, RowLook::Action);
                y += step;
            }
            Row::LinkEmail => {
                let label = if menu.code_for == Some(CodeFor::Link) {
                    tr!("LINK", "登録", "ПРИВЯЗАТЬ")
                } else {
                    tr!("SEND CODE", "コードを送信", "ОТПРАВИТЬ КОД")
                };
                menu_row(c, sel, i, x, y, col, rh, label, RowLook::Action);
                y += step;
            }
            Row::Back => {
                menu_row(
                    c,
                    sel,
                    i,
                    x,
                    y,
                    col,
                    crate::mobile::pick(24.0, 42.0),
                    tr!("BACK", "戻る", "НАЗАД"),
                    RowLook::Action,
                );
                y += crate::mobile::pick(32.0, 46.0);
                steps(c, y);
                steps_end = y + 4.0 + crate::mobile::pick(14.0, 20.0) + 8.0;
            }
            _ => {}
        }
    }
    let h = (y.max(steps_end) + 14.0 - top).min(bottom - top);
    if let Some(sh) = c.shapes.get_mut(card_shape) {
        sh.center[1] = top + h / 2.0;
        sh.half[1] = h / 2.0;
    }
}

/// Logged in: the lobbies (left), the account and a new lobby (right).
fn draw_lobbies(
    c: &mut Canvas,
    menu: &Menu,
    rows: &[Row],
    cursor: usize,
    event: Option<crate::last_man::Featured>,
) {
    let w = c.width;
    let phone = crate::mobile::active();
    let (top, bottom) = if phone { (54.0, 454.0) } else { (52.0, 428.0) };
    let lx = crate::mobile::pick(24.0, 0.0);
    let lw = if phone {
        (w * 0.56).round()
    } else {
        ((w - 64.0) * 0.6).max(280.0)
    };
    let rx = lx + lw + crate::mobile::pick(16.0, 10.0);
    let rw = w - crate::mobile::pick(24.0, crate::social::TAB_ROOM) - rx;

    // The lobbies.
    card(c, lx, top, lw, bottom - top);
    card_heading(c, lx + 14.0, top + 12.0, tr!("LOBBIES", "ロビー", "ЛОББИ"));
    let count = menu.rooms.iter().filter(|room| !room.last_man).count();
    let chip = refresh_chip(c, lx + lw - 14.0, top + crate::mobile::pick(9.0, 6.0));
    c.text_right(
        lx + lw - 14.0 - chip - 8.0,
        top + 13.0,
        7.0,
        rgba(0x6f6f86, 1.0),
        &tr!("{count} open", "{count}件", "открыто: {count}"; [] [count]),
    );
    let lobby_rows: Vec<(usize, usize)> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            if let Row::Lobby(k) = r {
                Some((i, *k))
            } else {
                None
            }
        })
        .collect();
    let row_h = crate::mobile::pick(40.0, 62.0);
    let mut list_top = top + 32.0;
    if let Some(event) = event {
        let selection = rows
            .iter()
            .position(|&row| row == Row::LastMan)
            .map(|index| (index, index == cursor));
        crate::last_man::draw_featured(c, [lx + 8.0, list_top, lw - 16.0], event, selection);
        list_top += crate::last_man::FEATURED_HEIGHT + 8.0;
    }
    let shown = ((bottom - list_top - 6.0) / row_h).floor().max(1.0) as usize;
    let first = lobby_rows
        .iter()
        .position(|(i, _)| *i == cursor)
        .map(|p| p.saturating_sub(shown - 1))
        .unwrap_or(0);
    if lobby_rows.is_empty() {
        let (title, subtitle) = match &menu.online {
            Some(Err(e)) => (
                tr!(
                    "Can't reach the server",
                    "サーバーにつながりません",
                    "Сервер недоступен"
                ),
                e.clone(),
            ),
            _ => (
                tr!(
                    "No open lobbies",
                    "開いているロビーはありません",
                    "Открытых лобби нет"
                ),
                tr!(
                    "Create one on the right or press F5 to refresh",
                    "右で作るか、F5で更新",
                    "Создай лобби справа или обнови по F5"
                )
                .to_string(),
            ),
        };
        let (cx, room) = (lx + lw / 2.0, lw - 28.0);
        let button_h = crate::mobile::pick(18.0, 26.0);
        let (title_h, subtitle_y, button_y) = (10.0, 18.0, 39.0);
        let block = button_y + button_h;
        let y = ((list_top + bottom) / 2.0 - block / 2.0).round();
        let size = Canvas::fit_size(title_h, 7.0, room, title);
        c.text_centered(
            cx,
            y,
            size,
            rgba(0xe0e0ee, 1.0),
            &Canvas::fit(size, room, title),
        );
        let size = Canvas::fit_size(7.0, 6.0, room, &subtitle);
        c.text_centered(
            cx,
            y + subtitle_y,
            size,
            rgba(0x8a8aa0, 1.0),
            &Canvas::fit(size, room, &subtitle),
        );
        refresh_button(c, cx, y + button_y, button_h);
    }
    for (n, &(i, k)) in lobby_rows.iter().enumerate().skip(first).take(shown) {
        let Some(r) = menu.rooms.get(k) else { continue };
        let (x, y, rw_) = (lx + 8.0, list_top + (n - first) as f32 * row_h, lw - 16.0);
        let sel = i == cursor;
        let bg = if sel {
            0x34344a
        } else if c.hovered(x, y, rw_, row_h - 4.0) {
            0x262634
        } else {
            0x1d1d27
        };
        c.round_rect(
            [x, y],
            [rw_, row_h - 4.0],
            7.0,
            rgba(bg, 1.0),
            rgba(0x2a2a38, 1.0),
            1.0,
        );
        if sel {
            crate::style::selector(c, "multiplayer", [x - 3.0, y - 3.0, rw_ + 6.0, row_h + 2.0]);
        }
        c.hit(x, y, rw_, row_h - 4.0, Hit::MpRow(i));
        // Right: how full it is, and whether a match is on.
        let full = r.players >= r.slots;
        let players = format!("{}/{}", r.players, r.slots);
        c.text_right(
            x + rw_ - 12.0,
            y + crate::mobile::pick(7.0, 12.0),
            9.0,
            rgba(if full { 0xFF4B4B } else { 0xffffff }, 1.0),
            &players,
        );
        let (state, colour) = if r.in_match {
            (tr!("in a match", "対戦中", "идёт матч"), 0x438EAD)
        } else {
            (tr!("open", "待機中", "ждут"), 0x86E05A)
        };
        let info_y = y + crate::mobile::pick(21.0, 33.0);
        c.text_right(x + rw_ - 12.0, info_y, 7.0, rgba(colour, 1.0), state);
        let right = Canvas::text_width(9.0, &players).max(Canvas::text_width(7.0, state)) + 24.0;
        // Left: the padlock, the title, then the host, the mode and the map.
        let mut tx = x + 12.0;
        if r.locked {
            padlock(c, tx, y + crate::mobile::pick(6.0, 11.0), 10.0, 0xFFD34D);
            tx += 14.0;
        }
        c.text(
            tx,
            y + crate::mobile::pick(7.0, 12.0),
            9.0,
            rgba(0xffffff, 1.0),
            &Canvas::fit(9.0, x + rw_ - right - tx, &r.title),
        );
        let mut info = format!("{} {}", tr!("host", "ホスト", "хост"), r.host);
        if r.mapguessr {
            info.push_str("   MAPGUESSR");
        }
        if r.defense {
            info.push_str(tr!(
                "   DEFENSE co-op",
                "   ディフェンス協力",
                "   ОБОРОНА кооп"
            ));
        }
        if let Some(m) = &r.map {
            info.push_str("   ");
            info.push_str(m);
        }
        c.text(
            x + 12.0,
            info_y,
            6.5,
            rgba(0x8a8aa0, 1.0),
            &Canvas::fit(6.5, rw_ - right - 12.0, &info),
        );
    }
    if lobby_rows.len() > shown {
        let more = lobby_rows.len() - shown;
        c.text_centered(
            lx + lw / 2.0,
            bottom - 12.0,
            6.5,
            rgba(0x6f6f86, 1.0),
            &tr!("{more} more (Up/Down)", "あと{more}件 (上下)", "ещё {more} (вверх/вниз)"; [] [more]),
        );
    }

    // The account, logged in: one quiet row (the name, then what can be done with it), so the
    // new lobby under it stands out. Narrow, the actions go under the name.
    let pad = 14.0;
    let actions: Vec<(usize, &str)> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| match r {
            Row::LinkEmail => Some((i, tr!("Link an email", "メールを登録", "Привязать почту"))),
            Row::ChangePassword => Some((
                i,
                tr!("Change password", "パスワード変更", "Сменить пароль"),
            )),
            Row::LogOut => Some((i, tr!("Log out", "ログアウト", "Выйти"))),
            _ => None,
        })
        .collect();
    const GAP: &str = "  ·  ";
    let width = |size: f32, line: &[(usize, &str)]| {
        line.iter()
            .map(|(_, label)| Canvas::text_width(size, label))
            .sum::<f32>()
            + Canvas::text_width(size, GAP) * line.len().saturating_sub(1) as f32
    };
    let who = menu.account.as_deref().unwrap_or("");
    let (line_h, name_size) = (
        crate::mobile::pick(30.0, 42.0),
        crate::mobile::pick(8.0, 9.0),
    );
    let size = crate::mobile::pick(7.0, 8.5);
    let room = rw - 2.0 * pad;
    let name_min = Canvas::text_width(name_size, who).min(60.0);
    let one_line = name_min + 16.0 + width(size, &actions) <= room;
    let mut lines: Vec<Vec<(usize, &str)>> = Vec::new();
    for &action in &actions {
        match lines.last_mut() {
            Some(line)
                if one_line || width(size, &[line.as_slice(), &[action]].concat()) <= room =>
            {
                line.push(action)
            }
            _ => lines.push(vec![action]),
        }
    }
    let second = crate::mobile::pick(17.0, 28.0);
    let account_h = if one_line {
        line_h
    } else {
        line_h + second * lines.len() as f32
    };
    card(c, rx, top, rw, account_h);
    let name_y = top + (line_h - name_size) / 2.0;
    let name_room = if one_line {
        room - width(size, &actions) - 16.0
    } else {
        room
    };
    c.text(
        rx + pad,
        name_y,
        name_size,
        rgba(0xffffff, 1.0),
        &Canvas::fit(name_size, name_room, who),
    );
    let hit_h = crate::mobile::pick(16.0, 28.0);
    for (k, line) in lines.iter().enumerate() {
        let y = if one_line {
            top + (line_h - size) / 2.0
        } else {
            name_y + second * (k + 1) as f32
        };
        let mut ax = rx + rw - pad - width(size, line);
        for (n, &(i, label)) in line.iter().enumerate() {
            if n > 0 {
                ax += c.text(ax, y, size, rgba(0x55556a, 1.0), GAP);
            }
            let label_w = Canvas::text_width(size, label);
            let area = [ax - 4.0, y + size / 2.0 - hit_h / 2.0, label_w + 8.0, hit_h];
            let sel = i == cursor;
            if sel {
                crate::style::selector(
                    c,
                    "multiplayer",
                    [area[0] - 3.0, area[1] - 3.0, area[2] + 6.0, area[3] + 6.0],
                );
            }
            let hover = c.hovered(area[0], area[1], area[2], area[3]);
            c.hit(area[0], area[1], area[2], area[3], Hit::MpRow(i));
            let colour = if sel {
                0xffffff
            } else if hover {
                0xe0e0ee
            } else {
                0x8a8aa0
            };
            ax += c.text(ax, y, size, rgba(colour, 1.0), label);
        }
    }

    // A new lobby, its card as tall as what's in it.
    let (row_h, row_step, last_step) = (
        crate::mobile::pick(28.0, 42.0),
        crate::mobile::pick(34.0, 48.0),
        crate::mobile::pick(38.0, 50.0),
    );
    let (button_h, button_gap) = (crate::mobile::pick(32.0, 46.0), 7.0);
    let (note_gap, note_h) = (8.0, 7.0);
    let ny = top + account_h + 12.0;
    let settings_h = if menu.new_last_man {
        row_step
    } else {
        2.0 * row_step + last_step
    };
    let mut new_h = 32.0 + settings_h + button_gap + button_h + pad;
    if !phone {
        new_h += note_gap + note_h;
    }
    card(c, rx, ny, rw, new_h);
    card_heading(
        c,
        rx + pad,
        ny + 12.0,
        tr!("NEW LOBBY", "ロビーを作る", "НОВОЕ ЛОББИ"),
    );
    let (fx, fw) = (rx + pad, rw - 2.0 * pad);
    let mut y = ny + 32.0;
    for (i, r) in rows.iter().enumerate() {
        let sel = i == cursor;
        match *r {
            Row::NewMode => {
                let mode = if menu.new_last_man {
                    "The Last Man"
                } else if menu.new_guessr {
                    "Mapguessr"
                } else {
                    tr!("Match", "対戦", "Матч")
                };
                menu_row(
                    c,
                    sel,
                    i,
                    fx,
                    y,
                    fw,
                    row_h,
                    tr!("Mode", "モード", "Режим"),
                    RowLook::Stepper(mode),
                );
                y += row_step;
            }
            Row::NewPassword => {
                menu_row(
                    c,
                    sel,
                    i,
                    fx,
                    y,
                    fw,
                    row_h,
                    tr!("Password", "パスワード", "Пароль"),
                    RowLook::FieldRight(
                        crate::text_input::Field::Account(4),
                        &menu.new_password,
                        tr!("none: open to all", "なし: 誰でも", "нет: для всех"),
                        true,
                    ),
                );
                y += row_step;
            }
            Row::NewSlots => {
                let slots = menu.slots().to_string();
                menu_row(
                    c,
                    sel,
                    i,
                    fx,
                    y,
                    fw,
                    row_h,
                    tr!("Players", "人数", "Игроков"),
                    RowLook::Stepper(&slots),
                );
                y += last_step;
            }
            Row::HostOnline => {
                // Apart from the settings above it: the card's one way on.
                y += button_gap;
                menu_row(
                    c,
                    sel,
                    i,
                    fx,
                    y,
                    fw,
                    button_h,
                    if menu.new_last_man {
                        "OPEN EVENT LOBBY"
                    } else {
                        tr!("OPEN LOBBY", "ロビーを開く", "ОТКРЫТЬ ЛОББИ")
                    },
                    RowLook::Primary,
                );
                y += button_h + note_gap;
            }
            _ => {}
        }
    }
    let note = if menu.new_last_man {
        "Weekly live event · Saturday 15:00 UTC"
    } else if menu.new_guessr {
        tr!(
            "Mapguessr: guess the song from a few seconds of it.",
            "マップ当て: 数秒で曲を当てよう。",
            "Угадайка: узнай песню по паре секунд."
        )
    } else {
        tr!(
            "The host picks the maps; the rest can download them.",
            "曲はホストが選び、他の人はダウンロードできます。",
            "Карты выбирает хост, остальные могут их скачать."
        )
    };
    if !phone {
        let size = Canvas::fit_size(note_h, 6.0, fw, note);
        c.text_centered(
            rx + rw / 2.0,
            y,
            size,
            rgba(0x6f6f86, 1.0),
            &Canvas::fit(size, fw, note),
        );
    }
}

/// Joining a locked lobby: its password, over the darkened menu.
fn draw_join_prompt(
    c: &mut Canvas,
    menu: &Menu,
    room: &online::RoomInfo,
    rows: &[Row],
    cursor: usize,
) {
    let w = c.width;
    let cw = (w - 48.0).min(380.0);
    let (x, y) = ((w - cw) / 2.0, 120.0);
    card(c, x, y, cw, 176.0);
    padlock(c, x + 16.0, y + 13.0, 11.0, 0xFFD34D);
    c.text(
        x + 34.0,
        y + 14.0,
        9.0,
        rgba(accent(), 1.0),
        &Canvas::fit(9.0, cw - 50.0, &room.title),
    );
    let info = format!(
        "{} {}   {}/{}",
        tr!("host", "ホスト", "хост"),
        room.host,
        room.players,
        room.slots
    );
    c.text(
        x + 16.0,
        y + 32.0,
        7.0,
        rgba(0x8a8aa0, 1.0),
        &Canvas::fit(7.0, cw - 32.0, &info),
    );
    c.text(
        x + 16.0,
        y + 48.0,
        8.0,
        rgba(0xc8c8d8, 1.0),
        tr!(
            "This lobby needs a password.",
            "このロビーはパスワードが必要です。",
            "В это лобби нужен пароль."
        ),
    );
    let (fx, fw) = (x + 16.0, cw - 32.0);
    let half = (fw - 8.0) / 2.0;
    for (i, r) in rows.iter().enumerate() {
        let sel = i == cursor;
        match *r {
            Row::JoinPassword => {
                menu_row(
                    c,
                    sel,
                    i,
                    fx,
                    y + 66.0,
                    fw,
                    30.0,
                    tr!("Password", "パスワード", "Пароль"),
                    RowLook::Field(
                        crate::text_input::Field::Account(5),
                        &menu.join_password,
                        "",
                        true,
                    ),
                );
            }
            Row::JoinLocked => {
                half_row(c, sel, i, fx, y + 108.0, half, tr!("JOIN", "参加", "ВОЙТИ"))
            }
            Row::CancelJoin => half_row(
                c,
                sel,
                i,
                fx + half + 8.0,
                y + 108.0,
                half,
                tr!("CANCEL", "キャンセル", "ОТМЕНА"),
            ),
            _ => {}
        }
    }
}

/// An action row narrower than a column (two side by side), 24 tall.
fn half_row(c: &mut Canvas, sel: bool, i: usize, x: f32, y: f32, w: f32, label: &str) {
    let h = crate::mobile::pick(24.0, 42.0);
    let bg = if sel {
        0x34344a
    } else if c.hovered(x, y, w, h) {
        0x262634
    } else {
        0x1d1d27
    };
    c.round_rect([x, y], [w, h], 7.0, rgba(bg, 1.0), rgba(0x2a2a38, 1.0), 1.0);
    if sel {
        crate::style::selector(c, "multiplayer", [x - 3.0, y - 3.0, w + 6.0, h + 6.0]);
    }
    c.hit(x, y, w, h, Hit::MpRow(i));
    let size = Canvas::fit_size(11.0, 7.0, w - 12.0, label);
    c.text_centered(
        x + w / 2.0,
        y + h / 2.0 - size / 2.0,
        size,
        rgba(if sel { 0xffffff } else { 0xc8c8d8 }, 1.0),
        &Canvas::fit(size, w - 12.0, label),
    );
}

// ---------------------------------------------------------------------------------------------
// Lobby

/// Mods as small badges from `x` along `y`, each in its mod select column's colour (as on the
/// results screen); ones past `room` are counted in a last badge. Hands back their width.
pub(crate) fn mod_badges(c: &mut Canvas, x: f32, y: f32, mods: Mods, room: f32) -> f32 {
    const SIZE: f32 = 6.5;
    const H: f32 = 11.0;
    const GAP: f32 = 3.0;
    let colour = |m: mods::Mod| {
        mods::GROUPS
            .iter()
            .find(|g| g.2.contains(&m))
            .map_or(0xc8c8d8, |g| g.1)
    };
    let width = |label: &str| Canvas::text_width(SIZE, label) + 8.0;
    let mut badge = |at: f32, label: &str, col: u32| {
        let w = width(label);
        c.round_rect([at, y], [w, H], 3.0, rgba(col, 0.2), rgba(col, 0.9), 1.0);
        c.text_centered(
            at + w / 2.0,
            y + (H - SIZE) / 2.0,
            SIZE,
            rgba(col, 1.0),
            label,
        );
        w
    };
    let list: Vec<mods::Mod> = mods.iter().collect();
    let mut at = x;
    for (k, &m) in list.iter().enumerate() {
        let left = list.len() - k;
        let more = format!("+{left}");
        let need = width(m.acronym()) + if left > 1 { GAP + width(&more) } else { 0.0 };
        if at - x + need > room && k > 0 {
            at += badge(at, &more, 0x8a8aa0) + GAP;
            break;
        }
        at += badge(at, m.acronym(), colour(m)) + GAP;
    }
    (at - x - GAP).max(0.0)
}

/// `map_chosen`: "no map" only means something once the host has picked one.
fn status_text(p: &PlayerInfo, map_chosen: bool) -> (&'static str, u32) {
    match p.status {
        Status::Lobby if p.picking => ("picking a map", 0xFFD34D),
        Status::Lobby if p.spectator => ("spectator", 0x4fb4ff),
        Status::Loading => ("loading", 0x9a9ab0),
        Status::Playing => ("playing", 0x438EAD),
        Status::Finished => ("finished", 0x9a9ab0),
        Status::Lobby if map_chosen && !p.has_map => ("no map", 0xFF4B4B),
        Status::Lobby if p.ready => ("ready", READY_GREEN),
        Status::Lobby => ("not ready", 0x8a8aa0),
    }
}

/// The lobby. Left, the map the host picked (song select's look: title, artist, mapper, the
/// difficulty with its stars, length, BPM, OD and HP at the match rate) and the players (two
/// columns, up to 16; the host can hand the role over or take a player out). Right, the room's
/// settings (password, players, rate, Defense and its rules: the host's to change, a click or
/// a key each) and the chat. Under them, what can be done.
/// The lobby map's progress bar: how much is `done`, or a block going to and fro until that's known.
pub fn draw_fetch_bar(c: &mut Canvas, x: f32, y: f32, w: f32, done: Option<f32>) {
    c.round_rect(
        [x, y],
        [w, 5.0],
        2.5,
        rgba(0x15151d, 1.0),
        rgba(0x3a3a4e, 1.0),
        1.0,
    );
    let (from, len) = match done {
        Some(f) => (0.0, (w - 2.0) * f.clamp(0.0, 1.0)),
        None => ((w - 2.0) * 0.75 * crate::style::pulse(), (w - 2.0) * 0.25),
    };
    if len > 0.5 {
        c.round_rect(
            [x + 1.0 + from, y + 1.0],
            [len, 3.0],
            1.5,
            rgba(accent(), 1.0),
            rgba(0, 0.0),
            0.0,
        );
    }
}

/// The host picks every mod of the lobby's match (Defense, or the host took them for
/// everyone): the players' own don't play.
pub fn host_picks_mods(m: &MapInfo) -> bool {
    m.defense.is_some() || m.host_mods
}

/// The mods of ours the room is told we play with on `map`: our own, but none when the host
/// picks them all (Defense, or the host took them for everyone).
pub fn own_lobby_mods(mods: Mods, map: Option<&MapInfo>) -> Vec<String> {
    if map.is_some_and(host_picks_mods) {
        Vec::new()
    } else {
        mods.free().list()
    }
}

/// How long the host gets to start sending the map before the mirrors are tried.
pub const HOST_PATIENCE: std::time::Duration = std::time::Duration::from_secs(8);

/// What to do about the lobby's map.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fetch {
    Nothing,
    /// A download's already going for this map: it counts as tried.
    Tried(u64),
    AskHost(u64),
    Mirrors,
}

/// The next step in getting a lobby map we don't have by ourselves. `missing`: its hash, if it's
/// missing and someone else has it. `tried`: the map this was last done for: each is tried once, so
/// one that can't be had doesn't go round and round (D and M still ask again). `busy`: something's
/// on its way. `waiting`: how long the host's been asked for, with no answer yet.
pub fn next_fetch(
    missing: Option<u64>,
    tried: Option<u64>,
    busy: bool,
    waiting: Option<std::time::Duration>,
) -> Fetch {
    let Some(map) = missing else {
        return Fetch::Nothing;
    };
    if tried != Some(map) {
        return if busy {
            Fetch::Tried(map)
        } else {
            Fetch::AskHost(map)
        };
    }
    match waiting {
        Some(w) if w >= HOST_PATIENCE => Fetch::Mirrors,
        _ => Fetch::Nothing,
    }
}

/// The lobby chat's text size.
const CHAT_SIZE: f32 = 6.5;
/// How far a message's wrapped lines sit in from its first.
const CHAT_INDENT: f32 = 8.0;
/// The most lines one message takes in the lobby chat; past that it ends in "...".
const CHAT_MESSAGE_ROWS: usize = 4;

/// One line of the lobby chat as drawn.
#[derive(Debug, PartialEq)]
enum ChatRow {
    /// A message's first line: who said it (by index into the chat), then the start of it.
    First { from: usize, said: String },
    /// The rest of a message, wrapped.
    More(String),
}

/// The last `rows` lines of the lobby chat, oldest first, with long messages wrapped onto the
/// lines under them instead of cut short. `room` is the line's width; `name_w` how wide a name
/// is drawn. A message too long for `CHAT_MESSAGE_ROWS` lines ends in "...". When the oldest
/// message shown doesn't fit whole, its end shows.
fn chat_rows(
    chat: &[(String, String)],
    rows: usize,
    room: f32,
    name_w: impl Fn(&str) -> f32,
) -> Vec<ChatRow> {
    let mut out: Vec<ChatRow> = Vec::new();
    for (k, (from, text)) in chat.iter().enumerate().rev() {
        if out.len() >= rows {
            break;
        }
        let said = format!(
            ": {}",
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        let first_room = (room - name_w(from)).max(Canvas::char_width(CHAT_SIZE));
        let first = Canvas::wrap_words(CHAT_SIZE, first_room, &said)
            .into_iter()
            .next()
            .unwrap_or_default();
        let rest = said[first.len()..].trim_start();
        let mut more = if rest.is_empty() {
            Vec::new()
        } else {
            Canvas::wrap_words(CHAT_SIZE, room - CHAT_INDENT, rest)
        };
        if more.len() >= CHAT_MESSAGE_ROWS {
            // The last line kept takes what's cut off, so `fit` ends it in "...".
            let cut = more.split_off(CHAT_MESSAGE_ROWS - 2).join(" ");
            more.push(Canvas::fit(
                CHAT_SIZE,
                room - CHAT_INDENT,
                &format!("{cut} ..."),
            ));
        }
        let mut message = vec![ChatRow::First {
            from: k,
            said: first,
        }];
        message.extend(more.into_iter().map(ChatRow::More));
        for row in message.into_iter().rev() {
            if out.len() < rows {
                out.push(row);
            }
        }
    }
    out.reverse();
    out
}

fn host_button_width(label: &str) -> f32 {
    Canvas::text_width(6.5, label) + crate::mobile::pick(10.0, 16.0)
}

/// How much of a player's card the host's kick and host buttons take, with their gap.
fn host_buttons_width() -> f32 {
    host_button_width("kick") + host_button_width("host") + 12.0
}

/// The lobby map as we have it, for its picture and the live preview under it.
pub struct LobbyPreview<'a> {
    /// The difficulty we play (`playing` in the library).
    pub entry: &'a Entry,
    pub playing: usize,
    pub preview: &'a mut crate::preview::Preview,
    pub scroll_speed: f64,
    /// Freestyle: the set's difficulties we can pick, as (library index, name, stars below zero
    /// while not known).
    pub difficulties: Vec<(usize, String, f32)>,
    /// Freestyle: the name and numbers of the difficulty we picked, when not the host's.
    pub own: Option<(String, Option<Box<net::MapStats>>)>,
}

/// How much of the map's background the lobby's panels let through.
const PANEL_ALPHA: f32 = 0.87;
/// The lobby's panels: deep blue-black, a hairline round them.
const PANEL_FILL: u32 = 0x10121a;
const PANEL_EDGE: [f32; 4] = [1.0, 1.0, 1.0, 0.06];
/// The panels' headers: one calm label, the accent kept for what's picked and Start.
const HEADER_SIZE: f32 = 7.5;
const HEADER_INK: [f32; 4] = [1.0, 1.0, 1.0, 0.45];
/// The preview's lane in the lobby: a cool dark, the panels' own tone.
const LOBBY_LANE: u32 = 0x161a26;
/// Ready, as the players' cards and the Ready button show it.
const READY_GREEN: u32 = 0x86E05A;
/// Not ready yet: the Ready button's colour until it's pressed.
const NOT_READY_RED: u32 = 0xE5484D;

/// How tall the map's picture is across the top of its panel (not on a phone).
const BANNER_H: f32 = 74.0;

pub(crate) const EVENT_MAP_CARD_HEIGHT: f32 = 112.0;

pub(crate) enum MapCard {
    Lobby { have_map: bool },
    Event { notes: Option<u32> },
}

pub(crate) fn draw_map_card(
    c: &mut Canvas,
    s: &Session,
    [lx, top, lw, map_h]: [f32; 4],
    card: MapCard,
    m: Option<&net::MapInfo>,
    download: Option<&(String, Option<f32>)>,
    shown: Option<LobbyPreview>,
) {
    let phone = crate::mobile::active();
    let compact = matches!(card, MapCard::Event { .. });
    let (have_map, notes) = match card {
        MapCard::Event { notes } => (shown.is_some(), notes),
        MapCard::Lobby { have_map } => (have_map, None),
    };
    let can_preview = !compact && m.is_some() && have_map;
    let hover = can_preview && s.difficulty_menu.is_none() && c.hovered(lx, top, lw, map_h);
    c.round_rect(
        [lx, top],
        [lw, map_h],
        8.0,
        rgba(if hover { 0x171a25 } else { PANEL_FILL }, PANEL_ALPHA),
        PANEL_EDGE,
        1.0,
    );
    if can_preview {
        c.hit(lx, top, lw, map_h, Hit::Key(KeyCode::KeyP));
    }
    let (ix, iw) = (lx + 14.0, lw - 28.0);
    let picture = shown
        .as_ref()
        .filter(|_| !phone || compact)
        .and_then(|p| crate::preview::background_path(p.entry));
    if let Some(path) = &picture {
        let rect = [lx + 1.0, top + 1.0, lw - 2.0, BANNER_H + 24.0];
        c.picture_cover_round_top(path, rect, rect, [0.62, 0.62, 0.62, 1.0], 7.0, Some(0.45));
        // A curtain from the left, so the title and the difficulties read on a bright picture:
        // two sweeps over each other hold it near-black across the left half, then let the
        // picture through on the right.
        let deep = |a: f32| [0.03, 0.04, 0.07, a];
        let (at, size) = ([rect[0], rect[1]], [rect[2], rect[3]]);
        c.shade_eased_fade_down(at, size, 7.0, deep(0.78), deep(0.33), 0.45);
        c.shade_eased_fade_down(at, size, 7.0, deep(0.6), deep(0.0), 0.45);
    }
    // On a desktop the title sits on the bottom of the picture.
    let t0 = if phone || compact {
        top
    } else {
        top + BANNER_H - 50.0
    };
    match m {
        Some(m) => {
            let own = shown.as_ref().and_then(|p| p.own.as_ref());
            let choices = shown
                .as_ref()
                .map_or(&[][..], |p| p.difficulties.as_slice());
            let playing = shown.as_ref().map(|p| p.playing);
            let stats = match own {
                Some((_, st)) => st.as_deref(),
                None => m.stats.as_deref(),
            };
            let stars = stats.and_then(|st| (st.stars >= 0.0).then_some(st.stars));
            let pill = crate::style::star_pill(c, lx + lw - 14.0, top + 12.0, 9.0, stars);
            c.text(
                ix,
                t0 + 11.0,
                11.0,
                rgba(0xffffff, 1.0),
                &Canvas::fit(11.0, iw - pill - 10.0, &m.title),
            );
            c.text(
                ix,
                t0 + 28.0,
                8.0,
                rgba(0xc8c8d8, 1.0),
                &Canvas::fit(8.0, iw, &m.artist),
            );
            if m.freestyle && choices.len() > 1 {
                draw_difficulty_choices(
                    c,
                    [ix, t0 + 39.5, iw],
                    choices,
                    playing,
                    s.difficulty_menu.is_some(),
                );
            } else {
                let name = own.as_ref().map_or(m.version.as_str(), |(v, _)| v.as_str());
                let version = Canvas::fit(7.5, iw * 0.6, name);
                let vw = Canvas::text_width(7.5, &version) + 10.0;
                c.round_rect(
                    [ix, t0 + 39.5],
                    [vw, 13.5],
                    3.0,
                    rgba(accent(), 0.12),
                    rgba(accent(), 1.0),
                    1.0,
                );
                c.text(ix + 5.0, t0 + 42.5, 7.5, rgba(0xffffff, 1.0), &version);
                if let Some(st) = stats {
                    let by = tr!("by", "作", "от");
                    let bx = ix + vw + 8.0;
                    c.text(bx, t0 + 42.5, 7.5, rgba(0x8a8aa0, 1.0), by);
                    let cx = bx + Canvas::text_width(7.5, by) + 5.0;
                    c.text(
                        cx,
                        t0 + 42.5,
                        7.5,
                        rgba(0xffffff, 1.0),
                        &Canvas::fit(7.5, (ix + iw - cx).max(0.0), &st.creator),
                    );
                }
            }
            // At the match rate.
            let rate = m.rate.max(0.01) as f32;
            let [length, bpm, od, speed] = if compact {
                [tr!("LENGTH"), tr!("BPM"), tr!("OD"), tr!("RATE")]
            } else {
                ["LENGTH", "BPM", "OD", "RATE"]
            };
            let mut line: Vec<(&str, String)> = Vec::new();
            if let Some(st) = stats {
                if st.length_ms >= 0.0 {
                    let secs = (st.length_ms / rate / 1000.0).round() as u32;
                    line.push((length, format!("{}:{:02}", secs / 60, secs % 60)));
                }
                if st.bpm > 0.0 {
                    line.push((bpm, format!("{:.0}", st.bpm * rate)));
                }
                if !compact || st.od >= 0.0 {
                    line.push((
                        od,
                        format!("{:.1}", crate::beatmap::od_at_rate(st.od as f64, m.rate)),
                    ));
                }
                if !compact {
                    line.push(("HP", format!("{:.1}", st.hp)));
                }
            }
            if compact || (m.rate - 1.0).abs() > 1e-6 {
                line.push((speed, format!("{:.2}x", m.rate)));
            }
            if compact && let Some(notes) = notes {
                line.push((tr!("NOTES"), notes.to_string()));
            }
            let mut sx = ix;
            for (name, value) in &line {
                let nw = Canvas::text_width(6.5, name) + 4.0;
                let vw = Canvas::text_width(8.0, value);
                if sx + nw + vw > ix + iw {
                    break;
                }
                c.text(sx, t0 + 59.0, 6.5, rgba(0x8a8aa0, 1.0), name);
                c.text(sx + nw, t0 + 58.0, 8.0, rgba(0xffffff, 1.0), value);
                sx += nw + vw + 14.0;
            }
            // The match's mods and where it starts, after the numbers (who picks the mods is in
            // the room's settings).
            let played = Mods::from_list(&m.mods);
            if compact {
                if played.iter().next().is_some() {
                    mod_badges(c, ix, t0 + 73.0, played, iw);
                } else {
                    c.text(
                        ix,
                        t0 + 75.0,
                        6.5,
                        rgba(crate::style::ink::SECONDARY, 1.0),
                        tr!("No mods"),
                    );
                }
            } else if played.iter().next().is_some() && sx < ix + iw {
                sx += mod_badges(c, sx, t0 + 56.5, played, ix + iw - sx) + 10.0;
            }
            if !compact && let Some(t) = m.from {
                let (min, sec) = ((t / 1000.0) as u64 / 60, (t / 1000.0) as u64 % 60);
                let from = tr!("from {min}:{sec:02}", "{min}:{sec:02}から", "с {min}:{sec:02}"; [] [min, sec]);
                c.text(
                    sx,
                    t0 + 59.0,
                    6.5,
                    rgba(0x9a9ab0, 1.0),
                    &Canvas::fit(6.5, (ix + iw - sx).max(0.0), &from),
                );
            }
            // How it is for us: being fetched, about to change, missing, or there to preview.
            let (note, colour) = match (download, have_map) {
                (Some((d, _)), _) => (d.clone(), 0xFFD34D),
                (None, false) if s.last_man.is_some() => {
                    (tr!("Download map  (D)").into(), 0xFF4B4B)
                }
                (None, true) if s.last_man.is_some() => (String::new(), 0x6f6f86),
                _ if s.host_picking() && !s.is_host() => (
                    tr!(
                        "the host is picking another map...",
                        "ホストが別の曲を選んでいます...",
                        "хост выбирает другую карту..."
                    )
                    .to_string(),
                    0xFFD34D,
                ),
                (None, false) => (
                    tr!(
                        "not in your Songs folder - D: from the host   M: the mirrors",
                        "Songsにありません - D: ホストから   M: ミラーから",
                        "нет в папке Songs - D: от хоста   M: с зеркал"
                    )
                    .to_string(),
                    0xFF4B4B,
                ),
                (None, true) => (
                    tr!(
                        "click to preview (P)",
                        "クリックでプレビュー (P)",
                        "клик: превью (P)"
                    )
                    .to_string(),
                    0x6f6f86,
                ),
            };
            if phone || compact {
                c.text(
                    ix,
                    top + if compact { 91.0 } else { 87.0 },
                    7.0,
                    rgba(colour, 1.0),
                    &Canvas::fit(7.0, iw, &note),
                );
                if let Some((_, done)) = download {
                    draw_fetch_bar(c, ix, top + if compact { 103.0 } else { 95.0 }, iw, *done);
                }
            } else {
                // The timeline writes its time and peak under the graph: room is left for them.
                // Room between the numbers and the preview.
                let lane = [ix, t0 + 74.0, iw, 38.0];
                let graph = [ix, t0 + 116.0, iw, 14.0];
                let playing = match shown {
                    Some(p) if have_map && download.is_none() => p.preview.draw_embedded_preview(
                        c,
                        p.entry,
                        lane,
                        graph,
                        p.scroll_speed,
                        Some(LOBBY_LANE),
                    ),
                    _ => {
                        let r = crate::style::radius::SMALL;
                        crate::style::tile(c, lane, r, crate::style::Surface::Raised);
                        false
                    }
                };
                if !playing {
                    let ny = lane[1] + if download.is_some() { 12.0 } else { 17.5 };
                    c.text_centered(
                        ix + iw / 2.0,
                        ny,
                        7.0,
                        rgba(colour, 1.0),
                        &Canvas::fit(7.0, iw - 16.0, &note),
                    );
                    if let Some((_, done)) = download {
                        draw_fetch_bar(c, ix + 8.0, lane[1] + 26.0, iw - 16.0, *done);
                    }
                }
            }
        }
        None => {
            let t = if s.is_host() {
                if phone {
                    tr!(
                        "Tap Pick map to choose one",
                        "Pick mapで曲を選ぶ",
                        "Нажми Pick map, чтобы выбрать карту"
                    )
                } else {
                    tr!(
                        "Press M to pick a map",
                        "Mで曲を選ぶ",
                        "Нажми M, чтобы выбрать карту"
                    )
                }
            } else if s.host_picking() {
                tr!(
                    "The host is picking a map...",
                    "ホストが曲を選んでいます...",
                    "Хост выбирает карту..."
                )
            } else {
                tr!(
                    "Waiting for the host to pick a map",
                    "ホストの選曲待ち",
                    "Ждём, пока хост выберет карту"
                )
            };
            c.text_centered(
                lx + lw / 2.0,
                top + map_h / 2.0 - 5.0,
                10.0,
                rgba(0x8a8aa0, 1.0),
                t,
            );
        }
    }
}

/// `download`: what's happening with the lobby map while it's fetched, and how far along it is.
pub fn draw_lobby(
    c: &mut Canvas,
    s: &Session,
    have_map: bool,
    download: Option<(String, Option<f32>)>,
    shown: Option<LobbyPreview>,
) {
    let w = c.width;
    // The map's picture further back, darker still along the top and the bottom edges, so the
    // header and the buttons don't sit straight on it.
    let screen_h = c.height;
    c.rect(0.0, 0.0, w, screen_h, rgba(0x07080d, 0.3));
    edge_scrims(c, true);
    let right = format!("{}   ping {:.0} ms", s.label, s.client.rtt_ms);
    crate::settings::tab_bar(c, 2, &right);
    let phone = crate::mobile::active();
    let (top, bottom) = if phone { (54.0, 428.0) } else { (52.0, 418.0) };
    let lx = crate::mobile::pick(24.0, 0.0);
    let lw = if phone {
        (w * 0.56).round()
    } else {
        ((w - 64.0) * 0.6).max(300.0)
    };
    let rx = lx + lw + crate::mobile::pick(16.0, 10.0);
    // On a phone the friends' tab keeps its strip of the right edge.
    let rw = w - crate::mobile::pick(24.0, crate::social::TAB_ROOM) - rx;
    let host = s.is_host() && !s.in_match;

    // The map.
    let map_h = if phone { 102.0 } else { 184.0 };
    let (ix, iw) = (lx + 14.0, lw - 28.0);
    let difficulty_menu = s
        .difficulty_menu
        .zip(shown.as_ref())
        .filter(|(_, preview)| preview.difficulties.len() > 1)
        .map(|(menu, preview)| (menu, preview.difficulties.clone(), preview.playing));
    draw_map_card(
        c,
        s,
        [lx, top, lw, map_h],
        MapCard::Lobby { have_map },
        s.map.as_ref(),
        download.as_ref(),
        shown,
    );

    // The players, in two columns.
    let py = top + map_h + 8.0;
    let ph = bottom - py;
    c.round_rect(
        [lx, py],
        [lw, ph],
        8.0,
        rgba(PANEL_FILL, PANEL_ALPHA),
        PANEL_EDGE,
        1.0,
    );
    let (count, slots) = (s.players.len(), s.slots);
    c.text(
        ix,
        py + 11.0,
        HEADER_SIZE,
        HEADER_INK,
        &tr!("PLAYERS  {count}/{slots}", "プレイヤー  {count}/{slots}", "ИГРОКИ  {count}/{slots}"; [] [count, slots]),
    );
    let ready = s.players.iter().filter(|p| p.ready && p.has_map).count();
    if !phone && !s.in_match {
        let label = tr!("{ready} ready", "準備 {ready}", "готовы: {ready}"; [] [ready]);
        c.text_right(ix + iw, py + 11.5, 7.0, rgba(READY_GREEN, 1.0), &label);
    }
    let my_id = s.client.id;
    // A desktop fills rows across, a third column and lower rows once two don't hold them all.
    let cols: usize = if !phone && s.players.len() > 8 { 3 } else { 2 };
    let cell_w = (iw - 8.0 * (cols - 1) as f32) / cols as f32;
    let cell_h = if phone {
        46.0
    } else {
        let rows = s.players.len().div_ceil(cols).max(1) as f32;
        ((ph - 32.0) / rows - 4.0).clamp(24.0, 30.0)
    };
    let per_col = (((ph - 32.0) / (cell_h + 4.0)).floor() as usize).max(1);
    for (i, p) in s.players.iter().enumerate().take(per_col * cols) {
        let (col, row) = if phone {
            (i / per_col, i % per_col)
        } else {
            (i % cols, i / cols)
        };
        let (x, y) = (
            ix + col as f32 * (cell_w + 8.0),
            py + 28.0 + row as f32 * (cell_h + 4.0),
        );
        let me = Some(p.id) == my_id;
        // A surface of its own, no outline: the status strip tells the cards apart.
        let card_fill = rgba(0xffffff, if me { 0.08 } else { 0.04 });
        c.round_rect([x, y], [cell_w, cell_h], 6.0, card_fill, rgba(0, 0.0), 0.0);
        let (_, edge) = status_text(p, s.map.is_some());
        c.round_rect(
            [x + 2.0, y + 4.0],
            [2.5, cell_h - 8.0],
            1.25,
            rgba(edge, 1.0),
            rgba(0, 0.0),
            0.0,
        );
        // Right: the status. The host's buttons (hand the role over, take them out) take its
        // place on a phone, and on a desktop come up over the card's right end while it's
        // hovered, so the name and the difficulty keep the card's width.
        let line_end = x + cell_w - 11.0;
        let mut name_end = line_end;
        let host_buttons = host && !me;
        let show_buttons = host_buttons && (phone || c.hovered(x, y, cell_w, cell_h));
        if host_buttons && phone {
            name_end -= host_buttons_width();
        } else {
            let (st, colour) = status_text(p, s.map.is_some());
            // A phone has the height: the name keeps the row's width.
            let sy = y + crate::mobile::pick(5.0, 25.0);
            c.text_right(name_end, sy, 7.0, rgba(colour, 1.0), st);
            if !phone {
                name_end -= Canvas::text_width(7.0, st) + 8.0;
            }
        }
        // A desktop has the room for their picture.
        let nx = if phone {
            x + 8.0
        } else {
            let r = (cell_h / 2.0 - 4.0).min(10.0);
            c.avatar(&p.name, x + 12.0 + r, y + cell_h / 2.0, r, edge, 1.0);
            x + 18.0 + 2.0 * r
        };
        let ny = y + crate::mobile::pick(5.0, 6.0);
        let room = name_end - nx - 4.0;
        let white = rgba(0xffffff, 1.0);
        let nw = crate::social::styled_name(c, nx, ny, 8.0, &p.name, white, room);
        if p.host {
            let tag = tr!("HOST", "ホスト", "ХОСТ");
            let tw = Canvas::text_width(6.0, tag) + 8.0;
            let hx = nx + nw + 5.0;
            if hx + tw <= name_end - 4.0 {
                c.round_rect(
                    [hx, ny - 1.0],
                    [tw, 10.0],
                    3.0,
                    rgba(accent(), 0.2),
                    rgba(accent(), 1.0),
                    1.0,
                );
                c.text_centered(hx + tw / 2.0, ny + 1.0, 6.0, rgba(0xffffff, 1.0), tag);
            }
        }
        // Under the name: the difficulty they play in freestyle, then their mods. On a phone the
        // host's buttons take the status's place, so it goes first here.
        let (mut ux, uy) = (nx, y + crate::mobile::pick(18.0, 25.0));
        let line_end = if phone { name_end } else { line_end };
        if host_buttons && phone {
            let (st, colour) = status_text(p, s.map.is_some());
            c.text(ux, uy, 6.0, rgba(colour, 1.0), st);
            ux += Canvas::text_width(6.0, st) + 10.0;
        }
        if let Some(m) = s.map.as_ref().filter(|m| m.freestyle) {
            let name = p.difficulty.as_deref().unwrap_or(&m.version);
            // Cards cut short for a full room take it a size smaller to stay inside.
            let (size, dy) = if cell_h >= 29.0 {
                (7.0, -0.5)
            } else {
                (6.0, 0.0)
            };
            let name = Canvas::fit(size, (line_end - ux - 4.0).max(0.0), name);
            c.text(ux, uy + dy, size, rgba(0xc8c8d8, 1.0), &name);
            ux += Canvas::text_width(size, &name) + 8.0;
        }
        mod_badges(
            c,
            ux,
            uy - 2.5,
            Mods::from_list(&p.mods),
            (line_end - ux - 4.0).max(0.0),
        );
        if show_buttons {
            let mut bx = line_end;
            let bh = crate::mobile::pick(14.0, 34.0);
            if !phone {
                // Over the status and whatever runs under it.
                let cover = host_buttons_width() + 6.0;
                c.round_rect(
                    [x + cell_w - cover - 6.0, y + 1.0],
                    [cover + 5.0, cell_h - 2.0],
                    5.0,
                    rgba(0x1a1c25, 1.0),
                    rgba(0, 0.0),
                    0.0,
                );
            }
            for (label, hit) in [("kick", Hit::Kick(p.id)), ("host", Hit::GiveHost(p.id))] {
                let bw = host_button_width(label);
                bx -= bw;
                c.button(bx, y + (cell_h - bh) / 2.0, bw, bh, label, 6.5, hit, false);
                bx -= 6.0;
            }
        }
    }

    // The room's settings, the host's to click (their keys are in the hints).
    let defense = s.map.as_ref().and_then(|m| m.defense);
    struct Setting {
        label: String,
        value: String,
        key: KeyCode,
    }
    let mut settings: Vec<Setting> = Vec::new();
    let password = match &s.edit_password {
        Some(typed) => format!("{typed}_"),
        None if s.locked => tr!("set", "あり", "есть").to_string(),
        None => tr!("none: open to all", "なし: 誰でも", "нет: для всех").to_string(),
    };
    settings.push(Setting {
        label: tr!("Password", "パスワード", "Пароль").into(),
        value: password,
        key: KeyCode::KeyK,
    });
    settings.push(Setting {
        label: tr!("Players", "人数", "Игроков").into(),
        value: s.slots.to_string(),
        key: KeyCode::KeyL,
    });
    if let Some(m) = &s.map {
        settings.push(Setting {
            label: tr!("Match rate", "速度", "Скорость").into(),
            value: format!("{:.2}x", m.rate),
            key: KeyCode::BracketRight,
        });
    }
    let mode = if defense.is_some() {
        tr!("Defense co-op", "ディフェンス協力", "Оборона (кооп)")
    } else {
        tr!("Match", "対戦", "Матч")
    };
    settings.push(Setting {
        label: tr!("Mode", "モード", "Режим").into(),
        value: mode.into(),
        key: KeyCode::KeyC,
    });
    // Who picks the mods and the difficulty (in Defense always the host).
    if let Some(m) = s.map.as_ref().filter(|m| m.defense.is_none()) {
        let who = if m.host_mods {
            tr!("host's for all", "全員ホストの", "хоста у всех")
        } else {
            tr!("free", "フリー", "свободные")
        };
        settings.push(Setting {
            label: tr!("Mods", "MOD", "Моды").into(),
            value: who.into(),
            key: KeyCode::KeyF,
        });
        let who = if m.freestyle {
            tr!("each their own", "各自で選ぶ", "каждый свою")
        } else {
            tr!("host's for all", "全員ホストの", "хоста у всех")
        };
        settings.push(Setting {
            label: tr!("Difficulty", "難易度", "Сложность").into(),
            value: who.into(),
            key: KeyCode::KeyV,
        });
    }
    if let Some(d) = defense {
        let keys = [
            KeyCode::Digit1,
            KeyCode::Digit2,
            KeyCode::Digit3,
            KeyCode::Digit4,
            KeyCode::Digit5,
        ];
        for (o, key) in net::DefenseOption::ALL.into_iter().zip(keys) {
            settings.push(Setting {
                label: o.name().to_string(),
                value: o.value(&d),
                key,
            });
        }
    }
    // A row each: its key in a column of its own (not on a phone), its name, and what it's set
    // to on the right, bright where it's away from the usual.
    let row_h = crate::mobile::pick(18.0, 34.0);
    let room_h = 30.0 + settings.len() as f32 * row_h + 8.0;
    c.round_rect(
        [rx, top],
        [rw, room_h],
        8.0,
        rgba(PANEL_FILL, PANEL_ALPHA),
        PANEL_EDGE,
        1.0,
    );
    c.text(
        rx + 14.0,
        top + 11.0,
        HEADER_SIZE,
        HEADER_INK,
        tr!("ROOM", "ルーム", "КОМНАТА"),
    );
    if s.locked {
        padlock(c, rx + rw - 24.0, top + 9.0, 10.0, 0xFFD34D);
    }
    let key_name = |k: KeyCode| match k {
        KeyCode::KeyK => "K",
        KeyCode::KeyL => "L",
        KeyCode::KeyC => "C",
        KeyCode::KeyF => "F",
        KeyCode::KeyV => "V",
        KeyCode::BracketRight => "[ ]",
        KeyCode::Digit1 => "1",
        KeyCode::Digit2 => "2",
        KeyCode::Digit3 => "3",
        KeyCode::Digit4 => "4",
        _ => "5",
    };
    for (k, st) in settings.iter().enumerate() {
        let y = top + 28.0 + k as f32 * row_h;
        let (x, w2) = (rx + 8.0, rw - 16.0);
        let editing = st.key == KeyCode::KeyK && s.edit_password.is_some();
        let ty = y + (row_h - 2.0 - 7.5) / 2.0 - 1.0;
        if host {
            if c.hovered(x, y, w2, row_h - 2.0) || editing {
                c.round_rect(
                    [x, y],
                    [w2, row_h - 2.0],
                    5.0,
                    rgba(0xffffff, 0.06),
                    rgba(0, 0.0),
                    0.0,
                );
            }
            c.hit(x, y, w2, row_h - 2.0, Hit::Key(st.key));
            if !phone {
                c.text(
                    x + 6.0,
                    ty + 1.0,
                    6.0,
                    rgba(0x55556a, 1.0),
                    key_name(st.key),
                );
            }
        }
        let tx = x + crate::mobile::pick(30.0, 6.0);
        c.text(tx, ty, 7.5, [1.0, 1.0, 1.0, 0.55], &st.label);
        let label_w = Canvas::text_width(7.5, &st.label);
        if editing {
            c.input(
                crate::text_input::Field::LobbyPassword,
                [
                    tx + label_w + 10.0,
                    ty,
                    (w2 - 46.0 - label_w).max(12.0),
                    9.5,
                ],
                7.5,
                s.edit_password.as_deref().unwrap_or(""),
                "",
                rgba(0xFFD34D, 1.0),
                true,
                true,
            );
        } else {
            // Bright, but for an open room's empty password.
            let open = st.key == KeyCode::KeyK && !s.locked;
            let ink = [1.0, 1.0, 1.0, if open { 0.55 } else { 0.9 }];
            c.text_right(
                x + w2 - 6.0,
                ty,
                7.5,
                ink,
                &Canvas::fit(7.5, w2 - 46.0 - label_w, &st.value),
            );
        }
    }

    let cy = top + room_h + 8.0;
    draw_room_chat(c, s, [rx, cy, rw, bottom - cy]);

    // What can be done, under it all.
    let ready = s.players.iter().filter(|p| p.ready && p.has_map).count();
    let me_ready = s.me().is_some_and(|p| p.ready);
    let me_spectator = s.me().is_some_and(|p| p.spectator);
    let ready_label = if me_ready {
        "Unready  (Space)"
    } else {
        "Ready  (Space)"
    };
    let spectate_label = if me_spectator {
        "Play instead  (S)"
    } else {
        "Spectate  (S)"
    };
    let start_label = format!("Start  (Enter, {ready} ready)");
    if phone {
        if s.in_match {
            c.text_centered(
                w / 2.0,
                426.0,
                8.0,
                rgba(0x9a9ab0, 1.0),
                &Canvas::fit(
                    8.0,
                    w - 48.0,
                    "A match is in progress; you'll join the next one.",
                ),
            );
            let me_playing = s.me().is_some_and(|p| p.status != Status::Lobby);
            if !me_playing && have_map {
                c.button_row(
                    440.0,
                    &[
                        ("Spectate  (S)", Hit::Key(KeyCode::KeyS), true),
                        ("Leave  (Esc)", Hit::Key(KeyCode::Escape), false),
                    ],
                );
            }
        } else if s.is_host() {
            c.button_row(
                440.0,
                &[
                    ("Pick map  (M)", Hit::Key(KeyCode::KeyM), false),
                    ("Preview / start point  (P)", Hit::Key(KeyCode::KeyP), false),
                    (
                        if me_spectator {
                            spectate_label
                        } else {
                            ready_label
                        },
                        Hit::Key(if me_spectator {
                            KeyCode::KeyS
                        } else {
                            KeyCode::Space
                        }),
                        false,
                    ),
                    (&start_label, Hit::Key(KeyCode::Enter), true),
                    ("Leave  (Esc)", Hit::Key(KeyCode::Escape), false),
                ],
            );
            let hint = if s.chat_input.is_some() {
                "type a message   Enter send   Esc cancel"
            } else if s.edit_password.is_some() {
                "type the new password   Enter save (empty: none)   Esc cancel"
            } else {
                "T chat   S spectate   [ ] rate   F host mods   C defense (1-5 its rules)   K password   L players   F1 mods   Tab songs"
            };
            c.text_centered(
                w / 2.0,
                466.0,
                7.0,
                rgba(0x6f6f86, 1.0),
                &Canvas::fit_hints(7.0, w - 48.0, hint),
            );
        } else {
            let missing = s.map.is_some() && !have_map;
            if missing {
                let busy = download.is_some();
                let label = if busy {
                    "Downloading..."
                } else {
                    "Get it from the host  (D)"
                };
                c.button_row(
                    440.0,
                    &[
                        (label, Hit::Key(KeyCode::KeyD), true),
                        (
                            if busy { "..." } else { "From the mirrors  (M)" },
                            Hit::Key(KeyCode::KeyM),
                            false,
                        ),
                        ("Leave  (Esc)", Hit::Key(KeyCode::Escape), false),
                    ],
                );
            } else {
                let mut buttons = vec![("Preview  (P)", Hit::Key(KeyCode::KeyP), false)];
                if !me_spectator {
                    // Everyone picks their own mods (the speed is the host's), unless the host
                    // picks them all: then the mod select shows the host's.
                    buttons.push(("Mods  (F1)", Hit::Key(KeyCode::F1), false));
                    buttons.push((ready_label, Hit::Key(KeyCode::Space), true));
                }
                buttons.push((spectate_label, Hit::Key(KeyCode::KeyS), me_spectator));
                buttons.push(("Leave  (Esc)", Hit::Key(KeyCode::Escape), false));
                c.button_row(440.0, &buttons);
                if me_spectator {
                    c.text_centered(
                        w / 2.0,
                        466.0,
                        7.0,
                        rgba(0x4fb4ff, 1.0),
                        "you'll watch the next match from its start",
                    );
                }
            }
        }
    } else {
        action_lane(c, s, have_map, download.is_some(), lx + lw);
    }
    if let Some(r) = s.results.as_ref().filter(|_| phone) {
        let finished: Vec<(&PlayerInfo, &Final)> = r
            .iter()
            .filter_map(|p| p.result.as_ref().map(|f| (p, f)))
            .collect();
        if let Some(top_score) = finished.iter().map(|(_, f)| f.score).max() {
            let winners: Vec<&str> = finished
                .iter()
                .filter(|(_, f)| f.score == top_score)
                .map(|(p, _)| p.name.as_str())
                .collect();
            let acc = finished
                .iter()
                .find(|(_, f)| f.score == top_score)
                .map(|(_, f)| f.accuracy * 100.0)
                .unwrap_or(0.0);
            let text = if winners.len() > 1 {
                format!(
                    "Last match: tie between {} at {top_score:08}",
                    winners.join(" & ")
                )
            } else {
                format!(
                    "Last match winner: {} with {top_score:08} ({acc:.2}%)",
                    winners[0]
                )
            };
            // Freestyle is won on accuracy.
            let best_accuracy = finished
                .iter()
                .filter(|_| s.map.as_ref().is_some_and(|m| m.freestyle))
                .max_by(|a, b| a.1.accuracy.total_cmp(&b.1.accuracy));
            let text = best_accuracy.map_or(text, |(p, f)| {
                format!(
                    "Last match winner: {} with {:.2}% (freestyle)",
                    p.name,
                    f.accuracy * 100.0
                )
            });
            let size = Canvas::fit_size(8.0, 6.5, w - 48.0, &text);
            c.text_centered(
                w / 2.0,
                424.0 + (8.0 - size) / 2.0,
                size,
                rgba(0xFFD34D, 1.0),
                &Canvas::fit(size, w - 48.0, &text),
            );
        }
    }
    if let Some((menu, choices, playing)) = difficulty_menu {
        let t0 = if phone { top } else { top + BANNER_H - 50.0 };
        draw_difficulty_menu(
            c,
            [ix, t0 + 39.5, iw],
            bottom,
            phone,
            &choices,
            Some(playing),
            menu,
        );
    }
}

pub(crate) fn draw_room_chat(c: &mut Canvas, s: &Session, [rx, cy, rw, ch]: [f32; 4]) {
    let phone = crate::mobile::active();
    if ch > crate::mobile::pick(44.0, 70.0) {
        c.round_rect(
            [rx, cy],
            [rw, ch],
            8.0,
            rgba(PANEL_FILL, PANEL_ALPHA),
            PANEL_EDGE,
            1.0,
        );
        c.text(
            rx + 14.0,
            cy + 11.0,
            HEADER_SIZE,
            HEADER_INK,
            tr!("CHAT", "チャット", "ЧАТ"),
        );
        // The line to write on, along the bottom of the box.
        let (ix, iw, ih) = (rx + 8.0, rw - 16.0, crate::mobile::pick(16.0, 36.0));
        let text_y = (ih - 7.0) / 2.0;
        let iy = cy + ch - ih - 6.0;
        let focused = s.chat_input.is_some();
        let hover = c.hovered(ix, iy, iw, ih);
        let edge = if focused {
            rgba(crate::render::accent(), 1.0)
        } else if hover {
            rgba(0x6a6a88, 1.0)
        } else {
            [1.0, 1.0, 1.0, 0.08]
        };
        c.round_rect([ix, iy], [iw, ih], 4.0, [1.0, 1.0, 1.0, 0.05], edge, 1.0);
        match &s.chat_input {
            Some(typed) => {
                c.input(
                    crate::text_input::Field::LobbyChat,
                    [ix + 8.0, iy + text_y, iw - 16.0, 9.0],
                    7.0,
                    typed,
                    "",
                    rgba(0xffffff, 1.0),
                    false,
                    true,
                );
            }
            None if phone => {
                let tap = tr!("Tap to write", "タップで書く", "Написать");
                c.text(ix + 8.0, iy + text_y, 7.0, rgba(0x6f6f86, 1.0), tap);
            }
            None => {
                let kw = keycap(c, ix + 6.0, iy + ih / 2.0, "T", false);
                c.text(
                    ix + 12.0 + kw,
                    iy + text_y,
                    7.0,
                    rgba(0x6f6f86, 1.0),
                    tr!(
                        "Write a message...",
                        "メッセージを書く...",
                        "Написать сообщение..."
                    ),
                );
            }
        }
        c.hit(ix, iy, iw, ih, Hit::LobbyChat);
        let line_h = crate::mobile::pick(11.0, 18.0);
        let lines = ((ch - 30.0 - ih - 6.0) / line_h).max(0.0) as usize;
        let (x0, room, colour) = (rx + 14.0, rw - 28.0, rgba(0xdedeea, 1.0));
        if s.chat.is_empty() && lines > 0 {
            c.text_centered(
                rx + rw / 2.0,
                cy + 26.0 + (lines as f32 * line_h) / 2.0 - 4.0,
                7.0,
                rgba(0x55556a, 1.0),
                tr!(
                    "no messages yet",
                    "まだメッセージはありません",
                    "сообщений пока нет"
                ),
            );
        }
        let rows = chat_rows(&s.chat, lines, room, |name| {
            crate::social::styled_name_width(name, CHAT_SIZE).min(room * 0.6)
        });
        for (k, row) in rows.iter().enumerate() {
            let ly = cy + 26.0 + k as f32 * line_h;
            match row {
                // The name as chat shows it everywhere (tags and shimmer), then what they said.
                ChatRow::First { from, said } => {
                    let from = &s.chat[*from].0;
                    let name = rgba(0x8fc8ff, 1.0);
                    let nw =
                        crate::social::styled_name(c, x0, ly, CHAT_SIZE, from, name, room * 0.6);
                    c.text(x0 + nw, ly, CHAT_SIZE, colour, said);
                }
                ChatRow::More(said) => {
                    c.text(x0 + CHAT_INDENT, ly, CHAT_SIZE, colour, said);
                }
            }
        }
    }
}

/// A small chevron centred on (`x`, `y`), `r` from its tip to its arms: pointing down, or up.
fn menu_chevron(c: &mut Canvas, x: f32, y: f32, r: f32, down: bool, color: [f32; 4]) {
    let dy = if down { -r * 0.25 } else { r * 0.25 };
    for side in [-1.0_f32, 1.0] {
        let angle = side * if down { -0.785 } else { 0.785 };
        c.shapes.push(crate::render::Shape {
            center: [x + side * r * 0.5, y + dy],
            half: [r * 0.72, 0.6],
            fill: color,
            border: color,
            params: [0.6, 0.0, 0.0, 0.0],
            angle,
        });
    }
}

/// Freestyle: the set's difficulties as chips along `[x, y, w]` (the one we play lit). When they
/// don't all fit, the active difficulty stays visible and a `+N` button opens the full scrollable
/// list.
fn draw_difficulty_choices(
    c: &mut Canvas,
    [x, y, w]: [f32; 3],
    choices: &[(usize, String, f32)],
    playing: Option<usize>,
    menu_open: bool,
) {
    const SIZE: f32 = 7.5;
    const H: f32 = 13.5;
    const GAP: f32 = 4.0;
    const PAD_X: f32 = 10.0;
    let max_text = (w * 0.45).min((w - PAD_X).max(0.0));
    let fit_chip = |name: &str, cap: f32| {
        let label = Canvas::fit(SIZE, cap.max(0.0), name);
        let cw = Canvas::text_width(SIZE, &label) + PAD_X;
        (label, cw)
    };
    let all: Vec<(usize, String, f32)> = choices
        .iter()
        .map(|(i, name, _)| {
            let (label, cw) = fit_chip(name, max_text);
            (*i, label, cw)
        })
        .collect();
    let total_w: f32 =
        all.iter().map(|(_, _, cw)| *cw).sum::<f32>() + GAP * all.len().saturating_sub(1) as f32;

    let draw_chip = |c: &mut Canvas, cx: f32, i: usize, label: &str, cw: f32| {
        let on = playing == Some(i);
        let hover = !menu_open && c.hovered(cx, y, cw, H);
        let fill = if on {
            rgba(accent(), 0.25)
        } else if hover {
            rgba(0xffffff, 0.08)
        } else {
            rgba(0, 0.0)
        };
        let edge = rgba(if on { accent() } else { 0x4a4a5e }, 1.0);
        c.round_rect([cx, y], [cw, H], 3.0, fill, edge, 1.0);
        let ink = if on || hover { 0xffffff } else { 0xc8c8d8 };
        c.text(cx + 5.0, y + 3.0, SIZE, rgba(ink, 1.0), label);
        c.hit(cx, y, cw, H, Hit::LobbyDifficulty(i));
    };

    if total_w <= w {
        let mut cx = x;
        for (i, label, cw) in &all {
            draw_chip(c, cx, *i, label, *cw);
            cx += *cw + GAP;
        }
        return;
    }

    let btn_layout = |hidden: usize| -> (String, f32) {
        let label = if hidden > 0 {
            format!("+{hidden}")
        } else {
            "All".into()
        };
        let bw = (Canvas::text_width(SIZE, &label) + 18.0).min(w);
        (label, bw)
    };
    let (_, max_bw) = btn_layout(choices.len());
    let avail = (w - max_bw - GAP).max(0.0);

    let mut shown: Vec<(usize, String, f32)> = Vec::new();
    let mut used = 0.0_f32;
    for (i, label, cw) in &all {
        let step = if shown.is_empty() { *cw } else { GAP + *cw };
        if used + step > avail {
            break;
        }
        used += step;
        shown.push((*i, label.clone(), *cw));
    }

    // Keep the currently selected difficulty visible on the row even when it sits past the cutoff.
    if let Some(p) = playing
        && !shown.iter().any(|(i, _, _)| *i == p)
        && let Some((_, name, _)) = choices.iter().find(|(i, _, _)| *i == p)
        && avail >= PAD_X + 6.0
    {
        shown.clear();
        let cap = max_text.min((avail - PAD_X).max(0.0));
        let (label, cw) = fit_chip(name, cap);
        used = cw;
        shown.push((p, label, cw));
        for (i, label, cw) in &all {
            if *i == p {
                continue;
            }
            if used + GAP + *cw > avail {
                break;
            }
            used += GAP + *cw;
            shown.push((*i, label.clone(), *cw));
        }
    } else if shown.is_empty()
        && let Some((i, name, _)) = choices.first()
        && avail >= PAD_X + 6.0
    {
        let (label, cw) = fit_chip(name, (avail - PAD_X).max(0.0));
        shown.push((*i, label, cw));
    }

    // Guard against proportional digit widths making the final `+N` slightly wider than `max_bw`.
    while shown.len() > 1 {
        let hidden = choices.len().saturating_sub(shown.len());
        let (_, bw) = btn_layout(hidden);
        let used_w = shown.iter().map(|(_, _, cw)| *cw).sum::<f32>()
            + GAP * shown.len().saturating_sub(1) as f32;
        if used_w + GAP + bw <= w {
            break;
        }
        shown.pop();
    }
    if let [(id, label, cw)] = shown.as_mut_slice() {
        let hidden = choices.len().saturating_sub(1);
        let (_, bw) = btn_layout(hidden);
        let max_cw = (w - GAP - bw).max(0.0);
        if *cw > max_cw {
            let name = choices
                .iter()
                .find(|(i, _, _)| *i == *id)
                .map_or("", |(_, n, _)| n.as_str());
            let (fit, fit_w) = fit_chip(name, (max_cw - PAD_X).max(0.0));
            *label = fit;
            *cw = fit_w.min(max_cw);
        }
    }

    let mut cx = x;
    for (i, label, cw) in &shown {
        draw_chip(c, cx, *i, label, *cw);
        cx += *cw + GAP;
    }

    let hidden = choices.len().saturating_sub(shown.len());
    let (btn_label, bw) = btn_layout(hidden);
    let hover = c.hovered(cx, y, bw, H);
    let fill = if menu_open {
        rgba(accent(), 0.25)
    } else if hover {
        rgba(crate::style::tone::CONTROL_HOVER, 1.0)
    } else {
        rgba(crate::style::tone::CONTROL, 0.95)
    };
    let edge = if menu_open {
        rgba(accent(), 1.0)
    } else if hover {
        rgba(crate::style::tone::EDGE_HOVER, 1.0)
    } else {
        rgba(crate::style::tone::EDGE, 1.0)
    };
    let ink = if menu_open || hover {
        crate::style::ink::PRIMARY
    } else {
        crate::style::ink::SECONDARY
    };
    c.round_rect([cx, y], [bw, H], 3.0, fill, edge, crate::style::tone::LINE);
    c.text(cx + 5.0, y + 3.0, SIZE, rgba(ink, 1.0), &btn_label);
    menu_chevron(
        c,
        cx + bw - 7.0,
        y + H / 2.0,
        2.5,
        !menu_open,
        rgba(ink, 1.0),
    );
    c.hit(cx, y, bw, H, Hit::LobbyDifficultyMenu);
}

/// Freestyle: scrollable popover listing every difficulty in the set with its star rating.
fn draw_difficulty_menu(
    c: &mut Canvas,
    [ix, row_y, iw]: [f32; 3],
    bottom: f32,
    phone: bool,
    choices: &[(usize, String, f32)],
    playing: Option<usize>,
    menu: DifficultyMenu,
) {
    use crate::style::{self, ink, radius, text, tone};

    const HEADER_H: f32 = 18.0;
    const PAD: f32 = 4.0;
    let row_h = if phone { 22.0 } else { 20.0 };
    let visible = difficulty_menu_visible_rows(phone);
    let shown_rows = choices.len().min(visible);
    let scrollable = choices.len() > visible;
    let max_scroll = choices.len().saturating_sub(visible);
    let scroll = menu.scroll.min(max_scroll);

    let w = c.width;
    let screen_h = c.height;
    let pop_w = iw.clamp(200.0, 440.0).min((w - 16.0).max(120.0));
    let pop_h = HEADER_H + PAD * 2.0 + shown_rows as f32 * row_h;
    let pop_x = ix.clamp(8.0, (w - 8.0 - pop_w).max(8.0));
    let pop_y = (row_y + 13.5 + 4.0).min((bottom - pop_h).max(8.0));

    // A click outside the popover closes it.
    c.hit(0.0, 0.0, w, screen_h, Hit::LobbyDifficultyMenuClose);
    c.round_rect(
        [pop_x, pop_y],
        [pop_w, pop_h],
        radius::PANEL,
        rgba(tone::PANEL, tone::OVERLAY_ALPHA),
        rgba(tone::EDGE, 1.0),
        tone::LINE,
    );
    // Swallow clicks on the popover chrome so they don't fall through to the dismiss hit.
    c.hit(pop_x, pop_y, pop_w, pop_h, Hit::Overlay);

    let title = format!("DIFFICULTIES ({})", choices.len());
    c.text(
        pop_x + 8.0,
        pop_y + (HEADER_H - text::CAPTION) / 2.0,
        text::CAPTION,
        rgba(ink::CAPTION, 1.0),
        &title,
    );

    if scrollable {
        let btn_w = 16.0;
        let btn_h = 12.0;
        let btn_y = pop_y + (HEADER_H - btn_h) / 2.0;
        let down_x = pop_x + pop_w - 6.0 - btn_w;
        let up_x = down_x - 3.0 - btn_w;
        for (bx, enabled, down, delta) in [
            (up_x, scroll > 0, false, -3),
            (down_x, scroll < max_scroll, true, 3),
        ] {
            let hover = enabled && c.hovered(bx, btn_y, btn_w, btn_h);
            let fill = if hover {
                rgba(tone::CONTROL_HOVER, 1.0)
            } else {
                rgba(tone::CONTROL, if enabled { 0.95 } else { 0.45 })
            };
            let edge = rgba(if hover { tone::EDGE_HOVER } else { tone::EDGE }, 1.0);
            c.round_rect([bx, btn_y], [btn_w, btn_h], 3.0, fill, edge, tone::LINE);
            let col = if enabled {
                rgba(if hover { ink::PRIMARY } else { ink::SECONDARY }, 1.0)
            } else {
                rgba(ink::CAPTION, 0.5)
            };
            menu_chevron(c, bx + btn_w / 2.0, btn_y + btn_h / 2.0, 2.5, down, col);
            if enabled {
                c.hit(bx, btn_y, btn_w, btn_h, Hit::LobbyDifficultyScroll(delta));
            }
        }
        let range = format!("{}-{}", scroll + 1, scroll + shown_rows);
        let rw = Canvas::text_width(text::CAPTION, &range);
        c.text(
            up_x - 6.0 - rw,
            pop_y + (HEADER_H - text::CAPTION) / 2.0,
            text::CAPTION,
            rgba(ink::CAPTION, 1.0),
            &range,
        );
    }

    style::rule(c, pop_x + 1.0, pop_y + HEADER_H, pop_w - 2.0);

    let bar_w = if scrollable { 8.0 } else { 0.0 };
    let list_x = pop_x + PAD;
    let list_y = pop_y + HEADER_H + PAD;
    let list_w = pop_w - PAD * 2.0 - bar_w;
    let list_h = shown_rows as f32 * row_h;

    let list_start = c.shapes.len();
    for row_idx in 0..shown_rows {
        let idx = scroll + row_idx;
        let (lib_idx, name, stars) = &choices[idx];
        let ry = list_y + row_idx as f32 * row_h;
        let selected = playing == Some(*lib_idx);
        let focused = menu.cursor == idx;
        let hover = c.hovered(list_x, ry, list_w, row_h);
        if selected {
            c.round_rect(
                [list_x, ry + 1.0],
                [list_w, row_h - 2.0],
                radius::SMALL,
                rgba(accent(), 0.24),
                rgba(accent(), 0.9),
                tone::LINE,
            );
        } else if hover || focused {
            c.round_rect(
                [list_x, ry + 1.0],
                [list_w, row_h - 2.0],
                radius::SMALL,
                rgba(tone::CONTROL_HOVER, 1.0),
                rgba(tone::EDGE_HOVER, 1.0),
                tone::LINE,
            );
        }
        let star_opt = (*stars >= 0.0).then_some(*stars);
        let star_w = style::star_pill(
            c,
            list_x + list_w - 6.0,
            ry + (row_h - 7.0) / 2.0,
            7.0,
            star_opt,
        );
        let name_max_w = (list_w - star_w - 18.0).max(0.0);
        let label = Canvas::fit(text::BODY, name_max_w, name);
        let fg = if selected || hover || focused {
            ink::PRIMARY
        } else {
            ink::SECONDARY
        };
        c.text(
            list_x + 7.0,
            ry + (row_h - text::BODY) / 2.0,
            text::BODY,
            rgba(fg, 1.0),
            &label,
        );
        c.hit(list_x, ry, list_w, row_h, Hit::LobbyDifficulty(*lib_idx));
    }
    c.clip_since(list_start, list_x, list_y, list_w, list_h);

    if scrollable {
        let track_x = pop_x + pop_w - PAD - 4.0;
        let thumb_h = (list_h * (visible as f32 / choices.len() as f32))
            .max(14.0)
            .min(list_h);
        let thumb_y = list_y + (scroll as f32 / max_scroll.max(1) as f32) * (list_h - thumb_h);
        c.round_rect(
            [track_x, list_y],
            [3.0, list_h],
            1.5,
            rgba(0xffffff, 0.08),
            rgba(0, 0.0),
            0.0,
        );
        c.round_rect(
            [track_x, thumb_y],
            [3.0, thumb_h],
            1.5,
            rgba(ink::SECONDARY, 0.55),
            rgba(0, 0.0),
            0.0,
        );
    }
}

/// Under the lobby, as song select's lane: Leave and the other actions as icon blocks from the
/// left (those that don't fit are left to their keys), our own mods, and the main action (Ready,
/// red until we're ready and green after, or the host's Start) as the lane's end. The keys go on
/// a line under it.
/// `column_end`: where the players' column ends; the buttons left of the main one keep within it.
fn action_lane(c: &mut Canvas, s: &Session, have_map: bool, downloading: bool, column_end: f32) {
    use crate::style::{self, Icon};
    let w = c.width;
    let (y, h) = (424.0, 30.0);
    let me_ready = s.me().is_some_and(|p| p.ready);
    let me_spectator = s.me().is_some_and(|p| p.spectator);
    let ready_word = if me_ready {
        tr!("Unready", "準備解除", "Не готов")
    } else {
        tr!("Ready", "準備OK", "Готов")
    };
    let spectate_word = if me_spectator {
        tr!("Play instead", "プレイする", "Играть")
    } else {
        tr!("Spectate", "観戦", "Смотреть")
    };
    let mods_word = tr!("Mods", "Mod", "Моды");
    // (icon, label, its key, hit, lit)
    type Block<'a> = (Option<&'static Icon>, &'a str, &'static str, Hit, bool);
    type MainAction<'a> = (String, &'a str, Hit, Option<&'static Icon>, Option<u32>);
    let mut blocks: Vec<Block> = vec![(
        Some(&style::BACK),
        tr!("Leave", "退出", "Выйти"),
        "Esc",
        Hit::Key(KeyCode::Escape),
        false,
    )];
    // The main action: its label, key, hit, icon, and its colour when not the accent's.
    let mut main: Option<MainAction> = None;
    let ready_colour = Some(if me_ready { READY_GREEN } else { NOT_READY_RED });
    // A line under the buttons only for what they don't say themselves.
    let mut note: Option<&str> = None;
    if s.in_match {
        let me_playing = s.me().is_some_and(|p| p.status != Status::Lobby);
        if !me_playing && have_map {
            main = Some((
                spectate_word.into(),
                "S",
                Hit::Key(KeyCode::KeyS),
                None,
                None,
            ));
        }
        note = Some("A match is in progress; you'll join the next one.");
    } else if s.is_host() {
        blocks.push((
            Some(&style::SEARCH),
            tr!("Map", "曲を選ぶ", "Карта"),
            "M",
            Hit::Key(KeyCode::KeyM),
            false,
        ));
        blocks.push((
            Some(&style::PLAY),
            tr!("Preview", "プレビュー", "Превью"),
            "P",
            Hit::Key(KeyCode::KeyP),
            false,
        ));
        if !me_spectator {
            blocks.push((
                Some(&style::SLIDERS),
                mods_word,
                "F1",
                Hit::Key(KeyCode::F1),
                false,
            ));
            blocks.push((
                None,
                ready_word,
                "Space",
                Hit::Key(KeyCode::Space),
                me_ready,
            ));
        }
        blocks.push((
            None,
            spectate_word,
            "S",
            Hit::Key(KeyCode::KeyS),
            me_spectator,
        ));
        main = Some((
            tr!("Start", "開始", "Старт").into(),
            "Enter",
            Hit::Key(KeyCode::Enter),
            Some(&style::PLAY),
            None,
        ));
    } else if s.map.is_some() && !have_map {
        let host_word = if downloading {
            tr!("Downloading...", "ダウンロード中...", "Скачивается...")
        } else {
            tr!("From the host", "ホストから", "От хоста")
        };
        blocks.push((
            Some(&style::FOLDER),
            host_word,
            "D",
            Hit::Key(KeyCode::KeyD),
            true,
        ));
        if !downloading {
            blocks.push((
                Some(&style::SEARCH),
                tr!("From the mirrors", "ミラーから", "С зеркал"),
                "M",
                Hit::Key(KeyCode::KeyM),
                false,
            ));
        }
    } else {
        blocks.push((
            Some(&style::PLAY),
            tr!("Preview", "プレビュー", "Превью"),
            "P",
            Hit::Key(KeyCode::KeyP),
            false,
        ));
        if !me_spectator {
            // Everyone picks their own mods (the speed is the host's), unless the host picks
            // them all: then the mod select shows the host's.
            blocks.push((
                Some(&style::SLIDERS),
                mods_word,
                "F1",
                Hit::Key(KeyCode::F1),
                false,
            ));
            main = Some((
                ready_word.into(),
                "Space",
                Hit::Key(KeyCode::Space),
                None,
                ready_colour,
            ));
        }
        blocks.push((
            None,
            spectate_word,
            "S",
            Hit::Key(KeyCode::KeyS),
            me_spectator,
        ));
        if me_spectator {
            note = Some("you'll watch the next match from its start");
        }
    }
    if s.chat_input.is_some() {
        note = Some("type a message   Enter send   Esc cancel");
    } else if s.edit_password.is_some() {
        note = Some("type the new password   Enter save (empty: none)   Esc cancel");
    }
    let (left, right) = (24.0, w - 24.0);
    let main_x = if main.is_some() {
        right - (w * 0.16).clamp(120.0, 200.0)
    } else {
        right
    };
    // The biggest labels that keep the row within the players' column (other languages run
    // longer), down to a floor; past that it loses buttons from the right.
    let end = column_end.min(main_x - 8.0);
    let fits = |size: f32, icons: bool| {
        let row: f32 = blocks
            .iter()
            .map(|(icon, label, key, ..)| {
                let icon = icon.filter(|_| icons);
                action_button_width(icon, label, key, size) + ACTION_GAP
            })
            .sum();
        left + row - ACTION_GAP <= end
    };
    // A little smaller first, then without the icons, then as small as it goes.
    let sizes = |from: f32, to: f32| {
        let steps = ((from - to) / 0.25).round() as usize;
        (0..=steps).map(move |k| from - k as f32 * 0.25)
    };
    let (size, icons) = sizes(ACTION_SIZE, 7.0)
        .map(|size| (size, true))
        .chain(sizes(ACTION_SIZE, ACTION_MIN_SIZE).map(|size| (size, false)))
        .find(|&(size, icons)| fits(size, icons))
        .unwrap_or((ACTION_MIN_SIZE, false));
    let mut x = left;
    for (icon, label, key, hit, lit) in blocks {
        let icon = icon.filter(|_| icons);
        if x + action_button_width(icon, label, key, size) > end {
            break;
        }
        x += action_button(c, [x, y, h], icon, label, key, size, lit, hit, None) + ACTION_GAP;
    }
    if let Some(me) = s.me().filter(|p| !p.spectator && !p.mods.is_empty()) {
        mod_badges(
            c,
            x + 4.0,
            y + h / 2.0 - 5.5,
            Mods::from_list(&me.mods),
            (end - x - 4.0).max(0.0),
        );
    }
    if let Some((label, key, hit, icon, colour)) = main {
        let fill = colour.unwrap_or_else(accent);
        let main_w = right - main_x;
        action_button(
            c,
            [main_x, y, h],
            icon,
            &label,
            key,
            ACTION_SIZE,
            false,
            hit,
            Some((fill, main_w)),
        );
    }
    if let Some(note) = note {
        c.text_centered(
            w / 2.0,
            462.0,
            7.0,
            rgba(0x8a8aa0, 1.0),
            &Canvas::fit(7.0, w - 48.0, note),
        );
    }
}

const ACTION_SIZE: f32 = 8.0;
const ACTION_MIN_SIZE: f32 = 6.5;
const ACTION_ICON: f32 = 10.0;
const ACTION_PAD: f32 = 7.0;
const ACTION_GAP: f32 = 5.0;
const KEYCAP_SIZE: f32 = 5.5;

fn keycap_width(key: &str) -> f32 {
    Canvas::text_width(KEYCAP_SIZE, key) + 6.0
}

/// A key's small cap, its left edge at `x`, its middle at `mid`: outlined and muted on a
/// plain surface, a dark see-through pill on a solid colour (`on_colour`), whatever the
/// colour is. Returns its width.
fn keycap(c: &mut Canvas, x: f32, mid: f32, key: &str, on_colour: bool) -> f32 {
    let kw = keycap_width(key);
    let (fill, edge, ink) = if on_colour {
        ([0.0, 0.0, 0.0, 0.22], rgba(0, 0.0), [1.0, 1.0, 1.0, 0.85])
    } else {
        (rgba(0, 0.0), rgba(0x4a4a5e, 1.0), rgba(0x8a8aa0, 1.0))
    };
    let line = if on_colour { 0.0 } else { 1.0 };
    c.round_rect([x, mid - 5.5], [kw, 11.0], 3.0, fill, edge, line);
    c.text(
        x + 3.0,
        mid - KEYCAP_SIZE / 2.0 - 0.5,
        KEYCAP_SIZE,
        ink,
        key,
    );
    kw
}

/// How wide `action_button` makes a button of its own size, its label `size` big.
fn action_button_width(
    icon: Option<&'static crate::style::Icon>,
    label: &str,
    key: &str,
    size: f32,
) -> f32 {
    let icon_w = if icon.is_some() {
        ACTION_ICON + 4.0
    } else {
        0.0
    };
    2.0 * ACTION_PAD + icon_w + Canvas::text_width(size, label) + 5.0 + keycap_width(key)
}

/// A lobby action: its icon, its label, then its key in a small cap. `fill`: a solid colour of
/// its own and the width to take (the main action); else the block buttons' tones and as wide
/// as it needs. Returns its width.
#[allow(clippy::too_many_arguments)]
fn action_button(
    c: &mut Canvas,
    [x, y, h]: [f32; 3],
    icon: Option<&'static crate::style::Icon>,
    label: &str,
    key: &str,
    size: f32,
    lit: bool,
    hit: Hit,
    fill: Option<(u32, f32)>,
) -> f32 {
    use crate::style;
    let own = action_button_width(icon, label, key, size);
    let w = fill.map_or(own, |(_, w)| w);
    let hover = c.hovered(x, y, w, h);
    let (bg, edge) = match fill {
        Some((col, _)) => {
            let col = if hover {
                crate::menu::tint(col, 0xffffff, 0.12)
            } else {
                col
            };
            (rgba(col, 1.0), rgba(col, 1.0))
        }
        None => {
            let (bg, edge) = style::block_tones(hover, lit);
            (rgba(bg, 1.0), rgba(edge, 1.0))
        }
    };
    c.round_rect(
        [x, y],
        [w, h],
        style::radius::CONTROL,
        bg,
        edge,
        style::tone::LINE,
    );
    let solid = fill.is_some();
    let ink = if solid || hover || lit {
        0xffffff
    } else {
        0xe8e8f2
    };
    // The main action's content sits in its middle.
    let mut cx = x + if solid { (w - own) / 2.0 } else { 0.0 } + ACTION_PAD;
    let mid = y + h / 2.0;
    if let Some(icon) = icon {
        style::icon(
            c,
            icon,
            [cx + ACTION_ICON / 2.0, mid],
            ACTION_ICON,
            ink,
            1.0,
        );
        cx += ACTION_ICON + 4.0;
    }
    c.text(cx, mid - size / 2.0, size, rgba(ink, 1.0), label);
    cx += Canvas::text_width(size, label) + 5.0;
    keycap(c, cx, mid, key, solid);
    c.hit(x, y, w, h, hit);
    w
}

// ---------------------------------------------------------------------------------------------
// In match

/// Waiting for everyone to load, then the countdown to the shared start time.
pub fn draw_waiting(
    c: &mut Canvas,
    s: &Session,
    start: Option<Instant>,
    loaded: bool,
    now: Instant,
) {
    let w = c.width;
    if let Some(m) = &s.map {
        c.text_centered(
            w / 2.0,
            120.0,
            11.0,
            rgba(0x9a9ab0, 1.0),
            &Canvas::fit(11.0, w - 48.0, &m.label()),
        );
    }
    let big = match start {
        Some(at) if at > now => format!("{}", (at - now).as_secs_f64().ceil() as u32),
        Some(_) => "GO".into(),
        None if loaded => "waiting for players...".into(),
        None => "loading...".into(),
    };
    let size = if start.is_some() { 48.0 } else { 16.0 };
    c.text_centered(w / 2.0, 180.0, size, rgba(0xffffff, 1.0), &big);
    if s.last_man.is_some() {
        return;
    }
    for (i, p) in s
        .players
        .iter()
        .filter(|p| p.status != Status::Lobby)
        .enumerate()
        .take(10)
    {
        let (st, color) = status_text(p, true);
        c.text_centered(
            w / 2.0,
            270.0 + i as f32 * 16.0,
            9.0,
            rgba(color, 1.0),
            &Canvas::fit(9.0, w - 48.0, &format!("{}  -  {st}", p.name)),
        );
    }
}

/// Live standings drawn over the playfield.
/// During the intro: how many players have asked to skip it (it's skipped once all of them
/// have, in The Last Man once more than half), or that Space asks.
pub fn draw_skip_votes(c: &mut Canvas, s: &Session) {
    let text = match (s.skip_asked, s.skip_votes) {
        (_, Some((votes, of))) if s.last_man.is_some() => {
            tr!("SKIP {votes}/{of}  more than half skips it"; votes, of)
        }
        (false, None) if s.last_man.is_some() => {
            tr!("Space: vote to skip (more than half must)").to_string()
        }
        (_, Some((votes, of))) => tr!(
            "SKIP {votes}/{of}  waiting for everyone",
            "スキップ {votes}/{of}  全員待ち",
            "ПРОПУСК {votes}/{of}  ждём всех"; [] [votes, of]),
        (true, None) => tr!("SKIP asked", "スキップ要求済み", "ПРОПУСК запрошен").to_string(),
        (false, None) => tr!(
            "Space: ask to skip (everyone must)",
            "Space: スキップ (全員必要)",
            "Space: попросить пропуск (нужны все)"
        )
        .to_string(),
    };
    let (w, y) = (c.width, 392.0);
    let tw = Canvas::text_width(8.0, &text) + 20.0;
    c.round_rect(
        [w / 2.0 - tw / 2.0, y - 5.0],
        [tw, 18.0],
        6.0,
        rgba(0x000000, 0.55),
        rgba(accent(), 0.8),
        1.0,
    );
    c.text_centered(w / 2.0, y, 8.0, rgba(0xffffff, 1.0), &text);
}

/// Defense's column headings over `team_row`'s columns: notes held off, let through, accuracy,
/// turns taken over, shop buys.
fn team_columns() -> String {
    format!(
        "{:<12} {:>5} {:>4} {:>6} {:>4} {:>4}",
        tr!("NAME", "名前", "ИМЯ"),
        tr!("HIT", "命中", "БИТО"),
        tr!("MISS", "ミス", "МИМО"),
        tr!("ACC", "精度", "ТОЧН"),
        tr!("TAGS", "交代", "ХОДЫ"),
        tr!("BUYS", "購入", "КУПЛ"),
    )
}

/// One player's row of Defense's board: what they did for the team, not a score.
fn team_row(name: &str, hit: u32, miss: u32, accuracy: f64, contrib: (u32, u32)) -> String {
    let name: String = name.chars().take(12).collect();
    format!(
        "{:<12} {:>5} {:>4} {:>5.1}% {:>4} {:>4}",
        name,
        hit,
        miss,
        accuracy * 100.0,
        contrib.1,
        contrib.0
    )
}

/// Defense's board in a match (Tab): the team's lives, gold and shield, then each player's part
/// in it. Everything is shared, so there are no scores to race.
fn draw_team_board(c: &mut Canvas, s: &Session, defense: net::Defense, my_live: &Live) {
    let team = s.team.unwrap_or(net::TeamState {
        lives: defense.lives,
        max: defense.lives,
        ..net::TeamState::default()
    });
    let my_id = s.client.id;
    let mut lines: Vec<(String, u32)> = Vec::new();
    let (lives, max, gold, shield) = (team.lives, team.max, team.gold, team.shield);
    lines.push((
        tr!(
            "TEAM  lives {lives}/{max}   gold {gold}   shield {shield}",
            "チーム  ライフ {lives}/{max}   ゴールド {gold}   シールド {shield}",
            "КОМАНДА  жизни {lives}/{max}   золото {gold}   щит {shield}"; [] [lives, max, gold, shield]),
        0xFFD34D,
    ));
    lines.push((team_columns(), 0x6f6f86));
    let mut players: Vec<&PlayerInfo> = s
        .players
        .iter()
        .filter(|p| p.status != Status::Lobby && !p.spectator)
        .collect();
    players.sort_by_key(|p| p.id);
    for p in players {
        let me = Some(p.id) == my_id;
        // Our own row uses local numbers so it never lags behind the playfield.
        let live = if me { my_live } else { &p.live };
        let color = if me {
            0xFFD34D
        } else if p.result.as_ref().is_some_and(|r| r.quit) {
            0x6f6f86
        } else {
            0xc8c8d8
        };
        let contrib = s.contrib.get(&p.id).copied().unwrap_or_default();
        lines.push((
            team_row(
                &p.name,
                live.great + live.ok,
                live.miss,
                live.accuracy,
                contrib,
            ),
            color,
        ));
    }
    let (x, y0, h) = (18.0, 282.0, 16.0);
    let lines: Vec<(String, u32)> = lines.into_iter().take(10).collect();
    let bw = lines
        .iter()
        .map(|(l, _)| Canvas::text_width(8.0, l) + 12.0)
        .fold(300.0, f32::max);
    c.round_rect(
        [x - 6.0, y0 - 6.0],
        [bw, lines.len() as f32 * h + 10.0],
        6.0,
        rgba(0x000000, 0.45),
        rgba(0, 0.0),
        0.0,
    );
    for (i, (line, color)) in lines.iter().enumerate() {
        c.text(x, y0 + i as f32 * h, 8.0, rgba(*color, 1.0), line);
    }
}

pub fn draw_scoreboard(c: &mut Canvas, s: &Session, my_live: &Live) {
    if let Some(d) = s.map.as_ref().and_then(|m| m.defense) {
        return draw_team_board(c, s, d, my_live);
    }
    let y0 = 282.0;
    let my_id = s.client.id;
    let mut rows: Vec<(String, Live, bool, bool)> = s
        .players
        .iter()
        .filter(|p| p.status != Status::Lobby)
        .map(|p| {
            let me = Some(p.id) == my_id;
            // Our own row uses local numbers so it never lags behind the playfield.
            let live = if me { my_live.clone() } else { p.live.clone() };
            (
                p.name.clone(),
                live,
                me,
                p.result.as_ref().is_some_and(|r| r.quit),
            )
        })
        .collect();
    if s.map.as_ref().is_some_and(|m| m.freestyle) {
        rows.sort_by(|a, b| b.1.accuracy.total_cmp(&a.1.accuracy));
    } else {
        rows.sort_by_key(|row| std::cmp::Reverse(row.1.score));
    }
    let x = 18.0;
    let h = 16.0;
    let lines: Vec<(String, u32)> = rows
        .iter()
        .enumerate()
        .take(8)
        .map(|(i, (name, live, me, quit))| {
            let color = if *me {
                0xFFD34D
            } else if *quit {
                0x6f6f86
            } else {
                0xc8c8d8
            };
            let name: String = name.chars().take(12).collect();
            (
                format!(
                    "{}. {:<12} {:08} {:6.2}% {:>4}x",
                    i + 1,
                    name,
                    live.score,
                    live.accuracy * 100.0,
                    live.combo
                ),
                color,
            )
        })
        .collect();
    // As wide as its longest line (wider when text comes out bigger).
    let bw = lines
        .iter()
        .map(|(l, _)| Canvas::text_width(8.0, l) + 12.0)
        .fold(300.0, f32::max);
    c.round_rect(
        [x - 6.0, y0 - 6.0],
        [bw, lines.len() as f32 * h + 10.0],
        6.0,
        rgba(0x000000, 0.45),
        rgba(0, 0.0),
        0.0,
    );
    for (i, (line, color)) in lines.iter().enumerate() {
        c.text(x, y0 + i as f32 * h, 8.0, rgba(*color, 1.0), line);
    }
}
/// How a room's map is named in the Discord status: "artist - title [version]".
pub(crate) fn map_label(m: &MapInfo) -> String {
    format!("{} - {} [{}]", m.artist, m.title, m.version)
}

pub fn draw_results(c: &mut Canvas, s: &Session) {
    let w = c.width;
    let final_results = s.results.as_ref();
    let mut rows: Vec<PlayerInfo> = match final_results {
        Some(r) => r.clone(),
        None => s
            .players
            .iter()
            .filter(|p| p.status != Status::Lobby)
            .cloned()
            .collect(),
    };
    let defense = s.map.as_ref().and_then(|m| m.defense);
    let freestyle = s.map.as_ref().is_some_and(|m| m.freestyle);
    let (title, title_col) = match (final_results, defense) {
        (Some(_), Some(d)) => defense_verdict(d, s.team, &rows),
        (Some(_), None) if freestyle => (
            "MATCH RESULTS - FREESTYLE, BY ACCURACY".to_string(),
            0xffffff,
        ),
        (Some(_), None) => ("MATCH RESULTS".to_string(), 0xffffff),
        (None, _) => (
            "waiting for other players to finish...".to_string(),
            0xffffff,
        ),
    };
    c.text_centered(w / 2.0, 50.0, 14.0, rgba(title_col, 1.0), &title);
    if let Some(m) = &s.map {
        c.text_centered(
            w / 2.0,
            76.0,
            9.0,
            rgba(0x9a9ab0, 1.0),
            &Canvas::fit(9.0, w - 48.0, &m.label()),
        );
    }
    let score = |p: &PlayerInfo| p.result.as_ref().map(|r| r.score).unwrap_or(p.live.score);
    // Defense: the notes a player held off count, not a score.
    let hit = |p: &PlayerInfo| {
        p.result
            .as_ref()
            .map_or(p.live.great + p.live.ok, |r| r.great + r.ok)
    };
    let accuracy = |p: &PlayerInfo| p.result.as_ref().map_or(p.live.accuracy, |r| r.accuracy);
    if defense.is_some() {
        rows.sort_by_key(|p| std::cmp::Reverse(hit(p)));
    } else if freestyle {
        rows.sort_by(|a, b| accuracy(b).total_cmp(&accuracy(a)));
    } else {
        rows.sort_by_key(|p| std::cmp::Reverse(score(p)));
    }
    let col = (w - 48.0).min(700.0);
    let x0 = (w - col) / 2.0;
    c.text(
        x0 + 14.0,
        102.0,
        8.0,
        rgba(0x6f6f86, 1.0),
        &if defense.is_some() {
            format!("#  {}", team_columns())
        } else {
            "#  PLAYER            SCORE      ACC    COMBO  GREAT  OK  MISS    UR".to_string()
        },
    );
    for (i, p) in rows.iter().enumerate().take(10) {
        let y = 118.0 + i as f32 * 28.0;
        let me = Some(p.id) == s.client.id;
        let border = if i == 0 && final_results.is_some() {
            0xFFD34D
        } else {
            0x2a2a38
        };
        c.round_rect(
            [x0, y],
            [col, 24.0],
            6.0,
            rgba(if me { 0x2b2b3d } else { 0x1d1d27 }, 1.0),
            rgba(border, 1.0),
            1.0,
        );
        let name: String = p.name.chars().take(14).collect();
        let line = if defense.is_some() {
            let (miss, accuracy) = p
                .result
                .as_ref()
                .map_or((p.live.miss, p.live.accuracy), |r| (r.miss, r.accuracy));
            let contrib = s.contrib.get(&p.id).copied().unwrap_or_default();
            let quit = p.result.as_ref().is_some_and(|r| r.quit);
            format!(
                "{}  {}{}",
                i + 1,
                team_row(&p.name, hit(p), miss, accuracy, contrib),
                if quit { "  quit" } else { "" }
            )
        } else {
            match &p.result {
                Some(r) => format!(
                    "{}  {:<14} {:08} {:6.2}% {:>5}x {:>6} {:>3} {:>5} {:>5.0}{}",
                    i + 1,
                    name,
                    r.score,
                    r.accuracy * 100.0,
                    r.max_combo,
                    r.great,
                    r.ok,
                    r.miss,
                    r.ur,
                    if r.quit {
                        "  quit".to_string()
                    } else if p.mods.is_empty() {
                        String::new()
                    } else {
                        format!("  +{}", p.mods.concat())
                    }
                ),
                None => format!(
                    "{}  {:<14} {:08} {:6.2}%   playing ({:.0}%)",
                    i + 1,
                    name,
                    p.live.score,
                    p.live.accuracy * 100.0,
                    p.live.progress * 100.0
                ),
            }
        };
        // Freestyle: who played which difficulty.
        let line = match s.map.as_ref().filter(|_| freestyle) {
            Some(m) => format!(
                "{line}  [{}]",
                p.difficulty.as_deref().unwrap_or(&m.version)
            ),
            None => line,
        };
        c.text(
            x0 + 14.0,
            y + 8.0,
            8.0,
            rgba(if me { 0xFFD34D } else { 0xffffff }, 1.0),
            &Canvas::fit(8.0, col - 28.0, &line),
        );
    }
    c.button_row(
        440.0,
        &[(
            "Back to lobby  (Esc)",
            Hit::Key(KeyCode::Escape),
            final_results.is_some(),
        )],
    );
}

/// How a map is named to other players (lobby map, a solo play friends watch), with our
/// settings of the mods that have them.
pub(crate) fn map_info(e: &Entry, rate: f64, mods: Mods) -> net::MapInfo {
    let (multiverse, shapeshift) = mod_settings(mods);
    net::MapInfo {
        mods: mods.list(),
        multiverse,
        shapeshift,
        seed: None,
        defense: None,
        stats: None,
        hash: e.hash(),
        artist: e.meta.artist.clone(),
        title: e.meta.title.clone(),
        version: e.meta.version.clone(),
        rate,
        from: None,
        set_id: e.set_id(),
        host_mods: false,
        freestyle: false,
    }
}

/// The Random colouring a lobby map plays with: the one it has, else a new one. Every map
/// carries one, Random being each player's own mod: whoever plays it gets the same colouring,
/// and watching everyone shows each player's.
pub(crate) fn lobby_seed(had: Option<u64>) -> Option<u64> {
    Some(had.unwrap_or_else(fresh_seed))
}

/// Our settings of the mods in `mods` that have them (Multiverse's universes, Shapeshift's
/// setup), as the config writes them: what a lobby we host plays with.
pub(crate) fn mod_settings(mods: Mods) -> (Option<String>, Option<String>) {
    let universes = mods
        .has(mods::Mod::Multiverse)
        .then(|| multiverse::format(&multiverse::get()));
    let shapes = mods
        .has(mods::Mod::Shapeshift)
        .then(|| shapeshift::get().format());
    (universes, shapes)
}

/// Plays `game` with the mod settings `map` carries (the lobby host's, or the friend's being
/// watched) where it has them; ours otherwise. Our config and presets aren't touched.
pub(crate) fn use_mod_settings(game: &mut Game, map: &net::MapInfo) {
    game.use_mod_settings(
        map.multiverse.as_deref().map(multiverse::parse),
        map.shapeshift.as_deref().map(shapeshift::Config::parse),
    );
}

#[cfg(test)]
mod fetch_tests {
    use super::*;

    fn said(rows: &[ChatRow]) -> String {
        rows.iter()
            .map(|r| match r {
                ChatRow::First { said, .. } => said.trim_start_matches(": ").to_string(),
                ChatRow::More(s) => s.clone(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn long_lobby_chat_lines_wrap_instead_of_being_cut() {
        let line = "YO 2nd time this has happened to me in a row, the map just skipped";
        let chat = vec![
            ("Cranium".to_string(), "ya".to_string()),
            ("RubyDear".to_string(), line.to_string()),
        ];
        let room = Canvas::text_width(CHAT_SIZE, "RubyDear: YO 2nd time this has ha");
        let rows = chat_rows(&chat, 10, room, |n| Canvas::text_width(CHAT_SIZE, n));
        assert_eq!(
            rows[0],
            ChatRow::First {
                from: 0,
                said: ": ya".into()
            }
        );
        assert!(matches!(rows[1], ChatRow::First { from: 1, .. }));
        assert!(rows.len() > 2, "the long line takes more than one row");
        assert_eq!(said(&rows[1..]), line, "every word shows, none cut");
        for r in &rows {
            let (w, text) = match r {
                ChatRow::First { from, said } => {
                    (room - Canvas::text_width(CHAT_SIZE, &chat[*from].0), said)
                }
                ChatRow::More(s) => (room - CHAT_INDENT, s),
            };
            assert!(Canvas::text_width(CHAT_SIZE, text) <= w, "{text:?} fits");
        }
    }

    #[test]
    fn the_lobby_chat_shows_the_newest_rows_and_caps_a_flood() {
        let room = Canvas::text_width(CHAT_SIZE, "someone: a b c d e f g");
        let width = |n: &str| Canvas::text_width(CHAT_SIZE, n);
        let flood = "word ".repeat(200);
        let chat = vec![
            ("old".to_string(), "first".to_string()),
            ("spam".to_string(), flood.clone()),
            ("new".to_string(), "last".to_string()),
        ];
        let rows = chat_rows(&chat, 100, room, width);
        // The flood takes CHAT_MESSAGE_ROWS lines and ends in dots.
        let flood_rows: Vec<_> = rows
            .iter()
            .skip_while(|r| !matches!(r, ChatRow::First { from: 1, .. }))
            .take_while(|r| !matches!(r, ChatRow::First { from: 2, .. }))
            .collect();
        assert_eq!(flood_rows.len(), CHAT_MESSAGE_ROWS);
        assert!(matches!(flood_rows.last(), Some(ChatRow::More(s)) if s.ends_with("...")));
        // Short of room: the newest lines, the flood's end first.
        let rows = chat_rows(&chat, 2, room, width);
        assert_eq!(rows.len(), 2);
        assert!(matches!(&rows[0], ChatRow::More(s) if s.ends_with("...")));
        assert_eq!(
            rows[1],
            ChatRow::First {
                from: 2,
                said: ": last".into()
            }
        );
        assert!(chat_rows(&chat, 0, room, width).is_empty());
    }

    #[test]
    fn a_missing_map_is_asked_for_once_and_falls_back_on_a_silent_host() {
        use std::time::Duration;
        let long = HOST_PATIENCE + Duration::from_secs(1);
        assert_eq!(next_fetch(None, None, false, None), Fetch::Nothing);
        assert_eq!(next_fetch(Some(1), None, false, None), Fetch::AskHost(1));
        // The next map is asked for too, but the same one isn't again.
        assert_eq!(next_fetch(Some(2), Some(1), false, None), Fetch::AskHost(2));
        assert_eq!(next_fetch(Some(1), Some(1), false, None), Fetch::Nothing);
        // Asked by hand already.
        assert_eq!(next_fetch(Some(1), None, true, None), Fetch::Tried(1));
        let soon = Some(Duration::from_secs(1));
        assert_eq!(next_fetch(Some(1), Some(1), false, soon), Fetch::Nothing);
        assert_eq!(
            next_fetch(Some(1), Some(1), false, Some(long)),
            Fetch::Mirrors
        );
        // Got it, or nothing to get.
        assert_eq!(next_fetch(None, Some(1), false, Some(long)), Fetch::Nothing);
    }
}
