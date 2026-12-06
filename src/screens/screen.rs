//! Screens that live outside lib.rs (docs/client-refactor-next-steps.md, S5): each one keeps
//! its own state, takes its input and draws itself, behind `Scene::Other`.
//!
//! While a screen handles something it is out of `State::scene`, so it gets the whole app to
//! act on. A `Shadow` of it holds its place meanwhile and answers every question the rest of
//! the app asks a screen as the screen itself would, so code it calls (global keys, a toast)
//! sees the same scene as before. A screen leaves by putting another scene in its place; when
//! the shadow is still there afterwards, the screen goes back.

use std::any::Any;

use crate::*;

/// What `build_frame` worked out for this frame before handling the media keys and the rest,
/// which a screen's frame uses as the `Scene` arm did.
pub(crate) struct Frame<'a> {
    pub(crate) now: Instant,
    /// `State::preview_target`.
    pub(crate) preview_target: Option<usize>,
    /// The player hosts the room and no match is on.
    pub(crate) lobby_host: bool,
    /// "Playfield 1280x720 ...": `State::playfield_label`.
    pub(crate) size_label: &'a str,
    /// The room's map being fetched or sent: `State::lobby_download_status`.
    pub(crate) lobby_download: Option<(String, Option<f32>)>,
    /// How far ahead the notes are drawn, in ms (the visual offset and the vsync lead).
    pub(crate) visual_offset: f64,
    /// The interface's parts hidden in a song.
    pub(crate) hidden: hud::Parts,
    /// The main menu is up (`State::on_menu`), as the frame began.
    pub(crate) on_menu: bool,
    /// The time since the last frame, in ms.
    pub(crate) dt: f64,
}

/// A key pressed, as a screen gets it.
#[derive(Clone, Copy)]
pub(crate) struct Key<'a> {
    pub(crate) code: KeyCode,
    pub(crate) repeat: bool,
    /// The text it types, if any.
    pub(crate) text: Option<&'a str>,
    /// When it was pressed.
    pub(crate) at: Instant,
    pub(crate) window: Option<&'a Window>,
}

