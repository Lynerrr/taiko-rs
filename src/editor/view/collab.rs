//! A mapping session on the editor's screen: who is in it (a panel under the menu bar's session
//! button, never over the preview),
//! where the others are on the timeline (their playheads, pointers and selections in their
//! colours), the collab parts of the open difficulty along the ruler, and following someone.
//! None of it is drawn, and nothing here runs, while editing alone. It also keeps the session's
//! connection: what the server sends goes to the session, our edits and place go out, and a
//! dropped connection is resumed.

use std::time::{Duration, Instant};

use super::strip::STRIP;
use super::{Btn, Drag, Field, NOTE_R, RULER, View};
use crate::editor::collab::Sync;
use crate::editor::collab::connect::Ready;
use crate::editor::collab::session::{Notice, Rights, Session, Tab};
use crate::hit::Canvas;
use crate::render::rgba;
use taiko_proto::mapping::{Document, HostCmd, Link, LinkEvent, MapUp, Mode, Part, Role};
use taiko_proto::online::Request;

/// How to connect to the session again: the server, our token, the session and our epoch, and
/// when to try next.
pub struct Relink {
    pub server: String,
    pub token: String,
    pub session: u64,
    pub epoch: u32,
    pub retry_at: Option<Instant>,
}

/// A session the editor was left in on purpose (not kicked, not ended): the game shows it in
/// the menus and joins it again on a click, into the same folder.
#[derive(Clone, Debug, PartialEq)]
pub struct LeftSession {
    pub session: u64,
    pub title: String,
    /// The set's folder here.
    pub dir: std::path::PathBuf,
    /// The difficulty that was open: going back opens it again.
    pub diff: u32,
}

/// A chat line out of sight shows under the session's button this long.
pub(super) const CHAT_POPUP_FOR: Duration = Duration::from_secs(6);

/// A refused edit keeps its reason over the timeline this long.
pub(super) const REFUSED_FOR: Duration = Duration::from_secs(5);
/// The card over the timeline shakes this long after a refused edit, to catch the eye.
const SHAKE_FOR: f32 = 0.6;
/// Asking the host again waits this long, so a few clicks don't flood the chat.
const ASK_AGAIN_AFTER: Duration = Duration::from_secs(30);

/// A dropped connection is tried again after this long.
const RETRY: Duration = Duration::from_secs(2);

/// The longest chat line or review comment the server takes (characters).
pub const SAY_MAX: usize = 500;

/// Where a typed line goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Say {
    Chat,
    /// A review comment on the open difficulty at the playhead.
    Note,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CollabAct {
    /// Keep to this player's playhead, or stop (pressed again).
    Follow(u32),
    /// Colour the notes by who made them.
    ByAuthor,
    /// The menu bar's "Mapping session" button (only on a server that runs them): opens the
    /// session window, or closes it.
    Start,
    /// Picks this kind of session in the window.
    Pick(Mode),
    /// Start this kind of session.
    StartAs(Mode),
    /// What the panel shows.
    Tab(Tab),
    /// Opens the panel on its chat (the popup of a new line).
    ShowChat,
    /// Opens the panel on who maps what (a click on the card that says we can't map here).
    ShowWork,
    /// Asks the host in the chat for something to map: a part, a difficulty, or the mapper's
    /// role.
    AskHost,
    /// Type a chat line or a comment.
    Say(Say),
    /// Go to this map time (ms), from a time written in chat or a comment.
    Seek(i64),
    /// Resolve a review comment, or open it again.
    Resolve(u64),
    /// Take a review comment down (its author, or the host).
    DeleteNote(u64),
    /// Host: the next role for this player (mapper, modder, viewer).
    Role(u32),
    /// Host: takes this player out of the session (on a second click).
    Kick(u32),
    /// Host: opens (or shuts) the list of mappers to give something to.
    Picker(GivePick),
    /// Host: a difficulty to this mapper as their guest difficulty, or to nobody.
    GiveDiff { diff: u32, to: Option<u32> },
    /// Host: the selected notes' stretch of the open difficulty to this player as a part (with
    /// none selected, from the playhead to the end).
    GivePart(u32),
    /// Host: takes back the open difficulty's part at this place in its list.
    RemovePart(u32),
    /// Host: every mapper maps anywhere in the open difficulty (outside the parts given to
    /// people), or only in their own parts again.
    Free,
    /// Host: only the host edits this difficulty, or everyone with rights again.
    Lock(u32),
    /// Host: this guest difficulty is taken as final (and locked), or not any more.
    Final(u32),
    /// Opens another difficulty of the session here.
    OpenDiff(u32),
    /// Host: ends the session for everyone (on a second click).
    Close,
}

/// What the host's list of mappers gives out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GivePick {
    Diff(u32),
    Part,
}

/// A button that asks for a second click before it acts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Armed {
    Kick(u32),
    Close,
}

/// Where an open part spanning the whole song ends (ms): far past any song, and finite, as the
/// server wants part bounds.
pub(super) const FREE_TO: f64 = 86_400_000.0;

/// The parts of a difficulty once `from..to` goes to `who` (`None`: open, every mapper's):
/// what overlapped it is cut away.
fn with_part(parts: &[Part], from: f64, to: f64, who: Option<u32>) -> Vec<Part> {
    let mut out = Vec::new();
    for p in parts {
        if p.to <= from || p.from >= to {
            out.push(p.clone());
            continue;
        }
        if p.from < from {
            out.push(Part {
                from: p.from,
                to: from,
                assignee: p.assignee,
            });
        }
        if p.to > to {
            out.push(Part {
                from: to,
                to: p.to,
                assignee: p.assignee,
            });
        }
    }
    out.push(Part {
        from,
        to,
        assignee: who,
    });
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}

/// The parts with every mapper free to map: the parts given to people stay theirs, and the rest
/// of the song becomes open parts; or (`free` false) only the parts given to people are left.
fn freed(parts: &[Part], free: bool) -> Vec<Part> {
    let mut given: Vec<Part> = parts
        .iter()
        .filter(|p| p.assignee.is_some())
        .cloned()
        .collect();
    if !free {
        return given;
    }
    given.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut out = Vec::new();
    let mut at = 0.0_f64;
    for p in given {
        if p.from > at {
            out.push(Part {
                from: at,
                to: p.from,
                assignee: None,
            });
        }
        at = at.max(p.to);
        out.push(p);
    }
    if at < FREE_TO {
        out.push(Part {
            from: at,
            to: FREE_TO,
            assignee: None,
        });
    }
    out
}

fn next_role(r: Role) -> Role {
    match r {
        Role::Mapper => Role::Modder,
        Role::Modder => Role::Viewer,
        Role::Viewer | Role::Host => Role::Mapper,
    }
}

pub(super) fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Collab => tr!("Collab", "コラボ", "Коллаб"),
        Mode::Guest => tr!("Guest difficulties", "ゲスト難易度", "Гостевые сложности"),
        Mode::Review => tr!("Modding review", "モッディング", "Моддинг"),
    }
}

/// What a kind of session is for, in a line or two.
fn mode_about(m: Mode) -> &'static str {
    match m {
        Mode::Collab => tr!(
            "One difficulty, mapped by several people: give each a part of the song.",
            "一つの難易度を複数人で。各自に曲のパートを割り当てます。",
            "Одна сложность на несколько человек: каждому своя часть песни."
        ),
        Mode::Guest => tr!(
            "Each guest maps a difficulty of their own; timing stays yours.",
            "ゲストがそれぞれ自分の難易度を作ります。タイミングはあなたのもの。",
            "Каждый гость делает свою сложность, тайминг остаётся за тобой."
        ),
        Mode::Review => tr!(
            "Modders leave comments on the timeline; only you edit.",
            "モッダーがタイムラインにコメントを残し、編集はあなただけ。",
            "Моддеры оставляют замечания на таймлайне, редактируешь только ты."
        ),
    }
}

/// A small triangle pointing down (up when `open`), centred on `x`, `y`.
fn caret(c: &mut Canvas, x: f32, y: f32, open: bool) {
    for i in 0..3 {
        let row = (if open { 2 - i } else { i }) as f32;
        let w = 5.0 - i as f32 * 2.0;
        c.rect(x - w / 2.0, y - 1.5 + row, w, 1.0, rgba(0xd8d0ff, 1.0));
    }
}

/// The colour of mapping sessions.
pub(super) const VIOLET: u32 = 0x8c7cf0;
/// What can't be done yet, in the session panel.
pub(super) const AMBER: u32 = 0xffc66b;

