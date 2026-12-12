use super::*;

impl State {
    pub(super) fn open_settings(&mut self) {
        // Never over themselves (nothing opens them there).
        if self.in_settings() {
            return;
        }
        let prev = std::mem::replace(&mut self.scene, SongSelect::scene());
        self.behind = Some(Box::new(prev));
        self.scene = SettingsScreen::scene();
        self.settings_ui.binding = None;
        self.settings_ui.choices = None;
        self.settings_ui.editing = None;
        self.settings_ui.clear_search();
        self.settings_ui.krokodil = self.is_krokodil();
    }

    /// Puts a drum on `code`; false if that key is taken. In Settings and the guide alike.
    pub(super) fn bind_drum_key(&mut self, slot: usize, code: KeyCode) -> bool {
        if self.cfg.preset_keys.contains(&keys::Chord::plain(code)) {
            self.toast(tr!("{} is a playfield preset key", "{}はプリセットのキーです", "{} — клавиша пресета поля"; [config::key_name(code)] []));
            return false;
        }
        // Swap if the key was already bound to another drum.
        if let Some(other) = self.cfg.keys.iter().position(|&k| k == code) {
            self.cfg.keys[other] = self.cfg.keys[slot];
        }
        self.cfg.keys[slot] = code;
        true
    }

    pub(super) fn reset_is_armed(&self) -> bool {
        self.reset_armed
            .is_some_and(|at| at.elapsed() < RESET_CONFIRM)
    }

    /// The first press of "Reset map offsets" only asks: it's a lot to lose to a stray click.
    pub(super) fn press_reset_map_offsets(&mut self) {
        if self.map_offsets.is_empty() {
            return;
        }
        if !self.reset_is_armed() {
            self.reset_armed = Some(Instant::now());
            return;
        }
        self.reset_armed = None;
        let n = self.map_offsets.len();
        config::reset_map_offsets();
        self.map_offsets.clear();
        self.refresh_play_offset();
        self.toast(tr!("offsets of {n} maps reset", "{n}譜面のオフセットをリセットしました", "сброшены оффсеты карт: {n}"; [] [n]));
    }

    /// Ctrl+O: settings over whatever is on (a solo song pauses first), or back out of them.
    /// Scenes that have to keep running (a match, spectating, loading) say so instead.
    pub(super) fn settings_anywhere(&mut self) {
        if self.in_settings() {
            self.settings_ui.dropdown = None;
            self.settings_ui.choices = None;
            self.close_settings();
            return;
        }
        match &mut self.scene {
            Scene::Other(s) if s.song_play().is_some() => {
                if let Some(game) = self.play.as_deref_mut() {
                    game.pause(sound(&self.audio));
                }
            }
            Scene::Other(sel) if sel.select_screen() => {}
            Scene::Other(s) if s.allows_settings() => {}
            _ => {
                self.toast(
                    tr!(
                        "settings can't open here",
                        "ここでは設定を開けません",
                        "здесь настройки не открыть"
                    )
                    .into(),
                );
                return;
            }
        }
        self.changelog = None;
        self.profile = None;
        self.medals = None;
        self.social.close();
        self.mod_select = None;
        self.open_settings();
    }

    pub(super) fn close_settings(&mut self) {
        if self.in_settings() {
            self.scene = self.behind.take().map_or(SongSelect::scene(), |prev| *prev);
        }
    }

    /// The settings are up.
    pub(super) fn in_settings(&self) -> bool {
        self.scene.screen().is_some_and(|s| s.settings())
    }

    /// The scene the settings up were opened over; None when they aren't up.
    pub(super) fn behind_settings(&self) -> Option<&Scene> {
        self.behind.as_deref().filter(|_| self.in_settings())
    }

    /// How a setting's row shows its value.
    pub(super) fn setting_control(&self, item: Item) -> settings::Control {
        use settings::Control;
        let c = &self.cfg;
        match item {
            Item::MasterVolume => Control::Level(c.master_volume),
            Item::MusicVolume => Control::Level(c.music_volume),
            Item::FxVolume => Control::Level(c.fx_volume),
            Item::BackgroundDim => Control::Level(c.bg_dim),
            Item::MenuNotesDim => Control::Level(c.menu_notes_dim),
            Item::UnfocusedVolume => Control::Level(c.unfocused_volume),
            Item::DonColour => Control::Swatch(c.note_colours.don()),
            Item::KatColour => Control::Swatch(c.note_colours.kat()),
            Item::Accent | Item::AccentHue => Control::Swatch(c.accent),
            Item::Interface => Control::Switch(!c.interface_hidden),
            _ if item.kind() == Kind::Toggle => {
                Control::Switch(self.setting_value(item) != off_text())
            }
            _ => Control::Text,
        }
    }

    /// A setting's bar set from the pointer, to the nearest percent. Saved on letting go.
    pub(super) fn set_level(&mut self, i: usize) {
        let level = (self.settings_ui.level_at(self.mouse_virtual().0) * 100.0).round() / 100.0;
        match settings::ITEMS[i].1 {
            Item::MasterVolume => self.cfg.master_volume = level,
            Item::MusicVolume => self.cfg.music_volume = level,
            Item::FxVolume => self.cfg.fx_volume = level,
            Item::BackgroundDim => self.cfg.bg_dim = level,
            Item::MenuNotesDim => self.cfg.menu_notes_dim = level,
            Item::UnfocusedVolume => self.cfg.unfocused_volume = level,
            _ => {}
        }
        self.apply_volume();
    }

    /// Text typed on the settings screen goes into its search; true if it took the key.
    pub(super) fn settings_type(&mut self, code: KeyCode, text: Option<&str>) -> bool {
        if !self.modifiers_ctrl
            && !self.modifiers_alt
            && !self.modifiers_super
            && let Some(p) = self.settings_ui.choices.as_mut().filter(|p| p.searchable())
        {
            let mut query = p.search.clone();
            match code {
                // With nothing typed, Backspace in one part's skins goes back to the parts.
                KeyCode::Backspace if query.is_empty() && matches!(p.item, Item::SkinPart(_)) => {
                    return false;
                }
                KeyCode::Backspace => {
                    query.pop();
                }
                KeyCode::Escape if !query.is_empty() => query.clear(),
                KeyCode::Space => query.push(' '),
                _ if text.is_some_and(|s| s.chars().any(|c| !c.is_control())) => {
                    query.extend(text.unwrap().chars().filter(|c| !c.is_control()));
                }
                _ => return false,
            }
            p.set_search(query);
            self.mob.reset_choices_scroll();
            return true;
        }
        let ui = &self.settings_ui;
        if !self.settings_types_keys() {
            return false;
        }
        let searching = !ui.search.is_empty();
        let mut search = ui.search.clone();
        match code {
            KeyCode::Backspace if searching => {
                search.pop();
            }
            KeyCode::Escape if searching => search.clear(),
            // Space still works the row until there's something to search for.
            KeyCode::Space if !searching => return false,
            _ if keys::starts_text(code)
                || keys::is_sign(code)
                || (searching && keys::types_text(code)) =>
            {
                search.extend(
                    text.into_iter()
                        .flat_map(str::chars)
                        .filter(|c| !c.is_control()),
                )
            }
            _ => return false,
        }
        self.search_settings(search);
        true
    }

    /// Whether the settings take typed text now (the search box): not while a value is being
    /// bound, picked from a list or held down with Ctrl or Alt.
    fn settings_types_keys(&self) -> bool {
        let ui = &self.settings_ui;
        !(ui.choices.is_some()
            || ui.binding.is_some()
            || ui.dropdown.is_some()
            || self.modifiers_ctrl
            || self.modifiers_alt
            || self.modifiers_super)
    }

    /// Whether - and + are letters of the settings search, not the offset keys: always on the
    /// settings screen (setting names have them: "Song select: speed -"), even as the first
    /// letter. The offset has its own row there; Ctrl still gives them to the hotkeys.
    pub(super) fn settings_search_takes_text(&self) -> bool {
        self.in_settings()
            && (self.settings_types_keys()
                || (!self.modifiers_ctrl
                    && !self.modifiers_alt
                    && self
                        .settings_ui
                        .choices
                        .as_ref()
                        .is_some_and(Choices::searchable)))
    }

    pub(super) fn search_settings(&mut self, text: String) {
        let hotkeys = self.settings_key_names();
        self.settings_ui.set_search(text, &|item| {
            hotkeys
                .iter()
                .find(|(i, _)| *i == item)
                .map_or(String::new(), |(_, name)| name.clone())
        });
    }

    /// Every key setting with the key it's on.
    fn settings_key_names(&self) -> Vec<(Item, String)> {
        settings::ITEMS
            .iter()
            .filter(|(_, item)| item.kind() == Kind::Key)
            .map(|&(_, item)| (item, self.setting_value(item)))
            .collect()
    }

    /// Every key setting whose key does two jobs, with the other one (`keys::clashes`): the
    /// settings show them in red.
    pub(crate) fn key_clashes(&self) -> Vec<(Item, keys::Clash<Item>)> {
        use keys::{Bound, Place};
        let c = &self.cfg;
        let set = |k: keys::Chord| k.key != config::NO_KEY;
        let mut bound: Vec<Bound<Item>> = Vec::new();
        for (i, &k) in c.keys.iter().enumerate() {
            bound.push(Bound {
                who: Item::Key(i),
                keys: [keys::Chord::plain(k)]
                    .into_iter()
                    .filter(|&k| set(k))
                    .collect(),
                places: &[Place::Play],
                shift_free: false,
                menus: false,
                own: &[],
            });
        }
        for (i, &k) in c.preset_keys.iter().enumerate() {
            bound.push(Bound {
                who: Item::PresetKey(i),
                keys: [k].into_iter().filter(|&k| set(k)).collect(),
                places: keys::ANYWHERE,
                shift_free: false,
                menus: true,
                own: &[],
            });
        }
        bound.push(Bound {
            who: Item::InterfaceKey,
            keys: [c.interface_key].into_iter().filter(|&k| set(k)).collect(),
            places: &[Place::Play, Place::Paused],
            shift_free: false,
            menus: true,
            own: &[],
        });
        for (i, &h) in keys::Hotkey::ALL.iter().enumerate() {
            bound.push(Bound::hotkey(Item::Hotkey(i), h, c.hotkeys.get(h)));
        }
        keys::clashes(&bound)
    }

