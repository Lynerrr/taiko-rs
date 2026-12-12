use super::harness::{config, state_with};
use crate::{Entry, State, layout_tests::entry};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) fn assert_indices(state: &mut State) {
    let mut sets = HashMap::new();
    let mut folders = HashMap::new();
    let mut ordered = Vec::new();
    let mut own = Vec::new();
    let mut installed = HashSet::new();
    for (i, map) in state.library.iter().enumerate() {
        if let Some(id) = map.set_id() {
            sets.entry(id).or_insert_with(Vec::new).push(i);
            if !state.select.gone.contains(&map.path) {
                installed.insert(id);
            }
        }
        if let Some(dir) = map.path.parent() {
            folders
                .entry(dir.as_os_str().to_owned())
                .or_insert_with(Vec::new)
                .push(i);
            if !ordered.iter().any(|path| path == dir) {
                ordered.push(dir.to_path_buf());
            }
            if map.is_own() && !own.iter().any(|path| path == dir) {
                own.push(dir.to_path_buf());
            }
        }
    }
    assert_eq!(state.installed_sets(), &installed);
    state.ensure_library_indices();
    state.library_indices.assert_membership(&sets, &folders);
    assert_eq!(*state.library_indices.folders(), ordered);
    assert_eq!(*state.library_indices.own_folders(), own);
}

#[test]
fn unchanged_lookups_reuse_folder_lists_and_installed_sets() {
    let mut state = state_with(config(), vec![entry(123, 0, false)]);
    state.poll_scan();
    assert_indices(&mut state);
    let folders = state.library_indices.folders();
    state.ensure_library_indices();
    assert!(Arc::ptr_eq(&folders, &state.library_indices.folders()));
    assert!(state.library_indices.installed_cached());
}

#[test]
fn renaming_then_appending_keeps_the_original_slot_and_indexes_both_difficulties() {
    let first = entry(123, 0, false);
    let old = first.path.clone();
    let new = entry(456, 0, false).path;
    let mut state = state_with(config(), vec![first]);
    state.poll_scan();
    assert_indices(&mut state);
    assert!(state.installed_sets().contains(&123));
    state.map_renamed(&old, new.clone());
    state.append_maps(vec![entry(456, 1, false)]);
    assert_eq!(state.library[0].path, new);
    assert_indices(&mut state);
    assert_eq!(state.library_indices.set_entries(456), [0, 1]);

    state.map_renamed(&new, old);
    assert_indices(&mut state);
    assert_eq!(state.library_indices.set_entries(456), [1]);
}

#[test]
fn appending_custom_difficulties_keeps_one_folder_and_no_osu_set() {
    let mut state = state_with(config(), vec![entry(123, 0, false)]);
    state.poll_scan();
    assert_indices(&mut state);
    let folder = state.custom_dir.join("456 Song");
    for diff in 0..2 {
        let map = Entry::new(
            folder.join(format!("{diff}.osu")),
            entry(456, diff, false).meta,
        );
        state.append_maps(vec![map]);
        assert_indices(&mut state);
    }
    assert_eq!(*state.library_indices.own_folders(), [folder]);
    assert!(!state.installed_sets().contains(&456));
}

#[test]
fn a_rescan_outside_song_select_keeps_slots_but_forgets_missing_sets() {
    let mut state = state_with(config(), vec![entry(123, 0, false), entry(456, 0, false)]);
    state.poll_scan();
    state.open_settings();
    assert_indices(&mut state);
    state.check_library(vec![entry(456, 0, false)], None);
    assert_eq!(state.library.len(), 2);
    assert!(state.select.gone.contains(&state.library[0].path));
    assert_indices(&mut state);
}

#[test]
fn download_draw_after_append_keeps_visible_sets_installed() {
    let mut state = state_with(config(), vec![entry(123, 0, false)]);
    state.poll_scan();
    state.open_download();
    assert!(state.installed_sets().contains(&123));
    state.append_maps(vec![entry(456, 0, false)]);
    super::harness::frame(&mut state, std::time::Instant::now());
    assert_indices(&mut state);
}