pub(crate) trait Screen: Any + Send {
    /// Its name, as the tests call it (`regression::harness::scene_name`).
    #[cfg(test)]
    fn name(&self) -> &'static str;
    /// What the player is doing on it, for the status line friends see.
    fn activity(&self) -> &'static str;
    /// The same for Discord, in the player's language, and the map it is about (or nothing).
    /// None: what song select would say.
    fn presence(&self, state: &State) -> Option<(String, String)>;
    /// Its presence holds in a multiplayer room and over the menu too, which otherwise say
    /// where the player is.
    fn presence_first(&self) -> bool {
        false
    }
    /// How dark the map's background is behind it, when not the usual.
    fn background_dim(&self) -> Option<f32> {
        None
    }
    /// On a phone: it has a bar along the top, where the corner chips would sit.
    fn top_bar(&self) -> bool {
        false
    }
    /// It is part of calibrating the offset: the guide waits for it to end.
    fn calibrating(&self) -> bool {
        false
    }
    /// It shows a song, its background dimmed by the background dim setting.
    fn dims_background(&self) -> bool {
        false
    }
    /// It is a song or a replay, which leaves the main menu behind by whatever road it opened.
    fn closes_main_menu(&self) -> bool {
        false
    }
    /// On a phone: a finger drags on it as a mouse would.
    fn drags(&self) -> bool {
        false
    }
    /// The playfield area can be moved and resized on it with the mouse.
    fn area_editable(&self) -> bool {
        false
    }
    /// The wheel scales the playfield area on it, whatever the setting says.
    fn wheel_scales_area(&self) -> bool {
        false
    }
    /// It is the map editor or part of it: the friends chip replaces the edge tab, and the
    /// gameplay preset keys are its own.
    fn editor(&self) -> bool {
        false
    }
    /// In the editors' top bar, how far from the right edge the friends chip starts.
    fn chip_from_right(&self) -> Option<f32> {
        None
    }
    /// What friends see the player doing on it, when not the usual for where they are.
    fn friends_activity(&self) -> Option<online::Activity> {
        None
    }
    /// It takes every key as it is: no hotkeys on it.
    fn takes_every_key(&self) -> bool {
        false
    }
    /// A song is played or watched on it, or about to be (`State::in_song`).
    fn in_song(&self) -> bool {
        false
    }
    /// It is part of a match being played: waiting for it to start or playing it.
    fn in_match(&self) -> bool {
        false
    }
    /// The map it is about (`State::song_entry`: its offset is what -/+ and O change).
    fn map_entry(&self) -> Option<usize> {
        None
    }
    /// Where hotkeys bound to a place work on it (None: `keys::Place::Other`).
    fn key_place(&self) -> Option<keys::Place> {
        None
    }
    /// It shows its own map's background, which the song select's preview leaves be.
    fn shows_own_background(&self) -> bool {
        false
    }
    /// A score link opened now shows its score (as on song select).
    fn opens_score_links(&self) -> bool {
        false
    }
    /// The game in `State::play` is its own (`State::game`).
    fn holds_game(&self) -> bool {
        false
    }
    /// The scene it goes back to when it closes (an editor opened from the settings): a game
    /// that scene keeps stays meanwhile (`State::drop_finished_play`).
    fn back_scene(&self) -> Option<&Scene> {
        None
    }
    /// A calibration run: Some(true) the vsync compensation's, by sight.
    fn calibration(&self) -> Option<bool> {
        None
    }
    /// Someone else's play is watched on it (`State::watching`).
    fn watching(&self) -> bool {
        false
    }
    /// The library's copy of the map being watched (its offset is the one that applies).
    fn watched_map(&self) -> Option<usize> {
        None
    }
    /// A match of the room is watched on it: the room's map is the one it is about.
    fn spectating(&self) -> bool {
        false
    }
    /// A song is loaded on it to be played (`State::loading_song`).
    fn loads_song(&self) -> bool {
        false
    }
    /// A song is played on it on its own (`Scene::song_play`): its map and where the play
    /// started (None: from the start).
    fn song_play(&self) -> Option<(usize, Option<f64>)> {
        None
    }
    /// Optional practice end timestamp for a song play (`Scene::song_play_end`).
    fn song_play_end(&self) -> Option<f64> {
        None
    }
    /// It is song select itself, or the main menu over it (`Scene::is_select`).
    fn select_screen(&self) -> bool {
        false
    }
    /// It is the settings (`State::in_settings`; what they were opened over is
    /// `State::behind_settings`).
    fn settings(&self) -> bool {
        false
    }
    /// It is the room's lobby (`State::in_lobby`).
    fn room_lobby(&self) -> bool {
        false
    }
    /// It is part of a multiplayer room: the room's map is the one it is about, and losing
    /// the connection leaves it.
    fn in_room(&self) -> bool {
        false
    }
    /// It was opened over the multiplayer lobby: the lobby's map is the one it is about.
    fn over_lobby(&self) -> bool {
        false
    }
    /// It is part of song select (`State::in_song_select`): the song list's pointer, the
    /// preview panel and the map's stars work on it.
    fn song_select(&self) -> bool {
        false
    }
    /// The map it is about is song select's (its offset, the map's own skin).
    fn map_from_song_select(&self) -> bool {
        false
    }
    /// It is a tab of the top bar (songs 0, settings 1, multiplayer 2, downloads 3).
    fn tab(&self) -> Option<usize> {
        None
    }
    /// It previews remote maps (the download tab's search results) through song select's
    /// preview.
    fn previews_remote(&self) -> bool {
        false
    }
    /// The idle screen may come up over it.
    fn idle_allowed(&self) -> bool {
        false
    }
    /// The update badge and what's new sit in its corner, and the app may restart there to
    /// update.
    fn update_corner(&self) -> bool {
        false
    }
    /// The player's profile pill sits in its top right corner, without what's new or a restart
    /// to update (`update_corner` has those).
    fn account_corner(&self) -> bool {
        false
    }
    /// Which menu screen it is, for telling when the menus change (`State::menu_screen`).
    fn menu_screen(&self) -> Option<u8> {
        None
    }
    /// The gameplay preset keys are its own (a form takes them).
    fn keeps_preset_keys(&self) -> bool {
        false
    }
    /// On a phone: its lists scroll under a finger, as the wheel would.
    fn finger_scrolls(&self) -> bool {
        false
    }
    /// Settings can open over it.
    fn allows_settings(&self) -> bool {
        false
    }
    /// It covers the screen where the friends tab would go (F9 still opens the panel).
    fn covers_social_tab(&self) -> bool {
        false
    }
    /// Something on it is being typed (a name), so keys are text and Ctrl+V pastes there.
    fn typing(&self) -> bool {
        false
    }
    /// A map loads for it on another thread.
    #[cfg(test)]
    fn loading(&self) -> bool {
        false
    }
    /// A key, with the app it runs in.
    fn key(&mut self, state: &mut State, key: Key);
    /// The pointer moved to (`x`, `y`) in window pixels; Some: it took the move, and the cursor
    /// to show.
    fn pointer_moved(&mut self, _state: &mut State, _x: f64, _y: f64) -> Option<CursorIcon> {
        None
    }
    /// The left button went down or up at the pointer; true: it took the press.
    fn mouse_button(&mut self, _state: &mut State, _pressed: bool) -> bool {
        false
    }
    /// Its frame: brings it up to date and draws it over the background. Some: the
    /// scene to go to once the frame is drawn.
    fn draw(&mut self, state: &mut State, canvas: &mut Canvas, frame: &Frame) -> Option<Scene>;
}