    /// `settings_ui.clashes` for the keys as they are now; worked out again only after a key
    /// setting changed (each settings frame doing it made them half as fast again).
    pub(crate) fn refresh_key_clashes(&mut self) {
        let c = &self.cfg;
        let now = (c.keys, c.preset_keys, c.interface_key, c.hotkeys.clone());
        if self.settings_ui.clashes_for.as_ref() != Some(&now) {
            self.settings_ui.clashes = self.key_clashes();
            self.settings_ui.clashes_for = Some(now);
        }
    }

    pub(super) fn setting_value(&self, item: Item) -> String {
        let c = &self.cfg;
        let on = |b: bool| if b { on_text() } else { off_text() }.to_string();
        match item {
            Item::ScrollSpeed => format!("{:.2}x", c.scroll_speed),
            Item::Offset => format!("{:+.0} ms", c.shown_offset()),
            Item::OffsetScale => offset_scale_name(c.offset_scale).into(),
            Item::VisualOffset => format!("{:+.0} ms", c.visual_offset_ms),
            Item::UpdateChannel => {
                let picked = self.updater.channel();
                if picked == update::BUILD_CHANNEL {
                    picked.name().into()
                } else {
                    let (picked, running) = (picked.name(), update::BUILD_CHANNEL.name());
                    tr!("{picked} (running {running})", "{picked} (実行中は{running})", "{picked} (запущен {running})"; [] [picked, running])
                }
            }
            Item::Key(i) => match c.pad_keys[i].filter(|_| self.pads > 0) {
                Some(button) => format!("{} · {}", config::key_name(c.keys[i]), button.name()),
                None => config::key_name(c.keys[i]),
            },
            Item::PresetKey(i) => c.preset_keys[i].name(),
            Item::Hotkey(i) => c
                .hotkeys
                .get(keys::Hotkey::ALL[i])
                .map(keys::Chord::name)
                .unwrap_or_else(|| none_text().into()),
            Item::TouchLayout => c.touch_layout.name().into(),
            Item::AutoplayStyle => c.autoplay.style.name().into(),
            Item::AutoplayBinding => autoplay::BINDINGS[c.autoplay.binding].into(),
            Item::AutoplayLeftHanded => on(c.autoplay.left_handed),
            Item::Screenshots => c.screenshot_to.name().into(),
            Item::SeasonalTheme => c.seasonal_theme.name().into(),
            Item::CardFade => c.card_fade.name().into(),
            Item::HitFlyStyle => c.hit_fly_style.name().into(),
            Item::IdleScreen => idle::minutes_name(c.idle_minutes),
            Item::UiFont => {
                if c.ui_font.is_empty() {
                    built_in_text().into()
                } else {
                    c.ui_font.clone()
                }
            }
            Item::Language => c.language.name().into(),
            Item::ShowPlayfieldSize => on(c.show_playfield_size),
            Item::WheelResize => on(c.wheel_resizes_playfield),
            Item::BackgroundDimBlack => on(c.bg_dim_black),
            Item::KiaiEffects => on(c.kiai_effects),
            Item::PreviewDrum => on(c.preview_drum),
            Item::MenuGlitch => on(c.menu_glitch),
            Item::BlackLane => on(c.black_lane),
            Item::TrueNotes => on(c.true_notes),
            Item::CalmMaps => on(c.calm_maps),
            Item::DrumMenus => on(c.drum_menus),
            Item::AltF4LeavesMap => on(c.alt_f4_leaves_map),
            Item::MapSkins => on(c.map_skins),
            Item::HideGreat => on(c.hide_great),
            Item::FailRestart => on(c.fail_restart),
            Item::InstantRestart => on(c.instant_restart),
            Item::HitFlash => on(c.hit_flash),
            Item::DiscordPresence => on(c.discord_presence),
            Item::CrashReports => on(c.send_crash_reports),
            Item::ChatFilter => on(c.chat_filter),
            Item::MessageSound => on(c.message_sound),
            Item::LobbyAlerts => on(c.lobby_alerts),
            Item::NotifyPlaying => on(c.notify_playing),
            Item::NotifyOnline => on(c.notify_online),
            Item::NotifyMessages => on(c.notify_messages),
            Item::NotifyMentions => on(c.notify_mentions),
            Item::NotifyRequests => on(c.notify_requests),
            Item::ShowConverts => on(self.select.show_converts),
            Item::JourneySaveTo => self.cfg.journey_save_to.name().into(),
            Item::JourneySaveOnLike => on(self.cfg.journey_save_on_like),
            Item::SongHeadings => on(self.select.headings),
            Item::SongsFolder
                if self.folder_pick.is_busy() && self.folder_pick_for == Item::SongsFolder =>
            {
                picking_text().into()
            }
            Item::TjaFolder
                if self.folder_pick.is_busy() && self.folder_pick_for == Item::TjaFolder =>
            {
                picking_text().into()
            }
            Item::TjaFolder => match (&c.tja_folder, &self.tja_dir) {
                (Some(dir), _) | (None, Some(dir)) => short_path(dir),
                (None, None) => tr!("none", "なし", "нет").into(),
            },
            Item::DataFolder
                if self.folder_pick.is_busy() && self.folder_pick_for == Item::DataFolder =>
            {
                picking_text().into()
            }
            Item::DataFolder if self.data_move.is_some() => {
                tr!("moving...", "移動中...", "перенос...").into()
            }
            Item::DataFolder => match &c.data_folder {
                Some(dir) => short_path(dir),
                None => tr!("the usual places", "いつもの場所", "обычные места").into(),
            },
            Item::SongsFolder if self.scan.is_some() => {
                tr!("scanning...", "スキャン中...", "сканирование...").into()
            }
            Item::SongsFolder => match (&c.songs_folder, self.song_dirs.first()) {
                (Some(dir), _) => short_path(dir),
                (None, Some(dir)) => {
                    let dir = short_path(dir);
                    tr!("found {dir}", "見つけた: {dir}", "найдена {dir}"; [] [dir])
                }
                (None, None) => tr!(
                    "none found, Enter to pick",
                    "見つかりません、Enterで選択",
                    "не найдена, Enter — выбрать"
                )
                .into(),
            },
            Item::MasterVolume => format!("{:.0}%", c.master_volume * 100.0),
            Item::MusicVolume => format!("{:.0}%", c.music_volume * 100.0),
            Item::FxVolume => format!("{:.0}%", c.fx_volume * 100.0),
            Item::AudioBuffer => {
                let rate = self.audio.as_ref().map(|a| a.rate).unwrap_or(48000);
                let ms = c.audio_buffer as f64 / rate as f64 * 1000.0;
                let frames = c.audio_buffer;
                tr!("{frames} frames ({ms:.1} ms)", "{frames}フレーム ({ms:.1} ms)", "{frames} кадров ({ms:.1} мс)"; [] [frames, ms])
            }
            Item::PresentMode => c.present.within(&self.present_modes).name().to_string(),
            Item::Renderer => {
                // What's drawing now (the adapter's name ends in its API), and a word when the
                // pick waits for a restart.
                let api = self
                    .adapter
                    .rsplit_once('(')
                    .map(|(_, a)| a.trim_end_matches(')').to_ascii_lowercase())
                    .unwrap_or_default();
                let running = match api.as_str() {
                    "vulkan" => "vulkan",
                    "dx12" => "dx12",
                    "gl" => "gl",
                    "metal" => "metal",
                    _ => "",
                };
                let name = config::renderer_name(&c.graphics_api);
                if c.graphics_api == "auto" && !running.is_empty() {
                    format!("{name} ({})", config::renderer_name(running))
                } else if c.graphics_api != "auto"
                    && !running.is_empty()
                    && c.graphics_api != running
                {
                    tr!("{name} (after a restart)", "{name} (再起動後)", "{name} (после перезапуска)"; [] [name])
                } else {
                    name.to_string()
                }
            }
            Item::MenuVsync => on(c.menu_vsync),
            Item::HalfResolution => on(c.half_resolution),
            Item::FpsCap => {
                if c.fps_cap == 0 {
                    tr!("unlimited", "無制限", "без ограничения").into()
                } else {
                    c.fps_cap.to_string()
                }
            }
            Item::ShowFps => c.show_fps.name().into(),
            Item::SelectInfo => on(c.select_info),
            Item::ClearLamps => on(c.clear_lamps),
            Item::OriginalNames => on(c.original_names),
            Item::Animations => on(c.animations),
            Item::Splash => on(c.splash),
            Item::EpilepsyWarning => on(c.epilepsy_warning),
            Item::LegacyMenu => on(c.legacy_menu),
            Item::Letterbox => on(c.letterbox),
            Item::LetterboxSize => format!("{}x{}", c.letterbox_size.0, c.letterbox_size.1),
            Item::LetterboxX => format!("{:+.0}%", c.letterbox_pos.0),
            Item::LetterboxY => format!("{:+.0}%", c.letterbox_pos.1),
            Item::MenuNotes => on(c.menu_notes),
            Item::CheckUpdates => on(c.check_updates),
            Item::Update => {
                let build = update::this_build();
                match (self.updater.status(), build) {
                    (_, None) => tr!(
                        "local build (no updates)",
                        "ローカルビルド (更新なし)",
                        "локальная сборка (без обновлений)"
                    )
                    .into(),
                    (update::Status::Off, Some(b)) => {
                        tr!("{b}, Enter to check", "{b}、Enterで確認", "{b}, Enter — проверить"; [] [b])
                    }
                    (update::Status::Checking, _) => {
                        tr!("checking...", "確認中...", "проверка...").into()
                    }
                    (update::Status::UpToDate, Some(b)) => {
                        tr!("{b}, up to date", "{b}、最新です", "{b}, последняя"; [] [b])
                    }
                    (update::Status::Available { name: new, .. }, Some(b)) => {
                        tr!("{b} -> {new}, Enter to install", "{b} -> {new}、Enterでインストール", "{b} -> {new}, Enter — установить"; [] [b, new])
                    }
                    (update::Status::Downloading, _) => {
                        let p = self.updater.progress() * 100.0;
                        tr!("downloading {p:.0}%", "ダウンロード中 {p:.0}%", "загрузка {p:.0}%"; [] [p])
                    }
                    (update::Status::Installed, _) => tr!(
                        "ready, Enter to restart",
                        "準備完了、Enterで再起動",
                        "готово, Enter — перезапустить"
                    )
                    .into(),
                    (update::Status::Failed(_), _) => tr!(
                        "failed, Enter to retry",
                        "失敗、Enterで再試行",
                        "ошибка, Enter — ещё раз"
                    )
                    .into(),
                }
            }
            Item::Changelog => tr!("Enter to read", "Enterで読む", "Enter — читать").into(),
            Item::SongSelectLayout if self.song_layout_is_default() => {
                tr!("default", "初期設定", "по умолчанию").into()
            }
            Item::SongSelectLayout => tr!(
                "custom, Enter: default",
                "カスタム、Enter: 初期設定",
                "свой, Enter: по умолчанию"
            )
            .into(),
            Item::KrokodilKoban => String::new(),
            Item::Advanced(s) => on(self.settings_ui.advanced[s]),
            Item::Fullscreen => on(self.fullscreen),
            Item::WindowSize if self.fullscreen => {
                let (w, h) = self.window_px();
                tr!("fullscreen ({w:.0}x{h:.0})", "フルスクリーン ({w:.0}x{h:.0})", "полный экран ({w:.0}x{h:.0})"; [] [w, h])
            }
            Item::WindowSize => {
                let (w, h) = self.window_px();
                format!("{w:.0}x{h:.0}")
            }
            Item::Calibrate => enter_to_start().into(),
            Item::Guide => enter_to_start().into(),
            Item::ResetMapOffsets if self.map_offsets.is_empty() => {
                tr!("none set", "なし", "их нет").into()
            }
            Item::ResetMapOffsets if self.reset_is_armed() => tr!(
                "Enter again to reset",
                "もう一度Enterでリセット",
                "Enter ещё раз — сбросить"
            )
            .into(),
            Item::ResetMapOffsets => {
                let n = self.map_offsets.len();
                tr!("{n} maps", "{n}譜面", "карт: {n}"; [] [n])
            }
            Item::CalibrationBpm => format!("{:.0} BPM", c.calibration_bpm),
            Item::LiveOffset => on(c.show_offset_hint),
            Item::LiveOffsetUr => on(c.offset_hint_ur_scaled),
            Item::VsyncCompensation if !c.vsync_compensation => off_text().into(),
            Item::VsyncCompensation => {
                let lead = VSYNC_FRAMES * self.refresh_ms() + c.vsync_tune_ms;
                if c.present == PresentChoice::Fifo {
                    tr!("on: notes {lead:.0} ms ahead", "オン: ノーツを{lead:.0} ms先に", "вкл: ноты на {lead:.0} мс вперёд"; [] [lead])
                } else {
                    tr!("on ({lead:.0} ms once gameplay uses vsync)", "オン (プレイが垂直同期なら{lead:.0} ms)", "вкл ({lead:.0} мс, когда игра с vsync)"; [] [lead])
                }
            }
            Item::VsyncTune => format!("{:+.0} ms", c.vsync_tune_ms),
            Item::VsyncCalibrate => enter_to_start().into(),
            Item::Interface if c.interface_hidden => {
                let key = config::interface_key_name(c.interface_key);
                tr!("hidden ({key})", "非表示 ({key})", "скрыт ({key})"; [] [key])
            }
            Item::Interface => tr!("shown", "表示", "виден").into(),
            Item::InterfaceHides if c.interface_hides == hud::Parts::ALL => {
                tr!("everything", "すべて", "всё").into()
            }
            Item::InterfaceHides if c.interface_hides == hud::Parts::NONE => {
                tr!("nothing", "なし", "ничего").into()
            }
            Item::InterfaceHides => {
                let (n, all) = (c.interface_hides.len(), hud::Part::ALL.len());
                tr!("{n} of {all}", "{all}個中{n}個", "{n} из {all}"; [] [n, all])
            }
            Item::InterfaceKey => config::interface_key_name(c.interface_key),
            Item::ResumeDelay if c.resume_delay_ms <= 0.0 => off_text().into(),
            Item::ResumeDelay => {
                let s = c.resume_delay_ms / 1000.0;
                tr!("{s:.2} s", "{s:.2}秒", "{s:.2} с"; [] [s])
            }
            Item::PlayfieldArea => c.playfield_area.describe(),
            Item::InterfaceEditor => {
                let builtin = hud::builtin_presets();
                let named = builtin
                    .iter()
                    .find(|p| p.1 == c.hud)
                    .map(|p| p.0.to_string());
                let own = c.hud_presets.iter().find(|p| p.1 == c.hud);
                own.map(|p| p.0.clone())
                    .or(named)
                    .unwrap_or_else(|| tr!("custom", "カスタム", "своя").into())
            }
            Item::PlayfieldPreset => self
                .current_preset()
                .map(|(w, h)| format!("{w}x{h}"))
                .unwrap_or_else(|| tr!("custom", "カスタム", "свой").into()),
            Item::BackgroundDim => format!("{:.0}%", c.bg_dim * 100.0),
            Item::MenuNotesDim => format!("{:.0}%", c.menu_notes_dim * 100.0),
            Item::UnfocusedVolume => format!("{:.0}%", c.unfocused_volume * 100.0),
            Item::PlayfieldReset => {
                tr!("Enter to reset", "Enterで元に戻す", "Enter — сбросить").into()
            }
            Item::Rate => format!("{:.2}x", c.rate),
            Item::RateKeepPitch => on(c.rate_keep_pitch),
            Item::Skin if c.skin.is_empty() => built_in_text().into(),
            Item::Skin => c.skin.clone(),
            Item::SkinParts => {
                let changed = skin::Part::ALL
                    .iter()
                    .filter(|&&p| *c.skin_parts.get(p) != p.default_source())
                    .count();
                if changed == 0 {
                    tr!("notes from the skin", "ノーツはスキンから", "ноты из скина").into()
                } else {
                    tr!("{changed} changed", "{changed}個を変更", "изменено: {changed}"; [] [changed])
                }
            }
            Item::SkinPart(i) => skin::Part::ALL
                .get(i)
                .map(|&p| self.skin_source_name(c.skin_parts.get(p)))
                .unwrap_or_default(),
            Item::SkinFolder | Item::CustomFolder => {
                tr!("Enter to open", "Enterで開く", "Enter — открыть").into()
            }
            Item::MoveCustomMaps | Item::MoveCustomBack => {
                tr!("Enter to move", "Enterで移動", "Enter — перенести").into()
            }
            Item::Accent => render::accent_name(c.accent),
            Item::AccentHue => format!("#{:06x}", c.accent),
            Item::NoteColours => c.note_colours.label().into(),
            Item::DonColour => format!("#{:06x}", c.note_colours.don()),
            Item::KatColour => format!("#{:06x}", c.note_colours.kat()),
        }
    }

