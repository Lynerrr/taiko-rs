//! The player's data in `taiko.db` (`store.rs`): each kind written and read back the same,
//! through a real file that is closed and opened again, as the game will between launches.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::scores::ScoreRow;
use crate::store::{self, Store};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("taiko-rs-store-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn row(replays: &Path, n: u64, pp: Option<f64>) -> ScoreRow {
    ScoreRow {
        // The top bit set: hashes are u64s, SQLite's integers i64s.
        map_hash: 0xF00D_0000_0000_0000 | n,
        date: 1_700_000_000 + n,
        score: 1_000_000 - n * 1000,
        accuracy: 0.987_654_321,
        max_combo: 400 + n as u32,
        miss: n as u32,
        rate: 1.5,
        player: format!("Player {n} ✓"),
        file: replays.join(format!("{}-{:016x}.json", 1_700_000_000 + n, n)),
        mods: if n.is_multiple_of(2) {
            "HDHR".into()
        } else {
            String::new()
        },
        pp,
    }
}

#[test]
fn opening_the_database_waits_for_a_brief_lock_before_setting_wal() {
    use std::{sync::mpsc, time::Duration};
    let dir = temp_dir("open-wal-lock");
    let path = dir.join(store::FILE);
    let writer = rusqlite::Connection::open(&path).unwrap();
    writer
        .execute_batch("CREATE TABLE legacy (value INTEGER); BEGIN EXCLUSIVE")
        .unwrap();
    let (started, ready) = mpsc::channel();
    let (completed, result) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        started.send(()).unwrap();
        completed.send(Store::open(&path).map(drop)).unwrap();
    });
    ready.recv().unwrap();
    let before_release = result.recv_timeout(Duration::from_millis(150));
    writer.execute_batch("ROLLBACK").unwrap();
    drop(writer);
    worker.join().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        matches!(before_release, Err(mpsc::RecvTimeoutError::Timeout)),
        "{before_release:?}"
    );
    result.recv().unwrap().unwrap();
}

#[test]
fn everything_written_reads_back_the_same_after_reopening() {
    let dir = temp_dir("roundtrip");
    let path = dir.join(store::FILE);
    let replays = dir.join("replays");

    let rows = vec![
        row(&replays, 3, Some(312.34)),
        row(&replays, 1, None),
        row(&replays, 2, Some(0.0)),
    ];
    let plays: HashMap<PathBuf, u64> = [
        (PathBuf::from("/songs/1 a/a [x].osu"), 1_700_000_100),
        (PathBuf::from("C:\\Songs\\2 б\\б [y].osu"), 1_700_000_200),
    ]
    .into();
    let offsets: HashMap<u64, f64> = [(u64::MAX, -12.5), (7, 3.0), (0, 0.25)].into();
    let skins_off: HashSet<String> = ["1 a".into(), "4 d (tab\tin name)".into()].into();
    let favourites: HashSet<String> = ["1 a/audio.mp3".into(), "2 б/song.ogg".into()].into();

    {
        let mut s = Store::open(&path).unwrap();
        assert_eq!(s.version().unwrap(), store::VERSION);
        s.add_score(&rows[0]).unwrap();
        s.add_score(&rows[1]).unwrap();
        s.add_score(&rows[2]).unwrap();
        for (p, &at) in &plays {
            s.add_play(p, at).unwrap();
            // An earlier play of the same map doesn't make it older.
            s.add_play(p, at - 50).unwrap();
        }
        s.replace_map_offsets(&offsets).unwrap();
        s.replace_map_skins_off(&skins_off).unwrap();
        s.replace_favourites(&favourites).unwrap();
    }

    let mut s = Store::open(&path).unwrap();
    assert_eq!(
        s.scores(&replays).unwrap(),
        rows,
        "scores, in the order they were added"
    );
    assert_eq!(s.plays().unwrap(), plays);
    assert_eq!(s.map_offsets().unwrap(), offsets);
    assert_eq!(s.map_skins_off().unwrap(), skins_off);
    assert_eq!(s.favourites().unwrap(), favourites);

    // Written whole: what's left out is gone, nothing else changes.
    let fewer = vec![rows[2].clone(), rows[0].clone()];
    s.replace_scores(&fewer).unwrap();
    s.replace_map_offsets(&[(7, -1.0)].into()).unwrap();
    s.replace_favourites(&HashSet::new()).unwrap();
    drop(s);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.scores(&replays).unwrap(), fewer);
    assert_eq!(s.map_offsets().unwrap(), [(7, -1.0)].into());
    assert!(s.favourites().unwrap().is_empty());
    assert_eq!(s.map_skins_off().unwrap(), skins_off);
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_deleted_maps_plays_are_forgotten_and_the_rest_stay() {
    let mut s = Store::in_memory().unwrap();
    let (gone, kept) = (
        PathBuf::from("/songs/1 a/a [x].osu"),
        PathBuf::from("/songs/1 a/a [y].osu"),
    );
    s.add_play(&gone, 10).unwrap();
    s.add_play(&kept, 20).unwrap();
    s.forget_plays(std::slice::from_ref(&gone)).unwrap();
    assert_eq!(s.plays().unwrap(), [(kept, 20)].into());
    // Again, or a map never played: nothing to forget, no error.
    s.forget_plays(&[gone, PathBuf::from("/never/played.osu")])
        .unwrap();
}

