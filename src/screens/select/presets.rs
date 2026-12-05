//! Mod presets in the song select: naming one, deleting one, and their keys.

#[allow(unused_imports)]
use crate::*;

/// The mod preset (0-8) a digit key 1-9 (top row or keypad) picks in the mod select.
pub(crate) fn preset_key(code: KeyCode) -> Option<usize> {
    use KeyCode::*;
    [
        (Digit1, Numpad1),
        (Digit2, Numpad2),
        (Digit3, Numpad3),
        (Digit4, Numpad4),
        (Digit5, Numpad5),
        (Digit6, Numpad6),
        (Digit7, Numpad7),
        (Digit8, Numpad8),
        (Digit9, Numpad9),
    ]
    .iter()
    .position(|&(a, b)| code == a || code == b)
}

/// Over the mod select: is preset `k` (named `name`) to be deleted?
pub(crate) fn draw_preset_deleting(c: &mut Canvas, k: usize, name: &str) {
    c.hits.clear();
    let w = c.width;
    c.rect(0.0, 0.0, w, 480.0, rgba(0x000000, 0.85));
    let bw = (w - 32.0).min(460.0);
    let (bx, inner) = ((w - bw) / 2.0, bw - 32.0);
    c.round_rect(
        [bx, 140.0],
        [bw, 164.0],
        10.0,
        rgba(0x15151d, 0.98),
        rgba(style::DANGER, 0.8),
        1.5,
    );
    let number = k + 1;
    let title = tr!("Delete preset {number}?", "プリセット {number} を削除しますか？", "Удалить пресет {number}?"; [] [number]);
    c.text_centered(
        w / 2.0,
        156.0,
        14.0,
        rgba(0xffffff, 1.0),
        &Canvas::fit(14.0, inner, &title),
    );
    let size = Canvas::fit_size(12.0, 7.0, inner, name);
    c.text_centered(
        w / 2.0,
        196.0,
        size,
        rgba(0xffffff, 1.0),
        &Canvas::fit(size, inner, name),
    );
    c.text_centered(
        w / 2.0,
        230.0,
        7.0,
        rgba(0x9a9ab0, 1.0),
        &Canvas::fit(
            7.0,
            inner,
            tr!(
                "It can't be brought back. The mods on now stay on. Enter deletes, Esc keeps it.",
                "削除は元に戻せません。現在の Mod は変わりません。Enter で削除、Esc でキャンセル。",
                "Удаление необратимо. Текущие моды останутся включены. Enter удаляет, Esc отменяет."
            ),
        ),
    );
    c.button(
        w / 2.0 - 100.0,
        264.0,
        90.0,
        24.0,
        tr!("Delete", "削除", "Удалить"),
        9.0,
        hit::Hit::Key(KeyCode::Enter),
        true,
    );
    c.button(
        w / 2.0 + 10.0,
        264.0,
        90.0,
        24.0,
        tr!("Keep", "残す", "Оставить"),
        9.0,
        hit::Hit::Key(KeyCode::Escape),
        false,
    );
}

/// Over the mod select: the name a new mod preset gets, being typed.
pub(crate) fn draw_preset_naming(c: &mut Canvas, name: &str) {
    c.hits.clear();
    let w = c.width;
    c.rect(0.0, 0.0, w, 480.0, rgba(0x000000, 0.85));
    let bw = (w - 32.0).min(460.0);
    let (bx, inner) = ((w - bw) / 2.0, bw - 32.0);
    c.round_rect(
        [bx, 140.0],
        [bw, 164.0],
        10.0,
        rgba(0x15151d, 0.98),
        rgba(accent(), 0.8),
        1.5,
    );
    c.text_centered(
        w / 2.0,
        156.0,
        14.0,
        rgba(0xffffff, 1.0),
        &Canvas::fit(
            14.0,
            inner,
            tr!(
                "Name this preset",
                "プリセットに名前を付ける",
                "Назовите пресет"
            ),
        ),
    );
    c.input(
        crate::text_input::Field::Preset,
        [bx + 16.0, 196.0, inner, 14.0],
        12.0,
        name,
        "",
        rgba(0xffffff, 1.0),
        false,
        true,
    );
    c.text_centered(
        w / 2.0,
        230.0,
        7.0,
        rgba(0x9a9ab0, 1.0),
        &Canvas::fit(
            7.0,
            inner,
            tr!(
                "It keeps the mods on now and the speed: 1-9 or a click puts them back.",
                "現在の Mod と速度を保存し、1～9 またはクリックで戻せます。",
                "Сохраняет моды и скорость. Клавиши 1–9 или клик вернут их."
            ),
        ),
    );
    c.button(
        w / 2.0 - 100.0,
        264.0,
        90.0,
        24.0,
        tr!("Save", "保存", "Сохранить"),
        9.0,
        hit::Hit::Key(KeyCode::Enter),
        true,
    );
    c.button(
        w / 2.0 + 10.0,
        264.0,
        90.0,
        24.0,
        tr!("Cancel", "キャンセル", "Отмена"),
        9.0,
        hit::Hit::Key(KeyCode::Escape),
        false,
    );
}
