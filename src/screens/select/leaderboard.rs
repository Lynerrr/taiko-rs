//! The song select's leaderboard: local and online scores of the picked map, its tabs, rows
//! and scrollbar.

#[allow(unused_imports)]
use crate::*;

fn score_video_label() -> &'static str {
    tr!("video", "動画", "видео")
}

/// How wide a leaderboard row's video button is.
fn score_video_width() -> f32 {
    Canvas::text_width(6.0, score_video_label()) + 12.0
}

/// Where a leaderboard's rows start under its buttons.
pub(crate) const BOARD_HEAD: f32 = 28.0;

/// Short label for the active mod filter chip (`NM` when no mods are selected).
pub(crate) fn mod_filter_label(mods: mods::Mods) -> String {
    if mods.is_empty() {
        "NM".to_string()
    } else {
        mods.list().concat()
    }
}

/// Parses a score row's mod string (either comma-separated `"HD,HR"` or concatenated `"HDHR"`).
pub(crate) fn parse_row_mods(s: &str) -> mods::Mods {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return mods::Mods::NONE;
    }
    if trimmed.contains([',', ' ', '+']) || trimmed.len() <= 2 {
        return mods::Mods::parse(trimmed);
    }
    if trimmed.is_ascii() && trimmed.len().is_multiple_of(2) {
        let mut joined = String::with_capacity(trimmed.len() + trimmed.len() / 2);
        for (i, chunk) in trimmed.as_bytes().chunks(2).enumerate() {
            if i > 0 {
                joined.push(',');
            }
            if let Ok(part) = std::str::from_utf8(chunk) {
                joined.push_str(part);
            }
        }
        return mods::Mods::parse(&joined);
    }
    mods::Mods::parse(trimmed)
}

/// Whether a score's mod string matches the active leaderboard mod filter (`None` = show all).
pub(crate) fn matches_mod_filter(row_mods: &str, filter: Option<mods::Mods>) -> bool {
    filter.is_none_or(|want| parse_row_mods(row_mods) == want)
}

/// Which scores the leaderboard lists, picked in its dropdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BoardScope {
    #[default]
    All,
    /// Only plays with exactly the mods picked now (none picked: plays without mods).
    Mods,
    /// Only the friends' plays and the player's own; online only (every local play is theirs).
    Friends,
}

impl BoardScope {
    pub(crate) const ALL: [BoardScope; 3] =
        [BoardScope::All, BoardScope::Mods, BoardScope::Friends];

    /// The scope a board shows: Friends means nothing on the local board, which lists all.
    pub(crate) fn on(self, online: bool) -> Self {
        if self == BoardScope::Friends && !online {
            BoardScope::All
        } else {
            self
        }
    }

    /// The scopes a board offers: the local one has no friends.
    pub(crate) fn offered(online: bool) -> &'static [BoardScope] {
        if online { &Self::ALL } else { &Self::ALL[..2] }
    }

    fn name(self, mods: mods::Mods) -> String {
        match self {
            BoardScope::All => tr!("All scores", "すべて", "Все рекорды").to_string(),
            BoardScope::Mods => {
                format!("{}: {}", tr!("Mods", "Mod", "Моды"), mod_filter_label(mods))
            }
            BoardScope::Friends => tr!("Friends", "フレンド", "Друзья").to_string(),
        }
    }
}

/// The leaderboard's scope as its dropdown shows it: the scope (already `BoardScope::on` the
/// board), the mods picked now, whether its list is open.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScopeView {
    pub(crate) scope: BoardScope,
    pub(crate) mods: mods::Mods,
    pub(crate) open: bool,
}

impl ScopeView {
    pub(crate) fn mod_filter(&self) -> Option<mods::Mods> {
        (self.scope == BoardScope::Mods).then_some(self.mods)
    }

    /// Whether a play by `player` with `row_mods` is listed; `friends`: lowercased names of
    /// the friends and the player.
    pub(crate) fn keeps(&self, player: &str, row_mods: &str, friends: &[String]) -> bool {
        matches_mod_filter(row_mods, self.mod_filter())
            && (self.scope != BoardScope::Friends
                || friends.iter().any(|f| f.eq_ignore_ascii_case(player)))
    }

    /// What an empty board says when its scope left nothing (None for all scores).
    pub(crate) fn empty_note(
        &self,
        online: bool,
        logged_in: bool,
        friends: usize,
    ) -> Option<String> {
        match self.scope {
            BoardScope::All => None,
            BoardScope::Mods => {
                let m = mod_filter_label(self.mods);
                Some(if online {
                    tr!(
                        "No online scores with {m} yet",
                        "{m} のオンラインスコアはまだありません",
                        "Онлайн-рекордов с {m} пока нет"; [] [m]
                    )
                } else {
                    tr!(
                        "No plays with {m} yet",
                        "{m} のプレイはまだありません",
                        "Игр с {m} пока нет"; [] [m]
                    )
                })
            }
            BoardScope::Friends if !logged_in => Some(
                tr!(
                    "Log in (F9) to see your friends' scores",
                    "ログイン (F9) するとフレンドのスコアが見られます",
                    "Войдите (F9), чтобы видеть рекорды друзей"
                )
                .to_string(),
            ),
            BoardScope::Friends if friends == 0 => Some(
                tr!(
                    "Add friends (F9) to see their scores here",
                    "フレンドを追加 (F9) するとここにスコアが出ます",
                    "Добавьте друзей (F9), чтобы видеть здесь их рекорды"
                )
                .to_string(),
            ),
            BoardScope::Friends => Some(
                tr!(
                    "No friends in this map's top 50 yet",
                    "このマップのトップ50にフレンドはまだいません",
                    "В топ-50 этой карты друзей пока нет"
                )
                .to_string(),
            ),
        }
    }
}

