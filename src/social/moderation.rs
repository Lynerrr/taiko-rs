use super::*;

#[derive(Default)]
pub(super) struct Log {
    offset: Cell<usize>,
    viewport: Cell<Option<([f32; 4], usize)>>,
}

impl Social {
    pub(crate) fn scroll_admin_log(&mut self, notches: i32, pointer: Option<(f32, f32)>) -> bool {
        if self.tab != Tab::Admin {
            return false;
        }
        let Some(([x, y, w, h], max)) = self.admin_log.viewport.get() else {
            return false;
        };
        if let Some((px, py)) = pointer
            && !(px >= x && px <= x + w && py >= y && py <= y + h)
        {
            return false;
        }
        let offset = self.admin_log.offset.get() as i64 - i64::from(notches);
        self.admin_log
            .offset
            .set(offset.clamp(0, max as i64) as usize);
        true
    }
}

pub(super) fn draw_tab(
    c: &mut Canvas,
    s: &Social,
    rows: &[Row],
    cursor: usize,
    [inner, list_top, iw, height]: [f32; 4],
    a: f32,
) -> &'static str {
    let bottom = list_top + height;
    let mut top = list_top;
    // The server at a glance.
    let stats = match &s.overview {
        Some(o) => format!(
            "up {}   {} online   {} accounts   {} sessions   {} lobbies",
            crate::admin::span(o.uptime_secs),
            o.players.len(),
            o.accounts,
            o.sessions,
            o.rooms.len()
        ),
        None => "asking the server...".into(),
    };
    c.text(
        inner + 3.0,
        top,
        6.5,
        rgba(SOFT_TEXT, a),
        &Canvas::fit(6.5, iw - 6.0, &stats),
    );
    top += Canvas::text_height(6.5) + 6.0;
    // A lookup, or the commands, over the list.
    if let Some((title, lines)) = &s.info {
        let lh = Canvas::text_height(6.5) + 3.0;
        let mut shown: Vec<String> = lines.iter().flat_map(|l| wrap(l, banner_width())).collect();
        // As many as leave a few rows of the list showing under it.
        let room = ((bottom - top - Canvas::text_height(7.0) - 9.0 - 80.0) / lh)
            .floor()
            .max(1.0) as usize;
        if shown.len() > room {
            let more = shown.len() + 1 - room;
            shown.truncate(room - 1);
            shown.push(tr!(
                "... and {more} more",
                "…ほか {more} 行",
                "… и ещё {more}";
                [] [more]
            ));
        }
        let h = Canvas::text_height(7.0) + 9.0 + shown.len() as f32 * lh;
        c.round_rect(
            [inner, top],
            [iw, h],
            5.0,
            rgba(HEADER_BG, a),
            rgba(accent(), 0.6 * a),
            1.0,
        );
        c.text(
            inner + 7.0,
            top + 4.0,
            7.0,
            rgba(accent(), a),
            &Canvas::fit(7.0, iw - 60.0, title),
        );
        c.text_right(
            inner + iw - 7.0,
            top + 4.5,
            6.0,
            rgba(DIM_TEXT, a),
            "Esc hides",
        );
        for (k, l) in shown.iter().enumerate() {
            c.text(
                inner + 7.0,
                top + Canvas::text_height(7.0) + 7.0 + k as f32 * lh,
                6.5,
                rgba(0xdedeea, a),
                l,
            );
        }
        top += h + 6.0;
    }
    let entries = s.overview.as_ref().map_or(&[][..], |o| &o.log[..]);
    let line_h = Canvas::text_height(6.0) + 3.0;
    let available = bottom - top;
    let lines = (((available / 3.0 - heading_h()) / line_h).max(0.0) as usize).min(entries.len());
    let log_h = if lines == 0 {
        0.0
    } else {
        heading_h() + lines as f32 * line_h + 4.0
    };
    let ry = draw_rows(c, s, rows, cursor, inner, iw, top, bottom - log_h, 0, a);
    if lines == 0 {
        s.admin_log.viewport.set(None);
    } else {
        let y = ry + 4.0;
        let max = entries.len().saturating_sub(lines);
        let offset = s.admin_log.offset.get().min(max);
        s.admin_log.offset.set(offset);
        s.admin_log
            .viewport
            .set(Some(([inner, y, iw, log_h - 4.0], max)));
        section(
            c,
            inner,
            iw,
            y,
            tr!("LOG", "ログ", "ЖУРНАЛ"),
            entries.len(),
            a,
        );
        for (i, entry) in entries.iter().rev().skip(offset).take(lines).enumerate() {
            c.text(
                inner + 3.0,
                y + heading_h() + i as f32 * line_h,
                6.0,
                rgba(DIM_TEXT, a),
                &Canvas::fit(6.0, iw - 6.0, entry),
            );
        }
    }
    match rows[cursor] {
        Row::AdminPlayer(_) => {
            "Ctrl+W watch  Ctrl+M mute  Ctrl+K kick  Ctrl+L look up  Ctrl+P profile"
        }
        Row::AdminRoom(_) => "Ctrl+J join  Del close the lobby  Up/Down",
        _ => "type a /command, Enter runs it  /help  Up/Down",
    }
}

