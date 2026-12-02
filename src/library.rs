//! Finds beatmaps: Songs folders, single map folders, `.osz` archives and `.osu` files.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};

use crate::beatmap::{self, Meta};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use crate::config::{self, Config};
use crate::{net, online};

pub struct Entry {
    pub path: PathBuf,
    pub meta: Meta,
    /// File size: orders difficulties within a set (more objects = bigger file) without parsing them.
    pub size: u64,
    /// Last modified (Unix seconds): "date added" for sorting.
    pub modified: u64,
    /// Content hash of the `.osu` for matching maps between multiplayer clients. Computed on first
    /// use: hashing every file up front would make startup with a big library crawl.
    hash: OnceLock<u64>,
    /// Its background picture's path and the key song select's cards keep it by
    /// (`render::path_picture_key`), worked out the first time: the list asks for them every
    /// frame for every card near the view.
    cover: OnceLock<Option<(PathBuf, String)>>,
    text: crate::search::Text,
    /// In taiko.rs's own custom maps folder (`is_own_map`): a taiko.rs map, whatever osu! set
    /// its file names.
    own: bool,
    /// A TJA course (`song.tja#oni`): worked out once, song select asks for every map.
    tja: bool,
}

thread_local! {
    static ORIGINAL_NAMES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Settings > Original names, for the frames this thread builds (set at the start of each).
pub fn set_original_names(on: bool) {
    ORIGINAL_NAMES.with(|c| c.set(on));
}

/// The name to show: the one in its own script if asked for, there and drawable, else the
/// romanised one (or the other when it's missing).
fn shown_name<'a>(romanised: &'a str, own: &'a str) -> &'a str {
    let own_drawn = !own.trim().is_empty() && own.chars().all(crate::font::drawable);
    if own_drawn && (ORIGINAL_NAMES.with(std::cell::Cell::get) || romanised.trim().is_empty()) {
        own
    } else {
        romanised
    }
}

impl Entry {
    pub fn new(path: PathBuf, meta: Meta) -> Entry {
        let (size, modified) = file_stats(&path);
        Self::from_parts(path, meta, size, modified)
    }

    pub(crate) fn from_parts(path: PathBuf, meta: Meta, size: u64, modified: u64) -> Entry {
        let text = crate::search::Text::new(
            &meta,
            &format!("{} - {} [{}]", meta.artist, meta.title, meta.version),
        );
        Entry {
            own: is_own_map(&path),
            tja: crate::tja_maps::is_course(&path),
            path,
            meta,
            size,
            modified,
            hash: OnceLock::new(),
            cover: OnceLock::new(),
            text,
        }
    }

    /// Its background picture (`preview::background_path`) and its picture key, if it names one.
    pub fn cover(&self) -> Option<(&Path, &str)> {
        self.cover
            .get_or_init(|| {
                let path = crate::preview::background_path(self)?;
                let key = crate::render::path_picture_key(&path);
                Some((path, key))
            })
            .as_ref()
            .map(|(p, k)| (p.as_path(), k.as_str()))
    }

    pub fn label(&self) -> String {
        format!(
            "{} - {} [{}]",
            self.meta.artist, self.meta.title, self.meta.version
        )
    }

    /// The title as shown: in its own script with Settings > Original names (`set_original_names`),
    /// else romanised. `meta.title` stays the romanised one, what the map is known by.
    pub fn title(&self) -> &str {
        shown_name(&self.meta.title, self.meta.original_title())
    }

    /// The artist as shown, as `title`.
    pub fn artist(&self) -> &str {
        shown_name(&self.meta.artist, self.meta.original_artist())
    }

    /// `label` with the names as shown, for a screen to show (not to know the map by).
    pub fn shown_label(&self) -> String {
        format!(
            "{} - {} [{}]",
            self.artist(),
            self.title(),
            self.meta.version
        )
    }

    pub fn text(&self) -> &crate::search::Text {
        &self.text
    }

    /// The osu! beatmap set it belongs to: from the `.osu`, else its "123456 Artist - Title" folder.
    /// None for a map in taiko.rs's own custom maps folder: a custom map made from an osu! set
    /// keeps that set's IDs, but osu! has none of its difficulties.
    pub fn set_id(&self) -> Option<u32> {
        // Nor for a TJA chart: its folder's name (`12345 Song`) isn't an osu! set's.
        if self.own || self.tja {
            return None;
        }
        self.meta
            .set_id
            .or_else(|| {
                self.path
                    .parent()
                    .and_then(crate::download::set_id_of_folder)
            })
            .filter(|&id| id > 0)
    }

    /// What song select groups its set by: the folder of an osu! or taiko.rs map (a set to a
    /// folder), the chart file of a TJA course (a song to a file: a pack often keeps many songs'
    /// `.tja` files in one folder).
    pub fn set_key(&self) -> &Path {
        match self.chart_file() {
            Some(file) => file,
            None => folder_of(&self.path),
        }
    }

    /// The file it's read from: a TJA course's `.tja` (its path names no file), else its path.
    pub fn file(&self) -> &Path {
        self.chart_file().unwrap_or(&self.path)
    }

    /// A TJA course's chart file: its path up to the `#` before the course. Not kept apart, so
    /// a library of many thousand maps isn't any bigger for it.
    fn chart_file(&self) -> Option<&Path> {
        if !self.tja {
            return None;
        }
        let path = self.path.to_str()?;
        path.rfind('#').map(|at| Path::new(&path[..at]))
    }

    /// Whether it's in taiko.rs's own custom maps folder.
    pub fn is_own(&self) -> bool {
        self.own
    }

    pub fn hash(&self) -> u64 {
        *self
            .hash
            .get_or_init(|| work_out_hash(&self.path, self.is_tja()))
    }

    /// Its hash if it's been worked out, without reading the file for it: what's drawn every
    /// frame asks this, and `Hasher` for the ones it doesn't know yet.
    pub fn known_hash(&self) -> Option<u64> {
        self.hash.get().copied()
    }

    /// A course of a TJA chart (`tja_maps`): played here only, never sent to the server.
    pub fn is_tja(&self) -> bool {
        self.tja
    }
}

/// Where `e` is in `library`, if it's one of its entries (by where it is in memory).
pub fn index_in(library: &[Entry], e: &Entry) -> Option<usize> {
    let size = std::mem::size_of::<Entry>().max(1);
    let from = (e as *const Entry as usize).checked_sub(library.as_ptr() as usize)?;
    let i = from / size;
    library
        .get(i)
        .filter(|there| std::ptr::eq(*there, e))
        .map(|_| i)
}

/// The content hash of the map at `path` (`Entry::hash`): read from its file.
fn work_out_hash(path: &Path, tja: bool) -> u64 {
    if tja {
        return crate::tja_maps::hash(path);
    }
    crate::net::map_hash(&std::fs::read(path).unwrap_or_default())
}

/// Works out library entries' hashes (`Entry::hash`) on a thread of its own, below the game: song
/// select draws a letter on each row and a board by the selected map, both by hash, and reading
/// each map's file for it as its row came into view was a file read a row in the frame.
pub struct Hasher {
    tx: mpsc::Sender<(usize, PathBuf, bool)>,
    rx: Receiver<(usize, PathBuf, u64)>,
    /// Asked for and not in yet, by library index.
    asked: std::collections::HashSet<usize>,
    /// Holds hashing while a song is played (`hold`).
    paused: Arc<AtomicBool>,
    /// Signals the thread to exit on drop even while paused.
    stop: Arc<AtomicBool>,
}

impl Default for Hasher {
    fn default() -> Self {
        let (tx, jobs) = mpsc::channel::<(usize, PathBuf, bool)>();
        let (done, rx) = mpsc::channel();
        let paused = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_paused, thread_stop) = (paused.clone(), stop.clone());
        std::thread::Builder::new()
            .name("map hashes".into())
            .spawn(move || {
                crate::services::workers::set_priority(
                    crate::services::workers::Priority::BelowNormal,
                );
                for (i, path, tja) in jobs {
                    if !crate::pictures::wait_turn(&thread_stop, &thread_paused) {
                        return;
                    }
                    let hash = work_out_hash(&path, tja);
                    if done.send((i, path, hash)).is_err() {
                        return;
                    }
                }
            })
            .expect("spawn the map hashes thread");
        Hasher {
            tx,
            rx,
            asked: Default::default(),
            paused,
            stop,
        }
    }
}

impl Drop for Hasher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Hasher {
    /// Holds hashing while a song is played (`on`), or lets it go on.
    pub fn hold(&self, on: bool) {
        self.paused.store(on, Ordering::Relaxed);
    }

