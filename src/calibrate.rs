//! Offset calibration: hit along to a click track by ear, then turn the hit errors into a
//! suggested offset. The vsync compensation's is the same notes by sight, with the sound off.

// The math: the count-in, the tempo range, and what the hits say the offset should be.
pub use taiko_logic::calibrate::*;

use crate::game::Game;
use crate::hit::{Canvas, Hit};
use crate::render::{accent, rgba};
use winit::keyboard::KeyCode;

/// A line across the screen, smaller if it has to be to fit.
fn line(c: &mut Canvas, y: f32, size: f32, color: [f32; 4], text: &str) {
    let room = c.width - 48.0;
    let size = Canvas::fit_size(size, 6.0, room, text);
    c.text_centered(
        c.width / 2.0,
        y,
        size,
        color,
        &Canvas::fit(size, room, text),
    );
}

pub fn draw_measure(
    c: &mut Canvas,
    hitting: bool,
    hitsounds: bool,
    warmup_remaining: usize,
    hits: usize,
    needs_more: bool,
    pending: bool,
) {
    line(
        c,
        70.0,
        14.0,
        rgba(0x9a9ab0, 1.0),
        tr!("MEASURE OFFSET", "オフセットを測定", "ЗАМЕР СМЕЩЕНИЯ"),
    );
    let instruction = if pending {
        tr!(
            "Starting verification on the next phrase",
            "次のフレーズから確認",
            "Проверка начнётся со следующей фразы"
        )
    } else if hitting {
        tr!(
            "Hit once per beat",
            "各拍で1回叩いてください",
            "Один удар на каждую долю"
        )
    } else {
        tr!(
            "Listen to the beat",
            "ビートを聴いてください",
            "Прислушайтесь к ритму"
        )
    };
    line(c, 160.0, 20.0, rgba(0xffffff, 1.0), instruction);
    if hitting && !pending {
        let count = if warmup_remaining > 0 {
            tr!(
                "Warm-up: {warmup_remaining} hits left",
                "ウォームアップ：残り {warmup_remaining} 打",
                "Разминка (осталось ударов: {warmup_remaining})";
                [] [warmup_remaining]
            )
        } else {
            tr!(
                "Clean hits: {hits}", "有効打 {hits} 回", "Учтено ударов: {hits}"; [] [hits]
            )
        };
        line(c, 213.0, 11.0, rgba(accent(), 1.0), &count);
        if needs_more && warmup_remaining == 0 {
            line(
                c,
                240.0,
                11.0,
                rgba(0xffd34d, 1.0),
                tr!(
                    "Keep playing for another steady block",
                    "安定した打鍵が集まるまで続けてください",
                    "Продолжайте, пока не наберётся ровная серия"
                ),
            );
        }
    }
    let toggle = if hitsounds {
        tr!("Hitsounds on (M)", "ヒット音オン (M)", "Хитсаунды вкл. (M)")
    } else {
        tr!(
            "Hitsounds off (M)",
            "ヒット音オフ (M)",
            "Хитсаунды выкл. (M)"
        )
    };
    c.button_row(
        410.0,
        &[
            (toggle, Hit::Key(KeyCode::KeyM), false),
            (
                tr!("Verify (Enter)", "確認 (Enter)", "Проверка (Enter)"),
                Hit::Key(KeyCode::Enter),
                true,
            ),
            (
                tr!("Cancel (Esc)", "中止 (Esc)", "Отмена (Esc)"),
                Hit::Key(KeyCode::Escape),
                false,
            ),
        ],
    );
}