/// Holds a screen's place while the screen handles something, answering as it would.
struct Shadow {
    #[cfg(test)]
    name: &'static str,
    activity: &'static str,
    presence: Option<(String, String)>,
    presence_first: bool,
    background_dim: Option<f32>,
    top_bar: bool,
    calibrating: bool,
    dims_background: bool,
    closes_main_menu: bool,
    drags: bool,
    area_editable: bool,
    wheel_scales_area: bool,
    covers_social_tab: bool,
    over_lobby: bool,
    in_room: bool,
    room_lobby: bool,
    settings: bool,
    watching: bool,
    watched_map: Option<usize>,
    spectating: bool,
    loads_song: bool,
    song_play: Option<(usize, Option<f64>)>,
    song_play_end: Option<f64>,
    select_screen: bool,
    holds_game: bool,
    calibration: Option<bool>,
    map_entry: Option<usize>,
    key_place: Option<keys::Place>,
    shows_own_background: bool,
    opens_score_links: bool,
    in_song: bool,
    in_match: bool,
    song_select: bool,
    map_from_song_select: bool,
    allows_settings: bool,
    tab: Option<usize>,
    previews_remote: bool,
    idle_allowed: bool,
    update_corner: bool,
    account_corner: bool,
    menu_screen: Option<u8>,
    keeps_preset_keys: bool,
    finger_scrolls: bool,
    typing: bool,
    editor: bool,
    chip_from_right: Option<f32>,
    friends_activity: Option<online::Activity>,
    takes_every_key: bool,
    #[cfg(test)]
    loading: bool,
}

impl Shadow {
    fn of(screen: &dyn Screen, state: &State) -> Shadow {
        Shadow {
            #[cfg(test)]
            name: screen.name(),
            activity: screen.activity(),
            // Read when the Discord status is checked, which is once a second.
            presence: state
                .presence_due()
                .then(|| screen.presence(state))
                .flatten(),
            presence_first: screen.presence_first(),
            background_dim: screen.background_dim(),
            top_bar: screen.top_bar(),
            calibrating: screen.calibrating(),
            dims_background: screen.dims_background(),
            closes_main_menu: screen.closes_main_menu(),
            drags: screen.drags(),
            area_editable: screen.area_editable(),
            wheel_scales_area: screen.wheel_scales_area(),
            covers_social_tab: screen.covers_social_tab(),
            over_lobby: screen.over_lobby(),
            in_room: screen.in_room(),
            room_lobby: screen.room_lobby(),
            settings: screen.settings(),
            watching: screen.watching(),
            watched_map: screen.watched_map(),
            spectating: screen.spectating(),
            loads_song: screen.loads_song(),
            song_play: screen.song_play(),
            song_play_end: screen.song_play_end(),
            select_screen: screen.select_screen(),
            holds_game: screen.holds_game(),
            calibration: screen.calibration(),
            map_entry: screen.map_entry(),
            key_place: screen.key_place(),
            shows_own_background: screen.shows_own_background(),
            opens_score_links: screen.opens_score_links(),
            in_song: screen.in_song(),
            in_match: screen.in_match(),
            song_select: screen.song_select(),
            map_from_song_select: screen.map_from_song_select(),
            allows_settings: screen.allows_settings(),
            tab: screen.tab(),
            previews_remote: screen.previews_remote(),
            idle_allowed: screen.idle_allowed(),
            update_corner: screen.update_corner(),
            account_corner: screen.account_corner(),
            menu_screen: screen.menu_screen(),
            keeps_preset_keys: screen.keeps_preset_keys(),
            finger_scrolls: screen.finger_scrolls(),
            typing: screen.typing(),
            editor: screen.editor(),
            chip_from_right: screen.chip_from_right(),
            friends_activity: screen.friends_activity(),
            takes_every_key: screen.takes_every_key(),
            #[cfg(test)]
            loading: screen.loading(),
        }
    }
}

