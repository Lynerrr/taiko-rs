//! Failed attempts have no saved score, so clear lamps keep their own persistent history.

use std::collections::HashMap;

use crate::mods::{Mod, Mods};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub(crate) enum Lamp {
    Failed = 1,
    Clear,
    FullCombo,
    Perfect,
}

impl Lamp {
    pub(crate) fn from_value(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Failed),
            2 => Some(Self::Clear),
            3 => Some(Self::FullCombo),
            4 => Some(Self::Perfect),
            _ => None,
        }
    }

    pub(crate) fn of(failed: bool, great: u32, ok: u32, miss: u32) -> Option<Self> {
        if failed {
            Some(Self::Failed)
        } else if great == 0 && ok == 0 && miss == 0 {
            None
        } else if miss != 0 {
            Some(Self::Clear)
        } else if ok != 0 {
            Some(Self::FullCombo)
        } else {
            Some(Self::Perfect)
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Failed => "FAIL",
            Self::Clear => "CLEAR",
            Self::FullCombo => "FC",
            Self::Perfect => "100%",
        }
    }

    pub(crate) fn colour(self) -> u32 {
        match self {
            Self::Failed => 0xef5964,
            Self::Clear => 0x4fb4ff,
            Self::FullCombo => 0xffffff,
            Self::Perfect => 0xffd45b,
        }
    }
}

pub(crate) fn draw_lamp(
    c: &mut crate::hit::Canvas,
    lamp: Option<Lamp>,
    [x, y, width, height]: [f32; 4],
    alpha: f32,
) {
    use crate::render::rgba;
    if width < 1.0 || height < 2.0 || alpha <= 0.0 {
        return;
    }
    c.round_rect(
        [x - 1.0, y - 1.0],
        [width + 2.0, height + 2.0],
        2.0,
        rgba(0x353746, 0.8 * alpha),
        rgba(0, 0.0),
        0.0,
    );
    let Some(lamp) = lamp else {
        c.rect(x, y, width, height, rgba(0x1b1c26, alpha));
        return;
    };
    let colour = lamp.colour();
    c.round_rect(
        [x - 4.0, y - 3.0],
        [width + 8.0, height + 6.0],
        4.0,
        rgba(colour, 0.12 * alpha),
        rgba(0, 0.0),
        0.0,
    );
    c.round_rect(
        [x - 2.0, y - 1.0],
        [width + 4.0, height + 2.0],
        2.0,
        rgba(colour, 0.3 * alpha),
        rgba(0, 0.0),
        0.0,
    );
    c.round_rect(
        [x, y],
        [width, height],
        1.0,
        rgba(colour, alpha),
        rgba(0, 0.0),
        0.0,
    );
    c.rect(
        x + width * 0.3,
        y + 1.0,
        width * 0.4,
        (height - 2.0).max(1.0),
        rgba(0xffffff, 0.5 * alpha),
    );
}

pub(crate) fn eligible(mods: Mods) -> bool {
    !mods.unranked()
        && ![Mod::NoFail, Mod::Relax, Mod::Half]
            .into_iter()
            .any(|m| mods.has(m))
}

#[derive(Default)]
pub(crate) struct Progress {
    best: HashMap<u64, Lamp>,
    seen_scores: Option<u64>,
}

impl Progress {
    pub(crate) fn load() -> Self {
        Self {
            best: crate::store::with(|s| s.clears()).unwrap_or_default(),
            seen_scores: None,
        }
    }

    pub(crate) fn get(&self, hash: u64) -> Option<Lamp> {
        self.best.get(&hash).copied()
    }

    pub(crate) fn group<'a>(
        &self,
        entries: impl Iterator<Item = &'a crate::library::Entry>,
    ) -> Option<Lamp> {
        let mut lowest = None;
        for entry in entries {
            let lamp = self.get(entry.known_hash()?)?;
            lowest = Some(lowest.map_or(lamp, |best: Lamp| best.min(lamp)));
        }
        lowest
    }

    pub(crate) fn record(&mut self, hash: u64, lamp: Lamp) {
        if self.get(hash).is_some_and(|best| best >= lamp) {
            return;
        }
        self.best.insert(hash, lamp);
        crate::store::with(|s| s.add_clear(hash, lamp));
    }

    pub(crate) fn refresh(&mut self, rows: &[crate::scores::ScoreRow]) {
        use std::hash::{Hash, Hasher};
        let mut fingerprint = std::collections::hash_map::DefaultHasher::new();
        for row in rows {
            (
                row.map_hash,
                row.accuracy.to_bits(),
                row.miss,
                row.max_combo,
                &row.mods,
            )
                .hash(&mut fingerprint);
        }
        let fingerprint = fingerprint.finish();
        if self.seen_scores == Some(fingerprint) {
            return;
        }
        self.seen_scores = Some(fingerprint);
        for row in rows {
            let assisted = row.mods.as_bytes().chunks(2).any(|acronym| {
                [
                    Mod::NoFail,
                    Mod::Relax,
                    Mod::Half,
                    Mod::Autoplay,
                    Mod::OdOverride,
                ]
                .into_iter()
                .any(|m| m.acronym().as_bytes() == acronym)
            });
            if row.max_combo == 0 || assisted {
                continue;
            }
            let lamp = if row.miss != 0 {
                Lamp::Clear
            } else if row.accuracy >= 1.0 {
                Lamp::Perfect
            } else {
                Lamp::FullCombo
            };
            self.record(row.map_hash, lamp);
        }
    }
}

