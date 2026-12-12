//! The song list kept up to date while the game runs: maps saved in the editor and sets put into
//! a songs folder by hand join it without a restart. The songs folders are scanned again in the
//! background; a set folder whose time hasn't changed comes from the scan's cache, so only new
//! and rewritten sets are read (the editor saves through a rename, which touches its folder).

mod install;
mod scan;

use crate::{Entry, State, folder_watch, library, services};
pub(crate) use scan::LibraryScan;
use scan::{Completion, Reconciliation};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Coming back to the window looks again at most this often.
const FOCUS_EVERY: Duration = Duration::from_secs(5);

impl State {
    /// Looks at the songs folders again in the background. `asked`: the player asked for it, and
    /// is told what came of it.
    pub(crate) fn refresh_library(&mut self, asked: bool) {
        if self.scan.is_running() {
            // One is running already: what it finds is what this would.
            if asked && !self.scan.request_report() {
                self.toast(
                    tr!(
                        "the songs folders are still being scanned",
                        "曲フォルダをまだスキャン中です",
                        "папки с песнями ещё сканируются"
                    )
                    .to_string(),
                );
            }
            return;
        }
        let roots = self.scan_roots();
        if roots.is_empty() {
            if asked {
                self.toast(
                    tr!(
                        "there's no songs folder to look in",
                        "探す曲フォルダがありません",
                        "нет папки с песнями, где искать"
                    )
                    .to_string(),
                );
            }
            return;
        }
        // A Songs folder gone (a drive unplugged): its maps stay listed rather than leave because
        // taiko.rs's own folder still has some.
        if roots.len() > self.song_dirs.len() && self.song_dirs.iter().any(|d| !d.is_dir()) {
            if asked {
                self.toast(
                    tr!(
                        "the songs folder can't be read just now",
                        "曲フォルダを今は読めません",
                        "папку с песнями сейчас не прочитать"
                    )
                    .to_string(),
                );
            }
            return;
        }
        if asked {
            self.toast(
                tr!(
                    "looking for new and changed maps...",
                    "新しい譜面と変更された譜面を探しています...",
                    "ищу новые и изменённые карты..."
                )
                .to_string(),
            );
        }
        self.scan.refresh(roots, asked);
    }

    pub(crate) fn poll_scan(&mut self) {
        match self.scan.poll(&mut self.select.scanning) {
            Some(Completion::Install(entries)) => self.use_library(entries, None),
            Some(Completion::Check(entries, refreshing)) => self.check_library(entries, refreshing),
            None => {}
        }
    }

    /// The scan's list against the one up: what's new joins the end and what's changed takes its
    /// place, so the indices handed out stay good. What's gone takes the list being rebuilt, which
    /// waits for a next launch if anything could be holding on to one. A map the scan doesn't
    /// cover (one opened by itself) stays while its file is there.
    pub(crate) fn check_library(&mut self, checked: Vec<Entry>, refreshing: Option<bool>) {
        // Nothing where there were maps: the folder can't be reached just now (a drive
        // unplugged), not every map deleted.
        if refreshing.is_some() && checked.is_empty() && !self.library.is_empty() {
            if refreshing == Some(true) {
                self.toast(
                    tr!(
                        "the songs folder can't be read just now",
                        "曲フォルダを今は読めません",
                        "папку с песнями сейчас не прочитать"
                    )
                    .to_string(),
                );
            }
            return;
        }
        let mut restored = false;
        for entry in &checked {
            if self.select.gone.contains(&entry.path) && entry.path.is_file() {
                restored |= self.select.gone.remove(&entry.path);
            }
        }
        match scan::reconcile(
            &self.library,
            checked,
            self.scene.is_select() && self.mp.is_none(),
        ) {
            Reconciliation::Rebuild {
                mut checked,
                seen,
                added,
                changed,
                gone,
            } => {
                let selected = self
                    .select
                    .selected()
                    .and_then(|i| self.library.get(i))
                    .map(|e| e.path.clone());
                let player_path = self.active_player_path();
                let old = std::mem::take(&mut self.library);
                checked.extend(
                    old.into_iter()
                        .enumerate()
                        .filter(|(i, e)| !seen[*i] && e.path.is_file())
                        .map(|(_, e)| e),
                );
                self.use_library_with_player(checked, selected, player_path);
                self.report_refresh(refreshing, added, changed, gone);
            }
            Reconciliation::KeepSlots {
                fresh,
                rewrites,
                mut discarded,
                gone,
            } => {
                for path in &gone {
                    if self.select.gone.insert(path.clone()) {
                        self.library_indices.invalidate_installed();
                    }
                }
                let mut changed = Vec::with_capacity(rewrites.len());
                let mut set_changed = false;
                for (i, entry) in rewrites {
                    changed.push((i, entry.path.clone(), entry.modified, entry.size));
                    if self.library[i].set_id() != entry.set_id() {
                        set_changed = true;
                    }
                    let prev = std::mem::replace(&mut self.library[i], entry);
                    discarded.push(prev);
                }
                if !discarded.is_empty() {
                    services::workers::run(move || drop(discarded));
                }
                if set_changed || restored {
                    self.invalidate_library_indices();
                }
                let (added, edited) = (fresh.len(), changed.len());
                self.maps_rewritten(changed);
                if !fresh.is_empty() {
                    self.append_maps(fresh);
                } else if edited > 0 || restored || !gone.is_empty() {
                    self.select.refilter(&self.library);
                }
                self.find_lobby_map();
                self.report_refresh(refreshing, added, edited, gone.len());
            }
        }
    }

