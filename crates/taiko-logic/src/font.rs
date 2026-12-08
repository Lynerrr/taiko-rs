//! LCD glyphs for printable ASCII, Cyrillic and Japanese, and 11-pixel Simplified Chinese
//! glyphs. The LCD bitmaps store one byte per column, with the top pixel in bit 0.

const GLYPHS: [[u8; 5]; 95] = [
    [0x00, 0x00, 0x00, 0x00, 0x00], // ' '
    [0x00, 0x00, 0x5F, 0x00, 0x00], // !
    [0x00, 0x07, 0x00, 0x07, 0x00], // "
    [0x14, 0x7F, 0x14, 0x7F, 0x14], // #
    [0x24, 0x2A, 0x7F, 0x2A, 0x12], // $
    [0x23, 0x13, 0x08, 0x64, 0x62], // %
    [0x36, 0x49, 0x55, 0x22, 0x50], // &
    [0x00, 0x05, 0x03, 0x00, 0x00], // '
    [0x00, 0x1C, 0x22, 0x41, 0x00], // (
    [0x00, 0x41, 0x22, 0x1C, 0x00], // )
    [0x08, 0x2A, 0x1C, 0x2A, 0x08], // *
    [0x08, 0x08, 0x3E, 0x08, 0x08], // +
    [0x00, 0x50, 0x30, 0x00, 0x00], // ,
    [0x08, 0x08, 0x08, 0x08, 0x08], // -
    [0x00, 0x60, 0x60, 0x00, 0x00], // .
    [0x20, 0x10, 0x08, 0x04, 0x02], // /
    [0x3E, 0x51, 0x49, 0x45, 0x3E], // 0
    [0x00, 0x42, 0x7F, 0x40, 0x00], // 1
    [0x42, 0x61, 0x51, 0x49, 0x46], // 2
    [0x21, 0x41, 0x45, 0x4B, 0x31], // 3
    [0x18, 0x14, 0x12, 0x7F, 0x10], // 4
    [0x27, 0x45, 0x45, 0x45, 0x39], // 5
    [0x3C, 0x4A, 0x49, 0x49, 0x30], // 6
    [0x01, 0x71, 0x09, 0x05, 0x03], // 7
    [0x36, 0x49, 0x49, 0x49, 0x36], // 8
    [0x06, 0x49, 0x49, 0x29, 0x1E], // 9
    [0x00, 0x36, 0x36, 0x00, 0x00], // :
    [0x00, 0x56, 0x36, 0x00, 0x00], // ;
    [0x08, 0x14, 0x22, 0x41, 0x00], // <
    [0x14, 0x14, 0x14, 0x14, 0x14], // =
    [0x00, 0x41, 0x22, 0x14, 0x08], // >
    [0x02, 0x01, 0x51, 0x09, 0x06], // ?
    [0x32, 0x49, 0x79, 0x41, 0x3E], // @
    [0x7E, 0x11, 0x11, 0x11, 0x7E], // A
    [0x7F, 0x49, 0x49, 0x49, 0x36], // B
    [0x3E, 0x41, 0x41, 0x41, 0x22], // C
    [0x7F, 0x41, 0x41, 0x22, 0x1C], // D
    [0x7F, 0x49, 0x49, 0x49, 0x41], // E
    [0x7F, 0x09, 0x09, 0x09, 0x01], // F
    [0x3E, 0x41, 0x49, 0x49, 0x7A], // G
    [0x7F, 0x08, 0x08, 0x08, 0x7F], // H
    [0x00, 0x41, 0x7F, 0x41, 0x00], // I
    [0x20, 0x40, 0x41, 0x3F, 0x01], // J
    [0x7F, 0x08, 0x14, 0x22, 0x41], // K
    [0x7F, 0x40, 0x40, 0x40, 0x40], // L
    [0x7F, 0x02, 0x0C, 0x02, 0x7F], // M
    [0x7F, 0x04, 0x08, 0x10, 0x7F], // N
    [0x3E, 0x41, 0x41, 0x41, 0x3E], // O
    [0x7F, 0x09, 0x09, 0x09, 0x06], // P
    [0x3E, 0x41, 0x51, 0x21, 0x5E], // Q
    [0x7F, 0x09, 0x19, 0x29, 0x46], // R
    [0x46, 0x49, 0x49, 0x49, 0x31], // S
    [0x01, 0x01, 0x7F, 0x01, 0x01], // T
    [0x3F, 0x40, 0x40, 0x40, 0x3F], // U
    [0x1F, 0x20, 0x40, 0x20, 0x1F], // V
    [0x3F, 0x40, 0x38, 0x40, 0x3F], // W
    [0x63, 0x14, 0x08, 0x14, 0x63], // X
    [0x07, 0x08, 0x70, 0x08, 0x07], // Y
    [0x61, 0x51, 0x49, 0x45, 0x43], // Z
    [0x00, 0x7F, 0x41, 0x41, 0x00], // [
    [0x02, 0x04, 0x08, 0x10, 0x20], // backslash
    [0x00, 0x41, 0x41, 0x7F, 0x00], // ]
    [0x04, 0x02, 0x01, 0x02, 0x04], // ^
    [0x40, 0x40, 0x40, 0x40, 0x40], // _
    [0x00, 0x01, 0x02, 0x04, 0x00], // `
    [0x20, 0x54, 0x54, 0x54, 0x78], // a
    [0x7F, 0x48, 0x44, 0x44, 0x38], // b
    [0x38, 0x44, 0x44, 0x44, 0x20], // c
    [0x38, 0x44, 0x44, 0x48, 0x7F], // d
    [0x38, 0x54, 0x54, 0x54, 0x18], // e
    [0x08, 0x7E, 0x09, 0x01, 0x02], // f
    [0x0C, 0x52, 0x52, 0x52, 0x3E], // g
    [0x7F, 0x08, 0x04, 0x04, 0x78], // h
    [0x00, 0x44, 0x7D, 0x40, 0x00], // i
    [0x20, 0x40, 0x44, 0x3D, 0x00], // j
    [0x7F, 0x10, 0x28, 0x44, 0x00], // k
    [0x00, 0x41, 0x7F, 0x40, 0x00], // l
    [0x7C, 0x04, 0x18, 0x04, 0x78], // m
    [0x7C, 0x08, 0x04, 0x04, 0x78], // n
    [0x38, 0x44, 0x44, 0x44, 0x38], // o
    [0x7C, 0x14, 0x14, 0x14, 0x08], // p
    [0x08, 0x14, 0x14, 0x18, 0x7C], // q
    [0x7C, 0x08, 0x04, 0x04, 0x08], // r
    [0x48, 0x54, 0x54, 0x54, 0x20], // s
    [0x04, 0x3F, 0x44, 0x40, 0x20], // t
    [0x3C, 0x40, 0x40, 0x20, 0x7C], // u
    [0x1C, 0x20, 0x40, 0x20, 0x1C], // v
    [0x3C, 0x40, 0x30, 0x40, 0x3C], // w
    [0x44, 0x28, 0x10, 0x28, 0x44], // x
    [0x0C, 0x50, 0x50, 0x50, 0x3C], // y
    [0x44, 0x64, 0x54, 0x4C, 0x44], // z
    [0x00, 0x08, 0x36, 0x41, 0x00], // {
    [0x00, 0x00, 0x7F, 0x00, 0x00], // |
    [0x00, 0x41, 0x36, 0x08, 0x00], // }
    [0x08, 0x04, 0x08, 0x10, 0x08], // ~
];