    /// Changes a setting one step in `dir` (-1 / +1), applying it immediately.
    pub(super) fn adjust_setting(&mut self, item: Item, dir: i32, window: Option<&Window>) {
        let d = dir as f64;
        if item == Item::ScrollSpeed && self.mid_song() {
            self.toast(scroll_in_select().into());
            return;
        }
        match item {
            Item::ScrollSpeed => {
                self.cfg.scroll_speed = config::step_scroll_speed(self.cfg.scroll_speed, d)
            }
            Item::Offset => self.cfg.set_shown_offset(
                self.cfg.shown_offset() + d * if self.modifiers_shift { 5.0 } else { 1.0 },
            ),
            Item::OffsetScale => {
                let scale = match self.cfg.offset_scale {
                    config::OffsetScale::Osu => config::OffsetScale::Sound,
                    config::OffsetScale::Sound => config::OffsetScale::Osu,
                };
                self.set_offset_scale(scale);
                return;
            }
            Item::VisualOffset => {
                self.cfg.visual_offset_ms += d * if self.modifiers_shift { 5.0 } else { 1.0 }
            }
            Item::UpdateChannel => {
                let channel = match self.updater.channel() {
                    update::Channel::Stable => update::Channel::Dev,
                    update::Channel::Dev => update::Channel::Stable,
                };
                self.set_update_channel(channel);
                return;
            }
            Item::Key(_) | Item::PresetKey(_) | Item::InterfaceKey | Item::Hotkey(_) => {
                self.settings_ui.binding = Some(item);
                return;
            }
            Item::Interface => self.cfg.interface_hidden = !self.cfg.interface_hidden,
            // Open their lists on Enter.
            Item::InterfaceHides | Item::SkinParts | Item::SkinPart(_) => return,
            Item::TouchLayout => self.cfg.touch_layout = self.cfg.touch_layout.step(dir),
            Item::AutoplayStyle => self.cfg.autoplay.style = self.cfg.autoplay.style.step(dir),
            Item::AutoplayBinding => {
                let n = autoplay::BINDINGS.len() as i32;
                self.cfg.autoplay.binding =
                    (self.cfg.autoplay.binding as i32 + dir).rem_euclid(n) as usize;
            }
            Item::AutoplayLeftHanded => {
                self.cfg.autoplay.left_handed = !self.cfg.autoplay.left_handed
            }
            Item::Screenshots => self.cfg.screenshot_to = self.cfg.screenshot_to.step(dir),
            Item::SeasonalTheme => self.cfg.seasonal_theme = self.cfg.seasonal_theme.step(dir),
            Item::CardFade => self.cfg.card_fade = self.cfg.card_fade.step(dir),
            Item::HitFlyStyle => self.cfg.hit_fly_style = self.cfg.hit_fly_style.step(dir),
            Item::IdleScreen => {
                let i = idle::MINUTES
                    .iter()
                    .position(|&m| m == self.cfg.idle_minutes)
                    .unwrap_or(2) as i32;
                self.cfg.idle_minutes =
                    idle::MINUTES[(i + dir).rem_euclid(idle::MINUTES.len() as i32) as usize];
            }
            Item::UiFont => {
                self.open_choices(item);
                return;
            }
            Item::Language => self.cfg.language = self.cfg.language.step(dir),
            Item::Accent => {
                let n = render::ACCENTS.len() as i32;
                // A colour of your own goes to the first (or last) preset.
                let next = match render::ACCENTS.iter().position(|a| a.1 == self.cfg.accent) {
                    Some(i) => (i as i32 + dir).rem_euclid(n),
                    None if dir > 0 => 0,
                    None => n - 1,
                };
                self.cfg.accent = render::ACCENTS[next as usize].1;
            }
            Item::AccentHue => {
                self.cfg.accent = render::rotate_hue(self.cfg.accent, 10.0 * d as f32)
            }
            Item::NoteColours => self.cfg.note_colours = self.cfg.note_colours.step(dir),
            Item::DonColour | Item::KatColour => {
                let (don, kat) = (self.cfg.note_colours.don(), self.cfg.note_colours.kat());
                let turn = |c: u32| render::rotate_hue(c, 10.0 * d as f32);
                self.cfg.note_colours = if item == Item::DonColour {
                    multiverse::Colours::own(turn(don), kat)
                } else {
                    multiverse::Colours::own(don, turn(kat))
                };
            }
            Item::ShowPlayfieldSize => self.cfg.show_playfield_size = !self.cfg.show_playfield_size,
            Item::WheelResize => {
                self.cfg.wheel_resizes_playfield = !self.cfg.wheel_resizes_playfield
            }
            Item::BackgroundDimBlack => self.cfg.bg_dim_black = !self.cfg.bg_dim_black,
            Item::KiaiEffects => self.cfg.kiai_effects = !self.cfg.kiai_effects,
            Item::PreviewDrum => self.cfg.preview_drum = !self.cfg.preview_drum,
            Item::MenuGlitch => self.cfg.menu_glitch = !self.cfg.menu_glitch,
            Item::BlackLane => self.cfg.black_lane = !self.cfg.black_lane,
            Item::TrueNotes => self.cfg.true_notes = !self.cfg.true_notes,
            Item::CalmMaps => self.cfg.calm_maps = !self.cfg.calm_maps,
            Item::DrumMenus => {
                self.cfg.drum_menus = !self.cfg.drum_menus;
                self.select_zone = drum_nav::Zone::List;
            }
            Item::AltF4LeavesMap => self.cfg.alt_f4_leaves_map = !self.cfg.alt_f4_leaves_map,
            Item::MapSkins => self.cfg.map_skins = !self.cfg.map_skins,
            Item::HideGreat => self.cfg.hide_great = !self.cfg.hide_great,
            Item::FailRestart => self.cfg.fail_restart = !self.cfg.fail_restart,
            Item::InstantRestart => self.cfg.instant_restart = !self.cfg.instant_restart,
            Item::HitFlash => self.cfg.hit_flash = !self.cfg.hit_flash,
            Item::DiscordPresence => self.cfg.discord_presence = !self.cfg.discord_presence,
            Item::Advanced(s) => self.settings_ui.advanced[s] ^= true,
            Item::CrashReports => {
                self.cfg.send_crash_reports = !self.cfg.send_crash_reports;
                SEND_CRASH_REPORTS.store(self.cfg.send_crash_reports, Ordering::Relaxed);
            }
            Item::ChatFilter => {
                self.cfg.chat_filter = !self.cfg.chat_filter;
                // Switched on: what's already in the chats gets cleaned up too.
                if self.cfg.chat_filter {
                    self.censor_chats();
                }
            }
            Item::MessageSound => self.cfg.message_sound = !self.cfg.message_sound,
            Item::LobbyAlerts => self.cfg.lobby_alerts = !self.cfg.lobby_alerts,
            Item::NotifyPlaying => self.cfg.notify_playing = !self.cfg.notify_playing,
            Item::NotifyOnline => self.cfg.notify_online = !self.cfg.notify_online,
            Item::NotifyMessages => self.cfg.notify_messages = !self.cfg.notify_messages,
            Item::NotifyMentions => self.cfg.notify_mentions = !self.cfg.notify_mentions,
            Item::NotifyRequests => self.cfg.notify_requests = !self.cfg.notify_requests,
            Item::ShowConverts => {
                self.select.show_converts = !self.select.show_converts;
                self.select.refilter(&self.library);
                self.cfg.show_converts = self.select.show_converts;
                self.cfg.save();
                return;
            }
            Item::JourneySaveTo => {
                self.cfg.journey_save_to = self.cfg.journey_save_to.step(dir);
            }
            Item::JourneySaveOnLike => {
                self.cfg.journey_save_on_like = !self.cfg.journey_save_on_like;
            }
            Item::SongHeadings => {
                self.select
                    .set_headings(!self.select.headings, &self.library);
                self.select.write_lenses(&mut self.cfg);
                self.cfg.save();
                return;
            }
            // Act on Enter in `settings_key`.
            Item::SongsFolder | Item::TjaFolder | Item::DataFolder => return,
            Item::MasterVolume => {
                self.cfg.master_volume =
                    (self.cfg.master_volume + 0.05 * dir as f32).clamp(0.0, 1.0)
            }
            Item::MusicVolume => {
                self.cfg.music_volume = (self.cfg.music_volume + 0.05 * dir as f32).clamp(0.0, 1.0)
            }
            Item::FxVolume => {
                self.cfg.fx_volume = (self.cfg.fx_volume + 0.05 * dir as f32).clamp(0.0, 1.0)
            }
            Item::AudioBuffer => {
                let i = AUDIO_BUFFERS
                    .iter()
                    .position(|&b| b >= self.cfg.audio_buffer)
                    .unwrap_or(2);
                self.set_audio_buffer(
                    AUDIO_BUFFERS
                        [(i as i32 + dir).clamp(0, AUDIO_BUFFERS.len() as i32 - 1) as usize],
                );
            }
            Item::PresentMode => self.cfg.present = self.step_present(dir),
            // Each pick restarts the game, so Left/Right open the list rather than step through it.
            Item::Renderer => self.open_choices(item),
            Item::MenuVsync => self.cfg.menu_vsync = !self.cfg.menu_vsync,
            Item::HalfResolution => self.cfg.half_resolution = !self.cfg.half_resolution,
            Item::FpsCap => {
                let i = FPS_CAPS
                    .iter()
                    .position(|&c| c == self.cfg.fps_cap)
                    .unwrap_or(0) as i32;
                self.cfg.fps_cap = FPS_CAPS[(i + dir).rem_euclid(FPS_CAPS.len() as i32) as usize];
            }
            Item::ShowFps => self.cfg.show_fps = self.cfg.show_fps.step(dir),
            Item::SelectInfo => self.cfg.select_info = !self.cfg.select_info,
            Item::ClearLamps => {
                self.cfg.clear_lamps = !self.cfg.clear_lamps;
                self.select.clears_open = false;
            }
            Item::OriginalNames => self.cfg.original_names = !self.cfg.original_names,
            Item::Animations => self.cfg.animations = !self.cfg.animations,
            Item::Splash => self.cfg.splash = !self.cfg.splash,
            Item::EpilepsyWarning => self.cfg.epilepsy_warning = !self.cfg.epilepsy_warning,
            Item::LegacyMenu => {
                self.cfg.legacy_menu = !self.cfg.legacy_menu;
                // 1.0's song select has the main menu: it comes back from the tabs' old layout.
                self.cfg.main_menu = true;
                // No camera left on its way between the looks.
                self.menu_shift = None;
            }
            Item::MenuNotes => self.cfg.menu_notes = !self.cfg.menu_notes,
            Item::Letterbox => {
                self.cfg.letterbox = !self.cfg.letterbox;
                if self.cfg.letterbox && !self.fullscreen {
                    self.toggle_fullscreen(window);
                }
            }
            Item::LetterboxSize => {
                let sizes = self.letterbox_sizes();
                let area = |&(w, h): &(u32, u32)| w as u64 * h as u64;
                let now = area(&self.cfg.letterbox_size);
                let next = if dir > 0 {
                    sizes
                        .iter()
                        .filter(|s| area(s) > now)
                        .min_by_key(|s| area(s))
                } else {
                    sizes
                        .iter()
                        .filter(|s| area(s) < now)
                        .max_by_key(|s| area(s))
                };
                if let Some(&size) = next {
                    self.cfg.letterbox_size = size;
                }
            }
            Item::LetterboxX => {
                self.cfg.letterbox_pos.0 =
                    (self.cfg.letterbox_pos.0 + 5.0 * dir as f32).clamp(-100.0, 100.0)
            }
            Item::LetterboxY => {
                self.cfg.letterbox_pos.1 =
                    (self.cfg.letterbox_pos.1 + 5.0 * dir as f32).clamp(-100.0, 100.0)
            }
            Item::CheckUpdates => self.cfg.check_updates = !self.cfg.check_updates,
            // Acts on Enter in `settings_key`.
            Item::Update | Item::Changelog | Item::KrokodilKoban | Item::SongSelectLayout => return,
            Item::Fullscreen => self.toggle_fullscreen(window),
            Item::WindowSize => {
                // The next size up or down from the window's, in its aspect ratio while there is
                // one.
                let sizes = self.window_sizes();
                let area = (self.window_w * self.window_h) as u64;
                let aspect = layout::aspect_name(self.window_w as u32, self.window_h as u32);
                let step = |same: bool| {
                    let near = sizes
                        .iter()
                        .filter(|&&(w, h)| !same || layout::aspect_name(w, h) == aspect)
                        .map(|&(w, h)| ((w * h) as u64, (w, h)));
                    if dir > 0 {
                        near.filter(|&(a, _)| a > area)
                            .min_by_key(|&(a, _)| a)
                            .map(|(_, s)| s)
                    } else {
                        near.filter(|&(a, _)| a < area)
                            .max_by_key(|&(a, _)| a)
                            .map(|(_, s)| s)
                    }
                };
                let next = step(true).or_else(|| step(false));
                let next = next.as_ref();
                match next {
                    Some(&size) => self.window_request = Some(size),
                    None => self.toast(if dir > 0 {
                        tr!(
                            "the largest size that fits this screen",
                            "この画面に収まる最大のサイズです",
                            "это самый большой размер для экрана"
                        )
                        .into()
                    } else {
                        tr!(
                            "the smallest size there is",
                            "これが最小のサイズです",
                            "это самый маленький размер"
                        )
                        .into()
                    }),
                }
                return;
            }
            // Started with Enter in `settings_key`; arrows do nothing.
            Item::Calibrate | Item::ResetMapOffsets | Item::Guide => return,
            Item::LiveOffset => self.cfg.show_offset_hint = !self.cfg.show_offset_hint,
            Item::LiveOffsetUr => self.cfg.offset_hint_ur_scaled = !self.cfg.offset_hint_ur_scaled,
            Item::VsyncCompensation => self.cfg.vsync_compensation = !self.cfg.vsync_compensation,
            Item::VsyncTune => {
                self.cfg.vsync_tune_ms = (self.cfg.vsync_tune_ms
                    + d * if self.modifiers_shift { 5.0 } else { 1.0 })
                .clamp(-200.0, 200.0)
            }
            // Started with Enter in `settings_key`.
            Item::VsyncCalibrate => return,
            Item::ResumeDelay => {
                self.cfg.resume_delay_ms = (self.cfg.resume_delay_ms + 250.0 * d).clamp(0.0, 3000.0)
            }
            // Both act on Enter in `settings_key`.
            Item::PlayfieldArea | Item::InterfaceEditor | Item::PlayfieldReset => return,
            Item::PlayfieldPreset => {
                self.cycle_preset(dir);
                return;
            }
            Item::BackgroundDim => {
                self.cfg.bg_dim =
                    (((self.cfg.bg_dim + 0.05 * dir as f32) * 20.0).round() / 20.0).clamp(0.0, 1.0)
            }
            Item::UnfocusedVolume => {
                self.cfg.unfocused_volume =
                    (((self.cfg.unfocused_volume + 0.05 * dir as f32) * 20.0).round() / 20.0)
                        .clamp(0.0, 1.0)
            }
            Item::MenuNotesDim => {
                self.cfg.menu_notes_dim =
                    (((self.cfg.menu_notes_dim + 0.05 * dir as f32) * 20.0).round() / 20.0)
                        .clamp(0.0, 1.0)
            }
            Item::Rate => {
                let step = 0.05 * if self.modifiers_shift { 5.0 } else { 1.0 };
                self.cfg.rate = (((self.cfg.rate + step * d) * 100.0).round() / 100.0)
                    .clamp(RATE_RANGE.0, RATE_RANGE.1);
            }
            Item::RateKeepPitch => self.cfg.rate_keep_pitch = !self.cfg.rate_keep_pitch,
            Item::Skin => {
                self.request_skin_names();
                self.skin_choice_step = self.skin_choice_step.saturating_add(dir);
                return;
            }
            // Acts on Enter in `settings_key`.
            Item::SkinFolder | Item::CustomFolder | Item::MoveCustomMaps | Item::MoveCustomBack => {
                return;
            }
            Item::CalibrationBpm => {
                let (lo, hi) = calibrate::BPM_RANGE;
                self.cfg.calibration_bpm = (self.cfg.calibration_bpm + 5.0 * d).clamp(lo, hi);
            }
        }
        self.apply_volume();
        multiverse::set_note_colours(self.cfg.note_colours);
        if let (Some(a), Item::FxVolume | Item::Skin) = (&self.audio, item) {
            a.sfx(audio::Sfx::Don);
        }
        self.cfg.save();
    }

