//! Download tab: search the osu! mirrors for taiko sets, or the taiko.rs website for its custom
//! ones, and download them into the Songs folder.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use crate::download::{
    self, Category, Diff, Job, OsuGenre, OsuLanguage, SearchFilter, SetInfo, SortKey,
};
use crate::hit::{Canvas, Hit};
use crate::library::Entry;
use crate::render::{accent, approach, rgba};

/// Search this long after the last keystroke.
const TYPE_DELAY: Duration = Duration::from_millis(450);
/// Fetch the selected set's preview once the selection rests this long.
const PREVIEW_DELAY: Duration = Duration::from_millis(250);
/// A result card's height, with the gap under it.
const ROW: f32 = 50.0;
/// Where the result list starts, under the search box and the filter row.
const LIST_TOP: f32 = 110.0;
/// Where it ends at the most (the hints go under it).
const LIST_BOTTOM: f32 = 436.0;
/// Covers fetched at once.
const COVER_FETCHES: usize = 4;
/// Downloads the panel under the list shows at once.
const PANEL_ROWS: usize = 3;
/// How long a newly downloaded card holds its green "installed" state before sliding away.
const EXIT_HOLD_MS: f32 = 420.0;
/// How long the card slides right and fades out.
const EXIT_SLIDE_MS: f32 = 260.0;
const EXIT_SLIDE_END_MS: f32 = EXIT_HOLD_MS + EXIT_SLIDE_MS;
/// How long the vacated slot smoothly collapses after the card has faded out.
const EXIT_COLLAPSE_MS: f32 = 220.0;
/// Cooldown after scrolling or clicking before vacated slots collapse, so rapid downloads never
/// shift cards under the pointer.
const COLLAPSE_SETTLE_MS: f32 = 550.0;

/// Exit animation state for a map that finished downloading while `hide_installed` is on.
#[derive(Clone, Copy, Debug, Default)]
struct ExitAnim {
    /// Elapsed ms through the hold and slide-out phases (`0..=EXIT_SLIDE_END_MS`).
    slide_ms: f32,
    /// Elapsed ms through the vertical collapse phase (`0..=EXIT_COLLAPSE_MS`).
    collapse_ms: f32,
}

impl ExitAnim {
    fn height_frac(self) -> f32 {
        if self.collapse_ms <= 0.0 {
            return 1.0;
        }
        let t = (self.collapse_ms / EXIT_COLLAPSE_MS).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    }

    fn slide_progress(self) -> f32 {
        ((self.slide_ms - EXIT_HOLD_MS) / EXIT_SLIDE_MS).clamp(0.0, 1.0)
    }

    fn alpha(self) -> f32 {
        if self.slide_ms <= EXIT_HOLD_MS {
            1.0
        } else {
            let t = self.slide_progress();
            (1.0 - t * t).clamp(0.0, 1.0)
        }
    }

    fn slide_offset(self, col: f32) -> f32 {
        let t = self.slide_progress();
        let ease = 1.0 - (1.0 - t).powi(3);
        ease * (col * 0.16).clamp(48.0, 80.0)
    }

    fn flash(self) -> f32 {
        let u = (self.slide_ms / EXIT_HOLD_MS).clamp(0.0, 1.0);
        let rise = (u / 0.18).min(1.0);
        rise * (1.0 - 0.3 * u)
    }

    fn is_sliding(self) -> bool {
        self.slide_ms >= EXIT_HOLD_MS
    }

    fn is_collapsing(self) -> bool {
        self.slide_ms >= EXIT_SLIDE_END_MS
    }

    fn is_done(self) -> bool {
        self.collapse_ms >= EXIT_COLLAPSE_MS
    }
}

fn set_key(set: &SetInfo) -> (u32, bool) {
    (set.id, set.custom.is_some())
}

/// The filter row's drop-down lists.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Menu {
    Status,
    Sort,
    Genre,
    Language,
}

/// A result's cover in `download::covers_dir`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cover {
    Fetching,
    Ready,
    Missing,
}

/// (custom set, set id, beatmap id) of a previewed difficulty: a custom set's numbers are the
/// website's, and its difficulties are numbered by their place in it.
type DiffKey = (bool, u32, u32);

/// A fetched preview: its difficulties (one from osu!, the whole set from the website), with
/// the star rating worked out here for those the website doesn't rate.
type Fetched = Result<Vec<(DiffKey, Entry, Option<f32>)>, String>;

/// Where the tab looks for maps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// osu!'s maps, from the mirrors.
    Osu,
    /// The taiko.rs website's custom maps.
    Ours,
}

impl Source {
    pub const ALL: [Source; 2] = [Source::Osu, Source::Ours];

    pub fn name(self) -> &'static str {
        match self {
            Source::Osu => "osu!",
            Source::Ours => "taiko.rs",
        }
    }
}

type SearchPage = Result<(Vec<SetInfo>, bool), String>;

pub struct Browse {
    pub query: String,
    pub category: Category,
    /// The category the other source had, for switching back to it.
    other_category: Category,
    pub sort: SortKey,
    pub desc: bool,
    pub genre: OsuGenre,
    pub language: OsuLanguage,
    pub results: Vec<SetInfo>,
    pub cursor: usize,
    scroll: f32,
    pub status: String,
    /// The search on its way and the page (from 0) it fetches: 0 replaces the results, later
    /// pages add to them.
    search: Option<(usize, Receiver<SearchPage>)>,
    /// The last page shown, and whether the mirrors may have more.
    page: usize,
    more: bool,
    edited: Option<Instant>,
    /// The set a `taiko-rs://` map link opened, while the list shows just it.
    opened: Option<SetInfo>,
    /// The query the shown results are for (None: nothing searched yet).
    searched: Option<String>,
    /// Previewable difficulties fetched so far (entries for the song select preview) and their keys.
    pub remote: Vec<Entry>,
    remote_keys: Vec<DiffKey>,
    /// The remote entry being previewed.
    pub shown: Option<usize>,
    /// Chosen difficulty per set (default: the hardest).
    diff_choice: HashMap<(bool, u32), usize>,
    wanted: Option<(DiffKey, Instant)>,
    fetching: Option<(DiffKey, Receiver<Fetched>)>,
    failed: HashSet<DiffKey>,
    /// Star ratings of custom difficulties, worked out from their previews (the website has none).
    rated: HashMap<DiffKey, f32>,
    /// The drop-down list that is open.
    pub menu: Option<Menu>,
    /// Where the list scrolls to: kept on the selection unless the wheel moved it (`follow`).
    scroll_target: f32,
    follow: bool,
    /// The list was scrolled near its end last frame (more results get fetched then).
    near_end: bool,
    /// Covers by `download::cover_name`, and the fetches coming back.
    covers: HashMap<String, Cover>,
    cover_tx: Sender<(String, bool)>,
    cover_rx: Receiver<(String, bool)>,
    /// Downloads that failed (the set and why), for the panel's Retry.
    pub failed_jobs: Vec<(SetInfo, String)>,
    /// The osu! sets loved on the taiko.rs server (None: it hasn't said yet).
    loved_here: Option<HashSet<u32>>,
    /// The loved list as it loads: the sets so far, and how many are done of how many.
    loved_progress: Option<Receiver<(Vec<SetInfo>, usize, usize)>>,
    /// How many loved sets are done of how many, while they load.
    loved_count: Option<(usize, usize)>,
    /// The osu! sets with a map marked EPIC on the taiko.rs server, and the custom sets marked.
    epic_sets: HashSet<u32>,
    epic_custom: HashSet<u32>,
    /// Leave out the sets already installed (`Config::download_hide_installed`).
    pub hide_installed: bool,
    /// The results looked at for that so far, by (set id, custom): sets already installed when
    /// first seen are removed immediately; sets installed later animate out if visible.
    checked: HashSet<(u32, bool)>,
    /// Visible results currently animating out after finishing a download.
    exiting: HashMap<(u32, bool), ExitAnim>,
    /// Remaining ms to wait before collapsing faded-out slots after recent scrolling or clicks.
    collapse_hold_ms: f32,
}

impl Default for Browse {
    fn default() -> Browse {
        let (cover_tx, cover_rx) = mpsc::channel();
        Browse {
            query: String::new(),
            category: Category::HasLeaderboard,
            other_category: Category::CustomApproved,
            sort: SortKey::Relevance,
            desc: true,
            genre: OsuGenre::Any,
            language: OsuLanguage::Any,
            results: Vec::new(),
            cursor: 0,
            scroll: 0.0,
            status: String::new(),
            search: None,
            page: 0,
            more: false,
            edited: None,
            opened: None,
            searched: None,
            remote: Vec::new(),
            remote_keys: Vec::new(),
            shown: None,
            diff_choice: HashMap::new(),
            wanted: None,
            fetching: None,
            failed: HashSet::new(),
            rated: HashMap::new(),
            menu: None,
            scroll_target: 0.0,
            follow: true,
            near_end: false,
            covers: HashMap::new(),
            cover_tx,
            cover_rx,
            failed_jobs: Vec::new(),
            loved_here: None,
            loved_progress: None,
            loved_count: None,
            epic_sets: HashSet::new(),
            epic_custom: HashSet::new(),
            hide_installed: false,
            checked: HashSet::new(),
            exiting: HashMap::new(),
            collapse_hold_ms: 0.0,
        }
    }
}

