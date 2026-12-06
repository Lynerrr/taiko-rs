//! wgpu renderer. Everything on screen is an instanced, analytically anti-aliased rounded box
//! (circles and capsules are rounded boxes too), so a frame is a single draw call and notes are
//! sub-pixel accurate at any resolution or scroll speed.

use std::sync::Arc;

use winit::window::Window;

use crate::font;

/// Virtual canvas height. Width follows the window aspect ratio.
pub const VIRTUAL_HEIGHT: f32 = 480.0;

/// How tall the interface's own space is on a desktop at `ui_scale` 1 (`Canvas::begin_space`):
/// a unit is a pixel at 720p, 1.5 at 1080p and 2 at 1440p, where the screen's 480 units are
/// 1.5, 2.25 and 3.
pub const UI_SPACE_HEIGHT: f32 = 720.0;

/// How tall the interface's space is at `ui_scale` (bigger `ui_scale`, fewer units, all bigger).
pub fn ui_space_height(ui_scale: f32) -> f32 {
    let scale = if ui_scale.is_finite() {
        ui_scale.clamp(0.5, 2.0)
    } else {
        1.0
    };
    UI_SPACE_HEIGHT / scale
}

/// A screen drawn in a space of its own, `Canvas::begin_space` to `Canvas::end_space`: how its
/// units map onto the screen's, and what the canvas had before it.
#[must_use = "end_space puts the canvas back"]
pub struct Space {
    /// Screen units per unit of the space (480 / its height).
    scale: f32,
    /// How far in from the screen's left edge it starts (its units): a space narrower than the
    /// screen sits in its middle.
    left: f32,
    start: usize,
    hits: usize,
    regions: usize,
    width: f32,
    height: f32,
    left_before: f32,
    mouse: (f32, f32),
    grid: f32,
    art_grid: f32,
    art_origin: [f32; 2],
    font_scale: f32,
    text: TextSizes,
    disc: Option<[f32; 4]>,
}

impl Space {
    /// Screen units per unit of the space.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// A point of the space on the screen (virtual units, 480 tall): for what other screens
    /// take from this one, as the place a note flies to.
    pub fn to_screen(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [(x + self.left) * self.scale, y * self.scale]
    }

    /// A rect `[x, y, w, h]` of the space on the screen.
    pub fn rect_to_screen(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let [x, y] = self.to_screen([x, y]);
        [x, y, w * self.scale, h * self.scale]
    }

    /// A point of the screen in the space.
    pub fn to_space(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [x / self.scale - self.left, y / self.scale]
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Shape {
    pub center: [f32; 2],
    pub half: [f32; 2],
    pub fill: [f32; 4],
    pub border: [f32; 4],
    /// x: corner radius, y: border width, z: glow/softness width. w says what the shape is: a half
    /// clip (0 none, 1 left, 2 right) or a plain shape's kind (`SHADE_ACROSS`, `SHADE_EASED`,
    /// `GROUND_SHADE`); a skin image (`SPRITE_BASE` + `Sprite`, tinted by `fill`); a character of
    /// the font (`GLYPH_BASE` + `font::index`, in `fill`, sampled from the font atlas) or of the
    /// system font (`system_font::BASE` + its slot); a profile picture (-1 - its `avatars` slot,
    /// rounded by x, faded by fill's alpha); a map picture (-`PICTURE_BASE` - slot) or a card
    /// picture (-`CARD_BASE` - slot).
    pub params: [f32; 4],
    /// Rotation (radians, clockwise on screen) about the centre; 0 for nearly everything.
    pub angle: f32,
}

/// Text: one quad per character, its pixels read from the font image in the shader.
const GLYPH_BASE: f32 = 100.0;

/// Skin images, packed into one texture so they draw in the same instanced call as the shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sprite {
    HitCircle,
    HitCircleOverlay,
    BigCircle,
    BigCircleOverlay,
    /// A drumroll's body, stretched along it.
    RollMiddle,
    /// A drumroll's end cap, just past its end.
    RollEnd,
    /// A spinner on its way in.
    SpinnerWarning,
    /// A spinner being hit, over the drum.
    SpinnerCircle,
    /// A ring closing in on the spinner circle until time runs out.
    SpinnerApproach,
    /// A drumroll's tick.
    RollTick,
    /// The lane, and its glow in kiai time.
    LaneBar,
    LaneKiai,
    Barline,
    /// The hit target: the ring notes are hit in, and the big one around it.
    HitTarget,
    HitTargetBig,
    /// The panel the drum sits in, and the drum's halves lit when hit: as the skin has them (the
    /// inner one's left, the outer one's right), and their mirror images.
    DrumPanel,
    DrumInner,
    DrumInnerFlipped,
    DrumOuter,
    DrumOuterFlipped,
    /// GREAT / OK / MISS.
    JudgeGreat,
    JudgeOk,
    JudgeMiss,
    /// The score font's digits, % and decimal point (score and accuracy).
    Score0,
    Score1,
    Score2,
    Score3,
    Score4,
    Score5,
    Score6,
    Score7,
    Score8,
    Score9,
    ScorePercent,
    ScoreDot,
    /// The combo font's digits (the combo on the drum).
    Combo0,
    Combo1,
    Combo2,
    Combo3,
    Combo4,
    Combo5,
    Combo6,
    Combo7,
    Combo8,
    Combo9,
    /// The health bar: behind, and the fill.
    HealthBg,
    HealthFill,
    /// Overtime's scare from a skin: a picture, or the frames of an animation (`OVERTIME_FRAMES`
    /// at most, from `overtime-N.png` or `overtime.gif`).
    Overtime0,
    Overtime1,
    Overtime2,
    Overtime3,
    Overtime4,
    Overtime5,
    Overtime6,
    Overtime7,
}

/// How many `Sprite`s there are (the shader's `sprites` array is this long too).
pub const SPRITES: usize = 55;

/// How many frames of a skin's Overtime animation are kept.
pub const OVERTIME_FRAMES: usize = 8;

impl Sprite {
    /// Every sprite, in order.
    pub const ALL: [Sprite; SPRITES] = [
        Sprite::HitCircle,
        Sprite::HitCircleOverlay,
        Sprite::BigCircle,
        Sprite::BigCircleOverlay,
        Sprite::RollMiddle,
        Sprite::RollEnd,
        Sprite::SpinnerWarning,
        Sprite::SpinnerCircle,
        Sprite::SpinnerApproach,
        Sprite::RollTick,
        Sprite::LaneBar,
        Sprite::LaneKiai,
        Sprite::Barline,
        Sprite::HitTarget,
        Sprite::HitTargetBig,
        Sprite::DrumPanel,
        Sprite::DrumInner,
        Sprite::DrumInnerFlipped,
        Sprite::DrumOuter,
        Sprite::DrumOuterFlipped,
        Sprite::JudgeGreat,
        Sprite::JudgeOk,
        Sprite::JudgeMiss,
        Sprite::Score0,
        Sprite::Score1,
        Sprite::Score2,
        Sprite::Score3,
        Sprite::Score4,
        Sprite::Score5,
        Sprite::Score6,
        Sprite::Score7,
        Sprite::Score8,
        Sprite::Score9,
        Sprite::ScorePercent,
        Sprite::ScoreDot,
        Sprite::Combo0,
        Sprite::Combo1,
        Sprite::Combo2,
        Sprite::Combo3,
        Sprite::Combo4,
        Sprite::Combo5,
        Sprite::Combo6,
        Sprite::Combo7,
        Sprite::Combo8,
        Sprite::Combo9,
        Sprite::HealthBg,
        Sprite::HealthFill,
        Sprite::Overtime0,
        Sprite::Overtime1,
        Sprite::Overtime2,
        Sprite::Overtime3,
        Sprite::Overtime4,
        Sprite::Overtime5,
        Sprite::Overtime6,
        Sprite::Overtime7,
    ];

    /// The score font's glyph for `ch` (digits, '%' and '.').
    pub fn score_glyph(ch: char) -> Option<Sprite> {
        match ch {
            '0'..='9' => Some(Sprite::ALL[Sprite::Score0 as usize + ch as usize - '0' as usize]),
            '%' => Some(Sprite::ScorePercent),
            '.' => Some(Sprite::ScoreDot),
            _ => None,
        }
    }

    /// The combo font's glyph for `ch` (digits).
    pub fn combo_glyph(ch: char) -> Option<Sprite> {
        ch.to_digit(10)
            .map(|d| Sprite::ALL[Sprite::Combo0 as usize + d as usize])
    }
}
pub(crate) const SPRITE_BASE: f32 = 10.0;

/// A plain shape's kind (`params[3]`) for `Canvas::shade_across`: its fill sweeps from `fill`
/// to `border` across it.
pub const SHADE_ACROSS: f32 = 3.0;
/// A plain shape's kind for `Canvas::shade_eased`: as `SHADE_ACROSS`, eased in and out (no edge
/// shows where it starts or ends against something of its colour).
pub const SHADE_EASED: f32 = 4.0;
/// A plain shape's kind for `Canvas::ground_shade`: `fill` over it all, darker towards its
/// edges up to `border`'s alpha.
/// (Not 5: #643's frosted routes had that, and a test keeps it unused.)
pub const GROUND_SHADE: f32 = 7.0;

/// What a shape needs, besides its position, to come out mirrored left to right: half circles
/// swap sides, and a drumroll's end cap turns around (the other sprites are round).
fn flip_x(sh: &mut Shape) {
    let sprite = |s: Sprite| SPRITE_BASE + s as usize as f32;
    // The drum's halves have their mirror images in the atlas.
    let pairs = [
        (Sprite::DrumInner, Sprite::DrumInnerFlipped),
        (Sprite::DrumOuter, Sprite::DrumOuterFlipped),
    ];
    // Turned the other way in the mirror (the pieces of a bent lane: left as they were, its
    // bends came out turned against the lane and cut into it).
    sh.angle = -sh.angle;
    if sh.params[3] == SHADE_ACROSS || sh.params[3] == SHADE_EASED {
        std::mem::swap(&mut sh.fill, &mut sh.border);
    } else if (0.5..2.5).contains(&sh.params[3]) {
        sh.params[3] = 3.0 - sh.params[3];
    } else if sh.params[3] == sprite(Sprite::RollEnd) {
        sh.angle += std::f32::consts::PI;
    } else if let Some(&(a, b)) = pairs
        .iter()
        .find(|&&(a, b)| sh.params[3] == sprite(a) || sh.params[3] == sprite(b))
    {
        sh.params[3] = if sh.params[3] == sprite(a) {
            sprite(b)
        } else {
            sprite(a)
        };
    }
}

/// How far past its box a shape's quad reaches, in pixels, apart from a glow. Coverage and the
/// images' `inside` test are zero from half a pixel out, so the pixels beyond would only run the
/// shader to be discarded. Moving the quad's corners changes how the GPU rounds the interpolated
/// shape coordinates: against a 1.5 px margin some edge pixels come out one or two levels (of 255)
/// apart (`frames_gpu`, RX 6650 XT), which is accepted for the fill it saves on weak GPUs.
const QUAD_EDGE_PAD: f32 = 0.5;
/// The same for a map's, card's or profile picture: one without rounded corners draws its
/// clamped edge into the margin, so it keeps the pixel and a half it always had.
const QUAD_PICTURE_PAD: f32 = 1.5;

/// How many vertices a shape's strip has: its quad's four, then four more that only circles use
/// (an octagon, `is_circle` in the shader).
const SHAPE_VERTICES: u32 = 8;
/// How far an octagon's corners are from its centre, over the radius of the circle it holds:
/// a little past 1 / cos(22.5 degrees), so its sides clear the circle with room for rounding.
const OCTAGON_REACH: f32 = 1.085;

/// Whether the vertex shader gives `params`' shape an octagon rather than a quad: a plain shape
/// (a skin image's or text's quad is its picture) whose corners are rounded all the way.
pub fn is_circle(half: [f32; 2], params: [f32; 4]) -> bool {
    (-0.5..=9.5).contains(&params[3])
        && (half[0] - half[1]).abs() < 0.001
        && params[0] >= half[0].min(half[1]) - 0.001
}

/// A shape's quad's margin in pixels at `ppu` pixels per unit (the vertex shader's `pad`).
pub fn quad_pad_px(params: [f32; 4], ppu: f32) -> f32 {
    let plain = (-0.5..=9.5).contains(&params[3]);
    let base = if params[3] >= -0.5 {
        QUAD_EDGE_PAD
    } else {
        QUAD_PICTURE_PAD
    };
    base + if plain { params[2].max(0.0) * ppu } else { 0.0 }
}

/// The pixels a shape's quad covers on a target `target_h` pixels tall, padding for anti-aliasing and
/// glow included; 0 for a shape the vertex shader discards.
pub fn shape_pixels(sh: &Shape, target_h: u32) -> f32 {
    if sh.fill[3] <= 0.0 && sh.border[3] <= 0.0 {
        return 0.0;
    }
    let ppu = target_h as f32 / VIRTUAL_HEIGHT;
    let pad = quad_pad_px(sh.params, ppu);
    let side = |half: f32| (half * ppu + pad) * 2.0;
    if is_circle(sh.half, sh.params) {
        // An octagon of corner radius `reach`: eight triangles of a corner's height over two.
        let reach = (sh.half[0] * ppu + pad) * OCTAGON_REACH;
        return 8.0 * 0.5 * reach * reach * std::f32::consts::FRAC_1_SQRT_2;
    }
    side(sh.half[0]) * side(sh.half[1])
}

/// `shapes` as the GPU gets them, into `out`: skin images cut down (`trim_sprites`), and
/// `hide` (a ground the background draws itself, `foldable_ground`) left out. False (and `out`
/// meaningless) when they go as they are.
fn drawn_shapes(
    shapes: &[Shape],
    trims: &PerSprite<[f32; 4]>,
    hide: Option<usize>,
    out: &mut Vec<Shape>,
) -> bool {
    let mut changed = trim_sprites(shapes, trims, out);
    if let Some(i) = hide.filter(|&i| i < shapes.len()) {
        if !changed {
            out.clear();
            out.extend_from_slice(shapes);
            changed = true;
        }
        // Clear both ways: the vertex shader draws no pixels for it.
        out[i].fill[3] = 0.0;
        out[i].border[3] = 0.0;
    }
    changed
}

/// The frame's ground (`Canvas::ground_shade`, song select's) for the background to draw itself
/// in the same pass, sparing a screen of pixels: its index in `shapes`. Only where that looks
/// the same as its shape laid over the background: the bottom background layer (`bottom`: its
/// opacity this frame, None without one) is opaque, so darkening each layer is darkening what
/// they make together; the ground is the first thing seen over them and drawn plainly, not in a
/// `cut` range (scissored or blurred), not the opaque rect; and nothing comes `between` (the
/// music player's disc, a glitch).
pub(crate) fn foldable_ground(
    shapes: &[Shape],
    bottom: Option<f32>,
    cut: &[std::ops::Range<usize>],
    opaque: Option<usize>,
    between: bool,
) -> Option<usize> {
    if between || bottom.is_none_or(|a| a < 1.0) {
        return None;
    }
    let i = shapes
        .iter()
        .position(|sh| sh.fill[3] > 0.0 || sh.border[3] > 0.0)?;
    let sh = &shapes[i];
    (sh.params[3] == GROUND_SHADE
        && sh.angle == 0.0
        && opaque != Some(i)
        && !cut.iter().any(|r| r.contains(&i)))
    .then_some(i)
}

/// `shapes` with each skin image's quad cut down to the part of its image the atlas kept
/// (`Atlas::trims`), into `out`: the clear margins round it, which every pixel of went through
/// the shader for nothing, are no longer drawn (a skin's `scorebar-bg` is often a whole screen of
/// clear with the bar in a corner). What's drawn is the same, pixel for pixel. False (and `out`
/// untouched) when the skin's images have no margins to cut.
pub(crate) fn trim_sprites(
    shapes: &[Shape],
    trims: &PerSprite<[f32; 4]>,
    out: &mut Vec<Shape>,
) -> bool {
    if trims.iter().all(|t| *t == [0.0; 4]) {
        return false;
    }
    out.clear();
    out.extend(shapes.iter().map(|&sh| trim_sprite(sh, trims)));
    true
}

fn trim_sprite(mut sh: Shape, trims: &PerSprite<[f32; 4]>) -> Shape {
    // The shader's sprites: `SPRITE_BASE` + index, read as the nearest whole index.
    let k = sh.params[3] - SPRITE_BASE;
    if !(-0.5..SPRITES as f32 - 0.5).contains(&k) {
        return sh;
    }
    let [l, t, r, b] = trims[k.round() as usize];
    if [l, t, r, b] == [0.0; 4] {
        return sh;
    }
    // In the shape's own frame (turned by its angle, mirrored by a negative half), the part
    // kept sits `l` of the width in from the left and `t` of the height down from the top.
    let (dx, dy) = ((l - r) * sh.half[0], (t - b) * sh.half[1]);
    let (sin, cos) = sh.angle.sin_cos();
    sh.center = [
        sh.center[0] + dx * cos - dy * sin,
        sh.center[1] + dx * sin + dy * cos,
    ];
    sh.half = [sh.half[0] * (1.0 - l - r), sh.half[1] * (1.0 - t - b)];
    sh
}

/// What a skin says about laying its images out, besides their sizes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkinLayout {
    /// How far (SD px) each digit of the score and combo fonts overlaps the one before.
    pub score_overlap: f32,
    pub combo_overlap: f32,
    /// The drum skin is older than version 2.1: its halves are smaller and sit elsewhere.
    pub legacy_drum: bool,
    /// Overtime's own scare: how many frames it has (0: none, the built-in bear) and how long
    /// each shows (ms).
    pub overtime_frames: usize,
    pub overtime_frame_ms: f32,
}

/// A glyph of a skin font and its size (relative, like `Canvas::sprites`).
type Glyph = (Sprite, [f32; 2]);

/// A skin's number fonts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    /// Score and accuracy (digits, % and .).
    Score,
    /// The combo (digits).
    Combo,
}

/// Something for each `Sprite` (indexed by `sprite as usize`), defaulting to `T`'s default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PerSprite<T>(pub [T; SPRITES]);

impl<T: Default + Copy> Default for PerSprite<T> {
    fn default() -> Self {
        PerSprite([T::default(); SPRITES])
    }
}

impl<T> std::ops::Deref for PerSprite<T> {
    type Target = [T; SPRITES];
    fn deref(&self) -> &[T; SPRITES] {
        &self.0
    }
}

impl<T> std::ops::DerefMut for PerSprite<T> {
    fn deref_mut(&mut self) -> &mut [T; SPRITES] {
        &mut self.0
    }
}

/// Skin images side by side (premultiplied RGBA8), each with its UV rect and its size relative
/// to the note radius. The default (no images) brings back the drawn look.
#[derive(Default)]
pub struct Atlas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub sprites: PerSprite<Option<([f32; 4], [f32; 2])>>,
    /// What each image lost to the clear margins cut off round it ([left, top, right, bottom],
    /// as fractions of its width and height): its UV rect is the part kept, its size still the
    /// whole image's. The renderer cuts its quads down to match (`trim_sprites`).
    pub trims: PerSprite<[f32; 4]>,
    pub layout: SkinLayout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentChoice {
    Mailbox,
    Immediate,
    Fifo,
}

impl PresentChoice {
    /// In the order the settings list shows them.
    pub const ALL: [PresentChoice; 3] = [
        PresentChoice::Fifo,
        PresentChoice::Mailbox,
        PresentChoice::Immediate,
    ];

    /// The one drawn with when `self` isn't among `modes` (what the renderer can do), as
    /// `Renderer::set_present` falls back.
    pub fn within(self, modes: &[PresentChoice]) -> PresentChoice {
        let order: &[PresentChoice] = match self {
            PresentChoice::Mailbox => &[
                PresentChoice::Mailbox,
                PresentChoice::Immediate,
                PresentChoice::Fifo,
            ],
            PresentChoice::Immediate => &[
                PresentChoice::Immediate,
                PresentChoice::Mailbox,
                PresentChoice::Fifo,
            ],
            PresentChoice::Fifo => &[PresentChoice::Fifo],
        };
        order
            .iter()
            .copied()
            .find(|p| modes.contains(p))
            .unwrap_or(PresentChoice::Fifo)
    }

    pub fn name(self) -> &'static str {
        match self {
            PresentChoice::Mailbox => "mailbox",
            PresentChoice::Immediate => "immediate",
            PresentChoice::Fifo => "vsync",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "mailbox" => Some(PresentChoice::Mailbox),
            "immediate" => Some(PresentChoice::Immediate),
            "vsync" | "fifo" => Some(PresentChoice::Fifo),
            _ => None,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    screen_px: [f32; 2],
    px_per_unit: f32,
    _pad: f32,
    /// Where virtual (0, 0) is, in pixels of the image drawn to.
    origin: [f32; 2],
    _pad2: [f32; 2],
}

impl Globals {
    /// Pixel globals for an image `screen` big, `ppu` pixels to a unit, virtual (0, 0) at
    /// `origin`.
    fn new(screen: [f32; 2], ppu: f32, origin: [f32; 2]) -> Globals {
        Globals {
            screen_px: screen,
            px_per_unit: ppu,
            _pad: 0.0,
            origin,
            _pad2: [0.0; 2],
        }
    }
}

/// The part of a background image (uv rect) on the screen: its cover fit (`u` by `v` of it),
/// `zoom` times closer, moved `pan` (fractions of the screen) the way the picture moves.
fn bg_window(u: f32, v: f32, zoom: f32, pan: [f32; 2]) -> [f32; 4] {
    let (u, v) = (u / zoom.max(1.0), v / zoom.max(1.0));
    let (ox, oy) = (-pan[0] * u, -pan[1] * v);
    [
        0.5 - u / 2.0 + ox,
        0.5 - v / 2.0 + oy,
        0.5 + u / 2.0 + ox,
        0.5 + v / 2.0 + oy,
    ]
}

pub struct Renderer {
    /// None while there is no window to draw to (Android destroys it in the background).
    surface: Option<wgpu::Surface<'static>>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Kept to recreate the DX12 surface when `desired_maximum_frame_latency` decreases.
    surface_source: Option<(wgpu::Instance, Arc<Window>)>,
    /// Last `desired_maximum_frame_latency` configured on `surface` (`None` before first configure).
    configured_latency: Option<u32>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    opaque_pipeline: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// The skin's texture, kept to rebuild `bind_group` when a picture texture grows.
    skin_view: wgpu::TextureView,
    /// The shapes' bind group: globals, then the skin atlas (its UV rects, texture and sampler).
    shape_layout: wgpu::BindGroupLayout,
    sprite_rects: wgpu::Buffer,
    /// The skin's `Atlas::trims`, and the frame's shapes cut down to them on their way up.
    sprite_trims: PerSprite<[f32; 4]>,
    trimmed: Vec<Shape>,
    /// The ground shape the background drew itself last frame (`foldable_ground`).
    folded_ground: Option<usize>,
    sampler: wgpu::Sampler,
    /// The font's glyphs (`font::atlas`), for text quads.
    font_view: wgpu::TextureView,
    font_texture: wgpu::Texture,
    font_custom_height: u32,
    font_revision: u64,
    /// Profile pictures, a grid of `avatars::CELL` squares (`Renderer::set_avatar`).
    avatar_texture: wgpu::Texture,
    avatar_view: wgpu::TextureView,
    /// Song select's card pictures, a grid of `CARD_CELL` strips (`Renderer::set_card`).
    card_texture: wgpu::Texture,
    card_view: wgpu::TextureView,
    instances: wgpu::Buffer,
    capacity: usize,
    supported_modes: Vec<wgpu::PresentMode>,
    capture_pipeline: wgpu::RenderPipeline,
    capture_opaque_pipeline: wgpu::RenderPipeline,
    /// Map background: drawn as a full-screen "cover" image under the shapes.
    /// Indexed [capture][opaque]: an opaque layer is drawn without blending, so the GPU doesn't
    /// read back the pixels under it.
    bg_pipelines: [[wgpu::RenderPipeline; 2]; 2],
    disc_pipelines: [wgpu::RenderPipeline; 2],
    /// The music player's disc this frame: centre and radius in virtual units, its angle, and
    /// how wide the virtual screen is.
    pub disc: Option<([f32; 4], f32)>,
    /// The frame glitches (`Canvas::glitch`).
    pub glitch: Option<[f32; 2]>,
    bg_layout: wgpu::BindGroupLayout,
    bg_sampler: wgpu::Sampler,
    /// Bind group and image aspect (w / h) of the current background.
    bg: Option<BgLayer>,
    /// The background being faded out while `bg` fades in.
    bg_prev: Option<BgLayer>,
    /// Progress of the cross-fade from `bg_prev` to `bg` (0 to 1).
    pub bg_mix: f32,
    /// 0 hides the background, 1 shows it at full brightness.
    pub bg_brightness: f32,
    /// How far the background has faded into its blurred copy, 0 (sharp) to 1 (the idle screen's).
    pub bg_blur: f32,
    /// How much closer a new background starts as it fades in (0.04: 4% closer, easing to its
    /// place).
    pub bg_arrive: f32,
    /// The background's lean with the pointer (virtual units) and how far it can lean at most
    /// (the picture is drawn that much closer, so its edges never show).
    pub bg_pan: [f32; 3],
    pub present: PresentChoice,
    pub adapter_name: String,
    /// The graphics API it draws with.
    pub backend: wgpu::Backend,
    /// 2: draw at half the screen's resolution, then scale up exactly 2x (crisp pixels, a
    /// quarter of the work); 1: full resolution.
    pub pixel_scale: u32,
    /// The game's `[x, y, w, h]` on the screen, in pixels, black all round; None: all of it.
    pub letterbox: Option<[u32; 4]>,
    /// The part of the screen clear of its rounded corners and camera (x, y, w, h in pixels, even
    /// so it holds at half resolution). The interface stays inside it; the background, and the
    /// bars reaching the interface's edges (`Canvas::bleed`), still fill the screen.
    pub safe: Option<[u32; 4]>,
    /// Frames are coming very fast: see `frame_latency`.
    fast_frames: bool,
    /// The last image came Suboptimal: configure the surface again before the next.
    reconfigure: bool,
    /// The half-resolution image and its bind group for the upscale, sized for the screen.
    low: Option<LowRes>,
    upscale_layout: wgpu::BindGroupLayout,
    upscale_pipeline: wgpu::RenderPipeline,
    /// The same for a screenshot's image.
    upscale_capture: wgpu::RenderPipeline,
    /// TAIKO_PROFILE: how long the GPU spends on each frame (None if it can't tell).
    gpu_timer: Option<GpuTimer>,
    /// The shapes this frame to draw through the blur, and how far (`Canvas::blur_since`).
    pub blur: Option<(std::ops::Range<usize>, f32)>,
    blur_fx: Option<BlurFx>,
    blur_layout: wgpu::BindGroupLayout,
    blur_down: wgpu::RenderPipeline,
    blur_gauss: wgpu::RenderPipeline,
    /// Indexed [capture].
    blur_composite: [wgpu::RenderPipeline; 2],
}

thread_local! {
    /// Calls and bytes of the per-frame buffer writes, for the GPU audit.
    static WRITTEN: std::cell::Cell<(u32, u64)> = const { std::cell::Cell::new((0, 0)) };
}

fn write_counted(queue: &wgpu::Queue, buffer: &wgpu::Buffer, data: &[u8]) {
    WRITTEN.set({
        let (calls, bytes) = WRITTEN.get();
        (calls + 1, bytes + data.len() as u64)
    });
    queue.write_buffer(buffer, 0, data);
}

/// What a frame is drawn to: a window's next image, or (GPU audits) a texture of its own.
enum Output {
    Surface(wgpu::SurfaceTexture),
    #[cfg(all(test, feature = "gpu-tests"))]
    Image(wgpu::Texture),
}

impl Output {
    fn view(&self) -> wgpu::TextureView {
        let texture = match self {
            Output::Surface(frame) => &frame.texture,
            #[cfg(all(test, feature = "gpu-tests"))]
            Output::Image(texture) => texture,
        };
        texture.create_view(&wgpu::TextureViewDescriptor::default())
    }

    fn present(self, queue: &wgpu::Queue) {
        match self {
            Output::Surface(frame) => queue.present(frame),
            #[cfg(all(test, feature = "gpu-tests"))]
            Output::Image(_) => {}
        }
    }
}

/// GPU time of the frame's passes from timestamp queries, read back a few frames later so
/// nothing waits for them.
struct GpuTimer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    /// Readback buffers, each with its state: 0 free, 1 mapping, 2 ready to read.
    slots: Vec<(wgpu::Buffer, Arc<std::sync::atomic::AtomicU8>)>,
    /// The slot this frame writes to (None: all busy, this frame isn't timed).
    current: Option<usize>,
    period_ns: f64,
    total_ms: f64,
    frames: u32,
}

const GPU_TIMER_SLOTS: usize = 4;

impl GpuTimer {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> GpuTimer {
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("gpu timer"),
            ty: wgpu::QueryType::Timestamp,
            count: 2 * GPU_TIMER_SLOTS as u32,
        });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu timer"),
            size: wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT * GPU_TIMER_SLOTS as u64,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let slots = (0..GPU_TIMER_SLOTS)
            .map(|_| {
                let buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("gpu timer"),
                    size: 16,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                (buf, Arc::default())
            })
            .collect();
        GpuTimer {
            queries,
            resolve,
            slots,
            current: None,
            period_ns: queue.get_timestamp_period() as f64,
            total_ms: 0.0,
            frames: 0,
        }
    }

    /// Collects finished readbacks and picks this frame's slot.
    fn begin(&mut self, device: &wgpu::Device) {
        use std::sync::atomic::Ordering;
        let _ = device.poll(wgpu::PollType::Poll);
        for (buf, state) in &self.slots {
            if state.load(Ordering::Acquire) == 2 {
                if let Ok(data) = buf.slice(..).get_mapped_range() {
                    let t: &[u64] = bytemuck::cast_slice(&data);
                    if t[1] > t[0] {
                        self.total_ms += (t[1] - t[0]) as f64 * self.period_ns / 1e6;
                        self.frames += 1;
                    }
                }
                buf.unmap();
                state.store(0, Ordering::Release);
            }
        }
        self.current = self
            .slots
            .iter()
            .position(|(_, s)| s.load(Ordering::Acquire) == 0);
    }

    fn writes(&self, begin: bool, end: bool) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let i = self.current? as u32;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: begin.then_some(2 * i),
            end_of_pass_write_index: end.then_some(2 * i + 1),
        })
    }

    fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        let Some(i) = self.current else { return };
        let at = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT * i as u64;
        encoder.resolve_query_set(
            &self.queries,
            2 * i as u32..2 * i as u32 + 2,
            &self.resolve,
            at,
        );
        encoder.copy_buffer_to_buffer(&self.resolve, at, &self.slots[i].0, 0, 16);
    }

    /// After the frame is submitted: read its slot back once the GPU is done with it.
    fn submitted(&mut self) {
        use std::sync::atomic::Ordering;
        let Some(i) = self.current.take() else { return };
        let (buf, state) = &self.slots[i];
        state.store(1, Ordering::Release);
        let state = state.clone();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            state.store(if r.is_ok() { 2 } else { 0 }, Ordering::Release)
        });
    }
}

/// The image a frame is drawn into before it is scaled up to the screen.
struct LowRes {
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    /// Where it goes on the screen (`UPSCALE_SHADER`'s `place`).
    place: wgpu::Buffer,
    width: u32,
    height: u32,
}

/// Integer upscale: each screen pixel copies the texel under it, so every texel becomes a sharp
/// block `scale` pixels across (no filtering). Puts the image at `origin` on the screen. With
/// `glitch` (its strength 0 to 1, and a number picking its look) the picture comes apart on the
/// way: bands of it torn sideways, red and blue split off the green.
const UPSCALE_SHADER: &str = r#"
struct Place {
    origin: vec2<f32>,
    scale: f32,
    pad: f32,
    glitch: vec2<f32>,
    pad2: vec2<f32>,
}

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var<uniform> place: Place;