    fn set_update_channel(&mut self, channel: update::Channel) {
        self.updater.set_channel(channel);
        if update::BUILD.is_none() {
            self.toast(
                tr!(
                    "a local build doesn't update itself",
                    "ローカルビルドは自分で更新しません",
                    "локальная сборка не обновляется сама"
                )
                .into(),
            );
        }
    }

    /// Reopens the audio device with a buffer of `frames` (not during a song).
    fn set_audio_buffer(&mut self, frames: u32) {
        if self.behind_settings().is_some_and(|prev| prev.is_play()) {
            self.toast(
                tr!(
                    "change the audio buffer from song select",
                    "オーディオバッファは選曲画面で変えてください",
                    "меняйте аудиобуфер в выборе песни"
                )
                .into(),
            );
            return;
        }
        self.cfg.audio_buffer = frames;
        // The old stream must close before the new one opens.
        self.audio = None;
        self.audio = match Engine::new(self.cfg.audio_buffer) {
            Ok(a) => Some(a),
            Err(e) => {
                self.toast(
                    tr!("audio failed: {e}", "音声のエラー: {e}", "ошибка звука: {e}"; [] [e]),
                );
                None
            }
        };
        self.load_skin();
        self.refresh_status();
    }

    /// Opens the list of a list setting's choices.
    pub(super) fn open_choices(&mut self, item: Item) {
        if matches!(item, Item::Skin | Item::SkinPart(_)) {
            self.request_skin_names();
        }
        self.show_choices(item);
    }