/// What a result card shows on its right.
pub enum RowState {
    Installed,
    Downloading(Option<f32>),
    Available,
}

impl Browse {
    /// Whether a search, a previewed difficulty, a cover or the loved list is on its way.
    #[cfg(test)]
    pub fn is_busy(&self) -> bool {
        self.search.is_some()
            || self.fetching.is_some()
            || self.loved_progress.is_some()
            || self.covers.values().any(|c| matches!(c, Cover::Fetching))
    }

    /// Starts a search for the current query, category and order now.
    pub fn search_now(&mut self) {
        let query = self.query.trim().to_string();
        self.searched = Some(query.clone());
        self.edited = None;
        self.status = if query.is_empty() {
            let what = self.category.name().to_lowercase();
            match (self.source(), self.category) {
                (_, Category::LovedHere) => {
                    "loading loved maps (slower the first time)...".to_string()
                }
                (_, Category::Epic) => "loading EPIC maps...".to_string(),
                (Source::Osu, _) => format!("loading {what} taiko maps..."),
                (Source::Ours, _) => format!("loading {what} maps from taiko.rs..."),
            }
        } else {
            format!("searching \"{query}\"...")
        };
        self.more = false;
        self.fetch(query, 0);
    }

    fn fetch(&mut self, query: String, page: usize) {
        let (tx, rx) = mpsc::channel();
        let (category, sort, desc) = (self.category, self.sort, self.desc);
        let filter = SearchFilter {
            genre: self.genre,
            language: self.language,
        };
        let loved: Option<Vec<u32>> = self
            .loved_here
            .as_ref()
            .map(|l| l.iter().copied().collect());
        let epic: Vec<u32> = self.epic_sets.iter().copied().collect();
        let epic_custom = self.epic_custom.clone();
        let (progress_tx, progress_rx) = mpsc::channel();
        self.loved_progress = (category == Category::LovedHere).then_some(progress_rx);
        self.loved_count = None;
        std::thread::spawn(move || {
            // The website and the loved list come all at once.
            let found = match (category, loved) {
                // The osu! sets from the mirrors as the loved ones come, then the custom sets.
                (Category::Epic, _) => {
                    epic_sets(&epic, &epic_custom, &query, sort, desc).map(|sets| (sets, false))
                }
                (Category::LovedHere, None) => {
                    Err("the taiko.rs server hasn't said which maps are loved there yet".into())
                }
                (Category::LovedHere, Some(ids)) => {
                    let progress = std::sync::Mutex::new(progress_tx);
                    download::loved_here(&ids, &query, sort, desc, &|sets, done, of| {
                        let _ = progress.lock().unwrap().send((sets, done, of));
                    })
                    .map(|sets| (sets, false))
                }
                (c, _) if c.is_custom() => {
                    crate::custom::search(&query, c == Category::CustomApproved, sort, desc)
                        .map(|sets| (sets, false))
                }
                _ => download::search(&query, category, sort, desc, filter, page),
            };
            let _ = tx.send(found);
        });
        self.search = Some((page, rx));
    }

    /// Fetches the next page of results, if there is one and nothing is on its way.
    pub fn load_more(&mut self) {
        if self.more
            && self.search.is_none()
            && self.edited.is_none()
            && let Some(query) = self.searched.clone()
        {
            self.fetch(query, self.page + 1);
        }
    }

    /// Fetches the next page of results once the selection gets near the end of the list.
    fn load_more_near_end(&mut self) {
        if self.more
            && self.search.is_none()
            && self.edited.is_none()
            && (self.cursor + 10 >= self.results.len() || self.near_end)
            && let Some(query) = self.searched.clone()
        {
            self.fetch(query, self.page + 1);
        }
    }

    pub fn source(&self) -> Source {
        if self.category.is_ours() {
            Source::Ours
        } else {
            Source::Osu
        }
    }