    /// Tests: hashing is held.
    #[cfg(test)]
    pub fn held(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Asks for the hash of `library`'s entry `i` if it isn't known or asked for already.
    pub fn want(&mut self, library: &[Entry], i: usize) {
        let Some(e) = library.get(i) else {
            return;
        };
        if e.known_hash().is_none() && self.asked.insert(i) {
            let _ = self.tx.send((i, e.path.clone(), e.is_tja()));
        }
    }

    /// Gives the entries of `library` the hashes worked out since; one whose entry moved on
    /// (the library changed under it) is let go.
    pub fn take_in(&mut self, library: &[Entry]) {
        while let Ok((i, path, hash)) = self.rx.try_recv() {
            self.asked.remove(&i);
            if let Some(e) = library.get(i).filter(|e| e.path == path) {
                let _ = e.hash.set(hash);
            }
        }
    }

    /// Whether a hash is still on its way.
    #[cfg(test)]
    pub fn is_busy(&self) -> bool {
        !self.asked.is_empty()
    }
}

/// The folder `path` is in, as `Path::parent` has it: cut at the last separator, since
/// `parent` takes the whole path apart into components and song select asks this of every row
/// on each refilter (`Entry::set_key`). A file at the top of a drive or of `/` goes the long way.
pub fn folder_of(path: &Path) -> &Path {
    if let Some(s) = path
        .to_str()
        .filter(|s| !s.ends_with(std::path::is_separator))
        && let Some(at) = s.rfind(std::path::is_separator)
        && s[..at].contains(std::path::is_separator)
        && !s[..at].ends_with(std::path::is_separator)
    {
        return Path::new(&s[..at]);
    }
    path.parent().unwrap_or(Path::new(""))
}

/// (size, modified as Unix seconds) of a file.
pub fn file_stats(path: &Path) -> (u64, u64) {
    // A TJA course: its chart file's.
    let file = crate::tja_maps::split(path).map(|(file, _)| file);
    let Ok(md) = std::fs::metadata(file.as_deref().unwrap_or(path)) else {
        return (0, 0);
    };
    let modified = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    (md.len(), modified)
}

/// taiko.rs's own custom maps folders (`State::custom_dir`; a test has one of its own). Only
/// ever added to, so a map read while another test runs is never taken for its own.
static OWN_ROOTS: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// Makes `root` a folder of taiko.rs's own custom maps: maps read from now on in it are its own
/// (`Entry::is_own`).
pub fn add_own_root(root: &Path) {
    let mut roots = OWN_ROOTS.write().unwrap_or_else(|e| e.into_inner());
    if !roots.iter().any(|r| r == root) {
        roots.push(root.to_path_buf());
    }
}

/// Whether the map file at `path` is in a folder of taiko.rs's own custom maps.
pub fn is_own_map(path: &Path) -> bool {
    OWN_ROOTS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|r| path.starts_with(r))
}

/// The Songs folder picked in settings (None = look in the usual places).
static SONGS_FOLDER: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn set_songs_folder(dir: Option<PathBuf>) {
    *SONGS_FOLDER.write().unwrap_or_else(|e| e.into_inner()) = dir;
}

/// The Songs folders to scan: the one picked in settings, else the osu! installs found,
/// always plus taiko.rs's own Songs folder when it exists on disk.
pub fn song_dirs() -> Vec<PathBuf> {
    let mut dirs = match SONGS_FOLDER
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        Some(dir) => vec![dir],
        None => default_song_dirs(),
    };
    if !cfg!(test)
        && let Some(own) = crate::config::own_dir("Songs")
        && own.is_dir()
        && !dirs.contains(&own)
    {
        dirs.push(own);
    }
    dirs
}

/// osu!'s own exe beside a Songs folder being used, else where osu! installs by default.
#[cfg(not(target_os = "android"))]
fn osu_exe() -> Option<PathBuf> {
    let beside = song_dirs()
        .into_iter()
        .filter_map(|d| d.parent().map(|p| p.join("osu!.exe")));
    #[cfg(windows)]
    let beside = beside.chain(
        std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("osu!").join("osu!.exe")),
    );
    beside.into_iter().find(|p| p.is_file())
}

/// Starts osu!stable, on its own (krokodil_koban mode): osu-winello's `osu-wine` on Linux,
/// else its osu!.exe (through Wine off Windows).
pub fn launch_osu() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        Err("osu!stable doesn't run on Android".into())
    }
    #[cfg(not(target_os = "android"))]
    {
        use std::process::{Command, Stdio};
        if !crate::offline::may_spawn() {
            return Err(crate::offline::BLOCKED.into());
        }
        let quiet = |mut c: Command| {
            c.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(drop)
        };
        #[cfg(not(windows))]
        {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            for launcher in [home.join(".local/bin/osu-wine"), PathBuf::from("osu-wine")] {
                if quiet(Command::new(&launcher)).is_ok() {
                    return Ok(());
                }
            }
        }
        let exe = osu_exe().ok_or("couldn't find osu!")?;
        #[cfg(windows)]
        let mut c = Command::new(&exe);
        #[cfg(not(windows))]
        let mut c = {
            let mut c = Command::new("wine");
            c.arg(&exe);
            c
        };
        c.current_dir(exe.parent().unwrap_or(Path::new(".")));
        quiet(c).map_err(|e| format!("couldn't start osu!: {e}"))
    }
}

/// Asks for a folder with the system's folder dialog, starting in `start`. Blocks until it
/// closes: Ok(None) when cancelled, Err when there is no dialog to show.
pub fn pick_folder(start: &Path) -> Result<Option<PathBuf>, String> {
    use std::process::Command;
    #[cfg(not(target_os = "android"))]
    const TITLE: &str = "Choose your osu! Songs folder";
    #[cfg_attr(target_os = "android", allow(unused_mut))]
    let mut tries: Vec<Command> = Vec::new();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let start = start.display().to_string().replace('\'', "''");
        let script = format!(
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; \
             $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = '{TITLE}'; $d.SelectedPath = '{start}'; \
             $top = New-Object System.Windows.Forms.Form -Property @{{TopMost = $true}}; \
             if ($d.ShowDialog($top) -eq 'OK') {{ [Console]::Out.Write($d.SelectedPath) }}"
        );
        let mut ps = Command::new("powershell");
        // No console window flashing up behind the dialog.
        ps.args(["-NoProfile", "-STA", "-Command", &script])
            .creation_flags(0x0800_0000);
        tries.push(ps);
    }
    #[cfg(target_os = "macos")]
    {
        let mut osa = Command::new("osascript");
        osa.args([
            "-e",
            &format!("POSIX path of (choose folder with prompt \"{TITLE}\")"),
        ]);
        tries.push(osa);
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "android")))]
    {
        let mut zenity = Command::new("zenity");
        zenity
            .args([
                "--file-selection",
                "--directory",
                &format!("--title={TITLE}"),
            ])
            .arg(format!("--filename={}/", start.display()));
        let mut kdialog = Command::new("kdialog");
        kdialog
            .arg("--getexistingdirectory")
            .arg(start)
            .args(["--title", TITLE]);
        // KDE's own dialog on KDE, GNOME's elsewhere.
        let kde = std::env::var("XDG_CURRENT_DESKTOP")
            .is_ok_and(|d| d.to_ascii_uppercase().contains("KDE"));
        tries.extend(if kde {
            [kdialog, zenity]
        } else {
            [zenity, kdialog]
        });
    }
    let _ = start;
    run_dialogs(tries)
}

/// Runs the first of the system's dialogs that exists: Ok(None) when cancelled, Err when there
/// is none to show.
fn run_dialogs(tries: Vec<std::process::Command>) -> Result<Option<PathBuf>, String> {
    if !crate::offline::may_spawn() {
        return Err(crate::offline::BLOCKED.into());
    }
    for mut cmd in tries {
        let Ok(out) = cmd.stderr(std::process::Stdio::null()).output() else {
            continue;
        };
        let path = String::from_utf8_lossy(&out.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string();
        return Ok((out.status.success() && !path.is_empty()).then(|| PathBuf::from(path)));
    }
    Err("no file dialog to show".into())
}

/// What a file dialog should offer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileKind {
    Audio,
    Image,
}

impl FileKind {
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            FileKind::Audio => &["mp3", "ogg", "wav", "flac", "m4a", "opus"],
            FileKind::Image => &["png", "jpg", "jpeg"],
        }
    }

    /// The dialogs' name for the files (macOS's dialog has no filter to name).
    #[cfg(not(any(target_os = "android", target_os = "macos")))]
    fn label(self) -> &'static str {
        match self {
            FileKind::Audio => "Songs",
            FileKind::Image => "Pictures",
        }
    }

    /// Whether `path` has one of the extensions.
    pub fn matches(self, path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| self.extensions().iter().any(|x| x.eq_ignore_ascii_case(e)))
    }
}

/// Asks for a file with the system's file dialog, starting in `start`. Blocks until it closes:
/// Ok(None) when cancelled, Err when there is no dialog to show.
#[cfg(not(target_os = "android"))]
pub fn pick_file(kind: FileKind, title: &str, start: &Path) -> Result<Option<PathBuf>, String> {
    use std::process::Command;
    let mut tries: Vec<Command> = Vec::new();
    let globs: Vec<String> = kind.extensions().iter().map(|e| format!("*.{e}")).collect();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let start = start.display().to_string().replace('\'', "''");
        let title = title.replace('\'', "''");
        let filter = format!(
            "{} ({})|{}|All files|*.*",
            kind.label(),
            globs.join(", "),
            globs.join(";")
        );
        let script = format!(
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; \
             $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = '{title}'; $d.Filter = '{filter}'; $d.InitialDirectory = '{start}'; \
             $top = New-Object System.Windows.Forms.Form -Property @{{TopMost = $true}}; \
             if ($d.ShowDialog($top) -eq 'OK') {{ [Console]::Out.Write($d.FileName) }}"
        );
        let mut ps = Command::new("powershell");
        ps.args(["-NoProfile", "-STA", "-Command", &script])
            .creation_flags(0x0800_0000);
        tries.push(ps);
    }
    #[cfg(target_os = "macos")]
    {
        let types: Vec<String> = kind
            .extensions()
            .iter()
            .map(|e| format!("\"{e}\""))
            .collect();
        let mut osa = Command::new("osascript");
        osa.args([
            "-e",
            &format!(
                "POSIX path of (choose file with prompt \"{}\" of type {{{}}})",
                title.replace('"', ""),
                types.join(", ")
            ),
        ]);
        tries.push(osa);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mut zenity = Command::new("zenity");
        zenity
            .args(["--file-selection", &format!("--title={title}")])
            .arg(format!(
                "--file-filter={} | {}",
                kind.label(),
                globs.join(" ")
            ))
            .arg(format!("--filename={}/", start.display()));
        let mut kdialog = Command::new("kdialog");
        kdialog
            .arg("--getopenfilename")
            .arg(start)
            .arg(format!("{} ({})", globs.join(" "), kind.label()))
            .args(["--title", title]);
        let kde = std::env::var("XDG_CURRENT_DESKTOP")
            .is_ok_and(|d| d.to_ascii_uppercase().contains("KDE"));
        tries.extend(if kde {
            [kdialog, zenity]
        } else {
            [zenity, kdialog]
        });
    }
    let _ = (start, title, &globs);
    run_dialogs(tries)
}