pub(super) fn draw_row(
    c: &mut Canvas,
    s: &Social,
    row: Row,
    [inner, ry, iw, bh]: [f32; 4],
    sel: bool,
    bg: u32,
    a: f32,
) {
    let active = sel || c.hovered(inner, ry, iw, bh);
    let ty = ry + bh / 2.0 - 3.5;
    let by = ry + (bh - button_h()) / 2.0;
    match row {
        Row::AdminInput => {
            let hint = tr!(
                "Type a command (/help lists them)",
                "コマンドを入力（一覧は /help）",
                "Введите команду (/help покажет список)"
            );
            if sel {
                c.input(
                    crate::text_input::Field::Social,
                    [inner + 9.0, ty, iw - 18.0, 9.0],
                    7.0,
                    &s.input,
                    hint,
                    rgba(0xffffff, a),
                    false,
                    true,
                );
            } else {
                c.text(
                    inner + 9.0,
                    ty,
                    7.0,
                    rgba(SOFT_TEXT, a),
                    &Canvas::fit(7.0, iw - 18.0, hint),
                );
            }
        }
        Row::AdminPlayer(k) => {
            let Some(p) = s.overview.as_ref().and_then(|o| o.players.get(k)) else {
                return;
            };
            let target = Target::AdminPlayer(name_id(&p.name));
            face(
                c,
                &p.name,
                inner + 15.0,
                ry + bh / 2.0,
                9.0,
                p.activity.as_ref(),
                bg,
                a,
            );
            let now = crate::discord::unix_now();
            let muted = p.muted_until.filter(|&t| t > now);
            let mut bx = inner + iw - 5.0;
            if active {
                bx = button(
                    c,
                    bx,
                    by,
                    "kick",
                    Hit::SocialAction(target, Action::Kick),
                    a,
                ) - 4.0;
                bx = button(
                    c,
                    bx,
                    by,
                    if muted.is_some() { "unmute" } else { "mute" },
                    Hit::SocialAction(target, Action::Mute),
                    a,
                ) - 4.0;
                bx = button(
                    c,
                    bx,
                    by,
                    "info",
                    Hit::SocialAction(target, Action::Lookup),
                    a,
                ) - 4.0;
                if matches!(p.activity, Some(Activity::Playing { .. } | Activity::Menus)) {
                    bx = button(
                        c,
                        bx,
                        by,
                        "watch",
                        Hit::SocialAction(target, Action::Watch),
                        a,
                    ) - 4.0;
                }
            } else if let Some(t) = muted {
                bx = tag(
                    c,
                    bx,
                    by,
                    &format!("muted {}", crate::admin::span(t - now)),
                    a,
                ) - 4.0;
            }
            let name = if p.connections > 1 {
                format!("{}  x{}", p.name, p.connections)
            } else {
                p.name.clone()
            };
            let what = p
                .activity
                .as_ref()
                .map(Activity::describe)
                .unwrap_or_default();
            c.text(
                inner + 31.0,
                ry + crate::mobile::pick(5.0, 9.0),
                8.0,
                rgba(0xffffff, a),
                &Canvas::fit(8.0, bx - inner - 34.0, &name),
            );
            c.text(
                inner + 31.0,
                ry + crate::mobile::pick(16.0, 29.0),
                6.5,
                rgba(SOFT_TEXT, a),
                &Canvas::fit(6.5, bx - inner - 34.0, &what),
            );
        }
        Row::AdminRoom(k) => {
            let Some(r) = s.overview.as_ref().and_then(|o| o.rooms.get(k)) else {
                return;
            };
            let target = Target::AdminRoom(r.id);
            c.round_rect(
                [inner + 6.0, ry + bh / 2.0 - 9.0],
                [18.0, 18.0],
                5.0,
                rgba(0x4fb4ff, 0.25 * a),
                rgba(0x4fb4ff, a),
                1.0,
            );
            c.text_centered(
                inner + 15.0,
                ry + bh / 2.0 - 3.0,
                6.0,
                rgba(0x4fb4ff, a),
                &r.id.to_string(),
            );
            let mut bx = inner + iw - 5.0;
            if active {
                bx = button(
                    c,
                    bx,
                    by,
                    "close",
                    Hit::SocialAction(target, Action::CloseRoom),
                    a,
                ) - 4.0;
                bx = button(
                    c,
                    bx,
                    by,
                    "join",
                    Hit::SocialAction(target, Action::Join),
                    a,
                ) - 4.0;
            }
            let state = match (&r.map, r.in_match) {
                (Some(m), true) => format!("playing {m}"),
                (Some(m), false) => m.clone(),
                (None, _) => "no map yet".into(),
            };
            let what = format!("{}  {} in it  {state}", r.host, r.players);
            c.text(
                inner + 31.0,
                ry + crate::mobile::pick(5.0, 9.0),
                8.0,
                rgba(0xffffff, a),
                &Canvas::fit(8.0, bx - inner - 34.0, &r.title),
            );
            c.text(
                inner + 31.0,
                ry + crate::mobile::pick(16.0, 29.0),
                6.5,
                rgba(SOFT_TEXT, a),
                &Canvas::fit(6.5, bx - inner - 34.0, &what),
            );
        }
        _ => unreachable!(),
    }
}