// 0 to 1, the same for the same two numbers and random-looking between them.
fn noise(a: u32, b: u32) -> f32 {
    var h = (a * 0x9E3779B1u) ^ (b * 0x85EBCA6Bu);
    h = (h ^ (h >> 15u)) * 0x2C1B3C6Du;
    h = h ^ (h >> 13u);
    return f32(h >> 8u) / 16777216.0;
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // One triangle covering the viewport.
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = min(vec2<u32>((pos.xy - place.origin) / place.scale), textureDimensions(image) - 1u);
    let strength = place.glitch.x;
    if strength <= 0.0 {
        return textureLoad(image, texel, 0);
    }
    let size = textureDimensions(image);
    let look = u32(place.glitch.y);
    let width = f32(size.x);
    // Thin bands tear on their own, thick ones of three together tear further.
    let band = texel.y / max(size.y / 30u, 1u);
    let thick = band / 3u;
    var shift = 0.0;
    if noise(look, band) < 0.35 {
        shift += (noise(look, band + 1000u) - 0.5) * width * 0.11;
    }
    if noise(look, thick + 2000u) < 0.22 {
        shift += (noise(look, thick + 3000u) - 0.5) * width * 0.2;
    }
    let split = i32(width * 0.008 * strength * (0.5 + noise(look, 4000u)));
    // What's torn off one side comes in at the other.
    let wide = i32(size.x);
    let x = i32(texel.x) + i32(shift * strength) + wide;
    let red = textureLoad(image, vec2<u32>(u32((x + split + wide) % wide), texel.y), 0);
    let green = textureLoad(image, vec2<u32>(u32(x % wide), texel.y), 0);
    let blue = textureLoad(image, vec2<u32>(u32((x - split + wide) % wide), texel.y), 0);
    return vec4<f32>(red.r, green.g, blue.b, 1.0);
}
"#;

/// A background image as the GPU keeps it: brightness at full resolution, colour at half (like
/// the JPEG it almost always came from), 1.5 bytes a pixel instead of 4. Drawing it every frame
/// reads the whole image, so this is most of what the background costs.
pub struct BgImage {
    pub width: u32,
    pub height: u32,
    /// Y, one byte a pixel.
    pub luma: Vec<u8>,
    /// Cb, Cr pairs for each 2x2 block (`chroma_size`).
    pub chroma: Vec<u8>,
    /// The small blurred copies of both (`blurred_size`), for the idle screen to fade into. Made
    /// with the image, on the thread that reads it: on the render thread they held up the frame
    /// a new background came in on.
    luma_blur: Vec<u8>,
    chroma_blur: Vec<u8>,
}

impl BgImage {
    /// Converts RGBA8 (JPEG's full-range BT.601, so a JPEG's colours come back as they were).
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> BgImage {
        let (w, h) = (width as usize, height as usize);
        let mut luma = Vec::with_capacity(w * h);
        for px in rgba.as_chunks::<4>().0 {
            let (r, g, b) = (px[0] as f32, px[1] as f32, px[2] as f32);
            luma.push((0.299 * r + 0.587 * g + 0.114 * b + 0.5) as u8);
        }
        let (cw, ch) = Self::chroma_size(width, height);
        let (cw, ch) = (cw as usize, ch as usize);
        let mut chroma = Vec::with_capacity(cw * ch * 2);
        for cy in 0..ch {
            for cx in 0..cw {
                // The block's average colour (an odd last row or column averages what it has).
                let (mut r, mut g, mut b, mut n) = (0.0, 0.0, 0.0, 0.0);
                for y in (cy * 2)..(cy * 2 + 2).min(h) {
                    for x in (cx * 2)..(cx * 2 + 2).min(w) {
                        let px = &rgba[(y * w + x) * 4..];
                        (r, g, b, n) = (
                            r + px[0] as f32,
                            g + px[1] as f32,
                            b + px[2] as f32,
                            n + 1.0,
                        );
                    }
                }
                let (r, g, b) = (r / n, g / n, b / n);
                chroma.push(
                    (128.0 - 0.168736 * r - 0.331264 * g + 0.5 * b + 0.5).clamp(0.0, 255.0) as u8,
                );
                chroma.push(
                    (128.0 + 0.5 * r - 0.418688 * g - 0.081312 * b + 0.5).clamp(0.0, 255.0) as u8,
                );
            }
        }
        let (sw, sh) = blurred_size(width, height);
        let (cw, ch) = (cw as u32, ch as u32);
        let luma_blur = shrink_blur(&luma, width, height, 1, sw, sh);
        let chroma_blur = shrink_blur(&chroma, cw, ch, 2, sw, sh);
        BgImage {
            width,
            height,
            luma,
            chroma,
            luma_blur,
            chroma_blur,
        }
    }

    /// What it takes to send to the GPU, blurred copies and all.
    pub fn bytes(&self) -> usize {
        self.luma.len() + self.chroma.len() + self.luma_blur.len() + self.chroma_blur.len()
    }

    pub fn chroma_size(width: u32, height: u32) -> (u32, u32) {
        (width.div_ceil(2), height.div_ceil(2))
    }

    fn is_valid(&self) -> bool {
        let (cw, ch) = Self::chroma_size(self.width, self.height);
        let (sw, sh) = blurred_size(self.width, self.height);
        self.width > 0
            && self.height > 0
            && self.luma.len() == (self.width * self.height) as usize
            && self.chroma.len() == (cw * ch * 2) as usize
            && self.luma_blur.len() == (sw * sh) as usize
            && self.chroma_blur.len() == (sw * sh * 2) as usize
    }
}

/// What a pass draws into: its size in pixels, the clipped shape ranges (pixel scissors) and the
/// pixels an opaque shape will cover (x0, y0, x1, y1), where the background can be left out.
struct Target<'a> {
    size: (u32, u32),
    clips: &'a [(std::ops::Range<usize>, [u32; 4])],
    hole: Option<[u32; 4]>,
    opaque_shape: Option<u32>,
    /// Shapes drawn through the blur (`Canvas::blur_since`, already in `BlurFx`): the blurred
    /// image goes in their place among the others.
    blur: Option<std::ops::Range<u32>>,
}

/// How soft song select's note routes are behind it (`Canvas::blur_since`): the blur's spread
/// (sigma) in virtual units, as soft as the map's picture reads behind them.
pub const ROUTES_BLUR: f32 = 6.0;
/// How many times the routes' image is halved before it is blurred (to 1/8 of the screen).
const BLUR_HALVINGS: usize = 3;

/// The blur's passes, each a full-screen triangle: `down` halves an image (one bilinear read
/// between four texels averages them), `gauss` blurs along one axis (15 reads, `u.xy` apart,
/// weights `exp(-k² u.z)`), `composite` puts the sharp image (`a`) or the blurred one (`b`),
/// `u.x` of the way to it, over what is drawn (premultiplied, as the shapes are).
const BLUR_SHADER: &str = r#"
@group(0) @binding(0) var a: texture_2d<f32>;
@group(0) @binding(1) var b: texture_2d<f32>;
@group(0) @binding(2) var s: sampler;
@group(0) @binding(3) var<uniform> u: vec4<f32>;

struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs(@builtin(vertex_index) i: u32) -> V {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: V;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

@fragment
fn down(in: V) -> @location(0) vec4<f32> {
    return textureSampleLevel(a, s, in.uv, 0.0);
}

@fragment
fn gauss(in: V) -> @location(0) vec4<f32> {
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var i = -7; i <= 7; i += 1) {
        let k = f32(i);
        let w = exp(-k * k * u.z);
        sum += w * textureSampleLevel(a, s, in.uv + u.xy * k, 0.0);
        total += w;
    }
    return sum / total;
}

@fragment
fn composite(in: V) -> @location(0) vec4<f32> {
    let sharp = textureSampleLevel(a, s, in.uv, 0.0);
    let soft = textureSampleLevel(b, s, in.uv, 0.0);
    return mix(sharp, soft, u.x);
}
"#;

/// The images the blur goes through, sized for the image drawn to.
struct BlurFx {
    size: (u32, u32),
    /// The blurred shapes drawn sharp, as big as the image.
    sharp: wgpu::TextureView,
    /// Halved copies of it; the last is blurred in place (through `across`).
    halves: Vec<(wgpu::TextureView, (u32, u32))>,
    across: wgpu::TextureView,
    /// sharp -> halves[0] -> ... -> the last.
    down: Vec<wgpu::BindGroup>,
    /// The last half -> across (sideways), across -> the last half (up and down).
    gauss: [wgpu::BindGroup; 2],
    composite: wgpu::BindGroup,
    /// The sideways and the up-and-down pass's steps and the composite's strength.
    uniforms: [wgpu::Buffer; 3],
}

/// A pass of the blur's into `view`, cleared first.
fn blur_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("blur"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

/// The blur's sideways and up-and-down passes over an image `small` big, a `div`th of the
/// screen: per pass, its step (uv) and the weight's `1 / (2 sigma²)` in steps, for a spread of
/// `sigma_px` screen pixels.
fn gauss_steps(small: (u32, u32), div: f32, sigma_px: f32) -> [[f32; 4]; 2] {
    let sigma = (sigma_px / div).max(0.5);
    // 15 reads cover about three sigmas each way.
    let spacing = (sigma * 3.0 / 7.0).max(1.0);
    let k = 1.0 / (2.0 * (sigma / spacing).powi(2));
    [
        [spacing / small.0.max(1) as f32, 0.0, k, 0.0],
        [0.0, spacing / small.1.max(1) as f32, k, 0.0],
    ]
}

/// A background image on the GPU.
struct BgLayer {
    bind_group: wgpu::BindGroup,
    aspect: f32,
    uniform: wgpu::Buffer,
    /// Its opacity this frame (1: it covers everything under it).
    alpha: f32,
    /// The same image for the music player's disc, with its own uniform.
    disc_bind_group: wgpu::BindGroup,
    disc_uniform: wgpu::Buffer,
}

/// The blurred copy's height (pixels): each is about 1/64 of the picture, then box-blurred.
const BLUR_ROWS: u32 = 64;

/// The size of a background's blurred copy: `BLUR_ROWS` high, its aspect kept.
fn blurred_size(w: u32, h: u32) -> (u32, u32) {
    let sh = BLUR_ROWS.min(h).max(1);
    ((w as u64 * sh as u64 / h.max(1) as u64).max(1) as u32, sh)
}

/// `src` (`w` x `h`, `comps` bytes a pixel) averaged down to `sw` x `sh`, then three passes of
/// a 3-wide box blur each way (close to a Gaussian); the GPU's filtering smooths it back up.
fn shrink_blur(src: &[u8], w: u32, h: u32, comps: usize, sw: u32, sh: u32) -> Vec<u8> {
    let (w, h, sw, sh) = (w as usize, h as usize, sw as usize, sh as usize);
    let mut out = vec![0f32; sw * sh * comps];
    for sy in 0..sh {
        let (y0, y1) = (sy * h / sh, ((sy + 1) * h / sh).max(sy * h / sh + 1).min(h));
        for sx in 0..sw {
            let (x0, x1) = (sx * w / sw, ((sx + 1) * w / sw).max(sx * w / sw + 1).min(w));
            let n = ((y1 - y0) * (x1 - x0)).max(1) as f32;
            for c in 0..comps {
                let mut sum = 0u32;
                for y in y0..y1 {
                    for x in x0..x1 {
                        sum += src.get((y * w + x) * comps + c).copied().unwrap_or(0) as u32;
                    }
                }
                out[(sy * sw + sx) * comps + c] = sum as f32 / n;
            }
        }
    }
    for _ in 0..3 {
        for (dx, dy) in [(1isize, 0isize), (0, 1)] {
            let prev = out.clone();
            for y in 0..sh as isize {
                for x in 0..sw as isize {
                    for c in 0..comps {
                        let at = |x: isize, y: isize| {
                            let (x, y) = (
                                x.clamp(0, sw as isize - 1) as usize,
                                y.clamp(0, sh as isize - 1) as usize,
                            );
                            prev[(y * sw + x) * comps + c]
                        };
                        out[(y as usize * sw + x as usize) * comps + c] =
                            (at(x - dx, y - dy) + at(x, y) + at(x + dx, y + dy)) / 3.0;
                    }
                }
            }
        }
    }
    out.into_iter()
        .map(|v| v.round().clamp(0.0, 255.0) as u8)
        .collect()
}

/// The background's shader, with `Canvas::ground_shade`'s alpha in it.
fn bg_shader() -> String {
    BG_SHADER.replace("GROUND_ALPHA_FN", GROUND_ALPHA_WGSL)
}

/// Floats in a background layer's uniform: its window and look, then the ground it draws itself
/// (`foldable_ground`): colour and tint, the vignette's strength, its rect in pixels.
const BG_UNIFORM_FLOATS: usize = 20;

const BG_SHADER: &str = r#"
struct Bg { uv: vec4<f32>, params: vec4<f32>, ground: vec4<f32>, ground_edge: vec4<f32>, ground_rect: vec4<f32> };
@group(0) @binding(0) var<uniform> bg: Bg;
@group(0) @binding(1) var luma: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var chroma: texture_2d<f32>;

struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> V {
    let c = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u));
    var o: V;
    o.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    o.uv = mix(bg.uv.xy, bg.uv.zw, c);
    return o;
}

@group(0) @binding(4) var luma_blur: texture_2d<f32>;
@group(0) @binding(5) var chroma_blur: texture_2d<f32>;

// YCbCr (JPEG's full-range BT.601) back to RGB.
fn to_rgb(y: f32, cbcr: vec2<f32>) -> vec3<f32> {
    let c = cbcr - vec2<f32>(0.5);
    return vec3<f32>(y + 1.402 * c.y, y - 0.344136 * c.x - 0.714136 * c.y, y + 1.772 * c.x);
}

@fragment
fn fs(i: V) -> @location(0) vec4<f32> {
    // params: brightness, opacity (for cross-fading into a new background), how far into its
    // blurred copy (song select's main look and the idle screen).
    // In a song (z == 0) only the sharp planes are read; in song select and idle (z >= 1) only
    // the small blurred planes are read; only while fading between them are both read.
    // The image has no mipmaps, so level 0 is what `textureSample` read too.
    var rgb: vec3<f32>;
    if bg.params.z >= 1.0 {
        rgb = to_rgb(
            textureSampleLevel(luma_blur, samp, i.uv, 0.0).r,
            textureSampleLevel(chroma_blur, samp, i.uv, 0.0).rg,
        );
    } else {
        rgb = to_rgb(
            textureSampleLevel(luma, samp, i.uv, 0.0).r,
            textureSampleLevel(chroma, samp, i.uv, 0.0).rg,
        );
        if bg.params.z > 0.0 {
            let soft = to_rgb(
                textureSampleLevel(luma_blur, samp, i.uv, 0.0).r,
                textureSampleLevel(chroma_blur, samp, i.uv, 0.0).rg,
            );
            rgb = mix(rgb, soft, bg.params.z);
        }
    }
    var out = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * bg.params.x;
    // Song select's ground over it, as its shape would have laid it over (`foldable_ground`).
    if (bg.ground.a > 0.0 || bg.ground_edge.x > 0.0) {
        let r = bg.ground_rect;
        let half = (r.zw - r.xy) * 0.5;
        let local = i.pos.xy - (r.xy + half);
        let q = abs(local) - half;
        let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
        let a = ground_alpha(local, half, bg.ground.a, bg.ground_edge.x) * clamp(0.5 - d, 0.0, 1.0);
        out = mix(out, bg.ground.rgb, a);
    }
    return vec4<f32>(out, bg.params.y);
}

GROUND_ALPHA_FN
"#;

/// The background once more, as the music player's turning disc: a circle of it, cut square from
/// its middle. `rect`: the disc's centre and half size in clip space; `turn`: cos and sin of its
/// angle and how much of the image's width and height the square takes.
const DISC_SHADER: &str = r#"
struct Disc { rect: vec4<f32>, turn: vec4<f32> };
@group(0) @binding(0) var<uniform> disc: Disc;
@group(0) @binding(1) var luma: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var chroma: texture_2d<f32>;

struct V { @builtin(position) pos: vec4<f32>, @location(0) p: vec2<f32> };

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> V {
    let c = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u)) * 2.0 - vec2<f32>(1.0);
    var o: V;
    o.pos = vec4<f32>(disc.rect.x + c.x * disc.rect.z, disc.rect.y - c.y * disc.rect.w, 0.0, 1.0);
    o.p = c;
    return o;
}

@fragment
fn fs(i: V) -> @location(0) vec4<f32> {
    let r = length(i.p);
    let edge = fwidth(r);
    let alpha = 1.0 - smoothstep(1.0 - edge, 1.0, r);
    let q = vec2<f32>(i.p.x * disc.turn.x + i.p.y * disc.turn.y, i.p.y * disc.turn.x - i.p.x * disc.turn.y);
    let uv = vec2<f32>(0.5) + q * disc.turn.zw * 0.5;
    // The image is much bigger than the disc and has no mipmaps: averaging what one screen pixel
    // covers keeps it from shimmering as it turns.
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    var y = 0.0;
    var c = vec2<f32>(0.0);
    for (var a = 0; a < 4; a++) {
        for (var b = 0; b < 4; b++) {
            let at = uv + dx * ((f32(a) + 0.5) / 4.0 - 0.5) + dy * ((f32(b) + 0.5) / 4.0 - 0.5);
            y += textureSample(luma, samp, at).r;
            c += textureSample(chroma, samp, at).rg;
        }
    }
    y /= 16.0;
    c = c / 16.0 - vec2<f32>(0.5);
    let rgb = vec3<f32>(y + 1.402 * c.y, y - 0.344136 * c.x - 0.714136 * c.y, y + 1.772 * c.x);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), alpha);
}
"#;

/// Puts a card's picture (a `CARD_CELL` strip, premultiplied RGBA) in `slot` of the cards'
/// texture.
fn write_card(queue: &wgpu::Queue, texture: &wgpu::Texture, slot: u32, rgba: &[u8]) {
    let [w, h] = CARD_CELL;
    if slot >= CARD_SLOTS || rgba.len() != (w * h * 4) as usize {
        return;
    }
    let per = CARD_SIDE[0] / w;
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: slot % per * w,
                y: slot / per * h,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
}

/// The rows of the media texture it starts with: the profile pictures' and the first map pictures'.
/// It grows a few rows at a time (`grown_media_height`) as map pictures fill slots, so a session
/// that shows few pictures never allocates the whole 64 MB.
const MEDIA_START_HEIGHT: u32 = PICTURE_CELL.next_power_of_two();
/// The cards' texture's height at the start, a few dozen strips; doubled as slots fill
/// (`grown_card_height`).
const CARD_START_HEIGHT: u32 = CARD_SIDE[1] / 8;

/// The media texture's height once grid row `row` must fit: unchanged when it already does, else
/// the next power of two tall enough for that row (`MEDIA_SIDE` at most). A power of two keeps
/// the shader's texture coordinates (a cell's pixels over the texture's height) exact, so what is
/// sampled is bit for bit what the full-size texture gave.
fn grown_media_height(current: u32, row: u32) -> u32 {
    ((row + 1) * PICTURE_CELL)
        .next_power_of_two()
        .clamp(current, MEDIA_SIDE)
}

/// The cards' texture's height once strip row `row` must fit: unchanged when it already does,
/// else the next power of two tall enough for that row, up to `CARD_SIDE`.
fn grown_card_height(current: u32, row: u32) -> u32 {
    ((row + 1) * CARD_CELL[1])
        .next_power_of_two()
        .clamp(current, CARD_SIDE[1])
}

/// What the media and cards' textures take in bytes once `pictures` map picture slots and
/// `cards` card slots have been filled (the lowest free slot goes first), as the renderer grows them.
#[cfg(test)]
pub(crate) fn picture_texture_bytes_after(pictures: u32, cards: u32) -> u64 {
    let (mut media, mut strips) = (MEDIA_START_HEIGHT, CARD_START_HEIGHT);
    let per = MEDIA_SIDE / PICTURE_CELL;
    for slot in 0..pictures.min(PICTURE_SLOTS) {
        media = grown_media_height(media, (slot + 1) / per);
    }
    let per = CARD_SIDE[0] / CARD_CELL[0];
    for slot in 0..cards.min(CARD_SLOTS) {
        strips = grown_card_height(strips, slot / per);
    }
    4 * (MEDIA_SIDE as u64 * media as u64 + CARD_SIDE[0] as u64 * strips as u64)
}

