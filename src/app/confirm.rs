//! The question before a moderation action that can't simply be taken back: what it does, to
//! exactly whom or what, Cancel picked at first (Enter or Esc right away cancels), and nothing
//! under it taking a click or a key. The action runs only on its own button.

use crate::*;

/// What runs once the action is confirmed, its target taken when it was asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Confirmed {
    Admin(online::AdminOp),
    Loved(LovedAsk),
    Epic(EpicAsk),
}

/// The open question.
pub(crate) struct ConfirmModal {
    pub question: String,
    /// The player, map, play or lobby it's done to, as the admin knows it.
    pub target: String,
    /// What it does, when the question alone doesn't say.
    pub detail: Option<String>,
    pub confirm_label: String,
    pub action: Confirmed,
    /// The confirming button has the keys; at first Cancel has.
    pub on_confirm: bool,
}

impl State {
    /// Sends an admin action, asking first when it hurts someone (a ban, a kick, a mute,
    /// deleting plays or chat, closing a lobby).
    pub(crate) fn moderate(&mut self, op: online::AdminOp) {
        match self.confirmation(&op) {
            Some((question, target, detail, confirm_label)) => {
                self.confirm = Some(ConfirmModal {
                    question,
                    target,
                    detail,
                    confirm_label,
                    action: Confirmed::Admin(op),
                    on_confirm: false,
                });
            }
            None => self.admin_op(op),
        }
    }

    /// The question for `op`: (question, target, detail, button), or None for one that goes
    /// without asking.
    fn confirmation(
        &self,
        op: &online::AdminOp,
    ) -> Option<(String, String, Option<String>, String)> {
        use online::AdminOp as Op;
        let ask = |question: &str, target: String, detail: Option<String>, button: &str| {
            Some((question.to_string(), target, detail, button.to_string()))
        };
        match op {
            Op::Ban { name, on: true } => ask(
                tr!(
                    "Ban this player?",
                    "このプレイヤーをBANしますか？",
                    "Забанить этого игрока?"
                ),
                name.clone(),
                Some(
                    tr!(
                        "They're logged out everywhere and their plays leave the boards.",
                        "すべての端末からログアウトされ、プレイはランキングから外れます。",
                        "Его выкинет отовсюду, а его результаты уйдут из таблиц."
                    )
                    .into(),
                ),
                tr!("Ban", "BAN", "Забанить"),
            ),
            Op::Kick { name } => ask(
                tr!(
                    "Kick this player?",
                    "このプレイヤーをキックしますか？",
                    "Кикнуть этого игрока?"
                ),
                name.clone(),
                Some(
                    tr!(
                        "Every connection of theirs closes and they can't come back for a couple of minutes.",
                        "すべての接続が切れ、数分間は戻れません。",
                        "Все его подключения закроются, и пару минут он не сможет вернуться."
                    )
                    .into(),
                ),
                tr!("Kick", "キック", "Кикнуть"),
            ),
            Op::Mute { name, minutes } if *minutes > 0 => {
                let span = admin::span(u64::from(*minutes) * 60);
                ask(
                    tr!(
                        "Mute this player?",
                        "このプレイヤーをミュートしますか？",
                        "Замьютить этого игрока?"
                    ),
                    name.clone(),
                    Some(tr!(
                        "They can't write in the global chat for {span}.",
                        "{span}のあいだグローバルチャットに書き込めません。",
                        "Он не сможет писать в общий чат: {span}.";
                        [] [span]
                    )),
                    tr!("Mute", "ミュート", "Замьютить"),
                )
            }
            Op::RemoveAvatar { name } => ask(
                tr!(
                    "Remove this player's profile picture?",
                    "このプレイヤーのプロフィール画像を削除しますか？",
                    "Удалить аватарку этого игрока?"
                ),
                name.clone(),
                None,
                tr!("Remove", "削除", "Удалить"),
            ),
            Op::PurgeGlobal { name } => ask(
                tr!(
                    "Delete all of this player's global chat lines?",
                    "このプレイヤーのグローバルチャットの発言をすべて削除しますか？",
                    "Удалить все сообщения этого игрока в общем чате?"
                ),
                name.clone(),
                None,
                tr!("Delete", "削除", "Удалить"),
            ),
            Op::DeletePlay { id } => ask(
                tr!(
                    "Delete this play from the boards?",
                    "このプレイをランキングから削除しますか？",
                    "Удалить этот результат из таблиц?"
                ),
                self.play_named(*id),
                None,
                tr!("Delete", "削除", "Удалить"),
            ),
            Op::DeleteBoard { map } => ask(
                tr!(
                    "Delete every play on this map's board?",
                    "この譜面のランキングのプレイをすべて削除しますか？",
                    "Удалить все результаты в таблице этой карты?"
                ),
                self.map_named(*map),
                None,
                tr!("Delete", "削除", "Удалить"),
            ),
            Op::CloseRoom { room } => ask(
                tr!(
                    "Close this lobby?",
                    "このロビーを閉じますか？",
                    "Закрыть это лобби?"
                ),
                self.room_named(*room),
                None,
                tr!("Close", "閉じる", "Закрыть"),
            ),
            Op::KickFromRoom { room, name } => {
                let room = self.room_named(*room);
                ask(
                    tr!(
                        "Take this player out of the lobby?",
                        "このプレイヤーをロビーから外しますか？",
                        "Выгнать этого игрока из лобби?"
                    ),
                    format!("{name}  ({room})"),
                    None,
                    tr!("Kick", "キック", "Выгнать"),
                )
            }
            _ => None,
        }
    }