pub fn draw_verify(
    c: &mut Canvas,
    game: &crate::game::Play,
    offset: f64,
    visual: f64,
    original: bool,
) {
    line(
        c,
        70.0,
        14.0,
        rgba(0x9a9ab0, 1.0),
        tr!("VERIFY OFFSET", "オフセットを確認", "ПРОВЕРКА СМЕЩЕНИЯ"),
    );
    let ur = game.stats().unstable_rate();
    let label = if original {
        tr!("Original (A)", "元の設定 (A)", "Исходный (A)")
    } else {
        tr!("New (B)", "新しい設定 (B)", "Новый (B)")
    };
    let status = tr!(
        "{label}   Offset {offset:+.1} ms   Visual {visual:+.1} ms   UR {ur:.0}",
        "{label}   オフセット {offset:+.1} ms   表示 {visual:+.1} ms   UR {ur:.0}",
        "{label}   Смещение {offset:+.1} мс   Картинка {visual:+.1} мс   UR {ur:.0}";
        [] [label, offset, visual, ur]
    );
    line(c, 100.0, 12.0, rgba(0xffffff, 1.0), &status);
    game.draw_hit_error(c, game.time(), c.width * 0.5, 338.0);
    line(
        c,
        366.0,
        10.0,
        rgba(0x9a9ab0, 1.0),
        tr!(
            "← / → Offset by 1 ms    Shift + ← / → Visual by 1 ms",
            "← / → オフセット ±1 ms    Shift + ← / → 表示 ±1 ms",
            "← / → Смещение ±1 мс    Shift + ← / → Картинка ±1 мс"
        ),
    );
    c.button_row(
        410.0,
        &[
            (
                tr!("A/B (Tab)", "A/B (Tab)", "A/B (Tab)"),
                Hit::Key(KeyCode::Tab),
                false,
            ),
            (
                tr!("Retry (R)", "再測定 (R)", "Заново (R)"),
                Hit::Key(KeyCode::KeyR),
                false,
            ),
            (
                tr!(
                    "Save new (Enter)",
                    "新しい値を保存 (Enter)",
                    "Сохранить новый (Enter)"
                ),
                Hit::Key(KeyCode::Enter),
                true,
            ),
            (
                tr!("Cancel (Esc)", "中止 (Esc)", "Отмена (Esc)"),
                Hit::Key(KeyCode::Escape),
                false,
            ),
        ],
    );
}

/// Over the playfield in the vsync calibration (`current_offset` is the fine tune).
pub fn draw_by_sight(c: &mut Canvas, game: &Game, current_offset: f64) {
    let w = c.width;
    let line = "Hit any drum key as notes reach the drum, by sight (no sound)";
    let what = "fine tune";
    let status = match estimate(&game.stats().errors, current_offset) {
        Some(e) => {
            let dir = if e.error_ms >= 0.0 { "late" } else { "early" };
            format!(
                "{} hits   {:.1} ms {dir}   suggested {what} {:+.0} ms{}",
                e.hits,
                e.error_ms.abs(),
                e.suggested_offset,
                if e.hits < MIN_HITS {
                    "  (keep going)"
                } else {
                    ""
                }
            )
        }
        None => format!("current {what} {current_offset:+.0} ms   waiting for hits..."),
    };
    // Wide enough for its lines (wider when text comes out bigger), within the screen.
    let widest = Canvas::text_width(8.0, line).max(Canvas::text_width(9.0, &status)) + 40.0;
    let bw = widest.max(500.0).min(w - 32.0);
    c.round_rect(
        [w / 2.0 - bw / 2.0, 26.0],
        [bw, 70.0],
        10.0,
        rgba(0x000000, 0.6),
        rgba(accent(), 0.8),
        1.5,
    );
    c.text_centered(
        w / 2.0,
        36.0,
        12.0,
        rgba(0xffffff, 1.0),
        "VSYNC CALIBRATION",
    );
    let room = bw - 24.0;
    let size = Canvas::fit_size(8.0, 6.0, room, line);
    c.text_centered(
        w / 2.0,
        56.0,
        size,
        rgba(0xc8c8d8, 1.0),
        &Canvas::fit(size, room, line),
    );
    let size = Canvas::fit_size(9.0, 6.0, room, &status);
    c.text_centered(
        w / 2.0,
        74.0,
        size,
        rgba(0xFFD34D, 1.0),
        &Canvas::fit(size, room, &status),
    );
    // Above the playfield size readout in the bottom-right corner.
    c.text_centered(
        w / 2.0,
        448.0,
        8.0,
        rgba(0x6f6f86, 1.0),
        &Canvas::fit_hints(8.0, w - 48.0, "Enter finish early    Esc cancel"),
    );
}