/// Default osu! stable install locations that have a Songs folder.
pub fn default_song_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut candidates = Vec::new();
    #[cfg(windows)]
    {
        // osu! stable installs per-user here by default, but can go anywhere: osu:// links and
        // .osz files are registered to wherever it is.
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            candidates.push(install_songs(&local.join("osu!")));
        }
        candidates.push(install_songs(Path::new(r"C:\osu!")));
        candidates.extend(registered_osu().map(|dir| install_songs(&dir)));
        candidates.extend(crate::config::own_dir("Songs"));
    }
    #[cfg(target_os = "android")]
    candidates.extend(crate::android::songs_dir());
    #[cfg(not(any(windows, target_os = "android")))]
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        // osu-winello records the install path here.
        if let Ok(p) = std::fs::read_to_string(home.join(".local/share/osuconfig/osupath")) {
            candidates.push(PathBuf::from(p.trim()).join("Songs"));
        }
        candidates.push(home.join(".local/share/osu-wine/osu!/Songs"));
        candidates.push(home.join("osu!/Songs"));
        candidates.extend(crate::config::own_dir("Songs"));
    }
    for c in candidates {
        if c.is_dir() && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The Songs folder of an osu! stable install: the one its settings name (`BeatmapDirectory` in
/// osu!.<user>.cfg) if it exists, else `Songs` next to osu!.exe.
pub fn install_songs(install: &Path) -> PathBuf {
    let user_cfg = |p: &Path| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("osu!.") && n.ends_with(".cfg") && n != "osu!.cfg")
    };
    let beatmap_dir = |text: String| {
        text.lines().find_map(|l| {
            Some(
                l.strip_prefix("BeatmapDirectory")?
                    .trim_start()
                    .strip_prefix('=')?
                    .trim()
                    .to_string(),
            )
        })
    };
    std::fs::read_dir(install)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| user_cfg(p))
        .find_map(|p| beatmap_dir(std::fs::read_to_string(p).ok()?))
        .filter(|d| !d.is_empty())
        // A relative one is relative to the install; an absolute one replaces it.
        .map(|d| install.join(d))
        .filter(|d| d.is_dir())
        .unwrap_or_else(|| install.join("Songs"))
}

/// What to scan for a folder picked in Settings: the Songs folder of an osu! install, else the
/// folder itself.
pub fn picked_songs(picked: &Path) -> PathBuf {
    let install = picked.join("osu!.exe").is_file() || picked.join("osu!.db").is_file();
    let songs = install_songs(picked);
    if install && songs.is_dir() {
        songs
    } else {
        picked.to_path_buf()
    }
}

/// The osu! stable install the registry opens osu:// links / .osz files with.
#[cfg(windows)]
fn registered_osu() -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    [
        r"HKCR\osu\shell\open\command",
        r"HKCR\osustable.File.osz\shell\open\command",
    ]
    .iter()
    .find_map(|key| {
        let out = std::process::Command::new("reg")
            .args(["query", key, "/ve"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        // (Default)    REG_SZ    "C:\...\osu!.exe" "%1"
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let dir = Path::new(text.split('"').nth(1)?).parent()?.to_path_buf();
        dir.is_dir().then_some(dir)
    })
}

fn cache_dir() -> PathBuf {
    crate::config::cache_dir().unwrap_or_else(|| std::env::temp_dir().join("taiko-rs"))
}

/// A set of maps in one file: osu!'s `.osz`, osu!lazer's `.olz` export (the same zip, files
/// untouched), or taiko.rs's own `.rsz` (the same zip, made for a set with `.tko` maps in it, and
/// opened with taiko.rs rather than osu!).
pub fn is_map_archive(path: &Path) -> bool {
    path.extension().is_some_and(|x| {
        ["osz", "olz", "rsz"]
            .iter()
            .any(|e| x.eq_ignore_ascii_case(e))
    })
}

/// taiko.rs's own map archive (`is_map_archive`).
pub fn is_rsz(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("rsz"))
}

/// Where `.osz` and `.rsz` files opened in place (not imported) are unpacked: a folder per archive.
pub fn extracted_dir() -> PathBuf {
    cache_dir().join("osz")
}

/// Extracts an `.osz` (or `.olz`, `.rsz`) once into the cache and returns the folder.
fn extract_osz(path: &Path) -> Result<PathBuf, String> {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("map");
    let dest = extracted_dir().join(stem);
    if dest.is_dir() {
        return Ok(dest);
    }
    let tmp = crate::download::partial_of(&dest);
    crate::download::unpack(path, &tmp)?;
    std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Whether a directory entry is a folder (or a link to one). From the listing itself: asking the
/// file system about each of tens of thousands of maps again is slow on a hard drive.
fn is_dir(e: &std::fs::DirEntry) -> bool {
    e.file_type()
        .is_ok_and(|t| t.is_dir() || (t.is_symlink() && e.path().is_dir()))
}

/// A path the library can read when given on the command line: a folder, a map or a map
/// archive.
fn is_library_input(p: &Path) -> bool {
    p.is_dir() || (p.is_file() && (is_map_file(p) || is_map_archive(p)))
}

/// What the library scans at start: what the command line gives that it can read, else the
/// usual song folders. A file it can't read (one a file manager opened the game with) is
/// skipped rather than leaving song select empty.
pub(crate) fn startup_inputs(args: &[PathBuf], cfg: &Config) -> Vec<PathBuf> {
    let given: Vec<PathBuf> = args
        .iter()
        .filter(|a| is_library_input(a))
        .cloned()
        .collect();
    if given.is_empty() {
        song_inputs(cfg)
    } else {
        given
    }
}

/// A chart file: `.osu`, or `.tko` (an `.osu` with the client's own gimmicks added).
pub(crate) fn is_map_file(p: &Path) -> bool {
    p.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("osu") || x.eq_ignore_ascii_case("tko"))
}

pub(crate) fn collect_map_files(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if is_dir(&e) {
            if depth > 0 {
                collect_map_files(&p, depth - 1, out);
            }
        } else if is_map_file(&p) || is_tja_here(&p) {
            out.push(p);
        }
    }
}

/// How many folders down from the TJA folder charts are looked for: deeper than any pack goes,
/// and a folder linked into itself still ends.
const TJA_DEPTH: u32 = 12;

/// The folders from `dir` down (`depth` more levels) holding a `.tja` file, `dir` first.
fn tja_folders(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut below = Vec::new();
    let mut holds = false;
    for e in rd.flatten() {
        let p = e.path();
        if is_dir(&e) {
            below.push(p);
        } else {
            holds = holds || is_tja_here(&p);
        }
    }
    if holds {
        out.push(dir.to_path_buf());
    }
    if depth > 0 {
        below.sort();
        for p in below {
            tja_folders(&p, depth - 1, out);
        }
    }
}

/// A `.tja` file in the TJA folder, the only place they're read from.
fn is_tja_here(p: &Path) -> bool {
    crate::tja_maps::is_tja_file(p) && crate::tja_maps::in_folder(p)
}

/// A map as the last scan read it.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct CachedMap {
    path: PathBuf,
    meta: Meta,
    size: u64,
    modified: u64,
}

/// A set folder as the last scan saw it: when it last changed (ns since 1970) and its maps, every
/// one read (not only the playable ones, so a mania set isn't read again either).
#[derive(serde::Serialize, serde::Deserialize)]
struct CachedFolder {
    dir: PathBuf,
    modified: u128,
    maps: Vec<CachedMap>,
    /// What its TJA courses were read as (`TJA_READ`); 0 in a cache from before.
    #[serde(default)]
    tja: u32,
}

/// How TJA courses are read: when it goes up, a cached folder holding one is read again (and
/// only those, a whole osu! library staying as it is). 1: the course's own charter and its
/// `LEVEL` apart from its name. 2: its pictures (`BGIMAGE`, `PREIMAGE`).
const TJA_READ: u32 = 2;

/// Named for what its maps hold: a new field needs every map read again, once. v4: the names
/// in their own script apart from the romanised ones (v3 had Cyrillic ones in their place).
fn library_cache() -> PathBuf {
    for old in ["library.json", "library-v2.json", "library-v3.json"] {
        let _ = std::fs::remove_file(cache_dir().join(old));
    }
    cache_dir().join("library-v4.json")
}

/// How the cache could be read, for the scan's log.
#[derive(Debug, PartialEq, Eq)]
enum CacheState {
    Missing,
    Read,
    /// Part of it could be read: how many folders couldn't, and why the file as a whole couldn't.
    Damaged(usize, String),
    Unreadable(String),
}

/// What a folder is known by in the cache: on Windows, the same folder may be spelled in another
/// case another time (a drive letter, osu!'s install from the registry), which isn't another folder.
fn folder_key(p: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(p.to_string_lossy().to_lowercase())
    } else {
        p.to_path_buf()
    }
}