/// A song time as minutes and seconds (`1:05`).
pub(super) fn short_time(ms: f64) -> String {
    let s = (ms.max(0.0) / 1000.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// What we may edit in the open difficulty, in a line for the session panel (`end`: the song's
/// length, ms), and whether we may edit anything there; `None` for the host, who edits all.
pub(super) fn rights_text(s: &Session, end: f64) -> Option<(String, bool)> {
    let diff = s.diff_name(s.sync.open()).to_string();
    let rights = s.rights();
    let text = match &rights {
        Rights::All => return None,
        Rights::Free => tr!(
            "Everyone maps anywhere here",
            "ここでは誰でもどこでもマッピングできます",
            "Тут все маппят где угодно"
        )
        .to_string(),
        Rights::Diff => {
            tr!("You map {diff}", "{diff} はあなたの担当です", "{diff} — твоя сложность"; [] [diff])
        }
        Rights::Parts(parts) => {
            // The parts given to us by name; the open ones (everyone's) in a word.
            let open = s.sync.open();
            let given: Vec<(f64, f64)> = s
                .state
                .documents
                .iter()
                .filter(|d| d.diff == open)
                .flat_map(|d| d.parts.iter())
                .filter(|p| p.assignee == Some(s.me))
                .map(|p| (p.from, p.to))
                .collect();
            let anywhere = given.len() < parts.len();
            let parts = if given.is_empty() {
                parts.clone()
            } else {
                given
            };
            let spans: Vec<String> = parts
                .iter()
                .map(|&(from, to)| {
                    let to = if to >= end {
                        tr!("end", "最後", "конец").to_string()
                    } else {
                        short_time(to)
                    };
                    format!("{}–{to}", short_time(from))
                })
                .collect();
            let spans = spans.join(", ");
            if anywhere {
                tr!("Your part: {spans}. You also map anywhere not given to someone.", "あなたのパート: {spans}。誰にも割り当てられていない場所でもマッピングできます。", "Твоя часть: {spans}. Ещё можешь маппить везде, что никому не отдано."; [] [spans])
            } else {
                tr!("Your part: {spans}", "あなたのパート: {spans}", "Твоя часть: {spans}"; [] [spans])
            }
        }
        Rights::NoPart => tr!(
            "The host hasn't given you a part yet: you can't place notes",
            "ホストがまだパートを割り当てていません。ノーツは置けません",
            "Хост ещё не дал тебе часть: ноты ставить пока нельзя"
        )
        .to_string(),
        Rights::NotOurs(Some(own)) => {
            tr!("{diff} isn't yours: open {own} to map", "{diff} はあなたの担当ではありません。{own} を開いてください", "{diff} не твоя: открой {own}"; [] [diff, own])
        }
        Rights::NotOurs(None) => tr!(
            "The host hasn't given you a difficulty yet: you can't place notes",
            "ホストがまだ難易度を割り当てていません。ノーツは置けません",
            "Хост ещё не дал тебе сложность: ноты ставить пока нельзя"
        )
        .to_string(),
        Rights::Locked => {
            tr!("{diff} is locked by the host", "{diff} はホストがロックしました", "{diff} закрыта хостом"; [] [diff])
        }
        Rights::ReadOnly => tr!(
            "You chat and comment here; only mappers place notes",
            "ここではチャットとコメントができます。ノーツを置けるのはマッパーだけです",
            "Ты тут пишешь в чат и замечания, ноты ставят только мапперы"
        )
        .to_string(),
    };
    Some((text, rights.edits()))
}

/// What the timeline says about our rights in the open difficulty.
pub(super) struct RightsCard {
    pub title: String,
    pub body: String,
    /// Its button: the label and what it does.
    pub button: Option<(String, CollabAct)>,
    /// Over the middle of the lane, where the notes go; otherwise a chip in its corner.
    pub card: bool,
}

/// `s` with its first letter a capital (the server's reasons start small).
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// A padlock centred on (`x`, `y`), `k` times its usual size.
fn padlock(c: &mut Canvas, x: f32, y: f32, k: f32, col: u32) {
    c.ring(x, y - 1.6 * k, 2.1 * k, rgba(col, 1.0), 0.9 * k);
    c.round_rect(
        [x - 3.0 * k, y - 0.8 * k],
        [6.0 * k, 4.6 * k],
        0.8 * k,
        rgba(col, 1.0),
        rgba(0, 0.0),
        0.0,
    );
}

impl View {
    /// Following someone: the playhead goes where theirs is, and the view with it.
    pub(super) fn keep_to_followed(&mut self) {
        let Some(t) = self.collab.as_ref().and_then(|s| s.followed_time()) else {
            return;
        };
        if self.ed.time != t {
            self.ed.time = t;
            self.follow(false);
        }
    }

    pub(super) fn press_collab(&mut self, a: CollabAct) {
        match a {
            CollabAct::Start => {
                self.picking_mode = !self.picking_mode;
                self.give_pick = None;
                self.armed = None;
                return;
            }
            CollabAct::Picker(p) => {
                self.give_pick = (self.give_pick != Some(p)).then_some(p);
                return;
            }
            CollabAct::OpenDiff(diff) => {
                self.open_session_diff(diff);
                return;
            }
            CollabAct::Kick(who) if !self.confirmed(Armed::Kick(who)) => return,
            CollabAct::Close if !self.confirmed(Armed::Close) => return,
            CollabAct::Pick(mode) => {
                self.session_pick = mode;
                return;
            }
            CollabAct::StartAs(mode) => {
                self.picking_mode = false;
                self.commit_typing();
                if self.ed.modified() {
                    match self.save_file() {
                        Ok(saved) => self.status = saved,
                        Err(e) => {
                            self.status = format!("can't save: {e}");
                            return;
                        }
                    }
                }
                self.session_wanted = Some(mode);
                return;
            }
            CollabAct::Say(to) => {
                self.commit_typing();
                self.typing = Some((Field::Say(to), String::new()));
                return;
            }
            CollabAct::AskHost => {
                self.ask_host();
                return;
            }
            CollabAct::Seek(ms) => {
                if let Some(s) = self.collab.as_mut() {
                    s.follow = None;
                }
                self.ed.time = ms as f64;
                self.follow(true);
                return;
            }
            _ => {}
        }
        if let Some(cmd) = self.host_cmd(a) {
            if matches!(a, CollabAct::GivePart(_) | CollabAct::GiveDiff { .. }) {
                self.give_pick = None;
            }
            if let CollabAct::GiveDiff { diff, to } = a
                && let Some(s) = self.collab.as_ref()
            {
                let diff = s.diff_name(diff).to_string();
                self.status = match to.and_then(|w| s.participant(w)) {
                    Some(p) => {
                        let name = p.name.clone();
                        tr!("{name} maps {diff}", "{name} が {diff} を担当", "{diff} маппит {name}"; [] [name, diff])
                    }
                    None => {
                        tr!("{diff} is nobody's now", "{diff} は未割り当てになりました", "{diff} теперь ничья"; [] [diff])
                    }
                };
            }
            if let (CollabAct::GivePart(who), Some((from, to))) = (a, self.part_range()) {
                let name = self
                    .collab
                    .as_ref()
                    .and_then(|s| s.participant(who))
                    .map_or("?", |p| p.name.as_str())
                    .to_string();
                let to = if to >= self.end_ms() {
                    tr!("the end", "最後", "конца").to_string()
                } else {
                    short_time(to)
                };
                let from = short_time(from);
                self.status = tr!("{name} maps {from} to {to}", "{name} の担当: {from} から {to}", "{name} маппит с {from} до {to}"; [] [name, from, to]);
            }
            self.send_host(cmd);
            return;
        }
        let Some(s) = self.collab.as_mut() else {
            return;
        };
        match a {
            CollabAct::Follow(who) => {
                s.follow = if s.follow == Some(who) {
                    None
                } else {
                    Some(who)
                };
            }
            CollabAct::ByAuthor => s.by_author = !s.by_author,
            CollabAct::ShowChat => {
                s.tab = Tab::Chat;
                self.picking_mode = true;
                self.chat_popup = None;
                self.panel_scroll = 0.0;
            }
            CollabAct::ShowWork => {
                s.tab = Tab::Work;
                self.picking_mode = true;
                self.panel_scroll = 0.0;
                self.give_pick = None;
            }
            CollabAct::Tab(t) => {
                s.tab = t;
                self.panel_scroll = 0.0;
                self.give_pick = None;
            }
            CollabAct::Resolve(id) => {
                let resolved = s.state.comments.iter().any(|c| c.id == id && !c.resolved);
                if let Some(l) = &self.link {
                    l.send(MapUp::Resolve {
                        comment: id,
                        resolved,
                    });
                }
            }
            // The server takes it down and tells everyone; it says no to others' comments.
            CollabAct::DeleteNote(id) => {
                if s.may_delete(id)
                    && let Some(l) = &self.link
                {
                    l.send(MapUp::DeleteComment { comment: id });
                }
            }
            _ => {}
        }
    }

    /// The open difficulty of the session, as the session lists it.
    fn open_doc(&self) -> Option<&Document> {
        let s = self.collab.as_ref()?;
        self.doc(s.sync.open())
    }

    /// A difficulty of the session, as the session lists it.
    fn doc(&self, diff: u32) -> Option<&Document> {
        let s = self.collab.as_ref()?;
        s.state.documents.iter().find(|d| d.diff == diff)
    }

    /// Opens another difficulty of the session here: the editor on its chart (as the session
    /// has it, our edits not yet back on top), saving to its file in the set's folder. Our
    /// edits on the one we leave still go out; its undo steps don't come along.
    pub(super) fn open_session_diff(&mut self, diff: u32) {
        let Some(s) = self.collab.as_mut() else {
            return;
        };
        s.sync.collect(&mut self.ed);
        let Some(chart) = s.sync.switch(diff, self.ed.chart.next_id()) else {
            return;
        };
        let name = s.diff_name(diff).to_string();
        let dir = self
            .ed
            .path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let files = crate::editor::collab::connect::chart_files(&dir);
        let path = s.diff_path(&dir, &files, &name, &chart);
        let mut ed = crate::editor::state::Editor::new(chart, path);
        ed.history.share();
        ed.time = self.ed.time;
        ed.snap = self.ed.snap;
        ed.tool = self.ed.tool;
        ed.follow_timing = self.ed.follow_timing;
        self.ed = ed;
        self.drag = Drag::None;
        self.give_pick = None;
        self.mark_stale();
        self.status = tr!("{name} is open", "{name} を開きました", "Открыта {name}"; [] [name]);
    }

    /// What a host's button asks of the server; `None` for the other buttons, and for
    /// players who aren't the host.
    pub(super) fn host_cmd(&self, a: CollabAct) -> Option<HostCmd> {
        let s = self.collab.as_ref()?;
        if s.state.host != s.me {
            return None;
        }
        let doc = self.open_doc();
        let diff = s.sync.open();
        let cmd = match a {
            CollabAct::Role(who) => HostCmd::Role {
                who,
                role: next_role(s.participant(who)?.role),
            },
            CollabAct::Kick(who) => HostCmd::Kick(who),
            CollabAct::GiveDiff { diff, to } => HostCmd::AssignDiff { diff, owner: to },
            CollabAct::GivePart(who) => {
                let (from, to) = self.part_range()?;
                HostCmd::Parts {
                    diff,
                    parts: with_part(&doc?.parts, from, to, Some(who)),
                }
            }
            CollabAct::RemovePart(i) => {
                let mut parts = doc?.parts.clone();
                // Only a part given to someone is taken back; an open one isn't.
                parts.get(i as usize)?.assignee?;
                parts.remove(i as usize);
                // Letting everyone map anywhere, the stretch becomes open with the rest.
                HostCmd::Parts {
                    diff,
                    parts: if s.free() { freed(&parts, true) } else { parts },
                }
            }
            CollabAct::Free => HostCmd::Parts {
                diff,
                parts: freed(&doc?.parts, !s.free()),
            },
            // Unlocking takes "final" off too: a final difficulty is a locked one.
            CollabAct::Lock(diff) => {
                let d = self.doc(diff)?;
                HostCmd::Lock {
                    diff,
                    locked: !d.locked,
                    accepted: !d.locked && d.accepted,
                }
            }
            CollabAct::Final(diff) => {
                let d = self.doc(diff)?;
                HostCmd::Lock {
                    diff,
                    locked: !d.accepted,
                    accepted: !d.accepted,
                }
            }
            CollabAct::Close => HostCmd::Close,
            _ => return None,
        };
        Some(cmd)
    }

    /// The stretch of the song the host's "part" button gives (ms, `from..to`): from the first
    /// to the last selected note; with none selected (an empty song has none to select), from
    /// the playhead to the end of the song, so pressing it for each mapper in turn at the
    /// playhead splits the song between them.
    pub(super) fn part_range(&self) -> Option<(f64, f64)> {
        let selected = self
            .ed
            .chart
            .objects
            .iter()
            .filter(|o| self.ed.selection.contains(&o.id))
            .map(|o| o.time)
            .fold(None, |r: Option<(f64, f64)>, t| {
                Some(r.map_or((t, t), |(a, b)| (a.min(t), b.max(t))))
            });
        Some(match selected {
            // The last selected note belongs to the part too.
            Some((from, to)) => (from, to + 1.0),
            None => {
                let from = self.ed.time.max(0.0);
                (from, self.end_ms().max(from) + 1.0)
            }
        })
    }

    /// What a typed line becomes: chat, or a comment at the playhead of the open difficulty.
    pub(super) fn said(&self, to: Say, text: &str) -> Option<MapUp> {
        let text = text.trim();
        let s = self.collab.as_ref()?;
        if text.is_empty() {
            return None;
        }
        let text = text.chars().take(SAY_MAX).collect();
        Some(match to {
            Say::Chat => MapUp::Chat(text),
            Say::Note => MapUp::Comment {
                diff: s.sync.open(),
                time: self.ed.time.round(),
                text,
            },
        })
    }

    pub(super) fn say(&mut self, to: Say, text: &str) {
        let Some(up) = self.said(to, text) else {
            return;
        };
        match &self.link {
            Some(l) => l.send(up),
            None => {
                self.status = tr!(
                    "not connected to the session: not sent",
                    "セッションに接続していません: 送信されません",
                    "нет связи с сессией: не отправлено"
                )
                .into()
            }
        }
    }

    /// Starting a session was asked for: the screen opens one of this kind for the set.
    pub fn take_session_request(&mut self) -> Option<Mode> {
        self.session_wanted.take()
    }

    /// Into a session the game just got into (`connect::Connecting`): the editor's chart is the
    /// session's, and the connection is the session's from here on.
    pub fn attach_session(&mut self, r: Ready, link: Link, relink: Relink) -> Result<(), String> {
        let (mut sync, mut ed) = Sync::join(&r.data, r.seq, r.me, r.epoch, r.open, r.path)?;
        for s in &r.tail {
            sync.receive(&mut ed, s)
                .map_err(|_| "the server's ops don't follow its snapshot".to_string())?;
        }
        ed.follow_timing = self.ed.follow_timing;
        self.ed = ed;
        self.mark_stale();
        let mut session = Session::new(sync, r.state, r.me);
        for d in r.later {
            session.handle(&mut self.ed, d, 0.0);
        }
        self.collab = Some(Box::new(session));
        self.link = Some(link);
        self.relink = Some(relink);
        // The panel opens on joining: who is here, and what we may edit.
        self.picking_mode = true;
        self.chat_seen = 0;
        Ok(())
    }

    /// The host's say in the session (an invite, a part given to someone...).
    pub fn send_host(&self, cmd: HostCmd) {
        if let Some(l) = &self.link {
            l.send(MapUp::Host(cmd));
        }
    }

    /// What friends and the website see we're editing: the map, and in a session who we're
    /// mapping it with. It travels in the activity's map text, so every server and older game
    /// shows it as it is.
    pub fn presence_label(&self) -> String {
        let map = self.label();
        let Some(s) = &self.collab else {
            return map;
        };
        let with: Vec<&str> = s
            .state
            .participants
            .iter()
            .filter(|p| p.online && p.id != s.me)
            .map(|p| p.name.as_str())
            .collect();
        if with.is_empty() {
            map
        } else {
            format!("{map} (mapping with {})", with.join(", "))
        }
    }

    /// Hosting the session open here.
    pub fn hosting(&self) -> bool {
        self.collab
            .as_ref()
            .is_some_and(|s| s.state.host == s.me && self.link.is_some())
    }

    /// Whether we may invite `name` to the session now (see `Session::may_invite`).
    pub fn can_invite(&self, name: &str) -> bool {
        self.link.is_some() && self.collab.as_ref().is_some_and(|s| s.may_invite(name))
    }

    /// Who left the session, to be invited back by anyone still in it (empty out of a session).
    pub fn invite_back(&self) -> Vec<String> {
        match (&self.collab, &self.link) {
            (Some(s), Some(_)) => s
                .left_participants()
                .map(|p| crate::social::key(&p.name))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Every frame in a session: what the connection reported, our edits and place sent, and a
    /// dropped connection resumed.
    pub(super) fn pump_session(&mut self, now: Instant) {
        if self.collab.is_none() {
            return;
        }
        let events = self.link.as_ref().map(Link::poll).unwrap_or_default();
        let ups = self.take_link_events(events, now);
        if let Some(l) = &self.link {
            for up in ups {
                l.send(up);
            }
        }
        let resume = self.link.is_none()
            && self
                .relink
                .as_ref()
                .is_some_and(|r| r.retry_at.is_some_and(|at| now >= at));
        if resume && let (Some(r), Some(s)) = (self.relink.as_mut(), self.collab.as_ref()) {
            r.retry_at = None;
            self.link = Some(Link::start(
                r.server.clone(),
                Request::ResumeMapping {
                    token: r.token.clone(),
                    session: r.session,
                    epoch: r.epoch,
                    last_seq: s.sync.last_seq(),
                },
            ));
        }
    }

    /// What the connection reported, taken in: the lines to send back (our edits and place
    /// among them while connected). A lost connection is tried again a little later; being
    /// out of step with the server, at once; the end of the session leaves the chart to edit
    /// alone.
    pub(super) fn take_link_events(&mut self, events: Vec<LinkEvent>, now: Instant) -> Vec<MapUp> {
        let rev = self.ed.history.rev();
        let work = self.collab.as_ref().map(|s| s.work_of(s.me));
        let out = self.link_events(events, now);
        // The others' edits are in the chart: the preview shows them now, not on our next edit.
        if self.ed.history.rev() != rev {
            self.mark_stale_remote();
        }
        if let Some(before) = work {
            self.open_given_work(&before);
        }
        out
    }

    /// The host just gave us a difficulty or a part (`before`: the difficulties we had work
    /// in): where we can't edit, the editor goes to it, so a guest never hunts for their
    /// difficulty; where we can, the status says what came.
    fn open_given_work(&mut self, before: &[u32]) {
        let Some(s) = self.collab.as_ref() else {
            return;
        };
        let Some(&diff) = s.work_of(s.me).iter().find(|d| !before.contains(d)) else {
            return;
        };
        let name = s.diff_name(diff).to_string();
        let host = s
            .participant(s.state.host)
            .map_or("The host", |p| p.name.as_str())
            .to_string();
        if diff != s.sync.open() && !s.rights().edits() {
            self.open_session_diff(diff);
            self.status = tr!("{host} gave you {name}: it's open, map away", "{host} が {name} を割り当てました。開いています", "{host} отдал(а) тебе {name}: она открыта, маппь"; [] [host, name]);
        } else if diff != s.sync.open() {
            self.status = tr!("{host} gave you {name} too: open it in Difficulties", "{host} が {name} も割り当てました。難易度タブで開けます", "{host} отдал(а) тебе ещё {name}: открой во вкладке Сложности"; [] [host, name]);
        } else {
            self.status = tr!("{host} gave you work in {name}: see the session panel", "{host} が {name} で担当を割り当てました", "{host} дал(а) тебе работу в {name}: смотри панель сессии"; [] [host, name]);
        }
    }

    fn link_events(&mut self, events: Vec<LinkEvent>, now: Instant) -> Vec<MapUp> {
        let end = self.end_ms();
        let Some(s) = self.collab.as_mut() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut retry = None;
        let mut closed = None;
        let mut heard = s.heard;
        for ev in events {
            let t = s.now();
            match ev {
                LinkEvent::Joined { done, .. } => s.resumed(&mut self.ed, done),
                LinkEvent::Down(d) => match s.handle(&mut self.ed, *d, t) {
                    // A line from someone else while the chat is out of sight: it shows under
                    // the session's button, with the message chime.
                    None if s.heard > heard => {
                        heard = s.heard;
                        let chat_in_sight = self.picking_mode && s.tab == Tab::Chat;
                        if let Some((who, text)) = s.chat.back()
                            && *who != s.me
                            && !chat_in_sight
                        {
                            self.chat_popup = Some((*who, text.clone(), now));
                            self.chat_ping = true;
                        }
                    }
                    Some(Notice::Resume) => retry = Some(now),
                    // Why, and what we may edit after all: a refused note is taken back, so
                    // the reason has to be plain.
                    Some(Notice::Refused(why)) => {
                        self.status = match rights_text(s, end) {
                            Some((rights, false)) => format!("{why}. {rights}"),
                            _ => why.clone(),
                        };
                        self.refused = Some((why, now));
                    }
                    Some(Notice::Closed(why)) => {
                        closed = Some(why);
                        break;
                    }
                    Some(Notice::Send(lines)) => out.extend(lines),
                    None => {}
                },
                // Sessions live in the server's memory: after a restart the session is gone.
                // The chart stays here, ours to save or to open a new session with.
                LinkEvent::Refused(why) => {
                    closed = Some(why);
                    break;
                }
                LinkEvent::Lost(why) => {
                    self.status = tr!("mapping session: connection lost ({why}), reconnecting", "マッピングセッション: 接続が切れました ({why})、再接続中", "совместный маппинг: связь потеряна ({why}), переподключаюсь"; [] [why]);
                    retry = Some(now + RETRY);
                }
            }
        }
        if let Some(why) = closed {
            // Everyone's work is saved here before the session goes: the map stays ours to go
            // on with alone.
            let saved = self.save_file();
            self.picking_mode = false;
            self.collab = None;
            self.link = None;
            self.relink = None;
            self.chat_popup = None;
            self.ed.history.stop_sharing();
            self.status = match saved {
                Ok(_) => {
                    tr!("the mapping session ended: {why}. The map is saved here; go on alone if you like", "マッピングセッションが終了しました: {why}。マップは保存済みです。このまま一人で続けられます", "совместный маппинг закончен: {why}. Карта сохранена, можно продолжать одному"; [] [why])
                }
                Err(e) => {
                    tr!("the mapping session ended: {why}. Couldn't save the map: {e}", "マッピングセッションが終了しました: {why}。マップを保存できませんでした: {e}", "совместный маппинг закончен: {why}. Карту не сохранить: {e}"; [] [why, e])
                }
            };
            return out;
        }
        if let Some(at) = retry {
            self.link = None;
            if let Some(r) = &mut self.relink {
                r.retry_at = Some(at);
            }
            return out;
        }
        if self.link.is_none() {
            return out;
        }
        let t = s.now();
        s.sync.collect(&mut self.ed);
        let dragging = !matches!(self.drag, Drag::None);
        out.extend(s.sync.outgoing(t, dragging));
        let [tx, ty, tw, th] = self.layout.timeline;
        let (mx, my) = self.mouse;
        let cursor = (mx >= tx && mx <= tx + tw && my >= ty && my <= ty + th)
            .then_some(self.view_start + (mx - tx) as f64 * self.ms_per_px);
        out.extend(s.presence(&self.ed, cursor, t));
        out
    }

    /// The last chat line that came out of sight, for a few seconds under the session's button
    /// (`chip`): who said what. A click on it opens the chat.
    fn draw_chat_popup(&mut self, c: &mut Canvas, chip: [f32; 4]) {
        let Some(s) = self.collab.as_ref() else {
            return;
        };
        let Some((who, text, at)) = &self.chat_popup else {
            return;
        };
        if at.elapsed() >= CHAT_POPUP_FOR {
            self.chat_popup = None;
            return;
        }
        let name = s.participant(*who).map_or("?", |p| p.name.as_str());
        let colour = s.colour(*who);
        const W: f32 = 200.0;
        let lines = super::chrome::wrap(5.5, W - 14.0, &format!("{name}: {text}"));
        let lines = &lines[..lines.len().min(3)];
        let h = 6.0 + lines.len() as f32 * 7.0;
        let x = (chip[0] + chip[2] - W).max(4.0);
        let y = chip[1] + chip[3] + 3.0;
        let hot = c.hovered(x, y, W, h);
        c.round_rect(
            [x + 1.5, y + 2.0],
            [W, h],
            3.0,
            rgba(0x000000, 0.45),
            rgba(0, 0.0),
            0.0,
        );
        c.round_rect(
            [x, y],
            [W, h],
            3.0,
            rgba(if hot { 0x22203e } else { 0x17162a }, 1.0),
            rgba(VIOLET, 0.9),
            1.0,
        );
        c.rect(x + 3.0, y + 3.0, 2.0, h - 6.0, rgba(colour, 1.0));
        for (i, l) in lines.iter().enumerate() {
            c.text(
                x + 8.0,
                y + 3.0 + i as f32 * 7.0,
                5.5,
                rgba(0xe8e8f2, 1.0),
                l,
            );
        }
        self.buttons
            .push(([x, y, W, h], Btn::Collab(CollabAct::ShowChat)));
    }

    /// The session to offer going back to after leaving the editor in it.
    pub(super) fn session_to_return(&self) -> Option<LeftSession> {
        let s = self.collab.as_ref()?;
        let relink = self.relink.as_ref()?;
        Some(LeftSession {
            session: relink.session,
            title: s.state.title.clone(),
            dir: self.ed.path.parent()?.to_path_buf(),
            diff: s.sync.open(),
        })
    }

    /// The session's name on its menu-bar button: who is online, or, between connections, how
    /// many of our edits wait to go out.
    fn session_title(&self) -> String {
        let Some(s) = self.collab.as_ref() else {
            return tr!(
                "Mapping session",
                "マッピングセッション",
                "Совместный маппинг"
            )
            .to_string();
        };
        if self.link.is_none() && self.relink.is_some() {
            let n = s.sync.pending();
            return tr!("Offline · {n} unsent", "オフライン · 未送信 {n}", "Нет связи · не отпр.: {n}"; [] [n]);
        }
        let online = s.state.participants.iter().filter(|p| p.online).count();
        format!(
            "{} · {online}",
            tr!(
                "Mapping session",
                "マッピングセッション",
                "Совместный маппинг"
            )
        )
    }

    /// Whether the session window (in a session: its panel) is open.
    #[cfg(test)]
    pub fn session_panel_open(&self) -> bool {
        self.picking_mode
    }

    /// Presses a button of the session's panel, as a click on it does (for the screens'
    /// snapshots, which are taken on Linux only).
    #[cfg(all(test, target_os = "linux"))]
    pub fn press_session(&mut self, a: CollabAct) {
        self.press_collab(a);
    }

    /// Opens the session window, as its button does.
    #[cfg(test)]
    pub fn open_session_window(&mut self) {
        self.picking_mode = self.offers_session() || self.collab.is_some();
    }

    /// Whether the editor offers to start a session: alone, on a server that runs them.
    fn offers_session(&self) -> bool {
        self.sessions && self.link.is_none() && self.collab.is_none()
    }

    /// The menu bar's "Mapping session" button, its right edge at `right`: where it starts
    /// (`None` when it isn't offered).
    pub(super) fn draw_session_button(
        &mut self,
        c: &mut Canvas,
        right: f32,
        h: f32,
    ) -> Option<f32> {
        let in_session = self.collab.is_some();
        if !self.offers_session() && !in_session {
            self.picking_mode = false;
            return None;
        }
        let title = self.session_title();
        let label = title.as_str();
        // Chat not read yet: a mark on the button while the panel is shut.
        let unread = self
            .collab
            .as_ref()
            .is_some_and(|s| s.heard > self.chat_seen && !self.picking_mode);
        let w = Canvas::text_width(7.0, label) + 24.0 + if unread { 6.0 } else { 0.0 };
        let x = right - w;
        let open = self.picking_mode;
        let fill = if open {
            0x3b3478
        } else if c.hovered(x, 1.0, w, h - 2.0) {
            0x2c2852
        } else {
            0x1d1b34
        };
        c.round_rect(
            [x, 2.0],
            [w, h - 4.0],
            3.0,
            rgba(fill, 1.0),
            rgba(VIOLET, if open { 1.0 } else { 0.7 }),
            1.0,
        );
        // A pulse of the accent, as of someone live.
        c.circle(x + 7.0, h / 2.0, 2.2, rgba(VIOLET, 1.0), rgba(0, 0.0), 0.0);
        c.text(x + 12.0, 3.5, 7.0, rgba(0xffffff, 1.0), label);
        if unread {
            c.circle(
                x + w - 14.0,
                h / 2.0,
                2.0,
                rgba(AMBER, 1.0),
                rgba(0, 0.0),
                0.0,
            );
        }
        caret(c, x + w - 7.0, h / 2.0, open);
        self.buttons
            .push(([x, 0.0, w, h], Btn::Collab(CollabAct::Start)));
        Some(x)
    }

    /// The session window under its button: the kinds of session, each with what it is for,
    /// and the button that starts the one picked.
    pub(super) fn draw_session_window(&mut self, c: &mut Canvas) {
        let Some(&(chip, _)) = self
            .buttons
            .iter()
            .find(|(_, b)| *b == Btn::Collab(CollabAct::Start))
        else {
            return;
        };
        if !self.picking_mode {
            self.draw_chat_popup(c, chip);
            return;
        }
        if self.collab.is_some() {
            self.draw_session_panel(c, chip);
            if self.collab.as_ref().is_some_and(|s| s.tab != Tab::Chat) {
                self.draw_chat_popup(c, chip);
            }
            return;
        }
        self.panel_tips_from = self.tips.len();
        const W: f32 = 210.0;
        const CARD: f32 = 31.0;
        let x = (chip[0] + chip[2] - W).max(4.0);
        let y = chip[1] + chip[3] + 2.0;
        let intro = super::chrome::wrap(
            5.5,
            W - 16.0,
            tr!(
                "Open this set to your friends and edit it together, live. Everyone sees the others' notes, playheads and chat as they happen.",
                "このセットをフレンドに開放して、リアルタイムで一緒に編集します。他の人のノーツ、再生位置、チャットがすぐに見えます。",
                "Открой этот сет друзьям и редактируйте его вместе, вживую. Все сразу видят ноты, курсоры и чат друг друга."
            ),
        );
        let modes = [Mode::Collab, Mode::Guest, Mode::Review];
        let h = 22.0 + intro.len() as f32 * 8.5 + 4.0 + modes.len() as f32 * (CARD + 3.0) + 30.0;
        self.session_win = [x, y, W, h];
        c.round_rect(
            [x + 2.0, y + 3.0],
            [W, h],
            5.0,
            rgba(0x000000, 0.45),
            rgba(0, 0.0),
            0.0,
        );
        c.round_rect(
            [x, y],
            [W, h],
            5.0,
            rgba(0x12121c, 0.98),
            rgba(VIOLET, 0.85),
            1.0,
        );
        c.rect(x + 1.0, y + 1.0, W - 2.0, 2.0, rgba(VIOLET, 0.9));
        c.text(
            x + 8.0,
            y + 8.0,
            8.0,
            rgba(0xffffff, 1.0),
            tr!("Map together", "一緒にマッピング", "Маппим вместе"),
        );
        let mut ty = y + 21.0;
        for line in &intro {
            c.text(x + 8.0, ty, 5.5, rgba(0xa8a8bc, 1.0), line);
            ty += 8.5;
        }
        let mut cy = ty + 4.0;
        let mut buttons = Vec::new();
        for mode in modes {
            let on = self.session_pick == mode;
            let r = [x + 6.0, cy, W - 12.0, CARD];
            let hot = c.hovered(r[0], r[1], r[2], r[3]);
            c.round_rect(
                [r[0], r[1]],
                [r[2], r[3]],
                4.0,
                rgba(
                    if on {
                        0x2a2550
                    } else if hot {
                        0x1f1f2e
                    } else {
                        0x181824
                    },
                    1.0,
                ),
                rgba(if on { VIOLET } else { 0x2c2c3c }, 1.0),
                1.0,
            );
            // The radio mark.
            let (rx, ry) = (r[0] + 9.0, r[1] + 9.0);
            c.circle(rx, ry, 3.5, rgba(0x0e0e16, 1.0), rgba(VIOLET, 1.0), 1.0);
            if on {
                c.circle(rx, ry, 1.8, rgba(VIOLET, 1.0), rgba(0, 0.0), 0.0);
            }
            c.text(
                r[0] + 17.0,
                r[1] + 5.5,
                7.0,
                rgba(0xffffff, 1.0),
                mode_name(mode),
            );
            let about = super::chrome::wrap(5.0, r[2] - 22.0, mode_about(mode));
            for (i, line) in about.iter().take(2).enumerate() {
                c.text(
                    r[0] + 17.0,
                    r[1] + 15.0 + i as f32 * 7.0,
                    5.0,
                    rgba(0x9a9ab0, 1.0),
                    line,
                );
            }
            buttons.push((r, Btn::Collab(CollabAct::Pick(mode))));
            cy += CARD + 3.0;
        }
        let fy = y + h - 22.0;
        c.text(
            x + 8.0,
            fy + 5.0,
            5.0,
            rgba(0x7c7c92, 1.0),
            &Canvas::fit(
                5.0,
                W - 60.0,
                tr!(
                    "then invite friends (F9)",
                    "開始後にフレンドを招待 (F9)",
                    "потом зови друзей (F9)"
                ),
            ),
        );
        let start = tr!("Start", "開始", "Начать");
        let sw = Canvas::text_width(7.0, start) + 22.0;
        let sr = [x + W - sw - 8.0, fy, sw, 15.0];
        let hot = c.hovered(sr[0], sr[1], sr[2], sr[3]);
        c.round_rect(
            [sr[0], sr[1]],
            [sr[2], sr[3]],
            4.0,
            rgba(if hot { 0x9a8cff } else { VIOLET }, 1.0),
            rgba(0, 0.0),
            0.0,
        );
        c.text(sr[0] + 11.0, sr[1] + 4.0, 7.0, rgba(0x0e0e16, 1.0), start);
        buttons.push((sr, Btn::Collab(CollabAct::StartAs(self.session_pick))));
        let close = "x";
        let cr = [x + W - 14.0, y + 5.0, 10.0, 10.0];
        let hot = c.hovered(cr[0], cr[1], cr[2], cr[3]);
        c.text(
            cr[0] + 3.0,
            cr[1] + 1.5,
            7.0,
            rgba(if hot { 0xffffff } else { 0x8a8aa0 }, 1.0),
            close,
        );
        buttons.push((cr, Btn::Collab(CollabAct::Start)));
        self.buttons.extend(buttons);
    }

    /// The others on the timeline, in their colours: the collab parts of the open difficulty on
    /// the ruler, notes by who made them, the notes they have selected, their pointers and
    /// their playheads with their names.
    pub(super) fn draw_collab_timeline(&self, c: &mut Canvas, [x, y, w, h]: [f32; 4], cy: f32) {
        let Some(s) = self.collab.as_ref() else {
            return;
        };
        let (from, to) = (self.view_start, self.view_end());
        let inside = |px: f32| px >= x && px <= x + w;
        // Where we may place no notes, dimmed: all of it while we have nothing to map here,
        // what's outside our parts otherwise.
        let mut veil = |a: f64, b: f64| {
            let (a, b) = (self.x_of(a).max(x), self.x_of(b).min(x + w));
            if b > a {
                c.rect(a, y + RULER, b - a, h - RULER - 1.0, rgba(0x000000, 0.5));
            }
        };
        match s.rights() {
            Rights::NoPart | Rights::NotOurs(_) => veil(from, to),
            Rights::Parts(mut mine) => {
                mine.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut at = from;
                for (a, b) in mine {
                    if a > at {
                        veil(at, a.min(to));
                    }
                    at = at.max(b);
                }
                if at < to {
                    veil(at, to);
                }
            }
            _ => {}
        }
        if let Some(doc) = s.state.documents.iter().find(|d| d.diff == s.sync.open()) {
            for part in &doc.parts {
                if part.to < from || part.from > to {
                    continue;
                }
                let (a, b) = (self.x_of(part.from).max(x), self.x_of(part.to).min(x + w));
                let col = part.assignee.map_or(0x9A9AA8, |who| s.colour(who));
                c.rect(a, y + RULER - 3.0, b - a, 3.0, rgba(col, 0.85));
            }
        }
        // Review comments on the ruler: open ones bright, resolved ones dim.
        for k in s.state.comments.iter().filter(|k| k.diff == s.sync.open()) {
            let kx = self.x_of(k.time);
            if k.time >= from && k.time <= to && inside(kx) {
                let col = if k.resolved { 0x6a6a78 } else { 0xffd24a };
                c.rect(kx - 1.5, y + 1.0, 3.0, RULER - 4.0, rgba(col, 0.95));
            }
        }
        let first = self.ed.chart.objects.partition_point(|o| o.time < from);
        for o in self.ed.chart.objects[first..]
            .iter()
            .take_while(|o| o.time <= to)
        {
            let ox = self.note_x(o.time);
            if let Some(col) = s.author_colour(o.id) {
                c.rect(ox - 4.0, cy + NOTE_R + 2.0, 8.0, 2.0, rgba(col, 1.0));
            }
            if let Some(who) = s.selected_by(o.id) {
                c.ring(ox, cy, NOTE_R + 2.5, rgba(s.colour(who), 0.95), 1.5);
            }
        }
        for (&who, r) in &s.remotes {
            if r.diff != s.sync.open() {
                continue;
            }
            let col = s.colour(who);
            if let Some(t) = r.cursor {
                let cx = self.x_of(t);
                if inside(cx) {
                    c.rect(cx - 0.5, y + RULER, 1.0, h - RULER - 1.0, rgba(col, 0.35));
                }
            }
            let px = self.x_of(r.time);
            if !inside(px) {
                continue;
            }
            c.rect(px - 0.5, y + 1.0, 1.0, h - 2.0, rgba(col, 0.9));
            let name = s.participant(who).map_or("?", |p| p.name.as_str());
            let tw = Canvas::text_width(5.0, name) + 4.0;
            c.rect(px, y + 1.0, tw, 7.0, rgba(col, 0.9));
            c.text(px + 2.0, y + 2.0, 5.0, rgba(0x000000, 1.0), name);
        }
    }

    /// The host's name, for what we tell or ask them.
    fn host_name(&self) -> String {
        self.collab
            .as_ref()
            .and_then(|s| s.participant(s.state.host))
            .map_or_else(
                || tr!("the host", "ホスト", "хост").to_string(),
                |p| p.name.clone(),
            )
    }

    /// What the timeline says about our rights, if anything: a card while we may place no
    /// notes in the open difficulty (or one of our edits was just refused), a chip while we
    /// only look on.
    pub(super) fn rights_card(&self) -> Option<RightsCard> {
        let s = self.collab.as_ref()?;
        let refused = self
            .refused
            .as_ref()
            .filter(|(_, at)| at.elapsed() < REFUSED_FOR)
            .map(|(why, _)| capital(why));
        let host = self.host_name();
        let diff = s.diff_name(s.sync.open()).to_string();
        let ask = || {
            Some(
                if self
                    .asked_host_at
                    .is_some_and(|t| t.elapsed() < ASK_AGAIN_AFTER)
                {
                    (
                        tr!("Asked: see chat", "依頼済み: チャット", "Спросил: чат").to_string(),
                        CollabAct::ShowChat,
                    )
                } else {
                    (
                        tr!("Ask {host}", "{host} に頼む", "Попросить {host}"; [] [host]),
                        CollabAct::AskHost,
                    )
                },
            )
        };
        let card = |title: String, body: String, button| RightsCard {
            title,
            body,
            button,
            card: true,
        };
        let chip = |title: String| RightsCard {
            title,
            body: String::new(),
            button: None,
            card: false,
        };
        let nothing_yet = || {
            tr!(
                "You can't place notes yet",
                "まだノーツを置けません",
                "Ты пока не можешь ставить ноты"
            )
            .to_string()
        };
        Some(match s.rights() {
            Rights::NoPart => card(
                nothing_yet(),
                tr!("In a collab the host gives each mapper a part of the song, and {host} hasn't given you one. Ask for a part, or for everyone to map anywhere.", "コラボではホストが各マッパーに曲のパートを割り当てます。{host} はまだあなたにパートを割り当てていません。パートか、全員がどこでもマッピングできる設定を頼んでください。", "В коллабе хост выдаёт каждому мапперу часть песни, а {host} тебе её ещё не дал(а). Попроси часть или разрешить всем маппить где угодно."; [] [host]),
                ask(),
            ),
            Rights::NotOurs(None) => card(
                nothing_yet(),
                tr!("Here the host gives each mapper a difficulty, and {host} hasn't given you one. Ask for one: it opens here once it's yours.", "ここではホストが各マッパーに難易度を割り当てます。{host} はまだあなたに割り当てていません。頼んでください。割り当てられるとここで開きます。", "Тут хост выдаёт каждому мапперу сложность, а {host} тебе её ещё не дал(а). Попроси: как только она твоя, она откроется здесь."; [] [host]),
                ask(),
            ),
            Rights::NotOurs(Some(own)) => {
                let open = s
                    .state
                    .documents
                    .iter()
                    .find(|d| d.owner == Some(s.me))
                    .map(|d| d.diff);
                card(
                    tr!("{diff} isn't yours", "{diff} はあなたの担当ではありません", "{diff} не твоя"; [] [diff]),
                    tr!("You map {own}: open it to place notes. Here you can look and chat.", "あなたの担当は {own} です。開くとノーツを置けます。ここでは見ることとチャットができます。", "Ты маппишь {own}: открой её, чтобы ставить ноты. Тут можно смотреть и писать в чат."; [] [own]),
                    open.map(|d| {
                        (
                            tr!("Open {own}", "{own} を開く", "Открыть {own}"; [] [own]),
                            CollabAct::OpenDiff(d),
                        )
                    }),
                )
            }
            Rights::ReadOnly if refused.is_some() => {
                let role = match s.participant(s.me).map(|p| p.role) {
                    Some(Role::Modder) => tr!("a modder", "モッダー", "моддер"),
                    _ => tr!("a viewer", "閲覧者", "зритель"),
                };
                card(
                    tr!(
                        "You can't place notes here",
                        "ここではノーツを置けません",
                        "Тут ты не можешь ставить ноты"
                    )
                    .to_string(),
                    tr!("You're in as {role}: you chat and leave notes, only mappers place them. Ask {host} to make you a mapper.", "あなたは{role}として参加しています。チャットとコメントはできますが、ノーツを置けるのはマッパーだけです。{host} にマッパーにしてもらってください。", "Ты тут {role}: пишешь в чат и замечания, ноты ставят только мапперы. Попроси {host} сделать тебя маппером."; [] [role, host]),
                    ask(),
                )
            }
            Rights::ReadOnly => chip(
                tr!(
                    "View only: no notes",
                    "閲覧のみ: ノーツ不可",
                    "Только просмотр: без нот"
                )
                .to_string(),
            ),
            Rights::Locked if refused.is_some() => card(
                tr!("{diff} is locked", "{diff} はロックされています", "{diff} закрыта"; [] [diff]),
                tr!("The host locked it: only {host} edits it now.", "ホストがロックしました。今は {host} だけが編集できます。", "Хост закрыл её: сейчас её правит только {host}."; [] [host]),
                None,
            ),
            Rights::Locked => {
                chip(tr!("{diff} is locked", "{diff} はロック中", "{diff} закрыта"; [] [diff]))
            }
            // We map here, but that edit wasn't ours to make: why, and where we may.
            rights => card(
                refused?,
                match rights {
                    Rights::Parts(_) => rights_text(s, self.end_ms()).map(|(t, _)| t),
                    _ => None,
                }
                .unwrap_or_default(),
                None,
            ),
        })
    }

    /// Asks the host in the chat for something to map, once a while.
    fn ask_host(&mut self) {
        if self
            .asked_host_at
            .is_some_and(|t| t.elapsed() < ASK_AGAIN_AFTER)
        {
            return;
        }
        let Some(text) = self.ask_line() else {
            return;
        };
        // Not connected: `say` tells so, and we may ask again once we are.
        let connected = self.link.is_some();
        self.say(Say::Chat, &text);
        if connected {
            let host = self.host_name();
            self.asked_host_at = Some(Instant::now());
            self.status = tr!("asked {host} in the session chat", "セッションのチャットで {host} に頼みました", "попросил(а) {host} в чате сессии"; [] [host]);
        }
    }

    /// The chat line that asks the host for what we lack to map here (`None`: nothing to ask).
    pub(super) fn ask_line(&self) -> Option<String> {
        let s = self.collab.as_ref()?;
        let host = self.host_name();
        Some(match s.rights() {
            Rights::NoPart => {
                tr!("{host}, can you give me a part to map? Or let everyone map anywhere", "{host}さん、マッピングするパートをもらえますか？それとも全員どこでもマッピングできるようにしてもらえますか？", "{host}, дай мне часть, чтобы маппить? Или разреши всем маппить где угодно"; [] [host])
            }
            Rights::NotOurs(None) => {
                tr!("{host}, can you give me a difficulty to map?", "{host}さん、マッピングする難易度をもらえますか？", "{host}, дай мне сложность, чтобы маппить?"; [] [host])
            }
            Rights::ReadOnly => {
                tr!("{host}, can you make me a mapper? I'd like to place notes", "{host}さん、マッパーにしてもらえますか？ノーツを置きたいです", "{host}, сделай меня маппером? Хочу ставить ноты"; [] [host])
            }
            _ => return None,
        })
    }

    /// The card over the timeline that says why we can't place notes here and what to do about
    /// it (it shakes when an edit is refused), or the chip in the lane's corner while we only
    /// look on. A click on it opens who maps what; its button does what it says.
    pub(super) fn draw_rights_card(&mut self, c: &mut Canvas, [x, y, w, h]: [f32; 4]) {
        let Some(card) = self.rights_card() else {
            return;
        };
        let lane = y + RULER + STRIP;
        if !card.card {
            let cw = Canvas::text_width(5.5, &card.title) + 18.0;
            let r = [x + w - cw - 4.0, lane + 3.0, cw, 11.0];
            c.round_rect(
                [r[0], r[1]],
                [r[2], r[3]],
                3.0,
                rgba(0x241c0c, 0.92),
                rgba(AMBER, 0.8),
                1.0,
            );
            padlock(c, r[0] + 7.0, r[1] + 5.5, 0.8, AMBER);
            c.text(r[0] + 12.0, r[1] + 2.8, 5.5, rgba(AMBER, 1.0), &card.title);
            self.buttons.push((r, Btn::Collab(CollabAct::ShowWork)));
            return;
        }
        let cw = (w - 24.0).min(420.0);
        let button = card.button.map(|(label, act)| {
            let bw = Canvas::text_width(6.5, &label) + 18.0;
            (label, act, bw)
        });
        let text_w = cw - 32.0 - button.as_ref().map_or(0.0, |b| b.2 + 10.0);
        let mut lines = super::chrome::wrap(5.5, text_w, &card.body);
        lines.retain(|l| !l.is_empty());
        lines.truncate(3);
        let ch = 24.0 + lines.len().max(1) as f32 * 7.5;
        let shake = self
            .refused
            .as_ref()
            .map(|(_, at)| at.elapsed().as_secs_f32())
            .filter(|&t| t < SHAKE_FOR);
        let mut cx = x + (w - cw) / 2.0;
        if let Some(t) = shake {
            cx += (t * 45.0).sin() * 4.0 * (1.0 - t / SHAKE_FOR);
        }
        let cy = lane + ((y + h - lane - ch) / 2.0).max(2.0);
        c.round_rect(
            [cx + 2.0, cy + 3.0],
            [cw, ch],
            4.0,
            rgba(0x000000, 0.5),
            rgba(0, 0.0),
            0.0,
        );
        let hot = c.hovered(cx, cy, cw, ch);
        let fill = if shake.is_some() {
            0x3a2c10
        } else if hot {
            0x231c12
        } else {
            0x1b1610
        };
        c.round_rect(
            [cx, cy],
            [cw, ch],
            4.0,
            rgba(fill, 0.97),
            rgba(AMBER, 1.0),
            if shake.is_some() { 1.5 } else { 1.0 },
        );
        c.rect(cx + 1.0, cy + 1.0, 2.5, ch - 2.0, rgba(AMBER, 1.0));
        padlock(c, cx + 15.0, cy + ch / 2.0, 1.5, AMBER);
        c.text(
            cx + 26.0,
            cy + 6.0,
            7.5,
            rgba(0xffffff, 1.0),
            &Canvas::fit(7.5, text_w, &card.title),
        );
        for (i, l) in lines.iter().enumerate() {
            c.text(
                cx + 26.0,
                cy + 18.0 + i as f32 * 7.5,
                5.5,
                rgba(0xd8d2c4, 1.0),
                l,
            );
        }
        self.buttons
            .push(([cx, cy, cw, ch], Btn::Collab(CollabAct::ShowWork)));
        if let Some((label, act, bw)) = button {
            let r = [cx + cw - bw - 8.0, cy + (ch - 15.0) / 2.0, bw, 15.0];
            let hot = c.hovered(r[0], r[1], r[2], r[3]);
            c.round_rect(
                [r[0], r[1]],
                [r[2], r[3]],
                4.0,
                rgba(if hot { 0xffd894 } else { AMBER }, 1.0),
                rgba(0, 0.0),
                0.0,
            );
            c.text(r[0] + 9.0, r[1] + 4.0, 6.5, rgba(0x1a1408, 1.0), &label);
            self.buttons.push((r, Btn::Collab(act)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::collab_panel::ARMED_FOR;
    use super::super::{Keys, Layout, Mode as Layer, inside};
    use super::*;
    use crate::editor::collab::session::tests::session;
    use taiko_proto::mapping::MapDown;
    use winit::keyboard::KeyCode;

    fn view(in_session: bool) -> View {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "taiko-rs-editor-collab-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("map.osu");
        std::fs::write(&path, crate::editor::chart::tests::MAP).unwrap();
        let mut v = View::open(path, 0).unwrap();
        if in_session {
            let (s, mut ed) = session();
            ed.path = v.ed.path.clone();
            v.ed = ed;
            v.collab = Some(Box::new(s));
        }
        v.layout = Layout::new(853.0, Layer::Compose, false);
        v.view_start = 0.0;
        v.ms_per_px = 10.0;
        v
    }

    fn draw(v: &mut View) -> Canvas {
        let mut c = Canvas::default();
        c.clear(853.0);
        c.audit = true;
        v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
        c
    }

    fn has_text(c: &Canvas, s: &str) -> bool {
        c.texts.iter().any(|(_, t)| t.contains(s))
    }

    /// `s` in the drawn text, lines wrapped or not.
    fn has_words(c: &Canvas, s: &str) -> bool {
        let all: Vec<&str> = c.texts.iter().map(|(_, t)| t.as_str()).collect();
        all.join(" ").contains(s)
    }

    fn collab_buttons(v: &View) -> Vec<([f32; 4], CollabAct)> {
        v.buttons
            .iter()
            .filter_map(|(r, b)| match b {
                Btn::Collab(a) => Some((*r, *a)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn editing_alone_shows_nothing_of_a_session() {
        let mut v = view(false);
        let c = draw(&mut v);
        assert!(!has_text(&c, "Mapping session"));
        assert!(collab_buttons(&v).is_empty());
    }

    #[test]
    fn the_others_show_on_the_timeline_and_a_click_follows_them() {
        let mut v = view(true);
        let id = v.ed.chart.objects[1].id;
        let s = v.collab.as_mut().unwrap();
        let now = s.now();
        s.handle(
            &mut v.ed,
            MapDown::Presence {
                who: 2,
                diff: 0,
                time: 1500.0,
                cursor: Some(2000.0),
                selection: vec![id],
            },
            now,
        );
        // The panel is shut: only the menu bar's button, nothing over the preview.
        let c = draw(&mut v);
        assert!(has_text(&c, "Mapping session · 3"), "on the button");
        assert!(!has_text(&c, "host (you)"));
        let acts: Vec<CollabAct> = collab_buttons(&v).iter().map(|r| r.1).collect();
        assert_eq!(acts, vec![CollabAct::Start]);
        assert!(collab_buttons(&v)[0].0[1] < 14.0, "up in the menu bar");
        v.press(Btn::Collab(CollabAct::Start), Keys::default(), None);
        let c = draw(&mut v);
        assert!(has_text(&c, "host (you)"));
        assert!(has_text(&c, "anna"), "in the panel and on their playhead");
        assert!(has_text(&c, "Guest difficulties"), "the kind of session");
        // The tabs; everyone but us can be followed, and the host has a say over each of them;
        // the colour switch, and ending the session.
        let rows = collab_buttons(&v);
        let acts: Vec<CollabAct> = rows.iter().map(|r| r.1).collect();
        for a in [
            CollabAct::Tab(Tab::People),
            CollabAct::Tab(Tab::Work),
            CollabAct::Tab(Tab::Chat),
            CollabAct::Tab(Tab::Notes),
            CollabAct::Follow(2),
            CollabAct::Role(2),
            CollabAct::Kick(2),
            CollabAct::Follow(3),
            CollabAct::Role(3),
            CollabAct::Kick(3),
            CollabAct::ByAuthor,
        ] {
            assert!(acts.contains(&a), "{a:?} in {acts:?}");
        }
        assert!(!acts.contains(&CollabAct::Follow(1)), "not ourselves");
        // The panel hangs under the mode bar, clear of its buttons (undo, redo, save) and of
        // the preview, above the timeline, on the screen.
        let [wx, wy, ww, wh] = v.session_win;
        let [_, my, _, mh] = v.layout.modes;
        let [px, py, pw, ph] = v.layout.preview;
        assert!(wy >= my + mh, "under the mode bar");
        assert!(wy + wh <= v.layout.timeline[1], "above the timeline");
        assert!(wx >= px + pw, "beside the preview");
        assert!(wx >= 0.0 && wx + ww <= 853.0);
        for ([x, y, w, h], a) in &rows[1..] {
            assert!(
                *x >= wx && x + w <= wx + ww && *y >= wy && y + h <= wy + wh,
                "{a:?} in the panel"
            );
        }
        assert!(py >= 0.0 && ph > 0.0);
        v.press(Btn::Collab(CollabAct::Follow(2)), Keys::default(), None);
        draw(&mut v);
        assert_eq!(v.ed.time, 1500.0, "the playhead keeps to theirs");
        v.press(Btn::Collab(CollabAct::Follow(2)), Keys::default(), None);
        assert_eq!(
            v.collab.as_ref().unwrap().follow,
            None,
            "pressed again: stop"
        );
        v.press(Btn::Collab(CollabAct::ByAuthor), Keys::default(), None);
        assert!(v.collab.as_ref().unwrap().by_author);
    }

    #[test]
    fn the_others_edits_show_in_the_preview_without_an_edit_of_ours() {
        use taiko_proto::mapping::{MapOp, Obj, Sequenced};
        let mut v = view(true);
        draw(&mut v);
        let notes = |v: &View| v.game.as_ref().map_or(0, |g| g.map().notes.len());
        let before = notes(&v);
        assert!(before > 0 && v.stale.is_none(), "the preview is built");
        let op = MapOp::InsertObjects(vec![Obj {
            id: (2 << 40) | 1,
            line: "256,192,3000,1,0,0:0:0:0:".into(),
            fake: false,
            group: None,
        }]);
        let down = |seq: u64| {
            LinkEvent::Down(Box::new(MapDown::Op(Sequenced {
                seq,
                author: 2,
                epoch: 2,
                client_seq: seq,
                diff: Some(0),
                op: op.clone(),
            })))
        };
        v.take_link_events(vec![down(1)], Instant::now());
        assert!(v.ed.chart.objects.iter().any(|o| o.time == 3000.0));
        assert!(v.stale.is_some(), "the preview is behind the chart");
        // Their drags come many times a second: the preview catches up a moment later, as
        // during a drag of ours.
        draw(&mut v);
        assert_eq!(
            notes(&v),
            before,
            "not rebuilt on every line from the server"
        );
        v.stale = Some(Instant::now() - Duration::from_millis(200));
        draw(&mut v);
        assert_eq!(notes(&v), before + 1, "their note is in the preview");
        assert!(v.stale.is_none());
        // An edit of ours right after theirs shows at once.
        v.take_link_events(vec![down(2)], Instant::now());
        v.mark_stale();
        draw(&mut v);
        assert!(v.stale.is_none(), "ours is never held back");
    }

    #[test]
    fn a_session_is_offered_only_by_a_server_that_runs_them() {
        let mut v = view(false);
        let c = draw(&mut v);
        assert!(!has_text(&c, "Mapping session"));
        v.sessions = true;
        let c = draw(&mut v);
        assert!(has_text(&c, "Mapping session"), "a button in the menu bar");
        let buttons = collab_buttons(&v);
        assert_eq!(buttons.len(), 1);
        assert!(
            buttons[0].0[1] < 14.0,
            "up in the menu bar, not over the preview"
        );
        // Pressed: the session window, with the kinds of session to pick from.
        v.press(Btn::Collab(CollabAct::Start), Keys::default(), None);
        let c = draw(&mut v);
        assert!(has_text(&c, "Map together"));
        assert!(has_text(&c, "Guest difficulties"));
        let acts: Vec<CollabAct> = collab_buttons(&v).iter().map(|r| r.1).collect();
        assert_eq!(
            acts,
            vec![
                CollabAct::Start,
                CollabAct::Pick(Mode::Collab),
                CollabAct::Pick(Mode::Guest),
                CollabAct::Pick(Mode::Review),
                CollabAct::StartAs(Mode::Collab),
                CollabAct::Start,
            ]
        );
        v.press(
            Btn::Collab(CollabAct::Pick(Mode::Review)),
            Keys::default(),
            None,
        );
        assert_eq!(v.take_session_request(), None, "nothing started yet");
        draw(&mut v);
        let start = collab_buttons(&v)
            .into_iter()
            .find(|(_, a)| matches!(a, CollabAct::StartAs(_)))
            .unwrap();
        assert_eq!(start.1, CollabAct::StartAs(Mode::Review), "the kind picked");
        v.press(Btn::Collab(start.1), Keys::default(), None);
        assert_eq!(v.take_session_request(), Some(Mode::Review));
        assert_eq!(v.take_session_request(), None, "taken once");
        draw(&mut v);
        assert_eq!(collab_buttons(&v).len(), 1, "the window is closed again");
    }

    #[test]
    fn starting_collab_saves_effects_on_the_open_tko_and_keeps_them_when_switching() {
        use crate::editor::chart::tests::MAP;
        use crate::editor::collab::connect::{Connecting, HostSet};
        use crate::editor::keyframes::Subject;
        use crate::tko::{
            clips::{Clip, Target},
            format,
            gimmick::FieldProp,
            graph::Kind,
            track::Ease,
        };

        let mut v = view(false);
        let original = v.ed.path.clone();
        let dir = original.parent().unwrap();
        let other = dir.join("easy.osu");
        std::fs::write(&other, MAP.replace("Version:Oni", "Version:Easy")).unwrap();
        let tko = v.ed.make_tko().unwrap();
        v.mode = Layer::Effects;
        let node = v.ed.add_node(Kind::OnBeat, 10.0, 20.0).unwrap();
        v.n_sel = Some(node);
        v.n_typing = Some((0, "4".into()));
        for _ in 0..2 {
            v.key(
                KeyCode::KeyS,
                false,
                Keys {
                    ctrl: true,
                    ..Keys::default()
                },
                None,
            );
        }
        let saved = format::read(&std::fs::read_to_string(&tko).unwrap())
            .unwrap()
            .gimmick;
        assert_eq!(saved.graph.node(node).unwrap().p[0], 4.0);
        assert!(!v.ed.modified());
        assert!(v.ed.key_here(Subject::Field(FieldProp::Zoom), 750.0, Ease::Linear));
        assert_eq!(
            v.ed.add_clips(vec![Clip::new(Target::Shake, 1000.0, 2000.0)])
                .len(),
            1
        );
        let fake = v.ed.place_note(1250.0, true, true).unwrap();
        v.ed.selection.insert(fake);
        let group = v.ed.motion_group().unwrap();
        assert!(v.ed.set_path_preset(group, 0));
        let expected = format::read(&v.ed.chart.to_text().unwrap())
            .unwrap()
            .gimmick;
        assert_ne!(saved, expected, "there are effects that still need saving");
        assert_eq!(expected.fakes[0].group, Some(group as u16 + 1));

        v.press(
            Btn::Collab(CollabAct::StartAs(Mode::Collab)),
            Keys::default(),
            None,
        );
        assert_eq!(v.take_session_request(), Some(Mode::Collab));
        assert!(!v.ed.modified());
        let set = HostSet::read(dir, Some(&v.ed.path)).unwrap();
        let mut state = crate::editor::collab::session::tests::state();
        state.mode = Mode::Collab;
        for (doc, name) in state.documents.iter_mut().zip(set.descriptor().diffs) {
            doc.name = name;
        }
        let mut connecting = Connecting::host(set, Some(&v.ed.path));
        connecting
            .take(LinkEvent::Joined {
                session: state.session,
                me: 1,
                epoch: 1,
                needs: Vec::new(),
                done: 0,
            })
            .unwrap();
        connecting
            .take(LinkEvent::Down(Box::new(MapDown::State(state))))
            .unwrap();
        connecting
            .take(LinkEvent::Down(Box::new(MapDown::SnapshotWanted {
                seq: 0,
            })))
            .unwrap();
        let ready = connecting.ready().unwrap().unwrap();
        assert_eq!(ready.open, 1);
        assert_eq!(ready.path, tko);
        let (sync, ed) = Sync::join(
            &ready.data,
            ready.seq,
            ready.me,
            ready.epoch,
            ready.open,
            ready.path,
        )
        .unwrap();
        let effects = |v: &View| {
            format::read(&v.ed.chart.to_text().unwrap())
                .unwrap()
                .gimmick
        };
        v.ed = ed;
        v.collab = Some(Box::new(Session::new(sync, ready.state, ready.me)));
        assert_eq!(effects(&v), expected);
        v.open_session_diff(0);
        assert_eq!(v.ed.path, other);
        v.open_session_diff(1);
        assert_eq!(v.ed.path, tko);
        assert_eq!(effects(&v), expected);
        assert_eq!(std::fs::read_to_string(&original).unwrap(), MAP);

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saving_after_switching_difficulties_includes_unconfirmed_effect_edits() {
        let mut v = view(true);
        v.collab
            .as_mut()
            .unwrap()
            .sync
            .set_gimmick_for_tests(1, Default::default());
        v.open_session_diff(1);
        let tko = v.ed.path.clone();
        assert!(v.ed.add_mark(2250.0));
        v.open_session_diff(0);
        assert_eq!(v.collab.as_ref().unwrap().sync.pending(), 1);
        v.run(super::super::cmd::Cmd::Save, None);
        let saved = crate::editor::chart::Chart::read(&tko).unwrap();
        assert_eq!(saved.gimmick.unwrap().marks[0].time, 2250.0);
        std::fs::remove_dir_all(tko.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_save_error_blocks_starting_collab() {
        let mut v = view(false);
        let tko = v.ed.make_tko().unwrap();
        let initial = std::fs::read(&tko).unwrap();
        let backup = crate::editor::chart::backup_of(&tko);
        std::fs::create_dir(&backup).unwrap();
        v.ed.add_mark(1250.0);
        v.press(
            Btn::Collab(CollabAct::StartAs(Mode::Collab)),
            Keys::default(),
            None,
        );
        assert_eq!(v.take_session_request(), None);
        assert!(
            v.status.contains("can't save") && v.status.contains("map.tko.bak"),
            "{}",
            v.status
        );
        assert!(v.ed.modified());
        assert_eq!(std::fs::read(&tko).unwrap(), initial);
        std::fs::remove_dir_all(tko.parent().unwrap()).unwrap();
    }

    #[test]
    fn leaving_and_rejoining_keeps_the_tko_from_before_the_session_overwrites_it() {
        use crate::editor::{chart::tests::MAP, collab::host_snapshot};
        use crate::tko::format;

        let mut v = view(false);
        let plain = v.ed.path.clone();
        let dir = plain.parent().unwrap();
        let tko = v.ed.make_tko().unwrap();
        v.ed.add_mark(1250.0);
        v.ed.save().unwrap();
        let local = std::fs::read(&tko).unwrap();
        let empty = format::write(
            &MAP.replace("Version:Oni", "Version:Oni (tko)"),
            &Default::default(),
        )
        .unwrap();
        let mut state = crate::editor::collab::session::tests::state();
        state.documents[1].name = "Oni (tko)".into();
        let snapshot =
            host_snapshot(&[("Oni".into(), MAP.into()), ("Oni (tko)".into(), empty)]).unwrap();
        let (sync, ed) = Sync::join(&snapshot, 0, 1, 1, 0, plain.clone()).unwrap();
        v.ed = ed;
        v.collab = Some(Box::new(Session::new(sync, state.clone(), 1)));
        v.run(super::super::cmd::Cmd::Leave, None);
        assert!(v.take_exit(), "{}", v.status);
        let backup = dir
            .join(".collab-backup")
            .join(state.session.to_string())
            .join("map.tko");
        assert_eq!(std::fs::read(&backup).unwrap(), local);
        let saved = format::read(&std::fs::read_to_string(&tko).unwrap())
            .unwrap()
            .gimmick;
        assert!(saved.marks.is_empty(), "the session's version is written");

        let (sync, ed) = Sync::join(&snapshot, 0, 1, 2, 1, tko.clone()).unwrap();
        v.ed = ed;
        v.collab = Some(Box::new(Session::new(sync, state, 1)));
        v.ed.add_mark(3000.0);
        v.run(super::super::cmd::Cmd::Leave, None);
        assert!(v.take_exit(), "{}", v.status);
        assert_eq!(std::fs::read(&backup).unwrap(), local);
        let saved = format::read(&std::fs::read_to_string(&tko).unwrap())
            .unwrap()
            .gimmick;
        assert_eq!(saved.marks[0].time, 3000.0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_session_window_closes_on_esc_and_on_a_click_elsewhere_but_not_on_itself() {
        let mut v = view(false);
        v.open_session_window();
        assert!(!v.picking_mode, "not on a server without sessions");
        v.sessions = true;
        draw(&mut v);
        v.open_session_window();
        draw(&mut v);
        let [x, y, w, h] = v.session_win;
        assert!(w > 0.0 && h > 0.0);
        // A click on the window's empty space keeps it open and does nothing under it.
        v.mouse_down(x + 3.0, y + h - 3.0, Keys::default(), None);
        assert!(v.picking_mode);
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!(!v.picking_mode, "Esc closes it");
        v.press(Btn::Collab(CollabAct::Start), Keys::default(), None);
        draw(&mut v);
        let [px, py, pw, ph] = v.layout.preview;
        v.mouse_down(px + 10.0, py + ph - 10.0, Keys::default(), None);
        assert!(!v.picking_mode, "a click elsewhere closes it");
        assert!(pw > 0.0);
    }

    #[test]
    fn a_lost_connection_is_resumed_later_and_the_end_of_the_session_leaves_the_chart() {
        let mut v = view(true);
        v.relink = Some(Relink {
            server: "127.0.0.1:9".into(),
            token: "t".into(),
            session: 9,
            epoch: 1,
            retry_at: None,
        });
        let now = Instant::now();
        let out = v.take_link_events(vec![LinkEvent::Lost("reset".into())], now);
        assert!(out.is_empty());
        assert!(v.status.contains("reset"), "{}", v.status);
        assert_eq!(v.relink.as_ref().unwrap().retry_at, Some(now + RETRY));
        let c = draw(&mut v);
        assert!(has_text(&c, "Offline · 0 unsent"));
        // Asked for our snapshot at our seq: it goes back.
        let seq = v.collab.as_ref().unwrap().sync.last_seq();
        let wanted = LinkEvent::Down(Box::new(MapDown::SnapshotWanted { seq }));
        let out = v.take_link_events(vec![wanted], now);
        assert!(matches!(out[..], [MapUp::Snapshot { .. }]));
        let objects = v.ed.chart.objects.len();
        let closed = LinkEvent::Down(Box::new(MapDown::Closed("bye".into())));
        v.take_link_events(vec![closed], now);
        // A resume the server refuses (the session went with a restart) ends it the same way.
        let mut w = view(true);
        w.take_link_events(vec![LinkEvent::Refused("no such session".into())], now);
        assert!(w.collab.is_none() && w.status.contains("no such session"));
        assert!(v.collab.is_none() && v.relink.is_none());
        assert!(v.status.contains("bye"), "{}", v.status);
        assert_eq!(v.ed.chart.objects.len(), objects, "the chart stays");
        v.ed.place_hit(8000.0, false).unwrap();
        assert!(v.ed.history.take_outgoing().is_empty(), "edits stay here");
    }

    #[test]
    fn the_hosts_buttons_ask_the_server_and_only_for_the_host() {
        let mut v = view(true);
        let cmd = |v: &View, a| v.host_cmd(a);
        assert_eq!(
            cmd(&v, CollabAct::Role(2)),
            Some(HostCmd::Role {
                who: 2,
                role: Role::Modder
            })
        );
        assert_eq!(
            cmd(&v, CollabAct::Role(3)),
            Some(HostCmd::Role {
                who: 3,
                role: Role::Viewer
            })
        );
        assert_eq!(cmd(&v, CollabAct::Kick(3)), Some(HostCmd::Kick(3)));
        // Any difficulty to any mapper, or to nobody.
        assert_eq!(
            cmd(
                &v,
                CollabAct::GiveDiff {
                    diff: 0,
                    to: Some(2)
                }
            ),
            Some(HostCmd::AssignDiff {
                diff: 0,
                owner: Some(2)
            })
        );
        assert_eq!(
            cmd(&v, CollabAct::GiveDiff { diff: 1, to: None }),
            Some(HostCmd::AssignDiff {
                diff: 1,
                owner: None
            })
        );
        assert_eq!(
            cmd(&v, CollabAct::Lock(1)),
            Some(HostCmd::Lock {
                diff: 1,
                locked: true,
                accepted: false
            })
        );
        assert_eq!(
            cmd(&v, CollabAct::Final(1)),
            Some(HostCmd::Lock {
                diff: 1,
                locked: true,
                accepted: true
            })
        );
        // A final difficulty is reopened, or unlocked, back to plain.
        let d = &mut v.collab.as_mut().unwrap().state.documents[1];
        (d.locked, d.accepted) = (true, true);
        for a in [CollabAct::Final(1), CollabAct::Lock(1)] {
            assert_eq!(
                cmd(&v, a),
                Some(HostCmd::Lock {
                    diff: 1,
                    locked: false,
                    accepted: false
                })
            );
        }
        assert_eq!(cmd(&v, CollabAct::Close), Some(HostCmd::Close));
        // With no notes selected, a part runs from the playhead to the end of the song: an
        // empty song splits by moving the playhead and giving each mapper theirs in turn.
        v.ed.time = 1000.0;
        let end = v.end_ms();
        assert_eq!(
            cmd(&v, CollabAct::GivePart(2)),
            Some(HostCmd::Parts {
                diff: 0,
                parts: vec![Part {
                    from: 1000.0,
                    to: end.max(1000.0) + 1.0,
                    assignee: Some(2)
                }]
            })
        );
        v.give_pick = Some(GivePick::Part);
        v.press(Btn::Collab(CollabAct::GivePart(2)), Keys::default(), None);
        assert!(
            v.status.contains("anna maps 0:01 to the end"),
            "{}",
            v.status
        );
        assert_eq!(
            v.give_pick, None,
            "the list of names shuts once one is picked"
        );
        // With notes selected: from the first to the last of them.
        let (a, b) = (&v.ed.chart.objects[0], &v.ed.chart.objects[2]);
        let (ta, tb) = (a.time, b.time);
        v.ed.selection = [a.id, b.id].into_iter().collect();
        let parts = vec![Part {
            from: ta,
            to: tb + 1.0,
            assignee: Some(2),
        }];
        assert_eq!(
            cmd(&v, CollabAct::GivePart(2)),
            Some(HostCmd::Parts {
                diff: 0,
                parts: parts.clone()
            })
        );
        // A part taken back: gone, or open to everyone while everyone maps anywhere.
        v.collab.as_mut().unwrap().state.documents[0].parts = parts.clone();
        assert_eq!(
            cmd(&v, CollabAct::RemovePart(0)),
            Some(HostCmd::Parts {
                diff: 0,
                parts: Vec::new()
            })
        );
        v.collab.as_mut().unwrap().state.documents[0].parts = freed(&parts, true);
        let given = freed(&parts, true)
            .iter()
            .position(|p| p.assignee.is_some())
            .unwrap() as u32;
        assert_eq!(
            cmd(&v, CollabAct::RemovePart(given)),
            Some(HostCmd::Parts {
                diff: 0,
                parts: freed(&[], true)
            })
        );
        assert_eq!(
            cmd(&v, CollabAct::RemovePart(0)),
            None,
            "an open part isn't taken back"
        );
        // Not the host: none of it, and the buttons aren't drawn.
        v.collab.as_mut().unwrap().me = 2;
        assert_eq!(cmd(&v, CollabAct::Kick(3)), None);
        v.picking_mode = true;
        draw(&mut v);
        assert!(!collab_buttons(&v).iter().any(|b| b.1 == CollabAct::Kick(3)));
        assert!(
            collab_buttons(&v)
                .iter()
                .any(|b| b.1 == CollabAct::Follow(3))
        );
    }

    #[test]
    fn a_session_difficulty_opens_here_and_our_edits_go_to_it() {
        let mut v = view(true);
        v.picking_mode = true;
        v.collab.as_mut().unwrap().tab = Tab::Work;
        let c = draw(&mut v);
        assert!(has_text(&c, "open here"), "Oni, the open one");
        let acts: Vec<CollabAct> = collab_buttons(&v).iter().map(|r| r.1).collect();
        assert!(acts.contains(&CollabAct::OpenDiff(1)));
        assert!(!acts.contains(&CollabAct::OpenDiff(0)), "not the open one");
        v.ed.time = 1234.0;
        v.press(Btn::Collab(CollabAct::OpenDiff(1)), Keys::default(), None);
        let s = v.collab.as_mut().unwrap();
        assert_eq!(s.sync.open(), 1);
        assert!(
            v.status.contains("Anna's Muzukashii is open"),
            "{}",
            v.status
        );
        assert_eq!(v.ed.time, 1234.0, "the playhead stays where it was");
        assert!(v.stale.is_some(), "the preview rebuilds on it");
        assert!(
            v.ed.path.to_string_lossy().contains("Muzukashii"),
            "saved to its own file: {:?}",
            v.ed.path
        );
        // An edit there goes out as an edit of that difficulty.
        v.ed.place_hit(8000.0, false).unwrap();
        let s = v.collab.as_mut().unwrap();
        s.sync.collect(&mut v.ed);
        let out = s.sync.outgoing(0.0, false);
        assert!(
            matches!(out[..], [MapUp::Op { diff: Some(1), .. }]),
            "{out:?}"
        );
        // And back: the first one as the session has it.
        v.press(Btn::Collab(CollabAct::OpenDiff(0)), Keys::default(), None);
        assert_eq!(v.collab.as_ref().unwrap().sync.open(), 0);
        assert!(!v.ed.chart.objects.iter().any(|o| o.time == 8000.0));
    }

    #[test]
    fn a_guest_given_a_difficulty_finds_it_open() {
        let mut v = view(true);
        let s = v.collab.as_mut().unwrap();
        s.me = 2;
        s.state.documents[1].owner = None;
        assert!(!s.rights().edits(), "anna maps nothing in Oni");
        let mut given = s.state.clone();
        given.documents[1].owner = Some(2);
        v.take_link_events(
            vec![LinkEvent::Down(Box::new(MapDown::State(given.clone())))],
            Instant::now(),
        );
        let s = v.collab.as_ref().unwrap();
        assert_eq!(s.sync.open(), 1, "the editor went to it");
        assert!(s.rights().edits());
        assert!(
            v.status.contains("host gave you Anna's Muzukashii"),
            "{}",
            v.status
        );
        // Given again (the same state): nothing new, nothing moves.
        v.press(Btn::Collab(CollabAct::OpenDiff(0)), Keys::default(), None);
        v.take_link_events(
            vec![LinkEvent::Down(Box::new(MapDown::State(given)))],
            Instant::now(),
        );
        assert_eq!(v.collab.as_ref().unwrap().sync.open(), 0);
        // Where we already map, a new difficulty only says so.
        let mut v = view(true);
        let s = v.collab.as_mut().unwrap();
        s.me = 2;
        s.state.documents[1].owner = None;
        s.state.mode = Mode::Collab;
        s.state.documents[0].parts = freed(&[], true);
        let mut more = s.state.clone();
        more.documents[1].owner = Some(2);
        v.take_link_events(
            vec![LinkEvent::Down(Box::new(MapDown::State(more)))],
            Instant::now(),
        );
        assert_eq!(v.collab.as_ref().unwrap().sync.open(), 0, "we stay");
        assert!(v.status.contains("open it in Difficulties"), "{}", v.status);
    }

    #[test]
    fn kicking_and_ending_the_session_ask_twice() {
        let mut v = view(true);
        v.picking_mode = true;
        v.press(Btn::Collab(CollabAct::Kick(3)), Keys::default(), None);
        assert!(
            matches!(v.armed, Some((Armed::Kick(3), _))),
            "armed, not sent"
        );
        let c = draw(&mut v);
        assert!(has_text(&c, "Sure?"));
        // Another button in between: that one arms instead.
        v.press(Btn::Collab(CollabAct::Kick(2)), Keys::default(), None);
        assert!(matches!(v.armed, Some((Armed::Kick(2), _))));
        v.press(Btn::Collab(CollabAct::Kick(2)), Keys::default(), None);
        assert_eq!(v.armed, None, "the second click goes through");
        // Too late: it asks again.
        v.press(Btn::Collab(CollabAct::Close), Keys::default(), None);
        v.armed = Some((
            Armed::Close,
            Instant::now() - ARMED_FOR - Duration::from_millis(1),
        ));
        v.press(Btn::Collab(CollabAct::Close), Keys::default(), None);
        assert!(matches!(v.armed, Some((Armed::Close, _))), "armed again");
        v.press(Btn::Collab(CollabAct::Close), Keys::default(), None);
        assert_eq!(v.armed, None);
        // Shutting the panel forgets it.
        v.press(Btn::Collab(CollabAct::Kick(3)), Keys::default(), None);
        v.press(Btn::Collab(CollabAct::Start), Keys::default(), None);
        assert_eq!(v.armed, None);
    }

    #[test]
    fn over_the_panel_only_its_own_tips_show_and_the_wheel_scrolls_it() {
        let mut v = view(true);
        v.picking_mode = true;
        draw(&mut v);
        let [x, y, w, h] = v.session_win;
        // Something under the panel with a tip of its own, over all of the screen.
        let under = "UNDER the panel".to_string();
        v.tips.insert(0, ([0.0, 0.0, 853.0, 480.0], under.clone()));
        v.panel_tips_from += 1;
        let from = v.panel_tips_from;
        let tipped = |v: &mut View, at: (f32, f32)| {
            v.mouse = at;
            v.moved_at = Instant::now() - Duration::from_secs(1);
            let mut c = Canvas::default();
            c.clear(853.0);
            c.audit = true;
            v.draw_tip(&mut c);
            c.texts
                .into_iter()
                .map(|t| t.1)
                .collect::<Vec<String>>()
                .join(" ")
        };
        let bare = (0..(w as i32))
            .step_by(4)
            .flat_map(|dx| {
                (0..(h as i32))
                    .step_by(4)
                    .map(move |dy| (x + dx as f32, y + dy as f32))
            })
            .find(|&(mx, my)| !v.tips[from..].iter().any(|(r, _)| inside(*r, mx, my)))
            .expect("the panel has room with no tip");
        assert_eq!(tipped(&mut v, bare), "", "nothing from under the panel");
        assert!(
            tipped(&mut v, (x - 20.0, y + 20.0)).contains("UNDER"),
            "beside it, yes"
        );
        // The panel's own tips still show.
        let (r, own) = v.tips[from..]
            .iter()
            .find(|(r, _)| {
                inside(*r, r[0] + 1.0, r[1] + 1.0) && inside(v.session_win, r[0] + 1.0, r[1] + 1.0)
            })
            .cloned()
            .expect("a tip in the panel");
        let shown = tipped(&mut v, (r[0] + 1.0, r[1] + 1.0));
        let first = own.lines().next().unwrap();
        assert!(
            shown.contains(first.split_whitespace().next().unwrap()),
            "{shown:?} for {own:?}"
        );
        assert!(!shown.contains("UNDER"));
        draw(&mut v);
        // The wheel scrolls a long chat, not the timeline under it, and stops at its end. The
        // chat sits at its newest line: the wheel up goes back in it.
        let s = v.collab.as_mut().unwrap();
        let now = s.now();
        for i in 0..40 {
            s.handle(
                &mut v.ed,
                MapDown::Chat {
                    who: 2,
                    text: format!("line {i}"),
                    at: 0,
                },
                now,
            );
        }
        s.tab = Tab::Chat;
        draw(&mut v);
        let start = v.view_start;
        v.mouse = (x + w / 2.0, y + h / 2.0);
        assert!(v.wheel(3, Keys::default()));
        assert_eq!(v.view_start, start, "the timeline stays");
        assert!(v.panel_scroll > 0.0);
        v.wheel(1000, Keys::default());
        draw(&mut v);
        let most = v.panel_scroll;
        v.wheel(1, Keys::default());
        draw(&mut v);
        assert_eq!(v.panel_scroll, most, "no further than the end");
        v.wheel(-1000, Keys::default());
        assert_eq!(v.panel_scroll, 0.0);
    }

    #[test]
    fn the_whole_song_bar_shows_where_everyone_is() {
        let mut v = view(true);
        let s = v.collab.as_mut().unwrap();
        let now = s.now();
        for (who, diff, time) in [(2, 0, 1200.0), (3, 1, 3000.0)] {
            s.handle(
                &mut v.ed,
                MapDown::Presence {
                    who,
                    diff,
                    time,
                    cursor: None,
                    selection: Vec::new(),
                },
                now,
            );
        }
        s.state.mode = Mode::Collab;
        s.state.documents[0].parts = vec![Part {
            from: 0.0,
            to: 1000.0,
            assignee: Some(2),
        }];
        let c = draw(&mut v);
        let [ox, oy, ow, oh] = v.layout.overview;
        let tip = |s: &str| {
            v.tips
                .iter()
                .find(|(_, t)| t == s)
                .map(|(r, _)| *r)
                .unwrap_or_else(|| panic!("no tip {s:?}"))
        };
        let anna = tip("anna is at 0:01");
        let bob = tip("bob is at 0:03 in Anna's Muzukashii");
        for r in [anna, bob] {
            assert!(
                r[0] >= ox - 3.0
                    && r[0] + r[2] <= ox + ow + 3.0
                    && r[1] <= oy + oh
                    && r[1] + r[3] >= oy
            );
        }
        assert!(anna[0] < bob[0], "in song order");
        // Their colours, on the bar.
        let on_bar = |col: u32| {
            let want = rgba(col, 1.0);
            c.shapes.iter().any(|sh| {
                (0..3).all(|i| (sh.fill[i] - want[i]).abs() < 0.01)
                    && sh.center[1] >= oy - 4.0
                    && sh.center[1] <= oy + oh
            })
        };
        assert!(on_bar(0x5CC8F2), "anna's line and part");
    }

    #[test]
    fn a_part_given_cuts_what_it_overlaps() {
        let part = |from, to, who| Part {
            from,
            to,
            assignee: Some(who),
        };
        let parts = vec![part(0.0, 1000.0, 2), part(1000.0, 3000.0, 3)];
        assert_eq!(
            with_part(&parts, 500.0, 1500.0, Some(4)),
            vec![
                part(0.0, 500.0, 2),
                part(500.0, 1500.0, 4),
                part(1500.0, 3000.0, 3)
            ]
        );
        assert_eq!(
            with_part(&parts, 1200.0, 1800.0, Some(4)),
            vec![
                part(0.0, 1000.0, 2),
                part(1000.0, 1200.0, 3),
                part(1200.0, 1800.0, 4),
                part(1800.0, 3000.0, 3)
            ]
        );
        assert_eq!(
            with_part(&parts, 0.0, 5000.0, Some(4)),
            vec![part(0.0, 5000.0, 4)]
        );
    }

    #[test]
    fn the_host_lets_everyone_map_anywhere_but_in_the_parts_given_to_people() {
        let given = |from, to, who| Part {
            from,
            to,
            assignee: Some(who),
        };
        let open = |from, to| Part {
            from,
            to,
            assignee: None,
        };
        assert_eq!(freed(&[], true), vec![open(0.0, FREE_TO)]);
        let parts = vec![given(1000.0, 2000.0, 2), given(3000.0, 4000.0, 3)];
        let free = freed(&parts, true);
        assert_eq!(
            free,
            vec![
                open(0.0, 1000.0),
                given(1000.0, 2000.0, 2),
                open(2000.0, 3000.0),
                given(3000.0, 4000.0, 3),
                open(4000.0, FREE_TO)
            ]
        );
        assert_eq!(freed(&free, false), parts, "back to the given parts only");
        // The host's toggle sends that; pressed again, it takes the open parts back.
        let mut v = view(true);
        v.collab.as_mut().unwrap().state.mode = Mode::Collab;
        let free = v.host_cmd(CollabAct::Free).unwrap();
        assert_eq!(
            free,
            HostCmd::Parts {
                diff: 0,
                parts: vec![open(0.0, FREE_TO)]
            }
        );
        let HostCmd::Parts { parts, .. } = free else {
            unreachable!()
        };
        let s = v.collab.as_mut().unwrap();
        s.state.documents[0].parts = parts;
        assert!(s.free());
        assert_eq!(
            v.host_cmd(CollabAct::Free),
            Some(HostCmd::Parts {
                diff: 0,
                parts: Vec::new()
            })
        );
    }

    #[test]
    fn a_mapper_sees_where_they_may_place_notes_and_why_an_edit_was_refused() {
        let mut v = view(true);
        let s = v.collab.as_mut().unwrap();
        s.state.mode = Mode::Collab;
        s.state.documents[1].owner = None;
        s.me = 2;
        v.picking_mode = true;
        let c = draw(&mut v);
        assert!(has_words(&c, "The host hasn't given you a part yet"));
        // A refused note says why, and what we may do instead.
        let refused = LinkEvent::Down(Box::new(MapDown::Refused {
            client_seq: 0,
            why: "Oni isn't yours".into(),
        }));
        v.take_link_events(vec![refused], Instant::now());
        assert!(
            v.status
                .contains("Oni isn't yours. The host hasn't given you a part yet"),
            "{}",
            v.status
        );
        // Given a part, then the whole difficulty free.
        let s = v.collab.as_mut().unwrap();
        s.state.documents[0].parts = vec![Part {
            from: 1_000.0,
            to: 2_000.0,
            assignee: Some(2),
        }];
        assert!(v.end_ms() > 2_000.0);
        let c = draw(&mut v);
        assert!(has_words(&c, "Your part: 0:01–0:02"));
        // A part to the end of the song says so.
        v.collab.as_mut().unwrap().state.documents[0].parts[0].to = FREE_TO;
        let c = draw(&mut v);
        assert!(has_words(&c, "Your part: 0:01–end"));
        v.collab.as_mut().unwrap().state.documents[0].parts = freed(&[], true);
        let c = draw(&mut v);
        assert!(has_words(&c, "Everyone maps anywhere here"));
        // In guest difficulties: the difficulty that is ours is named.
        let s = v.collab.as_mut().unwrap();
        s.state.mode = Mode::Guest;
        s.state.documents[0].parts.clear();
        s.state.documents[1].owner = Some(2);
        let c = draw(&mut v);
        assert!(has_words(&c, "open Anna's Muzukashii"));
    }

    /// The dark veils over the timeline where we may place no notes: their left and right
    /// edges.
    fn veils(c: &Canvas) -> Vec<(f32, f32)> {
        let veil = rgba(0x000000, 0.5);
        c.shapes
            .iter()
            .filter(|s| s.fill == veil && s.border == veil)
            .map(|s| (s.center[0] - s.half[0], s.center[0] + s.half[0]))
            .collect()
    }

    #[test]
    fn a_mapper_with_nothing_to_map_is_told_over_the_timeline_and_asks_the_host() {
        let mut v = view(true);
        let s = v.collab.as_mut().unwrap();
        s.state.mode = Mode::Collab;
        s.state.documents[1].owner = None;
        s.me = 2;
        // With the session's panel shut: a card over the notes' lane, not only a status line.
        let c = draw(&mut v);
        assert!(has_text(&c, "You can't place notes yet"));
        assert!(has_words(&c, "host hasn't given you one"));
        let ask = collab_buttons(&v)
            .into_iter()
            .find(|(_, a)| *a == CollabAct::AskHost)
            .expect("a button that asks the host")
            .0;
        assert!(inside(v.layout.timeline, ask[0], ask[1]), "on the timeline");
        let card = collab_buttons(&v)
            .into_iter()
            .find(|(_, a)| *a == CollabAct::ShowWork)
            .expect("the card opens who maps what")
            .0;
        assert!(inside(v.layout.timeline, card[0], card[1]));
        // The whole lane is dimmed: nothing of it is ours.
        let [tx, _, tw, _] = v.layout.timeline;
        assert_eq!(veils(&c), vec![(tx, tx + tw)]);
        // The button asks the host in the chat for a part, or for everyone to map anywhere.
        assert_eq!(
            v.ask_line().as_deref(),
            Some("host, can you give me a part to map? Or let everyone map anywhere")
        );
        // Not connected: nothing is sent, and the button stays to ask again.
        v.press_collab(CollabAct::AskHost);
        assert!(v.status.contains("not sent"), "{}", v.status);
        assert!(v.asked_host_at.is_none());
        // Once asked, the button opens the chat instead of asking again.
        v.asked_host_at = Some(Instant::now());
        let c = draw(&mut v);
        assert!(has_text(&c, "Asked: see chat"));
        assert!(
            !collab_buttons(&v)
                .iter()
                .any(|(_, a)| *a == CollabAct::AskHost)
        );
        v.press_collab(CollabAct::ShowWork);
        assert!(v.picking_mode);
        assert_eq!(v.collab.as_ref().unwrap().tab, Tab::Work);
        v.picking_mode = false;
        // Given a part: no card, and only what's outside the part dimmed.
        v.collab.as_mut().unwrap().state.documents[0].parts = vec![Part {
            from: 1_000.0,
            to: 2_000.0,
            assignee: Some(2),
        }];
        let c = draw(&mut v);
        assert!(!has_text(&c, "You can't place notes yet"));
        assert_eq!(v.ask_line(), None);
        let edges = veils(&c);
        assert_eq!(edges.len(), 2, "{edges:?}");
        assert_eq!(edges[0], (tx, v.x_of(1_000.0)));
        assert_eq!(edges[1], (v.x_of(2_000.0), tx + tw));
        // A note placed outside it is refused: why, in plain sight for a while, and where we
        // may map instead.
        let refused = LinkEvent::Down(Box::new(MapDown::Refused {
            client_seq: 0,
            why: "that note is in host's part".into(),
        }));
        v.take_link_events(vec![refused], Instant::now());
        let c = draw(&mut v);
        assert!(
            has_text(&c, "That note is in host's part"),
            "the card, not only the status line"
        );
        assert!(has_words(&c, "Your part: 0:01–0:02"));
        let why = v.refused.as_ref().unwrap().0.clone();
        v.refused = Some((why, Instant::now() - REFUSED_FOR));
        let c = draw(&mut v);
        assert!(!has_text(&c, "That note is in"), "gone after a while");
    }

    #[test]
    fn modders_guests_and_locked_difficulties_say_why_no_notes_go_here() {
        let mut v = view(true);
        // bob, a modder: a chip in the corner while he looks on, not a card over the notes.
        v.collab.as_mut().unwrap().me = 3;
        let c = draw(&mut v);
        assert!(has_text(&c, "View only: no notes"));
        assert!(!has_text(&c, "You can't place notes here"));
        assert!(veils(&c).is_empty(), "nothing dimmed for those who look on");
        // A note he tries anyway: the card, and the host is asked to make him a mapper.
        let refused = LinkEvent::Down(Box::new(MapDown::Refused {
            client_seq: 0,
            why: "you can't edit in this session".into(),
        }));
        v.take_link_events(vec![refused], Instant::now());
        let c = draw(&mut v);
        assert!(has_text(&c, "You can't place notes here"));
        assert!(has_words(&c, "You're in as a modder"));
        assert!(has_text(&c, "Ask host"));
        assert_eq!(
            v.ask_line().as_deref(),
            Some("host, can you make me a mapper? I'd like to place notes")
        );
        // anna in guest difficulties, on the host's Oni: hers is a click away.
        v.refused = None;
        v.collab.as_mut().unwrap().me = 2;
        let c = draw(&mut v);
        assert!(has_text(&c, "Oni isn't yours"));
        assert!(
            collab_buttons(&v)
                .iter()
                .any(|(_, a)| *a == CollabAct::OpenDiff(1)),
            "Open Anna's Muzukashii"
        );
        assert!(has_text(&c, "Open Anna's Muzukashii"));
        assert_eq!(v.ask_line(), None, "nothing to ask for");
        // Without a difficulty of her own: she asks for one.
        v.collab.as_mut().unwrap().state.documents[1].owner = None;
        let c = draw(&mut v);
        assert!(has_text(&c, "You can't place notes yet"));
        assert_eq!(
            v.ask_line().as_deref(),
            Some("host, can you give me a difficulty to map?")
        );
        // A locked difficulty: a chip, the card once an edit is refused.
        let s = v.collab.as_mut().unwrap();
        s.state.documents[0].locked = true;
        let c = draw(&mut v);
        assert!(has_text(&c, "Oni is locked"));
        assert!(!has_words(&c, "only host edits it now"));
        v.refused = Some(("Oni is locked".into(), Instant::now()));
        let c = draw(&mut v);
        assert!(has_words(&c, "only host edits it now"));
        // The host edits everything: nothing of this.
        v.refused = None;
        v.collab.as_mut().unwrap().me = 1;
        let c = draw(&mut v);
        assert!(v.rights_card().is_none());
        assert!(veils(&c).is_empty());
    }

    #[test]
    fn the_host_sees_who_has_nothing_to_map_yet() {
        let mut v = view(true);
        let s = v.collab.as_mut().unwrap();
        s.state.mode = Mode::Collab;
        s.state.documents[1].owner = None;
        v.picking_mode = true;
        let c = draw(&mut v);
        assert!(has_text(&c, "No part yet"), "anna, a mapper with no part");
        let s = v.collab.as_mut().unwrap();
        s.state.documents[0].parts = freed(&[], true);
        let c = draw(&mut v);
        assert!(!has_text(&c, "No part yet"), "an open part is everyone's");
    }

    #[test]
    fn unread_chat_marks_the_shut_panel_and_the_panel_shuts_with_the_session() {
        let mut v = view(true);
        let s = v.collab.as_mut().unwrap();
        let now = s.now();
        s.handle(
            &mut v.ed,
            MapDown::Chat {
                who: 2,
                text: "hi".into(),
                at: 0,
            },
            now,
        );
        let c = draw(&mut v);
        let amber = |c: &Canvas| c.shapes.len();
        let marked = amber(&c);
        v.chat_seen = 1;
        let c = draw(&mut v);
        assert!(amber(&c) < marked, "the mark goes once read");
        v.chat_seen = 0;
        v.picking_mode = true;
        v.collab.as_mut().unwrap().tab = Tab::Chat;
        let c = draw(&mut v);
        assert!(has_text(&c, "anna: hi"));
        assert_eq!(v.chat_seen, 1, "read in the open chat");
        let closed = LinkEvent::Down(Box::new(MapDown::Closed("bye".into())));
        v.take_link_events(vec![closed], Instant::now());
        assert!(!v.picking_mode, "no start window pops up after the session");
    }

    #[test]
    fn chat_and_comments_show_in_their_tabs_and_their_times_are_links() {
        use taiko_proto::mapping::Comment;
        let mut v = view(true);
        let s = v.collab.as_mut().unwrap();
        let now = s.now();
        for (who, text) in [(2, "hi"), (3, "01:02:345 too dense")] {
            s.handle(
                &mut v.ed,
                MapDown::Chat {
                    who,
                    text: text.into(),
                    at: 0,
                },
                now,
            );
        }
        for (id, diff, time, resolved) in [
            (1, 0, 4000.0, false),
            (2, 0, 2000.0, true),
            (3, 1, 10.0, false),
        ] {
            s.handle(
                &mut v.ed,
                MapDown::Comment(Comment {
                    id,
                    diff,
                    time,
                    author: 3,
                    text: format!("note {id}"),
                    resolved,
                }),
                now,
            );
        }
        v.picking_mode = true;
        let c = draw(&mut v);
        assert!(
            has_text(&c, "Notes 1"),
            "open comments of the open difficulty"
        );
        v.press(
            Btn::Collab(CollabAct::Tab(Tab::Chat)),
            Keys::default(),
            None,
        );
        let c = draw(&mut v);
        assert!(has_text(&c, "anna: hi"));
        assert!(has_text(&c, "bob: 01:02:345"));
        let acts: Vec<CollabAct> = collab_buttons(&v).iter().map(|r| r.1).collect();
        assert!(acts.contains(&CollabAct::Seek(62_345)), "{acts:?}");
        assert!(acts.contains(&CollabAct::Say(Say::Chat)));
        v.press(Btn::Collab(CollabAct::Seek(62_345)), Keys::default(), None);
        assert_eq!(v.ed.time, 62_345.0);
        // Typing a line: what goes to the server, the playhead's time written with Ctrl+T.
        v.press(
            Btn::Collab(CollabAct::Say(Say::Chat)),
            Keys::default(),
            None,
        );
        assert!(v.wants_text());
        v.type_text("look at");
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        v.key(KeyCode::KeyT, false, ctrl, None);
        let c = draw(&mut v);
        assert!(has_text(&c, "look at 01:02:345 _"));
        assert_eq!(
            v.said(Say::Chat, "  look  "),
            Some(MapUp::Chat("look".into()))
        );
        assert_eq!(v.said(Say::Chat, "   "), None);
        assert_eq!(
            v.said(Say::Note, "kiai here"),
            Some(MapUp::Comment {
                diff: 0,
                time: 62_345.0,
                text: "kiai here".into()
            })
        );
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert!(!v.wants_text());
        assert!(
            v.status.contains("not sent"),
            "no connection here: {}",
            v.status
        );
        // The review comments of the open difficulty: open ones first.
        v.press(
            Btn::Collab(CollabAct::Tab(Tab::Notes)),
            Keys::default(),
            None,
        );
        let c = draw(&mut v);
        assert!(has_text(&c, "00:04:000 bob: note 1"));
        assert!(has_text(&c, "00:02:000 bob: note 2"));
        assert!(!has_text(&c, "note 3"), "another difficulty's");
        let acts: Vec<CollabAct> = collab_buttons(&v).iter().map(|r| r.1).collect();
        let first = acts
            .iter()
            .position(|a| *a == CollabAct::Resolve(1))
            .unwrap();
        let second = acts
            .iter()
            .position(|a| *a == CollabAct::Resolve(2))
            .unwrap();
        assert!(first < second);
        assert!(acts.contains(&CollabAct::Seek(4000)) && acts.contains(&CollabAct::Say(Say::Note)));
        // Every tab fits its panel under the menu bar's button.
        for tab in [Tab::People, Tab::Chat, Tab::Notes] {
            v.collab.as_mut().unwrap().tab = tab;
            draw(&mut v);
            let [wx, wy, ww, wh] = v.session_win;
            for ([x, y, w, h], a) in collab_buttons(&v) {
                if a == CollabAct::Start {
                    continue;
                }
                assert!(
                    x >= wx && x + w <= wx + ww && y >= wy && y + h <= wy + wh,
                    "{tab:?}"
                );
            }
        }
    }

    #[test]
    fn friends_see_who_we_are_mapping_with() {
        let alone = view(false);
        assert!(!alone.presence_label().contains("mapping with"));
        let mut v = view(true);
        let map = v.label();
        assert_eq!(
            v.presence_label(),
            format!("{map} (mapping with anna, bob)")
        );
        let s = v.collab.as_mut().unwrap();
        for p in &mut s.state.participants {
            p.online = p.id == 1;
        }
        assert_eq!(v.presence_label(), map, "nobody else online");
    }

    fn chat(v: &mut View, who: u32, text: &str) {
        let line = LinkEvent::Down(Box::new(MapDown::Chat {
            who,
            text: text.into(),
            at: 0,
        }));
        v.take_link_events(vec![line], Instant::now());
    }

    #[test]
    fn a_long_chat_line_wraps_whole_and_the_chat_keeps_to_the_newest() {
        let mut v = view(true);
        let long = "the kiai at the drop needs more density, try 1/6 bursts there and keep the finishers on the downbeats";
        chat(&mut v, 2, long);
        v.picking_mode = true;
        v.collab.as_mut().unwrap().tab = Tab::Chat;
        let c = draw(&mut v);
        assert!(has_words(&c, &format!("anna: {long}")), "every word shows");
        // On lines that each fit the panel's text column.
        let lines: Vec<&String> = c
            .texts
            .iter()
            .map(|(_, t)| t)
            .filter(|t| long.contains(t.trim_start_matches("anna: ").trim()))
            .collect();
        assert!(lines.len() >= 2, "wrapped, not cut: {lines:?}");
        for t in &lines {
            assert!(Canvas::text_width(5.0, t) <= v.session_win[2] - 12.0, "{t}");
        }
        // Many lines: the newest is in sight, the oldest scrolled away.
        for i in 0..40 {
            chat(&mut v, 3, &format!("line {i}"));
        }
        let c = draw(&mut v);
        assert!(has_text(&c, "bob: line 39") && !has_text(&c, "bob: line 0"));
        // The wheel goes back in it.
        v.mouse = (v.session_win[0] + 20.0, v.session_win[1] + 60.0);
        for _ in 0..40 {
            v.scroll_session_panel(1);
        }
        let c = draw(&mut v);
        assert!(has_text(&c, "bob: line 0") && !has_text(&c, "bob: line 39"));
    }

    #[test]
    fn a_chat_line_out_of_sight_pops_up_with_the_chime_and_opens_the_chat() {
        let mut v = view(true);
        chat(&mut v, 2, "come look at 00:12:000");
        assert!(v.take_chat_ping(), "the chime");
        assert!(!v.take_chat_ping(), "once");
        let c = draw(&mut v);
        assert!(has_words(&c, "anna: come look at 00:12:000"));
        let acts: Vec<CollabAct> = collab_buttons(&v).iter().map(|r| r.1).collect();
        assert!(acts.contains(&CollabAct::ShowChat));
        v.press(Btn::Collab(CollabAct::ShowChat), Keys::default(), None);
        assert!(v.picking_mode && v.collab.as_ref().unwrap().tab == Tab::Chat);
        assert!(v.chat_popup.is_none());
        // In sight, or our own: no popup, no chime.
        chat(&mut v, 3, "ok");
        assert!(!v.take_chat_ping() && v.chat_popup.is_none());
        v.picking_mode = false;
        chat(&mut v, 1, "mine");
        assert!(!v.take_chat_ping() && v.chat_popup.is_none());
        // On another tab it pops up still.
        v.picking_mode = true;
        v.collab.as_mut().unwrap().tab = Tab::People;
        chat(&mut v, 3, "hey");
        assert!(v.take_chat_ping());
        let c = draw(&mut v);
        assert!(has_text(&c, "bob: hey"));
    }

    #[test]
    fn comments_are_resolved_and_deleted_with_small_buttons() {
        use taiko_proto::mapping::Comment;
        let mut v = view(true);
        let s = v.collab.as_mut().unwrap();
        let now = s.now();
        for (id, author) in [(1, 2), (2, 3)] {
            s.handle(
                &mut v.ed,
                MapDown::Comment(Comment {
                    id,
                    diff: 0,
                    time: 4000.0 + id as f64,
                    author,
                    text: format!("note {id}"),
                    resolved: false,
                }),
                now,
            );
        }
        // As anna (a mapper): only her own comment has a delete button.
        v.collab.as_mut().unwrap().me = 2;
        v.picking_mode = true;
        v.collab.as_mut().unwrap().tab = Tab::Notes;
        draw(&mut v);
        let buttons = collab_buttons(&v);
        let acts: Vec<CollabAct> = buttons.iter().map(|r| r.1).collect();
        assert!(acts.contains(&CollabAct::DeleteNote(1)));
        assert!(!acts.contains(&CollabAct::DeleteNote(2)));
        assert!(acts.contains(&CollabAct::Resolve(1)) && acts.contains(&CollabAct::Resolve(2)));
        for (r, a) in &buttons {
            if matches!(a, CollabAct::DeleteNote(_) | CollabAct::Resolve(_)) {
                assert!(r[2] <= 10.0 && r[3] <= 10.0, "small: {r:?}");
            }
        }
        // As the host: every comment.
        v.collab.as_mut().unwrap().me = 1;
        draw(&mut v);
        let acts: Vec<CollabAct> = collab_buttons(&v).iter().map(|r| r.1).collect();
        assert!(acts.contains(&CollabAct::DeleteNote(2)));
        // The server takes it down for everyone.
        let gone = LinkEvent::Down(Box::new(MapDown::CommentDeleted { comment: 2 }));
        v.take_link_events(vec![gone], Instant::now());
        let c = draw(&mut v);
        assert!(has_text(&c, "note 1") && !has_text(&c, "note 2"));
    }

    #[test]
    fn leaving_the_editor_in_a_session_saves_the_set_and_offers_to_go_back() {
        let mut v = view(true);
        v.relink = Some(Relink {
            server: "127.0.0.1:9".into(),
            token: "t".into(),
            session: 9,
            epoch: 1,
            retry_at: None,
        });
        v.ed.place_hit(8000.0, false).unwrap();
        v.run(super::super::cmd::Cmd::Leave, None);
        assert!(v.take_exit(), "no question: our edits went out already");
        assert_eq!(v.modal, None);
        let left = v.take_left_session().expect("offered");
        assert_eq!(left.session, 9);
        assert_eq!(left.title, v.collab.as_ref().unwrap().state.title);
        assert_eq!(Some(left.dir.as_path()), v.ed.path.parent());
        let saved = crate::editor::chart::Chart::read(&v.ed.path).unwrap();
        assert!(saved.objects.iter().any(|o| o.time == 8000.0), "saved");
        // Alone, leaving asks as ever and offers nothing.
        let mut w = view(false);
        w.ed.place_hit(8000.0, false).unwrap();
        w.run(super::super::cmd::Cmd::Leave, None);
        assert!(!w.take_exit() && w.take_left_session().is_none());
    }

    #[test]
    fn a_session_that_ends_leaves_everyones_work_saved_here() {
        let mut v = view(true);
        // Someone else's note, only in the editor so far.
        let mut note = v.ed.chart.objects[0].clone();
        note.id = v.ed.chart.next_id() + 1000;
        note.time = 9000.0;
        v.ed.chart.objects.push(note);
        let closed = LinkEvent::Down(Box::new(MapDown::Closed("idle".into())));
        v.take_link_events(vec![closed], Instant::now());
        assert!(v.collab.is_none());
        assert!(v.status.contains("saved"), "{}", v.status);
        let saved = crate::editor::chart::Chart::read(&v.ed.path).unwrap();
        assert!(saved.objects.iter().any(|o| o.time == 9000.0));
    }

    #[test]
    fn a_new_difficulty_is_asked_for_from_the_file_menu_but_not_in_a_session() {
        let mut v = view(false);
        v.ed.place_hit(8000.0, false).unwrap();
        v.run(super::super::cmd::Cmd::NewDifficulty(true), None);
        assert_eq!(v.take_new_difficulty(), Some(true));
        assert!(
            !v.ed.modified(),
            "saved first: the copy is made from the file"
        );
        v.run(super::super::cmd::Cmd::NewDifficulty(false), None);
        assert_eq!(v.take_new_difficulty(), Some(false));
        let mut w = view(true);
        w.run(super::super::cmd::Cmd::NewDifficulty(false), None);
        assert_eq!(w.take_new_difficulty(), None);
        assert!(w.status.contains("mapping session"), "{}", w.status);
        let file: Vec<_> = super::super::menu::MENUS[0]
            .items
            .iter()
            .filter_map(|i| match i {
                super::super::menu::Item::Do(c) => Some(*c),
                _ => None,
            })
            .collect();
        assert!(file.contains(&super::super::cmd::Cmd::NewDifficulty(false)));
        assert!(file.contains(&super::super::cmd::Cmd::NewDifficulty(true)));
    }
}