/// Cyrillic: А..я (U+0410..U+044F), then Ё and ё. Letters shaped like Latin ones reuse them.
const CYRILLIC: [[u8; 5]; 66] = [
    [0x7E, 0x11, 0x11, 0x11, 0x7E], // А
    [0x7F, 0x49, 0x49, 0x49, 0x31], // Б
    [0x7F, 0x49, 0x49, 0x49, 0x36], // В
    [0x7F, 0x01, 0x01, 0x01, 0x01], // Г
    [0x60, 0x3F, 0x21, 0x3F, 0x60], // Д
    [0x7F, 0x49, 0x49, 0x49, 0x41], // Е
    [0x63, 0x14, 0x7F, 0x14, 0x63], // Ж
    [0x22, 0x41, 0x49, 0x49, 0x36], // З
    [0x7F, 0x10, 0x08, 0x04, 0x7F], // И
    [0x7E, 0x11, 0x09, 0x05, 0x7E], // Й
    [0x7F, 0x08, 0x14, 0x22, 0x41], // К
    [0x40, 0x3E, 0x01, 0x01, 0x7F], // Л
    [0x7F, 0x02, 0x0C, 0x02, 0x7F], // М
    [0x7F, 0x08, 0x08, 0x08, 0x7F], // Н
    [0x3E, 0x41, 0x41, 0x41, 0x3E], // О
    [0x7F, 0x01, 0x01, 0x01, 0x7F], // П
    [0x7F, 0x09, 0x09, 0x09, 0x06], // Р
    [0x3E, 0x41, 0x41, 0x41, 0x22], // С
    [0x01, 0x01, 0x7F, 0x01, 0x01], // Т
    [0x27, 0x48, 0x48, 0x48, 0x3F], // У
    [0x1C, 0x22, 0x7F, 0x22, 0x1C], // Ф
    [0x63, 0x14, 0x08, 0x14, 0x63], // Х
    [0x3F, 0x20, 0x20, 0x3F, 0x60], // Ц
    [0x07, 0x08, 0x08, 0x08, 0x7F], // Ч
    [0x7F, 0x40, 0x7F, 0x40, 0x7F], // Ш
    [0x3F, 0x20, 0x3F, 0x20, 0x7F], // Щ
    [0x01, 0x7F, 0x48, 0x48, 0x30], // Ъ
    [0x7F, 0x48, 0x78, 0x00, 0x7F], // Ы
    [0x7F, 0x48, 0x48, 0x48, 0x30], // Ь
    [0x22, 0x41, 0x49, 0x49, 0x3E], // Э
    [0x7F, 0x08, 0x3E, 0x41, 0x3E], // Ю
    [0x46, 0x29, 0x19, 0x09, 0x7F], // Я
    [0x20, 0x54, 0x54, 0x54, 0x78], // а
    [0x3C, 0x4A, 0x49, 0x49, 0x31], // б
    [0x7C, 0x54, 0x54, 0x54, 0x28], // в
    [0x7C, 0x04, 0x04, 0x04, 0x04], // г
    [0x60, 0x3C, 0x24, 0x3C, 0x60], // д
    [0x38, 0x54, 0x54, 0x54, 0x18], // е
    [0x44, 0x28, 0x7C, 0x28, 0x44], // ж
    [0x28, 0x44, 0x54, 0x54, 0x28], // з
    [0x7C, 0x20, 0x10, 0x08, 0x7C], // и
    [0x7C, 0x22, 0x12, 0x0A, 0x7C], // й
    [0x7C, 0x10, 0x28, 0x44, 0x00], // к
    [0x40, 0x38, 0x04, 0x04, 0x7C], // л
    [0x7C, 0x08, 0x10, 0x08, 0x7C], // м
    [0x7C, 0x10, 0x10, 0x10, 0x7C], // н
    [0x38, 0x44, 0x44, 0x44, 0x38], // о
    [0x7C, 0x04, 0x04, 0x04, 0x7C], // п
    [0x7C, 0x14, 0x14, 0x14, 0x08], // р
    [0x38, 0x44, 0x44, 0x44, 0x20], // с
    [0x04, 0x04, 0x7C, 0x04, 0x04], // т
    [0x0C, 0x50, 0x50, 0x50, 0x3C], // у
    [0x18, 0x24, 0x7F, 0x24, 0x18], // ф
    [0x44, 0x28, 0x10, 0x28, 0x44], // х
    [0x3C, 0x20, 0x20, 0x3C, 0x60], // ц
    [0x0C, 0x10, 0x10, 0x10, 0x7C], // ч
    [0x7C, 0x40, 0x7C, 0x40, 0x7C], // ш
    [0x3C, 0x20, 0x3C, 0x20, 0x7C], // щ
    [0x04, 0x7C, 0x48, 0x48, 0x30], // ъ
    [0x7C, 0x48, 0x78, 0x00, 0x7C], // ы
    [0x7C, 0x48, 0x48, 0x48, 0x30], // ь
    [0x28, 0x44, 0x54, 0x54, 0x38], // э
    [0x7C, 0x10, 0x38, 0x44, 0x38], // ю
    [0x48, 0x34, 0x14, 0x14, 0x7C], // я
    [0x7E, 0x4B, 0x4A, 0x4B, 0x42], // Ё
    [0x38, 0x55, 0x54, 0x55, 0x18], // ё
];