impl crate::State {
    pub(crate) fn random_clear(&mut self, failed: bool) {
        self.select.clears.refresh(&self.scores);
        if self.select.random_clear(&self.library, failed) {
            self.select.clears_open = false;
            self.dice_roll = Some(crate::render::frame_now());
        } else {
            self.toast(if failed {
                tr!(
                    "No failed maps in this selection",
                    "この選択に失敗した譜面はありません",
                    "В этой выборке нет зафейленных карт"
                )
                .into()
            } else {
                tr!(
                    "No unplayed maps in this selection",
                    "この選択に未プレイの譜面はありません",
                    "В этой выборке нет несыгранных карт"
                )
                .into()
            });
        }
    }

    fn draw_clear_controls(
        &mut self,
        c: &mut crate::hit::Canvas,
        x: f32,
        y: f32,
        width: f32,
    ) -> f32 {
        use crate::render::rgba;
        let phone = crate::mobile::active();
        let (size, height) = if phone { (14.0, 38.0) } else { (10.0, 26.0) };
        let (mut clear, mut full_combo, mut perfect, mut pending) = (0, 0, 0, 0);
        for &i in self.select.rows() {
            let entry = &self.library[i];
            if let Some(hash) = entry.known_hash() {
                if let Some(lamp) = self.select.clears.get(hash) {
                    clear += usize::from(lamp >= Lamp::Clear);
                    full_combo += usize::from(lamp >= Lamp::FullCombo);
                    perfect += usize::from(lamp == Lamp::Perfect);
                }
            } else {
                pending += 1;
                self.hasher.want(&self.library, i);
            }
        }
        let total = self.select.rows().len();
        let summary = tr!("Cleared {clear}/{total} · FC {full_combo} · 100% {perfect}", "クリア {clear}/{total} · FC {full_combo} · 100% {perfect}", "Клир {clear}/{total} · FC {full_combo} · 100% {perfect}"; [] [clear, total, full_combo, perfect]);
        let summary = if pending > 0 {
            format!("{summary} …")
        } else {
            summary
        };
        c.text(
            x,
            y + 2.0,
            size,
            rgba(0xc8c8d8, 1.0),
            &crate::hit::Canvas::fit(size, width, &summary),
        );
        let button_y = y + size + 8.0;
        let button_width = (width - 6.0) / 2.0;
        c.button(
            x,
            button_y,
            button_width,
            height,
            tr!(
                "Random unplayed",
                "未プレイからランダム",
                "Случайная несыгранная"
            ),
            size,
            crate::hit::Hit::RandomClear(false),
            false,
        );
        c.button(
            x + button_width + 6.0,
            button_y,
            button_width,
            height,
            tr!(
                "Random failed",
                "失敗した譜面からランダム",
                "Случайная зафейленная"
            ),
            size,
            crate::hit::Hit::RandomClear(true),
            false,
        );
        size + height + 14.0
    }

    pub(crate) fn draw_clear_progress(&mut self, c: &mut crate::hit::Canvas) {
        use crate::render::rgba;
        if !self.select.clears_open {
            return;
        }
        let phone = crate::mobile::active();
        let size = if phone { 14.0 } else { 10.0 };
        let width = (c.width - 32.0).min(if phone { 680.0 } else { 460.0 });
        let height = if phone { 244.0 } else { 188.0 };
        let (x, y) = ((c.width - width) / 2.0, (c.height - height) / 2.0);
        c.rect(0.0, 0.0, c.width, c.height, rgba(0, 0.7));
        c.hit(0.0, 0.0, c.width, c.height, crate::hit::Hit::ClearProgress);
        crate::style::panel(c, x, y, width, height);
        c.hit(x, y, width, height, crate::hit::Hit::ClearPanel);
        c.text(
            x + 16.0,
            y + 14.0,
            size + 3.0,
            rgba(0xffffff, 1.0),
            tr!("Clear progress", "クリア状況", "Прогресс прохождения"),
        );
        c.button(
            x + width - 48.0,
            y + 8.0,
            40.0,
            if phone { 40.0 } else { 24.0 },
            "X",
            size,
            crate::hit::Hit::ClearProgress,
            false,
        );
        let end = self.draw_clear_controls(c, x + 16.0, y + 50.0, width - 32.0);
        let legend_y = y + 56.0 + end;
        for (i, lamp) in [Lamp::Failed, Lamp::Clear, Lamp::FullCombo, Lamp::Perfect]
            .into_iter()
            .enumerate()
        {
            let right = x + 16.0 + (i as f32 + 1.0) * (width - 32.0) / 4.0 - 12.0;
            draw_lamp(
                c,
                Some(lamp),
                [right - 58.0, legend_y - 3.0, 6.0, size + 8.0],
                1.0,
            );
            c.text(
                right - 44.0,
                legend_y,
                size,
                rgba(lamp.colour(), 1.0),
                lamp.label(),
            );
        }
        c.text(
            x + 16.0,
            legend_y + size + 12.0,
            size - 2.0,
            rgba(0x9a9ab0, 1.0),
            &crate::hit::Canvas::fit(
                size - 2.0,
                width - 32.0,
                tr!(
                    "Practice and assisted plays do not count",
                    "練習やアシスト付きのプレイは対象外です",
                    "Практика и игра с помощью модов не учитываются"
                ),
            ),
        );
        if !phone {
            c.text(
                x + 16.0,
                y + height - 20.0,
                7.0,
                rgba(0x9a9ab0, 1.0),
                tr!(
                    "Ctrl+F2: unplayed  |  Ctrl+Shift+F2: failed  |  Esc: close",
                    "Ctrl+F2: 未プレイ  |  Ctrl+Shift+F2: 未クリア  |  Esc: 閉じる",
                    "Ctrl+F2: несыгранные  |  Ctrl+Shift+F2: проваленные  |  Esc: закрыть"
                ),
            );
        }
    }
}