    /// The categories of the current source.
    pub fn categories(&self) -> &'static [Category] {
        match self.source() {
            Source::Osu => &Category::ALL,
            Source::Ours => &Category::OURS,
        }
    }

    /// The orders the current category can list in (the loved sets are osu!'s, with all of
    /// osu!'s details).
    pub fn sorts(&self) -> &'static [SortKey] {
        if self.category.is_custom() {
            &SortKey::OURS
        } else {
            &SortKey::ALL
        }
    }

    /// Takes the sets the taiko.rs server says are loved there, and shows them if the loved
    /// list is open (it may have been waiting for them).
    pub fn set_loved_here(&mut self, sets: impl IntoIterator<Item = u32>) {
        let sets: HashSet<u32> = sets.into_iter().collect();
        if self.loved_here.as_ref() == Some(&sets) {
            return;
        }
        self.loved_here = Some(sets);
        if self.category == Category::LovedHere && self.searched.is_some() {
            self.search_now();
        }
    }

    /// Takes the maps the taiko.rs server marks EPIC: a set with any of them shows the mark.
    pub fn set_epic(&mut self, epic: &crate::ui::ServerEpic) {
        let sets: HashSet<u32> = epic.sets.keys().copied().collect();
        if sets == self.epic_sets && epic.custom == self.epic_custom {
            return;
        }
        self.epic_sets = sets;
        self.epic_custom = epic.custom.clone();
        if self.category == Category::Epic && self.searched.is_some() {
            self.search_now();
        }
    }

    /// Whether `set` (or a difficulty of it) is marked EPIC on the taiko.rs server.
    pub fn is_epic(&self, set: &SetInfo) -> bool {
        match set.custom {
            Some(_) => self.epic_custom.contains(&set.id),
            None => self.epic_sets.contains(&set.id),
        }
    }

    /// Whether `set` is an osu! set loved on the taiko.rs server.
    /// A set's status pill at (`x`, `y`), or the EPIC one in its place when an admin marked a map
    /// of it EPIC: EPIC is a status of its own, as on the website and in the map feed. Returns its
    /// width.
    pub(crate) fn status_pill(&self, c: &mut Canvas, set: &SetInfo, x: f32, y: f32) -> f32 {
        if self.is_epic(set) {
            return epic_pill(c, x, y);
        }
        let (label, color) = status_look(set, self.is_loved_here(set));
        pill(c, x, y, label, color)
    }

    fn is_loved_here(&self, set: &SetInfo) -> bool {
        set.custom.is_none()
            && self
                .loved_here
                .as_ref()
                .is_some_and(|l| l.contains(&set.id))
    }

    /// Shows `sets` instead, with the same set selected if it's still there.
    fn replace_keeping_selection(&mut self, sets: Vec<SetInfo>) {
        let selected = self
            .results
            .get(self.cursor)
            .map(|s| (s.id, s.custom.is_some()));
        self.results = sets;
        self.exiting
            .retain(|k, _| self.results.iter().any(|s| set_key(s) == *k));
        self.cursor = selected
            .and_then(|key| {
                self.results
                    .iter()
                    .position(|s| (s.id, s.custom.is_some()) == key)
            })
            .unwrap_or(0);
    }

    /// Drops the results of another list, so they don't stand in for this one while it loads
    /// (or if it fails).
    fn forget_results(&mut self) {
        self.checked.clear();
        self.exiting.clear();
        self.collapse_hold_ms = 0.0;
        self.results.clear();
        self.cursor = 0;
        (self.page, self.more) = (0, false);
        (self.scroll_target, self.follow) = (0.0, true);
    }

    /// Keeps the order to one the current category has.
    fn fit_sort(&mut self) {
        if !self.sorts().contains(&self.sort) {
            self.sort = SortKey::Relevance;
            self.desc = true;
        }
    }

    /// Switches to the osu! mirrors or the taiko.rs website, in the category it had last.
    pub fn set_source(&mut self, source: Source) {
        self.opened = None;
        if source == self.source() {
            return;
        }
        std::mem::swap(&mut self.category, &mut self.other_category);
        self.fit_sort();
        self.forget_results();
        self.search_now();
    }

    /// Opens drop-down `m`, or closes it if it's open.
    pub fn toggle_menu(&mut self, m: Menu) {
        self.menu = if self.menu == Some(m) { None } else { Some(m) };
    }

    /// Flips the order's direction.
    /// Shows or leaves out the sets already installed; shown again, they come back with a new
    /// search.
    pub fn set_hide_installed(&mut self, hide: bool) {
        if hide == self.hide_installed {
            return;
        }
        self.hide_installed = hide;
        self.checked.clear();
        self.exiting.clear();
        self.collapse_hold_ms = 0.0;
        if !hide {
            self.search_now();
        }
    }

    /// Postpones vertical slot collapse briefly while the player is actively scrolling or clicking.
    pub fn note_interaction(&mut self) {
        if self.hide_installed {
            self.collapse_hold_ms = COLLAPSE_SETTLE_MS;
        }
    }

    /// Removes every installed set from the results immediately (used by layouts that don't run
    /// the desktop card exit animation, such as phone download).
    pub fn drop_installed_now(&mut self, installed: &dyn Fn(&SetInfo) -> bool) {
        if !self.hide_installed {
            return;
        }
        self.exiting.clear();
        let mut i = 0;
        while i < self.results.len() {
            let key = set_key(&self.results[i]);
            self.checked.insert(key);
            if !installed(&self.results[i]) {
                i += 1;
                continue;
            }
            self.results.remove(i);
            if self.cursor > i {
                self.cursor -= 1;
            }
        }
        self.cursor = self.cursor.min(self.results.len().saturating_sub(1));
    }

    /// Synchronizes `results` with `installed` when `hide_installed` is on:
    /// - sets already installed when first seen are removed immediately;
    /// - sets newly installed off-screen are removed immediately, anchoring `scroll` when above
    ///   the viewport so visible cards never jump;
    /// - sets newly installed on-screen play a hold -> slide-out -> collapse animation, deferring
    ///   collapse briefly while the player is actively scrolling or clicking.
    fn sync_installed(
        &mut self,
        installed: &dyn Fn(&SetInfo) -> bool,
        top: f32,
        bottom: f32,
        dt_ms: f32,
    ) {
        if !self.hide_installed {
            self.exiting.clear();
            self.collapse_hold_ms = 0.0;
            return;
        }
        let dt = dt_ms.max(0.0);
        self.collapse_hold_ms = (self.collapse_hold_ms - dt).max(0.0);
        let view = (bottom - top).max(0.0);
        let mut cursor_y = 0.0_f32;
        let mut anchor_delta = 0.0_f32;
        let mut remove = Vec::new();

        for (i, set) in self.results.iter().enumerate() {
            let key = set_key(set);
            let old_h = self
                .exiting
                .get(&key)
                .map_or(ROW, |a| ROW * a.height_frac());
            let row_top = cursor_y - self.scroll;
            let row_bottom = row_top + old_h;
            let above_view = row_bottom <= 0.0;
            let below_view = row_top >= view;
            cursor_y += old_h;

            let is_installed = installed(set);
            let first_seen = self.checked.insert(key);
            if !is_installed {
                self.exiting.remove(&key);
                continue;
            }
            if first_seen || above_view || below_view {
                self.exiting.remove(&key);
                remove.push(i);
                if above_view {
                    anchor_delta += old_h;
                }
                continue;
            }
            if let Some(anim) = self.exiting.get_mut(&key) {
                if anim.slide_ms < EXIT_SLIDE_END_MS {
                    anim.slide_ms = (anim.slide_ms + dt).min(EXIT_SLIDE_END_MS);
                } else if self.collapse_hold_ms <= 0.0 {
                    anim.collapse_ms = (anim.collapse_ms + dt).min(EXIT_COLLAPSE_MS);
                }
                if anim.is_done() {
                    self.exiting.remove(&key);
                    remove.push(i);
                }
            } else {
                self.exiting.insert(key, ExitAnim::default());
            }
        }

        if !remove.is_empty() {
            let removed_before = remove.iter().filter(|&&idx| idx < self.cursor).count();
            for &idx in remove.iter().rev() {
                self.results.remove(idx);
            }
            self.cursor = self
                .cursor
                .saturating_sub(removed_before)
                .min(self.results.len().saturating_sub(1));
        }
        if anchor_delta > 0.0 {
            self.scroll = (self.scroll - anchor_delta).max(0.0);
            self.scroll_target = (self.scroll_target - anchor_delta).max(0.0);
        }
    }

    fn row_height(&self, set: &SetInfo) -> f32 {
        self.exiting
            .get(&set_key(set))
            .map_or(ROW, |a| ROW * a.height_frac())
    }

    fn row_offset(&self, index: usize) -> f32 {
        self.results
            .iter()
            .take(index)
            .map(|s| self.row_height(s))
            .sum()
    }

    fn content_height(&self) -> f32 {
        let rows: f32 = self.results.iter().map(|s| self.row_height(s)).sum();
        rows + if self.results.is_empty() { 0.0 } else { ROW }
    }

    pub fn flip_sort(&mut self) {
        self.opened = None;
        self.desc = !self.desc;
        self.search_now();
    }

    pub fn set_category(&mut self, c: Category) {
        self.opened = None;
        self.menu = None;
        if c != self.category {
            self.category = c;
            self.fit_sort();
            self.forget_results();
            self.search_now();
        }
    }

    /// Picks an order; picking the current one again flips its direction.
    pub fn set_sort(&mut self, s: SortKey) {
        self.opened = None;
        self.menu = None;
        if s == self.sort {
            self.desc = !self.desc;
        } else {
            self.sort = s;
            self.desc = s.default_desc();
        }
        self.search_now();
    }

    pub fn set_genre(&mut self, genre: OsuGenre) {
        self.opened = None;
        self.menu = None;
        if genre != self.genre {
            self.genre = genre;
            self.forget_results();
            self.search_now();
        }
    }

    pub fn set_language(&mut self, language: OsuLanguage) {
        self.opened = None;
        self.menu = None;
        if language != self.language {
            self.language = language;
            self.forget_results();
            self.search_now();
        }
    }

    pub fn step_category(&mut self, dir: i32) {
        let all = self.categories();
        let i = all.iter().position(|&c| c == self.category).unwrap_or(0) as i32;
        self.set_category(all[(i + dir).rem_euclid(all.len() as i32) as usize]);
    }

    pub fn step_sort(&mut self, dir: i32) {
        self.opened = None;
        let all = self.sorts();
        let i = all.iter().position(|&s| s == self.sort).unwrap_or(0) as i32;
        let next = all[(i + dir).rem_euclid(all.len() as i32) as usize];
        self.sort = next;
        self.desc = next.default_desc();
        self.search_now();
    }

    /// Searches on first open.
    pub fn opened(&mut self) {
        if self.opened.is_none() && self.searched.is_none() {
            self.search_now();
        }
    }

    /// Shows just `set` (a `taiko-rs://` map link's set): its source and nothing else, until
    /// the player edits the search (`type_text`, `set_category`, ... put it back to normal).
    pub fn show_opened(&mut self, set: SetInfo) {
        let source = if set.custom.is_some() {
            Source::Ours
        } else {
            Source::Osu
        };
        if source != self.source() {
            std::mem::swap(&mut self.category, &mut self.other_category);
            self.fit_sort();
        }
        self.opened = Some(set.clone());
        self.search = None;
        self.searched = None;
        self.edited = None;
        self.loved_progress = None;
        self.loved_count = None;
        self.query.clear();
        self.status.clear();
        (self.page, self.more) = (0, false);
        (self.scroll_target, self.follow) = (0.0, true);
        self.results = vec![set];
        self.exiting.clear();
        self.collapse_hold_ms = 0.0;
        self.cursor = 0;
    }

    /// The selected set's chosen difficulty.
    pub fn selected_diff(&self) -> Option<&Diff> {
        let set = self.selected()?;
        set.diffs.get(self.chosen_diff(set))
    }

    fn chosen_diff(&self, set: &SetInfo) -> usize {
        self.diff_choice
            .get(&(set.custom.is_some(), set.id))
            .copied()
            .filter(|&index| index < set.diffs.len())
            .unwrap_or(set.diffs.len().saturating_sub(1))
    }

    /// Left/Right: preview another difficulty of the selected set.
    pub fn cycle_diff(&mut self, dir: i32) {
        let Some(set) = self.selected() else { return };
        let (key, n) = ((set.custom.is_some(), set.id), set.diffs.len());
        if n == 0 {
            return;
        }
        let cur = self.chosen_diff(set) as i32;
        self.diff_choice
            .insert(key, (cur + dir).rem_euclid(n as i32) as usize);
    }

    /// The selected difficulty's star rating: a custom one's once its preview came.
    pub fn selected_stars(&self) -> Option<f32> {
        let set = self.selected()?;
        let d = self.selected_diff()?;
        match set.custom {
            Some(_) => self.rated.get(&(true, set.id, d.id)).copied(),
            None => Some(d.stars),
        }
    }

    /// Fetches the preview for the selection once it rests (one fetch at a time).
    fn poll_preview(&mut self, now: Instant) {
        if let Some((key, rx)) = &self.fetching
            && let Ok(result) = rx.try_recv()
        {
            let key = *key;
            self.fetching = None;
            match result {
                Ok(entries) => {
                    for (k, entry, stars) in entries {
                        if let Some(stars) = stars {
                            self.rated.insert(k, stars);
                        }
                        if !self.remote_keys.contains(&k) {
                            self.remote.push(entry);
                            self.remote_keys.push(k);
                        }
                    }
                    // A difficulty the set turned out not to have isn't asked for again.
                    if !self.remote_keys.contains(&key) {
                        self.failed.insert(key);
                    }
                }
                Err(e) => {
                    self.failed.insert(key);
                    self.status = format!("no preview: {e}");
                }
            }
        }
        let want = self
            .selected()
            .zip(self.selected_diff())
            .map(|(s, d)| (s.custom.is_some(), s.id, d.id));
        if want != self.wanted.map(|w| w.0) {
            self.wanted = want.map(|k| (k, now));
        }
        let Some((key, since)) = self.wanted else {
            self.shown = None;
            return;
        };
        self.shown = self.remote_keys.iter().position(|&k| k == key);
        let due = now - since >= PREVIEW_DELAY;
        // A fetch for another selection is abandoned (its files stay cached for later).
        let busy = self.fetching.as_ref().is_some_and(|(k, _)| *k == key);
        if self.shown.is_none() && due && !busy && !self.failed.contains(&key) && key.2 != 0 {
            let (tx, rx) = mpsc::channel();
            let set = self.selected().cloned();
            std::thread::spawn(move || {
                let result = match set.filter(|s| s.custom.is_some()) {
                    Some(set) => {
                        crate::custom::fetch_preview(&set).map(|dir| custom_entries(&set, &dir))
                    }
                    None => download::fetch_preview(key.1, key.2).and_then(|osu| {
                        let entry = make_entry(&osu).ok_or("unreadable difficulty")?;
                        Ok(vec![(key, entry, None)])
                    }),
                };
                let _ = tx.send(result);
            });
            self.fetching = Some((key, rx));
        }
    }

    pub fn poll(&mut self, now: Instant) {
        self.poll_preview(now);
        if self.opened.is_none()
            && self.edited.is_some_and(|t| now - t >= TYPE_DELAY)
            && self.searched.as_deref() != Some(self.query.trim())
        {
            self.search_now();
        }
        // The loved list fills in as it loads: the selection stays where it is.
        if let Some(rx) = &self.loved_progress
            && self.search.is_some()
            && let Some((sets, done, of)) = rx.try_iter().last()
        {
            self.loved_count = Some((done, of));
            if !sets.is_empty() {
                // The count above the list says how far it got.
                self.status.clear();
            }
            self.replace_keeping_selection(sets);
        }
        let growing = self.loved_count.is_some();
        if let Some((page, rx)) = &self.search {
            let page = *page;
            if let Ok(result) = rx.try_recv() {
                self.search = None;
                self.loved_progress = None;
                self.loved_count = None;
                match result {
                    Ok((sets, more)) if page == 0 => {
                        self.status = if sets.is_empty() {
                            "no taiko maps found".into()
                        } else {
                            String::new()
                        };
                        self.checked.clear();
                        self.exiting.clear();
                        self.collapse_hold_ms = 0.0;
                        if growing {
                            self.replace_keeping_selection(sets);
                        } else {
                            (self.scroll_target, self.follow) = (0.0, true);
                            self.results = sets;
                            self.cursor = 0;
                        }
                        (self.page, self.more) = (0, more);
                    }
                    Ok((sets, more)) => {
                        // Sets that moved between pages meanwhile are listed once.
                        let known: HashSet<u32> = self.results.iter().map(|s| s.id).collect();
                        self.results
                            .extend(sets.into_iter().filter(|s| !known.contains(&s.id)));
                        (self.page, self.more) = (page, more);
                    }
                    Err(e) if page == 0 => self.status = format!("search failed: {e}"),
                    Err(e) => {
                        // No more paging until the next search.
                        self.status = format!("couldn't load more: {e}");
                        self.more = false;
                    }
                }
            }
        }
        self.load_more_near_end();
        while let Ok((name, ok)) = self.cover_rx.try_recv() {
            self.covers
                .insert(name, if ok { Cover::Ready } else { Cover::Missing });
        }
    }

    /// Asks for a result's cover, unless it's here, on its way or missing, or enough are.
    fn want_cover(&mut self, set: &SetInfo) {
        let name = download::cover_name(set);
        if self.covers.contains_key(&name) {
            return;
        }
        if download::covers_dir().join(&name).is_file() {
            self.covers.insert(name, Cover::Ready);
            return;
        }
        let fetching = self
            .covers
            .values()
            .filter(|c| **c == Cover::Fetching)
            .count();
        if fetching >= COVER_FETCHES {
            return;
        }
        self.covers.insert(name.clone(), Cover::Fetching);
        let (tx, set) = (self.cover_tx.clone(), set.clone());
        std::thread::spawn(move || {
            let _ = tx.send((name, download::fetch_cover(&set).is_ok()));
        });
    }

    /// The mouse wheel: scrolls the list without moving the selection.
    pub fn scroll_by(&mut self, notches: i32) {
        self.follow = false;
        self.scroll_target -= notches as f32 * ROW * 1.5;
        self.note_interaction();
    }

    pub fn set_query(&mut self, text: String) {
        if self.query != text {
            self.query = text;
            self.opened = None;
            self.edited = Some(Instant::now());
        }
    }

    pub fn type_text(&mut self, text: &str) {
        let before = self.query.len();
        self.query.extend(text.chars().filter(|c| !c.is_control()));
        if self.query.len() != before {
            self.opened = None;
            self.edited = Some(Instant::now());
        }
    }

    pub fn backspace(&mut self) {
        if self.query.pop().is_some() {
            self.opened = None;
            self.edited = Some(Instant::now());
        }
    }

    pub fn clear(&mut self) {
        self.query.clear();
        self.opened = None;
        self.edited = Some(Instant::now());
    }

    pub fn move_by(&mut self, n: i32) {
        self.follow = true;
        let last = self.results.len().saturating_sub(1) as i32;
        self.cursor = (self.cursor as i32 + n).clamp(0, last.max(0)) as usize;
        self.note_interaction();
    }

    pub fn selected(&self) -> Option<&SetInfo> {
        self.results.get(self.cursor)
    }

    /// Draws the search box and results in a column `col` wide from the left edge (the preview
    /// panel goes to its right).
    pub fn draw(
        &mut self,
        c: &mut Canvas,
        jobs: &[Job],
        installed: &dyn Fn(&SetInfo) -> bool,
        songs_dir: &str,
        col: f32,
    ) {
        let w = c.width;
        let x0 = 24.0;
        let source = self.source();
        crate::settings::tab_bar(
            c,
            3,
            match (source, self.category) {
                (Source::Osu, _) => "maps from public osu! mirrors",
                (Source::Ours, Category::LovedHere) => {
                    "osu! maps loved on taiko.rs (they give pp here), from the mirrors"
                }
                (Source::Ours, Category::Epic) => {
                    "maps the taiko.rs admins marked EPIC: osu! sets from the mirrors, and custom maps"
                }
                (Source::Ours, _) => "custom maps from the taiko.rs website",
            },
        );
        let busy = self.search.as_ref().is_some_and(|s| s.0 == 0) || self.edited.is_some();
        // Right of the search box: where to look, osu! or taiko.rs.
        let seg_w = Source::ALL
            .iter()
            .map(|s| Canvas::text_width(8.0, s.name()) + 16.0)
            .sum::<f32>();
        let field = col - seg_w - 8.0;
        let mut sx = x0 + field + 8.0;
        c.round_rect(
            [sx, 54.0],
            [seg_w, 24.0],
            6.0,
            rgba(0x23232f, 0.95),
            rgba(0x3a3a4e, 1.0),
            1.0,
        );
        for (i, s) in Source::ALL.iter().enumerate() {
            let w = Canvas::text_width(8.0, s.name()) + 16.0;
            let on = *s == source;
            if on {
                c.round_rect(
                    [sx + 2.0, 56.0],
                    [w - 4.0, 20.0],
                    5.0,
                    rgba(accent(), 1.0),
                    rgba(0, 0.0),
                    0.0,
                );
            } else if c.hovered(sx, 54.0, w, 24.0) {
                c.round_rect(
                    [sx + 2.0, 56.0],
                    [w - 4.0, 20.0],
                    5.0,
                    rgba(0x34344a, 1.0),
                    rgba(0, 0.0),
                    0.0,
                );
            }
            c.text_centered(
                sx + w / 2.0,
                62.0,
                8.0,
                rgba(if on { 0xffffff } else { 0xc8c8d8 }, 1.0),
                s.name(),
            );
            c.hit(sx, 54.0, w, 24.0, Hit::DlSource(i));
            sx += w;
        }
        let col_all = col;
        let col = field;
        c.round_rect(
            [x0, 54.0],
            [col, 24.0],
            6.0,
            rgba(0x23232f, 0.95),
            rgba(0x3a3a4e, 1.0),
            1.0,
        );
        // The query keeps clear of "searching..." on the right.
        let room = col
            - 20.0
            - if busy {
                Canvas::text_width(8.0, "searching...") + 10.0
            } else {
                0.0
            };
        let hint = if self.category.is_custom() {
            "search song, mapper, sender..."
        } else {
            "search artist, title, mapper..."
        };
        c.input(
            crate::text_input::Field::BrowseSearch,
            [x0 + 10.0, 61.0, room, 12.0],
            10.0,
            &self.query,
            hint,
            rgba(0xffffff, 1.0),
            false,
            true,
        );
        c.hit(x0, 54.0, col, 24.0, Hit::TextField);
        if busy {
            c.text_right(
                x0 + col - 10.0,
                62.0,
                8.0,
                rgba(0xFFD34D, 1.0),
                "searching...",
            );
        }
        let col = col_all;

        // The filter row: status and order as drop-downs, the order's direction, the count.
        let fy = 84.0;
        let status_x = x0;
        let status_w = dropdown(
            c,
            status_x,
            fy,
            "STATUS",
            self.category.name(),
            Hit::DlMenu(0),
            self.menu == Some(Menu::Status),
        );
        let sort_x = status_x + status_w + 6.0;
        let custom = self.category.is_custom();
        let sort_name = |key: SortKey| {
            if custom {
                key.name_for_ours()
            } else {
                key.name()
            }
        };
        let sort_w = dropdown(
            c,
            sort_x,
            fy,
            "SORT",
            sort_name(self.sort),
            Hit::DlMenu(1),
            self.menu == Some(Menu::Sort),
        );
        let mut right_of_filters = sort_x + sort_w;
        if self.sort != SortKey::Relevance {
            let (dx, dw) = (right_of_filters + 4.0, 20.0);
            let hover = c.hovered(dx, fy, dw, 20.0);
            c.round_rect(
                [dx, fy],
                [dw, 20.0],
                5.0,
                rgba(if hover { 0x34344a } else { 0x23232f }, 0.95),
                rgba(0x3a3a4e, 1.0),
                1.0,
            );
            chevron(
                c,
                dx + dw / 2.0,
                fy + 10.0,
                3.5,
                self.desc,
                rgba(0xc8c8d8, 1.0),
            );
            c.hit(dx, fy, dw, 20.0, Hit::DlSortDir);
            right_of_filters = dx + dw;
        }
        // Whether the sets already installed are listed.
        {
            let label = "hide installed";
            let (hx, hw) = (
                right_of_filters + 6.0,
                Canvas::text_width(7.5, label) + 26.0,
            );
            if hx + hw < x0 + col {
                let hover = c.hovered(hx, fy, hw, 20.0);
                let on = self.hide_installed;
                c.round_rect(
                    [hx, fy],
                    [hw, 20.0],
                    5.0,
                    rgba(if hover { 0x34344a } else { 0x23232f }, 0.95),
                    rgba(if on { accent() } else { 0x3a3a4e }, 1.0),
                    1.0,
                );
                c.round_rect(
                    [hx + 6.0, fy + 6.0],
                    [8.0, 8.0],
                    2.0,
                    rgba(accent(), if on { 1.0 } else { 0.0 }),
                    rgba(if on { accent() } else { 0x8a8aa0 }, 1.0),
                    1.0,
                );
                c.text(
                    hx + 19.0,
                    fy + 6.5,
                    7.5,
                    rgba(if on { 0xffffff } else { 0xc8c8d8 }, 1.0),
                    label,
                );
                c.hit(hx, fy, hw, 20.0, Hit::DlHideInstalled);
                right_of_filters = hx + hw;
            }
        }
        let fy2 = fy + 24.0;
        let genre_x = x0;
        let mut lang_x = genre_x;
        let has_extra_row = !self.category.is_ours();
        if has_extra_row {
            let gw = dropdown(
                c,
                genre_x,
                fy2,
                "GENRE",
                self.genre.name(),
                Hit::DlMenu(2),
                self.menu == Some(Menu::Genre),
            );
            lang_x = genre_x + gw + 6.0;
            let _ = dropdown(
                c,
                lang_x,
                fy2,
                "LANG",
                self.language.name(),
                Hit::DlMenu(3),
                self.menu == Some(Menu::Language),
            );
        }
        if !self.results.is_empty() {
            let n = self.results.len();
            let count = match self.loved_count {
                Some((done, of)) => format!("{done} of {of} loaded"),
                None => format!(
                    "{n}{} map{}",
                    if self.more { "+" } else { "" },
                    if n == 1 { "" } else { "s" }
                ),
            };
            if right_of_filters + Canvas::text_width(7.0, &count) + 12.0 < x0 + col {
                c.text_right(x0 + col - 4.0, fy + 7.0, 7.0, rgba(0x8a8aa0, 1.0), &count);
            }
        }

        // The downloads panel under the list, when something is downloading or failed.
        let shown_jobs = jobs.len().min(PANEL_ROWS);
        let shown_failed = self.failed_jobs.len().min(PANEL_ROWS - shown_jobs);
        let panel_rows = shown_jobs + shown_failed;
        let panel_h = if panel_rows > 0 {
            18.0 + panel_rows as f32 * 18.0
        } else {
            0.0
        };
        let (top, bottom) = (
            LIST_TOP + if has_extra_row { 24.0 } else { 0.0 },
            LIST_BOTTOM - panel_h,
        );
        self.sync_installed(installed, top, bottom, c.dt_ms);
        let view = bottom - top;
        // A last row says whether more are coming.
        let content_h = self.content_height();
        let max_scroll = (content_h - view).max(0.0);
        if self.follow {
            // Just far enough to keep the selection in view.
            let sel = self.row_offset(self.cursor);
            let sel_h = self
                .results
                .get(self.cursor)
                .map_or(ROW, |s| self.row_height(s));
            if sel < self.scroll_target {
                self.scroll_target = sel;
            } else if sel + sel_h > self.scroll_target + view {
                self.scroll_target = sel + sel_h - view;
            }
        }
        self.scroll_target = self.scroll_target.clamp(0.0, max_scroll);
        approach(&mut self.scroll, self.scroll_target, c.dt_ms, 50.0);
        self.near_end = self.scroll_target + view >= content_h - 3.0 * ROW;
        let list_start = c.shapes.len();
        let hits_start = c.hits.len();
        let mut covers_wanted = Vec::new();
        let action_w = if col < 420.0 { 64.0 } else { 84.0 };
        let mut y_acc = 0.0_f32;
        for (i, set) in self.results.iter().enumerate() {
            let exit = self.exiting.get(&set_key(set)).copied();
            let row_h = exit.map_or(ROW, |a| ROW * a.height_frac());
            let y = top + y_acc - self.scroll;
            y_acc += row_h;
            if y + row_h < top || y > bottom {
                continue;
            }
            if exit.is_some_and(ExitAnim::is_collapsing) {
                continue;
            }
            let card_h = ROW - 4.0;
            let slide_x = exit.map_or(0.0, |a| a.slide_offset(col));
            let x = x0 + slide_x;
            let card_start = c.shapes.len();
            let sliding = exit.is_some_and(ExitAnim::is_sliding);
            let selected = i == self.cursor;
            let hover = !selected && exit.is_none() && c.hovered(x, y, col, card_h);
            let (bg, border) = if let Some(anim) = exit {
                let flash = anim.flash();
                (rgba(0x1d2b23, 0.96), rgba(0x86E05A, 0.78 * flash))
            } else {
                let fill = if selected {
                    0x2b2b3d
                } else if hover {
                    0x262634
                } else {
                    0x1d1d27
                };
                (rgba(fill, 0.95), rgba(0x2a2a38, 1.0))
            };
            c.round_rect([x, y], [col, card_h], 7.0, bg, border, 1.0);
            if selected && !sliding {
                crate::style::selector(c, "download", [x - 3.0, y - 3.0, col + 6.0, card_h + 6.0]);
            }
            if !sliding {
                c.hit(x, y, col, card_h, Hit::DlRow(i));
            }

            // The cover, cut to a square on the left.
            let th = card_h - 8.0;
            let (tx, ty) = (x + 4.0, y + 4.0);
            let name = download::cover_name(set);
            let drawn = self.covers.get(&name) == Some(&Cover::Ready) && {
                let start = c.shapes.len();
                let file = format!("{}{name}", crate::pictures::COVER_PREFIX);
                let ok = c.picture(&file, tx + th / 2.0, ty + th / 2.0, th, 0.0, [1.0; 4]);
                c.clip_since(start, tx, ty, th, th);
                ok
            };
            if !drawn {
                c.round_rect(
                    [tx, ty],
                    [th, th],
                    5.0,
                    rgba(0x15151d, 1.0),
                    rgba(0x2a2a38, 1.0),
                    1.0,
                );
                let tag = if set.custom.is_some() { "rs" } else { "osu" };
                c.text_centered(
                    tx + th / 2.0,
                    ty + th / 2.0 - 3.0,
                    6.0,
                    rgba(0x4a4a5e, 1.0),
                    tag,
                );
            }
            if !self.covers.contains_key(&name) && exit.is_none() {
                covers_wanted.push(i);
            }

            let state = if installed(set) {
                RowState::Installed
            } else if let Some(job) = jobs.iter().find(|j| j.set.same(set)) {
                RowState::Downloading(job.fraction())
            } else {
                RowState::Available
            };
            let right = x + col - 8.0;
            let (bx, by, bh) = (right - action_w, y + (card_h - 20.0) / 2.0, 20.0);
            if exit.is_some() {
                c.round_rect(
                    [bx, by],
                    [action_w, bh],
                    5.0,
                    rgba(0x86E05A, 0.16),
                    rgba(0x86E05A, 0.72),
                    1.0,
                );
                c.text_centered(
                    bx + action_w / 2.0,
                    by + 6.0,
                    7.0,
                    rgba(0x86E05A, 1.0),
                    "installed",
                );
            } else {
                match state {
                    RowState::Installed => {
                        c.button(bx, by, action_w, bh, "Play", 8.0, Hit::DlPlay(i), selected);
                        c.text_centered(
                            bx + action_w / 2.0,
                            by + bh + 2.0,
                            5.0,
                            rgba(0x86E05A, 1.0),
                            "installed",
                        );
                    }
                    RowState::Downloading(f) => progress(c, bx, by + 4.0, action_w, f),
                    RowState::Available => c.button(
                        bx,
                        by,
                        action_w,
                        bh,
                        "Download",
                        8.0,
                        Hit::DlGet(i),
                        selected,
                    ),
                }
            }

            // Title, artist and mapper, then the status, the difficulties and the stars.
            let tx2 = tx + th + 8.0;
            let room = bx - 8.0 - tx2;
            c.text(
                tx2,
                y + 4.0,
                9.0,
                rgba(0xffffff, 1.0),
                &Canvas::fit(9.0, room, &set.title),
            );
            let by_line = format!("{}  |  mapped by {}", set.artist, set.creator);
            c.text(
                tx2,
                y + 18.0,
                7.0,
                rgba(0x9a9ab0, 1.0),
                &Canvas::fit(7.0, room, &by_line),
            );
            let ly = y + 30.0;
            let mut lx = tx2 + self.status_pill(c, set, tx2, ly) + 6.0;
            let chosen = selected.then(|| self.chosen_diff(set));
            const DOTS: usize = 10;
            for (k, d) in set.diffs.iter().enumerate().take(DOTS) {
                if lx + 8.0 > tx2 + room {
                    break;
                }
                let stars = match set.custom {
                    Some(_) => self.rated.get(&(true, set.id, d.id)).copied(),
                    None => Some(d.stars),
                };
                let fill = stars
                    .filter(|s| *s > 0.0)
                    .map_or(0x5a5a70, crate::stars::color);
                let ring = if chosen == Some(k) {
                    rgba(0xffffff, 1.0)
                } else {
                    rgba(0, 0.0)
                };
                c.circle(lx + 3.5, ly + 5.0, 3.5, rgba(fill, 1.0), ring, 1.2);
                lx += 9.0;
            }
            if set.diffs.len() > DOTS && lx + 20.0 < tx2 + room {
                lx += c.text(
                    lx,
                    ly + 2.0,
                    6.0,
                    rgba(0x8a8aa0, 1.0),
                    &format!("+{}", set.diffs.len() - DOTS),
                ) + 4.0;
            }
            let extra = match &set.custom {
                Some(custom) => format!(
                    "{} download{}  |  {:.1} MB",
                    set.play_count,
                    if set.play_count == 1 { "" } else { "s" },
                    custom.bytes as f64 / (1 << 20) as f64
                ),
                None => {
                    let lo = set.diffs.first().map_or(0.0, |d| d.stars);
                    let hi = set.diffs.last().map_or(0.0, |d| d.stars);
                    if (hi - lo).abs() < 0.05 {
                        format!("{hi:.2}")
                    } else {
                        format!("{lo:.2} - {hi:.2}")
                    }
                }
            };
            let extra_room = tx2 + room - lx - 4.0;
            if extra_room > 30.0 {
                c.text(
                    lx + 4.0,
                    ly + 2.0,
                    6.0,
                    rgba(0x8a8aa0, 1.0),
                    &Canvas::fit(6.0, extra_room, &extra),
                );
            }
            if let Some(anim) = exit {
                let alpha = anim.alpha();
                if alpha < 1.0 {
                    c.fade_since(card_start, alpha, 1.0);
                }
            }
        }
        if !self.results.is_empty() {
            let y = top + y_acc - self.scroll;
            let n = self.results.len();
            let end = if self.search.is_some() {
                "loading more...".to_string()
            } else if self.category.is_custom() {
                format!(
                    "{n} map{}  |  yours: editor > File > Upload",
                    if n == 1 { "" } else { "s" }
                )
            } else if self.more {
                format!("{n} maps so far: scroll on for more")
            } else {
                format!("all {n} map{} listed", if n == 1 { "" } else { "s" })
            };
            c.text_centered(
                x0 + col / 2.0,
                y + 13.0,
                8.0,
                rgba(0x8a8aa0, 1.0),
                &Canvas::fit(8.0, col, &end),
            );
        }
        c.clip_since(
            list_start,
            x0 - 4.0,
            top - 2.0,
            col + 8.0,
            bottom - top + 4.0,
        );
        for h in &mut c.hits[hits_start..] {
            let [_, y, _, hh] = &mut h.rect;
            let (y0, y1) = (y.max(top - 2.0), (*y + *hh).min(bottom + 2.0));
            (*y, *hh) = (y0, (y1 - y0).max(0.0));
        }
        for i in covers_wanted {
            if let Some(set) = self.results.get(i).cloned() {
                self.want_cover(&set);
            }
        }
        if self.results.is_empty() || !self.status.is_empty() {
            let msg = if self.status.is_empty() {
                "no results"
            } else {
                self.status.as_str()
            };
            c.text_centered(
                x0 + col / 2.0,
                if self.results.is_empty() {
                    220.0
                } else {
                    bottom - 12.0
                },
                9.0,
                rgba(0xc8c8d8, 1.0),
                &Canvas::fit(9.0, col, msg),
            );
        }

        // The downloads panel: progress and Cancel, or why one failed and Retry.
        if panel_rows > 0 {
            let py = bottom + 4.0;
            c.round_rect(
                [x0, py],
                [col, panel_h - 4.0],
                7.0,
                rgba(0x15151d, 0.95),
                rgba(0x2a2a38, 1.0),
                1.0,
            );
            let more = jobs.len() + self.failed_jobs.len() - panel_rows;
            let title = if more > 0 {
                format!("DOWNLOADS  (+{more} more)")
            } else {
                "DOWNLOADS".to_string()
            };
            c.text(x0 + 8.0, py + 5.0, 6.0, rgba(0x8a8aa0, 1.0), &title);
            let mut ry = py + 15.0;
            let name_of = |s: &SetInfo| {
                if s.artist.is_empty() {
                    s.title.clone()
                } else {
                    format!("{} - {}", s.artist, s.title)
                }
            };
            for (k, job) in jobs.iter().enumerate().take(shown_jobs) {
                let bar_w = (col * 0.3).min(110.0);
                let bar_x = x0 + col - 8.0 - 16.0 - 6.0 - bar_w;
                c.text(
                    x0 + 8.0,
                    ry + 4.0,
                    7.0,
                    rgba(0xc8c8d8, 1.0),
                    &Canvas::fit(7.0, bar_x - x0 - 16.0, &name_of(&job.set)),
                );
                progress(c, bar_x, ry + 2.0, bar_w, job.fraction());
                close_button(c, x0 + col - 8.0 - 16.0, ry, Hit::DlCancel(k));
                ry += 18.0;
            }
            for (k, (set, why)) in self.failed_jobs.iter().enumerate().take(shown_failed) {
                let retry_w = 44.0;
                let retry_x = x0 + col - 8.0 - 16.0 - 6.0 - retry_w;
                let name = format!("failed: {}  ({why})", name_of(set));
                c.text(
                    x0 + 8.0,
                    ry + 4.0,
                    7.0,
                    rgba(0xFF6B6B, 1.0),
                    &Canvas::fit(7.0, retry_x - x0 - 16.0, &name),
                );
                c.button(
                    retry_x,
                    ry,
                    retry_w,
                    15.0,
                    "Retry",
                    7.0,
                    Hit::DlRetry(k),
                    false,
                );
                close_button(c, x0 + col - 8.0 - 16.0, ry, Hit::DlDismiss(k));
                ry += 18.0;
            }
        }

        let active = jobs.len();
        let footer = if active > 0 {
            format!("{active} downloading  |  saving to {songs_dir}")
        } else {
            format!("saving to {songs_dir}")
        };
        let hints = "Up/Down select   Left/Right difficulty   Enter download / play   Ctrl+Left/Right status   Ctrl+Up/Down sort   Ctrl+Tab osu! / taiko.rs   Esc back";
        c.text(
            24.0,
            452.0,
            7.0,
            rgba(0x6f6f86, 1.0),
            &Canvas::fit_hints(7.0, w - 48.0, hints),
        );
        c.text(
            24.0,
            466.0,
            7.0,
            rgba(0x55556a, 1.0),
            &Canvas::fit(7.0, w - 48.0, &footer),
        );

        // An open drop-down goes over everything; a click anywhere else closes it.
        if let Some(menu) = self.menu {
            c.hit(0.0, 0.0, w, 480.0, Hit::DlMenuClose);
            let (mx, items): (f32, Vec<(String, bool, Hit)>) = match menu {
                Menu::Status => (
                    status_x,
                    self.categories()
                        .iter()
                        .enumerate()
                        .map(|(i, k)| {
                            (
                                k.name().to_string(),
                                *k == self.category,
                                Hit::DlCategory(i),
                            )
                        })
                        .collect(),
                ),
                Menu::Sort => (
                    sort_x,
                    self.sorts()
                        .iter()
                        .enumerate()
                        .map(|(i, k)| (sort_name(*k).to_string(), *k == self.sort, Hit::DlSort(i)))
                        .collect(),
                ),
                Menu::Genre => (
                    genre_x,
                    OsuGenre::ALL
                        .iter()
                        .enumerate()
                        .map(|(i, g)| (g.name().to_string(), *g == self.genre, Hit::DlGenre(i)))
                        .collect(),
                ),
                Menu::Language => (
                    lang_x,
                    OsuLanguage::ALL
                        .iter()
                        .enumerate()
                        .map(|(i, l)| {
                            (
                                l.name().to_string(),
                                *l == self.language,
                                Hit::DlLanguage(i),
                            )
                        })
                        .collect(),
                ),
            };
            let mw = items
                .iter()
                .map(|(l, _, _)| Canvas::text_width(8.0, l))
                .fold(90.0_f32, f32::max)
                + 24.0;
            let my = match menu {
                Menu::Genre | Menu::Language => fy2 + 24.0,
                Menu::Status | Menu::Sort => fy + 24.0,
            };
            let mh = items.len() as f32 * 18.0 + 6.0;
            c.round_rect(
                [mx, my],
                [mw, mh],
                7.0,
                rgba(0x1b1b25, 0.98),
                rgba(0x4a4a60, 1.0),
                1.0,
            );
            for (k, (label, on, hit)) in items.iter().enumerate() {
                let ry = my + 3.0 + k as f32 * 18.0;
                let hover = c.hovered(mx + 3.0, ry, mw - 6.0, 18.0);
                if *on || hover {
                    c.round_rect(
                        [mx + 3.0, ry],
                        [mw - 6.0, 18.0],
                        5.0,
                        rgba(
                            if *on { accent() } else { 0x34344a },
                            if *on { 0.9 } else { 1.0 },
                        ),
                        rgba(0, 0.0),
                        0.0,
                    );
                }
                c.text(mx + 10.0, ry + 5.5, 8.0, rgba(0xffffff, 1.0), label);
                c.hit(mx + 3.0, ry, mw - 6.0, 18.0, *hit);
            }
        }
    }
}