/// The scope's dropdown button in `[x, y]`, `h` tall and at most `max_w` wide (text `size`);
/// None where there's no room for it. Returns where it is, for its list.
fn scope_button(
    c: &mut Canvas,
    [x, y, max_w, h]: [f32; 4],
    size: f32,
    view: &ScopeView,
) -> Option<[f32; 4]> {
    use crate::style::{ink, tone};
    let label = view.scope.name(view.mods);
    let w = (Canvas::text_width(size, &label) + 22.0).min(max_w);
    if w < 30.0 {
        return None;
    }
    let hover = c.hovered(x, y, w, h);
    let fill = if view.open || hover {
        tone::CONTROL_HOVER
    } else {
        tone::CONTROL
    };
    let edge = if view.open || hover {
        tone::EDGE_HOVER
    } else {
        tone::EDGE
    };
    c.round_rect(
        [x, y],
        [w, h],
        4.0,
        rgba(fill, 0.95),
        rgba(edge, 1.0),
        tone::LINE,
    );
    let ink = if view.scope == BoardScope::All && !view.open && !hover {
        ink::SECONDARY
    } else {
        ink::PRIMARY
    };
    c.text(
        x + 7.0,
        Canvas::text_y_mid(y + h / 2.0, size),
        size,
        rgba(ink, 1.0),
        &Canvas::fit(size, w - 22.0, &label),
    );
    crate::browse::chevron(c, x + w - 8.0, y + h / 2.0, 2.5, !view.open, rgba(ink, 1.0));
    c.hit(x, y, w, h, hit::Hit::BoardScopeMenu);
    Some([x, y, w, h])
}

/// The scope dropdown's open list under its button `at`: the scopes the board offers, the one
/// shown ticked. A click anywhere else closes it.
pub(crate) fn draw_scope_menu(c: &mut Canvas, at: [f32; 4], online: bool, view: &ScopeView) {
    use crate::style::{ink, radius, tone};
    const ROW: f32 = 18.0;
    const PAD: f32 = 3.0;
    const SIZE: f32 = 6.5;
    let [bx, by, bw, bh] = at;
    let scopes = BoardScope::offered(online);
    let w = scopes
        .iter()
        .map(|s| Canvas::text_width(SIZE, &s.name(view.mods)) + 30.0)
        .fold(bw, f32::max);
    let h = scopes.len() as f32 * ROW + 2.0 * PAD;
    let (x, y) = (bx, by + bh + 3.0);
    c.hit(0.0, 0.0, c.width, c.height, hit::Hit::BoardScopeClose);
    c.round_rect(
        [x, y],
        [w, h],
        radius::PANEL,
        rgba(tone::PANEL, 0.98),
        rgba(tone::EDGE, 1.0),
        tone::LINE,
    );
    c.hit(x, y, w, h, hit::Hit::Overlay);
    for (k, &scope) in scopes.iter().enumerate() {
        let ry = y + PAD + k as f32 * ROW;
        let (rx, rw) = (x + PAD, w - 2.0 * PAD);
        let hover = c.hovered(rx, ry, rw, ROW);
        let picked = scope == view.scope;
        if hover {
            c.round_rect(
                [rx, ry],
                [rw, ROW],
                3.0,
                rgba(tone::CONTROL_HOVER, 1.0),
                rgba(0, 0.0),
                0.0,
            );
        }
        if picked {
            c.round_rect(
                [rx + 5.0, ry + ROW / 2.0 - 2.5],
                [5.0, 5.0],
                2.5,
                rgba(accent(), 1.0),
                rgba(0, 0.0),
                0.0,
            );
        }
        let ink = if picked || hover {
            ink::PRIMARY
        } else {
            ink::SECONDARY
        };
        c.text(
            rx + 15.0,
            Canvas::text_y_mid(ry + ROW / 2.0, SIZE),
            SIZE,
            rgba(ink, 1.0),
            &scope.name(view.mods),
        );
        c.hit(rx, ry, rw, ROW, hit::Hit::BoardScope(k as u8));
    }
}

/// The leaderboard's Local / Online buttons from `x`, and the way back to the preview and the
/// map's website ending at `right`;
/// returns the free span between them, for a hint.
fn board_tabs(
    c: &mut Canvas,
    x: f32,
    y: f32,
    online: bool,
    relax: bool,
    scope: &ScopeView,
    right: f32,
) -> ([f32; 2], Option<[f32; 4]>) {
    let mut tx = x;
    for (label, on) in [
        (tr!("Local", "ローカル", "Локально"), false),
        (tr!("Online", "オンライン", "Онлайн"), true),
    ] {
        let tw = Canvas::text_width(7.0, label) + 24.0;
        c.button(
            tx,
            y,
            tw,
            20.0,
            label,
            7.0,
            hit::Hit::BoardTab(on),
            on == online,
        );
        tx += tw + 6.0;
    }
    // With Relax on, these are its scores, which count apart.
    if relax {
        let label = "RELAX";
        let tw = Canvas::text_width(7.0, label) + 14.0;
        c.round_rect(
            [tx, y],
            [tw, 20.0],
            5.0,
            rgba(0xFFD34D, 0.15),
            rgba(0xFFD34D, 0.9),
            1.0,
        );
        c.text_centered(tx + tw / 2.0, y + 10.0, 7.0, rgba(0xFFD34D, 1.0), label);
        tx += tw + 6.0;
    }
    // Back to the preview at the far right, the website left of it.
    let back = tr!("< Preview", "< プレビュー", "< Превью");
    let bw = Canvas::text_width(7.0, back) + 24.0;
    c.button(
        right - bw,
        y,
        bw,
        20.0,
        back,
        7.0,
        hit::Hit::BoardPage,
        true,
    );
    let right = right - bw - 6.0;
    let label = tr!("Website", "ウェブ", "Сайт");
    let tw = Canvas::text_width(7.0, label) + 24.0;
    c.button(
        right - tw,
        y,
        tw,
        20.0,
        label,
        7.0,
        hit::Hit::BoardWebsite,
        false,
    );
    let button = scope_button(
        c,
        [tx, y, (right - tw - tx - 14.0).max(0.0), 20.0],
        7.0,
        scope,
    );
    if let Some([_, _, bw, _]) = button {
        tx += bw + 6.0;
    }
    ([tx + 4.0, right - tw - 10.0], button)
}

