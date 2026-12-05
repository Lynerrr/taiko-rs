//! The player's own data in one SQLite database, `taiko.db` in the data folder: local scores,
//! when each map was last played, each map's own offset, the maps whose skin is
//! off and the music player's favourites. These used to be text files of their own next to
//! config.txt; `config.txt` itself stays a text file (players edit it by hand) and so do the
//! replays (the database keeps their file names).
//!
//! This is the only module that writes SQL. Each kind of data is read whole and written either
//! a row at a time (a new score, a play) or whole (the rest, as their files were), so the code
//! around it keeps its in-memory sets and maps as before.
//!
//! The schema's versions are the `store/N.sql` files, applied in order and counted in SQLite's
//! `user_version`. A database from a newer build (a higher version than this build knows) is
//! not touched: `open` refuses it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use crate::collections::{Collection, MapRef, Source};
use crate::scores::ScoreRow;

pub mod import;

/// The database's file name in the data folder.
pub const FILE: &str = "taiko.db";

/// The schema, one script per version; version N is `MIGRATIONS[N - 1]`.
const MIGRATIONS: &[&str] = &[
    include_str!("store/1.sql"),
    include_str!("store/2.sql"),
    include_str!("store/3.sql"),
    include_str!("store/4.sql"),
];

/// The schema version this build writes.
pub const VERSION: u32 = MIGRATIONS.len() as u32;

pub struct Store {
    conn: Connection,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// A path as the database keeps it (as the text files did: `Path::display`).
fn path_text(p: &Path) -> String {
    p.display().to_string()
}

impl Store {
    /// Opens (or makes) the database at `path` and brings its schema up to this build's.
    pub fn open(path: &Path) -> Result<Store, String> {
        let conn = Connection::open(path).map_err(err)?;
        // One writer (the game), readers never block it, and a crash loses at most the last
        // write rather than corrupting the file.
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(err)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(err)?;
        Store::start(conn)
    }

    /// A database in memory only, for tests.
    #[cfg(test)]
    pub fn in_memory() -> Result<Store, String> {
        Store::start(Connection::open_in_memory().map_err(err)?)
    }

    fn start(conn: Connection) -> Result<Store, String> {
        conn.busy_timeout(std::time::Duration::from_secs(2))
            .map_err(err)?;
        // A deleted collection takes its maps with it.
        conn.pragma_update(None, "foreign_keys", true)
            .map_err(err)?;
        let mut store = Store { conn };
        store.upgrade()?;
        Ok(store)
    }

    /// The schema version the file is at.
    pub fn version(&self) -> Result<u32, String> {
        self.conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(err)
    }

    /// Applies the versions the file doesn't have yet, each in its own transaction.
    fn upgrade(&mut self) -> Result<(), String> {
        let at = self.version()?;
        if at > VERSION {
            return Err(format!(
                "{FILE} is from a newer version of taiko.rs (schema {at}, this one knows {VERSION})"
            ));
        }
        for (i, script) in MIGRATIONS.iter().enumerate().skip(at as usize) {
            let tx = self.conn.transaction().map_err(err)?;
            tx.execute_batch(script).map_err(err)?;
            tx.pragma_update(None, "user_version", i as u32 + 1)
                .map_err(err)?;
            tx.commit().map_err(err)?;
        }
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>, String> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .map_err(err)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                [key, value],
            )
            .map(drop)
            .map_err(err)
    }

    /// Runs `f` in one transaction: all of its writes land, or none do.
    pub fn transaction<T>(
        &mut self,
        f: impl FnOnce(&Store) -> Result<T, String>,
    ) -> Result<T, String> {
        self.conn.execute_batch("BEGIN IMMEDIATE").map_err(err)?;
        match f(self) {
            Ok(v) => {
                self.conn.execute_batch("COMMIT").map_err(err)?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    pub(crate) fn clears(&self) -> Result<HashMap<u64, crate::clears::Lamp>, String> {
        let mut query = self
            .conn
            .prepare("SELECT map_hash, lamp FROM clears")
            .map_err(err)?;
        let rows = query
            .query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, u8>(1)?)))
            .map_err(err)?;
        let mut best = HashMap::new();
        for row in rows {
            let (hash, value) = row.map_err(err)?;
            if let Some(lamp) = crate::clears::Lamp::from_value(value) {
                best.insert(hash, lamp);
            }
        }
        Ok(best)
    }