/// A drop-down button of the filter row: a small `title`, then the `value` and a chevron.
/// Returns its width.
fn dropdown(c: &mut Canvas, x: f32, y: f32, title: &str, value: &str, hit: Hit, open: bool) -> f32 {
    let w = Canvas::text_width(6.0, title) + Canvas::text_width(8.0, value) + 32.0;
    let hover = c.hovered(x, y, w, 20.0);
    c.round_rect(
        [x, y],
        [w, 20.0],
        5.0,
        rgba(if open || hover { 0x34344a } else { 0x23232f }, 0.95),
        rgba(if open { accent() } else { 0x3a3a4e }, 1.0),
        1.0,
    );
    let tx = x + 8.0 + c.text(x + 8.0, y + 7.0, 6.0, rgba(0x8a8aa0, 1.0), title) + 6.0;
    c.text(tx, y + 6.0, 8.0, rgba(0xffffff, 1.0), value);
    chevron(c, x + w - 10.0, y + 10.0, 3.0, !open, rgba(0xc8c8d8, 1.0));
    c.hit(x, y, w, 20.0, hit);
    w
}

/// A small chevron centred on (`x`, `y`), `r` from its tip to its arms: pointing down, or up.
pub(crate) fn chevron(c: &mut Canvas, x: f32, y: f32, r: f32, down: bool, color: [f32; 4]) {
    let dy = if down { -r * 0.25 } else { r * 0.25 };
    for side in [-1.0_f32, 1.0] {
        let angle = side * if down { -0.785 } else { 0.785 };
        c.shapes.push(crate::render::Shape {
            center: [x + side * r * 0.5, y + dy],
            half: [r * 0.72, 0.6],
            fill: color,
            border: color,
            params: [0.6, 0.0, 0.0, 0.0],
            angle,
        });
    }
}