fn load_cache(path: &Path) -> (std::collections::HashMap<PathBuf, CachedFolder>, CacheState) {
    let Ok(bytes) = std::fs::read(path) else {
        return (Default::default(), CacheState::Missing);
    };
    let (folders, state) = match serde_json::from_slice::<Vec<CachedFolder>>(&bytes) {
        Ok(folders) => (folders, CacheState::Read),
        Err(e) => match serde_json::from_slice::<Vec<serde_json::Value>>(&bytes) {
            // One folder gone wrong doesn't cost all the others being read again.
            Ok(values) => {
                let total = values.len();
                let folders: Vec<CachedFolder> = values
                    .into_iter()
                    .filter_map(|v| serde_json::from_value(v).ok())
                    .collect();
                let lost = total - folders.len();
                (folders, CacheState::Damaged(lost, e.to_string()))
            }
            Err(_) => (Vec::new(), CacheState::Unreadable(e.to_string())),
        },
    };
    let folders = folders
        .into_iter()
        .filter(|f| {
            f.tja >= TJA_READ || !f.maps.iter().any(|m| crate::tja_maps::is_course(&m.path))
        })
        .map(|f| (folder_key(&f.dir), f))
        .collect();
    (folders, state)
}

/// The last lines of the scan's log: enough to compare a slow launch with a quick one.
const SCAN_LOG_LINES: usize = 60;

/// Adds a line to `library-scan.log`, by the cache: what each scan found and how long its steps
/// took. Release builds have no console, and this is what tells a slow disk from a cache not used.
fn log_scan(cache_path: &Path, line: &str) {
    let log = cache_path.with_file_name("library-scan.log");
    let old = std::fs::read_to_string(&log).unwrap_or_default();
    let mut lines: Vec<&str> = old.lines().collect();
    let extra = (lines.len() + 1).saturating_sub(SCAN_LOG_LINES);
    lines.drain(..extra);
    lines.push(line);
    let _ = std::fs::write(&log, lines.join("\n") + "\n");
}

fn save_cache(path: &Path, folders: Vec<CachedFolder>) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let Ok(json) = serde_json::to_vec(&folders) else {
        return;
    };
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")));
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".{}.{n}.partial", std::process::id()));
    let tmp = path.with_file_name(tmp_name);
    if std::fs::write(&tmp, json).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: the library cache `forget_cached` changes on this thread (None: none at all, so
    /// tests never touch the cache other tests scan with).
    static TEST_CACHE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Tests: the library cache `forget_cached` changes on this thread from now on.
#[cfg(test)]
pub fn set_test_cache(path: Option<PathBuf>) {
    TEST_CACHE.with(|c| *c.borrow_mut() = path);
}

/// Maps deleted (`paths`, and the set `folder` if it went whole) leave the library cache at
/// once, so the next start doesn't list them while the Songs folder is looked through.
pub fn forget_cached(paths: &[PathBuf], folder: Option<&Path>) {
    #[cfg(test)]
    let cache = TEST_CACHE.with(|c| c.borrow().clone());
    #[cfg(not(test))]
    let cache = Some(library_cache());
    if let Some(cache) = cache {
        forget_in_cache(&cache, paths, folder);
    }
}

fn forget_in_cache(cache_path: &Path, paths: &[PathBuf], folder: Option<&Path>) {
    let (cache, state) = load_cache(cache_path);
    if matches!(state, CacheState::Missing | CacheState::Unreadable(_)) {
        return;
    }
    let gone = folder.map(folder_key);
    let total = cache.len();
    let mut folders: Vec<CachedFolder> = cache
        .into_iter()
        .filter(|(key, _)| Some(key) != gone.as_ref())
        .map(|(_, f)| f)
        .collect();
    let mut changed = folders.len() != total;
    for f in &mut folders {
        let before = f.maps.len();
        f.maps.retain(|m| !paths.contains(&m.path));
        changed |= f.maps.len() != before;
    }
    if changed {
        folders.sort_by(|a, b| a.dir.cmp(&b.dir));
        save_cache(cache_path, folders);
    }
}

/// Finds playable difficulties under `inputs`. `found` counts files read so far, for the UI.
///
/// A Songs folder of tens of thousands of maps took over a minute just to list on a hard drive,
/// every launch. So each set folder's maps are kept in a cache with the folder's modified time,
/// and a folder whose time hasn't moved isn't opened again: adding, removing or renaming a file
/// in it moves it.
// ponytail: a .osu rewritten in place (same name) doesn't move its folder's time, so its new
// header shows after the folder next changes or the cache file is deleted.
///
/// `early` gets the list as the cache has it before anything is looked at on disk, which can take a
/// minute on a cold hard drive; what's returned is the list as it really is.
pub fn scan(
    inputs: &[PathBuf],
    found: &AtomicUsize,
    early: &mut dyn FnMut(Vec<Entry>),
) -> Vec<Entry> {
    scan_cached(inputs, found, &library_cache(), early)
}

/// How far a library scan is, for song select to show.
#[derive(Default)]
pub(crate) struct ScanProgress {
    read: AtomicUsize,
    total: AtomicUsize,
    exact: AtomicBool,
}

impl ScanProgress {
    pub(crate) fn read(&self) -> usize {
        self.read.load(Ordering::Relaxed)
    }

    fn set_total(&self, total: usize, exact: bool) {
        self.total.store(total, Ordering::Relaxed);
        self.exact.store(exact, Ordering::Relaxed);
    }

    pub(crate) fn shown(&self) -> ScanShown {
        ScanShown {
            read: self.read(),
            total: self.total.load(Ordering::Relaxed),
            exact: self.exact.load(Ordering::Relaxed),
        }
    }
}

/// `total`: 0 while unknown; the last scan's count until `exact`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScanShown {
    pub read: usize,
    pub total: usize,
    pub exact: bool,
}

impl ScanShown {
    pub(crate) fn label(&self) -> String {
        let read = self.read;
        match (self.total, self.exact) {
            (0, _) => format!("{read} files read"),
            (total, true) => format!("{read} of {total} files read"),
            (total, false) if read <= total => format!("{read} of about {total} files read"),
            _ => format!("{read} files read"),
        }
    }
}

/// Where `p` really is: the same folder reached two ways (a link, another case on Windows) is
/// the same place.
fn place(p: &Path) -> PathBuf {
    let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if cfg!(windows) {
        PathBuf::from(p.to_string_lossy().to_lowercase())
    } else {
        p
    }
}

pub(crate) fn scan_cached(
    inputs: &[PathBuf],
    found: &AtomicUsize,
    cache_path: &Path,
    early: &mut dyn FnMut(Vec<Entry>),
) -> Vec<Entry> {
    let progress = ScanProgress::default();
    let entries = scan_cached_counting(inputs, &progress, cache_path, early);
    found.fetch_add(progress.read(), Ordering::Relaxed);
    entries
}