/// A leaderboard's message in place of its rows, centred under its buttons.
fn board_note(c: &mut Canvas, x: f32, y: f32, w: f32, note: &str) {
    for (k, line) in mobile::wrap(7.0, w - 16.0, note, 3).iter().enumerate() {
        let ly = y + BOARD_HEAD + 14.0 + k as f32 * 14.0;
        c.text_centered(x + w / 2.0, ly, 7.0, rgba(0x9a9ab0, 1.0), line);
    }
}

/// The server's scores for the selected map: each player's best (`board` None while loading).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_online_leaderboard(
    c: &mut Canvas,
    [x, y]: [f32; 2],
    w: f32,
    board: Option<&Result<Vec<online::OnlineScore>, String>>,
    me: &str,
    fits: usize,
    first: usize,
    relax: bool,
    scope: &ScopeView,
    empty_note: Option<String>,
) -> Option<[f32; 4]> {
    let ([free, free_end], button) = board_tabs(c, x, y, true, relax, scope, x + w);
    let note = match board {
        None => Some(tr!("loading...", "読み込み中...", "загрузка...").to_string()),
        Some(Err(e)) => Some(
            tr!("can't reach the server: {e}", "サーバーに届きません: {e}", "сервер недоступен: {e}"; [] [e]),
        ),
        Some(Ok(rows)) if rows.is_empty() => Some(empty_note.unwrap_or_else(|| {
            tr!(
                "no online scores yet - log in (F9) and finish a play",
                "オンラインのスコアはまだありません - ログイン (F9) してプレイを終えましょう",
                "онлайн-рекордов пока нет - войдите (F9) и доиграйте карту"
            )
            .to_string()
        })),
        Some(Ok(_)) => None,
    };
    if let Some(note) = note {
        board_note(c, x, y, w, &note);
        return button;
    }
    let Some(Ok(rows)) = board else {
        return button;
    };
    let hint = tr!(
        "click: results and replay",
        "クリック: リザルトとリプレイ",
        "клик: итоги и повтор"
    );
    c.text_right(
        free_end,
        y + 7.0,
        6.0,
        rgba(0x6f6f86, 1.0),
        &Canvas::fit_hints(6.0, free_end - free, hint),
    );
    let shown = rows.len().saturating_sub(first).min(fits);
    board_scrollbar(
        c,
        x + w + 5.0,
        y + BOARD_HEAD,
        shown.max(1),
        first,
        rows.len(),
    );
    for (k, r) in rows.iter().skip(first).take(fits).enumerate() {
        let line = BoardLine {
            place: first + k + 1,
            player: &r.player,
            score: r.score,
            accuracy: r.accuracy,
            combo: r.max_combo,
            pp: r.pp,
            rate: r.rate,
            mods: r.mods.concat(),
            miss: r.miss,
            date: r.date,
            mine: r.player.eq_ignore_ascii_case(me),
        };
        let ry = y + BOARD_HEAD + k as f32 * BOARD_ROW;
        board_row(c, x, ry, w, &line, hit::Hit::OnlineScoreRow(k), None);
    }
    button
}

/// A leaderboard row's height, the gap under it included.
pub(crate) const BOARD_ROW: f32 = 34.0;

/// What a leaderboard row shows, local or online.
pub(crate) struct BoardLine<'a> {
    pub(crate) place: usize,
    pub(crate) player: &'a str,
    pub(crate) score: u64,
    pub(crate) accuracy: f64,
    pub(crate) combo: u32,
    pub(crate) pp: Option<f64>,
    pub(crate) rate: f64,
    pub(crate) mods: String,
    pub(crate) miss: u32,
    pub(crate) date: u64,
    pub(crate) mine: bool,
}

impl<'a> BoardLine<'a> {
    /// A local play at `place`.
    pub(crate) fn local(place: usize, r: &'a scores::ScoreRow) -> Self {
        BoardLine {
            place,
            player: &r.player,
            score: r.score,
            accuracy: r.accuracy,
            combo: r.max_combo,
            pp: r.pp,
            rate: r.rate,
            mods: r.mods.clone(),
            miss: r.miss,
            date: r.date,
            mine: false,
        }
    }

    /// A play on the server at `place`, `me` the player logged in.
    pub(crate) fn online(place: usize, r: &'a online::OnlineScore, me: &str) -> Self {
        BoardLine {
            place,
            player: &r.player,
            score: r.score,
            accuracy: r.accuracy,
            combo: r.max_combo,
            pp: r.pp,
            rate: r.rate,
            mods: r.mods.concat(),
            miss: r.miss,
            date: r.date,
            mine: !me.is_empty() && r.player.eq_ignore_ascii_case(me),
        }
    }
}