impl Screen for Shadow {
    #[cfg(test)]
    fn name(&self) -> &'static str {
        self.name
    }
    fn activity(&self) -> &'static str {
        self.activity
    }
    fn presence(&self, _: &State) -> Option<(String, String)> {
        self.presence.clone()
    }
    fn presence_first(&self) -> bool {
        self.presence_first
    }
    fn background_dim(&self) -> Option<f32> {
        self.background_dim
    }
    fn top_bar(&self) -> bool {
        self.top_bar
    }
    fn calibrating(&self) -> bool {
        self.calibrating
    }
    fn dims_background(&self) -> bool {
        self.dims_background
    }
    fn closes_main_menu(&self) -> bool {
        self.closes_main_menu
    }
    fn drags(&self) -> bool {
        self.drags
    }
    fn area_editable(&self) -> bool {
        self.area_editable
    }
    fn wheel_scales_area(&self) -> bool {
        self.wheel_scales_area
    }
    fn covers_social_tab(&self) -> bool {
        self.covers_social_tab
    }
    fn over_lobby(&self) -> bool {
        self.over_lobby
    }
    fn in_room(&self) -> bool {
        self.in_room
    }
    fn room_lobby(&self) -> bool {
        self.room_lobby
    }
    fn settings(&self) -> bool {
        self.settings
    }
    fn watching(&self) -> bool {
        self.watching
    }
    fn watched_map(&self) -> Option<usize> {
        self.watched_map
    }
    fn spectating(&self) -> bool {
        self.spectating
    }
    fn loads_song(&self) -> bool {
        self.loads_song
    }
    fn song_play(&self) -> Option<(usize, Option<f64>)> {
        self.song_play
    }
    fn song_play_end(&self) -> Option<f64> {
        self.song_play_end
    }
    fn select_screen(&self) -> bool {
        self.select_screen
    }
    fn holds_game(&self) -> bool {
        self.holds_game
    }
    fn calibration(&self) -> Option<bool> {
        self.calibration
    }
    fn map_entry(&self) -> Option<usize> {
        self.map_entry
    }
    fn key_place(&self) -> Option<keys::Place> {
        self.key_place
    }
    fn shows_own_background(&self) -> bool {
        self.shows_own_background
    }
    fn opens_score_links(&self) -> bool {
        self.opens_score_links
    }
    fn in_song(&self) -> bool {
        self.in_song
    }
    fn in_match(&self) -> bool {
        self.in_match
    }
    fn song_select(&self) -> bool {
        self.song_select
    }
    fn map_from_song_select(&self) -> bool {
        self.map_from_song_select
    }
    fn allows_settings(&self) -> bool {
        self.allows_settings
    }
    fn tab(&self) -> Option<usize> {
        self.tab
    }
    fn previews_remote(&self) -> bool {
        self.previews_remote
    }
    fn idle_allowed(&self) -> bool {
        self.idle_allowed
    }
    fn update_corner(&self) -> bool {
        self.update_corner
    }
    fn account_corner(&self) -> bool {
        self.account_corner
    }
    fn menu_screen(&self) -> Option<u8> {
        self.menu_screen
    }
    fn keeps_preset_keys(&self) -> bool {
        self.keeps_preset_keys
    }
    fn finger_scrolls(&self) -> bool {
        self.finger_scrolls
    }
    fn typing(&self) -> bool {
        self.typing
    }
    fn editor(&self) -> bool {
        self.editor
    }
    fn chip_from_right(&self) -> Option<f32> {
        self.chip_from_right
    }
    fn friends_activity(&self) -> Option<online::Activity> {
        self.friends_activity.clone()
    }
    fn takes_every_key(&self) -> bool {
        self.takes_every_key
    }
    #[cfg(test)]
    fn loading(&self) -> bool {
        self.loading
    }
    // The screen itself has the input and the frame (`State::with_screen`).
    fn key(&mut self, _: &mut State, _: Key) {}
    fn draw(&mut self, _: &mut State, _: &mut Canvas, _: &Frame) -> Option<Scene> {
        None
    }
}

fn is_shadow(screen: &dyn Screen) -> bool {
    let any: &dyn Any = screen;
    any.is::<Shadow>()
}