#[test]
fn appending_preserves_outstanding_folder_snapshots_and_existing_members() {
    let mut state = state_with(config(), vec![entry(123, 0, false)]);
    state.poll_scan();
    assert_indices(&mut state);
    let first = state.library_indices.folders();
    let own = state.library_indices.own_folders();
    let original = state.library_indices.set_entries(123).as_ptr();
    let folder = state.custom_dir.join("789 Song");
    let custom = Entry::new(folder.join("map.osu"), entry(789, 0, false).meta);
    state.append_maps(vec![entry(456, 0, false), custom]);
    assert_indices(&mut state);
    assert_eq!(state.library_indices.set_entries(123).as_ptr(), original);
    assert_eq!(
        *first,
        [state.library[0].path.parent().unwrap().to_path_buf()]
    );
    assert!(own.is_empty());
    assert_eq!(*state.library_indices.own_folders(), [folder]);
}

fn startup() -> (State, std::sync::mpsc::Sender<crate::Scanned>) {
    let mut state = state_with(config(), Vec::new());
    let (tx, rx) = std::sync::mpsc::channel();
    state.scan = crate::library_refresh::LibraryScan::new(Some((rx, Arc::default())));
    (state, tx)
}

#[test]
fn startup_cache_and_disk_are_applied_on_separate_frames_without_reordering_slots() {
    use super::harness::frame;
    use crate::Scanned;
    use std::time::{Duration, Instant};

    let (mut state, tx) = startup();
    let maps = || vec![entry(123, 0, false), entry(456, 0, false)];
    tx.send(Scanned::Cached(maps())).unwrap();
    let mut disk = maps();
    disk.reverse();
    disk.push(entry(789, 0, false));
    tx.send(Scanned::Done(disk)).unwrap();

    let now = Instant::now();
    frame(&mut state, now);
    assert!(state.scan.is_running());
    assert_eq!(state.library.len(), 2);
    assert_indices(&mut state);
    let progress = state.scan.progress().unwrap().clone();
    state.refresh_library(true);
    assert!(Arc::ptr_eq(&progress, state.scan.progress().unwrap()));
    assert_eq!(
        state.toast.as_ref().map(|toast| toast.text.as_str()),
        Some("the songs folders are still being scanned")
    );
    state
        .select
        .select_path(&state.library, &state.library[1].path);
    assert_eq!(state.select.selected(), Some(1));
    frame(&mut state, now + Duration::from_millis(16));
    assert!(!state.scan.is_running());
    assert_eq!(
        state
            .library
            .iter()
            .filter_map(Entry::set_id)
            .collect::<Vec<_>>(),
        [123, 456, 789]
    );
    assert_eq!(state.select.selected(), Some(1));
    assert_indices(&mut state);
}

#[test]
fn disconnected_scan_keeps_the_first_cache_and_ignores_later_cache_messages() {
    let (mut state, tx) = startup();
    for id in [123, 456] {
        tx.send(crate::Scanned::Cached(vec![entry(id, 0, false)]))
            .unwrap();
    }
    drop(tx);
    state.poll_scan();
    assert_indices(&mut state);
    let folders = state.library_indices.folders();
    state.poll_scan();
    assert!(state.scan.is_running());
    state.poll_scan();
    assert!(!state.scan.is_running());
    assert_eq!(state.library[0].set_id(), Some(123));
    assert_indices(&mut state);
    assert!(Arc::ptr_eq(&folders, &state.library_indices.folders()));
}

#[test]
fn disconnect_before_any_result_finishes_startup_with_an_empty_list() {
    let (mut state, tx) = startup();
    state.use_library(vec![entry(123, 0, false)], None);
    assert_indices(&mut state);
    drop(tx);
    state.poll_scan();
    assert!(!state.scan.is_running());
    assert!(state.library.is_empty());
    assert!(state.select.scanning.is_none());
    assert_indices(&mut state);
}