/// What song select's embedded leaderboard has to show.
pub(crate) enum BoardShown<'a> {
    /// The rows from place `first` on (as many as fit), of `total`, and the player's own best
    /// pinned under them.
    Rows {
        rows: Vec<BoardLine<'a>>,
        first: usize,
        total: usize,
        best: Option<BoardLine<'a>>,
    },
    /// Nothing yet: why, said quietly.
    Note(String),
    /// The local board without a play.
    NoLocal,
}

/// The embedded leaderboard's parts (in the interface's own units): its tabs' row, a row, and
/// the pinned best's row; the room round them.
pub(crate) const SECTION_ROW: f32 = 34.0;
/// The right column's row of tabs over its body (`draw_column_tabs`): how tall it is.
pub(crate) const COLUMN_TAB_H: f32 = 24.0;
const SECTION_PAD: f32 = 8.0;
/// How far in from the section's sides its tabs and rows are: as far as the details and the
/// preview's lane above and under it.
const SECTION_INSET: f32 = 14.0;
/// Between two of the column's tabs.
const SECTION_TAB_GAP: f32 = 8.0;
/// The gap under a row (in `SECTION_ROW`).
const SECTION_ROW_GAP: f32 = 3.0;

/// Where the embedded leaderboard in `[x, y, w, h]` lists its rows (`best`: with the player's
/// best pinned under them), and how many fit.
pub(crate) fn section_rows([x, y, w, h]: [f32; 4], best: bool) -> ([f32; 4], usize) {
    let top = y + SECTION_PAD;
    let pinned = if best { SECTION_ROW + 6.0 } else { 0.0 };
    let room = (y + h - SECTION_PAD - pinned - top).max(0.0);
    let fits = ((room + SECTION_ROW_GAP) / SECTION_ROW).floor() as usize;
    let rows = [
        x + SECTION_INSET,
        top,
        w - 2.0 * SECTION_INSET - 6.0,
        fits as f32 * SECTION_ROW,
    ];
    (rows, fits)
}

/// What the right column's body shows (the main menu's look): the map's preview, or its local or
/// online leaderboard. One at a time, picked on the row of tabs over it (`draw_column_tabs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColumnTab {
    Preview,
    Local,
    Online,
}

/// The right column's row of tabs in `[x, y, w, h]`: Preview, Local and Online as words, the one
/// shown bright with a bar of the accent under it, the others muted (brighter under the pointer);
/// with Relax on and a board shown, a RELAX badge after them (its scores count apart); the way to
/// the map's website at the right.
pub(crate) fn draw_column_tabs(
    c: &mut Canvas,
    [x, y, w, h]: [f32; 4],
    tab: ColumnTab,
    relax: bool,
    scope: &ScopeView,
) -> Option<[f32; 4]> {
    use crate::style::ink;
    let (ty, th) = (y + (h - 18.0) / 2.0, 18.0);
    let tabs = [
        (
            tr!("Preview", "プレビュー", "Превью"),
            tab == ColumnTab::Preview,
            hit::Hit::PreviewTab,
        ),
        (
            tr!("Local", "ローカル", "Локально"),
            tab == ColumnTab::Local,
            hit::Hit::BoardTab(false),
        ),
        (
            tr!("Online", "オンライン", "Онлайн"),
            tab == ColumnTab::Online,
            hit::Hit::BoardTab(true),
        ),
    ];
    let mut tx = crate::style::tab_row(c, [x + SECTION_INSET, y, h], SECTION_TAB_GAP, &tabs);
    // With Relax on, the boards are its scores, which count apart.
    if relax && tab != ColumnTab::Preview {
        let label = "RELAX";
        let tw = Canvas::text_width(6.0, label) + 12.0;
        crate::style::badge(c, [tx + 4.0, ty + 2.0, tw, th - 4.0], 0xFFD34D);
        let ink = rgba(0xFFD34D, 1.0);
        c.text_centered(
            tx + 4.0 + tw / 2.0,
            Canvas::text_y_mid(ty + th / 2.0, 6.0),
            6.0,
            ink,
            label,
        );
        tx += tw + 8.0;
    }
    // The map's website at the right.
    let label = tr!("Website", "ウェブ", "Сайт");
    let ww = Canvas::text_width(6.5, label) + 12.0;
    let web_x = x + w - SECTION_INSET - ww;
    let button = (tab != ColumnTab::Preview)
        .then(|| {
            scope_button(
                c,
                [tx + 4.0, ty + 2.0, (web_x - tx - 10.0).max(0.0), th - 4.0],
                6.0,
                scope,
            )
        })
        .flatten();
    let ww = Canvas::text_width(6.0, label) + 16.0;
    let wx = x + w - SECTION_INSET - ww;
    let hover = c.hovered(wx, ty, ww, th);
    let col = if hover { ink::PRIMARY } else { ink::CAPTION };
    c.text_centered(
        wx + ww / 2.0,
        Canvas::text_y_mid(ty + th / 2.0, 6.0),
        6.0,
        rgba(col, 1.0),
        label,
    );
    c.hit(wx, ty, ww, th, hit::Hit::BoardWebsite);
    button
}

