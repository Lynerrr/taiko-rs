//! The main menu shares song select's music and background so the camera can move between them
//! without restarting the preview.

use crate::game::{DON, KAT};
use crate::hit::{Canvas, Hit};
use crate::player::Control;
use crate::render::{self, Sprite, approach, art_pixel_size as pixel_size, rgba};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Play,
    Journey,
    Multiplayer,
    Download,
    Editor,
    Settings,
    Exit,
}

pub const ITEMS: [Item; 7] = [
    Item::Play,
    Item::Journey,
    Item::Editor,
    Item::Multiplayer,
    Item::Download,
    Item::Settings,
    Item::Exit,
];

/// The editor's "NEW!" sticker and glow stay until this Unix time (2026-12-31 00:00 UTC).
pub const NEW_UNTIL: u64 = 1_798_675_200;

/// The editor's sticker and glow are shown at all: off for now (the owner, 2026-11-18); set
/// it back to bring them back until `NEW_UNTIL`.
const EDITOR_NEW_SHOWN: bool = false;

/// Whether the editor is still new at `now` (Unix seconds): its sticker and glow show.
pub fn editor_is_new(now: u64) -> bool {
    EDITOR_NEW_SHOWN && now < NEW_UNTIL
}

/// How long the menu takes to fade in, opened or come back to (ms).
pub const FADE_MS: f32 = 120.0;
/// A hit note's turn, glitching as it goes.
const SPIN_MS: f32 = 180.0;
/// The jump in a hit note, as long as its turn: how long it takes to go down, how much it
/// shrinks and how far its name goes with it.
const PRESS_DOWN_MS: f32 = 30.0;
const PRESS_SHRINK: f32 = 0.12;
const PRESS_DIP: f32 = 2.0;
/// How far up the spring back throws a note, per unit of `press_depth` under 0: about 10 at the
/// top of the jump, which is what the panel has room for over a selected note.
const PRESS_JUMP: f32 = 40.0;
/// How long each look of the glitch lasts, and how many rows tear together.
const GLITCH_MS: f32 = 28.0;
const TEAR_ROWS: usize = 4;
/// The furthest the rows tear (art pixels) and the colours split (units), at the start of a turn.
const TEAR_MAX: i32 = 5;
const SPLIT_MAX: f32 = 6.0;
const FLASH_MS: f32 = 200.0;
const BURST_MS: f32 = 520.0;

/// The panel of notes, with the selected section's name and what it is under it: the two
/// together in the middle of the screen's height.
pub fn lane_h() -> f32 {
    crate::mobile::pick(124.0, 176.0)
}
fn title_gap() -> f32 {
    crate::mobile::pick(22.0, 16.0)
}
/// The name's height, the gap to the line about it and that line's.
fn title_h() -> f32 {
    crate::mobile::pick(44.0 + 10.0, 70.0)
}
fn lane_top() -> f32 {
    (render::VIRTUAL_HEIGHT - (lane_h() + title_gap() + title_h())) / 2.0
}
pub fn lane_mid() -> f32 {
    lane_top() + lane_h() / 2.0
}
/// The panel the notes sit on, in from the screen's sides.
pub fn panel_x() -> f32 {
    crate::mobile::pick(12.0, 0.0)
}
fn drum_w() -> f32 {
    crate::mobile::pick(112.0, 150.0)
}
/// Where the notes' middles are, and their biggest radius (narrow screens take less).
fn note_y() -> f32 {
    lane_mid() - crate::mobile::pick(10.0, 14.0)
}
fn note_max_r() -> f32 {
    crate::mobile::pick(29.0, 41.0)
}
/// How much bigger the selected note is (it grows as the selector arrives).
fn grow() -> f32 {
    // More on a phone: it has to read at a glance on a small screen.
    crate::mobile::pick(0.4, 0.62)
}
/// The song's own notes cross the panel like a play's, behind the menu's: a big one as big as the
/// drum, a small one in proportion (as in a song), hit in a target just past the drum. They stay in
/// the background: this faint.
fn song_big_r() -> f32 {
    crate::mobile::pick(44.0, 60.0)
}
fn song_note_r() -> f32 {
    song_big_r() * crate::game::NOTE_R / crate::game::BIG_R
}
const SONG_ALPHA: f32 = 0.1;
/// How far apart 1/4 notes are, in small notes' widths: the scroll speed follows the song's
/// As in a song at osu!'s default slider multiplier: 1.4 x 1.4 x 100 osu!px a beat (the game's
/// units are osu!px), here in proportion to the panel's notes.
const SLIDER_MULTIPLIER: f64 = 1.4;
const TAIKO_VELOCITY: f64 = 1.4 * 100.0;
/// How long a hit lights the target (ms).
const SONG_HIT_MS: f32 = 140.0;
fn title_y() -> f32 {
    lane_top() + lane_h() + title_gap()
}
/// Kiai: how long a beat's kick and the opening's flash last, and a spark's life (ms).
pub const BEAT_MS: f32 = 300.0;
const OPENING_MS: f32 = 420.0;
const SPARK_MS: f32 = 750.0;
/// How many sparks can be in the air, and how many a beat and the opening throw.
const SPARKS: usize = 64;
const SPARKS_A_BEAT: usize = 5;
const SPARKS_OPENING: usize = 18;
const GOLD: u32 = 0xFFD34D;

/// Our Discord server.
pub const DISCORD_INVITE: &str = "https://discord.gg/6JUm46p9Zz";
const DISCORD_BLURPLE: u32 = 0x5865F2;
const SUPPORT_RED: u32 = 0xE0475F;
/// The face on its button, 16 by 12: `#` white, the rest the button's colour.
const DISCORD_FACE: [&str; 12] = [
    "...##......##...",
    "..############..",
    ".##############.",
    ".##############.",
    ".####..##..####.",
    "#####..##..#####",
    "#####..##..#####",
    "################",
    "################",
    ".######..######.",
    "..###......###..",
    "...#........#...",
];

const HEART: [&str; 12] = [
    "..####....####..",
    ".######..######.",
    "################",
    "################",
    "################",
    ".##############.",
    "..############..",
    "...##########...",
    "....########....",
    ".....######.....",
    "......####......",
    ".......##.......",
];

/// A note as pixel art, like the logo: `ART` x `ART` pixels, 0 = none.
const ART: usize = 36;
type Art = [[u32; ART]; ART];
/// The note's radius in art pixels, and how far it sits from the art's top left corner.
const NOTE_R: f32 = 15.5;
/// The same, for what draws a note's icon over it: the icon is 16 of these art pixels across.
pub const NOTE_ART_R: f32 = NOTE_R;
const ART_MID: f32 = 17.5;
/// One pixel of the hit circle and the drum (virtual units).
const LANE_PIXEL: f32 = 2.0;
/// The rows the logo's glitch shifts sideways, and how far.
const GLITCH: [(usize, usize); 7] = [(6, 2), (7, 3), (12, 1), (18, 2), (23, 3), (24, 2), (29, 1)];
const GLITCH_RED: u32 = 0x9f2137;
const GLITCH_CYAN: u32 = 0x2a9fb5;
const OUTLINE: u32 = 0x0f0f16;

/// 16 x 16 pixels, a row to a string.
type Icon = [&'static str; 16];

const PLAY: Icon = crate::style::PLAY;
const INFINITY: Icon = [
    "................",
    "................",
    "................",
    "................",
    "..####....####..",
    ".######..######.",
    "##....####....##",
    "##.....##.....##",
    "##.....##.....##",
    "##....####....##",
    ".######..######.",
    "..####....####..",
    "................",
    "................",
    "................",
    "................",
];
const PEOPLE: Icon = [
    "................",
    "................",
    "....####........",
    "...######..###..",
    "...######.#####.",
    "...######.#####.",
    "....####...###..",
    "................",
    "...########.###.",
    "..##########.###",
    "..##########.###",
    "..##########.###",
    "..##########.###",
    "................",
    "................",
    "................",
];
const ARROW: Icon = [
    "................",
    "......####......",
    "......####......",
    "......####......",
    "......####......",
    "......####......",
    "..############..",
    "...##########...",
    "....########....",
    ".....######.....",
    "......####......",
    ".......##.......",
    "................",
    ".##############.",
    ".##############.",
    "................",
];
const PENCIL: Icon = [
    "................",
    "............##..",
    "...........####.",
    "..........#.####",
    ".........###.##.",
    "........#####...",
    ".......#####....",
    "......#####.....",
    ".....#####......",
    "....#####.......",
    "...#####........",
    "..#####.........",
    "..####..........",
    "..##............",
    "..#.............",
    "................",
];
const CROSS: Icon = [
    "................",
    ".##..........##.",
    ".###........###.",
    "..###......###..",
    "...###....###...",
    "....###..###....",
    ".....######.....",
    "......####......",
    "......####......",
    ".....######.....",
    "....###..###....",
    "...###....###...",
    "..###......###..",
    ".###........###.",
    ".##..........##.",
    "................",
];

impl Item {
    fn name(self) -> &'static str {
        match self {
            Item::Play => tr!("PLAY", "プレイ", "ИГРАТЬ"),
            Item::Journey => tr!("JOURNEY", "ジャーニー", "JOURNEY"),
            Item::Multiplayer => tr!("MULTIPLAYER", "マルチ", "МУЛЬТИПЛЕЕР"),
            Item::Download => tr!("DOWNLOAD", "ダウンロード", "ЗАГРУЗКА"),
            Item::Editor => tr!("EDITOR", "エディタ", "РЕДАКТОР"),
            Item::Settings => tr!("SETTINGS", "設定", "НАСТРОЙКИ"),
            Item::Exit => tr!("EXIT", "終了", "ВЫХОД"),
        }
    }

    fn about(self, maps: usize) -> String {
        match self {
            Item::Play => {
                tr!("{maps} maps in your library", "ライブラリに{maps}譜面", "{maps} карт в библиотеке"; [] [maps])
            }
            Item::Journey => tr!(
                "Endless feed tailored to your level",
                "レベルに合ったエンドレス譜面フィード",
                "Бесконечная лента карт под твой уровень"
            )
            .into(),
            Item::Multiplayer => tr!(
                "Play with friends and everyone else",
                "フレンドやみんなと遊ぶ",
                "Играть с друзьями и не только"
            )
            .into(),
            Item::Download => tr!(
                "Find and get new maps",
                "新しい譜面を探す",
                "Найти и скачать новые карты"
            )
            .into(),
            Item::Editor => tr!(
                "Make your own maps and share them",
                "自分の譜面を作って公開しよう",
                "Делай свои карты и делись ими"
            )
            .into(),
            Item::Settings => tr!(
                "Sound, keys, skin, offset",
                "音、キー、スキン、オフセット",
                "Звук, клавиши, скин, оффсет"
            )
            .into(),
            Item::Exit => tr!("Close taiko.rs", "taiko.rsを閉じる", "Закрыть taiko.rs").into(),
        }
    }

    fn colour(self) -> u32 {
        match self {
            Item::Play | Item::Download => DON,
            Item::Journey => 0x22c8b8,
            Item::Multiplayer | Item::Settings => KAT,
            Item::Editor => 0x9b6cff,
            Item::Exit => 0x6f6f86,
        }
    }

    /// The icon on its note, to draw bare.
    pub fn icon_art(self) -> &'static Icon {
        self.icon()
    }

    fn icon(self) -> &'static Icon {
        match self {
            Item::Play => &PLAY,
            Item::Journey => &INFINITY,
            Item::Multiplayer => &PEOPLE,
            Item::Download => &ARROW,
            Item::Editor => &PENCIL,
            Item::Settings => &crate::style::GEAR,
            Item::Exit => &CROSS,
        }
    }

    /// Its note: a white rim with a dark outline, a lit and a shaded edge, the logo's glitch
    /// down the sides.
    fn art(self) -> Art {
        let mut art = [[0; ART]; ART];
        let fill = self.colour();
        for (y, row) in art.iter_mut().enumerate() {
            for (x, px) in row.iter_mut().enumerate() {
                let (dx, dy) = (x as f32 - ART_MID, y as f32 - ART_MID);
                let d = dx.hypot(dy);
                if d > NOTE_R {
                    continue;
                }
                let slant = dx + dy;
                *px = if d > 14.4 {
                    OUTLINE
                } else if d > 11.6 {
                    if slant > 11.0 { 0xc8c8d8 } else { 0xffffff }
                } else if d > 10.2 && slant < -6.0 {
                    tint(fill, 0xffffff, 0.3)
                } else if d > 10.2 && slant > 6.0 {
                    tint(fill, 0x000000, 0.28)
                } else {
                    fill
                };
            }
        }
        for (y, by) in GLITCH {
            let row = &mut art[y];
            // Over the outline, so it starts at the white rim.
            let rim = |p: &u32| *p != 0 && *p != OUTLINE;
            let (Some(left), Some(right)) = (row.iter().position(rim), row.iter().rposition(rim))
            else {
                continue;
            };
            row[left.saturating_sub(by + 1)..left].fill(GLITCH_RED);
            row[right + 1..(right + 2 + by).min(ART)].fill(GLITCH_CYAN);
        }
        let (ink, shadow) = (0xffffff, tint(fill, 0x000000, 0.45));
        let at = (ART - 16) / 2;
        let pixels = || {
            self.icon().iter().enumerate().flat_map(|(y, line)| {
                line.bytes()
                    .enumerate()
                    .filter(|b| b.1 == b'#')
                    .map(move |(x, _)| (x + at, y + at))
            })
        };
        for (x, y) in pixels() {
            art[y + 1][x + 1] = shadow;
        }
        for (x, y) in pixels() {
            art[y][x] = ink;
        }
        art
    }
}