    pub(super) fn show_choices(&mut self, item: Item) {
        let c = &self.cfg;
        let strings = |v: &mut dyn Iterator<Item = &str>| v.map(str::to_string).collect::<Vec<_>>();
        let (names, current, note) = match item {
            Item::TouchLayout => {
                let all = config::TouchLayout::ALL;
                (
                    strings(&mut all.iter().map(|l| l.name())),
                    all.iter().position(|&l| l == c.touch_layout),
                    String::new(),
                )
            }
            Item::UiFont => {
                let mut names = vec![built_in_text().to_string()];
                names.extend(system_font::families());
                let current = if c.ui_font.is_empty() {
                    Some(0)
                } else {
                    names
                        .iter()
                        .skip(1)
                        .position(|n| n == &c.ui_font)
                        .map(|i| i + 1)
                };
                (names, current, String::new())
            }
            Item::Language => {
                let all = lang::Lang::ALL;
                (
                    strings(&mut all.iter().map(|l| l.name())),
                    all.iter().position(|&l| l == c.language),
                    String::new(),
                )
            }
            Item::IdleScreen => (
                idle::MINUTES
                    .iter()
                    .map(|&m| idle::minutes_name(m))
                    .collect(),
                idle::MINUTES.iter().position(|&m| m == c.idle_minutes),
                String::new(),
            ),
            Item::Screenshots => {
                let all = config::ScreenshotTo::ALL;
                (
                    strings(&mut all.iter().map(|t| t.name())),
                    all.iter().position(|&t| t == c.screenshot_to),
                    String::new(),
                )
            }
            Item::SeasonalTheme => {
                let all = season::SeasonalTheme::ALL;
                (
                    strings(&mut all.iter().map(|t| t.name())),
                    all.iter().position(|&t| t == c.seasonal_theme),
                    String::new(),
                )
            }
            Item::CardFade => {
                let all = config::CardFade::ALL;
                (
                    strings(&mut all.iter().map(|t| t.name())),
                    all.iter().position(|&t| t == c.card_fade),
                    String::new(),
                )
            }
            Item::HitFlyStyle => {
                let all = config::HitFlyStyle::ALL;
                (
                    strings(&mut all.iter().map(|t| t.name())),
                    all.iter().position(|&t| t == c.hit_fly_style),
                    String::new(),
                )
            }
            Item::ShowFps => {
                let all = config::FpsOverlay::ALL;
                (
                    strings(&mut all.iter().map(|m| m.name())),
                    all.iter().position(|&m| m == c.show_fps),
                    String::new(),
                )
            }
            Item::AutoplayStyle => {
                let all = autoplay::Style::ALL;
                (
                    strings(&mut all.iter().map(|s| s.name())),
                    all.iter().position(|&s| s == c.autoplay.style),
                    String::new(),
                )
            }
            Item::AutoplayBinding => (
                strings(&mut autoplay::BINDINGS.iter().copied()),
                Some(c.autoplay.binding),
                String::new(),
            ),
            Item::Renderer => {
                let all = config::RENDERERS;
                (
                    strings(&mut all.iter().map(|&r| config::renderer_name(r))),
                    all.iter().position(|&r| r == c.graphics_api),
                    tr!(
                        "picking one restarts the game",
                        "選ぶとゲームが再起動します",
                        "выбор перезапустит игру"
                    )
                    .into(),
                )
            }
            Item::PresentMode => {
                let all = &self.present_modes;
                let note = if all.len() == 1 {
                    tr!(
                        "the only one this renderer has",
                        "このレンダラーはこれだけ",
                        "у этого рендера только он"
                    )
                } else {
                    tr!("during songs", "曲の間", "во время песен")
                };
                (
                    strings(&mut all.iter().map(|p| p.name())),
                    all.iter().position(|&p| p == c.present.within(all)),
                    note.into(),
                )
            }
            Item::AudioBuffer => {
                let rate = self.audio.as_ref().map(|a| a.rate).unwrap_or(48000);
                let names = AUDIO_BUFFERS
                    .iter()
                    .map(|&b| {
                        let ms = b as f64 / rate as f64 * 1000.0;
                        tr!("{b} frames ({ms:.1} ms)", "{b}フレーム ({ms:.1} ms)", "{b} кадров ({ms:.1} мс)"; [] [b, ms])
                    })
                    .collect();
                (
                    names,
                    AUDIO_BUFFERS.iter().position(|&b| b == c.audio_buffer),
                    format!("{rate} Hz"),
                )
            }
            Item::OffsetScale => (
                strings(
                    &mut config::OffsetScale::ALL
                        .iter()
                        .map(|&scale| offset_scale_name(scale)),
                ),
                config::OffsetScale::ALL
                    .iter()
                    .position(|&scale| scale == c.offset_scale),
                String::new(),
            ),
            Item::UpdateChannel => {
                let all = [update::Channel::Stable, update::Channel::Dev];
                let running = update::BUILD_CHANNEL.name();
                (
                    strings(&mut all.iter().map(|ch| ch.name())),
                    all.iter().position(|&ch| ch == self.updater.channel()),
                    tr!("running {running}", "実行中: {running}", "запущен {running}"; [] [running]),
                )
            }
            Item::Accent => (
                strings(&mut render::ACCENTS.iter().map(|a| a.0)),
                render::ACCENTS.iter().position(|a| a.1 == c.accent),
                String::new(),
            ),
            Item::WindowSize => {
                let sizes = self.window_sizes();
                let now = (self.window_w as u32, self.window_h as u32);
                let type_size = tr!("Type a size", "サイズを入力", "Ввести размер").to_string();
                let names = std::iter::once(type_size)
                    .chain(
                        sizes
                            .iter()
                            .map(|&(w, h)| format!("{w} x {h}   {}", layout::aspect_name(w, h))),
                    )
                    .collect();
                let current = sizes
                    .iter()
                    .position(|&s| s == now && !self.fullscreen)
                    .map(|i| i + 1);
                let (mw, mh) = self.monitor_size;
                (
                    names,
                    current,
                    tr!("screen {mw}x{mh}", "画面 {mw}x{mh}", "экран {mw}x{mh}"; [] [mw, mh]),
                )
            }
            Item::LetterboxSize => {
                let sizes = self.letterbox_sizes();
                let type_size = tr!("Type a size", "サイズを入力", "Ввести размер").to_string();
                let names = std::iter::once(type_size)
                    .chain(
                        sizes
                            .iter()
                            .map(|&(w, h)| format!("{w} x {h}   {}", layout::aspect_name(w, h))),
                    )
                    .collect();
                let current = sizes
                    .iter()
                    .position(|&s| s == c.letterbox_size)
                    .map(|i| i + 1);
                let (mw, mh) = self.monitor_size;
                (
                    names,
                    current,
                    tr!("screen {mw}x{mh}", "画面 {mw}x{mh}", "экран {mw}x{mh}"; [] [mw, mh]),
                )
            }
            Item::InterfaceHides => {
                let names = hud::Part::ALL
                    .iter()
                    .map(|&p| {
                        format!(
                            "{}  {}",
                            if c.interface_hides.has(p) {
                                "[x]"
                            } else {
                                "[ ]"
                            },
                            p.label()
                        )
                    })
                    .collect();
                (
                    names,
                    None,
                    tr!(
                        "hidden when toggled off",
                        "オフにした時に隠すもの",
                        "прячется при выключении"
                    )
                    .into(),
                )
            }
            Item::NoteColours => {
                let own = c.note_colours.custom;
                let custom = format!(
                    "{}  #{:06x} / #{:06x}",
                    mod_setup::multiverse::palette_label(multiverse::CUSTOM),
                    own[0],
                    own[1]
                );
                let names = (0..multiverse::PALETTES.len())
                    .map(|i| mod_setup::multiverse::palette_label(i).to_string())
                    .chain(std::iter::once(custom))
                    .collect();
                (
                    names,
                    Some(c.note_colours.palette),
                    tr!("don / kat", "ドン / カッ", "дон / кат").into(),
                )
            }
            Item::SkinParts => {
                let names = skin::Part::ALL
                    .iter()
                    .map(|&p| {
                        format!(
                            "{}:  {}",
                            p.label(),
                            self.skin_source_name(c.skin_parts.get(p))
                        )
                    })
                    .collect();
                (
                    names,
                    None,
                    tr!(
                        "Enter: where it comes from",
                        "Enter: 出どころを選ぶ",
                        "Enter: откуда берётся"
                    )
                    .into(),
                )
            }
            Item::SkinPart(i) => {
                let Some(&part) = skin::Part::ALL.get(i) else {
                    return;
                };
                let skins = &self.skin_names;
                let main = if c.skin.is_empty() {
                    built_in_text().to_string()
                } else {
                    c.skin.clone()
                };
                let picked = tr!("The skin picked ({main})", "選んだスキン ({main})", "Выбранный скин ({main})"; [] [main]);
                let names: Vec<String> = [picked, tr!("Built-in", "内蔵", "Встроенный").into()]
                    .into_iter()
                    .chain(skins.iter().cloned())
                    .collect();
                let current = match c.skin_parts.get(part) {
                    skin::Source::Main => Some(0),
                    skin::Source::BuiltIn => Some(1),
                    skin::Source::Skin(n) => skins.iter().position(|s| s == n).map(|k| k + 2),
                };
                (
                    names,
                    current,
                    tr!(
                        "Esc: back to the parts",
                        "Esc: パーツに戻る",
                        "Esc: назад к частям"
                    )
                    .into(),
                )
            }
            Item::Skin => {
                let n = self.skin_names.len();
                let note =
                    tr!("{n} installed", "{n}個インストール済み", "установлено: {n}"; [] [n]);
                let names: Vec<String> = std::iter::once(built_in_text().to_string())
                    .chain(self.skin_names.iter().cloned())
                    .collect();
                let current = if c.skin.is_empty() {
                    Some(0)
                } else {
                    names
                        .iter()
                        .skip(1)
                        .position(|n| *n == c.skin)
                        .map(|i| i + 1)
                };
                (names, current, note)
            }
            Item::SongsFolder => {
                let mut names = vec![
                    type_path(),
                    tr!(
                        "Find osu!'s Songs folder automatically",
                        "osu!のSongsフォルダを自動で探す",
                        "Искать папку Songs osu! самому"
                    )
                    .to_string(),
                ];
                if !cfg!(target_os = "android") {
                    names.insert(0, browse_text());
                }
                let note = match (&c.songs_folder, self.song_dirs.first()) {
                    (Some(dir), _) => dir.display().to_string(),
                    (None, Some(dir)) => {
                        let dir = dir.display();
                        tr!("found {dir}", "見つけた: {dir}", "найдена {dir}"; [] [dir])
                    }
                    (None, None) => tr!("none found", "見つかりません", "не найдена").into(),
                };
                (names, None, note)
            }
            Item::TjaFolder => {
                let mut names = vec![
                    type_path(),
                    tr!(
                        "Tja beside the taiko.rs maps",
                        "taiko.rs譜面の隣のTja",
                        "Tja рядом с картами taiko.rs"
                    )
                    .to_string(),
                ];
                if !cfg!(target_os = "android") {
                    names.insert(0, browse_text());
                }
                let note = self
                    .tja_dir
                    .as_ref()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default();
                (names, None, note)
            }
            Item::DataFolder => {
                let mut names = vec![
                    type_path(),
                    tr!(
                        "Back to the usual places",
                        "いつもの場所に戻す",
                        "Вернуть в обычные места"
                    )
                    .to_string(),
                ];
                if !cfg!(target_os = "android") {
                    names.insert(0, browse_text());
                }
                (
                    names,
                    None,
                    config::data_dir()
                        .map(|d| d.display().to_string())
                        .unwrap_or_default(),
                )
            }
            _ => return,
        };
        self.settings_ui.choices = Some(Choices::new(item, names, current, note));
    }