/// Song select's leaderboard as the right column's body in `rect` (the main menu's look, its
/// tabs over it: `draw_column_tabs`): the plays as dense two-line
/// rows (the place, the player's picture and name, the mods and the pp; under it accuracy,
/// combo, misses, the speed and when), a scroll bar, and the player's best pinned at the bottom.
/// `video`: the local board, whose rows can be exported (under the pointer).
pub(crate) fn draw_board_section(c: &mut Canvas, rect: [f32; 4], online: bool, shown: &BoardShown) {
    use crate::style::{Surface, ink, radius, surface};
    let [x, y, w, h] = rect;
    match shown {
        BoardShown::Rows {
            rows,
            first,
            total,
            best,
        } => {
            let ([rx, ry, rw, _], fits) = section_rows(rect, best.is_some());
            for (k, line) in rows.iter().enumerate() {
                let at = [
                    rx,
                    ry + k as f32 * SECTION_ROW,
                    rw,
                    SECTION_ROW - SECTION_ROW_GAP,
                ];
                let hit = if online {
                    hit::Hit::OnlineScoreRow(k)
                } else {
                    hit::Hit::ScoreRow(k)
                };
                let video = (!online).then_some(hit::Hit::ScoreVideo(k));
                dense_row(c, at, line, hit, video, false);
            }
            // The scroll bar right of the rows.
            if *total > fits && fits > 0 {
                let bh = fits as f32 * SECTION_ROW - SECTION_ROW_GAP;
                let thumb = (bh * fits as f32 / *total as f32).max(10.0);
                let at = (bh - thumb) * *first as f32 / (*total - fits) as f32;
                let sx = rx + rw + 3.0;
                c.round_rect(
                    [sx, ry],
                    [2.0, bh],
                    1.0,
                    rgba(0x2a2a38, 1.0),
                    rgba(0, 0.0),
                    0.0,
                );
                let thumb_fill = rgba(accent(), 0.9);
                c.round_rect(
                    [sx, ry + at],
                    [2.0, thumb],
                    1.0,
                    thumb_fill,
                    thumb_fill,
                    0.0,
                );
            }
            // The player's best, pinned under a line at the bottom.
            if let Some(best) = best {
                let by = y + h - SECTION_PAD - (SECTION_ROW - SECTION_ROW_GAP);
                crate::style::rule(c, rx, by - 4.0, rw);
                let hit = if online {
                    hit::Hit::OnlineScoreRow(rows.len())
                } else {
                    hit::Hit::ScoreRow(rows.len())
                };
                let at = [rx, by, rw, SECTION_ROW - SECTION_ROW_GAP];
                c.round_rect(
                    [at[0], at[1]],
                    [at[2], at[3]],
                    radius::SMALL,
                    rgba(accent(), 0.08),
                    rgba(accent(), 0.0),
                    0.0,
                );
                dense_row(c, at, best, hit, None, true);
            }
        }
        BoardShown::Note(note) => section_note(c, rect, note),
        BoardShown::NoLocal => {
            // Calm: a line saying so, and the way to the online board.
            let mid = y + h / 2.0 - 16.0;
            let none = tr!(
                "No plays on this map yet",
                "このマップのプレイはまだありません",
                "На этой карте пока нет игр"
            );
            c.text_centered(x + w / 2.0, mid, 7.0, rgba(ink::CAPTION, 1.0), none);
            let label = tr!(
                "Show online scores",
                "オンラインのスコアを見る",
                "Показать онлайн"
            );
            let bw = Canvas::text_width(7.0, label) + 24.0;
            let (bx, by, bh) = (x + (w - bw) / 2.0, mid + 16.0, 20.0);
            let hover = c.hovered(bx, by, bw, bh);
            let level = if hover {
                Surface::Lifted
            } else {
                Surface::Raised
            };
            surface(c, [bx, by, bw, bh], radius::CONTROL, level);
            c.round_rect(
                [bx, by],
                [bw, bh],
                radius::CONTROL,
                rgba(0, 0.0),
                rgba(crate::style::tone::EDGE, 1.0),
                crate::style::tone::LINE,
            );
            let col = if hover { ink::PRIMARY } else { ink::SECONDARY };
            c.text_centered(
                bx + bw / 2.0,
                Canvas::text_y_mid(by + bh / 2.0, 7.0),
                7.0,
                rgba(col, 1.0),
                label,
            );
            c.hit(bx, by, bw, bh, hit::Hit::BoardTab(true));
        }
    }
}

/// A leaderboard section's message in place of its rows, in their middle.
fn section_note(c: &mut Canvas, [x, y, w, h]: [f32; 4], note: &str) {
    let lines = mobile::wrap(7.0, w - 32.0, note, 3);
    let step = Canvas::text_height(7.0) + 4.0;
    let top = y + (h - lines.len() as f32 * step) / 2.0;
    for (k, line) in lines.iter().enumerate() {
        let ink = rgba(crate::style::ink::CAPTION, 1.0);
        c.text_centered(x + w / 2.0, top + k as f32 * step, 7.0, ink, line);
    }
}

