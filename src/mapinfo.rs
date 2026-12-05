//! Per-map numbers for sorting the whole library (taiko star rating at 1.0x, length, BPM),
//! computed in the background with rosu-pp and cached on disk, so a big library only pays once.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

pub use taiko_logic::library::Info;

/// Results by library index (None: not known yet or the map couldn't be read).
pub type Shared = Arc<Mutex<Vec<Option<Info>>>>;

pub struct MapInfo {
    pub results: Shared,
    /// Maps handled so far (cached or computed) out of `total`.
    pub done: Arc<AtomicUsize>,
    pub total: AtomicUsize,
    jobs: mpsc::Sender<Batch>,
    control: Arc<Control>,
    /// When it began.
    pub started: Instant,
}

type Batch = Vec<(usize, PathBuf, u64, u64)>;

struct Control {
    held: AtomicBool,
    stopped: AtomicBool,
}

impl Drop for MapInfo {
    fn drop(&mut self) {
        self.control.stopped.store(true, Ordering::Release);
    }
}

/// How long the work has to take before it's worth showing: a library already in the cache is
/// through it in a moment.
const SHOW_AFTER: Duration = Duration::from_secs(2);

/// How often the cache is written while working (maps): a big library can take longer than a
/// session, and what's done shouldn't have to be done again.
const SAVE_EVERY: usize = 2000;

/// How many threads to work on: half the machine at most, so a first start with a big library
/// leaves it usable, however many maps there are.
fn thread_count(cores: usize) -> usize {
    (cores / 2).clamp(1, 4)
}

fn cache_path() -> Option<PathBuf> {
    Some(crate::config::cache_dir()?.join("mapinfo-v1.tsv"))
}

/// (mtime, size, info) per path, as last saved.
type Cache = HashMap<PathBuf, (u64, u64, Info)>;

fn load_cache(path: &Path) -> Cache {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    text.lines()
        .filter_map(|line| {
            let mut f = line.split('\t');
            let path = PathBuf::from(f.next()?);
            let mut num = || f.next()?.parse::<f64>().ok();
            let (mtime, size, stars, length_ms, bpm) = (
                num()? as u64,
                num()? as u64,
                num()? as f32,
                num()? as f32,
                num()? as f32,
            );
            Some((
                path,
                (
                    mtime,
                    size,
                    Info {
                        stars,
                        length_ms,
                        bpm,
                    },
                ),
            ))
        })
        .collect()
}

