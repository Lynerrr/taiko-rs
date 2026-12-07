//! The editor's screen: the playfield preview, the timeline with the notes on it, the slider
//! velocity graph, and the inspector, with the mouse and keyboard handling that goes with them.
//!
//! It's drawn in the game's virtual units like every other screen and does its own hit testing
//! (the buttons it draws are remembered for the next click), so the rest of the client only has
//! to hand it the pointer, the wheel and the keys.

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use winit::keyboard::KeyCode;

use super::chart::{HitObject, Taiko};
use super::state::{Editor, Tool};
use super::tempo;
use super::timing;
use super::tools::{GimmickTool, Target};
use crate::audio::{Engine, Sfx, Track};
use crate::beatmap::{self, OSU_TIMING_MS};
use crate::game::{Game, Play};
use crate::hit::Canvas;
use crate::render::{accent, rgba};
use crate::video::FRAME_VW;

mod background;
mod chrome;
mod clips;
mod cmd;
pub mod collab;
mod collab_panel;
mod curves;
mod gizmo;
mod help;
mod keys;
mod lines;
mod look;
mod manual;
mod manual_text;
mod menu;
mod motion;
mod nodes;
mod panel;
mod preview;
mod resnap;
mod run;
mod setup;
mod snap;
mod strip;
mod timing_panel;
mod timing_win;
mod upload;

#[cfg(test)]
pub use chrome::FRIENDS_CHIP_ROOM;
use clips::{CF, FxAct};
use cmd::Cmd;
pub use cmd::Mode;
use curves::{SAct, SF};
use keys::{KAct, KF};
use lines::TAct;
use look::Look;
use nodes::NAct;
use panel::{GFlag, GParam};
use strip::STRIP;

pub type TrackResult = Result<Arc<Track>, String>;

/// The modifier keys held.
#[derive(Clone, Copy, Default)]
pub struct Keys {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

pub enum KeyResult {
    Handled,
    /// Not the editor's: the game's own keys (volume, screenshots...) get it.
    Pass,
    Exit,
}

/// Something typed into a value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Bpm,
    Sv,
    /// A factor every selected green line's speed is multiplied by (several lines selected).
    SvTimes,
    Volume,
    Meter,
    Time,
    /// The sample set (cycles Auto, Normal, Soft, Drum) and the custom sample index.
    Sample,
    Index,
    /// A number of the SV tool.
    S(SF),
    /// A number of the effect clip picked.
    Fx(CF),
    /// A number of the keyframe picked.
    Key(KF),
    /// The text of the text block picked.
    FxText,
    /// A setting of Song setup.
    Meta(crate::editor::setup::Key),
    /// A line for the mapping session: chat, or a review comment at the playhead.
    Say(collab::Say),
    /// The playhead's time, typed (or pasted) to jump there.
    Playhead,
    /// The name of a group of notes on the Motion page (double-click its button).
    GroupName(usize),
}

/// The most characters free text box `f` takes.
fn text_max(f: Field) -> usize {
    match f {
        Field::Meta(k) => k.max_len(),
        Field::Say(_) => collab::SAY_MAX,
        Field::Playhead => 40,
        Field::GroupName(_) => crate::tko::gimmick::MAX_NAME,
        _ => crate::tko::clips::MAX_TEXT,
    }
}

impl Field {
    /// Typed as free text (`type_text`), not as a number.
    fn is_text(self) -> bool {
        match self {
            Field::FxText | Field::Say(_) | Field::Playhead | Field::GroupName(_) => true,
            Field::Meta(k) => k.is_text(),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Btn {
    /// The playhead's time by Play: type a time to jump to.
    Clock,
    /// Copies the playhead's time, the way osu! writes it for modding.
    CopyTime,
    Resnap,
    /// A control of Timing > Snap notes to the grid.
    Rs(resnap::RsAct),
    AddRed,
    AddGreen,
    Kiai,
    Omit,
    Dec(Field),
    Inc(Field),
    Edit(Field),
    GPage(u8),
    GTool(GimmickTool),
    GStep(GParam, i32),
    GFlag(GFlag),
    GApply(Target),
    GPreview,
    GKeep,
    GCancel,
    GBase,
    K(KAct),
    Fx(FxAct),
    M(motion::MAct),
    N(NAct),
    T(TAct),
    /// The snap popover.
    Snap(snap::SnapAct),
    /// The SV tool and the velocity graph.
    S(SAct),
    /// A command by name (the same ones the keys and the menus run).
    C(Cmd),
    /// The upload window.
    U(upload::UpAct),
    /// The manual.
    Man(manual::ManAct),
    /// Opens or closes the menu at this position of the bar.
    Menu(usize),
    TourNext,
    TourBack,
    TourSkip,
    /// A row of the timing window.
    Line(u64),
    /// The window's filter chip.
    TwFilter(u8),
    /// The window's scroll bar track (a press starts the drag).
    TwBar,
    /// The mapping session's panel.
    Collab(collab::CollabAct),
}

#[derive(Clone, Copy)]
enum Drag {
    None,
    Scrub,
    /// A box over the notes, in map ms (so it stays right while the view scrolls under it).
    Box {
        from: f64,
        to: f64,
        down_x: f32,
        /// The pointer has left the press by more than a click's worth.
        moved: bool,
        /// Shift: keep what was selected.
        add: bool,
        /// Where the press was: the box covers the rows (notes, fakes) between it and the pointer.
        y0: f32,
    },
    /// Timing lines picked in the strip, dragged by `anchor` (`grab` ms into it).
    StripLines {
        anchor: u64,
        grab: f64,
        down_x: f32,
        moved: bool,
    },
    /// A box over the strip of timing lines, in map ms, from a press at `y0`.
    StripBox {
        from: f64,
        to: f64,
        y0: f32,
        down_x: f32,
        moved: bool,
        add: bool,
    },
    Move {
        anchor: u64,
        grab: f64,
        /// A click (no drag) on the one fake picked in a stack picks the next one in it.
        cycle: bool,
        /// Where it was pressed (map ms).
        down_t: f64,
    },
    Resize {
        id: u64,
    },
    Place {
        start: f64,
        swell: bool,
        from_x: f32,
    },
    /// Middle button (or the left one, with `left_pan`): the timeline follows the pointer.
    Slide {
        from_x: f32,
        start: f64,
        /// The left button: let go where it went down, a click (the playhead goes there).
        left: bool,
    },
    /// Dragging along the whole-song bar.
    Overview,
    /// The timing window's scroll bar.
    TwScroll,
    Lines {
        anchor: u64,
    },
    /// A box dragged over the velocity graph.
    GBox {
        from: (f32, f32),
        to: (f32, f32),
    },
    /// Keys picked on the graph, dragged by key `index` of `View::k_base` (Ctrl: copies of
    /// them), pressed at `down`; `moved` once the pointer left the press.
    Key {
        index: usize,
        copy: bool,
        down: (f32, f32),
        moved: bool,
    },
    /// A box over the key graph to pick the keys in it: map ms and screen y; `add` (Shift or
    /// Ctrl) keeps the keys picked.
    KBox {
        t0: f64,
        y0: f32,
        t1: f64,
        y1: f32,
        add: bool,
    },
    Node {
        id: u32,
        dx: f32,
        dy: f32,
    },
    Wire {
        from: u32,
    },
    Pan {
        last: (f32, f32),
    },
    /// A curve drawn across the graph, in map ms and the graph's unit.
    Brush {
        t0: f64,
        v0: f64,
        t1: f64,
        v1: f64,
    },
    /// The end of the picked curve being dragged (false: its start).
    Handle {
        end: bool,
    },
    /// An effect clip being drawn on a row, from and to (ms).
    FxNew {
        row: u8,
        from: f64,
        to: f64,
    },
    /// An effect clip moved by its body: how far into it it was grabbed (ms).
    FxMove {
        id: u32,
        grab: f64,
        /// Ctrl held: the first move drags copies (a click without one takes it in or out).
        copy: bool,
    },
    /// An effect clip resized by one end.
    FxEdge {
        id: u32,
        end: bool,
    },
    /// A box dragged over the clip rows to pick the clips in it: map ms and screen y.
    FxBox {
        t0: f64,
        y0: f32,
        t1: f64,
        y1: f32,
        add: bool,
    },
    /// The playfield picked up in the preview: what the drag does, where it was pressed, its
    /// X, Y, rotation and zoom then, and the moment the keys go at.
    /// With `layer`, the text or picture block picked is placed instead (`at` is then its x, y,
    /// turn and size).
    Gizmo {
        grip: gizmo::Grip,
        from: (f32, f32),
        at: (f64, f64, f64, f64),
        t: f64,
        layer: Option<u32>,
    },
    /// A point of a group's approach path, moved in the preview.
    PathPoint {
        group: usize,
        point: usize,
        /// Where the point was when the drag began (playfield units): Shift keeps it level or
        /// plumb with this.
        from: [f64; 2],
    },
    /// A before-the-hit key of a group, moved on the Motion page's graph.
    BeforeKey {
        group: usize,
        index: usize,
    },
}

/// The tools, in the order of their keys.
fn tools() -> [(&'static str, &'static str, Tool); 4] {
    [
        ("1", tr!("Select"), Tool::Select),
        ("2", tr!("Note"), Tool::Note),
        ("3", tr!("Roll"), Tool::Roll),
        ("4", tr!("Denden"), Tool::Swell),
    ]
}

const RATES: [u32; 4] = [25, 50, 75, 100];

const NOTE_R: f32 = 12.0;
/// How far from the end of a roll or swell its tail can be grabbed, in pixels.
const TAIL_GRAB: f32 = 7.0;
const BIG_R: f32 = 16.0;
/// How tall the fakes' row along the bottom of the lane is (`.tko` maps).
const FAKE_ROW: f32 = 22.0;
/// How big a fake is drawn in its row, against a note.
const FAKE_SCALE: f32 = 0.6;
const DON: u32 = 0xEB452C;
const KAT: u32 = 0x438EAD;
const ROLL: u32 = 0xFCB806;
const SWELL: u32 = 0xF58A2A;
const RED_LINE: u32 = 0xE2463C;
const GREEN_LINE: u32 = 0x4FD16B;

/// Where the pieces of the screen go.
#[derive(Clone, Copy, Default)]
pub struct Layout {
    pub menu: [f32; 4],
    pub modes: [f32; 4],
    pub preview: [f32; 4],
    /// The panel beside the preview that belongs to the mode.
    pub inspector: [f32; 4],
    /// The notes' lane (the ruler is its top strip); the tool palette sits left of it.
    pub timeline: [f32; 4],
    pub palette: [f32; 4],
    pub graph: [f32; 4],
    /// The node canvas and the strip above it, which take the timeline's place on the Nodes page.
    pub nodes: [f32; 4],
    pub strip: [f32; 4],
    /// The whole song, small, under everything: where you are and where the notes are.
    pub overview: [f32; 4],
    pub status: [f32; 4],
    /// The F6 timing window (empty while it is closed).
    pub window: [f32; 4],
}

/// How much music is cut out with the metronome's clicks in it at a time (ms of the track).
const METRONOME_BAKE_MS: f64 = 45_000.0;
/// The colour of effect marks (.tko).
pub(super) const MARK_COL: u32 = 0xB36BFF;
/// The preview point's mark (where song select plays the song from).
pub(super) const PREVIEW_COL: u32 = 0x5FD38A;
/// How tall the ruler across the top of the timeline is.
const RULER: f32 = 14.0;

impl Layout {
    pub fn new(w: f32, mode: Mode, windowed: bool) -> Layout {
        let ph = 158.0;
        let pw = ph * 16.0 / 9.0;
        let top = 44.0;
        let low = top + ph + 6.0;
        // The velocity graph is the thing Timing mode is about, so it gets the room; in Effects
        // the rows of clips (or the keyframe graph) do.
        let (tl_h, gap) = if mode == Mode::Timing || mode == Mode::Effects {
            (96.0, 4.0)
        } else {
            (146.0, 4.0)
        };
        let graph_y = low + tl_h + gap;
        let graph_h = 430.0 - graph_y;
        if windowed {
            // The window takes the preview, the panel and the graph; the timeline stays under it.
            let low = 322.0;
            return Layout {
                menu: [0.0, 0.0, w, 14.0],
                modes: [8.0, 17.0, w - 16.0, 22.0],
                window: [8.0, top, w - 16.0, low - top - 6.0],
                palette: [8.0, low, 30.0, 108.0],
                timeline: [42.0, low, w - 50.0, 108.0],
                overview: [8.0, 434.0, w - 16.0, 9.0],
                status: [8.0, 447.0, w - 16.0, 30.0],
                ..Layout::default()
            };
        }
        Layout {
            menu: [0.0, 0.0, w, 14.0],
            modes: [8.0, 17.0, w - 16.0, 22.0],
            preview: [8.0, top, pw, ph],
            inspector: [pw + 16.0, top, (w - pw - 24.0).max(120.0), ph],
            palette: [8.0, low, 30.0, tl_h],
            timeline: [42.0, low, w - 50.0, tl_h],
            graph: [8.0, graph_y, w - 16.0, graph_h],
            strip: [8.0, low, w - 16.0, 20.0],
            nodes: [8.0, low + 24.0, w - 16.0, 430.0 - low - 24.0],
            overview: [8.0, 434.0, w - 16.0, 9.0],
            status: [8.0, 447.0, w - 16.0, 30.0],
            window: [0.0; 4],
        }
    }
}

/// What an open modal question is asking.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Modal {
    /// Leaving with unsaved changes.
    Leave,
    /// Sending the map to taiko.rs.
    Upload,
    /// The manual.
    Manual,
    /// File > Song setup.
    Setup,
    /// Timing > Snap notes to the grid.
    Resnap,
    /// A picture dropped on the editor: make it the background?
    Background,
}

pub struct View {
    pub ed: Editor,
    /// The mapping session the chart is edited in, if any (none while editing alone).
    pub collab: Option<Box<super::collab::session::Session>>,
    /// The session's connection, and how to connect again when it drops.
    pub link: Option<taiko_proto::mapping::Link>,
    pub relink: Option<collab::Relink>,
    /// The server runs mapping sessions and we're logged in to it (set by the screen): the
    /// editor offers to start one.
    pub sessions: bool,
    /// Starting a session was asked for (the screen takes it).
    session_wanted: Option<taiko_proto::mapping::Mode>,
    /// The session window under the menu bar's "Mapping session" button is open: the kinds of
    /// session to start, or in a session its panel (people, chat, comments).
    picking_mode: bool,
    /// The session chat lines read (`Session::heard` when the chat was last in sight).
    chat_seen: u64,
    /// The last chat line from someone else that came while the chat was out of sight: who
    /// said it, what, and when it came. It shows under the session's button for a while.
    chat_popup: Option<(u32, String, Instant)>,
    /// A chat line came that wasn't in sight: the screen plays the message chime once.
    chat_ping: bool,
    /// Saves the mapper asked for since the screen last looked, for a secret medal.
    saves: u32,
    /// The last of our edits the session's server refused: why, and when. The timeline says so
    /// in plain sight for a while, not only in the status line.
    refused: Option<(String, Instant)>,
    /// When we last asked the host in the chat for something to map (asked once a while only).
    asked_host_at: Option<Instant>,
    /// The session we were in when the editor was left (not kicked, not ended): the game offers
    /// to go back to it.
    left_session: Option<collab::LeftSession>,
    /// The kind of session picked in that window.
    session_pick: taiko_proto::mapping::Mode,
    /// Where the session window was drawn last (clicks on it stay in it).
    session_win: [f32; 4],
    /// Where the session panel's tips start in `tips`: over the panel, only those show.
    panel_tips_from: usize,
    /// How far the session panel's list is scrolled.
    panel_scroll: f32,
    /// The host's list of mappers open under a button, to give that thing to one of them.
    give_pick: Option<collab::GivePick>,
    /// A button of the session panel that asks for a second click, clicked once, and when.
    armed: Option<(collab::Armed, Instant)>,
    /// The library entry being edited (its music is the track).
    pub entry: usize,
    pub track: Option<Arc<Track>>,
    track_rx: Option<Receiver<TrackResult>>,
    /// The music's waveform under the notes, and one being made for a newly loaded track.
    wave: Option<Arc<super::wave::Wave>>,
    wave_rx: Option<Receiver<super::wave::Wave>>,
    pub wave_on: bool,
    /// Clicks on the beats of the red lines while the song plays (Timing mode).
    pub metronome: bool,
    /// Map ms up to which the clicks are baked into the music playing, when they are.
    met_until: Option<f64>,
    /// A left drag over empty timeline pans it (View > Left drag pans); a box is Ctrl+drag.
    pub left_pan: bool,
    /// Sample rate the engine plays at, to know how long the track is.
    audio_rate: f64,
    pub rate: u32,
    pub want_rate: Option<f64>,
    /// Play was pressed while the music was still loading (at a new speed): it starts once the
    /// track is there.
    play_when_loaded: bool,
    /// A file for the game to show in the file manager: the map (File > Open song folder), or
    /// what was exported.
    show: Option<std::path::PathBuf>,
    /// A save moved the map's file to a new name (from, to), for the game's list to follow.
    renamed: Option<(std::path::PathBuf, std::path::PathBuf)>,
    /// An export on its way: the file it wrote.
    export_rx: Option<Receiver<Result<std::path::PathBuf, String>>>,
    /// A picture dropped on the editor, waiting for the answer to "make it the background?".
    bg_ask: Option<std::path::PathBuf>,
    /// The file dialog of File > Background picture on its way.
    bg_pick: Option<background::Pick>,
    game: Option<Box<Play>>,
    game_err: Option<String>,
    /// The chart changed at this moment and the preview hasn't caught up.
    stale: Option<Instant>,
    /// Only others changed it (a mapping session): their drags come in many times a second,
    /// so the preview catches up every so often, as during a drag of ours.
    stale_remote: bool,
    /// Map ms the preview was last set to.
    shown: f64,
    playing: Option<(Instant, f64)>,
    last_played: f64,
    /// The playhead was moved while the song plays: the music is to follow it there.
    reseek: bool,
    /// When the music last jumped (a drag on the ruler doesn't restart it every frame).
    sought: Instant,
    /// Left edge of the timeline (ms) and how many ms one unit of width holds.
    pub view_start: f64,
    pub ms_per_px: f64,
    drag: Drag,
    buttons: Vec<([f32; 4], Btn)>,
    pub layout: Layout,
    pub status: String,
    pub sel_line: Option<u64>,
    typing: Option<(Field, String)>,
    /// A text block's words just opened for typing: the first key replaces them all.
    typing_fresh: bool,
    /// The caret and selection in the free text being typed (`typing`), as the game's other
    /// text boxes have them: arrows, Home/End, Ctrl+A, copy, cut and paste.
    text_edit: Option<(Field, crate::text_input::TextInput)>,
    /// Song setup's star rating, as of a history revision.
    setup_stars: Option<(u64, Option<f64>)>,
    /// A test play asked for: from this map time, or (None) from the start.
    want_test: Option<Option<f64>>,
    /// A new difficulty of the set asked for from the File menu: with this one's notes (true)
    /// or empty, keeping the timing (false). The screen makes it and opens it.
    want_new_diff: Option<bool>,
    /// Another difficulty of the set to open: the upload window put the open file back to
    /// what was approved, and its changes are in this one now.
    want_open: Option<(std::path::PathBuf, Option<String>)>,
    mouse: (f32, f32),
    pub width: f32,
    /// What the middle of the screen is for.
    pub mode: Mode,
    /// Gimmicks mode: 0 structures, 1 generate SV. Effects mode: 2 keyframes, 3 nodes.
    g_page: u8,
    g_tool: GimmickTool,
    /// A gimmick was applied as a preview and can still be cancelled.
    g_pending: bool,
    /// Keyframe page: editing the playfield's tracks (else a group's), which property, which key.
    k_field: bool,
    k_group: usize,
    k_prop: usize,
    k_sel: Option<usize>,
    /// Several keys picked on the graph (indices into the track, `k_sel` among them): they
    /// move, copy, ease and delete together. Ignored when it doesn't hold `k_sel`.
    k_many: Vec<usize>,
    /// The track as it was when a drag of keys began, and the keys dragged in it: every step
    /// of the drag is laid out from them.
    k_base: Vec<crate::tko::track::Key>,
    k_base_picked: Vec<usize>,
    /// A key pressed that a click (no drag) takes in or out (Ctrl) or picks alone.
    k_click: Option<usize>,
    /// The effect clip picked.
    fx_sel: Option<u32>,
    /// The shelf effect a drag on an empty row draws, picked on the shelf.
    fx_armed: Option<usize>,
    /// The shelf's open tab.
    fx_tab: crate::editor::clips::Shelf,
    /// Every clip picked (with `fx_sel`, the one whose settings show).
    fx_many: Vec<u32>,
    /// The first clip row shown (the rows scroll).
    fx_top: u8,
    /// How far the clips page of the panel is scrolled (units), when it is taller than the panel,
    /// and the clip it was scrolled for (another one starts at the top).
    fx_scroll: f32,
    fx_scroll_for: Option<u32>,
    /// How far it can scroll, as last drawn (0: it fits).
    fx_page_most: f32,
    /// The open "what it moves" menu and the button it hangs from.
    fx_drop: Option<(u8, [f32; 4])>,
    /// The snap popover, when open.
    snap_pop: Option<snap::Pop>,
    /// Where the toolbar draws its Snap control (the popover hangs under it).
    snap_anchor: [f32; 4],
    /// The mapper's own snap presets.
    pub snap_presets: Vec<crate::editor::snaps::SnapPreset>,
    /// The preset in use (an index into `snap_presets`); `None` is the built-in "All".
    pub snap_active: Option<usize>,
    /// The presets or the choice changed: the game saves them to the config.
    pub snap_dirty: bool,
    /// The clips being moved and where they were: id, start, end, row.
    fx_orig: Vec<(u32, f64, f64, u8)>,
    /// A press on a clip already picked with others: picks it alone if it isn't dragged.
    fx_click: Option<u32>,
    /// The settings of a text or picture block edit its pose at its end.
    fx_end: bool,
    /// The group whose approach path the Motion page shapes.
    m_group: Option<usize>,
    /// A group's path and keyframes, copied to give other notes.
    m_copied: Option<crate::editor::motion::Motion>,
    /// The last press in the preview while shaping a path, for the double click that adds a
    /// point.
    m_click: Option<(Instant, (f32, f32))>,
    /// The group button last pressed on the Motion page, and when: pressed again soon, its name
    /// is typed.
    m_pick_at: Option<(Instant, usize)>,
    /// The Motion page's tab: 0 the path, 1 before the hit.
    m_tab: u8,
    /// The property the before-the-hit graph shows (in `motion::GRAPH_PROPS`).
    m_prop: usize,
    /// Where that graph was drawn last.
    m_graph: [f32; 4],
    /// The key picked on the before-the-hit graph (in the track it shows).
    m_key: Option<usize>,
    /// How far the Motion page is scrolled, the most it can be, and the tab it is for.
    m_scroll: f32,
    m_page_most: f32,
    m_scroll_tab: u8,
    /// The first moving group the one-line row of groups shows, the group it was last kept in
    /// sight for, and where the row was drawn (for the wheel).
    m_first: usize,
    m_first_for: Option<usize>,
    m_strip: [f32; 4],
    /// How many groups that row shows, the most an arrow pages by.
    m_strip_shown: usize,
    /// Keys copied with Ctrl+C on the key graph, for Ctrl+V.
    k_copied: Option<Vec<crate::tko::track::Key>>,
    /// The time stamp put on the clipboard when notes were last copied or cut: while the
    /// clipboard still holds it, Ctrl+V pastes those notes instead of jumping to the time.
    copied_stamp: Option<String>,
    /// Effects being recorded live (keys 1..9): the shelf effect and where it started.
    fx_live: Vec<(usize, f64)>,
    k_ease: crate::tko::track::Ease,
    /// The graph's value range while a key is being dragged, so it doesn't rescale under the pointer.
    k_frozen: Option<(f64, f64)>,
    /// Nodes page: the selected node, the canvas's pan and zoom, the palette's category.
    n_sel: Option<u32>,
    n_pan: (f32, f32),
    n_zoom: f32,
    n_cat: usize,
    /// A dropdown over the node canvas (targets, recipes), and which group it lists.
    n_pick: Option<nodes::Pick>,
    n_pick_group: usize,
    /// A number being typed into parameter `.0` of the selected node.
    n_typing: Option<(usize, String)>,
    /// Which group of playfield properties the Keyframes page lists.
    k_tab: usize,
    /// Nodes page: the clip preset last given.
    n_clip: usize,
    /// The menu bar's open menu.
    menu: Option<usize>,
    /// A question that has to be answered before anything else.
    modal: Option<Modal>,
    /// The upload window's state.
    pub(crate) upload: upload::UploadUi,
    /// The manual's chapter and scroll.
    manual: manual::ManualUi,
    /// The game's token, when logged in to taiko.rs (set by the screen).
    pub account: Option<String>,
    /// Set when the editor should close (the screen asks `take_exit`).
    exit: bool,
    /// The shortcut sheet is open.
    sheet: bool,
    /// The F6 timing window is open: which lines it lists (0 all, 1 red, 2 green), how far down it
    /// is scrolled, the selection it last scrolled to and its scroll bar's track.
    tw: bool,
    tw_filter: u8,
    tw_scroll: usize,
    tw_seen: Option<u64>,
    tw_bar: [f32; 4],
    /// The step of the tour being shown.
    tour: Option<usize>,
    /// The tour was finished or skipped for good (the screen saves that once).
    tour_ended: bool,
    /// What the pointer is over, for tooltips: (area, text), rebuilt every frame.
    tips: Vec<([f32; 4], String)>,
    /// When the pointer last moved.
    moved_at: Instant,
    /// Buttons before this index sit under the overlay on top and don't take clicks.
    modal_from: usize,
    /// A roll or swell whose start was clicked and whose end is still to be.
    roll_start: Option<f64>,
    /// The last click on a note, for double clicks.
    last_click: Option<(Instant, u64)>,
    /// The last click on empty graph, for the double click that adds a line.
    g_click: Option<(Instant, (f32, f32))>,
    /// Where the press that started dragging graph dots was, to tell a click from a drag.
    g_down: (f32, f32),
    revert_armed: bool,
    /// The last status message drawn and when it appeared (it gives way to the hint after a while).
    status_seen: String,
    status_at: Instant,
    /// Where the open sheet or list sits, so a click outside it can close it.
    overlay_rect: [f32; 4],
    /// Timing > Snap notes to the grid: its options, and what they would do (worked out for a
    /// chart revision, options and selection).
    rs_opts: crate::editor::resnap::SnapOpts,
    #[allow(clippy::type_complexity)]
    rs_plan: Option<(
        (
            u64,
            crate::editor::resnap::SnapOpts,
            std::collections::BTreeSet<u64>,
        ),
        crate::editor::resnap::SnapPlan,
    )>,
    /// Timing lines selected besides `sel_line` (see `selected_lines`).
    pub(crate) sel_extra: std::collections::BTreeSet<u64>,
    /// What the selected lines were (id, time, velocity) when a drag of them began.
    line_origin: Vec<(u64, f64, f64)>,
    /// The graph's range, held still while its dots are dragged.
    g_frozen: Option<(f64, f64)>,
    /// The modifier keys as of the last pointer event, for the scrolling that carries on without
    /// one.
    held: Keys,
    /// The SV tool of the Timing panel and the velocity graph.
    svt: curves::SvtUi,
    /// The last `update`, for how long the view scrolls at an edge.
    last_tick: Option<Instant>,
    /// Where a wheel seek is gliding the playhead to, and the view with it (as in osu!, the
    /// wheel doesn't jump). Anything else done first lands it there (`land_seek`).
    seek_to: Option<f64>,
    view_to: Option<f64>,
    glide_tick: Option<Instant>,
    /// Where the last wheel notch sent the playhead while playing, and when: the next notch
    /// goes on from there, not from where playback has got to since (`wheel_base`).
    wheel_chain: Option<(f64, Instant)>,
}

fn fmt_time(ms: f64) -> String {
    let neg = ms < 0.0;
    let ms = ms.abs().round() as u64;
    format!(
        "{}{}:{:02}.{:03}",
        if neg { "-" } else { "" },
        ms / 60_000,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// A map time as osu! writes it for modding (`01:23:456 - `), to paste where mappers talk.
fn time_stamp(ms: f64) -> String {
    format!("{} - ", crate::editor::collab::session::stamp(ms))
}

/// A time typed or pasted to jump to (ms): osu!'s `01:23:456` (as copied for modding, notes
/// and all after it), `1:23.456` or `1:23` as shown by Play, or plain milliseconds (`83456`).
fn parse_time(text: &str) -> Option<f64> {
    if let Some(t) = crate::editor::collab::session::first_stamp(text) {
        return Some(t);
    }
    let t = text.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest.trim()),
        None => (false, t),
    };
    let ms = match t.split_once(':') {
        Some((min, sec)) => {
            let min: u64 = min.trim().parse().ok()?;
            let sec: f64 = sec.trim().parse().ok()?;
            if !(0.0..60.0).contains(&sec) {
                return None;
            }
            min as f64 * 60_000.0 + sec * 1000.0
        }
        None => t.parse::<f64>().ok().filter(|v| v.is_finite())?,
    };
    Some(if neg { -ms } else { ms }.round())
}

fn inside(r: [f32; 4], x: f32, y: f32) -> bool {
    x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]
}

/// The tips `parts` as lines that fit in `max_w` at `size`: as many tips to a line as fit, three
/// spaces apart, so a narrow preview breaks them between tips instead of cutting them short.
fn hint_lines(size: f32, max_w: f32, parts: &[&str]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for part in parts {
        match lines.last_mut() {
            Some(line) if Canvas::text_width(size, &format!("{line}   {part}")) <= max_w => {
                line.push_str("   ");
                line.push_str(part);
            }
            _ => lines.push(Canvas::fit(size, max_w, part)),
        }
    }
    lines
}

/// Tips along the bottom of the preview `r`, broken into lines that fit (see `hint_lines`).
fn draw_preview_hint(c: &mut Canvas, r: [f32; 4], parts: &[&str]) {
    const SIZE: f32 = 5.5;
    let [fx, fy, fw, fh] = r;
    let lines = hint_lines(SIZE, fw - 8.0, parts);
    let step = Canvas::text_height(SIZE) + 2.0;
    let mut y = fy + fh - 9.0 - step * lines.len().saturating_sub(1) as f32;
    for line in &lines {
        c.text(fx + 4.0, y, SIZE, rgba(0xffffff, 0.8), line);
        y += step;
    }
}

impl View {
    pub fn open(path: std::path::PathBuf, entry: usize) -> Result<View, String> {
        let ed = Editor::open(path)?;
        let mut v = View {
            ed,
            collab: None,
            link: None,
            relink: None,
            sessions: false,
            session_wanted: None,
            picking_mode: false,
            chat_seen: 0,
            chat_popup: None,
            chat_ping: false,
            saves: 0,
            refused: None,
            asked_host_at: None,
            left_session: None,
            session_pick: taiko_proto::mapping::Mode::Collab,
            session_win: [0.0; 4],
            panel_tips_from: 0,
            panel_scroll: 0.0,
            give_pick: None,
            armed: None,
            entry,
            track: None,
            track_rx: None,
            wave: None,
            wave_rx: None,
            wave_on: true,
            metronome: false,
            met_until: None,
            left_pan: false,
            audio_rate: 48000.0,
            rate: 100,
            want_rate: None,
            play_when_loaded: false,
            show: None,
            renamed: None,
            export_rx: None,
            bg_ask: None,
            bg_pick: None,
            game: None,
            game_err: None,
            stale: Some(Instant::now()),
            stale_remote: false,
            shown: f64::NAN,
            playing: None,
            last_played: 0.0,
            reseek: false,
            sought: Instant::now(),
            view_start: 0.0,
            ms_per_px: 4.0,
            drag: Drag::None,
            buttons: Vec::new(),
            layout: Layout::new(853.0, Mode::Compose, false),
            status: String::new(),
            sel_line: None,
            typing: None,
            typing_fresh: false,
            text_edit: None,
            setup_stars: None,
            want_test: None,
            want_new_diff: None,
            want_open: None,
            mouse: (0.0, 0.0),
            width: 853.0,
            mode: Mode::Compose,
            g_page: 0,
            g_tool: GimmickTool::BarlineNote,
            g_pending: false,
            k_field: true,
            k_group: 0,
            k_prop: 0,
            k_sel: None,
            k_many: Vec::new(),
            k_base: Vec::new(),
            k_base_picked: Vec::new(),
            k_click: None,
            fx_sel: None,
            fx_armed: None,
            fx_tab: crate::editor::clips::Shelf::Move,
            fx_many: Vec::new(),
            fx_top: 0,
            fx_scroll: 0.0,
            fx_scroll_for: None,
            fx_page_most: 0.0,
            fx_drop: None,
            snap_pop: None,
            snap_anchor: [0.0; 4],
            snap_presets: Vec::new(),
            snap_active: None,
            snap_dirty: false,
            fx_orig: Vec::new(),
            fx_click: None,
            fx_end: false,
            m_group: None,
            m_copied: None,
            m_click: None,
            m_pick_at: None,
            m_tab: 0,
            m_prop: 0,
            m_graph: [0.0; 4],
            m_key: None,
            m_scroll: 0.0,
            m_page_most: 0.0,
            m_scroll_tab: 0,
            m_first: 0,
            m_first_for: None,
            m_strip: [0.0; 4],
            m_strip_shown: 0,
            k_copied: None,
            copied_stamp: None,
            fx_live: Vec::new(),
            k_ease: crate::tko::track::Ease::Linear,
            k_frozen: None,
            n_sel: None,
            n_pan: (0.0, 0.0),
            n_zoom: 1.0,
            n_cat: 0,
            n_pick: None,
            n_pick_group: 0,
            n_typing: None,
            k_tab: 0,
            n_clip: 0,
            menu: None,
            modal: None,
            upload: upload::UploadUi::default(),
            manual: manual::ManualUi::default(),
            account: None,
            exit: false,
            sheet: false,
            tw: false,
            tw_filter: 0,
            tw_scroll: 0,
            tw_seen: None,
            tw_bar: [0.0; 4],
            tour: None,
            tour_ended: false,
            tips: Vec::new(),
            moved_at: Instant::now(),
            modal_from: 0,
            roll_start: None,
            last_click: None,
            g_click: None,
            g_down: (0.0, 0.0),
            revert_armed: false,
            status_seen: String::new(),
            status_at: Instant::now(),
            overlay_rect: [0.0; 4],
            rs_opts: Default::default(),
            rs_plan: None,
            sel_extra: Default::default(),
            line_origin: Vec::new(),
            g_frozen: None,
            held: Keys::default(),
            svt: curves::SvtUi::new(),
            last_tick: None,
            seek_to: None,
            view_to: None,
            wheel_chain: None,
            glide_tick: None,
        };
        v.follow(true);
        Ok(v)
    }

    pub fn label(&self) -> String {
        let c = &self.ed.chart;
        format!(
            "{} - {} [{}]",
            c.get_key("Metadata", "Artist").unwrap_or_default(),
            c.get_key("Metadata", "Title").unwrap_or_default(),
            c.get_key("Metadata", "Version").unwrap_or_default()
        )
    }

    pub fn set_track_loader(&mut self, rx: Receiver<TrackResult>, audio_rate: f64) {
        self.track_rx = Some(rx);
        self.audio_rate = audio_rate;
    }

    /// The map file to show in its folder, once asked for.
    pub fn take_folder_request(&mut self) -> Option<std::path::PathBuf> {
        self.show.take()
    }

    /// The map's file a save renamed (from, to), once.
    pub fn take_renamed(&mut self) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        self.renamed.take()
    }

    /// A test play asked for (F5): where to start (None: the start).
    pub fn take_test_play(&mut self) -> Option<Option<f64>> {
        self.want_test.take()
    }

    /// A new difficulty asked for from the File menu: with this one's notes (true) or empty
    /// (false). The chart was saved first, so the file holds what is on screen.
    pub fn take_new_difficulty(&mut self) -> Option<bool> {
        self.want_new_diff.take()
    }

    /// Another difficulty of the set to open instead of this one, and what to tell there.
    pub fn take_open(&mut self) -> Option<(std::path::PathBuf, Option<String>)> {
        self.want_open.take()
    }

    /// The session the editor was left in, once (see `left_session`).
    pub fn take_left_session(&mut self) -> Option<collab::LeftSession> {
        self.left_session.take()
    }

    /// A chat line came out of sight since the last call: the chime is due.
    pub fn take_chat_ping(&mut self) -> bool {
        std::mem::take(&mut self.chat_ping)
    }

    /// The saves asked for since the last call (`ura::Event::MapSave`).
    pub fn take_saves(&mut self) -> u32 {
        std::mem::take(&mut self.saves)
    }

    pub fn take_rate_request(&mut self) -> Option<f64> {
        self.want_rate.take()
    }

    fn speed(&self) -> f64 {
        self.rate as f64 / 100.0
    }

    // ---- time ----

    pub fn set_time(&mut self, t: f64) {
        self.seek_to = None;
        self.view_to = None;
        self.ed.time = t.max(0.0).round();
        if self.playing.is_some() {
            // Playing on from there: the clock at once, the music in `update`.
            self.playing = Some((Instant::now(), self.ed.time));
            self.last_played = self.ed.time;
            self.reseek = true;
        }
        self.follow(false);
    }

    /// Starts the music again where the playhead was moved to while playing: at once, or during
    /// a drag at most every so often, so that it doesn't stutter.
    fn follow_seek(&mut self, audio: Option<&Engine>) {
        if !self.reseek || self.playing.is_none() {
            return;
        }
        let dragging = !matches!(self.drag, Drag::None);
        if dragging && self.sought.elapsed().as_millis() < 90 {
            return;
        }
        self.reseek = false;
        self.sought = Instant::now();
        if let (Some(track), Some(a)) = (self.track.clone(), audio) {
            self.play_music(a, track);
        }
    }

    /// The red lines as the metronome follows them.
    fn click_sections(&self) -> Vec<tempo::Section> {
        self.ed
            .chart
            .timing
            .iter()
            .filter(|p| p.is_red() && p.beat_length > 0.0 && p.beat_length.is_finite())
            .map(|p| tempo::Section {
                time: p.time,
                beat: p.beat_length,
                per_bar: p.meter.max(1) as u32,
            })
            .collect()
    }

    /// Starts the music at the playhead. With the metronome on, a stretch of it is cut out with
    /// a click on every beat of the red lines mixed in (it is baked again before it runs out, and
    /// when the timing or the playhead changes).
    fn play_music(&mut self, a: &Engine, track: Arc<Track>) {
        let speed = self.speed().max(0.01);
        let start_ms = (self.ed.time + OSU_TIMING_MS) / speed;
        self.met_until = None;
        if !self.metronome || track.samples.is_empty() {
            a.play(track, start_ms);
            return;
        }
        let rate = self.audio_rate;
        let frames = track.frames();
        let f0 = ((start_ms / 1000.0 * rate).round().max(0.0) as usize).min(frames);
        let f1 = (f0 + (METRONOME_BAKE_MS / 1000.0 * rate) as usize).min(frames);
        let mut samples = track.samples[2 * f0..2 * f1].to_vec();
        tempo::mix_section_clicks(
            &mut samples,
            rate,
            f0 as i64,
            &self.click_sections(),
            OSU_TIMING_MS,
            speed,
            tempo::MUSIC_UNDER_CLICKS,
        );
        if f1 < frames {
            self.met_until = Some(f1 as f64 / rate * 1000.0 * speed - OSU_TIMING_MS);
        }
        a.play_part(
            Arc::new(Track {
                samples,
                rate: track.rate,
                stream: None,
            }),
            f0 as i64,
            start_ms,
        );
    }

    fn timeline_w(&self) -> f32 {
        self.layout.timeline[2]
    }

    /// Keeps the playhead on screen: while playing it sits a third in, off screen it is brought
    /// back to there.
    fn follow(&mut self, force: bool) {
        // Scrubbing picks the time under the pointer: a view that moved under it would pick a
        // further time on the next move, and the next, and run away.
        if !force && matches!(self.drag, Drag::Scrub) {
            return;
        }
        let w = self.timeline_w() as f64 * self.ms_per_px;
        let t = self.ed.time;
        if force || self.playing.is_some() || t < self.view_start || t > self.view_start + w * 0.96
        {
            self.view_start = t - w * 0.3;
        }
    }

    /// A wheel seek to `t`: the playhead (and the view, if `t` is off it) glide there. Playing
    /// or in a drag it jumps, as before: the music and what is being dragged go by the playhead.
    fn seek_smoothly(&mut self, t: f64) {
        let t = t.max(0.0).round();
        if self.playing.is_some() || !matches!(self.drag, Drag::None) {
            self.set_time(t);
            return;
        }
        let w = self.timeline_w() as f64 * self.ms_per_px;
        let view = self.view_to.unwrap_or(self.view_start);
        if t < view || t > view + w * 0.96 {
            self.view_to = Some(t - w * 0.3);
        }
        self.seek_to = Some(t);
    }

    /// Lands a glide where it was going, at once.
    pub fn land_seek(&mut self) {
        if let Some(t) = self.seek_to.take() {
            self.ed.time = t;
        }
        if let Some(v) = self.view_to.take() {
            self.view_start = v;
        }
        self.glide_tick = None;
    }

    /// One frame of a wheel seek: most of the way in about a tenth of a second.
    fn glide(&mut self, now: Instant) {
        if self.seek_to.is_none() && self.view_to.is_none() {
            self.glide_tick = None;
            return;
        }
        let dt = self.glide_tick.replace(now).map_or(1.0 / 120.0, |p| {
            now.duration_since(p).as_secs_f64().min(0.05)
        });
        let k = 1.0 - (-dt / 0.03).exp();
        if let Some(to) = self.seek_to {
            let t = self.ed.time + (to - self.ed.time) * k;
            if (to - t).abs() < 0.5 {
                self.ed.time = to;
                self.seek_to = None;
            } else {
                self.ed.time = t;
            }
        }
        if let Some(to) = self.view_to {
            let v = self.view_start + (to - self.view_start) * k;
            if (to - v).abs() < 0.5 * self.ms_per_px {
                self.view_start = to;
                self.view_to = None;
            } else {
                self.view_start = v;
            }
        }
    }

    fn x_of(&self, t: f64) -> f32 {
        self.layout.timeline[0] + ((t - self.view_start) / self.ms_per_px) as f32
    }

    /// Where a note at `t` is drawn: on its grid line, not the floored millisecond the file keeps.
    fn note_x(&self, t: f64) -> f32 {
        self.x_of(timing::shown_time(&self.ed.chart.timing, t))
    }

    fn t_at(&self, x: f32) -> f64 {
        self.view_start + (x - self.layout.timeline[0]) as f64 * self.ms_per_px
    }

    fn view_end(&self) -> f64 {
        self.view_start + self.timeline_w() as f64 * self.ms_per_px
    }

    fn zoom(&mut self, factor: f64, around_x: f32) {
        let t = self.t_at(around_x);
        self.ms_per_px = (self.ms_per_px * factor).clamp(0.25, 80.0);
        self.view_start = t - (around_x - self.layout.timeline[0]) as f64 * self.ms_per_px;
    }

    /// The track's length in map ms, or a little past the last object.
    pub fn end_ms(&self) -> f64 {
        match &self.track {
            Some(t) if t.frames() > 0 => t.frames() as f64 / self.audio_rate * 1000.0 * t.rate,
            _ => {
                let last = self
                    .ed
                    .chart
                    .objects
                    .iter()
                    .map(|o| self.ed.end_of(o))
                    .fold(0.0, f64::max);
                last + 10_000.0
            }
        }
    }

    // ---- loading and playing ----

    pub fn update(&mut self, now: Instant, audio: Option<&Engine>) {
        self.pump_session(now);
        self.glide(now);
        self.edge_scroll(now);
        self.follow_seek(audio);
        self.poll_upload();
        if let Some(Ok(wave)) = self.wave_rx.as_ref().map(|rx| rx.try_recv()) {
            self.wave = Some(Arc::new(wave));
            self.wave_rx = None;
        }
        self.poll_export();
        self.poll_background_pick();
        if let Some(rx) = &self.track_rx
            && let Ok(result) = rx.try_recv()
        {
            self.track_rx = None;
            match result {
                Ok(t) => {
                    let play = std::mem::take(&mut self.play_when_loaded);
                    if !t.samples.is_empty() {
                        let (track, rate) = (t.clone(), self.audio_rate);
                        let (tx, rx) = std::sync::mpsc::channel();
                        std::thread::spawn(move || {
                            let _ =
                                tx.send(super::wave::Wave::build(&track.samples, rate, track.rate));
                        });
                        self.wave_rx = Some(rx);
                    }
                    self.track = Some(t);
                    self.stale = Some(now);
                    if play {
                        self.start(audio);
                    }
                }
                Err(e) => {
                    self.play_when_loaded = false;
                    self.status = tr!("no music: {e}"; e);
                }
            }
        }
        if let Some((started, from)) = self.playing {
            let t = (from + started.elapsed().as_secs_f64() * 1000.0 * self.speed()).round();
            if t >= self.end_ms() {
                self.stop(audio);
            } else {
                if let Some(a) = audio {
                    for (sfx, volume) in self.hits_between(self.last_played, t) {
                        a.sfx_at(sfx, volume);
                    }
                }
                self.last_played = t;
                self.ed.time = t;
                if self.met_until.is_some_and(|until| t > until - 2000.0) {
                    self.reseek = true;
                }
                self.follow(false);
            }
        }
    }

    /// The sounds of the notes the playhead passes going from `from` to `to` (each rings once, as
    /// a hit would), at the volume of the timing line in force there, as the game plays them.
    fn hits_between(&self, from: f64, to: f64) -> Vec<(Sfx, f32)> {
        let objects = &self.ed.chart.objects;
        let first = objects.partition_point(|o| o.time <= from);
        objects[first..]
            .iter()
            .take_while(|o| o.time <= to)
            .filter(|o| !o.fake)
            .take(6)
            .map(|o| {
                let sfx = match (o.taiko(), o.big()) {
                    (Taiko::Kat, false) => Sfx::Kat,
                    (Taiko::Kat, true) => Sfx::BigKat,
                    (_, true) => Sfx::BigDon,
                    _ => Sfx::Don,
                };
                // The game reads the volume the same way: 0..100, no lower than osu!'s 5%.
                let volume = timing::active_at(&self.ed.chart.timing, o.time)
                    .map_or(1.0, |p| (p.volume as f32 / 100.0).clamp(0.05, 1.0));
                (sfx, volume)
            })
            .collect()
    }

    /// The music is being (re)loaded, after a change of speed: the track there now plays at the
    /// old speed, so playing it would start in the wrong place and drift off the map.
    fn track_loading(&self) -> bool {
        self.want_rate.is_some() || self.track_rx.is_some()
    }

    fn start(&mut self, audio: Option<&Engine>) {
        self.reseek = false;
        if self.track_loading() {
            self.play_when_loaded = true;
            self.status = tr!(
                "getting the music ready at {}%: it plays once it's ready",
                self.rate
            );
            return;
        }
        let (Some(track), Some(a)) = (&self.track, audio) else {
            self.status = tr!("the music isn't loaded").into();
            return;
        };
        let track = track.clone();
        self.play_music(a, track);
        self.playing = Some((Instant::now(), self.ed.time));
        self.last_played = self.ed.time;
    }

    fn stop(&mut self, audio: Option<&Engine>) {
        self.play_when_loaded = false;
        if self.playing.take().is_some()
            && let Some(a) = audio
        {
            a.stop();
        }
    }

    fn toggle_play(&mut self, audio: Option<&Engine>) {
        if self.playing.is_some() || self.play_when_loaded {
            self.stop(audio);
        } else {
            self.start(audio);
        }
    }

    // ---- the preview ----

    fn mark_stale(&mut self) {
        self.stale_remote = false;
        self.went_stale();
    }

    /// The chart changed by others in a mapping session: the preview shows it too.
    pub(super) fn mark_stale_remote(&mut self) {
        if self.stale.is_none() {
            self.stale_remote = true;
        }
        self.went_stale();
    }

    fn went_stale(&mut self) {
        // The clicks are baked into the music from the timing as it was: bake them again.
        if self.metronome && self.playing.is_some() {
            self.reseek = true;
        }
        self.stale.get_or_insert_with(Instant::now);
    }

    /// Rebuilds the preview from the chart as it is now (at most every so often during a drag,
    /// since converting a big map takes a moment).
    fn refresh_game(&mut self) {
        let Some(since) = self.stale else {
            return;
        };
        let dragging = !matches!(self.drag, Drag::None);
        if (dragging || self.stale_remote) && since.elapsed().as_millis() < 150 {
            return;
        }
        self.stale = None;
        self.stale_remote = false;
        match self
            .ed
            .chart
            .to_text()
            .and_then(|text| beatmap::from_text(&text))
        {
            Ok(map) => {
                let track = self.track.clone().unwrap_or_else(|| {
                    Arc::new(Track {
                        samples: Vec::new(),
                        rate: 1.0,
                        stream: None,
                    })
                });
                let mut g = Game::new(map, track, None).with_settings(&crate::game::settings());
                g.set_mute_hits(true);
                self.game = Some(Box::new(Play::new(g)));
                self.game_err = None;
                self.shown = f64::NAN;
            }
            Err(e) => {
                self.game = None;
                self.game_err = Some(e);
            }
        }
    }

    fn sync_game(&mut self, autoplay: crate::autoplay::Settings) {
        let t = self.ed.time + OSU_TIMING_MS;
        if self.shown == t {
            return;
        }
        let backwards = self.shown.is_nan() || t < self.shown;
        if let Some(g) = &mut self.game {
            if backwards && !self.shown.is_nan() {
                // Notes already played stay played going forwards only: a seek back starts over.
                let map = g.map().clone();
                let track = g.track().clone();
                **g =
                    Play::new(Game::new(map, track, None).with_settings(&crate::game::settings()));
                g.set_mute_hits(true);
            }
            g.skip_to(t - 50.0);
            g.set_time(t);
            g.set_autoplay_style(autoplay);
            g.autoplay(None);
        }
        self.shown = t;
    }

    // ---- drawing ----

    pub fn draw(&mut self, c: &mut Canvas, scroll_speed: f64, autoplay: crate::autoplay::Settings) {
        self.width = c.width;
        self.layout = Layout::new(c.width, self.mode, self.windowed());
        self.buttons.clear();
        self.tips.clear();
        self.svt.live = false;
        self.modal_from = 0;
        self.refresh_game();
        self.sync_game(autoplay);
        self.keep_to_followed();
        if self.windowed() {
            self.draw_palette(c);
            self.draw_timeline(c);
            self.draw_timing_window(c);
        } else if self.node_mode() {
            self.draw_preview(c, scroll_speed);
            self.draw_gimmicks(c);
            self.draw_node_strip(c);
            self.draw_node_canvas(c);
        } else {
            self.draw_preview(c, scroll_speed);
            self.draw_gizmo(c);
            self.draw_path_gizmo(c);
            match self.mode {
                Mode::Compose => self.draw_compose_panel(c),
                Mode::Timing => self.draw_timing_panel(c),
                Mode::Gimmicks | Mode::Effects => self.draw_gimmicks(c),
            }
            self.draw_palette(c);
            self.draw_timeline(c);
            self.draw_graph(c);
        }
        self.draw_overview(c);
        self.draw_status(c);
        self.draw_modebar(c);
        self.draw_menubar(c);
        self.draw_overlays(c);
    }

    /// Button `b`, looking like what it is for (`look::look_of`).
    fn button(&mut self, c: &mut Canvas, r: [f32; 4], label: &str, b: Btn, on: bool) {
        self.styled(c, r, label, b, on, look::look_of(b));
    }

    /// A row of buttons from `x`, each as wide as its text. Returns where it ended.
    fn row(&mut self, c: &mut Canvas, mut x: f32, y: f32, items: &[(String, Btn, bool)]) -> f32 {
        for (k, (label, b, on)) in items.iter().enumerate() {
            let l = look::look_of(*b);
            let w = look::width(l, label);
            self.styled(c, [x, y, w, 16.0], label, *b, *on, l);
            let next = items.get(k + 1).map_or(Look::Plain, |n| look::look_of(n.1));
            x += w + look::gap(l, next);
        }
        x
    }

    /// Like `row`, but a button that would pass `x + w` starts a new line. Returns the next y.
    fn wrap_row(
        &mut self,
        c: &mut Canvas,
        x0: f32,
        mut y: f32,
        w: f32,
        items: &[(String, Btn, bool)],
    ) -> f32 {
        let mut x = x0;
        for (k, (label, b, on)) in items.iter().enumerate() {
            let l = look::look_of(*b);
            let bw = look::width(l, label);
            if x > x0 && x + bw > x0 + w {
                x = x0;
                y += 19.0;
            }
            self.styled(c, [x, y, bw, 16.0], label, *b, *on, l);
            let next = items.get(k + 1).map_or(Look::Plain, |n| look::look_of(n.1));
            x += bw + look::gap(l, next);
        }
        y + 19.0
    }

    fn draw_preview(&mut self, c: &mut Canvas, _scroll_speed: f64) {
        let [fx, fy, fw, fh] = self.layout.preview;
        c.rect(fx, fy, fw, fh, rgba(0x0c0c12, 0.7));
        if let Some(g) = &mut self.game {
            let start = c.shapes.len();
            let full = c.width;
            c.width = FRAME_VW;
            // Editor preview shows the chart's own SV without the player's scroll_speed setting.
            g.draw_playfield(c, 1.0);
            c.width = full;
            // Clips the playfield made for itself (a glitch's slices) move with its shapes.
            c.transform_since(start, [0.0, 0.0], fw / FRAME_VW, fx, fy);
            c.clip_since(start, fx, fy, fw, fh);
        } else {
            let why = match &self.game_err {
                Some(e) => e.clone(),
                None => tr!("loading...").to_string(),
            };
            c.text_centered(
                fx + fw / 2.0,
                fy + fh / 2.0 - 4.0,
                8.0,
                rgba(0x9a9ab0, 1.0),
                &Canvas::fit(8.0, fw - 16.0, &why),
            );
        }
        c.round_rect(
            [fx, fy],
            [fw, fh],
            2.0,
            rgba(0, 0.0),
            rgba(0x3a3a4e, 1.0),
            1.0,
        );
    }

    /// When the earliest selected note is, if any is selected.
    fn first_selected_time(&self) -> Option<f64> {
        self.selected_objects()
            .iter()
            .map(|o| o.time)
            .min_by(f64::total_cmp)
    }

    fn selected_objects(&self) -> Vec<&HitObject> {
        self.ed
            .chart
            .objects
            .iter()
            .filter(|o| self.ed.selection.contains(&o.id))
            .collect()
    }

    /// Grid lines in view: (time, 0 sub-beat / 1 beat / 2 bar).
    fn grid(&self) -> Vec<(f64, u8)> {
        timing::grid_lines(
            &self.ed.chart.timing,
            self.view_start,
            self.view_end(),
            self.ed.snap,
            self.ms_per_px,
        )
    }

    /// The tools, in a column beside the timeline.
    fn draw_palette(&mut self, c: &mut Canvas) {
        let [x, y, w, h] = self.layout.palette;
        c.round_rect(
            [x, y],
            [w, h],
            3.0,
            rgba(0x15151d, 0.95),
            rgba(0x2c2c3c, 1.0),
            1.0,
        );
        let tools = tools();
        let bh = (h - 4.0) / tools.len() as f32;
        for (i, (key, name, tool)) in tools.iter().enumerate() {
            let r = [x + 2.0, y + 2.0 + i as f32 * bh, w - 4.0, bh - 2.0];
            let on = self.ed.tool == *tool;
            let hover = c.hovered(r[0], r[1], r[2], r[3]);
            c.round_rect(
                [r[0], r[1]],
                [r[2], r[3]],
                3.0,
                rgba(
                    if on {
                        0x4a221b
                    } else if hover {
                        0x34344a
                    } else {
                        0x1d1d28
                    },
                    1.0,
                ),
                rgba(if on { accent() } else { 0x3a3a4e }, 1.0),
                1.0,
            );
            let tall = r[3] >= 26.0;
            c.text_centered(
                r[0] + r[2] / 2.0,
                r[1] + if tall { 4.0 } else { (r[3] - 8.0) / 2.0 },
                8.0,
                rgba(0xffffff, 1.0),
                key,
            );
            if tall {
                c.text_centered(
                    r[0] + r[2] / 2.0,
                    r[1] + r[3] - 10.0,
                    5.0,
                    rgba(0xb0b0c4, 1.0),
                    name,
                );
            }
            self.buttons.push((r, Btn::C(Cmd::Tool(*tool))));
        }
    }

    fn draw_timeline(&mut self, c: &mut Canvas) {
        let [x, y, w, h] = self.layout.timeline;
        c.round_rect(
            [x, y],
            [w, h],
            3.0,
            rgba(0x101016, 0.97),
            rgba(0x2c2c3c, 1.0),
            1.0,
        );
        let start = c.shapes.len();
        let (from, to) = (self.view_start, self.view_end());
        let lane_top = y + RULER + STRIP;
        let cy = self.lane_cy();
        let fcy = self.fake_cy();
        // The music under the notes (song time is chart time plus osu!'s offset).
        if let (Some(wave), true) = (&self.wave, self.wave_on) {
            wave.draw(
                c,
                [x + 1.0, lane_top + 2.0, w - 2.0, y + h - lane_top - 4.0],
                from + OSU_TIMING_MS,
                to + OSU_TIMING_MS,
                0.55,
            );
        }
        // The fakes' row: fakes stack here, by themselves or on a note's millisecond, instead of
        // over the notes.
        if let Some((ft, fb)) = self.fake_row() {
            c.rect(x + 1.0, ft, w - 2.0, fb - ft, rgba(0x1c1428, 0.55));
            c.rect(x + 1.0, ft, w - 2.0, 1.0, rgba(0x8a5cc4, 0.45));
            c.text(x + 4.0, ft + 2.0, 5.0, rgba(0xb48ae0, 0.75), tr!("FAKES"));
        }
        // The ruler.
        c.rect(x + 1.0, y + 1.0, w - 2.0, RULER - 1.0, rgba(0x1a1a26, 1.0));
        // Kiai.
        let pts = &self.ed.chart.timing;
        let first = pts.partition_point(|p| p.time <= from).saturating_sub(1);
        let mut kiai_from: Option<f64> = None;
        let mut spans: Vec<(f64, f64)> = Vec::new();
        for (i, p) in pts.iter().enumerate().skip(first) {
            if p.time > to && kiai_from.is_none() {
                break;
            }
            match (p.kiai(), kiai_from) {
                (true, None) => {
                    kiai_from = Some(p.time.max(if i == first { from } else { p.time }))
                }
                (false, Some(s)) => {
                    spans.push((s, p.time));
                    kiai_from = None;
                }
                _ => {}
            }
            if p.time > to {
                break;
            }
        }
        if let Some(s) = kiai_from {
            spans.push((s, to));
        }
        for (s, e) in spans {
            let (sx, ex) = (self.x_of(s).max(x), self.x_of(e).min(x + w));
            if ex > sx {
                c.rect(
                    sx,
                    y + RULER,
                    ex - sx,
                    h - RULER - 1.0,
                    rgba(0xFFAA00, 0.09),
                );
            }
        }
        // Grid: bars and beats reach into the ruler.
        for (t, kind) in self.grid() {
            let gx = self.x_of(t);
            let (alpha, top) = match kind {
                2 => (0.6, y + RULER - 8.0),
                1 => (0.32, y + RULER - 4.0),
                _ => (0.13, lane_top),
            };
            // Centred on its time, as the notes are: from `gx` it sat half a pixel right of them.
            c.rect(gx - 0.5, top, 1.0, y + h - top - 1.0, rgba(0xffffff, alpha));
        }
        // Ruler labels.
        let label_every = {
            let mut e = 1000.0;
            while e / self.ms_per_px < 90.0 {
                e *= 2.0;
            }
            e
        };
        let mut lt = (from / label_every).ceil() * label_every;
        while lt < to {
            let lx = self.x_of(lt);
            c.rect(lx, y + 1.0, 1.0, 5.0, rgba(0xffffff, 0.5));
            c.text(lx + 3.0, y + 3.0, 5.5, rgba(0x9a9ab0, 1.0), &fmt_time(lt));
            lt += label_every;
        }
        // Timing lines, in a strip of their own under the ruler.
        self.draw_strip(c);
        // Bookmarks.
        for b in &self.ed.bookmarks {
            if *b < from || *b > to {
                continue;
            }
            let bx = self.x_of(*b);
            c.rect(
                bx - 0.5,
                lane_top,
                1.0,
                y + h - lane_top - 1.0,
                rgba(0x4f9dff, 0.5),
            );
            c.rect(bx - 0.5, y + 1.0, 6.0, 5.0, rgba(0x4f9dff, 1.0));
        }
        // The preview point: a green line and a P flag on the ruler.
        if let Some(p) = self.ed.preview_time().filter(|p| *p >= from && *p <= to) {
            let px = self.x_of(p);
            c.rect(
                px - 0.5,
                lane_top,
                1.0,
                y + h - lane_top - 1.0,
                rgba(PREVIEW_COL, 0.6),
            );
            c.rect(px - 0.5, y + 1.0, 8.0, 7.0, rgba(PREVIEW_COL, 1.0));
            c.text(px + 1.5, y + 2.0, 5.5, rgba(0x0b1a10, 1.0), "P");
        }
        // Effect marks (.tko).
        let marks: Vec<f64> = self
            .ed
            .gimmick()
            .map_or_else(Vec::new, |g| g.marks.iter().map(|m| m.time).collect());
        for (i, m) in marks.iter().enumerate() {
            if *m < from || *m > to {
                continue;
            }
            let mx = self.x_of(*m);
            c.rect(
                mx - 0.5,
                lane_top,
                1.0,
                y + h - lane_top - 1.0,
                rgba(MARK_COL, 0.6),
            );
            c.rect(mx - 0.5, y + 1.0, 14.0, 7.0, rgba(MARK_COL, 1.0));
            c.text(
                mx + 2.0,
                y + 1.5,
                5.5,
                rgba(0xffffff, 1.0),
                &format!("{}", i + 1),
            );
        }
        // Notes.
        let objs = &self.ed.chart.objects;
        let first = objs.partition_point(|o| o.time < from - 60_000.0);
        let hovered = if inside(self.layout.timeline, self.mouse.0, self.mouse.1)
            && self.mouse.1 > lane_top - 16.0
            && matches!(self.drag, Drag::None)
        {
            self.object_at_point(self.mouse.0, self.mouse.1)
        } else {
            None
        };
        // While a box is being dragged, what it covers shows as selected already.
        let boxed = match self.drag {
            Drag::Box {
                from,
                to,
                moved: true,
                add,
                y0,
                ..
            } => {
                let (real, fake) = self.box_kinds(y0, self.mouse.1);
                Some((from.min(to), from.max(to), add, real, fake))
            }
            _ => None,
        };
        let tail_hot = match self.drag {
            Drag::Resize { id } => Some(id),
            Drag::None if self.mode != Mode::Effects && self.playing.is_none() => {
                self.tail_at(self.mouse.0, self.mouse.1)
            }
            _ => None,
        };
        let gimmick = self.ed.gimmick();
        // How many fakes share each millisecond in sight, for the count over a stack.
        let mut stacks: std::collections::HashMap<i64, Vec<u64>> = std::collections::HashMap::new();
        for o in objs[first..]
            .iter()
            .take_while(|o| o.time <= to + 40.0 * self.ms_per_px)
            .filter(|o| o.fake)
        {
            stacks.entry(o.time as i64).or_default().push(o.id);
        }
        let mut counted: std::collections::HashSet<i64> = std::collections::HashSet::new();
        for o in &objs[first..] {
            if o.time > to + 40.0 * self.ms_per_px {
                break;
            }
            let end = self.ed.end_of(o);
            if end < from - 20.0 * self.ms_per_px {
                continue;
            }
            let (ox, ex) = (self.note_x(o.time), self.note_x(end));
            let selected = match boxed {
                Some((a, b, add, real, fake)) => {
                    (o.time >= a && o.time <= b && if o.fake { fake } else { real })
                        || (add && self.ed.selection.contains(&o.id))
                }
                None => self.ed.selection.contains(&o.id),
            };
            let cy = if o.fake { fcy } else { cy };
            let r = self.radius_of(o);
            let outline = if selected {
                rgba(0xffffff, 1.0)
            } else if hovered == Some(o.id) {
                rgba(0xffe9a8, 1.0)
            } else {
                rgba(0x000000, 0.8)
            };
            let lw = if selected || hovered == Some(o.id) {
                2.0
            } else {
                1.0
            };
            match o.taiko() {
                Taiko::Roll | Taiko::Swell if ex > ox => {
                    let col = if o.taiko() == Taiko::Roll {
                        ROLL
                    } else {
                        SWELL
                    };
                    c.capsule([ox, ex], cy, r * 0.8, rgba(col, 0.9), outline, lw);
                    c.circle(ox, cy, r, rgba(col, 1.0), outline, lw);
                    // The handle that stretches it: faint on every long note, bright when
                    // selected or when the pointer is on it (or dragging it).
                    let grabbed = tail_hot == Some(o.id);
                    let (w, a) = if grabbed {
                        (5.0, 1.0)
                    } else if selected {
                        (3.0, 0.9)
                    } else {
                        (2.0, 0.35)
                    };
                    let col = if grabbed { 0xffe9a8 } else { 0xffffff };
                    c.rect(ex - w / 2.0, cy - r * 0.8, w, r * 1.6, rgba(col, a));
                }
                _ if o.fake => {
                    // A fake: hollow, in its colour, with an F in it; a stack shows its count.
                    let col = if o.taiko() == Taiko::Kat { KAT } else { DON };
                    c.circle(ox, cy, r, rgba(col, 0.25), outline, lw);
                    c.ring(ox, cy, r - 1.5, rgba(col, 1.0), 1.5);
                    c.text_centered(ox, cy - 2.5, 5.0, rgba(0xffffff, 0.9), "F");
                    // Which one of the stack is picked (2/3), else how many it has (x3).
                    let key = o.time as i64;
                    if let Some(list) = stacks.get(&key)
                        && list.len() > 1
                        && counted.insert(key)
                    {
                        let picked = list.iter().position(|id| self.ed.selection.contains(id));
                        let label = match picked {
                            Some(i) => format!("{}/{}", i + 1, list.len()),
                            None => format!("x{}", list.len()),
                        };
                        c.text(ox + r + 1.0, cy - r - 1.0, 5.0, rgba(0xe0c8ff, 1.0), &label);
                    }
                }
                _ => {
                    let col = if o.taiko() == Taiko::Kat { KAT } else { DON };
                    c.circle(ox, cy, r, rgba(col, 1.0), outline, lw);
                }
            }
            // Drawn over every effect: a white dot over it.
            if gimmick.is_some_and(|g| g.is_above(o.time)) {
                c.circle(
                    ox,
                    cy - r - 4.0,
                    2.2,
                    rgba(0xffffff, 1.0),
                    rgba(0x000000, 0.8),
                    1.0,
                );
            }
        }
        // The ghost of what a click would place.
        let (mx, my) = self.mouse;
        let in_lane = inside(self.layout.timeline, mx, my) && my > y + RULER + STRIP;
        let fake_ghost = self.in_fake_row(my);
        if in_lane
            && self.playing.is_none()
            && tail_hot.is_none()
            && matches!(self.drag, Drag::None | Drag::Place { .. })
        {
            let at = self.ed.snapped(self.t_at(mx));
            let gx = self.note_x(at);
            match self.ed.tool {
                Tool::Note => {
                    let r = if self.ed.big { BIG_R } else { NOTE_R };
                    let (cy, r) = if fake_ghost {
                        (fcy, r * FAKE_SCALE)
                    } else {
                        (cy, r)
                    };
                    c.rect(
                        gx - 0.5,
                        lane_top,
                        1.0,
                        y + h - lane_top - 1.0,
                        rgba(0xffffff, 0.22),
                    );
                    c.circle(
                        gx,
                        cy,
                        r,
                        rgba(if self.ed.kat { KAT } else { DON }, 0.4),
                        rgba(0xffffff, 0.6),
                        1.0,
                    );
                    if fake_ghost {
                        c.text_centered(gx, cy - 2.5, 5.0, rgba(0xffffff, 0.8), "F");
                    }
                    c.text(
                        gx + r + 3.0,
                        cy - r - 8.0,
                        5.5,
                        rgba(0xffffff, 0.8),
                        &fmt_time(at),
                    );
                }
                Tool::Roll | Tool::Swell if !fake_ghost => {
                    c.rect(
                        gx - 0.5,
                        lane_top,
                        1.0,
                        y + h - lane_top - 1.0,
                        rgba(0xffffff, 0.4),
                    );
                    c.text(
                        gx + 4.0,
                        cy - NOTE_R - 8.0,
                        5.5,
                        rgba(0xffffff, 0.8),
                        &fmt_time(at),
                    );
                }
                Tool::Roll | Tool::Swell | Tool::Select => {}
            }
        }
        if let Drag::Box {
            from,
            to,
            moved: true,
            y0,
            ..
        } = self.drag
        {
            let (xa, xb) = (self.x_of(from), self.x_of(to));
            let (a, b) = (xa.min(xb).max(x), xa.max(xb).min(x + w));
            // The rows it covers: the notes', the fakes' or both.
            let (real, fake) = self.box_kinds(y0, self.mouse.1);
            let split = self.fake_row().map_or(y + h - 1.0, |r| r.0);
            let top = if real { lane_top } else { split };
            let bottom = if fake { y + h - 1.0 } else { split };
            c.rect(a, top, b - a, bottom - top, rgba(accent(), 0.18));
            c.round_rect(
                [a, top],
                [b - a, bottom - top],
                0.0,
                rgba(0, 0.0),
                rgba(accent(), 0.8),
                1.0,
            );
        }
        if let Some((start, swell)) = self.placing() {
            let to = self.ed.snapped(self.t_at(self.mouse.0)).max(start);
            let (a, b) = (self.x_of(start), self.x_of(to));
            let col = if swell { SWELL } else { ROLL };
            c.capsule([a, b], cy, 9.0, rgba(col, 0.55), rgba(0xffffff, 0.9), 1.0);
            c.circle(a, cy, NOTE_R, rgba(col, 0.9), rgba(0xffffff, 0.9), 1.0);
            let beats = (to - start) / timing::beat_length_at(&self.ed.chart.timing, start);
            c.text(
                b + 6.0,
                cy - NOTE_R - 8.0,
                5.5,
                rgba(0xffffff, 0.9),
                &tr!("{} ({beats:.2} beats)", fmt_time(to); beats),
            );
        }
        // The group the Motion page shapes, under its notes.
        self.draw_group_on_timeline(c, x, y + h);
        // The others in a mapping session.
        self.draw_collab_timeline(c, [x, y, w, h], cy);
        // The playhead.
        let px = self.x_of(self.ed.time);
        c.rect(px - 0.75, y + 1.0, 1.5, h - 2.0, rgba(0xffffff, 1.0));
        // Why we can't place notes here, in plain sight over the lane (and the playhead).
        self.draw_rights_card(c, [x, y, w, h]);
        c.clip_since(start, x, y, w, h);
        self.tips.push((
            [x, y, w, RULER],
            tr!(
                "The ruler\nClick or drag to move the playhead; drag past an edge to scroll on. Alt+wheel zooms, the middle button pans."
            )
            .to_string(),
        ));
    }

    /// A drumroll or denden being drawn out: where it starts, and whether it's a denden.
    fn placing(&self) -> Option<(f64, bool)> {
        match self.drag {
            Drag::Place { start, swell, .. } => Some((start, swell)),
            _ => self.roll_start.map(|s| (s, self.ed.tool == Tool::Swell)),
        }
    }

    /// The SV graph's vertical range: log scale, wide enough for what's in view.
    fn graph_range(&self) -> (f64, f64) {
        if let Some(r) = self.g_frozen {
            return r;
        }
        let pts = &self.ed.chart.timing;
        let first = pts
            .partition_point(|p| p.time < self.view_start)
            .saturating_sub(1);
        let (mut lo, mut hi) = (0.5f64, 2.0f64);
        for p in pts[first..]
            .iter()
            .take_while(|p| p.time <= self.view_end())
        {
            let v = p.sv();
            if v.is_finite() && v > 0.0 {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        (lo / 1.15, hi * 1.15)
    }

    /// The part of the graph values are drawn in: the top strip holds its buttons and hint.
    pub(super) fn plot(&self) -> (f32, f32) {
        let [_, y, _, h] = self.layout.graph;
        (y + h - 4.0, h - 22.0)
    }

    fn sv_y(&self, sv: f64, range: (f64, f64)) -> f32 {
        let (bottom, span) = self.plot();
        let f = (sv.max(1e-3).ln() - range.0.ln()) / (range.1.ln() - range.0.ln());
        bottom - (f.clamp(0.0, 1.0) as f32) * span
    }

    fn y_sv(&self, py: f32, range: (f64, f64)) -> f64 {
        let (bottom, span) = self.plot();
        let f = ((bottom - py) / span).clamp(0.0, 1.0) as f64;
        (range.0.ln() + f * (range.1.ln() - range.0.ln())).exp()
    }

    fn draw_graph(&mut self, c: &mut Canvas) {
        if self.keyframe_mode() {
            return self.draw_key_graph(c);
        }
        if self.clip_mode() {
            return self.draw_clip_rows(c);
        }
        let [x, y, w, h] = self.layout.graph;
        c.round_rect(
            [x, y],
            [w, h],
            3.0,
            rgba(0x101016, 0.95),
            rgba(0x2a2a38, 1.0),
            1.0,
        );
        let start = c.shapes.len();
        let range = self.graph_range();
        let volume = self.svt.volume_view;
        let line_col = if volume {
            curves::VOLUME_COL
        } else {
            GREEN_LINE
        };
        // 1.0x and the round multiples, or the quarters of the volume.
        let marks: &[f64] = if volume {
            &[25.0, 50.0, 75.0]
        } else {
            &[0.5, 1.0, 2.0, 4.0]
        };
        for &v in marks {
            if volume || (v > range.0 && v < range.1) {
                let ly = self.val_y(v, range);
                c.rect(
                    x + 1.0,
                    ly,
                    w - 2.0,
                    1.0,
                    rgba(0xffffff, if v == 1.0 { 0.22 } else { 0.08 }),
                );
                let label = if volume {
                    format!("{v}")
                } else {
                    format!("x{v}")
                };
                c.text(x + 3.0, ly - 8.0, 6.0, rgba(0x6a6a80, 1.0), &label);
            }
        }
        // The value as the game reads it: a step at each line.
        let (from, to) = (self.view_start, self.view_end());
        let pts = &self.ed.chart.timing;
        let first = pts.partition_point(|p| p.time <= from).saturating_sub(1);
        let mut prev_x = x;
        let mut prev_sv = self.val_at(from);
        for p in pts[first..].iter().filter(|p| p.time > from) {
            if p.time > to {
                break;
            }
            let px = self.x_of(p.time);
            let (ya, yb) = (
                self.val_y(prev_sv, range),
                self.val_y(self.graph_val(p), range),
            );
            c.rect(
                prev_x,
                ya - 0.5,
                (px - prev_x).max(1.0),
                1.5,
                rgba(line_col, 0.9),
            );
            c.rect(
                px - 0.5,
                ya.min(yb),
                1.5,
                (ya - yb).abs().max(1.0),
                rgba(line_col, 0.5),
            );
            prev_x = px;
            prev_sv = self.graph_val(p);
        }
        let ya = self.val_y(prev_sv, range);
        c.rect(
            prev_x,
            ya - 0.5,
            (x + w - prev_x).max(1.0),
            1.5,
            rgba(line_col, 0.9),
        );
        // The lines themselves.
        let picked: std::collections::HashSet<u64> = self.selected_lines().into_iter().collect();
        for p in pts[first..].iter().take_while(|p| p.time <= to) {
            if p.time < from {
                continue;
            }
            let px = self.x_of(p.time);
            if p.is_red() {
                c.rect(px - 0.5, y + 1.0, 1.0, h - 2.0, rgba(RED_LINE, 0.55));
            }
            if !p.is_red() || volume {
                let on = picked.contains(&p.id);
                let base = if p.is_red() { RED_LINE } else { line_col };
                c.circle(
                    px,
                    self.val_y(self.graph_val(p), range),
                    if on { 4.5 } else { 3.5 },
                    rgba(if on { 0xffffff } else { base }, 1.0),
                    rgba(0x000000, 0.8),
                    1.0,
                );
            }
        }
        self.draw_curve_layer(c, range);
        self.draw_svt_ghost(c, range);
        let px = self.x_of(self.ed.time);
        c.rect(px - 0.75, y + 1.0, 1.5, h - 2.0, rgba(0xffffff, 0.8));
        c.clip_since(start, x, y, w, h);
        self.draw_line_selection(c);
        let hint = if self.mode == Mode::Timing && self.svt.brush {
            tr!("Brush: drag from where the curve starts to where it ends   Shift: free time")
        } else if self.mode == Mode::Timing && volume {
            tr!(
                "Volume   double click: add a line   drag a dot: change it   drag a box: select several   right click: delete"
            )
        } else if self.mode == Mode::Timing {
            tr!(
                "Slider velocity   double click: add a line   drag a dot: change it (Alt: add)   drag a box: select   click a curve: edit it"
            )
        } else {
            tr!("Slider velocity (read only here: edit it in Timing mode, F3)")
        };
        let reserve = if self.mode == Mode::Timing {
            140.0
        } else {
            0.0
        };
        c.text(
            x + w - 6.0 - reserve - Canvas::text_width(6.0, hint),
            y + 3.0,
            6.0,
            rgba(0x6a6a80, 1.0),
            hint,
        );
        self.draw_graph_corner(c);
    }

    // ---- the pointer ----

    /// The middle of the notes' lane.
    fn lane_cy(&self) -> f32 {
        let [_, y, _, h] = self.layout.timeline;
        let top = y + RULER + STRIP;
        let bottom = self.fake_row().map_or(y + h, |r| r.0);
        top + (bottom - top) / 2.0
    }

    /// The fakes' row along the bottom of the lane (its top and bottom), in a `.tko` map with
    /// fakes.
    fn fake_row(&self) -> Option<(f32, f32)> {
        // Only once the map has fakes (the first ones are made on Motion > Fakes), so a map
        // without any keeps the whole lane for its notes.
        if !self.ed.is_tko() || !self.ed.chart.objects.iter().any(|o| o.fake) {
            return None;
        }
        let [_, y, _, h] = self.layout.timeline;
        Some((y + h - 1.0 - FAKE_ROW, y + h - 1.0))
    }

    /// The middle of the fakes' row (of the lane, in a map without one).
    fn fake_cy(&self) -> f32 {
        self.fake_row()
            .map_or_else(|| self.lane_cy(), |(a, b)| (a + b) / 2.0)
    }

    fn in_fake_row(&self, y: f32) -> bool {
        self.fake_row().is_some_and(|(a, b)| y >= a && y <= b)
    }

    /// How big `o` is drawn.
    fn radius_of(&self, o: &HitObject) -> f32 {
        let r = if o.big() { BIG_R } else { NOTE_R };
        if o.fake { r * FAKE_SCALE } else { r }
    }

    /// Which kinds a box over the lane from `y0` to `y1` takes: (notes, fakes), by the rows it
    /// covers.
    fn box_kinds(&self, y0: f32, y1: f32) -> (bool, bool) {
        match self.fake_row() {
            None => (true, true),
            Some((top, _)) => (y0.min(y1) < top, y0.max(y1) >= top),
        }
    }

    /// The roll or swell whose tail (the right end of its body) is under the pointer: the end
    /// can be grabbed from a few pixels either side of it, selected or not. Where the head of
    /// another note is drawn, that note wins.
    fn tail_at(&self, x: f32, y: f32) -> Option<u64> {
        let cy = self.lane_cy();
        let (t0, t1) = (self.t_at(x - BIG_R - 4.0), self.t_at(x + TAIL_GRAB));
        let first = self
            .ed
            .chart
            .objects
            .partition_point(|o| o.time < t0 - 60_000.0);
        let mut best: Option<(f32, u64)> = None;
        for o in &self.ed.chart.objects[first..] {
            if o.time > t1 {
                break;
            }
            if o.fake {
                continue;
            }
            let end = self.ed.end_of(o);
            let (ox, ex) = (self.note_x(o.time), self.note_x(end));
            let r = if o.big() { BIG_R } else { NOTE_R };
            let d = (x - ex).abs();
            // From a little inside the end to the right edge of the rounded cap drawn there.
            let reach = if x > ex { r * 0.8 + 2.0 } else { TAIL_GRAB };
            if ex > ox
                && d <= reach
                && (y - cy).abs() <= r + 2.0
                && x > ox + 2.0
                && best.is_none_or(|(bd, _)| d < bd)
            {
                best = Some((d, o.id));
            }
        }
        let id = best?;
        // A head drawn right over the tail (a note of its own) is what the pointer means.
        if let Some(h) = self.object_at_point(x, y)
            && h != id.1
            && self
                .ed
                .chart
                .object(h)
                .is_some_and(|o| (self.note_x(o.time) - x).abs() <= NOTE_R)
        {
            return None;
        }
        Some(id.1)
    }

    /// The note under the pointer: its head by the circle drawn, a roll or swell also along its
    /// body. Anywhere else in the lane is empty, which is what lets a box start between notes.
    fn object_at_point(&self, x: f32, y: f32) -> Option<u64> {
        let (lane, fakes) = (self.lane_cy(), self.fake_cy());
        let (t0, t1) = (self.t_at(x - 20.0), self.t_at(x + 20.0));
        let first = self
            .ed
            .chart
            .objects
            .partition_point(|o| o.time < t0 - 60_000.0);
        let mut best: Option<(u8, f32, u64)> = None;
        for o in &self.ed.chart.objects[first..] {
            if o.time > t1 {
                break;
            }
            let end = self.ed.end_of(o);
            let r = self.radius_of(o) + 2.0;
            let cy = if o.fake { fakes } else { lane };
            let (ox, ex) = (self.note_x(o.time), self.note_x(end));
            let (dx, dy) = (x - ox, y - cy);
            let key = if dx * dx + dy * dy <= r * r {
                Some((0, dx * dx + dy * dy))
            } else if ex > ox && x >= ox && x <= ex && dy.abs() <= r * 0.8 {
                Some((1, dy * dy))
            } else {
                None
            };
            if let Some((kind, d)) = key
                && best.is_none_or(|(k, bd, _)| (kind, d) < (k, bd))
            {
                best = Some((kind, d, o.id));
            }
        }
        best.map(|b| b.2)
    }

    /// Keeps the view moving while a drag is held at the edge of the timeline (or past it), faster
    /// the further out the pointer is, and carries the drag along with it.
    fn edge_scroll(&mut self, now: Instant) {
        let dt = self
            .last_tick
            .replace(now)
            .map_or(0.0, |p| now.duration_since(p).as_secs_f64().min(0.1));
        // The effect rows sit in the graph's place: a block dragged, resized, drawn or boxed
        // past their edge scrolls them too.
        let graph = matches!(
            self.drag,
            Drag::GBox { .. }
                | Drag::Lines { .. }
                | Drag::Brush { .. }
                | Drag::FxNew { .. }
                | Drag::FxMove { .. }
                | Drag::FxEdge { .. }
                | Drag::FxBox { .. }
        );
        if dt == 0.0
            || !(graph
                || matches!(
                    self.drag,
                    Drag::Box { .. }
                        | Drag::StripLines { .. }
                        | Drag::StripBox { .. }
                        | Drag::Move { .. }
                        | Drag::Resize { .. }
                        | Drag::Place { .. }
                        | Drag::Scrub
                ))
        {
            return;
        }
        let [l, _, w, _] = if graph {
            self.layout.graph
        } else {
            self.layout.timeline
        };
        let (mx, my) = self.mouse;
        let zone = 28.0;
        // A box selection speeds up the further past the edge the pointer goes (as in osu!'s
        // editor): slow at the border for fine control, many views a second well out, so a
        // long stretch is boxed in a second. Anything else keeps a steady pace.
        let boxing = matches!(
            self.drag,
            Drag::Box { .. } | Drag::StripBox { .. } | Drag::GBox { .. } | Drag::FxBox { .. }
        );
        let pace = |d: f32| {
            let d = d / zone;
            if !boxing {
                d.min(2.0)
            } else if d <= 1.0 {
                d
            } else {
                (d * d).min(16.0)
            }
        };
        let push = if mx < l + zone {
            -pace(l + zone - mx)
        } else if mx > l + w - zone {
            pace(mx - (l + w - zone))
        } else {
            return;
        };
        let span = self.timeline_w() as f64 * self.ms_per_px;
        let moved = (self.view_start + push as f64 * span * 0.75 * dt)
            .clamp(self.ed.clip_floor() - 1000.0, self.end_ms().max(1000.0));
        if moved == self.view_start {
            return;
        }
        self.view_start = moved;
        self.mouse_move(mx, my, self.held);
    }

    /// The modifier keys changed with the pointer still: a drag that reads them follows.
    pub fn keys_changed(&mut self, keys: Keys) {
        let shift = self.held.shift != keys.shift;
        self.held = keys;
        if shift {
            self.gizmo_keys_changed();
            if let Drag::PathPoint { .. } = self.drag {
                let (x, y) = self.mouse;
                self.path_drag(x, y, keys);
            }
        }
    }

    pub fn mouse_move(&mut self, x: f32, y: f32, keys: Keys) {
        if (x - self.mouse.0).abs() + (y - self.mouse.1).abs() > 0.5 {
            self.moved_at = Instant::now();
        }
        self.mouse = (x, y);
        self.held = keys;
        match self.drag {
            Drag::Scrub => {
                // The playhead stays on the timeline; held at an edge or past it, the view
                // scrolls on under it (`edge_scroll`), at a pace set by how far out the pointer is.
                let [l, _, w, _] = self.layout.timeline;
                let t = self.t_at(x.clamp(l, l + w));
                self.set_time(t);
            }
            Drag::Overview => {
                let t = self.overview_time(x);
                self.set_time(t);
            }
            Drag::TwScroll => self.tw_drag(y),
            Drag::Slide { from_x, start, .. } => {
                self.view_start = start - (x - from_x) as f64 * self.ms_per_px;
            }
            Drag::Box {
                from,
                down_x,
                moved,
                y0,
                ..
            } => {
                let to = self.t_at(x);
                self.drag = Drag::Box {
                    from,
                    to,
                    y0,
                    down_x,
                    moved: moved
                        || (x - down_x).abs() >= 3.0
                        || (to - from).abs() >= 3.0 * self.ms_per_px,
                    add: keys.shift,
                };
            }
            Drag::Move { anchor, grab, .. } => {
                let Some(now) = self.ed.chart.object(anchor).map(|o| o.time) else {
                    return;
                };
                let want = self.grid_or_free(self.t_at(x) - grab, keys);
                if self.ed.move_selected(want - now, true) {
                    self.mark_stale();
                }
            }
            Drag::Resize { id } => {
                let end = self.grid_or_free(self.t_at(x), keys);
                if self.ed.set_end(id, end, true) {
                    self.mark_stale();
                }
            }
            Drag::Place { .. } => {}
            Drag::StripLines { .. } => self.strip_drag(x, keys),
            Drag::StripBox {
                from,
                y0,
                down_x,
                moved,
                add,
                ..
            } => {
                let to = self.t_at(x);
                self.drag = Drag::StripBox {
                    from,
                    to,
                    y0,
                    down_x,
                    moved: moved || (x - down_x).abs() >= 3.0,
                    add,
                };
            }
            Drag::Lines { anchor } => self.line_drag(anchor, x, y, keys),
            Drag::GBox { from, .. } => self.drag = Drag::GBox { from, to: (x, y) },
            Drag::Brush { .. } => self.brush_move(x, y, keys),
            Drag::Handle { end } => self.handle_drag(end, y),
            Drag::Key { .. } | Drag::KBox { .. } => self.key_graph_drag(x, y),
            Drag::FxNew { .. } | Drag::FxMove { .. } | Drag::FxEdge { .. } | Drag::FxBox { .. } => {
                self.clip_rows_drag(x, y)
            }
            Drag::Node { .. } | Drag::Pan { .. } => self.node_drag(x, y),
            Drag::Gizmo { .. } => self.gizmo_drag(x, y),
            Drag::PathPoint { .. } => self.path_drag(x, y, keys),
            Drag::BeforeKey { .. } => self.before_drag(x, y),
            Drag::Wire { .. } | Drag::None => {}
        }
    }

    /// `t` on the grid, or just rounded to the millisecond while Shift is held.
    fn grid_or_free(&self, t: f64, keys: Keys) -> f64 {
        if keys.shift {
            t.round()
        } else {
            self.ed.snapped(t)
        }
    }

    /// The time at `x` on the whole-song bar.
    fn overview_time(&self, x: f32) -> f64 {
        let [ox, _, ow, _] = self.layout.overview;
        ((x - ox) / ow.max(1.0)).clamp(0.0, 1.0) as f64 * self.end_ms()
    }

    /// The pointer's shape: what a click here would do.
    pub fn cursor(&self) -> winit::window::CursorIcon {
        use winit::window::CursorIcon as I;
        let (x, y) = self.mouse;
        match self.drag {
            Drag::Move { .. }
            | Drag::StripLines { .. }
            | Drag::Slide { .. }
            | Drag::Node { .. }
            | Drag::Pan { .. } => {
                return I::Grabbing;
            }
            Drag::StripBox { .. } => return I::Crosshair,
            Drag::Resize { .. } | Drag::Scrub | Drag::Overview | Drag::FxEdge { .. } => {
                return I::EwResize;
            }
            Drag::FxMove { .. }
            | Drag::Gizmo { .. }
            | Drag::PathPoint { .. }
            | Drag::BeforeKey { .. } => {
                return I::Grabbing;
            }
            Drag::FxNew { .. } | Drag::FxBox { .. } | Drag::KBox { .. } => return I::Crosshair,
            Drag::Box { .. } | Drag::Place { .. } | Drag::Brush { .. } => return I::Crosshair,
            Drag::Handle { .. } => return I::NsResize,
            _ => {}
        }
        if self.modal.is_some() || self.tour.is_some() || self.sheet {
            return if self.buttons[self.modal_from.min(self.buttons.len())..]
                .iter()
                .any(|(r, _)| inside(*r, x, y))
            {
                I::Pointer
            } else {
                I::Default
            };
        }
        if self.buttons.iter().any(|(r, _)| inside(*r, x, y)) {
            return I::Pointer;
        }
        if self.node_mode() {
            return I::Default;
        }
        if let Some(icon) = self.clip_cursor(x, y) {
            return icon;
        }
        if inside(self.layout.overview, x, y) {
            return I::EwResize;
        }
        let tl = self.layout.timeline;
        if inside(tl, x, y) {
            if y < tl[1] + RULER {
                return I::EwResize;
            }
            if y < tl[1] + RULER + STRIP {
                return if self.strip_line_at(x, y).is_some() {
                    I::Grab
                } else {
                    I::Default
                };
            }
            if self.mode != Mode::Effects && self.tail_at(x, y).is_some() {
                return I::EwResize;
            }
            if self.object_at_point(x, y).is_some() {
                return I::Grab;
            }
            return match self.ed.tool {
                Tool::Select => I::Default,
                _ => I::Crosshair,
            };
        }
        I::Default
    }

    fn graph_dot_near(&self, x: f32, y: f32) -> Option<u64> {
        let range = self.graph_range();
        self.ed
            .chart
            .timing
            .iter()
            .filter(|p| !p.is_red() || self.svt.volume_view)
            .filter(|p| {
                let (px, py) = (self.x_of(p.time), self.val_y(self.graph_val(p), range));
                (px - x).abs() <= 7.0 && (py - y).abs() <= 7.0
            })
            .min_by(|a, b| a.time.total_cmp(&b.time))
            .map(|p| p.id)
    }

    /// The button under (`x`, `y`) that can take a click now: while an overlay is up, only its own.
    fn button_at(&self, x: f32, y: f32) -> Option<Btn> {
        let from = self.modal_from.min(self.buttons.len());
        self.buttons[from..]
            .iter()
            .rev()
            .find(|(r, _)| inside(*r, x, y))
            .map(|(_, b)| *b)
    }

    pub fn mouse_down(&mut self, x: f32, y: f32, keys: Keys, audio: Option<&Engine>) {
        self.land_seek();
        if (x - self.mouse.0).abs() + (y - self.mouse.1).abs() > 0.5 {
            self.moved_at = Instant::now();
        }
        self.mouse = (x, y);
        self.held = keys;
        // A number being typed counts once the click goes elsewhere, as if Enter was pressed.
        self.commit_typing();
        self.revert_armed = false;
        // A dropdown closes on any press; one that lists switches stays open for the next.
        let was = self.svt.drop.take();
        let fx_was = self.fx_drop.take();
        // The snap popover stays for its own buttons and for clicks on itself.
        let snap_hit = matches!(self.button_at(x, y), Some(Btn::Snap(_)));
        if !snap_hit && self.snap_pop.as_ref().is_some_and(|p| inside(p.rect, x, y)) {
            return;
        }
        let snap_was = if snap_hit {
            false
        } else {
            self.snap_pop.take().is_some()
        };
        // The session window closes on a press outside it (its button toggles it itself);
        // a press on it goes no further than it.
        let on_window = self.picking_mode && inside(self.session_win, x, y);
        let hit = self.button_at(x, y);
        if self.picking_mode && !on_window && !matches!(hit, Some(Btn::Collab(_))) {
            self.picking_mode = false;
        }
        if on_window && !matches!(hit, Some(Btn::Collab(_))) {
            return;
        }
        if let Some(b) = hit {
            self.press(b, keys, audio);
            match b {
                Btn::S(SAct::Hits | SAct::Snaps | SAct::Lines) => self.svt.drop = was,
                Btn::S(SAct::Drop(k)) if was.is_some_and(|d| d.0 == k) => self.svt.drop = None,
                Btn::Fx(FxAct::Menu(k)) if fx_was.is_some_and(|d| d.0 == k) => self.fx_drop = None,
                Btn::K(KAct::Ease) if fx_was.is_some_and(|d| d.0 == clips::KEY_EASE_DROP) => {
                    self.fx_drop = None
                }
                _ => {}
            }
            return;
        }
        // A click that hits nothing closes what's open (a menu, a dropdown) and goes no further.
        if self.menu.take().is_some()
            || self.n_pick.take().is_some()
            || snap_was
            || was.is_some()
            || fx_was.is_some()
        {
            return;
        }
        if self.modal_from > 0 {
            let [ox, oy, ow, oh] = self.overlay_rect;
            if self.sheet
                && self.modal.is_none()
                && self.tour.is_none()
                && !inside([ox, oy, ow, oh], x, y)
            {
                self.sheet = false;
            }
            return;
        }
        if inside(self.layout.overview, x, y) {
            self.drag = Drag::Overview;
            let t = self.overview_time(x);
            self.set_time(t);
            return;
        }
        if self.node_mode() {
            if inside(self.layout.strip, x, y) {
                self.drag = Drag::Scrub;
                let t = self.t_at(x);
                self.set_time(t);
            } else if inside(self.layout.nodes, x, y) {
                self.node_down(x, y);
            }
            return;
        }
        if self.path_down(x, y) || self.before_down(x, y, keys) || self.gizmo_down(x, y, keys) {
            return;
        }
        let tl = self.layout.timeline;
        if inside(tl, x, y) {
            self.timeline_down(x, y, keys);
        } else if inside(self.layout.graph, x, y) {
            self.graph_down(x, y, keys);
        }
    }

    /// The middle button pans the timeline.
    pub fn middle(&mut self, pressed: bool, x: f32, y: f32) {
        self.land_seek();
        self.mouse = (x, y);
        if pressed {
            if inside(self.layout.timeline, x, y) || inside(self.layout.graph, x, y) {
                self.drag = Drag::Slide {
                    from_x: x,
                    start: self.view_start,
                    left: false,
                };
            }
        } else if matches!(self.drag, Drag::Slide { .. }) {
            self.drag = Drag::None;
        }
    }

    /// Selects the note under a press and starts dragging it; a second press on it soon after
    /// puts the playhead there instead.
    fn grab_object(&mut self, id: u64, t: f64, keys: Keys) {
        // In a stack of fakes with one of them picked, the press is on that one (the pointer
        // can't tell them apart): a click goes on to the next, a drag takes the picked one.
        let stack = self.fake_stack(id);
        let picked_in_stack = match self.ed.selection.iter().collect::<Vec<_>>()[..] {
            [only] if stack.contains(only) => Some(*only),
            _ => None,
        };
        let id = picked_in_stack.unwrap_or(id);
        let Some(o) = self.ed.chart.object(id).cloned() else {
            return;
        };
        let now = Instant::now();
        // A second click on a stack goes to the next fake, never seeks.
        let cycle = stack.len() > 1 && !keys.shift && picked_in_stack.is_some();
        if stack.len() < 2
            && let Some((at, last)) = self.last_click
            && last == id
            && now.duration_since(at).as_millis() < 400
        {
            self.last_click = None;
            self.stop(None);
            self.set_time(o.time);
            return;
        }
        self.last_click = Some((now, id));
        if keys.shift {
            self.ed.toggle(id);
        } else if !self.ed.selection.contains(&id) {
            self.ed.selection = [id].into();
        }
        self.select_line(None);
        self.drag = Drag::Move {
            anchor: id,
            grab: t - o.time,
            cycle,
            down_t: t,
        };
    }

    /// The fakes stacked on `id`'s millisecond, in the chart's order, when `id` is a fake (else
    /// none).
    fn fake_stack(&self, id: u64) -> Vec<u64> {
        let Some(o) = self.ed.chart.object(id).filter(|o| o.fake) else {
            return Vec::new();
        };
        let objs = &self.ed.chart.objects;
        let from = objs.partition_point(|q| q.time < o.time);
        objs[from..]
            .iter()
            .take_while(|q| q.time == o.time)
            .filter(|q| q.fake)
            .map(|q| q.id)
            .collect()
    }

    /// Picks the fake after `id` in its stack (round), saying which it is.
    fn pick_next_in_stack(&mut self, id: u64) {
        let stack = self.fake_stack(id);
        let Some(i) = stack.iter().position(|x| *x == id) else {
            return;
        };
        let next = stack[(i + 1) % stack.len()];
        self.ed.selection = [next].into();
        let at = self.ed.chart.object(next).map_or(0.0, |o| o.time);
        self.status = tr!(
            "fake {} of {} at {}: click again for the next",
            (i + 1) % stack.len() + 1,
            stack.len(),
            fmt_time(at)
        );
    }

    fn timeline_down(&mut self, x: f32, y: f32, keys: Keys) {
        let tl = self.layout.timeline;
        let t = self.t_at(x);
        let strip = y < tl[1] + RULER + STRIP;
        if y < tl[1] + RULER {
            self.drag = Drag::Scrub;
            self.set_time(t);
            return;
        }
        if strip {
            return self.strip_down(x, y, keys);
        }
        // The tail of a roll or swell stretches it, whatever the tool and selection are.
        if !keys.ctrl
            && self.mode != Mode::Effects
            && let Some(id) = self.tail_at(x, y)
        {
            if !self.ed.selection.contains(&id) {
                self.ed.selection = [id].into();
            }
            self.select_line(None);
            self.drag = Drag::Resize { id };
            return;
        }
        // Ctrl drags a box whatever the tool is, and even starting on a note.
        if keys.ctrl {
            self.select_line(None);
            self.drag = Drag::Box {
                from: t,
                to: t,
                down_x: x,
                moved: false,
                add: keys.shift,
                y0: y,
            };
            return;
        }
        // On the Effects pages the timeline picks notes for groups, paths and clips; notes are
        // placed in Compose.
        let tool = if self.mode == Mode::Effects {
            Tool::Select
        } else {
            self.ed.tool
        };
        match tool {
            // In the fakes' row every click of the Note tool places one more, on a stack too: as
            // many fakes to a millisecond as wanted (the Select tool picks and drags them).
            Tool::Note if self.in_fake_row(y) => {
                let at = self.grid_or_free(t, keys);
                if self.ed.place_note(at, self.ed.kat, true).is_some() {
                    self.select_line(None);
                    self.mark_stale();
                    let n = self
                        .ed
                        .chart
                        .objects
                        .iter()
                        .filter(|o| o.fake && o.time == at)
                        .count();
                    if n > 1 {
                        self.status = tr!("{n} fakes at {}", fmt_time(at); n);
                    }
                } else {
                    self.status = tr!("fakes can't go before 0:00.000").into();
                }
            }
            Tool::Select | Tool::Note => {
                if let Some(id) = self.object_at_point(x, y) {
                    // The Note tool paints a placed note with the colour of the one in hand.
                    if tool == Tool::Note && !keys.shift && self.ed.recolour(id) {
                        self.ed.selection = [id].into();
                        self.select_line(None);
                        self.mark_stale();
                        self.status = tr!("note recoloured").into();
                        return;
                    }
                    self.grab_object(id, t, keys);
                } else if tool == Tool::Select && self.left_pan && !keys.shift {
                    self.select_line(None);
                    self.drag = Drag::Slide {
                        from_x: x,
                        start: self.view_start,
                        left: true,
                    };
                } else if tool == Tool::Select {
                    self.select_line(None);
                    self.drag = Drag::Box {
                        from: t,
                        to: t,
                        down_x: x,
                        moved: false,
                        add: keys.shift,
                        y0: y,
                    };
                } else {
                    let at = self.grid_or_free(t, keys);
                    if self.ed.place_hit(at, self.ed.kat).is_some() {
                        self.select_line(None);
                        self.mark_stale();
                    } else if at < 0.0 {
                        self.status = tr!("notes can't go before 0:00.000").into();
                    } else {
                        self.status = tr!("there is already a note at {}", fmt_time(at));
                    }
                }
            }
            Tool::Roll | Tool::Swell if self.in_fake_row(y) => {
                self.status = tr!(
                    "only dons and kats can be fakes: place them in this row with the Note tool"
                )
                .into();
            }
            Tool::Roll | Tool::Swell => {
                let at = self.grid_or_free(t, keys);
                let swell = tool == Tool::Swell;
                if let Some(start) = self.roll_start.take() {
                    self.finish_roll(start, at, swell);
                } else {
                    self.drag = Drag::Place {
                        start: at,
                        swell,
                        from_x: x,
                    };
                }
            }
        }
    }

    /// Makes the drumroll or denden from `start` to `end`, saying why if it can't be.
    fn finish_roll(&mut self, start: f64, end: f64, swell: bool) {
        if end <= start {
            self.status = tr!("a drumroll needs to end after it starts").into();
            return;
        }
        let made = if swell {
            self.ed.place_swell(start, end)
        } else {
            self.ed.place_roll(start, end)
        };
        if made.is_some() {
            self.mark_stale();
        } else {
            self.status = tr!("there is already a note at {}", fmt_time(start));
        }
    }

    fn graph_down(&mut self, x: f32, y: f32, keys: Keys) {
        if self.keyframe_mode() {
            return self.key_graph_down(x, y, keys);
        }
        if self.clip_mode() {
            return self.clip_rows_down(x, y, keys);
        }
        if self.mode != Mode::Timing {
            self.status = tr!("slider velocity is edited in Timing mode (F3)").into();
            return;
        }
        self.line_graph_down(x, y, keys);
    }

    pub fn mouse_up(&mut self, x: f32, y: f32, keys: Keys) {
        self.mouse = (x, y);
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        match drag {
            Drag::Box {
                from, moved, y0, ..
            } => {
                if !moved {
                    // Only Ctrl starts a box on a note: Ctrl+click toggles that note.
                    if let Some(id) = self.object_at_point(self.x_of(from), y0) {
                        self.ed.toggle(id);
                    } else {
                        self.ed.select_none();
                        let t = self.ed.snapped(from);
                        self.set_time(t);
                    }
                } else {
                    let (real, fake) = self.box_kinds(y0, y);
                    self.ed
                        .select_range_of(from, self.t_at(x), keys.shift, real, fake);
                }
            }
            Drag::Place {
                start,
                swell,
                from_x,
                ..
            } => {
                let end = self.grid_or_free(self.t_at(x), keys);
                if (x - from_x).abs() < 4.0 {
                    // A click, not a drag: the end is the next click.
                    self.roll_start = Some(start);
                } else {
                    self.finish_roll(start, end, swell);
                }
            }
            Drag::Lines { .. } => {
                self.g_frozen = None;
                self.line_origin.clear();
                self.ed.end_drag();
                self.mark_stale();
                // A click on a dot of a curve (not a drag, no Shift) picks the whole curve.
                let (dx, dy) = (x - self.g_down.0, y - self.g_down.1);
                if dx.abs() < 3.0
                    && dy.abs() < 3.0
                    && !keys.shift
                    && let Some(i) = self.curve_near(x, y)
                {
                    self.press_svt(SAct::Pick(i));
                }
            }
            Drag::GBox { from, .. } => self.line_box_up(from, x, y, keys),
            Drag::StripLines { moved, .. } => self.strip_lines_up(moved),
            Drag::StripBox {
                from,
                to,
                y0,
                moved,
                add,
                ..
            } => self.strip_box_up(from, to, y0, y, moved, add),
            Drag::Brush { t0, v0, t1, v1 } => self.brush_up(t0, v0, t1, v1),
            Drag::Handle { .. } => self.handle_up(),
            Drag::Move {
                anchor,
                cycle: true,
                down_t,
                ..
            } if (self.x_of(down_t) - x).abs() < 3.0 => {
                self.ed.end_drag();
                self.pick_next_in_stack(anchor);
            }
            Drag::Key { .. } | Drag::KBox { .. } => self.key_graph_up(drag),
            Drag::Move { .. } | Drag::Resize { .. } => {
                self.k_frozen = None;
                self.ed.end_drag();
                self.mark_stale();
            }
            Drag::Node { .. } => self.ed.end_drag(),
            Drag::Gizmo { .. } | Drag::PathPoint { .. } | Drag::BeforeKey { .. } => {
                self.ed.end_drag();
                self.mark_stale();
            }
            Drag::FxNew { .. } | Drag::FxMove { .. } | Drag::FxEdge { .. } | Drag::FxBox { .. } => {
                self.clip_rows_up(drag, x, keys)
            }
            Drag::Wire { from } => self.wire_dropped(from, x, y),
            // A left click that didn't pan: as a click on empty space, the playhead goes there.
            Drag::Slide {
                from_x,
                start,
                left: true,
            } if (x - from_x).abs() < 4.0 => {
                self.view_start = start;
                self.ed.select_none();
                let t = self.ed.snapped(self.t_at(from_x));
                self.set_time(t);
            }
            Drag::Scrub
            | Drag::Overview
            | Drag::TwScroll
            | Drag::Slide { .. }
            | Drag::Pan { .. }
            | Drag::None => {}
        }
    }

    /// Right click: cancels a roll being drawn, else deletes what's under the pointer: on a
    /// selected note, the whole selection, as Backspace does.
    pub fn right_click(&mut self, x: f32, y: f32) {
        self.land_seek();
        if self.menu.take().is_some() || self.modal_from > 0 {
            return;
        }
        if self.node_mode() {
            if inside(self.layout.nodes, x, y) {
                self.node_right(x, y);
            }
            return;
        }
        if self.path_right(x, y) || self.before_right(x, y) {
            return;
        }
        if self.roll_start.take().is_some() || matches!(self.drag, Drag::Place { .. }) {
            self.drag = Drag::None;
            return;
        }
        if inside(self.layout.timeline, x, y) {
            if let Some(id) = self.object_at_point(x, y) {
                if !self.ed.selection.contains(&id) {
                    self.ed.selection = [id].into();
                }
                let n = self.ed.delete_selected();
                if n > 1 {
                    self.status = tr!("deleted {n}"; n);
                }
                self.mark_stale();
            }
        } else if self.keyframe_mode() {
            self.key_graph_right(x, y);
        } else if self.clip_mode() {
            self.clip_rows_right(x, y);
        } else if self.mode == Mode::Timing
            && inside(self.layout.graph, x, y)
            && let Some(id) = self.graph_dot_near(x, y)
        {
            self.delete_line(id);
        }
    }

    /// The wheel. False when it isn't the editor's: Alt+wheel away from the timeline and the
    /// graph is the game's volume, as in osu!, where Alt+wheel only zooms over the timeline.
    pub fn wheel(&mut self, notches: i32, keys: Keys) -> bool {
        let (mx, my) = self.mouse;
        if self.modal == Some(Modal::Manual) {
            self.manual_scroll(-notches * 3);
            return true;
        }
        if self.sheet || self.modal.is_some() || self.tour.is_some() {
            return !keys.alt;
        }
        // Over the session's panel the wheel scrolls its list, and nothing under it.
        if self.over_session_panel() {
            self.scroll_session_panel(notches);
            return true;
        }
        if self.windowed() && inside(self.layout.window, mx, my) {
            let n = notches.unsigned_abs() as usize * 3;
            self.tw_scroll = if notches > 0 {
                self.tw_scroll.saturating_sub(n)
            } else {
                self.tw_scroll + n
            };
            return true;
        }
        if self.node_mode() && inside(self.layout.nodes, mx, my) {
            self.node_zoom(notches);
            return true;
        }
        if self.wheel_clip_rows(notches, keys)
            || self.wheel_clips_page(notches)
            || self.wheel_motion_page(notches)
        {
            return true;
        }
        let over_time = inside(self.layout.timeline, mx, my) || inside(self.layout.graph, mx, my);
        if keys.alt && !keys.ctrl && !over_time {
            return false;
        }
        if keys.alt || keys.ctrl {
            self.land_seek();
        }
        if keys.ctrl && keys.alt {
            let tools = tools();
            let at = tools
                .iter()
                .position(|(_, _, t)| *t == self.ed.tool)
                .unwrap_or(0) as i32;
            let next = (at - notches.signum()).rem_euclid(tools.len() as i32) as usize;
            self.ed.tool = tools[next].2;
            self.roll_start = None;
        } else if keys.alt {
            self.zoom(if notches > 0 { 0.8 } else { 1.25 }, mx);
        } else if keys.ctrl {
            self.step_snap(notches.signum());
        } else {
            let per = if keys.shift { 4 } else { 1 };
            // Notches in quick succession go on from where the last one is gliding to.
            let mut t = self.seek_to.unwrap_or(self.ed.time);
            if self.playing.is_some()
                && notches > 0
                && let Some((target, at)) = self.wheel_chain
                && let Some(base) = wheel_base(
                    target,
                    at.elapsed().as_secs_f64() * 1000.0,
                    self.speed(),
                    self.ed.time,
                )
            {
                t = base;
            }
            let view = self.view_to.unwrap_or(self.view_start);
            let w = self.timeline_w() as f64 * self.ms_per_px;
            if t < view || t > view + w * 0.96 {
                // The view was panned away from the playhead: go on from what's on screen.
                // Stepping from the playhead would throw the view back to it, and a block
                // being drawn would stretch all the way there.
                t = self.ed.snapped(view + w * 0.3);
            }
            for _ in 0..(notches.unsigned_abs().min(20) * per) {
                t = timing::step(&self.ed.chart.timing, t, notches < 0, self.ed.snap);
            }
            self.seek_smoothly(t);
            self.wheel_chain = self
                .playing
                .is_some()
                .then(|| (t.max(0.0).round(), Instant::now()));
        }
        true
    }

    fn step_snap(&mut self, dir: i32) {
        self.ed.snap = crate::editor::snaps::step(&self.snap_list(), self.ed.snap, dir);
    }

    // ---- actions ----

    fn delete_line(&mut self, id: u64) {
        match self.ed.delete_timing(id) {
            Ok(()) => {
                if self.sel_line == Some(id) {
                    self.select_line(None);
                }
                self.mark_stale();
            }
            Err(e) => self.status = e,
        }
    }

    /// Saves, and packs the set into a file in the Exports folder (`custom::export`), on a
    /// thread: the game shows the file when it is written.
    fn export(&mut self) {
        if self.export_rx.is_some() || !self.save_for_export() {
            return;
        }
        let Some(folder) = self.ed.path.parent().map(|p| p.to_path_buf()) else {
            return;
        };
        let dir = crate::config::own_dir("Exports")
            .unwrap_or_else(|| folder.parent().unwrap_or(&folder).join("Exports"));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::custom::export(&folder, &dir));
        });
        self.export_rx = Some(rx);
        self.status = tr!("packing the map...").into();
    }

    /// Saves what changed before the set is packed. False when the save failed (the status
    /// says why): packing then would give people the map without the latest edits.
    /// `chart.dirty` stays set after a save (it means changed since the file was read), so it
    /// can't tell whether the save went through.
    fn save_for_export(&mut self) -> bool {
        if !self.ed.chart.dirty && !self.ed.modified() {
            return true;
        }
        match self.save_file() {
            Ok(_) => true,
            Err(e) => {
                self.status = tr!("can't save: {e}"; e);
                false
            }
        }
    }

    /// Saves, noting a rename of the file for the game. The status line when it went through.
    fn save_file(&mut self) -> Result<String, String> {
        // What is still being typed counts, as a click elsewhere would have taken it.
        self.commit_typing();
        let was = self.ed.path.clone();
        // In a mapping session: the credits, and the session's other difficulties too.
        let others = match &mut self.collab {
            Some(s) => {
                s.sync.collect(&mut self.ed);
                s.save_with_credits(&mut self.ed)?
            }
            None => 0,
        };
        let kept = self.ed.save()?;
        let file = self
            .ed
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if self.ed.path != was {
            self.renamed = Some((was, self.ed.path.clone()));
            return Ok(tr!("saved as {file}"; file));
        }
        let saved = match kept {
            Some(why) => tr!("saved {} ({why})", self.ed.path.display(); why),
            None => tr!("saved {}", self.ed.path.display()),
        };
        Ok(if others > 0 {
            tr!("{saved} and {others} other difficulties of the session"; saved, others)
        } else {
            saved
        })
    }

    fn poll_export(&mut self) {
        let Some(rx) = &self.export_rx else { return };
        let got = match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(tr!("the packing stopped unexpectedly").to_string()),
            Ok(got) => got,
        };
        self.export_rx = None;
        self.status = match got {
            Ok(file) => {
                let name = file
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.show = Some(file);
                tr!("exported {name}"; name)
            }
            Err(e) => tr!("can't export: {e}"; e),
        };
    }

    fn save(&mut self) {
        self.status = match self.save_file() {
            Ok(said) => {
                self.saves += 1;
                said
            }
            Err(e) => tr!("can't save: {e}"; e),
        };
    }

    /// The lines an edit of `f` reaches: the speed, volume and hitsounds of all the selected lines
    /// (a red line has no speed to set), the rest (time, BPM, meter) of the main one.
    fn edit_targets(&self, f: Field) -> Vec<u64> {
        match f {
            Field::Sv | Field::Volume | Field::Sample | Field::Index => self.selected_lines(),
            _ => self.sel_line.into_iter().collect(),
        }
    }

    fn change(&mut self, f: Field, dir: f64, keys: Keys) {
        if let Field::S(s) = f {
            return self.svt_step(s, dir, keys);
        }
        if let Field::Fx(cf) = f {
            return self.clip_change(cf, dir, keys);
        }
        if let Field::Key(kf) = f {
            return self.key_step(kf, dir, keys);
        }
        if let Field::Meta(k) = f {
            return self.step_setting(k, dir, keys);
        }
        if matches!(f, Field::FxText | Field::Say(_) | Field::GroupName(_)) {
            return;
        }
        // - / + take a tenth off or add one (Shift: halve, double).
        if f == Field::SvTimes {
            let up = if keys.shift { 2.0 } else { 1.1 };
            return self.multiply_sv(if dir > 0.0 { up } else { 1.0 / up });
        }
        let ids = self.edit_targets(f);
        let k = if keys.shift {
            10.0
        } else if keys.alt {
            0.1
        } else {
            1.0
        };
        let r = self.ed.edit_timings(
            &ids,
            |p| match f {
                Field::Bpm => {
                    if let Some(bpm) = p.bpm() {
                        p.beat_length = 60_000.0 / timing::stepped_bpm(bpm, dir * k).max(1.0);
                    }
                }
                Field::Sv => {
                    if !p.is_red() {
                        let _ = p.set_sv((p.sv() + dir * 0.1 * k).max(0.01));
                    }
                }
                Field::Volume => p.volume = (p.volume + (dir * 5.0 * k) as i32).clamp(0, 100),
                Field::Meter => p.meter = (p.meter + (dir * k.max(1.0)) as i32).max(1),
                Field::Time => p.time += dir * k,
                Field::Sample => p.sample_set = (p.sample_set + dir as i32).rem_euclid(4),
                Field::Index => p.sample_index = (p.sample_index + dir as i32).max(0),
                Field::S(_)
                | Field::Fx(_)
                | Field::Key(_)
                | Field::FxText
                | Field::Meta(_)
                | Field::Say(_)
                | Field::Playhead
                | Field::GroupName(_)
                | Field::SvTimes => {}
            },
            false,
        );
        match r {
            Ok(()) => self.mark_stale(),
            Err(e) => self.status = e,
        }
    }

    /// Applies what is being typed into a field (if anything) and stops typing.
    fn commit_typing(&mut self) {
        if let Some((f, text)) = self.typing.take()
            && (f.is_text() || !text.trim().is_empty())
        {
            self.apply_typed(f, &text);
        }
        if let Some((i, text)) = self.n_typing.take()
            && let (Some(id), Ok(v)) = (self.n_sel, text.trim().parse::<f64>())
            && self.ed.set_node_param(id, i, v)
        {
            self.mark_stale();
        }
    }

    /// Copies a map time the way osu! writes it for modding (`01:23:456 - `): pasted in a
    /// session's chat it is a link to that moment.
    fn copy_time(&mut self, ms: f64) {
        let stamp = time_stamp(ms);
        self.status = if crate::clipboard::set(&stamp) {
            tr!("copied {stamp}"; stamp)
        } else {
            tr!("can't reach the clipboard").into()
        };
    }

    /// Notes were copied or cut (`n` of them): as osu! does, the first one's time goes on the
    /// clipboard too (`01:23:456 - `), to paste where mappers talk.
    fn copied_notes(&mut self, n: usize, first: Option<f64>, verb: &str) {
        self.k_copied = None;
        let Some(first) = first.filter(|_| n > 0) else {
            self.status = format!("{verb} 0");
            return;
        };
        let stamp = time_stamp(first);
        self.copied_stamp = crate::clipboard::set(&stamp).then(|| stamp.clone());
        self.status = match self.copied_stamp {
            Some(_) => tr!("{verb} {n} ({stamp}on the clipboard)"; verb, n, stamp),
            None => format!("{verb} {n}"),
        };
    }

    /// The time an osu! time stamp on the clipboard points at (`01:23:456 - `, or with notes
    /// after it, as mappers paste it), unless it is the one put there when notes were copied:
    /// then Ctrl+V pastes the notes.
    fn pasted_stamp(&self) -> Option<f64> {
        let text = crate::clipboard::get()?;
        let line = text.lines().next()?.trim();
        if self.copied_stamp.as_deref().map(str::trim) == Some(line) {
            return None;
        }
        // The stamp has to open the line: a time inside other words isn't one to jump to.
        let head: String = line
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == ':')
            .collect();
        crate::editor::collab::session::first_stamp(&head)
    }

    fn apply_typed(&mut self, f: Field, text: &str) {
        if let Field::Say(to) = f {
            return self.say(to, text);
        }
        if f == Field::Playhead {
            match parse_time(text) {
                Some(ms) => {
                    self.ed.time = ms;
                    self.follow(true);
                    self.status = tr!("at {}", fmt_time(ms));
                }
                None => {
                    self.status =
                        tr!("not a time: write it like 1:23.456, 01:23:456 or in ms (83456)").into()
                }
            }
            return;
        }
        if f == Field::FxText {
            return self.layer_text_set(text);
        }
        if let Field::GroupName(g) = f {
            return self.group_renamed(g, text);
        }
        if let Field::Meta(k) = f {
            return self.apply_setting(k, text);
        }
        if let Field::Key(kf) = f {
            match text.trim().parse::<f64>() {
                Ok(v) => self.key_typed(kf, v),
                Err(_) => self.status = tr!("not a number").into(),
            }
            return;
        }
        if let Field::Fx(cf) = f {
            match text.trim().parse::<f64>() {
                Ok(v) => self.clip_set(cf, v),
                Err(_) => self.status = tr!("not a number").into(),
            }
            return;
        }
        if let Field::S(s) = f {
            match text.trim().parse::<f64>() {
                Ok(v) => self.svt_set(s, v),
                Err(_) => self.status = tr!("not a number").into(),
            }
            return;
        }
        if f == Field::SvTimes {
            match text.trim().parse::<f64>() {
                Ok(v) if v.is_finite() && v > 0.0 => self.multiply_sv(v),
                Ok(_) => self.status = tr!("the multiplier has to be above 0").into(),
                Err(_) => self.status = tr!("not a number").into(),
            }
            return;
        }
        let Ok(v) = text.trim().parse::<f64>() else {
            self.status = tr!("not a number").into();
            return;
        };
        let ids = self.edit_targets(f);
        let r = self.ed.edit_timings(
            &ids,
            |p| match f {
                Field::Bpm => {
                    if v > 0.0 && p.is_red() {
                        p.beat_length = 60_000.0 / v;
                    }
                }
                Field::Sv => {
                    let _ = p.set_sv(v);
                }
                Field::Volume => p.volume = v as i32,
                Field::Meter => p.meter = v as i32,
                Field::Time => p.time = v.round(),
                Field::Sample => p.sample_set = (v as i32).clamp(0, 3),
                Field::Index => p.sample_index = (v as i32).max(0),
                Field::S(_)
                | Field::Fx(_)
                | Field::Key(_)
                | Field::FxText
                | Field::Meta(_)
                | Field::Say(_)
                | Field::Playhead
                | Field::GroupName(_)
                | Field::SvTimes => {}
            },
            false,
        );
        match r {
            Ok(()) => self.mark_stale(),
            Err(e) => self.status = e,
        }
    }

    pub fn press(&mut self, b: Btn, keys: Keys, audio: Option<&Engine>) {
        self.land_seek();
        if !matches!(b, Btn::Menu(_)) {
            self.menu = None;
        }
        match b {
            Btn::C(cmd) => self.run(cmd, audio),
            Btn::U(act) => self.press_upload(act),
            Btn::Man(act) => self.press_manual(act, audio),
            Btn::Snap(act) => self.press_snap(act),
            Btn::Menu(i) => self.menu = if self.menu == Some(i) { None } else { Some(i) },
            Btn::Collab(act) => self.press_collab(act),
            Btn::TourNext => {
                let at = self.tour.unwrap_or(0);
                self.tour_goto(at + 1);
            }
            Btn::TourBack => {
                if let Some(at) = self.tour {
                    self.tour_goto(at.saturating_sub(1));
                }
            }
            Btn::TourSkip => self.tour_end(),
            Btn::Line(id) => self.pick_row(id, keys, audio),
            Btn::TwBar => {
                self.drag = Drag::TwScroll;
                self.tw_drag(self.mouse.1);
            }
            Btn::TwFilter(f) => {
                self.tw_filter = f;
                self.tw_scroll = 0;
            }
            Btn::Rs(a) => self.press_resnap(a),
            Btn::Clock => {
                self.commit_typing();
                self.typing = Some((Field::Playhead, fmt_time(self.ed.time)));
                self.typing_fresh = true;
            }
            Btn::CopyTime => self.copy_time(self.ed.time),
            Btn::Resnap => {
                let n = self.ed.resnap_selected();
                self.status = tr!("resnapped {n}"; n);
                self.mark_stale();
            }
            Btn::AddRed => {
                let at = self.ed.time;
                let bpm = timing::active_red(&self.ed.chart.timing, at)
                    .and_then(|p| p.bpm())
                    .unwrap_or(120.0);
                match self.ed.add_red(at, bpm) {
                    Ok(id) => {
                        self.select_line(Some(id));
                        self.mark_stale();
                    }
                    Err(e) => self.status = e,
                }
            }
            Btn::AddGreen => {
                let at = self.ed.time;
                let sv = timing::sv_at(&self.ed.chart.timing, at);
                match self.ed.add_green(at, sv) {
                    Ok(id) => {
                        self.select_line(Some(id));
                        self.mark_stale();
                    }
                    Err(e) => self.status = e,
                }
            }
            Btn::Kiai | Btn::Omit => {
                let ids = self.selected_lines();
                let on = self
                    .sel_line
                    .and_then(|id| self.ed.chart.timing_point(id))
                    .map(|p| {
                        if b == Btn::Kiai {
                            !p.kiai()
                        } else {
                            !p.omits_barline()
                        }
                    });
                if let Some(on) = on {
                    let r = self.ed.edit_timings(
                        &ids,
                        |p| {
                            if b == Btn::Kiai {
                                p.set_kiai(on);
                            } else if p.is_red() {
                                p.set_omit_barline(on);
                            }
                        },
                        false,
                    );
                    if r.is_ok() {
                        self.mark_stale();
                    }
                }
            }
            Btn::Dec(f) => self.change(f, -1.0, keys),
            Btn::Inc(f) => self.change(f, 1.0, keys),
            Btn::Edit(Field::Meta(k)) => self.type_setting(k),
            Btn::Edit(Field::GroupName(g)) => self.rename_group(g),
            Btn::Edit(f) => {
                if self.sel_line.is_some()
                    || matches!(f, Field::S(_) | Field::Key(_))
                    || (matches!(f, Field::Fx(_) | Field::FxText) && self.fx_sel.is_some())
                {
                    let now = match f {
                        Field::FxText => self.layer_text().unwrap_or_default(),
                        _ => String::new(),
                    };
                    self.typing_fresh = f == Field::FxText && !now.is_empty();
                    self.typing = Some((f, now));
                }
            }
            Btn::GPage(p) => {
                self.set_mode(if p < 2 { Mode::Gimmicks } else { Mode::Effects });
                self.g_page = p;
            }
            Btn::GTool(t) => self.g_tool = t,
            Btn::GStep(p, dir) => self.step_param(p, dir as f64, keys.shift),
            Btn::GFlag(f) => self.toggle_flag(f),
            Btn::GApply(t) => self.gimmick_apply(t, false),
            Btn::GPreview => self.gimmick_preview(),
            Btn::GKeep => self.settle_preview(),
            Btn::GCancel => self.gimmick_cancel(),
            Btn::K(a) => self.press_key_action(a),
            Btn::Fx(a) => self.press_fx(a),
            Btn::M(a) => self.press_motion(a),
            Btn::N(a) => self.press_node_action(a, keys.shift),
            Btn::T(a) => self.press_line_action(a),
            Btn::S(a) => self.press_svt(a),
            Btn::GBase => {
                self.ed.reset_base();
                self.status = tr!("base timing is now the current chart").into();
            }
        }
    }

    // ---- the keyboard ----

    /// Whether typed text is wanted (a text block's words or a name in Song setup).
    pub fn wants_text(&self) -> bool {
        self.typing.as_ref().is_some_and(|(f, _)| f.is_text())
    }

    /// Text typed while `wants_text`: in at the caret, over what is selected.
    pub fn type_text(&mut self, s: &str) {
        let Some(f) = self
            .typing
            .as_ref()
            .map(|(f, _)| *f)
            .filter(|f| f.is_text())
        else {
            return;
        };
        if let Some(e) = self.text_edit() {
            e.insert(s, text_max(f), |_| true);
        }
        self.store_text_edit();
    }

    /// The caret and selection of the free text being typed, made afresh when another box
    /// opens (all of it selected while it is `typing_fresh`).
    fn text_edit(&mut self) -> Option<&mut crate::text_input::TextInput> {
        let (f, text) = self.typing.as_ref().filter(|(f, _)| f.is_text())?;
        let (f, text) = (*f, text.clone());
        let fresh = std::mem::take(&mut self.typing_fresh);
        let current = matches!(&self.text_edit, Some((ef, e)) if *ef == f && e.text == text);
        if fresh || !current {
            let mut e = crate::text_input::TextInput::new(text);
            if fresh {
                e.select_all();
            }
            self.text_edit = Some((f, e));
        }
        self.text_edit.as_mut().map(|(_, e)| e)
    }

    /// Puts what `text_edit` holds back into the box being typed.
    fn store_text_edit(&mut self) {
        if let (Some((f, text)), Some((ef, e))) = (&mut self.typing, &self.text_edit)
            && f == ef
        {
            text.clone_from(&e.text);
        }
    }

    /// Box `f` while it is typed into: its text, the caret and the selection (byte offsets).
    pub(super) fn typed(&self, f: Field) -> Option<(&str, usize, std::ops::Range<usize>)> {
        let (_, text) = self.typing.as_ref().filter(|(tf, _)| *tf == f)?;
        if self.typing_fresh {
            return Some((text, text.len(), 0..text.len()));
        }
        Some(match &self.text_edit {
            Some((ef, e)) if *ef == f && e.text == *text => (text, e.caret, e.selection()),
            _ => (text, text.len(), text.len()..text.len()),
        })
    }

    /// Box `f` as one line while it is typed into: its text with a mark where the caret is.
    pub(super) fn typed_line(&self, f: Field) -> Option<String> {
        let (text, caret, _) = self.typed(f)?;
        Some(if caret == text.len() {
            format!("{text}_")
        } else {
            format!("{}|{}", &text[..caret], &text[caret..])
        })
    }

    /// A key while free text is typed: moving the caret, selecting and editing as in the game's
    /// other text boxes. False for the keys the box itself answers (Enter, Esc, Tab...).
    fn text_key(&mut self, code: KeyCode, repeat: bool, keys: Keys) -> bool {
        let Some(f) = self
            .typing
            .as_ref()
            .map(|(f, _)| *f)
            .filter(|f| f.is_text())
        else {
            return false;
        };
        let most = text_max(f);
        match code {
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Escape | KeyCode::Tab => return false,
            // Ctrl+C in the time box copies the time the way osu! writes it.
            KeyCode::KeyC if keys.ctrl && f == Field::Playhead => return false,
            // Ctrl+T writes the playhead's time, which the others can click.
            KeyCode::KeyT if keys.ctrl && matches!(f, Field::Say(_)) => {
                let at = crate::editor::collab::session::stamp(self.ed.time);
                if let Some(e) = self.text_edit() {
                    let sel = e.selection();
                    let kept =
                        e.text[..sel.start].chars().count() + e.text[sel.end..].chars().count();
                    let lead =
                        if e.text[..sel.start].is_empty() || e.text[..sel.start].ends_with(' ') {
                            ""
                        } else {
                            " "
                        };
                    let line = format!("{lead}{at} ");
                    if kept + line.chars().count() <= most {
                        e.insert(&line, most, |_| true);
                    }
                }
            }
            _ => {
                let m = crate::text_input::Modifiers {
                    ctrl: keys.ctrl,
                    shift: keys.shift,
                    alt: keys.alt,
                    super_key: false,
                };
                let rules = crate::text_input::Rules {
                    max: most,
                    secret: false,
                };
                if let Some(e) = self.text_edit() {
                    e.key(code, None, m, repeat, rules, |_| true);
                }
            }
        }
        self.store_text_edit();
        true
    }

    pub fn key(
        &mut self,
        code: KeyCode,
        repeat: bool,
        keys: Keys,
        audio: Option<&Engine>,
    ) -> KeyResult {
        self.land_seek();
        // Ctrl+S while a number is typed saves that number too: before, the key was eaten and
        // the next Esc threw the typing away, so a typed BPM never reached the file.
        if code == KeyCode::KeyS && keys.ctrl && (self.typing.is_some() || self.n_typing.is_some())
        {
            self.commit_typing();
        }
        if let Some((i, text)) = &mut self.n_typing {
            match code {
                KeyCode::Enter | KeyCode::NumpadEnter => {
                    let (i, text) = (*i, std::mem::take(text));
                    self.n_typing = None;
                    if let (Some(id), Ok(v)) = (self.n_sel, text.trim().parse::<f64>())
                        && self.ed.set_node_param(id, i, v)
                    {
                        self.mark_stale();
                    }
                }
                KeyCode::Escape => self.n_typing = None,
                KeyCode::Backspace => {
                    text.pop();
                }
                KeyCode::KeyV if keys.ctrl => text.push_str(&pasted_number()),
                KeyCode::Period | KeyCode::NumpadDecimal => text.push('.'),
                KeyCode::Minus | KeyCode::NumpadSubtract => text.push('-'),
                c => {
                    if let Some(d) = digit(c) {
                        text.push(d);
                    }
                }
            }
            return KeyResult::Handled;
        }
        if self.text_key(code, repeat, keys) {
            return KeyResult::Handled;
        }
        if let Some((f, text)) = &mut self.typing {
            let fresh = std::mem::take(&mut self.typing_fresh);
            match code {
                KeyCode::Enter | KeyCode::NumpadEnter => {
                    let (f, text) = (*f, std::mem::take(text));
                    self.typing = None;
                    self.apply_typed(f, &text);
                }
                KeyCode::Escape => self.typing = None,
                // Tab keeps what was typed and goes on to the next box of Song setup.
                KeyCode::Tab if matches!(f, Field::Meta(_)) => {
                    let (f, text) = (*f, std::mem::take(text));
                    self.typing = None;
                    self.apply_typed(f, &text);
                    if let Field::Meta(k) = f {
                        let next = if k.is_text() {
                            setup::next_text(k, keys.shift, self.names_original())
                        } else {
                            k
                        };
                        self.type_setting(next);
                    }
                }
                // Ctrl+C copies the time box's time the way osu! writes it.
                KeyCode::KeyC if keys.ctrl && *f == Field::Playhead => {
                    let t = parse_time(text).unwrap_or(self.ed.time);
                    self.copy_time(t);
                    self.typing_fresh = fresh;
                }
                // Ctrl+Backspace takes the last word.
                KeyCode::Backspace if keys.ctrl => {
                    let kept = text.trim_end().len();
                    text.truncate(kept);
                    let cut = text.rfind(char::is_whitespace).map_or(0, |i| i + 1);
                    text.truncate(cut);
                }
                KeyCode::Backspace => {
                    text.pop();
                }
                // Free text is typed through `text_key` and `type_text`.
                _ if f.is_text() => {}
                // Ctrl+V pastes a number (an SV or a BPM copied from elsewhere).
                KeyCode::KeyV if keys.ctrl => text.push_str(&pasted_number()),
                KeyCode::Period | KeyCode::NumpadDecimal => text.push('.'),
                KeyCode::Minus | KeyCode::NumpadSubtract => text.push('-'),
                c => {
                    if let Some(d) = digit(c) {
                        text.push(d);
                    }
                }
            }
            return KeyResult::Handled;
        }
        if code == KeyCode::Escape {
            if repeat {
                return KeyResult::Handled;
            }
            // Esc backs out of the innermost thing first.
            if self.tour.is_some() {
                self.tour_end();
                return KeyResult::Handled;
            }
            if self.menu.take().is_some()
                || std::mem::take(&mut self.picking_mode)
                || self.n_pick.take().is_some()
                || self.snap_pop.take().is_some()
                || self.svt.drop.take().is_some()
                || self.fx_drop.take().is_some()
                || self.roll_start.take().is_some()
            {
                return KeyResult::Handled;
            }
            if self.modal.take().is_some() {
                return KeyResult::Handled;
            }
            if !self.fx_live.is_empty() {
                self.fx_live.clear();
                self.status = tr!("live recording dropped").into();
                return KeyResult::Handled;
            }
            if self.clip_mode() && self.fx_armed.take().is_some() {
                self.status = tr!("nothing to place").into();
                return KeyResult::Handled;
            }
            if self.sheet {
                self.sheet = false;
                return KeyResult::Handled;
            }
            if self.tw {
                self.tw = false;
                return KeyResult::Handled;
            }
            // Then a note selection lets go, before Esc would leave the editor.
            if matches!(self.mode, Mode::Compose | Mode::Gimmicks) && !self.ed.selection.is_empty()
            {
                self.ed.select_none();
                self.status = tr!("selection cleared").into();
                return KeyResult::Handled;
            }
        }
        if self.tour.is_some() {
            if !repeat {
                match code {
                    KeyCode::Enter
                    | KeyCode::NumpadEnter
                    | KeyCode::ArrowRight
                    | KeyCode::Space => self.press(Btn::TourNext, keys, audio),
                    KeyCode::ArrowLeft => self.press(Btn::TourBack, keys, audio),
                    _ => {}
                }
            }
            return KeyResult::Handled;
        }
        if self.modal == Some(Modal::Manual) {
            let page = self.manual_page();
            match code {
                KeyCode::ArrowDown => self.manual_scroll(1),
                KeyCode::ArrowUp => self.manual_scroll(-1),
                KeyCode::PageDown | KeyCode::Space => self.manual_scroll(page),
                KeyCode::PageUp => self.manual_scroll(-page),
                KeyCode::Home => self.manual_scroll(i32::MIN / 2),
                KeyCode::End => self.manual_scroll(i32::MAX / 2),
                _ => {}
            }
            return KeyResult::Handled;
        }
        // The snap window snaps on Enter.
        if self.modal == Some(Modal::Resnap)
            && !repeat
            && matches!(code, KeyCode::Enter | KeyCode::NumpadEnter)
        {
            self.apply_resnap();
            return KeyResult::Handled;
        }
        // The background question takes Enter for yes.
        if self.modal == Some(Modal::Background)
            && !repeat
            && matches!(code, KeyCode::Enter | KeyCode::NumpadEnter)
        {
            self.run(Cmd::BackgroundUse, audio);
            return KeyResult::Handled;
        }
        // Song setup takes back, redoes and saves its changes where they are made.
        if self.modal == Some(Modal::Setup)
            && let Some(cmd @ (Cmd::Undo | Cmd::Redo | Cmd::Save)) = cmd::find(code, keys, repeat)
        {
            self.run(cmd, audio);
            return KeyResult::Handled;
        }
        if self.modal.is_some() {
            return KeyResult::Handled;
        }
        if self.typing.is_none() && self.tw_key(code, keys, audio) {
            return KeyResult::Handled;
        }
        // On the clip rows, 1..9 record the effects of the shelf's open tab live.
        if self.clip_mode()
            && !(keys.ctrl || keys.shift || keys.alt)
            && let Some(d) = digit(code).and_then(|d| d.to_digit(10))
            && d > 0
        {
            if !repeat {
                self.live_key(d as usize - 1);
            }
            return KeyResult::Handled;
        }
        let Some(cmd) = cmd::find(code, keys, repeat) else {
            return KeyResult::Pass;
        };
        self.run(cmd, audio);
        if self.exit {
            return KeyResult::Exit;
        }
        KeyResult::Handled
    }
}

/// The number on the clipboard's first line as a number box takes it: its digits, point and
/// minus (a comma reads as a point); anything else ("x", "ms", spaces) is left out.
fn pasted_number() -> String {
    let text = crate::clipboard::get().unwrap_or_default();
    text.lines()
        .next()
        .unwrap_or("")
        .chars()
        .filter_map(|c| match c {
            '0'..='9' | '.' | '-' => Some(c),
            ',' => Some('.'),
            _ => None,
        })
        .collect()
}

fn digit(c: KeyCode) -> Option<char> {
    Some(match c {
        KeyCode::Digit0 | KeyCode::Numpad0 => '0',
        KeyCode::Digit1 | KeyCode::Numpad1 => '1',
        KeyCode::Digit2 | KeyCode::Numpad2 => '2',
        KeyCode::Digit3 | KeyCode::Numpad3 => '3',
        KeyCode::Digit4 | KeyCode::Numpad4 => '4',
        KeyCode::Digit5 | KeyCode::Numpad5 => '5',
        KeyCode::Digit6 | KeyCode::Numpad6 => '6',
        KeyCode::Digit7 | KeyCode::Numpad7 => '7',
        KeyCode::Digit8 | KeyCode::Numpad8 => '8',
        KeyCode::Digit9 | KeyCode::Numpad9 => '9',
        _ => return None,
    })
}

/// How long a wheel notch while playing still counts as part of the same scroll.
const WHEEL_CHAIN_MS: f64 = 600.0;

/// Where a wheel notch while playing steps from. Playback keeps moving between notches, so
/// stepping from the playhead would give back what the music has carried it forward by (one
/// snap back, a notch or two later it is level again: you'd have to fight it). A notch soon after
/// the last one goes on from the place that one sent the playhead to (`target`), as long as the
/// playhead is still where playback from there would have it (`now`): not clicked or dragged
/// elsewhere meanwhile. `age_ms` is the time since that notch, `speed` the playback rate.
fn wheel_base(target: f64, age_ms: f64, speed: f64, now: f64) -> Option<f64> {
    let expected = target + age_ms * speed;
    (age_ms <= WHEEL_CHAIN_MS && (now - expected).abs() <= 50.0).then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::chart::TimingPoint;
    use crate::editor::chart::tests::MAP;
    use crate::editor::sv_curves::Curve;
    use crate::editor::svt::Shape;

    fn view() -> View {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "taiko-rs-editor-view-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("map.osu");
        std::fs::write(&path, MAP).unwrap();
        let mut v = View::open(path, 0).unwrap();
        v.layout = Layout::new(853.0, Mode::Compose, false);
        v.view_start = 0.0;
        v.ms_per_px = 10.0;
        v
    }

    #[test]
    fn a_time_is_read_as_osu_writes_it_as_play_shows_it_or_in_ms() {
        assert_eq!(parse_time("01:23:456"), Some(83_456.0));
        assert_eq!(parse_time("01:23:456 (1,2) - "), Some(83_456.0));
        assert_eq!(parse_time("1:23.456"), Some(83_456.0));
        assert_eq!(parse_time(" 1:23 "), Some(83_000.0));
        assert_eq!(parse_time("83456"), Some(83_456.0));
        assert_eq!(parse_time("-0:00.250"), Some(-250.0));
        assert_eq!(parse_time("1:75.0"), None);
        assert_eq!(parse_time("soon"), None);
        assert_eq!(parse_time(""), None);
        assert_eq!(parse_time(&fmt_time(62_345.0)), Some(62_345.0));
    }

    #[test]
    fn copy_and_paste_carry_map_times_as_osu_does() {
        use crate::clipboard;
        clipboard::fake_for_this_thread();
        let mut v = view();
        let notes = v.ed.chart.objects.len();
        // Nothing selected: Ctrl+C copies the playhead's time, as osu! writes it.
        v.set_time(62_345.0);
        v.key(KeyCode::KeyC, false, ctrl(), None);
        assert_eq!(clipboard::get().as_deref(), Some("01:02:345 - "));
        // A mapper's stamp pasted: the playhead jumps there, no notes come in.
        clipboard::set("00:01:500 (1,2) - this is off");
        v.key(KeyCode::KeyV, false, ctrl(), None);
        assert_eq!(v.ed.time, 1500.0, "{}", v.status);
        assert_eq!(v.ed.chart.objects.len(), notes);
        // Notes selected: they are kept to paste, and the first one's time goes on the
        // clipboard; Ctrl+V then pastes the notes rather than jumping.
        v.ed.selection =
            v.ed.chart
                .objects
                .iter()
                .filter(|o| o.time == 1500.0 || o.time == 2000.0)
                .map(|o| o.id)
                .collect();
        v.key(KeyCode::KeyC, false, ctrl(), None);
        assert_eq!(clipboard::get().as_deref(), Some("00:01:500 - "));
        v.set_time(20_000.0);
        v.key(KeyCode::KeyV, false, ctrl(), None);
        assert_eq!(v.ed.chart.objects.len(), notes + 2, "{}", v.status);
        assert_eq!(v.ed.time, 20_000.0);
        // Words with a time somewhere in them aren't a stamp to jump to.
        clipboard::set("check 00:01:000 again");
        v.set_time(30_000.0);
        v.key(KeyCode::KeyV, false, ctrl(), None);
        assert_eq!(v.ed.chart.objects.len(), notes + 4);
        // Cut works the same way: the notes cut paste back, the stamp doesn't jump.
        v.ed.select_none();
        v.ed.selection =
            v.ed.chart
                .objects
                .iter()
                .filter(|o| o.time >= 30_000.0)
                .map(|o| o.id)
                .collect();
        v.key(KeyCode::KeyX, false, ctrl(), None);
        assert_eq!(v.ed.chart.objects.len(), notes + 2);
        assert_eq!(clipboard::get().as_deref(), Some("00:30:000 - "));
        v.set_time(40_000.0);
        v.key(KeyCode::KeyV, false, ctrl(), None);
        assert_eq!(v.ed.chart.objects.len(), notes + 4);
        assert_eq!(v.ed.time, 40_000.0);
    }

    #[test]
    fn the_time_by_play_takes_a_typed_time_and_copies_it() {
        let mut v = view();
        let mut c = Canvas::default();
        c.clear(853.0);
        c.audit = true;
        v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
        assert!(v.buttons.iter().any(|(_, b)| *b == Btn::Clock));
        assert!(v.buttons.iter().any(|(_, b)| *b == Btn::CopyTime));
        assert!(c.texts.iter().any(|(_, t)| t == "copy"));
        v.press(Btn::Clock, Keys::default(), None);
        assert!(v.wants_text(), "typing a time");
        let mut c = Canvas::default();
        c.clear(853.0);
        c.audit = true;
        v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
        assert!(
            c.texts.iter().any(|(_, t)| t == "0:00.000_"),
            "the time to type over"
        );
        // The first key replaces it, as selected text.
        v.type_text("1:02.345");
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert!(!v.wants_text());
        assert_eq!(v.ed.time, 62_345.0);
        // Nonsense leaves the playhead and says how to write one.
        v.press(Btn::Clock, Keys::default(), None);
        v.type_text("later");
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert_eq!(v.ed.time, 62_345.0);
        assert!(v.status.contains("not a time"), "{}", v.status);
        // Esc lets it be.
        v.press(Btn::Clock, Keys::default(), None);
        v.type_text("5");
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert_eq!(v.ed.time, 62_345.0);
        // Copying: osu!'s modding form (the clipboard may be out of reach in a test).
        assert_eq!(time_stamp(62_345.0), "01:02:345 - ");
        v.press(Btn::CopyTime, Keys::default(), None);
        assert!(
            v.status == "copied 01:02:345 - " || v.status == "can't reach the clipboard",
            "{}",
            v.status
        );
    }

    #[test]
    fn exporting_after_an_edit_packs_once_it_is_saved() {
        let mut v = view();
        // An edit: the chart stays dirty after it is saved (changed since it was read).
        v.ed.chart.dirty = true;
        assert!(v.save_for_export());
        assert!(v.ed.chart.dirty);
        assert!(!v.ed.modified());
        // A second export goes ahead too.
        assert!(v.save_for_export());
        // A map that can't be saved isn't packed, and says why.
        v.ed.chart.lossy = true;
        assert!(!v.save_for_export());
        assert!(v.status.starts_with("can't save"), "{}", v.status);
        let _ = std::fs::remove_dir_all(v.ed.path.parent().unwrap());
    }

    /// A frame with its texts kept (`Canvas::texts`).
    fn audit_draw(v: &mut View) -> Canvas {
        let mut c = Canvas::default();
        c.clear(853.0);
        c.audit = true;
        v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
        c
    }

    fn draw(v: &mut View) -> Canvas {
        let mut c = Canvas::default();
        c.clear(853.0);
        v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
        c
    }

    /// A y inside the notes' lane.
    fn lane_y(v: &View) -> f32 {
        v.lane_cy()
    }

    /// A click at map time `t` and height `y`.
    fn click_t(v: &mut View, t: f64, y: f32) {
        let x = v.x_of(t);
        click(v, x, y);
    }

    /// Clicks the middle of the button `b` as drawn last.
    fn click_btn(v: &mut View, b: Btn) {
        let (r, _) = *v
            .buttons
            .iter()
            .rev()
            .find(|(_, x)| *x == b)
            .unwrap_or_else(|| panic!("no button {b:?} on screen"));
        click(v, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    }

    fn click(v: &mut View, x: f32, y: f32) {
        v.mouse_down(x, y, Keys::default(), None);
        v.mouse_up(x, y, Keys::default());
    }

    #[test]
    fn notes_ring_at_their_lines_volume_as_soon_as_it_changes() {
        let mut v = view();
        let at = v.ed.chart.objects[0].time;
        let line = timing::active_at(&v.ed.chart.timing, at).unwrap().id;
        let volume_now = |v: &View| {
            let hits = v.hits_between(at - 1.0, at);
            assert!(!hits.is_empty());
            hits[0].1
        };
        v.ed.edit_timing(line, |p| p.volume = 30, false).unwrap();
        assert_eq!(volume_now(&v), 0.3);
        // While playing, with no rebuild of the preview in between.
        v.ed.edit_timing(line, |p| p.volume = 80, false).unwrap();
        assert_eq!(volume_now(&v), 0.8);
        // The game plays a silent line at osu!'s lowest, 5%.
        v.ed.edit_timing(line, |p| p.volume = 0, false).unwrap();
        assert_eq!(volume_now(&v), 0.05);
    }

    #[test]
    fn play_waits_for_the_music_at_a_new_speed() {
        let mut v = view();
        let old = Arc::new(Track {
            samples: vec![0.0; 96_000],
            rate: 1.0,
            stream: None,
        });
        v.track = Some(old);
        v.set_rate(50, None);
        // The old track would play twice as far in, at full speed.
        v.toggle_play(None);
        assert!(v.playing.is_none());
        assert!(v.play_when_loaded, "{}", v.status);
        // Pressed again while it loads: called off.
        v.toggle_play(None);
        assert!(!v.play_when_loaded);
        v.toggle_play(None);
        let (tx, rx) = std::sync::mpsc::channel();
        assert_eq!(v.take_rate_request(), Some(0.5));
        v.set_track_loader(rx, 48000.0);
        assert!(v.track_loading());
        tx.send(Ok(Arc::new(Track {
            samples: vec![0.0; 192_000],
            rate: 0.5,
            stream: None,
        })))
        .unwrap();
        v.update(Instant::now(), None);
        assert!(!v.track_loading());
        assert!(!v.play_when_loaded, "it tried to play once the track came");
        assert_eq!(v.track.as_ref().map(|t| t.rate), Some(0.5));
    }

    #[test]
    fn scrubbing_the_ruler_keeps_the_view_still() {
        let mut v = view();
        draw(&mut v);
        let [x, y, w, _] = v.layout.timeline;
        let ruler = y + 3.0;
        let k = Keys::default();
        let start = v.view_start;
        // Pressed near the right end and nudged along: the view stays, the time follows the
        // pointer.
        let at = x + w * 0.98;
        v.mouse_down(at, ruler, k, None);
        for i in 0..20 {
            v.mouse_move(at + i as f32 * 0.2, ruler, k);
        }
        assert_eq!(v.view_start, start);
        assert!((v.ed.time - v.t_at(at + 19.0 * 0.2)).abs() <= 1.0);
        // Playing, anywhere right of where the playhead sits, it used to run off too.
        v.mouse_up(at, ruler, k);
        v.playing = Some((Instant::now(), v.ed.time));
        let at = x + w * 0.7;
        v.mouse_down(at, ruler, k, None);
        let start = v.view_start;
        for i in 0..20 {
            v.update(Instant::now(), None);
            v.mouse_move(at + i as f32 * 0.2, ruler, k);
        }
        assert_eq!(v.view_start, start);
        assert!(v.ed.time <= v.view_end());
    }

    #[test]
    fn scrubbing_past_an_edge_scrolls_at_a_steady_pace() {
        let mut v = view();
        draw(&mut v);
        let [x, y, w, _] = v.layout.timeline;
        let ruler = y + 3.0;
        let k = Keys::default();
        let span = w as f64 * v.ms_per_px;
        v.view_start = 5000.0;
        v.mouse_down(x + w * 0.5, ruler, k, None);
        // Held past the right end: the view moves on, the playhead with it at the edge.
        v.mouse_move(x + w + 40.0, ruler, k);
        let mut now = Instant::now();
        v.update(now, None);
        let start = v.view_start;
        for _ in 0..10 {
            now += std::time::Duration::from_millis(100);
            v.update(now, None);
        }
        let moved = v.view_start - start;
        assert!(moved > 0.0, "it scrolls on");
        assert!(
            moved <= span * 1.6,
            "about a view a second at most, not the whole song"
        );
        assert!(
            (v.ed.time - v.t_at(x + w)).abs() <= 1.0,
            "the playhead stays at the edge"
        );
        // Dragged far off to the left (onto another monitor): back, at the same steady pace,
        // and the playhead stays on the timeline.
        v.mouse_move(x - 3000.0, ruler, k);
        let start = v.view_start;
        for _ in 0..10 {
            now += std::time::Duration::from_millis(100);
            v.update(now, None);
        }
        let back = start - v.view_start;
        assert!(back > 0.0 && back <= span * 1.6);
        assert!((v.ed.time - v.view_start.max(0.0)).abs() <= 1.0);
        // Let go: it stops.
        v.mouse_up(x - 3000.0, ruler, k);
        let stop = v.view_start;
        now += std::time::Duration::from_millis(100);
        v.update(now, None);
        assert_eq!(v.view_start, stop);
    }

    #[test]
    fn the_screen_draws_with_and_without_a_preview() {
        let mut v = view();
        let c = draw(&mut v);
        assert!(!c.shapes.is_empty());
        assert!(v.game.is_some(), "{:?}", v.game_err);
        // A chart with no notes has nothing to preview, and says why.
        v.ed.select_all();
        v.ed.delete_selected();
        v.mark_stale();
        draw(&mut v);
        assert!(v.game.is_none() && v.game_err.is_some());
    }

    #[test]
    fn a_click_on_the_timeline_places_with_the_tool_on_the_snapped_ms() {
        let mut v = view();
        draw(&mut v);
        v.ed.tool = Tool::Note;
        v.ed.kat = true;
        // 1/4 of 500 ms = 125: x for t = 3130 snaps to 3125.
        let x = v.x_of(3130.0);
        let y = lane_y(&v);
        click(&mut v, x, y);
        assert!(
            v.ed.chart
                .objects
                .iter()
                .any(|o| o.time == 3125.0 && o.taiko() == Taiko::Kat)
        );
        // A drag with the roll tool makes a roll of that length.
        v.ed.tool = Tool::Roll;
        let (a, b) = (v.x_of(5000.0), v.x_of(5500.0));
        let y = lane_y(&v);
        v.mouse_down(a, y, Keys::default(), None);
        v.mouse_move(b, y, Keys::default());
        v.mouse_up(b, y, Keys::default());
        let roll =
            v.ed.chart
                .objects
                .iter()
                .find(|o| o.time == 5000.0)
                .unwrap();
        assert_eq!(v.ed.end_of(roll), 5500.0);
    }

    #[test]
    fn dragging_a_selected_note_moves_it_as_one_undo() {
        let mut v = view();
        draw(&mut v);
        let y = lane_y(&v);
        let (a, b) = (v.x_of(1000.0), v.x_of(1250.0));
        v.mouse_down(a, y, Keys::default(), None);
        for step in 1..=5 {
            v.mouse_move(a + (b - a) * step as f32 / 5.0, y, Keys::default());
        }
        v.mouse_up(b, y, Keys::default());
        assert!(v.ed.chart.objects.iter().any(|o| o.time == 1250.0));
        assert!(v.ed.undo());
        assert!(v.ed.chart.objects.iter().any(|o| o.time == 1000.0));
    }

    #[test]
    fn a_box_selects_what_it_covers_and_a_plain_click_moves_the_playhead() {
        let mut v = view();
        draw(&mut v);
        v.ed.tool = Tool::Select;
        let y = lane_y(&v);
        let xx = v.x_of(800.0);
        v.mouse_down(xx, y, Keys::default(), None);
        v.mouse_move(v.x_of(2100.0), y, Keys::default());
        v.mouse_up(v.x_of(2100.0), y, Keys::default());
        assert_eq!(v.ed.selection.len(), 3);
        let x = v.x_of(3000.0);
        click(&mut v, x, y);
        assert!(v.ed.selection.is_empty());
        assert_eq!(v.ed.time, 3000.0);
    }

    /// Notes every 40 ms from `a` to `b`: closer together than they are wide.
    fn crowd(v: &mut View, a: f64, b: f64) {
        let mut t = a;
        while t <= b {
            v.ed.place_hit(t, false);
            t += 40.0;
        }
    }

    #[test]
    fn a_box_can_start_between_crowded_notes_and_a_press_on_a_circle_grabs_it() {
        let mut v = view();
        crowd(&mut v, 6000.0, 7000.0);
        draw(&mut v);
        v.ed.tool = Tool::Select;
        let before = v.ed.chart.objects.len();
        // Above the circles of the crowd, the lane is empty: a drag there boxes the notes.
        let above = v.lane_cy() - NOTE_R - 8.0;
        let (a, b) = (v.x_of(6190.0), v.x_of(6410.0));
        v.mouse_down(a, above, Keys::default(), None);
        v.mouse_move(b, above, Keys::default());
        draw(&mut v);
        v.mouse_up(b, above, Keys::default());
        assert_eq!(v.ed.chart.objects.len(), before);
        assert_eq!(v.ed.selection.len(), 6, "190..=410 holds 200, 240 ... 400");
        // On a circle the same drag moves the note instead.
        v.ed.select_none();
        let y = v.lane_cy();
        let x = v.x_of(6000.0);
        assert!(v.object_at_point(x, y).is_some());
        assert!(v.object_at_point(x, above).is_none());
        v.mouse_down(x, y, Keys::default(), None);
        assert!(matches!(v.drag, Drag::Move { .. }));
        v.mouse_up(x, y, Keys::default());
    }

    #[test]
    fn a_box_dragged_past_the_edge_scrolls_and_keeps_growing() {
        let mut v = view();
        crowd(&mut v, 9000.0, 14_000.0);
        draw(&mut v);
        v.ed.tool = Tool::Select;
        let above = v.lane_cy() - NOTE_R - 8.0;
        let start = v.x_of(7000.0);
        v.mouse_down(start, above, Keys::default(), None);
        // The pointer goes to the right end of the timeline and stays there.
        let edge = v.layout.timeline[0] + v.layout.timeline[2] - 2.0;
        v.mouse_move(edge, above, Keys::default());
        let t0 = Instant::now();
        let seen = v.view_start;
        for i in 0..40 {
            v.update(t0 + std::time::Duration::from_millis(50 * i), None);
        }
        assert!(v.view_end() > 14_000.0, "scrolled to {}", v.view_start);
        assert!(v.view_start > seen);
        v.mouse_up(edge, above, Keys::default());
        assert!(v.ed.selection.len() > 100, "got {}", v.ed.selection.len());
        // Letting go ends the scrolling.
        let at = v.view_start;
        v.update(t0 + std::time::Duration::from_secs(5), None);
        assert_eq!(v.view_start, at);
    }

    /// Discord idea: boxing a long stretch crawled at one steady pace. Past the edge the box
    /// now scrolls faster the further out the pointer is, and stays slow right at the border.
    #[test]
    fn a_box_scrolls_faster_the_further_past_the_edge() {
        let mut v = view();
        crowd(&mut v, 2000.0, 200_000.0);
        draw(&mut v);
        v.ed.tool = Tool::Select;
        let above = v.lane_cy() - NOTE_R - 8.0;
        let [l, _, w, _] = v.layout.timeline;
        let span = w as f64 * v.ms_per_px;
        // How many views a second the box scrolls with the pointer at `x`.
        let pace = |v: &mut View, x: f32| {
            v.view_start = 5000.0;
            v.mouse_down(v.x_of(6000.0), above, Keys::default(), None);
            v.mouse_move(x, above, Keys::default());
            let t0 = Instant::now();
            v.update(t0, None);
            let start = v.view_start;
            for i in 1..=10 {
                v.update(t0 + std::time::Duration::from_millis(50 * i), None);
            }
            let views = (v.view_start - start) / span / 0.5;
            v.mouse_up(x, above, Keys::default());
            views
        };
        let border = pace(&mut v, l + w - 4.0);
        let far = pace(&mut v, l + w + 120.0);
        assert!(
            border > 0.0 && border <= 1.0,
            "slow at the border: {border}"
        );
        assert!(far >= 8.0, "fast well past the edge: {far} views a second");
        let left = pace(&mut v, l - 120.0);
        assert!(left < 0.0, "back to the start: {left}");
    }

    #[test]
    fn ctrl_drag_boxes_with_any_tool_instead_of_placing_a_note() {
        let mut v = view();
        draw(&mut v);
        v.ed.tool = Tool::Note;
        let before = v.ed.chart.objects.len();
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        let y = v.lane_cy();
        let (a, b) = (v.x_of(800.0), v.x_of(2100.0));
        v.mouse_down(a, y, ctrl, None);
        v.mouse_move(b, y, ctrl);
        v.mouse_up(b, y, ctrl);
        assert_eq!(v.ed.chart.objects.len(), before);
        assert_eq!(v.ed.selection.len(), 3);
    }

    #[test]
    fn double_clicking_the_graph_adds_a_green_line_and_dragging_it_changes_its_velocity() {
        let mut v = view();
        v.run(Cmd::Mode(Mode::Timing), None);
        draw(&mut v);
        let g = v.layout.graph;
        let (x, y) = (v.x_of(2000.0), g[1] + g[3] / 2.0);
        click(&mut v, x, y);
        let count = |v: &View| v.ed.chart.timing.iter().filter(|p| !p.is_red()).count();
        assert_eq!(count(&v), 1, "one click only lets go of the selection");
        click(&mut v, x, y);
        assert_eq!(count(&v), 2, "a second click right after adds a line");
        let id = v.sel_line.unwrap();
        // Two clicks far apart in time are not a double click.
        v.g_click = None;
        let (far, _) = (v.x_of(3000.0), 0);
        click(&mut v, far, y);
        click(&mut v, x + 40.0, y);
        assert_eq!(count(&v), 2);
        v.g_click = None;
        // Drag the new dot up: its velocity changes, as one undo step.
        draw(&mut v);
        let before = v.ed.chart.timing_point(id).unwrap().sv();
        let range = v.graph_range();
        let (dx, dy) = (v.x_of(2000.0), v.sv_y(before, range));
        v.mouse_down(dx, dy, Keys::default(), None);
        for i in 1..=4 {
            v.mouse_move(dx, dy - 6.0 * i as f32, Keys::default());
        }
        v.mouse_up(dx, dy - 24.0, Keys::default());
        assert!(v.ed.chart.timing_point(id).unwrap().sv() > before);
        assert!(v.ed.undo());
        assert_eq!(v.ed.chart.timing_point(id).unwrap().sv(), before);
        assert!(v.ed.undo());
        assert_eq!(v.ed.chart.timing.iter().filter(|p| !p.is_red()).count(), 1);
    }

    fn greens(v: &View) -> Vec<TimingPoint> {
        v.ed.chart
            .timing
            .iter()
            .filter(|p| !p.is_red())
            .cloned()
            .collect()
    }

    /// A stroke of the brush from (`t0`, `v0`) to (`t1`, `v1`) in the graph.
    fn stroke(v: &mut View, (t0, v0): (f64, f64), (t1, v1): (f64, f64)) {
        let range = v.graph_range();
        let (a, b) = (
            (v.x_of(t0), v.val_y(v0, range)),
            (v.x_of(t1), v.val_y(v1, range)),
        );
        v.mouse_down(a.0, a.1, Keys::default(), None);
        v.mouse_move((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, Keys::default());
        v.mouse_move(b.0, b.1, Keys::default());
        draw(v);
        v.mouse_up(b.0, b.1, Keys::default());
    }

    #[test]
    fn the_brush_draws_a_curve_over_the_notes_and_its_ends_reshape_it() {
        let mut v = view();
        v.run(Cmd::Mode(Mode::Timing), None);
        crowd(&mut v, 5000.0, 7000.0);
        press(&mut v, Btn::S(SAct::Brush));
        draw(&mut v);
        let before = greens(&v).len();
        stroke(&mut v, (5000.0, 1.0), (7000.0, 2.0));
        let made = greens(&v);
        assert_eq!(made.len(), before + 51, "one line for each of the 51 notes");
        let first = made
            .iter()
            .find(|p| p.time == 4999.0)
            .expect("a ms before the first note");
        assert!((first.sv() - 1.0).abs() < 0.02, "{}", first.sv());
        let last = made.iter().find(|p| p.time == 6999.0).unwrap();
        assert!((last.sv() - 2.0).abs() < 0.02, "{}", last.sv());
        assert!(v.svt.picked.is_some(), "the new curve is picked");
        // The chart reads it back as a curve with a chip, and the ends have handles.
        draw(&mut v);
        assert!(
            v.buttons
                .iter()
                .any(|(_, b)| matches!(b, Btn::S(SAct::Pick(_))))
        );
        assert_eq!(v.svt.handles.len(), 2);
        // Dragging the end handle up raises the last line and keeps the shape; one undo step.
        let (r, _) = v.svt.handles[1];
        let (hx, hy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        v.mouse_down(hx, hy, Keys::default(), None);
        for i in 1..=4 {
            v.mouse_move(hx, hy - 5.0 * i as f32, Keys::default());
        }
        v.mouse_up(hx, hy - 20.0, Keys::default());
        let after = greens(&v);
        let raised = after.iter().find(|p| p.time == 6999.0).unwrap().sv();
        assert!(raised > last.sv() + 0.1, "{raised}");
        let mid = after.iter().find(|p| p.time == 5999.0).unwrap().sv();
        assert!(mid > 1.4 && mid < raised, "{mid}");
        assert!(v.ed.undo());
        let back = greens(&v);
        assert!((back.iter().find(|p| p.time == 6999.0).unwrap().sv() - last.sv()).abs() < 1e-6);
        assert!(v.ed.undo());
        assert_eq!(greens(&v).len(), before);
    }

    #[test]
    fn brush_ends_cling_to_the_lines_close_by_and_go_free_away_from_them() {
        let mut v = view();
        v.run(Cmd::Mode(Mode::Timing), None);
        crowd(&mut v, 5000.0, 7000.0);
        let a = v.ed.add_green(4800.0, 0.8).unwrap();
        let b = v.ed.add_green(7200.0, 1.6).unwrap();
        press(&mut v, Btn::S(SAct::Brush));
        draw(&mut v);
        let range = v.graph_range();
        let dot = |v: &View, t: f64, sv: f64| (v.x_of(t), v.val_y(sv, range));
        let (ax, ay) = dot(&v, 4800.0, 0.8);
        let (bx, by) = dot(&v, 7200.0, 1.6);
        // A few pixels off each dot: the ends are taken for meaning those lines.
        v.mouse_down(ax + 4.0, ay - 5.0, Keys::default(), None);
        v.mouse_move((ax + bx) / 2.0, (ay + by) / 2.0, Keys::default());
        v.mouse_move(bx - 3.0, by + 6.0, Keys::default());
        assert!(
            matches!(
                v.drag,
                Drag::Brush {
                    t0: 4800.0,
                    v0: 0.8,
                    t1: 7200.0,
                    v1: 1.6
                }
            ),
            "the ends missed the lines"
        );
        let c = draw(&mut v);
        // Both caught ends are ringed.
        let rings = c
            .shapes
            .iter()
            .filter(|s| s.fill[3] == 0.0 && (s.half[0] - 9.5).abs() < 1.5)
            .count();
        assert!(rings >= 2, "{rings}");
        // Off to the side, the end goes free again; Alt keeps it free even on the dot.
        v.mouse_move(bx - 40.0, by - 30.0, Keys::default());
        let Drag::Brush { t1, .. } = v.drag else {
            panic!()
        };
        assert_ne!(t1, 7200.0);
        let alt = Keys {
            alt: true,
            ..Keys::default()
        };
        v.mouse_move(bx - 3.0, by + 6.0, alt);
        let Drag::Brush { v1, .. } = v.drag else {
            panic!()
        };
        assert_ne!(v1, 1.6);
        v.mouse_move(bx - 3.0, by + 6.0, Keys::default());
        draw(&mut v);
        v.mouse_up(bx - 3.0, by + 6.0, Keys::default());
        // The joined lines keep their speeds, and the curve runs between them.
        assert_eq!(v.ed.chart.timing_point(a).map(|p| p.sv()), Some(0.8));
        assert_eq!(v.ed.chart.timing_point(b).map(|p| p.sv()), Some(1.6));
        let g = greens(&v);
        assert_eq!(g.iter().filter(|p| p.time == 4800.0).count(), 1);
        assert_eq!(g.iter().filter(|p| p.time == 7200.0).count(), 1);
        let mid = g.iter().find(|p| p.time == 5999.0).unwrap().sv();
        assert!((mid - 1.2).abs() < 0.05, "{mid}");
    }

    #[test]
    fn a_picked_curve_takes_another_shape_in_one_undo_step() {
        let mut v = view();
        v.run(Cmd::Mode(Mode::Timing), None);
        crowd(&mut v, 5000.0, 7000.0);
        press(&mut v, Btn::S(SAct::Brush));
        draw(&mut v);
        stroke(&mut v, (5000.0, 1.0), (7000.0, 2.0));
        press(&mut v, Btn::S(SAct::Brush));
        draw(&mut v);
        let at = |v: &View| greens(v).iter().find(|p| p.time == 5999.0).unwrap().sv();
        let linear = at(&v);
        assert!((linear - 1.5).abs() < 0.05, "{linear}");
        // Geometric: halfway is the geometric mean, sqrt(2).
        press(&mut v, Btn::S(SAct::Shape(1)));
        assert!((at(&v) - 2f64.sqrt()).abs() < 0.05, "{}", at(&v));
        draw(&mut v);
        assert!(v.svt.picked.is_some(), "still the same curve");
        assert!(v.ed.undo());
        assert!((at(&v) - linear).abs() < 1e-6);
    }

    #[test]
    fn clicking_a_curve_picks_it_and_opens_its_editor() {
        let mut v = view();
        v.run(Cmd::Mode(Mode::Timing), None);
        crowd(&mut v, 5000.0, 7000.0);
        press(&mut v, Btn::S(SAct::Brush));
        draw(&mut v);
        stroke(&mut v, (5000.0, 1.0), (7000.0, 2.0));
        press(&mut v, Btn::S(SAct::Brush));
        // Let go of it, back on the Line tab.
        press(&mut v, Btn::S(SAct::Done));
        press(&mut v, Btn::S(SAct::Tab(0)));
        draw(&mut v);
        assert!(v.svt.picked.is_none());
        // A click on the curve (its dots are a few units apart here) picks it and shows the SV tool.
        let range = v.graph_range();
        // Halfway between two of its dots, so the press is on the line and not on a dot.
        let t = 5519.0;
        let run_v = 1.0 + (t - 5000.0) / 2000.0;
        let (x, y) = (v.x_of(t), v.sv_y(run_v, range));
        click(&mut v, x, y);
        assert!(v.svt.picked.is_some(), "the curve is picked");
        assert_eq!(v.svt.tab, 1, "its editor opens");
        draw(&mut v);
        assert_eq!(v.svt.handles.len(), 2);
        // The editor's end fields rewrite the curve, as one undo step.
        let svs = |v: &View| {
            greens(v)
                .iter()
                .map(|p| (p.time, p.sv()))
                .collect::<Vec<_>>()
        };
        let before = svs(&v);
        press(&mut v, Btn::Inc(Field::S(SF::ToSv)));
        assert_ne!(before, svs(&v));
        assert!(v.ed.undo());
        assert_eq!(svs(&v), before);
        // Clicking empty graph lets go of it.
        draw(&mut v);
        let g = v.layout.graph;
        let x = v.x_of(1500.0);
        click(&mut v, x, g[1] + g[3] - 6.0);
        draw(&mut v);
        assert!(v.svt.picked.is_none());
    }

    #[test]
    fn the_sv_tools_exclusive_settings_are_dropdowns() {
        let (mut v, ids) = lines_view();
        v.sel_line = Some(ids[0]);
        v.sel_extra = [ids[2]].into();
        press(&mut v, Btn::S(SAct::Tab(1)));
        draw(&mut v);
        // Open the shape list: it offers the shapes, picking one sets it and closes the list.
        click_btn(&mut v, Btn::S(SAct::Drop(0)));
        assert!(v.svt.drop.is_some());
        draw(&mut v);
        click_btn(&mut v, Btn::S(SAct::Shape(3)));
        assert!(v.svt.drop.is_none());
        assert!(matches!(v.svt.params.shape, Shape::Between(Curve::Sin)));
        // Writing volume only: the speed fields go and the volume ones come.
        draw(&mut v);
        click_btn(&mut v, Btn::S(SAct::Drop(1)));
        draw(&mut v);
        click_btn(&mut v, Btn::S(SAct::Write(1)));
        assert!(!v.svt.params.write_sv && v.svt.params.write_volume);
        draw(&mut v);
        assert!(
            v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::Edit(Field::S(SF::FromVol)))
        );
        assert!(
            !v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::Edit(Field::S(SF::FromSv)))
        );
        // The places list takes several; it stays open while they are toggled, Esc closes it.
        click_btn(&mut v, Btn::S(SAct::Drop(2)));
        draw(&mut v);
        click_btn(&mut v, Btn::S(SAct::Snaps));
        assert!(v.svt.drop.is_some() && v.svt.params.snaps);
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!(v.svt.drop.is_none());
        // A click elsewhere closes a list without doing anything else.
        click_btn(&mut v, Btn::S(SAct::Drop(1)));
        draw(&mut v);
        click(&mut v, 300.0, 470.0);
        assert!(v.svt.drop.is_none());
    }

    #[test]
    fn the_manual_opens_from_the_help_menu_scrolls_and_shows_every_chapter() {
        use crate::lang::{self, Lang};
        let mut v = view();
        assert!(menu::MENUS.iter().any(|m| {
            m.name == "Help"
                && m.items
                    .iter()
                    .any(|i| matches!(i, menu::Item::Do(Cmd::Manual)))
        }));
        press(&mut v, Btn::C(Cmd::Manual));
        assert_eq!(v.modal, Some(Modal::Manual));
        for language in [Lang::En, Lang::Ru] {
            lang::set(language);
            for i in 0..manual_text::COUNT {
                press(&mut v, Btn::Man(manual::ManAct::Chapter(i as u8)));
                draw(&mut v);
                assert_eq!(v.manual.scroll, 0, "a new chapter starts at the top");
            }
        }
        lang::set(Lang::En);
        // The long chapter scrolls, and not past its end or above its start.
        let nodes = manual_text::chapters()
            .iter()
            .position(|c| c.title == "Nodes")
            .unwrap();
        press(&mut v, Btn::Man(manual::ManAct::Chapter(nodes as u8)));
        draw(&mut v);
        v.wheel(-2, Keys::default());
        assert!(v.manual.scroll > 0);
        v.wheel(1000, Keys::default());
        assert_eq!(v.manual.scroll, 0);
        v.wheel(-1000, Keys::default());
        draw(&mut v);
        let end = v.manual.scroll;
        v.wheel(-5, Keys::default());
        assert_eq!(v.manual.scroll, end);
        // Esc closes it; a "try it" button closes it too and goes there.
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!(v.modal.is_none());
        press(&mut v, Btn::C(Cmd::Manual));
        press(&mut v, Btn::Man(manual::ManAct::Chapter(1)));
        press(&mut v, Btn::Man(manual::ManAct::Try));
        assert!(
            v.modal.is_none() && v.windowed(),
            "the timing window opened"
        );
    }

    #[test]
    fn every_sv_preset_sets_where_and_how_it_writes() {
        let mut v = view();
        press(&mut v, Btn::S(SAct::Tab(1)));
        for i in 0..curves::PRESET_COUNT {
            press(&mut v, Btn::S(SAct::Preset(i as u8)));
            let p = &v.svt.params;
            assert!(p.write_sv, "{i}");
            assert!(
                p.lines != p.hits,
                "{i}: written on lines or on notes, not both"
            );
        }
        press(&mut v, Btn::S(SAct::Preset(4)));
        assert!(matches!(
            v.svt.params.shape,
            crate::editor::svt::Shape::Between(crate::editor::sv_curves::Curve::Exp(n)) if n > 1.0
        ));
        press(&mut v, Btn::S(SAct::Preset(9)));
        assert!(v.svt.params.hits);
        // A number past the list does nothing.
        press(&mut v, Btn::S(SAct::Preset(200)));
        assert!(v.svt.params.hits);
        draw(&mut v);
    }

    #[test]
    fn the_sv_tool_applies_between_selected_lines_and_previews_first() {
        let (mut v, ids) = lines_view();
        v.sel_line = Some(ids[0]);
        v.sel_extra = [ids[2]].into();
        press(&mut v, Btn::S(SAct::Tab(1)));
        press(&mut v, Btn::S(SAct::Preset(1)));
        draw(&mut v);
        // The ghost shows what Apply would do and nothing has been written yet.
        let ghost = v.svt.ghost.as_ref().unwrap().result.as_ref().unwrap();
        assert_eq!(
            ghost.timing.iter().map(|p| p.time).collect::<Vec<_>>(),
            vec![999.0, 1999.0, 2999.0]
        );
        assert_eq!(greens(&v).len(), 4, "the map's own line at 4000 stays");
        press(&mut v, Btn::S(SAct::Apply));
        let g = greens(&v);
        assert_eq!(g.len(), 4);
        let mid = g
            .iter()
            .find(|p| p.time == 1999.0)
            .expect("beside the old line");
        assert!((mid.sv() - 2f64.sqrt()).abs() < 1e-6, "{}", mid.sv());
        assert!(v.ed.undo());
        assert_eq!(
            greens(&v).iter().find(|p| p.time == 2000.0).unwrap().sv(),
            1.5
        );
    }

    #[test]
    fn alt_adds_to_the_selected_dots_instead_of_scaling_them() {
        let (mut v, ids) = lines_view();
        v.sel_line = Some(ids[1]);
        v.sel_extra = [ids[2]].into();
        let range = v.graph_range();
        let (x, y) = (v.x_of(2000.0), v.sv_y(1.5, range));
        let drag = |v: &mut View, keys: Keys| {
            v.mouse_down(x, y, keys, None);
            v.mouse_move(x, y - 10.0, keys);
            v.mouse_up(x, y - 10.0, keys);
            let sv = |id| v.ed.chart.timing_point(id).unwrap().sv();
            (sv(ids[1]), sv(ids[2]))
        };
        let (a, b) = drag(&mut v, Keys::default());
        assert!(
            ((b / 2.0) - (a / 1.5)).abs() < 0.02,
            "scaled together: {a} {b}"
        );
        assert!(v.ed.undo());
        let alt = Keys {
            alt: true,
            ..Keys::default()
        };
        let (a, b) = drag(&mut v, alt);
        assert!(
            ((b - 2.0) - (a - 1.5)).abs() < 0.02,
            "moved by the same amount: {a} {b}"
        );
    }

    #[test]
    fn the_volume_view_edits_volume_and_leaves_the_speed() {
        let (mut v, ids) = lines_view();
        press(&mut v, Btn::S(SAct::VolumeView(true)));
        draw(&mut v);
        let line = v.ed.chart.timing_point(ids[1]).unwrap().clone();
        let (x, y) = (
            v.x_of(2000.0),
            v.val_y(f64::from(line.volume), v.graph_range()),
        );
        v.mouse_down(x, y, Keys::default(), None);
        v.mouse_move(x, y + 15.0, Keys::default());
        v.mouse_move(x, y + 30.0, Keys::default());
        v.mouse_up(x, y + 30.0, Keys::default());
        let now = v.ed.chart.timing_point(ids[1]).unwrap().clone();
        assert!(
            now.volume < line.volume,
            "{} -> {}",
            line.volume,
            now.volume
        );
        assert_eq!(now.sv(), line.sv());
        assert_eq!(now.time, line.time);
        assert!(v.ed.undo());
        assert_eq!(v.ed.chart.timing_point(ids[1]).unwrap().volume, line.volume);
        draw(&mut v);
    }

    #[test]
    fn a_number_of_the_sv_tool_is_typed_and_stepped() {
        let mut v = view();
        v.run(Cmd::Mode(Mode::Timing), None);
        press(&mut v, Btn::S(SAct::Tab(1)));
        draw(&mut v);
        press(&mut v, Btn::Edit(Field::S(SF::Offset)));
        for k in [KeyCode::Minus, KeyCode::Digit2, KeyCode::Enter] {
            v.key(k, false, Keys::default(), None);
        }
        assert_eq!(v.svt.params.offset, -2);
        press(&mut v, Btn::Inc(Field::S(SF::Offset)));
        assert_eq!(v.svt.params.offset, -1);
        press(&mut v, Btn::S(SAct::Shape(2)));
        press(&mut v, Btn::Inc(Field::S(SF::Exponent)));
        assert!(
            matches!(v.svt.params.shape, Shape::Between(Curve::Exp(n)) if (n - 0.6).abs() < 1e-9)
        );
        draw(&mut v);
    }

    /// A Timing-mode view with green lines at 1000, 2000 and 3000 ms, velocities 1.0, 1.5, 2.0.
    fn lines_view() -> (View, Vec<u64>) {
        let mut v = view();
        v.run(Cmd::Mode(Mode::Timing), None);
        let ids = [(1000.0, 1.0), (2000.0, 1.5), (3000.0, 2.0)]
            .iter()
            .map(|(t, sv)| v.ed.add_green(*t, *sv).unwrap())
            .collect();
        draw(&mut v);
        (v, ids)
    }

    #[test]
    fn a_box_in_the_graph_selects_lines_and_they_drag_together_as_one_undo() {
        let (mut v, ids) = lines_view();
        let g = v.layout.graph;
        // A box around all three dots.
        let (a, b) = (
            (v.x_of(900.0), g[1] + 4.0),
            (v.x_of(3100.0), g[1] + g[3] - 4.0),
        );
        v.mouse_down(a.0, a.1, Keys::default(), None);
        v.mouse_move(b.0, b.1, Keys::default());
        draw(&mut v);
        v.mouse_up(b.0, b.1, Keys::default());
        let mut got = v.selected_lines();
        got.sort_unstable();
        for id in &ids {
            assert!(got.contains(id), "{got:?}");
        }
        draw(&mut v);
        // Drag the middle one right and up: every selected line follows, in one step.
        let range = v.graph_range();
        let mid = v.ed.chart.timing_point(ids[1]).unwrap().clone();
        let (px, py) = (v.x_of(mid.time), v.sv_y(mid.sv(), range));
        let t0: Vec<f64> = ids
            .iter()
            .map(|i| v.ed.chart.timing_point(*i).unwrap().time)
            .collect();
        let sv0: Vec<f64> = ids
            .iter()
            .map(|i| v.ed.chart.timing_point(*i).unwrap().sv())
            .collect();
        v.mouse_down(px, py, Keys::default(), None);
        for i in 1..=5 {
            v.mouse_move(px + 5.0 * i as f32, py - 4.0 * i as f32, Keys::default());
        }
        v.mouse_up(px + 25.0, py - 20.0, Keys::default());
        for (i, id) in ids.iter().enumerate() {
            let p = v.ed.chart.timing_point(*id).unwrap();
            assert!(p.time > t0[i], "line {i} moved later");
            assert!(p.sv() > sv0[i], "line {i} got faster");
        }
        assert!(v.ed.undo());
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(v.ed.chart.timing_point(*id).unwrap().time, t0[i]);
        }
        assert!(matches!(v.drag, Drag::None) && v.g_frozen.is_none());
    }

    #[test]
    fn shift_click_adds_to_the_selection_and_the_tools_set_scale_and_ramp() {
        let (mut v, ids) = lines_view();
        let range = v.graph_range();
        let at = |v: &View, id: u64| {
            let p = v.ed.chart.timing_point(id).unwrap();
            (v.x_of(p.time), v.sv_y(p.sv(), range))
        };
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        // (A plain click on a dot of a curve would pick the whole curve; Shift takes single lines.)
        for id in &ids {
            let (x, y) = at(&v, *id);
            v.mouse_down(x, y, shift, None);
            v.mouse_up(x, y, shift);
        }
        assert_eq!(v.selected_lines().len(), 3);
        let c = draw(&mut v);
        assert!(!c.shapes.is_empty(), "the tools panel draws");
        let sv = |v: &View, i: usize| v.ed.chart.timing_point(ids[i]).unwrap().sv();
        // One typed speed and one volume for all of them; a red line among them keeps its BPM.
        let red =
            v.ed.chart
                .timing
                .iter()
                .find(|p| p.is_red())
                .unwrap()
                .clone();
        v.sel_extra.insert(red.id);
        let k = Keys::default();
        press(&mut v, Btn::Edit(Field::Sv));
        for key in [
            KeyCode::Digit1,
            KeyCode::Period,
            KeyCode::Digit5,
            KeyCode::Enter,
        ] {
            v.key(key, false, k, None);
        }
        press(&mut v, Btn::Edit(Field::Volume));
        for key in [KeyCode::Digit3, KeyCode::Digit5, KeyCode::Enter] {
            v.key(key, false, k, None);
        }
        assert!((0..3).all(|i| (sv(&v, i) - 1.5).abs() < 1e-9));
        let vol = |v: &View, i: usize| v.ed.chart.timing_point(ids[i]).unwrap().volume;
        assert!((0..3).all(|i| vol(&v, i) == 35));
        let now = v.ed.chart.timing_point(red.id).unwrap();
        assert_eq!((now.beat_length, now.volume), (red.beat_length, 35));
        v.sel_extra.remove(&red.id);
        press(&mut v, Btn::Inc(Field::Volume));
        assert!((0..3).all(|i| vol(&v, i) == 40));
        draw(&mut v);
        assert!(v.buttons.iter().any(|(_, b)| *b == Btn::Kiai));
        // The ramps and multiplying live in the SV tool, one press away.
        press(&mut v, Btn::S(SAct::Tab(1)));
        assert_eq!(v.svt.tab, 1);
        press(&mut v, Btn::T(TAct::Copy));
        v.ed.time = 20000.0;
        press(&mut v, Btn::T(TAct::Paste));
        assert_eq!(v.ed.chart.timing.iter().filter(|p| !p.is_red()).count(), 7);
        press(&mut v, Btn::T(TAct::Delete));
        assert_eq!(v.ed.chart.timing.iter().filter(|p| !p.is_red()).count(), 4);
        assert!(v.selected_lines().is_empty());
    }

    #[test]
    fn keys_step_the_playhead_change_the_snap_and_ask_before_leaving_unsaved_work() {
        let mut v = view();
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        v.ed.time = 1000.0;
        v.key(KeyCode::ArrowRight, false, Keys::default(), None);
        assert_eq!(v.ed.time, 1125.0);
        // Shift takes four snap steps at once.
        v.key(KeyCode::ArrowRight, false, shift, None);
        assert_eq!(v.ed.time, 1625.0);
        v.key(KeyCode::Digit5, false, shift, None);
        assert_eq!(v.ed.snap, 5);
        // Up and Down go between timing lines, not snaps.
        v.ed.time = 0.0;
        v.key(KeyCode::ArrowDown, false, Keys::default(), None);
        assert!(v.ed.time > 0.0, "the next line");
        // Make a change and try to leave.
        v.ed.place_hit(3000.0, false);
        assert!(v.ed.modified());
        // The first Esc only lets go of the placed note's selection.
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!(v.ed.selection.is_empty() && v.modal.is_none());
        assert!(matches!(
            v.key(KeyCode::Escape, false, Keys::default(), None),
            KeyResult::Handled
        ));
        assert_eq!(v.modal, Some(Modal::Leave));
        // Esc on the question keeps editing; the answer to leave anyway leaves.
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!(v.modal.is_none() && !v.exit);
        v.key(KeyCode::Escape, false, Keys::default(), None);
        press(&mut v, Btn::C(Cmd::LeaveDiscard));
        assert!(v.take_exit());
        // Saving first also leaves.
        let mut w = view();
        w.ed.place_hit(3000.0, false);
        w.ed.select_none();
        w.key(KeyCode::Escape, false, Keys::default(), None);
        press(&mut w, Btn::C(Cmd::LeaveSave));
        assert!(w.take_exit() && !w.ed.modified(), "{}", w.status);
        // A clean map leaves at once.
        let mut z = view();
        assert!(matches!(
            z.key(KeyCode::Escape, false, Keys::default(), None),
            KeyResult::Exit
        ));
    }

    #[test]
    fn a_value_can_be_typed_into_a_timing_line() {
        let mut v = view();
        draw(&mut v);
        v.sel_line = Some(v.ed.chart.timing[0].id);
        v.press(Btn::Edit(Field::Bpm), Keys::default(), None);
        for k in [KeyCode::Digit1, KeyCode::Digit8, KeyCode::Digit0] {
            v.key(k, false, Keys::default(), None);
        }
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert_eq!(v.ed.chart.timing[0].bpm(), Some(180.0));
        // Not allowed: a zero velocity.
        v.sel_line = Some(v.ed.chart.timing[1].id);
        v.press(Btn::Edit(Field::Sv), Keys::default(), None);
        v.key(KeyCode::Digit0, false, Keys::default(), None);
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert_eq!(v.ed.chart.timing[1].sv(), 2.0);
    }

    fn press(v: &mut View, b: Btn) {
        v.press(b, Keys::default(), None);
    }

    #[test]
    fn a_snap_preset_limits_the_wheel_and_the_snap_follows_to_its_nearest() {
        use super::snap::SnapAct;
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        let mut v = view();
        v.ed.snap = 4;
        // Make 1/3 1/6 1/12 through the popover.
        press(&mut v, Btn::Snap(SnapAct::Open));
        assert!(v.snap_pop.is_some());
        press(&mut v, Btn::Snap(SnapAct::New));
        for d in [12, 3, 6] {
            press(&mut v, Btn::Snap(SnapAct::Draft(d)));
        }
        press(&mut v, Btn::Snap(SnapAct::Create));
        assert_eq!(v.snap_presets.len(), 1);
        assert_eq!(v.snap_presets[0].name, "1/3 1/6 1/12");
        assert_eq!(v.snap_active, Some(0));
        assert!(v.snap_dirty);
        assert_eq!(v.ed.snap, 3, "4 is not in it: the nearest is 3");
        v.wheel(1, ctrl);
        assert_eq!(v.ed.snap, 6);
        v.wheel(5, ctrl);
        assert_eq!(v.ed.snap, 12, "stops at its finest");
        v.wheel(-1, ctrl);
        v.wheel(-1, ctrl);
        v.wheel(-1, ctrl);
        assert_eq!(v.ed.snap, 3, "and at its coarsest");
        // Back to All: the full list again.
        press(&mut v, Btn::Snap(SnapAct::All));
        v.wheel(1, ctrl);
        assert_eq!(v.ed.snap, 4);
        // Deleting asks first: Delete once, then Keep it, and the preset stays.
        press(&mut v, Btn::Snap(SnapAct::Preset(0)));
        if v.snap_pop.is_none() {
            press(&mut v, Btn::Snap(SnapAct::Open));
        }
        press(&mut v, Btn::Snap(SnapAct::Delete));
        assert_eq!(v.snap_presets.len(), 1, "one press only asks");
        assert!(v.snap_pop.as_ref().is_some_and(|p| p.deleting));
        press(&mut v, Btn::Snap(SnapAct::Cancel));
        press(&mut v, Btn::Snap(SnapAct::Delete));
        assert_eq!(v.snap_presets.len(), 1, "Keep it disarmed the first press");
        // A second press deletes it, and the preset in use falls back to All.
        press(&mut v, Btn::Snap(SnapAct::Delete));
        assert!(v.snap_presets.is_empty());
        assert_eq!(v.snap_active, None);
        // What the config holds loads back, a name that is gone means All.
        v.set_snap_presets(&["1,2,4,8|Basic".to_string()], "Basic");
        assert_eq!(v.snap_active, Some(0));
        assert_eq!(
            v.snap_config(),
            (vec!["1,2,4,8|Basic".to_string()], "Basic".to_string())
        );
        v.set_snap_presets(&["1,2,4,8|Basic".to_string()], "Gone");
        assert_eq!(v.snap_active, None);
    }

    #[test]
    fn the_snap_popover_closes_on_esc_and_outside_clicks_and_leaves_keys_alone() {
        use super::snap::SnapAct;
        let mut v = view();
        // Closed, Esc is not its business.
        assert!(v.snap_pop.is_none());
        press(&mut v, Btn::Snap(SnapAct::Open));
        draw(&mut v);
        assert!(
            v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::Snap(SnapAct::Div(4))),
            "the snaps are offered"
        );
        let [px, py, pw, ph] = v.snap_pop.as_ref().unwrap().rect;
        assert!(pw > 0.0 && ph > 0.0);
        // A click on a bare spot of the popover keeps it open.
        click(&mut v, px + pw - 2.0, py + ph - 2.0);
        assert!(v.snap_pop.is_some());
        // Picking a division directly works and keeps it open.
        let r = v
            .buttons
            .iter()
            .find(|(_, b)| *b == Btn::Snap(SnapAct::Div(8)))
            .unwrap()
            .0;
        click(&mut v, r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        assert_eq!(v.ed.snap, 8);
        assert!(v.snap_pop.is_some());
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!(v.snap_pop.is_none(), "Esc closes it");
        press(&mut v, Btn::Snap(SnapAct::Open));
        click(&mut v, 5.0, 470.0);
        assert!(v.snap_pop.is_none(), "so does a click outside");
        // Closed, the number keys still change the snap.
        v.key(
            KeyCode::Digit3,
            false,
            Keys {
                shift: true,
                ..Keys::default()
            },
            None,
        );
        assert_eq!(v.ed.snap, 3);
    }

    #[test]
    fn the_gimmick_panel_applies_previews_and_cancels() {
        let mut v = view();
        press(&mut v, Btn::C(Cmd::Mode(Mode::Gimmicks)));
        assert_eq!(v.mode, Mode::Gimmicks);
        v.ed.time = 4000.0;
        let lines = v.ed.chart.timing.len();
        press(&mut v, Btn::GTool(GimmickTool::FakeNote));
        press(&mut v, Btn::GApply(Target::Playhead(true)));
        assert!(v.ed.chart.timing.len() > lines, "{}", v.status);
        assert!(!v.g_pending);
        assert!(v.ed.undo());
        // A preview can be cancelled, and kept.
        press(&mut v, Btn::GPreview);
        assert!(v.g_pending);
        press(&mut v, Btn::GCancel);
        assert_eq!(v.ed.chart.timing.len(), lines);
        press(&mut v, Btn::GPreview);
        press(&mut v, Btn::GKeep);
        assert!(!v.g_pending && v.ed.chart.timing.len() > lines);
        draw(&mut v);
    }

    #[test]
    fn the_panels_numbers_and_switches_change_what_a_tool_writes() {
        let mut v = view();
        press(&mut v, Btn::GStep(GParam::GimmickBpm, 1));
        assert_eq!(v.ed.gimmick.gimmick_bpm, 61_000.0);
        press(&mut v, Btn::GStep(GParam::KatSpacing, 1));
        assert_eq!(
            (v.ed.gimmick.kat_spacing1_ms, v.ed.gimmick.kat_spacing2_ms),
            (2, 4)
        );
        press(&mut v, Btn::GFlag(GFlag::Hide));
        assert!(!v.ed.gimmick.hide_note);
    }

    #[test]
    fn several_keys_are_picked_moved_copied_eased_and_deleted_together() {
        use crate::tko::track::Ease;
        let mut v = view();
        press(&mut v, Btn::GPage(2));
        draw(&mut v);
        press(&mut v, Btn::K(KAct::MakeTko));
        press(&mut v, Btn::K(KAct::Prop(3)));
        draw(&mut v);
        let g = v.layout.graph;
        let track = |v: &View| v.ed.track_of(v.subject()).unwrap().keys.clone();
        // Four keys, one click each.
        for x in [300.0, 380.0, 460.0, 540.0] {
            click(&mut v, x, g[1] + 30.0);
        }
        assert_eq!(track(&v).len(), 4);
        draw(&mut v);
        // A box over the first three picks them; the fourth stays out.
        let k = Keys::default();
        v.mouse_down(290.0, g[1] + 5.0, k, None);
        v.mouse_move(470.0, g[3] + g[1] - 5.0, k);
        draw(&mut v);
        v.mouse_up(470.0, g[3] + g[1] - 5.0, k);
        assert_eq!(v.picked_keys(), [0, 1, 2], "{}", v.status);
        // Shift+click takes one out, and back in.
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        let at = |v: &View, i: usize| {
            let key = track(v)[i];
            (v.x_of(key.t), v.key_y(key.v, v.key_range()))
        };
        let (x1, y1) = at(&v, 1);
        v.mouse_down(x1, y1, shift, None);
        v.mouse_up(x1, y1, shift);
        assert_eq!(v.picked_keys(), [0, 2]);
        v.mouse_down(x1, y1, shift, None);
        v.mouse_up(x1, y1, shift);
        assert_eq!(v.picked_keys(), [0, 1, 2]);
        // Dragging one moves all three by as much, as one undo step.
        let before = track(&v);
        let (x0, y0) = at(&v, 0);
        v.mouse_down(x0, y0, k, None);
        v.mouse_move(x0 + 30.0, y0, k);
        v.mouse_move(x0 + 60.0, y0, k);
        v.mouse_up(x0 + 60.0, y0, k);
        let after = track(&v);
        assert_eq!(after.len(), 4);
        let dt = after[0].t - before[0].t;
        assert!(dt > 0.0);
        for i in 0..3 {
            assert!((after[i].t - before[i].t - dt).abs() < 1e-6, "{after:?}");
        }
        assert_eq!(after[3].t, before[3].t, "the key not picked stays");
        assert_eq!(v.picked_keys(), [0, 1, 2], "still picked after the move");
        assert!(v.ed.undo());
        assert_eq!(track(&v), before);
        v.pick_keys(vec![0, 1, 2], Some(0));
        // A click on one of them (no drag) picks it alone.
        v.mouse_down(x1, y1, k, None);
        v.mouse_up(x1, y1, k);
        assert_eq!(v.picked_keys(), [1]);
        // Ctrl+drag lays copies and leaves the originals.
        v.pick_keys(vec![0, 1], Some(0));
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        v.mouse_down(x0, y0, ctrl, None);
        v.mouse_move(x0 + 400.0, y0, ctrl);
        v.mouse_up(x0 + 400.0, y0, ctrl);
        assert_eq!(track(&v).len(), 6, "{:?}", track(&v));
        assert_eq!(v.picked_keys().len(), 2, "the copies are picked");
        assert!(v.ed.undo());
        assert_eq!(track(&v), before);
        // Ctrl+click takes a key in.
        v.pick_keys(vec![0], Some(0));
        let (x3, y3) = at(&v, 3);
        v.mouse_down(x3, y3, ctrl, None);
        v.mouse_up(x3, y3, ctrl);
        assert_eq!(v.picked_keys(), [0, 3]);
        // The ease picked goes on every key picked.
        let cubic = Ease::ALL.iter().position(|e| *e == Ease::CubicOut).unwrap() as u8;
        press(&mut v, Btn::K(KAct::SetEase(cubic)));
        let eases: Vec<Ease> = track(&v).iter().map(|k| k.ease).collect();
        assert_eq!(eases[0], Ease::CubicOut);
        assert_eq!(eases[3], Ease::CubicOut);
        assert_eq!(eases[1], before[1].ease);
        // Ctrl+C / Ctrl+V lay both at the playhead, as far apart, and pick them.
        v.run(Cmd::CopyNotes, None);
        v.ed.time = 8000.0;
        v.run(Cmd::Paste, None);
        let now = track(&v);
        assert_eq!(now.len(), 6, "{now:?}");
        let laid: Vec<f64> = v.picked_keys().iter().map(|&i| now[i].t).collect();
        let at0 = v.ed.snapped(8000.0);
        assert_eq!(laid, [at0, at0 + (before[3].t - before[0].t)]);
        // Ctrl+A picks every key of the track; Delete removes them all as one step.
        v.run(Cmd::SelectAll, None);
        assert_eq!(v.picked_keys().len(), 6);
        v.run(Cmd::Delete, None);
        assert!(v.ed.track_of(v.subject()).is_none_or(|t| t.is_empty()));
        assert!(v.ed.undo());
        assert_eq!(track(&v).len(), 6);
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn a_keys_ease_is_picked_from_a_list_not_cycled() {
        use crate::tko::track::Ease;
        let mut v = view();
        press(&mut v, Btn::GPage(2));
        draw(&mut v);
        press(&mut v, Btn::K(KAct::MakeTko));
        press(&mut v, Btn::K(KAct::Prop(3)));
        draw(&mut v);
        let g = v.layout.graph;
        click(&mut v, 300.0, g[1] + 20.0);
        click(&mut v, 500.0, g[1] + 50.0);
        let keys = v.ed.track_of(v.subject()).unwrap().keys.clone();
        assert_eq!(v.k_sel, Some(1));
        // Ease opens a list of every ease, Step too.
        draw(&mut v);
        press(&mut v, Btn::K(KAct::Ease));
        assert!(
            v.fx_drop.is_some_and(|d| d.0 == clips::KEY_EASE_DROP),
            "Ease opens a list"
        );
        draw(&mut v);
        let offered: Vec<u8> = v
            .buttons
            .iter()
            .filter_map(|(_, b)| match b {
                Btn::K(KAct::SetEase(i)) => Some(*i),
                _ => None,
            })
            .collect();
        assert_eq!(offered.len(), Ease::ALL.len(), "every ease, once");
        assert_eq!(
            v.ed.track_of(v.subject()).unwrap().keys[1].ease,
            keys[1].ease,
            "opening the list changes nothing"
        );
        let cubic = Ease::ALL.iter().position(|e| *e == Ease::CubicOut).unwrap() as u8;
        let r = v
            .buttons
            .iter()
            .find(|(_, b)| *b == Btn::K(KAct::SetEase(cubic)))
            .unwrap()
            .0;
        click(&mut v, r[0] + 3.0, r[1] + 3.0);
        assert!(v.fx_drop.is_none(), "it closes");
        assert_eq!(
            v.ed.track_of(v.subject()).unwrap().keys[1].ease,
            Ease::CubicOut
        );
        // Pressing Ease again with the list open closes it.
        draw(&mut v);
        let r = v
            .buttons
            .iter()
            .find(|(_, b)| *b == Btn::K(KAct::Ease))
            .unwrap()
            .0;
        click(&mut v, r[0] + 3.0, r[1] + 3.0);
        assert!(v.fx_drop.is_some());
        draw(&mut v);
        click(&mut v, r[0] + 3.0, r[1] + 3.0);
        assert!(v.fx_drop.is_none(), "a second press closes it");
        // With no key picked, the ease picked is the next key's.
        v.k_sel = None;
        let step = Ease::ALL.iter().position(|e| *e == Ease::Step).unwrap() as u8;
        press(&mut v, Btn::K(KAct::SetEase(step)));
        assert_eq!(v.k_ease, Ease::Step);
        press(&mut v, Btn::K(KAct::KeyHere));
        assert!(
            v.ed.track_of(v.subject())
                .unwrap()
                .keys
                .iter()
                .any(|k| k.ease == Ease::Step)
        );
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn the_keyframe_page_makes_a_tko_and_keys_a_track() {
        use crate::editor::keyframes::Subject;
        use crate::tko::gimmick::FieldProp;
        use crate::tko::track::Ease;
        let mut v = view();
        press(&mut v, Btn::GPage(2));
        assert_eq!(v.mode, Mode::Effects);
        draw(&mut v);
        assert!(!v.ed.is_tko());
        // A click on a plain chart's graph still means a green line, not a key.
        press(&mut v, Btn::K(KAct::MakeTko));
        assert!(v.ed.is_tko(), "{}", v.status);
        assert!(v.ed.path.extension().is_some_and(|e| e == "tko"));
        press(&mut v, Btn::K(KAct::Prop(3)));
        assert_eq!(v.subject(), Subject::Field(FieldProp::Zoom));
        draw(&mut v);
        // Click the graph twice: two keys on the zoom track.
        let g = v.layout.graph;
        click(&mut v, 300.0, g[1] + 20.0);
        click(&mut v, 500.0, g[1] + 50.0);
        let keys = v.ed.track_of(v.subject()).unwrap().keys.clone();
        assert_eq!(keys.len(), 2);
        assert!(keys[0].t < keys[1].t);
        assert_eq!(v.k_sel, Some(1));
        // Drag the second key: one undo step.
        v.mouse_down(500.0, g[1] + 50.0, Keys::default(), None);
        v.mouse_move(560.0, g[1] + 30.0, Keys::default());
        v.mouse_up(560.0, g[1] + 30.0, Keys::default());
        let moved = v.ed.track_of(v.subject()).unwrap().keys[1];
        assert!(moved.t > keys[1].t);
        assert!(v.ed.undo());
        assert_eq!(v.ed.track_of(v.subject()).unwrap().keys[1].t, keys[1].t);
        // The easing of the selected key (from the list, see the test below), then its value,
        // then deleting it.
        let cubic = Ease::ALL.iter().position(|e| *e == Ease::CubicOut).unwrap() as u8;
        press(&mut v, Btn::K(KAct::SetEase(cubic)));
        assert_eq!(
            v.ed.track_of(v.subject()).unwrap().keys[1].ease,
            Ease::CubicOut
        );
        press(&mut v, Btn::Inc(Field::Key(KF::Value)));
        assert!(v.ed.track_of(v.subject()).unwrap().keys[1].v > keys[1].v);
        // Its value typed, and Enter puts it in.
        draw(&mut v);
        press(&mut v, Btn::Edit(Field::Key(KF::Value)));
        for k in [
            KeyCode::Digit1,
            KeyCode::Period,
            KeyCode::Digit2,
            KeyCode::Digit5,
        ] {
            v.key(k, false, Keys::default(), None);
        }
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert_eq!(v.ed.track_of(v.subject()).unwrap().keys[1].v, 1.25);
        // Ctrl+C / Ctrl+V lay a copy of it at the playhead.
        v.run(Cmd::CopyNotes, None);
        v.ed.time = 4000.0;
        v.run(Cmd::Paste, None);
        let now = v.ed.track_of(v.subject()).unwrap().keys.clone();
        assert_eq!(now.len(), 3, "{now:?}");
        assert!(
            now.iter()
                .any(|k| (k.t - v.ed.snapped(4000.0)).abs() < 1e-6 && k.v == 1.25)
        );
        assert!(v.ed.undo(), "one undo step");
        v.k_sel = Some(1);
        press(&mut v, Btn::K(KAct::DeleteKey));
        assert_eq!(v.ed.track_of(v.subject()).unwrap().keys.len(), 1);
        // Right-click deletes too. A group needs notes selected first.
        let (kx, ky) = {
            let r = v.key_range();
            (
                v.x_of(v.ed.track_of(v.subject()).unwrap().keys[0].t),
                v.key_y(v.ed.track_of(v.subject()).unwrap().keys[0].v, r),
            )
        };
        v.right_click(kx, ky);
        assert!(v.ed.track_of(v.subject()).is_none_or(|t| t.is_empty()));
        press(&mut v, Btn::K(KAct::NewGroup));
        assert!(v.status.contains("select"), "{}", v.status);
        v.ed.select_all();
        press(&mut v, Btn::K(KAct::NewGroup));
        assert!(!v.k_field);
        draw(&mut v);
        press(&mut v, Btn::K(KAct::KeyHere));
        assert_eq!(v.ed.track_of(v.subject()).unwrap().keys.len(), 1);
        // The preview still builds from the chart with its gimmick.
        draw(&mut v);
        assert!(v.game.is_some(), "{:?}", v.game_err);
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn a_wall_without_notes_says_why_and_writes_nothing() {
        let mut v = view();
        v.ed.chart.objects.clear();
        press(&mut v, Btn::GTool(GimmickTool::AntiBarline));
        let lines = v.ed.chart.timing.len();
        press(&mut v, Btn::GApply(Target::Selection));
        assert_eq!(v.ed.chart.timing.len(), lines);
        assert!(v.status.contains("no notes"), "{}", v.status);
    }

    #[test]
    fn the_wheel_steps_zooms_and_changes_the_snap() {
        let mut v = view();
        v.ed.time = 1000.0;
        v.wheel(-1, Keys::default());
        v.land_seek();
        assert_eq!(v.ed.time, 1125.0);
        let before = v.ms_per_px;
        let alt = Keys {
            alt: true,
            ..Keys::default()
        };
        // Away from the timeline Alt+wheel is the game's volume, as in osu!.
        v.mouse = (v.layout.preview[0] + 4.0, v.layout.preview[1] + 4.0);
        assert!(!v.wheel(1, alt), "the game's");
        assert_eq!(v.ms_per_px, before);
        let [tx, ty, tw, th] = v.layout.timeline;
        v.mouse = (tx + tw / 2.0, ty + th / 2.0);
        assert!(v.wheel(1, alt));
        assert!(v.ms_per_px < before, "Alt+wheel zooms");
        v.wheel(
            1,
            Keys {
                ctrl: true,
                ..Keys::default()
            },
        );
        assert_eq!(v.ed.snap, 5, "Ctrl+wheel changes the snap");
        v.ed.snap = 4;
        v.ed.time = 1000.0;
        v.wheel(
            -1,
            Keys {
                shift: true,
                ..Keys::default()
            },
        );
        v.land_seek();
        assert_eq!(v.ed.time, 1500.0, "Shift+wheel takes four steps");
        // Ctrl+Alt+wheel changes the tool.
        v.ed.tool = Tool::Note;
        v.wheel(
            -1,
            Keys {
                ctrl: true,
                alt: true,
                ..Keys::default()
            },
        );
        assert_eq!(v.ed.tool, Tool::Roll);
    }

    #[test]
    fn a_notch_while_playing_goes_on_from_the_last_target() {
        // Back one step from 1000, then 100 ms on the music has carried it to 1100.
        assert_eq!(wheel_base(875.0, 100.0, 1.0, 975.0), Some(875.0));
        // Slow playback moves less.
        assert_eq!(wheel_base(875.0, 200.0, 0.5, 975.0), Some(875.0));
        // Moved elsewhere meanwhile, or too long ago: from the playhead.
        assert_eq!(wheel_base(875.0, 100.0, 1.0, 5000.0), None);
        assert_eq!(wheel_base(875.0, 900.0, 1.0, 1775.0), None);
    }

    #[test]
    fn wheel_notches_while_playing_move_back_though_the_music_runs_on() {
        let mut v = view();
        v.ed.snap = 1;
        v.ed.time = 10_000.0;
        v.playing = Some((Instant::now(), 10_000.0));
        v.follow(false);
        v.wheel(-1, Keys::default());
        let first = v.ed.time;
        let step = first - 10_000.0;
        assert!(step > 300.0, "{step}");
        // Notches up go back; the music runs on 200 ms between them, which must not eat the step.
        v.wheel(1, Keys::default());
        let back = v.ed.time;
        std::thread::sleep(std::time::Duration::from_millis(200));
        v.update(Instant::now(), None);
        v.wheel(1, Keys::default());
        assert_eq!(
            v.ed.time,
            back - step,
            "a whole step back from the last target"
        );
    }

    #[test]
    fn a_forward_notch_while_playing_never_lands_before_the_playhead() {
        let mut v = view();
        v.ed.snap = 1;
        v.ed.time = 10_000.0;
        v.playing = Some((Instant::now(), 10_000.0));
        v.follow(false);
        v.wheel(1, Keys::default());
        std::thread::sleep(std::time::Duration::from_millis(200));
        v.update(Instant::now(), None);
        let live = v.ed.time;
        v.wheel(-1, Keys::default());
        assert!(v.ed.time >= live, "{} < {live}", v.ed.time);
    }

    #[test]
    fn the_wheel_glides_the_playhead_and_quick_notches_add_up() {
        let mut v = view();
        v.ed.snap = 4;
        v.ed.time = 1000.0;
        let t0 = Instant::now();
        v.wheel(-1, Keys::default());
        v.wheel(-1, Keys::default());
        assert_eq!(v.ed.time, 1000.0, "not a jump");
        let mut last = 1000.0;
        for i in 1..=40 {
            v.update(t0 + std::time::Duration::from_millis(8 * i), None);
            assert!(v.ed.time >= last && v.ed.time <= 1250.0, "{}", v.ed.time);
            last = v.ed.time;
            if i == 6 {
                assert!(
                    v.ed.time > 1100.0 && v.ed.time < 1250.0,
                    "on its way: {}",
                    v.ed.time
                );
            }
        }
        assert_eq!(v.ed.time, 1250.0, "two steps, landed on the grid");
        // Off screen, the view glides along to bring it back a third in.
        let w = v.timeline_w() as f64 * v.ms_per_px;
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        v.wheel(-20, shift);
        v.wheel(-20, shift);
        let to = v.seek_to.unwrap();
        assert!(to > v.view_start + w, "{to}");
        for i in 41..=120 {
            v.update(t0 + std::time::Duration::from_millis(8 * i), None);
        }
        assert_eq!(v.ed.time, to);
        assert!((v.view_start - (to - w * 0.3)).abs() < 1.0);
        // Anything done mid-glide happens where it was going.
        v.wheel(1, Keys::default());
        let back = v.seek_to.unwrap();
        v.key(KeyCode::KeyZ, false, Keys::default(), None);
        assert!(v.seek_to.is_none());
        assert_ne!(v.ed.time, back, "Z went on from the landed playhead");
        v.ed.time = 1000.0;
        v.wheel(-1, Keys::default());
        v.right_click(0.0, 0.0);
        assert_eq!(v.ed.time, 1125.0);
    }

    #[test]
    fn a_right_click_on_a_selected_note_deletes_the_whole_selection() {
        let mut v = view();
        let ids: Vec<u64> = v.ed.chart.objects.iter().map(|o| o.id).collect();
        let n = ids.len();
        assert!(n >= 4);
        v.ed.selection = [ids[0], ids[1], ids[2]].into();
        // On a note that isn't selected: only that one goes.
        let other = v.ed.chart.object(ids[3]).unwrap().time;
        v.view_start = other - 500.0;
        v.right_click(v.x_of(other), lane_y(&v));
        assert_eq!(v.ed.chart.objects.len(), n - 1);
        assert!(v.ed.chart.object(ids[0]).is_some());
        // On a selected one: all of them, in one undo step.
        v.ed.selection = [ids[0], ids[1], ids[2]].into();
        let at = v.ed.chart.object(ids[1]).unwrap().time;
        v.view_start = at - 500.0;
        v.right_click(v.x_of(at), lane_y(&v));
        assert_eq!(v.ed.chart.objects.len(), n - 4);
        assert!(v.ed.undo());
        assert_eq!(v.ed.chart.objects.len(), n - 1);
    }

    #[test]
    fn with_left_pan_on_a_left_drag_on_empty_timeline_pans_and_a_click_seeks() {
        let mut v = view();
        v.ed.tool = Tool::Select;
        v.view_start = 30000.0;
        let y = lane_y(&v);
        let x = v.x_of(30500.0);
        // Off, a drag draws a box: the view stays.
        v.mouse_down(x, y, Keys::default(), None);
        v.mouse_move(x - 50.0, y, Keys::default());
        v.mouse_up(x - 50.0, y, Keys::default());
        assert_eq!(v.view_start, 30000.0);
        // On, the timeline follows the pointer.
        press(&mut v, Btn::C(Cmd::LeftPan));
        assert!(v.left_pan);
        v.mouse_down(x, y, Keys::default(), None);
        v.mouse_move(x - 50.0, y, Keys::default());
        v.mouse_up(x - 50.0, y, Keys::default());
        assert_eq!(v.view_start, 30000.0 + 50.0 * v.ms_per_px);
        // A click without a drag still puts the playhead there.
        let x = v.x_of(31000.0);
        v.mouse_down(x, y, Keys::default(), None);
        v.mouse_up(x, y, Keys::default());
        assert!((v.ed.time - 31000.0).abs() < 200.0, "{}", v.ed.time);
        // Ctrl+drag still selects a box.
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        let start = v.view_start;
        v.mouse_down(x, y, ctrl, None);
        v.mouse_move(x - 50.0, y, ctrl);
        assert!(matches!(v.drag, Drag::Box { .. }));
        v.mouse_up(x - 50.0, y, ctrl);
        assert_eq!(v.view_start, start);
    }

    use crate::tko::graph::Kind;

    /// A view of a `.tko` map on the Nodes page.
    fn nodes_view() -> View {
        let mut v = view();
        press(&mut v, Btn::GPage(2));
        press(&mut v, Btn::K(KAct::MakeTko));
        press(&mut v, Btn::GPage(3));
        draw(&mut v);
        v
    }

    fn clips_view() -> View {
        let mut v = view();
        press(&mut v, Btn::C(Cmd::Mode(Mode::Effects)));
        assert_eq!(v.g_page, 4, "Effects opens on the clips");
        press(&mut v, Btn::K(KAct::MakeTko));
        draw(&mut v);
        v
    }

    #[test]
    fn many_moving_groups_stay_on_one_line_and_the_page_fits() {
        use motion::MAct;
        let mut v = clips_view();
        press(&mut v, Btn::GPage(motion::PAGE));
        // One group of one note each, 40 of them, all flying in.
        let first = v.ed.chart.objects[0].clone();
        for i in 0..40u64 {
            let mut o = first.clone();
            o.id = 10_000 + i;
            o.time = 12_000.0 + i as f64 * 100.0;
            v.ed.chart.objects.push(o);
        }
        for i in 0..40u64 {
            v.ed.selection = [10_000 + i].into();
            press(&mut v, Btn::M(MAct::UseSelection));
        }
        let last = v.m_group.unwrap();
        draw(&mut v);
        let picks = |v: &View| -> Vec<(f32, usize)> {
            v.buttons
                .iter()
                .filter_map(|(r, b)| match b {
                    Btn::M(MAct::Pick(i)) => Some((r[1], *i)),
                    _ => None,
                })
                .collect()
        };
        let shown = picks(&v);
        assert!(shown.len() > 2 && shown.len() < 40, "{}", shown.len());
        assert!(
            shown.iter().all(|(y, _)| *y == shown[0].0),
            "the groups take one line"
        );
        assert!(
            shown.iter().any(|(_, i)| *i == last),
            "the group being shaped is in sight"
        );
        let [_, py, _, ph] = v.layout.inspector;
        assert!(
            v.buttons
                .iter()
                .filter(|(_, b)| matches!(b, Btn::M(_)))
                .all(|(r, _)| r[1] + r[3] / 2.0 <= py + ph),
            "nothing is drawn below the panel"
        );
        assert_eq!(v.m_page_most, 0.0, "the path tab fits the panel");
        assert!(v.buttons.iter().any(|(_, b)| *b == Btn::M(MAct::Pace(1))));
        // The arrows page back to the first groups and on again.
        for _ in 0..40 {
            press(&mut v, Btn::M(MAct::Groups(false)));
        }
        draw(&mut v);
        let start = picks(&v);
        assert_eq!(start[0].1, v.moving_groups()[0].0, "back at the start");
        press(&mut v, Btn::M(MAct::Groups(true)));
        draw(&mut v);
        let next = picks(&v);
        assert!(next[0].1 > start[start.len() - 1].1, "a page on");
        // The wheel over the row pages it too, and leaves the playhead alone.
        let [sx, sy, _, sh] = v.m_strip;
        v.mouse = (sx + 30.0, sy + sh / 2.0);
        v.wheel(1, Keys::default());
        draw(&mut v);
        assert!(picks(&v)[0].1 < next[0].1);
        assert_eq!(v.ed.time, 0.0);
    }

    #[test]
    fn a_moving_group_is_renamed_by_a_double_click_on_its_button() {
        use motion::MAct;
        let mut v = clips_view();
        press(&mut v, Btn::GPage(motion::PAGE));
        let ids: Vec<u64> = v.ed.chart.objects.iter().take(3).map(|o| o.id).collect();
        v.ed.selection = ids.into_iter().collect();
        press(&mut v, Btn::M(MAct::UseSelection));
        let name = |v: &View| v.ed.gimmick().unwrap().groups[0].name.clone();
        let old = name(&v);
        draw(&mut v);
        let chip = |v: &View| {
            v.buttons
                .iter()
                .find(|(_, b)| *b == Btn::M(MAct::Pick(0)))
                .map(|(r, _)| *r)
        };
        let r = chip(&v).expect("the group's button");
        assert!(
            v.tips
                .iter()
                .any(|(tr, t)| *tr == r && t.contains("Double-click to rename")),
            "its tip says how"
        );
        // One click picks it, and types nothing.
        click(&mut v, r[0] + 3.0, r[1] + 3.0);
        assert!(v.typing.is_none());
        // A second one soon after types its name, ready to be typed over.
        click(&mut v, r[0] + 3.0, r[1] + 3.0);
        assert_eq!(v.typing, Some((Field::GroupName(0), old.clone())));
        draw(&mut v);
        assert!(chip(&v).is_none(), "the box stands in its place");
        assert!(
            v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::Edit(Field::GroupName(0)))
        );
        v.type_text("Spin intro");
        key(&mut v, KeyCode::Enter);
        assert!(v.typing.is_none());
        assert_eq!(name(&v), "Spin intro");
        assert_eq!(v.status, "renamed to Spin intro");
        draw(&mut v);
        assert!(
            v.buttons.iter().any(|(_, b)| *b == Btn::M(MAct::Pick(0))),
            "the button is back, with its new name"
        );
        assert!(v.ed.undo(), "one undo step");
        assert_eq!(name(&v), old);
        // An empty name, or Esc, leaves it as it was.
        v.rename_group(0);
        v.type_text("   ");
        key(&mut v, KeyCode::Enter);
        assert_eq!(name(&v), old);
        v.rename_group(0);
        v.type_text("Nope");
        key(&mut v, KeyCode::Escape);
        assert_eq!(name(&v), old);
    }

    #[test]
    fn the_motion_page_deletes_the_group_it_shapes() {
        use motion::MAct;
        let mut v = clips_view();
        press(&mut v, Btn::GPage(motion::PAGE));
        let has = |v: &View, b: Btn| v.buttons.iter().any(|(_, x)| *x == b);
        draw(&mut v);
        assert!(!has(&v, Btn::M(MAct::DeleteGroup)), "no group yet");
        let ids: Vec<u64> = v.ed.chart.objects.iter().take(3).map(|o| o.id).collect();
        v.ed.selection = ids.into_iter().collect();
        press(&mut v, Btn::M(MAct::UseSelection));
        assert_eq!(v.ed.gimmick().unwrap().groups.len(), 1);
        draw(&mut v);
        assert!(has(&v, Btn::M(MAct::DeleteGroup)));
        press(&mut v, Btn::M(MAct::DeleteGroup));
        assert!(v.ed.gimmick().unwrap().groups.is_empty());
        assert!(v.status.contains("deleted"), "{}", v.status);
        assert_eq!(v.m_group, None);
        draw(&mut v);
        assert!(
            !has(&v, Btn::M(MAct::DeleteGroup)),
            "nothing left to delete"
        );
        assert!(v.ed.undo());
        assert_eq!(
            v.ed.gimmick().unwrap().groups.len(),
            1,
            "Ctrl+Z brings it back"
        );
    }

    #[test]
    fn picked_notes_get_a_path_shaped_by_hand_in_the_preview() {
        use motion::MAct;
        let mut v = clips_view();
        press(&mut v, Btn::GPage(motion::PAGE));
        assert!(v.motion_mode());
        draw(&mut v);
        // With nothing picked the page says how to pick, and a path pressed says it again.
        let has = |v: &View, b: Btn| v.buttons.iter().any(|(_, x)| *x == b);
        assert!(!has(&v, Btn::M(MAct::UseSelection)));
        assert!(
            has(&v, Btn::M(MAct::Path(2))),
            "the paths show from the start"
        );
        press(&mut v, Btn::M(MAct::Path(2)));
        assert!(v.status.contains("press 1"), "{}", v.status);
        assert!(v.ed.gimmick().unwrap().groups.is_empty());
        let ids: Vec<u64> = v.ed.chart.objects.iter().take(4).map(|o| o.id).collect();
        v.ed.selection = ids.into_iter().collect();
        draw(&mut v);
        assert!(has(&v, Btn::M(MAct::UseSelection)));
        press(&mut v, Btn::M(MAct::UseSelection));
        let g = v.m_group.unwrap();
        let points = |v: &View| v.ed.path_of(g).unwrap().points.clone();
        assert_eq!(points(&v), crate::editor::motion::PATHS[0].1.to_vec());
        draw(&mut v);
        assert!(v.buttons.iter().any(|(_, b)| *b == Btn::M(MAct::Path(4))));
        // Dragging the point moves it, one undo step for the whole drag.
        let (hx, hy) = v.path_handles()[0];
        v.mouse_down(hx, hy, Keys::default(), None);
        v.mouse_move(hx + 5.0, hy + 2.0, Keys::default());
        v.mouse_move(hx + 10.0, hy + 4.0, Keys::default());
        v.mouse_up(hx + 10.0, hy + 4.0, Keys::default());
        let k = v.path_scale();
        let moved = points(&v)[0];
        let want = [
            (PATHS0[0] as f32 + 10.0 / k).round() as f64,
            (PATHS0[1] as f32 + 4.0 / k).round() as f64,
        ];
        assert!((moved[0] - want[0]).abs() <= 1.0 && (moved[1] - want[1]).abs() <= 1.0);
        assert!(v.ed.undo());
        assert_eq!(points(&v)[0], PATHS0);
        // With Shift the point keeps plumb over where it was, however the mouse wanders off
        // sideways; dragged further sideways than up or down it stays level with it instead
        // (it doesn't jump onto the drum's line).
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        v.mouse_down(hx, hy, Keys::default(), None);
        v.mouse_move(hx + 6.0, hy - 15.0, shift);
        assert_eq!(points(&v)[0][0], PATHS0[0], "{:?}", points(&v));
        assert!(points(&v)[0][1] < PATHS0[1]);
        v.mouse_move(hx - 60.0, hy + 4.0, shift);
        v.mouse_up(hx - 60.0, hy + 4.0, shift);
        assert_eq!(points(&v)[0][1], PATHS0[1], "{:?}", points(&v));
        assert!(points(&v)[0][0] < PATHS0[0]);
        assert!(v.ed.undo());
        assert_eq!(points(&v)[0], PATHS0);
        // A double click on the preview adds a point between the start and the drum.
        let (dx, dy) = v.drum_in_preview();
        let (mx, my) = ((hx + dx) / 2.0 + 20.0, (hy + dy) / 2.0);
        click(&mut v, mx, my);
        click(&mut v, mx, my);
        assert_eq!(points(&v).len(), 2);
        assert_eq!(points(&v)[0], PATHS0, "the start stays first");
        // A right click on it takes it away; the last point stays.
        let (ax, ay) = v.path_handles()[1];
        v.right_click(ax, ay);
        assert_eq!(points(&v).len(), 1);
        v.right_click(hx, hy);
        assert_eq!(points(&v).len(), 1);
        // The pace, the switch and the show button.
        press(&mut v, Btn::M(MAct::Pace(1)));
        assert!(!v.ed.path_of(g).unwrap().pace.is_empty());
        v.ed.time = 2000.0;
        press(&mut v, Btn::M(MAct::Switch(false)));
        assert_eq!(v.ed.path_of(g).unwrap().weight.keys.len(), 2);
        press(&mut v, Btn::M(MAct::Always));
        assert!(v.ed.path_of(g).unwrap().weight.is_empty());
        press(&mut v, Btn::M(MAct::Show));
        assert!(v.ed.path_of(g).unwrap().show);
        // Its motion copies onto other notes.
        press(&mut v, Btn::M(MAct::Copy));
        let other = v.ed.chart.objects[4].id;
        v.ed.selection = [other].into();
        press(&mut v, Btn::M(MAct::Paste));
        let h = v.m_group.unwrap();
        assert_ne!(h, g);
        assert_eq!(v.ed.path_of(h), v.ed.path_of(g));
        draw(&mut v);
    }

    const PATHS0: [f64; 2] = crate::editor::motion::PATHS[0].1[0];

    #[test]
    fn shift_keeps_a_dragged_path_point_level_or_plumb_with_its_start() {
        use motion::MAct;
        let mut v = clips_view();
        press(&mut v, Btn::GPage(motion::PAGE));
        draw(&mut v);
        let ids: Vec<u64> = v.ed.chart.objects.iter().take(4).map(|o| o.id).collect();
        v.ed.selection = ids.into_iter().collect();
        draw(&mut v);
        press(&mut v, Btn::M(MAct::UseSelection));
        let g = v.m_group.unwrap();
        let point = |v: &View| v.ed.path_of(g).unwrap().points[0];
        let start = point(&v);
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        let (hx, hy) = v.path_handles()[0];
        // Shift from the press: mostly up, so it stays plumb over where it was.
        v.mouse_down(hx, hy, shift, None);
        v.mouse_move(hx - 6.0, hy - 30.0, shift);
        let p = point(&v);
        assert_eq!(p[0], start[0], "plumb: {p:?} from {start:?}");
        assert!(p[1] < start[1], "and up: {p:?}");
        // Let go of Shift with the pointer still: free where the pointer is.
        v.keys_changed(Keys::default());
        assert_ne!(point(&v)[0], start[0], "free again");
        // Pressed again mid-drag: back onto the line, not onto the lane.
        v.keys_changed(shift);
        assert_eq!(point(&v)[0], start[0]);
        v.mouse_up(hx - 6.0, hy - 30.0, shift);
        assert!(v.ed.undo(), "one undo step");
        assert_eq!(point(&v), start);
    }

    #[test]
    fn a_path_point_dragged_off_the_preview_can_be_picked_up_again() {
        use motion::MAct;
        let mut v = clips_view();
        press(&mut v, Btn::GPage(motion::PAGE));
        draw(&mut v);
        let ids: Vec<u64> = v.ed.chart.objects.iter().take(4).map(|o| o.id).collect();
        v.ed.selection = ids.into_iter().collect();
        draw(&mut v);
        press(&mut v, Btn::M(MAct::UseSelection));
        let g = v.m_group.unwrap();
        let points = |v: &View| v.ed.path_of(g).unwrap().points.clone();
        // Dragged past the preview's right edge, the point goes off screen (a path may come in
        // from there)...
        let [fx, fy, fw, fh] = v.layout.preview;
        let (hx, hy) = v.path_handles()[0];
        v.mouse_down(hx, hy, Keys::default(), None);
        v.mouse_move(fx + fw + 40.0, hy, Keys::default());
        v.mouse_up(fx + fw + 40.0, hy, Keys::default());
        draw(&mut v);
        let (ox, _) = v.path_handles()[0];
        assert!(
            ox > fx + fw,
            "the point is off the preview: {ox} > {}",
            fx + fw
        );
        // ...and its handle waits on the edge, where a press takes it and brings it back in.
        let (ex, ey) = v.handle_spots()[0];
        assert!(inside(v.layout.preview, ex, ey));
        assert!(ex > fx + fw - 8.0, "on the right edge: {ex}");
        let (bx, by) = (fx + fw / 2.0, fy + fh / 2.0);
        v.mouse_down(ex, ey, Keys::default(), None);
        v.mouse_move(bx, by, Keys::default());
        v.mouse_up(bx, by, Keys::default());
        let (nx, ny) = v.path_handles()[0];
        assert!(
            (nx - bx).abs() <= 1.0 && (ny - by).abs() <= 1.0,
            "{nx}, {ny}"
        );
        assert_ne!(points(&v)[0], PATHS0);
        // A point off the preview can be right clicked away on its edge too.
        let n = points(&v).len();
        let (dx, dy) = v.drum_in_preview();
        let (mx, my) = ((nx + dx) / 2.0, (ny + dy) / 2.0 + 15.0);
        click(&mut v, mx, my);
        click(&mut v, mx, my);
        assert_eq!(points(&v).len(), n + 1);
        let (ax, ay) = v.path_handles()[1];
        v.mouse_down(ax, ay, Keys::default(), None);
        v.mouse_move(fx - 60.0, ay, Keys::default());
        v.mouse_up(fx - 60.0, ay, Keys::default());
        let (sx, sy) = v.handle_spots()[1];
        v.right_click(sx, sy);
        assert_eq!(points(&v).len(), n);
    }

    #[test]
    fn a_long_preview_hint_breaks_between_tips_instead_of_being_cut() {
        let parts = [
            "drag a point: move it",
            "double click: add one",
            "right click: take it away",
        ];
        let one = parts.join("   ");
        let wide = Canvas::text_width(5.5, &one);
        assert_eq!(hint_lines(5.5, wide, &parts), vec![one.clone()]);
        let lines = hint_lines(5.5, wide * 0.7, &parts);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines.join("   "), one, "every tip whole, none cut");
        assert!(
            lines
                .iter()
                .all(|l| Canvas::text_width(5.5, l) <= wide * 0.7)
        );
    }

    #[test]
    fn on_the_motion_page_key_1_picks_notes_and_a_path_goes_on_what_is_picked() {
        use motion::MAct;
        let mut v = clips_view();
        press(&mut v, Btn::GPage(motion::PAGE));
        v.ed.tool = Tool::Note;
        // 1 is the Select tool and the page stays; 2 places notes, in Compose.
        key(&mut v, KeyCode::Digit1);
        assert_eq!(v.ed.tool, Tool::Select);
        assert!(v.motion_mode(), "still on the Motion page");
        draw(&mut v);
        // A click on a note picks it; on the Effects pages the timeline never places notes.
        v.ed.tool = Tool::Note;
        let n = v.ed.chart.objects.len();
        let o = v.ed.chart.objects[1].clone();
        let (x, y) = (
            v.x_of(o.time),
            v.layout.timeline[1] + v.layout.timeline[3] * 0.6,
        );
        click(&mut v, x, y);
        assert_eq!(v.ed.chart.objects.len(), n);
        assert_eq!(v.ed.selection, [o.id].into());
        // It becomes a fake, and From behind goes on it straight from the path button.
        press(&mut v, Btn::M(MAct::Tab(4)));
        press(&mut v, Btn::M(MAct::ToggleFake));
        assert!(v.ed.chart.object(o.id).unwrap().fake);
        press(&mut v, Btn::M(MAct::Tab(0)));
        press(&mut v, Btn::M(MAct::Path(2)));
        let g = v.motion_group().expect("the picked fake has a group");
        assert_eq!(
            v.ed.path_of(g).unwrap().points,
            crate::editor::motion::PATHS[2].1.to_vec()
        );
        let text = v.ed.chart.to_text().unwrap();
        let gm = crate::beatmap::from_text(&text).unwrap().gimmick.unwrap();
        assert_eq!(gm.fakes.len(), 1);
        assert!(gm.groups[0].path.is_some());
        key(&mut v, KeyCode::Digit2);
        assert_eq!(v.mode, Mode::Compose);
    }

    #[test]
    fn the_scroll_tab_keys_the_shared_scroll_with_buttons_and_on_the_graph() {
        use motion::MAct;
        let mut v = clips_view();
        press(&mut v, Btn::GPage(motion::PAGE));
        press(&mut v, Btn::M(MAct::Tab(motion::SCROLL_TAB)));
        assert!(v.scroll_mode() && v.keyframe_mode());
        draw(&mut v);
        let scroll = |v: &View| v.ed.gimmick().unwrap().scroll.clone();
        // 0x at the playhead freezes from there.
        v.ed.time = 1000.0;
        press(&mut v, Btn::M(MAct::Speed(0)));
        assert_eq!(v.ed.scroll_speed(1500.0), 0.0);
        press(&mut v, Btn::M(MAct::Nudge(true)));
        assert!((v.ed.scroll_speed(1500.0) - 0.05).abs() < 1e-9);
        // A click on the graph under the timeline adds a speed key there.
        let [gx, gy, gw, gh] = v.layout.graph;
        let x = gx + gw * 0.8;
        click(&mut v, x, gy + gh / 2.0);
        assert_eq!(scroll(&v).keys.len(), 2);
        assert!(v.ed.undo());
        press(&mut v, Btn::M(MAct::Move(0)));
        assert!(scroll(&v).keys.len() >= 2);
        press(&mut v, Btn::M(MAct::ClearScroll));
        assert!(scroll(&v).is_empty());
        // The other tabs leave the keyframe graph alone.
        press(&mut v, Btn::M(MAct::Tab(0)));
        assert!(!v.keyframe_mode());
    }

    #[test]
    fn picked_notes_get_a_move_before_their_hit_keyed_on_the_graph() {
        use motion::MAct;
        let mut v = clips_view();
        press(&mut v, Btn::GPage(motion::PAGE));
        press(&mut v, Btn::M(MAct::Tab(1)));
        let ids: Vec<u64> = v.ed.chart.objects.iter().take(3).map(|o| o.id).collect();
        v.ed.selection = ids.into_iter().collect();
        press(&mut v, Btn::M(MAct::UseSelection));
        let g = v.m_group.unwrap();
        assert!(v.ed.path_of(g).is_none(), "a move alone gives no path");
        let before = |v: &View| v.ed.before_of(g).unwrap().clone();
        // A ready-made move, and the graph turns to what it keys.
        press(&mut v, Btn::M(MAct::Before(3)));
        assert!(before(&v).contains_key("scale"));
        assert_eq!(
            motion::GRAPH_PROPS[v.m_prop].0,
            crate::tko::gimmick::NoteProp::Scale
        );
        draw(&mut v);
        // On the graph: a click adds a key on the beat grid, a drag moves it, one undo step.
        press(&mut v, Btn::M(MAct::Prop(2)));
        draw(&mut v);
        let [gx, gy, gw, gh] = v.m_graph;
        assert!(gw > 0.0 && gh > 0.0);
        // 3 beats before the hit, near the top.
        let at = |b: f32| gx + (4.0 - b) / 4.5 * gw;
        v.mouse_down(at(3.0) + 0.4, gy + 2.0, Keys::default(), None);
        v.mouse_move(at(2.0) + 0.4, gy + gh / 2.0, Keys::default());
        v.mouse_up(at(2.0) + 0.4, gy + gh / 2.0, Keys::default());
        let keys = before(&v)["dy"].keys.clone();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].t, 2.0);
        assert!(keys[0].v.abs() < 10.0, "{}", keys[0].v);
        assert!(v.ed.undo());
        assert!(!before(&v).contains_key("dy"));
        assert!(v.ed.redo());
        // A right click on it takes it away.
        draw(&mut v);
        v.right_click(at(2.0), gy + gh / 2.0);
        assert!(!before(&v).contains_key("dy"));
        assert!(before(&v).contains_key("scale"), "other keys stay");
        press(&mut v, Btn::M(MAct::Before(0)));
        assert!(before(&v).is_empty());
    }

    #[test]
    fn effects_open_on_clips_with_every_page_in_sight() {
        let mut v = clips_view();
        assert!(v.clip_mode(), "Effects starts on the clips");
        for page in [4, super::motion::PAGE, 2, 3] {
            assert!(
                v.buttons.iter().any(|(_, b)| *b == Btn::GPage(page)),
                "page {page} has a tab"
            );
        }
        // Every shelf effect has a button in its tab.
        press(&mut v, Btn::GPage(4));
        for (k, tab) in crate::editor::clips::Shelf::ALL.iter().enumerate() {
            press(&mut v, Btn::Fx(FxAct::Tab(k as u8)));
            draw(&mut v);
            for i in tab.presets() {
                assert!(
                    v.buttons
                        .iter()
                        .any(|(_, b)| *b == Btn::Fx(FxAct::Preset(i)))
                );
            }
        }
        let shown: usize = crate::editor::clips::Shelf::ALL
            .iter()
            .map(|t| t.presets().len())
            .sum();
        assert_eq!(shown, crate::editor::clips::PRESETS.len());
    }

    #[test]
    fn the_wheel_mid_drag_does_not_throw_the_view_back_to_the_playhead() {
        let mut v = clips_view();
        let row = |v: &View, r: u8| v.row_y(r) + v.row_h() / 2.0;
        let y = row(&v, 2);
        let k = Keys::default();
        v.set_time(0.0);
        // The view panned on with the middle button: the playhead stays at the start.
        let x0 = v.x_of(0.0) + 300.0;
        v.middle(true, x0, y);
        v.mouse_move(x0 - 600.0, y, k);
        v.middle(false, x0 - 600.0, y);
        let start = v.view_start;
        assert!(start > 5000.0, "{start}");
        press(&mut v, Btn::Fx(FxAct::Preset(0)));
        let (xa, xb) = (v.x_of(start + 1000.0), v.x_of(start + 3000.0));
        v.mouse_down(xa, y, k, None);
        v.wheel(-1, k);
        v.mouse_move(xb, y, k);
        v.mouse_up(xb, y, k);
        let c = v.ed.clips()[0].clone();
        assert_eq!(
            (c.start, c.end),
            (v.ed.snapped(start + 1000.0), v.ed.snapped(start + 3000.0))
        );
    }

    /// Picks shelf effect `i` and lays it over 16 beats from the playhead.
    fn put_fx(v: &mut View, i: usize) {
        press(v, Btn::Fx(FxAct::Preset(i)));
        let t = v.ed.snapped(v.ed.time);
        let b = t + 16.0 * v.ed.beat_at(t);
        v.place_armed(Some((t, b)), "", false);
    }

    #[test]
    fn a_shelf_effect_drops_over_the_kiai_and_its_settings_change_it() {
        use crate::tko::clips::When;
        let mut v = clips_view();
        // The map's kiai starts at 4000 and lasts to its end.
        v.set_time(5000.0);
        press(&mut v, Btn::Fx(FxAct::Preset(1)));
        assert!(
            v.ed.clips().is_empty(),
            "a click on the shelf only picks it"
        );
        assert_eq!(v.fx_armed, Some(1));
        draw(&mut v);
        assert!(
            v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::Fx(FxAct::Place(0)))
        );
        press(&mut v, Btn::Fx(FxAct::Place(0)));
        assert_eq!(v.fx_armed, None, "placed once");
        let c = v.ed.clips()[0].clone();
        assert_eq!(c.start, 4000.0);
        assert!(c.end > 10_000.0);
        assert_eq!(c.when, When::Beats { every: 2.0 });
        assert_eq!(v.fx_sel, Some(c.id), "picked, so its settings show");
        draw(&mut v);
        assert!(v.buttons.iter().any(|(_, b)| *b == Btn::Fx(FxAct::When(4))));
        press(&mut v, Btn::Fx(FxAct::When(4)));
        assert_eq!(v.ed.clips()[0].when, When::Misses);
        press(&mut v, Btn::Inc(Field::Fx(CF::Amount)));
        assert!((v.ed.clips()[0].amount - 0.13).abs() < 1e-9);
        v.apply_typed(Field::Fx(CF::Amount), "0.5");
        assert_eq!(v.ed.clips()[0].amount, 0.5);
        press(&mut v, Btn::Fx(FxAct::What(1)));
        assert_ne!(v.ed.clips()[0].what, "zoom");
        let now = v.ed.clips()[0].clone();
        let step = crate::editor::clips::amount_step(now.target().unwrap());
        assert!(
            (now.amount / step - 0.5 / 0.01).abs() < 1e-6,
            "as many steps as the zoom had, not a fresh default"
        );
        // Outside a kiai, with notes selected: over them.
        press(&mut v, Btn::Fx(FxAct::Back));
        v.set_time(500.0);
        v.ed.selection = v.ed.chart.objects[..2].iter().map(|o| o.id).collect();
        press(&mut v, Btn::Fx(FxAct::Preset(0)));
        press(&mut v, Btn::Fx(FxAct::Place(1)));
        let made = v.ed.clip(v.fx_sel.unwrap()).unwrap().clone();
        assert_eq!(made.start, 1000.0);
        assert!(made.end > 1500.0 && made.end < 1600.0);
        assert_eq!(
            made.lane, 0,
            "it doesn't overlap the first one, so the first row"
        );
        // One over the same stretch as the first goes on a row of its own.
        press(&mut v, Btn::Fx(FxAct::Back));
        v.ed.selection.clear();
        v.set_time(5000.0);
        press(&mut v, Btn::Fx(FxAct::Preset(2)));
        press(&mut v, Btn::Fx(FxAct::Place(0)));
        let over = v.ed.clip(v.fx_sel.unwrap()).unwrap().clone();
        assert_eq!((over.start, over.lane), (4000.0, 1));
        v.fx_sel = Some(made.id);
        // Delete takes the picked one away, and undo brings it back.
        key(&mut v, KeyCode::Delete);
        assert!(v.ed.clip(made.id).is_none());
        assert_eq!(v.ed.clips().len(), 2);
        assert!(v.ed.undo());
        assert_eq!(v.ed.clips().len(), 3);
    }

    #[test]
    fn a_drag_on_a_row_draws_a_clip_a_drag_moves_it_and_a_right_click_deletes_it() {
        let mut v = clips_view();
        let row = |v: &View, r: u8| v.row_y(r) + v.row_h() / 2.0;
        let (y2, y3) = (row(&v, 2), row(&v, 3));
        let k = Keys::default();
        press(&mut v, Btn::Fx(FxAct::Preset(0)));
        v.mouse_down(v.x_of(1000.0), y2, k, None);
        v.mouse_move(v.x_of(3000.0), y2, k);
        draw(&mut v);
        v.mouse_up(v.x_of(3000.0), y2, k);
        assert_eq!(
            v.ed.clips().len(),
            1,
            "the shelf's first effect, drawn there"
        );
        let c = v.ed.clips()[0].clone();
        assert_eq!((c.start, c.end, c.lane), (1000.0, 3000.0, 2));
        // Its body moved half a second on and a row down: one undo step.
        v.mouse_down(v.x_of(2000.0), y2, k, None);
        v.mouse_move(v.x_of(2300.0), y3, k);
        v.mouse_move(v.x_of(2500.0), y3, k);
        v.mouse_up(v.x_of(2500.0), y3, k);
        let moved = v.ed.clip(c.id).unwrap().clone();
        assert_eq!((moved.start, moved.end, moved.lane), (1500.0, 3500.0, 3));
        // Its end dragged further.
        v.mouse_down(v.x_of(3500.0) - 1.0, y3, k, None);
        v.mouse_move(v.x_of(4500.0), y3, k);
        v.mouse_up(v.x_of(4500.0), y3, k);
        assert_eq!(v.ed.clip(c.id).unwrap().end, 4500.0);
        assert!(v.ed.undo());
        assert_eq!(v.ed.clip(c.id).unwrap().end, 3500.0);
        assert!(v.ed.undo());
        assert_eq!(
            v.ed.clip(c.id).unwrap().start,
            1000.0,
            "the move was one step"
        );
        v.right_click(v.x_of(2000.0), y2);
        assert!(v.ed.clips().is_empty());
        // A click on an empty row just moves the playhead.
        let at = v.x_of(6000.0);
        click(&mut v, at, y2);
        assert!(v.ed.clips().is_empty());
        assert_eq!(v.ed.time, 6000.0);
    }

    #[test]
    fn clips_are_saved_in_the_tko_and_read_back() {
        let mut v = clips_view();
        v.set_time(5000.0);
        put_fx(&mut v, 7);
        let text = v.ed.chart.to_text().unwrap();
        assert!(text.contains(&format!("TkoVersion: {}", crate::tko::TKO_VERSION)));
        let back = crate::tko::format::read(&text).unwrap().gimmick;
        assert_eq!(back.clips, v.ed.clips());
        // The preview draws with them.
        draw(&mut v);
    }

    /// Drags in the preview from its middle by (dx, dy) with `keys` held.
    fn gizmo_drag_by(v: &mut View, dx: f32, dy: f32, keys: Keys) {
        let [fx, fy, fw, fh] = v.layout.preview;
        let (x, y) = (fx + fw / 2.0, fy + fh / 2.0);
        v.mouse_down(x, y, keys, None);
        v.mouse_move(x + dx / 2.0, y + dy / 2.0, keys);
        v.mouse_move(x + dx, y + dy, keys);
        v.mouse_up(x + dx, y + dy, keys);
        draw(v);
    }

    use crate::tko::gimmick::FieldProp;

    fn field(v: &View, p: FieldProp, t: f64) -> f64 {
        v.ed.value_of(crate::editor::keyframes::Subject::Field(p), t)
    }

    #[test]
    fn a_drag_in_the_preview_keys_the_playfield_at_the_playhead_in_one_step() {
        let mut v = clips_view();
        v.set_time(4000.0);
        let t = v.ed.snapped(4000.0);
        let k = v.layout.preview[2] / crate::video::FRAME_VW;
        gizmo_drag_by(&mut v, 30.0 * k, -20.0 * k, Keys::default());
        assert!((field(&v, FieldProp::X, t) - 30.0).abs() <= 1.0);
        assert!((field(&v, FieldProp::Y, t) + 20.0).abs() <= 1.0);
        assert_eq!(v.motion_keys(), vec![t], "one moment keyed");
        assert!(matches!(v.drag, Drag::None));
        assert!(v.ed.undo());
        assert_eq!(
            field(&v, FieldProp::X, t),
            0.0,
            "the whole drag is one undo step"
        );
        assert_eq!(field(&v, FieldProp::Y, t), 0.0);
    }

    #[test]
    fn alt_turns_and_ctrl_zooms_the_preview() {
        let mut v = clips_view();
        v.set_time(3000.0);
        let t = v.ed.snapped(3000.0);
        let alt = Keys {
            alt: true,
            ..Keys::default()
        };
        // Pressed right of the target and taken below it: a quarter turn.
        let [fx, _, fw, fh] = v.layout.preview;
        let (px, py) = v.pivot_in_preview();
        let r = (fw.min(fh) / 4.0).min(fx + fw - px - 1.0);
        v.mouse_down(px + r, py, alt, None);
        v.mouse_move(px, py + r, alt);
        v.mouse_up(px, py + r, alt);
        assert!((field(&v, FieldProp::Rotation, t) - 90.0).abs() <= 1.0);
        assert_eq!(field(&v, FieldProp::X, t), 0.0, "turning doesn't move it");
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        gizmo_drag_by(&mut v, 0.0, -60.0, ctrl);
        assert!(
            (field(&v, FieldProp::Zoom, t) - 2.0).abs() < 0.02,
            "up 60 doubles it"
        );
    }

    #[test]
    fn shift_drag_moves_the_preview_straight_and_doesnt_turn_it() {
        let mut v = clips_view();
        v.set_time(3000.0);
        let t = v.ed.snapped(3000.0);
        let k = v.layout.preview[2] / crate::video::FRAME_VW;
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        gizmo_drag_by(&mut v, 12.0 * k, 35.0 * k, shift);
        assert_eq!(
            field(&v, FieldProp::Rotation, t),
            0.0,
            "Shift no longer turns"
        );
        assert_eq!(field(&v, FieldProp::X, t), 0.0, "straight down");
        assert!((field(&v, FieldProp::Y, t) - 35.0).abs() <= 1.0);
    }

    #[test]
    fn shift_held_mid_drag_keeps_the_preview_on_one_axis() {
        let mut v = clips_view();
        v.set_time(3000.0);
        let t = v.ed.snapped(3000.0);
        let k = v.layout.preview[2] / crate::video::FRAME_VW;
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        let [fx, fy, fw, fh] = v.layout.preview;
        let (x, y) = (fx + fw / 2.0, fy + fh / 2.0);
        // Mostly sideways: Shift drops the small step down.
        v.mouse_down(x, y, Keys::default(), None);
        v.mouse_move(x + 30.0 * k, y + 8.0 * k, Keys::default());
        assert!(
            (field(&v, FieldProp::Y, t) - 8.0).abs() <= 1.0,
            "free first"
        );
        v.keys_changed(shift);
        assert!(
            (field(&v, FieldProp::X, t) - 30.0).abs() <= 1.0,
            "pressing Shift with the pointer still keeps the way it went"
        );
        assert_eq!(field(&v, FieldProp::Y, t), 0.0, "and snaps the other back");
        assert_eq!(field(&v, FieldProp::Rotation, t), 0.0, "it doesn't turn");
        // Turning mostly down with Shift still held: it goes straight down.
        v.mouse_move(x + 6.0 * k, y + 25.0 * k, shift);
        assert_eq!(field(&v, FieldProp::X, t), 0.0);
        assert!((field(&v, FieldProp::Y, t) - 25.0).abs() <= 1.0);
        // Let go of Shift: free again where the pointer is.
        v.keys_changed(Keys::default());
        assert!((field(&v, FieldProp::X, t) - 6.0).abs() <= 1.0);
        v.mouse_up(x + 6.0 * k, y + 25.0 * k, Keys::default());
        assert!(v.ed.undo());
        assert_eq!(field(&v, FieldProp::Y, t), 0.0, "still one undo step");
    }

    #[test]
    fn the_motion_strip_goes_to_a_key_and_a_right_click_takes_it_away() {
        let mut v = clips_view();
        v.set_time(2000.0);
        let t = v.ed.snapped(2000.0);
        gizmo_drag_by(&mut v, 10.0, 10.0, Keys::default());
        v.set_time(t + 1500.0);
        draw(&mut v);
        let kx = v.x_of(t);
        assert!(inside(v.layout.graph, kx, v.layout.graph[1] + 16.0));
        let sy = v.layout.graph[1] + 16.0;
        v.mouse_down(kx, sy, Keys::default(), None);
        v.mouse_up(kx, sy, Keys::default());
        assert!(
            (v.ed.time - t).abs() < 0.5,
            "a click on the diamond goes to it"
        );
        v.right_click(kx, sy);
        assert!(v.motion_keys().is_empty());
        assert_eq!(field(&v, FieldProp::X, t), 0.0);
        assert!(v.ed.undo(), "taking the keys away is one undo step");
        assert_eq!(v.motion_keys(), vec![t]);
    }

    #[test]
    fn the_preview_is_not_grabbed_outside_effects_or_without_a_tko() {
        let mut v = view();
        press(&mut v, Btn::C(Cmd::Mode(Mode::Effects)));
        draw(&mut v);
        assert!(!v.gizmo_on(), "no .tko yet");
        let mut v = clips_view();
        press(&mut v, Btn::C(Cmd::Mode(Mode::Compose)));
        draw(&mut v);
        gizmo_drag_by(&mut v, 20.0, 20.0, Keys::default());
        assert!(v.motion_keys().is_empty());
    }

    #[test]
    fn a_blocks_graph_stays_inside_it_zoomed_far_out() {
        let mut v = clips_view();
        for (a, b) in [(1000.0, 1300.0), (2000.0, 2700.0), (4000.0, 8000.0)] {
            let id = clip_on(&mut v, 0, a, b);
            v.ed.set_clip(id, false, |c| c.amount = 0.5);
        }
        for zoom in [80.0, 30.0, 4.0] {
            v.ms_per_px = zoom;
            v.view_start = 0.0;
            let c = draw(&mut v);
            for cl in v.ed.clips() {
                let (a, b) = (v.x_of(cl.start), v.x_of(cl.end));
                let ry = v.row_y(cl.lane);
                for s in c.shapes.iter().filter(|s| {
                    // The graph's columns: in the block's row, drawn at 0.55.
                    (s.fill[3] - 0.55).abs() < 1e-3
                        && s.center[1] > ry
                        && s.center[1] < ry + v.row_h()
                        && s.center[0] >= a - 3.0
                        && s.center[0] <= b + 3.0
                }) {
                    let (l, r) = (s.center[0] - s.half[0], s.center[0] + s.half[0]);
                    assert!(
                        l >= a && r <= b,
                        "zoom {zoom}: a column at {l}..{r} outside the block {a}..{b}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_moving_blocks_start_and_end_are_framed_in_the_preview_the_edited_one_lit() {
        let mut v = clips_view();
        let i = crate::editor::clips::PRESETS
            .iter()
            .position(|p| p.name == "Fly-in text")
            .unwrap();
        press(&mut v, Btn::Fx(FxAct::Preset(i)));
        v.place_armed(Some((1000.0, 9000.0)), "", false);
        let l = *v.picked().unwrap().layer.clone().unwrap();
        let to = l.to.unwrap();
        assert!(l.from.x < to.x, "it flies in from the left");
        // The lit frame: an outline only, drawn thicker.
        let lit = |c: &Canvas| -> Vec<[f32; 2]> {
            c.shapes
                .iter()
                .filter(|s| s.fill[3] == 0.0 && s.params[1] == 1.5 && s.border[3] > 0.9)
                .map(|s| s.center)
                .collect()
        };
        let [fx, fy, fw, _] = v.layout.preview;
        let k = fw / crate::video::FRAME_VW;
        let spot = |p: &crate::tko::clips::Pose| {
            [
                fx + (crate::video::FRAME_VW / 2.0 + p.x as f32) * k,
                fy + p.y as f32 * k,
            ]
        };
        let near =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.5 && (a[1] - b[1]).abs() < 0.5;
        // The playhead is before the block: the frames show where it goes anyway.
        let c = draw(&mut v);
        assert!(lit(&c).iter().any(|&p| near(p, spot(&l.from))), "start lit");
        press(&mut v, Btn::Fx(FxAct::EndPose(true)));
        let c = draw(&mut v);
        let now = lit(&c);
        assert!(now.iter().any(|&p| near(p, spot(&to))), "end lit");
        assert!(!now.iter().any(|&p| near(p, spot(&l.from))));
        // A block that stays put has no frames.
        press(&mut v, Btn::Fx(FxAct::Moves));
        assert!(lit(&draw(&mut v)).is_empty());
    }

    #[test]
    fn a_long_clip_page_scrolls_and_hides_what_is_out_of_the_panel() {
        let mut v = clips_view();
        let i = crate::editor::clips::PRESETS
            .iter()
            .position(|p| p.name == "Fly-in text")
            .unwrap();
        press(&mut v, Btn::Fx(FxAct::Preset(i)));
        v.place_armed(Some((1000.0, 9000.0)), "", false);
        assert!(v.fx_sel.is_some());
        // A narrow window: the text's settings wrap taller than the panel.
        let draw_short = |v: &mut View| {
            let mut c = Canvas::default();
            c.clear(640.0);
            v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
            c
        };
        draw_short(&mut v);
        let [_, py, _, ph] = v.layout.inspector;
        let in_panel = |v: &View| {
            v.buttons
                .iter()
                .filter(|(_, b)| matches!(b, Btn::Fx(_) | Btn::Edit(Field::Fx(_))))
                .all(|(r, _)| r[1] + r[3] / 2.0 <= py + ph)
        };
        assert!(in_panel(&v), "no button below the panel can be clicked");
        assert!(
            v.fx_page_most > 0.0,
            "the text's settings don't fit at this size"
        );
        let before: Vec<Btn> = v.buttons.iter().map(|(_, b)| *b).collect();
        v.mouse = (v.layout.inspector[0] + 20.0, py + 40.0);
        for _ in 0..30 {
            v.wheel(-1, Keys::default());
        }
        assert_eq!(v.fx_scroll, v.fx_page_most);
        draw_short(&mut v);
        assert!(
            v.buttons.iter().any(|(_, b)| !before.contains(b)),
            "scrolled down, what was out of sight can be reached"
        );
        assert!(in_panel(&v));
        // The wheel over the panel was the panel's: the playhead stayed.
        assert_eq!(v.ed.time, 0.0);
    }

    /// A zoom clip on row `lane` from `a` to `b`, straight into the map.
    fn clip_on(v: &mut View, lane: u8, a: f64, b: f64) -> u32 {
        use crate::tko::clips::{Clip, Target};
        use crate::tko::gimmick::FieldProp;
        let mut c = Clip::new(Target::Field(FieldProp::Zoom), a, b);
        c.lane = lane;
        v.ed.add_clips(vec![c])[0]
    }

    #[test]
    fn a_notes_clip_takes_the_selected_notes_from_its_settings() {
        use crate::tko::clips::{Clip, Target};
        use crate::tko::gimmick::NoteProp;
        let mut v = clips_view();
        let id = v.ed.add_clips(vec![Clip::new(
            Target::Notes(None, NoteProp::Hidden),
            0.0,
            5000.0,
        )])[0];
        v.pick_clips(&[id]);
        draw(&mut v);
        let shown = |v: &View, b: FxAct| v.buttons.iter().any(|(_, x)| *x == Btn::Fx(b));
        assert!(
            !shown(&v, FxAct::OnSelection),
            "nothing selected: a hint, not a button that does nothing"
        );
        assert!(
            !shown(&v, FxAct::SelectGroup),
            "all notes: no group to add to"
        );
        let pick = |v: &mut View, n: usize| {
            v.ed.selection = v.ed.chart.objects.iter().take(n).map(|o| o.id).collect();
        };
        pick(&mut v, 2);
        draw(&mut v);
        assert!(shown(&v, FxAct::OnSelection));
        press(&mut v, Btn::Fx(FxAct::OnSelection));
        let g = (v.ed.clip(id).unwrap().group as usize)
            .checked_sub(1)
            .unwrap();
        assert_eq!(v.ed.gimmick().unwrap().groups[g].notes.len(), 2);
        assert!(v.status.contains("(2 notes)"), "{}", v.status);
        draw(&mut v);
        assert!(shown(&v, FxAct::SelectGroup));
        // A third joins; then the group's notes are selected back.
        pick(&mut v, 3);
        press(&mut v, Btn::Fx(FxAct::SelectionInGroup(true)));
        assert_eq!(v.ed.gimmick().unwrap().groups[g].notes.len(), 3);
        v.ed.selection.clear();
        press(&mut v, Btn::Fx(FxAct::SelectGroup));
        assert_eq!(v.ed.selection.len(), 3);
        pick(&mut v, 1);
        press(&mut v, Btn::Fx(FxAct::SelectionInGroup(false)));
        assert_eq!(v.ed.gimmick().unwrap().groups[g].notes.len(), 2);
        assert_eq!(v.picked().map(|c| c.id), Some(id), "the clip stays picked");
    }

    #[test]
    fn an_end_of_several_blocks_picked_resizes_them_all() {
        let mut v = clips_view();
        let a = clip_on(&mut v, 0, 1000.0, 2000.0);
        let b = clip_on(&mut v, 1, 1500.0, 2000.0);
        let lone = clip_on(&mut v, 2, 1000.0, 2000.0);
        // On b's row a block a little after it: b stops there, a goes on.
        let wall = clip_on(&mut v, 1, 2600.0, 3000.0);
        v.pick_clips(&[a, b]);
        draw(&mut v);
        let span = |v: &View, id: u32| {
            let c = v.ed.clip(id).unwrap();
            (c.start, c.end)
        };
        let k = Keys::default();
        let y = v.row_y(0) + v.row_h() / 2.0;
        let to = v.x_of(3000.0);
        v.mouse_down(v.x_of(2000.0) - 1.0, y, k, None);
        v.mouse_move(v.x_of(2400.0), y, k);
        v.mouse_move(to, y, k);
        v.mouse_up(to, y, k);
        let (a0, a1) = span(&v, a);
        assert_eq!(a0, 1000.0, "the start stays");
        assert!(a1 > 2900.0, "a grows to the pointer: {a1}");
        assert_eq!(
            span(&v, b),
            (1500.0, 2600.0),
            "b stops at the block after it"
        );
        assert_eq!(span(&v, lone), (1000.0, 2000.0), "a block not picked stays");
        assert_eq!(span(&v, wall), (2600.0, 3000.0));
        assert!(v.ed.undo(), "one undo step");
        assert_eq!(span(&v, a), (1000.0, 2000.0));
        assert_eq!(span(&v, b), (1500.0, 2000.0));
        // Their starts, by as much; a can't go under a snap step long.
        draw(&mut v);
        let y = v.row_y(1) + v.row_h() / 2.0;
        let at = v.x_of(1700.0);
        v.mouse_down(v.x_of(1500.0) + 1.0, y, k, None);
        v.mouse_move(v.x_of(1600.0), y, k);
        v.mouse_move(at, y, k);
        v.mouse_up(at, y, k);
        let (b0, _) = span(&v, b);
        let (a0, _) = span(&v, a);
        assert!(b0 > 1600.0, "{b0}");
        assert!((a0 - 1000.0 - (b0 - 1500.0)).abs() < 1e-6, "{a0} {b0}");
        assert_eq!(v.fx_group().len(), 2, "both stay picked");
    }

    fn sorted(mut ids: Vec<u32>) -> Vec<u32> {
        ids.sort();
        ids
    }

    #[test]
    fn clips_are_picked_by_a_box_and_shift_and_move_copy_and_delete_together() {
        let mut v = clips_view();
        let row = |v: &View, r: u8| v.row_y(r) + v.row_h() / 2.0;
        let a = clip_on(&mut v, 0, 1000.0, 2000.0);
        let b = clip_on(&mut v, 1, 1000.0, 2000.0);
        let c = clip_on(&mut v, 3, 4000.0, 5000.0);
        draw(&mut v);
        let k = Keys::default();
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        // A box over the first two rows picks the two blocks there.
        v.mouse_down(v.x_of(500.0), row(&v, 0) - 3.0, k, None);
        v.mouse_move(v.x_of(2500.0), row(&v, 1), k);
        draw(&mut v);
        v.mouse_up(v.x_of(2500.0), row(&v, 1), k);
        assert_eq!(sorted(v.fx_group()), vec![a, b]);
        // Shift adds one, and takes it away again.
        v.mouse_down(v.x_of(4500.0), row(&v, 3), shift, None);
        v.mouse_up(v.x_of(4500.0), row(&v, 3), shift);
        assert_eq!(sorted(v.fx_group()), vec![a, b, c]);
        v.mouse_down(v.x_of(4500.0), row(&v, 3), shift, None);
        v.mouse_up(v.x_of(4500.0), row(&v, 3), shift);
        assert_eq!(sorted(v.fx_group()), vec![a, b]);
        draw(&mut v);
        // Dragging one moves both, in one undo step.
        v.mouse_down(v.x_of(1500.0), row(&v, 0), k, None);
        v.mouse_move(v.x_of(2000.0), row(&v, 0), k);
        v.mouse_move(v.x_of(2500.0), row(&v, 0), k);
        v.mouse_up(v.x_of(2500.0), row(&v, 0), k);
        let at = |v: &View, id: u32| {
            let c = v.ed.clip(id).unwrap();
            (c.start, c.lane)
        };
        assert_eq!((at(&v, a), at(&v, b)), ((2000.0, 0), (2000.0, 1)));
        assert_eq!(sorted(v.fx_group()), vec![a, b], "still both picked");
        assert!(v.ed.undo());
        assert_eq!((at(&v, a), at(&v, b)), ((1000.0, 0), (1000.0, 1)));
        // Ctrl+D copies both right after them, and the copies are picked.
        v.key(KeyCode::KeyD, false, ctrl(), None);
        assert_eq!(v.ed.clips().len(), 5);
        let copies = v.fx_group();
        assert_eq!(copies.len(), 2);
        assert!(copies.iter().all(|&id| at(&v, id).0 == 2000.0));
        // Delete takes both copies away.
        key(&mut v, KeyCode::Delete);
        assert_eq!(v.ed.clips().len(), 3);
        assert!(v.fx_group().is_empty());
        // A click on one of several picked, without dragging, picks it alone.
        v.pick_clips(&[a, b]);
        draw(&mut v);
        let (x, y) = (v.x_of(1500.0), row(&v, 1));
        click(&mut v, x, y);
        assert_eq!(v.fx_group(), vec![b]);
    }

    #[test]
    fn blocks_copy_by_ctrl_drag_and_paste_at_the_playhead() {
        let mut v = clips_view();
        let row = |v: &View, r: u8| v.row_y(r) + v.row_h() / 2.0;
        let a = clip_on(&mut v, 0, 1000.0, 2000.0);
        let b = clip_on(&mut v, 2, 3000.0, 4000.0);
        draw(&mut v);
        let at = |v: &View, id: u32| {
            let c = v.ed.clip(id).unwrap();
            (c.start, c.end, c.lane)
        };
        // Ctrl and a click, no drag: in and out of the blocks picked; nothing is copied.
        v.pick_clips(&[a]);
        v.mouse_down(v.x_of(3500.0), row(&v, 2), ctrl(), None);
        v.mouse_up(v.x_of(3500.0), row(&v, 2), ctrl());
        assert_eq!(sorted(v.fx_group()), vec![a, b]);
        assert_eq!(v.ed.clips().len(), 2);
        v.mouse_down(v.x_of(3500.0), row(&v, 2), ctrl(), None);
        v.mouse_up(v.x_of(3500.0), row(&v, 2), ctrl());
        assert_eq!(v.fx_group(), vec![a]);
        // Ctrl+drag: a copy is dragged, the block stays; one undo step takes it all back.
        v.mouse_down(v.x_of(1500.0), row(&v, 0), ctrl(), None);
        v.mouse_move(v.x_of(2000.0), row(&v, 0), ctrl());
        v.mouse_move(v.x_of(5500.0), row(&v, 0), ctrl());
        v.mouse_up(v.x_of(5500.0), row(&v, 0), ctrl());
        assert_eq!(v.ed.clips().len(), 3);
        assert_eq!(at(&v, a), (1000.0, 2000.0, 0), "the block stays");
        let copy = v.fx_group();
        assert_eq!(copy.len(), 1);
        assert_eq!(at(&v, copy[0]), (5000.0, 6000.0, 0));
        assert!(v.ed.undo());
        assert_eq!(v.ed.clips().len(), 2);
        // Ctrl+A, Ctrl+C, then Ctrl+V at the playhead keeps their spacing and rows, and the
        // playhead goes to their end, so the next paste follows on.
        v.key(KeyCode::KeyA, false, ctrl(), None);
        assert_eq!(sorted(v.fx_group()), vec![a, b]);
        v.key(KeyCode::KeyC, false, ctrl(), None);
        v.set_time(8000.0);
        v.key(KeyCode::KeyV, false, ctrl(), None);
        let first = v.fx_group();
        let mut got: Vec<_> = first.iter().map(|&id| at(&v, id)).collect();
        got.sort_by(|x, y| x.0.total_cmp(&y.0));
        assert_eq!(got, [(8000.0, 9000.0, 0), (10000.0, 11000.0, 2)]);
        assert_eq!(v.ed.time, 11000.0);
        v.key(KeyCode::KeyV, false, ctrl(), None);
        let mut got: Vec<_> = v.fx_group().iter().map(|&id| at(&v, id)).collect();
        got.sort_by(|x, y| x.0.total_cmp(&y.0));
        assert_eq!(got, [(11000.0, 12000.0, 0), (13000.0, 14000.0, 2)]);
        // Ctrl+X takes them away; pasting over blocks puts them on free rows.
        v.key(KeyCode::KeyX, false, ctrl(), None);
        assert_eq!(v.ed.clips().len(), 4);
        v.set_time(8000.0);
        v.key(KeyCode::KeyV, false, ctrl(), None);
        let mut rows: Vec<u8> = v.fx_group().iter().map(|&id| at(&v, id).2).collect();
        rows.sort();
        assert_eq!(rows, [1, 3]);
    }

    #[test]
    fn a_picked_effect_is_placed_by_a_drag_or_a_click_and_esc_puts_it_back() {
        let mut v = clips_view();
        let row = |v: &View, r: u8| v.row_y(r) + v.row_h() / 2.0;
        press(&mut v, Btn::Fx(FxAct::Preset(0)));
        draw(&mut v);
        // A click on a row lays one bar there.
        let (x, y) = (v.x_of(1000.0), row(&v, 2));
        click(&mut v, x, y);
        let c = v.ed.clips()[0].clone();
        let bar = 4.0 * v.ed.beat_at(1000.0);
        assert_eq!((c.start, c.end, c.lane), (1000.0, 1000.0 + bar, 2));
        assert_eq!(v.fx_armed, None, "placed once");
        // Esc puts a picked effect back.
        press(&mut v, Btn::Fx(FxAct::Back));
        press(&mut v, Btn::Fx(FxAct::Preset(0)));
        key(&mut v, KeyCode::Escape);
        assert_eq!(v.fx_armed, None);
        // With nothing picked, a drag on empty rows draws no block.
        draw(&mut v);
        let y = row(&v, 4);
        v.mouse_down(v.x_of(3000.0), y, Keys::default(), None);
        v.mouse_move(v.x_of(5000.0), y, Keys::default());
        v.mouse_up(v.x_of(5000.0), y, Keys::default());
        assert_eq!(v.ed.clips().len(), 1);
    }

    #[test]
    fn the_rows_grow_past_what_fits_and_scroll() {
        use super::clips::ROWS;
        let mut v = clips_view();
        for lane in 0..ROWS {
            clip_on(&mut v, lane, 1000.0, 3000.0);
        }
        draw(&mut v);
        assert_eq!(v.clip_row_count(), ROWS + 1, "a free row waits under them");
        // A new one over the same stretch goes on that row, scrolled into sight.
        v.set_time(1000.0);
        press(&mut v, Btn::Fx(FxAct::Preset(0)));
        v.place_armed(Some((1000.0, 3000.0)), "", false);
        let made = v.ed.clip(v.fx_sel.unwrap()).unwrap().clone();
        assert!(made.lane >= ROWS);
        assert!(v.fx_top > 0, "scrolled to show it");
        draw(&mut v);
        // Shift+wheel over the rows scrolls them, and so does the wheel over their scrollbar.
        let [x, y, w, h] = v.layout.graph;
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        v.mouse = (x + w / 2.0, y + h - 5.0);
        v.wheel(10, shift);
        assert_eq!(v.fx_top, 0);
        v.wheel(-1, shift);
        assert_eq!(v.fx_top, 1);
        v.mouse = (x + w - 2.0, y + h - 5.0);
        v.wheel(1, Keys::default());
        assert_eq!(v.fx_top, 0);
        // The plain wheel over them moves through the song, as on the notes.
        v.mouse = (x + w / 2.0, y + h - 5.0);
        let t = v.seek_to.unwrap_or(v.ed.time);
        v.wheel(-2, Keys::default());
        assert_eq!(v.fx_top, 0);
        assert!(
            v.seek_to.unwrap_or(v.ed.time) > t,
            "the wheel moved the time"
        );
    }

    #[test]
    fn a_block_end_dragged_past_the_edge_scrolls_the_rows() {
        let mut v = clips_view();
        clip_on(&mut v, 0, 1000.0, 2000.0);
        draw(&mut v);
        let id = v.ed.clips()[0].id;
        let y = v.row_y(0) + v.row_h() / 2.0;
        v.mouse_down(v.x_of(2000.0) - 1.0, y, Keys::default(), None);
        assert!(matches!(v.drag, Drag::FxEdge { end: true, .. }));
        let [x, _, w, _] = v.layout.graph;
        let edge = x + w - 2.0;
        v.mouse_move(edge, y, Keys::default());
        let seen = (v.view_start, v.ed.clip(id).unwrap().end);
        let t0 = Instant::now();
        for i in 0..40 {
            v.update(t0 + std::time::Duration::from_millis(50 * i), None);
        }
        assert!(v.view_start > seen.0, "the view scrolled");
        assert!(v.ed.clip(id).unwrap().end > seen.1, "the end kept going");
        v.mouse_up(edge, y, Keys::default());
    }

    #[test]
    fn a_typed_amount_counts_when_the_click_goes_elsewhere() {
        let mut v = clips_view();
        put_fx(&mut v, 0);
        draw(&mut v);
        press(&mut v, Btn::Edit(Field::Fx(CF::Amount)));
        for code in [KeyCode::Digit0, KeyCode::Period, KeyCode::Digit3] {
            key(&mut v, code);
        }
        let id = v.fx_sel.unwrap();
        // A click on nothing in particular.
        click(&mut v, 400.0, 2.0);
        assert!(v.typing.is_none());
        assert_eq!(v.ed.clip(id).unwrap().amount, 0.3);
    }

    #[test]
    fn a_short_block_can_still_be_stretched_by_its_end() {
        let mut v = clips_view();
        let id = clip_on(&mut v, 1, 1000.0, 1100.0);
        draw(&mut v);
        assert!(v.x_of(1100.0) - v.x_of(1000.0) < 12.0, "a short block");
        let y = v.row_y(1) + v.row_h() / 2.0;
        let k = Keys::default();
        v.mouse_down(v.x_of(1100.0) + 2.0, y, k, None);
        v.mouse_move(v.x_of(2000.0), y, k);
        v.mouse_up(v.x_of(2000.0), y, k);
        let c = v.ed.clip(id).unwrap();
        assert_eq!((c.start, c.end), (1000.0, 2000.0));
    }

    #[test]
    fn what_a_clip_moves_is_picked_from_a_menu_in_columns() {
        use crate::tko::clips::Target;
        let mut v = clips_view();
        put_fx(&mut v, 0);
        draw(&mut v);
        press(&mut v, Btn::Fx(FxAct::Menu(0)));
        assert!(v.fx_drop.is_some());
        draw(&mut v);
        let lane = crate::editor::clips::targets()
            .iter()
            .position(|t| *t == Target::Lane(0))
            .unwrap() as u16;
        let all = crate::editor::clips::targets().len();
        let offered = (0..all as u16)
            .filter(|&i| {
                v.buttons
                    .iter()
                    .any(|(_, b)| *b == Btn::Fx(FxAct::SetWhat(i)))
            })
            .count();
        assert_eq!(offered, all, "every target, once");
        let r = v
            .buttons
            .iter()
            .find(|(_, b)| *b == Btn::Fx(FxAct::SetWhat(lane)))
            .unwrap()
            .0;
        click(&mut v, r[0] + 3.0, r[1] + 3.0);
        assert!(v.fx_drop.is_none(), "it closes");
        let c = v.ed.clip(v.fx_sel.unwrap()).unwrap();
        assert_eq!(c.target(), Some(Target::Lane(0)));
        // The ease menu, and Esc closes a menu.
        draw(&mut v);
        press(&mut v, Btn::Fx(FxAct::Menu(1)));
        draw(&mut v);
        assert!(
            v.buttons
                .iter()
                .any(|(_, b)| matches!(b, Btn::Fx(FxAct::SetEase(_))))
        );
        key(&mut v, KeyCode::Escape);
        assert!(v.fx_drop.is_none());
    }

    #[test]
    fn a_copy_clip_picks_which_copy_it_moves() {
        use crate::tko::clips::{CopyProp, Target};
        let mut v = clips_view();
        put_fx(&mut v, preset("Mirror twin"));
        assert_eq!(v.ed.clips().len(), 3);
        let id = v.fx_sel.unwrap();
        assert_eq!(
            v.ed.clip(id).unwrap().target(),
            Some(Target::Copy(0, CopyProp::Show))
        );
        draw(&mut v);
        assert!(
            v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::Fx(FxAct::CopyNo(3)))
        );
        press(&mut v, Btn::Fx(FxAct::CopyNo(2)));
        assert_eq!(
            v.ed.clip(id).unwrap().target(),
            Some(Target::Copy(2, CopyProp::Show))
        );
        // Another copy target keeps the copy; something else lets it go.
        press(&mut v, Btn::Fx(FxAct::What(1)));
        assert_eq!(
            v.ed.clip(id).unwrap().target(),
            Some(Target::Copy(2, CopyProp::X))
        );
        press(&mut v, Btn::Fx(FxAct::What(1)));
        press(&mut v, Btn::Fx(FxAct::What(-5)));
        assert_eq!(
            v.ed.clip(id).unwrap().group,
            0,
            "Notes: see-through, on all notes"
        );
    }

    fn preset(name: &str) -> usize {
        crate::editor::clips::PRESETS
            .iter()
            .position(|p| p.name == name)
            .unwrap()
    }

    fn picked_layer(v: &View) -> crate::tko::clips::Layer {
        (*v.ed.clip(v.fx_sel.unwrap()).unwrap().layer.clone().unwrap()).clone()
    }

    #[test]
    fn a_text_blocks_words_go_on_the_first_key_and_ctrl_backspace_takes_a_word() {
        use crate::tko::clips::Show;
        let words = |v: &View| match &v.typing {
            Some((Field::FxText, t)) => t.clone(),
            _ => panic!("not typing"),
        };
        let mut v = clips_view();
        v.set_time(3000.0);
        put_fx(&mut v, preset("Text"));
        draw(&mut v);
        press(&mut v, Btn::Edit(Field::FxText));
        // Shift for a capital keeps them selected; the letter replaces them.
        v.key(KeyCode::ShiftLeft, false, Keys::default(), None);
        v.type_text("S");
        v.type_text("pin the egg");
        assert_eq!(words(&v), "Spin the egg");
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        v.key(KeyCode::Backspace, false, ctrl, None);
        assert_eq!(words(&v), "Spin the ");
        v.key(KeyCode::Backspace, false, ctrl, None);
        assert_eq!(words(&v), "Spin ");
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert_eq!(
            picked_layer(&v).show,
            Show::Text {
                text: "Spin ".into()
            }
        );
        // Opened again, Backspace takes them all at once.
        press(&mut v, Btn::Edit(Field::FxText));
        v.key(KeyCode::Backspace, false, Keys::default(), None);
        assert_eq!(words(&v), "");
    }

    #[test]
    fn a_video_dropped_on_the_editor_says_how_to_make_it_play() {
        assert!(crate::pictures::is_video("Clip.MP4") && crate::pictures::is_video("a.webm"));
        assert!(!crate::pictures::is_video("a.webp") && !crate::pictures::is_video("a.gif"));
        let mut v = clips_view();
        let dir = v.ed.path.parent().unwrap().to_path_buf();
        v.drop_video(&dir.join("elsewhere/intro.mp4"));
        assert!(
            v.status.contains("intro.mp4: videos don't play"),
            "{}",
            v.status
        );
        assert!(v.status.contains("animated WebP"), "{}", v.status);
        assert!(!dir.join("intro.mp4").exists(), "nothing copied");
    }

    #[test]
    fn a_picture_dropped_on_the_editor_goes_in_the_map_folder_and_on_the_picked_block() {
        use crate::tko::clips::Show;
        let mut v = clips_view();
        let dir = v.ed.path.parent().unwrap().to_path_buf();
        let outside = dir.join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("first.png"), b"x").unwrap();
        std::fs::write(outside.join("egg.png"), b"x").unwrap();
        // No picture block picked: the editor asks, and it can be only copied.
        v.drop_picture(&outside.join("first.png"));
        assert_eq!(v.modal, Some(Modal::Background));
        assert!(
            !dir.join("first.png").exists(),
            "nothing copied before the answer"
        );
        press(&mut v, Btn::C(Cmd::BackgroundCopy));
        assert_eq!(v.modal, None);
        assert!(dir.join("first.png").is_file());
        assert_eq!(
            v.ed.background().as_deref(),
            Some("bg.png"),
            "the background stays"
        );
        // A picture block takes the first picture in the folder, then the dropped one.
        v.set_time(3000.0);
        put_fx(&mut v, preset("Picture"));
        assert_eq!(
            picked_layer(&v).show,
            Show::Picture {
                file: "first.png".into()
            }
        );
        v.drop_picture(&outside.join("egg.png"));
        assert!(dir.join("egg.png").is_file());
        assert_eq!(
            picked_layer(&v).show,
            Show::Picture {
                file: "egg.png".into()
            }
        );
        // Dropped from the map's own folder, it is used where it is.
        v.drop_picture(&dir.join("first.png"));
        assert_eq!(
            picked_layer(&v).show,
            Show::Picture {
                file: "first.png".into()
            }
        );
    }

    #[test]
    fn a_picture_is_picked_from_a_list_of_the_folder_in_columns_on_screen() {
        use crate::tko::clips::Show;
        let mut v = clips_view();
        let dir = v.ed.path.parent().unwrap().to_path_buf();
        let names: Vec<String> = (0..70).map(|i| format!("egg{i:02}.png")).collect();
        for n in &names {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        v.set_time(3000.0);
        put_fx(&mut v, preset("Picture"));
        draw(&mut v);
        press(&mut v, Btn::Fx(FxAct::Menu(2)));
        let c = draw(&mut v);
        let items: Vec<[f32; 4]> = v
            .buttons
            .iter()
            .filter(|(_, b)| matches!(b, Btn::Fx(FxAct::SetPicture(_))))
            .map(|(r, _)| *r)
            .collect();
        assert_eq!(items.len(), 70, "every picture is listed");
        let lefts: std::collections::BTreeSet<i32> = items.iter().map(|r| r[0] as i32).collect();
        assert!(lefts.len() > 1, "too many for one column");
        assert!(
            items.iter().all(|r| r[0] >= 0.0
                && r[0] + r[2] <= c.width
                && r[1] >= 0.0
                && r[1] + r[3] <= 480.0),
            "all on screen"
        );
        press(&mut v, Btn::Fx(FxAct::SetPicture(42)));
        assert_eq!(
            picked_layer(&v).show,
            Show::Picture {
                file: "egg42.png".into()
            }
        );
    }

    #[test]
    fn spin_is_set_in_a_layers_settings() {
        let mut v = clips_view();
        v.set_time(3000.0);
        put_fx(&mut v, preset("Picture"));
        // No picture in the folder: nothing is placed.
        assert!(v.fx_sel.is_none(), "{}", v.status);
        put_fx(&mut v, preset("Text"));
        draw(&mut v);
        press(&mut v, Btn::Inc(Field::Fx(CF::Spin)));
        assert_eq!(picked_layer(&v).spin, 15.0);
        v.clip_set(CF::Spin, 360.0);
        assert_eq!(picked_layer(&v).spin, 360.0);
        assert_eq!(picked_layer(&v).from.turn, 0.0, "the pose's turn stays");
    }

    #[test]
    fn shift_mid_drag_places_a_picked_block_on_one_axis() {
        let mut v = clips_view();
        v.set_time(3000.0);
        put_fx(&mut v, preset("Text"));
        draw(&mut v);
        let from = picked_layer(&v).from;
        let [fx, fy, fw, fh] = v.layout.preview;
        let (x, y) = (fx + fw / 2.0, fy + fh / 2.0);
        let k = v.layout.preview[2] / crate::video::FRAME_VW;
        v.mouse_down(x, y, Keys::default(), None);
        v.mouse_move(x + 5.0 * k, y + 40.0 * k, Keys::default());
        v.keys_changed(Keys {
            shift: true,
            ..Keys::default()
        });
        v.mouse_up(x + 5.0 * k, y + 40.0 * k, Keys::default());
        let l = picked_layer(&v);
        assert_eq!(l.from.x, from.x, "straight down");
        assert!((l.from.y - from.y - 40.0).abs() <= 1.0);
        assert!(v.motion_keys().is_empty(), "no playfield keys");
    }

    #[test]
    fn a_text_block_is_typed_and_placed_by_dragging_the_preview() {
        use crate::tko::clips::Show;
        let mut v = clips_view();
        v.set_time(3000.0);
        put_fx(&mut v, preset("Text"));
        draw(&mut v);
        assert_eq!(
            picked_layer(&v).show,
            Show::Text {
                text: "Text".into()
            }
        );
        // Typing starts from the words it has.
        press(&mut v, Btn::Edit(Field::FxText));
        assert!(v.wants_text());
        for _ in 0..4 {
            v.key(KeyCode::Backspace, false, Keys::default(), None);
        }
        v.type_text("Hi \u{0442}\u{0430}\u{043c}\n");
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert!(!v.wants_text());
        let words = "Hi \u{0442}\u{0430}\u{043c}".to_string();
        assert_eq!(picked_layer(&v).show, Show::Text { text: words });
        draw(&mut v);
        // A drag in the preview places the block, not the playfield.
        let from = picked_layer(&v).from;
        let k = v.layout.preview[2] / crate::video::FRAME_VW;
        gizmo_drag_by(&mut v, 40.0 * k, 10.0 * k, Keys::default());
        let l = picked_layer(&v);
        assert!((l.from.x - from.x - 40.0).abs() <= 1.0);
        assert!((l.from.y - from.y - 10.0).abs() <= 1.0);
        assert!(v.motion_keys().is_empty(), "no playfield keys");
        assert!(v.ed.undo(), "the drag is one undo step");
        assert_eq!(picked_layer(&v).from, from);
        // Its end pose: made its own and placed on its own.
        press(&mut v, Btn::Fx(FxAct::EndPose(true)));
        draw(&mut v);
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        gizmo_drag_by(&mut v, 0.0, -60.0, ctrl);
        let l = picked_layer(&v);
        assert_eq!(l.from, from, "the start pose stays");
        assert!(
            (l.to.unwrap().size - from.size * 2.0).abs() <= 1.0,
            "up 60 doubles it"
        );
        press(&mut v, Btn::Fx(FxAct::Moves));
        assert!(picked_layer(&v).to.is_none());
        assert!(!v.fx_end);
        press(&mut v, Btn::Inc(Field::Fx(CF::Seen)));
        press(&mut v, Btn::Dec(Field::Fx(CF::Seen)));
        assert_eq!(picked_layer(&v).from.alpha, 0.95);
    }

    #[test]
    fn a_picture_block_takes_its_pictures_from_the_maps_folder() {
        use crate::tko::clips::Show;
        let mut v = clips_view();
        let n = v.ed.clips().len();
        put_fx(&mut v, preset("Picture"));
        assert_eq!(v.ed.clips().len(), n, "no picture in the folder, no block");
        assert!(v.status.contains("folder"));
        let dir = v.ed.path.parent().unwrap().to_path_buf();
        for name in ["b.png", "a.jpg"] {
            image::RgbImage::new(4, 2).save(dir.join(name)).unwrap();
        }
        put_fx(&mut v, preset("Logo on the beat"));
        draw(&mut v);
        let l = picked_layer(&v);
        assert_eq!(
            l.show,
            Show::Picture {
                file: "a.jpg".into()
            }
        );
        assert!(l.behind);
        press(&mut v, Btn::Fx(FxAct::Picture(1)));
        assert_eq!(
            picked_layer(&v).show,
            Show::Picture {
                file: "b.png".into()
            }
        );
        press(&mut v, Btn::Fx(FxAct::LayerText(true)));
        assert!(matches!(picked_layer(&v).show, Show::Text { .. }));
        // Its other settings draw, and the shelf's < > don't turn it into another effect.
        press(&mut v, Btn::Fx(FxAct::What(1)));
        assert!(v.ed.clip(v.fx_sel.unwrap()).unwrap().layer.is_some());
        draw(&mut v);
        assert!(v.buttons.iter().any(|(_, b)| *b == Btn::Fx(FxAct::Behind)));
    }

    #[test]
    fn keys_1_to_9_record_shelf_effects_live_on_the_clip_rows() {
        let mut v = clips_view();
        let n = v.ed.clips().len();
        let key = |v: &mut View, k: KeyCode| v.key(k, false, Keys::default(), None);
        v.set_time(2000.0);
        let a = v.ed.snapped(2000.0);
        key(&mut v, KeyCode::Digit2);
        assert_eq!(v.fx_live, vec![(1, a)]);
        assert_eq!(v.ed.clips().len(), n, "nothing until it ends");
        v.set_time(6000.0);
        draw(&mut v);
        let b = v.ed.snapped(6000.0);
        key(&mut v, KeyCode::Digit2);
        assert!(v.fx_live.is_empty());
        let made = &v.ed.clips()[n..];
        assert_eq!(made.len(), 1);
        assert_eq!((made[0].start, made[0].end), (a, b));
        let shelf = (crate::editor::clips::PRESETS[1].make)(a, b, 1.0);
        assert_eq!(
            made[0].what, shelf[0].what,
            "the second effect of the shelf"
        );
        assert!(v.ed.undo(), "one undo step");
        assert_eq!(v.ed.clips().len(), n);
        // Esc drops one being recorded; ending where it started makes it a beat long.
        key(&mut v, KeyCode::Digit1);
        key(&mut v, KeyCode::Escape);
        assert!(v.fx_live.is_empty());
        key(&mut v, KeyCode::Digit1);
        key(&mut v, KeyCode::Digit1);
        let c = v.ed.clips().last().unwrap();
        assert!((c.end - c.start - v.ed.beat_at(c.start)).abs() < 1e-6);
        // Elsewhere the digits still pick tools.
        press(&mut v, Btn::C(Cmd::Mode(Mode::Compose)));
        key(&mut v, KeyCode::Digit2);
        assert!(v.fx_live.is_empty());
        assert_eq!(v.ed.tool, Tool::Note);
    }

    #[test]
    fn the_manuals_example_lays_clips_over_a_plain_map_in_one_undo_step() {
        crate::lang::set(crate::lang::Lang::En);
        let mut v = view();
        assert!(!v.ed.is_tko());
        let ch = manual_text::chapters()
            .iter()
            .position(|c| c.title == "Effect clips")
            .unwrap();
        v.open_manual();
        press(&mut v, Btn::Man(manual::ManAct::Chapter(ch as u8)));
        press(&mut v, Btn::Man(manual::ManAct::Try));
        assert!(v.modal.is_none());
        assert!(
            v.ed.is_tko() && v.clip_mode(),
            "made a .tko and opened the clips"
        );
        let clips = v.ed.clips().to_vec();
        assert!(clips.len() >= 5);
        assert!(clips.iter().any(|c| c.layer.is_some()), "with a title");
        let rows: std::collections::BTreeSet<u8> = clips.iter().map(|c| c.lane).collect();
        assert_eq!(rows.len(), clips.len(), "each on its own row");
        draw(&mut v);
        assert!(v.ed.undo());
        assert!(v.ed.clips().is_empty(), "one undo step takes it all away");
    }

    fn put(v: &mut View, kind: Kind, x: f32, y: f32) -> u32 {
        let id = v.ed.add_node(kind, x, y).unwrap();
        draw(v);
        id
    }

    /// Drags from the output of `from` to input `port` of `to` with the mouse.
    fn wire_up(v: &mut View, from: u32, to: u32, port: usize) {
        let a = v.out_pos(v.ed.node(from).unwrap());
        let b = v.in_pos(v.ed.node(to).unwrap(), port);
        v.mouse_down(a.0, a.1, Keys::default(), None);
        v.mouse_move((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, Keys::default());
        v.mouse_up(b.0, b.1, Keys::default());
    }

    #[test]
    fn the_nodes_page_needs_a_tko_and_replaces_the_timeline_with_a_canvas() {
        let mut v = view();
        press(&mut v, Btn::GPage(3));
        draw(&mut v);
        assert!(!v.node_mode(), "a plain .osu has no nodes");
        let mut v = nodes_view();
        assert!(v.node_mode(), "{}", v.status);
        let c = draw(&mut v);
        assert!(!c.shapes.is_empty());
        // A click on the strip moves the playhead; one on the canvas does not.
        let s = v.layout.strip;
        click(&mut v, 400.0, s[1] + 10.0);
        assert!((v.ed.time - v.t_at(400.0)).abs() < 1.0);
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn nodes_are_added_from_the_palette_wired_by_dragging_and_edited() {
        let mut v = nodes_view();
        press(&mut v, Btn::N(NAct::Add(Kind::OnBeat)));
        let beat = v.n_sel.unwrap();
        press(&mut v, Btn::N(NAct::Cat(4)));
        press(&mut v, Btn::N(NAct::Add(Kind::Pulse)));
        let pulse = v.n_sel.unwrap();
        assert_ne!(beat, pulse);
        // Far apart, so the boxes don't cover each other's dots.
        v.ed.move_node(beat, 20.0, 20.0, false);
        v.ed.move_node(pulse, 260.0, 20.0, false);
        draw(&mut v);
        let wave = put(&mut v, Kind::Wave, 20.0, 90.0);
        // A number into a trigger input is refused with a reason, and is no undo step.
        wire_up(&mut v, wave, pulse, 0);
        assert_eq!(v.ed.node(pulse).unwrap().inputs, [None, None]);
        assert!(v.status.contains("trigger"), "{}", v.status);
        wire_up(&mut v, beat, pulse, 0);
        assert_eq!(v.ed.node(pulse).unwrap().inputs, [Some(beat), None]);
        // The wire is drawn and the preview still builds.
        draw(&mut v);
        assert!(v.game.is_some(), "{:?}", v.game_err);
        // Numbers, target and easing of the selected node.
        v.n_sel = Some(pulse);
        press(&mut v, Btn::N(NAct::Param(0, 1)));
        assert!(v.ed.node(pulse).unwrap().param(0) > 0.1);
        press(
            &mut v,
            Btn::N(NAct::SetTarget(crate::tko::graph::Target::Field(
                crate::tko::gimmick::FieldProp::Zoom,
            ))),
        );
        assert!(v.ed.node(pulse).unwrap().target.is_some());
        let ease = v.ed.node(pulse).unwrap().ease;
        press(&mut v, Btn::N(NAct::Ease));
        assert_ne!(v.ed.node(pulse).unwrap().ease, ease);
        press(&mut v, Btn::N(NAct::NoTarget));
        assert!(v.ed.node(pulse).unwrap().target.is_none());
        // Right-click on an input dot lifts the wire; undo puts it back.
        let p = v.in_pos(v.ed.node(pulse).unwrap(), 0);
        v.right_click(p.0, p.1);
        assert_eq!(v.ed.node(pulse).unwrap().inputs, [None, None]);
        assert!(v.ed.undo());
        assert_eq!(v.ed.node(pulse).unwrap().inputs, [Some(beat), None]);
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn a_node_number_is_typed_picked_from_a_list_and_made_from_a_recipe() {
        use crate::tko::graph::Target;
        use crate::tko::recipes::Recipe;
        let mut v = nodes_view();
        press(&mut v, Btn::N(NAct::Cat(4)));
        press(&mut v, Btn::N(NAct::Add(Kind::Pulse)));
        let pulse = v.n_sel.unwrap();
        // Click a number, type over it, Enter applies it (clamped by the node's own range).
        press(&mut v, Btn::N(NAct::Edit(0)));
        assert!(v.n_typing.is_some());
        for k in [KeyCode::Digit0, KeyCode::Period, KeyCode::Digit2] {
            v.key(k, false, Keys::default(), None);
        }
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert!(v.n_typing.is_none());
        assert!((v.ed.node(pulse).unwrap().param(0) - 0.2).abs() < 1e-9);
        // Escape throws the typing away.
        press(&mut v, Btn::N(NAct::Edit(0)));
        v.key(KeyCode::Digit9, false, Keys::default(), None);
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!((v.ed.node(pulse).unwrap().param(0) - 0.2).abs() < 1e-9);
        // The target comes from a dropdown that closes once something is picked.
        press(&mut v, Btn::N(NAct::Open(nodes::Pick::Target)));
        assert_eq!(v.n_pick, Some(nodes::Pick::Target));
        draw(&mut v);
        press(
            &mut v,
            Btn::N(NAct::SetTarget(Target::Field(
                crate::tko::gimmick::FieldProp::Glitch,
            ))),
        );
        assert_eq!(v.n_pick, None);
        assert_eq!(
            v.ed.node(pulse).unwrap().target,
            Some(Target::Field(crate::tko::gimmick::FieldProp::Glitch))
        );
        // A recipe drops its wired nodes in one undo step.
        let before = v.ed.gimmick().unwrap().graph.nodes.len();
        press(&mut v, Btn::N(NAct::AddRecipe(Recipe::KiaiDrop)));
        let after = v.ed.gimmick().unwrap().graph.nodes.len();
        assert_eq!(after, before + 4);
        draw(&mut v);
        assert!(v.game.is_some(), "{:?}", v.game_err);
        v.ed.undo();
        assert_eq!(v.ed.gimmick().unwrap().graph.nodes.len(), before);
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn m_drops_a_mark_on_the_playhead_and_shift_m_takes_it_away() {
        let mut v = nodes_view();
        v.ed.time = 3000.0;
        v.run(Cmd::EffectMark, None);
        assert_eq!(v.ed.gimmick().unwrap().marks.len(), 1);
        v.run(Cmd::EffectMark, None);
        assert_eq!(v.ed.gimmick().unwrap().marks.len(), 1, "no doubles");
        draw(&mut v);
        v.ed.time = 3200.0;
        v.run(Cmd::EffectUnmark, None);
        assert!(v.ed.gimmick().unwrap().marks.is_empty());
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn a_wire_picked_up_by_its_end_moves_and_dropping_on_nothing_removes_it() {
        let mut v = nodes_view();
        let beat = put(&mut v, Kind::OnBeat, 20.0, 20.0);
        let a = put(&mut v, Kind::Once, 260.0, 20.0);
        let b = put(&mut v, Kind::Once, 260.0, 90.0);
        wire_up(&mut v, beat, a, 0);
        assert_eq!(v.ed.node(a).unwrap().inputs, [Some(beat)]);
        // Take it off `a` and drop it on `b`.
        let from = v.in_pos(v.ed.node(a).unwrap(), 0);
        let to = v.in_pos(v.ed.node(b).unwrap(), 0);
        v.mouse_down(from.0, from.1, Keys::default(), None);
        assert!(matches!(v.drag, Drag::Wire { from } if from == beat));
        v.mouse_up(to.0, to.1, Keys::default());
        assert_eq!(v.ed.node(a).unwrap().inputs, [None]);
        assert_eq!(v.ed.node(b).unwrap().inputs, [Some(beat)]);
        // Dropped on nothing: gone.
        let from = v.in_pos(v.ed.node(b).unwrap(), 0);
        v.mouse_down(from.0, from.1, Keys::default(), None);
        v.mouse_up(from.0 + 5.0, from.1 + 60.0, Keys::default());
        assert_eq!(v.ed.node(b).unwrap().inputs, [None]);
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn nodes_drag_the_canvas_pans_and_zooms_and_delete_unwires() {
        let mut v = nodes_view();
        let a = put(&mut v, Kind::OnStart, 20.0, 20.0);
        let b = put(&mut v, Kind::Once, 260.0, 20.0);
        wire_up(&mut v, a, b, 0);
        // Drag a node by its header: one undo step.
        let r = v.node_rect(v.ed.node(b).unwrap());
        let (x, y) = (r[0] + 30.0, r[1] + 4.0);
        v.mouse_down(x, y, Keys::default(), None);
        for i in 1..=8 {
            v.mouse_move(x + i as f32 * 6.0, y + i as f32 * 3.0, Keys::default());
        }
        v.mouse_up(x + 48.0, y + 24.0, Keys::default());
        let moved = v.ed.node(b).unwrap().x;
        assert!(moved > 260.0 && v.n_sel == Some(b));
        assert!(v.ed.undo());
        assert_eq!(v.ed.node(b).unwrap().x, 260.0);
        // Dragging empty canvas pans it; the wheel zooms about the pointer.
        let n = v.layout.nodes;
        let (ex, ey) = (n[0] + n[2] - 40.0, n[1] + n[3] - 40.0);
        v.mouse_down(ex, ey, Keys::default(), None);
        v.mouse_move(ex - 30.0, ey - 10.0, Keys::default());
        v.mouse_up(ex - 30.0, ey - 10.0, Keys::default());
        assert!(v.n_pan.0 > 0.0 && v.n_pan.1 > 0.0);
        assert!(v.n_sel.is_none());
        let before = v.to_world(ex, ey);
        v.mouse = (ex, ey);
        v.wheel(3, Keys::default());
        assert!(v.n_zoom > 1.0 && v.n_zoom <= nodes::MAX_ZOOM);
        let after = v.to_world(ex, ey);
        assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01);
        for _ in 0..60 {
            v.wheel(-1, Keys::default());
        }
        assert_eq!(v.n_zoom, nodes::MIN_ZOOM);
        // Far out the canvas still draws (boxes shrink to blocks), and Fit frames every node.
        draw(&mut v);
        v.node_fit();
        assert!(v.n_zoom >= nodes::MIN_ZOOM && v.n_zoom <= 1.0);
        draw(&mut v);
        // Deleting a node (right-click on its body) unwires what it fed.
        let r = v.node_rect(v.ed.node(a).unwrap());
        v.right_click(r[0] + r[2] / 2.0, r[1] + 3.0);
        assert!(v.ed.node(a).is_none());
        assert_eq!(v.ed.node(b).unwrap().inputs, [None]);
        // Delete key on the selected node.
        v.n_sel = Some(b);
        v.key(KeyCode::Delete, false, Keys::default(), None);
        assert!(v.ed.node(b).is_none());
        assert!(v.ed.chart.dirty);
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn a_node_lights_up_while_it_fires_in_the_preview() {
        let mut v = nodes_view();
        let beat = put(&mut v, Kind::OnBeat, 20.0, 20.0);
        let start = v.ed.chart.timing[0].time;
        v.mark_stale();
        v.set_time(start + 50.0);
        draw(&mut v);
        assert!(v.lit(beat), "just after a beat");
        v.set_time(start + 400.0);
        draw(&mut v);
        assert!(!v.lit(beat), "between beats");
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn the_seed_steps_and_saves_with_the_map() {
        let mut v = nodes_view();
        press(&mut v, Btn::N(NAct::Seed(1)));
        press(&mut v, Btn::N(NAct::Seed(1)));
        assert_eq!(v.ed.gimmick().unwrap().graph.seed, 2);
        press(&mut v, Btn::N(NAct::Seed(-1)));
        assert_eq!(v.ed.gimmick().unwrap().graph.seed, 1);
        put(&mut v, Kind::Random, 20.0, 20.0);
        let text = v.ed.chart.to_text().unwrap();
        let back = crate::editor::chart::Chart::parse_tko(&text).unwrap();
        assert_eq!(back.gimmick.unwrap().graph, v.ed.gimmick().unwrap().graph);
        let _ = std::fs::remove_file(&v.ed.path);
    }

    fn key(v: &mut View, code: KeyCode) {
        v.key(code, false, Keys::default(), None);
    }

    fn ctrl() -> Keys {
        Keys {
            ctrl: true,
            ..Keys::default()
        }
    }

    #[test]
    fn the_music_is_drawn_under_the_notes_unless_switched_off() {
        let mut v = view();
        let shapes = |v: &mut View| draw(v).shapes.len();
        let without = shapes(&mut v);
        // A loud song a minute long.
        let song: Vec<f32> = (0..48_000 * 60 * 2)
            .map(|i| ((i / 2) as f32 * 0.05).sin() * 0.8)
            .collect();
        v.wave = Some(Arc::new(super::super::wave::Wave::build(
            &song, 48_000.0, 1.0,
        )));
        let with = shapes(&mut v);
        assert!(with > without + 100, "{without} -> {with}");
        press(&mut v, Btn::C(Cmd::Waveform));
        assert!(!v.wave_on);
        // (The status line says so, which is a few shapes of text.)
        assert!(shapes(&mut v) < without + 60);
    }

    #[test]
    fn moving_the_playhead_while_playing_plays_on_from_there() {
        let mut v = view();
        draw(&mut v);
        // Playing for a second from the start.
        v.playing = Some((Instant::now() - std::time::Duration::from_secs(1), 0.0));
        v.update(Instant::now(), None);
        assert!(v.ed.time >= 900.0);
        // A click on the song overview, as a drag on the ruler would.
        let [ox, oy, ow, oh] = v.layout.overview;
        let x = ox + ow * 0.5;
        v.mouse_down(x, oy + oh / 2.0, Keys::default(), None);
        v.mouse_up(x, oy + oh / 2.0, Keys::default());
        let to = v.ed.time;
        assert!(to > 2000.0, "the playhead jumped ({to})");
        v.update(Instant::now(), None);
        assert!(v.playing.is_some(), "still playing");
        assert!(
            (v.ed.time - to).abs() < 200.0,
            "and it plays on from there, not from where it was ({} vs {to})",
            v.ed.time
        );
    }

    #[test]
    fn w_e_and_r_set_the_next_note_or_the_selected_ones() {
        let mut v = view();
        // Nothing selected: they set what the next note is.
        key(&mut v, KeyCode::KeyW);
        assert!(v.ed.kat);
        key(&mut v, KeyCode::KeyE);
        assert!(v.ed.big);
        draw(&mut v);
        let y = lane_y(&v);
        click_t(&mut v, 3130.0, y);
        let made =
            v.ed.chart
                .objects
                .iter()
                .find(|o| o.time == 3125.0)
                .unwrap()
                .clone();
        assert!(made.taiko() == Taiko::Kat && made.big());
        // The note just placed is selected, but with the Note tool the keys are still for the
        // next one: the placed note keeps its colour.
        assert_eq!(v.ed.selection.len(), 1);
        key(&mut v, KeyCode::KeyW);
        assert!(!v.ed.kat, "the note in hand changed");
        assert!(v.ed.chart.object(made.id).unwrap().taiko() == Taiko::Kat);
        key(&mut v, KeyCode::KeyW);
        assert!(v.ed.chart.object(made.id).unwrap().big());
        // With the Select tool and a note selected they change that note, and toggle back.
        v.ed.tool = Tool::Select;
        v.ed.selection = [made.id].into();
        key(&mut v, KeyCode::KeyW);
        assert_eq!(v.ed.chart.object(made.id).unwrap().taiko(), Taiko::Don);
        key(&mut v, KeyCode::KeyR);
        assert_eq!(v.ed.chart.object(made.id).unwrap().taiko(), Taiko::Kat);
        key(&mut v, KeyCode::KeyE);
        assert!(!v.ed.chart.object(made.id).unwrap().big());
        assert!(v.ed.undo(), "each is an undo step");
    }

    #[test]
    fn a_click_with_the_note_tool_paints_a_placed_note_with_the_note_in_hand() {
        let mut v = view();
        draw(&mut v);
        let y = lane_y(&v);
        // Place a don, then pick a kat: the don stays.
        v.ed.kat = false;
        v.ed.big = false;
        click_t(&mut v, 6000.0, y);
        let placed =
            v.ed.chart
                .objects
                .iter()
                .find(|o| o.time == 6000.0)
                .unwrap()
                .id;
        key(&mut v, KeyCode::KeyW);
        assert_eq!(v.ed.chart.object(placed).unwrap().taiko(), Taiko::Don);
        // Click on it with the kat in hand: it is a kat now, and no note was added.
        let count = v.ed.chart.objects.len();
        let x = v.x_of(6000.0);
        click(&mut v, x, y);
        assert_eq!(v.ed.chart.object(placed).unwrap().taiko(), Taiko::Kat);
        assert_eq!(v.ed.chart.objects.len(), count);
        // The same colour again just selects it; big goes on the same way.
        click(&mut v, x, y);
        assert_eq!(v.ed.chart.object(placed).unwrap().taiko(), Taiko::Kat);
        key(&mut v, KeyCode::KeyE);
        click(&mut v, x, y);
        assert!(v.ed.chart.object(placed).unwrap().big());
        // One undo step each.
        assert!(v.ed.undo());
        assert!(!v.ed.chart.object(placed).unwrap().big());
    }

    #[test]
    fn recolouring_keeps_a_clap_and_leaves_rolls_alone() {
        let mut v = view();
        let id = v.ed.place_hit(7000.0, true).unwrap();
        v.ed.chart
            .objects
            .iter_mut()
            .find(|o| o.id == id)
            .unwrap()
            .sound = crate::editor::chart::SOUND_CLAP;
        v.ed.kat = true;
        v.ed.big = false;
        assert!(!v.ed.recolour(id), "already a kat: the clap stays");
        v.ed.kat = false;
        assert!(v.ed.recolour(id));
        assert_eq!(v.ed.chart.object(id).unwrap().sound, 0);
        let roll = v.ed.place_roll(8000.0, 8400.0).unwrap();
        v.ed.kat = true;
        assert!(!v.ed.recolour(roll));
    }

    #[test]
    fn a_click_on_a_note_selects_it_with_the_note_tool_and_a_second_one_goes_to_it() {
        let mut v = view();
        draw(&mut v);
        assert_eq!(v.ed.tool, Tool::Note, "notes are placed from the start");
        let (x, y) = (v.x_of(1000.0), lane_y(&v));
        let count = v.ed.chart.objects.len();
        click(&mut v, x, y);
        assert_eq!(
            v.ed.chart.objects.len(),
            count,
            "no second note on top of it"
        );
        assert_eq!(v.ed.selection.len(), 1);
        v.ed.time = 5000.0;
        click(&mut v, x, y);
        assert_eq!(v.ed.time, 1000.0, "double click puts the playhead on it");
    }

    #[test]
    fn a_roll_can_be_made_with_two_clicks_and_right_click_cancels() {
        let mut v = view();
        draw(&mut v);
        v.ed.tool = Tool::Roll;
        let y = lane_y(&v);
        click_t(&mut v, 5000.0, y);
        assert_eq!(v.roll_start, Some(5000.0), "the start waits for the end");
        assert!(v.placing().is_some());
        click_t(&mut v, 5500.0, y);
        assert!(v.roll_start.is_none());
        let roll =
            v.ed.chart
                .objects
                .iter()
                .find(|o| o.time == 5000.0)
                .unwrap();
        assert_eq!(roll.taiko(), Taiko::Roll);
        assert_eq!(v.ed.end_of(roll), 5500.0);
        // Cancelled before the end.
        click_t(&mut v, 7000.0, y);
        v.right_click(v.x_of(7200.0), y);
        assert!(v.roll_start.is_none());
        assert!(v.ed.chart.objects.iter().all(|o| o.time != 7000.0));
        // A denden the same way.
        v.ed.tool = Tool::Swell;
        click_t(&mut v, 6000.0, y);
        click_t(&mut v, 6500.0, y);
        assert!(
            v.ed.chart
                .objects
                .iter()
                .any(|o| o.time == 6000.0 && o.taiko() == Taiko::Swell)
        );
    }

    #[test]
    fn shift_ignores_the_grid_while_dragging() {
        let mut v = view();
        draw(&mut v);
        let y = lane_y(&v);
        let shift = Keys {
            shift: true,
            ..Keys::default()
        };
        let (a, b) = (v.x_of(1000.0), v.x_of(1237.0));
        v.mouse_down(a, y, Keys::default(), None);
        v.mouse_move(b, y, shift);
        v.mouse_up(b, y, shift);
        assert!(v.ed.chart.objects.iter().any(|o| o.time == 1237.0));
    }

    #[test]
    fn the_middle_button_pans_the_timeline() {
        let mut v = view();
        draw(&mut v);
        let (x, y) = (400.0, lane_y(&v));
        let start = v.view_start;
        v.middle(true, x, y);
        v.mouse_move(x - 50.0, y, Keys::default());
        v.middle(false, x - 50.0, y);
        assert_eq!(v.view_start, start + 50.0 * v.ms_per_px);
        assert!(matches!(v.drag, Drag::None));
    }

    #[test]
    fn bookmarks_are_keys_stay_in_the_file_and_make_the_map_modified() {
        let mut v = view();
        v.ed.time = 2000.0;
        v.key(KeyCode::KeyB, false, ctrl(), None);
        assert_eq!(v.ed.bookmarks, [2000.0]);
        assert!(v.ed.modified());
        v.ed.time = 4000.0;
        v.key(KeyCode::KeyB, false, ctrl(), None);
        v.key(KeyCode::ArrowLeft, false, ctrl(), None);
        assert_eq!(v.ed.time, 2000.0);
        v.key(KeyCode::ArrowRight, false, ctrl(), None);
        assert_eq!(v.ed.time, 4000.0);
        v.save();
        assert!(!v.ed.modified(), "{}", v.status);
        let text = std::fs::read_to_string(&v.ed.path).unwrap();
        assert!(text.contains("Bookmarks:2000,4000"), "{text}");
        let again = Editor::open(v.ed.path.clone()).unwrap();
        assert_eq!(again.bookmarks, [2000.0, 4000.0]);
        // Removing the nearest one.
        v.ed.time = 4100.0;
        v.key(
            KeyCode::KeyB,
            false,
            Keys {
                ctrl: true,
                shift: true,
                ..Keys::default()
            },
            None,
        );
        assert_eq!(v.ed.bookmarks, [2000.0]);
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn every_save_that_went_through_counts_once_for_the_cartographer_medal() {
        let mut v = view();
        assert_eq!(v.take_saves(), 0);
        v.save();
        v.save();
        assert_eq!(v.take_saves(), 2, "{}", v.status);
        assert_eq!(v.take_saves(), 0);
        // A save that fails isn't one.
        let path = v.ed.path.clone();
        v.ed.path = path.join("missing").join("map.osu");
        v.save();
        assert!(v.status.starts_with("can't save"), "{}", v.status);
        assert_eq!(v.take_saves(), 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn selection_keys_nudge_clone_reverse_and_flip() {
        let mut v = view();
        v.ed.select_all();
        let n = v.ed.chart.objects.len();
        v.key(KeyCode::KeyD, false, ctrl(), None);
        assert!(v.ed.chart.objects.len() > n, "{}", v.status);
        let mut w = view();
        w.ed.selection = w.ed.chart.objects.iter().take(3).map(|o| o.id).collect();
        let before: Vec<f64> = w.ed.chart.objects.iter().take(3).map(|o| o.time).collect();
        w.key(KeyCode::KeyK, false, Keys::default(), None);
        let after: Vec<f64> = w.ed.chart.objects.iter().take(3).map(|o| o.time).collect();
        assert!(after.iter().zip(&before).all(|(a, b)| a > b), "later");
        w.key(KeyCode::KeyJ, false, Keys::default(), None);
        let back: Vec<f64> = w.ed.chart.objects.iter().take(3).map(|o| o.time).collect();
        assert_eq!(back, before);
        w.key(KeyCode::KeyG, false, ctrl(), None);
        let rev: Vec<f64> = w.ed.chart.objects.iter().take(3).map(|o| o.time).collect();
        assert_eq!(rev, before, "the times are the same set");
        let kinds = |v: &View| -> Vec<Taiko> {
            v.ed.chart
                .objects
                .iter()
                .take(3)
                .map(|o| o.taiko())
                .collect()
        };
        let a = kinds(&w);
        w.key(KeyCode::KeyQ, false, Keys::default(), None);
        assert_ne!(a, kinds(&w), "flip");
    }

    #[test]
    fn ctrl_l_asks_twice_then_throws_the_changes_away() {
        let mut v = view();
        let count = v.ed.chart.objects.len();
        assert!(v.ed.place_hit(7000.0, false).is_some());
        v.key(KeyCode::KeyL, false, ctrl(), None);
        assert_eq!(v.ed.chart.objects.len(), count + 1, "asked first");
        v.key(KeyCode::KeyL, false, ctrl(), None);
        assert_eq!(v.ed.chart.objects.len(), count);
        assert!(!v.ed.modified());
    }

    #[test]
    fn the_function_keys_switch_modes_and_the_panel_follows() {
        let mut v = view();
        for (k, m) in [
            (KeyCode::F2, Mode::Gimmicks),
            (KeyCode::F3, Mode::Timing),
            (KeyCode::F4, Mode::Effects),
            (KeyCode::F1, Mode::Compose),
        ] {
            key(&mut v, k);
            assert_eq!(v.mode, m);
            let c = draw(&mut v);
            assert!(!c.shapes.is_empty());
        }
        // Timing gives the velocity graph the room; Compose has less of it.
        let compose = Layout::new(853.0, Mode::Compose, false).graph[3];
        let timing = Layout::new(853.0, Mode::Timing, false).graph[3];
        assert!(timing > compose);
        // In Compose the graph is read only: a click there adds no line.
        let g = v.layout.graph;
        let lines = v.ed.chart.timing.len();
        click(&mut v, 300.0, g[1] + g[3] / 2.0);
        assert_eq!(v.ed.chart.timing.len(), lines);
        assert!(v.status.contains("Timing mode"), "{}", v.status);
    }

    #[test]
    fn the_menus_open_run_and_close() {
        let mut v = view();
        draw(&mut v);
        // Click "File", then "Save".
        let (r, _) = *v.buttons.iter().find(|(_, b)| *b == Btn::Menu(0)).unwrap();
        click(&mut v, r[0] + 3.0, r[1] + 3.0);
        assert_eq!(v.menu, Some(0));
        assert!(v.ed.place_hit(7000.0, false).is_some());
        assert!(v.ed.modified());
        draw(&mut v);
        let r = v
            .buttons
            .iter()
            .rev()
            .find(|(_, b)| *b == Btn::C(Cmd::Save))
            .map(|(r, _)| *r)
            .unwrap();
        click(&mut v, r[0] + 3.0, r[1] + 3.0);
        assert!(v.menu.is_none() && !v.ed.modified(), "{}", v.status);
        // Esc closes an open menu without leaving.
        v.menu = Some(1);
        draw(&mut v);
        assert!(matches!(
            v.key(KeyCode::Escape, false, Keys::default(), None),
            KeyResult::Handled
        ));
        assert!(v.menu.is_none() && !v.exit);
        // A click outside closes it and does nothing else.
        v.menu = Some(1);
        draw(&mut v);
        let count = v.ed.chart.objects.len();
        let y = lane_y(&v);
        click_t(&mut v, 9500.0, y);
        assert!(v.menu.is_none());
        assert_eq!(v.ed.chart.objects.len(), count);
        let _ = std::fs::remove_file(&v.ed.path);
    }

    #[test]
    fn every_menu_item_has_a_command_and_the_screen_draws_with_each_overlay() {
        let mut v = view();
        for m in 0..menu::MENUS.len() {
            v.menu = Some(m);
            draw(&mut v);
        }
        v.menu = None;
        for mode in Mode::ALL {
            v.set_mode(mode);
            v.sheet = true;
            draw(&mut v);
            v.sheet = false;
            v.tw = true;
            draw(&mut v);
            v.tw = false;
            v.modal = Some(Modal::Leave);
            draw(&mut v);
            v.modal = None;
            v.open_upload();
            draw(&mut v);
            v.modal = None;
            v.open_manual();
            draw(&mut v);
            v.modal = None;
        }
        // A tooltip appears after the pointer rests on a button.
        v.set_mode(Mode::Compose);
        draw(&mut v);
        let (r, _) = *v
            .buttons
            .iter()
            .find(|(_, b)| *b == Btn::C(Cmd::Play))
            .unwrap();
        v.mouse_move(r[0] + 3.0, r[1] + 3.0, Keys::default());
        v.moved_at = Instant::now() - std::time::Duration::from_secs(1);
        let before = draw(&mut v).shapes.len();
        v.moved_at = Instant::now();
        assert!(
            draw(&mut v).shapes.len() < before,
            "the tip is drawn once the pointer has rested"
        );
    }

    #[test]
    fn the_timing_window_selects_seeks_and_leaves_the_timeline_alive() {
        let mut v = view();
        press(&mut v, Btn::C(Cmd::TimingList));
        assert!(v.tw);
        draw(&mut v);
        assert!(v.windowed());
        let [_, wy, _, wh] = v.layout.window;
        assert!(
            v.layout.timeline[1] > wy + wh,
            "the timeline sits under the window"
        );
        let green =
            v.ed.chart
                .timing
                .iter()
                .find(|p| !p.is_red())
                .unwrap()
                .clone();
        let row = |v: &View, id: u64| {
            v.buttons
                .iter()
                .find(|(_, b)| *b == Btn::Line(id))
                .map(|(r, _)| *r)
                .unwrap()
        };
        let r = row(&v, green.id);
        click(&mut v, r[0] + 5.0, r[1] + 5.0);
        assert_eq!(v.sel_line, Some(green.id));
        assert_eq!(v.ed.time, green.time);
        // Ctrl adds the red row, Shift takes the range between.
        draw(&mut v);
        let red = v.ed.chart.timing.iter().find(|p| p.is_red()).unwrap().id;
        let r = row(&v, red);
        v.mouse_down(
            r[0] + 5.0,
            r[1] + 5.0,
            Keys {
                ctrl: true,
                ..Keys::default()
            },
            None,
        );
        v.mouse_up(r[0] + 5.0, r[1] + 5.0, Keys::default());
        assert_eq!(v.selected_lines().len(), 2);
        // The filter chips narrow the table.
        press(&mut v, Btn::TwFilter(1));
        assert!(
            v.tw_ids()
                .iter()
                .all(|id| v.ed.chart.timing_point(*id).unwrap().is_red())
        );
        press(&mut v, Btn::TwFilter(0));
        // The timeline still takes presses while the window is open: a note is selected.
        draw(&mut v);
        let o = v.ed.chart.objects[0].clone();
        let (x, y) = (v.x_of(o.time), lane_y(&v));
        click(&mut v, x, y);
        assert!(v.ed.selection.contains(&o.id));
        // Esc closes the window; so does the Close button.
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!(!v.tw);
        press(&mut v, Btn::C(Cmd::TimingList));
        press(&mut v, Btn::C(Cmd::TimingList));
        assert!(!v.tw);
    }

    #[test]
    fn the_timing_window_takes_copy_paste_and_delete_keys_on_any_page() {
        let mut v = view();
        assert_eq!(v.mode, Mode::Compose);
        press(&mut v, Btn::C(Cmd::TimingList));
        draw(&mut v);
        let greens = |v: &View| v.ed.chart.timing.iter().filter(|p| !p.is_red()).count();
        let ids: Vec<u64> =
            v.ed.chart
                .timing
                .iter()
                .filter(|p| !p.is_red())
                .map(|p| p.id)
                .collect();
        let n = ids.len();
        v.sel_line = Some(ids[0]);
        v.sel_extra = ids.iter().copied().collect();
        // Lines selected in F6 on the Compose page: Ctrl+C copies them, not the notes.
        v.key(KeyCode::KeyC, false, ctrl(), None);
        assert_eq!(v.status, format!("copied {n} lines"));
        v.ed.time = 20000.0;
        v.key(KeyCode::KeyV, false, ctrl(), None);
        assert_eq!(v.status, format!("pasted {n} lines"));
        assert_eq!(greens(&v), 2 * n);
        // Ctrl+A selects every line, Delete removes the selected ones.
        v.key(KeyCode::KeyA, false, ctrl(), None);
        assert_eq!(v.selected_lines().len(), v.ed.chart.timing.len());
        v.select_line(None);
        v.sel_line = Some(ids[0]);
        key(&mut v, KeyCode::Delete);
        assert_eq!(greens(&v), 2 * n - 1);
        // With F6 closed the keys go back to the notes.
        v.key(KeyCode::Escape, false, Keys::default(), None);
        v.ed.select_all();
        v.key(KeyCode::KeyC, false, ctrl(), None);
        assert_eq!(
            v.status,
            format!(
                "copied {} (00:01:000 - on the clipboard)",
                v.ed.chart.objects.len()
            )
        );
    }

    #[test]
    fn the_timing_window_edits_every_selected_line() {
        let mut v = view();
        press(&mut v, Btn::C(Cmd::TimingList));
        draw(&mut v);
        let all: Vec<u64> = v.ed.chart.timing.iter().map(|p| p.id).collect();
        v.sel_line = all.last().copied();
        v.sel_extra = all.iter().copied().collect();
        press(&mut v, Btn::Inc(Field::Volume));
        let vols: Vec<i32> = v.ed.chart.timing.iter().map(|p| p.volume).collect();
        assert!(vols.windows(2).all(|w| w[0] == w[1]), "{vols:?}");
        let set = v.ed.chart.timing[0].sample_set;
        press(&mut v, Btn::Inc(Field::Sample));
        let want = (set + 1).rem_euclid(4);
        assert!(v.ed.chart.timing.iter().all(|p| p.sample_set == want));
        // The index belongs to the same group; one undo takes back one edit.
        let idx = v.ed.chart.timing[0].sample_index;
        press(&mut v, Btn::Inc(Field::Index));
        assert!(v.ed.chart.timing.iter().all(|p| p.sample_index == idx + 1));
        v.ed.undo();
        assert!(v.ed.chart.timing.iter().all(|p| p.sample_index == idx));
    }

    #[test]
    fn the_timing_window_scrolls_and_follows_the_selection() {
        let mut v = view();
        for i in 0..40 {
            let _ =
                v.ed.chart
                    .insert_timing(crate::editor::chart::TimingPoint::green(
                        5000.0 + i as f64 * 100.0,
                        1.0,
                    ));
        }
        press(&mut v, Btn::C(Cmd::TimingList));
        draw(&mut v);
        let rows = v.tw_rows();
        let n = v.tw_ids().len();
        assert!(n > rows);
        v.mouse_move(100.0, 100.0, Keys::default());
        v.wheel(-2, Keys::default());
        assert_eq!(v.tw_scroll, 6);
        // Walking down past the last visible row scrolls the table along.
        let first = v.tw_ids()[0];
        v.pick_row(first, Keys::default(), None);
        for _ in 0..rows + 3 {
            assert!(v.tw_key(KeyCode::ArrowDown, Keys::default(), None));
            draw(&mut v);
        }
        let at = v
            .tw_ids()
            .iter()
            .position(|i| Some(*i) == v.sel_line)
            .unwrap();
        assert!(at >= v.tw_scroll && at < v.tw_scroll + rows);
        // The scroll bar drags.
        let [bx, by, bw, bh] = v.tw_bar;
        assert!(bh > 0.0);
        v.mouse_down(bx + bw / 2.0, by + bh, Keys::default(), None);
        assert_eq!(v.tw_scroll, n - rows);
        v.mouse_up(bx, by, Keys::default());
    }

    #[test]
    fn the_tour_walks_every_step_once_and_reports_it_ended() {
        let mut v = view();
        v.start_tour();
        assert_eq!(v.tour, Some(0));
        let mut steps = 0;
        while v.tour.is_some() && steps < 40 {
            let c = draw(&mut v);
            assert!(!c.shapes.is_empty());
            // A click that misses the card does nothing; the buttons move on.
            click(&mut v, 1.0, 1.0);
            assert!(v.tour.is_some());
            let (r, _) = *v.buttons.iter().find(|(_, b)| *b == Btn::TourNext).unwrap();
            click(&mut v, r[0] + 3.0, r[1] + 3.0);
            steps += 1;
        }
        assert!(v.tour.is_none() && steps > 5);
        assert!(v.take_tour_ended());
        assert!(!v.take_tour_ended(), "reported once");
        assert_eq!(v.mode, Mode::Compose, "the tour puts the editor back");
        // Esc skips it too.
        v.start_tour();
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!(v.tour.is_none() && v.take_tour_ended());
    }

    #[test]
    fn the_shortcut_sheet_lists_what_the_table_binds() {
        let mut v = view();
        press(&mut v, Btn::C(Cmd::Shortcuts));
        assert!(v.sheet);
        let c = draw(&mut v);
        assert!(!c.shapes.is_empty());
        // Every keyboard binding that has a label is in the sheet's source table.
        assert!(cmd::BINDS.iter().filter(|b| !b.label.is_empty()).count() > 40);
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!(!v.sheet);
        // The question mark opens it.
        v.key(
            KeyCode::Slash,
            false,
            Keys {
                shift: true,
                ..Keys::default()
            },
            None,
        );
        assert!(v.sheet);
    }

    #[test]
    fn song_setup_asks_an_osu_maps_edit_for_its_original_mapper() {
        use crate::editor::setup::Key;
        let named = |v: &View| {
            v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::Edit(Field::Meta(Key::BasedOn)))
        };
        let mut v = view();
        v.ed.chart.remove_key("Metadata", "BeatmapSetID");
        press(&mut v, Btn::C(Cmd::SongSetup));
        draw(&mut v);
        assert!(!named(&v), "a mapper's own map has no such box");
        // A map from osu!: the box is there, after Source on the way to Tags.
        v.ed.chart.set_key("Metadata", "BeatmapSetID", "123");
        draw(&mut v);
        assert!(named(&v));
        click_btn(&mut v, Btn::Edit(Field::Meta(Key::Source)));
        v.key(KeyCode::Tab, false, Keys::default(), None);
        assert!(matches!(v.typing, Some((Field::Meta(Key::BasedOn), _))));
        v.type_text("Someone Else");
        v.key(KeyCode::Tab, false, Keys::default(), None);
        assert!(matches!(v.typing, Some((Field::Meta(Key::Tags), _))));
        assert_eq!(v.ed.setting(Key::BasedOn), "Someone Else");
        assert_eq!(
            crate::custom::edit_of(&v.ed.chart.to_text().unwrap()),
            (Some(123), Some("Someone Else".to_string()))
        );
    }

    #[test]
    fn song_setup_types_names_steps_numbers_and_undoes() {
        use crate::editor::setup::Key;
        let mut v = view();
        press(&mut v, Btn::C(Cmd::SongSetup));
        assert_eq!(v.modal, Some(Modal::Setup));
        draw(&mut v);
        // The difficulty name: the first letter replaces it, Tab keeps it and goes on to Source.
        click_btn(&mut v, Btn::Edit(Field::Meta(Key::Version)));
        assert!(v.wants_text());
        v.type_text("Muzukashii");
        v.key(KeyCode::Tab, false, Keys::default(), None);
        assert_eq!(v.ed.setting(Key::Version), "Muzukashii");
        assert!(matches!(v.typing, Some((Field::Meta(Key::Source), _))));
        v.type_text("Original");
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert_eq!(v.ed.setting(Key::Source), "Original");
        assert!(v.label().ends_with("[Muzukashii]"));
        // Numbers: - and + step, and a typed one is kept in range.
        draw(&mut v);
        click_btn(&mut v, Btn::Inc(Field::Meta(Key::Od)));
        assert_eq!(v.ed.setting(Key::Od), "5.5");
        click_btn(&mut v, Btn::Edit(Field::Meta(Key::Hp)));
        assert!(!v.wants_text(), "a number is typed as keys");
        v.key(KeyCode::Digit1, false, Keys::default(), None);
        v.key(KeyCode::Digit4, false, Keys::default(), None);
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert_eq!(v.ed.setting(Key::Hp), "10");
        assert!(v.ed.modified());
        // The map stays playable: the preview is rebuilt with the new OD.
        draw(&mut v);
        assert!(v.setup_stars.is_some_and(|(_, s)| s.is_some()));
        // Ctrl+Z works in the window; Esc closes it.
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        v.key(KeyCode::KeyZ, false, ctrl, None);
        assert_eq!(v.ed.setting(Key::Hp), "5");
        assert_eq!(v.modal, Some(Modal::Setup));
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert_eq!(v.modal, None);
        for _ in 0..3 {
            v.key(KeyCode::KeyZ, false, ctrl, None);
        }
        assert_eq!(v.ed.setting(Key::Version), "Oni");
        assert!(!v.ed.modified());
    }

    #[test]
    fn a_picture_dropped_on_the_editor_becomes_the_background_once_confirmed() {
        let mut v = view();
        let dir = v.ed.path.parent().unwrap().to_path_buf();
        let outside = dir.join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("cover.jpg"), b"jpeg").unwrap();
        // Cancel: nothing happens.
        v.drop_picture(&outside.join("cover.jpg"));
        assert_eq!(v.modal, Some(Modal::Background));
        draw(&mut v);
        assert!(
            v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::C(Cmd::BackgroundUse))
        );
        press(&mut v, Btn::C(Cmd::Stay));
        assert_eq!(v.modal, None);
        assert!(!dir.join("cover.jpg").exists());
        assert_eq!(v.ed.background().as_deref(), Some("bg.png"));
        assert!(!v.ed.modified());
        // Enter says yes: copied in and set, saved with the map.
        v.drop_picture(&outside.join("cover.jpg"));
        v.key(KeyCode::Enter, false, Keys::default(), None);
        assert_eq!(v.modal, None);
        assert!(dir.join("cover.jpg").is_file());
        assert_eq!(v.ed.background().as_deref(), Some("cover.jpg"));
        assert!(v.ed.modified());
        v.run(Cmd::Save, None);
        assert!(!v.ed.modified(), "{}", v.status);
        let meta = crate::beatmap::read_meta_file(&v.ed.path).unwrap();
        assert_eq!(meta.background.as_deref(), Some("cover.jpg"));
    }

    #[test]
    fn a_dropped_gif_is_only_copied_never_made_the_background() {
        let mut v = view();
        let dir = v.ed.path.parent().unwrap().to_path_buf();
        let outside = dir.join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("spin.gif"), b"gif").unwrap();
        v.drop_picture(&outside.join("spin.gif"));
        assert_eq!(v.modal, None);
        assert!(dir.join("spin.gif").is_file());
        assert_eq!(v.ed.background().as_deref(), Some("bg.png"));
    }

    #[test]
    fn a_new_background_never_overwrites_another_picture_of_its_name() {
        let mut v = view();
        let dir = v.ed.path.parent().unwrap().to_path_buf();
        std::fs::write(dir.join("bg.png"), b"the old one").unwrap();
        let outside = dir.join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("bg.png"), b"a new one").unwrap();
        assert_eq!(
            v.ed.set_background_from(&outside.join("bg.png")).unwrap(),
            "bg 2.png"
        );
        assert_eq!(std::fs::read(dir.join("bg.png")).unwrap(), b"the old one");
        assert_eq!(std::fs::read(dir.join("bg 2.png")).unwrap(), b"a new one");
        assert_eq!(v.ed.background().as_deref(), Some("bg 2.png"));
        // The same picture again is the one already there; one from the folder is used as it is.
        assert_eq!(
            v.ed.set_background_from(&outside.join("bg.png")).unwrap(),
            "bg 2.png"
        );
        assert_eq!(
            v.ed.set_background_from(&dir.join("bg.png")).unwrap(),
            "bg.png"
        );
        // A comma or quote can't be in the event: the copy is named without them. (Windows
        // has no quotes in file names.)
        #[cfg(not(windows))]
        {
            std::fs::write(outside.join("a,b\"c.png"), b"x").unwrap();
            assert_eq!(
                v.ed.set_background_from(&outside.join("a,b\"c.png"))
                    .unwrap(),
                "a_b_c.png"
            );
        }
        std::fs::write(outside.join("a,b.png"), b"y").unwrap();
        assert_eq!(
            v.ed.set_background_from(&outside.join("a,b.png")).unwrap(),
            "a_b.png"
        );
        let text = v.ed.chart.to_text().unwrap();
        assert_eq!(
            crate::beatmap::read_meta_from(text.as_bytes())
                .unwrap()
                .background
                .as_deref(),
            Some("a_b.png")
        );
    }

    #[test]
    fn song_setup_shows_the_background_and_removes_it() {
        let mut v = view();
        press(&mut v, Btn::C(Cmd::SongSetup));
        draw(&mut v);
        for cmd in [Cmd::Background, Cmd::NoBackground] {
            assert!(v.buttons.iter().any(|(_, b)| *b == Btn::C(cmd)), "{cmd:?}");
        }
        press(&mut v, Btn::C(Cmd::NoBackground));
        assert_eq!(v.ed.background(), None);
        assert!(v.ed.modified());
        assert_eq!(v.modal, Some(Modal::Setup), "the window stays open");
        draw(&mut v);
        assert!(
            !v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::C(Cmd::NoBackground))
        );
        v.run(Cmd::Save, None);
        let text = std::fs::read_to_string(&v.ed.path).unwrap();
        assert!(!text.contains("0,0,\""), "{text}");
        assert!(
            menu::MENUS[0]
                .items
                .iter()
                .any(|i| matches!(i, menu::Item::Do(Cmd::Background)))
        );
    }

    #[test]
    fn the_preview_point_is_set_at_the_playhead_jumped_to_undone_and_cleared() {
        let mut v = view();
        assert_eq!(v.ed.preview_time(), None);
        v.set_time(2345.4);
        v.run(Cmd::PreviewHere, None);
        assert_eq!(v.ed.preview_time(), Some(2345.0));
        assert!(v.ed.modified());
        // Again at the same place: nothing to undo.
        v.run(Cmd::PreviewHere, None);
        assert!(v.status.contains("already"), "{}", v.status);
        v.set_time(9000.0);
        v.run(Cmd::PreviewJump, None);
        assert_eq!(v.ed.time, 2345.0);
        // The timeline and the whole-song bar show it.
        let shot = audit_draw(&mut v);
        assert!(shot.texts.iter().any(|(_, t)| t == "P"));
        // One undo step.
        v.run(Cmd::Undo, None);
        assert_eq!(v.ed.preview_time(), None);
        assert!(!v.ed.modified());
        v.run(Cmd::Redo, None);
        v.run(Cmd::Save, None);
        let meta = crate::beatmap::read_meta_file(&v.ed.path).unwrap();
        assert_eq!(meta.preview_time, 2345.0);
        // Cleared: -1, as osu! writes "not set".
        v.run(Cmd::PreviewClear, None);
        assert_eq!(v.ed.preview_time(), None);
        assert_eq!(
            v.ed.chart.get_key("General", "PreviewTime").as_deref(),
            Some("-1")
        );
        v.run(Cmd::PreviewClear, None);
        assert_eq!(v.status, "no preview point set");
        v.run(Cmd::PreviewJump, None);
        assert_eq!(v.status, "no preview point set");
        let timing = &menu::MENUS[3];
        assert_eq!(timing.name, "Timing");
        for cmd in [Cmd::PreviewHere, Cmd::PreviewJump, Cmd::PreviewClear] {
            assert!(
                timing
                    .items
                    .iter()
                    .any(|i| matches!(i, menu::Item::Do(c) if *c == cmd)),
                "{cmd:?}"
            );
        }
    }

    #[test]
    fn song_setup_sets_the_preview_point_to_the_playhead() {
        let mut v = view();
        v.set_time(1500.0);
        press(&mut v, Btn::C(Cmd::SongSetup));
        draw(&mut v);
        assert!(
            v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::C(Cmd::PreviewHere))
        );
        assert!(
            !v.buttons
                .iter()
                .any(|(_, b)| *b == Btn::C(Cmd::PreviewClear))
        );
        press(&mut v, Btn::C(Cmd::PreviewHere));
        assert_eq!(v.ed.preview_time(), Some(1500.0));
        assert_eq!(v.modal, Some(Modal::Setup), "the window stays open");
        let shot = audit_draw(&mut v);
        assert!(shot.texts.iter().any(|(_, t)| t == "0:01.500"));
        for cmd in [Cmd::PreviewJump, Cmd::PreviewClear] {
            assert!(v.buttons.iter().any(|(_, b)| *b == Btn::C(cmd)), "{cmd:?}");
        }
    }

    #[test]
    fn song_setup_is_in_the_file_menu() {
        let file = menu::MENUS[0].items;
        assert!(
            file.iter()
                .any(|i| matches!(i, menu::Item::Do(Cmd::SongSetup)))
        );
    }

    fn red_id(v: &View) -> u64 {
        v.ed.chart.timing.iter().find(|p| p.is_red()).unwrap().id
    }

    #[test]
    fn the_timing_panel_moves_a_red_line_by_bars_and_beats_one_undo_step_each() {
        let mut v = view();
        v.run(Cmd::Mode(Mode::Timing), None);
        let id = red_id(&v);
        v.select_line(Some(id));
        let notes: Vec<f64> = v.ed.chart.objects.iter().map(|o| o.time).collect();
        let time = |v: &View| v.ed.chart.timing_point(id).unwrap().time;
        press(&mut v, Btn::T(TAct::Bars(1)));
        assert_eq!(time(&v), 2000.0, "a bar of 4 beats of 500 ms");
        press(&mut v, Btn::T(TAct::Beats(-1)));
        assert_eq!(time(&v), 1500.0);
        press(&mut v, Btn::T(TAct::Ms(10)));
        press(&mut v, Btn::T(TAct::Ms(-1)));
        assert_eq!(time(&v), 1509.0);
        let after: Vec<f64> = v.ed.chart.objects.iter().map(|o| o.time).collect();
        assert_eq!(after, notes, "the notes stay where they are");
        // One undo per press.
        v.ed.undo();
        assert_eq!(time(&v), 1510.0);
        v.ed.undo();
        v.ed.undo();
        assert_eq!(time(&v), 2000.0);
        // Back before the song starts is allowed.
        press(&mut v, Btn::T(TAct::Bars(-2)));
        assert_eq!(time(&v), -2000.0);
    }

    #[test]
    fn the_timing_panel_changes_the_bpm_by_steps_and_a_time_can_be_typed_negative() {
        let mut v = view();
        v.run(Cmd::Mode(Mode::Timing), None);
        let id = red_id(&v);
        v.select_line(Some(id));
        let bpm = |v: &View| v.ed.chart.timing_point(id).unwrap().bpm().unwrap();
        assert_eq!(bpm(&v), 120.0);
        press(&mut v, Btn::T(TAct::Bpm(100)));
        assert!((bpm(&v) - 121.0).abs() < 1e-9);
        press(&mut v, Btn::T(TAct::Bpm(-1)));
        assert!((bpm(&v) - 120.99).abs() < 1e-6);
        press(&mut v, Btn::T(TAct::BpmTimes(true)));
        assert!((bpm(&v) - 241.98).abs() < 1e-6);
        press(&mut v, Btn::T(TAct::BpmTimes(false)));
        assert!((bpm(&v) - 120.99).abs() < 1e-6);
        // Typing a time before zero.
        v.typing = Some((Field::Time, "-120".to_string()));
        v.commit_typing();
        assert_eq!(v.ed.chart.timing_point(id).unwrap().time, -120.0);
        // The - and + step it by a millisecond, past zero too.
        v.change(Field::Time, -1.0, Keys::default());
        assert_eq!(v.ed.chart.timing_point(id).unwrap().time, -121.0);
        // The green line after it is not a red line: the buttons refuse it.
        let green = v.ed.chart.timing.iter().find(|p| !p.is_red()).unwrap().id;
        v.select_line(Some(green));
        press(&mut v, Btn::T(TAct::Bars(1)));
        assert_eq!(v.ed.chart.timing_point(green).unwrap().time, 4000.0);
    }

    #[test]
    fn a_typed_bpm_reaches_the_file_on_ctrl_s_and_on_save_and_exit() {
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        let type_bpm = |v: &mut View, digits: &[KeyCode]| {
            v.run(Cmd::Mode(Mode::Timing), None);
            let id = red_id(v);
            v.select_line(Some(id));
            v.press(Btn::Edit(Field::Bpm), Keys::default(), None);
            for k in digits {
                v.key(*k, false, Keys::default(), None);
            }
            id
        };
        let saved_bpm = |v: &View| {
            let again = View::open(v.ed.path.clone(), 0).unwrap();
            let id = red_id(&again);
            again.ed.chart.timing_point(id).unwrap().bpm().unwrap()
        };
        let digits = [KeyCode::Digit1, KeyCode::Digit7, KeyCode::Digit4];
        // Ctrl+S in the middle of typing takes the number and saves it.
        let mut v = view();
        let id = type_bpm(&mut v, &digits);
        v.key(KeyCode::KeyS, false, ctrl, None);
        assert!(v.typing.is_none());
        assert_eq!(v.ed.chart.timing_point(id).unwrap().bpm(), Some(174.0));
        assert!(!v.ed.modified(), "{}", v.status);
        assert_eq!(saved_bpm(&v), 174.0);
        // Leaving with a number typed asks about it, and Save and exit writes it.
        let mut v = view();
        type_bpm(&mut v, &digits);
        v.run(Cmd::Leave, None);
        assert_eq!(v.modal, Some(Modal::Leave));
        v.run(Cmd::LeaveSave, None);
        assert!(v.exit);
        assert_eq!(saved_bpm(&v), 174.0);
        // The step buttons reach a whole BPM from a detected one a hair off it.
        let mut v = view();
        let id = type_bpm(&mut v, &[KeyCode::Digit1, KeyCode::Digit7, KeyCode::Digit3]);
        v.key(KeyCode::Period, false, Keys::default(), None);
        for _ in 0..2 {
            v.key(KeyCode::Digit9, false, Keys::default(), None);
        }
        v.key(KeyCode::Digit8, false, Keys::default(), None);
        v.key(KeyCode::Enter, false, Keys::default(), None);
        let bpm = |v: &View| v.ed.chart.timing_point(id).unwrap().bpm().unwrap();
        assert!((bpm(&v) - 173.998).abs() < 1e-9, "{} {}", bpm(&v), v.status);
        press(&mut v, Btn::T(TAct::Bpm(1)));
        assert!((bpm(&v) - 174.0).abs() < 1e-9, "{}", bpm(&v));
    }

    #[test]
    fn the_metronome_follows_every_red_line_and_its_key_toggles_it() {
        let mut v = view();
        v.run(Cmd::Mode(Mode::Timing), None);
        assert!(!v.metronome);
        v.key(KeyCode::KeyT, false, Keys::default(), None);
        assert!(v.metronome);
        // A faster red line in 3/4 further on; the green line in between is no section.
        let id = v.ed.add_red(8000.0, 180.0).unwrap();
        v.ed.edit_timing(id, |p| p.meter = 3, false).unwrap();
        let s = v.click_sections();
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].time, s[0].beat, s[0].per_bar), (0.0, 500.0, 4));
        assert_eq!(s[1].time, 8000.0);
        assert!((s[1].beat - 60_000.0 / 180.0).abs() < 1e-9);
        assert_eq!(s[1].per_bar, 3);
        // Playing: an edit of the timing has the music cut out again with the new clicks.
        v.playing = Some((Instant::now(), 0.0));
        v.reseek = false;
        v.mark_stale();
        assert!(v.reseek);
        v.key(KeyCode::KeyT, false, Keys::default(), None);
        assert!(!v.metronome);
    }

    /// A roll at 40000..40500 (and a note at 41000 after it) in a quiet part of the map.
    fn roll_view() -> (View, u64) {
        let mut v = view();
        v.ed.snap = 4;
        v.ed.tool = Tool::Select;
        let id = v.ed.place_roll(40_000.0, 40_500.0).unwrap();
        v.ed.place_hit(41_000.0, false);
        v.ed.select_none();
        v.view_start = 39_000.0;
        draw(&mut v);
        (v, id)
    }

    #[test]
    fn dragging_the_tail_of_a_roll_resizes_it_snapped_as_one_undo() {
        let (mut v, id) = roll_view();
        let y = lane_y(&v);
        let k = Keys::default();
        // Just right of the end still grabs it, selected or not.
        assert!(v.ed.selection.is_empty());
        assert_eq!(v.tail_at(v.x_of(40_500.0) + 4.0, y), Some(id));
        v.mouse = (v.x_of(40_500.0) + 4.0, y);
        assert_eq!(v.cursor(), winit::window::CursorIcon::EwResize);
        let a = v.x_of(40_500.0) + 4.0;
        v.mouse_down(a, y, k, None);
        for step in 1..=6 {
            v.mouse_move(a + 5.0 * step as f32, y, k);
        }
        v.mouse_up(a + 30.0, y, k);
        // On the snap grid (1/4 of 500 ms), not where the pointer was.
        let want = v.ed.snapped(v.t_at(a + 30.0));
        let end = v.ed.end_of(v.ed.chart.object(id).unwrap());
        assert_eq!(end, want);
        assert!(end > 40_500.0 && end < 41_000.0, "{end}");
        assert!(v.ed.undo());
        assert_eq!(v.ed.end_of(v.ed.chart.object(id).unwrap()), 40_500.0);
    }

    #[test]
    fn the_rounded_cap_past_the_tail_is_grabbable() {
        let (mut v, id) = roll_view();
        let y = lane_y(&v);
        let cap = v.x_of(40_500.0) + NOTE_R * 0.8 + 1.0;
        assert_eq!(v.tail_at(cap, y), Some(id));
        assert_eq!(v.tail_at(v.x_of(40_500.0) + NOTE_R * 0.8 + 4.0, y), None);
        let k = Keys::default();
        v.mouse_down(cap, y, k, None);
        assert!(matches!(v.drag, Drag::Resize { .. }));
    }

    #[test]
    fn a_resize_keeps_one_snap_step_and_stops_at_the_next_note() {
        let (mut v, id) = roll_view();
        let y = lane_y(&v);
        let k = Keys::default();
        let a = v.x_of(40_500.0);
        v.mouse_down(a, y, k, None);
        // Far past the next note.
        v.mouse_move(v.x_of(43_000.0), y, k);
        assert_eq!(v.ed.end_of(v.ed.chart.object(id).unwrap()), 41_000.0);
        // Back before the head: one snap step (125 ms) is the least.
        v.mouse_move(v.x_of(39_500.0), y, k);
        assert_eq!(v.ed.end_of(v.ed.chart.object(id).unwrap()), 40_125.0);
        v.mouse_up(v.x_of(39_500.0), y, k);
        assert_eq!(
            v.ed.chart
                .objects
                .iter()
                .filter(|o| o.time == 41_000.0)
                .count(),
            1
        );
        // The whole drag is one undo.
        assert!(v.ed.undo());
        assert_eq!(v.ed.end_of(v.ed.chart.object(id).unwrap()), 40_500.0);
    }

    #[test]
    fn a_swell_tail_resizes_and_a_selected_one_keeps_its_selection() {
        let mut v = view();
        v.ed.tool = Tool::Note;
        let id = v.ed.place_swell(40_000.0, 40_500.0).unwrap();
        v.ed.selection = [id].into();
        v.view_start = 39_000.0;
        draw(&mut v);
        let y = lane_y(&v);
        let k = Keys::default();
        let a = v.x_of(40_500.0) - 3.0;
        v.mouse_down(a, y, k, None);
        v.mouse_move(v.x_of(40_750.0), y, k);
        v.mouse_up(v.x_of(40_750.0), y, k);
        assert_eq!(v.ed.end_of(v.ed.chart.object(id).unwrap()), 40_750.0);
        assert!(v.ed.selection.contains(&id));
        assert_eq!(
            v.ed.chart
                .objects
                .iter()
                .filter(|o| o.time >= 40_000.0)
                .count(),
            1,
            "the Note tool placed nothing"
        );
    }

    #[test]
    fn esc_clears_the_selection_before_it_leaves() {
        let mut v = view();
        v.ed.selection = v.ed.chart.objects.iter().take(2).map(|o| o.id).collect();
        v.key(KeyCode::Escape, false, Keys::default(), None);
        assert!(v.ed.selection.is_empty());
        assert!(!v.exit && v.modal.is_none(), "the first Esc only deselects");
    }

    #[test]
    fn ctrl_click_toggles_one_note_and_ctrl_shift_a_deselects_all() {
        let mut v = view();
        draw(&mut v);
        let y = lane_y(&v);
        let ctrl = Keys {
            ctrl: true,
            ..Keys::default()
        };
        let x = v.x_of(1000.0);
        v.mouse_down(x, y, ctrl, None);
        v.mouse_up(x, y, ctrl);
        let id =
            v.ed.chart
                .objects
                .iter()
                .find(|o| o.time == 1000.0)
                .unwrap()
                .id;
        assert_eq!(v.ed.selection, [id].into());
        v.mouse_down(x, y, ctrl, None);
        v.mouse_up(x, y, ctrl);
        assert!(v.ed.selection.is_empty(), "a second Ctrl+click removes it");
        v.ed.select_all();
        let both = Keys {
            ctrl: true,
            shift: true,
            ..Keys::default()
        };
        v.key(KeyCode::KeyA, false, both, None);
        assert!(v.ed.selection.is_empty());
    }

    #[test]
    fn a_click_on_empty_lane_with_select_clears_the_selection() {
        let mut v = view();
        draw(&mut v);
        v.ed.tool = Tool::Select;
        v.ed.selection = v.ed.chart.objects.iter().take(2).map(|o| o.id).collect();
        v.view_start = 59_000.0;
        draw(&mut v);
        let y = lane_y(&v);
        let x = v.x_of(60_000.0);
        click(&mut v, x, y);
        assert!(v.ed.selection.is_empty());
    }

    // ---- the strip of timing lines, the fakes' row, notes following, snapping ----

    /// Heights in the strip's red row and green row.
    fn strip_ys(v: &View) -> (f32, f32) {
        let top = v.layout.timeline[1] + RULER;
        (top + 2.0, top + STRIP - 2.0)
    }

    fn line_at(v: &View, t: f64, red: bool) -> Option<u64> {
        v.ed.chart
            .timing
            .iter()
            .find(|p| p.time == t && p.is_red() == red)
            .map(|p| p.id)
    }

    fn shift() -> Keys {
        Keys {
            shift: true,
            ..Keys::default()
        }
    }

    #[test]
    fn red_and_green_lines_at_one_moment_have_rows_of_their_own() {
        let mut v = view();
        v.ed.add_red(4000.0, 150.0).unwrap();
        draw(&mut v);
        let (red_y, green_y) = strip_ys(&v);
        let x = v.x_of(4000.0);
        assert_eq!(v.strip_line_at(x, red_y), line_at(&v, 4000.0, true));
        assert_eq!(v.strip_line_at(x, green_y), line_at(&v, 4000.0, false));
        click(&mut v, x, green_y);
        assert_eq!(
            v.selected_lines(),
            vec![line_at(&v, 4000.0, false).unwrap()]
        );
    }

    #[test]
    fn a_green_line_drags_along_the_grid_and_freely_with_shift() {
        let mut v = view();
        v.ed.snap = 4;
        draw(&mut v);
        let (_, gy) = strip_ys(&v);
        let id = line_at(&v, 4000.0, false).unwrap();
        // On the grid: 1/4 of a 500 ms beat.
        let (a, b) = (v.x_of(4000.0), v.x_of(4260.0));
        v.mouse_down(a, gy, Keys::default(), None);
        v.mouse_move(b, gy, Keys::default());
        v.mouse_up(b, gy, Keys::default());
        assert_eq!(v.ed.chart.timing_point(id).unwrap().time, 4250.0);
        // With Shift held it goes to the millisecond, like a note.
        let (a, b) = (v.x_of(4250.0), v.x_of(4497.0));
        v.mouse_down(a, gy, Keys::default(), None);
        v.mouse_move(b, gy, shift());
        v.mouse_up(b, gy, shift());
        assert_eq!(v.ed.chart.timing_point(id).unwrap().time, 4497.0);
        // Each drag is one undo; its SV is untouched.
        assert!(v.ed.undo());
        assert_eq!(v.ed.chart.timing_point(id).unwrap().time, 4250.0);
        assert_eq!(v.ed.chart.timing_point(id).unwrap().sv(), 2.0);
    }

    #[test]
    fn a_box_over_the_strip_picks_the_lines_of_its_rows_and_they_drag_together() {
        let mut v = view();
        v.ed.add_green(1000.0, 1.5).unwrap();
        v.ed.add_green(2000.0, 0.5).unwrap();
        v.ed.add_red(3000.0, 120.0).unwrap();
        draw(&mut v);
        let (ry, gy) = strip_ys(&v);
        let (a, b) = (v.x_of(500.0), v.x_of(3500.0));
        // Over the green row only: the two green lines, not the red one.
        v.mouse_down(a, gy, Keys::default(), None);
        v.mouse_move(b, gy, Keys::default());
        v.mouse_up(b, gy, Keys::default());
        let mut got = v.selected_lines();
        got.sort_unstable();
        let mut want = vec![
            line_at(&v, 1000.0, false).unwrap(),
            line_at(&v, 2000.0, false).unwrap(),
        ];
        want.sort_unstable();
        assert_eq!(got, want);
        // Both move with the one dragged.
        let (from, to) = (v.x_of(1000.0), v.x_of(1250.0));
        v.mouse_down(from, gy, Keys::default(), None);
        v.mouse_move(to, gy, Keys::default());
        v.mouse_up(to, gy, Keys::default());
        assert!(line_at(&v, 1250.0, false).is_some());
        assert!(line_at(&v, 2250.0, false).is_some());
        // From the red row down to the green one: the red line too.
        v.mouse_down(a, ry, Keys::default(), None);
        v.mouse_move(b, gy, Keys::default());
        v.mouse_up(b, gy, Keys::default());
        assert_eq!(v.selected_lines().len(), 3);
        // A click on empty strip moves the playhead.
        let x = v.x_of(5500.0);
        click(&mut v, x, gy);
        assert!((v.ed.time - 5500.0).abs() <= v.ms_per_px);
    }

    #[test]
    fn a_red_line_dragged_with_notes_follow_takes_its_notes_along() {
        let mut v = view();
        press(&mut v, Btn::C(Cmd::FollowTiming));
        assert!(v.ed.follow_timing);
        v.ed.add_red(3000.0, 120.0).unwrap();
        v.ed.place_hit(3500.0, false).unwrap();
        // Close in: a move under 3 px is a click's wobble and leaves the line be.
        v.ms_per_px = 1.0;
        v.view_start = 2800.0;
        draw(&mut v);
        let (ry, _) = strip_ys(&v);
        // Shift: to the millisecond (17 ms later); the note keeps its beat after the line.
        let (a, b) = (v.x_of(3000.0), v.x_of(3017.0));
        v.mouse_down(a, ry, Keys::default(), None);
        v.mouse_move(b, ry, shift());
        v.mouse_up(b, ry, shift());
        assert!(line_at(&v, 3017.0, true).is_some());
        assert!(v.ed.chart.objects.iter().any(|o| o.time == 3517.0));
        // The notes before it are another line's.
        assert!(v.ed.chart.objects.iter().any(|o| o.time == 1000.0));
        // The panel's nudge does the same, and off again the notes stay.
        press(&mut v, Btn::T(TAct::Ms(10)));
        assert!(v.ed.chart.objects.iter().any(|o| o.time == 3527.0));
        press(&mut v, Btn::C(Cmd::FollowTiming));
        press(&mut v, Btn::T(TAct::Ms(10)));
        assert!(v.ed.chart.objects.iter().any(|o| o.time == 3527.0));
        assert!(line_at(&v, 3037.0, true).is_some());
    }

    #[test]
    fn fakes_have_their_own_row_and_stack_without_limit() {
        let mut v = view();
        v.ed.chart.gimmick = Some(Default::default());
        v.ed.tool = Tool::Note;
        // No fakes yet: the lane is all the notes'.
        assert!(v.fake_row().is_none());
        // The first fake (made on Motion > Fakes) brings the row.
        v.ed.place_note(1000.0, false, true).unwrap();
        draw(&mut v);
        let (ft, fb) = v.fake_row().unwrap();
        let fy = (ft + fb) / 2.0;
        assert!(v.lane_cy() < ft, "the notes keep the lane above the fakes");
        // Two more clicks on the first note's millisecond: three fakes on it, the note stays one.
        for _ in 0..2 {
            click_t(&mut v, 1000.0, fy);
        }
        let at = |v: &View, fake: bool| {
            v.ed.chart
                .objects
                .iter()
                .filter(|o| o.time == 1000.0 && o.fake == fake)
                .count()
        };
        assert_eq!((at(&v, true), at(&v, false)), (3, 1));
        draw(&mut v);
        // A box over the notes' row takes notes, one over the fakes' row the fakes.
        let (a, b) = (v.x_of(900.0), v.x_of(1100.0));
        let ly = v.lane_cy();
        v.mouse_down(a, ly, ctrl(), None);
        v.mouse_move(b, ly, ctrl());
        v.mouse_up(b, ly, ctrl());
        assert!(v.ed.selected().iter().all(|o| !o.fake));
        assert_eq!(v.ed.selection.len(), 1);
        v.mouse_down(a, fy, ctrl(), None);
        v.mouse_move(b, fy, ctrl());
        v.mouse_up(b, fy, ctrl());
        assert_eq!(v.ed.selection.len(), 3);
        assert!(v.ed.selected().iter().all(|o| o.fake));
        // With Select, a click picks one fake of the stack, and each click after it the next.
        v.ed.tool = Tool::Select;
        v.ed.select_none();
        let stack: Vec<u64> =
            v.ed.chart
                .objects
                .iter()
                .filter(|o| o.fake && o.time == 1000.0)
                .map(|o| o.id)
                .collect();
        click_t(&mut v, 1000.0, fy);
        let first = *v.ed.selection.first().unwrap();
        assert_eq!(v.ed.selection.len(), 1);
        let at = stack.iter().position(|id| *id == first).unwrap();
        click_t(&mut v, 1000.0, fy);
        assert_eq!(v.ed.selection, [stack[(at + 1) % 3]].into(), "{}", v.status);
        click_t(&mut v, 1000.0, fy);
        assert_eq!(v.ed.selection, [stack[(at + 2) % 3]].into());
        // Drumrolls don't go in the fakes' row.
        v.ed.tool = Tool::Roll;
        let n = v.ed.chart.objects.len();
        click_t(&mut v, 6000.0, fy);
        assert_eq!(v.ed.chart.objects.len(), n);
        // A plain .osu has no fakes' row.
        let w = view();
        assert!(w.fake_row().is_none());
    }

    #[test]
    fn snap_to_grid_shows_what_it_would_do_and_enter_does_it_in_one_undo() {
        let mut v = view();
        let id = v.ed.chart.objects[0].id;
        v.ed.chart.object_mut(id).unwrap().time = 1002.0;
        v.run(Cmd::SnapToGrid, None);
        assert_eq!(v.modal, Some(Modal::Resnap));
        draw(&mut v);
        let plan = v.resnap_plan();
        assert_eq!((plan.moved, plan.largest), (1, 2.0));
        // Unticking every division leaves nothing to snap to.
        let keep = v.rs_opts.divisors.clone();
        for d in keep.clone() {
            press(&mut v, Btn::Rs(super::resnap::RsAct::Div(d)));
        }
        assert!(v.resnap_plan().is_empty());
        press(&mut v, Btn::Rs(super::resnap::RsAct::Default));
        assert_eq!(v.rs_opts.divisors, keep);
        key(&mut v, KeyCode::Enter);
        assert_eq!(v.modal, None);
        assert_eq!(v.ed.chart.object(id).unwrap().time, 1000.0);
        assert!(v.ed.undo());
        assert_eq!(v.ed.chart.object(id).unwrap().time, 1002.0);
    }

    #[test]
    fn preview_ignores_player_scroll_speed() {
        let mut v = view();
        v.ed.time = 500.0;
        let mut c1 = Canvas::default();
        c1.clear(853.0);
        v.draw(&mut c1, 1.0, crate::autoplay::Settings::default());
        let mut c2 = Canvas::default();
        c2.clear(853.0);
        v.draw(&mut c2, 2.5, crate::autoplay::Settings::default());
        assert_eq!(
            c1.shapes.len(),
            c2.shapes.len(),
            "preview shape count must not change with player scroll_speed"
        );
        for (a, b) in c1.shapes.iter().zip(&c2.shapes) {
            assert_eq!(
                bytemuck::bytes_of(a),
                bytemuck::bytes_of(b),
                "preview shapes must not shift with player scroll_speed"
            );
        }
    }

    #[test]
    fn audit_translations_layout_and_truncation() {
        use crate::lang::{self, Lang};
        let draw_audit = |v: &mut View, w: f32| -> Canvas {
            let mut c = Canvas {
                audit: true,
                ..Default::default()
            };
            c.clear(w);
            v.draw(&mut c, 1.0, crate::autoplay::Settings::default());
            c
        };

        type Case = (&'static str, fn() -> View);
        let states: &[Case] = &[
            ("compose", view),
            ("compose-selected", || {
                let mut v = view();
                v.ed.select_all();
                v
            }),
            ("gimmicks", || {
                let mut v = view();
                v.mode = Mode::Gimmicks;
                v
            }),
            ("timing-red", || {
                let mut v = view();
                v.mode = Mode::Timing;
                v.sel_line = v.ed.chart.timing.first().map(|p| p.id);
                v
            }),
            ("timing-green", || {
                let (mut v, ids) = lines_view();
                v.mode = Mode::Timing;
                v.sel_line = ids.last().copied();
                v
            }),
            ("effects-clips", clips_view),
            ("effects-nodes", nodes_view),
            ("effects-motion", || {
                let mut v = clips_view();
                press(&mut v, Btn::GPage(motion::PAGE));
                v
            }),
            ("effects-keys", || {
                let mut v = clips_view();
                press(&mut v, Btn::GPage(2));
                v
            }),
            ("timing-window", || {
                let mut v = view();
                v.tw = true;
                v
            }),
            ("shortcuts", || {
                let mut v = view();
                v.sheet = true;
                v
            }),
            ("setup", || {
                let mut v = view();
                v.open_setup();
                v
            }),
            ("resnap", || {
                let mut v = view();
                v.open_resnap();
                v
            }),
            ("upload", || {
                let mut v = view();
                v.open_upload();
                v
            }),
            ("manual", || {
                let mut v = view();
                v.open_manual();
                v
            }),
            ("tour-0", || {
                let mut v = view();
                v.tour = Some(0);
                v
            }),
            ("menu-file", || {
                let mut v = view();
                v.menu = Some(0);
                v
            }),
            ("menu-edit", || {
                let mut v = view();
                v.menu = Some(1);
                v
            }),
            ("menu-view", || {
                let mut v = view();
                v.menu = Some(2);
                v
            }),
            ("menu-timing", || {
                let mut v = view();
                v.menu = Some(3);
                v
            }),
            ("menu-help", || {
                let mut v = view();
                v.menu = Some(4);
                v
            }),
        ];

        let mut report = Vec::new();
        for (name, make) in states {
            for &w in &[853.0_f32] {
                let en_c = lang::with(Lang::En, || {
                    let mut v = make();
                    draw_audit(&mut v, w)
                });
                let en_probs = crate::debug::layout_problems(&en_c).len();
                let en_trunc: usize = en_c
                    .texts
                    .iter()
                    .filter(|(_, s)| s.ends_with("...") && !s.starts_with("..."))
                    .count();
                for lang in [Lang::Ru, Lang::Ja, Lang::ZhCn] {
                    let c = lang::with(lang, || {
                        let mut v = make();
                        draw_audit(&mut v, w)
                    });
                    let probs = crate::debug::layout_problems(&c);
                    if probs.len() > en_probs {
                        for p in &probs {
                            report.push(format!("[{name} {} @{w:.0}] LAYOUT: {p}", lang.code()));
                        }
                    }
                    let truncs: Vec<&str> = c
                        .texts
                        .iter()
                        .map(|(_, s)| s.as_str())
                        .filter(|s| s.ends_with("...") && !s.starts_with("..."))
                        .collect();
                    // Pre-existing assets/lang/manual/zh-CN.txt includes English subtitles in chapter titles.
                    let skip_trunc = *name == "manual" && lang == Lang::ZhCn;
                    if !skip_trunc && truncs.len() > en_trunc {
                        report.push(format!(
                            "[{name} {} @{w:.0}] EXTRA TRUNC ({} vs en {}): {:?}",
                            lang.code(),
                            truncs.len(),
                            en_trunc,
                            truncs
                        ));
                    }
                }
            }
        }
        assert!(
            report.is_empty(),
            "editor translation layout/truncation issues:\n{}",
            report.join("\n")
        );
    }
}
