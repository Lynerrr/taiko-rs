//! Overlays draw back to front and take input front to back.

use crate::*;

/// A layer over the screens that may take a key. Not every one is a panel: the window's own
/// keys (volume, Ctrl+O) and the clipboard's sit between them, where they always have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    /// Smooth fade-out right before relaunching the binary.
    Restarting,
    /// A screenshot being shown: any key closes it.
    Shot,
    /// The launch-time update check / download gate (runs before the splash).
    StartupUpdate,
    /// The exit question.
    Quit,
    /// The crash report from the last run.
    Crash,
    /// What the main menu's heart says before it opens Boosty.
    Support,
    /// The question before a moderation action.
    Confirm,
    /// The splash: any key skips it.
    Splash,
    /// The guide's page asking for a drum key.
    GuideBinding,
    /// The guide.
    Guide,
    /// The window's own: the volume (Alt+arrows, Alt+wheel, the wheel over its notes),
    /// Ctrl+O for the settings and F12 for a screenshot.
    WindowKeys,
    /// The terms, to be agreed to.
    Terms,
    /// What's new.
    Changelog,
    /// A medal being earned: anything moves it on.
    Unlock,
    /// The medals.
    Medals,
    /// A player's profile.
    Profile,
    /// Ctrl+V and Ctrl+C.
    Clipboard,
    /// The friends overlay (F9), and the keyboard while it has it.
    Social,
    /// Song select's customization tabs.
    Customization,
    /// The mod select's question before a preset is deleted.
    PresetDeleting,
    /// The mod select's preset name being typed.
    PresetNaming,
    /// The mod select.
    ModSelect,
}

