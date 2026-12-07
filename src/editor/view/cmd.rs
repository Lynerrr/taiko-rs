//! Everything the editor can be told to do, by name. One table maps keys to commands; the menus,
//! the tooltips and the shortcut sheet all read that same table, so none of them can disagree
//! with what a key really does.

use winit::keyboard::KeyCode;

use super::Keys;
use crate::editor::state::Tool;

/// What the middle of the screen is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Notes: placing, moving, hitsounds.
    Compose,
    /// The stable-compatible structures and generated slider velocity.
    Gimmicks,
    /// Red and green lines and the velocity graph.
    Timing,
    /// The client's own animation of a `.tko`: keyframes and nodes.
    Effects,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Compose, Mode::Gimmicks, Mode::Timing, Mode::Effects];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Compose => tr!("Compose"),
            Mode::Gimmicks => tr!("Gimmicks"),
            Mode::Timing => tr!("Timing"),
            Mode::Effects => tr!("Effects"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Mode::Compose => "F1",
            Mode::Gimmicks => "F2",
            Mode::Timing => "F3",
            Mode::Effects => "F4",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Mode::Compose => tr!("Place and edit notes"),
            Mode::Gimmicks => tr!("Stable-compatible gimmicks and generated SV"),
            Mode::Timing => tr!("Red and green lines, BPM and slider velocity"),
            Mode::Effects => tr!("Animate the playfield (.tko only)"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmd {
    // File.
    Save,
    Revert,
    SongSetup,
    /// Picks a picture file for the background.
    Background,
    /// Takes the background away.
    NoBackground,
    // Answers to "make the dropped picture the background?".
    BackgroundUse,
    BackgroundCopy,
    Upload,
    Export,
    /// A new difficulty of the set: with this one's notes (true), or empty with its timing.
    NewDifficulty(bool),
    OpenFolder,
    Leave,
    // Edit.
    Undo,
    Redo,
    Cut,
    CopyNotes,
    Paste,
    SelectAll,
    SelectNone,
    Delete,
    Duplicate,
    Reverse,
    Flip,
    Nudge(bool),
    // Tools and sounds.
    Tool(Tool),
    Kat,
    Finish,
    // Moving about.
    Play,
    PlayFromStart,
    /// Plays the map in the game from the playhead (true: from the start), then back here.
    TestPlay(bool),
    FirstNote,
    LastNote,
    Step(i32),
    PrevLine,
    NextLine,
    // The view.
    ZoomIn,
    ZoomOut,
    ZoomFit,
    Waveform,
    /// A left drag on empty timeline pans it instead of drawing a box.
    LeftPan,
    SnapStep(i32),
    SnapTo(u32),
    RateStep(i32),
    RateFine(i32),
    // Bookmarks.
    Bookmark,
    Unbookmark,
    PrevBookmark,
    NextBookmark,
    // The preview point (where song select plays the song from).
    PreviewHere,
    PreviewJump,
    PreviewClear,
    // Effect marks (.tko).
    EffectMark,
    EffectUnmark,
    // Timing.
    AddRed,
    AddGreen,
    DeleteLine,
    TimingList,
    /// Clicks on every beat of the red lines while the song plays.
    Metronome,
    /// A red line's new time or BPM carries its notes along (stable's checkbox).
    FollowTiming,
    /// Opens the window that snaps the notes back onto the grid.
    SnapToGrid,
    // The editor itself.
    Mode(Mode),
    Tour,
    Manual,
    Shortcuts,
    // Answers to the "unsaved changes" question.
    LeaveSave,
    LeaveDiscard,
    Stay,
}

impl Cmd {
    pub fn name(self) -> &'static str {
        match self {
            Cmd::Save => tr!("Save"),
            Cmd::Revert => tr!("Revert to last save"),
            Cmd::SongSetup => tr!("Song setup"),
            Cmd::Background => tr!("Background picture..."),
            Cmd::NoBackground => tr!("Remove"),
            Cmd::BackgroundUse => tr!("Set as background"),
            Cmd::BackgroundCopy => tr!("Only copy to the folder"),
            Cmd::Upload => tr!("Upload to taiko.rs"),
            Cmd::Export => tr!("Export map file"),
            Cmd::NewDifficulty(false) => tr!("New difficulty (empty)"),
            Cmd::NewDifficulty(true) => tr!("New difficulty (copy of this one)"),
            Cmd::OpenFolder => tr!("Open song folder"),
            Cmd::Leave => tr!("Exit editor"),
            Cmd::Undo => tr!("Undo"),
            Cmd::Redo => tr!("Redo"),
            Cmd::Cut => tr!("Cut"),
            Cmd::CopyNotes => tr!("Copy"),
            Cmd::Paste => tr!("Paste"),
            Cmd::SelectAll => tr!("Select all"),
            Cmd::SelectNone => tr!("Deselect all"),
            Cmd::Delete => tr!("Delete"),
            Cmd::Duplicate => tr!("Clone selection"),
            Cmd::Reverse => tr!("Reverse selection"),
            Cmd::Flip => tr!("Flip don / kat"),
            Cmd::Nudge(true) => tr!("Nudge later"),
            Cmd::Nudge(false) => tr!("Nudge earlier"),
            Cmd::Tool(Tool::Select) => tr!("Select tool"),
            Cmd::Tool(Tool::Note) => tr!("Note tool"),
            Cmd::Tool(Tool::Roll) => tr!("Drumroll tool"),
            Cmd::Tool(Tool::Swell) => tr!("Denden tool"),
            Cmd::Kat => tr!("Kat"),
            Cmd::Finish => tr!("Big (finish)"),
            Cmd::Play => tr!("Play / pause"),
            Cmd::PlayFromStart => tr!("Play from the start"),
            Cmd::TestPlay(false) => tr!("Test play"),
            Cmd::TestPlay(true) => tr!("Test play from the start"),
            Cmd::FirstNote => tr!("Go to the first note"),
            Cmd::LastNote => tr!("Go to the last note"),
            Cmd::Step(n) if n < 0 => tr!("Step back"),
            Cmd::Step(_) => tr!("Step forward"),
            Cmd::PrevLine => tr!("Previous timing line"),
            Cmd::NextLine => tr!("Next timing line"),
            Cmd::ZoomIn => tr!("Zoom in"),
            Cmd::ZoomOut => tr!("Zoom out"),
            Cmd::ZoomFit => tr!("Zoom to the whole song"),
            Cmd::Waveform => tr!("Waveform on / off"),
            Cmd::LeftPan => tr!("Left drag pans on / off"),
            Cmd::SnapStep(n) if n < 0 => tr!("Coarser snap"),
            Cmd::SnapStep(_) => tr!("Finer snap"),
            Cmd::SnapTo(_) => tr!("Beat snap"),
            Cmd::RateStep(n) if n < 0 => tr!("Slower"),
            Cmd::RateStep(_) => tr!("Faster"),
            Cmd::RateFine(n) if n < 0 => tr!("Slower (5%)"),
            Cmd::RateFine(_) => tr!("Faster (5%)"),
            Cmd::Bookmark => tr!("Add bookmark"),
            Cmd::Unbookmark => tr!("Remove bookmark"),
            Cmd::PrevBookmark => tr!("Previous bookmark"),
            Cmd::NextBookmark => tr!("Next bookmark"),
            Cmd::PreviewHere => tr!("Set preview point here"),
            Cmd::PreviewJump => tr!("Go to preview point"),
            Cmd::PreviewClear => tr!("Clear preview point"),
            Cmd::EffectMark => tr!("Add effect mark"),
            Cmd::EffectUnmark => tr!("Remove effect mark"),
            Cmd::AddRed => tr!("Add red line (BPM)"),
            Cmd::AddGreen => tr!("Add green line (SV)"),
            Cmd::DeleteLine => tr!("Delete timing line"),
            Cmd::TimingList => tr!("Timing window (all lines, their fields, the SV tool)"),
            Cmd::Metronome => tr!("Metronome on / off"),
            Cmd::FollowTiming => tr!("Notes follow BPM / offset changes on / off"),
            Cmd::SnapToGrid => tr!("Snap notes to the grid..."),
            Cmd::Mode(m) => m.name(),
            Cmd::Tour => tr!("Take the tour"),
            Cmd::Manual => tr!("Manual"),
            Cmd::Shortcuts => tr!("Keyboard shortcuts"),
            Cmd::LeaveSave => tr!("Save and exit"),
            Cmd::LeaveDiscard => tr!("Exit without saving"),
            Cmd::Stay => tr!("Keep editing"),
        }
    }

    /// One line on what it does, for the tooltip.
    pub fn about(self) -> &'static str {
        match self {
            Cmd::Save => tr!(
                "Writes the map and keeps a .bak (original for .osu, previous version for .tko)."
            ),
            Cmd::Revert => tr!("Throws away every change since the last save."),
            Cmd::SongSetup => tr!(
                "Artist, title, mapper, difficulty name, source and tags, and HP drain, accuracy (OD) and base SV."
            ),
            Cmd::Background => tr!(
                "Picks a picture for this difficulty's background and copies it into the map's folder. Dropping a picture on the editor does it too."
            ),
            Cmd::NoBackground => tr!(
                "This difficulty has no background picture then (the file stays in the folder)."
            ),
            Cmd::BackgroundUse => tr!(
                "Copies the picture into the map's folder and makes it this difficulty's background."
            ),
            Cmd::BackgroundCopy => tr!(
                "Only copies the picture into the map's folder, for a Picture block of the effects."
            ),
            Cmd::Upload => {
                tr!("Sends the saved map to taiko.rs: public as CUSTOM, pp once approved.")
            }
            Cmd::Export => tr!(
                "Saves the map and packs its set into one file to give to people: .rsz with a .tko in it (taiko.rs opens it with a double click), else .osz (osu! too)."
            ),
            Cmd::NewDifficulty(false) => tr!(
                "Saves this one, then makes a new difficulty of the set with no notes: the same music, timing, storyboard and settings."
            ),
            Cmd::NewDifficulty(true) => tr!(
                "Saves this one, then makes a new difficulty of the set from it, notes and all, to change into another."
            ),
            Cmd::OpenFolder => tr!(
                "Shows the map's folder. Drop .osu or .tko files into it and they join the list at once."
            ),
            Cmd::Leave => tr!("Back to song select."),
            Cmd::Undo => tr!("Takes back the last change."),
            Cmd::Redo => tr!("Does the undone change again."),
            Cmd::Cut | Cmd::CopyNotes => tr!(
                "Keeps the selected notes to paste elsewhere and puts the first one's time on the clipboard as osu! writes it (01:23:456 - ). With nothing selected, copies the playhead's time."
            ),
            Cmd::Paste => tr!(
                "Puts the copied notes at the playhead. A time copied elsewhere (01:23:456 - , as mappers write it) jumps there instead."
            ),
            Cmd::SelectAll => tr!("Selects every note."),
            Cmd::SelectNone => tr!("Lets go of the selection (Esc does too)."),
            Cmd::Delete => tr!("Removes the selected notes (right click removes one)."),
            Cmd::Duplicate => tr!("Copies the selection to one measure after its last note."),
            Cmd::Reverse => tr!("Mirrors the selected notes in time."),
            Cmd::Flip => tr!("Turns each selected don into a kat and back."),
            Cmd::Nudge(_) => tr!("Moves the selection one snap step."),
            Cmd::Tool(Tool::Select) => {
                tr!("Click or drag a box to select, drag notes to move them.")
            }
            Cmd::Tool(Tool::Note) => tr!(
                "Click to place a don (or a kat, see W); click a placed note to recolour it. Right click deletes."
            ),
            Cmd::Tool(Tool::Roll) => {
                tr!("Drag, or click the start and the end, to make a drumroll.")
            }
            Cmd::Tool(Tool::Swell) => {
                tr!("Drag, or click the start and the end, to make a denden.")
            }
            Cmd::Kat => tr!(
                "Selected notes become kats (or dons, if they all are kats); with nothing selected, or the Note tool on, the next notes you place are kats. R does the same, as in osu!."
            ),
            Cmd::Finish => tr!(
                "Selected notes become big; with nothing selected, or the Note tool on, the next notes you place are big."
            ),
            Cmd::Play => tr!("Plays the song from the playhead."),
            Cmd::PlayFromStart => tr!("Plays the song from the beginning."),
            Cmd::TestPlay(_) => tr!(
                "Plays the map as it is now in the real game (from the playhead, or from the start), with nothing saved or sent; Tab in it lets autoplay play on, or hands it back. Quit or the end of the map comes back here."
            ),
            Cmd::FirstNote | Cmd::LastNote => tr!("Moves the playhead there."),
            Cmd::Step(_) => tr!("Moves the playhead one beat-snap step."),
            Cmd::PrevLine | Cmd::NextLine => {
                tr!("Moves the playhead to the neighbouring timing line.")
            }
            Cmd::ZoomIn | Cmd::ZoomOut | Cmd::ZoomFit => {
                tr!("Changes how much time the timeline shows.")
            }
            Cmd::LeftPan => tr!(
                "With it on, dragging empty timeline with the left button (Select tool) pans it, like the middle button; Ctrl+drag still selects a box, Shift+drag adds one."
            ),
            Cmd::Waveform => tr!(
                "Shows the music under the notes: red is bass (often a don), blue is treble (often a kat)."
            ),
            Cmd::SnapStep(_) | Cmd::SnapTo(_) => {
                tr!("How finely the grid divides a beat. Notes you place land on it.")
            }
            Cmd::RateStep(_) | Cmd::RateFine(_) => {
                tr!("Plays the music slower or faster, to place notes by ear.")
            }
            Cmd::Bookmark => tr!("Marks the playhead so you can jump back to it."),
            Cmd::Unbookmark => tr!("Removes the bookmark nearest the playhead."),
            Cmd::PrevBookmark | Cmd::NextBookmark => tr!("Jumps to the neighbouring bookmark."),
            Cmd::PreviewHere => tr!(
                "Song select plays the song from the playhead (the green P mark on the timeline)."
            ),
            Cmd::PreviewJump => tr!("Moves the playhead to the preview point."),
            Cmd::PreviewClear => {
                tr!("No preview point: song select picks where to play the song from itself.")
            }
            Cmd::EffectMark => tr!(
                "Names this moment for the effects: a node can fire at it, or sweep from one mark to the next. .tko maps only."
            ),
            Cmd::EffectUnmark => tr!("Removes the effect mark nearest the playhead."),
            Cmd::AddRed => tr!("A BPM change at the playhead; it also resets the beat grid."),
            Cmd::AddGreen => tr!("A slider velocity change at the playhead."),
            Cmd::DeleteLine => tr!("Removes the timing line at the playhead."),
            Cmd::TimingList => tr!("Every red and green line in a table."),
            Cmd::Metronome => tr!(
                "While the song plays, clicks on every beat of the red lines (a higher click on each bar's first beat), following BPM and meter changes and the playback speed."
            ),
            Cmd::FollowTiming => tr!(
                "With it on, changing a red line's time or BPM (typed, stepped or dragged) moves the notes and green lines of its section with it, so each keeps its place in the beat, like stable's \"Move already placed notes when changing the offset/BPM\". Off, the notes stay where they are."
            ),
            Cmd::SnapToGrid => tr!(
                "Puts notes that are a little off back on the grid, like Mapping Tools' Map Cleaner, with the divisions, the reach and the part of the map you pick, and shows what it would do first."
            ),
            Cmd::Mode(m) => m.about(),
            Cmd::Tour => tr!("A short walk through the editor."),
            Cmd::Manual => {
                tr!("How to time a song, use the SV tool and nodes, and upload a map.")
            }
            Cmd::Shortcuts => tr!("Every key and mouse action in one sheet."),
            Cmd::LeaveSave | Cmd::LeaveDiscard | Cmd::Stay => "",
        }
    }

    /// The key label, from the binding table.
    pub fn hotkey(self) -> Option<&'static str> {
        BINDS
            .iter()
            .find(|b| b.cmd == self && !b.label.is_empty())
            .map(|b| b.label)
    }

    /// Name, key and what it does, for a tooltip.
    pub fn tip(self) -> String {
        let key = self
            .hotkey()
            .map(|k| format!("  [{k}]"))
            .unwrap_or_default();
        let about = self.about();
        if about.is_empty() {
            format!("{}{key}", self.name())
        } else {
            format!("{}{key}\n{about}", self.name())
        }
    }
}