/// `old` copied into the top of a taller texture `make` creates.
fn grown_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    old: &wgpu::Texture,
    height: u32,
    make: fn(&wgpu::Device, u32) -> wgpu::Texture,
) -> wgpu::Texture {
    let (width, texture) = (old.width(), make(device, height));
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_texture(
        old.as_image_copy(),
        texture.as_image_copy(),
        wgpu::Extent3d {
            width,
            height: old.height(),
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    texture
}

/// The media texture (`MEDIA_SIDE` wide), `height` tall, empty.
fn picture_texture(device: &wgpu::Device, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("avatars and map pictures"),
        size: wgpu::Extent3d {
            width: MEDIA_SIDE,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// The cards' texture (`CARD_SIDE` wide), `height` tall, empty.
fn card_texture(device: &wgpu::Device, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("card pictures"),
        size: wgpu::Extent3d {
            width: CARD_SIDE[0],
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// The stages of the shape shader that read each of its bindings: the globals (0) the vertex
/// stage, the rest the fragment stage.
fn shape_binding_stages(binding: u32) -> wgpu::ShaderStages {
    if binding == 0 {
        wgpu::ShaderStages::VERTEX
    } else {
        wgpu::ShaderStages::FRAGMENT
    }
}

/// The shapes shader, its `sprites` array as long as there are sprites and the font atlas laid
/// out like `font::atlas`.
fn shape_shader(custom_height: u32) -> String {
    SHADER
        .replace("GROUND_ALPHA_FN", GROUND_ALPHA_WGSL)
        .replace("OCTAGON_REACH", &format!("{OCTAGON_REACH:?}"))
        .replace("QUAD_EDGE_PAD", &format!("{QUAD_EDGE_PAD:?}"))
        .replace("QUAD_PICTURE_PAD", &format!("{QUAD_PICTURE_PAD:?}"))
        .replace("SPRITE_COUNT", &SPRITES.to_string())
        .replace("SPRITE_LAST", &(SPRITES - 1).to_string())
        .replace("CUSTOM_BASE", &format!("{:.1}", crate::system_font::BASE))
        .replace("CUSTOM_WIDTH", &crate::system_font::WIDTH.to_string())
        .replace("CUSTOM_HEIGHT", &custom_height.to_string())
        .replace("FONT_COLS", &crate::font::ATLAS_COLS.to_string())
        .replace("FONT_CELL_W", &crate::font::CELL_W.to_string())
        .replace("CJK_BASE", &crate::font::CHINESE_BASE.to_string())
        .replace("CJK_COLS", &crate::font::CHINESE_COLS.to_string())
        .replace("CJK_SIDE", &crate::font::CHINESE_SIDE.to_string())
        .replace("CJK_Y", &crate::font::CHINESE_Y.to_string())
        .replace("AVATAR_GRID", &crate::avatars::GRID.to_string())
        .replace("AVATAR_CELL", &crate::avatars::CELL.to_string())
        .replace("MEDIA_SIDE", &MEDIA_SIDE.to_string())
        .replace("PICTURE_CELL", &PICTURE_CELL.to_string())
        .replace("CARD_CELL_X", &CARD_CELL[0].to_string())
        .replace("CARD_CELL_Y", &CARD_CELL[1].to_string())
        .replace("CARD_SIDE_X", &CARD_SIDE[0].to_string())
        .replace("CARD_SIDE_Y", &CARD_SIDE[1].to_string())
}

/// The side of the texture that holds the profile pictures (its top left `PICTURE_CELL` square)
/// and a map's own pictures (the other squares, `Renderer::set_picture`). On a desktop it's 5 by
/// 5 squares of 819 pixels: a map's picture across song select's cards and banner stays sharp,
/// and there's room for the cards on screen and the ones the list is on its way to (a 64 MB
/// texture). A phone keeps 4 by 4 of 512 (16 MB).
#[cfg(not(target_os = "android"))]
const MEDIA_SIDE: u32 = 4096;
#[cfg(not(target_os = "android"))]
const PICTURE_GRID: u32 = 5;
#[cfg(target_os = "android")]
const MEDIA_SIDE: u32 = 2048;
#[cfg(target_os = "android")]
const PICTURE_GRID: u32 = 4;
/// The side of one map picture's square in that texture.
pub const PICTURE_CELL: u32 = MEDIA_SIDE / PICTURE_GRID;
/// How many map pictures fit at once.
pub const PICTURE_SLOTS: u32 = (MEDIA_SIDE / PICTURE_CELL) * (MEDIA_SIDE / PICTURE_CELL) - 1;
const _: () = assert!(crate::avatars::GRID * crate::avatars::CELL <= PICTURE_CELL);
/// `Shape::params` w for map picture `slot` is -`PICTURE_BASE` - slot.
const PICTURE_BASE: f32 = 1000.0;

/// One of song select's card pictures: the middle strip of a map's picture, as wide for its
/// height as a card (`Renderer::set_card`). They have a texture of their own, of hundreds of
/// strips, so the cards on screen and the ones the list is heading to are all there at once.
#[cfg(not(target_os = "android"))]
pub const CARD_CELL: [u32; 2] = [1024, 64];
#[cfg(not(target_os = "android"))]
const CARD_SIDE: [u32; 2] = [4096, 4096];
#[cfg(target_os = "android")]
pub const CARD_CELL: [u32; 2] = [512, 32];
#[cfg(target_os = "android")]
const CARD_SIDE: [u32; 2] = [2048, 1024];
/// How many card pictures fit at once.
pub const CARD_SLOTS: u32 = (CARD_SIDE[0] / CARD_CELL[0]) * (CARD_SIDE[1] / CARD_CELL[1]);
/// A card picture's width over its height.
pub const CARD_ASPECT: f32 = CARD_CELL[0] as f32 / CARD_CELL[1] as f32;
/// `Shape::params` w for card picture `slot` is -`CARD_BASE` - slot.
const CARD_BASE: f32 = 100_000.0;
const _: () = assert!(CARD_BASE > PICTURE_BASE + PICTURE_SLOTS as f32);

/// `Canvas::ground_shade`'s alpha, shared by the shapes' shader and the background's (which draws
/// it itself when it can, `foldable_ground`).
const GROUND_ALPHA_WGSL: &str = r#"
// `Canvas::ground_shade`'s alpha at `local` (from the middle of a rect `half` in size): `dim`
// over it all and, up to `edge`, eased in from each side over a fifth of its width and in eight
// steps from the top and the bottom over 16% of its height, half as strong; all of them laid
// over one another as separate shapes of one colour would be.
fn ground_alpha(local: vec2<f32>, half: vec2<f32>, dim: f32, edge: f32) -> f32 {
    let size = 2.0 * half;
    let p = local + half;
    let side = max(size.x * 0.2, 1e-4);
    let left = edge * (1.0 - smoothstep(0.0, 1.0, clamp(p.x / side, 0.0, 1.0)));
    let right = edge * (1.0 - smoothstep(0.0, 1.0, clamp((size.x - p.x) / side, 0.0, 1.0)));
    let band = max(size.y * 0.02, 1e-4);
    var top = 0.0;
    var bottom = 0.0;
    let kt = floor(p.y / band);
    if (kt >= 0.0 && kt < 8.0) {
        let f = 1.0 - (kt + 0.5) / 8.0;
        top = edge * f * f * (3.0 - 2.0 * f) / 2.0;
    }
    let kb = floor((size.y - p.y) / band);
    if (kb >= 0.0 && kb < 8.0) {
        let f = 1.0 - (kb + 0.5) / 8.0;
        bottom = edge * f * f * (3.0 - 2.0 * f) / 2.0;
    }
    return 1.0 - (1.0 - dim) * (1.0 - left) * (1.0 - right) * (1.0 - top) * (1.0 - bottom);
}
"#;

const SHADER: &str = r#"
struct Globals { screen_px: vec2<f32>, px_per_unit: f32, _pad: f32, origin: vec2<f32>, _pad2: vec2<f32> };
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<uniform> sprites: array<vec4<f32>, SPRITE_COUNT>;
@group(0) @binding(2) var atlas: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;
@group(0) @binding(4) var font: texture_2d<f32>;
@group(0) @binding(5) var avatars: texture_2d<f32>;
@group(0) @binding(6) var cards: texture_2d<f32>;

struct Inst {
    @location(0) center: vec2<f32>,
    @location(1) half: vec2<f32>,
    @location(2) fill: vec4<f32>,
    @location(3) border: vec4<f32>,
    @location(4) params: vec4<f32>,
    @location(5) angle: f32,
};

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) half: vec2<f32>,
    @location(2) @interpolate(flat) fill: vec4<f32>,
    @location(3) @interpolate(flat) border: vec4<f32>,
    @location(4) @interpolate(flat) params: vec4<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, inst: Inst) -> VOut {
    // A quad is the first four of the eight vertices (the rest repeat the last, drawing nothing).
    let quad_vi = min(vi, 3u);
    let corner = vec2<f32>(f32(quad_vi & 1u), f32((quad_vi >> 1u) & 1u)) * 2.0 - 1.0;
    // Everything below is in physical pixels so anti-aliasing is exactly one pixel wide.
    let half_px = inst.half * g.px_per_unit;
    let has_glow = inst.params.w >= -0.5 && inst.params.w <= 9.5;
    let pad = select(QUAD_PICTURE_PAD, QUAD_EDGE_PAD, inst.params.w >= -0.5)
        + select(0.0, max(inst.params.z, 0.0) * g.px_per_unit, has_glow);
    var local = corner * (half_px + vec2<f32>(pad));
    // A circle's quad is an octagon round it, a fifth less to fill than the square.
    let is_circle = has_glow && abs(inst.half.x - inst.half.y) < 0.001
        && inst.params.x >= min(inst.half.x, inst.half.y) - 0.001;
    if (is_circle) {
        // A strip round the octagon, from both ends in turn.
        let k = select(7u - vi / 2u, vi / 2u, (vi & 1u) == 0u);
        let angle = (f32(k) + 0.5) * 0.7853982;
        local = vec2<f32>(cos(angle), sin(angle)) * ((half_px.x + pad) * OCTAGON_REACH);
    }
    let center_px = inst.center * g.px_per_unit + g.origin;
    // Rotated shapes turn their quad; the fragment works in the shape's own (unrotated) frame.
    let cs = vec2<f32>(cos(inst.angle), sin(inst.angle));
    let p = center_px + vec2<f32>(local.x * cs.x - local.y * cs.y, local.x * cs.y + local.y * cs.x);
    var out: VOut;
    out.pos = vec4<f32>(p.x / g.screen_px.x * 2.0 - 1.0, 1.0 - p.y / g.screen_px.y * 2.0, 0.0, 1.0);
    out.local = local;
    out.half = half_px;
    out.fill = inst.fill;
    out.border = inst.border;
    out.params = inst.params;
    // Custom glyph dimensions address texture pixels, independently of screen scaling.
    if (inst.params.w < CUSTOM_BASE) {
        out.params = vec4<f32>(inst.params.xyz * g.px_per_unit, inst.params.w);
    }
    if (inst.fill.a <= 0.0 && inst.border.a <= 0.0) {
        // Invisible (e.g. a fade at rest): no pixels at all.
        out.pos = vec4<f32>(-2.0, -2.0, 0.0, 1.0);
    }
    return out;
}

GROUND_ALPHA_FN
fn sd_round_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs(in: VOut) -> @location(0) vec4<f32> {
    let c = shade(in);
    // Pixels that wouldn't change anything (corners, ring holes, glow tails, the gaps in letters)
    // skip blending, which would read and write the screen for nothing.
    if (c.a < 0.001 && max(c.r, max(c.g, c.b)) < 0.001) {
        discard;
    }
    return c;
}

fn shade(in: VOut) -> vec4<f32> {
    if (in.params.w < -99999.5) {
        // A card's picture (premultiplied): its strip stretched over the quad, tinted by fill.
        // Skip sampling the large card atlas across the faded-out left portion.
        let across = clamp(in.local.x / (2.0 * in.half.x) + 0.5, 0.0, 1.0);
        var come = 1.0;
        if (in.border.w > 0.0) {
            if (across <= in.border.z) {
                return vec4<f32>(0.0);
            }
            let f = clamp((across - in.border.z) / max(in.border.w - in.border.z, 1e-4), 0.0, 1.0);
            come = f * f * (3.0 - 2.0 * f);
        }
        let slot = u32(-in.params.w - 99999.5);
        let per = CARD_SIDE_Xu / CARD_CELL_Xu;
        let cell = vec2<f32>(f32(slot % per), f32(slot / per));
        let size = vec2<f32>(f32(CARD_CELL_X), f32(CARD_CELL_Y));
        let edge = vec2<f32>(0.5) / size;
        // The part of the strip the rect shows (`Canvas::card_picture`): `k` of its width, or
        // `-k` of its height.
        let k = in.params.z / max(in.params.y, 1e-6);
        let part = select(vec2<f32>(1.0, -k), vec2<f32>(k, 1.0), k > 0.0);
        let uv = clamp(in.local / (2.0 * in.half) * part + 0.5, edge, vec2<f32>(1.0) - edge);
        let side = vec2<f32>(textureDimensions(cards));
        // A strip past the rows the texture has grown to yet is not there: clear, as an empty texture was.
        if ((cell.y + 1.0) * size.y > side.y) {
            return vec4<f32>(0.0);
        }
        var t = textureSampleLevel(cards, samp, (cell + uv) * size / side, 0.0);
        // Its colour going to grey across it (`border`: how grey at the left and right edges).
        let grey = mix(in.border.x, in.border.y, across);
        let luma = dot(t.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        t = vec4<f32>(mix(t.rgb, vec3<f32>(luma), grey), t.a);
        let r = min(in.params.x, min(in.half.x, in.half.y));
        let cover = clamp(0.5 - sd_round_box(in.local, in.half, r), 0.0, 1.0);
        return t * vec4<f32>(in.fill.rgb, 1.0) * in.fill.a * cover * come;
    }
    if (in.params.w < -999.5) {
        // A map's picture (premultiplied), its square stretched over the quad, tinted by fill.
        let slot = u32(-in.params.w - 999.5) + 1u;
        let per = MEDIA_SIDEu / PICTURE_CELLu;
        let cell = vec2<f32>(f32(slot % per), f32(slot / per));
        let edge = 0.5 / f32(PICTURE_CELL);
        let uv = clamp(in.local / (2.0 * in.half) + 0.5, vec2<f32>(edge), vec2<f32>(1.0 - edge));
        let side = vec2<f32>(textureDimensions(avatars));
        // A square past the rows the texture has grown to yet is not there: clear, as an empty texture was.
        if ((cell.y + 1.0) * f32(PICTURE_CELL) > side.y) {
            return vec4<f32>(0.0);
        }
        let t = textureSampleLevel(avatars, samp, (cell + uv) * f32(PICTURE_CELL) / side, 0.0);
        var cover = 1.0;
        if (in.params.y > 0.0) {
            // `Canvas::picture_cover_round_top`: the rect it covers is .yz half, its top
            // corners .x round; when `border.y > 0`, fades out downwards from `border.x` to
            // `border.y` of its height (eased).
            let b = vec2<f32>(in.params.y, in.params.z);
            let r = select(0.0, min(in.params.x, min(b.x, b.y)), in.local.y < 0.0);
            cover = clamp(0.5 - sd_round_box(in.local, b, r), 0.0, 1.0);
            if (in.border.y > 0.0) {
                let down = clamp(in.local.y / (2.0 * b.y) + 0.5, 0.0, 1.0);
                let t = clamp((down - in.border.x) / max(in.border.y - in.border.x, 1e-4), 0.0, 1.0);
                cover *= 1.0 - t * t * (3.0 - 2.0 * t);
            }
        }
        return t * vec4<f32>(in.fill.rgb, 1.0) * in.fill.a * cover;
    }
    if (in.params.w < -0.5) {
        // A profile picture (premultiplied) from its cell of the avatar texture, rounded.
        let slot = u32(-in.params.w - 0.5);
        let cell = vec2<f32>(f32(slot % AVATAR_GRIDu), f32(slot / AVATAR_GRIDu));
        let edge = 0.5 / f32(AVATAR_CELL);
        let uv = clamp(in.local / (2.0 * in.half) + 0.5, vec2<f32>(edge), vec2<f32>(1.0 - edge));
        let t = textureSampleLevel(avatars, samp, (cell + uv) * f32(AVATAR_CELL) / vec2<f32>(textureDimensions(avatars)), 0.0);
        let r = min(in.params.x, min(in.half.x, in.half.y));
        let cover = clamp(0.5 - sd_round_box(in.local, in.half, r), 0.0, 1.0);
        return t * in.fill.a * cover;
    }
    if (in.params.w >= CUSTOM_BASE) {
        // The quad includes padding for shape anti-aliasing; it must not repeat edge texels.
        if (any(abs(in.local) > in.half)) {
            return vec4<f32>(0.0);
        }
        let slot = i32(round(in.params.w - CUSTOM_BASE));
        let origin = vec2<i32>(slot % CUSTOM_WIDTH, i32(textureDimensions(font).y) - CUSTOM_HEIGHT + slot / CUSTOM_WIDTH);
        let uv = clamp(in.local / (2.0 * in.half) + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
        let pos = (vec2<f32>(origin) + vec2<f32>(1.0) + uv * in.params.xy) / vec2<f32>(textureDimensions(font));
        let a = textureSampleLevel(font, samp, pos, 0.0).r * in.fill.a;
        return vec4<f32>(in.fill.rgb * a, a);
    }
    if (in.params.w > 99.5) {
        // A character: how much of this pixel the font pixels under it cover (a box filter, so
        // edges look like single rects did, with no seams between neighbouring font pixels).
        let glyph = i32(in.params.w - 99.5);
        var bounds = vec2<i32>(i32(round(in.half.x * 7.0 / in.half.y)), 7);
        var cell = vec2<i32>(glyph % FONT_COLS * FONT_CELL_W, glyph / FONT_COLS * 7);
        if (glyph >= CJK_BASE) {
            let cjk = glyph - CJK_BASE;
            bounds = vec2<i32>(CJK_SIDE);
            cell = vec2<i32>(cjk % CJK_COLS * CJK_SIDE, CJK_Y + cjk / CJK_COLS * CJK_SIDE);
        }
        let sample_size = 2.0 * in.half / vec2<f32>(bounds);
        let p = in.local + in.half;
        let lo = (p - vec2<f32>(0.5)) / sample_size;
        let hi = (p + vec2<f32>(0.5)) / sample_size;
        var cover = 0.0;
        for (var y = max(i32(floor(lo.y)), 0); y < min(i32(ceil(hi.y)), bounds.y); y++) {
            let oy = min(hi.y, f32(y + 1)) - max(lo.y, f32(y));
            for (var x = max(i32(floor(lo.x)), 0); x < min(i32(ceil(hi.x)), bounds.x); x++) {
                let ox = min(hi.x, f32(x + 1)) - max(lo.x, f32(x));
                cover += textureLoad(font, cell + vec2<i32>(x, y), 0).r * ox * oy;
            }
        }
        let a = in.fill.a * cover * sample_size.x * sample_size.y;
        return vec4<f32>(in.fill.rgb * a, a);
    }
    if (in.params.w > 9.5) {
        // A skin image (premultiplied), tinted by fill.
        let rect = sprites[min(u32(in.params.w - 9.5), SPRITE_LASTu)];
        let uv = in.local / (2.0 * in.half) + 0.5;
        let t = textureSampleLevel(atlas, samp, rect.xy + clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * rect.zw, 0.0);
        let inside = select(0.0, 1.0, all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0)));
        if (in.params.z < -0.5) {
            // Light (`Canvas::light`): fill added over the image's shape, alpha 0 so it adds.
            return vec4<f32>(in.fill.rgb * t.a * in.fill.a * inside, 0.0);
        }
        return vec4<f32>(t.rgb * in.fill.rgb, t.a) * in.fill.a * inside;
    }
    let r = min(in.params.x, min(in.half.x, in.half.y));
    let d = sd_round_box(in.local, in.half, r);
    let glow = in.params.z;
    var color: vec4<f32>;
    if (glow > 0.0) {
        // Soft falloff outside the shape, used for hit flashes and kiai glow.
        let a = clamp(1.0 - d / glow, 0.0, 1.0);
        color = vec4<f32>(in.fill.rgb, in.fill.a * a * a);
    } else {
        let coverage = clamp(0.5 - d, 0.0, 1.0);
        if (in.params.w > 2.5 && in.params.w < 3.5) {
            // `Canvas::shade_across`: fill at the left edge, border at the right.
            let u = clamp(in.local.x / (2.0 * in.half.x) + 0.5, 0.0, 1.0);
            let c = mix(in.fill, in.border, u);
            color = vec4<f32>(c.rgb, c.a * coverage);
        } else if (in.params.w > 3.5 && in.params.w < 4.5) {
            // `Canvas::shade_eased`: as across, eased in and out; with `params.y > 0`
            // (`shade_eased_fade_down`), also fades out downwards over its bottom `params.y`
            // pixels.
            let u = clamp(in.local.x / (2.0 * in.half.x) + 0.5, 0.0, 1.0);
            let c = mix(in.fill, in.border, smoothstep(0.0, 1.0, u));
            var vfade = 1.0;
            if (in.params.y > 0.0) {
                let whole = 1.0 - in.params.y / max(2.0 * in.half.y, 1e-4);
                let down = clamp(in.local.y / (2.0 * in.half.y) + 0.5, 0.0, 1.0);
                let t = clamp((down - whole) / max(1.0 - whole, 1e-4), 0.0, 1.0);
                vfade = 1.0 - t * t * (3.0 - 2.0 * t);
            }
            color = vec4<f32>(c.rgb, c.a * coverage * vfade);
        } else if (in.params.w > 6.5 && in.params.w < 7.5) {
            color = vec4<f32>(in.fill.rgb, ground_alpha(in.local, in.half, in.fill.a, in.border.a) * coverage);
        } else {
            let bw = in.params.y;
            let inner = clamp(0.5 - (d + bw), 0.0, 1.0);
            let c = mix(in.border, in.fill, select(1.0, inner, bw > 0.0));
            color = vec4<f32>(c.rgb, c.a * coverage);
        }
    }
    let side = in.params.w;
    if (side > 0.5 && side < 2.5) {
        let dir = select(-1.0, 1.0, side > 1.5);
        color.a *= clamp(0.5 + in.local.x * dir, 0.0, 1.0);
    }
    if (glow < -0.5) {
        return vec4<f32>(color.rgb * color.a, 0.0);
    }
    return vec4<f32>(color.rgb * color.a, color.a);
}
"#;

/// How many rows of the font texture can hold system-font glyphs without exceeding `max_dim`.
fn custom_font_height(base_h: u32, max_dim: u32) -> u32 {
    max_dim
        .saturating_sub(base_h)
        .min(crate::system_font::HEIGHT as u32)
}

fn make_font_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::TextureView, wgpu::Texture, u32) {
    let (w, base_h, mut px) = crate::font::atlas();
    let custom_h = custom_font_height(base_h, device.limits().max_texture_dimension_2d);
    crate::system_font::set_atlas_height(custom_h as usize);
    let h = base_h + custom_h;
    px.resize(w as usize * h as usize, 0);
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("font"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &px,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w),
            rows_per_image: Some(h),
        },
        size,
    );
    (
        texture.create_view(&wgpu::TextureViewDescriptor::default()),
        texture,
        custom_h,
    )
}

fn upload_font_glyphs(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    custom_height: u32,
    last_revision: &mut u64,
) {
    let base_h = texture.height().saturating_sub(custom_height);
    for glyph in crate::system_font::uploads(*last_revision) {
        *last_revision = (*last_revision).max(glyph.revision);
        let m = glyph.metrics;
        let (w, h) = (m.width + 2, m.height + 2);
        let x = (glyph.slot % crate::system_font::WIDTH) as u32;
        let y = base_h + (glyph.slot / crate::system_font::WIDTH) as u32;
        if x + w as u32 > texture.width() || y + h as u32 > texture.height() {
            continue;
        }
        let mut pixels = vec![0; w * h];
        for row in 0..m.height {
            let start = (row + 1) * w + 1;
            pixels[start..start + m.width]
                .copy_from_slice(&glyph.pixels[row * m.width..(row + 1) * m.width]);
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w as u32),
                rows_per_image: Some(h as u32),
            },
            wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            },
        );
    }
}

impl Renderer {
    pub fn new(
        instance: &wgpu::Instance,
        window: Arc<Window>,
        present: PresentChoice,
    ) -> Result<Renderer, String> {
        let size = window.inner_size();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let surface_source = Some((instance.clone(), window));
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        let time_gpu = std::env::var_os("TAIKO_PROFILE").is_some()
            && adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("taiko"),
            required_features: if time_gpu {
                wgpu::Features::TIMESTAMP_QUERY
            } else {
                wgpu::Features::empty()
            },
            required_limits:
                wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let alpha_mode = caps.alpha_modes[0];
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface not supported by adapter")?;
        config.format = format;
        config.alpha_mode = alpha_mode;
        Self::assemble(
            &adapter,
            device,
            queue,
            Some(surface),
            surface_source,
            config,
            caps.present_modes,
            present,
            time_gpu,
        )
    }