/// Japanese, and whatever else Misaki Gothic 2nd has that the glyphs above don't: 12 bytes each,
/// in codepoint order (see assets/font/misaki.py): the codepoint, the width, 7 columns.
static MISAKI: &[u8] = include_bytes!("../../../assets/font/misaki.bin");
const MISAKI_GLYPHS: usize = MISAKI.len() / 12;
const MISAKI_BASE: usize = 95 + 66;

/// One codepoint, seven columns for the server's LCD text, then the 11-pixel bitmap.
static CHINESE: &[u8] = include_bytes!("../../../assets/font/chinese.bin");
pub const CHINESE_SIDE: usize = 11;
const CHINESE_RECORD: usize = 4 + 7 + CHINESE_SIDE * CHINESE_SIDE;
const CHINESE_GLYPHS: usize = CHINESE.len() / CHINESE_RECORD;
pub const CHINESE_BASE: usize = MISAKI_BASE + MISAKI_GLYPHS;

/// How many glyphs there are: ASCII, Cyrillic, Misaki's, then the Chinese subset.
pub const COUNT: usize = CHINESE_BASE + CHINESE_GLYPHS;

/// LCD glyphs per row, each in a cell `CELL_W` x 7. The Chinese cells are below them.
pub const ATLAS_COLS: usize = 128;
pub const CELL_W: usize = 8;
pub const CHINESE_COLS: usize = ATLAS_COLS * CELL_W / CHINESE_SIDE;
pub const CHINESE_Y: usize = CHINESE_BASE.div_ceil(ATLAS_COLS) * 7;