/// One key and what it does. An empty `label` is a second key for the same thing (it isn't listed).
pub struct Bind {
    pub code: KeyCode,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Held down, the key repeats.
    pub repeat: bool,
    pub cmd: Cmd,
    pub label: &'static str,
    pub group: &'static str,
}

const fn b(
    code: KeyCode,
    mods: &str,
    repeat: bool,
    cmd: Cmd,
    label: &'static str,
    group: &'static str,
) -> Bind {
    let m = mods.as_bytes();
    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut i = 0;
    while i < m.len() {
        match m[i] {
            b'c' => ctrl = true,
            b's' => shift = true,
            b'a' => alt = true,
            _ => {}
        }
        i += 1;
    }
    Bind {
        code,
        ctrl,
        shift,
        alt,
        repeat,
        cmd,
        label,
        group,
    }
}

pub const FILE: &str = "File";
pub const EDIT: &str = "Edit";
pub const TOOLS: &str = "Tools and sounds";
pub const MOVE: &str = "Playback and seeking";
pub const VIEW: &str = "View and snap";
pub const MARKS: &str = "Bookmarks";
pub const FX_MARKS: &str = "Effect marks";
pub const LINES: &str = "Timing";
pub const MODES: &str = "Modes";

/// Translated display label for a shortcut sheet group header.
pub fn group_label(group: &'static str) -> &'static str {
    match group {
        FILE => tr!("File"),
        EDIT => tr!("Edit"),
        TOOLS => tr!("Tools and sounds"),
        MOVE => tr!("Playback and seeking"),
        VIEW => tr!("View and snap"),
        MARKS => tr!("Bookmarks"),
        FX_MARKS => tr!("Effect marks"),
        LINES => tr!("Timing"),
        MODES => tr!("Modes"),
        other => other,
    }
}

/// The keyboard, laid out the way osu!stable's editor has it.
pub const BINDS: &[Bind] = &[
    b(KeyCode::KeyS, "c", false, Cmd::Save, "Ctrl+S", FILE),
    b(KeyCode::KeyL, "c", false, Cmd::Revert, "Ctrl+L", FILE),
    b(KeyCode::Escape, "", false, Cmd::Leave, "Esc", FILE),
    b(KeyCode::KeyZ, "c", true, Cmd::Undo, "Ctrl+Z", EDIT),
    b(KeyCode::KeyY, "c", true, Cmd::Redo, "Ctrl+Y", EDIT),
    b(KeyCode::KeyZ, "cs", true, Cmd::Redo, "", EDIT),
    b(KeyCode::KeyX, "c", false, Cmd::Cut, "Ctrl+X", EDIT),
    b(KeyCode::KeyC, "c", false, Cmd::CopyNotes, "Ctrl+C", EDIT),
    b(KeyCode::KeyV, "c", false, Cmd::Paste, "Ctrl+V", EDIT),
    b(KeyCode::KeyA, "c", false, Cmd::SelectAll, "Ctrl+A", EDIT),
    b(
        KeyCode::KeyA,
        "cs",
        false,
        Cmd::SelectNone,
        "Ctrl+Shift+A",
        EDIT,
    ),
    b(KeyCode::Delete, "", false, Cmd::Delete, "Delete", EDIT),
    b(KeyCode::Backspace, "", false, Cmd::Delete, "", EDIT),
    b(KeyCode::KeyD, "c", false, Cmd::Duplicate, "Ctrl+D", EDIT),
    b(KeyCode::KeyG, "c", false, Cmd::Reverse, "Ctrl+G", EDIT),
    b(KeyCode::KeyQ, "", false, Cmd::Flip, "Q", EDIT),
    b(KeyCode::KeyJ, "", true, Cmd::Nudge(false), "J", EDIT),
    b(KeyCode::KeyK, "", true, Cmd::Nudge(true), "K", EDIT),
    b(
        KeyCode::Digit1,
        "",
        false,
        Cmd::Tool(Tool::Select),
        "1",
        TOOLS,
    ),
    b(
        KeyCode::Digit2,
        "",
        false,
        Cmd::Tool(Tool::Note),
        "2",
        TOOLS,
    ),
    b(
        KeyCode::Digit3,
        "",
        false,
        Cmd::Tool(Tool::Roll),
        "3",
        TOOLS,
    ),
    b(
        KeyCode::Digit4,
        "",
        false,
        Cmd::Tool(Tool::Swell),
        "4",
        TOOLS,
    ),
    b(KeyCode::KeyW, "", false, Cmd::Kat, "W", TOOLS),
    b(KeyCode::KeyE, "", false, Cmd::Finish, "E", TOOLS),
    // As in osu!, where R is the clap: a kat too.
    b(KeyCode::KeyR, "", false, Cmd::Kat, "", TOOLS),
    b(KeyCode::Space, "", false, Cmd::Play, "Space", MOVE),
    b(KeyCode::KeyC, "", false, Cmd::Play, "C", MOVE),
    b(KeyCode::KeyX, "", false, Cmd::PlayFromStart, "X", MOVE),
    b(KeyCode::F5, "", false, Cmd::TestPlay(false), "F5", MOVE),
    b(
        KeyCode::F5,
        "s",
        false,
        Cmd::TestPlay(true),
        "Shift+F5",
        MOVE,
    ),
    b(KeyCode::KeyZ, "", false, Cmd::FirstNote, "Z", MOVE),
    b(KeyCode::KeyV, "", false, Cmd::LastNote, "V", MOVE),
    b(KeyCode::ArrowLeft, "", true, Cmd::Step(-1), "Left", MOVE),
    b(KeyCode::ArrowRight, "", true, Cmd::Step(1), "Right", MOVE),
    b(
        KeyCode::ArrowLeft,
        "s",
        true,
        Cmd::Step(-4),
        "Shift+Left",
        MOVE,
    ),
    b(
        KeyCode::ArrowRight,
        "s",
        true,
        Cmd::Step(4),
        "Shift+Right",
        MOVE,
    ),
    b(KeyCode::ArrowUp, "", true, Cmd::PrevLine, "Up", MOVE),
    b(KeyCode::ArrowDown, "", true, Cmd::NextLine, "Down", MOVE),
    b(
        KeyCode::ArrowUp,
        "c",
        false,
        Cmd::RateStep(1),
        "Ctrl+Up",
        MOVE,
    ),
    b(
        KeyCode::ArrowDown,
        "c",
        false,
        Cmd::RateStep(-1),
        "Ctrl+Down",
        MOVE,
    ),
    b(
        KeyCode::ArrowUp,
        "cs",
        false,
        Cmd::RateFine(1),
        "Ctrl+Shift+Up",
        MOVE,
    ),
    b(
        KeyCode::ArrowDown,
        "cs",
        false,
        Cmd::RateFine(-1),
        "Ctrl+Shift+Down",
        MOVE,
    ),
    b(KeyCode::Equal, "", true, Cmd::ZoomIn, "=", VIEW),
    b(KeyCode::NumpadAdd, "", true, Cmd::ZoomIn, "", VIEW),
    b(KeyCode::Minus, "", true, Cmd::ZoomOut, "-", VIEW),
    b(KeyCode::NumpadSubtract, "", true, Cmd::ZoomOut, "", VIEW),
    b(
        KeyCode::Digit1,
        "s",
        false,
        Cmd::SnapTo(1),
        "Shift+1..9",
        VIEW,
    ),
    b(KeyCode::Digit2, "s", false, Cmd::SnapTo(2), "", VIEW),
    b(KeyCode::Digit3, "s", false, Cmd::SnapTo(3), "", VIEW),
    b(KeyCode::Digit4, "s", false, Cmd::SnapTo(4), "", VIEW),
    b(KeyCode::Digit5, "s", false, Cmd::SnapTo(5), "", VIEW),
    b(KeyCode::Digit6, "s", false, Cmd::SnapTo(6), "", VIEW),
    b(KeyCode::Digit7, "s", false, Cmd::SnapTo(7), "", VIEW),
    b(KeyCode::Digit8, "s", false, Cmd::SnapTo(8), "", VIEW),
    b(KeyCode::Digit9, "s", false, Cmd::SnapTo(9), "", VIEW),
    b(KeyCode::KeyB, "c", false, Cmd::Bookmark, "Ctrl+B", MARKS),
    b(
        KeyCode::KeyB,
        "cs",
        false,
        Cmd::Unbookmark,
        "Ctrl+Shift+B",
        MARKS,
    ),
    b(
        KeyCode::ArrowLeft,
        "c",
        true,
        Cmd::PrevBookmark,
        "Ctrl+Left",
        MARKS,
    ),
    b(
        KeyCode::ArrowRight,
        "c",
        true,
        Cmd::NextBookmark,
        "Ctrl+Right",
        MARKS,
    ),
    b(KeyCode::KeyM, "", false, Cmd::EffectMark, "M", FX_MARKS),
    b(
        KeyCode::KeyM,
        "s",
        false,
        Cmd::EffectUnmark,
        "Shift+M",
        FX_MARKS,
    ),
    b(KeyCode::KeyP, "c", false, Cmd::AddRed, "Ctrl+P", LINES),
    b(
        KeyCode::KeyP,
        "cs",
        false,
        Cmd::AddGreen,
        "Ctrl+Shift+P",
        LINES,
    ),
    b(KeyCode::KeyI, "c", false, Cmd::DeleteLine, "Ctrl+I", LINES),
    b(KeyCode::F6, "", false, Cmd::TimingList, "F6", LINES),
    b(KeyCode::KeyT, "", false, Cmd::Metronome, "T", LINES),
    b(
        KeyCode::F1,
        "",
        false,
        Cmd::Mode(Mode::Compose),
        "F1",
        MODES,
    ),
    b(
        KeyCode::F2,
        "",
        false,
        Cmd::Mode(Mode::Gimmicks),
        "F2",
        MODES,
    ),
    b(KeyCode::F3, "", false, Cmd::Mode(Mode::Timing), "F3", MODES),
    b(
        KeyCode::F4,
        "",
        false,
        Cmd::Mode(Mode::Effects),
        "F4",
        MODES,
    ),
    b(KeyCode::Slash, "s", false, Cmd::Shortcuts, "?", MODES),
];

/// The mouse, for the shortcut sheet.
pub fn mouse() -> [(&'static str, &'static str); 12] {
    [
        (
            tr!("Click"),
            tr!("Place a note with the Note tool; select with the Select tool"),
        ),
        (
            tr!("Right click"),
            tr!("Delete the note under the pointer (on a selected one: all selected)"),
        ),
        (
            tr!("Drag a note"),
            tr!("Move it (the grid snaps it; hold Shift to ignore the grid)"),
        ),
        (tr!("Drag a roll's end"), tr!("Stretch it")),
        (
            tr!("Drag, empty space"),
            tr!("Select a box of notes (Select tool)"),
        ),
        (tr!("Double click a note"), tr!("Put the playhead on it")),
        (
            tr!("Click the ruler"),
            tr!("Move the playhead; drag to scrub, past an edge to scroll"),
        ),
        (
            tr!("Wheel"),
            tr!("Move the playhead along the beat snap (Shift: 4 steps)"),
        ),
        (tr!("Ctrl+wheel"), tr!("Change the beat snap")),
        (
            tr!("Alt+wheel"),
            tr!("Zoom the timeline (elsewhere: the volume)"),
        ),
        (tr!("Ctrl+Alt+wheel"), tr!("Change tool")),
        (
            tr!("Middle drag"),
            tr!("Pan the timeline (also a left drag: View > Left drag pans)"),
        ),
    ]
}

/// The command a key means, if any.
pub fn find(code: KeyCode, keys: Keys, repeat: bool) -> Option<Cmd> {
    BINDS
        .iter()
        .find(|b| {
            b.code == code
                && b.ctrl == keys.ctrl
                && b.shift == keys.shift
                && b.alt == keys.alt
                && (b.repeat || !repeat)
        })
        .map(|b| b.cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_key_is_bound_twice() {
        for (i, a) in BINDS.iter().enumerate() {
            for z in &BINDS[i + 1..] {
                assert!(
                    !(a.code == z.code && a.ctrl == z.ctrl && a.shift == z.shift && a.alt == z.alt),
                    "{:?} is bound twice ({:?}, {:?})",
                    a.code,
                    a.cmd,
                    z.cmd
                );
            }
        }
    }

    #[test]
    fn the_table_is_what_a_key_does_and_what_the_label_says() {
        let none = Keys::default();
        let ctrl = Keys { ctrl: true, ..none };
        assert_eq!(find(KeyCode::KeyZ, none, false), Some(Cmd::FirstNote));
        assert_eq!(find(KeyCode::KeyZ, ctrl, false), Some(Cmd::Undo));
        assert_eq!(find(KeyCode::Escape, none, false), Some(Cmd::Leave));
        // A key that doesn't repeat is ignored when held.
        assert_eq!(find(KeyCode::KeyS, ctrl, true), None);
        assert_eq!(Cmd::Save.hotkey(), Some("Ctrl+S"));
        assert_eq!(Cmd::Play.hotkey(), Some("Space"));
        assert!(Cmd::Undo.tip().contains("Ctrl+Z"));
    }

    #[test]
    fn every_mode_has_its_function_key() {
        for m in Mode::ALL {
            assert_eq!(Cmd::Mode(m).hotkey(), Some(m.key()));
        }
    }
}