/// One play as a dense two-line row in `[x, y, w, h]`, as the profile's best performances are:
/// the place, the player's picture, their name and the mods, the pp at the right; under it how
/// it went and when. `video`: the export button, under the pointer. `pinned`: the player's best
/// pinned under the rows, marked PB in the place's stead (the place goes under it).
fn dense_row(
    c: &mut Canvas,
    [x, y, w, h]: [f32; 4],
    l: &BoardLine,
    hit: hit::Hit,
    video: Option<hit::Hit>,
    pinned: bool,
) {
    use crate::style::{Surface, ink, radius, tile};
    let hover = c.hovered(x, y, w, h);
    // A tile of a tone a step lighter than the panel's, no line round it; lifted under the
    // pointer, and the pinned best on the lifted one.
    let level = if hover || pinned {
        Surface::Lifted
    } else {
        Surface::Raised
    };
    tile(c, [x, y, w, h], radius::SMALL, level);
    // The player's own play: a bar of the accent down its left edge.
    if l.mine {
        c.rect(x, y + 3.0, 2.0, h - 6.0, rgba(accent(), 1.0));
    }
    c.hit(x, y, w, h, hit);
    // The podium in gold, silver and bronze.
    let medal = match l.place {
        1 => Some(0xFFD34D),
        2 => Some(0xC8D2E6),
        3 => Some(0xE0995E),
        _ => None,
    };
    let mid = y + h / 2.0;
    let place = format!("#{}", l.place);
    if pinned {
        c.text_centered(
            x + 14.0,
            Canvas::text_y_mid(mid, 7.0),
            7.0,
            rgba(accent(), 1.0),
            "PB",
        );
    } else {
        let place_ink = rgba(medal.unwrap_or(ink::CAPTION), 1.0);
        c.text_centered(
            x + 14.0,
            Canvas::text_y_mid(mid, 7.0),
            7.0,
            place_ink,
            &place,
        );
    }
    c.avatar(l.player, x + 36.0, mid, 8.0, accent(), 1.0);
    let tx = x + 50.0;
    // The two lines' ink a quarter of the room in from the row's top and bottom (at most 4) and
    // the rest between them, so the age reads apart from the value over it (text on a phone's
    // grid comes out taller).
    let (name_h, under_h) = (Canvas::text_height(8.0), Canvas::text_height(6.0));
    let pad = ((h - name_h - under_h) / 4.0).clamp(0.0, 4.0);
    let top = Canvas::text_y_at(y + pad, 8.0);
    let under = Canvas::text_y_at(y + h - pad - under_h, 6.0);
    // Top line: the name and the mods, the pp (or the score without any) at the right.
    let mut right = x + w - 8.0;
    let (value, value_ink) = match l.pp {
        Some(pp) => (format!("{pp:.0}pp"), 0xff8ad8),
        None => (format!("{}", l.score), ink::SECONDARY),
    };
    c.text_right(right, top, 8.0, rgba(value_ink, 1.0), &value);
    let value_w = Canvas::text_width(8.0, &value);
    let mods = if l.mods.is_empty() {
        String::new()
    } else {
        format!("+{}", l.mods)
    };
    let mods_w = if mods.is_empty() {
        0.0
    } else {
        Canvas::text_width(6.0, &mods) + 8.0
    };
    let name_room = (right - value_w - 10.0 - mods_w - tx).max(0.0);
    let white = rgba(ink::PRIMARY, 1.0);
    let nw = social::styled_name(c, tx, top, 8.0, l.player, white, name_room);
    if !mods.is_empty() {
        let room = right - value_w - 10.0 - (tx + nw + 8.0);
        let mods = Canvas::fit(6.0, room.max(0.0), &mods);
        c.text(tx + nw + 8.0, top + 1.0, 6.0, rgba(0xFFC66B, 1.0), &mods);
    }
    // Under it: how it went, and when at the right (the export button there under the pointer).
    let when = scores::age(l.date);
    if let (Some(video), true) = (video, hover) {
        let label = score_video_label();
        let bw = score_video_width();
        let (bx, bh) = (right - bw, 12.0);
        c.button(bx, under - 3.0, bw, bh, label, 6.0, video, false);
        right = bx - 6.0;
    } else {
        c.text_right(right, under, 6.0, rgba(ink::CAPTION, 1.0), &when);
        right -= Canvas::text_width(6.0, &when) + 8.0;
    }
    let mut parts = Vec::new();
    if pinned {
        parts.push((place, medal.unwrap_or(ink::SECONDARY)));
    }
    parts.extend([
        (format!("{:.2}%", l.accuracy * 100.0), ink::PRIMARY),
        (format!("{}x", l.combo), ink::SECONDARY),
        (miss_label(l.miss), ink::SECONDARY),
    ]);
    if (l.rate - 1.0).abs() > 1e-6 {
        parts.push((format!("{:.2}x", l.rate), 0x4fb4ff));
    }
    let mut px = tx;
    for (k, (text, colour)) in parts.into_iter().enumerate() {
        if k > 0 {
            let dot = rgba(ink::CAPTION, 1.0);
            px += c.text(px, under, 6.0, dot, " · ");
        }
        let shown = Canvas::fit(6.0, right - px, &text);
        if shown.is_empty() {
            break;
        }
        px += c.text(px, under, 6.0, rgba(colour, 1.0), &shown);
        if shown != text {
            break;
        }
    }
}