    /// Uses row `i` of the open list of choices and closes it.
    pub(super) fn pick_choice(&mut self, i: usize) {
        let Some(list) = self.settings_ui.choices.take() else {
            return;
        };
        let Some(name) = list.names.get(i) else {
            return;
        };
        match list.item {
            Item::TouchLayout => self.cfg.touch_layout = config::TouchLayout::ALL[i],
            Item::Screenshots => self.cfg.screenshot_to = config::ScreenshotTo::ALL[i],
            Item::SeasonalTheme => self.cfg.seasonal_theme = season::SeasonalTheme::ALL[i],
            Item::CardFade => self.cfg.card_fade = config::CardFade::ALL[i],
            Item::HitFlyStyle => self.cfg.hit_fly_style = config::HitFlyStyle::ALL[i],
            Item::ShowFps => self.cfg.show_fps = config::FpsOverlay::ALL[i],
            Item::IdleScreen => self.cfg.idle_minutes = idle::MINUTES[i],
            Item::AutoplayStyle => self.cfg.autoplay.style = autoplay::Style::ALL[i],
            Item::AutoplayBinding => self.cfg.autoplay.binding = i,
            Item::UiFont => {
                let family = if i == 0 { "" } else { name.as_str() };
                if system_font::select(family) {
                    self.cfg.ui_font = family.to_string();
                } else {
                    self.toast(
                        tr!(
                            "Could not load this font",
                            "フォントを読み込めません",
                            "Не удалось загрузить шрифт"
                        )
                        .into(),
                    );
                }
            }
            Item::Language => self.cfg.language = lang::Lang::ALL[i],
            Item::PresentMode => {
                self.cfg.present = self
                    .present_modes
                    .get(i)
                    .copied()
                    .unwrap_or(PresentChoice::Fifo)
            }
            Item::Renderer if config::RENDERERS[i] != self.cfg.graphics_api => {
                self.cfg.graphics_api = config::RENDERERS[i].to_string();
                self.restart_for_renderer();
            }
            Item::Renderer => {}
            Item::AudioBuffer if Some(i) != list.current => self.set_audio_buffer(AUDIO_BUFFERS[i]),
            Item::UpdateChannel => {
                self.set_update_channel([update::Channel::Stable, update::Channel::Dev][i])
            }
            Item::OffsetScale => self.set_offset_scale(config::OffsetScale::ALL[i]),
            Item::Accent => self.cfg.accent = render::ACCENTS[i].1,
            Item::NoteColours => self.cfg.note_colours.palette = i,
            Item::InterfaceHides => {
                // A tick on or off; the list stays open there.
                if let Some(&p) = hud::Part::ALL.get(i) {
                    self.cfg.interface_hides.toggle(p);
                }
                self.cfg.save();
                self.open_choices(Item::InterfaceHides);
                if let Some(ch) = &mut self.settings_ui.choices {
                    ch.cursor = i;
                }
                return;
            }
            Item::WindowSize if i == 0 => {
                self.start_edit(Item::WindowSize);
                return;
            }
            Item::LetterboxSize if i == 0 => {
                self.start_edit(Item::LetterboxSize);
                return;
            }
            Item::LetterboxSize => {
                if let Some(&size) = self.letterbox_sizes().get(i - 1) {
                    self.cfg.letterbox_size = size;
                }
            }
            Item::WindowSize => {
                self.window_request = self.window_sizes().get(i - 1).copied();
                return;
            }
            Item::SkinParts => {
                self.open_choices(Item::SkinPart(i));
                return;
            }
            Item::SkinPart(p) => {
                let source = match i {
                    0 => skin::Source::Main,
                    1 => skin::Source::BuiltIn,
                    _ => skin::Source::Skin(name.clone()),
                };
                if let Some(&part) = skin::Part::ALL.get(p)
                    && *self.cfg.skin_parts.get(part) != source
                {
                    self.cfg.skin_parts.set(part, source);
                    self.load_skin();
                }
                self.cfg.save();
                self.reopen_skin_parts(p);
                return;
            }
            Item::Skin => {
                let skin = if i == 0 { String::new() } else { name.clone() };
                if skin != self.cfg.skin {
                    self.cfg.skin = skin;
                    self.skin_preview_pending = true;
                    self.load_skin();
                } else if !self.skin_preview_pending
                    && let Some(a) = &self.audio
                {
                    a.sfx(audio::Sfx::Don);
                }
            }
            Item::DataFolder => {
                let i = if cfg!(target_os = "android") {
                    i + 1
                } else {
                    i
                };
                match i {
                    0 => self.browse_folder(Item::DataFolder),
                    1 => self.start_edit(Item::DataFolder),
                    _ => {
                        if let Err(e) = self.move_data_to(None) {
                            self.toast(e);
                        }
                    }
                }
                return;
            }
            Item::SongsFolder => {
                // Without the "Browse..." row (Android) the others move up one.
                let i = if cfg!(target_os = "android") {
                    i + 1
                } else {
                    i
                };
                match i {
                    0 => self.browse_folder(Item::SongsFolder),
                    1 => self.start_edit(Item::SongsFolder),
                    _ => {
                        if let Err(e) = self.set_songs_folder(None) {
                            self.toast(e);
                        }
                    }
                }
                return;
            }
            Item::TjaFolder => {
                let i = if cfg!(target_os = "android") {
                    i + 1
                } else {
                    i
                };
                match i {
                    0 => self.browse_folder(Item::TjaFolder),
                    1 => self.start_edit(Item::TjaFolder),
                    _ => {
                        if let Err(e) = self.set_tja_folder(None) {
                            self.toast(e);
                        }
                    }
                }
                return;
            }
            _ => return,
        }
        multiverse::set_note_colours(self.cfg.note_colours);
        self.cfg.save();
    }