pub fn draw_vsync_result(c: &mut Canvas, e: &Estimate, current_offset: f64, bpm: f64) {
    let w = c.width;
    let cx = w / 2.0;
    c.text_centered(cx, 70.0, 14.0, rgba(0x9a9ab0, 1.0), "VSYNC CALIBRATION");
    let dir = if e.error_ms >= 0.0 { "late" } else { "early" };
    c.text_centered(
        cx,
        120.0,
        16.0,
        rgba(0xffffff, 1.0),
        &format!(
            "You hit {:.1} +-{:.1} ms {dir} on average",
            e.error_ms.abs(),
            e.margin_ms
        ),
    );
    c.text_centered(
        cx,
        170.0,
        40.0,
        rgba(0xFFD34D, 1.0),
        &format!("{:+.0} ms", e.suggested_offset),
    );
    c.text_centered(
        cx,
        228.0,
        10.0,
        rgba(0xc8c8d8, 1.0),
        &format!("suggested vsync compensation fine tune (currently {current_offset:+.0} ms)"),
    );
    let consistency = match e.ur {
        u if u < 100.0 => "very consistent",
        u if u < 160.0 => "consistent",
        u if u < 240.0 => "a bit loose - retry for a more reliable value",
        _ => "inconsistent - retry and focus on the drum",
    };
    c.text_centered(
        cx,
        270.0,
        10.0,
        rgba(0x9a9ab0, 1.0),
        &format!("{} hits, UR {:.0} ({consistency})", e.hits, e.ur),
    );
    if e.hits < MIN_HITS {
        c.text_centered(
            cx,
            292.0,
            9.0,
            rgba(0xFF4B4B, 1.0),
            &format!("Only {} hits; at least {MIN_HITS} recommended", e.hits),
        );
    }
    let phone = crate::mobile::active();
    c.button_row(
        crate::mobile::pick(352.0, 330.0),
        &[
            ("Apply  (Enter)", Hit::Key(KeyCode::Enter), true),
            ("Retry  (R)", Hit::Key(KeyCode::KeyR), false),
            ("Discard  (Esc)", Hit::Key(KeyCode::Escape), false),
        ],
    );
    let tempo = if phone {
        format!("retry tempo: {bpm:.0} BPM")
    } else {
        format!("retry tempo: {bpm:.0} BPM   (Left/Right)")
    };
    let tw = Canvas::text_width(9.0, &tempo);
    let (ty, bw, bh) = if phone {
        (396.0, 50.0, 42.0)
    } else {
        (384.0, 22.0, 16.0)
    };
    c.text_centered(cx, ty + (bh - 8.0) / 2.0, 9.0, rgba(0x9a9ab0, 1.0), &tempo);
    c.button(
        cx - tw / 2.0 - bw - 8.0,
        ty,
        bw,
        bh,
        "<",
        8.0,
        Hit::Key(KeyCode::ArrowLeft),
        false,
    );
    c.button(
        cx + tw / 2.0 + 8.0,
        ty,
        bw,
        bh,
        ">",
        8.0,
        Hit::Key(KeyCode::ArrowRight),
        false,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_transients_and_chart_share_exact_samples_across_phrases() {
        for rate in [44_100, 48_000] {
            for bpm in [60.0, 120.0, 175.0, 240.0] {
                let beat_frames = crate::audio::metronome_beat_frames(rate, 60000.0 / bpm);
                let beat_ms = beat_frames as f64 * 1000.0 / f64::from(rate);
                let map = crate::beatmap::calibration_map(beat_ms, COUNT_IN_BEATS, 64);
                let track = crate::audio::metronome(rate, beat_frames);
                for note in &map.notes {
                    let frame = (note.time * f64::from(rate) / 1000.0).round() as usize;
                    let in_loop = frame % track.frames();
                    let before = (frame - 1) % track.frames();
                    assert_eq!(track.samples[before * 2], 0.0);
                    let peak = if in_loop == 0 { 0.92 } else { 0.75 };
                    assert!((track.samples[in_loop * 2] - peak).abs() <= f32::EPSILON);

                    let at_ms = |ms| (f64::from(rate) * ms / 1000.0) as usize;
                    let tail =
                        &track.samples[(in_loop + at_ms(65.0)) * 2..(in_loop + at_ms(80.0)) * 2];
                    assert!(tail.iter().any(|sample| sample.abs() > 0.01));
                    assert_eq!(track.samples[(in_loop + at_ms(95.0)) * 2], 0.0);
                }
            }
        }
    }
}