    /// Everything of a renderer that doesn't depend on there being a window to draw to.
    #[allow(clippy::too_many_arguments)]
    fn assemble(
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        surface: Option<wgpu::Surface<'static>>,
        surface_source: Option<(wgpu::Instance, Arc<Window>)>,
        config: wgpu::SurfaceConfiguration,
        supported_modes: Vec<wgpu::PresentMode>,
        present: PresentChoice,
        time_gpu: bool,
    ) -> Result<Renderer, String> {
        let format = config.format;
        let adapter_name = format!(
            "{} ({:?})",
            adapter.get_info().name,
            adapter.get_info().backend
        );
        let (font_view, font_texture, font_custom_height) = make_font_texture(&device, &queue);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shapes"),
            source: wgpu::ShaderSource::Wgsl(shape_shader(font_custom_height).into()),
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                uniform(0, shape_binding_stages(0)),
                uniform(1, shape_binding_stages(1)),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: shape_binding_stages(2),
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: shape_binding_stages(3),
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: shape_binding_stages(4),
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: shape_binding_stages(5),
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: shape_binding_stages(6),
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let sprite_rects = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprites"),
            size: (SPRITES * 16) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let avatar_texture = picture_texture(&device, MEDIA_START_HEIGHT);
        let avatar_view = avatar_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let card_texture = card_texture(&device, CARD_START_HEIGHT);
        let card_view = card_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let skin_view = Self::skin_view(&device, &queue, &sprite_rects, &Atlas::default());
        let bind_group = Self::shape_group(
            &device,
            &bgl,
            &globals,
            &sprite_rects,
            &sampler,
            &skin_view,
            &font_view,
            &avatar_view,
            &card_view,
        );
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32];
        let make_pipeline = |format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("shapes"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Shape>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    })],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make_pipeline(format, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));
        let opaque_pipeline = make_pipeline(format, None);
        // Screenshots render into an offscreen target, independent of what the compositor allows.
        let capture_pipeline = make_pipeline(
            wgpu::TextureFormat::Rgba8Unorm,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let capture_opaque_pipeline = make_pipeline(wgpu::TextureFormat::Rgba8Unorm, None);
        // Background pipelines (one per target format, like the shape pipelines).
        let bg_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("background"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // The small blurred copies (the idle screen's).
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let bg_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("background"),
            source: wgpu::ShaderSource::Wgsl(bg_shader().into()),
        });
        let bg_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bg_layout)],
            immediate_size: 0,
        });
        let make_bg_pipeline = |format: wgpu::TextureFormat, opaque: bool| {
            let blend = if opaque {
                None
            } else {
                Some(wgpu::BlendState::ALPHA_BLENDING)
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("background"),
                layout: Some(&bg_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &bg_shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &bg_shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let bg_pipelines = [format, wgpu::TextureFormat::Rgba8Unorm]
            .map(|f| [make_bg_pipeline(f, false), make_bg_pipeline(f, true)]);
        let disc_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("disc"),
            source: wgpu::ShaderSource::Wgsl(DISC_SHADER.into()),
        });
        let disc_pipelines = [format, wgpu::TextureFormat::Rgba8Unorm].map(|format| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("disc"),
                layout: Some(&bg_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &disc_shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &disc_shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let bg_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("background"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let capacity = 4096;
        let instances = Self::make_instance_buffer(&device, capacity);
        let upscale_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("upscale"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let upscale_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("upscale"),
            source: wgpu::ShaderSource::Wgsl(UPSCALE_SHADER.into()),
        });
        let make_upscale = |format| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("upscale"),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: None,
                        bind_group_layouts: &[Some(&upscale_layout)],
                        immediate_size: 0,
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &upscale_shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &upscale_shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let upscale_pipeline = make_upscale(format);
        let upscale_capture = make_upscale(wgpu::TextureFormat::Rgba8Unorm);
        let texture_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let blur_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blur"),
            entries: &[
                texture_entry(0),
                texture_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let blur_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blur"),
            source: wgpu::ShaderSource::Wgsl(BLUR_SHADER.into()),
        });
        let blur_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&blur_layout)],
            immediate_size: 0,
        });
        let make_blur = |entry: &str, format: wgpu::TextureFormat, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("blur"),
                layout: Some(&blur_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &blur_shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &blur_shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let blur_down = make_blur("down", format, None);
        let blur_gauss = make_blur("gauss", format, None);
        let blur_composite = [format, wgpu::TextureFormat::Rgba8Unorm].map(|f| {
            make_blur(
                "composite",
                f,
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            )
        });

        let gpu_timer = time_gpu.then(|| GpuTimer::new(&device, &queue));
        let mut r = Renderer {
            surface,
            device,
            queue,
            surface_source,
            configured_latency: None,
            config,
            pipeline,
            opaque_pipeline,
            globals,
            bind_group,
            skin_view,
            shape_layout: bgl,
            sprite_rects,
            sprite_trims: PerSprite::default(),
            trimmed: Vec::new(),
            folded_ground: None,
            sampler,
            font_view,
            font_texture,
            font_custom_height,
            font_revision: 0,
            avatar_texture,
            avatar_view,
            card_texture,
            card_view,
            instances,
            capacity,
            supported_modes,
            capture_pipeline,
            capture_opaque_pipeline,
            bg_pipelines,
            disc_pipelines,
            disc: None,
            glitch: None,
            bg_layout,
            bg_sampler,
            bg: None,
            bg_prev: None,
            bg_mix: 1.0,
            bg_brightness: 0.0,
            bg_blur: 0.0,
            bg_arrive: 0.0,
            bg_pan: [0.0; 3],
            present,
            adapter_name,
            backend: adapter.get_info().backend,
            pixel_scale: 1,
            letterbox: None,
            safe: None,
            fast_frames: false,
            reconfigure: false,
            low: None,
            upscale_layout,
            upscale_pipeline,
            upscale_capture,
            gpu_timer,
            blur: None,
            blur_fx: None,
            blur_layout,
            blur_down,
            blur_gauss,
            blur_composite,
        };
        r.set_present(present);
        Ok(r)
    }

    /// Average GPU time per frame (ms) since the last call, when it is being measured.
    pub fn take_gpu_ms(&mut self) -> Option<f64> {
        let t = self.gpu_timer.as_mut()?;
        let avg = (t.frames > 0).then(|| t.total_ms / t.frames as f64);
        (t.total_ms, t.frames) = (0.0, 0);
        avg
    }

    /// `shapes` into the instance buffer as `drawn_shapes` makes them.
    fn upload_shapes(&mut self, shapes: &[Shape], hide: Option<usize>) {
        let shapes = &shapes[..shapes.len().min(self.capacity)];
        let mut out = std::mem::take(&mut self.trimmed);
        let drawn = if drawn_shapes(shapes, &self.sprite_trims, hide, &mut out) {
            &out[..]
        } else {
            shapes
        };
        write_counted(&self.queue, &self.instances, bytemuck::cast_slice(drawn));
        self.trimmed = out;
    }

    /// `shapes` as the GPU got them last frame (`drawn_shapes`): what `TAIKO_PROFILE` measures
    /// the frame's overdraw by.
    pub fn as_drawn<'a>(&self, shapes: &'a [Shape]) -> std::borrow::Cow<'a, [Shape]> {
        let hide = self
            .folded_ground
            .filter(|&i| shapes.get(i).is_some_and(|sh| sh.params[3] == GROUND_SHADE));
        let mut out = Vec::new();
        if drawn_shapes(shapes, &self.sprite_trims, hide, &mut out) {
            std::borrow::Cow::Owned(out)
        } else {
            std::borrow::Cow::Borrowed(shapes)
        }
    }

    /// The most shapes a frame can have: what the graphics card takes in one buffer. A frame with
    /// more loses the rest for that frame, rather than the game crashing on it.
    fn shape_limit(&self) -> usize {
        limit_of(self.device.limits().max_buffer_size)
    }

    fn make_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: (capacity * std::mem::size_of::<Shape>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Uploads a skin's images; an empty atlas removes them.
    pub fn set_sprites(&mut self, atlas: &Atlas) {
        self.sprite_trims = atlas.trims;
        self.skin_view = Self::skin_view(&self.device, &self.queue, &self.sprite_rects, atlas);
        self.rebind_shapes();
    }

    fn rebind_shapes(&mut self) {
        self.bind_group = Self::shape_group(
            &self.device,
            &self.shape_layout,
            &self.globals,
            &self.sprite_rects,
            &self.sampler,
            &self.skin_view,
            &self.font_view,
            &self.avatar_view,
            &self.card_view,
        );
    }

    /// Makes the media texture tall enough for map picture grid row `row`.
    fn grow_media(&mut self, row: u32) {
        let height = grown_media_height(self.avatar_texture.height(), row);
        if height == self.avatar_texture.height() {
            return;
        }
        self.avatar_texture = grown_texture(
            &self.device,
            &self.queue,
            &self.avatar_texture,
            height,
            picture_texture,
        );
        self.avatar_view = self.avatar_texture.create_view(&Default::default());
        self.rebind_shapes();
    }

    /// Makes the cards' texture tall enough for strip row `row`.
    fn grow_cards(&mut self, row: u32) {
        let height = grown_card_height(self.card_texture.height(), row);
        if height == self.card_texture.height() {
            return;
        }
        self.card_texture = grown_texture(
            &self.device,
            &self.queue,
            &self.card_texture,
            height,
            card_texture,
        );
        self.card_view = self.card_texture.create_view(&Default::default());
        self.rebind_shapes();
    }

    /// What the picture textures hold on the GPU now, in bytes.
    pub fn picture_texture_bytes(&self) -> u64 {
        let bytes = |t: &wgpu::Texture| 4 * t.width() as u64 * t.height() as u64;
        bytes(&self.avatar_texture) + bytes(&self.card_texture)
    }

    /// Puts a profile picture (`avatars::CELL` square, premultiplied RGBA) in `slot`.
    pub fn set_avatar(&mut self, slot: u32, rgba: &[u8]) {
        let cell = crate::avatars::CELL;
        if slot >= crate::avatars::GRID * crate::avatars::GRID
            || rgba.len() != (cell * cell * 4) as usize
        {
            return;
        }
        let (gx, gy) = (slot % crate::avatars::GRID, slot / crate::avatars::GRID);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.avatar_texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: gx * cell,
                    y: gy * cell,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * cell),
                rows_per_image: Some(cell),
            },
            wgpu::Extent3d {
                width: cell,
                height: cell,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Puts a card's picture (a `CARD_CELL` strip, premultiplied RGBA) in `slot`.
    pub fn set_card(&mut self, slot: u32, rgba: &[u8]) {
        if slot < CARD_SLOTS {
            self.grow_cards(slot / (CARD_SIDE[0] / CARD_CELL[0]));
        }
        write_card(&self.queue, &self.card_texture, slot, rgba);
    }

    /// Puts a map's picture (`PICTURE_CELL` square, premultiplied RGBA) in `slot`.
    pub fn set_picture(&mut self, slot: u32, rgba: &[u8]) {
        let cell = PICTURE_CELL;
        if slot >= PICTURE_SLOTS || rgba.len() != (cell * cell * 4) as usize {
            return;
        }
        let per = MEDIA_SIDE / cell;
        let (gx, gy) = ((slot + 1) % per, (slot + 1) / per);
        self.grow_media(gy);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.avatar_texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: gx * cell,
                    y: gy * cell,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * cell),
                rows_per_image: Some(cell),
            },
            wgpu::Extent3d {
                width: cell,
                height: cell,
                depth_or_array_layers: 1,
            },
        );
    }

    /// `atlas` uploaded as the skin's texture, its sprite rects in `rects`.
    fn skin_view(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rects: &wgpu::Buffer,
        atlas: &Atlas,
    ) -> wgpu::TextureView {
        // The texture can't be empty or exceed the GPU's 2D texture limit.
        let (w, h, atlas_rgba) = fit_atlas_rgba(
            atlas.width,
            atlas.height,
            atlas.rgba.as_slice(),
            device.limits().max_texture_dimension_2d,
        );
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("skin"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &atlas_rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            size,
        );
        let uv: [[f32; 4]; SPRITES] = atlas
            .sprites
            .map(|s| s.map(|(uv, _)| uv).unwrap_or_default());
        queue.write_buffer(rects, 0, bytemuck::cast_slice(&uv));
        texture.create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// The shape pass's bindings, over textures already made.
    #[allow(clippy::too_many_arguments)]
    fn shape_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
        rects: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        view: &wgpu::TextureView,
        font: &wgpu::TextureView,
        avatars: &wgpu::TextureView,
        cards: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: rects.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(font),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(avatars),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(cards),
                },
            ],
        })
    }

    /// Puts this frame's disc in its uniform.
    fn write_disc(&self) {
        let (Some(([x, y, r, angle], width)), Some(l)) = (self.disc, &self.bg) else {
            return;
        };
        let (sin, cos) = angle.sin_cos();
        // A square from the image's middle.
        let (u, v) = if l.aspect > 1.0 {
            (1.0 / l.aspect, 1.0)
        } else {
            (1.0, l.aspect)
        };
        // From the interface's rect to the whole picture.
        let (sw, sh) = self.size();
        let [ax, ay, aw, ah] = self.safe_rect().map(|v| v as f32);
        let (px, py) = (ax + x / width * aw, ay + y / VIRTUAL_HEIGHT * ah);
        let (sw, sh) = (sw.max(1) as f32, sh.max(1) as f32);
        let uniform = [
            px / sw * 2.0 - 1.0,
            1.0 - py / sh * 2.0,
            r / width * aw / sw * 2.0,
            r / VIRTUAL_HEIGHT * ah / sh * 2.0,
            cos,
            sin,
            u,
            v,
        ];
        write_counted(&self.queue, &l.disc_uniform, bytemuck::cast_slice(&uniform));
    }

    /// Replaces the background image, or removes it with `None`. The old one stays drawn
    /// underneath while the new one fades in over it (`bg_mix`).
    pub fn set_background(&mut self, image: Option<BgImage>) {
        if let Some(old) = self.bg.take() {
            self.bg_prev = Some(old);
        }
        let Some(img) = image.filter(BgImage::is_valid) else {
            return;
        };
        let (w, h) = (img.width, img.height);
        let plane = |label, w: u32, h: u32, format, bytes: u32, data: &[u8]| {
            let size = wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            };
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.queue.write_texture(
                texture.as_image_copy(),
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes * w),
                    rows_per_image: Some(h),
                },
                size,
            );
            texture.create_view(&wgpu::TextureViewDescriptor::default())
        };
        let (cw, ch) = BgImage::chroma_size(w, h);
        let luma = plane(
            "background luma",
            w,
            h,
            wgpu::TextureFormat::R8Unorm,
            1,
            &img.luma,
        );
        let chroma = plane(
            "background chroma",
            cw,
            ch,
            wgpu::TextureFormat::Rg8Unorm,
            2,
            &img.chroma,
        );
        // Small blurred copies to fade into on the idle screen: a few reads a pixel at any blur.
        let (sw, sh) = blurred_size(w, h);
        let luma_blur = plane(
            "background luma blurred",
            sw,
            sh,
            wgpu::TextureFormat::R8Unorm,
            1,
            &img.luma_blur,
        );
        let chroma_blur = plane(
            "background chroma blurred",
            sw,
            sh,
            wgpu::TextureFormat::Rg8Unorm,
            2,
            &img.chroma_blur,
        );
        // Each layer has its own uniform: its crop depends on its own aspect.
        let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("background"),
            size: (BG_UNIFORM_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("background"),
            layout: &self.bg_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&luma),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.bg_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&chroma),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&luma_blur),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&chroma_blur),
                },
            ],
        });
        let disc_uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("disc"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let disc_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("disc"),
            layout: &self.bg_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: disc_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&luma),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.bg_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&chroma),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&luma_blur),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&chroma_blur),
                },
            ],
        });
        self.bg = Some(BgLayer {
            bind_group,
            aspect: w as f32 / h as f32,
            uniform,
            alpha: 1.0,
            disc_bind_group,
            disc_uniform,
        });
    }

    /// The present modes this renderer can do, in the settings' order (vsync always).
    pub fn present_choices(&self) -> Vec<PresentChoice> {
        let to_wgpu = |p: PresentChoice| match p {
            PresentChoice::Mailbox => wgpu::PresentMode::Mailbox,
            PresentChoice::Immediate => wgpu::PresentMode::Immediate,
            PresentChoice::Fifo => wgpu::PresentMode::Fifo,
        };
        PresentChoice::ALL
            .into_iter()
            .filter(|&p| p == PresentChoice::Fifo || self.supported_modes.contains(&to_wgpu(p)))
            .collect()
    }

    /// Applies a present mode, falling back toward vsync if the compositor lacks it.
    pub fn set_present(&mut self, want: PresentChoice) {
        let order: &[PresentChoice] = match want {
            PresentChoice::Mailbox => &[
                PresentChoice::Mailbox,
                PresentChoice::Immediate,
                PresentChoice::Fifo,
            ],
            PresentChoice::Immediate => &[
                PresentChoice::Immediate,
                PresentChoice::Mailbox,
                PresentChoice::Fifo,
            ],
            PresentChoice::Fifo => &[PresentChoice::Fifo],
        };
        let to_wgpu = |p: PresentChoice| match p {
            PresentChoice::Mailbox => wgpu::PresentMode::Mailbox,
            PresentChoice::Immediate => wgpu::PresentMode::Immediate,
            PresentChoice::Fifo => wgpu::PresentMode::Fifo,
        };
        let chosen = order
            .iter()
            .copied()
            .find(|p| self.supported_modes.contains(&to_wgpu(*p)))
            .unwrap_or(PresentChoice::Fifo);
        self.present = chosen;
        self.config.present_mode = to_wgpu(chosen);
        self.config.desired_maximum_frame_latency = self.frame_latency();
        self.configure();
    }

    /// Whether frames come fast enough to queue more of them (see `clock::FrameRate`).
    pub fn set_fast_frames(&mut self, fast: bool) {
        if self.fast_frames != fast {
            self.fast_frames = fast;
            let latency = self.frame_latency();
            if self.config.desired_maximum_frame_latency != latency {
                self.config.desired_maximum_frame_latency = latency;
                self.configure();
            }
        }
    }

    /// One frame in flight for the uncapped modes keeps input-to-photon latency minimal. Very fast
    /// frames get more: a fullscreen window's images go straight to the screen and come back late,
    /// so with few of them each frame waits for one (8,500 fps instead of 14,000 on a 7900 XT),
    /// while a queued frame that fast costs a fraction of a millisecond.
    fn frame_latency(&self) -> u32 {
        swapchain_frame_latency(self.present, self.fast_frames)
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.configure();
    }

    /// Swaps in a surface for a new window (or drops it with `None` when the window goes away),
    /// keeping everything else on the GPU.
    pub fn set_surface(
        &mut self,
        surface: Option<wgpu::Surface<'static>>,
        width: u32,
        height: u32,
    ) {
        self.surface = surface;
        self.configured_latency = None;
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
        }
        self.configure();
    }

    fn configure(&mut self) {
        if self.surface.is_none() {
            self.configured_latency = None;
            return;
        }
        let latency = self.config.desired_maximum_frame_latency;
        if dx12_needs_surface_recreate(self.backend, self.configured_latency, latency)
            && let Some((instance, window)) = &self.surface_source
            && let Ok(next) = instance.create_surface(window.clone())
        {
            // Drop the old surface first so DXGI releases the existing IDXGISwapChain3 on
            // this HWND before `configure` creates a new one via CreateSwapChainForHwnd.
            self.surface = None;
            self.configured_latency = None;
            self.surface = Some(next);
        }
        if let Some(surface) = &self.surface {
            surface.configure(&self.device, &self.config);
            self.configured_latency = Some(latency);
        }
    }

    fn upload_font(&mut self) {
        upload_font_glyphs(
            &self.queue,
            &self.font_texture,
            self.font_custom_height,
            &mut self.font_revision,
        );
    }

    /// How much smaller the safe area draws the interface than the screen would: text picks its
    /// whole font pixels as if on the whole screen (`set_text_bias`), so it keeps its size.
    pub fn text_bias(&self) -> f32 {
        self.size().1 as f32 / self.game_size().1.max(1) as f32
    }

    /// Render pixels per virtual unit for crisp text (`set_text_grid`) when drawing at half
    /// resolution.
    pub fn text_grid(&self) -> Option<f32> {
        // A phone keeps this text with Half resolution off too: at its exact size it's unreadable.
        let scale = if crate::mobile::active() {
            2
        } else {
            self.pixel_scale
        };
        (scale > 1).then(|| (self.game_size().1 / scale).max(1) as f32 / VIRTUAL_HEIGHT)
    }

    pub fn art_grid(&self) -> f32 {
        (self.game_size().1 / self.pixel_scale).max(1) as f32 / VIRTUAL_HEIGHT
    }

    /// Where the game goes, if not on all of the screen. Only a place on the screen as it is now:
    /// one left over from another size would draw outside it.
    fn placed(&self) -> Option<[u32; 4]> {
        self.letterbox.filter(|&[x, y, w, h]| {
            w > 0 && h > 0 && x + w <= self.config.width && y + h <= self.config.height
        })
    }

    /// The game in pixels: the screen, or its part of it.
    pub fn size(&self) -> (u32, u32) {
        self.placed()
            .map_or((self.config.width, self.config.height), |[_, _, w, h]| {
                (w, h)
            })
    }

    /// The interface's part of the screen: the safe area, or all of the game's.
    fn safe_rect(&self) -> [u32; 4] {
        let (w, h) = self.size();
        self.safe
            .filter(|&[x, y, sw, sh]| sw > 0 && sh > 0 && x + sw <= w && y + sh <= h)
            .unwrap_or([0, 0, w, h])
    }

    /// The size the interface is laid out for, in pixels.
    pub fn game_size(&self) -> (u32, u32) {
        let [_, _, w, h] = self.safe_rect();
        (w, h)
    }

    /// Canvas width in virtual units.
    pub fn virtual_width(&self) -> f32 {
        let (w, h) = self.game_size();
        VIRTUAL_HEIGHT * w as f32 / h.max(1) as f32
    }

    /// Waits for a swapchain image. Under vsync this is where the frame may block, so callers
    /// should sample the game clock only after it returns.
    pub fn acquire(&mut self) -> Option<wgpu::SurfaceTexture> {
        if std::mem::take(&mut self.reconfigure) {
            self.configure();
        }
        match self.surface.as_ref()?.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => Some(f),
            // Still drawable, but the window changed under it (resized, moved to another screen):
            // this one is used, the next comes in the right size.
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                self.reconfigure = true;
                Some(f)
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.configure();
                None
            }
            _ => None,
        }
    }

    /// Draws `shapes` into an acquired frame and presents it; with `capture`, also returns the
    /// frame as tightly packed RGB.
    /// `clips`: shape ranges clipped to rects given as fractions of the interface's area
    /// (x, y, w, h), so notes can't spill outside the playfield. `opaque`: a shape that hides the
    /// background under its rect.
    pub fn submit(
        &mut self,
        frame: wgpu::SurfaceTexture,
        shapes: &[Shape],
        clear: [f64; 3],
        capture: bool,
        clips: Vec<(std::ops::Range<usize>, [f32; 4])>,
        opaque: Option<(usize, [f32; 4])>,
    ) -> Option<(u32, u32, Vec<u8>)> {
        self.submit_to(
            Output::Surface(frame),
            shapes,
            clear,
            capture,
            clips,
            opaque,
        )
    }

    fn submit_to(
        &mut self,
        frame: Output,
        shapes: &[Shape],
        clear: [f64; 3],
        capture: bool,
        clips: Vec<(std::ops::Range<usize>, [f32; 4])>,
        opaque: Option<(usize, [f32; 4])>,
    ) -> Option<(u32, u32, Vec<u8>)> {
        // What the shapes are drawn at: the game's size, or half of it to be scaled up after. Either
        // goes through an image of its own to get to its place on a black screen.
        self.upload_font();
        let (shapes, new_capacity) =
            clamp_shapes_and_capacity(shapes, self.shape_limit(), self.capacity);
        let place = self.placed();
        let scaled = self.pixel_scale > 1 || place.is_some();
        let (gw, gh) = self.size();
        let (w, h) = (
            (gw / self.pixel_scale).max(1),
            (gh / self.pixel_scale).max(1),
        );
        // A glitching frame takes the same way, for the upscale to take it apart; once it's over
        // nothing else wants that image.
        let glitch = self.glitch;
        let through_image = scaled || glitch.is_some();
        if through_image {
            self.ensure_low(w, h);
        } else {
            self.low = None;
        }
        // Clipped shape ranges (rects as fractions of the screen) -> pixel scissors, in order,
        // without overlaps.
        let clips: Vec<(std::ops::Range<usize>, [f32; 4])> = clips
            .into_iter()
            .filter(|(range, _)| range.start < range.end && range.end <= shapes.len())
            .collect();
        // The interface's rect in the image drawn to.
        let [ax, ay, aw, ah] = self.safe_rect().map(|v| (v / self.pixel_scale) as f32);
        let clip: Vec<(std::ops::Range<usize>, [u32; 4])> = flatten_clips(clips)
            .into_iter()
            .map(|(range, r)| {
                // Nothing of it shows (an inner clip outside its outer one): no size, not drawn.
                if r[2] <= 0.0 || r[3] <= 0.0 {
                    return (range, [0; 4]);
                }
                (range, scissor([ax, ay, aw, ah], r, [w, h]))
            })
            .collect();
        if new_capacity > self.capacity {
            self.capacity = new_capacity;
            self.instances = Self::make_instance_buffer(&self.device, self.capacity);
        }
        let globals = Globals::new([w as f32, h as f32], ah / VIRTUAL_HEIGHT, [ax, ay]);
        write_counted(&self.queue, &self.globals, bytemuck::bytes_of(&globals));
        if self.bg_mix >= 1.0 {
            self.bg_prev = None;
        }
        // The old background stays opaque under the new one (or fades out if there's none).
        let mix = self.bg_mix.clamp(0.0, 1.0);
        let prev_alpha = if self.bg.is_some() { 1.0 } else { 1.0 - mix };
        // Song select's ground drawn by the background itself where that looks the same: one
        // screen of pixels less.
        let bottom = match (&self.bg_prev, &self.bg) {
            _ if self.bg_brightness <= 0.0 => None,
            (Some(_), _) => Some(prev_alpha),
            (None, Some(_)) => Some(mix),
            (None, None) => None,
        };
        let cut: Vec<std::ops::Range<usize>> = clip
            .iter()
            .map(|(r, _)| r.clone())
            .chain(self.blur.as_ref().map(|(r, _)| r.clone()))
            .collect();
        let fold = foldable_ground(
            shapes,
            bottom,
            &cut,
            opaque.map(|(i, _)| i),
            self.disc.is_some() || glitch.is_some(),
        );
        self.folded_ground = fold;
        let ground = fold.map_or([0.0; 12], |i| {
            let sh = &shapes[i];
            let ppu = ah / VIRTUAL_HEIGHT;
            let [x, y] = [ax + sh.center[0] * ppu, ay + sh.center[1] * ppu];
            let [hw, hh] = [sh.half[0] * ppu, sh.half[1] * ppu];
            [
                sh.fill[0],
                sh.fill[1],
                sh.fill[2],
                sh.fill[3],
                sh.border[3],
                0.0,
                0.0,
                0.0,
                x - hw,
                y - hh,
                x + hw,
                y + hh,
            ]
        });
        if !shapes.is_empty() {
            self.upload_shapes(shapes, fold);
        }
        let screen = w as f32 / h.max(1) as f32;
        // Leaning with the pointer: drawn as much closer as it can lean, moved by the lean.
        let [px, py, room] = self.bg_pan;
        let lean_zoom = 1.0 / (1.0 - 2.0 * room.max(0.0) / VIRTUAL_HEIGHT).max(0.5);
        let pan = [px / (screen * VIRTUAL_HEIGHT), py / VIRTUAL_HEIGHT];
        // A new picture comes in a little closer, easing to its place as it fades in.
        let arrive = 1.0 + self.bg_arrive * (1.0 - mix).powi(3);
        for (layer, alpha, zoom) in [
            (&mut self.bg_prev, prev_alpha, lean_zoom),
            (&mut self.bg, mix, lean_zoom * arrive),
        ] {
            if let Some(l) = layer {
                // "Cover" fit: crop the image's long side so it fills the screen without stretching.
                let (u, v) = if l.aspect > screen {
                    (screen / l.aspect, 1.0)
                } else {
                    (1.0, l.aspect / screen)
                };
                let [u0, v0, u1, v1] = bg_window(u, v, zoom, pan);
                let mut uniform = [0.0f32; BG_UNIFORM_FLOATS];
                uniform[..8].copy_from_slice(&[
                    u0,
                    v0,
                    u1,
                    v1,
                    self.bg_brightness,
                    alpha,
                    self.bg_blur.clamp(0.0, 1.0),
                    0.0,
                ]);
                uniform[8..].copy_from_slice(&ground);
                write_counted(&self.queue, &l.uniform, bytemuck::cast_slice(&uniform));
                l.alpha = alpha;
            }
        }
        self.write_disc();
        // Shapes to draw through the blur: drawn and blurred first, put in their place after.
        let blur = self
            .blur
            .take()
            .filter(|(r, s)| r.start < r.end && r.end <= shapes.len() && *s > 0.0)
            .map(|(r, s)| (r.start as u32..r.end as u32, s));
        if blur.is_some() {
            self.ensure_blur(w, h);
        }
        // The pixels wholly inside the opaque rect (its anti-aliased edge still shows what is
        // under it).
        let hole = opaque.and_then(|(_, [x, y, rw, rh])| {
            let (sw, sh) = (w as f32, h as f32);
            let (x0, y0) = ((ax + x * aw).ceil() + 1.0, (ay + y * ah).ceil() + 1.0);
            let (x1, y1) = (
                (ax + (x + rw) * aw).floor() - 1.0,
                (ay + (y + rh) * ah).floor() - 1.0,
            );
            let (x0, y0, x1, y1) = (x0.max(0.0), y0.max(0.0), x1.min(sw), y1.min(sh));
            (x1 > x0 && y1 > y0).then_some([x0 as u32, y0 as u32, x1 as u32, y1 as u32])
        });
        let opaque_shape = hole
            .and(opaque)
            .and_then(|(i, _)| u32::try_from(i).ok())
            .filter(|&i| (i as usize) < shapes.len());
        if let Some(t) = &mut self.gpu_timer {
            t.begin(&self.device);
        }
        let view = frame.view();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        if let Some((range, strength)) = &blur {
            self.encode_blur(&mut encoder, range.clone(), *strength, ah / VIRTUAL_HEIGHT);
        }
        let timer = self.gpu_timer.as_ref();
        let into = Target {
            size: (w, h),
            clips: &clip,
            hole,
            opaque_shape,
            blur: blur.map(|(r, _)| r),
        };
        match self.low.as_ref().filter(|_| through_image) {
            Some(low) => {
                self.encode_pass(
                    &mut encoder,
                    &low.view,
                    false,
                    shapes.len(),
                    clear,
                    &into,
                    timer.and_then(|t| t.writes(true, false)),
                );
                let origin = place.map_or([0, 0], |[x, y, ..]| [x, y]);
                let round = if place.is_some() { [0.0; 3] } else { clear };
                let [strength, look] = glitch.unwrap_or_default();
                let uniform = [
                    origin[0] as f32,
                    origin[1] as f32,
                    self.pixel_scale as f32,
                    0.0,
                    strength,
                    look,
                    0.0,
                    0.0,
                ];
                write_counted(&self.queue, &low.place, bytemuck::cast_slice(&uniform));
                self.encode_upscale(
                    &mut encoder,
                    &view,
                    low,
                    origin,
                    self.pixel_scale,
                    round,
                    false,
                    timer.and_then(|t| t.writes(false, true)),
                );
            }
            None => self.encode_pass(
                &mut encoder,
                &view,
                false,
                shapes.len(),
                clear,
                &into,
                timer.and_then(|t| t.writes(true, true)),
            ),
        }
        if let Some(t) = timer {
            t.resolve(&mut encoder);
        }

        // Screenshots are taken at the size the frame was drawn at.
        let readback = capture.then(|| {
            let target = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("capture"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
            // A glitching frame is saved as it's shown, when the image is the screen's size.
            match self.low.as_ref().filter(|_| glitch.is_some() && !scaled) {
                Some(low) => self.encode_upscale(
                    &mut encoder,
                    &target_view,
                    low,
                    [0, 0],
                    1,
                    clear,
                    true,
                    None,
                ),
                None => self.encode_pass(
                    &mut encoder,
                    &target_view,
                    true,
                    shapes.len(),
                    clear,
                    &into,
                    None,
                ),
            }
            let bpr = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("capture"),
                size: (bpr * h) as u64,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                target.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(bpr),
                        rows_per_image: None,
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            (buf, bpr)
        });
        self.queue.submit([encoder.finish()]);
        if let Some(t) = &mut self.gpu_timer {
            t.submitted();
        }
        frame.present(&self.queue);

        let (buf, bpr) = readback?;
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .ok()?;
        let padded_rows = buf.slice(..).get_mapped_range().ok()?;
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for row in padded_rows.chunks_exact(bpr as usize) {
            for px in row[..(w * 4) as usize].as_chunks::<4>().0 {
                rgb.extend_from_slice(&px[..3]);
            }
        }
        Some((w, h, rgb))
    }

    /// Renders shapes (with the background) into an offscreen `w` x `h` image and reads it back as
    /// RGBA rows. `clips` are rects as fractions of the image. Used for video frames.
    pub fn render_offscreen(
        &mut self,
        shapes: &[Shape],
        clips: &[(std::ops::Range<usize>, [f32; 4])],
        w: u32,
        h: u32,
        clear: [f64; 3],
    ) -> Option<Vec<u8>> {
        self.upload_font();
        let (shapes, new_capacity) =
            clamp_shapes_and_capacity(shapes, self.shape_limit(), self.capacity);
        let clips: Vec<(std::ops::Range<usize>, [f32; 4])> = clips
            .iter()
            .filter(|(range, _)| range.start < range.end && range.end <= shapes.len())
            .cloned()
            .collect();
        let clip: Vec<(std::ops::Range<usize>, [u32; 4])> = flatten_clips(clips)
            .into_iter()
            .map(|(range, r)| {
                if r[2] <= 0.0 || r[3] <= 0.0 {
                    return (range.clone(), [0; 4]);
                }
                let area = [0.0, 0.0, w as f32, h as f32];
                (range.clone(), scissor(area, r, [w, h]))
            })
            .collect();
        if new_capacity > self.capacity {
            self.capacity = new_capacity;
            self.instances = Self::make_instance_buffer(&self.device, self.capacity);
        }
        let globals = Globals::new([w as f32, h as f32], h as f32 / VIRTUAL_HEIGHT, [0.0; 2]);
        write_counted(&self.queue, &self.globals, bytemuck::bytes_of(&globals));
        if !shapes.is_empty() {
            self.upload_shapes(shapes, None);
        }
        let screen = w as f32 / h.max(1) as f32;
        if let Some(l) = &mut self.bg {
            let (u, v) = if l.aspect > screen {
                (screen / l.aspect, 1.0)
            } else {
                (1.0, l.aspect / screen)
            };
            // No ground of its own: here its shape draws it (`upload_shapes` with nothing hidden).
            let mut uniform = [0.0f32; BG_UNIFORM_FLOATS];
            uniform[..8].copy_from_slice(&[
                (1.0 - u) / 2.0,
                (1.0 - v) / 2.0,
                (1.0 + u) / 2.0,
                (1.0 + v) / 2.0,
                self.bg_brightness,
                1.0,
                0.0,
                0.0,
            ]);
            write_counted(&self.queue, &l.uniform, bytemuck::cast_slice(&uniform));
            l.alpha = 1.0;
        }
        self.write_disc();
        // Only the current background (no cross-fade) in a video frame.
        let prev = self.bg_prev.take();
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.encode_pass(
            &mut encoder,
            &view,
            true,
            shapes.len(),
            clear,
            &Target {
                size: (w, h),
                clips: &clip,
                hole: None,
                opaque_shape: None,
                blur: None,
            },
            None,
        );
        self.bg_prev = prev;
        let bpr = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("offscreen"),
            size: (bpr * h) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .ok()?;
        let padded_rows = buf.slice(..).get_mapped_range().ok()?;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in padded_rows.chunks_exact(bpr as usize) {
            rgba.extend_from_slice(&row[..(w * 4) as usize]);
        }
        Some(rgba)
    }

    /// The blur's images for an image `width` x `height` (`BlurFx`).
    fn ensure_blur(&mut self, width: u32, height: u32) {
        if self
            .blur_fx
            .as_ref()
            .is_some_and(|b| b.size == (width, height))
        {
            return;
        }
        let image = |label: &str, (w, h): (u32, u32)| {
            self.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    // The screen's format, so the shape pipeline draws into it.
                    format: self.config.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let sharp = image("blur sharp", (width, height));
        let mut halves = Vec::new();
        let mut size = (width, height);
        for _ in 0..BLUR_HALVINGS {
            size = (size.0.div_ceil(2).max(1), size.1.div_ceil(2).max(1));
            halves.push((image("blur half", size), size));
        }
        let across = image("blur across", size);
        let uniforms = [0, 1, 2].map(|_| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("blur"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let group = |a: &wgpu::TextureView, b: &wgpu::TextureView, u: &wgpu::Buffer| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("blur"),
                layout: &self.blur_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(a),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(b),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.bg_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: u.as_entire_binding(),
                    },
                ],
            })
        };
        let mut down = Vec::new();
        let mut from = &sharp;
        for (half, _) in &halves {
            down.push(group(from, from, &uniforms[2]));
            from = half;
        }
        let last = &halves[halves.len() - 1].0;
        let gauss = [
            group(last, last, &uniforms[0]),
            group(&across, &across, &uniforms[1]),
        ];
        let composite = group(&sharp, last, &uniforms[2]);
        self.blur_fx = Some(BlurFx {
            size: (width, height),
            sharp,
            halves,
            across,
            down,
            gauss,
            composite,
            uniforms,
        });
    }

    /// Draws shapes `range` (in the instance buffer) into the blur's sharp image, then halves
    /// and blurs it, `ROUTES_BLUR` units (`ppu` pixels each) soft, for `encode_pass` to put in
    /// their place `strength` of the way from sharp to blurred.
    fn encode_blur(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        range: std::ops::Range<u32>,
        strength: f32,
        ppu: f32,
    ) {
        let Some(fx) = &self.blur_fx else { return };
        let (last, small) = &fx.halves[fx.halves.len() - 1];
        let div = fx.size.1 as f32 / small.1.max(1) as f32;
        let [across, up] = gauss_steps(*small, div, ROUTES_BLUR * ppu);
        write_counted(&self.queue, &fx.uniforms[0], bytemuck::cast_slice(&across));
        write_counted(&self.queue, &fx.uniforms[1], bytemuck::cast_slice(&up));
        write_counted(
            &self.queue,
            &fx.uniforms[2],
            bytemuck::cast_slice(&[strength.clamp(0.0, 1.0), 0.0, 0.0, 0.0]),
        );
        let begin = blur_pass;
        {
            let mut pass = begin(encoder, &fx.sharp);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.instances.slice(..));
            pass.draw(0..SHAPE_VERTICES, range);
        }
        for ((half, _), group) in fx.halves.iter().zip(&fx.down) {
            let mut pass = begin(encoder, half);
            pass.set_pipeline(&self.blur_down);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        for (view, group) in [(&fx.across, &fx.gauss[0]), (last, &fx.gauss[1])] {
            let mut pass = begin(encoder, view);
            pass.set_pipeline(&self.blur_gauss);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// (Re)creates the half-resolution image when the screen size changed.
    fn ensure_low(&mut self, width: u32, height: u32) {
        if self
            .low
            .as_ref()
            .is_some_and(|l| (l.width, l.height) == (width, height))
        {
            return;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("half resolution"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // The screen's format, so the same pipelines draw into it.
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let place = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("upscale place"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("half resolution"),
            layout: &self.upscale_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: place.as_entire_binding(),
                },
            ],
        });
        self.low = Some(LowRes {
            view,
            bind_group,
            place,
            width,
            height,
        });
    }

    /// Puts the image on the screen at `origin`, `scale` times its size exactly. What it doesn't
    /// cover (an odd last row or column of the screen, a letterbox's bars) keeps `clear`.
    #[allow(clippy::too_many_arguments)]
    fn encode_upscale(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        low: &LowRes,
        origin: [u32; 2],
        scale: u32,
        clear: [f64; 3],
        capture: bool,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("upscale"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: clear[0],
                        g: clear[1],
                        b: clear[2],
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            timestamp_writes,
            ..Default::default()
        });
        pass.set_viewport(
            origin[0] as f32,
            origin[1] as f32,
            (low.width * scale) as f32,
            (low.height * scale) as f32,
            0.0,
            1.0,
        );
        pass.set_pipeline(if capture {
            &self.upscale_capture
        } else {
            &self.upscale_pipeline
        });
        pass.set_bind_group(0, &low.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Draws the background and shapes into `view`, which is `size` pixels.
    #[allow(clippy::too_many_arguments)]
    fn encode_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        capture: bool,
        count: usize,
        clear: [f64; 3],
        target: &Target,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites>,
    ) {
        let size = target.size;
        let layers: Vec<&BgLayer> = if self.bg_brightness > 0.0 {
            [&self.bg_prev, &self.bg].into_iter().flatten().collect()
        } else {
            Vec::new()
        };
        // A background layer always covers the whole target: under an opaque one, clearing first
        // would only cost a full-screen write.
        let load = if layers.first().is_some_and(|l| l.alpha >= 1.0) {
            // SAFETY: the opaque layer writes every pixel before anything reads them.
            wgpu::LoadOp::DontCare(unsafe { wgpu::LoadOpDontCare::enabled() })
        } else {
            wgpu::LoadOp::Clear(wgpu::Color {
                r: clear[0],
                g: clear[1],
                b: clear[2],
                a: 1.0,
            })
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            timestamp_writes,
            ..Default::default()
        });
        // The background around the hole (bands above and below it, and beside it), or all of it.
        let (w, h) = size;
        let bands: Vec<[u32; 4]> = match target.hole {
            Some([x0, y0, x1, y1]) => [
                [0, 0, w, y0],
                [0, y1, w, h - y1],
                [0, y0, x0, y1 - y0],
                [x1, y0, w - x1, y1 - y0],
            ]
            .into_iter()
            .filter(|r| r[2] > 0 && r[3] > 0)
            .collect(),
            None => vec![[0, 0, w, h]],
        };
        for layer in &layers {
            let opaque = layer.alpha >= 1.0;
            pass.set_pipeline(&self.bg_pipelines[capture as usize][opaque as usize]);
            pass.set_bind_group(0, &layer.bind_group, &[]);
            for &[x, y, bw, bh] in &bands {
                pass.set_scissor_rect(x, y, bw, bh);
                pass.draw(0..4, 0..1);
            }
        }
        if !layers.is_empty() {
            pass.set_scissor_rect(0, 0, w, h);
        }
        if let (Some(_), Some(l)) = (self.disc, &self.bg) {
            pass.set_pipeline(&self.disc_pipelines[capture as usize]);
            pass.set_bind_group(0, &l.disc_bind_group, &[]);
            pass.draw(0..4, 0..1);
        }
        let shapes = |pass: &mut wgpu::RenderPass<'_>| {
            pass.set_pipeline(if capture {
                &self.capture_pipeline
            } else {
                &self.pipeline
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.instances.slice(..));
        };
        shapes(&mut pass);
        // Unclipped runs between the clipped ranges.
        let mut runs: Vec<(std::ops::Range<u32>, Option<[u32; 4]>)> = Vec::new();
        let mut at = 0u32;
        for (range, [x, y, w, h]) in target.clips {
            if (range.start as u32) > at {
                runs.push((at..range.start as u32, None));
            }
            at = range.end as u32;
            if *w == 0 || *h == 0 {
                continue;
            }
            runs.push((range.start as u32..range.end as u32, Some([*x, *y, *w, *h])));
        }
        if (count as u32) > at {
            runs.push((at..count as u32, None));
        }
        let draw_plain =
            |pass: &mut wgpu::RenderPass<'_>, span: std::ops::Range<u32>, cut: Option<[u32; 4]>| {
                if span.start >= span.end {
                    return;
                }
                if let Some([x, y, w, h]) = cut {
                    pass.set_scissor_rect(x, y, w, h);
                }
                pass.draw(0..SHAPE_VERTICES, span);
                if cut.is_some() {
                    pass.set_scissor_rect(0, 0, size.0, size.1);
                }
            };
        let draw = |pass: &mut wgpu::RenderPass<'_>,
                    span: std::ops::Range<u32>,
                    cut: Option<[u32; 4]>| {
            if span.start >= span.end {
                return;
            }
            if let (Some(oi), Some([hx0, hy0, hx1, hy1])) = (target.opaque_shape, target.hole)
                && span.contains(&oi)
            {
                let [ox, oy, ow, oh] = cut.unwrap_or([0, 0, size.0, size.1]);
                let (ox1, oy1) = (ox + ow, oy + oh);
                let (ix0, iy0, ix1, iy1) = (hx0.max(ox), hy0.max(oy), hx1.min(ox1), hy1.min(oy1));
                if ix1 > ix0 && iy1 > iy0 {
                    draw_plain(pass, span.start..oi, cut);
                    // Keep blending on the 1px anti-aliased edge bands around `hole`.
                    for [bx, by, bw, bh] in [
                        [ox, oy, ow, iy0 - oy],
                        [ox, iy1, ow, oy1 - iy1],
                        [ox, iy0, ix0 - ox, iy1 - iy0],
                        [ix1, iy0, ox1 - ix1, iy1 - iy0],
                    ] {
                        if bw > 0 && bh > 0 {
                            pass.set_scissor_rect(bx, by, bw, bh);
                            pass.draw(0..SHAPE_VERTICES, oi..oi + 1);
                        }
                    }
                    // Draw the opaque interior without framebuffer read-modify-write blending.
                    pass.set_pipeline(if capture {
                        &self.capture_opaque_pipeline
                    } else {
                        &self.opaque_pipeline
                    });
                    pass.set_scissor_rect(ix0, iy0, ix1 - ix0, iy1 - iy0);
                    pass.draw(0..SHAPE_VERTICES, oi..oi + 1);
                    shapes(pass);
                    pass.set_scissor_rect(0, 0, size.0, size.1);
                    draw_plain(pass, oi + 1..span.end, cut);
                    return;
                }
            }
            draw_plain(pass, span, cut);
        };
        // The blurred shapes aren't drawn themselves: their blurred image goes where they start.
        let blur = target.blur.clone().zip(self.blur_fx.as_ref());
        let (from, to) = blur
            .as_ref()
            .map_or((u32::MAX, u32::MAX), |(r, _)| (r.start, r.end));
        let mut composite = blur.as_ref().map(|(_, fx)| &fx.composite);
        let mut put_blur = |pass: &mut wgpu::RenderPass<'_>| {
            if let Some(group) = composite.take() {
                pass.set_pipeline(&self.blur_composite[capture as usize]);
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..3, 0..1);
                shapes(pass);
            }
        };
        for (span, cut) in runs {
            draw(&mut pass, span.start..span.end.min(from), cut);
            if span.end > from {
                put_blur(&mut pass);
            }
            draw(&mut pass, span.start.max(to)..span.end, cut);
        }
        put_blur(&mut pass);
    }
}

/// A clip rect (`r`, fractions of `area`: `[x, y, w, h]` in pixels of a `size` image) as a
/// scissor in whole pixels, rounded in: never past its edges (rounded out, what it clips, a lane's
/// notes against its tile's edge, stuck out by up to a pixel either side). At least 1 pixel.
fn scissor(area: [f32; 4], r: [f32; 4], [w, h]: [u32; 2]) -> [u32; 4] {
    // Float noise on an exact pixel edge isn't a pixel in.
    const EPS: f32 = 1e-3;
    let span = |o: f32, len: f32, from: f32, size: f32, limit: f32| {
        let a = (o + from * len - EPS).ceil().clamp(0.0, limit - 1.0);
        let b = (o + (from + size) * len + EPS)
            .floor()
            .clamp(a + 1.0, limit);
        (a as u32, (b - a) as u32)
    };
    let (x, cw) = span(area[0], area[2], r[0], r[2], w as f32);
    let (y, ch) = span(area[1], area[3], r[1], r[3], h as f32);
    [x, y, cw, ch]
}

#[cfg(test)]
mod scissor_tests {
    use super::scissor;

    #[test]
    fn a_clip_is_rounded_in_to_whole_pixels_never_past_its_edges() {
        let screen = [0.0, 0.0, 1000.0, 500.0];
        // 100.4 .. 200.6 across, 50.5 .. 150.5 down: 101..200 and 51..150.
        let r = [0.1004, 0.101, 0.1002, 0.2];
        assert_eq!(scissor(screen, r, [1000, 500]), [101, 51, 99, 99]);
        // On whole pixels: exactly them, float noise or not.
        let r = [0.1, 0.1, 0.2, 0.2];
        assert_eq!(scissor(screen, r, [1000, 500]), [100, 50, 200, 100]);
        // In an interface area inset in the image (a letterbox), from its corner.
        let inset = [20.0, 10.0, 960.0, 480.0];
        assert_eq!(
            scissor(inset, [0.5, 0.5, 0.25, 0.25], [1000, 500]),
            [500, 250, 240, 120]
        );
        // Thinner than a pixel, or off the image: still a pixel, on it.
        assert_eq!(
            scissor(screen, [0.5004, 0.0, 0.0001, 1.0], [1000, 500])[2],
            1
        );
        let off = scissor(screen, [1.2, 0.0, 0.1, 1.0], [1000, 500]);
        assert!(off[0] + off[2] <= 1000, "{off:?}");
    }
}