/// One play on a leaderboard, a card at `ry`: its place, the player's picture, then their name
/// (as chat shows it) over how it went, the score and when on the right. `video`: the local
/// board's export button, at the far right.
#[allow(clippy::too_many_arguments)]
fn board_row(
    c: &mut Canvas,
    x: f32,
    ry: f32,
    w: f32,
    l: &BoardLine,
    hit: hit::Hit,
    video: Option<hit::Hit>,
) {
    let h = BOARD_ROW - 4.0;
    let hover = c.hovered(x, ry, w, h);
    let bg = if hover {
        0x262634
    } else if l.mine {
        0x23232f
    } else {
        0x15151d
    };
    // The podium in gold, silver and bronze.
    let medal = match l.place {
        1 => Some(0xFFD34D),
        2 => Some(0xC8D2E6),
        3 => Some(0xE0995E),
        _ => None,
    };
    let edge = if l.mine {
        accent()
    } else {
        medal.unwrap_or(0x2a2a38)
    };
    let edge_a = if l.mine || medal.is_none() { 1.0 } else { 0.45 };
    c.round_rect(
        [x, ry],
        [w, h],
        7.0,
        rgba(bg, 0.92),
        rgba(edge, edge_a),
        1.0,
    );
    c.hit(x, ry, w, h, hit);
    let mid = ry + h / 2.0;
    let place = format!("#{}", l.place);
    let place_colour = medal.unwrap_or(0x9a9ab0);
    c.text_centered(x + 16.0, mid, 8.0, rgba(place_colour, 1.0), &place);
    c.avatar(l.player, x + 42.0, mid, 10.0, accent(), 1.0);
    let tx = x + 58.0;
    let mut right = x + w - 8.0;
    // The video button only on the row under the pointer: the rest keep its room for the
    // name and what the play was (a narrow board, 4:3, cut both).
    // It sits on the top line, so the line under it keeps the row's whole width.
    let full_right = right;
    if let Some(video) = video.filter(|_| hover) {
        let bw = score_video_width();
        right -= bw;
        c.button(
            right,
            ry + 3.0,
            bw,
            12.0,
            score_video_label(),
            6.0,
            video,
            false,
        );
        right -= 10.0;
    }
    let (top, under) = (ry + 5.0, ry + 18.0);
    // Top line: the player, the score at the right.
    let score = format!("{:08}", l.score);
    let score_w = Canvas::text_width(8.0, &score);
    c.text_right(right, top, 8.0, rgba(0xffffff, 1.0), &score);
    let white = rgba(0xffffff, 1.0);
    social::styled_name(
        c,
        tx,
        top,
        8.0,
        l.player,
        white,
        right - score_w - 10.0 - tx,
    );
    // What the play was played with comes right after the accuracy, so a narrow board cuts
    // the combo rather than the mods and the speed.
    let mut parts = vec![(format!("{:.2}%", l.accuracy * 100.0), 0xdedeea)];
    if !l.mods.is_empty() {
        parts.push((format!("+{}", l.mods), 0xFFC66B));
    }
    if (l.rate - 1.0).abs() > 1e-6 {
        parts.push((format!("{:.2}x", l.rate), 0x4fb4ff));
    }
    if let Some(pp) = l.pp {
        parts.push((format!("{pp:.0}pp"), 0xff8ad8));
    }
    parts.push((format!("{}x", l.combo), 0x9a9ab0));
    // Misses and age at the right; the age gives way when the accuracy, mods and speed
    // (the parts before pp) wouldn't fit beside it.
    let first: f32 = parts
        .iter()
        .take_while(|(t, _)| !t.ends_with("pp"))
        .map(|(t, _)| Canvas::text_width(6.5, t) + 8.0)
        .sum();
    let mut when = misses_and_age(l.miss, l.date);
    if tx + first + 2.0 + Canvas::text_width(6.5, &when) > full_right {
        when = miss_label(l.miss);
    }
    let when_w = Canvas::text_width(6.5, &when);
    c.text_right(full_right, under, 6.5, rgba(0x6f6f86, 1.0), &when);
    let end = full_right - when_w - 10.0;
    let mut px = tx;
    for (text, colour) in parts {
        let shown = Canvas::fit(6.5, end - px, &text);
        if shown.is_empty() {
            break;
        }
        px += c.text(px, under, 6.5, rgba(colour, 1.0), &shown) + 8.0;
        if shown != text {
            break;
        }
    }
}

/// A leaderboard row's "3 miss".
fn miss_label(miss: u32) -> String {
    tr!("{miss} miss", "ミス{miss}", "{miss} мимо"; [] [miss])
}

/// A leaderboard row's "3 miss  2d".
pub(crate) fn misses_and_age(miss: u32, date: u64) -> String {
    let age = scores::age(date);
    tr!("{miss} miss  {age}", "ミス{miss}  {age}", "{miss} мимо  {age}"; [] [miss, age])
}

/// Local scores for the selected map, under the song select panel: `rows` from place `first`
/// on, of `total`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_leaderboard(
    c: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    rows: &[&scores::ScoreRow],
    first: usize,
    total: usize,
    relax: bool,
    scope: &ScopeView,
) -> Option<[f32; 4]> {
    let ([free, free_end], button) = board_tabs(c, x, y, false, relax, scope, x + w);
    if rows.is_empty() {
        let none = scope.empty_note(false, false, 0).unwrap_or_else(|| {
            tr!(
                "No plays yet: finish one to set a score.",
                "まだありません - プレイを終えると記録されます",
                "пока нет - доиграйте карту"
            )
            .to_string()
        });
        board_note(c, x, y, w, &none);
        return button;
    }
    let room = free_end - free;
    let hint = tr!(
        "click: results and replay   video: export it",
        "クリック: リザルトとリプレイ   動画: 書き出し",
        "клик: итоги и повтор   видео: экспорт"
    );
    c.text_right(
        free_end,
        y + 7.0,
        6.0,
        rgba(0x6f6f86, 1.0),
        &Canvas::fit_hints(6.0, room, hint),
    );
    for (k, r) in rows.iter().enumerate() {
        let line = BoardLine {
            place: first + k + 1,
            player: &r.player,
            score: r.score,
            accuracy: r.accuracy,
            combo: r.max_combo,
            pp: r.pp,
            rate: r.rate,
            mods: r.mods.clone(),
            miss: r.miss,
            date: r.date,
            mine: false,
        };
        let ry = y + BOARD_HEAD + k as f32 * BOARD_ROW;
        let video = Some(hit::Hit::ScoreVideo(k));
        board_row(c, x, ry, w, &line, hit::Hit::ScoreRow(k), video);
    }
    board_scrollbar(
        c,
        x + w + 5.0,
        y + BOARD_HEAD,
        rows.len().max(1),
        first,
        total.max(rows.len()),
    );
    button
}