    /// Starts typing a value for `item`, beginning with the one it has.
    pub(super) fn start_edit(&mut self, item: Item) {
        let c = &self.cfg;
        let text = match item {
            Item::LetterboxSize => format!("{}x{}", c.letterbox_size.0, c.letterbox_size.1),
            Item::LetterboxX => format!("{:.0}", c.letterbox_pos.0),
            Item::LetterboxY => format!("{:.0}", c.letterbox_pos.1),
            Item::ScrollSpeed => format!("{:.2}", c.scroll_speed),
            Item::Rate => format!("{:.2}", c.rate),
            Item::Offset => format!("{:.0}", c.shown_offset()),
            Item::VisualOffset => format!("{:.0}", c.visual_offset_ms),
            Item::VsyncTune => format!("{:.0}", c.vsync_tune_ms),
            Item::CalibrationBpm => format!("{:.0}", c.calibration_bpm),
            Item::ResumeDelay => format!("{:.2}", c.resume_delay_ms / 1000.0),
            Item::MasterVolume => format!("{:.0}", c.master_volume * 100.0),
            Item::MusicVolume => format!("{:.0}", c.music_volume * 100.0),
            Item::FxVolume => format!("{:.0}", c.fx_volume * 100.0),
            Item::BackgroundDim => format!("{:.0}", c.bg_dim * 100.0),
            Item::MenuNotesDim => format!("{:.0}", c.menu_notes_dim * 100.0),
            Item::UnfocusedVolume => format!("{:.0}", c.unfocused_volume * 100.0),
            Item::FpsCap => c.fps_cap.to_string(),
            Item::AccentHue => format!("#{:06x}", c.accent),
            Item::DonColour => format!("#{:06x}", c.note_colours.don()),
            Item::KatColour => format!("#{:06x}", c.note_colours.kat()),
            Item::WindowSize => format!("{:.0}x{:.0}", self.window_w, self.window_h),
            Item::SongsFolder => c
                .songs_folder
                .as_ref()
                .or(self.song_dirs.first())
                .map(|d| d.display().to_string())
                .unwrap_or_default(),
            Item::TjaFolder => self
                .tja_dir
                .as_ref()
                .map(|d| d.display().to_string())
                .unwrap_or_default(),
            Item::DataFolder => config::data_dir()
                .map(|d| d.display().to_string())
                .unwrap_or_default(),
            _ => return,
        };
        if let Some(i) = settings::ITEMS.iter().position(|(_, it)| *it == item) {
            self.settings_ui.cursor = i;
        }
        self.settings_ui.editing = Some(Edit::new(item, text));
    }

    /// Keys while typing a setting's value: Enter sets it, Esc leaves it as it was.
    pub(super) fn edit_key(&mut self, code: KeyCode, text: Option<&str>) {
        let ctrl = self.modifiers_ctrl;
        let Some(edit) = &mut self.settings_ui.editing else {
            return;
        };
        let max = if matches!(
            edit.item,
            Item::SongsFolder | Item::TjaFolder | Item::DataFolder
        ) {
            400
        } else {
            12
        };
        match code {
            KeyCode::Escape => self.settings_ui.editing = None,
            KeyCode::Enter | KeyCode::NumpadEnter => {
                let Some(edit) = self.settings_ui.editing.take() else {
                    return;
                };
                if let Err(e) = self.apply_typed(edit.item, &edit.text) {
                    self.toast(e);
                    self.settings_ui.editing = Some(Edit {
                        fresh: false,
                        ..edit
                    });
                }
            }
            KeyCode::Backspace => edit.backspace(),
            KeyCode::ArrowLeft
            | KeyCode::ArrowRight
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::Delete => {
                edit.nav(code);
            }
            _ if ctrl => {}
            _ => {
                if let Some(text) = text {
                    edit.type_text(text, max);
                }
            }
        }
    }