fn scan_cached_counting(
    inputs: &[PathBuf],
    progress: &ScanProgress,
    cache_path: &Path,
    early: &mut dyn FnMut(Vec<Entry>),
) -> Vec<Entry> {
    let started = std::time::Instant::now();
    // A folder named twice (osu!'s install found both where it usually is and where the registry
    // says, in another case; a `songs =` line repeating it) is scanned once: twice listed every
    // map in it twice.
    let mut places = std::collections::HashSet::new();
    let inputs: Vec<PathBuf> = inputs
        .iter()
        .filter(|p| places.insert(place(p)))
        .cloned()
        .collect();
    let inputs = inputs.as_slice();
    let (mut cache, cache_state) = load_cache(cache_path);
    let cached_folders = cache.len();
    let keys: Vec<PathBuf> = inputs.iter().map(|i| folder_key(i)).collect();
    // A folder of what's being scanned: the rest stay cached, but aren't ours to show or drop. In
    // a TJA folder, one any number of folders down.
    let tja_keys: Vec<PathBuf> = inputs
        .iter()
        .filter(|i| crate::tja_maps::is_root(i))
        .map(|i| folder_key(i))
        .collect();
    let scanned = |dir: &Path| {
        dir.parent().is_some_and(|p| keys.contains(&folder_key(p)))
            || dir
                .ancestors()
                .skip(1)
                .any(|p| tja_keys.contains(&folder_key(p)))
    };
    let loaded_ms = started.elapsed().as_millis();
    let cached: Vec<CachedMap> = cache
        .values()
        .filter(|f| scanned(&f.dir))
        .flat_map(|f| f.maps.iter().cloned())
        .collect();
    // Cached under another path (the same Songs folder reached another way), the maps are still
    // about as many.
    let last_total = match cached.len() {
        0 => cache.values().map(|f| f.maps.len()).sum(),
        n => n,
    };
    progress.set_total(last_total, false);
    if !cached.is_empty() {
        early(entries_of(cached));
    }
    let shown_ms = started.elapsed().as_millis();
    let (mut moved, mut unseen) = (0usize, 0usize);
    let mut kept: Vec<CachedFolder> = Vec::new();
    // Files to read, with the set folder (index into `walked`) they are cached under, if any.
    let mut files: Vec<(Option<usize>, PathBuf)> = Vec::new();
    let mut walked: Vec<(PathBuf, u128)> = Vec::new();
    let loose = |files: &mut Vec<(Option<usize>, PathBuf)>, dir: &Path| {
        let mut found = Vec::new();
        collect_map_files(dir, 1, &mut found);
        files.extend(found.into_iter().map(|p| (None, p)));
    };
    for input in inputs {
        let ext = input
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        match ext.as_deref() {
            Some("osu" | "tko") if input.is_file() => files.push((None, input.clone())),
            Some("osz" | "olz" | "rsz") if input.is_file() => match extract_osz(input) {
                Ok(dir) => loose(&mut files, &dir),
                Err(e) => eprintln!("{}: {e}", input.display()),
            },
            _ if input.is_dir() => {
                let Ok(rd) = std::fs::read_dir(input) else {
                    continue;
                };
                let tja_root = crate::tja_maps::is_root(input);
                for e in rd.flatten() {
                    let p = e.path();
                    if is_dir(&e) {
                        // In the TJA folder charts can be any number of folders down (a pack, its
                        // genres, then the songs): each folder holding one is a set of its own.
                        // Elsewhere, a set folder and the folders in it.
                        let sets: Vec<(PathBuf, u32)> = if tja_root {
                            let mut sets = Vec::new();
                            tja_folders(&p, TJA_DEPTH, &mut sets);
                            sets.into_iter().map(|d| (d, 0)).collect()
                        } else {
                            vec![(p, 1)]
                        };
                        for (p, depth) in sets {
                            // The folder's own time: the copy Windows lists with the parent lags it.
                            let modified = std::fs::metadata(&p)
                                .ok()
                                .and_then(|m| m.modified().ok())
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map_or(0, |d| d.as_nanos());
                            let was = cache.remove(&folder_key(&p));
                            match was {
                                Some(f) if f.modified == modified && modified != 0 => {
                                    progress.read.fetch_add(f.maps.len(), Ordering::Relaxed);
                                    kept.push(f);
                                }
                                was => {
                                    if was.is_some() {
                                        moved += 1;
                                    } else {
                                        unseen += 1;
                                    }
                                    let mut found = Vec::new();
                                    collect_map_files(&p, depth, &mut found);
                                    files
                                        .extend(found.into_iter().map(|f| (Some(walked.len()), f)));
                                    walked.push((p, modified));
                                }
                            }
                        }
                    } else if is_map_file(&p) || is_tja_here(&p) {
                        files.push((None, p));
                    } else if is_map_archive(&p) {
                        // A Songs folder: also pick up .osz, .olz and .rsz files dropped into it.
                        if let Ok(dir) = extract_osz(&p) {
                            loose(&mut files, &dir);
                        }
                    }
                }
            }
            _ => eprintln!(
                "skipping {}: not a .osu, .tko, .osz, .olz, .rsz or folder",
                input.display()
            ),
        }
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    files.dedup_by(|a, b| a.1 == b.1);
    let unchanged_maps: usize = kept.iter().map(|f| f.maps.len()).sum();
    progress.set_total(unchanged_maps + files.len(), true);
    let walked_ms = started.elapsed().as_millis();

    let read = |(dir, path): &(Option<usize>, PathBuf)| -> Vec<(Option<usize>, CachedMap)> {
        // One malformed map must not take the whole scan down with it.
        let maps = std::panic::catch_unwind(|| {
            if crate::tja_maps::is_tja_file(path) {
                // A TJA file: an entry per course.
                crate::tja_maps::entries(path).unwrap_or_default()
            } else {
                beatmap::read_meta_file(path)
                    .map(|meta| vec![(path.clone(), meta)])
                    .unwrap_or_default()
            }
        })
        .unwrap_or_default();
        progress.read.fetch_add(1, Ordering::Relaxed);
        let (size, modified) = file_stats(path);
        maps.into_iter()
            .map(|(path, meta)| {
                (
                    *dir,
                    CachedMap {
                        path,
                        meta,
                        size,
                        modified,
                    },
                )
            })
            .collect()
    };
    // Reading headers is I/O-bound: spread it over a thread per core.
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 16);
    let chunk = files.len().div_ceil(threads).max(1);
    let read: Vec<(Option<usize>, CachedMap)> = std::thread::scope(|s| {
        let handles: Vec<_> = files
            .chunks(chunk)
            .map(|part| s.spawn(move || part.iter().flat_map(read).collect::<Vec<_>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });

    let mut fresh: Vec<CachedFolder> = walked
        .into_iter()
        .map(|(dir, modified)| CachedFolder {
            dir,
            modified,
            maps: Vec::new(),
            tja: TJA_READ,
        })
        .collect();
    let mut maps: Vec<CachedMap> = kept.iter().flat_map(|f| f.maps.iter().cloned()).collect();
    for (dir, map) in read {
        if let Some(d) = dir {
            fresh[d].maps.push(map.clone());
        }
        maps.push(map);
    }
    let read_ms = started.elapsed().as_millis();
    // Folders of other scans (another Songs folder, a single map) stay cached; ones gone from
    // a folder just scanned are dropped.
    let unchanged = kept.len();
    let gone = cache.values().filter(|f| scanned(&f.dir)).count();
    kept.extend(fresh);
    kept.extend(cache.into_values().filter(|f| !scanned(&f.dir)));
    save_cache(cache_path, kept);
    let files_read = files.len();
    let entries = entries_of(maps);
    log_scan(
        cache_path,
        &format!(
            "cache {cache_state:?}: {cached_folders} folders; {unchanged} unchanged, {moved} changed, {unseen} not in it, {gone} gone; {files_read} files read, {} maps | ms: load {loaded_ms}, list up {shown_ms}, folders checked {walked_ms}, files read {read_ms}, done {}",
            entries.len(),
            started.elapsed().as_millis(),
        ),
    );
    entries
}

/// The playable maps of `maps`, in the list's order, each difficulty once.
fn entries_of(maps: Vec<CachedMap>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = maps
        .into_iter()
        .filter(|m| m.meta.is_playable())
        .map(|m| Entry::from_parts(m.path, m.meta, m.size, m.modified))
        .collect();
    entries.sort_by(|a, b| {
        // Same-named songs from different folders stay separate sets.
        let key = |e: &Entry| {
            (
                e.meta.artist.to_lowercase(),
                e.meta.title.to_lowercase(),
                e.set_key().to_path_buf(),
            )
        };
        key(a).cmp(&key(b)).then(a.size.cmp(&b.size))
    });
    // The same difficulty in two folders (a set downloaded again, a copy of the folder) is
    // listed once.
    let mut copies = std::collections::HashSet::new();
    entries.retain(|e| {
        let m = &e.meta;
        m.beatmap_id.is_none()
            || copies.insert((
                m.set_id,
                m.beatmap_id,
                m.version.clone(),
                m.title.clone(),
                m.artist.clone(),
                e.size,
            ))
    });
    entries
}

/// The same beatmap set: by set ID when both maps have one, else by artist, title and mapper.
fn same_set(a: &Meta, b: &Meta) -> bool {
    match (a.set_id.filter(|&id| id > 0), b.set_id.filter(|&id| id > 0)) {
        (Some(x), Some(y)) => x == y,
        _ => a.artist == b.artist && a.title == b.title && a.creator == b.creator,
    }
}

/// What unpacking an `.osz` (its difficulties: header and content hash) would add: how many of
/// its difficulties are neither in the list with the same content (maps deleted this session,
/// in `gone`, don't count) nor in `pending` (on their way already), and the folder of the set if some of it is here.
pub fn osz_news<'a>(
    library: &'a [Entry],
    gone: &std::collections::HashSet<PathBuf>,
    pending: &std::collections::HashSet<u64>,
    maps: &[(Meta, u64)],
) -> (usize, Option<&'a Path>) {
    let mut home = None;
    let mut fresh = 0;
    for (meta, hash) in maps {
        let mut here = pending.contains(hash);
        // A map deleted this session is still in the library (song select only leaves it out):
        // dropped in again, it's new.
        for e in library
            .iter()
            .filter(|e| same_set(&e.meta, meta) && !gone.contains(&e.path))
        {
            home = home.or(e.path.parent());
            // Only same-named difficulties get hashed: reading every file would take a while.
            here = here || (e.meta.version == meta.version && e.hash() == *hash);
        }
        fresh += usize::from(!here);
    }
    (fresh, home)
}

/// When each map was last played in taiko.rs (`plays.tsv`: Unix seconds, tab, path).
pub(crate) fn load_plays() -> std::collections::HashMap<PathBuf, u64> {
    if let Some(plays) = crate::store::with(|s| s.plays()) {
        return plays;
    }
    config::data_dir()
        .and_then(|d| std::fs::read_to_string(d.join("plays.tsv")).ok())
        .map(|text| parse_plays(&text))
        .unwrap_or_default()
}

/// `plays.tsv`'s lines; a map played more than once keeps its latest.
pub(crate) fn parse_plays(text: &str) -> std::collections::HashMap<PathBuf, u64> {
    let mut out = std::collections::HashMap::new();
    for line in text.lines() {
        if let Some((t, path)) = line.split_once('\t')
            && let Ok(t) = t.parse::<u64>()
        {
            let slot = out.entry(PathBuf::from(path)).or_insert(0);
            *slot = (*slot).max(t);
        }
    }
    out
}

/// Where downloaded maps go: the first Songs folder being scanned, else taiko.rs's own (which
/// is scanned at startup when it exists).
pub(crate) fn download_dir(inputs: &[PathBuf]) -> PathBuf {
    if let Some(dir) = inputs.iter().find(|p| p.is_dir()) {
        return dir.clone();
    }
    config::own_dir("Songs").unwrap_or_else(|| PathBuf::from("Songs"))
}

/// Of a set's maps, the ones to show: its taiko difficulties, else (a set of converts) all.
pub(crate) fn main_maps<'a>(maps: impl Iterator<Item = &'a Entry>) -> Vec<PathBuf> {
    let maps: Vec<&Entry> = maps.collect();
    let taiko = maps.iter().any(|e| e.meta.mode == 1);
    maps.into_iter()
        .filter(|e| !taiko || e.meta.mode == 1)
        .map(|e| e.path.clone())
        .collect()
}