/// Hiding maps from song select was taken out: a database that holds hidden maps from before
/// opens as ever, and the rest of what it holds reads the same.
#[test]
fn a_database_with_maps_hidden_before_opens_and_reads_the_same() {
    let dir = temp_dir("old-hidden");
    let path = dir.join(store::FILE);
    let play = PathBuf::from("/songs/1 a/a [x].osu");
    {
        let s = Store::open(&path).unwrap();
        s.add_play(&play, 7).unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute(
            "INSERT INTO hidden (kind, path) VALUES ('song', '/songs/1 a'), ('map', '/songs/1 a/a [x].osu')",
            [],
        )
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    assert_eq!(s.version().unwrap(), store::VERSION);
    assert_eq!(s.plays().unwrap(), [(play, 7)].into());
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scores_read_from_another_folder_point_into_it() {
    // The data folder can move (settings): replays are found by name in the new one.
    let s = Store::in_memory().unwrap();
    s.add_score(&row(Path::new("/old/replays"), 1, None))
        .unwrap();
    let moved = s.scores(Path::new("/new/replays")).unwrap();
    assert_eq!(
        moved[0].file,
        Path::new("/new/replays").join(row(Path::new(""), 1, None).file)
    );
}

#[test]
fn a_local_score_saved_while_the_database_is_busy_recovers_once_on_startup() {
    use crate::{config, scores};
    let dir = temp_dir("recover-busy-score");
    config::set_data_folder(Some(dir.clone()));
    let replay = super::gameplay::replay(Vec::new(), &[], scores::new_version());
    let replays = dir.join(scores::REPLAYS);
    let (store, _) = store::open_in(&dir, 1).unwrap();
    let writer = rusqlite::Connection::open(dir.join(store::FILE)).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let saved = scores::save(&replay, Some(90.0)).unwrap();
    assert!(
        store.add_score(&saved).is_err(),
        "the score can't reach the database yet"
    );
    assert!(store.scores(&replays).unwrap().is_empty());
    drop(writer);
    drop(store);
    let (reopened, _) = crate::store::open_in(&dir, 2).unwrap();
    assert_eq!(reopened.scores(&replays).unwrap(), vec![saved.clone()]);
    drop(reopened);
    let (reopened, _) = crate::store::open_in(&dir, 3).unwrap();
    assert_eq!(reopened.scores(&replays).unwrap(), vec![saved]);
    drop(reopened);
    config::set_data_folder(None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_local_replays_of_the_same_map_in_one_second_keep_distinct_files() {
    use crate::{config, scores};
    let dir = temp_dir("replay-names");
    config::set_data_folder(Some(dir.clone()));
    let mut replay = super::gameplay::replay(Vec::new(), &[], scores::new_version());
    replay.score = 100;
    let first = scores::save(&replay, None).unwrap();
    replay.score = 200;
    let second = scores::save(&replay, None).unwrap();
    assert_ne!(first.file, second.file);
    assert_eq!(scores::load_replay(&first.file).unwrap().score, 100);
    assert_eq!(scores::load_replay(&second.file).unwrap().score, 200);
    assert_eq!(scores::load_index(), vec![first, second]);
    config::set_data_folder(None);
    std::fs::remove_dir_all(&dir).unwrap();
}

// Bringing the old files in (`store::import`).

use crate::store::import::{self, Files};

/// The old files of a player who has used the game for a while, the way they look on disk:
/// a line from before pp, a line from before mods, garbage, and a last line cut short by a
/// crash while it was being written.
fn old_files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let replays = dir.join("replays");
    std::fs::create_dir_all(&replays).unwrap();
    // Two of the three plays still have their replay.
    std::fs::write(replays.join("1700000001-00000000000000aa.json"), "{}").unwrap();
    std::fs::write(replays.join("1700000003-f00d0000000000cc.json"), "{}").unwrap();
    let files: Vec<(PathBuf, &[u8])> = vec![
        (
            replays.join("scores.tsv"),
            b"00000000000000aa\t1700000001\t912345\t0.981234\t512\t3\t1.00\tPlayer\t1700000001-00000000000000aa.json\tHDHR\t312.45\n\
              00000000000000bb\t1700000002\t500000\t0.900000\t100\t20\t1.50\tPlayer\t1700000002-00000000000000bb.json\n\
              not a score line\n\
              f00d0000000000cc\t1700000003\t1000000\t1.000000\t800\t0\t0.75\t\xd0\x98\xd0\xb3\xd1\x80\xd0\xbe\xd0\xba\t1700000003-f00d0000000000cc.json\t\t\n\
              00000000000000dd\t17000",
        ),
        (
            dir.join("plays.tsv"),
            b"1700000100\t/songs/1 a/a [x].osu\n1700000300\t/songs/2 b/b [y].osu\n\
              1700000200\t/songs/1 a/a [x].osu\nbroken\n",
        ),
        (
            dir.join("hidden.tsv"),
            b"song\t/songs/3 c\nmap\t/songs/2 b/b [hard].osu\nsomething else\n",
        ),
        (
            dir.join("map_offsets_osu.tsv"),
            b"00000000000000aa\t-12.5\nffffffffffffffff\t4\nzz\t1\n",
        ),
        (dir.join("map_skins_off.txt"), b"1 a\n\n3 c\n"),
        (
            dir.join("favourite-songs.txt"),
            b"1 a/audio.mp3\n2 b/song.ogg\n",
        ),
    ];
    for (path, bytes) in &files {
        std::fs::write(path, bytes).unwrap();
    }
    files.into_iter().map(|(p, b)| (p, b.to_vec())).collect()
}

/// What the game read from `old_files`.
fn expected(dir: &Path) -> Files {
    let replays = dir.join("replays");
    let score =
        |hash: u64, n: u64, score, accuracy, combo, miss, rate, player: &str, mods: &str, pp| {
            ScoreRow {
                map_hash: hash,
                date: 1_700_000_000 + n,
                score,
                accuracy,
                max_combo: combo,
                miss,
                rate,
                player: player.into(),
                file: replays.join(format!("{}-{hash:016x}.json", 1_700_000_000 + n)),
                mods: mods.into(),
                pp,
            }
        };
    Files {
        scores: vec![
            score(
                0xaa,
                1,
                912_345,
                0.981_234,
                512,
                3,
                1.0,
                "Player",
                "HDHR",
                Some(312.45),
            ),
            score(0xbb, 2, 500_000, 0.9, 100, 20, 1.5, "Player", "", None),
            score(
                0xf00d_0000_0000_00cc,
                3,
                1_000_000,
                1.0,
                800,
                0,
                0.75,
                "Игрок",
                "",
                None,
            ),
        ],
        plays: [
            (PathBuf::from("/songs/1 a/a [x].osu"), 1_700_000_200),
            (PathBuf::from("/songs/2 b/b [y].osu"), 1_700_000_300),
        ]
        .into(),
        map_offsets: [(0xaa, -12.5), (u64::MAX, 4.0)].into(),
        map_skins_off: ["1 a".into(), "3 c".into()].into(),
        favourites: ["1 a/audio.mp3".into(), "2 b/song.ogg".into()].into(),
    }
}

/// Every file in `dir`, with its contents.
fn snapshot_dir(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push((p.clone(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn the_old_files_come_in_once_and_read_back_as_the_game_read_them() {
    let data_dir = temp_dir("import");
    let files = old_files(&data_dir);
    let before = snapshot_dir(&data_dir);
    let db = temp_dir("import-db").join(store::FILE);

    let mut s = Store::open(&db).unwrap();
    assert!(!import::imported(&s).unwrap());
    assert_eq!(import::read_files(&data_dir).unwrap(), expected(&data_dir));
    assert!(import::import(&mut s, &data_dir, 1_700_001_000).unwrap());
    drop(s);

    // The next launch: the database alone holds the same as the files did.
    let s = Store::open(&db).unwrap();
    assert!(import::imported(&s).unwrap());
    let back = import::read_store(&s, &data_dir.join("replays")).unwrap();
    assert_eq!(back, expected(&data_dir));
    // Song select's leaderboard: the plays whose replay is there, as `scores::load_index` gave.
    let shown: Vec<u64> = back
        .scores
        .iter()
        .filter(|r| r.file.is_file())
        .map(|r| r.map_hash)
        .collect();
    assert_eq!(shown, [0xaa, 0xf00d_0000_0000_00cc]);
    assert_eq!(
        s.meta(import::IMPORTED).unwrap().as_deref(),
        Some("1700001000")
    );

    // The files weren't touched, and nothing was added next to them.
    assert_eq!(snapshot_dir(&data_dir), before);
    assert_eq!(files.len(), 6);
    drop(s);
    let _ = std::fs::remove_dir_all(&data_dir);
    let _ = std::fs::remove_dir_all(db.parent().unwrap());
}

#[test]
fn a_second_launch_doesnt_bring_the_files_in_again() {
    let data_dir = temp_dir("import-twice");
    old_files(&data_dir);
    let db = temp_dir("import-twice-db").join(store::FILE);
    let mut s = Store::open(&db).unwrap();
    assert!(import::import(&mut s, &data_dir, 1).unwrap());
    // Played on since: in the database.
    s.add_play(Path::new("/songs/9 new/n.osu"), 1_700_009_000)
        .unwrap();
    drop(s);
    // Meanwhile an older build wrote to the old files.
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(data_dir.join("plays.tsv"))
        .unwrap();
    std::io::Write::write_all(&mut f, b"1700005000\t/songs/8 old/o.osu\n").unwrap();
    std::fs::write(data_dir.join("favourite-songs.txt"), "").unwrap();
    drop(f);

    let mut s = Store::open(&db).unwrap();
    assert!(
        !import::import(&mut s, &data_dir, 2).unwrap(),
        "imported again"
    );
    let plays = s.plays().unwrap();
    assert!(plays.contains_key(Path::new("/songs/9 new/n.osu")));
    assert!(!plays.contains_key(Path::new("/songs/8 old/o.osu")));
    assert_eq!(s.favourites().unwrap(), expected(&data_dir).favourites);
    assert_eq!(s.meta(import::IMPORTED).unwrap().as_deref(), Some("1"));
    drop(s);
    let _ = std::fs::remove_dir_all(&data_dir);
    let _ = std::fs::remove_dir_all(db.parent().unwrap());
}

/// Hidden maps were taken out: their old file is left alone, whatever it holds, and doesn't
/// stand in the way of the rest.
#[test]
fn an_old_hidden_maps_file_is_left_out_of_the_import() {
    let data_dir = temp_dir("import-hidden");
    old_files(&data_dir);
    std::fs::write(data_dir.join("hidden.tsv"), b"song\t/songs/\xff\xfe\n").unwrap();
    let mut s = Store::in_memory().unwrap();
    assert!(import::import(&mut s, &data_dir, 3).unwrap());
    let back = import::read_store(&s, &data_dir.join("replays")).unwrap();
    assert_eq!(back, expected(&data_dir));
    assert_eq!(
        std::fs::read(data_dir.join("hidden.tsv")).unwrap(),
        b"song\t/songs/\xff\xfe\n",
        "the file stays as it was"
    );
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[test]
fn a_file_that_cant_be_read_stops_the_import_and_keeps_nothing() {
    let data_dir = temp_dir("import-bad");
    old_files(&data_dir);
    // Not text: the game took it for no favourites; the import doesn't guess.
    std::fs::write(data_dir.join("favourite-songs.txt"), b"1 a/\xff\xfe\n").unwrap();
    let before = snapshot_dir(&data_dir);
    let db = temp_dir("import-bad-db").join(store::FILE);

    let mut s = Store::open(&db).unwrap();
    let e = import::import(&mut s, &data_dir, 1).unwrap_err();
    assert!(e.contains("favourite-songs.txt"), "{e}");
    assert!(!import::imported(&s).unwrap());
    assert_eq!(
        import::read_store(&s, &data_dir.join("replays")).unwrap(),
        Files::default()
    );
    assert_eq!(snapshot_dir(&data_dir), before, "the files were touched");
    drop(s);

    // Mended: the next launch brings everything in.
    std::fs::write(data_dir.join("favourite-songs.txt"), "3 c/song.ogg\n").unwrap();
    let mut s = Store::open(&db).unwrap();
    assert!(import::import(&mut s, &data_dir, 2).unwrap());
    let back = import::read_store(&s, &data_dir.join("replays")).unwrap();
    assert_eq!(back.scores, expected(&data_dir).scores);
    assert_eq!(back.favourites, ["3 c/song.ogg".to_string()].into());
    drop(s);
    let _ = std::fs::remove_dir_all(&data_dir);
    let _ = std::fs::remove_dir_all(db.parent().unwrap());
}

#[test]
fn a_player_without_old_files_starts_with_an_empty_database() {
    let data_dir = temp_dir("import-none");
    let mut s = Store::in_memory().unwrap();
    assert!(import::import(&mut s, &data_dir, 5).unwrap());
    assert!(import::imported(&s).unwrap());
    assert_eq!(
        import::read_store(&s, &data_dir.join("replays")).unwrap(),
        Files::default()
    );
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[test]
fn offsets_from_before_osus_sign_come_in_turned_round() {
    let data_dir = temp_dir("import-old-sign");
    std::fs::write(data_dir.join("map_offsets.tsv"), "00000000000000aa\t10\n").unwrap();
    let mut s = Store::in_memory().unwrap();
    assert!(import::import(&mut s, &data_dir, 1).unwrap());
    assert_eq!(s.map_offsets().unwrap(), [(0xaa, -10.0)].into());
    // As read; the game's own reader renames that file, the import leaves it.
    assert!(data_dir.join("map_offsets.tsv").is_file());
    let _ = std::fs::remove_dir_all(&data_dir);
}

// A launch of the game (`store::open_in`, what `store::with` opens).

#[test]
fn the_first_launch_after_the_update_brings_the_files_in_and_later_ones_read_the_database() {
    let data_dir = temp_dir("launch");
    old_files(&data_dir);
    let before = snapshot_dir(&data_dir);

    let (s, imported) = store::open_in(&data_dir, 10).unwrap();
    assert!(imported);
    // Played on: the database has it.
    let replays = data_dir.join("replays");
    let new = row(&replays, 7, Some(100.0));
    s.add_score(&new).unwrap();
    drop(s);

    let (s, imported) = store::open_in(&data_dir, 20).unwrap();
    assert!(!imported, "brought in again");
    let mut scores = expected(&data_dir).scores;
    scores.push(new);
    assert_eq!(s.scores(&replays).unwrap(), scores);
    drop(s);
    // The old files are as they were; the database sits next to them.
    let after = snapshot_dir(&data_dir);
    let old: Vec<_> = after
        .iter()
        .filter(|(p, _)| {
            !p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("taiko.db")
        })
        .cloned()
        .collect();
    assert_eq!(old, before);
    assert!(data_dir.join(store::FILE).is_file());
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[test]
fn a_launch_that_cant_bring_the_files_in_keeps_to_them_and_tries_again_next_time() {
    let data_dir = temp_dir("launch-bad");
    old_files(&data_dir);
    std::fs::write(data_dir.join("map_skins_off.txt"), b"\xff\n").unwrap();
    let e = store::open_in(&data_dir, 1).err().expect("opened");
    assert!(e.contains("map_skins_off.txt"), "{e}");
    std::fs::write(data_dir.join("map_skins_off.txt"), "1 a\n").unwrap();
    let (s, imported) = store::open_in(&data_dir, 2).unwrap();
    assert!(imported);
    assert_eq!(s.map_skins_off().unwrap(), ["1 a".to_string()].into());
    drop(s);
    let _ = std::fs::remove_dir_all(&data_dir);
}

#[test]
fn the_database_moves_with_the_data_folder() {
    let root = temp_dir("move");
    let (from, to) = (root.join("old"), root.join("new"));
    std::fs::create_dir_all(&from).unwrap();
    let (s, _) = store::open_in(&from, 1).unwrap();
    s.add_play(Path::new("/songs/1 a/a.osu"), 5).unwrap();
    drop(s);
    let (done, total) = Default::default();
    crate::config::move_data(Some(&from), Some(&to), &done, &total).unwrap();
    assert!(!from.join(store::FILE).exists());
    let (s, imported) = store::open_in(&to, 2).unwrap();
    assert!(!imported, "the moved database lost its mark");
    assert_eq!(
        s.plays().unwrap(),
        [(PathBuf::from("/songs/1 a/a.osu"), 5)].into()
    );
    drop(s);
    let _ = std::fs::remove_dir_all(&root);
}

// Each set's status on osu! (`setstatus::Cache` in the database).

#[test]
fn set_statuses_come_in_from_their_file_once_and_new_answers_are_kept() {
    use crate::setstatus::{Cache, MISSING};
    let dir = temp_dir("set-status");
    let db = dir.join(store::FILE);
    let file = "1\tranked\t100\n2\tpending\t200\nbroken line\n3\tmissing\t300\n";

    let mut s = Store::open(&db).unwrap();
    let mut c = Cache::load_from(&mut s, || Some(file.into())).unwrap();
    assert_eq!(
        (c.status(1), c.status(2), c.status(3)),
        (Some("ranked"), Some("pending"), None)
    );
    // Asked again: only the new answers are written.
    c.put(2, "qualified", 1000);
    c.put(4, MISSING, 1000);
    c.save_to(&mut s).unwrap();
    drop(s);

    // The next start: from the database; the file isn't read again.
    let mut s = Store::open(&db).unwrap();
    let c = Cache::load_from(&mut s, || panic!("read the file again")).unwrap();
    assert_eq!(
        (c.status(1), c.status(2), c.status(4)),
        (Some("ranked"), Some("qualified"), None)
    );
    assert!(!c.due(1, 200) && !c.due(4, 1000 + 86_400));
    let mut all: Vec<(u32, &str)> = c.iter().collect();
    all.sort();
    assert_eq!(
        all,
        [(1, "ranked"), (2, "qualified"), (3, MISSING), (4, MISSING)]
    );
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_set_status_file_the_database_starts_empty() {
    let mut s = Store::in_memory().unwrap();
    let c = crate::setstatus::Cache::load_from(&mut s, || None).unwrap();
    assert_eq!(c.iter().count(), 0);
    assert!(c.due(1, 0));
}