    /// Sets `item` to a typed value.
    pub(super) fn apply_typed(&mut self, item: Item, text: &str) -> Result<(), String> {
        if item == Item::ScrollSpeed && self.mid_song() {
            return Err(scroll_in_select().into());
        }
        let number = || {
            parse_number(text).ok_or_else(|| {
                tr!("type a number", "数字を入力してください", "введите число").to_string()
            })
        };
        let percent = || number().map(|n| (n / 100.0).clamp(0.0, 1.0) as f32);
        let c = &mut self.cfg;
        match item {
            Item::LetterboxX => c.letterbox_pos.0 = number()?.round().clamp(-100.0, 100.0) as f32,
            Item::LetterboxY => c.letterbox_pos.1 = number()?.round().clamp(-100.0, 100.0) as f32,
            Item::ScrollSpeed => {
                c.scroll_speed = ((number()? * 100.0).round() / 100.0).clamp(0.3, 4.0)
            }
            Item::Rate => {
                c.rate = ((number()? * 100.0).round() / 100.0).clamp(RATE_RANGE.0, RATE_RANGE.1)
            }
            Item::Offset => c.set_shown_offset(number()?.round().clamp(-1000.0, 1000.0)),
            Item::VisualOffset => c.visual_offset_ms = number()?.round().clamp(-1000.0, 1000.0),
            Item::VsyncTune => c.vsync_tune_ms = number()?.round().clamp(-200.0, 200.0),
            Item::CalibrationBpm => {
                c.calibration_bpm = number()?
                    .round()
                    .clamp(calibrate::BPM_RANGE.0, calibrate::BPM_RANGE.1)
            }
            Item::ResumeDelay => {
                c.resume_delay_ms = (number()? * 1000.0).round().clamp(0.0, 3000.0)
            }
            Item::MasterVolume => c.master_volume = percent()?,
            Item::MusicVolume => c.music_volume = percent()?,
            Item::FxVolume => c.fx_volume = percent()?,
            Item::BackgroundDim => c.bg_dim = percent()?,
            Item::MenuNotesDim => c.menu_notes_dim = percent()?,
            Item::UnfocusedVolume => c.unfocused_volume = percent()?,
            Item::FpsCap => {
                let fps = number()?.round();
                c.fps_cap = if fps <= 0.0 {
                    0
                } else {
                    fps.clamp(30.0, 10000.0) as u32
                };
            }
            Item::AccentHue => {
                let t = text.trim();
                let hex = if t.starts_with('#') {
                    t.to_string()
                } else {
                    format!("#{t}")
                };
                c.accent = render::parse_accent(t)
                    .or_else(|| render::parse_accent(&hex))
                    .ok_or(tr!(
                        "type a colour like #ff8800",
                        "#ff8800のように色を入力",
                        "введите цвет вроде #ff8800"
                    ))?;
            }
            Item::LetterboxSize => {
                let (w, h) = layout::parse_size(text).ok_or(tr!(
                    "type a size like 1280x720",
                    "1280x720のようにサイズを入力",
                    "введите размер вроде 1280x720"
                ))?;
                let (mw, mh) = self.monitor_size;
                if w > mw || h > mh {
                    return Err(
                        tr!("{w}x{h} is bigger than the screen ({mw}x{mh})", "{w}x{h}は画面 ({mw}x{mh}) より大きいです", "{w}x{h} больше экрана ({mw}x{mh})"; [] [w, h, mw, mh]),
                    );
                }
                if w < MIN_WINDOW.0 as u32 || h < MIN_WINDOW.1 as u32 {
                    return Err(
                        tr!("at least {}x{}", "{}x{}以上", "минимум {}x{}"; [MIN_WINDOW.0, MIN_WINDOW.1] []),
                    );
                }
                c.letterbox_size = (w, h);
            }
            Item::WindowSize => {
                let (w, h) = layout::parse_size(text).ok_or(tr!(
                    "type a size like 1280x720",
                    "1280x720のようにサイズを入力",
                    "введите размер вроде 1280x720"
                ))?;
                let (mw, mh) = self.monitor_size;
                if w > mw || h > mh {
                    return Err(
                        tr!("{w}x{h} is bigger than the screen ({mw}x{mh})", "{w}x{h}は画面 ({mw}x{mh}) より大きいです", "{w}x{h} больше экрана ({mw}x{mh})"; [] [w, h, mw, mh]),
                    );
                }
                self.window_request = Some((w, h));
                return Ok(());
            }
            Item::DonColour | Item::KatColour => {
                let typed = multiverse::parse_hex(text).ok_or(tr!(
                    "type a colour like #eb452c",
                    "#eb452cのように色を入力",
                    "введите цвет вроде #eb452c"
                ))?;
                let (don, kat) = (c.note_colours.don(), c.note_colours.kat());
                c.note_colours = if item == Item::DonColour {
                    multiverse::Colours::own(typed, kat)
                } else {
                    multiverse::Colours::own(don, typed)
                };
            }
            Item::SongsFolder | Item::TjaFolder | Item::DataFolder => {
                let t = text.trim().trim_matches('"');
                let path = match (t.strip_prefix("~/"), std::env::var_os("HOME")) {
                    (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
                    _ => PathBuf::from(t),
                };
                return match item {
                    Item::SongsFolder => self.set_songs_folder(Some(path)),
                    Item::TjaFolder => self.set_tja_folder(Some(path)),
                    _ => self.move_data_to(Some(path)),
                };
            }
            _ => return Ok(()),
        }
        self.apply_volume();
        multiverse::set_note_colours(self.cfg.note_colours);
        self.cfg.save();
        Ok(())
    }

    /// How the settings name where a skin part comes from.
    fn skin_source_name(&self, source: &skin::Source) -> String {
        match source {
            skin::Source::Main if self.cfg.skin.is_empty() => {
                let skin = built_in_text();
                tr!("the skin ({skin})", "スキン ({skin})", "скин ({skin})"; [] [skin])
            }
            skin::Source::Main => {
                let skin = &self.cfg.skin;
                tr!("the skin ({skin})", "スキン ({skin})", "скин ({skin})"; [] [skin])
            }
            skin::Source::BuiltIn => built_in_text().into(),
            skin::Source::Skin(name) => name.clone(),
        }
    }

    /// The list of skin parts, open at part `i`.
    fn reopen_skin_parts(&mut self, i: usize) {
        self.open_choices(Item::SkinParts);
        if let Some(ch) = &mut self.settings_ui.choices {
            ch.cursor = i;
        }
    }

    /// One control chord has one owner; drum keys keep their separate single-key bindings.
    fn free_control_chord(&mut self, item: Item, chord: keys::Chord) {
        let mut bumped = Vec::new();
        for (i, h) in keys::Hotkey::ALL.iter().copied().enumerate() {
            if item == Item::Hotkey(i) {
                continue;
            }
            let occupied =
                self.cfg.hotkeys.get(h).is_some_and(|c| {
                    c == chord || (c == h.default() && h.defaults().contains(&chord))
                });
            if occupied {
                self.cfg.hotkeys.set(h, None);
                bumped.push(h.label().to_string());
            }
        }
        for i in 0..self.cfg.preset_keys.len() {
            if item != Item::PresetKey(i) && self.cfg.preset_keys[i] == chord {
                self.cfg.preset_keys[i] = keys::Chord::plain(config::NO_KEY);
                bumped.push(Item::PresetKey(i).label().to_string());
            }
        }
        if item != Item::InterfaceKey && self.cfg.interface_key == chord {
            self.cfg.interface_key = keys::Chord::plain(config::NO_KEY);
            bumped.push(Item::InterfaceKey.label().to_string());
        }
        if !bumped.is_empty() {
            self.toast(tr!("{}: key moved to {}", "{}: キーを{}に移動", "{}: клавиша перенесена в {}"; [bumped.join(", "), item.label()] []));
        }
    }

    pub(super) fn settings_key(&mut self, code: KeyCode, window: Option<&Window>) {
        if let Some(p) = &mut self.settings_ui.choices {
            match code {
                KeyCode::ArrowUp => p.move_cursor(-1),
                KeyCode::ArrowDown => p.move_cursor(1),
                KeyCode::PageUp => p.move_cursor(-8),
                KeyCode::PageDown => p.move_cursor(8),
                KeyCode::Home => p.move_cursor(-(p.names.len() as i32)),
                KeyCode::End => p.move_cursor(p.names.len() as i32),
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                    if code != KeyCode::Space || !p.searchable() =>
                {
                    if let Some(i) = p.selected() {
                        self.pick_choice(i);
                    }
                }
                // From one part's skins, back to the parts.
                KeyCode::Escape | KeyCode::Backspace if let Item::SkinPart(i) = p.item => {
                    self.reopen_skin_parts(i)
                }
                KeyCode::Escape | KeyCode::Backspace | KeyCode::Tab => {
                    self.settings_ui.choices = None
                }
                _ => {}
            }
            return;
        }
        if let Some(item) = self.settings_ui.binding.take() {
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
            if !matches!(item, Item::Key(_)) && modifier {
                // Held for the key to come.
                self.settings_ui.binding = Some(item);
                return;
            }
            let modified_control = !matches!(item, Item::Key(_)) && self.chord(code).modified();
            if code == KeyCode::Delete && !modified_control {
                match item {
                    Item::Key(slot) => {
                        self.cfg.keys[slot] = config::NO_KEY;
                        self.cfg.pad_keys[slot] = None;
                    }
                    Item::PresetKey(slot) => {
                        self.cfg.preset_keys[slot] = keys::Chord::plain(config::NO_KEY)
                    }
                    Item::InterfaceKey => {
                        self.cfg.interface_key = keys::Chord::plain(config::NO_KEY)
                    }
                    Item::Hotkey(i) => {
                        self.cfg.hotkeys.set(keys::Hotkey::ALL[i], None);
                    }
                    _ => {}
                }
                self.toast(tr!("{}: no key", "{}: キーなし", "{}: без клавиши"; [item.label()] []));
                self.cfg.save();
                return;
            }
            let chord = self.chord(code);
            let own =
                matches!(item, Item::Hotkey(i) if keys::Hotkey::ALL[i].defaults().contains(&chord));
            if code != KeyCode::Escape
                && !matches!(item, Item::Key(_))
                && keys::menu_key(chord)
                && !own
            {
                self.toast(tr!("{} runs the menus: pick another key", "{}はメニューのキーです: 別のキーを選んでください", "{} нужна меню: выберите другую клавишу"; [chord.name()] []));
                return;
            }
            if code != KeyCode::Escape || modified_control {
                match item {
                    Item::Hotkey(i) => {
                        let h = keys::Hotkey::ALL[i];
                        let chord = keys::Chord {
                            key: code,
                            ctrl: self.modifiers_ctrl,
                            shift: self.modifiers_shift,
                            alt: self.modifiers_alt,
                            super_key: self.modifiers_super,
                        };
                        if self.cfg.keys.contains(&code)
                            && !chord.modified()
                            && h.places()
                                .iter()
                                .any(|p| matches!(p, keys::Place::Play | keys::Place::Paused))
                        {
                            self.toast(tr!("{} is a drum key", "{}は太鼓のキーです", "{} — клавиша барабана"; [config::key_name(code)] []));
                            return;
                        }
                        self.free_control_chord(item, chord);
                        if let Some(other) = self.cfg.hotkeys.set(h, Some(chord)) {
                            self.toast(tr!("{} now has no key ({} was its)", "{}はキーなしになりました ({}だったもの)", "у «{}» больше нет клавиши (была {})"; [other.label(), chord.name()] []));
                        }
                    }
                    Item::InterfaceKey => {
                        if self.cfg.keys.contains(&code) && !self.chord(code).modified() {
                            self.toast(tr!("{} is a drum key", "{}は太鼓のキーです", "{} — клавиша барабана"; [config::key_name(code)] []));
                            return;
                        }
                        let chord = self.chord(code);
                        self.free_control_chord(item, chord);
                        self.cfg.interface_key = chord;
                    }
                    Item::Key(slot) => {
                        if !self.bind_drum_key(slot, code) {
                            return;
                        }
                    }
                    Item::PresetKey(slot) => {
                        let chord = self.chord(code);
                        if self.cfg.keys.contains(&code) && !chord.modified() {
                            self.toast(tr!("{} is a drum key", "{}は太鼓のキーです", "{} — клавиша барабана"; [config::key_name(code)] []));
                            return;
                        }
                        self.free_control_chord(item, chord);
                        self.cfg.preset_keys[slot] = chord;
                    }
                    _ => {}
                }
                self.cfg.save();
            }
            return;
        }
        if self.settings_ui.dropdown.is_some() {
            self.dropdown_key(code);
            return;
        }
        let item = self.settings_ui.item();
        if code == KeyCode::Backspace && item.kind() == settings::Kind::Key {
            let d = Config::default();
            match item {
                Item::Key(slot) => {
                    let key = d.keys[slot];
                    if let Some(other) = self.cfg.keys.iter().position(|&k| k == key) {
                        self.cfg.keys[other] = self.cfg.keys[slot];
                    }
                    self.cfg.keys[slot] = key;
                    let button = d.pad_keys[slot];
                    if let Some(other) = self.cfg.pad_keys.iter().position(|&b| b == button) {
                        self.cfg.pad_keys[other] = self.cfg.pad_keys[slot];
                    }
                    self.cfg.pad_keys[slot] = button;
                }
                Item::PresetKey(slot) => self.cfg.preset_keys[slot] = d.preset_keys[slot],
                Item::InterfaceKey => self.cfg.interface_key = d.interface_key,
                Item::Hotkey(i) => {
                    let h = keys::Hotkey::ALL[i];
                    if let Some(other) = self.cfg.hotkeys.set(h, h.first_key()) {
                        self.toast(tr!("{} now has no key", "{}はキーなしになりました", "у «{}» больше нет клавиши"; [other.label()] []));
                    }
                }
                _ => {}
            }
            self.cfg.save();
            return;
        }
        match code {
            KeyCode::ArrowUp => self.settings_ui.move_cursor(-1),
            KeyCode::ArrowDown => self.settings_ui.move_cursor(1),
            KeyCode::PageUp | KeyCode::PageDown if !self.settings_ui.search.is_empty() => {
                self.settings_ui
                    .move_cursor(if code == KeyCode::PageDown { 8 } else { -8 });
            }
            KeyCode::PageUp | KeyCode::PageDown => {
                let n = settings::SECTIONS.len() as i32;
                let dir = if code == KeyCode::PageDown { 1 } else { -1 };
                let next = (self.settings_ui.section() as i32 + dir).rem_euclid(n) as usize;
                self.settings_ui.cursor = settings::section_start(next);
            }
            KeyCode::ArrowLeft => self.adjust_setting(item, -1, window),
            KeyCode::ArrowRight => self.adjust_setting(item, 1, window),
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space if item == Item::Calibrate => {
                self.start_calibration_as(false)
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space if item == Item::Guide => {
                self.guide.page = Some(0)
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::ResetMapOffsets =>
            {
                self.press_reset_map_offsets()
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::VsyncCalibrate =>
            {
                self.start_calibration_as(true)
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::PlayfieldArea =>
            {
                self.open_layout_editor()
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::InterfaceEditor =>
            {
                self.open_hud_editor()
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::PlayfieldPreset =>
            {
                self.open_dropdown()
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space if item == Item::SkinFolder => {
                self.open_skins_folder()
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::CustomFolder =>
            {
                self.open_custom_folder()
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::MoveCustomMaps =>
            {
                self.look_for_custom_maps(true)
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::MoveCustomBack =>
            {
                self.move_custom_maps_back()
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space if item.kind() == Kind::List => {
                self.open_choices(item)
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item.kind() == Kind::Value =>
            {
                self.start_edit(item)
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space if item == Item::Update => {
                self.update_now()
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::KrokodilKoban && self.settings_ui.krokodil =>
            {
                match library::launch_osu() {
                    Ok(()) => self.quit = true,
                    Err(e) => self.toast(e),
                }
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::SongSelectLayout =>
            {
                self.reset_song_layout();
                self.toast(
                    tr!(
                        "song select: the usual layout",
                        "選曲画面: いつものレイアウト",
                        "выбор песни: обычный макет"
                    )
                    .into(),
                );
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space if item == Item::Changelog => {
                self.changelog = Some(changelog::View::recent(false))
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                if item == Item::PlayfieldReset =>
            {
                self.cfg.playfield_area = Area::FULL;
                self.cfg.save();
                self.toast(
                    tr!(
                        "playfield fills the screen",
                        "プレイフィールドを全画面にしました",
                        "поле на весь экран"
                    )
                    .into(),
                );
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                self.adjust_setting(item, 1, window)
            }
            KeyCode::Tab
                if !self.cfg.drum_menus
                    && self.behind_settings().is_some_and(|prev| prev.is_select()) =>
            {
                self.open_multiplayer();
            }
            KeyCode::Escape | KeyCode::Tab | KeyCode::F1 => self.close_settings(),
            _ => {}
        }
    }
}