/// Clipped shape ranges (rects as fractions of the screen) as one list in order with no
/// overlaps, as the draw takes them: where ranges nest (a glitch's slices inside the playfield's
/// frame), shapes are clipped to every rect over them, and the rest of the outer range keeps the
/// outer rect alone. Overlapping ranges after the first used to be dropped, so in a framed
/// playfield (a play area smaller than the screen) each slice drew its whole copy of the lane
/// unclipped, and the last one covered the notes.
fn flatten_clips(
    clips: Vec<(std::ops::Range<usize>, [f32; 4])>,
) -> Vec<(std::ops::Range<usize>, [f32; 4])> {
    let clips: Vec<_> = clips.into_iter().filter(|(r, _)| r.start < r.end).collect();
    let mut cuts: Vec<usize> = clips.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<(std::ops::Range<usize>, [f32; 4])> = Vec::new();
    for pair in cuts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let rect = clips
            .iter()
            .filter(|(r, _)| r.start <= a && r.end >= b)
            .map(|(_, c)| *c)
            .reduce(intersect);
        let Some(rect) = rect else { continue };
        match out.last_mut() {
            Some((r, c)) if r.end == a && *c == rect => r.end = b,
            _ => out.push((a..b, rect)),
        }
    }
    out
}

/// The part of clip rect `a` (x, y, w, h) inside `b`; empty (zero size) when they don't meet.
fn intersect(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (x0, y0) = (a[0].max(b[0]), a[1].max(b[1]));
    let (x1, y1) = (
        (a[0] + a[2]).min(b[0] + b[2]),
        (a[1] + a[3]).min(b[1] + b[3]),
    );
    [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
}

/// How many shapes fit in a buffer of `bytes`.
fn limit_of(bytes: u64) -> usize {
    (bytes / std::mem::size_of::<Shape>() as u64) as usize
}

/// Clamps `shapes` to the GPU instance buffer `limit` and returns the required buffer capacity.
fn clamp_shapes_and_capacity(shapes: &[Shape], limit: usize, capacity: usize) -> (&[Shape], usize) {
    let shapes = &shapes[..shapes.len().min(limit)];
    let capacity = if shapes.len() > capacity {
        shapes.len().next_power_of_two().min(limit)
    } else {
        capacity
    };
    (shapes, capacity)
}

/// Validates and, if needed, scales a skin atlas down to fit within `max_dim`.
/// Sprite UVs are normalized (0..1), so scaling the full atlas preserves every sprite rect.
fn fit_atlas_rgba<'a>(
    width: u32,
    height: u32,
    rgba: &'a [u8],
    max_dim: u32,
) -> (u32, u32, std::borrow::Cow<'a, [u8]>) {
    const EMPTY: [u8; 4] = [0; 4];
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    if width == 0 || height == 0 || max_dim == 0 || expected != Some(rgba.len()) {
        return (1, 1, std::borrow::Cow::Borrowed(&EMPTY));
    }
    if width <= max_dim && height <= max_dim {
        return (width, height, std::borrow::Cow::Borrowed(rgba));
    }
    let scale = max_dim as f64 / width.max(height) as f64;
    let nw = ((width as f64 * scale).round() as u32).clamp(1, max_dim);
    let nh = ((height as f64 * scale).round() as u32).clamp(1, max_dim);
    if let Some(src) = image::RgbaImage::from_raw(width, height, rgba.to_vec()) {
        let resized = image::imageops::resize(&src, nw, nh, image::imageops::FilterType::Triangle);
        return (nw, nh, std::borrow::Cow::Owned(resized.into_raw()));
    }
    (1, 1, std::borrow::Cow::Borrowed(&EMPTY))
}

thread_local! {
    /// Render pixels per virtual unit when text snaps to whole pixels, else 0 (`set_text_grid`).
    static TEXT_GRID: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    static ART_GRID: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    static ART_ORIGIN: std::cell::Cell<[f32; 2]> = const { std::cell::Cell::new([0.0; 2]) };
    static TEXT_BIAS: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    /// How text sizes come out in the space being drawn (`Canvas::begin_space_sized`).
    static TEXT_SIZES: std::cell::Cell<TextSizes> = const { std::cell::Cell::new(TextSizes::SAME) };
}

/// How a space draws text (`Canvas::begin_space_sized`): text asked for at `size` comes out
/// `k * size + b` tall, centred on the line `size` takes; widths are measured as it comes out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSizes {
    pub k: f32,
    pub b: f32,
}

impl TextSizes {
    /// Text as asked for.
    pub const SAME: Self = Self { k: 1.0, b: 0.0 };
    /// The interface's own space (720 tall at scale 1) for what was drawn for the screen's 480:
    /// the rest is two thirds the size there, text less so. A caption (`style::text::CAPTION`,
    /// 6) is 9 units, as many pixels as before; body text (8) 10.5, a heading (12) 13.5 and the
    /// title (18) 18.
    pub const UI: Self = Self { k: 0.75, b: 4.5 };

    /// How tall text asked for at `size` comes out.
    pub fn shown(self, size: f32) -> f32 {
        if size > 0.0 {
            self.k * size + self.b
        } else {
            size
        }
    }

    /// The size to ask for so text comes out `shown` tall.
    pub fn asked(self, shown: f32) -> f32 {
        if shown > 0.0 {
            ((shown - self.b) / self.k).max(0.0)
        } else {
            shown
        }
    }
}

/// How tall text asked for at `size` comes out where it's drawn now (`TextSizes`).
pub fn shown_text_size(size: f32) -> f32 {
    TEXT_SIZES.with(std::cell::Cell::get).shown(size)
}

/// The size to ask for so text comes out `shown` tall where it's drawn now.
fn asked_text_size(shown: f32) -> f32 {
    TEXT_SIZES.with(std::cell::Cell::get).asked(shown)
}

/// Half resolution: text is laid on a grid of `px_per_unit` render pixels per virtual unit, each
/// font pixel a whole number of them (rounded up, so small text gets bigger) and each glyph on a
/// pixel boundary, so it stays crisp after the 2x scale. `None`: text at its exact size. Per
/// thread: the render thread sets it before building each frame.
pub fn set_text_grid(px_per_unit: Option<f32>) {
    TEXT_GRID.with(|g| g.set(px_per_unit.filter(|p| *p > 0.0).unwrap_or(0.0)));
}

/// Pixel art needs aligned edges even when text keeps its exact, unrounded size.
pub fn set_art_grid(px_per_unit: Option<f32>) {
    ART_GRID.with(|g| {
        g.set(
            px_per_unit
                .filter(|p| p.is_finite() && *p > 0.0)
                .unwrap_or(0.0),
        )
    });
    ART_ORIGIN.with(|o| o.set([0.0; 2]));
}

fn art_grid() -> f32 {
    let grid = ART_GRID.with(std::cell::Cell::get);
    if grid > 0.0 {
        grid
    } else {
        TEXT_GRID.with(std::cell::Cell::get)
    }
}

pub fn snap_art_position(position: [f32; 2]) -> [f32; 2] {
    let grid = art_grid();
    if grid <= 0.0 {
        return position;
    }
    let origin = ART_ORIGIN.with(std::cell::Cell::get);
    std::array::from_fn(|i| ((position[i] * grid + origin[i]).round() - origin[i]) / grid)
}

pub fn snap_art_delta(delta: f32) -> f32 {
    let grid = art_grid();
    if grid > 0.0 {
        (delta * grid).round() / grid
    } else {
        delta
    }
}

/// Unrounded on the art grid: a size rounded to whole screen pixels jumps (2 to 3 pixels is half
/// as big again) as the art scales. `Canvas::art_rect` aligns the edges instead.
pub fn art_pixel_size(want: f32) -> f32 {
    if ART_GRID.with(std::cell::Cell::get) > 0.0 {
        want
    } else {
        pixel_size(want)
    }
}

/// See `Renderer::text_bias`.
pub fn set_text_bias(bias: f32) {
    TEXT_BIAS.with(|b| b.set(bias));
}

fn text_units(s: &str, script: font::Script) -> usize {
    s.chars()
        .map(|ch| font::columns(font::index_for(ch, script)) + 1)
        .sum()
}

/// The client owns language selection; the glyph table accepts a script explicitly.
fn font_script() -> font::Script {
    if crate::lang::current().code() == "zh-CN" {
        font::Script::SimplifiedChinese
    } else {
        font::Script::Default
    }
}

/// One font pixel (in virtual units) of text asked for at `size` (`shown_text_size`).
fn font_px(size: f32) -> f32 {
    let size = shown_text_size(size);
    let grid = TEXT_GRID.with(std::cell::Cell::get);
    if grid > 0.0 {
        let bias = TEXT_BIAS.with(std::cell::Cell::get);
        // A hair of slack so 2.01 pixels stays 2.
        // On a phone the smallest text is two pixels to a font pixel: one can't be read.
        let least = if crate::mobile::active() { 2.0 } else { 1.0 };
        (size / 7.0 * grid * bias - 0.05).ceil().max(least) / grid
    } else {
        size / 7.0
    }
}

/// What the interface is drawn with apart from the canvas: the settings that change every
/// screen's look, and the music's beat.
///
/// The thread building a frame draws with the theme it started the frame with
/// (`set_frame_theme`, from `build_frame`), so frames built side by side (tests) each keep their
/// own. Other threads, and one before its first frame, see the configured accent and animations
/// (`set_accent`, `set_animations`: the window thread draws the pointer in the accent).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// The interface's accent: borders of what's selected, headings, sliders.
    pub accent: u32,
    /// UI animations (Settings -> Video). Off, every animation shows its end state.
    pub animations: bool,
    /// The Legacy menu setting: tabs along the top instead of the main menu.
    pub legacy_menu: bool,
    /// What's left of the music's beat (1 on it, falling to 0; `style::set_beat`).
    pub pulse: f32,
    /// How far into a kiai (0 to 1; `style::set_beat`).
    pub kiai: f32,
    /// Active seasonal theme for this frame (`season::resolve`).
    pub season: crate::season::Season,
    /// True on Dec 31 - Jan 2 while the New Year theme is active.
    pub new_year_greeting: bool,
}

impl Default for Theme {
    fn default() -> Theme {
        Theme {
            accent: DEFAULT_ACCENT,
            animations: true,
            legacy_menu: false,
            pulse: 0.0,
            kiai: 0.0,
            season: crate::season::Season::None,
            new_year_greeting: false,
        }
    }
}

thread_local! {
    /// The theme of the frame this thread is building (`set_frame_theme`).
    static FRAME_THEME: std::cell::Cell<Option<Theme>> = const { std::cell::Cell::new(None) };
}

/// This thread draws with `theme` from now on (`None`: with the configured accent and
/// animations, and no beat).
pub fn set_frame_theme(theme: Option<Theme>) {
    FRAME_THEME.with(|t| t.set(theme));
}

/// What this thread draws with.
pub fn theme() -> Theme {
    FRAME_THEME
        .with(std::cell::Cell::get)
        .unwrap_or_else(|| Theme {
            accent: ACCENT.load(std::sync::atomic::Ordering::Relaxed),
            animations: ANIMATIONS.load(std::sync::atomic::Ordering::Relaxed),
            ..Theme::default()
        })
}

/// Changes what this thread draws with for the rest of its frame.
pub fn edit_frame_theme(edit: impl FnOnce(&mut Theme)) {
    let mut t = theme();
    edit(&mut t);
    set_frame_theme(Some(t));
}

pub fn legacy_menu() -> bool {
    FRAME_THEME
        .with(std::cell::Cell::get)
        .is_some_and(|t| t.legacy_menu)
}

/// `v` moved onto the text grid (unchanged without one).
pub fn snap_to_grid(v: f32) -> f32 {
    let grid = TEXT_GRID.with(std::cell::Cell::get);
    if grid > 0.0 {
        (v * grid).round() / grid
    } else {
        v
    }
}

/// `want` (virtual units) as a whole number of screen pixels, so pixel art stays square and
/// even at any window size (unchanged without a grid).
pub fn pixel_size(want: f32) -> f32 {
    let grid = TEXT_GRID.with(std::cell::Cell::get);
    if grid > 0.0 {
        (want * grid).round().max(1.0) / grid
    } else {
        want
    }
}

static ANIMATIONS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The configured UI animations (Settings -> Video), for threads not building a frame (`Theme`).
pub fn set_animations(on: bool) {
    ANIMATIONS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// UI animations on or off. Off, every animation shows its end state.
pub fn animations() -> bool {
    FRAME_THEME.with(std::cell::Cell::get).map_or_else(
        || ANIMATIONS.load(std::sync::atomic::Ordering::Relaxed),
        |t| t.animations,
    )
}

/// A list's own position, apart from what's selected in it: where it's going and where it's got to.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    pub now: f32,
    pub goal: f32,
}

impl Glide {
    pub fn at(now: f32) -> Glide {
        Glide { now, goal: now }
    }

    /// A frame's motion towards the goal, kept within `0..=max` (from past an end it springs back).
    pub fn settle(&mut self, max: f32, dt_ms: f32, tau_ms: f32) {
        self.goal = self.goal.clamp(0.0, max);
        approach(&mut self.now, self.goal, dt_ms, tau_ms);
        if (self.now - self.goal).abs() < 0.05 {
            self.now = self.goal;
        }
    }
}

/// Moves `value` toward `target`, covering ~63% of the way every `tau_ms` (jumps there with
/// animations off).
pub fn approach(value: &mut f32, target: f32, dt_ms: f32, tau_ms: f32) {
    if !animations() || !value.is_finite() {
        *value = target;
    } else {
        *value += (target - *value) * (1.0 - (-dt_ms / tau_ms).exp());
    }
}