/// A progress bar `w` wide at (`x`, `y`) with the percentage on it ("starting..." until the
/// size is known).
fn progress(c: &mut Canvas, x: f32, y: f32, w: f32, f: Option<f32>) {
    c.round_rect(
        [x, y],
        [w, 12.0],
        4.0,
        rgba(0x15151d, 1.0),
        rgba(0x3a3a4e, 1.0),
        1.0,
    );
    if let Some(f) = f {
        c.round_rect(
            [x + 1.0, y + 1.0],
            [(w - 2.0) * f.clamp(0.0, 1.0), 10.0],
            3.0,
            rgba(0x438EAD, 1.0),
            rgba(0, 0.0),
            0.0,
        );
    }
    let label = f
        .map(|f| format!("{:.0}%", f * 100.0))
        .unwrap_or_else(|| "starting...".into());
    c.text_centered(x + w / 2.0, y + 3.0, 6.0, rgba(0xffffff, 1.0), &label);
}

/// A small square button with an x, 16 wide at (`x`, `y`).
fn close_button(c: &mut Canvas, x: f32, y: f32, hit: Hit) {
    let hover = c.hovered(x, y, 16.0, 15.0);
    c.round_rect(
        [x, y],
        [16.0, 15.0],
        4.0,
        rgba(if hover { 0x4a2a30 } else { 0x23232f }, 1.0),
        rgba(0x3a3a4e, 1.0),
        1.0,
    );
    c.text_centered(x + 8.0, y + 4.5, 7.0, rgba(0xc8c8d8, 1.0), "x");
    c.hit(x, y, 16.0, 15.0, hit);
}

