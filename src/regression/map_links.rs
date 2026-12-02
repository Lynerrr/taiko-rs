use super::{flows, harness::*, maps};
use crate::{screens::download::Download, *};

fn library(songs: &Songs) -> Vec<Entry> {
    let mut entries = songs.entries();
    for (index, entry) in entries.iter_mut().enumerate() {
        entry.meta.set_id = Some(7100 + index as u32);
    }
    entries
}

fn assert_selected(state: &State, path: &Path) {
    assert!(state.scene.is_select());
    assert_eq!(state.library[state.select.selected().unwrap()].path, path);
    assert!(state.set_link.is_none());
    assert!(state.downloads.is_empty());
}

/// A set downloading from a chat's `/np` card is followed in the chat, and let go once done.
#[test]
fn a_set_being_downloaded_is_followed_by_the_chats_np_cards() {
    let songs = Songs::new("np-fetching", &[maps::basics()]);
    let mut state = state_with(config(), library(&songs));
    let (tx, rx) = std::sync::mpsc::channel();
    state.downloads.push(download::Job {
        set: download::SetInfo {
            id: 4242,
            ..Default::default()
        },
        done: std::sync::Arc::new(30.into()),
        total: std::sync::Arc::new(100.into()),
        rx,
        maps: Vec::new(),
        update: false,
        cancel: Default::default(),
        old_version: Default::default(),
    });
    state.poll_downloads();
    assert_eq!(state.social.fetching.get(&4242), Some(&Some(0.3)));
    drop(tx);
    state.poll_downloads();
    assert!(state.social.fetching.is_empty(), "ended: Open again");
}

#[test]
fn startup_map_link_waits_for_the_library_before_checking_installed_maps() {
    let songs = Songs::new("link-startup", &[maps::basics(), maps::stream()]);
    let mut state = state_with(config(), library(&songs));
    assert!(state.installed_sets().is_empty());
    state.open_link(link::Link::OsuSet(7101));
    state.poll_set_link();
    assert!(matches!(
        state.set_link.as_ref().unwrap().stage,
        SetLinkStage::Local
    ));
    let mut now = Instant::now();
    assert!(wait_for(&mut state, &mut now, |s| s.set_link.is_none()));
    assert_selected(&state, &songs.paths[1]);
    assert_eq!(
        state.select.rows().len(),
        2,
        "the rest of the library stays visible"
    );
    assert!(state.installed_sets().contains(&7101));
}

#[test]
fn installed_map_links_select_the_map_offline_even_when_search_hides_it() {
    let songs = Songs::new("link-running", &[maps::basics(), maps::stream()]);
    let mut state = state_with(config(), library(&songs));
    ready(&mut state, &mut Instant::now());
    state.select.filter = "no matching song".into();
    state.select.refilter(&state.library);
    assert!(state.select.rows().is_empty());
    state.open_link(link::Link::OsuSet(7101));
    state.poll_set_link();
    assert_selected(&state, &songs.paths[1]);
    assert_eq!(state.select.filter, "no matching song");
}

#[test]
fn installed_map_links_wait_until_gameplay_finishes() {
    let songs = Songs::new("link-playing", &[maps::basics(), maps::stream()]);
    let mut state = state_with(config(), library(&songs));
    let mut now = Instant::now();
    ready(&mut state, &mut now);
    flows::start_selected(&mut state, &mut now);
    state.open_link(link::Link::OsuSet(7101));
    state.poll_set_link();
    assert!(state.scene.plays_song());
    assert!(matches!(
        state.set_link.as_ref().unwrap().stage,
        SetLinkStage::Local
    ));
    state.scene = SongSelect::scene();
    state.poll_set_link();
    assert_selected(&state, &songs.paths[1]);
}

#[test]
fn custom_map_links_wait_for_local_ids_and_keep_osu_ids_separate() {
    let songs = Songs::new("link-custom", &[maps::basics(), maps::stream()]);
    let mut state = state_with(config(), library(&songs));
    ready(&mut state, &mut Instant::now());
    state.select.custom_folder.clear();
    let (sender, receiver) = mpsc::channel();
    state.custom_call = Job::from_receiver(receiver);
    state.open_link(link::Link::CustomSet(7100));
    state.poll_set_link();
    assert!(matches!(
        state.set_link.as_ref().unwrap().stage,
        SetLinkStage::Local
    ));
    sender
        .send((
            [(songs.paths[1].parent().unwrap().to_path_buf(), 7100)].into(),
            Vec::new(),
            None,
        ))
        .unwrap();
    state.poll_custom(Instant::now());
    state.poll_set_link();
    assert_selected(&state, &songs.paths[1]);
    state.open_link(link::Link::OsuSet(7100));
    state.poll_set_link();
    assert_selected(&state, &songs.paths[0]);
}

#[test]
fn startup_custom_map_link_uses_the_existing_offline_manifest_lookup() {
    let songs = Songs::new("link-custom-startup", &[maps::basics(), maps::stream()]);
    library::add_own_root(&songs.dir);
    std::fs::write(
        songs.paths[1].parent().unwrap().join(custom::SIDECAR),
        br#"{"id":8100}"#,
    )
    .unwrap();
    let mut state = state_with(config(), songs.entries());
    state.open_link(link::Link::CustomSet(8100));
    let mut now = Instant::now();
    assert!(wait_for(&mut state, &mut now, |s| s.set_link.is_none()));
    assert_selected(&state, &songs.paths[1]);
    assert_eq!(state.select.rows().len(), 2);
}

#[test]
fn installed_sets_cache_tracks_library_replacements_and_additions() {
    let songs = Songs::new("link-cache", &[maps::basics(), maps::stream()]);
    let mut entries = library(&songs);
    let added = entries.pop().unwrap();
    let mut state = state_with(config(), entries);
    ready(&mut state, &mut Instant::now());
    assert!(!state.installed_sets().contains(&7101));
    state.append_maps(vec![added]);
    assert!(state.installed_sets().contains(&7101));
    state.use_library(Vec::new(), None);
    assert!(state.installed_sets().is_empty());
}

fn remote_reply(state: &mut State, id: u32) {
    let (sender, receiver) = mpsc::channel();
    sender
        .send(Ok(Some(download::SetInfo {
            id,
            title: "Linked map".into(),
            ..Default::default()
        })))
        .unwrap();
    state.set_link = Some(SetLink {
        custom: false,
        id,
        stage: SetLinkStage::Remote(Job::from_receiver(receiver)),
    });
    state.poll_set_link();
}

#[test]
fn missing_or_deleted_map_links_open_download_without_starting_a_download() {
    let songs = Songs::new("link-missing", &[maps::basics()]);
    let mut state = state_with(config(), library(&songs));
    ready(&mut state, &mut Instant::now());
    for id in [9999, 7100] {
        state.select.gone.insert(songs.paths[0].clone());
        assert!(!state.linked_set_here(false, id));
        remote_reply(&mut state, id);
        assert!(state.scene.screen_is::<Download>());
        assert!(state.set_link.is_none());
        assert!(state.downloads.is_empty());
    }
}

#[test]
fn a_map_installed_while_fetching_opens_in_song_select() {
    let songs = Songs::new("link-fetching", &[maps::basics()]);
    let mut state = state_with(config(), library(&songs));
    ready(&mut state, &mut Instant::now());
    remote_reply(&mut state, 7100);
    assert_selected(&state, &songs.paths[0]);
}