    /// Map `hash` as the admin knows it: its title when it's in the library.
    fn map_named(&self, hash: u64) -> String {
        match self.library.iter().find(|e| e.hash() == hash) {
            Some(e) => e.shown_label(),
            None => {
                let hex = format!("{hash:016x}");
                tr!("map {hex}", "譜面 {hex}", "карта {hex}"; [] [hex])
            }
        }
    }

    /// Play `id` as the admin knows it: who set it on what, from a board shown lately.
    fn play_named(&self, id: u64) -> String {
        let shown = self
            .online_boards
            .values()
            .filter_map(|(_, board)| board.as_ref().ok())
            .flatten()
            .chain(&self.online_leaderboard)
            .find(|score| score.id == id);
        match shown {
            Some(score) => format!("#{id}  {}  {}  {}", score.player, score.score, score.map),
            None => tr!("play #{id}", "プレイ #{id}", "результат #{id}"; [] [id]),
        }
    }

    /// Lobby `room` as the admin knows it: its title from the overview.
    fn room_named(&self, room: u32) -> String {
        let title = self
            .social
            .overview
            .as_ref()
            .and_then(|o| o.rooms.iter().find(|r| r.id == room))
            .map(|r| r.title.as_str());
        match title {
            Some(title) => format!("#{room}  {title}"),
            None => tr!("lobby #{room}", "ロビー #{room}", "лобби #{room}"; [] [room]),
        }
    }

    /// The song menu's map as its question names it: the difficulty (`one`), or its set.
    pub(crate) fn menu_map_named(&self, one: bool) -> String {
        let Some(e) = self.select.menu_map().and_then(|i| self.library.get(i)) else {
            return String::new();
        };
        if one {
            e.shown_label()
        } else {
            format!("{} - {}", e.artist(), e.title())
        }
    }

    /// Asks before loving a set or difficulty (`loved`) or taking it back.
    pub(crate) fn ask_loved(&mut self, ask: LovedAsk, target: String) {
        let LovedAsk::Change(_, loved, _) = ask else {
            return;
        };
        let (question, button) = if loved {
            (
                tr!(
                    "Love this on taiko.rs?",
                    "taiko.rsでLovedにしますか？",
                    "Сделать это Loved на taiko.rs?"
                ),
                tr!("Love", "Lovedにする", "Loved"),
            )
        } else {
            (
                tr!(
                    "Take the love back?",
                    "Lovedを取り消しますか？",
                    "Убрать Loved?"
                ),
                tr!("Take back", "取り消す", "Убрать"),
            )
        };
        self.confirm = Some(ConfirmModal {
            question: question.into(),
            target,
            detail: None,
            confirm_label: button.into(),
            action: Confirmed::Loved(ask),
            on_confirm: false,
        });
    }

    /// Asks before marking a map EPIC (`on`) or taking the mark off.
    pub(crate) fn ask_epic(&mut self, ask: EpicAsk, target: String) {
        let EpicAsk::Change(_, on) = ask else {
            return;
        };
        let (question, button) = if on {
            (
                tr!(
                    "Mark this EPIC on taiko.rs?",
                    "taiko.rsでEPICにしますか？",
                    "Отметить это как EPIC на taiko.rs?"
                ),
                tr!("Mark EPIC", "EPICにする", "Отметить"),
            )
        } else {
            (
                tr!("Take EPIC off this?", "EPICを外しますか？", "Снять EPIC?"),
                tr!("Take off", "外す", "Снять"),
            )
        };
        self.confirm = Some(ConfirmModal {
            question: question.into(),
            target,
            detail: None,
            confirm_label: button.into(),
            action: Confirmed::Epic(ask),
            on_confirm: false,
        });
    }