/// A fully saturated colour going round the hues once as `t` goes from 0 to 1 (and on).
fn rainbow(t: f32) -> u32 {
    let h = t.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    let byte = |v: f32| (v * 255.0) as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// `col` moved `t` of the way to `to`.
pub fn tint(col: u32, to: u32, t: f32) -> u32 {
    let mix = |shift: u32| {
        let (a, b) = ((col >> shift & 255) as f32, (to >> shift & 255) as f32);
        ((a + (b - a) * t) as u32) << shift
    };
    mix(16) | mix(8) | mix(0)
}

/// What a frame of the menu shows besides itself.
pub struct Frame<'a> {
    /// Into the beat (ms) and the beat's length, while a song plays.
    pub beat: Option<(f64, f64)>,
    /// The music is in a kiai, and the menu's to join in.
    pub kiai: bool,
    /// The song's notes for the background.
    pub ghosts: Option<crate::menu_notes::View<'a>>,
    /// How much the song's notes on the lane are dimmed (the player's setting, 0 to 1).
    pub lane_dim: f32,
    pub song: Option<&'a str>,
    pub maps: usize,
    pub paused: bool,
    /// Hit notes glitch as they spin, and the screen with them (the player's setting).
    pub glitch: bool,
    /// The camera is on its way to or from song select (`menu_shift`): the background routes and
    /// the panel are drawn by that, and the menu doesn't fade in out of black.
    pub shifting: bool,
    /// A note that has left its place (hit, flying to song select's button).
    pub away: Option<Item>,
}

pub struct Menu {
    /// The selected note, counted on forever (`index` wraps it).
    selected: i32,
    /// Where the selector has got to on its way to the selected note's slot.
    shown: f32,
    /// When the menu started fading in (opened, or come back to from a screen it opened).
    appear: f32,
    /// The selected note's middle as last drawn: sparks and bursts come from there.
    spot: [f32; 2],
    /// The song's position (map ms) last frame: the notes it passed since are hit on the drum.
    song_at: Option<f64>,
    /// Which rim the next kat of the song lands on.
    song_hand: i32,
    /// The song's last hit: when, and whether a kat.
    song_hit: (f32, bool),
    /// ms since the menu opened: every animation below is timed on it.
    clock: f32,
    /// When the rim last flashed, and which side.
    rim: (f32, i32),
    /// When the face last lit, and which half (left -1, right 1): a hand hits one side.
    face: (f32, i32),
    /// How many beats into the song the music is, when it plays: the menu's notes float with
    /// it, and hop in a kiai.
    beats: Option<f64>,
    /// A hit: when, and on what.
    burst: Option<(f32, Item)>,
    /// The note last hit, and when: it turns once.
    spin: Option<(f32, usize)>,
    /// Where the seasonal Santa hat was last drawn on the selected note (`[x, y], width`), so
    /// hitting the note detaches the hat from that exact spot.
    last_hat: Option<([f32; 2], f32)>,
    /// Detached Santa hat tumbling downward after a menu note is hit.
    hat_fall: Option<HatFall>,
    /// As last drawn: hit notes glitch (`Frame::glitch`).
    glitch: bool,
    /// A note was hit whose screen opens on the next frame.
    leaving: Option<Item>,
    /// The editor is still new: its sticker and glow show.
    fresh: bool,
    /// Where the editor's "NEW!" sticker goes this frame: drawn last, over the kiai's frame.
    chip: Option<(f32, f32)>,
    /// Kiai: how far into it (0 to 1, easing both ways), whether it's on, when it opened, the
    /// beat it's on and when that came, and what's flying.
    kiai: f32,
    in_kiai: bool,
    kiai_at: f32,
    beat_no: i64,
    beat_at: f32,
    sparks: Vec<Spark>,
    /// For where the sparks go.
    rng: u32,
    /// How far the universes have moved along the routes behind the menu.
    universe: usize,
    arts: Box<[Art; ITEMS.len()]>,
}

/// A pixel thrown from the hit circle: where it is, its speed (units a ms), when it left.
struct Spark {
    at: [f32; 2],
    speed: [f32; 2],
    born: f32,
    col: u32,
}

/// Santa hat popped off the selected menu note when hit: tumbles downward with gravity.
#[derive(Clone, Copy)]
struct HatFall {
    at: f32,
    x: f32,
    y: f32,
    width: f32,
}

/// Santa hat queued while drawing the menu lane so it renders over the kiai panel border.
#[derive(Clone, Copy)]
struct PendingHat {
    x: f32,
    y: f32,
    width: f32,
    tilt: f32,
    alpha: f32,
}

const HAT_FALL_MS: f32 = 850.0;

impl Menu {
    pub fn new() -> Menu {
        Menu {
            selected: 0,
            shown: 0.0,
            appear: 0.0,
            spot: [0.0, note_y()],
            song_at: None,
            song_hand: 1,
            song_hit: (f32::MIN, false),
            clock: 0.0,
            rim: (f32::MIN, 1),
            face: (f32::MIN, 1),
            beats: None,
            burst: None,
            spin: None,
            last_hat: None,
            hat_fall: None,
            glitch: true,
            fresh: editor_is_new(crate::setstatus::now()),
            chip: None,
            leaving: None,
            kiai: 0.0,
            in_kiai: false,
            kiai_at: f32::MIN,
            beat_no: i64::MIN,
            beat_at: f32::MIN,
            sparks: Vec::new(),
            rng: 0x9E37_79B9,
            universe: 0,
            arts: Box::new(ITEMS.map(Item::art)),
        }
    }

    fn index(&self) -> usize {
        self.selected.rem_euclid(ITEMS.len() as i32) as usize
    }

    pub fn current(&self) -> Item {
        ITEMS[self.index()]
    }

    pub fn is_selected(&self, i: usize) -> bool {
        i == self.index()
    }

    pub fn step(&mut self, by: i32) {
        self.selected += by;
    }

    /// The player hit the drum on `side` (left -1, right 1): its rim for kat, that half of the
    /// face for don. The drum lights only for that and for the song's own notes.
    pub fn drum(&mut self, kat: bool, side: i32) {
        if kat {
            self.rim = (self.clock, side);
        } else {
            self.face = (self.clock, side);
        }
    }

    /// Brings note `i` to the circle the short way round.
    pub fn pick(&mut self, i: usize) {
        let n = ITEMS.len() as i32;
        let mut by = (i as i32 - self.selected).rem_euclid(n);
        if by > n / 2 {
            by -= n;
        }
        if by != 0 {
            self.step(by);
        }
    }

    /// A don on the selected note: its screen opens once the hit has had its moment.
    pub fn hit(&mut self) -> Item {
        let item = self.current();
        self.burst = Some((self.clock, item));
        self.spin = Some((self.clock, self.index()));
        // `hit()` runs on the input thread where the render thread-local `FRAME_THEME` is unset;
        // `last_hat` is only populated during `draw()` when `season::is_new_year()` is active.
        if let Some(([x, y], width)) = self.last_hat {
            self.hat_fall = Some(HatFall {
                at: self.clock,
                x,
                y,
                width,
            });
        }
        self.leaving = Some(item);
        item
    }

    /// How far through its turn note `i` is (0 to 1), while it's turning.
    fn spinning(&self, i: usize) -> Option<f32> {
        let (at, _) = self.spin.filter(|s| s.1 == i && render::animations())?;
        let k = (self.clock - at) / SPIN_MS;
        (k < 1.0).then_some(k.max(0.0))
    }

    /// A note was hit and its screen is about to open.
    pub fn is_leaving(&self) -> bool {
        self.leaving.is_some()
    }

    pub fn cancel_leaving(&mut self) {
        self.leaving = None;
    }