    /// Uses `dir` as taiko.rs's own custom maps folder from now on (scanned at the next look).
    pub(crate) fn set_custom_dir(&mut self, dir: PathBuf) {
        library::add_own_root(&dir);
        self.custom_dir = dir;
    }

    /// What a library scan reads: the Songs folders, plus taiko.rs's own custom maps folder.
    pub(crate) fn scan_roots(&self) -> Vec<PathBuf> {
        library::with_custom(
            self.song_dirs.clone(),
            &self.custom_dir,
            self.tja_dir.as_deref(),
        )
    }

    /// The window is in front again: sets may have been put into a songs folder meanwhile.
    pub(crate) fn focus_back(&mut self, now: Instant) {
        if !self.scene.is_select() || self.scan.recently_refreshed(now) {
            return;
        }
        self.refresh_library(false);
    }

    /// Back from the editor: its maps are read again at once (what was saved a moment ago
    /// included), then the songs folders in the background, which bring in new maps.
    pub(crate) fn left_editor_folder(&mut self, dir: &Path) {
        let (mut changed, mut gone) = (Vec::new(), Vec::new());
        for e in self.library.iter().filter(|e| e.path.parent() == Some(dir)) {
            if !e.path.is_file() {
                gone.push(e.path.clone());
            } else if library::file_stats(&e.path) != (e.size, e.modified) {
                changed.push(e.path.clone());
            }
        }
        if !changed.is_empty() || !gone.is_empty() {
            self.folder_changed(folder_watch::Changes { changed, gone });
        }
        self.folder_watch = None;
        self.refresh_library(false);
    }

    /// Library maps rewritten in place (index, path, modified, size): their star ratings and
    /// map info are worked out again.
    pub(crate) fn maps_rewritten(&mut self, changed: Vec<(usize, PathBuf, u64, u64)>) {
        if changed.is_empty() {
            return;
        }
        // Ratings and preview state are kept by library index: old ones would stay with the new map.
        self.stars.clear();
        self.preview.forget();
        if let Some(info) = &self.mapinfo {
            info.extend(changed);
            self.mapinfo_sorted = false;
        }
    }