/// A set's status as a word and a colour: osu!'s, the website's for a custom set, or loved
/// here (`loved_here`) whatever osu! says.
fn status_look(set: &SetInfo, loved_here: bool) -> (&'static str, u32) {
    match &set.custom {
        Some(c) if c.approved => ("approved", 0x86E05A),
        Some(_) => ("custom", 0xB28CFF),
        None if loved_here => ("loved here", 0xFF8AD0),
        None => match set.status.as_str() {
            "ranked" => ("ranked", 0x66CCFF),
            "approved" => ("approved", 0x66CCFF),
            "qualified" => ("qualified", 0x7FE0C8),
            "loved" => ("loved", 0xFF66AA),
            "pending" => ("pending", 0xFFD966),
            "wip" => ("wip", 0xFFB366),
            "graveyard" => ("graveyard", 0x8a8aa0),
            _ => ("unknown", 0x8a8aa0),
        },
    }
}

/// A status pill at (`x`, `y`), 10 tall. Returns its width.
fn pill(c: &mut Canvas, x: f32, y: f32, label: &str, color: u32) -> f32 {
    let w = Canvas::text_width(5.5, label) + 8.0;
    c.round_rect(
        [x, y],
        [w, 10.0],
        4.0,
        rgba(color, 0.16),
        rgba(color, 0.85),
        1.0,
    );
    c.text(x + 4.0, y + 2.5, 5.5, rgba(color, 1.0), label);
    w
}