thread_local! {
    /// The time the frame being built is for (`set_frame_time`).
    static FRAME_TIME: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// The text caret's width, how long it's on (and then off) as it blinks, how long after a move it
/// stops blinking, how long its trail's leading and trailing edges take to get to it, how
/// strong the trail is at the caret, and how long a caret not drawn is forgotten after (the
/// next one shows where it is, no trail).
const CARET_W: f32 = 1.0;
const CARET_BLINK_MS: f32 = 500.0;
const CARET_BLINK_STOP_MS: f32 = 15_000.0;
const CARET_TRAIL_MS: (f32, f32) = (100.0, 400.0);
const CARET_TRAIL_ALPHA: f32 = 0.6;
const CARET_GONE_MS: f32 = 200.0;

/// The text caret as last drawn: its trail's left and right edges chasing it, its line, and
/// when it last moved.
struct CaretTrail {
    x: f32,
    top: f32,
    edges: [f32; 2],
    moved: std::time::Instant,
    drawn: std::time::Instant,
}

impl CaretTrail {
    fn new(x: f32, top: f32, now: std::time::Instant) -> CaretTrail {
        CaretTrail {
            x,
            top,
            edges: [x, x + CARET_W],
            moved: now,
            drawn: now,
        }
    }
}

/// The caret's state between frames; one caret is shown at a time.
#[derive(Default)]
struct Caret(Option<CaretTrail>);

impl Caret {
    /// The caret drawn at `x` on the line from `top` at `now`: its trail's edges, and when it
    /// last moved. A caret on another line, or one not drawn for a while, starts afresh.
    fn step(
        &mut self,
        x: f32,
        top: f32,
        now: std::time::Instant,
    ) -> ([f32; 2], std::time::Instant) {
        let ms = |a: std::time::Instant, b: std::time::Instant| {
            a.saturating_duration_since(b).as_secs_f32() * 1000.0
        };
        let fresh = self
            .0
            .as_ref()
            .is_none_or(|t| (t.top - top).abs() > 0.5 || ms(now, t.drawn) > CARET_GONE_MS);
        if fresh {
            self.0 = Some(CaretTrail::new(x, top, now));
        }
        let t = self.0.as_mut().expect("just set");
        if (t.x - x).abs() > 0.01 {
            t.x = x;
            t.moved = now;
        }
        let dt = ms(now, t.drawn).min(100.0);
        t.drawn = now;
        // The edge on the side it went is the leading one, fast; the other trails, slow.
        let right = x > (t.edges[0] + t.edges[1]) / 2.0 - CARET_W / 2.0;
        let targets = [x, x + CARET_W];
        for (k, edge) in t.edges.iter_mut().enumerate() {
            let leading = (k == 1) == right;
            let ms = if leading {
                CARET_TRAIL_MS.0
            } else {
                CARET_TRAIL_MS.1
            };
            // 1% of the way left when its time is up.
            let step = 1.0 - (-dt * std::f32::consts::LN_10 * 2.0 / ms).exp();
            *edge += (targets[k] - *edge) * step;
            if (targets[k] - *edge).abs() < 0.05 {
                *edge = targets[k];
            }
        }
        (t.edges, t.moved)
    }
}

thread_local! {
    static CARET: std::cell::RefCell<Caret> = std::cell::RefCell::new(Caret::default());
}

/// Animations in the frame being built use this time instead of each reading the clock (which
/// can cost microseconds a read). Per thread: the render thread sets it before each frame.
pub fn set_frame_time(now: Option<std::time::Instant>) {
    FRAME_TIME.with(|t| t.set(now));
}

/// The frame's time (what the run loop set), or the clock's outside a frame.
pub fn frame_now() -> std::time::Instant {
    FRAME_TIME
        .with(std::cell::Cell::get)
        .unwrap_or_else(std::time::Instant::now)
}

/// Eased-out progress (0 to 1) of an animation started at `since` lasting `ms`; 1 with
/// animations off.
pub fn progress(since: std::time::Instant, ms: f32) -> f32 {
    if !animations() {
        return 1.0;
    }
    let now = frame_now();
    let t = (now.saturating_duration_since(since).as_secs_f32() * 1000.0 / ms).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// A clickable area drawn this frame. `H` says what it is: the renderer only keeps it
/// (the app's `Hit`, in its `hit` module).
#[derive(Clone, Copy, Debug)]
pub struct HitBox<H> {
    pub rect: [f32; 4],
    pub hit: H,
    /// Shapes drawn before it, so a transform of later shapes (the playfield area) moves it too.
    pub(crate) shape: usize,
}

impl<H> HitBox<H> {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        let [rx, ry, rw, rh] = self.rect;
        x >= rx && x <= rx + rw && y >= ry && y <= ry + rh
    }
}

/// Immediate-mode drawing helpers. Coordinates are virtual units. `H`: what a clickable area
/// is (see `HitBox`).
pub struct Canvas<H> {
    pub shapes: Vec<Shape>,
    pub(crate) input_editor: Option<(crate::text_input::Field, crate::text_input::TextInput)>,
    pub(crate) input_regions: Vec<crate::text_input::Region>,
    /// The music player's disc: centre, radius, angle (drawn under every shape, see `DISC_SHADER`).
    pub disc: Option<[f32; 4]>,
    /// The whole picture glitches this frame: how much (0 to 1) and a number picking how.
    pub glitch: Option<[f32; 2]>,
    pub width: f32,
    /// How tall it is in its units: the screen's 480, or a space's (`begin_space`).
    pub height: f32,
    /// How far in from the screen's left edge it starts, in its units: 0, or a space narrower
    /// than the screen's (`begin_space_in`), which sits in its middle.
    pub left: f32,
    /// Clickable areas, in drawing order (later ones are on top).
    pub hits: Vec<HitBox<H>>,
    /// Pointer position (virtual units), for hover highlights.
    pub mouse: (f32, f32),
    /// Time since the previous frame (ms), for animations.
    pub dt_ms: f32,
    /// Shape ranges clipped to a rect (virtual units), e.g. scrolling lists.
    pub clips: Vec<(std::ops::Range<usize>, [f32; 4])>,
    /// Size (relative to the radius) of each skin image the renderer has; None = not in the skin.
    pub sprites: PerSprite<Option<[f32; 2]>>,
    pub skin_layout: SkinLayout,
    /// Layout checks (`debug::layout_problems`): record every text and rounded box drawn.
    pub audit: bool,
    /// Texts drawn while auditing: their glyph shapes and the string.
    pub texts: Vec<(std::ops::Range<usize>, String)>,
    /// Rounded boxes drawn while auditing (shape indices): the frames text should stay inside.
    pub boxes: Vec<usize>,
    /// A plain opaque rect (shape index) that hides the background under it, so the renderer
    /// needn't draw the background there (`opaque_rect`).
    pub opaque: Option<usize>,
    /// Shapes drawn through a blur, and how far from sharp (0) to blurred (1) (`blur_since`).
    pub blur: Option<(std::ops::Range<usize>, f32)>,
    /// Which profile pictures the renderer has, by lowercased name: their slots.
    pub avatar_slots: std::sync::Arc<std::collections::HashMap<String, u32>>,
    /// Pictures asked for this frame (lowercased names), so they get fetched.
    pub avatars_wanted: Vec<String>,
    /// The map pictures in the texture, by file name (lowercase): slot and width / height.
    pub picture_slots: std::sync::Arc<std::collections::HashMap<String, (u32, f32)>>,
    /// Map pictures drawn this frame (file names, lowercase), for the app to load.
    pub pictures_wanted: Vec<String>,
    /// Upcoming `.tko` clip pictures (file names, lowercase) in timeline order, to decode and
    /// upload ahead of their clips.
    pub pictures_preload: Vec<String>,
    /// The files behind the pictures drawn by path this frame (`picture_cover`): key and path.
    pub picture_paths: Vec<(String, std::path::PathBuf)>,
    /// Where the animated ones are in their frames (ms since their layer began), by name; the
    /// first layer to show a picture in a frame sets it.
    pub picture_times: Vec<(String, f64)>,
    /// Song select's card pictures in their texture, by picture key (`path_picture_key`): slots.
    pub card_slots: std::sync::Arc<std::collections::HashMap<String, u32>>,
    /// The card pictures' average colours known, by picture key (`card_colour`).
    pub card_colours: std::sync::Arc<std::collections::HashMap<String, [f32; 3]>>,
    /// Card pictures asked for this frame: picture key, file, and whether a card draws it now
    /// (`card_picture`) or it is only read ahead (`want_card`).
    pub cards_wanted: Vec<(String, std::path::PathBuf, bool)>,
    /// Where each key is in `cards_wanted`.
    pub card_index: std::collections::HashMap<String, usize>,
}

// By hand: a derive would ask `H: Default` of the hit type.
impl<H> Default for Canvas<H> {
    fn default() -> Self {
        Canvas {
            shapes: Default::default(),
            input_editor: None,
            input_regions: Vec::new(),
            disc: Default::default(),
            glitch: Default::default(),
            width: Default::default(),
            height: VIRTUAL_HEIGHT,
            left: 0.0,
            hits: Default::default(),
            mouse: Default::default(),
            dt_ms: Default::default(),
            clips: Default::default(),
            sprites: Default::default(),
            skin_layout: Default::default(),
            audit: Default::default(),
            texts: Default::default(),
            boxes: Default::default(),
            opaque: Default::default(),
            blur: None,
            avatar_slots: Default::default(),
            avatars_wanted: Default::default(),
            picture_slots: Default::default(),
            pictures_wanted: Default::default(),
            pictures_preload: Default::default(),
            picture_paths: Default::default(),
            picture_times: Default::default(),
            card_slots: Default::default(),
            card_colours: Default::default(),
            cards_wanted: Default::default(),
            card_index: Default::default(),
        }
    }
}

/// A button's label: on a phone without the key that presses it ("Retry  (Enter)").
fn label_of(label: &str, phone: bool) -> &str {
    if phone {
        label.split("  (").next().unwrap_or(label)
    } else {
        label
    }
}

pub fn rgba(hex: u32, a: f32) -> [f32; 4] {
    let acc = accent();
    if acc != DEFAULT_ACCENT
        && let Some([r, g, b]) = tint_grey(hex, acc)
    {
        return [r, g, b, a];
    }
    [
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
        a,
    ]
}

/// The interface's red, and the accents it can have instead (Settings -> Skin -> UI colour).
pub const DEFAULT_ACCENT: u32 = 0xEB452C;
pub const ACCENTS: [(&str, u32); 8] = [
    ("red", DEFAULT_ACCENT),
    ("pink", 0xFF5FA2),
    ("purple", 0xC77DFF),
    ("blue", 0x4FB4FF),
    ("teal", 0x5EE6C8),
    ("green", 0x86E05A),
    ("yellow", 0xFFD34D),
    ("orange", 0xFF8A3D),
];

static ACCENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(DEFAULT_ACCENT);

/// The configured accent, for threads not building a frame (`Theme`; the window thread draws the
/// pointer in it).
pub fn set_accent(hex: u32) {
    ACCENT.store(hex, std::sync::atomic::Ordering::Relaxed);
}

/// The interface's accent: borders of what's selected, headings, sliders.
pub fn accent() -> u32 {
    FRAME_THEME.with(std::cell::Cell::get).map_or_else(
        || ACCENT.load(std::sync::atomic::Ordering::Relaxed),
        |t| t.accent,
    )
}

/// `default` with the default accent; with another, that accent mixed `t` of the way to `toward`
/// (for darker or lighter shades of it).
pub fn themed(default: u32, toward: u32, t: f32) -> u32 {
    let acc = accent();
    if acc == DEFAULT_ACCENT {
        return default;
    }
    let ch = |hex: u32, s: u32| ((hex >> s) & 0xff) as f32;
    [16, 8, 0].into_iter().fold(0, |out, s| {
        out | (((ch(acc, s) + (ch(toward, s) - ch(acc, s)) * t).round() as u32) << s)
    })
}

/// The interface's greys all have the same slight blue cast (equal red and green, a little more
/// blue). With an accent other than the default, the cast takes the accent's hue instead, a bit
/// stronger, at the same brightness: the whole interface leans that colour.
fn tint_grey(hex: u32, acc: u32) -> Option<[f32; 3]> {
    let (r, g, b) = ((hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff);
    if r != g || b <= r || b - r > 0x20 {
        return None;
    }
    let a = [(acc >> 16) & 0xff, (acc >> 8) & 0xff, acc & 0xff].map(|c| c as f32 / 255.0);
    let (lo, hi) = (a[0].min(a[1]).min(a[2]), a[0].max(a[1]).max(a[2]));
    // Same brightness as the original, which is grey plus a third of its cast.
    let cast = (b - r) as f32 / 255.0;
    let mean = r as f32 / 255.0 + cast / 3.0;
    if hi - lo < 0.01 {
        return Some([mean; 3]);
    }
    let dir = a.map(|c| (c - lo) / (hi - lo));
    let dir_mean = (dir[0] + dir[1] + dir[2]) / 3.0;
    let k = cast * 1.8;
    Some(dir.map(|d| (mean + k * (d - dir_mean)).clamp(0.0, 1.0)))
}

/// `hex` turned `degrees` round the colour wheel (same saturation and brightness).
pub fn rotate_hue(hex: u32, degrees: f32) -> u32 {
    let [r, g, b] = [(hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff].map(|c| c as f32 / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let d = hi - lo;
    let h = if d == 0.0 {
        0.0
    } else if hi == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if hi == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let h = (h + degrees).rem_euclid(360.0);
    let x = d * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (d, x, 0.0),
        1 => (x, d, 0.0),
        2 => (0.0, d, x),
        3 => (0.0, x, d),
        4 => (x, 0.0, d),
        _ => (d, 0.0, x),
    };
    [r, g, b]
        .into_iter()
        .fold(0, |out, c| (out << 8) | ((c + lo) * 255.0).round() as u32)
}

/// What the window is cleared to under everything (a grey, so it follows the accent too).
pub fn clear_colour() -> [f64; 3] {
    let [r, g, b, _] = rgba(0x121219, 1.0);
    [r as f64, g as f64, b as f64]
}

/// An accent as the config and settings write it: a preset's name, else "#rrggbb".
pub fn accent_name(hex: u32) -> String {
    ACCENTS
        .iter()
        .find(|a| a.1 == hex)
        .map_or_else(|| format!("#{hex:06x}"), |a| a.0.to_string())
}

/// `accent_name`'s inverse.
pub fn parse_accent(s: &str) -> Option<u32> {
    let s = s.trim();
    ACCENTS
        .iter()
        .find(|a| a.0.eq_ignore_ascii_case(s))
        .map(|a| a.1)
        .or_else(|| {
            let h = s.strip_prefix('#')?;
            (h.len() == 6)
                .then(|| u32::from_str_radix(h, 16).ok())
                .flatten()
        })
}

const CLEAR: [f32; 4] = [0.0; 4];

/// Names of pictures read from a path of their own (`Canvas::picture_cover`) start with this.
pub const PATH_PICTURE_PREFIX: &str = "@path/";

/// The name a picture read from `path` goes by: the prefix and a hash of the path (the canvas
/// lowercases names, which a path can't take on a case-sensitive disk).
pub fn path_picture_key(path: &std::path::Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    format!("{PATH_PICTURE_PREFIX}{:016x}", h.finish())
}

/// What `Canvas::rotate_since` does, on shapes that aren't on the canvas yet (copies of the
/// playfield).
pub fn rotate_shapes(
    shapes: &mut [Shape],
    pivot: [f32; 2],
    angle: f32,
    scale: f32,
    dest: [f32; 2],
) {
    let (sin, cos) = angle.sin_cos();
    for sh in shapes {
        let (x, y) = (
            (sh.center[0] - pivot[0]) * scale,
            (sh.center[1] - pivot[1]) * scale,
        );
        sh.center = [dest[0] + x * cos - y * sin, dest[1] + x * sin + y * cos];
        sh.half = [sh.half[0] * scale, sh.half[1] * scale];
        if sh.params[3] < crate::system_font::BASE {
            sh.params[0] *= scale;
            sh.params[1] *= scale;
        }
        sh.params[2] *= scale;
        sh.angle += angle;
    }
}

impl<H> Canvas<H> {
    pub fn clear(&mut self, width: f32) {
        self.shapes.clear();
        self.input_editor = None;
        self.input_regions.clear();
        self.avatars_wanted.clear();
        self.pictures_wanted.clear();
        self.pictures_preload.clear();
        self.picture_paths.clear();
        self.picture_times.clear();
        self.cards_wanted.clear();
        self.card_index.clear();
        self.disc = None;
        self.glitch = None;
        self.hits.clear();
        self.clips.clear();
        self.texts.clear();
        self.boxes.clear();
        self.opaque = None;
        self.blur = None;
        self.width = width;
    }

    /// Draws the shapes since `start` through a blur (`ROUTES_BLUR` soft), `strength` of the way
    /// from sharp (0, as drawn) to blurred (1), in their place among the others. One run of
    /// shapes a frame: a later call starting at or before the earlier run's end takes it in.
    pub fn blur_since(&mut self, start: usize, strength: f32) {
        let end = self.shapes.len();
        let start = match &self.blur {
            Some((r, _)) if start <= r.end && start >= r.start => r.start,
            _ => start,
        };
        // Kept even with nothing drawn yet (the routes before the music starts): how far is
        // known; the renderer leaves an empty run out.
        self.blur = (strength > 0.0).then(|| (start..end.max(start), strength.min(1.0)));
    }

    /// Marks the shape just drawn (a `rect` with alpha 1) as hiding the background under it.
    pub fn mark_opaque(&mut self) {
        self.opaque = self.shapes.len().checked_sub(1);
    }

    /// Where the `opaque` rect ended up (virtual units, after transforms and clips), if it is
    /// still a plain, unrotated opaque rect.
    pub fn opaque_rect(
        &self,
        frame_clip: Option<(&std::ops::Range<usize>, [f32; 4])>,
    ) -> Option<[f32; 4]> {
        let i = self.opaque?;
        let sh = self.shapes.get(i)?;
        if sh.fill[3] < 1.0 || sh.params != [0.0; 4] || sh.border != sh.fill || sh.angle != 0.0 {
            return None;
        }
        let (mut x0, mut y0) = (sh.center[0] - sh.half[0], sh.center[1] - sh.half[1]);
        let (mut x1, mut y1) = (sh.center[0] + sh.half[0], sh.center[1] + sh.half[1]);
        for (range, [cx, cy, cw, ch]) in self.clips.iter().map(|(r, c)| (r, *c)).chain(frame_clip) {
            if range.contains(&i) {
                (x0, y0, x1, y1) = (x0.max(cx), y0.max(cy), x1.min(cx + cw), y1.min(cy + ch));
            }
        }
        (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
    }

    /// Stretches plain rects that reach the canvas's edges past them by `out` (left, top, right,
    /// bottom, in virtual units): dimming, bars and lanes go on to the screen's edges beyond the
    /// safe area.
    pub fn bleed(&mut self, out: [f32; 4]) {
        let (w, h) = (self.width, VIRTUAL_HEIGHT);
        for s in &mut self.shapes {
            if s.params != [0.0; 4] || s.angle != 0.0 {
                continue;
            }
            let [mut x0, mut y0] = [s.center[0] - s.half[0], s.center[1] - s.half[1]];
            let [mut x1, mut y1] = [s.center[0] + s.half[0], s.center[1] + s.half[1]];
            // A thin line along an edge (a progress bar) stays one.
            let (wide, tall) = (x1 - x0 > 12.0, y1 - y0 > 12.0);
            if x0 <= 0.01 && wide {
                x0 -= out[0];
            }
            if y0 <= 0.01 && tall {
                y0 -= out[1];
            }
            if x1 >= w - 0.01 && wide {
                x1 += out[2];
            }
            if y1 >= h - 0.01 && tall {
                y1 += out[3];
            }
            s.center = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
            s.half = [(x1 - x0) / 2.0, (y1 - y0) / 2.0];
        }
    }

    /// Clips everything drawn since shape `start` to a rect (virtual units). Shapes in there that
    /// already have a clip of their own keep it, cut down to this rect: the renderer takes one
    /// clip per shape, so an outer clip laid over inner ones (the editor's preview over a sliced
    /// playfield) must not hide them.
    pub fn clip_since(&mut self, start: usize, x: f32, y: f32, w: f32, h: f32) {
        let end = self.shapes.len();
        if end <= start {
            return;
        }
        let outer = [x, y, w, h];
        let mut inner: Vec<std::ops::Range<usize>> = Vec::new();
        for (range, rect) in &mut self.clips {
            if range.start >= start && range.end <= end && range.start < range.end {
                *rect = intersect(*rect, outer);
                inner.push(range.clone());
            }
        }
        if inner.is_empty() {
            self.clips.push((start..end, outer));
            return;
        }
        // The runs between the inner clips take the outer one.
        inner.sort_by_key(|r| r.start);
        let mut at = start;
        for r in inner {
            if r.start > at {
                self.clips.push((at..r.start, outer));
            }
            at = at.max(r.end);
        }
        if end > at {
            self.clips.push((at..end, outer));
        }
    }

    /// Makes a rect clickable. Call after drawing at least one of its shapes, so it belongs to
    /// the same transformed region.
    pub fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, hit: H) {
        self.hits.push(HitBox {
            rect: [x, y, w, h],
            hit,
            shape: self.shapes.len(),
        });
    }

    pub fn hovered(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let (mx, my) = self.mouse;
        mx >= x && mx <= x + w && my >= y && my <= y + h
    }

    /// A clickable button, highlighted under the pointer. `accent`: the main action.
    #[allow(clippy::too_many_arguments)]
    pub fn button(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        size: f32,
        hit: H,
        accent: bool,
    ) {
        let hover = self.hovered(x, y, w, h);
        let (bg, border) = match (accent, hover) {
            (true, false) => (themed(0x2b1a17, 0x15151d, 0.84), crate::render::accent()),
            (true, true) => (
                themed(0x4a221b, 0x15151d, 0.7),
                themed(0xFF6A50, 0xffffff, 0.2),
            ),
            (false, false) => (0x23232f, 0x3a3a4e),
            (false, true) => (0x34344a, 0x6a6a88),
        };
        // Small buttons get a small radius too: never a pill.
        let radius = (h * 0.3).min(6.0);
        self.round_rect(
            [x, y],
            [w, h],
            radius,
            rgba(bg, 1.0),
            rgba(border, 1.0),
            1.0,
        );
        // A label too long for the button shrinks a little, then gets cut short.
        let room = w - 8.0;
        let size = Self::fit_size(size, size * 0.8, room, label);
        self.text_centered(
            x + w / 2.0,
            y + (h - size) / 2.0,
            size,
            rgba(0xffffff, 1.0),
            &Self::fit(size, room, label),
        );
        self.hit(x, y, w, h, hit);
    }

    /// A centred row of buttons: (label, hit, accent).
    pub fn button_row(&mut self, y: f32, buttons: &[(&str, H, bool)])
    where
        H: Copy,
    {
        // On a phone: big enough for a thumb, and no keys to name.
        let phone = crate::mobile::active();
        let (size, height) = if phone { (12.0, 44.0) } else { (8.0, 20.0) };
        let y = if phone {
            y.min(VIRTUAL_HEIGHT - height)
        } else {
            y
        };
        const GAP: f32 = 8.0;
        let gaps = GAP * (buttons.len().saturating_sub(1)) as f32;
        let room = self.width - 32.0 - gaps;
        // Too wide for the screen: less padding, then every button narrower alike (labels
        // shrink and get cut in `button`).
        let text: Vec<f32> = buttons
            .iter()
            .map(|(l, _, _)| Self::text_width(size, label_of(l, phone)))
            .collect();
        let padded = |pad: f32| text.iter().map(|t| t + pad).collect::<Vec<f32>>();
        let mut widths = padded(28.0);
        if widths.iter().sum::<f32>() > room {
            widths = padded(14.0);
            let sum = widths.iter().sum::<f32>();
            if sum > room {
                widths.iter_mut().for_each(|w| *w *= room / sum);
            }
        }
        let total = widths.iter().sum::<f32>() + gaps;
        let mut x = (self.width - total) / 2.0;
        for ((label, hit, accent), w) in buttons.iter().zip(widths) {
            let label = label_of(label, phone);
            self.button(x, y, w, height, label, size, *hit, *accent);
            x += w + GAP;
        }
    }

    /// A rectangle of pixel art with each edge on the art grid. Neighbouring cells meet on the
    /// same screen pixel, so no seam shows, yet the art keeps growing and moving smoothly.
    pub fn art_rect(&mut self, x: f32, y: f32, w: f32, h: f32, fill: [f32; 4]) {
        let [left, top] = snap_art_position([x, y]);
        let [right, bottom] = snap_art_position([x + w, y + h]);
        self.rect(left, top, right - left, bottom - top, fill);
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, fill: [f32; 4]) {
        self.shapes.push(Shape {
            center: [x + w / 2.0, y + h / 2.0],
            half: [w / 2.0, h / 2.0],
            fill,
            border: fill,
            params: [0.0; 4],
            angle: 0.0,
        });
    }

    pub fn round_rect(
        &mut self,
        [x, y]: [f32; 2],
        [w, h]: [f32; 2],
        radius: f32,
        fill: [f32; 4],
        border: [f32; 4],
        border_w: f32,
    ) {
        if self.audit {
            self.boxes.push(self.shapes.len());
        }
        self.shapes.push(Shape {
            center: [x + w / 2.0, y + h / 2.0],
            half: [w / 2.0, h / 2.0],
            fill,
            border,
            params: [radius, border_w, 0.0, 0.0],
            angle: 0.0,
        });
    }

    pub fn circle(
        &mut self,
        x: f32,
        y: f32,
        r: f32,
        fill: [f32; 4],
        border: [f32; 4],
        border_w: f32,
    ) {
        self.shapes.push(Shape {
            center: [x, y],
            half: [r, r],
            fill,
            border,
            params: [r, border_w, 0.0, 0.0],
            angle: 0.0,
        });
    }

    pub fn ring(&mut self, x: f32, y: f32, r: f32, color: [f32; 4], width: f32) {
        self.circle(x, y, r, CLEAR, color, width);
    }

    /// Horizontal capsule from x0 to x1 (centres of the end caps).
    pub fn capsule(
        &mut self,
        [x0, x1]: [f32; 2],
        y: f32,
        r: f32,
        fill: [f32; 4],
        border: [f32; 4],
        border_w: f32,
    ) {
        let (a, b) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
        self.shapes.push(Shape {
            center: [(a + b) / 2.0, y],
            half: [(b - a) / 2.0 + r, r],
            fill,
            border,
            params: [r, border_w, 0.0, 0.0],
            angle: 0.0,
        });
    }

    /// Left (`side` 1) or right (`side` 2) half of a circle.
    pub fn half_circle(
        &mut self,
        [x, y]: [f32; 2],
        r: f32,
        side: u8,
        fill: [f32; 4],
        border: [f32; 4],
        border_w: f32,
    ) {
        self.shapes.push(Shape {
            center: [x, y],
            half: [r, r],
            fill,
            border,
            params: [r, border_w, 0.0, side as f32],
            angle: 0.0,
        });
    }

    /// A skin image centred on (`x`, `y`) for something of radius `r`, tinted by `tint`. False
    /// (nothing drawn) when the skin doesn't have it.
    pub fn sprite(&mut self, sprite: Sprite, x: f32, y: f32, r: f32, tint: [f32; 4]) -> bool {
        let Some([sx, sy]) = self.sprites[sprite as usize] else {
            return false;
        };
        self.sprite_box(sprite, x, y, r * sx, r * sy, tint);
        true
    }

    /// `sprite`, but no bigger than something of radius `r`: a skin image drawn larger elsewhere
    /// (osu!'s approach circle, made to shrink onto a note) is fitted to it, keeping its shape.
    pub fn sprite_within(
        &mut self,
        sprite: Sprite,
        x: f32,
        y: f32,
        r: f32,
        tint: [f32; 4],
    ) -> bool {
        let Some([sx, sy]) = self.sprites[sprite as usize] else {
            return false;
        };
        let shrink = sx.max(sy).max(1.0);
        self.sprite_box(sprite, x, y, r * sx / shrink, r * sy / shrink, tint);
        true
    }

    /// The skin image's size relative to the radius of what it's drawn for (`sprite`), if the
    /// skin has it.
    pub fn sprite_size(&self, sprite: Sprite) -> Option<[f32; 2]> {
        self.sprites[sprite as usize]
    }

    /// `s` in the skin's `font`: each glyph's sprite, the overlap, and the scale (units per
    /// sprite size unit) that makes a `0` `h` tall. None when the font lacks a glyph `s` needs.
    fn glyphs(&self, font: Font, h: f32, s: &str) -> Option<(Vec<Glyph>, f32, f32)> {
        let (glyph, zero, overlap): (fn(char) -> Option<Sprite>, Sprite, f32) = match font {
            Font::Score => (
                Sprite::score_glyph,
                Sprite::Score0,
                self.skin_layout.score_overlap,
            ),
            Font::Combo => (
                Sprite::combo_glyph,
                Sprite::Combo0,
                self.skin_layout.combo_overlap,
            ),
        };
        let k = h / self.sprites[zero as usize]?[1];
        let glyphs = s
            .chars()
            .map(|ch| glyph(ch).and_then(|g| Some((g, self.sprites[g as usize]?))))
            .collect::<Option<Vec<_>>>()?;
        Some((glyphs, overlap / 128.0 * k, k))
    }

    /// How wide `s` is in the skin's `font` with a `0` `h` tall. None when the skin has no such
    /// font (or not every glyph `s` needs).
    pub fn number_width(&self, font: Font, h: f32, s: &str) -> Option<f32> {
        let (glyphs, overlap, k) = self.glyphs(font, h, s)?;
        Some(
            glyphs.iter().map(|(_, [w, _])| w * k).sum::<f32>()
                - overlap * glyphs.len().saturating_sub(1) as f32,
        )
    }

    /// `s` in the skin's `font`, its left edge at `x` and a `0`'s top at `y`, `h` tall; glyphs
    /// sit on the same baseline. False (nothing drawn) when the skin can't draw it.
    pub fn number(&mut self, font: Font, x: f32, y: f32, h: f32, tint: [f32; 4], s: &str) -> bool {
        let Some((glyphs, overlap, k)) = self.glyphs(font, h, s) else {
            return false;
        };
        let mut x = x;
        for (g, [w, gh]) in glyphs {
            let (w, gh) = (w * k, gh * k);
            self.sprite_box(g, x + w / 2.0, y + h - gh / 2.0, w / 2.0, gh / 2.0, tint);
            x += w - overlap;
        }
        true
    }

    /// Adds `color` (its alpha the strength) over skin image `sprite`'s shape centred on (`x`,
    /// `y`) for something of radius `r`, or a disc without it. Light, like osu!'s kiai flash: a
    /// stack of them brightens what's under it instead of covering it.
    pub fn light(&mut self, sprite: Sprite, x: f32, y: f32, r: f32, color: [f32; 4]) {
        let start = self.shapes.len();
        if !self.sprite(sprite, x, y, r, color) {
            self.circle(x, y, r, color, CLEAR, 0.0);
        }
        // Negative where a glow's softness goes; big, so scaling the playfield keeps it below -0.5.
        self.shapes[start].params[2] = -1.0e6;
    }

    /// A map's picture `file`, `h` tall (as wide as its own shape makes it) centred on (`x`, `y`),
    /// turned by `angle` (radians, clockwise) and tinted by `tint`. Asks for it to be loaded and
    /// draws nothing until it is; false then.
    pub fn picture(
        &mut self,
        file: &str,
        x: f32,
        y: f32,
        h: f32,
        angle: f32,
        tint: [f32; 4],
    ) -> bool {
        let key = file.to_ascii_lowercase();
        let slot = self.picture_slots.get(&key).copied();
        if !self.pictures_wanted.contains(&key) {
            self.pictures_wanted.push(key);
        }
        let Some((slot, aspect)) = slot else {
            return false;
        };
        self.shapes.push(Shape {
            center: [x, y],
            half: [h * aspect / 2.0, h / 2.0],
            fill: tint,
            border: CLEAR,
            params: [0.0, 0.0, 0.0, -PICTURE_BASE - slot as f32],
            angle,
        });
        true
    }

    /// The picture in the file at `path` (anywhere, not only in the followed map's folder) over
    /// all of `[x, y, w, h]`, cut to it, tinted by `tint`. False while it's loading (nothing
    /// drawn).
    pub fn picture_cover(
        &mut self,
        path: &std::path::Path,
        rect: [f32; 4],
        tint: [f32; 4],
    ) -> bool {
        self.picture_cover_clipped(path, rect, rect, tint)
    }

    /// Asks for the map picture `file` (lowercased) to be decoded and uploaded ahead of its clip,
    /// preserving the order it was requested in.
    pub fn preload_picture(&mut self, file: String) {
        if !self.pictures_preload.contains(&file) {
            self.pictures_preload.push(file);
        }
    }

    /// Asks for the picture at `path` without drawing it, so it's read before it's shown.
    pub fn want_picture_path(&mut self, path: &std::path::Path) {
        let key = path_picture_key(path);
        if !self.picture_paths.iter().any(|(k, _)| *k == key) {
            self.picture_paths.push((key.clone(), path.to_path_buf()));
        }
        if !self.pictures_wanted.contains(&key) {
            self.pictures_wanted.push(key);
        }
    }

    /// `picture_cover` over `[x, y, w, h]`, but cut to `clip` (a strip of it, say).
    pub fn picture_cover_clipped(
        &mut self,
        path: &std::path::Path,
        [x, y, w, h]: [f32; 4],
        clip: [f32; 4],
        tint: [f32; 4],
    ) -> bool {
        let key = path_picture_key(path);
        if !self.picture_paths.iter().any(|(k, _)| *k == key) {
            self.picture_paths.push((key.clone(), path.to_path_buf()));
        }
        let aspect = self
            .picture_slots
            .get(&key)
            .map_or(1.0, |&(_, a)| a.max(0.01));
        let start = self.shapes.len();
        let drawn = self.picture(&key, x + w / 2.0, y + h / 2.0, h.max(w / aspect), 0.0, tint);
        self.clip_since(start, clip[0], clip[1], clip[2], clip[3]);
        drawn
    }

    /// `picture_cover_clipped` with the top corners of `rect` `radius` round (a banner at the
    /// top of a rounded panel); its bottom is wherever `clip` cuts it. When `fade_from` is
    /// `Some(from)`, fades out downwards (eased) from `from` to the bottom of `rect`.
    pub fn picture_cover_round_top(
        &mut self,
        path: &std::path::Path,
        rect: [f32; 4],
        clip: [f32; 4],
        tint: [f32; 4],
        radius: f32,
        fade_from: Option<f32>,
    ) -> bool {
        let start = self.shapes.len();
        let drawn = self.picture_cover_clipped(path, rect, clip, tint);
        if let Some(sh) = self.shapes.get_mut(start).filter(|_| drawn) {
            sh.params[0] = radius;
            sh.params[1] = rect[2] / 2.0;
            sh.params[2] = rect[3] / 2.0;
            if let Some(from) = fade_from {
                sh.border = [from.clamp(0.0, 1.0), 1.0, 0.0, 0.0];
            }
        }
        drawn
    }

    /// Song select's card picture of the map picture at `path` over all of `[x, y, w, h]`: the
    /// picture's middle strip, cut to it, tinted by `tint`, its colour going to grey across it from
    /// `greys`' first at its left edge to the second at its right (0: all its colour). `come`:
    /// from where to where across it (0 its left edge, 1 its right) the picture comes in out of
    /// nothing, eased, none of it shown left of the first; None, all of it shown. Asks for it;
    /// false while it isn't in (nothing drawn).
    pub fn card_picture(
        &mut self,
        path: &std::path::Path,
        rect: [f32; 4],
        tint: [f32; 4],
        radius: f32,
        greys: [f32; 2],
        come: Option<[f32; 2]>,
    ) -> bool {
        let key = path_picture_key(path);
        self.card_picture_keyed(&key, path, rect, tint, radius, greys, come)
    }

    /// `card_picture`, its key (`path_picture_key`) worked out already.
    #[allow(clippy::too_many_arguments)]
    pub fn card_picture_keyed(
        &mut self,
        key: &str,
        path: &std::path::Path,
        [x, y, w, h]: [f32; 4],
        tint: [f32; 4],
        radius: f32,
        greys: [f32; 2],
        come: Option<[f32; 2]>,
    ) -> bool {
        let slot = self.card_slots.get(key).copied();
        self.ask_card(key, path, true);
        let Some(slot) = slot else {
            return false;
        };
        // Covering the rect: as tall as it, or as wide when it's wider for its height than a strip.
        let (sw, sh) = if w > h * CARD_ASPECT {
            (w, w / CARD_ASPECT)
        } else {
            (h * CARD_ASPECT, h)
        };
        // Only the rect is drawn, its corners `radius` round: the shader shows the part of the
        // strip under it, from how much of the strip's width (`k`) or height (`-k`) that is. Both
        // that and the 1 beside it are scaled to pixels on the way, so their ratio is `k` again.
        let k = if w > h * CARD_ASPECT {
            -(h / sh)
        } else {
            w / sw
        };
        self.shapes.push(Shape {
            center: [x + w / 2.0, y + h / 2.0],
            half: [w / 2.0, h / 2.0],
            fill: tint,
            border: match come {
                Some([from, to]) => [greys[0], greys[1], from, to.max(from + 1e-3)],
                None => [greys[0], greys[1], 0.0, 0.0],
            },
            params: [radius, 1.0, k, -CARD_BASE - slot as f32],
            angle: 0.0,
        });
        true
    }

    /// A box with corners `radius` round, its fill going from `left` at its left edge to
    /// `right` at its right in one smooth sweep (one shape: no seams between bands).
    pub fn shade_across(
        &mut self,
        [x, y]: [f32; 2],
        [w, h]: [f32; 2],
        radius: f32,
        left: [f32; 4],
        right: [f32; 4],
    ) {
        self.shapes.push(Shape {
            center: [x + w / 2.0, y + h / 2.0],
            half: [w / 2.0, h / 2.0],
            fill: left,
            border: right,
            params: [radius, 0.0, 0.0, SHADE_ACROSS],
            angle: 0.0,
        });
    }

    /// As `shade_across`, the sweep eased in and out: where it starts and ends it runs level, so
    /// no edge shows against a plain part of its colour on either side of it (a straight sweep
    /// meeting a plain part showed a line there).
    pub fn shade_eased(
        &mut self,
        [x, y]: [f32; 2],
        [w, h]: [f32; 2],
        radius: f32,
        left: [f32; 4],
        right: [f32; 4],
    ) {
        self.shapes.push(Shape {
            center: [x + w / 2.0, y + h / 2.0],
            half: [w / 2.0, h / 2.0],
            fill: left,
            border: right,
            params: [radius, 0.0, 0.0, SHADE_EASED],
            angle: 0.0,
        });
    }

    /// `fill` over `[x, y]`, `[w, h]`, darker towards its edges up to `edge`'s alpha (of
    /// `fill`'s colour): eased in from each side over a fifth of its width, and in eight steps
    /// from the top and the bottom over 16% of its height, half as strong (`style::ground`). One
    /// shape draws each pixel once where a tint and shades and bands over it drew it some three
    /// times, which on a slow graphics chip was a good part of song select's frame.
    pub fn ground_shade(&mut self, [x, y]: [f32; 2], [w, h]: [f32; 2], fill: [f32; 4], edge: f32) {
        let mut border = fill;
        border[3] = edge;
        self.shapes.push(Shape {
            center: [x + w / 2.0, y + h / 2.0],
            half: [w / 2.0, h / 2.0],
            fill,
            border,
            params: [0.0, 0.0, 0.0, GROUND_SHADE],
            angle: 0.0,
        });
    }

    /// As `shade_eased`, also fading out downwards (eased) from `whole` (0 to 1 of `h`) to the
    /// bottom edge, in one shape.
    pub fn shade_eased_fade_down(
        &mut self,
        [x, y]: [f32; 2],
        [w, h]: [f32; 2],
        radius: f32,
        left: [f32; 4],
        right: [f32; 4],
        whole: f32,
    ) {
        self.shapes.push(Shape {
            center: [x + w / 2.0, y + h / 2.0],
            half: [w / 2.0, h / 2.0],
            fill: left,
            border: right,
            params: [radius, (1.0 - whole).clamp(0.0, 1.0) * h, 0.0, SHADE_EASED],
            angle: 0.0,
        });
    }

    /// Asks for the card picture of the map picture at `path` without drawing it, so it's in
    /// before its card comes into view.
    pub fn want_card(&mut self, path: &std::path::Path) {
        self.ask_card(&path_picture_key(path), path, false);
    }

    /// `want_card`, its key (`path_picture_key`) worked out already.
    pub fn want_card_keyed(&mut self, key: &str, path: &std::path::Path) {
        self.ask_card(key, path, false);
    }

    fn ask_card(&mut self, key: &str, path: &std::path::Path, drawn: bool) {
        // Looked up by key, not along the list: it holds a hundred and more a frame.
        match self.card_index.get(key) {
            Some(&i) => self.cards_wanted[i].2 |= drawn,
            None => {
                self.card_index
                    .insert(key.to_string(), self.cards_wanted.len());
                self.cards_wanted
                    .push((key.to_string(), path.to_path_buf(), drawn));
            }
        }
    }

    /// The average colour of the card picture of the map picture at `path`, once known.
    pub fn card_colour(&self, path: &std::path::Path) -> Option<[f32; 3]> {
        self.card_colour_keyed(&path_picture_key(path))
    }

    /// `card_colour` by its picture key (`path_picture_key`).
    pub fn card_colour_keyed(&self, key: &str) -> Option<[f32; 3]> {
        self.card_colours.get(key).copied()
    }

    /// Where an animated picture `file` is to be in its frames this frame: `since` ms into them
    /// (they loop). A still picture leaves it be.
    pub fn picture_time(&mut self, file: &str, since: f64) {
        let key = file.to_ascii_lowercase();
        if !self.picture_times.iter().any(|(k, _)| *k == key) {
            self.picture_times.push((key, since));
        }
    }

    /// `name`'s profile picture, round, centred on (`x`, `y`) with radius `r`; until it's here
    /// (and without one) their initial on a disc of `colour`.
    pub fn avatar(&mut self, name: &str, x: f32, y: f32, r: f32, colour: u32, a: f32) {
        let key = name.to_ascii_lowercase();
        let slot = self.avatar_slots.get(&key).copied();
        if !self.avatars_wanted.contains(&key) {
            self.avatars_wanted.push(key);
        }
        match slot {
            Some(slot) => self.shapes.push(Shape {
                center: [x, y],
                half: [r, r],
                fill: [1.0, 1.0, 1.0, a],
                border: CLEAR,
                params: [r, 0.0, 0.0, -1.0 - slot as f32],
                angle: 0.0,
            }),
            None => {
                self.circle(x, y, r, rgba(colour, 0.9 * a), CLEAR, 0.0);
                let initial: String = name
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .map(|c| c.to_uppercase().collect())
                    .unwrap_or_else(|| "?".into());
                let size = (r * 1.15).max(4.0);
                self.text_centered(
                    x + size / 14.0,
                    y - size / 2.0,
                    size,
                    rgba(0x0d0d15, a),
                    &initial,
                );
            }
        }
    }

    /// A skin image stretched over the box centred on (`x`, `y`), `hw` by `hh` either side.
    pub fn sprite_box(&mut self, sprite: Sprite, x: f32, y: f32, hw: f32, hh: f32, tint: [f32; 4]) {
        self.shapes.push(Shape {
            center: [x, y],
            half: [hw, hh],
            fill: tint,
            border: tint,
            params: [0.0, 0.0, 0.0, SPRITE_BASE + sprite as usize as f32],
            angle: 0.0,
        });
    }

    /// Lays out what's drawn next in a space `h` units tall (the width from the screen's aspect),
    /// until `end_space` maps it onto the screen. The pointer is in its units meanwhile, and text
    /// snaps to whole screen pixels of them: `h` 480 is the screen itself.
    pub fn begin_space(&mut self, h: f32) -> Space {
        self.begin_space_sized(h, TextSizes::SAME)
    }

    /// `begin_space`, its text coming out as `text` says (`TextSizes`).
    pub fn begin_space_sized(&mut self, h: f32, text: TextSizes) -> Space {
        self.begin_space_in(h, text, f32::INFINITY)
    }

    /// `begin_space_sized`, at most `max_w` of its units wide: narrower than the screen, it
    /// sits in the screen's middle (`left` in from its left edge).
    pub fn begin_space_in(&mut self, h: f32, text: TextSizes, max_w: f32) -> Space {
        let scale = self.height / h.max(1.0);
        let full = self.width / scale;
        let left = ((full - max_w) / 2.0).max(0.0);
        let grid = TEXT_GRID.with(std::cell::Cell::get);
        let font_scale = crate::system_font::pixel_scale();
        let art_grid = ART_GRID.with(std::cell::Cell::get);
        let art_origin = ART_ORIGIN.with(std::cell::Cell::get);
        let space = Space {
            scale,
            left,
            start: self.shapes.len(),
            hits: self.hits.len(),
            regions: self.input_regions.len(),
            width: self.width,
            height: self.height,
            left_before: self.left,
            mouse: self.mouse,
            grid,
            art_grid,
            art_origin,
            font_scale,
            text: TEXT_SIZES.with(std::cell::Cell::get),
            disc: self.disc,
        };
        TEXT_SIZES.with(|t| t.set(text));
        self.width = full - 2.0 * left;
        self.height = h.max(1.0);
        self.left = left;
        self.mouse = (self.mouse.0 / scale - left, self.mouse.1 / scale);
        // Render pixels per unit: a unit of the space is `scale` of the screen's.
        if grid > 0.0 {
            TEXT_GRID.with(|g| g.set(grid * scale));
        }
        if art_grid > 0.0 {
            ART_GRID.with(|g| g.set(art_grid * scale));
            ART_ORIGIN.with(|o| o.set([art_origin[0] + left * art_grid * scale, art_origin[1]]));
        }
        crate::system_font::set_pixel_scale(font_scale * scale);
        space
    }

    /// Maps what was drawn since `begin_space` onto the screen (shapes, clicks, clips, the text
    /// fields' places) and puts the canvas back as it was.
    pub fn end_space(&mut self, space: Space) {
        let k = space.scale;
        let dx = space.left * k;
        self.rescale_since(space.start, space.hits, space.regions, k, dx);
        if self.disc != space.disc
            && let Some(d) = self.disc.as_mut()
        {
            d[0] = d[0] * k + dx;
            d[1] *= k;
            d[2] *= k;
        }
        self.width = space.width;
        self.height = space.height;
        self.left = space.left_before;
        self.mouse = space.mouse;
        TEXT_GRID.with(|g| g.set(space.grid));
        ART_GRID.with(|g| g.set(space.art_grid));
        ART_ORIGIN.with(|o| o.set(space.art_origin));
        crate::system_font::set_pixel_scale(space.font_scale);
        TEXT_SIZES.with(|t| t.set(space.text));
    }

    /// Scales what was drawn since shape `start` (and click `hits`, text field `regions`) `k`
    /// times about the top left corner, then moves it `dx` right: shapes, clicks, clips and the
    /// text fields' places.
    pub(crate) fn rescale_since(
        &mut self,
        start: usize,
        hits: usize,
        regions: usize,
        k: f32,
        dx: f32,
    ) {
        // A space of the screen's own size (song select's Legacy layout every frame) maps
        // everything onto itself: nothing to go through.
        if k == 1.0 && dx == 0.0 {
            return;
        }
        self.transform_since(start, [0.0, 0.0], k, dx, 0.0);
        let map = |[x, y, w, h]: [f32; 4]| [x * k + dx, y * k, w * k, h * k];
        // A click made before the first of those shapes isn't moved with the shapes.
        for h in self.hits[hits..].iter_mut().filter(|h| h.shape <= start) {
            h.rect = map(h.rect);
        }
        for r in &mut self.input_regions[regions..] {
            r.rect = map(r.rect);
            for (_, x) in &mut r.stops {
                *x = *x * k + dx;
            }
        }
    }

    /// Scales every shape drawn since `start` about `anchor`, then moves it by (`dx`, `dy`). Radii,
    /// borders and glows scale with it, so the result stays crisp (used for the playfield area).
    pub fn transform_since(
        &mut self,
        start: usize,
        anchor: [f32; 2],
        scale: f32,
        dx: f32,
        dy: f32,
    ) {
        for sh in &mut self.shapes[start..] {
            sh.center = [
                anchor[0] + (sh.center[0] - anchor[0]) * scale + dx,
                anchor[1] + (sh.center[1] - anchor[1]) * scale + dy,
            ];
            sh.half = [sh.half[0] * scale, sh.half[1] * scale];
            if sh.params[3] < crate::system_font::BASE {
                sh.params[0] *= scale;
                sh.params[1] *= scale;
            }
            sh.params[2] *= scale;
        }
        for h in self.hits.iter_mut().filter(|h| h.shape > start) {
            let [x, y, w, hh] = h.rect;
            h.rect = [
                anchor[0] + (x - anchor[0]) * scale + dx,
                anchor[1] + (y - anchor[1]) * scale + dy,
                w * scale,
                hh * scale,
            ];
        }
        // Clips of what moved go with it: a .tko map's slices cut the playfield into strips, and
        // a play area smaller than the screen (`layout::end`) would otherwise show each strip's
        // copy through a strip that stayed where it was, cutting off the drum and the target.
        for (range, rect) in self.clips.iter_mut().filter(|(r, _)| r.start >= start) {
            if range.start >= range.end {
                continue;
            }
            let [x, y, w, hh] = *rect;
            *rect = [
                anchor[0] + (x - anchor[0]) * scale + dx,
                anchor[1] + (y - anchor[1]) * scale + dy,
                w * scale,
                hh * scale,
            ];
        }
    }

    /// Turns every shape drawn since `start` by `angle` (radians, clockwise on screen) and scales
    /// it by `scale` about `pivot`, which lands on `dest`. Hit areas aren't moved.
    pub fn rotate_since(
        &mut self,
        start: usize,
        pivot: [f32; 2],
        angle: f32,
        scale: f32,
        dest: [f32; 2],
    ) {
        rotate_shapes(&mut self.shapes[start..], pivot, angle, scale, dest);
    }

    /// Turns everything drawn since `start` by `angle` about `pivot`: its shapes, and the hit
    /// areas and clips with them, which keep their size and move with their centres (exact for
    /// a half turn, close enough for a small one).
    pub fn turn_since(&mut self, start: usize, pivot: [f32; 2], angle: f32) {
        rotate_shapes(&mut self.shapes[start..], pivot, angle, 1.0, pivot);
        let (sin, cos) = angle.sin_cos();
        let turn = |[x, y, w, h]: [f32; 4]| {
            let (cx, cy) = (x + w / 2.0 - pivot[0], y + h / 2.0 - pivot[1]);
            [
                pivot[0] + cx * cos - cy * sin - w / 2.0,
                pivot[1] + cx * sin + cy * cos - h / 2.0,
                w,
                h,
            ]
        };
        for h in self.hits.iter_mut().filter(|h| h.shape >= start) {
            h.rect = turn(h.rect);
        }
        for (range, rect) in self.clips.iter_mut().filter(|(r, _)| r.start >= start) {
            if range.start < range.end {
                *rect = turn(*rect);
            }
        }
    }

    /// Squeezes every shape drawn since `start` horizontally towards x = `cx` by `fx`; a negative
    /// `fx` flips them over (half circles swap sides).
    pub fn squash_x_since(&mut self, start: usize, cx: f32, fx: f32) {
        for sh in &mut self.shapes[start..] {
            sh.center[0] = cx + (sh.center[0] - cx) * fx;
            sh.half[0] *= fx.abs();
            if fx < 0.0 {
                flip_x(sh);
            }
        }
    }

    /// Stretches every shape drawn since `start` by (`sx`, `sy`) about `at`: circles become
    /// stadiums (used for squishy notes).
    pub fn stretch_since(&mut self, start: usize, at: [f32; 2], sx: f32, sy: f32) {
        for sh in &mut self.shapes[start..] {
            sh.center = [
                at[0] + (sh.center[0] - at[0]) * sx,
                at[1] + (sh.center[1] - at[1]) * sy,
            ];
            sh.half = [sh.half[0] * sx, sh.half[1] * sy];
        }
    }

    /// Flips every shape drawn since `start` left to right across a canvas `w` wide (Mirror
    /// mod; text drawn this way would read backwards, so it is drawn afterwards).
    pub fn mirror_since(&mut self, start: usize, w: f32) {
        for sh in &mut self.shapes[start..] {
            sh.center[0] = w - sh.center[0];
            flip_x(sh);
        }
    }

    /// Fades every shape drawn since `start` to `alpha` of its opacity and darkens it to `dim`
    /// of its brightness (the Multiverse playfields out of focus).
    pub fn fade_since(&mut self, start: usize, alpha: f32, dim: f32) {
        let end = self.shapes.len();
        self.fade_between(start, end, alpha, dim);
    }

    /// As `fade_since`, for the shapes from `start` up to (not including) `end` only.
    pub fn fade_between(&mut self, start: usize, end: usize, alpha: f32, dim: f32) {
        let end = end.min(self.shapes.len());
        for sh in &mut self.shapes[start.min(end)..end] {
            // Map and card pictures store shader parameters in `border` (vertical fade range,
            // greyness/arrival sweep) rather than a colour.
            let border_is_params = sh.params[3] < -PICTURE_BASE + 0.5;
            let cols: &mut [&mut [f32; 4]] = if border_is_params {
                &mut [&mut sh.fill]
            } else {
                &mut [&mut sh.fill, &mut sh.border]
            };
            for col in cols.iter_mut() {
                col[0] *= dim;
                col[1] *= dim;
                col[2] *= dim;
                col[3] *= alpha;
            }
        }
    }

    pub fn glow(&mut self, x: f32, y: f32, r: f32, softness: f32, color: [f32; 4]) {
        self.shapes.push(Shape {
            center: [x, y],
            half: [r, r],
            fill: color,
            border: color,
            params: [r, 0.0, softness, 0.0],
            angle: 0.0,
        });
    }

    /// A visible insertion point, including an empty focused field: a thin beam. With animations
    /// on it blinks (`CARET_BLINK_MS` on, as long off) once it rests, steady again on every move
    /// and after `CARET_BLINK_STOP_MS`, and a move leaves a trail behind it (`CaretTrail`): its
    /// leading edge gets there in `CARET_TRAIL_MS.0`, its trailing one in `CARET_TRAIL_MS.1`.
    pub fn caret(&mut self, x: f32, y: f32, size: f32, color: [f32; 4]) {
        let (top, h) = (y - 1.0, Self::text_height(size) + 2.0);
        if !animations() {
            self.rect(x, top, CARET_W, h, color);
            return;
        }
        let now = frame_now();
        let (edges, moved) = CARET.with(|c| c.borrow_mut().step(x, top, now));
        let [left, right] = edges;
        if right - left > CARET_W + 0.5 {
            // The trail: from clear at its far end to the caret's colour at the caret.
            let [r, g, b, a] = color;
            let fade = [r, g, b, 0.0];
            let near = [r, g, b, a * CARET_TRAIL_ALPHA];
            let (from, to) = if x > (left + right) / 2.0 - CARET_W / 2.0 {
                (fade, near)
            } else {
                (near, fade)
            };
            self.shade_across([left, top], [right - left, h], 0.0, from, to);
        }
        let rest = now.saturating_duration_since(moved).as_secs_f32() * 1000.0;
        let on = rest >= CARET_BLINK_STOP_MS || rest % (2.0 * CARET_BLINK_MS) < CARET_BLINK_MS;
        if on {
            self.rect(x, top, CARET_W, h, color);
        }
    }

    /// Draws text with the built-in fonts; `size` is the glyph height. Returns the advance width.
    /// On a text grid (`set_text_grid`) the glyphs may come out bigger: they stay centred on the
    /// line `size` would have taken.
    pub fn text(&mut self, x: f32, y: f32, size: f32, color: [f32; 4], s: &str) -> f32 {
        use crate::system_font as custom;
        if !custom::active() {
            return self.pixel_text(x, y, size, color, s);
        }
        let first = self.shapes.len();
        let texts = self.texts.len();
        let mut cx = x;
        // As tall as it comes out in this space, centred on the line `size` takes.
        let shown = shown_text_size(size);
        let y = y + (size - shown) / 2.0;
        let scale = custom::scale(shown);
        for ch in s.chars() {
            if let Some(glyph) = custom::glyph_at(ch, shown) {
                let m = glyph.metrics;
                let raster_scale = scale * glyph.design_scale;
                let gx = custom::snap(cx + m.xmin as f32 * raster_scale);
                let gy = custom::snap(
                    y + custom::cap() * scale - (m.ymin as f32 + m.height as f32) * raster_scale,
                );
                if m.width > 0 && m.height > 0 {
                    if self.audit {
                        for row in 0..m.height {
                            for col in 0..m.width {
                                let alpha = glyph.pixels[row * m.width + col];
                                if alpha > 0 {
                                    let mut ink = color;
                                    ink[3] *= alpha as f32 / 255.0;
                                    self.rect(
                                        gx + col as f32 * raster_scale,
                                        gy + row as f32 * raster_scale,
                                        raster_scale,
                                        raster_scale,
                                        ink,
                                    );
                                }
                            }
                        }
                    } else {
                        let half = [
                            m.width as f32 * raster_scale / 2.0,
                            m.height as f32 * raster_scale / 2.0,
                        ];
                        self.shapes.push(Shape {
                            center: [gx + half[0], gy + half[1]],
                            half,
                            fill: color,
                            border: color,
                            params: [
                                m.width as f32,
                                m.height as f32,
                                0.0,
                                custom::BASE + glyph.slot as f32,
                            ],
                            angle: 0.0,
                        });
                    }
                }
                cx += Self::custom_advance(size, ch);
            } else {
                self.pixel_text(cx, y, size, color, &ch.to_string());
                cx += Self::custom_advance(size, ch);
            }
        }
        if self.audit {
            self.texts.truncate(texts);
            self.texts.push((first..self.shapes.len(), s.to_string()));
        }
        cx - x
    }

    fn pixel_text(&mut self, x: f32, y: f32, size: f32, color: [f32; 4], s: &str) -> f32 {
        let px = font_px(size);
        let script = font_script();
        let x = snap_to_grid(x);
        let y = snap_to_grid(y + (size - px * 7.0) / 2.0);
        let mut cx = x;
        let first = self.shapes.len();
        if !self.audit {
            // One quad per character, as wide as its glyph; the shader fills in its font pixels.
            for ch in s.chars() {
                let i = font::index_for(ch, script);
                let cols = font::columns(i) as f32;
                // Blank (space): nothing to draw.
                if i != 0 {
                    let half = [px * cols / 2.0, px * 3.5];
                    self.shapes.push(Shape {
                        center: [cx + half[0], y + half[1]],
                        half,
                        fill: color,
                        border: color,
                        params: [0.0, 0.0, 0.0, GLYPH_BASE + i as f32],
                        angle: 0.0,
                    });
                }
                cx += px * (cols + 1.0);
            }
            return cx - x;
        }
        // Layout checks (and their CPU-drawn pictures) see each font pixel run as its own rect.
        for ch in s.chars() {
            let i = font::index_for(ch, script);
            if let Some(bitmap) = font::chinese_pixels(i) {
                self.audit_chinese_glyph(bitmap, cx, y, px * 7.0, color);
                cx += px * 8.0;
                continue;
            }
            let cols = font::by_index(i);
            for (c, bits) in cols.iter().enumerate() {
                let mut row = 0;
                while row < 7 {
                    if bits & (1 << row) != 0 {
                        // Merge vertical runs into one rect to keep instance counts low.
                        let start = row;
                        while row < 7 && bits & (1 << row) != 0 {
                            row += 1;
                        }
                        let len = (row - start) as f32;
                        self.shapes.push(Shape {
                            center: [
                                cx + (c as f32 + 0.5) * px,
                                y + (start as f32 + len / 2.0) * px,
                            ],
                            half: [px * 0.5, px * len * 0.5],
                            fill: color,
                            border: color,
                            params: [0.0; 4],
                            angle: 0.0,
                        });
                    } else {
                        row += 1;
                    }
                }
            }
            cx += px * (cols.len() + 1) as f32;
        }
        if self.audit {
            self.texts.push((first..self.shapes.len(), s.to_string()));
        }
        cx - x
    }

    fn audit_chinese_glyph(&mut self, bitmap: &[u8], x: f32, y: f32, size: f32, color: [f32; 4]) {
        let px = size / font::CHINESE_SIDE as f32;
        let (rows, _) = bitmap.as_chunks::<{ font::CHINESE_SIDE }>();
        for (row, samples) in rows.iter().enumerate() {
            let mut col = 0;
            while col < samples.len() {
                let start = col;
                let alpha = samples[col];
                col += 1;
                while col < samples.len() && samples[col] == alpha {
                    col += 1;
                }
                if alpha != 0 {
                    let mut ink = color;
                    ink[3] *= f32::from(alpha) / 255.0;
                    self.rect(
                        x + start as f32 * px,
                        y + row as f32 * px,
                        (col - start) as f32 * px,
                        px,
                        ink,
                    );
                }
            }
        }
    }

    pub fn text_width(size: f32, s: &str) -> f32 {
        if crate::system_font::active() {
            return s.chars().map(|ch| Self::custom_advance(size, ch)).sum();
        }
        text_units(s, font_script()) as f32 * font_px(size)
    }

    fn custom_advance(size: f32, ch: char) -> f32 {
        crate::system_font::advance(ch).map_or_else(
            || (font::columns(font::index_for(ch, font_script())) + 1) as f32 * font_px(size),
            |advance| advance * crate::system_font::scale(shown_text_size(size)),
        )
    }

    /// The advance of one Latin character of text `size` tall (Japanese takes 4/3 of it).
    pub fn char_width(size: f32) -> f32 {
        if crate::system_font::active() {
            return Self::custom_advance(size, 'M');
        }
        font_px(size) * 6.0
    }

    /// The longest start of `s` (in bytes) that is at most `max_w` wide at `size`.
    pub fn fitting_prefix(size: f32, max_w: f32, s: &str) -> usize {
        if crate::system_font::active() {
            let mut width = 0.0;
            for (at, ch) in s.char_indices() {
                width += Self::custom_advance(size, ch);
                if width > max_w + 1e-3 {
                    return at;
                }
            }
            return s.len();
        }
        let room = (max_w / font_px(size) + 1e-3).floor() as usize;
        let mut w = 0;
        let script = font_script();
        for (at, ch) in s.char_indices() {
            w += font::columns(font::index_for(ch, script)) + 1;
            if w > room {
                return at;
            }
        }
        s.len()
    }

    /// Wraps at whitespace when possible and at glyph boundaries for words wider than the line.
    pub(crate) fn wrap_words(size: f32, width: f32, text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut line = String::new();
        for mut word in text.split_whitespace() {
            let next = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if Self::text_width(size, &next) <= width {
                line = next;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            while let Some(first) = word.chars().next() {
                let end = Self::fitting_prefix(size, width, word).max(first.len_utf8());
                if end == word.len() {
                    break;
                }
                out.push(word[..end].to_string());
                word = &word[end..];
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            out.push(line);
        }
        out
    }

    /// The `y` to draw text of `size` at for its ink to start at `top`: text that comes out
    /// taller than asked (`TextSizes`, a text grid) is centred on the line `size` takes, so it
    /// starts higher than `y` by half of what it grew.
    pub fn text_y_at(top: f32, size: f32) -> f32 {
        top - (size - Self::text_height(size)) / 2.0
    }

    /// The `y` to draw text of `size` at for it to be centred on `mid`: `text` centres what
    /// comes out on the line `size` takes, so that line's middle goes there.
    pub fn text_y_mid(mid: f32, size: f32) -> f32 {
        mid - size / 2.0
    }

    /// How tall text `size` comes out (`size`, or more on a text grid).
    pub fn text_height(size: f32) -> f32 {
        if crate::system_font::active() {
            shown_text_size(size)
        } else {
            font_px(size) * 7.0
        }
    }

    /// The size to draw text at so it comes out at most `max_h` tall: `size`, or on a text grid
    /// (where it may grow) the biggest whole-pixel size that fits. For secondary lines that
    /// would crowd the line above when everything grows.
    pub fn fit_height(size: f32, max_h: f32) -> f32 {
        if Self::text_height(size) <= max_h {
            return size;
        }
        let grid = TEXT_GRID.with(std::cell::Cell::get);
        let shown = if grid > 0.0 {
            (max_h / 7.0 * grid).floor().max(1.0) / grid * 7.0
        } else {
            max_h
        };
        asked_text_size(shown)
    }

    pub fn text_centered(&mut self, cx: f32, y: f32, size: f32, color: [f32; 4], s: &str) {
        let w = Self::text_width(size, s);
        self.text(cx - w / 2.0, y, size, color, s);
    }

    pub fn text_right(&mut self, right: f32, y: f32, size: f32, color: [f32; 4], s: &str) {
        let w = Self::text_width(size, s);
        self.text(right - w, y, size, color, s);
    }

    /// `s` as it fits in `max_w` at `size`: whole, or cut short with "...".
    pub fn fit(size: f32, max_w: f32, s: &str) -> String {
        if Self::text_width(size, s) <= max_w {
            return s.to_string();
        }
        let dots = Self::text_width(size, "...");
        if max_w < dots + Self::char_width(size) {
            return String::new();
        }
        format!(
            "{}...",
            s[..Self::fitting_prefix(size, max_w - dots, s)].trim_end()
        )
    }

    /// Like `fit`, but keeps the end (what is being typed) and cuts the start.
    pub fn fit_end(size: f32, max_w: f32, s: &str) -> String {
        if Self::text_width(size, s) <= max_w {
            return s.to_string();
        }
        let dots = Self::text_width(size, "...");
        if max_w < dots + Self::char_width(size) {
            return String::new();
        }
        // The longest end that fits after the dots.
        let room = max_w - dots;
        let start = s
            .char_indices()
            .map(|(at, _)| at)
            .find(|&at| Self::text_width(size, &s[at..]) <= room)
            .unwrap_or(s.len());
        format!("...{}", &s[start..])
    }

    /// A line of key hints ("Enter play  Esc back"; items apart by two or more spaces) as it
    /// fits in `max_w`: the first items that fit, whole.
    pub fn fit_hints(size: f32, max_w: f32, s: &str) -> String {
        // These name keys; a phone has none.
        if crate::mobile::active() {
            return String::new();
        }
        if Self::text_width(size, s) <= max_w {
            return s.to_string();
        }
        let gap = s
            .find("  ")
            .map(|i| s[i..].len() - s[i..].trim_start().len())
            .unwrap_or(2);
        let mut out = String::new();
        for item in s.split("  ").map(str::trim).filter(|i| !i.is_empty()) {
            let next = if out.is_empty() {
                item.to_string()
            } else {
                format!("{out}{}{item}", " ".repeat(gap))
            };
            if Self::text_width(size, &next) > max_w {
                break;
            }
            out = next;
        }
        out
    }

    /// The size to draw `s` at so it is at most `max_w` wide: `size`, or smaller down to `min`.
    pub fn fit_size(size: f32, min: f32, max_w: f32, s: &str) -> f32 {
        let w = Self::text_width(size, s);
        if w <= max_w {
            return size;
        }
        let grid = TEXT_GRID.with(std::cell::Cell::get);
        if grid > 0.0 && !crate::system_font::active() {
            // Font pixels come in whole render pixels: the biggest that fits.
            let per_px = max_w / text_units(s, font_script()).max(1) as f32;
            return asked_text_size((per_px * grid).floor().max(1.0) / grid * 7.0).max(min);
        }
        (size * max_w / w).max(min)
    }
}

#[cfg(test)]
mod tests {
    /// A space as tall as the screen (song select's Legacy layout) puts everything drawn in it
    /// back where it was drawn; a taller one scales it down onto the screen.
    #[test]
    fn a_space_of_the_screens_own_size_leaves_what_is_drawn_in_it_alone() {
        let draw = |h: f32| {
            let mut c = super::Canvas::<()>::default();
            c.clear(800.0);
            let space = c.begin_space_in(h, super::TextSizes::SAME, f32::INFINITY);
            let start = c.shapes.len();
            c.rect(100.0, 60.0, 40.0, 20.0, super::rgba(0xffffff, 1.0));
            c.hit(100.0, 60.0, 40.0, 20.0, ());
            c.clip_since(start, 90.0, 50.0, 60.0, 40.0);
            c.end_space(space);
            let s = c.shapes[start];
            (s.center, s.half, c.hits[0].rect, c.clips[0].1)
        };
        let height = super::VIRTUAL_HEIGHT;
        assert_eq!(
            draw(height),
            (
                [120.0, 70.0],
                [20.0, 10.0],
                [100.0, 60.0, 40.0, 20.0],
                [90.0, 50.0, 60.0, 40.0]
            )
        );
        let (center, half, hit, clip) = draw(2.0 * height);
        assert_eq!((center, half), ([60.0, 35.0], [10.0, 5.0]));
        assert_eq!(hit, [50.0, 30.0, 20.0, 10.0]);
        assert_eq!(clip, [45.0, 25.0, 30.0, 20.0]);
    }

    /// Moving what was drawn since a point moves its clips with it (a .tko map's slices in a play
    /// area smaller than the screen), and leaves the clips of what came before alone.
    #[test]
    fn moving_shapes_moves_their_clips_and_only_theirs() {
        let mut c = super::Canvas::<()>::default();
        c.clear(800.0);
        c.rect(0.0, 0.0, 10.0, 10.0, super::rgba(0xffffff, 1.0));
        c.clip_since(0, 0.0, 0.0, 400.0, 480.0);
        let start = c.shapes.len();
        c.rect(100.0, 100.0, 40.0, 40.0, super::rgba(0xffffff, 1.0));
        c.clip_since(start, 90.0, 80.0, 60.0, 100.0);
        c.transform_since(start, [0.0, 0.0], 0.5, 80.0, 48.0);
        assert_eq!(c.clips[0].1, [0.0, 0.0, 400.0, 480.0]);
        assert_eq!(c.clips[1].1, [125.0, 88.0, 30.0, 50.0]);
        // The strip still holds the shape it showed.
        let s = c.shapes[start];
        let [x, y, w, h] = c.clips[1].1;
        assert!(s.center[0] - s.half[0] >= x && s.center[0] + s.half[0] <= x + w);
        assert!(s.center[1] - s.half[1] >= y && s.center[1] + s.half[1] <= y + h);
    }

    #[test]
    fn nested_clips_flatten_to_the_part_both_allow() {
        let frame = [0.0, 0.0, 0.5, 1.0];
        let slice = [0.25, 0.0, 0.5, 0.25];
        let other = [0.0, 0.5, 1.0, 0.5];
        // The frame over everything, a slice inside it: before the fix the slice was dropped.
        let got = super::flatten_clips(vec![(0..10, frame), (3..5, slice), (12..14, other)]);
        assert_eq!(
            got,
            vec![
                (0..3, frame),
                (3..5, [0.25, 0.0, 0.25, 0.25]),
                (5..10, frame),
                (12..14, other),
            ]
        );
        // Two strips side by side inside one frame, and empty ranges left out.
        let got = super::flatten_clips(vec![
            (0..4, frame),
            (0..2, slice),
            (2..4, other),
            (6..6, other),
        ]);
        assert_eq!(
            got,
            vec![
                (0..2, [0.25, 0.0, 0.25, 0.25]),
                (2..4, [0.0, 0.5, 0.5, 0.5])
            ]
        );
    }

    #[test]
    fn an_outer_clip_keeps_the_inner_ones_cut_down_to_it() {
        let mut c = super::Canvas::<()>::default();
        for i in 0..10 {
            c.rect(i as f32, 0.0, 1.0, 1.0, [1.0; 4]);
            if i == 3 {
                // Shapes 4 and 5: a strip of their own, partly outside the frame.
                c.rect(0.0, 0.0, 1.0, 1.0, [1.0; 4]);
            }
        }
        // 11 shapes; the strip is 5..7.
        c.clips.push((5..7, [50.0, 0.0, 100.0, 480.0]));
        c.clip_since(2, 0.0, 10.0, 120.0, 100.0);
        let mut got = c.clips.clone();
        got.sort_by_key(|(r, _)| r.start);
        assert_eq!(
            got,
            vec![
                (2..5, [0.0, 10.0, 120.0, 100.0]),
                (5..7, [50.0, 10.0, 70.0, 100.0]),
                (7..11, [0.0, 10.0, 120.0, 100.0]),
            ]
        );
        // Without inner clips it's one range, as before.
        let mut c = super::Canvas::<()>::default();
        c.rect(0.0, 0.0, 1.0, 1.0, [1.0; 4]);
        c.clip_since(0, 1.0, 2.0, 3.0, 4.0);
        assert_eq!(c.clips, vec![(0..1, [1.0, 2.0, 3.0, 4.0])]);
    }

    #[test]
    fn a_frame_s_theme_holds_while_another_thread_sets_the_accent() {
        let mine = super::Theme {
            accent: 0x123456,
            animations: false,
            ..super::Theme::default()
        };
        super::set_frame_theme(Some(mine));
        let other = std::thread::spawn(|| {
            for i in 0..1000 {
                super::set_accent(i);
            }
            super::accent()
        });
        let seen = other.join().unwrap();
        assert_eq!(
            super::accent(),
            0x123456,
            "the frame's accent holds on this thread"
        );
        assert!(!super::animations());
        assert_eq!(super::theme(), mine);
        assert_ne!(seen, 0x123456, "a thread without a frame sees what's set");
        super::edit_frame_theme(|t| t.pulse = 0.5);
        assert_eq!(super::theme().pulse, 0.5);
        assert_eq!(super::accent(), 0x123456, "an edit keeps the rest");
        super::set_frame_theme(None);
        super::set_accent(super::DEFAULT_ACCENT);
    }

    #[test]
    fn a_background_s_window_zooms_in_on_its_middle_and_moves_with_its_lean() {
        use super::bg_window;
        assert_eq!(bg_window(1.0, 0.5, 1.0, [0.0; 2]), [0.0, 0.25, 1.0, 0.75]);
        assert_eq!(bg_window(1.0, 1.0, 2.0, [0.0; 2]), [0.25, 0.25, 0.75, 0.75]);
        // The picture moves right: the window onto it goes left.
        let [u0, _, u1, _] = bg_window(1.0, 1.0, 2.0, [0.1, 0.0]);
        assert!(
            (u0 - 0.2).abs() < 1e-6 && (u1 - 0.7).abs() < 1e-6,
            "{u0} {u1}"
        );
    }

    #[test]
    fn a_background_s_blurred_copy_is_small_and_keeps_its_colours() {
        assert_eq!(super::blurred_size(1920, 1080), (113, 64));
        assert_eq!(
            super::blurred_size(10, 4),
            (10, 4),
            "never bigger than the picture"
        );
        // A flat picture stays flat; a bright half bleeds into the dark one.
        let flat = super::shrink_blur(&[90; 64 * 32 * 2], 64, 32, 2, 16, 8);
        assert!(flat.iter().all(|&v| v == 90));
        let half: Vec<u8> = (0..64 * 32)
            .map(|i| if i % 64 < 32 { 0 } else { 255 })
            .collect();
        let soft = super::shrink_blur(&half, 64, 32, 1, 16, 8);
        assert!(
            soft[7] > 0 && soft[7] < soft[8] && soft[8] < 255,
            "{:?}",
            &soft[..16]
        );
    }

    #[test]
    fn a_present_mode_the_renderer_lacks_falls_back_like_the_renderer_does() {
        use super::PresentChoice::*;
        // OpenGL on Linux: vsync only.
        assert_eq!(Mailbox.within(&[Fifo]), Fifo);
        assert_eq!(Immediate.within(&[Fifo]), Fifo);
        // Windows' OpenGL: no mailbox.
        assert_eq!(Mailbox.within(&[Fifo, Immediate]), Immediate);
        assert_eq!(Immediate.within(&[Fifo, Mailbox, Immediate]), Immediate);
    }

    use wgpu::naga;

    #[test]
    fn accents_tint_the_greys_and_round_trip() {
        use super::*;
        // Pink: the blue cast turns pink, brightness stays.
        let [r, g, b] = tint_grey(0x6f6f86, 0xFF5FA2).unwrap();
        assert!(r > b && b > g, "{r} {g} {b}");
        assert!(((r + g + b) / 3.0 - (0x6f as f32 + 0x17 as f32 / 3.0) / 255.0).abs() < 0.01);
        // White, black, notes and other colours aren't the greys.
        for hex in [0xffffff, 0x000000, 0x438EAD, 0xFFD34D, 0x2b2433] {
            assert!(tint_grey(hex, 0xFF5FA2).is_none(), "{hex:06x}");
        }
        for (_, hex) in ACCENTS {
            assert_eq!(parse_accent(&accent_name(hex)), Some(hex));
            assert_eq!(rotate_hue(hex, 360.0), hex);
        }
        assert_eq!(parse_accent("#12ab9F"), Some(0x12ab9f));
        assert_eq!(accent_name(0x12ab9f), "#12ab9f");
        assert_eq!(parse_accent("#12ab9"), None);
        assert_eq!(rotate_hue(0xff0000, 120.0), 0x00ff00);
    }

    #[test]
    fn every_binding_the_shape_shader_reads_is_visible_to_the_stage_reading_it() {
        let src = super::shape_shader(crate::system_font::HEIGHT as u32);
        let module = naga::front::wgsl::parse_str(&src).expect("parses");
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .expect("valid");
        let mut checked = 0;
        for (i, ep) in module.entry_points.iter().enumerate() {
            let stage = match ep.stage {
                naga::ShaderStage::Vertex => wgpu::ShaderStages::VERTEX,
                naga::ShaderStage::Fragment => wgpu::ShaderStages::FRAGMENT,
                _ => continue,
            };
            let used = info.get_entry_point(i);
            for (h, var) in module.global_variables.iter() {
                let Some(b) = &var.binding else { continue };
                if used[h].is_empty() {
                    continue;
                }
                checked += 1;
                assert!(
                    super::shape_binding_stages(b.binding).contains(stage),
                    "{} reads binding {}, which its layout hides from it",
                    ep.name,
                    b.binding
                );
            }
        }
        assert!(checked > 2, "{checked}");
    }

    #[test]
    fn blurring_takes_one_run_of_shapes_a_frame() {
        use super::Canvas;
        let mut c = Canvas::<()>::default();
        c.clear(854.0);
        let square = |c: &mut Canvas<()>| {
            c.round_rect([0.0, 0.0], [4.0, 4.0], 0.0, [1.0; 4], [1.0; 4], 0.0);
        };
        square(&mut c);
        c.blur_since(0, 0.0);
        assert_eq!(c.blur, None, "no strength, nothing");
        c.blur_since(1, 1.0);
        assert_eq!(
            c.blur,
            Some((1..1, 1.0)),
            "no shapes yet: how far, nothing to draw"
        );
        square(&mut c);
        c.blur_since(0, 0.5);
        assert_eq!(c.blur, Some((0..2, 0.5)));
        // A later call from inside it takes the shapes since in.
        square(&mut c);
        c.blur_since(2, 2.0);
        assert_eq!(c.blur, Some((0..3, 1.0)), "strength at most 1");
        c.clear(854.0);
        assert_eq!(c.blur, None, "a new frame starts sharp");
    }

    #[test]
    fn the_blur_s_reads_cover_its_spread_at_any_size() {
        use super::gauss_steps;
        for (small, div, sigma_px) in [
            ((240, 135), 8.0, 18.0),
            ((60, 34), 8.0, 4.5),
            ((480, 270), 8.0, 64.0),
        ] {
            let [across, up] = gauss_steps(small, div, sigma_px);
            assert_eq!((across[1], up[0]), (0.0, 0.0), "one axis each");
            assert_eq!(across[2], up[2]);
            // 7 steps each way reach about 3 sigmas, and steps are at least a texel.
            let sigma_steps = (1.0 / (2.0 * across[2])).sqrt();
            assert!(7.0 / sigma_steps >= 2.0, "{small:?}: {sigma_steps}");
            assert!(across[0] * small.0 as f32 >= 1.0 - 1e-5);
            assert!(up[1] * small.1 as f32 >= 1.0 - 1e-5);
        }
    }

    #[test]
    fn a_sharp_background_never_reads_its_blurred_copy() {
        // The background covers the screen every frame: reading all four planes unconditionally
        // doubled what it cost a weak GPU. Sharp frames (a song) read only the sharp planes, and
        // fully blurred frames (song select's main look, idle) read only the small blurred planes.
        let module = naga::front::wgsl::parse_str(&super::bg_shader()).unwrap();
        let find_globals = |names: &[&str]| -> Vec<_> {
            module
                .global_variables
                .iter()
                .filter(|(_, g)| g.name.as_deref().is_some_and(|n| names.contains(&n)))
                .map(|(h, _)| h)
                .collect()
        };
        let sharp = find_globals(&["luma", "chroma"]);
        let blurred = find_globals(&["luma_blur", "chroma_blur"]);
        assert_eq!((sharp.len(), blurred.len()), (2, 2));
        let fs = &module
            .entry_points
            .iter()
            .find(|e| e.name == "fs")
            .unwrap()
            .function;
        let reads_in = |vars: &[_]| -> Vec<usize> {
            fs.expressions
                .iter()
                .filter(|(_, e)| match e {
                    naga::Expression::ImageSample { image, .. } => matches!(
                        fs.expressions[*image],
                        naga::Expression::GlobalVariable(g) if vars.contains(&g)
                    ),
                    _ => false,
                })
                .map(|(h, _)| h.index())
                .collect()
        };
        let sharp_reads = reads_in(&sharp);
        let blur_reads = reads_in(&blurred);
        let evaluated = |reads: &[usize], s: &naga::Statement| match s {
            naga::Statement::Emit(range) => {
                let r = range.index_range();
                reads
                    .iter()
                    .filter(|&&i| (r.start as usize..r.end as usize).contains(&i))
                    .count()
            }
            _ => 0,
        };
        let shallow = |reads: &[usize], stmts: &[naga::Statement]| -> usize {
            stmts.iter().map(|s| evaluated(reads, s)).sum()
        };
        // Nothing is read unconditionally at the function's top level.
        assert_eq!(shallow(&sharp_reads, &fs.body), 0);
        assert_eq!(shallow(&blur_reads, &fs.body), 0);
        let (accept, reject) = fs
            .body
            .iter()
            .find_map(|s| match s {
                naga::Statement::If { accept, reject, .. } => Some((accept, reject)),
                _ => None,
            })
            .expect("top-level blur check");
        // Fully blurred (`z >= 1.0`): reads only the blurred copy, never the sharp one.
        assert_eq!(shallow(&blur_reads, accept), 2);
        assert_eq!(shallow(&sharp_reads, accept), 0);
        // Sharp or blending (`else`): reads the sharp copy, and blurred only inside `z > 0.0`.
        assert_eq!(shallow(&sharp_reads, reject), 2);
        assert_eq!(shallow(&blur_reads, reject), 0);
        let inner_accept = reject
            .iter()
            .find_map(|s| match s {
                naga::Statement::If { accept, .. } => Some(accept),
                _ => None,
            })
            .expect("inner partial-blur check");
        assert_eq!(shallow(&blur_reads, inner_accept), 2);
        assert_eq!(shallow(&sharp_reads, inner_accept), 0);
    }

    #[test]
    fn shaders_compile() {
        let shapes = super::shape_shader(crate::system_font::HEIGHT as u32);
        let background = super::bg_shader();
        for (name, src) in [
            ("shapes", shapes.as_str()),
            ("background", background.as_str()),
            ("disc", super::DISC_SHADER),
            ("upscale", super::UPSCALE_SHADER),
            ("blur", super::BLUR_SHADER),
        ] {
            let module = naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(src)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::default(),
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        }
    }
}

#[cfg(test)]
mod picture_texture_tests {
    use super::*;

    #[test]
    fn the_picture_textures_start_a_fraction_of_their_full_size() {
        let bytes = |w: u32, h: u32| 4 * w as u64 * h as u64;
        let start = bytes(MEDIA_SIDE, MEDIA_START_HEIGHT) + bytes(CARD_SIDE[0], CARD_START_HEIGHT);
        let full = bytes(MEDIA_SIDE, MEDIA_SIDE) + bytes(CARD_SIDE[0], CARD_SIDE[1]);
        assert!(start * 5 < full, "{start} of {full} bytes up front");
    }

    #[test]
    fn the_textures_heights_stay_powers_of_two() {
        assert!(MEDIA_START_HEIGHT.is_power_of_two() && CARD_START_HEIGHT.is_power_of_two());
        for row in 0..MEDIA_SIDE / PICTURE_CELL {
            assert!(grown_media_height(MEDIA_START_HEIGHT, row).is_power_of_two());
        }
        for row in 0..CARD_SIDE[1] / CARD_CELL[1] {
            assert!(grown_card_height(CARD_START_HEIGHT, row).is_power_of_two());
        }
    }

    #[test]
    fn every_media_slot_fits_once_the_texture_has_grown_to_it() {
        let per = MEDIA_SIDE / PICTURE_CELL;
        let mut height = MEDIA_START_HEIGHT;
        for slot in 0..PICTURE_SLOTS {
            let row = (slot + 1) / per;
            let grown = grown_media_height(height, row);
            assert!(grown >= height && grown <= MEDIA_SIDE);
            assert!(grown >= (row + 1) * PICTURE_CELL, "slot {slot}");
            height = grown;
        }
        assert_eq!(grown_media_height(height, 1), height, "never shrinks");
    }

    #[test]
    fn every_card_slot_fits_once_the_texture_has_grown_to_it() {
        let per = CARD_SIDE[0] / CARD_CELL[0];
        let mut height = CARD_START_HEIGHT;
        for slot in 0..CARD_SLOTS {
            let row = slot / per;
            let grown = grown_card_height(height, row);
            assert!(grown >= height && grown <= CARD_SIDE[1]);
            assert!(grown >= (row + 1) * CARD_CELL[1], "slot {slot}");
            height = grown;
        }
        assert_eq!(height, CARD_SIDE[1]);
    }

    #[test]
    fn the_shader_reads_the_textures_own_size_and_skips_what_has_not_grown_yet() {
        let src = shape_shader(crate::system_font::HEIGHT as u32);
        assert!(src.contains("textureDimensions(cards)"));
        assert!(src.contains("textureDimensions(avatars)"));
        assert!(!src.contains("f32(MEDIA_SIDE)") && !src.contains("f32(4096)"));
    }
}

#[cfg(test)]
mod quad_pad_tests {
    use super::*;

    fn sd_round_box(p: [f32; 2], b: [f32; 2], r: f32) -> f32 {
        let q = [p[0].abs() - b[0] + r, p[1].abs() - b[1] + r];
        let outside = (q[0].max(0.0).powi(2) + q[1].max(0.0).powi(2)).sqrt();
        outside + q[0].max(q[1]).min(0.0) - r
    }

    #[test]
    fn a_quads_margin_adds_a_glows_width_to_the_edge_margin() {
        let ppu = 2.25;
        assert_eq!(quad_pad_px([8.0, 1.0, 0.0, 0.0], ppu), QUAD_EDGE_PAD);
        assert_eq!(
            quad_pad_px([0.0, 0.0, 0.0, GLYPH_BASE + 4.0], ppu),
            QUAD_EDGE_PAD
        );
        assert_eq!(quad_pad_px([0.0, 0.0, 0.0, 12.0], ppu), QUAD_EDGE_PAD);
        assert_eq!(
            quad_pad_px([8.0, 0.0, 4.0, 0.0], ppu),
            QUAD_EDGE_PAD + 4.0 * ppu
        );
        assert_eq!(
            quad_pad_px([0.0, 0.0, 0.0, -0.0 - 1.0], ppu),
            QUAD_PICTURE_PAD
        );
        assert_eq!(
            quad_pad_px([0.0, 0.0, 0.0, -PICTURE_BASE - 3.0], ppu),
            QUAD_PICTURE_PAD
        );
        assert_eq!(
            quad_pad_px([0.0, 0.0, 0.0, -CARD_BASE - 3.0], ppu),
            QUAD_PICTURE_PAD
        );
    }

    #[test]
    fn the_shader_pads_its_quads_by_the_same_rule() {
        let src = shape_shader(crate::system_font::HEIGHT as u32);
        assert!(
            src.contains(&format!(
                "select({QUAD_PICTURE_PAD:?}, {QUAD_EDGE_PAD:?}, inst.params.w >= -0.5)"
            )),
            "vertex shader and `quad_pad_px` must agree"
        );
        assert!(!src.contains("QUAD_"));
    }

    /// The shader's coverage is `clamp(0.5 - d, 0, 1)`: zero from half a pixel out, so the margin
    /// never cuts off a pixel that is drawn (it could be 0.5, `QUAD_EDGE_PAD`).
    #[test]
    fn a_plain_shapes_quad_reaches_past_everything_it_draws() {
        let ppu = 1.5;
        for half in [[1.0, 1.0], [2.0, 30.0], [48.0, 48.0], [300.0, 4.0]] {
            for radius in [0.0, 1.0, 7.0, 48.0] {
                let params = [radius, 0.0, 0.0, 0.0];
                let pad = quad_pad_px(params, ppu);
                let r = radius.min(half[0]).min(half[1]) * ppu;
                let b = [half[0] * ppu, half[1] * ppu];
                let (ex, ey) = (b[0] + pad, b[1] + pad);
                for k in 0..=40 {
                    let t = k as f32 / 40.0;
                    // Along the quad's edges and out past its corners.
                    for p in [
                        [ex, (2.0 * t - 1.0) * ey],
                        [(2.0 * t - 1.0) * ex, ey],
                        [-ex, (2.0 * t - 1.0) * ey],
                        [(2.0 * t - 1.0) * ex, -ey],
                    ] {
                        let coverage = (0.5 - sd_round_box(p, b, r)).clamp(0.0, 1.0);
                        assert!(coverage < 1e-4, "{half:?} r {radius} at {p:?}: {coverage}");
                    }
                }
            }
        }
    }

    #[test]
    fn only_a_plain_shape_rounded_all_the_way_is_a_circle() {
        assert!(is_circle([46.0, 46.0], [46.0, 4.6, 0.0, 0.0]));
        assert!(is_circle([48.0, 48.0], [60.0, 0.0, 0.0, 0.0]));
        assert!(is_circle([33.0, 33.0], [33.0, 0.0, 5.0, 0.0]));
        assert!(!is_circle([46.0, 30.0], [46.0, 0.0, 0.0, 0.0]), "a pill");
        assert!(
            !is_circle([46.0, 46.0], [8.0, 0.0, 0.0, 0.0]),
            "a rounded square"
        );
        assert!(
            !is_circle([46.0, 46.0], [46.0, 0.0, 0.0, 12.0]),
            "a skin image"
        );
        assert!(
            !is_circle([4.0, 4.0], [4.0, 0.0, 0.0, GLYPH_BASE + 2.0]),
            "a character"
        );
        assert!(
            !is_circle([40.0, 40.0], [40.0, 0.0, 0.0, -PICTURE_BASE - 1.0]),
            "a picture"
        );
    }

    /// The octagon the vertex shader lays round a circle's quad, as its corners.
    fn octagon(reach_px: f32) -> [[f32; 2]; 8] {
        std::array::from_fn(|k| {
            let a = (k as f32 + 0.5) * std::f32::consts::FRAC_PI_4;
            [
                a.cos() * reach_px * OCTAGON_REACH,
                a.sin() * reach_px * OCTAGON_REACH,
            ]
        })
    }

    /// Every pixel a circle draws anything on is inside its octagon: the octagon holds the disc
    /// the square quad's margin reached, and the shader's coverage (and a glow's falloff) is zero
    /// beyond that disc.
    #[test]
    fn a_circles_octagon_holds_everything_the_circle_draws() {
        let ppu = 2.25;
        for radius in [1.0, 3.0, 20.0, 46.0, 48.0] {
            for glow in [0.0, 6.0, 14.2] {
                let params = [radius, 0.0, glow, 0.0];
                let half = [radius, radius];
                assert!(is_circle(half, params));
                let r = radius * ppu;
                let reach = r + quad_pad_px(params, ppu);
                let corners = octagon(reach);
                for step in 0..720 {
                    let a = step as f32 * std::f32::consts::PI / 360.0;
                    let at_edge = [reach * a.cos(), reach * a.sin()];
                    // Inside every side of the octagon: no corner cuts the disc off.
                    for k in 0..8 {
                        let (p, q) = (corners[k], corners[(k + 1) % 8]);
                        let cross = (q[0] - p[0]) * (at_edge[1] - p[1])
                            - (q[1] - p[1]) * (at_edge[0] - p[0]);
                        assert!(
                            cross >= 0.0,
                            "r {radius} glow {glow}: {at_edge:?} past side {k}"
                        );
                    }
                    let d = reach - r;
                    let drawn = if glow > 0.0 {
                        (1.0 - d / (glow * ppu)).clamp(0.0, 1.0)
                    } else {
                        (0.5 - d).clamp(0.0, 1.0)
                    };
                    assert!(
                        drawn < 1e-4,
                        "r {radius} glow {glow}: {drawn} on the disc's rim"
                    );
                }
            }
        }
    }

    #[test]
    fn a_circles_octagon_costs_a_sixth_less_than_its_square() {
        let circle = Shape {
            center: [0.0; 2],
            half: [48.0, 48.0],
            fill: [0.0, 0.0, 0.0, 0.35],
            border: [0.0; 4],
            params: [48.0, 0.0, 0.0, 0.0],
            angle: 0.0,
        };
        let square = Shape {
            params: [8.0, 0.0, 0.0, 0.0],
            ..circle
        };
        let (a, b) = (shape_pixels(&circle, 1080), shape_pixels(&square, 1080));
        assert!(a < b * 0.85 && a > b * 0.78, "{a} against {b}");
    }

    #[test]
    fn the_octagon_strip_triangles_tile_the_octagon() {
        let corners = octagon(10.0);
        let at = |vi: u32| {
            let k = if vi & 1 == 0 { vi / 2 } else { 7 - vi / 2 };
            corners[k as usize]
        };
        let area: f32 = (0..6)
            .map(|t| {
                let (a, b, c) = (at(t), at(t + 1), at(t + 2));
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
            })
            .sum();
        let circumradius = 10.0 * OCTAGON_REACH;
        let octagon_area = 2.0 * std::f32::consts::SQRT_2 * circumradius * circumradius;
        assert!(
            (area - octagon_area).abs() < 1e-2,
            "{area} against {octagon_area}"
        );
        // The vertices past the quad's four repeat its last, so a plain quad is unchanged.
        assert_eq!(
            (0..8u32).map(|vi| vi.min(3)).collect::<Vec<_>>(),
            [0, 1, 2, 3, 3, 3, 3, 3]
        );
    }

    #[test]
    fn the_shader_draws_a_circle_as_an_octagon_strip() {
        let src = shape_shader(crate::system_font::HEIGHT as u32);
        assert!(src.contains("select(7u - vi / 2u, vi / 2u, (vi & 1u) == 0u)"));
        assert!(src.contains("let quad_vi = min(vi, 3u);"));
        assert!(src.contains(&format!("* {OCTAGON_REACH:?})")));
        assert_eq!(SHAPE_VERTICES, 8);
    }

    #[test]
    fn a_glow_fades_to_nothing_by_the_edge_of_its_quad() {
        let ppu = 1.5;
        let (half, glow) = ([20.0, 20.0], 6.0);
        let params = [20.0, 0.0, glow, 0.0];
        let pad = quad_pad_px(params, ppu);
        let b = [half[0] * ppu, half[1] * ppu];
        for k in 0..=40 {
            let t = (2.0 * k as f32 / 40.0 - 1.0) * (b[0] + pad);
            for p in [[b[0] + pad, t], [t, b[1] + pad]] {
                let d = sd_round_box(p, b, b[0]);
                assert!((1.0 - d / (glow * ppu)).clamp(0.0, 1.0) < 1e-4, "{p:?}");
            }
        }
    }
}

#[cfg(test)]
mod shape_limit_tests {
    use super::*;

    /// Where in its image (in the image's own pixels) the sprite shape `sh` drawn over the atlas
    /// rect for `[x0, y0, w, h]` of it samples at screen point `p`, as the shader works it out;
    /// None where it draws nothing.
    fn sampled(sh: &Shape, part: [f32; 4], p: [f32; 2]) -> Option<[f32; 2]> {
        let (sin, cos) = sh.angle.sin_cos();
        let (dx, dy) = (p[0] - sh.center[0], p[1] - sh.center[1]);
        let local = [dx * cos + dy * sin, -dx * sin + dy * cos];
        let uv = [
            local[0] / (2.0 * sh.half[0]) + 0.5,
            local[1] / (2.0 * sh.half[1]) + 0.5,
        ];
        uv.iter()
            .all(|u| (0.0..=1.0).contains(u))
            .then(|| [part[0] + uv[0] * part[2], part[1] + uv[1] * part[3]])
    }

    #[test]
    fn the_background_draws_the_ground_only_where_it_looks_the_same() {
        let mut c = Canvas::<()>::default();
        // Something clear first (a fade at rest), then the ground, then the rest.
        c.rect(0.0, 0.0, 10.0, 10.0, [1.0, 1.0, 1.0, 0.0]);
        c.ground_shade([0.0, 0.0], [854.0, 480.0], [0.04, 0.05, 0.08, 0.72], 0.6);
        c.rect(10.0, 10.0, 100.0, 100.0, [0.1, 0.1, 0.1, 0.94]);
        let s = &c.shapes;
        // Over an opaque background with nothing in the way: the ground is the background's.
        assert_eq!(foldable_ground(s, Some(1.0), &[], None, false), Some(1));
        // A background fading in over the clear colour, or none: its shape draws it.
        assert_eq!(foldable_ground(s, Some(0.6), &[], None, false), None);
        assert_eq!(foldable_ground(s, None, &[], None, false), None);
        // Cut (scissored or blurred), the opaque rect, or something drawn between.
        let cut = |r: std::ops::Range<usize>| [r];
        assert_eq!(foldable_ground(s, Some(1.0), &cut(1..3), None, false), None);
        assert_eq!(
            foldable_ground(s, Some(1.0), &cut(2..3), None, false),
            Some(1)
        );
        assert_eq!(foldable_ground(s, Some(1.0), &[], Some(1), false), None);
        assert_eq!(foldable_ground(s, Some(1.0), &[], None, true), None);
        // Anything seen before it: drawn as it was.
        let mut under = Canvas::<()>::default();
        under.rect(0.0, 0.0, 10.0, 10.0, [1.0, 1.0, 1.0, 0.5]);
        under.ground_shade([0.0, 0.0], [854.0, 480.0], [0.04, 0.05, 0.08, 0.72], 0.6);
        assert_eq!(
            foldable_ground(&under.shapes, Some(1.0), &[], None, false),
            None
        );
        // What the GPU gets: the folded ground drawn by nothing else, the rest as they were.
        let mut out = Vec::new();
        assert!(drawn_shapes(s, &PerSprite::default(), Some(1), &mut out));
        assert!(out[1].fill[3] == 0.0 && out[1].border[3] == 0.0);
        let bytes = bytemuck::bytes_of::<Shape>;
        assert!(bytes(&out[0]) == bytes(&s[0]) && bytes(&out[2]) == bytes(&s[2]));
        assert!(!drawn_shapes(s, &PerSprite::default(), None, &mut out));
    }

    #[test]
    fn a_trimmed_sprite_samples_its_image_where_the_whole_one_did() {
        // A 100x50 image of which [10, 5]..[70, 35] was kept, drawn turned and mirrored.
        let (iw, ih) = (100.0, 50.0);
        let kept = [10.0, 5.0, 60.0, 30.0];
        let mut trims = PerSprite::<[f32; 4]>::default();
        trims[Sprite::HealthBg as usize] = [
            kept[0] / iw,
            kept[1] / ih,
            (iw - kept[0] - kept[2]) / iw,
            (ih - kept[1] - kept[3]) / ih,
        ];
        let sprite = |half: [f32; 2], angle: f32| Shape {
            center: [300.0, 200.0],
            half,
            fill: [1.0; 4],
            border: [1.0; 4],
            params: [
                0.0,
                0.0,
                0.0,
                SPRITE_BASE + Sprite::HealthBg as usize as f32,
            ],
            angle,
        };
        let plain = Shape {
            params: [0.0, 0.0, 0.0, 0.0],
            ..sprite([50.0, 25.0], 0.0)
        };
        let other = Shape {
            params: [
                0.0,
                0.0,
                0.0,
                SPRITE_BASE + Sprite::HitCircle as usize as f32,
            ],
            ..sprite([50.0, 25.0], 0.0)
        };
        for whole in [
            sprite([100.0, 40.0], 0.0),
            sprite([100.0, 40.0], 0.7),
            sprite([-100.0, 40.0], -2.1),
        ] {
            let mut out = Vec::new();
            assert!(trim_sprites(&[plain, whole, other], &trims, &mut out));
            // Only the trimmed image's shape changes.
            let bytes = bytemuck::bytes_of::<Shape>;
            assert!(bytes(&out[0]) == bytes(&plain) && bytes(&out[2]) == bytes(&other));
            let cut = out[1];
            assert!(
                (cut.half[0] * cut.half[1]).abs() < 0.4 * (whole.half[0] * whole.half[1]).abs()
            );
            for i in 0..=200 {
                for j in 0..=200 {
                    let p = [180.0 + i as f32 * 1.2, 80.0 + j as f32 * 1.2];
                    let a = sampled(&whole, [0.0, 0.0, iw, ih], p);
                    let b = sampled(&cut, kept, p);
                    match (a, b) {
                        (Some(a), Some(b)) => assert!(
                            (a[0] - b[0]).abs() < 1e-2 && (a[1] - b[1]).abs() < 1e-2,
                            "{p:?}: {a:?} vs {b:?}"
                        ),
                        // What the cut shape leaves out is the clear outside the kept part.
                        (Some(a), None) => assert!(
                            a[0] <= kept[0] + 1e-2
                                || a[1] <= kept[1] + 1e-2
                                || a[0] >= kept[0] + kept[2] - 1e-2
                                || a[1] >= kept[1] + kept[3] - 1e-2,
                            "{p:?}: {a:?}"
                        ),
                        (None, Some(b)) => panic!("{p:?}: {b:?} drawn outside the image"),
                        (None, None) => {}
                    }
                }
            }
        }
        // A skin without margins anywhere sends the shapes up as they are.
        let mut out = Vec::new();
        assert!(!trim_sprites(&[plain], &PerSprite::default(), &mut out));
        assert!(out.is_empty());
    }

    #[test]
    fn a_background_comes_with_its_blurred_copies_made_where_it_was_read() {
        let (w, h) = (37, 21);
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 251) as u8).collect();
        let img = BgImage::from_rgba(w, h, &rgba);
        assert!(img.is_valid());
        let (sw, sh) = blurred_size(w, h);
        let (cw, ch) = BgImage::chroma_size(w, h);
        // What the render thread made of it when it went up, made ahead.
        assert_eq!(img.luma_blur, shrink_blur(&img.luma, w, h, 1, sw, sh));
        assert_eq!(img.chroma_blur, shrink_blur(&img.chroma, cw, ch, 2, sw, sh));
        assert_eq!(
            img.bytes(),
            img.luma.len() + img.chroma.len() + (sw * sh * 3) as usize
        );
    }

    #[test]
    fn a_card_picture_asked_for_twice_in_a_frame_is_one_and_drawn_if_either_draws_it() {
        let mut c = Canvas::<()>::default();
        c.clear(800.0);
        let (a, b) = (
            std::path::Path::new("/s/a/bg.jpg"),
            std::path::Path::new("/s/b/bg.jpg"),
        );
        c.want_card(a);
        c.want_card_keyed(&path_picture_key(b), b);
        c.card_picture(a, [0.0, 0.0, 10.0, 10.0], [1.0; 4], 0.0, [0.0; 2], None);
        c.want_card(b);
        let wanted: Vec<_> = c.cards_wanted.iter().map(|w| (w.0.clone(), w.2)).collect();
        assert_eq!(
            wanted,
            [(path_picture_key(a), true), (path_picture_key(b), false)]
        );
        c.clear(800.0);
        assert!(c.cards_wanted.is_empty());
        c.want_card(b);
        assert_eq!(c.cards_wanted.len(), 1, "a new frame asks afresh");
        assert_eq!(c.card_colour(a), c.card_colour_keyed(&path_picture_key(a)));
    }

    #[test]
    fn a_frame_never_asks_for_a_bigger_buffer_than_the_card_has() {
        // The crash: 2^22 shapes wanted 285212672 bytes of a card's 268435456.
        let max = 268_435_456;
        let limit = limit_of(max);
        assert!((limit * std::mem::size_of::<Shape>()) as u64 <= max);
        let capacity = (limit + 1000).next_power_of_two().min(limit);
        assert!((capacity * std::mem::size_of::<Shape>()) as u64 <= max);
    }

    #[test]
    fn frame_shapes_are_clamped_to_buffer_limit_before_upload() {
        let shape = Shape {
            center: [0.0; 2],
            half: [1.0; 2],
            fill: [1.0; 4],
            border: [0.0; 4],
            params: [0.0; 4],
            angle: 0.0,
        };
        let shapes = vec![shape; 10];
        let (clamped, cap) = clamp_shapes_and_capacity(&shapes, 6, 4);
        assert_eq!(clamped.len(), 6);
        assert_eq!(cap, 6);
        assert!(clamped.len() <= cap);
        // Within capacity: keeps existing buffer size and all shapes.
        let (within, same_cap) = clamp_shapes_and_capacity(&shapes[..3], 6, 4);
        assert_eq!(within.len(), 3);
        assert_eq!(same_cap, 4);
    }

    #[test]
    fn font_texture_height_fits_within_gpu_texture_limit() {
        let (_, base_h, _) = crate::font::atlas();
        assert!(base_h > 0 && base_h < 2048);
        for max_dim in [2048u32, 4096, 8192, 16384] {
            let custom_h = custom_font_height(base_h, max_dim);
            assert!(
                base_h + custom_h <= max_dim,
                "font atlas {} + {custom_h} exceeds GPU limit {max_dim}",
                base_h
            );
            assert!(custom_h <= crate::system_font::HEIGHT as u32);
            // Shader compiles cleanly with the clamped custom height.
            let src = super::shape_shader(custom_h);
            let module = wgpu::naga::front::wgsl::parse_str(&src).expect("parses");
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::default(),
            )
            .validate(&module)
            .expect("valid");
        }
        assert_eq!(custom_font_height(base_h, base_h), 0);
        assert_eq!(
            custom_font_height(base_h, 8192),
            crate::system_font::HEIGHT as u32
        );
    }

    #[test]
    fn oversized_skin_atlas_is_scaled_within_gpu_texture_limit() {
        let rgba = vec![128u8; 64 * 120 * 4];
        // Fits within limit: zero-copy, unchanged dimensions.
        let (w, h, data) = fit_atlas_rgba(64, 120, &rgba, 256);
        assert_eq!((w, h), (64, 120));
        assert!(matches!(data, std::borrow::Cow::Borrowed(_)));
        // Exceeds limit: scaled down proportionally so both sides <= max_dim.
        let (w, h, data) = fit_atlas_rgba(64, 120, &rgba, 60);
        assert!(w <= 60 && h <= 60 && w > 0 && h > 0);
        assert_eq!((w, h), (32, 60));
        assert_eq!(data.len(), (w * h * 4) as usize);
        // Empty or mismatched input falls back to a 1x1 transparent pixel.
        let (w, h, data) = fit_atlas_rgba(0, 0, &[], 2048);
        assert_eq!((w, h), (1, 1));
        assert_eq!(data.as_ref(), &[0u8; 4]);
    }

    #[test]
    fn swapchain_frame_latency_uses_queue_for_fifo_and_fast_frames() {
        assert_eq!(swapchain_frame_latency(PresentChoice::Fifo, false), 2);
        assert_eq!(swapchain_frame_latency(PresentChoice::Fifo, true), 2);
        assert_eq!(swapchain_frame_latency(PresentChoice::Immediate, false), 1);
        assert_eq!(swapchain_frame_latency(PresentChoice::Immediate, true), 4);
        assert_eq!(swapchain_frame_latency(PresentChoice::Mailbox, false), 1);
        assert_eq!(swapchain_frame_latency(PresentChoice::Mailbox, true), 4);
    }

    #[test]
    fn dx12_recreates_surface_only_when_frame_latency_decreases() {
        // First configure has no existing swapchain to reset.
        assert!(!dx12_needs_surface_recreate(wgpu::Backend::Dx12, None, 1));
        assert!(!dx12_needs_surface_recreate(wgpu::Backend::Dx12, None, 2));
        // Decreasing latency (e.g. Fifo 2 -> Immediate 1, fast_frames 4 -> 1 or 2) must recreate.
        assert!(dx12_needs_surface_recreate(wgpu::Backend::Dx12, Some(2), 1));
        assert!(dx12_needs_surface_recreate(wgpu::Backend::Dx12, Some(4), 1));
        assert!(dx12_needs_surface_recreate(wgpu::Backend::Dx12, Some(4), 2));
        // Equal or increasing latency (resize, Immediate 1 -> fast_frames 4) reuses the swapchain.
        assert!(!dx12_needs_surface_recreate(
            wgpu::Backend::Dx12,
            Some(1),
            1
        ));
        assert!(!dx12_needs_surface_recreate(
            wgpu::Backend::Dx12,
            Some(1),
            4
        ));
        assert!(!dx12_needs_surface_recreate(
            wgpu::Backend::Dx12,
            Some(1),
            2
        ));
        // Other backends never need DX12's swapchain recreate workaround.
        for backend in [
            wgpu::Backend::Vulkan,
            wgpu::Backend::Metal,
            wgpu::Backend::Gl,
        ] {
            assert!(!dx12_needs_surface_recreate(backend, Some(4), 1));
            assert!(!dx12_needs_surface_recreate(backend, Some(2), 1));
        }
    }
}

/// Swapchain `desired_maximum_frame_latency` for a present mode and `fast_frames` state.
pub(crate) fn swapchain_frame_latency(present: PresentChoice, fast_frames: bool) -> u32 {
    match present {
        PresentChoice::Fifo => 2,
        _ if fast_frames => 4,
        _ => 1,
    }
}

/// Whether DX12 needs a fresh `wgpu::Surface` before `Surface::configure` with `new_latency`.
///
/// On DX12, wgpu's `Surface::configure` reuses the existing `IDXGISwapChain3` via `ResizeBuffers`
/// and calls `SetMaximumFrameLatency` on it. DXGI's frame-latency waitable semaphore does not
/// shrink when `SetMaximumFrameLatency` decreases, so lowering latency on an existing swapchain
/// (`Fifo` 2 -> `Immediate` 1, or `fast_frames` 4 -> 1/2) cumulatively increases queued visual
/// delay. Recreating the surface drops the old swapchain so `configure` creates a new one with a
/// fresh waitable semaphore, keeping both low latency and `fast_frames` / `Fifo` throughput.
pub(crate) fn dx12_needs_surface_recreate(
    backend: wgpu::Backend,
    configured_latency: Option<u32>,
    new_latency: u32,
) -> bool {
    backend == wgpu::Backend::Dx12 && configured_latency.is_some_and(|prev| new_latency < prev)
}

#[cfg(all(test, feature = "gpu-tests"))]
#[path = "regression/font_gpu.rs"]
mod font_gpu;

#[cfg(all(test, feature = "gpu-tests"))]
impl Renderer {
    /// A renderer with no window, drawing to textures of its own (`submit_image`).
    pub(crate) fn headless(width: u32, height: u32) -> Renderer {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("gpu-tests requires a GPU or software graphics adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("taiko headless"),
            required_limits:
                wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .unwrap();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Rgba8Unorm,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            color_space: Default::default(),
            view_formats: Vec::new(),
        };
        Self::assemble(
            &adapter,
            device,
            queue,
            None,
            None,
            config,
            vec![wgpu::PresentMode::Fifo],
            PresentChoice::Fifo,
            false,
        )
        .unwrap()
    }

    /// An image the renderer's size to draw a frame to (`submit_image`).
    pub(crate) fn new_image(&self) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("headless frame"),
            size: wgpu::Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    pub(crate) fn submit_image(
        &mut self,
        image: wgpu::Texture,
        shapes: &[Shape],
        clear: [f64; 3],
        clips: Vec<(std::ops::Range<usize>, [f32; 4])>,
        opaque: Option<(usize, [f32; 4])>,
    ) {
        self.submit_to(Output::Image(image), shapes, clear, false, clips, opaque);
    }

    /// A frame that does nothing but clear and submit: what a frame costs before it draws.
    pub(crate) fn empty_frame(&self, image: &wgpu::Texture) {
        let view = image.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
        self.queue.submit([encoder.finish()]);
    }

    /// Buffer writes (calls, bytes) since the last call.
    pub(crate) fn take_written(&self) -> (u32, u64) {
        WRITTEN.take()
    }

    pub(crate) fn wait_idle(&self) {
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
    }
}
