//! Local scores and replays: every finished play is saved as a replay (the judged inputs) and
//! indexed, so song select can show a leaderboard per map and play any of them back. What a
//! replay and an index line hold is taiko-logic's (`taiko_logic::scores`); here they are read
//! from and written to the data folder.

use std::io::Write;
use std::path::{Path, PathBuf};

use taiko_logic::scores::{self as logic, rename_rows};
pub use taiko_logic::scores::{DEVICE_KEYBOARD, DEVICE_TOUCH, Replay, ScoreRow, new_version, top};

/// The replays' folder in the data folder, and the score index in it.
pub const REPLAYS: &str = "replays";
pub const INDEX: &str = "scores.tsv";

fn dir() -> Option<PathBuf> {
    Some(crate::config::data_dir()?.join(REPLAYS))
}

fn index_path() -> Option<PathBuf> {
    Some(dir()?.join(INDEX))
}

/// Reads the score index (from `taiko.db`, else `scores.tsv`): the plays whose replay is still
/// there.
pub fn load_index() -> Vec<ScoreRow> {
    let Some(base) = dir() else {
        return Vec::new();
    };
    let rows = match crate::store::with(|s| s.scores(&base)) {
        Some(rows) => rows,
        None => {
            let Some(text) = index_path().and_then(|p| std::fs::read_to_string(p).ok()) else {
                return Vec::new();
            };
            parse_index(&text, &base)
        }
    };
    rows.into_iter().filter(|r| r.file.is_file()).collect()
}

/// The index's rows, their replays in `base` (whether those are there or not).
pub fn parse_index(text: &str, base: &Path) -> Vec<ScoreRow> {
    text.lines()
        .filter_map(|line| ScoreRow::parse(line, base))
        .collect()
}

pub(crate) fn recover_index(store: &crate::store::Store, data: &Path) -> Result<(), String> {
    let base = data.join(REPLAYS);
    let text = match std::fs::read_to_string(base.join(INDEX)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    let mut recorded: std::collections::HashSet<_> = store
        .scores(&base)?
        .into_iter()
        .map(|row| row.file)
        .collect();
    for row in parse_index(&text, &base) {
        if row.file.is_file() && recorded.insert(row.file.clone()) {
            store.add_score_if_missing(&row)?;
        }
    }
    Ok(())
}

/// Saves a replay and adds it to the index, with its pp.
pub fn save(replay: &Replay, pp: Option<f64>) -> Result<ScoreRow, String> {
    let dir = dir().ok_or("no data folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = write_replay(&dir, replay, &replay.to_json()?)?;
    let row = ScoreRow::of(replay, file, pp);
    let index = index_path().ok_or("no data folder")?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(index)
        .map_err(|e| e.to_string())?;
    f.write_all(row.line().as_bytes())
        .map_err(|e| e.to_string())?;
    // And in the database (the index file is still written, for an older build).
    crate::store::with(|s| s.add_score(&row));
    Ok(row)
}

/// Failed plays' replays the player chose to keep, in the replays' folder: never indexed.
pub const FAILED: &str = "failed";

/// Writes a failed play's replay over the last one's (in the cache), to watch or export from its
/// results; `keep_failed` saves it for good.
pub fn save_last_failed(replay: &Replay) -> Result<PathBuf, String> {
    let dir = crate::config::cache_dir().ok_or("no data folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("last-failed-play.json");
    std::fs::write(&file, replay.to_json()?).map_err(|e| e.to_string())?;
    Ok(file)
}

/// Keeps the failed play's replay at `last` (from `save_last_failed`) with the other kept
/// failed plays: no leaderboard, no pp.
pub fn keep_failed(last: &Path) -> Result<PathBuf, String> {
    let replay = load_replay(last)?;
    let dir = dir().ok_or("no data folder")?.join(FAILED);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let bytes = std::fs::read(last).map_err(|e| e.to_string())?;
    write_replay(&dir, &replay, &bytes)
}

fn write_replay(dir: &Path, replay: &Replay, bytes: &[u8]) -> Result<PathBuf, String> {
    let stem = format!("{}-{:016x}", replay.date, replay.map_hash);
    for suffix in 1.. {
        let name = if suffix == 1 {
            format!("{stem}.json")
        } else {
            format!("{stem}-{suffix}.json")
        };
        let path = dir.join(name);
        let mut file = match std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        };
        if let Err(error) = file.write_all(bytes) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(error.to_string());
        }
        return Ok(path);
    }
    unreachable!()
}

/// Works out the pp of saved scores from before pp (on a background thread): (replay file, pp)
/// for each whose map is still there.
pub fn backfill_pp(files: Vec<PathBuf>) -> std::sync::mpsc::Receiver<Vec<(PathBuf, f64)>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let found = files
            .into_iter()
            .filter_map(|file| {
                let r = load_replay(&file).ok()?;
                // A map moved into taiko.rs's own folder since is found there.
                let map = crate::custom::migrate::found_moved(
                    Path::new(&r.map_path),
                    &crate::config::custom_dir(),
                )
                .unwrap_or_else(|| PathBuf::from(&r.map_path));
                let pp = crate::pp::play_pp(&map, &r.pp_play())?;
                Some((file, pp))
            })
            .collect();
        let _ = tx.send(found);
    });
    rx
}

