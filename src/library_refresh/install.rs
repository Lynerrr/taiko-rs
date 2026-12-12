use crate::{Entry, Job, MpPlay, MpWait, ResultsScreen, Select, State, fresh_seed, mapinfo, osudb};
use std::path::PathBuf;

impl State {
    /// The library path of the music player's active track, if the player is open.
    pub(super) fn active_player_path(&self) -> Option<PathBuf> {
        self.player
            .as_ref()
            .and_then(|p| p.list.entry())
            .and_then(|i| self.library.get(i))
            .map(|e| e.path.clone())
    }

    /// `library` in place of the list, on `selected` if that's still there, else a random song.
    pub(crate) fn use_library(&mut self, library: Vec<Entry>, selected: Option<PathBuf>) {
        let player_path = self.active_player_path();
        self.use_library_with_player(library, selected, player_path);
    }

    pub(super) fn use_library_with_player(
        &mut self,
        library: Vec<Entry>,
        selected: Option<PathBuf>,
        player_path: Option<PathBuf>,
    ) {
        let results_path = self
            .scene
            .screen_as::<ResultsScreen>()
            .or_else(|| {
                self.behind
                    .as_deref()
                    .and_then(|s| s.screen_as::<ResultsScreen>())
            })
            .filter(|r| !r.gone)
            .and_then(|r| self.library.get(r.entry))
            .map(|e| e.path.clone());
        let mp_wait_path = self
            .scene
            .screen_as::<MpWait>()
            .filter(|w| !w.gone)
            .and_then(|w| self.library.get(w.entry))
            .map(|e| e.path.clone());
        let mp_play_path = self
            .scene
            .screen_as::<MpPlay>()
            .filter(|p| !p.gone)
            .and_then(|p| self.library.get(p.entry))
            .map(|e| e.path.clone());
        let mp_diff_path = self
            .mp
            .as_ref()
            .and_then(|s| s.difficulty)
            .and_then(|i| self.library.get(i))
            .map(|e| e.path.clone());
        self.stars.clear();
        self.preview.forget();
        eprintln!("found {} playable difficulties", library.len());
        self.library = library;
        if let Some(p) = &mut self.player {
            let entry = player_path
                .as_deref()
                .and_then(|path| self.library.iter().position(|e| e.path == path));
            p.rebuild(&self.library, entry, fresh_seed());
        }
        if let Some(r) = self.scene.screen_mut::<ResultsScreen>().or_else(|| {
            self.behind
                .as_deref_mut()
                .and_then(|s| s.screen_mut::<ResultsScreen>())
        }) {
            match results_path
                .as_deref()
                .and_then(|path| self.library.iter().position(|e| e.path == path))
            {
                Some(i) => {
                    r.entry = i;
                    r.gone = false;
                }
                None => {
                    r.gone = true;
                }
            }
        }
        if let Some(w) = self.scene.screen_mut::<MpWait>() {
            match mp_wait_path
                .as_deref()
                .and_then(|path| self.library.iter().position(|e| e.path == path))
            {
                Some(i) => {
                    w.entry = i;
                    w.gone = false;
                }
                None => {
                    w.gone = true;
                }
            }
        }
        if let Some(p) = self.scene.screen_mut::<MpPlay>() {
            match mp_play_path
                .as_deref()
                .and_then(|path| self.library.iter().position(|e| e.path == path))
            {
                Some(i) => {
                    p.entry = i;
                    p.gone = false;
                }
                None => {
                    p.gone = true;
                }
            }
        }
        self.rebuild_library_indices();
        // Song select's cards show every set's background: small copies made ahead read fast.
        // 1.0's look has no cards.
        if self.cfg.main_menu && !self.cfg.legacy_menu {
            let mut seen: std::collections::HashSet<(&std::ffi::OsStr, &str)> =
                std::collections::HashSet::new();
            let mut paths = Vec::new();
            for e in &self.library {
                let Some(bg) = e.meta.background.as_deref().filter(|s| !s.is_empty()) else {
                    continue;
                };
                let Some(dir) = e.path.parent() else {
                    continue;
                };
                if seen.insert((dir.as_os_str(), bg)) {
                    paths.push(dir.join(bg));
                }
            }
            self.card_pictures.prewarm(paths.clone());
            self.pictures.prewarm(paths);
        }
        // Keep whatever was typed into the search box while scanning, and the sort.
        let filter = std::mem::take(&mut self.select.filter);
        let played = std::mem::take(&mut self.select.played);
        let status = std::mem::take(&mut self.select.status);
        let server_loved = std::mem::take(&mut self.select.server_loved);
        let server_epic = std::mem::take(&mut self.select.server_epic);
        let custom_folder = std::mem::take(&mut self.select.custom_folder);
        let custom_approved = std::mem::take(&mut self.select.custom_approved);
        self.custom_asked = None;
        let nominator = self.select.nominator;
        let admin = self.select.admin;
        let sort = self.select.sort;
        let headings = self.select.headings;
        let tabs = std::mem::take(&mut self.select.tabs);
        self.select = Select::new_unfiltered(&self.library);
        if self.cfg.show_converts {
            self.select.show_converts = true;
        }
        self.select.filter = filter;
        self.select.played = played;
        self.select.status = status;
        self.select.server_loved = server_loved;
        self.select.server_epic = server_epic;
        self.select.custom_folder = custom_folder;
        self.select.custom_approved = custom_approved;
        self.select.nominator = nominator;
        self.select.admin = admin;
        self.select.sort = sort;
        self.select.headings = headings;
        self.select.tabs = tabs;
        self.select.mods_label = self.cfg.mods.label();
        let maps = self
            .library
            .iter()
            .enumerate()
            .map(|(i, e)| (i, e.path.clone(), e.modified, e.size))
            .collect();
        let info = mapinfo::MapInfo::spawn(maps, self.library.len(), self.in_song());
        self.select.info = Some(info.results.clone());
        self.mapinfo = Some(info);
        self.mapinfo_sorted = false;
        let dirs = self.song_dirs.clone();
        self.osudb_rx = Job::spawn(move || dirs.iter().find_map(|d| osudb::load(d)));
        // The ones kept from before, until osu!'s are read again.
        self.show_collections(None);
        self.apply_cached_statuses();
        self.select.refilter(&self.library);
        // Start on a random song rather than the first one every time (not before a map given on
        // the command line, nor in scripted runs, whose screenshots expect the first song).
        if let Some(path) = &selected {
            self.select.select_path(&self.library, path);
        } else if !self.play_when_scanned && self.input_script.is_none() && self.shots.is_none() {
            self.select.random(&self.library);
        }
        // Tests: TAIKO_OPEN_VIDEO=<replay file> opens the video editor for it.
        if let Some(file) = std::env::var_os("TAIKO_OPEN_VIDEO") {
            self.open_video_editor(std::path::Path::new(&file));
        }
        // Tests: TAIKO_WATCH=<replay file> plays it back.
        if let Some(file) = std::env::var_os("TAIKO_WATCH") {
            self.watch_replay(std::path::Path::new(&file));
        }
        if self.play_when_scanned && !self.library.is_empty() {
            self.play_when_scanned = false;
            self.start_loading(0);
        }
        self.find_lobby_map_with(mp_diff_path);
    }
}