fn misaki(k: usize) -> (u32, &'static [u8]) {
    let g = &MISAKI[k * 12..k * 12 + 12];
    (
        u32::from_le_bytes([g[0], g[1], g[2], g[3]]),
        &g[5..5 + g[4] as usize],
    )
}

fn chinese(k: usize) -> &'static [u8] {
    &CHINESE[k * CHINESE_RECORD..][..CHINESE_RECORD]
}

fn lookup(codepoint: u32, len: usize, code_at: impl Fn(usize) -> u32) -> Option<usize> {
    let (mut lo, mut hi) = (0, len);
    while lo < hi {
        let mid = (lo + hi) / 2;
        match code_at(mid).cmp(&codepoint) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => return Some(mid),
        }
    }
    None
}

/// The glyph `c` draws as, numbered 0..COUNT: printable ASCII, Cyrillic, Misaki's, then Chinese.
#[inline]
pub fn index(c: char) -> usize {
    index_for(c, Script::Default)
}

/// A caller's preferred glyph shapes for characters shared by multiple scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Default,
    SimplifiedChinese,
}

/// Looks up a glyph with an explicit script preference.
#[inline]
pub fn index_for(c: char, script: Script) -> usize {
    let i = c as u32;
    match c {
        _ if (32..127).contains(&i) => (i - 32) as usize,
        '\u{410}'..='\u{44F}' => 95 + (i - 0x410) as usize,
        'Ё' => 95 + 64,
        'ё' => 95 + 65,
        // Typographic marks drawn as their plain ASCII look-alikes.
        '«' | '»' | '“' | '”' | '„' => index('"'),
        '‘' | '’' => index('\''),
        '–' | '—' | '−' => index('-'),
        '…' => index('.'),
        '·' | '•' => index('・'),
        '№' => index('#'),
        '\u{a0}' => index(' '),
        _ => {
            let lcd = || lookup(i, MISAKI_GLYPHS, |k| misaki(k).0).map(|k| MISAKI_BASE + k);
            let detailed = || {
                lookup(i, CHINESE_GLYPHS, |k| {
                    let g = chinese(k);
                    u32::from_le_bytes([g[0], g[1], g[2], g[3]])
                })
                .map(|k| CHINESE_BASE + k)
            };
            if script == Script::SimplifiedChinese && i >= 0x2e80 {
                detailed().or_else(lcd).unwrap_or_else(|| index('?'))
            } else {
                lcd().or_else(detailed).unwrap_or_else(|| index('?'))
            }
        }
    }
}