    /// The question's answer: the action runs on yes, and goes either way.
    pub(crate) fn confirm_answer(&mut self, yes: bool) {
        let Some(modal) = self.confirm.take() else {
            return;
        };
        if !yes {
            return;
        }
        match modal.action {
            Confirmed::Admin(op) => self.admin_op(op),
            Confirmed::Loved(ask) => {
                if let LovedAsk::Change(set, loved, version) = &ask {
                    self.toast(format!(
                        "{} {} on taiko.rs...",
                        if *loved { "loving" } else { "unloving" },
                        match version {
                            Some(v) => format!("[{v}]"),
                            None => format!("set {set}"),
                        }
                    ));
                }
                self.call_loved(ask);
            }
            Confirmed::Epic(ask) => {
                if let EpicAsk::Change(_, on) = &ask {
                    self.toast(format!(
                        "{} on taiko.rs...",
                        if *on {
                            "marking EPIC"
                        } else {
                            "taking EPIC off"
                        }
                    ));
                }
                self.call_epic(ask);
            }
        }
    }

    /// Keys while asked: Left / Right (or Tab) move between Cancel and the action, Enter or
    /// Space does the one picked, Esc or Backspace cancels.
    pub(crate) fn confirm_key(&mut self, code: KeyCode) {
        let Some(modal) = &mut self.confirm else {
            return;
        };
        match code {
            KeyCode::Escape | KeyCode::Backspace => self.confirm = None,
            KeyCode::ArrowLeft => modal.on_confirm = false,
            KeyCode::ArrowRight => modal.on_confirm = true,
            KeyCode::Tab | KeyCode::ArrowUp | KeyCode::ArrowDown => {
                modal.on_confirm = !modal.on_confirm
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                let yes = modal.on_confirm;
                self.confirm_answer(yes);
            }
            _ => {}
        }
    }

    /// The question over everything: nothing under it takes the pointer.
    pub(crate) fn draw_confirm(&self, c: &mut Canvas) {
        let Some(modal) = &self.confirm else {
            return;
        };
        c.hits.clear();
        let w = c.width;
        c.hit(0.0, 0.0, w, render::VIRTUAL_HEIGHT, hit::Hit::Overlay);
        c.rect(0.0, 0.0, w, render::VIRTUAL_HEIGHT, rgba(0x000000, 0.85));
        let bw = (w - 32.0).min(420.0);
        let (bx, inner) = ((w - bw) / 2.0, bw - 32.0);
        let (top, bh) = (150.0, 160.0);
        c.round_rect(
            [bx, top],
            [bw, bh],
            10.0,
            rgba(0x15151d, 0.98),
            rgba(style::DANGER, 0.8),
            1.5,
        );
        let size = Canvas::fit_size(13.0, 8.0, inner, &modal.question);
        c.text_centered(
            w / 2.0,
            top + 16.0,
            size,
            rgba(0xffffff, 1.0),
            &Canvas::fit(size, inner, &modal.question),
        );
        let size = Canvas::fit_size(12.0, 7.0, inner, &modal.target);
        c.text_centered(
            w / 2.0,
            top + 46.0,
            size,
            rgba(style::DANGER, 1.0),
            &Canvas::fit(size, inner, &modal.target),
        );
        if let Some(detail) = &modal.detail {
            let size = Canvas::fit_size(7.0, 5.0, inner, detail);
            c.text_centered(
                w / 2.0,
                top + 74.0,
                size,
                rgba(0xc8c8d8, 1.0),
                &Canvas::fit(size, inner, detail),
            );
        }
        let by = top + 108.0;
        c.button(
            w / 2.0 - 110.0,
            by,
            100.0,
            24.0,
            tr!("Cancel", "キャンセル", "Отмена"),
            9.0,
            hit::Hit::Confirm(false),
            !modal.on_confirm,
        );
        style::danger_button(
            c,
            [w / 2.0 + 10.0, by, 100.0, 24.0],
            &modal.confirm_label,
            hit::Hit::Confirm(true),
            modal.on_confirm,
        );
    }
}