/// What to scan without arguments: the Songs folder (picked in settings, else osu!'s), plus the
/// config's extra `songs =` lines.
pub(crate) fn song_inputs(cfg: &Config) -> Vec<PathBuf> {
    let mut inputs = song_dirs();
    inputs.extend(cfg.songs.iter().cloned());
    inputs
}

/// What the library scans: `inputs`, plus taiko.rs's own custom maps folder `custom` and the
/// TJA charts' folder `tja` when they exist (`custom` when it
/// exists, whatever the Songs folder setting says. It is kept out of the Songs folders (where
/// osu! maps are downloaded and osu!.db is looked for).
pub(crate) fn with_custom(
    mut inputs: Vec<PathBuf>,
    custom: &Path,
    tja: Option<&Path>,
) -> Vec<PathBuf> {
    add_own_root(custom);
    if custom.is_dir() && !inputs.iter().any(|i| i == custom) {
        inputs.push(custom.to_path_buf());
    }
    // The TJA charts' folder too (`tja_maps`), made if it isn't there yet.
    if let Some(tja) = tja {
        crate::tja_maps::add_root(tja);
        let _ = std::fs::create_dir_all(tja);
        if tja.is_dir() && !inputs.iter().any(|i| i == tja) {
            inputs.push(tja.to_path_buf());
        }
    }
    inputs
}

/// What a library scan hands over: the list from the cache straight away, if there's one, then the
/// list as it is on disk.
pub(crate) enum Scanned {
    Cached(Vec<Entry>),
    Done(Vec<Entry>),
}

/// Scans `inputs` on a background thread so the window appears at once, even with a huge
/// library.
pub(crate) fn start_scan(inputs: Vec<PathBuf>) -> (Receiver<Scanned>, Arc<ScanProgress>) {
    let found = Arc::new(ScanProgress::default());
    let (tx, rx) = mpsc::channel();
    let counter = found.clone();
    std::thread::Builder::new()
        .name("library".into())
        .spawn(move || {
            let started = Instant::now();
            let early = tx.clone();
            let library =
                scan_cached_counting(&inputs, &counter, &library_cache(), &mut |cached| {
                    let _ = early.send(Scanned::Cached(cached));
                });
            eprintln!(
                "scanned {} files in {:.0} ms",
                counter.read(),
                started.elapsed().as_secs_f64() * 1000.0
            );
            let _ = tx.send(Scanned::Done(library));
        })
        .expect("spawn library scan");
    (rx, found)
}

/// The library entry for a map someone else named: the file's content hash identifies it (the
/// title can differ, e.g. romanised on one side and Cyrillic on the other).
pub(crate) fn find_map(library: &[Entry], m: &net::MapInfo) -> Option<usize> {
    library
        .iter()
        .position(|e| e.meta.version == m.version && e.hash() == m.hash)
}

/// Freestyle: the difficulties a player can pick for the lobby map at `host` (library indices):
/// the osu! maps in its set's folder that play its music, the host's among them. A TJA chart has
/// only itself.
pub(crate) fn freestyle_choices(library: &[Entry], host: usize) -> Vec<usize> {
    let Some(h) = library.get(host) else {
        return Vec::new();
    };
    if h.is_tja() {
        return vec![host];
    }
    let folder = h.path.parent();
    library
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            !e.is_tja()
                && e.path.parent() == folder
                && e.meta.audio_file.eq_ignore_ascii_case(&h.meta.audio_file)
        })
        .map(|(i, _)| i)
        .collect()
}

/// The map an online score was played on: only maps of its set or with its name are hashed
/// (hashing reads the file).
pub(crate) fn find_score_map(library: &[Entry], s: &online::OnlineScore) -> Option<usize> {
    library.iter().position(|e| {
        let candidate = match (s.set_id, e.set_id()) {
            (Some(a), Some(b)) => a == b,
            _ => online::clean_text(&e.label(), 160) == s.map,
        };
        candidate && e.hash() == s.map_hash
    })
}

#[cfg(test)]
mod hash_tests {
    use super::*;