/// `c`'s columns: 5 (7 for Japanese, 3 for halfwidth kana).
#[inline]
pub fn glyph(c: char) -> &'static [u8] {
    by_index(index(c))
}

/// LCD bitmap for a previously looked up glyph.
#[inline]
pub fn by_index(i: usize) -> &'static [u8] {
    if i < 95 {
        &GLYPHS[i]
    } else if i < MISAKI_BASE {
        &CYRILLIC[i - 95]
    } else if i < CHINESE_BASE {
        misaki(i - MISAKI_BASE).1
    } else {
        &chinese(i - CHINESE_BASE)[4..11]
    }
}

/// How many columns glyph `i` (`index`) is: it advances one more, the gap.
#[inline]
pub fn columns(i: usize) -> usize {
    if i < MISAKI_BASE {
        5
    } else {
        by_index(i).len()
    }
}

/// How far `c` advances the text, in font pixels (6, or 8 for CJK glyphs).
#[inline]
pub fn advance(c: char) -> usize {
    columns(index(c)) + 1
}

/// Coverage values for a detailed glyph, if it uses the Chinese atlas region.
pub fn chinese_pixels(i: usize) -> Option<&'static [u8]> {
    (CHINESE_BASE..COUNT)
        .contains(&i)
        .then(|| &chinese(i - CHINESE_BASE)[11..])
}

/// LCD and Chinese glyphs packed into the same 8-bit texture, with zero for transparent pixels.
pub fn atlas() -> (u32, u32, Vec<u8>) {
    let w = ATLAS_COLS * CELL_W;
    let h = CHINESE_Y + CHINESE_GLYPHS.div_ceil(CHINESE_COLS) * CHINESE_SIDE;
    let mut px = vec![0u8; w * h];
    for i in 0..CHINESE_BASE {
        let (x0, y0) = (i % ATLAS_COLS * CELL_W, i / ATLAS_COLS * 7);
        for (c, bits) in by_index(i).iter().enumerate() {
            for r in 0..7 {
                if bits & (1 << r) != 0 {
                    px[(y0 + r) * w + x0 + c] = 255;
                }
            }
        }
    }
    for k in 0..CHINESE_GLYPHS {
        let (x0, y0) = (
            k % CHINESE_COLS * CHINESE_SIDE,
            CHINESE_Y + k / CHINESE_COLS * CHINESE_SIDE,
        );
        let (rows, _) = chinese(k)[11..].as_chunks::<CHINESE_SIDE>();
        for (r, row) in rows.iter().enumerate() {
            let start = (y0 + r) * w + x0;
            px[start..start + CHINESE_SIDE].copy_from_slice(row);
        }
    }
    (w as u32, h as u32, px)
}