/// Which screen is up, for noticing a change of screen: the variant, and for the screens
/// outside lib.rs (all `Scene::Other`) which one.
pub(crate) type SceneKind = (std::mem::Discriminant<Scene>, Option<std::any::TypeId>);

impl Scene {
    /// Which screen this is; two scenes of the same kind are the same screen.
    pub(crate) fn kind(&self) -> SceneKind {
        let screen = self.screen().map(|s| {
            let any: &dyn Any = s;
            any.type_id()
        });
        (std::mem::discriminant(self), screen)
    }

    /// A song is played on it (by the player, a replay or autoplay, on its own or in a match):
    /// a screen with its game in `State::play` that isn't a calibration run.
    pub(crate) fn plays_song(&self) -> bool {
        self.screen()
            .is_some_and(|s| s.holds_game() && s.calibration().is_none())
    }

    /// The song played on it on its own (`screens::play::PlayScreen`): its map and where the
    /// play started.
    pub(crate) fn song_play(&self) -> Option<(usize, Option<f64>)> {
        self.screen().and_then(|s| s.song_play())
    }

    /// Optional practice end timestamp for the active song play (`screens::play::PlayScreen`).
    pub(crate) fn song_play_end(&self) -> Option<f64> {
        self.screen().and_then(|s| s.song_play_end())
    }

    /// A song is played on it on its own (`screens::play::PlayScreen`).
    pub(crate) fn is_play(&self) -> bool {
        self.song_play().is_some()
    }

    /// It is song select, or the main menu over it (`screens::select::song_select`).
    pub(crate) fn is_select(&self) -> bool {
        self.screen().is_some_and(|s| s.select_screen())
    }

    /// The screen up, if it is one of those outside lib.rs.
    pub(crate) fn screen(&self) -> Option<&dyn Screen> {
        match self {
            Scene::Other(s) => Some(s.as_ref()),
        }
    }

    /// The screen up is a `T` (not a shadow holding its place).
    pub(crate) fn screen_is<T: Screen>(&self) -> bool {
        self.screen().is_some_and(|s| {
            let any: &dyn Any = s;
            any.is::<T>()
        })
    }

    /// The screen up, when it is a `T` (and not a shadow holding its place).
    pub(crate) fn screen_as<T: Screen>(&self) -> Option<&T> {
        match self {
            Scene::Other(s) => {
                let any: &dyn Any = s.as_ref();
                any.downcast_ref::<T>()
            }
        }
    }

    /// The screen up, when it is a `T` (and not a shadow holding its place).
    pub(crate) fn screen_mut<T: Screen>(&mut self) -> Option<&mut T> {
        match self {
            Scene::Other(s) => {
                let any: &mut dyn Any = s.as_mut();
                any.downcast_mut::<T>()
            }
        }
    }

    /// Takes the screen up out of the scene when it is a `T`, leaving song select in its
    /// place; None (the scene as it was) otherwise.
    pub(crate) fn take_screen<T: Screen>(&mut self) -> Option<Box<T>> {
        if !self.screen_is::<T>() {
            return None;
        }
        let Scene::Other(screen) = std::mem::replace(self, SongSelect::scene());
        let screen: Box<dyn Any> = screen;
        screen.downcast::<T>().ok()
    }
}

impl State {
    /// Runs `f` on the screen up, when it is one outside lib.rs, with the app around it; a
    /// shadow holds its place meanwhile. None when no such screen is up.
    pub(crate) fn with_screen<R>(
        &mut self,
        f: impl FnOnce(&mut dyn Screen, &mut State) -> R,
    ) -> Option<R> {
        let shadow = match &self.scene {
            Scene::Other(s) if !is_shadow(s.as_ref()) => Shadow::of(s.as_ref(), self),
            _ => return None,
        };
        let Scene::Other(mut screen) =
            std::mem::replace(&mut self.scene, Scene::Other(Box::new(shadow)));
        let out = f(screen.as_mut(), self);
        if self.scene.screen().is_some_and(is_shadow) {
            self.scene = Scene::Other(screen);
        }
        Some(out)
    }

    /// Gives a key to the screen up when it is one outside lib.rs; false when it isn't.
    pub(crate) fn screen_key(&mut self, key: Key) -> bool {
        self.with_screen(|s, state| s.key(state, key)).is_some()
    }