/// The sets marked EPIC that match `query`: the osu! ones (`ids`) from the mirrors, then the
/// custom ones (`custom`) from the website, each part in the order asked.
fn epic_sets(
    ids: &[u32],
    custom: &HashSet<u32>,
    query: &str,
    sort: SortKey,
    desc: bool,
) -> Result<Vec<SetInfo>, String> {
    let mut sets = if ids.is_empty() {
        Vec::new()
    } else {
        download::loved_here(ids, query, sort, desc, &|_, _, _| {})?
    };
    if !custom.is_empty() {
        let found = crate::custom::search(query, false, sort, desc)?;
        sets.extend(found.into_iter().filter(|s| custom.contains(&s.id)));
    }
    Ok(sets)
}

/// The EPIC mark at (`x`, `y`), the size of the status pill: its word in the prism's shimmer,
/// nothing moving round it (the list has many). Returns its width.
fn epic_pill(c: &mut Canvas, x: f32, y: f32) -> f32 {
    let label = crate::epic::LABEL;
    let w = Canvas::text_width(5.5, label) + 8.0;
    let edge = crate::epic::shimmer_at(0.5, crate::epic::secs());
    c.round_rect(
        [x, y],
        [w, 10.0],
        4.0,
        rgba(crate::epic::prism(0.3), 0.16),
        rgba(edge, 0.85),
        1.0,
    );
    crate::epic::text(c, x + 4.0, y + 2.5, 5.5, label, 1.0);
    w
}

/// The library entries of a custom set's preview, keyed by the difficulties the website lists
/// (matched by name: the archive's files are named by the mapper).
fn custom_entries(set: &SetInfo, dir: &std::path::Path) -> Vec<(DiffKey, Entry, Option<f32>)> {
    crate::library::scan(
        &[dir.to_path_buf()],
        &std::sync::atomic::AtomicUsize::new(0),
        &mut |_| {},
    )
    .into_iter()
    .filter_map(|e| {
        let d = set.diffs.iter().find(|d| d.version == e.meta.version)?;
        let stars = crate::stars::star_rating(&e.path, 1.0).map(|s| s as f32);
        Some(((true, set.id, d.id), e, stars))
    })
    .collect()
}