/// A song select divider in `rect` (`upright`: between left and right, else between top and
/// bottom): a short grip, lit along its length while hovered or dragged. Only the grip takes the
/// mouse, not the whole edge: passing along it shouldn't light it up.
pub(crate) fn draw_divider(
    c: &mut Canvas,
    [x, y, w, h]: [f32; 4],
    upright: bool,
    dragging: bool,
    hit: hit::Hit,
) {
    const GRIP: f32 = 48.0;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let [gx, gy, gw, gh] = if upright {
        [x, cy - GRIP / 2.0, w, GRIP]
    } else {
        [cx - GRIP / 2.0, y, GRIP, h]
    };
    let lit = dragging || c.hovered(gx, gy, gw, gh);
    if upright {
        let len = if lit { h } else { 28.0 };
        c.round_rect(
            [cx - 1.0, cy - len / 2.0],
            [2.0, len],
            1.0,
            rgba(if lit { accent() } else { 0x3a3a4e }, 1.0),
            rgba(0, 0.0),
            0.0,
        );
    } else {
        let len = if lit { w } else { 28.0 };
        c.round_rect(
            [cx - len / 2.0, cy - 1.0],
            [len, 2.0],
            1.0,
            rgba(if lit { accent() } else { 0x3a3a4e }, 1.0),
            rgba(0, 0.0),
            0.0,
        );
    }
    c.hit(gx, gy, gw, gh, hit);
}

/// A leaderboard's scroll bar right of its rows, when there are more than the `shown`.
fn board_scrollbar(c: &mut Canvas, x: f32, y: f32, shown: usize, first: usize, total: usize) {
    if total <= shown || shown == 0 {
        return;
    }
    let h = shown as f32 * BOARD_ROW - 4.0;
    let thumb = (h * shown as f32 / total as f32).max(10.0);
    let at = (h - thumb) * first as f32 / (total - shown) as f32;
    c.round_rect(
        [x, y],
        [3.0, h],
        1.5,
        rgba(0x2a2a38, 1.0),
        rgba(0, 0.0),
        0.0,
    );
    c.round_rect(
        [x, y + at],
        [3.0, thumb],
        1.5,
        rgba(accent(), 0.9),
        rgba(0, 0.0),
        0.0,
    );
}

/// Fetches a map's online leaderboard on a background thread.
pub(crate) fn fetch_board(
    server: String,
    map: u64,
    relax: bool,
) -> Receiver<Result<Vec<online::OnlineScore>, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let rows =
            online::call(&server, online::Request::MapScores { map, relax }).and_then(
                |r| match r {
                    online::Reply::Scores(rows) => Ok(rows),
                    _ => Err(crate::lang::odd_reply()),
                },
            );
        let _ = tx.send(rows);
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regression::harness::shows;

    /// Discord idea "See mods and rates on the leaderboards" (a 4:3 screen's narrow board): the
    /// mods and the speed come right after the accuracy, so the row cuts the combo instead, and
    /// the video button only takes room on the row under the pointer.
    #[test]
    fn a_narrow_board_row_keeps_the_name_mods_and_speed() {
        let line = BoardLine {
            place: 4,
            player: "WinterSnowfall",
            score: 987_654,
            accuracy: 0.9712,
            combo: 812,
            pp: Some(321.0),
            rate: 1.25,
            mods: "HD,HR".into(),
            miss: 3,
            date: 0,
            mine: false,
        };
        let draw = |mouse: (f32, f32)| {
            let mut c = Canvas {
                audit: true,
                ..Default::default()
            };
            c.clear(640.0);
            c.mouse = mouse;
            let video = Some(hit::Hit::ScoreVideo(0));
            board_row(&mut c, 0.0, 0.0, 230.0, &line, hit::Hit::ScoreRow(0), video);
            c
        };
        let c = draw((-1000.0, -1000.0));
        assert!(shows(&c, "WinterSnowfall"), "the whole name");
        assert!(shows(&c, "+HD,HR"), "the mods");
        assert!(shows(&c, "1.25x"), "the speed: {:?}", c.texts);
        assert!(shows(&c, "3 miss"), "the misses: {:?}", c.texts);
        assert!(
            !c.hits.iter().any(|h| h.hit == hit::Hit::ScoreVideo(0)),
            "no video button off the pointer"
        );
        let c = draw((100.0, 10.0));
        assert!(
            c.hits.iter().any(|h| h.hit == hit::Hit::ScoreVideo(0)),
            "the video button under the pointer"
        );
        assert!(shows(&c, "+HD,HR"), "the mods still");
    }

    #[test]
    fn mod_filter_matches_normalized_mod_combinations_and_nm() {
        assert_eq!(mod_filter_label(mods::Mods::NONE), "NM");
        assert_eq!(mod_filter_label(mods::Mods::parse("HD,HR")), "HRHD");

        assert!(matches_mod_filter("HDHR", None));
        assert!(matches_mod_filter("", None));

        // NM matches only nomod plays.
        assert!(matches_mod_filter("", Some(mods::Mods::NONE)));
        assert!(!matches_mod_filter("HD", Some(mods::Mods::NONE)));

        // Mod order and separators in the row string do not matter.
        let hdhr = Some(mods::Mods::parse("HD,HR"));
        assert!(matches_mod_filter("HDHR", hdhr));
        assert!(matches_mod_filter("HRHD", hdhr));
        assert!(matches_mod_filter("HD,HR", hdhr));
        assert!(!matches_mod_filter("HD", hdhr));
        assert!(!matches_mod_filter("HDDT", hdhr));
    }
}