    /// What a look again found, said when it matters: new maps always, the rest when asked.
    fn report_refresh(
        &mut self,
        refreshing: Option<bool>,
        added: usize,
        changed: usize,
        gone: usize,
    ) {
        let Some(asked) = refreshing else {
            return;
        };
        if added + changed + gone == 0 {
            if asked {
                self.toast(
                    tr!(
                        "the song list is up to date",
                        "曲リストは最新です",
                        "список песен актуален"
                    )
                    .to_string(),
                );
            }
            return;
        }
        if !asked && added == 0 {
            return;
        }
        let mut parts = Vec::new();
        if added > 0 {
            parts.push(tr!("{added} new", "新規 {added}", "новых: {added}"; [] [added]));
        }
        if changed > 0 {
            parts.push(
                tr!("{changed} changed", "変更 {changed}", "изменённых: {changed}"; [] [changed]),
            );
        }
        if gone > 0 {
            parts.push(tr!("{gone} gone", "削除 {gone}", "удалённых: {gone}"; [] [gone]));
        }
        let parts = parts.join(", ");
        self.toast(
            tr!("song list: {parts}", "曲リスト: {parts}", "список песен: {parts}"; [] [parts]),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KeyCode, SongSelect};

    fn osu(title: &str, od: u32) -> String {
        format!(
            "osu file format v14\n\n[General]\nMode: 1\n\n[Metadata]\nTitle:{title}\nVersion:Oni\n\n[Difficulty]\nOverallDifficulty:{od}\n"
        )
    }

    /// Song select over an empty list, its songs folder a fresh one of its own.
    fn menus(name: &str) -> (State, PathBuf) {
        let songs = std::env::temp_dir()
            .join(format!("taiko-rs-refresh-{name}-{}", std::process::id()))
            .join("Songs");
        let _ = std::fs::remove_dir_all(&songs);
        std::fs::create_dir_all(&songs).unwrap();
        let mut s = crate::layout_tests::state();
        s.play_when_scanned = false;
        // The test state's own list first, then none.
        settle(&mut s);
        s.use_library(Vec::new(), None);
        s.scene = SongSelect::scene();
        s.song_dirs = vec![songs.clone()];
        (s, songs)
    }

    fn put(songs: &Path, set: &str, od: u32) -> PathBuf {
        std::fs::create_dir_all(songs.join(set)).unwrap();
        let path = songs.join(set).join("oni.osu");
        std::fs::write(&path, osu(set, od)).unwrap();
        path
    }

    fn settle(s: &mut State) {
        let until = Instant::now() + Duration::from_secs(20);
        while s.scan.is_running() && Instant::now() < until {
            s.poll_scan();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!s.scan.is_running(), "the scan ends");
    }

    fn titles(s: &State) -> Vec<String> {
        s.library.iter().map(|e| e.meta.title.clone()).collect()
    }

    fn toast(s: &State) -> String {
        s.toast.as_ref().map(|t| t.text.clone()).unwrap_or_default()
    }

    #[test]
    fn asking_during_a_background_refresh_reports_the_running_scans_result() {
        let (mut s, songs) = menus("ask-during-refresh");
        put(&songs, "1 A", 5);
        s.refresh_library(false);
        settle(&mut s);
        s.refresh_library(false);
        let progress = s.scan.progress().unwrap().clone();
        s.refresh_library(true);
        assert!(std::sync::Arc::ptr_eq(
            &progress,
            s.scan.progress().unwrap()
        ));
        settle(&mut s);
        assert_eq!(toast(&s), "the song list is up to date");
    }

    #[test]
    fn sets_put_into_the_songs_folder_join_when_the_window_comes_back() {
        let (mut s, songs) = menus("focus");
        put(&songs, "1 A", 5);
        let now = Instant::now();
        s.focus_back(now);
        settle(&mut s);
        assert_eq!(titles(&s), ["1 A"]);
        assert_eq!(toast(&s), "song list: 1 new");
        // Put in by hand while the game was behind another window.
        put(&songs, "2 B", 5);
        s.focus_back(now + Duration::from_secs(1));
        assert!(!s.scan.is_running(), "not looked at again straight away");
        s.focus_back(now + FOCUS_EVERY * 2);
        settle(&mut s);
        assert_eq!(titles(&s), ["1 A", "2 B"], "the new one joins the end");
        // Only song select looks: a song being played isn't disturbed.
        put(&songs, "3 C", 5);
        s.scene = crate::screens::settings::SettingsScreen::scene();
        s.focus_back(now + FOCUS_EVERY * 4);
        assert!(!s.scan.is_running());
    }

    #[test]
    fn a_map_saved_in_the_editor_shows_its_new_settings_on_leaving_it() {
        let (mut s, songs) = menus("editor");
        let map = put(&songs, "1 A", 5);
        s.refresh_library(false);
        settle(&mut s);
        assert_eq!(s.library[0].meta.od, 5.0);
        // Saved a moment before leaving: no wait for the folder watch.
        std::fs::write(&map, osu("1 A", 10)).unwrap();
        s.left_editor_folder(map.parent().unwrap());
        assert_eq!(s.library[0].meta.od, 10.0, "read again at once");
        settle(&mut s);
        assert_eq!(s.library.len(), 1);
        assert_eq!(s.library[0].meta.od, 10.0);
    }

    #[test]
    fn asking_says_what_changed_and_a_folder_that_cant_be_read_keeps_the_list() {
        let (mut s, songs) = menus("asked");
        put(&songs, "1 A", 5);
        put(&songs, "2 B", 5);
        s.refresh_library(true);
        assert_eq!(toast(&s), "looking for new and changed maps...");
        settle(&mut s);
        assert_eq!(toast(&s), "song list: 2 new");
        s.refresh_library(true);
        settle(&mut s);
        assert_eq!(toast(&s), "the song list is up to date");
        std::fs::remove_dir_all(songs.join("2 B")).unwrap();
        s.refresh_library(true);
        settle(&mut s);
        assert_eq!(toast(&s), "song list: 1 gone");
        assert_eq!(titles(&s), ["1 A"]);
        // The folder unplugged: the list stays as it was.
        let away = songs.with_file_name("Songs away");
        std::fs::rename(&songs, &away).unwrap();
        s.refresh_library(true);
        settle(&mut s);
        assert_eq!(titles(&s), ["1 A"]);
        assert_eq!(toast(&s), "the songs folder can't be read just now");
        std::fs::rename(&away, &songs).unwrap();
    }

    #[test]
    fn looking_for_new_maps_has_no_key_until_the_player_gives_it_one() {
        use crate::keys::{Chord, Hotkey};
        let (mut s, songs) = menus("hotkey");
        put(&songs, "1 A", 5);
        assert_eq!(s.cfg.hotkeys.get(Hotkey::RefreshSongs), None);
        // Neither F5 (a preset key) nor Ctrl+R (restart) looks.
        s.key(KeyCode::F5, false, None, Instant::now(), None);
        s.modifiers_ctrl = true;
        s.key(KeyCode::KeyR, false, None, Instant::now(), None);
        s.modifiers_ctrl = false;
        assert!(!s.scan.is_running());
        assert!(!s.cfg.hotkeys.config_lines().contains("refresh_songs"));
        s.cfg
            .hotkeys
            .set(Hotkey::RefreshSongs, Some(Chord::plain(KeyCode::F4)));
        s.key(KeyCode::F4, false, None, Instant::now(), None);
        assert!(s.scan.is_running(), "the key the player gave it looks");
        settle(&mut s);
        assert_eq!(titles(&s), ["1 A"]);
        assert!(
            s.cfg
                .hotkeys
                .config_lines()
                .contains("hotkey.refresh_songs = F4")
        );
    }

    /// The hotkeys' list in settings: each group's heading over the first hotkey of its place,
    /// however many hotkeys come before it.
    #[test]
    fn the_hotkey_headings_in_settings_stay_over_their_groups() {
        use crate::keys::{Hotkey, Place};
        use crate::settings::{Item, group_heading};
        let first = |place: &[Place]| {
            Hotkey::ALL
                .iter()
                .position(|h| h.places() == place)
                .unwrap()
        };
        crate::lang::with(crate::lang::Lang::En, || {
            assert_eq!(group_heading(Item::Hotkey(0)), Some("In a song"));
            assert_eq!(
                group_heading(Item::Hotkey(first(&[Place::Select]))),
                Some("Song select")
            );
            assert_eq!(
                group_heading(Item::Hotkey(first(&[Place::Results]))),
                Some("Results")
            );
            let anywhere = Hotkey::ALL
                .iter()
                .position(|h| h.places().len() == 5)
                .unwrap();
            assert_eq!(group_heading(Item::Hotkey(anywhere)), Some("Anywhere"));
        });
        assert!(
            Hotkey::ALL[first(&[Place::Select])..first(&[Place::Results])]
                .contains(&Hotkey::RefreshSongs)
        );
    }

    #[test]
    fn preview_is_forgotten_on_use_library_and_in_place_rewrites() {
        let (mut s, songs) = menus("preview-forget");
        let map = put(&songs, "1 A", 5);
        s.refresh_library(false);
        settle(&mut s);

        let now = Instant::now();
        s.preview.update(
            now,
            &s.library,
            Some(0),
            None,
            true,
            true,
            0.0,
            (1.0, false),
        );
        assert_eq!(s.preview.requested(), Some(0));

        // In-place rewrite (e.g. saved in the editor): preview must forget the stale map.
        std::fs::write(&map, osu("1 A edited", 9)).unwrap();
        s.left_editor_folder(map.parent().unwrap());
        assert_eq!(
            s.preview.requested(),
            None,
            "maps_rewritten must forget cached preview"
        );
        settle(&mut s);

        // Reload preview at index 0, then replace library via use_library: preview must forget it.
        s.preview.update(
            now + Duration::from_secs(1),
            &s.library,
            Some(0),
            None,
            true,
            true,
            0.0,
            (1.0, false),
        );
        assert_eq!(s.preview.requested(), Some(0));
        let fresh = vec![crate::layout_tests::entry(1, 0, false)];
        s.use_library(fresh, None);
        assert_eq!(
            s.preview.requested(),
            None,
            "use_library must forget cached preview"
        );
    }
}