/// The font has a real glyph for `c` (anything else draws as `?`).
pub fn drawable(c: char) -> bool {
    c == '?' || index(c) != index('?')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dot_between_words_has_a_glyph() {
        assert_ne!(index('·'), index('?'));
        assert_eq!(index('·'), index('・'));
    }

    #[test]
    fn cyrillic_letters_have_glyphs() {
        for c in ('А'..='я').chain(['Ё', 'ё']) {
            assert!(drawable(c), "{c}");
            assert!(glyph(c).iter().any(|&b| b != 0), "{c} is blank");
        }
        // Shared shapes are exactly the Latin ones.
        assert_eq!(glyph('А'), glyph('A'));
        assert_eq!(glyph('о'), glyph('o'));
    }

    #[test]
    fn japanese_has_glyphs_seven_wide() {
        let kana = ('ぁ'..='ん')
            .chain('ァ'..='ヶ')
            .chain(['ー', '、', '。', '「', '」', '・']);
        for c in kana.chain("設定音量譜面難易度速度曲選択終了".chars()) {
            assert!(drawable(c), "{c}");
            assert_eq!(glyph(c).len(), 7, "{c}");
            assert!(glyph(c).iter().any(|&b| b != 0), "{c} is blank");
            assert_eq!(advance(c), 8);
        }
        assert_eq!(glyph('ｱ').len(), 3);
        assert_eq!(advance('a'), 6);
        assert_eq!(advance('я'), 6);
        assert!(!drawable('\u{1F600}'));
        // Misaki's own Latin and Cyrillic stay out: the 5x7 ones draw them.
        assert_eq!(glyph('A').len(), 5);
        assert!(atlas().1 <= 2048);
    }

    #[test]
    fn simplified_chinese_ui_has_real_glyphs() {
        let glyphs = "简体中文"
            .chars()
            .map(|ch| index_for(ch, Script::SimplifiedChinese));
        let (w, h, pixels) = atlas();
        assert!(h <= 2048);
        for i in glyphs {
            let detail = chinese_pixels(i).expect("Simplified Chinese uses the detailed face");
            assert!(detail.iter().all(|&alpha| alpha == 0 || alpha == 255));
            // The language label fills the same cap height as the regular LCD font.
            assert!(detail[..CHINESE_SIDE].contains(&255));
            assert!(detail[detail.len() - CHINESE_SIDE..].contains(&255));
            let k = i - CHINESE_BASE;
            let start = (CHINESE_Y + k / CHINESE_COLS * CHINESE_SIDE) * w as usize
                + k % CHINESE_COLS * CHINESE_SIDE;
            assert_eq!(
                &pixels[start..start + CHINESE_SIDE],
                &detail[..CHINESE_SIDE]
            );
        }
        assert!(chinese_pixels(index_for('中', Script::Default)).is_none());
        for text in [
            "简体中文",
            "滚动速度 语言 触控布局 截图 歌曲文件夹",
            "跳过前奏 选择歌曲文件 下载谱面 开始游戏 谱面编辑器 按空格",
            "多人游戏 勋章 退出 设置",
        ] {
            for c in text.chars().filter(|c| !c.is_ascii_whitespace()) {
                assert!(drawable(c), "{c} falls back to the replacement glyph");
                assert!(glyph(c).iter().any(|&bits| bits != 0), "{c} is blank");
            }
        }
    }

    #[test]
    fn every_simplified_chinese_translation_has_detailed_glyphs() {
        let missing: std::collections::BTreeSet<char> = [
            include_str!("../../../assets/lang/zh-CN.toml"),
            include_str!("../../../assets/lang/android/zh-CN.toml"),
            include_str!("../../../assets/lang/manual/zh-CN.txt"),
        ]
        .concat()
        .chars()
        .filter(|&c| c as u32 >= 0x2e80)
        .filter(|&c| chinese_pixels(index_for(c, Script::SimplifiedChinese)).is_none())
        .collect();
        assert!(
            missing.is_empty(),
            "rerun assets/font/chinese.py for {}",
            missing.into_iter().collect::<String>()
        );
    }
}