const LAYERS: [Layer; 22] = [
    Layer::Restarting,
    Layer::Shot,
    Layer::StartupUpdate,
    Layer::Splash,
    Layer::Quit,
    Layer::Crash,
    Layer::Support,
    Layer::Confirm,
    Layer::Terms,
    Layer::Changelog,
    Layer::Unlock,
    Layer::Medals,
    Layer::Profile,
    Layer::GuideBinding,
    Layer::Guide,
    Layer::WindowKeys,
    Layer::Clipboard,
    Layer::Social,
    Layer::Customization,
    Layer::PresetDeleting,
    Layer::PresetNaming,
    Layer::ModSelect,
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DrawPass {
    Mods,
    Overlays,
    Top,
}

impl Layer {
    fn draw_pass(self) -> DrawPass {
        match self {
            Self::Restarting
            | Self::Shot
            | Self::StartupUpdate
            | Self::Splash
            | Self::Quit
            | Self::Crash
            | Self::Support
            | Self::Confirm => DrawPass::Top,
            Self::Customization | Self::PresetDeleting | Self::PresetNaming | Self::ModSelect => {
                DrawPass::Mods
            }
            _ => DrawPass::Overlays,
        }
    }
}

impl State {
    pub(crate) fn draw_layers(&mut self, pass: DrawPass, canvas: &mut Canvas, now: Instant) {
        for layer in LAYERS.into_iter().rev().filter(|l| l.draw_pass() == pass) {
            self.draw_layer(layer, canvas, now);
        }
    }

    fn draw_mod_layer(&mut self, canvas: &mut Canvas, cur: usize) {
        canvas.hits.clear();
        let seed = if self.in_lobby() {
            self.mp
                .as_ref()
                .and_then(|s| s.map.as_ref())
                .and_then(|m| m.seed)
                .unwrap_or(self.cfg.random_seed)
        } else {
            self.cfg.random_seed
        };
        if mobile::active() {
            self.draw_mobile_mods(canvas, self.shown_mods());
        } else {
            ui::draw_mod_select(
                canvas,
                self.shown_mods(),
                self.cfg.favourite_mods,
                &self.cfg.mod_presets,
                self.cfg.rate,
                cur,
                seed,
            );
        }
    }

    fn draw_mod_customization(&self, canvas: &mut Canvas) {
        if self.customization_tab().is_none() {
            return;
        }
        canvas.hits.clear();
        if let Some(input) = &self.random_setup {
            let w = canvas.width;
            canvas.rect(0.0, 0.0, w, 480.0, rgba(0x000000, 0.85));
            let phone = mobile::active();
            canvas.text_centered(
                w / 2.0,
                160.0,
                14.0,
                rgba(0xffffff, 1.0),
                tr!("Random seed"),
            );
            canvas.input(
                text_input::Field::Random,
                [w / 2.0 - 180.0, 200.0, 360.0, 14.0],
                12.0,
                input,
                "",
                rgba(0xffffff, 1.0),
                false,
                true,
            );
            canvas.text_centered(
                w / 2.0,
                234.0,
                7.0,
                rgba(0x9a9ab0, 1.0),
                tr!("Same map + same seed = same colours. Retries keep the seed."),
            );
            if phone {
                // Tapping the number brings up the keyboard.
                canvas.hit(w / 2.0 - 220.0, 188.0, 440.0, 36.0, hit::Hit::TextField);
                let (bw, bh, by) = (150.0, 46.0, 280.0);
                let key = hit::Hit::Key;
                canvas.button(
                    w / 2.0 - 235.0,
                    by,
                    bw,
                    bh,
                    tr!("Apply"),
                    12.0,
                    key(KeyCode::Enter),
                    true,
                );
                canvas.button(
                    w / 2.0 - 75.0,
                    by,
                    bw,
                    bh,
                    tr!("New seed"),
                    12.0,
                    key(KeyCode::KeyR),
                    false,
                );
                canvas.button(
                    w / 2.0 + 85.0,
                    by,
                    bw,
                    bh,
                    tr!("Cancel"),
                    12.0,
                    key(KeyCode::Escape),
                    false,
                );
            } else {
                canvas.text_centered(
                    w / 2.0,
                    250.0,
                    7.0,
                    rgba(0x9a9ab0, 1.0),
                    tr!("Delete clears   R new seed   Ctrl+C / Ctrl+V copy / paste"),
                );
                canvas.button(
                    w / 2.0 - 100.0,
                    280.0,
                    90.0,
                    24.0,
                    tr!("Apply"),
                    9.0,
                    hit::Hit::Key(KeyCode::Enter),
                    true,
                );
                canvas.button(
                    w / 2.0 + 10.0,
                    280.0,
                    90.0,
                    24.0,
                    tr!("Cancel"),
                    9.0,
                    hit::Hit::Key(KeyCode::Escape),
                    false,
                );
            }
        }
        if let Some(setup) = &self.universe_setup {
            let count = multiverse::clamp_count(self.cfg.multiverse_count);
            setup.draw(
                canvas,
                &self.cfg.universes,
                count,
                &self.cfg.universe_presets,
                multiverse::first_focus(count),
            );
        }
        if let Some(setup) = &self.shapeshift_setup {
            setup.draw_panel(canvas, &self.cfg.shapeshift, game::rail_outline);
        }
        if let Some(setup) = &self.tact_setup {
            setup.draw_panel(canvas, self.cfg.tact);
        }
        if let Some(setup) = &self.od_setup {
            setup.draw_panel(canvas, self.cfg.od_override);
        }
        if let Some(tab) = self.customization_tab() {
            ui::draw_customization_tabs(canvas, &mods::customizable(self.cfg.mods), tab);
        }
    }

    fn draw_layer(&mut self, layer: Layer, canvas: &mut Canvas, now: Instant) {
        match layer {
            Layer::Restarting => self.draw_restarting(canvas, now),
            Layer::Shot => self.draw_shot_view(canvas),
            Layer::StartupUpdate => self.draw_startup_update(canvas, now),
            Layer::Splash
                if self.splash.is_some()
                    && self.startup_update.is_none()
                    && self.restarting.is_none() =>
            {
                let boot = self.boot_log();
                // Some window managers never report focus.
                let ready = self.focus_seen || self.started.elapsed() > Duration::from_secs(5);
                if let Some(s) = &mut self.splash
                    && !s.draw(canvas, now, self.audio.as_ref(), &boot, ready)
                {
                    self.splash = None;
                }
            }
            Layer::WindowKeys => {
                if !self.in_song() {
                    self.volume.hold(now);
                }
                if self.volume.visible(now) {
                    self.volume.draw(canvas, &self.cfg, now);
                } else {
                    self.volume.forget_floor();
                }
            }
            Layer::Social => {
                if self.overlay_allowed() && !self.startup_blocking() {
                    let logged_in = self.mp_menu.account.is_some();
                    let (lobby, lobby_unread) = match &self.mp {
                        Some(s) => (Some(&s.chat[..]), s.chat_unread),
                        None => (None, 0),
                    };
                    // The screen behind darkens, but not a play being watched.
                    let dim = !self.in_song() && !self.in_editor();
                    let animate = self.cfg.animations;
                    let tab = self
                        .social_tab_middle()
                        .filter(|_| logged_in)
                        .map(|to| self.social.glide_tab(to, canvas.dt_ms, animate));
                    if self.social.open {
                        social::draw(
                            canvas,
                            &self.social,
                            logged_in,
                            lobby,
                            lobby_unread,
                            dim,
                            self.in_editor(),
                            tab,
                        );
                    } else if self.social.closing().is_some() {
                        let hits = canvas.hits.len();
                        social::draw(
                            canvas,
                            &self.social,
                            logged_in,
                            lobby,
                            lobby_unread,
                            dim,
                            self.in_editor(),
                            tab,
                        );
                        canvas.hits.truncate(hits);
                    } else if let Some(middle) = tab {
                        social::draw_chip(canvas, &self.social, middle, lobby_unread);
                    }
                    if let Some(x) = self.editor_chip_x(canvas.width)
                        && logged_in
                    {
                        social::draw_editor_chip(canvas, &self.social, x, lobby_unread);
                    }
                    social::draw_notes(canvas, &self.social, self.in_editor());
                }
            }
            Layer::Guide => {
                if let Some(page) = self.guide.page.filter(|_| !self.startup_blocking()) {
                    guide::draw(canvas, page, self.guide.binding, &self.cfg);
                }
            }
            Layer::Profile => {
                if let Some(p) = &self.profile {
                    let own = self
                        .mp_menu
                        .account
                        .as_deref()
                        .is_some_and(|a| a.eq_ignore_ascii_case(&p.name));
                    let session = own.then(|| {
                        (
                            now.saturating_duration_since(self.started).as_secs_f64(),
                            self.session_play_ms / 1000.0,
                        )
                    });
                    p.draw(canvas, session);
                }
            }
            Layer::Medals => {
                if let Some(view) = &self.medals {
                    view.draw(canvas);
                }
            }
            // A frame between a song starting and `tick` taking the medal off.
            Layer::Unlock if self.in_song() => {}
            Layer::Unlock => self.unlock.draw(canvas),
            Layer::Changelog => {
                if let Some(view) = &self.changelog {
                    view.draw(canvas);
                }
            }
            Layer::Terms => {
                if self.terms_showing()
                    && let Some(view) = &self.terms
                {
                    view.draw(canvas);
                }
            }
            Layer::Crash => self.draw_crash(canvas),
            Layer::Support => {
                if let Some(note) = &mut self.support {
                    note.poll();
                }
                self.draw_support(canvas, now);
            }
            Layer::Quit => self.draw_quit(canvas, now),
            Layer::Confirm => self.draw_confirm(canvas),
            Layer::Customization if self.mod_select.is_some() => {
                self.draw_mod_customization(canvas);
            }
            Layer::PresetDeleting if self.mod_select.is_some() => {
                if let Some(k) = self.preset_deleting
                    && let Some(preset) = self.cfg.mod_presets.get(k)
                {
                    draw_preset_deleting(canvas, k, &preset.name);
                }
            }
            Layer::PresetNaming if self.mod_select.is_some() => {
                if let Some(name) = &self.preset_naming {
                    draw_preset_naming(canvas, name);
                }
            }
            Layer::ModSelect => {
                if let Some(cur) = self.mod_select {
                    self.draw_mod_layer(canvas, cur);
                }
            }
            _ => {}
        }
    }
}

impl State {
    pub(crate) fn layers_button(&mut self, pressed: bool, window: Option<&Window>) -> bool {
        LAYERS
            .into_iter()
            .any(|layer| self.layer_button(layer, pressed, window))
    }

    pub(crate) fn pointer_dialog_open(&self) -> bool {
        self.quit_asked || self.confirm.is_some() || self.crash_shown() || self.support_shown()
    }

    /// Gives the left button to `layer`; true when it took it.
    fn layer_button(&mut self, layer: Layer, pressed: bool, window: Option<&Window>) -> bool {
        match layer {
            Layer::Restarting => return self.restarting.is_some(),
            Layer::Shot => {
                if self.shot_view.is_none() {
                    return false;
                }
                if pressed {
                    self.close_shot();
                }
            }
            Layer::StartupUpdate => {
                if self.startup_update.is_none() {
                    return false;
                }
                if pressed {
                    let (vx, vy) = self.mouse_virtual();
                    if matches!(self.hit_at(vx, vy), Some(hit::Hit::Key(KeyCode::Escape))) {
                        self.skip_startup_update();
                    }
                }
            }
            Layer::Quit | Layer::Crash | Layer::Support | Layer::Terms | Layer::Changelog => {
                use KeyCode::*;
                let (visible, keys): (bool, &[KeyCode]) = match layer {
                    Layer::Quit => (self.quit_asked, &[KeyY, KeyN]),
                    Layer::Crash => (self.crash_shown(), &[KeyC, Escape]),
                    Layer::Support => (self.support_shown(), &[Enter, Escape]),
                    Layer::Terms => (self.terms_showing(), &[Enter, Escape]),
                    Layer::Changelog => (self.changelog.is_some(), &[Escape]),
                    _ => unreachable!(),
                };
                if !visible {
                    return false;
                }
                let (x, y) = self.mouse_virtual();
                if pressed
                    && let Some(hit::Hit::Key(code)) = self.hit_at(x, y)
                    && keys.contains(&code)
                {
                    self.button_key(code, window);
                }
            }
            Layer::Confirm => {
                if self.confirm.is_none() {
                    return false;
                }
                let (x, y) = self.mouse_virtual();
                if pressed && let Some(hit::Hit::Confirm(yes)) = self.hit_at(x, y) {
                    self.confirm_answer(yes);
                }
            }
            Layer::Guide => {
                if self.guide.page.is_none() {
                    return false;
                }
                let (x, y) = self.mouse_virtual();
                if pressed && let Some(hit::Hit::Guide(action)) = self.hit_at(x, y) {
                    self.click(hit::Hit::Guide(action), window);
                }
            }
            Layer::Social => {
                if !pressed || self.startup_blocking() {
                    return false;
                }
                let (vx, vy) = self.mouse_virtual();
                let width = render::VIRTUAL_HEIGHT * self.window_w / self.window_h.max(1.0);
                let [px, py, pw, ph] = social::panel_rect(width);
                let on_panel =
                    self.social.open && vx >= px && vx <= px + pw && vy >= py && vy <= py + ph;
                let on_social = matches!(
                    self.hit_at(vx, vy),
                    Some(hit::Hit::SocialToggle | hit::Hit::SocialNote(_))
                );
                if on_panel || on_social {
                    if on_panel {
                        self.social.typing = false;
                    }
                    if let Some(hit) = self.hit_at(vx, vy) {
                        self.click(hit, window);
                    }
                    return true;
                }
                if !self.social.open {
                    return false;
                }
                self.social.close();
            }
            Layer::Splash => {
                if self.startup_update.is_some() || self.restarting.is_some() {
                    return false;
                }
                let Some(s) = &mut self.splash else {
                    return false;
                };
                if pressed {
                    s.skip(Instant::now(), self.audio.as_ref(), "a left click");
                }
            }
            Layer::Unlock => {
                if !self.unlock.showing() || self.in_song() {
                    return false;
                }
                if pressed {
                    self.unlock.skip();
                }
            }
            Layer::Medals => {
                if self.medals.is_none() {
                    return false;
                }
                // Its tabs, its Back button and the unknown medals' question marks.
                if pressed {
                    let (vx, vy) = self.mouse_virtual();
                    if let Some(
                        hit
                        @ (hit::Hit::Key(_) | hit::Hit::MedalTab(_) | hit::Hit::MedalMystery(_)),
                    ) = self.hit_at(vx, vy)
                    {
                        self.click(hit, window);
                    }
                }
            }
            Layer::Profile => {
                if self.profile.is_none() {
                    return false;
                }
                // Only its buttons.
                if pressed {
                    let (vx, vy) = self.mouse_virtual();
                    if let Some(hit @ hit::Hit::Key(_)) = self.hit_at(vx, vy) {
                        self.click(hit, window);
                    }
                }
            }
            Layer::ModSelect => {
                if self.mod_select.is_none() {
                    return false;
                }
                // Only the mod select's own chips and buttons; nothing under it.
                if pressed {
                    self.mod_select_click(window);
                }
            }
            _ => return false,
        }
        true
    }

    /// A click on the mod select (or the customization tabs, or a preset being named or
    /// deleted over it): only their own chips and buttons take it.
    fn mod_select_click(&mut self, window: Option<&Window>) {
        let (vx, vy) = self.mouse_virtual();
        let hit = self.hit_at(vx, vy);
        let ours = if self.customization_tab().is_some() {
            use hit::Hit as H;
            matches!(
                hit,
                Some(
                    H::UniverseCell(..)
                        | H::UniversePreset(_)
                        | H::UniversePresetDelete(_)
                        | H::ShapeshiftCell(..)
                        | H::ShapeshiftMove(_)
                        | H::TactCell(_)
                        | H::CustomTab(_)
                        | H::Key(_)
                )
            )
        } else if self.preset_naming.is_some() || self.preset_deleting.is_some() {
            // Naming or deleting a preset: only the window's own buttons (Save or
            // Delete is Enter, Cancel or Keep is Esc) take a click.
            matches!(hit, Some(hit::Hit::Key(KeyCode::Enter | KeyCode::Escape)))
        } else {
            use hit::Hit as H;
            matches!(
                hit,
                Some(H::ModToggle(_) | H::ModPreset(_) | H::ModPresetSave | H::Key(_))
            )
        };
        if let Some(hit) = hit.filter(|_| ours) {
            self.click(hit, window);
        }
    }
}

impl State {
    pub(crate) fn layers_wheel(&mut self, notches: i32) -> bool {
        LAYERS
            .into_iter()
            .any(|layer| self.layer_wheel(layer, notches))
    }

    /// Gives the wheel to `layer`; true when it took it.
    fn layer_wheel(&mut self, layer: Layer, notches: i32) -> bool {
        match layer {
            Layer::Restarting => return self.restarting.is_some(),
            Layer::Shot => return self.shot_view.is_some(),
            Layer::StartupUpdate => return self.startup_update.is_some(),
            Layer::Splash => return self.splash.is_some(),
            Layer::Quit => return self.quit_asked,
            Layer::Crash => return self.crash_shown(),
            Layer::Support => return self.support_shown(),
            Layer::Confirm => return self.confirm.is_some(),
            Layer::Guide => return self.guide.page.is_some(),
            Layer::Profile => return self.profile.is_some(),
            Layer::Unlock => return self.unlock.showing() && !self.in_song(),
            Layer::Customization => return self.customization_tab().is_some(),
            Layer::PresetDeleting => return self.preset_deleting.is_some(),
            Layer::PresetNaming => return self.preset_naming.is_some(),
            // Alt anywhere; with the pointer moved onto one of the volume's notes, also
            // without Alt.
            Layer::WindowKeys => {
                let in_editor = !self.social.open
                    && (self.scene.screen_is::<MapEditor>()
                        || self.scene.screen_is::<EditorHome>());
                if !(self.volume.hovering(Instant::now()) || self.modifiers_alt && !in_editor) {
                    return false;
                }
                self.turn_volume(notches);
            }
            Layer::Changelog => {
                let Some(view) = &mut self.changelog else {
                    return false;
                };
                view.scroll_by(-notches * 3);
            }
            Layer::Terms => {
                if !self.terms_showing() {
                    return false;
                }
                if let Some(view) = &mut self.terms {
                    view.scroll_by(-notches * 3);
                }
            }
            Layer::Medals => {
                let Some(view) = &mut self.medals else {
                    return false;
                };
                view.wheel(notches);
            }
            Layer::Social => {
                if !self.social.open || self.modifiers_alt {
                    return false;
                }
                let (vx, vy) = self.mouse_virtual();
                let width = render::VIRTUAL_HEIGHT * self.window_w / self.window_h.max(1.0);
                let [px, py, pw, ph] = social::panel_rect(width);
                if !(vx >= px && vx <= px + pw && vy >= py && vy <= py + ph) {
                    return false;
                }
                if !self.social.scroll_admin_log(notches, Some((vx, vy))) {
                    self.social.wheel(notches, self.mp.is_some());
                }
            }
            Layer::ModSelect => {
                let Some(cur) = self.mod_select.filter(|_| !self.modifiers_alt) else {
                    return false;
                };
                self.mod_select = Some(mods::step(cur, 0, -notches));
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn top_layer_key(
        &mut self,
        code: KeyCode,
        repeat: bool,
        text: Option<&str>,
        at: Instant,
        window: Option<&Window>,
    ) -> bool {
        LAYERS
            .into_iter()
            .take_while(|l| l.draw_pass() == DrawPass::Top)
            .any(|layer| self.layer_key(layer, code, repeat, text, at, window))
    }

    pub(crate) fn layers_key(
        &mut self,
        code: KeyCode,
        repeat: bool,
        text: Option<&str>,
        at: Instant,
        window: Option<&Window>,
    ) -> bool {
        LAYERS
            .into_iter()
            .skip_while(|l| l.draw_pass() == DrawPass::Top)
            .any(|layer| self.layer_key(layer, code, repeat, text, at, window))
    }

    /// Gives a key to `layer`; true when it took it.
    fn layer_key(
        &mut self,
        layer: Layer,
        code: KeyCode,
        repeat: bool,
        text: Option<&str>,
        at: Instant,
        window: Option<&Window>,
    ) -> bool {
        match layer {
            Layer::Shot => {
                if self.shot_view.is_none() {
                    return false;
                }
                if !repeat {
                    self.close_shot();
                }
            }
            Layer::Quit => {
                if !self.quit_asked {
                    return false;
                }
                if !repeat {
                    self.quit_key(code);
                }
            }
            Layer::Crash => {
                if !self.crash_shown() {
                    return false;
                }
                if !repeat {
                    self.crash_key(code);
                }
            }
            Layer::Support => {
                if !self.support_shown() {
                    return false;
                }
                if !repeat {
                    self.support_key(code);
                }
            }
            Layer::Confirm => {
                if self.confirm.is_none() {
                    return false;
                }
                if !repeat {
                    self.confirm_key(code);
                }
            }
            Layer::Restarting => return self.restarting.is_some(),
            Layer::StartupUpdate => {
                if self.startup_update.is_none() {
                    return false;
                }
                if !repeat && code == KeyCode::Escape {
                    self.skip_startup_update();
                }
            }
            Layer::Splash => {
                if self.startup_update.is_some() || self.restarting.is_some() {
                    return false;
                }
                let Some(s) = &mut self.splash else {
                    return false;
                };
                // Any key skips the splash and does nothing else.
                if !repeat {
                    s.skip(at, self.audio.as_ref(), &format!("key {code:?}"));
                }
            }
            Layer::GuideBinding => {
                let Some(slot) = self.guide.binding.filter(|_| self.guide.page.is_some()) else {
                    return false;
                };
                let modifier = matches!(
                    code,
                    KeyCode::ShiftLeft
                        | KeyCode::ShiftRight
                        | KeyCode::ControlLeft
                        | KeyCode::ControlRight
                        | KeyCode::AltLeft
                        | KeyCode::AltRight
                        | KeyCode::SuperLeft
                        | KeyCode::SuperRight
                );
                if repeat || modifier {
                    return true;
                }
                self.guide.binding = None;
                if code != KeyCode::Escape && self.bind_drum_key(slot, code) {
                    self.cfg.save();
                }
            }
            Layer::Guide => {
                if self.guide.page.is_none() {
                    return false;
                }
                match code {
                    KeyCode::Enter
                    | KeyCode::NumpadEnter
                    | KeyCode::Space
                    | KeyCode::ArrowRight => self.guide_action(guide::Action::Next),
                    KeyCode::ArrowLeft | KeyCode::Backspace => {
                        self.guide_action(guide::Action::Back)
                    }
                    KeyCode::Escape => self.guide_action(guide::Action::Close),
                    KeyCode::KeyC if self.guide.page == Some(guide::OFFSET_PAGE) => {
                        self.guide_action(guide::Action::Calibrate)
                    }
                    KeyCode::Digit1 | KeyCode::Digit2 | KeyCode::Digit3 | KeyCode::Digit4
                        if self.guide.page == Some(0) =>
                    {
                        let slot = [
                            KeyCode::Digit1,
                            KeyCode::Digit2,
                            KeyCode::Digit3,
                            KeyCode::Digit4,
                        ]
                        .iter()
                        .position(|&k| k == code);
                        self.guide.binding = slot;
                    }
                    _ => {}
                }
            }
            Layer::WindowKeys => return self.window_key(code, repeat),
            Layer::Terms => {
                if !self.terms_showing() {
                    return false;
                }
                let scrolls = matches!(
                    code,
                    KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::PageUp | KeyCode::PageDown
                );
                // A held key doesn't answer: Enter held from the form mustn't agree.
                if (!repeat || scrolls)
                    && let Some(answer) = self.terms.as_mut().and_then(|v| v.key(code))
                {
                    self.terms_answer(answer);
                }
            }
            Layer::Changelog => {
                let Some(view) = &mut self.changelog else {
                    return false;
                };
                if (!repeat
                    || matches!(
                        code,
                        KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::PageUp | KeyCode::PageDown
                    ))
                    && view.key(code)
                {
                    self.changelog = None;
                }
            }
            Layer::Unlock => {
                // A drum key in a song is the play's, whatever is still up.
                if !self.unlock.showing() || self.in_song() {
                    return false;
                }
                self.unlock.skip();
            }
            Layer::Medals => {
                let Some(view) = &mut self.medals else {
                    return false;
                };
                match code {
                    KeyCode::Escape | KeyCode::Backspace => self.medals = None,
                    KeyCode::ArrowLeft => view.step_tab(-1),
                    KeyCode::ArrowRight | KeyCode::Tab => view.step_tab(1),
                    KeyCode::ArrowUp => view.wheel(1),
                    KeyCode::ArrowDown => view.wheel(-1),
                    KeyCode::PageUp => view.wheel(5),
                    KeyCode::PageDown => view.wheel(-5),
                    _ => {}
                }
            }
            Layer::Profile => {
                if self.profile.is_none() {
                    return false;
                }
                // A profile is over everything: any of these closes it, the rest do nothing.
                if matches!(
                    code,
                    KeyCode::Escape | KeyCode::Backspace | KeyCode::Enter | KeyCode::NumpadEnter
                ) {
                    self.profile = None;
                } else if code == KeyCode::KeyM {
                    let name = self.profile.take().map(|p| p.name);
                    self.open_medals(name);
                } else if code == KeyCode::KeyB
                    && let Some(p) = &self.profile
                {
                    let url = profile_url(&p.name);
                    if !open_url(&url) {
                        self.toast(url);
                    }
                }
            }
            Layer::Clipboard => return self.clipboard_key(code, repeat, at, window),
            Layer::Social => return self.social_layer_key(code, repeat, text, window),
            Layer::Customization => {
                if self.customization_tab().is_none() {
                    return false;
                }
                self.customization_key(code, text, repeat);
            }
            Layer::PresetDeleting => {
                if self.mod_select.is_none() || self.preset_deleting.is_none() {
                    return false;
                }
                self.preset_deleting_key(code);
            }
            Layer::PresetNaming => {
                if self.mod_select.is_none() || self.preset_naming.is_none() {
                    return false;
                }
                self.preset_naming_key(code, text);
            }
            Layer::ModSelect => {
                if self.mod_select.is_none() {
                    return false;
                }
                if !repeat
                    || matches!(
                        code,
                        KeyCode::ArrowUp
                            | KeyCode::ArrowDown
                            | KeyCode::ArrowLeft
                            | KeyCode::ArrowRight
                    )
                {
                    self.mod_select_key(code);
                }
            }
        }
        true
    }

    /// Alt+Left/Right picks what the volume turns, Alt+Up/Down turns it (held, it keeps
    /// turning), Ctrl+O opens the settings; being typed or bound, they are just keys.
    fn window_key(&mut self, code: KeyCode, repeat: bool) -> bool {
        let free = self.settings_ui.binding.is_none() && self.settings_ui.editing.is_none();
        if !free {
            return false;
        }
        if self.modifiers_alt
            && !self.modifiers_ctrl
            && matches!(code, KeyCode::ArrowLeft | KeyCode::ArrowRight)
        {
            self.volume.pick_next(
                if code == KeyCode::ArrowLeft { -1 } else { 1 },
                Instant::now(),
            );
            return true;
        }
        if self.modifiers_alt
            && !self.modifiers_ctrl
            && matches!(code, KeyCode::ArrowUp | KeyCode::ArrowDown)
        {
            self.turn_volume(if code == KeyCode::ArrowUp { 1 } else { -1 });
            return true;
        }
        if code == KeyCode::KeyO
            && self.modifiers_ctrl
            && !self.modifiers_shift
            && !self.modifiers_alt
        {
            if !repeat {
                self.settings_anywhere();
            }
            return true;
        }
        // The screenshot, over the panels too (the mod select, its customization, a profile):
        // they take every key, and they're what a player wants to show. A drum key stays one.
        if code == KeyCode::F12 && !self.cfg.keys.contains(&code) {
            if !repeat {
                self.screenshot_due = true;
            }
            return true;
        }
        false
    }

    /// Ctrl+V types the clipboard's text into whatever takes text here; Ctrl+C copies what's
    /// being typed, else what's picked.
    fn clipboard_key(
        &mut self,
        code: KeyCode,
        repeat: bool,
        at: Instant,
        window: Option<&Window>,
    ) -> bool {
        if self.modifiers_ctrl && code == KeyCode::KeyV && self.takes_text() {
            if !repeat {
                let text = clipboard::get()
                    .map(|t| clipboard::one_line(&t))
                    .unwrap_or_default();
                if !text.is_empty() {
                    self.modifiers_ctrl = false;
                    self.key_inner(KeyCode::KeyV, false, Some(&text), at, window);
                    self.modifiers_ctrl = true;
                }
            }
            return true;
        }
        if self.modifiers_ctrl
            && code == KeyCode::KeyC
            && !repeat
            && let Some(text) = self.copy_text()
        {
            if clipboard::set(&text) {
                self.toast(tr!("copied: {text}"; text));
            } else {
                self.toast(tr!("no clipboard to copy to").into());
            }
            return true;
        }
        false
    }

    /// The friends overlay: F9 anywhere outside songs; while open it takes the keyboard
    /// (function keys still work).
    fn social_layer_key(
        &mut self,
        code: KeyCode,
        repeat: bool,
        text: Option<&str>,
        window: Option<&Window>,
    ) -> bool {
        if code == KeyCode::F9 && !repeat {
            self.toggle_social();
            return true;
        }
        if self.social.open && !self.social_keys() && code == KeyCode::Escape {
            self.social_key(code, text);
            return true;
        }
        if self.social_keys() {
            let function_key = matches!(
                code,
                KeyCode::F1
                    | KeyCode::F2
                    | KeyCode::F3
                    | KeyCode::F4
                    | KeyCode::F5
                    | KeyCode::F6
                    | KeyCode::F7
                    | KeyCode::F8
                    | KeyCode::F10
                    | KeyCode::F11
                    | KeyCode::F12
            );
            if !(function_key && self.handle_global_key(code, window)) {
                self.social_key(code, text);
            }
            return true;
        }
        false
    }
}

/// The guide's own actions, wherever they come from (its keys, its buttons).
impl State {
    pub(crate) fn guide_action(&mut self, action: guide::Action) {
        let Some(page) = self.guide.page else { return };
        self.guide.binding = None;
        let pages = guide::sequence(&self.cfg);
        let at = pages.iter().position(|&p| p == page);
        let next = at.and_then(|k| pages.get(k + 1)).copied();
        let closing =
            action == guide::Action::Close || (action == guide::Action::Next && next.is_none());
        match action {
            // A new player doesn't leave without the page that says to calibrate.
            _ if closing && !self.cfg.guide_seen && !self.guide.read[guide::OFFSET_PAGE] => {
                self.guide.page = Some(guide::OFFSET_PAGE)
            }
            guide::Action::Bind(slot) => self.guide.binding = Some(slot),
            guide::Action::Back => {
                let back = at.and_then(|k| k.checked_sub(1)).map(|k| pages[k]);
                self.guide.page = Some(back.unwrap_or(page));
            }
            guide::Action::Next => self.guide.page = next,
            guide::Action::Close => self.guide.page = None,
            guide::Action::Page(d) => self.guide.page = Some(pages.get(d).copied().unwrap_or(page)),
            guide::Action::Calibrate => {
                self.guide.page = None;
                self.guide.after = Some(next.unwrap_or(page));
                self.start_calibration_as(false);
            }
        }
        // Once closed, it doesn't come up by itself again.
        if self.guide.page.is_none() && !self.cfg.guide_seen {
            self.cfg.guide_seen = true;
            self.cfg.save();
        }
    }

    /// A page counts as read once it is on screen, the splash out of the way.
    pub(crate) fn tick_guide(&mut self) {
        if let Some(p) = self.guide.page.filter(|_| !self.startup_blocking()) {
            self.guide.read[p] = true;
        }
    }
}

/// The exit question and the last run's crash report.
impl State {
    /// The crash question is up: after the splash, over everything but the exit question.
    pub(crate) fn crash_shown(&self) -> bool {
        self.crash.is_some() && !self.startup_blocking() && !self.quit_asked
    }
    /// A key while "taiko.rs crashed last time" is up: copy the report, or not.
    pub(crate) fn crash_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Enter
            | KeyCode::NumpadEnter
            | KeyCode::KeyC
            | KeyCode::Digit1
            | KeyCode::Numpad1 => {
                let Some(report) = self.crash.take() else {
                    return;
                };
                let text = if clipboard::set(&report) {
                    tr!(
                        "crash log copied: paste it in #bugs on Discord",
                        "クラッシュログをコピーしました: Discordの#bugsに貼ってください",
                        "лог краша скопирован: вставьте его в #bugs в Discord"
                    )
                } else {
                    tr!(
                        "couldn't copy it: send crash.log from the game's data folder",
                        "コピーできませんでした: データフォルダのcrash.logを送ってください",
                        "не удалось скопировать: пришлите crash.log из папки данных игры"
                    )
                };
                self.toast = Some(Toast::new(text.into(), Duration::from_secs(6)));
            }
            KeyCode::Escape | KeyCode::Backspace | KeyCode::Digit2 | KeyCode::Numpad2 => {
                self.crash = None
            }
            _ => {}
        }
    }
    /// "taiko.rs crashed last time": the report to copy and send in.
    pub(crate) fn draw_crash(&self, c: &mut Canvas) {
        if !self.crash_shown() {
            return;
        }
        let w = c.width;
        c.hit(0.0, 0.0, w, render::VIRTUAL_HEIGHT, hit::Hit::Overlay);
        c.rect(0.0, 0.0, w, render::VIRTUAL_HEIGHT, rgba(0x000000, 0.6));
        let (bw, bh) = (380.0f32.min(w - 32.0), 132.0);
        let (x, y) = ((w - bw) / 2.0, (render::VIRTUAL_HEIGHT - bh) / 2.0);
        style::modal_frame(c, [x, y, bw, bh], accent());
        c.text_centered(
            w / 2.0,
            y + 18.0,
            12.0,
            rgba(0xffffff, 1.0),
            tr!(
                "taiko.rs crashed last time",
                "前回taiko.rsがクラッシュしました",
                "taiko.rs вылетел в прошлый раз"
            ),
        );
        let room = bw - 32.0;
        let lines = if self.crash_sent {
            [
                tr!(
                    "Its report went to the developers by itself.",
                    "レポートは自動で開発者に送られました。",
                    "Отчёт уже ушёл разработчикам сам."
                ),
                tr!(
                    "To say what you were doing, paste the log in #bugs.",
                    "何をしていたか伝えるには、ログを#bugsに貼ってください。",
                    "Чтобы рассказать, что вы делали, вставьте лог в #bugs."
                ),
            ]
        } else {
            [
                tr!(
                    "Copy the crash log and paste it in #bugs",
                    "クラッシュログをコピーして",
                    "Скопируйте лог краша и вставьте его"
                ),
                tr!(
                    "on the taiko.rs Discord, so it gets fixed.",
                    "Discordの#bugsに貼ってください。",
                    "в #bugs в Discord taiko.rs, чтобы мы починили."
                ),
            ]
        };
        for (k, line) in lines.iter().enumerate() {
            let size = Canvas::fit_size(8.0, 6.5, room, line);
            c.text_centered(
                w / 2.0,
                y + 42.0 + 13.0 * k as f32,
                size,
                rgba(0xc8c8d8, 1.0),
                &Canvas::fit(size, room, line),
            );
        }
        let gap = 10.0;
        let button = (bw - 36.0 - gap) / 2.0;
        let copy = tr!(
            "1. Copy log  (Enter)",
            "1. コピー  (Enter)",
            "1. Копировать  (Enter)"
        );
        let close = tr!("2. Close  (Esc)", "2. 閉じる  (Esc)", "2. Закрыть  (Esc)");
        c.button(
            x + 18.0,
            y + 88.0,
            button,
            26.0,
            copy,
            9.0,
            hit::Hit::Key(KeyCode::KeyC),
            true,
        );
        c.button(
            x + 18.0 + button + gap,
            y + 88.0,
            button,
            26.0,
            close,
            9.0,
            hit::Hit::Key(KeyCode::Escape),
            false,
        );
    }
    /// Behind the crash report and the exit question, like any other window over the menu.
    pub(crate) fn support_shown(&self) -> bool {
        self.support.is_some() && !self.crash_shown() && !self.quit_asked
    }
    /// A key while the support note is up: on to Boosty, or back.
    pub(crate) fn support_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Digit1 | KeyCode::Numpad1 => {
                self.support = None;
                if !open_url(support::URL) {
                    self.toast(support::URL.into());
                }
            }
            KeyCode::Escape | KeyCode::Backspace | KeyCode::Digit2 | KeyCode::Numpad2 => {
                self.support = None;
            }
            _ => {}
        }
    }
    pub(crate) fn draw_support(&self, c: &mut Canvas, now: Instant) {
        let Some(note) = self.support.as_ref().filter(|_| self.support_shown()) else {
            return;
        };
        let w = c.width;
        c.hit(0.0, 0.0, w, render::VIRTUAL_HEIGHT, hit::Hit::Overlay);
        c.rect(0.0, 0.0, w, render::VIRTUAL_HEIGHT, rgba(0x000000, 0.6));
        let bw = 400.0f32.min(w - 32.0);
        let room = bw - 32.0;
        let thanks = support::thanks_line(note.supporters(), 8.0, room);
        let below = if thanks.is_some() { 16.0 } else { 0.0 };
        let bh = 182.0 + below;
        let (x, y) = ((w - bw) / 2.0, (render::VIRTUAL_HEIGHT - bh) / 2.0);
        style::modal_frame(c, [x, y, bw, bh], accent());
        c.text_centered(
            w / 2.0,
            y + 18.0,
            12.0,
            rgba(0xffffff, 1.0),
            tr!("Support taiko.rs", "taiko.rs を支援", "Поддержать taiko.rs"),
        );
        let lines = [
            tr!(
                "taiko.rs is free and stays free: no ads, no pay-to-win.",
                "taiko.rsは無料のまま: 広告なし、課金で有利にもなりません。",
                "taiko.rs бесплатный и таким останется: без рекламы и pay-to-win."
            ),
            tr!(
                "Server and development: about $35 a month, plus Boosty's fee.",
                "サーバーと開発: 月に約35ドル + Boostyの手数料。",
                "Сервер и разработка: около $35 в месяц плюс комиссия Boosty."
            ),
            tr!(
                "If you'd like to help with that, it's on Boosty.",
                "手伝ってくれる方はBoostyからどうぞ。",
                "Если хотите помочь с этим, это можно сделать на Boosty."
            ),
            tr!(
                "Supporters get a tag here and a Discord role. Or just play!",
                "支援者にはタグとDiscordのロールを。遊ぶだけでも大歓迎!",
                "Поддержавшим тег в игре и роль в Discord. Или просто играйте!"
            ),
        ];
        for (k, line) in lines.iter().enumerate() {
            let size = Canvas::fit_size(8.0, 6.5, room, line);
            c.text_centered(
                w / 2.0,
                y + 40.0 + 13.0 * k as f32,
                size,
                rgba(0xc8c8d8, 1.0),
                &Canvas::fit(size, room, line),
            );
        }
        if let Some(thanks) = &thanks {
            c.text_centered(w / 2.0, y + 97.0, 8.0, rgba(0xF08A9C, 1.0), thanks);
        }
        let t = now.saturating_duration_since(note.opened).as_secs_f32();
        support::draw_gauge(c, note, x + 24.0, y + 102.0 + below, bw - 48.0, t);
        let gap = 10.0;
        let button = (bw - 36.0 - gap) / 2.0;
        c.button(
            x + 18.0,
            y + 138.0 + below,
            button,
            26.0,
            tr!(
                "Open Boosty (Enter)",
                "Boostyを開く (Enter)",
                "Открыть Boosty (Enter)"
            ),
            9.0,
            hit::Hit::Key(KeyCode::Enter),
            true,
        );
        c.button(
            x + 18.0 + button + gap,
            y + 138.0 + below,
            button,
            26.0,
            tr!("Close (Esc)", "閉じる (Esc)", "Закрыть (Esc)"),
            9.0,
            hit::Hit::Key(KeyCode::Escape),
            false,
        );
    }
    /// The exit question over everything, sliding down from above the screen.
    pub(crate) fn draw_quit(&self, c: &mut Canvas, now: Instant) {
        if !self.quit_asked {
            return;
        }
        // The main menu's look: one panel, the two answers as notes on it (Exit a don, Stay a kat),
        // the selector on the one Enter picks, or on the one under the pointer.
        let w = c.width;
        c.hit(0.0, 0.0, w, render::VIRTUAL_HEIGHT, hit::Hit::Overlay);
        let slide = self.quit_slide(now);
        c.rect(
            0.0,
            0.0,
            w,
            render::VIRTUAL_HEIGHT,
            rgba(0x000000, 0.6 * slide),
        );
        let (bw, bh) = (340.0f32.min(w - 32.0), 124.0);
        let (x, rest) = ((w - bw) / 2.0, (render::VIRTUAL_HEIGHT - bh) / 2.0);
        let y = -bh + (rest + bh) * slide;
        style::panel(c, x, y, bw, bh);
        let title = tr!(
            "Exit taiko.rs?",
            "taiko.rsを終了しますか?",
            "Выйти из taiko.rs?"
        );
        let size = Canvas::fit_size(16.0, 10.0, bw - 28.0, title);
        style::title(
            c,
            w / 2.0 - Canvas::text_width(size, title) / 2.0,
            y + 18.0,
            size,
            0xffffff,
            title,
        );
        let gap = 12.0;
        let button = (bw - 36.0 - gap) / 2.0;
        let colours = crate::game::note_colours();
        let options = [
            (
                x + 18.0,
                tr!("Exit", "終了", "Выйти"),
                "1 / Enter",
                colours.don(),
                hit::Hit::Key(KeyCode::KeyY),
            ),
            (
                x + 18.0 + button + gap,
                tr!("Stay", "戻る", "Остаться"),
                "2 / Esc",
                colours.kat(),
                hit::Hit::Key(KeyCode::KeyN),
            ),
        ];
        let oy = y + 62.0;
        let hovered = options
            .iter()
            .position(|o| c.hovered(o.0, oy, button, 40.0));
        let on = hovered.unwrap_or(0);
        for (k, (ox, label, keys, col, hit)) in options.into_iter().enumerate() {
            let selected = k == on;
            if selected {
                c.round_rect(
                    [ox, oy],
                    [button, 40.0],
                    8.0,
                    rgba(style::selector_colour(), 0.12 + 0.05 * style::pulse()),
                    rgba(0, 0.0),
                    0.0,
                );
                // Its easing would trail behind the panel: until that's still, it just stays on.
                let around = [ox - 3.0, oy - 3.0, button + 6.0, 46.0];
                if slide < 1.0 {
                    style::brackets(c, around, 1.0);
                } else {
                    style::selector(c, "quit", around);
                }
            }
            c.hit(ox, oy, button, 40.0, hit);
            let (nx, ny, r) = (ox + 20.0, oy + 20.0, if selected { 10.0 } else { 8.0 });
            style::note(c, nx, ny, r, col, selected, 0.6);
            let room = button - 44.0;
            c.text(
                ox + 38.0,
                oy + 9.0,
                11.0,
                rgba(if selected { 0xffffff } else { 0xa8a8bc }, 1.0),
                &Canvas::fit(11.0, room, label),
            );
            c.text(
                ox + 38.0,
                oy + 24.0,
                6.0,
                rgba(0x8a8aa0, 1.0),
                &Canvas::fit(6.0, room, keys),
            );
        }
    }
    /// A key while "Exit taiko.rs?" is up: yes, no, or nothing. 1 and 2 answer like osu!'s.
    pub(crate) fn quit_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Enter
            | KeyCode::NumpadEnter
            | KeyCode::KeyY
            | KeyCode::Digit1
            | KeyCode::Numpad1 => self.quit = true,
            KeyCode::KeyQ if self.modifiers_ctrl => self.quit = true,
            KeyCode::Escape
            | KeyCode::KeyN
            | KeyCode::Backspace
            | KeyCode::Digit2
            | KeyCode::Numpad2 => self.quit_asked = false,
            _ => {}
        }
    }

    /// Launch-time update screen (before the splash and main menu).
    pub(crate) fn draw_startup_update(&self, c: &mut Canvas, now: Instant) {
        let Some(up) = &self.startup_update else {
            return;
        };
        let w = c.width;
        let h = render::VIRTUAL_HEIGHT;
        c.hits.clear();
        c.hit(0.0, 0.0, w, h, hit::Hit::Overlay);
        // Same dark ground as the splash, so handing off to it never flashes.
        c.rect(0.0, 0.0, w, h, rgba(0x0b0b10, 1.0));
        match &up.phase {
            StartupUpdatePhase::Checking { started } => {
                if now.saturating_duration_since(*started) < STARTUP_CHECK_LABEL_DELAY {
                    return;
                }
                let bw = 280.0f32.min(w - 32.0);
                let bh = 88.0;
                let (x, y) = ((w - bw) / 2.0, (h - bh) / 2.0);
                style::panel(c, x, y, bw, bh);
                let label = tr!(
                    "Checking for updates...",
                    "アップデートを確認中...",
                    "Проверка обновлений..."
                );
                let size = Canvas::fit_size(12.0, 8.0, bw - 28.0, label);
                style::title(
                    c,
                    w / 2.0 - Canvas::text_width(size, label) / 2.0,
                    y + 22.0,
                    size,
                    style::ink::PRIMARY,
                    label,
                );
                let hint = tr!("Esc to skip", "Escでスキップ", "Esc — пропустить");
                c.text_centered(
                    w / 2.0,
                    y + bh - 22.0,
                    7.0,
                    rgba(style::ink::CAPTION, 1.0),
                    hint,
                );
            }
            StartupUpdatePhase::Downloading { version } => {
                let bw = 360.0f32.min(w - 32.0);
                let bh = 152.0;
                let (x, y) = ((w - bw) / 2.0, (h - bh) / 2.0);
                style::panel(c, x, y, bw, bh);

                let heading = tr!(
                    "Updating taiko.rs",
                    "taiko.rsを更新中",
                    "Обновление taiko.rs"
                );
                let size = Canvas::fit_size(14.0, 10.0, bw - 28.0, heading);
                style::title(
                    c,
                    w / 2.0 - Canvas::text_width(size, heading) / 2.0,
                    y + 18.0,
                    size,
                    style::ink::PRIMARY,
                    heading,
                );

                let sub = match (update::this_build(), version.is_empty()) {
                    (Some(cur), false) => format!("{cur} -> {version}"),
                    (None, false) => version.clone(),
                    _ => String::new(),
                };
                if !sub.is_empty() {
                    let sub_fit = Canvas::fit(8.0, bw - 32.0, &sub);
                    c.text_centered(
                        w / 2.0,
                        y + 44.0,
                        8.0,
                        rgba(style::ink::SECONDARY, 1.0),
                        &sub_fit,
                    );
                }

                // Progress bar.
                let p = self.updater.progress().clamp(0.0, 1.0);
                let (done, total) = self.updater.bytes();
                let bar_x = x + 22.0;
                let bar_w = bw - 44.0;
                let bar_y = y + 66.0;
                let bar_h = 12.0;
                c.round_rect(
                    [bar_x, bar_y],
                    [bar_w, bar_h],
                    4.0,
                    rgba(style::tone::CONTROL, 1.0),
                    rgba(style::tone::EDGE, 1.0),
                    1.0,
                );
                let fill_w = (bar_w - 4.0) * p;
                if fill_w > 0.5 {
                    let accent = render::accent();
                    c.round_rect(
                        [bar_x + 2.0, bar_y + 2.0],
                        [fill_w, bar_h - 4.0],
                        2.5,
                        rgba(accent, 1.0),
                        rgba(accent, 1.0),
                        0.0,
                    );
                }

                // Percentage and MB readout.
                let pct = format!("{:.0}%", p * 100.0);
                c.text(
                    bar_x,
                    bar_y + 18.0,
                    8.0,
                    rgba(style::ink::PRIMARY, 1.0),
                    &pct,
                );
                let size_text = if total > 0 {
                    let done_mb = done as f64 / (1024.0 * 1024.0);
                    let total_mb = total as f64 / (1024.0 * 1024.0);
                    format!("{done_mb:.1} / {total_mb:.1} MB")
                } else {
                    tr!("downloading...", "ダウンロード中...", "загрузка...").into()
                };
                let sw = Canvas::text_width(8.0, &size_text);
                c.text(
                    bar_x + bar_w - sw,
                    bar_y + 18.0,
                    8.0,
                    rgba(style::ink::SECONDARY, 1.0),
                    &size_text,
                );

                // Skip button: drops back into the game while the download finishes in the background.
                let skip = tr!("Skip (Esc)", "スキップ (Esc)", "Пропустить (Esc)");
                let skip_w = (Canvas::text_width(8.0, skip) + 28.0).max(110.0);
                c.button(
                    w / 2.0 - skip_w / 2.0,
                    y + bh - 34.0,
                    skip_w,
                    22.0,
                    skip,
                    8.0,
                    hit::Hit::Key(KeyCode::Escape),
                    false,
                );
            }
        }
    }

    /// Smooth fade-out overlay shown right before relaunching the binary.
    pub(crate) fn draw_restarting(&self, c: &mut Canvas, now: Instant) {
        let Some(r) = &self.restarting else {
            return;
        };
        let w = c.width;
        let h = render::VIRTUAL_HEIGHT;
        c.hits.clear();
        c.hit(0.0, 0.0, w, h, hit::Hit::Overlay);
        let p = if self.cfg.animations {
            (now.saturating_duration_since(r.started).as_secs_f32() / RESTART_FADE.as_secs_f32())
                .clamp(0.0, 1.0)
        } else {
            1.0
        };
        let alpha = if r.from_startup {
            1.0
        } else {
            1.0 - (1.0 - p).powi(3)
        };
        c.rect(0.0, 0.0, w, h, rgba(0x0b0b10, alpha));
        let label = tr!(
            "Restarting taiko.rs...",
            "taiko.rsを再起動中...",
            "Перезапуск taiko.rs..."
        );
        let size = Canvas::fit_size(14.0, 10.0, w - 48.0, label);
        let text_alpha = if r.from_startup {
            1.0
        } else {
            (p * 2.5).min(1.0)
        };
        if text_alpha > 0.02 {
            style::title(
                c,
                w / 2.0 - Canvas::text_width(size, label) / 2.0,
                h / 2.0 - size / 2.0,
                size,
                style::ink::PRIMARY,
                label,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each layer is walked once: a key can't reach one layer twice, or skip one because it was
    /// left out of both lists.
    #[test]
    fn every_layer_is_walked_once() {
        let all = LAYERS;
        for (i, layer) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(layer), "{layer:?} is walked twice");
        }
        // A new layer makes this match fail to compile until it's counted (and placed above).
        let counted = |l: Layer| match l {
            Layer::Restarting
            | Layer::Shot
            | Layer::StartupUpdate
            | Layer::Quit
            | Layer::Crash
            | Layer::Support
            | Layer::Confirm
            | Layer::Splash
            | Layer::GuideBinding
            | Layer::Guide
            | Layer::WindowKeys
            | Layer::Terms
            | Layer::Changelog
            | Layer::Unlock
            | Layer::Medals
            | Layer::Profile
            | Layer::Clipboard
            | Layer::Social
            | Layer::Customization
            | Layer::PresetDeleting
            | Layer::PresetNaming
            | Layer::ModSelect => 1,
        };
        assert_eq!(all.iter().map(|&l| counted(l)).sum::<usize>(), 22);
    }

    /// The overlays don't know which screen is under them: what differs by screen is asked of
    /// `State` (docs/client-refactor-next-steps.md, S4).
    #[test]
    fn overlays_do_not_name_the_screens() {
        let scene = ["Scene", "::"].concat();
        let named: Vec<&str> = include_str!("overlays.rs")
            .lines()
            .filter(|l| l.contains(&scene))
            .collect();
        assert!(named.is_empty(), "overlays name screens: {named:?}");
    }
}