/// A library entry for a fetched preview: its `.osu`, with the music clip and cover next to it.
fn make_entry(osu: &std::path::Path) -> Option<Entry> {
    let mut meta = crate::beatmap::read_meta_file(osu)?;
    let dir = osu.parent()?;
    meta.audio_file = download::clip_in(dir)?;
    meta.background = dir
        .join("cover.jpg")
        .is_file()
        .then(|| "cover.jpg".to_string());
    Some(Entry::new(osu.to_path_buf(), meta))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(id: u32) -> SetInfo {
        SetInfo {
            id,
            ..SetInfo::default()
        }
    }

    #[test]
    fn osu_and_custom_sets_keep_separate_difficulty_choices() {
        let mut browse = Browse::default();
        let osu = SetInfo {
            diffs: (1..=3)
                .map(|id| Diff {
                    id,
                    version: id.to_string(),
                    stars: id as f32,
                })
                .collect(),
            ..set(7)
        };
        let custom = SetInfo {
            custom: Some(download::CustomSet::default()),
            ..osu.clone()
        };
        browse.show_opened(osu.clone());
        browse.cycle_diff(-2);
        assert_eq!(browse.selected_diff().unwrap().id, 1);
        browse.show_opened(custom);
        assert_eq!(browse.selected_diff().unwrap().id, 3);
        browse.cycle_diff(-1);
        browse.show_opened(osu);
        assert_eq!(browse.selected_diff().unwrap().id, 1);
    }

    #[test]
    fn a_set_with_an_epic_map_wears_the_mark_and_custom_sets_go_by_their_own_number() {
        let mut b = Browse::default();
        let mut epic = crate::ui::ServerEpic::default();
        epic.sets.insert(3, vec!["Oni".into()]);
        epic.custom.insert(5);
        b.set_epic(&epic);
        assert!(b.is_epic(&set(3)), "a difficulty of it is enough");
        assert!(!b.is_epic(&set(5)), "osu! set 5 isn't custom set 5");
        let custom = |id| SetInfo {
            custom: Some(download::CustomSet::default()),
            ..set(id)
        };
        assert!(b.is_epic(&custom(5)));
        assert!(!b.is_epic(&custom(3)));
        // A new list replaces the old.
        b.set_epic(&crate::ui::ServerEpic::default());
        assert!(!b.is_epic(&set(3)));
    }

    #[test]
    fn a_growing_list_keeps_the_same_set_selected() {
        let mut b = Browse {
            results: vec![set(3), set(1)],
            cursor: 1,
            ..Browse::default()
        };
        b.replace_keeping_selection(vec![set(5), set(3), set(2), set(1)]);
        assert_eq!(b.results[b.cursor].id, 1);
        b.replace_keeping_selection(vec![set(7)]);
        assert_eq!(b.cursor, 0);
    }

    #[test]
    fn the_loved_list_waits_for_the_server_and_then_loads() {
        let mut b = Browse::default();
        b.set_category(Category::LovedHere);
        assert!(b.results.is_empty());
        let (_, rx) = b.search.take().unwrap();
        let waited = rx.recv().unwrap();
        assert!(waited.is_err_and(|e| e.contains("hasn't said")));
        // Nothing loved: no mirror is asked.
        b.set_loved_here([]);
        let (_, rx) = b.search.take().unwrap();
        assert_eq!(rx.recv().unwrap().map(|(sets, _)| sets.len()), Ok(0));
        // The same answer again doesn't search again.
        b.set_loved_here([]);
        assert!(b.search.is_none());
    }

    #[test]
    fn custom_orders_dont_carry_over_to_other_lists() {
        let mut b = Browse {
            category: Category::LovedHere,
            sort: SortKey::Difficulty,
            ..Browse::default()
        };
        // The loved sets are osu!'s: every osu! order works.
        b.fit_sort();
        assert_eq!(b.sort, SortKey::Difficulty);
        b.category = Category::Custom;
        b.fit_sort();
        assert_eq!((b.sort, b.desc), (SortKey::Relevance, true));
    }

    #[test]
    fn an_opened_set_shows_alone_until_the_player_edits_the_search() {
        let mut b = Browse::default();
        b.show_opened(set(7));
        assert_eq!(b.source(), Source::Osu);
        assert_eq!(b.results.len(), 1);
        assert_eq!(b.cursor, 0);
        assert_eq!(b.results[0].id, 7);
        assert_eq!(b.query, "");
        assert_eq!(b.status, "");
        // Nothing searched, and opening the tab again doesn't start a search either.
        assert!(b.search.is_none());
        b.opened();
        assert!(b.search.is_none());
        // A custom set shows in the website's list.
        let custom = SetInfo {
            custom: Some(download::CustomSet::default()),
            ..set(5)
        };
        b.show_opened(custom.clone());
        assert_eq!(b.source(), Source::Ours);
        assert_eq!(b.results[0].id, 5);
        // The first edit goes back to the normal search.
        b.type_text("a");
        assert!(b.opened.is_none());
        b.show_opened(custom);
        b.clear();
        assert!(b.opened.is_none());
        // So does a category change (the same one: nothing searched).
        b.show_opened(set(7));
        b.set_category(b.category);
        assert!(b.opened.is_none());
        assert!(b.search.is_none());
    }

    #[test]
    fn newly_downloaded_visible_set_animates_out_then_removes() {
        let mut b = Browse {
            results: vec![set(1), set(2), set(3)],
            cursor: 2,
            ..Browse::default()
        };
        b.set_hide_installed(true);
        // Set 2 was already installed before first sight: removed immediately.
        b.sync_installed(&|s| s.id == 2, LIST_TOP, LIST_BOTTOM, 16.0);
        assert_eq!(
            b.results.iter().map(|s| s.id).collect::<Vec<_>>(),
            vec![1, 3]
        );
        assert_eq!(b.cursor, 1, "cursor stays on set 3");

        // Set 1 finishes downloading while visible: starts exit animation at full height.
        b.sync_installed(&|s| s.id == 1 || s.id == 2, LIST_TOP, LIST_BOTTOM, 16.0);
        assert_eq!(b.results.len(), 2);
        assert!(b.exiting.contains_key(&(1, false)));
        assert_eq!(b.row_height(&b.results[0]), ROW);

        // Advance through hold + slide: still at full height until collapse starts.
        for _ in 0..42 {
            b.sync_installed(&|s| s.id == 1 || s.id == 2, LIST_TOP, LIST_BOTTOM, 16.0);
        }
        assert!(b.exiting[&(1, false)].is_sliding());
        assert_eq!(b.row_height(&b.results[0]), ROW);

        // Advance through collapse: height shrinks and set 1 is removed.
        for _ in 0..20 {
            b.sync_installed(&|s| s.id == 1 || s.id == 2, LIST_TOP, LIST_BOTTOM, 16.0);
        }
        assert_eq!(b.results.iter().map(|s| s.id).collect::<Vec<_>>(), vec![3]);
        assert!(b.exiting.is_empty());
        assert_eq!(b.cursor, 0, "cursor still points at set 3");
    }

    #[test]
    fn offscreen_above_download_anchors_scroll_without_jumping() {
        let mut b = Browse {
            results: (1..=12).map(set).collect(),
            cursor: 8,
            scroll: 4.0 * ROW,
            scroll_target: 4.0 * ROW,
            follow: false,
            ..Browse::default()
        };
        b.set_hide_installed(true);
        // First pass marks all sets as seen.
        b.sync_installed(&|_| false, LIST_TOP, LIST_BOTTOM, 16.0);
        // Sets 1 and 2 are strictly above the viewport (y = 0..100 < scroll = 200).
        b.sync_installed(&|s| s.id <= 2, LIST_TOP, LIST_BOTTOM, 16.0);
        assert_eq!(b.results.len(), 10);
        assert_eq!(b.results[0].id, 3);
        assert!((b.scroll - 2.0 * ROW).abs() < 0.01);
        assert!((b.scroll_target - 2.0 * ROW).abs() < 0.01);
        assert_eq!(b.cursor, 6, "cursor stays on set 9");
        assert!(b.exiting.is_empty());
    }

    #[test]
    fn collapse_waits_for_interaction_settle_while_slide_still_runs() {
        let mut b = Browse {
            results: vec![set(1), set(2)],
            ..Browse::default()
        };
        b.set_hide_installed(true);
        b.sync_installed(&|_| false, LIST_TOP, LIST_BOTTOM, 16.0);

        // Set 1 finishes downloading while the player keeps clicking other rows.
        b.sync_installed(&|s| s.id == 1, LIST_TOP, LIST_BOTTOM, 16.0);
        for _ in 0..45 {
            b.note_interaction();
            b.sync_installed(&|s| s.id == 1, LIST_TOP, LIST_BOTTOM, 16.0);
        }
        // Slide phase completed, but vertical collapse is deferred while active.
        assert!(b.exiting[&(1, false)].is_collapsing());
        assert_eq!(b.row_height(&b.results[0]), ROW);
        assert_eq!(b.results.len(), 2);

        // Once the player pauses, settle expires and the slot collapses and disappears.
        for _ in 0..60 {
            b.sync_installed(&|s| s.id == 1, LIST_TOP, LIST_BOTTOM, 16.0);
        }
        assert_eq!(b.results.iter().map(|s| s.id).collect::<Vec<_>>(), vec![2]);
        assert!(b.exiting.is_empty());
    }
}