    #[test]
    fn hashes_worked_out_off_the_frame_are_the_entries_own_and_a_cover_is_kept() {
        let dir = std::env::temp_dir().join(format!("taiko-hasher-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let entries: Vec<Entry> = (0..3)
            .map(|i| {
                let path = dir.join(format!("{i}.osu"));
                std::fs::write(&path, format!("osu file format v14\n// {i}\n")).unwrap();
                let meta = Meta {
                    background: (i != 2).then(|| "bg.jpg".to_string()),
                    ..Default::default()
                };
                Entry::from_parts(path, meta, 0, 0)
            })
            .collect();
        assert!(
            entries.iter().all(|e| e.known_hash().is_none()),
            "none read yet"
        );
        assert_eq!(index_in(&entries, &entries[2]), Some(2));
        let elsewhere = Entry::from_parts(dir.join("x.osu"), Meta::default(), 0, 0);
        assert_eq!(index_in(&entries, &elsewhere), None);

        let mut hasher = Hasher::default();
        for i in [0, 2, 0, 7] {
            hasher.want(&entries, i);
        }
        for _ in 0..2000 {
            hasher.take_in(&entries);
            if !hasher.is_busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(!hasher.is_busy(), "the hashes came");
        assert_eq!(entries[1].known_hash(), None, "not asked for");
        for i in [0, 2] {
            let read = work_out_hash(&entries[i].path, false);
            assert_eq!(entries[i].known_hash(), Some(read), "entry {i}");
            assert_eq!(entries[i].hash(), read);
        }

        // Its picture and key, as song select's cards ask for them.
        let (path, key) = entries[0].cover().expect("names a picture");
        let bg = crate::preview::background_path(&entries[0]).unwrap();
        assert_eq!(path, bg.as_path());
        assert_eq!(key, crate::render::path_picture_key(&bg));
        assert!(entries[2].cover().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hasher_waits_while_held_and_finishes_when_released() {
        let dir = std::env::temp_dir().join(format!("taiko-hasher-hold-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("0.osu");
        std::fs::write(&path, "osu file format v14\n// hold\n").unwrap();
        let entries = [Entry::from_parts(path, Meta::default(), 0, 0)];
        let mut hasher = Hasher::default();
        hasher.hold(true);
        assert!(hasher.held());
        hasher.want(&entries, 0);
        std::thread::sleep(std::time::Duration::from_millis(150));
        hasher.take_in(&entries);
        assert!(hasher.is_busy(), "held: stays queued");
        assert_eq!(entries[0].known_hash(), None, "not hashed while held");

        hasher.hold(false);
        assert!(!hasher.held());
        for _ in 0..2000 {
            hasher.take_in(&entries);
            if !hasher.is_busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(!hasher.is_busy(), "released: finishes");
        assert_eq!(
            entries[0].known_hash(),
            Some(work_out_hash(&entries[0].path, false))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_maps_folder_is_its_parent_however_it_is_found() {
        use std::path::Path;
        for path in [
            "/home/p/Songs/1 A - B/a.osu",
            "Songs/1 A - B/b [Oni].osu",
            "/a//b/c.osu",
            "/c.osu",
            "c.osu",
            "/x/y/z/",
        ] {
            let path = Path::new(path);
            assert_eq!(
                super::folder_of(path),
                path.parent().unwrap_or(Path::new("")),
                "{path:?}"
            );
        }
        #[cfg(windows)]
        for path in [r"C:\Songs\1 A - B\a.osu", r"C:\a.osu", "C:/Songs/x/a.osu"] {
            let path = Path::new(path);
            assert_eq!(super::folder_of(path), path.parent().unwrap(), "{path:?}");
        }
    }

    use super::*;

    /// osu!lazer's `.olz` export is the same zip as an `.osz`: it is a map archive, it is read
    /// and the game can be opened with it.
    #[test]
    fn an_olz_from_osu_lazer_is_read_like_an_osz() {
        for name in ["a.olz", "a.OLZ", "a.osz", "a.rsz"] {
            assert!(is_map_archive(Path::new(name)), "{name}");
        }
        assert!(!is_map_archive(Path::new("a.zip")));
        assert!(!is_rsz(Path::new("a.olz")));
        let root = std::env::temp_dir().join(format!("taiko-olz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let osu = "osu file format v14\n\n[General]\nMode: 1\n\n[Metadata]\nTitle:Lazer\nVersion:Oni\n\n[Difficulty]\nOverallDifficulty:5\n";
        let mut found = Vec::new();
        for ext in ["osz", "olz"] {
            let archive = root.join(format!("set.{ext}"));
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
            zip.start_file("oni.osu", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zip, osu.as_bytes()).unwrap();
            zip.finish().unwrap();
            assert!(is_library_input(&archive), "{ext} is scanned");
            let cfg = Config::default();
            assert_eq!(
                startup_inputs(std::slice::from_ref(&archive), &cfg),
                vec![archive.clone()]
            );
            found.push(crate::download::archive_maps(&archive).unwrap());
        }
        assert_eq!(found[0].len(), 1);
        assert_eq!(found[0][0].0.title, "Lazer");
        let hashes = |i: usize| found[i].iter().map(|m| m.1).collect::<Vec<_>>();
        assert_eq!(hashes(0), hashes(1), "the same maps from either extension");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A file the game was opened with that it can't read (an archive type it doesn't know, a
    /// path that isn't there) leaves the usual songs in place instead of an empty list.
    #[test]
    fn a_file_the_library_cant_read_on_the_command_line_keeps_the_usual_songs() {
        let root = std::env::temp_dir().join(format!("taiko-rs-args-{}", std::process::id()));
        let songs = root.join("Songs");
        std::fs::create_dir_all(&songs).unwrap();
        let unknown = root.join("set.zip");
        std::fs::write(&unknown, b"zip").unwrap();
        let cfg = Config {
            songs: vec![songs.clone()],
            ..Config::default()
        };
        let usual = song_inputs(&cfg);
        assert!(usual.contains(&songs));
        assert_eq!(startup_inputs(&[], &cfg), usual);
        assert_eq!(startup_inputs(std::slice::from_ref(&unknown), &cfg), usual);
        assert_eq!(startup_inputs(&[root.join("gone.rsz")], &cfg), usual);
        // What it can read is what it scans.
        let map = root.join("a.osu");
        std::fs::write(&map, b"osu").unwrap();
        assert_eq!(startup_inputs(&[unknown, map.clone()], &cfg), vec![map]);
        assert_eq!(
            startup_inputs(std::slice::from_ref(&songs), &cfg),
            vec![songs]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_osz_already_in_the_list_adds_nothing() {
        let root = std::env::temp_dir().join(format!("taiko-rs-news-{}", std::process::id()));
        let set = root.join("123 A - T");
        std::fs::create_dir_all(&set).unwrap();
        let meta = |version: &str, set_id| Meta {
            artist: "A".into(),
            title: "T".into(),
            creator: "c".into(),
            version: version.into(),
            set_id,
            ..Default::default()
        };
        std::fs::write(set.join("oni.osu"), b"oni").unwrap();
        let library = [Entry::new(set.join("oni.osu"), meta("Oni", Some(123)))];
        let hash = |b: &[u8]| crate::net::map_hash(b);
        let none = std::collections::HashSet::new();
        let no_gone = std::collections::HashSet::new();
        // The same file: nothing new, and the set's folder is known.
        assert_eq!(
            osz_news(
                &library,
                &no_gone,
                &none,
                &[(meta("Oni", Some(123)), hash(b"oni"))]
            ),
            (0, Some(set.as_path()))
        );
        // One more difficulty, and an updated Oni.
        let maps = [
            (meta("Oni", Some(123)), hash(b"oni v2")),
            (meta("Muzukashii", Some(123)), hash(b"muzu")),
        ];
        assert_eq!(osz_news(&library, &no_gone, &none, &maps).0, 2);
        // Dropped twice: the first one is still unpacking.
        let pending = maps.iter().map(|m| m.1).collect();
        assert_eq!(osz_news(&library, &no_gone, &pending, &maps).0, 0);
        // Unsubmitted maps (no set ID) match by artist, title and mapper.
        assert_eq!(
            osz_news(
                &library,
                &no_gone,
                &none,
                &[(meta("Oni", None), hash(b"oni"))]
            ),
            (0, Some(set.as_path()))
        );
        assert_eq!(
            osz_news(
                &library,
                &no_gone,
                &none,
                &[(
                    Meta {
                        creator: "d".into(),
                        ..meta("Oni", None)
                    },
                    hash(b"oni")
                )]
            ),
            (1, None)
        );
        // Deleted this session (still in the library, left out of song select): dropped in
        // again, it's new.
        let gone = std::collections::HashSet::from([set.join("oni.osu")]);
        assert_eq!(
            osz_news(
                &library,
                &gone,
                &none,
                &[(meta("Oni", Some(123)), hash(b"oni"))]
            ),
            (1, None)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_rescan_reads_only_the_folders_that_changed() {
        let root = std::env::temp_dir().join(format!("taiko-rs-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let songs = root.join("Songs");
        let osu = |title: &str, version: &str| {
            format!(
                "osu file format v14\n\n[General]\nMode: 1\n\n[Metadata]\nTitle:{title}\nVersion:{version}\n"
            )
        };
        for set in ["1 A", "2 B", "4 D"] {
            std::fs::create_dir_all(songs.join(set)).unwrap();
            std::fs::write(songs.join(set).join("oni.osu"), osu(set, "Oni")).unwrap();
        }
        let cache = root.join("library.json");
        let scan = || {
            let found = AtomicUsize::new(0);
            let mut v: Vec<(String, String)> =
                scan_cached(std::slice::from_ref(&songs), &found, &cache, &mut |_| {})
                    .into_iter()
                    .map(|e| (e.meta.title, e.meta.version))
                    .collect();
            v.sort();
            v
        };
        assert_eq!(scan().len(), 3);
        // Rewritten in place, its folder unchanged: not read again (the cached header is shown).
        std::fs::write(songs.join("1 A").join("oni.osu"), osu("renamed", "Oni")).unwrap();
        // A new difficulty changes its folder, a new folder is read, a deleted one goes.
        std::fs::write(songs.join("2 B").join("muzu.osu"), osu("2 B", "Muzukashii")).unwrap();
        std::fs::create_dir_all(songs.join("3 C")).unwrap();
        std::fs::write(songs.join("3 C").join("kantan.osu"), osu("3 C", "Kantan")).unwrap();
        std::fs::remove_dir_all(songs.join("4 D")).unwrap();
        let names: Vec<(String, String)> = [
            ("1 A", "Oni"),
            ("2 B", "Muzukashii"),
            ("2 B", "Oni"),
            ("3 C", "Kantan"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        assert_eq!(scan(), names);
        // And again, all from the cache.
        assert_eq!(scan(), names);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_or_difficulty_found_twice_is_listed_once() {
        let root = std::env::temp_dir().join(format!("taiko-rs-twice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let songs = root.join("Songs");
        let osu = |version: &str| {
            format!(
                "osu file format v14\n\n[General]\nMode: 1\n\n[Metadata]\nTitle:T\nArtist:A\nVersion:{version}\nBeatmapID:7\nBeatmapSetID:3\n"
            )
        };
        for set in ["3 A - T", "3 A - T (1)"] {
            std::fs::create_dir_all(songs.join(set)).unwrap();
            std::fs::write(songs.join(set).join("oni.osu"), osu("Oni")).unwrap();
        }
        // Edited (another difficulty name): a map of its own.
        std::fs::write(songs.join("3 A - T (1)").join("od10.osu"), osu("Oni OD10")).unwrap();
        let found = AtomicUsize::new(0);
        let scanned = scan_cached(
            &[songs.clone(), songs.join(".")],
            &found,
            &root.join("library.json"),
            &mut |_| {},
        );
        let mut versions: Vec<String> = scanned.into_iter().map(|e| e.meta.version).collect();
        versions.sort();
        assert_eq!(versions, ["Oni", "Oni OD10"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn picking_an_osu_install_scans_its_songs_folder() {
        let root = std::env::temp_dir().join(format!("taiko-rs-pick-{}", std::process::id()));
        let install = root.join("osu!");
        std::fs::create_dir_all(install.join("Songs")).unwrap();
        std::fs::write(install.join("osu!.db"), b"").unwrap();
        assert_eq!(picked_songs(&install), install.join("Songs"));
        // A Songs folder moved in osu!'s settings.
        std::fs::create_dir_all(root.join("Maps")).unwrap();
        std::fs::write(
            install.join("osu!.player.cfg"),
            format!(
                "Skin = Default\nBeatmapDirectory = {}\n",
                root.join("Maps").display()
            ),
        )
        .unwrap();
        assert_eq!(picked_songs(&install), root.join("Maps"));
        // Any other folder is scanned as it is.
        assert_eq!(picked_songs(&root.join("Maps")), root.join("Maps"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A folder to scan, with a cache beside it. `name` keeps tests apart.
    fn songs_folder(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("taiko-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let songs = root.join("Songs");
        std::fs::create_dir_all(&songs).unwrap();
        let cache = root.join("library-v3.json");
        (root, songs, cache)
    }

    fn add_map(songs: &Path, set: &str, od: &str) {
        let dir = songs.join(set);
        std::fs::create_dir_all(&dir).unwrap();
        let osu = format!(
            "osu file format v14\n\n[General]\nMode: 1\n\n[Metadata]\nTitle:{set}\nVersion:Oni\n\n[Difficulty]\nOverallDifficulty:{od}\n"
        );
        std::fs::write(dir.join("oni.osu"), osu).unwrap();
    }

    fn quiet_scan(songs: &Path, cache: &Path) -> (Vec<Entry>, String) {
        let found = AtomicUsize::new(0);
        let entries = scan_cached(
            std::slice::from_ref(&songs.to_path_buf()),
            &found,
            cache,
            &mut |_| {},
        );
        let log = std::fs::read_to_string(cache.with_file_name("library-scan.log")).unwrap();
        (entries, log.lines().last().unwrap().to_string())
    }

    /// A TJA folder cached as an older game read its courses (no `tja` mark, the level in the
    /// name) is read again; an osu! set in the same cache is not.
    #[test]
    fn tja_courses_cached_the_old_way_are_read_again() {
        let (root, songs, cache) = songs_folder("tja-read");
        add_map(&songs, "1 osu set", "5");
        let tja = root.join("Tja");
        std::fs::create_dir_all(tja.join("Song")).unwrap();
        std::fs::write(
            tja.join("Song/song.tja"),
            "TITLE:T\nBPM:120\nMAKER:Team\nNOTESDESIGNER3:Oni Person\nCOURSE:Oni\nLEVEL:8\n#START\n1,\n#END\n",
        )
        .unwrap();
        crate::tja_maps::add_root(&tja);
        let found = AtomicUsize::new(0);
        let scan = || scan_cached(&[songs.clone(), tja.clone()], &found, &cache, &mut |_| {});
        let course = |entries: &[Entry]| {
            let e = entries.iter().find(|e| e.is_tja()).expect("the course");
            (e.meta.version.clone(), e.meta.level, e.meta.creator.clone())
        };
        let now = ("Oni".to_string(), Some(8.0), "Oni Person".to_string());
        assert_eq!(course(&scan()), now);
        // As a cache from before this game read levels and charters had it.
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&cache).unwrap()).unwrap();
        for folder in json.as_array_mut().unwrap() {
            folder.as_object_mut().unwrap().remove("tja");
            for map in folder["maps"].as_array_mut().unwrap() {
                let meta = map["meta"].as_object_mut().unwrap();
                if meta["version"] == "Oni" && meta["title"] == "T" {
                    meta.insert("version".into(), "Oni ★8".into());
                    meta.insert("creator".into(), "Team".into());
                    meta.remove("level");
                }
            }
        }
        std::fs::write(&cache, serde_json::to_vec(&json).unwrap()).unwrap();
        let (entries, log) = quiet_scan_all(&[songs.clone(), tja.clone()], &cache);
        assert_eq!(course(&entries), now);
        assert!(
            log.contains("1 unchanged") && log.contains("1 not in it"),
            "only the TJA folder is read again: {log}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_scan_counts_towards_the_maps_it_reads_guessing_from_the_cache_first() {
        let (root, songs, cache) = songs_folder("progress");
        for set in ["1 a", "2 b", "3 c"] {
            add_map(&songs, set, "5");
        }
        let inputs = [songs.clone()];
        let first = ScanProgress::default();
        scan_cached_counting(&inputs, &first, &cache, &mut |_| {
            panic!("nothing cached yet")
        });
        let all_read = ScanShown {
            read: 3,
            total: 3,
            exact: true,
        };
        assert_eq!(first.shown(), all_read);

        let again = ScanProgress::default();
        let mut early = None;
        scan_cached_counting(&inputs, &again, &cache, &mut |_| {
            early = Some(again.shown())
        });
        let guessed = ScanShown {
            read: 0,
            total: 3,
            exact: false,
        };
        assert_eq!(early, Some(guessed));
        assert_eq!(again.shown(), all_read);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_progress_reads_as_a_count_out_of_the_total_when_there_is_one() {
        let label = |read, total, exact| ScanShown { read, total, exact }.label();
        assert_eq!(label(5, 0, false), "5 files read");
        assert_eq!(label(5, 40, false), "5 of about 40 files read");
        assert_eq!(label(50, 40, false), "50 files read");
        assert_eq!(label(5, 40, true), "5 of 40 files read");
    }

    fn quiet_scan_all(inputs: &[PathBuf], cache: &Path) -> (Vec<Entry>, String) {
        let found = AtomicUsize::new(0);
        let entries = scan_cached(inputs, &found, cache, &mut |_| {});
        let log = std::fs::read_to_string(cache.with_file_name("library-scan.log")).unwrap();
        (entries, log.lines().last().unwrap().to_string())
    }

    #[test]
    fn deleted_maps_leave_the_cache_at_once() {
        let (root, songs, cache) = songs_folder("forget");
        add_map(&songs, "1 kept", "5");
        add_map(&songs, "2 set", "5");
        std::fs::write(
            songs.join("2 set/easy.osu"),
            "osu file format v14\n\n[General]\nMode: 1\n\n[Metadata]\nTitle:2 set\nVersion:Easy\n",
        )
        .unwrap();
        add_map(&songs, "3 gone", "5");
        let (first, _) = quiet_scan(&songs, &cache);
        assert_eq!(first.len(), 4);
        let early = |cache: &Path| -> Vec<PathBuf> {
            let mut maps: Vec<PathBuf> = load_cache(cache)
                .0
                .into_values()
                .flat_map(|f| f.maps.into_iter().map(|m| m.path))
                .collect();
            maps.sort();
            maps
        };
        // A difficulty: its folder stays cached without it.
        let easy = songs.join("2 set/easy.osu");
        forget_in_cache(&cache, std::slice::from_ref(&easy), None);
        assert!(!early(&cache).contains(&easy));
        assert_eq!(early(&cache).len(), 3);
        // A whole set: its folder goes.
        let set = songs.join("3 gone");
        forget_in_cache(&cache, &[set.join("oni.osu")], Some(&set));
        let left = early(&cache);
        assert_eq!(
            left,
            [songs.join("1 kept/oni.osu"), songs.join("2 set/oni.osu")]
        );
        assert!(!load_cache(&cache).0.contains_key(&folder_key(&set)));
        // Without a cache there's nothing to change, and none is made.
        let none = root.join("none.json");
        forget_in_cache(&none, &[easy], None);
        assert!(!none.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_map_with_a_number_json_cant_hold_leaves_the_cache_working() {
        let (root, songs, cache) = songs_folder("nan");
        add_map(&songs, "1 good", "5");
        for (i, bad) in ["nan", "inf", "-inf", "1e999"].iter().enumerate() {
            add_map(&songs, &format!("{} bad", i + 2), bad);
        }
        let (first, _) = quiet_scan(&songs, &cache);
        assert_eq!(first.len(), 5);
        assert!(first.iter().all(|e| e.meta.od.is_finite()));
        let (again, log) = quiet_scan(&songs, &cache);
        assert_eq!(again.len(), 5);
        assert!(log.contains("cache Read"), "{log}");
        assert!(
            log.contains("5 unchanged") && log.contains("0 files read"),
            "{log}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cache_from_before_that_only_loses_the_folders_it_cant_read() {
        let (root, songs, cache) = songs_folder("damaged");
        add_map(&songs, "1 good", "5");
        add_map(&songs, "2 good", "5");
        add_map(&songs, "3 bad", "5");
        quiet_scan(&songs, &cache);
        // What a map of `nan` used to leave in the cache.
        let text = std::fs::read_to_string(&cache).unwrap();
        let (bad, _) = text
            .match_indices("\"od\":5.0")
            .find(|(at, _)| {
                text[..*at]
                    .rfind("\"dir\"")
                    .is_some_and(|d| text[d..*at].contains("3 bad"))
            })
            .unwrap();
        let mut broken = text.clone();
        broken.replace_range(bad..bad + 8, "\"od\":null");
        std::fs::write(&cache, broken).unwrap();
        let (entries, log) = quiet_scan(&songs, &cache);
        assert_eq!(entries.len(), 3);
        assert!(log.contains("Damaged(1"), "{log}");
        assert!(
            log.contains("2 unchanged") && log.contains("1 files read"),
            "{log}"
        );
        // And it's whole again.
        assert!(quiet_scan(&songs, &cache).1.contains("cache Read"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cache_thats_garbage_is_said_to_be_and_read_again() {
        let (root, songs, cache) = songs_folder("garbage");
        add_map(&songs, "1 good", "5");
        std::fs::write(&cache, "not json").unwrap();
        let (entries, log) = quiet_scan(&songs, &cache);
        assert_eq!(entries.len(), 1);
        assert!(
            log.contains("Unreadable") && log.contains("1 not in it"),
            "{log}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_cached_list_comes_before_the_disk_is_looked_at() {
        let (root, songs, cache) = songs_folder("early");
        add_map(&songs, "1 a", "5");
        add_map(&songs, "2 b", "5");
        quiet_scan(&songs, &cache);
        // What's on disk has moved on since; the early list doesn't know yet, the last one does.
        add_map(&songs, "3 new", "5");
        std::fs::remove_dir_all(songs.join("1 a")).unwrap();
        let mut early = Vec::new();
        let found = AtomicUsize::new(0);
        let last = scan_cached(std::slice::from_ref(&songs), &found, &cache, &mut |e| {
            early.push(e.len());
        });
        assert_eq!(early, [2]);
        assert_eq!(last.len(), 2);
        assert!(last.iter().any(|e| e.meta.title == "3 new"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_cached_means_nothing_early() {
        let (root, songs, cache) = songs_folder("first");
        add_map(&songs, "1 a", "5");
        let mut calls = 0;
        let found = AtomicUsize::new(0);
        scan_cached(std::slice::from_ref(&songs), &found, &cache, &mut |_| {
            calls += 1
        });
        assert_eq!(calls, 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_scan_log_keeps_to_its_length() {
        let (root, songs, cache) = songs_folder("log");
        add_map(&songs, "1 a", "5");
        for _ in 0..SCAN_LOG_LINES + 5 {
            log_scan(&cache, "a line");
        }
        let log = std::fs::read_to_string(cache.with_file_name("library-scan.log")).unwrap();
        assert_eq!(log.lines().count(), SCAN_LOG_LINES);
        let _ = (songs, std::fs::remove_dir_all(&root));
    }

    #[test]
    fn concurrent_save_cache_writes_do_not_corrupt_or_leave_partials() {
        let (root, _songs, cache) = songs_folder("concurrent-save");
        let dir = cache.parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        std::thread::scope(|s| {
            for t in 0..8usize {
                let cache = cache.clone();
                let root = root.clone();
                s.spawn(move || {
                    for k in 0..15usize {
                        let folder = CachedFolder {
                            dir: root.join(format!("set-{t}-{k}")),
                            modified: (t * 100 + k) as u128,
                            maps: Vec::new(),
                            tja: TJA_READ,
                        };
                        save_cache(&cache, vec![folder]);
                    }
                });
            }
        });
        let (loaded, state) = load_cache(&cache);
        assert!(
            !matches!(state, CacheState::Missing | CacheState::Unreadable(_)),
            "cache must remain valid JSON after concurrent saves: {state:?}"
        );
        assert_eq!(loaded.len(), 1);
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".partial"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "no .partial temp files left behind: {leftovers:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