    /// The screen to open now, at once like any other screen's. Shown again later (back from
    /// that screen), the menu fades in.
    pub fn ready(&mut self) -> Option<Item> {
        let item = self.leaving.take()?;
        self.appear = self.clock;
        Some(item)
    }

    /// How much of the menu shows, fading in after it appears.
    fn opacity(&self) -> f32 {
        let k = ((self.clock - self.appear) / FADE_MS).clamp(0.0, 1.0);
        k * k * (3.0 - 2.0 * k)
    }

    pub fn draw(&mut self, c: &mut Canvas, f: &Frame, eggs: &mut crate::eggs::MenuEggs) {
        eggs.begin(c);
        self.clock += c.dt_ms;
        self.glitch = f.glitch;
        let target = self.index() as f32;
        approach(&mut self.shown, target, c.dt_ms, 45.0);
        if (self.shown - target).abs() < 0.002 || !render::animations() {
            self.shown = target;
        }
        let (into, beat) = f
            .beat
            .filter(|b| b.1 > 1.0)
            .unwrap_or((self.clock as f64, 500.0));
        let playing = f.beat.is_some_and(|b| b.1 > 1.0) && !f.paused && render::animations();
        self.beats = playing.then_some(into / beat);
        self.feel_kiai(
            f.kiai && render::animations(),
            f.beat.filter(|b| b.1 > 1.0),
            c.dt_ms,
        );

        if !f.shifting {
            self.draw_routes(c, f, eggs);
        }
        crate::settings::brand_with(c, |c, x, y, size| eggs.draw_logo(c, x, y, size));
        // The light from the screen's edges is the screen's, not the menu's: carried off with the
        // camera it would slide in across song select.
        if !f.shifting {
            self.draw_flashes(c);
            self.draw_panel(c);
        }
        if crate::season::is_new_year() {
            let w = c.width - 2.0 * panel_x();
            crate::season::draw_panel_frost(c, panel_x(), lane_top(), w, lane_h());
        } else {
            self.last_hat = None;
        }
        self.play_song(
            c,
            f.ghosts.map(|g| g.dimmed(f.lane_dim)).as_ref(),
            f.beat.map(|b| b.1),
        );
        let hats = self.draw_lane(c, f.away);
        self.draw_drum(c);
        self.draw_burst(c);
        self.draw_kiai(c, !f.shifting);
        // Over the panel's edge and the kiai's frame, which would cut through them.
        for hat in hats.into_iter().flatten() {
            crate::season::draw_santa_hat(
                c, hat.x, hat.y, hat.width, hat.tilt, hat.alpha, self.kiai,
            );
        }
        if !f.shifting {
            self.draw_hat_fall(c);
        }
        if let Some((x, y)) = self.chip.take() {
            self.new_chip(c, x, y, 11.0);
        }
        self.draw_title(c, f.maps);
        draw_footer(c, f);
        // The whole screen glitches with a hit note, over as its turn is.
        let spin = self
            .spin
            .filter(|(_, i)| self.glitch && ITEMS[*i] != Item::Exit);
        if let Some(k) = spin.and_then(|(_, i)| self.spinning(i)) {
            c.glitch = Some([1.0 - k, (self.clock / GLITCH_MS) as u32 as f32 % 4096.0]);
        }
        eggs.end(c);
        // Coming in out of black.
        let shown = if render::animations() && !f.shifting {
            self.opacity()
        } else {
            1.0
        };
        if shown < 1.0 {
            c.rect(
                0.0,
                0.0,
                c.width,
                render::VIRTUAL_HEIGHT,
                rgba(0x000000, 1.0 - shown),
            );
        }
    }

    /// The song's notes on their routes behind the menu (drawn first by `draw`; by itself while
    /// the camera moves, so the routes stay where they are).
    pub fn draw_routes(&self, c: &mut Canvas, f: &Frame, eggs: &mut crate::eggs::MenuEggs) {
        if crate::season::is_new_year() {
            crate::season::draw_snow(c, self.clock, self.kiai, 1.0);
        }
        if let Some(ghosts) = &f.ghosts {
            crate::menu_notes::draw(
                c,
                ghosts,
                self.clock,
                self.kiai,
                self.kick(),
                self.universe,
                &mut eggs.stray.gold,
            );
        }
    }

    /// ms since the menu opened, which the routes behind it drift by, how far the universes
    /// have moved along them and how far into a kiai they swell: song select carries the routes
    /// on from there.
    pub fn routes_at(&self) -> crate::menu_notes::Drift {
        crate::menu_notes::Drift {
            clock: self.clock,
            universe: self.universe,
            kiai: self.kiai,
        }
    }

    /// Comes back with the routes where song select left them (`routes_at`), all at once rather
    /// than out of black: the camera brings it into view.
    pub fn resume(&mut self, drift: crate::menu_notes::Drift) {
        self.clock = drift.clock;
        self.universe = drift.universe;
        self.kiai = drift.kiai;
        self.appear = drift.clock - FADE_MS;
    }

    /// How lit the kiai has the lane: its gold edge and fill (0 to 1 each), for the lane as the
    /// camera carries it off (`menu_shift`), where the menu's own frame isn't drawn.
    pub fn kiai_glow(&self) -> (f32, f32) {
        let kick = self.kick();
        (
            self.kiai * (0.55 + kick * 0.45),
            self.kiai * 0.05 + kick * 0.11,
        )
    }

    /// The selected note's middle and radius (fully grown), as last drawn on a screen `width`
    /// wide: where the hit note flies from.
    pub fn spot(&self, width: f32) -> ([f32; 2], f32) {
        let (_, slot) = Self::slots(width);
        (self.spot, note_max_r().min(slot * 0.36) * (1.0 + grow()))
    }

    /// What's left of this beat's kick, 1 to 0.
    fn kick(&self) -> f32 {
        (1.0 - (self.clock - self.beat_at) / BEAT_MS).clamp(0.0, 1.0) * self.kiai
    }

    fn feel_kiai(&mut self, on: bool, beat: Option<(f64, f64)>, dt_ms: f32) {
        approach(
            &mut self.kiai,
            if on { 1.0 } else { 0.0 },
            dt_ms,
            if on { 90.0 } else { 260.0 },
        );
        if self.kiai < 0.002 && !on {
            self.kiai = 0.0;
        }
        if on && !self.in_kiai {
            self.kiai_at = self.clock;
            self.universe += 1;
            self.throw_sparks(SPARKS_OPENING);
        }
        self.in_kiai = on;
        let no = beat.map_or(i64::MIN, |(into, length)| (into / length).floor() as i64);
        if on && no != self.beat_no {
            self.beat_at = self.clock;
            // Every two bars the universes change places, like Multiverse's focus.
            if no.rem_euclid(8) == 0 {
                self.universe += 1;
            }
            self.throw_sparks(SPARKS_A_BEAT);
        }
        self.beat_no = no;
        let (clock, step) = (self.clock, dt_ms);
        self.sparks.retain(|s| clock - s.born < SPARK_MS);
        for s in &mut self.sparks {
            s.at[0] += s.speed[0] * step;
            s.at[1] += s.speed[1] * step;
            s.speed[1] += 0.0006 * step;
        }
    }