    pub(crate) fn add_clear(&self, hash: u64, lamp: crate::clears::Lamp) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO clears (map_hash, lamp) VALUES (?1, ?2)
             ON CONFLICT (map_hash) DO UPDATE SET lamp = MAX(clears.lamp, excluded.lamp)",
                params![hash as i64, lamp as u8],
            )
            .map(drop)
            .map_err(err)
    }

    // Scores.

    /// Every local score, oldest first, each replay file in `replays`.
    pub fn scores(&self, replays: &Path) -> Result<Vec<ScoreRow>, String> {
        let mut q = self
            .conn
            .prepare(
                "SELECT map_hash, date, score, accuracy, max_combo, miss, rate, player, replay,
                        mods, pp
                 FROM scores ORDER BY id",
            )
            .map_err(err)?;
        let rows = q
            .query_map([], |r| {
                Ok(ScoreRow {
                    map_hash: r.get::<_, i64>(0)? as u64,
                    date: r.get::<_, i64>(1)? as u64,
                    score: r.get::<_, i64>(2)? as u64,
                    accuracy: r.get(3)?,
                    max_combo: r.get(4)?,
                    miss: r.get(5)?,
                    rate: r.get(6)?,
                    player: r.get(7)?,
                    file: replays.join(r.get::<_, String>(8)?),
                    mods: r.get(9)?,
                    pp: r.get(10)?,
                })
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn add_score(&self, row: &ScoreRow) -> Result<(), String> {
        self.insert_score(row, false)
    }

    pub(crate) fn add_score_if_missing(&self, row: &ScoreRow) -> Result<(), String> {
        self.insert_score(row, true)
    }

    fn insert_score(&self, row: &ScoreRow, recovering: bool) -> Result<(), String> {
        let replay = row
            .file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.conn
            .execute(
                "INSERT INTO scores (map_hash, date, score, accuracy, max_combo, miss, rate,
                                     player, replay, mods, pp)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11
                 WHERE NOT ?12 OR NOT EXISTS (SELECT 1 FROM scores WHERE replay = ?9)",
                params![
                    row.map_hash as i64,
                    row.date as i64,
                    row.score as i64,
                    row.accuracy,
                    row.max_combo,
                    row.miss,
                    row.rate,
                    row.player,
                    replay,
                    row.mods,
                    row.pp,
                    recovering,
                ],
            )
            .map(drop)
            .map_err(err)
    }

    /// Replaces every score with `rows`, in their order.
    pub fn replace_scores(&mut self, rows: &[ScoreRow]) -> Result<(), String> {
        self.transaction(|s| s.write_scores(rows))
    }

    /// `replace_scores` inside a transaction already open.
    pub(crate) fn write_scores(&self, rows: &[ScoreRow]) -> Result<(), String> {
        self.conn.execute("DELETE FROM scores", []).map_err(err)?;
        rows.iter().try_for_each(|r| self.add_score(r))
    }

    // Plays.

    /// When each map was last played, by its path.
    pub fn plays(&self) -> Result<HashMap<PathBuf, u64>, String> {
        let mut q = self
            .conn
            .prepare("SELECT path, last_played FROM plays")
            .map_err(err)?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    PathBuf::from(r.get::<_, String>(0)?),
                    r.get::<_, i64>(1)? as u64,
                ))
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// Notes that the map at `path` was played at `at` (a later time than one kept wins).
    pub fn add_play(&self, path: &Path, at: u64) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO plays (path, last_played) VALUES (?1, ?2)
                 ON CONFLICT (path) DO UPDATE SET last_played = max(last_played, excluded.last_played)",
                params![path_text(path), at as i64],
            )
            .map(drop)
            .map_err(err)
    }

    /// Forgets when the maps at `paths` were played (they were deleted).
    pub fn forget_plays(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        self.transaction(|s| {
            let mut q = s
                .conn
                .prepare("DELETE FROM plays WHERE path = ?1")
                .map_err(err)?;
            for p in paths {
                q.execute(params![path_text(p)]).map_err(err)?;
            }
            Ok(())
        })
    }

    /// The plays of maps whose folder moved (each `(from, to)`) follow them.
    pub fn move_plays(&mut self, moves: &[(PathBuf, PathBuf)]) -> Result<(), String> {
        let plays = self.plays()?;
        self.transaction(|s| {
            for (path, &at) in &plays {
                let Some(new) = moves
                    .iter()
                    .find_map(|(from, to)| Some(to.join(path.strip_prefix(from).ok()?)))
                else {
                    continue;
                };
                s.conn
                    .execute(
                        "DELETE FROM plays WHERE path = ?1",
                        params![path_text(path)],
                    )
                    .map_err(err)?;
                s.add_play(&new, at)?;
            }
            Ok(())
        })
    }

    /// Replaces every play with `plays` (inside a transaction already open).
    pub(crate) fn write_plays(&self, plays: &HashMap<PathBuf, u64>) -> Result<(), String> {
        self.conn.execute("DELETE FROM plays", []).map_err(err)?;
        plays.iter().try_for_each(|(p, &at)| self.add_play(p, at))
    }

    // Each map's own offset.

    pub fn map_offsets(&self) -> Result<HashMap<u64, f64>, String> {
        let mut q = self
            .conn
            .prepare("SELECT map_hash, offset_ms FROM map_offsets")
            .map_err(err)?;
        let rows = q
            .query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn replace_map_offsets(&mut self, offsets: &HashMap<u64, f64>) -> Result<(), String> {
        self.transaction(|s| s.write_map_offsets(offsets))
    }

    pub(crate) fn write_map_offsets(&self, offsets: &HashMap<u64, f64>) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM map_offsets", [])
            .map_err(err)?;
        let mut q = self
            .conn
            .prepare("INSERT INTO map_offsets (map_hash, offset_ms) VALUES (?1, ?2)")
            .map_err(err)?;
        for (&h, &ms) in offsets {
            q.execute(params![h as i64, ms]).map_err(err)?;
        }
        Ok(())
    }

    // Sets of names: the map folders whose skin is off, the favourite songs.

    fn names(&self, table: Names) -> Result<HashSet<String>, String> {
        let (t, c) = table.sql();
        let mut q = self
            .conn
            .prepare(&format!("SELECT {c} FROM {t}"))
            .map_err(err)?;
        let rows = q.query_map([], |r| r.get(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    fn replace_names(&mut self, table: Names, names: &HashSet<String>) -> Result<(), String> {
        self.transaction(|s| s.write_names(table, names))
    }

    pub(crate) fn write_names(&self, table: Names, names: &HashSet<String>) -> Result<(), String> {
        let (t, c) = table.sql();
        self.conn
            .execute(&format!("DELETE FROM {t}"), [])
            .map_err(err)?;
        let mut q = self
            .conn
            .prepare(&format!("INSERT INTO {t} ({c}) VALUES (?1)"))
            .map_err(err)?;
        for n in names {
            q.execute([n]).map_err(err)?;
        }
        Ok(())
    }

    pub fn map_skins_off(&self) -> Result<HashSet<String>, String> {
        self.names(Names::SkinsOff)
    }

    pub fn replace_map_skins_off(&mut self, folders: &HashSet<String>) -> Result<(), String> {
        self.replace_names(Names::SkinsOff, folders)
    }

    pub fn favourites(&self) -> Result<HashSet<String>, String> {
        self.names(Names::Favourites)
    }

    pub fn replace_favourites(&mut self, songs: &HashSet<String>) -> Result<(), String> {
        self.replace_names(Names::Favourites, songs)
    }
}

impl Store {
    // Each beatmap set's status on osu! (setstatus.rs).

    /// Set ID -> (status, when it was asked).
    pub fn set_statuses(&self) -> Result<HashMap<u32, (String, u64)>, String> {
        let mut q = self
            .conn
            .prepare("SELECT set_id, status, checked_at FROM set_status")
            .map_err(err)?;
        let rows = q
            .query_map([], |r| {
                Ok((r.get(0)?, (r.get(1)?, r.get::<_, i64>(2)? as u64)))
            })
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    /// Keeps these answers (set ID, status, when), replacing earlier ones, in one transaction.
    pub fn put_set_statuses<'a>(
        &mut self,
        rows: impl IntoIterator<Item = (u32, &'a str, u64)>,
    ) -> Result<(), String> {
        self.transaction(|s| {
            let mut q = s
                .conn
                .prepare(
                    "INSERT INTO set_status (set_id, status, checked_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (set_id) DO UPDATE SET status = excluded.status,
                                                        checked_at = excluded.checked_at",
                )
                .map_err(err)?;
            for (set, status, at) in rows {
                q.execute(params![set, status, at as i64]).map_err(err)?;
            }
            Ok(())
        })
    }
}

impl Store {
    // Collections (collections.rs).

    /// Every collection, the player's own first, each in its order, with its maps in theirs.
    pub fn collections(&self) -> Result<Vec<Collection>, String> {
        let mut q = self
            .conn
            .prepare(
                "SELECT id, name, source FROM collections
                 ORDER BY source = 'osu', position, id",
            )
            .map_err(err)?;
        let heads = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        let mut maps = self
            .conn
            .prepare(
                "SELECT map_md5, beatmap_id, set_id, version, folder, file FROM collection_maps
                 WHERE collection_id = ?1 ORDER BY position, added_at",
            )
            .map_err(err)?;
        let mut out = Vec::with_capacity(heads.len());
        for (id, name, source) in heads {
            // A source this build doesn't know (from a newer one) is left out, not misread.
            let Some(source) = Source::from_sql(&source) else {
                continue;
            };
            let maps = maps
                .query_map([id], |r| {
                    Ok(MapRef {
                        md5: r.get(0)?,
                        beatmap_id: r.get(1)?,
                        set_id: r.get(2)?,
                        version: r.get(3)?,
                        folder: r.get(4)?,
                        file: r.get(5)?,
                    })
                })
                .map_err(err)?
                .collect::<Result<_, _>>()
                .map_err(err)?;
            out.push(Collection { name, source, maps });
        }
        Ok(out)
    }

    /// Makes `collections` the ones from `source`, in this order (a collection kept by name
    /// keeps when it was made). Call it in a transaction.
    pub(crate) fn write_collections(
        &self,
        source: Source,
        collections: &[Collection],
        now: u64,
    ) -> Result<(), String> {
        let mut head = self
            .conn
            .prepare(
                "INSERT INTO collections (name, source, position, created_at, changed_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)
                 ON CONFLICT (source, name) DO UPDATE SET position = excluded.position,
                                                          changed_at = excluded.changed_at
                 RETURNING id",
            )
            .map_err(err)?;
        let mut map = self
            .conn
            .prepare(
                "INSERT INTO collection_maps (collection_id, map_md5, beatmap_id, set_id,
                     version, folder, file, position, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT DO NOTHING",
            )
            .map_err(err)?;
        let mut kept = Vec::with_capacity(collections.len());
        for (i, c) in collections.iter().enumerate() {
            let id: i64 = head
                .query_row(params![c.name, source.sql(), i as i64, now as i64], |r| {
                    r.get(0)
                })
                .map_err(err)?;
            // The same name twice (osu! allows it) is one collection with both lists.
            if !kept.contains(&id) {
                self.conn
                    .execute("DELETE FROM collection_maps WHERE collection_id = ?1", [id])
                    .map_err(err)?;
                kept.push(id);
            }
            for (j, m) in c.maps.iter().enumerate() {
                map.execute(params![
                    id,
                    m.md5,
                    m.beatmap_id,
                    m.set_id,
                    m.version,
                    m.folder,
                    m.file,
                    j as i64,
                    now as i64
                ])
                .map_err(err)?;
            }
        }
        let mut gone = self
            .conn
            .prepare("SELECT id FROM collections WHERE source = ?1")
            .map_err(err)?
            .query_map([source.sql()], |r| r.get::<_, i64>(0))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        gone.retain(|id| !kept.contains(id));
        for id in gone {
            self.conn
                .execute("DELETE FROM collections WHERE id = ?1", [id])
                .map_err(err)?;
        }
        Ok(())
    }
}

/// The tables that are a set of names, and their column.
#[derive(Clone, Copy)]
pub(crate) enum Names {
    SkinsOff,
    Favourites,
}

impl Names {
    fn sql(self) -> (&'static str, &'static str) {
        match self {
            Names::SkinsOff => ("map_skins_off", "folder"),
            Names::Favourites => ("favourites", "song"),
        }
    }
}

/// The player's database for this run of the game (`with`).
enum Players {
    /// Not opened yet (or closed for the data folder to move): opened on first use.
    Unopened,
    Ready(Store),
    /// None this run: tests, no data folder, or it couldn't be opened or the old files couldn't
    /// be brought in (logged). The game keeps to the old files.
    Off,
}

static PLAYERS: std::sync::Mutex<Players> = std::sync::Mutex::new(Players::Unopened);

/// Opens `taiko.db` in the data folder and brings the old files in on the first launch.
fn open_players() -> Players {
    // Tests never read or write the player's data.
    if cfg!(test) {
        return Players::Off;
    }
    let Some(dir) = crate::config::data_dir() else {
        return Players::Off;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    match open_in(&dir, now) {
        Ok((store, imported)) => {
            if imported {
                eprintln!("{FILE}: brought the old files in (they're kept as they were)");
            }
            Players::Ready(store)
        }
        Err(e) => {
            eprintln!("{FILE}: {e}; keeping to the old files");
            Players::Off
        }
    }
}

/// What a launch does with the data folder `dir`: opens (or makes) its `taiko.db` and brings the
/// old files in unless that was done before (then `true`). An error means the game keeps to
/// the old files this run.
pub fn open_in(dir: &Path, now: u64) -> Result<(Store, bool), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut store = Store::open(&dir.join(FILE))?;
    let imported = import::import(&mut store, dir, now)
        .map_err(|e| format!("couldn't bring the old files in ({e})"))?;
    if let Err(error) = crate::scores::recover_index(&store, dir) {
        eprintln!("{FILE}: couldn't recover scores from the local index ({error})");
    }
    Ok((store, imported))
}

/// Runs `f` on the player's database. None when there's none this run (see `Players::Off`) or
/// `f` failed (logged): the caller then reads or writes the old files as before.
pub fn with<T>(f: impl FnOnce(&mut Store) -> Result<T, String>) -> Option<T> {
    let mut players = PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
    if let Players::Unopened = *players {
        *players = open_players();
    }
    let Players::Ready(store) = &mut *players else {
        return None;
    };
    f(store).inspect_err(|e| eprintln!("{FILE}: {e}")).ok()
}

/// Closes the player's database (before the data folder moves, or after it changed); the next
/// `with` opens the one in the data folder then.
pub fn close() {
    *PLAYERS.lock().unwrap_or_else(|e| e.into_inner()) = Players::Unopened;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_from_a_newer_build_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("taiko-rs-store-newer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        drop(Store::open(&path).unwrap());
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", VERSION + 1)
            .unwrap();
        drop(conn);
        let e = Store::open(&path).err().expect("opened a newer schema");
        assert!(e.contains("newer version"), "{e}");
        let conn = Connection::open(&path).unwrap();
        let v: u32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(v, VERSION + 1, "the newer file was changed");
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plays_follow_their_maps_folder_when_it_moves() {
        let mut s = Store::in_memory().unwrap();
        let (from, to) = (
            PathBuf::from("/osu/Songs/c12 A - B"),
            PathBuf::from("/data/Custom/c12 A - B"),
        );
        s.add_play(&from.join("a [Oni].osu"), 10).unwrap();
        s.add_play(Path::new("/osu/Songs/622136 C - D/x.osu"), 20)
            .unwrap();
        s.move_plays(&[(from, to.clone())]).unwrap();
        let plays = s.plays().unwrap();
        assert_eq!(plays.get(&to.join("a [Oni].osu")), Some(&10));
        assert_eq!(
            plays.get(Path::new("/osu/Songs/622136 C - D/x.osu")),
            Some(&20)
        );
        assert_eq!(plays.len(), 2);
    }

    #[test]
    fn a_failed_transaction_writes_nothing() {
        let mut s = Store::in_memory().unwrap();
        s.set_meta("a", "1").unwrap();
        let r: Result<(), String> = s.transaction(|s| {
            s.set_meta("a", "2")?;
            s.set_meta("b", "3")?;
            Err("stop".into())
        });
        assert!(r.is_err());
        assert_eq!(s.meta("a").unwrap().as_deref(), Some("1"));
        assert_eq!(s.meta("b").unwrap(), None);
    }
}