fn save_cache(path: &Path, changed: &mut Cache) {
    if changed.is_empty() {
        return;
    }
    static SAVING: Mutex<()> = Mutex::new(());
    let _saving = SAVING.lock().unwrap_or_else(|error| error.into_inner());
    let mut cache = load_cache(path);
    cache.extend(changed.iter().map(|(path, &entry)| (path.clone(), entry)));
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let Ok(mut file) = std::fs::File::create(&tmp) else {
        return;
    };
    let mut out = String::with_capacity(cache.len() * 96);
    for (p, (mtime, size, i)) in &cache {
        // Tabs and newlines can't appear in paths we care about; skip any that do.
        let s = p.to_string_lossy();
        if !s.contains(['\t', '\n']) {
            out.push_str(&format!(
                "{s}\t{mtime}\t{size}\t{:.4}\t{:.0}\t{:.2}\n",
                i.stars, i.length_ms, i.bpm
            ));
        }
    }
    let written = file.write_all(out.as_bytes());
    drop(file);
    if written.and_then(|_| std::fs::rename(&tmp, path)).is_ok() {
        changed.clear();
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Star rating (taiko, converts included), drain length and BPM of one map.
pub(crate) fn analyze(path: &Path) -> Option<Info> {
    if crate::tja_maps::is_course(path) {
        // A branching chart is told by its Master branch, as the arcade lists it.
        let map = crate::tja_maps::load(path).ok()?;
        return Info::of_chart(&map.branch_path(taiko_logic::branch::MASTER));
    }
    Info::of(&std::fs::read(path).ok()?)
}

impl MapInfo {
    /// Starts working through `maps` (library index, path, mtime, size) on background threads,
    /// waiting first if `held`.
    pub fn spawn(maps: Batch, len: usize, held: bool) -> MapInfo {
        Self::spawn_with_cache(maps, len, held, cache_path())
    }

    fn spawn_with_cache(maps: Batch, len: usize, held: bool, path: Option<PathBuf>) -> MapInfo {
        let results: Shared = Arc::new(Mutex::new(vec![None; len]));
        let done = Arc::new(AtomicUsize::new(0));
        let total = AtomicUsize::new(maps.len());
        let control = Arc::new(Control {
            held: AtomicBool::new(held),
            stopped: AtomicBool::new(false),
        });
        let (jobs, work) = mpsc::channel();
        jobs.send(maps).expect("queue initial map info");
        let info = MapInfo {
            results: results.clone(),
            done: done.clone(),
            total,
            jobs,
            control: control.clone(),
            started: Instant::now(),
        };
        std::thread::Builder::new()
            .name("mapinfo".into())
            .spawn(move || {
                for batch in work {
                    if control.stopped.load(Ordering::Acquire) {
                        break;
                    }
                    run(batch, &results, &done, &control, path.as_deref());
                }
            })
            .expect("spawn map info");
        info
    }

    /// Adds maps appended to the library later (downloads).
    pub fn extend(&self, maps: Batch) {
        if let Some(max) = maps.iter().map(|m| m.0 + 1).max() {
            let mut r = self.results.lock().unwrap();
            if r.len() < max {
                r.resize(max, None);
            }
        }
        let count = maps.len();
        self.total.fetch_add(count, Ordering::Relaxed);
        if self.jobs.send(maps).is_err() {
            self.total.fetch_sub(count, Ordering::Relaxed);
        }
    }

    /// Stops the work for now, or lets it go on.
    pub fn hold(&self, on: bool) {
        self.control.held.store(on, Ordering::Relaxed);
    }

    /// How far it's got (done, total), while it's worth showing.
    pub fn progress(&self, now: Instant) -> Option<(usize, usize)> {
        let shown = !self.finished() && now.saturating_duration_since(self.started) >= SHOW_AFTER;
        shown.then(|| {
            (
                self.done.load(Ordering::Relaxed),
                self.total.load(Ordering::Relaxed),
            )
        })
    }

    pub fn finished(&self) -> bool {
        self.done.load(Ordering::Relaxed) >= self.total.load(Ordering::Relaxed)
    }
}

fn run(
    maps: Batch,
    results: &Shared,
    done: &AtomicUsize,
    control: &Control,
    cache_path: Option<&Path>,
) {
    let cache = cache_path.map_or_else(Cache::new, load_cache);
    let mut todo = Vec::new();
    let mut hits = Vec::new();
    for (i, path, mtime, size) in maps {
        match cache.get(&path) {
            Some(&(m, s, info)) if m == mtime && s == size => hits.push((i, info)),
            _ => todo.push((i, path, mtime, size)),
        }
    }
    if !hits.is_empty() {
        let hit_count = hits.len();
        let mut r = results.lock().unwrap();
        for (i, info) in hits {
            if let Some(slot) = r.get_mut(i) {
                *slot = Some(info);
            }
        }
        done.fetch_add(hit_count, Ordering::Relaxed);
    }
    if todo.is_empty() {
        return;
    }
    let threads = thread_count(std::thread::available_parallelism().map_or(2, |n| n.get()));
    let next = AtomicUsize::new(0);
    let mut changed = Cache::new();
    let mut since_save = 0;
    std::thread::scope(|scope| {
        let (analyzed, received) = mpsc::sync_channel(threads);
        for _ in 0..threads {
            let analyzed = analyzed.clone();
            let next = &next;
            let todo = &todo;
            scope.spawn(move || {
                loop {
                    while control.held.load(Ordering::Relaxed) {
                        if control.stopped.load(Ordering::Acquire) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    if control.stopped.load(Ordering::Acquire) {
                        return;
                    }
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    let Some((_, path, ..)) = todo.get(k) else {
                        break;
                    };
                    let info = std::panic::catch_unwind(|| analyze(path)).ok().flatten();
                    if analyzed.send((k, info)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(analyzed);
        for (k, info) in received {
            let (i, path, mtime, size) = &todo[k];
            if let Some(info) = info {
                if let Some(slot) = results.lock().unwrap().get_mut(*i) {
                    *slot = Some(info);
                }
                if let Some(path_on_disk) = cache_path {
                    changed.insert(path.clone(), (*mtime, *size, info));
                    since_save += 1;
                    if since_save >= SAVE_EVERY {
                        since_save = 0;
                        save_cache(path_on_disk, &mut changed);
                    }
                }
            }
            done.fetch_add(1, Ordering::Relaxed);
        }
    });
    if let Some(path) = cache_path {
        save_cache(path, &mut changed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maps(n: usize) -> Vec<(usize, PathBuf, u64, u64)> {
        (0..n)
            .map(|i| (i, PathBuf::from(format!("/nonexistent/{i}.osu")), 0, 0))
            .collect()
    }

    fn wait_for(info: &MapInfo) -> bool {
        (0..300).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            info.finished()
        })
    }

    #[test]
    fn dropping_held_map_analysis_releases_its_workers() {
        let info = MapInfo::spawn(maps(5), 5, true);
        let worker = Arc::downgrade(&info.done);
        assert!(worker.strong_count() > 1);
        drop(info);
        let until = Instant::now() + Duration::from_secs(2);
        while worker.strong_count() != 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(worker.strong_count(), 0);
    }

    #[test]
    fn appended_analysis_keeps_both_batches_in_the_cache() {
        use crate::regression::{harness::Songs, maps};
        let songs = Songs::new("mapinfo-append", &[maps::basics(), maps::big_notes()]);
        let path = songs.dir.join("analysis.tsv");
        let make = |i: usize| (i, songs.paths[i].clone(), 10, 20);
        let info = MapInfo::spawn_with_cache(vec![make(0)], 1, true, Some(path.clone()));
        info.extend(vec![make(1)]);
        info.hold(false);
        assert!(wait_for(&info));
        let worker = Arc::downgrade(&info.done);
        drop(info);
        let until = Instant::now() + Duration::from_secs(2);
        while worker.strong_count() != 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(worker.strong_count(), 0);
        let cache = load_cache(&path);
        assert!(cache.contains_key(&songs.paths[0]));
        assert!(cache.contains_key(&songs.paths[1]));
    }

    #[test]
    fn it_waits_while_held_and_goes_on_after() {
        let info = MapInfo::spawn(maps(5), 5, true);
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(
            info.done.load(Ordering::Relaxed),
            0,
            "nothing while a song plays"
        );
        info.hold(false);
        assert!(
            wait_for(&info),
            "{} done",
            info.done.load(Ordering::Relaxed)
        );
    }

    #[test]
    fn progress_shows_only_when_it_takes_a_while_and_until_it_ends() {
        let info = MapInfo::spawn(maps(3), 3, true);
        assert_eq!(
            info.progress(info.started),
            None,
            "a moment in: maybe it's all cached"
        );
        assert_eq!(info.progress(info.started + SHOW_AFTER), Some((0, 3)));
        info.hold(false);
        assert!(wait_for(&info));
        assert_eq!(info.progress(info.started + SHOW_AFTER), None, "done");
    }

    #[test]
    fn it_leaves_half_the_machine_alone() {
        assert_eq!(thread_count(1), 1);
        assert_eq!(thread_count(2), 1);
        assert_eq!(thread_count(4), 2);
        assert_eq!(thread_count(8), 4);
        assert_eq!(thread_count(32), 4);
    }
}