    /// The frame of the screen up when it is one outside lib.rs; Some: the scene to go to.
    pub(crate) fn draw_screen(&mut self, canvas: &mut Canvas, frame: &Frame) -> Option<Scene> {
        self.with_screen(|s, state| s.draw(state, canvas, frame))
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    /// The editor's front door (and the video editor, the same way) says what it is in a
    /// room as well: it was matched before the room's presence when it was a `Scene` arm.
    #[test]
    fn a_screen_that_said_itself_in_a_room_still_does() {
        let mut s = layout_tests::state();
        s.mp = Some(layout_tests::session(false));
        s.open_editor_home();
        let own = s.scene.screen().and_then(|h| h.presence(&s));
        assert!(own.is_some(), "the front door is up");
        assert_eq!(s.presence_text(), own);
    }

    /// A shadow stands in for its screen while that draws; the status it carries is read once a
    /// second, so it is only worked out on the frames that check it.
    #[test]
    fn a_shadow_works_out_its_presence_only_when_the_status_is_checked() {
        let mut s = layout_tests::state();
        s.mp = Some(layout_tests::session(false));
        s.open_editor_home();
        let own = s.scene.screen().and_then(|h| h.presence(&s));
        assert!(own.is_some(), "the front door is up");
        let shadow = |s: &State| super::Shadow::of(s.scene.screen().unwrap(), s);
        s.presence_at = None;
        assert_eq!(shadow(&s).presence, own);
        s.presence_at = Some(std::time::Instant::now());
        assert_eq!(shadow(&s).presence, None);
    }

    /// A `.tko` map's pictures come from the room's map's folder in a match, as they do when
    /// it is played alone (they were left out, only its text was drawn).
    #[test]
    fn a_match_shows_its_maps_pictures() {
        let mut s = layout_tests::state();
        s.library = vec![layout_tests::entry(0, 0, true)];
        let mut room = layout_tests::session(false);
        room.map_entry = Some(0);
        s.mp = Some(room);
        s.scene = screens::mp_play::MpPlay::scene(0, false, None, false);
        let folder = s.library[0].path.parent().map(std::path::Path::to_path_buf);
        assert!(folder.is_some());
        assert_eq!(s.picture_dir(), folder);
    }

    /// Going from one screen outside lib.rs to another is a change of screen, though both are
    /// `Scene::Other`: the new one fades in and its animations start over, as when each was a
    /// variant of its own.
    #[test]
    fn going_between_two_moved_screens_is_a_change_of_screen() {
        let mut s = layout_tests::state();
        s.cfg.animations = true;
        // The library's scan comes in on the first frame.
        let mut at = Instant::now();
        s.build_frame(&mut Canvas::default(), at, 853.3);
        s.open_layout_editor();
        for _ in 0..20 {
            at += Duration::from_millis(50);
            s.build_frame(&mut Canvas::default(), at, 853.3);
        }
        assert!(
            s.scene
                .screen_mut::<screens::layout_edit::LayoutEdit>()
                .is_some()
        );
        assert_eq!(s.screen_fade, None, "the first screen has faded in");
        s.open_hud_editor();
        at += Duration::from_millis(50);
        s.build_frame(&mut Canvas::default(), at, 853.3);
        assert!(
            s.scene
                .screen_mut::<screens::hud_editor::HudEdit>()
                .is_some()
        );
        assert_eq!(s.scene_since, at, "its animations start now");
        assert!(s.screen_fade.is_some(), "the second one fades in");
    }

    /// The screens moved out of lib.rs stay out: no `Scene` variant of their own, no state of
    /// theirs in lib.rs.
    /// Every screen moved out so far.
    const MOVED: &[&str] = &[
        "CalibrateDone",
        "VideoEdit",
        "LayoutEdit",
        "HudEdit",
        "EditorHome",
        "Preview",
        "Download",
        "MpMenu",
        "MpResults",
        "MpWait",
        "Lobby",
        "Results",
        "Settings",
        "Calibrate",
        "MpPlay",
        "Watch",
        "Spectate",
        "Loading",
        "Editor",
        "Play",
        "Select",
    ];

    #[test]
    fn moved_screens_stay_out_of_lib() {
        let lib = include_str!("../lib.rs");
        for name in MOVED {
            let variant = ["Scene::", *name].concat();
            let named: Vec<&str> = lib.lines().filter(|l| l.contains(&variant)).collect();
            assert!(named.is_empty(), "lib.rs names {variant}: {named:?}");
            // A variant with fields is declared on a line of its own (`Activity::Lobby {` is
            // another enum's).
            let field = [*name, " {"].concat();
            let declared = lib.lines().any(|l| l.trim_start().starts_with(&field));
            assert!(!declared, "lib.rs declares {field}");
        }
    }
}