/// Writes the whole index again (after the pp of old scores were worked out).
pub fn rewrite_index(rows: &[ScoreRow]) -> Result<(), String> {
    let index = index_path().ok_or("no data folder")?;
    let text: String = rows.iter().map(ScoreRow::line).collect();
    let tmp = index.with_extension("tsv.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &index).map_err(|e| e.to_string())?;
    crate::store::with(|s| s.replace_scores(rows));
    Ok(())
}

/// Moves the local plays saved as `from` to the name `to`: the index right away, their replays
/// in the background. Returns how many plays moved.
pub fn rename_player(rows: &mut [ScoreRow], from: &str, to: &str) -> Result<usize, String> {
    let files = rename_rows(rows, from, to);
    if files.is_empty() {
        return Ok(0);
    }
    rewrite_index(rows)?;
    let (from, to) = (from.to_string(), to.to_string());
    let moved = files.len();
    std::thread::spawn(move || {
        for file in files {
            let Ok(mut r) = load_replay(&file) else {
                continue;
            };
            if r.player != from {
                continue;
            }
            r.player = to.clone();
            let Ok(bytes) = r.to_json() else {
                continue;
            };
            let tmp = file.with_extension("json.tmp");
            if std::fs::write(&tmp, bytes).is_err() || std::fs::rename(&tmp, &file).is_err() {
                eprintln!("couldn't rename the player in {}", file.display());
            }
        }
    });
    Ok(moved)
}

pub fn load_replay(path: &Path) -> Result<Replay, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Replay::from_json(&bytes)
}

/// A replay game with no audio, at its start.
pub fn replay_game(
    map: &crate::beatmap::Beatmap,
    track: &std::sync::Arc<crate::audio::Track>,
    r: &Replay,
) -> crate::game::Game {
    logic::replay_game(map, track.clone(), r, &crate::game::settings())
}

/// Plays a replay through its map, silently, for everything the results screen shows that the
/// replay doesn't keep (hit errors, drumrolls, big notes) and the hit windows. None if the map
/// can't be read.
pub fn simulate(map_path: &Path, r: &Replay) -> Option<(crate::game::Stats, crate::game::Windows)> {
    let map = crate::beatmap::load(map_path).ok()?;
    Some(logic::simulate(&map, r, &crate::game::settings()))
}

/// Where online replays are kept once fetched (outside the score index; in the temporary
/// folder without a data folder).
pub fn online_replay_path(id: u64) -> Option<PathBuf> {
    let dir = dir()
        .map(|d| d.join("online"))
        .unwrap_or_else(|| std::env::temp_dir().join("taiko-rs-online-replays"));
    Some(dir.join(format!("{id}.json")))
}

/// Saves a replay fetched from the server where `online_replay_path` says.
pub fn save_online(id: u64, replay: &Replay) -> Result<PathBuf, String> {
    let path = online_replay_path(id).ok_or("no data folder")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, replay.to_json()?).map_err(|e| e.to_string())?;
    Ok(path)
}

/// The letter of a saved play (the index has no counts: only an all-GREAT play is at 100%).
fn row_grade(row: &ScoreRow) -> &'static str {
    crate::online::grade(1, u32::from(row.accuracy < 1.0), row.miss, row.accuracy)
}