    /// A number from 0 to 1 for where a spark goes.
    fn roll(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    fn throw_sparks(&mut self, n: usize) {
        for _ in 0..n {
            if self.sparks.len() >= SPARKS {
                break;
            }
            let angle = -std::f32::consts::FRAC_PI_2 + (self.roll() - 0.5) * 2.6;
            let speed = 0.12 + self.roll() * 0.22;
            let col = [DON, KAT, GOLD, 0xffffff][(self.roll() * 4.0) as usize % 4];
            self.sparks.push(Spark {
                at: self.spot,
                speed: [angle.cos() * speed, angle.sin() * speed],
                born: self.clock,
                col,
            });
        }
    }

    /// Light from the screen's edges, left and right in turn on the beat, like osu!'s.
    fn draw_flashes(&self, c: &mut Canvas) {
        let kick = self.kick();
        if kick <= 0.0 {
            return;
        }
        const BANDS: usize = 7;
        const BAND: f32 = 13.0;
        let right = self.beat_no.rem_euclid(2) == 1;
        for band in 0..BANDS {
            let x = band as f32 * BAND;
            let a = kick * 0.34 * (1.0 - band as f32 / BANDS as f32);
            c.rect(
                if right { c.width - x - BAND } else { x },
                0.0,
                BAND,
                render::VIRTUAL_HEIGHT,
                rgba(GOLD, a),
            );
        }
    }

    /// Over the panel: the gold it takes on, the opening's flash and tears, the rings and sparks.
    /// `framed`: the panel is the menu's own; while the camera moves (`menu_shift`) the lane is
    /// drawn and lit by that instead, running on past the screen, and a frame round the screen's
    /// width would cut across it.
    fn draw_kiai(&self, c: &mut Canvas, framed: bool) {
        if self.kiai <= 0.0 && self.sparks.is_empty() {
            return;
        }
        let kick = self.kick();
        let px = pixel_size(LANE_PIXEL);
        let (left, w) = (panel_x(), c.width - 2.0 * panel_x());
        if framed {
            let (edge, fill) = self.kiai_glow();
            c.round_rect(
                [left, lane_top()],
                [w, lane_h()],
                10.0,
                rgba(GOLD, fill),
                rgba(GOLD, edge),
                2.0,
            );
        }
        if kick > 0.0 {
            let k = 1.0 - kick / self.kiai.max(0.01);
            let col = if self.beat_no.rem_euclid(2) == 0 {
                KAT
            } else {
                DON
            };
            pixel_ring(
                c,
                self.spot,
                34.0 + k * 30.0,
                px * 2.0,
                0,
                px,
                rgba(col, kick * 0.9),
            );
        }
        let opening = 1.0 - (self.clock - self.kiai_at) / OPENING_MS;
        if opening > 0.0 && framed {
            c.round_rect(
                [left, lane_top()],
                [w, lane_h()],
                10.0,
                rgba(0xffffff, opening * opening * 0.55),
                rgba(0, 0.0),
                0.0,
            );
            // The panel torn, in the logo's colours, a new tear every 40 ms.
            let seed = (self.clock / 40.0) as u32;
            for tear in 0..6u32 {
                let mix = (tear + 1).wrapping_mul(2_654_435_761) ^ seed.wrapping_mul(40_503);
                let (y, x) = (
                    lane_top() + 4.0 + ((mix >> 8) % (lane_h() as u32 - 8)) as f32,
                    left + ((mix >> 16) % 240) as f32,
                );
                c.rect(
                    x,
                    y,
                    left + w - x,
                    3.0,
                    rgba(
                        if tear % 2 == 0 {
                            GLITCH_RED
                        } else {
                            GLITCH_CYAN
                        },
                        opening,
                    ),
                );
            }
            let up = (1.0 - opening) * 16.0;
            c.text_centered(
                self.spot[0],
                lane_top() - 26.0 - up,
                16.0,
                rgba(GOLD, opening.min(0.5) * 2.0),
                "KIAI!",
            );
        }
        for s in &self.sparks {
            let a = 1.0 - (self.clock - s.born) / SPARK_MS;
            let size = px * if a > 0.5 { 3.0 } else { 2.0 };
            c.art_rect(s.at[0], s.at[1], size, size, rgba(s.col, a));
        }
    }

    /// The song's lane on a screen `width` wide: where its notes are hit, and how big a big one
    /// is (as big as the drum, less on narrow screens).
    fn song_lane(width: f32) -> (f32, f32) {
        let big = song_big_r().min(width * 0.055);
        (panel_x() + drum_w() + 4.0 + big, big)
    }

    /// Where the notes' slots start and how wide each is, on a screen `width` wide.
    fn slots(width: f32) -> (f32, f32) {
        let left = panel_x() + drum_w() + 4.0;
        (left, (width - panel_x() - 4.0 - left) / ITEMS.len() as f32)
    }

    /// The notes in their places on a dark panel, each with its name under it, and the selector:
    /// corner brackets that slide to the selected one. Choosing moves only the selector; in a
    /// kiai the notes hop on the beat.
    fn draw_panel(&self, c: &mut Canvas) {
        crate::style::panel(
            c,
            panel_x(),
            lane_top(),
            c.width - 2.0 * panel_x(),
            lane_h(),
        );
    }

    /// The song playing, as autoplay would play it: its notes cross the panel behind the menu's
    /// to the drum, which hits each as it gets there (face for don, a rim for kat).
    /// `beat`: the song's beat length (ms), for its scroll speed.
    fn play_song(
        &mut self,
        c: &mut Canvas,
        song: Option<&crate::menu_notes::View>,
        beat: Option<f64>,
    ) {
        let Some(song) = song else {
            self.song_at = None;
            return;
        };
        let now = song.time();
        // Hit what got here since last frame (not after a jump: a seek or another song).
        if let Some(before) = self.song_at.filter(|&t| t <= now && now - t < 250.0) {
            for note in song.between(before, now) {
                // Hands in turn, as autoplay plays: each note on the other side.
                self.drum(note.kat, self.song_hand);
                self.song_hand = -self.song_hand;
                self.song_hit = (self.clock, note.kat);
            }
        }
        self.song_at = Some(now);
        let (hit_x, big_r) = Self::song_lane(c.width);
        let small_r = big_r * song_note_r() / song_big_r();
        let start = c.shapes.len();
        let fade = song.fade() * SONG_ALPHA;
        let colours = crate::game::note_colours();
        let (don, kat) = (colours.don(), colours.kat());
        // The target, as in a song: the skin's, or rings.
        let big = c.sprite_within(
            Sprite::HitTargetBig,
            hit_x,
            lane_mid(),
            big_r,
            rgba(0xffffff, 0.22 * fade),
        );
        let ring = c.sprite_within(
            Sprite::HitTarget,
            hit_x,
            lane_mid(),
            small_r,
            rgba(0xffffff, 0.47 * fade),
        );
        if !big && !ring {
            c.circle(
                hit_x,
                lane_mid(),
                big_r,
                rgba(0xffffff, 0.03 * fade),
                rgba(0xffffff, 0.12 * fade),
                2.0,
            );
            c.circle(
                hit_x,
                lane_mid(),
                small_r + 1.0,
                rgba(0xffffff, 0.06 * fade),
                rgba(0xffffff, 0.4 * fade),
                2.5,
            );
        }
        // A hit lights it in the note's colour.
        let lit = 1.0 - (self.clock - self.song_hit.0) / SONG_HIT_MS;
        if lit > 0.0 {
            let col = if self.song_hit.1 { kat } else { don };
            c.circle(
                hit_x,
                lane_mid(),
                small_r + 6.0 * (1.0 - lit),
                rgba(col, 0.35 * lit * fade),
                rgba(0xffffff, 0.6 * lit * fade),
                2.0,
            );
        }
        let room = (c.width - panel_x() - hit_x + big_r) as f64;
        // osu!px a ms at the song's BPM (120 without one), scaled with the notes.
        let beat_ms = beat.filter(|&b| b > 1.0).unwrap_or(500.0);
        let speed = (SLIDER_MULTIPLIER * TAIKO_VELOCITY / beat_ms
            * (small_r / crate::game::NOTE_R) as f64)
            .clamp(0.05, 3.0);
        // Furthest first, so the nearer ones lie on top; each drawn as in a song (the skin's, or
        // the built-in ones), in the player's colours.
        for note in song.between(now, now + room / speed).iter().rev() {
            let x = hit_x + ((note.time - now) * speed) as f32;
            let r = if note.big { big_r } else { small_r };
            let col = if note.kat { kat } else { don };
            if !crate::game::skin_note(c, x, lane_mid(), r, note.big, col, fade) {
                crate::game::shaped_note(
                    c,
                    crate::multiverse::Shape::Round,
                    x,
                    lane_mid(),
                    r,
                    col,
                    fade,
                );
            }
        }
        // Inside the panel, past the drum.
        c.clip_since(
            start,
            panel_x() + drum_w() + 2.0,
            lane_top(),
            c.width - 2.0 * panel_x() - drum_w() - 2.0,
            lane_h(),
        );
    }

    fn draw_lane(&mut self, c: &mut Canvas, away: Option<Item>) -> [Option<PendingHat>; 2] {
        let mut hats = [None; 2];
        let mut hat_count = 0;
        let (left, slot) = Self::slots(c.width);
        let r = note_max_r().min(slot * 0.36);
        // Names stay where they are whichever note is grown.
        let label_y = note_y() + r * (1.0 + grow()) + 6.0;
        let names = ITEMS.map(Item::name);
        // One size for every name, the largest the narrowest slot takes.
        let size = names
            .iter()
            .map(|n| Canvas::fit_size(7.0, 5.0, slot - 10.0, n))
            .fold(7.0f32, f32::min);
        let px = pixel_size(LANE_PIXEL);
        // Small marks between the notes.
        for k in 1..ITEMS.len() {
            let x = left + k as f32 * slot - px;
            c.art_rect(x, note_y() - px, px * 2.0, px * 2.0, rgba(0x6a6a88, 0.8));
        }
        for (i, item) in ITEMS.iter().enumerate() {
            let x = left + (i as f32 + 0.5) * slot;
            let high = i as i64 % 2 == self.beat_no.rem_euclid(2);
            // Outside a kiai they float: a slow wave with the music (one rise and fall every two
            // beats, each note a little behind the one before), or with the clock when none
            // plays. In a kiai they hop on the beat.
            let wave = self.beats.unwrap_or(self.clock as f64 / 1000.0) / 2.0 - i as f64 * 0.12;
            let float = (std::f64::consts::TAU * wave).sin() as f32 * 3.5 * (1.0 - self.kiai);
            let hop = self.kick() * if high { 12.0 } else { 5.0 } + float;
            // The selected one grows as the selector gets to it, and shrinks back as it goes.
            let near = (1.0 - (self.shown - i as f32).abs()).clamp(0.0, 1.0);
            let spin = self.spinning(i);
            let pressed = spin.map_or(0.0, |k| press_depth(k * SPIN_MS));
            let grown = r * (1.0 + grow() * near) * (1.0 - PRESS_SHRINK * pressed);
            if *item == Item::Editor && self.fresh {
                self.new_aura(c, x, grown, hop, near);
            }
            // It stands out: a glow of its colour behind it, the others dimmed.
            if near > 0.01 && away != Some(*item) {
                c.glow(
                    x,
                    note_y() - hop,
                    grown * 1.18,
                    grown * 0.35,
                    rgba(tint(item.colour(), 0xffffff, 0.2), 0.35 * near),
                );
            }
            let start = c.shapes.len();
            match spin {
                _ if away == Some(*item) => {}
                Some(k) => draw_spin(
                    c,
                    &self.arts[i],
                    [x, note_y() - hop],
                    grown,
                    k,
                    pressed,
                    // Exit asks a calm question: it turns, but stays whole.
                    (self.glitch && *item != Item::Exit).then_some((self.clock / GLITCH_MS) as u32),
                ),
                None => draw_note(c, &self.arts[i], x, note_y() - hop, grown, 1.0),
            }
            let hat_falling = self
                .hat_fall
                .is_some_and(|f| self.clock - f.at < HAT_FALL_MS);
            if crate::season::is_new_year()
                && !hat_falling
                && away != Some(*item)
                && spin.is_none()
                && near > 0.05
            {
                let tilt = -0.16 + self.kick() * 0.12;
                let hx = x - grown * 0.06;
                let hy = note_y() - hop - grown * 0.78;
                let hw = grown * 1.48;
                if near > 0.5 {
                    self.last_hat = Some(([hx, hy], hw));
                }
                let alpha = if near < 0.99 {
                    near * (0.55 + 0.45 * near)
                } else {
                    near
                };
                if hat_count < hats.len() {
                    hats[hat_count] = Some(PendingHat {
                        x: hx,
                        y: hy,
                        width: hw,
                        tilt,
                        alpha,
                    });
                    hat_count += 1;
                }
            }
            if near < 0.99 {
                c.fade_since(start, 1.0, 0.55 + 0.45 * near);
            }
            let hovered = c.hovered(left + i as f32 * slot, lane_top(), slot, lane_h());
            let on = self.is_selected(i);
            let w = Canvas::text_width(size, names[i]);
            let label_y = label_y + PRESS_DIP * pressed.max(0.0);
            if on {
                let (pw, ph) = (w + 14.0, size + 8.0);
                c.round_rect(
                    [x - pw / 2.0, label_y - 4.0],
                    [pw, ph],
                    (ph * 0.3).min(5.0),
                    rgba(tint(item.colour(), 0x000000, 0.25), 0.95),
                    rgba(0xffffff, 0.35),
                    1.0,
                );
            }
            let col = if on || hovered { 0xffffff } else { 0xc8c8d8 };
            c.text_centered(x, label_y, size, rgba(col, 1.0), names[i]);
            if hovered && !on {
                self.brackets(c, x, r * (1.0 + grow()), label_y + size, w, 0.35);
            }
            c.hit(
                left + i as f32 * slot,
                lane_top(),
                slot,
                lane_h(),
                Hit::MenuItem(i),
            );
            if *item == Item::Editor && self.fresh {
                let bounce = (self.clock / 260.0).sin() * 2.0 + self.kick() * 5.0;
                let wiggle = (self.clock / 410.0).sin() * 2.5;
                let grown = r * (1.0 + grow() * near);
                self.chip = Some((x + wiggle, note_y() - hop - grown - 18.0 - bounce));
            }
        }
        // The selector, on its way to the selected note: brighter on the beat, gold in a kiai.
        let x = left + (self.shown + 0.5) * slot;
        self.spot = [left + (self.index() as f32 + 0.5) * slot, note_y()];
        let w = Canvas::text_width(size, names[self.index()]);
        self.brackets(c, x, r * (1.0 + grow()), label_y + size, w, 1.0);
        hats
    }

    /// Corner brackets around a note (`r`) and its name (`w` wide, ending at `bottom`).
    fn brackets(&self, c: &mut Canvas, x: f32, r: f32, bottom: f32, w: f32, alpha: f32) {
        let half = (r + 10.0).max(w / 2.0 + 10.0);
        let top = note_y() - r - 8.0;
        crate::style::brackets(c, [x - half, top, 2.0 * half, bottom + 8.0 - top], alpha);
    }

    /// The head of the panel: the rim lights up on kat, the face on don.
    fn draw_drum(&self, c: &mut Canvas) {
        let x = panel_x() + drum_w() / 2.0;
        // Bigger on a phone, like the rest of the menu.
        let k = crate::mobile::pick(1.0, 1.45);
        c.rect(
            panel_x() + drum_w(),
            lane_top() + 10.0,
            2.0,
            lane_h() - 20.0,
            rgba(0x3a3a4e, 1.0),
        );
        let px = pixel_size(LANE_PIXEL);
        pixel_ring(
            c,
            [x, lane_mid()],
            44.0 * k,
            44.0 * k,
            0,
            px,
            rgba(0x23232f, 1.0),
        );
        pixel_ring(
            c,
            [x, lane_mid()],
            44.0 * k,
            px * 2.0,
            0,
            px,
            rgba(0x6a6a88, 1.0),
        );
        let rim = 1.0 - (self.clock - self.rim.0) / FLASH_MS;
        if rim > 0.0 {
            pixel_ring(
                c,
                [x, lane_mid()],
                42.0 * k,
                14.0 * k,
                self.rim.1.signum(),
                px,
                rgba(KAT, rim),
            );
        }
        pixel_ring(
            c,
            [x, lane_mid()],
            28.0 * k,
            28.0 * k,
            0,
            px,
            rgba(0x2d2d3c, 1.0),
        );
        let face = (1.0 - (self.clock - self.face.0) / FLASH_MS).max(0.0);
        if face > 0.0 {
            pixel_ring(
                c,
                [x, lane_mid()],
                28.0 * k,
                28.0 * k,
                self.face.1.signum(),
                px,
                rgba(DON, 0.35 + 0.65 * face),
            );
        }
        c.rect(
            x - 0.5,
            lane_mid() - 28.0 * k,
            1.0,
            56.0 * k,
            rgba(0xffffff, 0.2),
        );
    }

    /// The editor is new: a colour-cycling glow behind it and sparkles circling it. `r` is the
    /// note's radius as drawn, `hop` how high it is, `near` how selected (0 to 1).
    fn new_aura(&self, c: &mut Canvas, x: f32, r: f32, hop: f32, near: f32) {
        let t = self.clock;
        let y = note_y() - hop;
        let glow = rainbow(t / 2400.0);
        let breathe = 0.5 + 0.5 * (t / 380.0).sin();
        c.glow(
            x,
            y,
            r * 1.7,
            r * 0.8,
            rgba(glow, 0.3 + 0.2 * breathe + 0.2 * near),
        );
        // Sparkles on an orbit, each twinkling in its own time.
        let px = pixel_size(2.0);
        for k in 0..8 {
            let a = t / 900.0 + k as f32 * std::f32::consts::TAU / 8.0;
            let (sx, sy) = (x + a.cos() * r * 1.55, y + a.sin() * r * 1.2);
            let twinkle = 0.5 + 0.5 * (t / 170.0 + k as f32 * 1.7).sin();
            let col = rgba(
                if k % 2 == 0 { 0xFFD34D } else { 0xffffff },
                0.35 + 0.6 * twinkle,
            );
            c.art_rect(sx - px, sy - px * 0.5, px * 3.0, px, col);
            c.art_rect(sx, sy - px * 1.5, px, px * 3.0, col);
        }
    }

    /// A red "NEW!" sticker with a gold edge, its middle at (`x`, `y`).
    fn new_chip(&self, c: &mut Canvas, x: f32, y: f32, size: f32) {
        let w = Canvas::text_width(size, "NEW!") + 14.0;
        let h = size + 9.0;
        let flash = ((self.clock / 220.0).sin() * 0.5 + 0.5) * 0.35;
        c.round_rect(
            [x - w / 2.0, y - h / 2.0],
            [w, h],
            3.0,
            rgba(tint(0xe8334a, 0xffffff, flash), 1.0),
            rgba(rainbow(self.clock / 1200.0), 1.0),
            2.0,
        );
        c.text_centered(
            x + 1.0,
            y - size / 2.0 + 1.0,
            size,
            rgba(0x5a0f1c, 1.0),
            "NEW!",
        );
        c.text_centered(x, y - size / 2.0, size, rgba(0xffffff, 1.0), "NEW!");
    }

    fn draw_burst(&self, c: &mut Canvas) {
        let Some((at, item)) = self.burst else { return };
        let k = (self.clock - at) / BURST_MS;
        if k >= 1.0 {
            return;
        }
        let ring = rgba(item.colour(), (1.0 - k) * 0.9);
        let text_y = lane_top() - 22.0 - k * 18.0;
        burst_at(c, self.spot, 34.0 + k * 50.0, ring, (text_y, 12.0), k);
        if crate::season::is_new_year() {
            crate::season::draw_festive_burst(c, self.spot[0], self.spot[1], k, 58.0, 0.95);
        }
    }

    /// Draws the Santa hat tumbling downward off the screen after a menu note is hit.
    pub fn draw_hat_fall(&self, c: &mut Canvas) {
        let Some(fall) = self.hat_fall else { return };
        if !crate::season::is_new_year() || !render::animations() {
            return;
        }
        let elapsed_ms = self.clock - fall.at;
        if !(0.0..HAT_FALL_MS).contains(&elapsed_ms) {
            return;
        }
        let t = elapsed_ms / HAT_FALL_MS;
        let secs = elapsed_ms / 1000.0;
        let x = fall.x + 64.0 * secs;
        let y = fall.y - 165.0 * secs + 0.5 * 900.0 * secs * secs;
        let angle = -0.16 + secs * 5.0;
        let alpha = (1.0 - ((t - 0.65) / 0.35).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        crate::season::draw_santa_hat(c, x, y, fall.width, angle, alpha, self.kiai);
    }

    fn draw_title(&self, c: &mut Canvas, maps: usize) {
        let item = self.current();
        let mid = c.width / 2.0;
        let title_size = crate::mobile::pick(34.0, 46.0);
        // A kiai's beat shakes the title apart into red and cyan for a moment.
        let split = self.kick() * 3.0;
        if split > 0.2 {
            c.text_centered(
                mid - split,
                title_y(),
                title_size,
                rgba(GLITCH_RED, 0.9),
                item.name(),
            );
            c.text_centered(
                mid + split,
                title_y(),
                title_size,
                rgba(GLITCH_CYAN, 0.9),
                item.name(),
            );
        }
        c.text_centered(mid, title_y(), title_size, rgba(0xffffff, 1.0), item.name());
        c.text_centered(
            mid,
            title_y() + crate::mobile::pick(44.0, 56.0),
            10.0,
            rgba(0xc8c8d8, 1.0),
            &item.about(maps),
        );
        if item == Item::Editor && self.fresh {
            let x = mid + Canvas::text_width(title_size, item.name()) / 2.0 + 30.0;
            self.new_chip(c, x, title_y() + 4.0, 12.0);
        }
        if crate::season::show_greeting() {
            crate::season::draw_greeting(c, mid, lane_top() - 22.0, 0.95);
        }
    }
}

pub(crate) fn draw_drum_note(c: &mut Canvas, kat: bool, [x, y]: [f32; 2], r: f32, alpha: f32) {
    static NOTES: std::sync::OnceLock<[Art; 2]> = std::sync::OnceLock::new();
    let notes = NOTES.get_or_init(|| [Item::Play.art(), Item::Multiplayer.art()]);
    draw_note(c, &notes[usize::from(kat)], x, y, r, alpha);
}

/// A note `r` units in radius, its pixels a whole number of screen pixels: it grows in steps,
/// staying sharp.
fn draw_note(c: &mut Canvas, art: &Art, x: f32, y: f32, r: f32, alpha: f32) {
    draw_shadow(c, x, y, r, alpha);
    draw_art(c, art, x, y, r, alpha);
}

fn draw_shadow(c: &mut Canvas, x: f32, y: f32, r: f32, alpha: f32) {
    let px = pixel_size(r / NOTE_R);
    pixel_ring(
        c,
        [x, y + px * 2.0],
        NOTE_R * px,
        NOTE_R * px,
        0,
        px,
        rgba(0x000000, 0.35 * alpha),
    );
}

/// `art` turned by `angle` (radians, clockwise) about its middle, pixel by pixel so it stays
/// pixel art.
fn turned(art: &Art, angle: f32) -> Art {
    let (sin, cos) = angle.sin_cos();
    let mut out = [[0; ART]; ART];
    for (y, row) in out.iter_mut().enumerate() {
        for (x, px) in row.iter_mut().enumerate() {
            let (dx, dy) = (x as f32 - ART_MID, y as f32 - ART_MID);
            let from_x = (ART_MID + dx * cos + dy * sin).round();
            let from_y = (ART_MID - dx * sin + dy * cos).round();
            if (0.0..ART as f32).contains(&from_x) && (0.0..ART as f32).contains(&from_y) {
                *px = art[from_y as usize][from_x as usize];
            }
        }
    }
    out
}

/// A number that's the same for the same `look` and `n`, and looks random between them.
fn scramble(look: u32, n: u32) -> u32 {
    let h = look.wrapping_mul(0x9E37_79B1) ^ n.wrapping_mul(0x85EB_CA6B);
    (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D)
}

/// `art` with bands of its rows torn sideways, up to `most` pixels; `look` picks which and how.
fn torn(art: &Art, look: u32, most: i32) -> Art {
    let mut out = *art;
    if most <= 0 {
        return out;
    }
    for (y, row) in out.iter_mut().enumerate() {
        let h = scramble(look, (y / TEAR_ROWS) as u32);
        if h >> 30 == 0 {
            continue;
        }
        let by = (h >> 8) as i32 % (2 * most + 1) - most;
        row.rotate_right(by.rem_euclid(ART as i32) as usize);
    }
    out
}

/// The whole screen's glitch `ms` after going from one menu to another: as a hit note's, and over
/// as soon.
pub fn screen_glitch(ms: f32) -> Option<[f32; 2]> {
    (ms < SPIN_MS).then(|| [1.0 - ms / SPIN_MS, (ms / GLITCH_MS).floor()])
}

/// How far a hit note is pressed in, `ms` after the hit: quickly all the way down (1), then a
/// spring back that jumps a little past its rest (under 0) and settles.
fn press_depth(ms: f32) -> f32 {
    if ms < PRESS_DOWN_MS {
        let t = (ms / PRESS_DOWN_MS).max(0.0);
        return 1.0 - (1.0 - t) * (1.0 - t);
    }
    let t = (ms - PRESS_DOWN_MS) / (SPIN_MS - PRESS_DOWN_MS);
    if t >= 1.0 {
        return 0.0;
    }
    (1.0 - t) * (1.0 - t) * (t * std::f32::consts::TAU).cos()
}

/// The note in the middle of its turn, `k` of the way (fast, slowing to a stop), glitching less
/// the further it's got: rows tearing, red and cyan copies split off either side of it. `pressed`:
/// how far it's gone down onto its shadow (see `press_depth`). `look` changes the glitch; None:
/// no glitch.
fn draw_spin(
    c: &mut Canvas,
    art: &Art,
    at: [f32; 2],
    r: f32,
    k: f32,
    pressed: f32,
    look: Option<u32>,
) {
    let [x, y] = at;
    let turn = std::f32::consts::TAU * (1.0 - (1.0 - k).powi(3));
    let left = 1.0 - k;
    let art = turned(art, turn);
    draw_shadow(c, x, y, r, 1.0);
    let y = y + if pressed > 0.0 {
        pressed * pixel_size(r / NOTE_R) * 2.0
    } else {
        pressed * PRESS_JUMP
    };
    let Some(look) = look else {
        draw_art(c, &art, x, y, r, 1.0);
        return;
    };
    let art = torn(&art, look, (TEAR_MAX as f32 * left).round() as i32);
    let split = SPLIT_MAX * left * (0.5 + (scramble(look, 99) >> 24) as f32 / 510.0);
    for (colour, side) in [(GLITCH_RED, -1.0), (GLITCH_CYAN, 1.0)] {
        let flat = art.map(|row| row.map(|p| if p == 0 { 0 } else { colour }));
        draw_art(c, &flat, x + side * split, y, r, 0.85);
    }
    draw_art(c, &art, x, y, r, 1.0);
}

fn draw_art(c: &mut Canvas, art: &Art, x: f32, y: f32, r: f32, alpha: f32) {
    let px = pixel_size(r / NOTE_R);
    let half = ART as f32 * px / 2.0;
    let (left, top) = (x - half, y - half);
    for (row, line) in art.iter().enumerate() {
        let mut col = 0;
        while col < ART {
            let end = line[col..]
                .iter()
                .position(|&p| p != line[col])
                .map_or(ART, |n| col + n);
            if line[col] != 0 {
                c.art_rect(
                    left + col as f32 * px,
                    top + row as f32 * px,
                    (end - col) as f32 * px,
                    px,
                    rgba(line[col], alpha),
                );
            }
            col = end;
        }
    }
}

/// Whether the cell centred `(dx, dy)` from the middle is at most `edge` away. Squares decide it
/// unless the cell is so near the edge that rounding could matter: a hypot per cell was most of
/// the time the main menu's discs took.
fn within(dx: f32, dy: f32, edge: f32) -> bool {
    if edge < 0.0 {
        return false;
    }
    let squared = dx * dx + dy * dy;
    let (least, most) = (edge * (1.0 - 1e-4), edge * (1.0 + 1e-4));
    if squared <= least * least {
        true
    } else if squared > most * most {
        false
    } else {
        dx.hypot(dy) <= edge
    }
}

/// Number of non-negative columns `0..extent` on row `dy` within `rad`, matching `within` /
/// `hypot` at the boundary.
#[inline]
fn ring_extent(rad: f32, dy: f32, n: i32) -> i32 {
    if rad <= 0.0 || rad.is_nan() || n <= 0 {
        return 0;
    }
    let diff = (rad as f64) * (rad as f64) - (dy as f64) * (dy as f64);
    let mut extent = if diff <= 0.0 {
        i32::from(within(0.5, dy, rad))
    } else {
        ((diff.sqrt() + 0.5).floor() as i32).clamp(0, n)
    };
    while extent < n && within(extent as f32 + 0.5, dy, rad) {
        extent += 1;
    }
    while extent > 0 && !within((extent - 1) as f32 + 0.5, dy, rad) {
        extent -= 1;
    }
    extent
}

/// A ring `width` thick inside radius `r` in pixels `px` across (as wide as `r`: a disc). `side`:
/// only the left (-1) or right (1) half; 0 the whole of it.
pub fn pixel_ring(
    c: &mut Canvas,
    [x, y]: [f32; 2],
    r: f32,
    width: f32,
    side: i32,
    px: f32,
    col: [f32; 4],
) {
    let (outer, inner) = (r / px, (r - width) / px);
    let n = outer.ceil() as i32;
    for row in -n..n {
        let dy = row as f32 + 0.5;
        let out = ring_extent(outer, dy, n);
        let inn = ring_extent(inner, dy, n);
        if out <= inn {
            continue;
        }
        let span = |c: &mut Canvas, from: i32, to: i32| {
            c.art_rect(
                x + from as f32 * px,
                y + row as f32 * px,
                (to - from) as f32 * px,
                px,
                col,
            );
        };
        if side == 0 && inn == 0 {
            span(c, -out, out);
        } else {
            if side <= 0 {
                span(c, -out, -inn);
            }
            if side >= 0 {
                span(c, inn, out);
            }
        }
    }
}

/// A hit's burst round `spot`, `k` (0 to 1) of the way: a pixel ring `r` across in `ring`'s
/// colour, and GREAT in gold at `text` (its top and size), both fading out.
fn burst_at(c: &mut Canvas, spot: [f32; 2], r: f32, ring: [f32; 4], text: (f32, f32), k: f32) {
    let a = 1.0 - k;
    let px = pixel_size(LANE_PIXEL);
    pixel_ring(c, spot, r, px * 2.0, 0, px, ring);
    c.text_centered(spot[0], text.0, text.1, rgba(GOLD, a), "GREAT");
}

/// An item's note on its own (the guide's pictures).
pub fn note(c: &mut Canvas, item: Item, x: f32, y: f32, r: f32) {
    draw_note(c, &item.art(), x, y, r, 1.0);
}

/// A small button in pixels like the notes, its right bottom corner at `right`, `bottom`:
/// where it is, and whether the pointer is on it.
fn pixel_button(
    c: &mut Canvas,
    right: f32,
    bottom: f32,
    face: &[&str; 12],
    colour: u32,
    hit: Hit,
) -> ([f32; 4], bool) {
    let px = pixel_size(crate::mobile::pick(1.5, 2.5));
    let (w, h) = (16.0 * px + 12.0, 12.0 * px + 10.0);
    let (x, y) = (right - w, bottom - h);
    let hover = c.hovered(x, y, w, h);
    let fill = if hover {
        tint(colour, 0xffffff, 0.15)
    } else {
        colour
    };
    c.round_rect(
        [x, y],
        [w, h],
        5.0,
        rgba(fill, 1.0),
        rgba(
            if hover {
                0xffffff
            } else {
                tint(colour, 0x000000, 0.3)
            },
            1.0,
        ),
        1.0,
    );
    let (left, top) = (x + 6.0, y + 5.0);
    for (row, line) in face.iter().enumerate() {
        for (col, b) in line.bytes().enumerate() {
            if b == b'#' {
                c.art_rect(
                    left + col as f32 * px,
                    top + row as f32 * px,
                    px,
                    px,
                    rgba(0xffffff, 1.0),
                );
            }
        }
    }
    c.hit(x, y, w, h, hit);
    ([x, y, w, h], hover)
}

/// The ways to our Discord server and to supporting the game, side by side in the corner:
/// how much width they take.
fn draw_corner_buttons(c: &mut Canvas, right: f32, bottom: f32) -> f32 {
    let gap = 4.0;
    let (discord, on_discord) = pixel_button(
        c,
        right,
        bottom,
        &DISCORD_FACE,
        DISCORD_BLURPLE,
        Hit::DiscordServer,
    );
    let (support, on_support) = pixel_button(
        c,
        discord[0] - gap,
        bottom,
        &HEART,
        SUPPORT_RED,
        Hit::Support,
    );
    let label = if on_discord {
        Some("Discord")
    } else if on_support {
        Some(tr!(
            "Support taiko.rs",
            "taiko.rs を支援",
            "Поддержать taiko.rs"
        ))
    } else {
        None
    };
    if let Some(label) = label {
        c.text_right(
            support[0] - 6.0,
            support[1] + (support[3] - 7.0) / 2.0,
            7.0,
            rgba(0xffffff, 1.0),
            label,
        );
    }
    right - support[0]
}

fn draw_footer(c: &mut Canvas, f: &Frame) {
    let phone = crate::mobile::active();
    let y0 = crate::mobile::pick(436.0, 424.0);
    let side = crate::mobile::pick(14.0, 0.0);
    let corner = draw_corner_buttons(c, c.width - side, crate::mobile::pick(y0 + 32.0, 480.0));
    let Some(song) = f.song else { return };
    let button_w = crate::mobile::pick(26.0, 50.0);
    let button_h = crate::mobile::pick(24.0, 50.0);
    let button_gap = crate::mobile::pick(4.0, 6.0);
    let song_w = crate::mobile::pick(240.0, 320.0);
    let box_h = crate::mobile::pick(38.0, 56.0);
    // The same size whatever plays: a long name is cut, and the buttons stay put.
    let w = song_w.min((c.width - corner - 64.0 - (button_w + button_gap) * 4.0).max(120.0));
    let song = Canvas::fit(8.0, w - 22.0, song);
    {
        use crate::style::{radius, tone};
        c.round_rect(
            [side, y0 - 6.0],
            [w, box_h],
            radius::PANEL,
            rgba(tone::PANEL, 0.88),
            rgba(tone::EDGE, 1.0),
            tone::LINE,
        );
    }
    c.text(
        side + 11.0,
        y0 + crate::mobile::pick(1.0, 3.0),
        7.0,
        rgba(0x9a9ab0, 1.0),
        tr!("NOW PLAYING", "再生中", "СЕЙЧАС ИГРАЕТ"),
    );
    c.text(
        side + 11.0,
        y0 + crate::mobile::pick(16.0, 24.0),
        8.0,
        rgba(0xffffff, 1.0),
        &song,
    );
    let controls = [Control::Prev, Control::Toggle, Control::Next, Control::Open];
    for (i, control) in controls.into_iter().enumerate() {
        let x = side + w + 6.0 + i as f32 * (button_w + button_gap);
        crate::player::button(
            c,
            [
                x,
                if phone { y0 - 3.0 } else { y0 + 1.0 },
                button_w,
                button_h,
            ],
            control,
            f.paused,
            control == Control::Open,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `pixel_ring` as it was drawn when every cell took a hypot to place it.
    fn pixel_ring_by_hypot(
        c: &mut Canvas,
        [x, y]: [f32; 2],
        r: f32,
        width: f32,
        side: i32,
        px: f32,
        col: [f32; 4],
    ) {
        let (outer, inner) = (r / px, (r - width) / px);
        let n = outer.ceil() as i32;
        for row in -n..n {
            let dy = row as f32 + 0.5;
            let mut start = None;
            for column in -n..=n {
                let dx = column as f32 + 0.5;
                let d = dx.hypot(dy);
                let on = column < n
                    && d <= outer
                    && d > inner
                    && (side == 0 || (side < 0) == (dx < 0.0));
                match (on, start) {
                    (true, None) => start = Some(column),
                    (false, Some(from)) => {
                        c.art_rect(
                            x + from as f32 * px,
                            y + row as f32 * px,
                            (column - from) as f32 * px,
                            px,
                            col,
                        );
                        start = None;
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn a_ring_is_drawn_where_the_hypot_of_each_cell_puts_it() {
        let bytes = |c: &Canvas| bytemuck::cast_slice::<_, u8>(&c.shapes).to_vec();
        let mut cells = 0;
        for px in [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0 / 3.0, 0.7] {
            for r in [
                1.0,
                5.0,
                17.0,
                31.0,
                34.0,
                42.0,
                44.0,
                44.0 * 1.45,
                49.9,
                63.0,
            ] {
                for width in [0.0, px, 2.0 * px, 4.0, 14.0, 28.0, r, r + 3.0] {
                    for side in [-1, 0, 1] {
                        let (mut fast, mut slow) = (Canvas::default(), Canvas::default());
                        pixel_ring(&mut fast, [10.0, 20.0], r, width, side, px, [1.0; 4]);
                        pixel_ring_by_hypot(&mut slow, [10.0, 20.0], r, width, side, px, [1.0; 4]);
                        assert_eq!(bytes(&fast), bytes(&slow), "r {r} width {width} px {px}");
                        cells += fast.shapes.len();
                    }
                }
            }
        }
        assert!(cells > 10_000, "the rings were not empty");
    }

    #[test]
    fn pixel_ring_row_spans_match_cell_scan_on_edge_cases() {
        let bytes = |c: &Canvas| bytemuck::cast_slice::<_, u8>(&c.shapes).to_vec();
        let exact_cap = 0.5f32.hypot(4.5);
        for px in [0.25, 0.5, 1.0, 4.0 / 3.0] {
            for r in [
                -2.0,
                0.0,
                0.3 * px,
                0.5 * px,
                0.5f32.hypot(0.5) * px,
                exact_cap * px,
                3.5f32.hypot(4.5) * px,
                (17.5f32.hypot(12.5) - 1e-6) * px,
                (17.5f32.hypot(12.5) + 1e-6) * px,
            ] {
                for width in [-1.0, 0.0, px, r, r + px] {
                    for side in [-1, 0, 1, 2] {
                        let (mut fast, mut slow) = (Canvas::default(), Canvas::default());
                        pixel_ring(&mut fast, [12.3, 45.6], r, width, side, px, [1.0; 4]);
                        pixel_ring_by_hypot(&mut slow, [12.3, 45.6], r, width, side, px, [1.0; 4]);
                        assert_eq!(
                            bytes(&fast),
                            bytes(&slow),
                            "r {r} width {width} side {side} px {px}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_short_way_round_and_back_to_the_same_note() {
        let mut m = Menu::new();
        m.pick(ITEMS.len() - 1);
        assert_eq!(m.selected, -1, "Exit is one step back from Play");
        assert_eq!(m.current(), Item::Exit);
        m.step(2);
        assert_eq!(m.current(), Item::Journey);
        m.pick(1);
        assert_eq!(m.selected, 1, "already there");
    }

    #[test]
    fn the_editor_opens_after_the_hit_like_the_rest() {
        let mut m = Menu::new();
        m.pick(2);
        assert_eq!(m.hit(), Item::Editor);
        assert!(m.is_leaving());
        assert_eq!(m.ready(), Some(Item::Editor));
        assert_eq!(m.ready(), None);
        m.pick(0);
        assert_eq!(m.hit(), Item::Play);
        assert_eq!(m.ready(), Some(Item::Play));
        assert_eq!(m.ready(), None);
    }

    #[test]
    fn a_press_goes_down_at_once_jumps_past_its_rest_and_settles() {
        assert_eq!(press_depth(0.0), 0.0);
        assert!(press_depth(PRESS_DOWN_MS / 2.0) > 0.7);
        assert!((press_depth(PRESS_DOWN_MS) - 1.0).abs() < 0.001);
        let back = (PRESS_DOWN_MS as i32..SPIN_MS as i32).map(|ms| press_depth(ms as f32));
        let lowest = back.fold(1.0f32, f32::min);
        assert!((-0.3..-0.1).contains(&lowest), "{lowest}");
        assert_eq!(press_depth(SPIN_MS), 0.0);
    }

    #[test]
    fn the_screen_glitches_only_while_a_note_turns() {
        let mut m = Menu::new();
        assert_eq!(frame(&mut m, 16.0).glitch, None);
        m.pick(5);
        m.hit();
        let during = frame(&mut m, SPIN_MS / 2.0).glitch;
        if render::animations() {
            assert!(during.is_some_and(|[strength, _]| strength > 0.0 && strength < 1.0));
        }
        assert_eq!(frame(&mut m, SPIN_MS).glitch, None);
    }

    #[test]
    fn with_the_setting_off_notes_still_turn_but_nothing_glitches() {
        let mut m = Menu::new();
        m.glitch = false;
        m.pick(5);
        m.hit();
        m.clock += SPIN_MS / 2.0;
        if render::animations() {
            assert_eq!(m.spinning(5), Some(0.5));
        }
        assert_eq!(frame(&mut m, 16.0).glitch, None);
    }

    #[test]
    fn exit_turns_without_glitching_the_screen() {
        let mut m = Menu::new();
        m.pick(ITEMS.iter().position(|i| *i == Item::Exit).unwrap());
        m.hit();
        assert_eq!(frame(&mut m, SPIN_MS / 2.0).glitch, None);
    }

    #[test]
    fn a_note_turned_all_the_way_round_is_itself_and_half_way_is_upside_down() {
        let art = Item::Play.art();
        assert_eq!(turned(&art, 0.0), art);
        assert_eq!(turned(&art, std::f32::consts::TAU), art);
        let upside_down = turned(&art, std::f32::consts::PI);
        for (y, row) in art.iter().enumerate() {
            for (x, p) in row.iter().enumerate() {
                assert_eq!(upside_down[ART - 1 - y][ART - 1 - x], *p);
            }
        }
    }

    #[test]
    fn only_the_note_hit_turns_and_then_it_stops() {
        let mut m = Menu::new();
        m.pick(2);
        assert_eq!(m.spinning(2), None);
        m.hit();
        m.clock += SPIN_MS / 2.0;
        if render::animations() {
            assert_eq!(m.spinning(2), Some(0.5));
        }
        assert_eq!(m.spinning(1), None);
        m.clock += SPIN_MS;
        assert_eq!(m.spinning(2), None);
    }

    #[test]
    fn the_glitch_tears_rows_only_sideways_and_stops_with_the_turn() {
        let art = Item::Play.art();
        assert_eq!(torn(&art, 3, 0), art);
        let glitched = torn(&art, 3, TEAR_MAX);
        assert_ne!(glitched, art);
        for (row, was) in glitched.iter().zip(&art) {
            let (mut a, mut b) = (*row, *was);
            a.sort_unstable();
            b.sort_unstable();
            assert_eq!(a, b);
        }
    }

    #[test]
    fn the_editor_sits_after_play_with_no_new_sticker_or_glow_for_now() {
        assert_eq!(ITEMS[1], Item::Journey);
        assert_eq!(ITEMS[2], Item::Editor);
        // 2026-12-31 00:00 UTC, should they come back.
        assert_eq!(NEW_UNTIL, 1_798_675_200);
        assert!(!editor_is_new(crate::setstatus::now()), "switched off");
        assert!(!editor_is_new(NEW_UNTIL - 1));
        assert!(!editor_is_new(NEW_UNTIL));
        let m = Menu::new();
        assert!(!m.fresh, "the menu shows neither");
    }

    #[test]
    fn the_new_sticker_is_drawn_over_the_kiai_frame() {
        let mut m = Menu::new();
        m.fresh = true;
        m.kiai = 1.0;
        let c = frame(&mut m, 16.0);
        let chip_half = [(Canvas::text_width(11.0, "NEW!") + 14.0) / 2.0, 10.0];
        let chip = c.shapes.iter().rposition(|s| s.half == chip_half).unwrap();
        let kiai = c
            .shapes
            .iter()
            .rposition(|s| (s.half[1] - lane_h() / 2.0).abs() < 1e-3 && s.half[0] > 300.0)
            .unwrap();
        assert!(chip > kiai, "the sticker comes after the kiai's frame");
        assert!(m.chip.is_none(), "drawn once a frame");
        m.fresh = false;
        let c = frame(&mut m, 16.0);
        assert!(!c.shapes.iter().any(|s| s.half == chip_half));
    }

    #[test]
    fn the_rainbow_goes_round_and_stays_in_range() {
        assert_eq!(rainbow(0.0), 0xff0000);
        assert_eq!(rainbow(1.0 / 3.0), 0x00ff00);
        assert_eq!(rainbow(2.0 / 3.0), 0x0000ff);
        assert_eq!(rainbow(1.25), rainbow(0.25));
        assert_eq!(rainbow(-0.75), rainbow(0.25));
    }

    #[test]
    fn a_kiai_opens_with_sparks_and_each_beat_throws_more_but_leaves_the_drum_alone() {
        let mut m = Menu::new();
        m.clock = 1000.0;
        m.feel_kiai(false, Some((0.0, 500.0)), 16.0);
        assert_eq!((m.kiai, m.sparks.len()), (0.0, 0), "nothing before it");
        m.feel_kiai(true, Some((1010.0, 500.0)), 16.0);
        assert_eq!(m.kiai_at, 1000.0);
        assert_eq!(m.sparks.len(), SPARKS_OPENING + SPARKS_A_BEAT);
        m.clock = 1100.0;
        m.feel_kiai(true, Some((1100.0, 500.0)), 16.0);
        assert_eq!(m.beat_at, 1000.0, "the same beat");
        m.clock = 1500.0;
        m.feel_kiai(true, Some((1500.0, 500.0)), 16.0);
        assert_eq!(m.beat_at, 1500.0);
        // The drum plays only the song's notes and the player's hits.
        assert_eq!((m.rim.0, m.face.0), (f32::MIN, f32::MIN));
        m.step(1);
        assert_eq!(m.rim.0, f32::MIN, "choosing isn't a hit");
        m.drum(true, -1);
        assert_eq!(m.rim, (1500.0, -1));
        m.drum(false, 1);
        assert_eq!(m.face, (1500.0, 1), "a don: the right half of the face");
    }

    #[test]
    fn sparks_stop_at_their_limit_and_die_out_after_a_kiai() {
        let mut m = Menu::new();
        for beat in 0..40 {
            m.clock += 10.0;
            m.feel_kiai(true, Some((beat as f64 * 500.0, 500.0)), 10.0);
            assert!(m.sparks.len() <= SPARKS);
        }
        m.clock += SPARK_MS;
        m.feel_kiai(false, Some((99_000.0, 500.0)), 16.0);
        assert!(m.sparks.is_empty());
        let beat_at = m.beat_at;
        m.clock += 500.0;
        m.feel_kiai(false, Some((99_500.0, 500.0)), 16.0);
        assert_eq!(m.beat_at, beat_at, "the drum rests outside a kiai");
    }

    #[test]
    fn icons_are_16_pixels_square_and_notes_stay_inside_their_art() {
        for item in ITEMS {
            assert!(item.icon().iter().all(|row| row.len() == 16), "{item:?}");
            assert!(
                item.art().iter().any(|row| row.iter().any(|&p| p != 0)),
                "{item:?}"
            );
        }
        assert_eq!(tint(0x204060, 0xffffff, 0.0), 0x204060);
        assert_eq!(tint(0x204060, 0x000000, 1.0), 0x000000);
    }

    /// A frame of the menu on a 16:9 screen, `ms` after the last.
    fn frame(m: &mut Menu, ms: f32) -> Canvas {
        frame_with(m, ms, false, false)
    }

    /// The same, the music in a kiai (`kiai`) or not, and the camera on its way to or from song
    /// select (`shifting`) or not.
    fn frame_with(m: &mut Menu, ms: f32, kiai: bool, shifting: bool) -> Canvas {
        let mut c = Canvas {
            width: 853.3,
            dt_ms: ms,
            ..Default::default()
        };
        let f = Frame {
            beat: None,
            kiai,
            ghosts: None,
            lane_dim: 0.0,
            song: None,
            maps: 0,
            paused: false,
            glitch: m.glitch,
            shifting,
            away: None,
        };
        m.draw(&mut c, &f, &mut crate::eggs::MenuEggs::new(1));
        c
    }

    #[test]
    fn the_kiai_s_light_from_the_screen_s_edges_stays_off_while_the_camera_moves() {
        crate::render::set_frame_theme(Some(crate::render::Theme {
            animations: true,
            ..crate::render::Theme::default()
        }));
        // A gold band the screen's height at its left or right edge.
        let edge_light = |c: &Canvas| {
            c.shapes.iter().any(|s| {
                let [r, g, b, a] = s.fill;
                (s.half[1] * 2.0 - crate::render::VIRTUAL_HEIGHT).abs() < 1e-3
                    && a > 0.0
                    && r > 0.0
                    && g / r > 0.7
                    && b / r < 0.5
            })
        };
        let kicked = || {
            let mut m = Menu::new();
            m.kiai = 1.0;
            m.beat_at = m.clock;
            m
        };
        assert!(
            edge_light(&frame_with(&mut kicked(), 0.0, true, false)),
            "on the menu"
        );
        assert!(
            !edge_light(&frame_with(&mut kicked(), 0.0, true, true)),
            "carried off with the camera it would slide in over song select"
        );
    }

    #[test]
    fn while_the_camera_carries_the_lane_off_no_kiai_frame_cuts_across_it() {
        // A gold box the panel's height and about the screen's width: the kiai's frame, or the
        // opening's flash over it.
        let gold_box = |c: &Canvas| {
            c.shapes.iter().any(|s| {
                let [r, g, b, _] = s.border;
                (s.half[1] - lane_h() / 2.0).abs() < 1e-3
                    && s.half[0] > 300.0
                    && r > 0.0
                    && g / r > 0.7
                    && b / r < 0.5
            })
        };
        // Without animations the menu doesn't join in a kiai at all: this thread draws with them.
        crate::render::set_frame_theme(Some(crate::render::Theme {
            animations: true,
            ..crate::render::Theme::default()
        }));
        let mut m = Menu::new();
        m.kiai = 1.0;
        assert!(
            gold_box(&frame_with(&mut m, 16.0, true, false)),
            "the menu's own panel lit"
        );
        // The lane runs on past the screen as the camera moves: a frame the screen's width would
        // end in the middle of it once the camera has gone on a little. The kiai has only just
        // opened, too: no flash over where the panel was either.
        m.kiai_at = m.clock;
        let c = frame_with(&mut m, 16.0, true, true);
        assert!(!gold_box(&c), "no frame, no flash over where the panel was");
        let (edge, fill) = m.kiai_glow();
        assert!(edge > 0.4 && fill > 0.03, "the lane takes the gold instead");
        m.kiai = 0.0;
        m.beat_at = f32::MIN;
        assert_eq!(m.kiai_glow(), (0.0, 0.0));
        crate::render::set_frame_theme(None);
    }

    /// Where each note's hit area is.
    fn note_spots(c: &Canvas) -> Vec<[f32; 4]> {
        (0..ITEMS.len())
            .map(|i| {
                c.hits
                    .iter()
                    .find(|h| h.hit == Hit::MenuItem(i))
                    .unwrap()
                    .rect
            })
            .collect()
    }

    #[test]
    fn the_notes_stay_put_and_the_selector_moves_to_them() {
        let mut m = Menu::new();
        let first = note_spots(&frame(&mut m, 16.0));
        // Side by side and inside the screen, in order.
        assert!(
            first
                .windows(2)
                .all(|w| w[0][0] + w[0][2] <= w[1][0] + 0.01)
        );
        assert!(first[0][0] > drum_w() && first[6][0] + first[6][2] <= 853.3 - panel_x());
        m.step(3);
        let c = frame(&mut m, 16.0);
        assert_eq!(note_spots(&c), first, "choosing doesn't move the notes");
        // On its way (or there already, with animations off: other tests switch them).
        assert!(
            m.shown > 0.0 && m.shown <= 3.0,
            "the selector goes toward it: {}",
            m.shown
        );
        for _ in 0..60 {
            frame(&mut m, 16.0);
        }
        assert_eq!(m.shown, 3.0);
        let [x, _, w, _] = first[3];
        assert!(
            (m.spot[0] - (x + w / 2.0)).abs() < 0.01,
            "sparks and bursts come from it"
        );
        // Round past the end: it goes back along, the notes still where they were.
        m.step(ITEMS.len() as i32 - 3);
        assert_eq!(m.index(), 0);
        assert_eq!(note_spots(&frame(&mut m, 16.0)), first);
    }

    #[test]
    fn the_drum_plays_the_songs_notes_as_they_reach_it() {
        use crate::menu_notes::{Ghost, View};
        let notes = [
            Ghost {
                time: 1000.0,
                kat: false,
                big: false,
            },
            Ghost {
                time: 1100.0,
                kat: true,
                big: false,
            },
            Ghost {
                time: 1200.0,
                kat: true,
                big: false,
            },
        ];
        let mut m = Menu::new();
        let at = |m: &mut Menu, time: f64| {
            m.clock += 50.0;
            let mut c = Canvas {
                width: 853.3,
                ..Default::default()
            };
            m.play_song(&mut c, Some(&View::of(&notes, time)), None);
            c
        };
        let c = at(&mut m, 900.0);
        assert!(c.shapes.len() > 3, "the notes coming are drawn");
        assert_eq!(
            (m.face.0, m.rim.0),
            (f32::MIN, f32::MIN),
            "nothing has got there yet"
        );
        at(&mut m, 1050.0);
        assert_eq!(m.face.0, m.clock, "the don: the face");
        assert_eq!(m.rim.0, f32::MIN);
        assert!(m.face.1.abs() == 1, "one half of the face, not all of it");
        at(&mut m, 1150.0);
        let first = m.rim;
        assert_eq!(first.0, m.clock, "the kat: a rim");
        assert_eq!(
            first.1, -m.face.1,
            "hands in turn: the other side from the don"
        );
        at(&mut m, 1250.0);
        assert_eq!(m.rim.0, m.clock);
        assert_eq!(m.rim.1, -first.1, "the next kat, the other rim");
        // A jump back (a seek, or the next song) hits nothing on the way.
        let rim = m.rim;
        at(&mut m, 0.0);
        at(&mut m, 1150.0);
        assert_eq!(m.rim, rim);
        // Without the notes (turned off), it rests.
        let mut c = Canvas {
            width: 853.3,
            ..Default::default()
        };
        m.play_song(&mut c, None, None);
        assert!(c.shapes.is_empty() && m.song_at.is_none());
    }

    #[test]
    fn the_menu_fades_in_and_leaves_at_once() {
        let mut m = Menu::new();
        assert_eq!(m.opacity(), 0.0, "it fades in");
        m.clock = FADE_MS / 2.0;
        assert!(m.opacity() > 0.0 && m.opacity() < 1.0);
        m.clock = FADE_MS;
        assert_eq!(m.opacity(), 1.0);
        // Opening something goes straight there, with no fade out first.
        m.pick(4);
        m.hit();
        assert_eq!(m.opacity(), 1.0);
        assert_eq!(m.ready(), Some(Item::Download));
        assert!(!m.is_leaving());
        // Back from there, it fades in again.
        assert_eq!(m.opacity(), 0.0);
        m.clock += FADE_MS;
        assert_eq!(m.opacity(), 1.0);
    }

    #[test]
    fn the_corner_faces_are_16_by_12() {
        assert!(DISCORD_FACE.iter().all(|row| row.len() == 16));
        assert!(HEART.iter().all(|row| row.len() == 16));
        assert!(DISCORD_INVITE.starts_with("https://discord.gg/"));
    }
}