/// The best letter of the plays on a map, like osu!'s song select shows (`Grades` keeps them
/// for all maps).
#[cfg(test)]
pub fn best_grade(rows: &[ScoreRow], map_hash: u64) -> Option<&'static str> {
    let rank = |g: &str| ["D", "C", "B", "A", "S", "SS"].iter().position(|l| *l == g);
    rows.iter()
        .filter(|r| r.map_hash == map_hash)
        .map(row_grade)
        .max_by_key(|g| rank(g))
}

/// Each map's best letter (`best_grade`), worked out once for all the plays: song select shows
/// one on every row, and looking each up along all the plays was a scan of them a row a frame.
/// Worked out again when the plays change (`refresh`).
#[derive(Default)]
pub struct Grades {
    /// What the plays it was worked out from come to (`fingerprint`).
    seen: Option<u64>,
    best: std::collections::HashMap<u64, &'static str>,
}

impl Grades {
    /// Follows `rows`: works the letters out again if they changed since.
    pub fn refresh(&mut self, rows: &[ScoreRow]) {
        let now = fingerprint(rows);
        if self.seen == Some(now) {
            return;
        }
        self.seen = Some(now);
        self.best.clear();
        let rank = |g: &str| ["D", "C", "B", "A", "S", "SS"].iter().position(|l| *l == g);
        for row in rows {
            let grade = row_grade(row);
            let best = self.best.entry(row.map_hash).or_insert(grade);
            if rank(grade) > rank(best) {
                *best = grade;
            }
        }
    }

    /// The best letter on the map `map_hash`, as `best_grade` has it.
    pub fn get(&self, map_hash: u64) -> Option<&'static str> {
        self.best.get(&map_hash).copied()
    }
}

/// What the plays come to, in what decides their letters: changes when one is added, taken
/// away or changed (a cheap mix, not a hash of everything).
fn fingerprint(rows: &[ScoreRow]) -> u64 {
    let mix = |h: u64, x: u64| (h.rotate_left(5) ^ x).wrapping_mul(0x517c_c1b7_2722_0a95);
    rows.iter().fold(rows.len() as u64, |h, r| {
        mix(
            mix(mix(h, r.map_hash), r.accuracy.to_bits()),
            u64::from(r.miss),
        )
    })
}

/// "3d" style age of a Unix time (for "3d ago").
pub fn age(date: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let s = now.saturating_sub(date);
    match s {
        0..=59 => tr!("now", "今", "сейчас").into(),
        60..=3599 => tr!("{}m", "{}分", "{}м"; [s / 60] []),
        3600..=86_399 => tr!("{}h", "{}時間", "{}ч"; [s / 3600] []),
        86_400..=2_591_999 => tr!("{}d", "{}日", "{}д"; [s / 86_400] []),
        _ => tr!("{}mo", "{}ヶ月", "{}мес"; [s / 2_592_000] []),
    }
}

#[cfg(test)]
mod grade_tests {
    use super::*;

    fn row(map_hash: u64, accuracy: f64, miss: u32) -> ScoreRow {
        ScoreRow {
            map_hash,
            date: 0,
            score: 0,
            accuracy,
            max_combo: 0,
            miss,
            rate: 1.0,
            player: String::new(),
            file: PathBuf::new(),
            mods: String::new(),
            pp: None,
        }
    }

    #[test]
    fn the_letters_kept_for_all_maps_are_the_ones_looked_up_and_follow_the_plays() {
        let mut rows = vec![
            row(1, 0.80, 9),
            row(1, 0.97, 0),
            row(2, 0.70, 30),
            row(3, 1.0, 0),
        ];
        let mut grades = Grades::default();
        grades.refresh(&rows);
        for hash in [1, 2, 3, 4] {
            assert_eq!(grades.get(hash), best_grade(&rows, hash), "map {hash}");
        }
        // A better play comes in: its letter shows.
        rows.push(row(2, 1.0, 0));
        grades.refresh(&rows);
        assert_eq!(grades.get(2), best_grade(&rows, 2));
        assert_eq!(grades.get(2), Some("SS"));
        // A play deleted: it goes with it.
        rows.retain(|r| r.map_hash != 3);
        grades.refresh(&rows);
        assert_eq!(grades.get(3), None);
    }
}
