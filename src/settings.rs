//! Settings tab: the list of options and how it is drawn. Values are read and changed by the
//! caller (it owns the config, audio engine and window).

use std::cell::Cell;

use crate::hit::{Canvas, Hit};
use crate::render::{Glide, accent, approach, rgba};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    ScrollSpeed,
    PlayfieldArea,
    InterfaceEditor,
    PlayfieldPreset,
    PlayfieldReset,
    Rate,
    RateKeepPitch,
    Offset,
    VisualOffset,
    Calibrate,
    CalibrationBpm,
    LiveOffset,
    LiveOffsetUr,
    VsyncCompensation,
    VsyncTune,
    VsyncCalibrate,
    ResumeDelay,
    Interface,
    InterfaceHides,
    /// Song select's layout (dragged): Enter puts it back.
    SongSelectLayout,
    InterfaceKey,
    /// How autoplay hits (taiko_arranger's): playstyle, binding, hand.
    AutoplayStyle,
    AutoplayBinding,
    AutoplayLeftHanded,
    /// Which skin each part of the playfield and interface comes from.
    SkinParts,
    /// The choices for one of them (`skin::Part::ALL[i]`): the list it opens, not a row.
    SkinPart(usize),
    Key(usize),
    /// Previous (0) / next (1) playfield preset key.
    PresetKey(usize),
    /// `keys::Hotkey::ALL[i]`'s key.
    Hotkey(usize),
    TouchLayout,
    Screenshots,
    Language,
    UiFont,
    ShowPlayfieldSize,
    WheelResize,
    KiaiEffects,
    PreviewDrum,
    MenuGlitch,
    BlackLane,
    TrueNotes,
    CalmMaps,
    DrumMenus,
    AltF4LeavesMap,
    HideGreat,
    /// Sudden Death / Perfect fails start the map over (`Config::fail_restart`).
    FailRestart,
    InstantRestart,
    ChatFilter,
    MessageSound,
    LobbyAlerts,
    NotifyPlaying,
    NotifyOnline,
    NotifyMessages,
    NotifyMentions,
    NotifyRequests,
    ShowConverts,
    SongHeadings,
    SongsFolder,
    JourneySaveTo,
    JourneySaveOnLike,
    /// The folder TJA charts are read from (`tja_maps::folder`).
    TjaFolder,
    DataFolder,
    CustomFolder,
    /// Moves taiko.rs's maps out of osu!'s Songs folder (`custom::migrate`).
    MoveCustomMaps,
    /// Moves them back.
    MoveCustomBack,
    MasterVolume,
    MusicVolume,
    UnfocusedVolume,
    FxVolume,
    AudioBuffer,
    BackgroundDim,
    BackgroundDimBlack,
    PresentMode,
    /// The graphics API (`config::RENDERERS`), from the next start.
    Renderer,
    MenuVsync,
    HalfResolution,
    FpsCap,
    ShowFps,
    /// Song select's library counts and device line in the main menu's look.
    SelectInfo,
    ClearLamps,
    /// Songs' names in their own script.
    OriginalNames,
    CardFade,
    Animations,
    Splash,
    /// The flashing-lights warning at startup (`Config::epilepsy_warning`).
    EpilepsyWarning,
    LegacyMenu,
    /// The song's notes behind the main menu.
    MenuNotes,
    MenuNotesDim,
    /// The game smaller than the screen, black around it: on or off, its size, and where it sits.
    Letterbox,
    LetterboxSize,
    LetterboxX,
    LetterboxY,
    /// Clears every map's own offset, on a second press.
    ResetMapOffsets,
    /// Shows the first launch's guide again.
    Guide,
    CheckUpdates,
    UpdateChannel,
    /// Which audio position the global offset is relative to.
    OffsetScale,
    Update,
    /// Opens what's new.
    Changelog,
    /// Only for krokodil_koban: closes taiko.rs and starts osu!stable.
    KrokodilKoban,
    /// An admin's or loved nominator's tools, shown only while it's on; off at every start.
    StaffMode,
    /// Shows or hides the rows after it, the rarely needed ones of section `SECTIONS[s]`.
    Advanced(usize),
    HitFlash,
    HitFlyStyle,
    Fullscreen,
    WindowSize,
    DiscordPresence,
    IdleScreen,
    /// After a crash, the next start sends its report in (`Config::send_crash_reports`).
    CrashReports,
    Skin,
    SkinFolder,
    MapSkins,
    NoteColours,
    DonColour,
    KatColour,
    Accent,
    AccentHue,
}

pub const ITEMS: [(&str, Item); 156] = [
    ("GAMEPLAY", Item::ScrollSpeed),
    ("GAMEPLAY", Item::Rate),
    ("GAMEPLAY", Item::RateKeepPitch),
    ("GAMEPLAY", Item::HideGreat),
    ("GAMEPLAY", Item::TrueNotes),
    ("GAMEPLAY", Item::CalmMaps),
    ("GAMEPLAY", Item::FailRestart),
    ("GAMEPLAY", Item::InstantRestart),
    ("GAMEPLAY", Item::ResumeDelay),
    ("GAMEPLAY", Item::Interface),
    ("GAMEPLAY", Item::InterfaceHides),
    ("GAMEPLAY", Item::InterfaceKey),
    ("GAMEPLAY", Item::InterfaceEditor),
    ("GAMEPLAY", Item::AutoplayStyle),
    ("GAMEPLAY", Item::AutoplayBinding),
    ("GAMEPLAY", Item::AutoplayLeftHanded),
    ("AUDIO", Item::MasterVolume),
    ("AUDIO", Item::MusicVolume),
    ("AUDIO", Item::FxVolume),
    ("AUDIO", Item::UnfocusedVolume),
    ("AUDIO", Item::Offset),
    ("AUDIO", Item::VisualOffset),
    ("AUDIO", Item::Calibrate),
    ("AUDIO", Item::LiveOffset),
    ("AUDIO", Item::ResetMapOffsets),
    ("AUDIO", Item::Advanced(1)),
    ("AUDIO", Item::AudioBuffer),
    ("AUDIO", Item::OffsetScale),
    ("AUDIO", Item::CalibrationBpm),
    ("AUDIO", Item::LiveOffsetUr),
    ("AUDIO", Item::VsyncCompensation),
    ("AUDIO", Item::VsyncTune),
    ("AUDIO", Item::VsyncCalibrate),
    ("INPUT", Item::Key(0)),
    ("INPUT", Item::Key(1)),
    ("INPUT", Item::Key(2)),
    ("INPUT", Item::Key(3)),
    ("INPUT", Item::TouchLayout),
    ("INPUT", Item::DrumMenus),
    ("INPUT", Item::AltF4LeavesMap),
    ("INPUT", Item::PresetKey(0)),
    ("INPUT", Item::PresetKey(1)),
    ("INPUT", Item::Hotkey(0)),
    ("INPUT", Item::Hotkey(1)),
    ("INPUT", Item::Hotkey(2)),
    ("INPUT", Item::Hotkey(3)),
    ("INPUT", Item::Hotkey(4)),
    ("INPUT", Item::Hotkey(5)),
    ("INPUT", Item::Hotkey(6)),
    ("INPUT", Item::Hotkey(7)),
    ("INPUT", Item::Hotkey(8)),
    ("INPUT", Item::Hotkey(9)),
    ("INPUT", Item::Hotkey(10)),
    ("INPUT", Item::Hotkey(11)),
    ("INPUT", Item::Hotkey(12)),
    ("INPUT", Item::Hotkey(13)),
    ("INPUT", Item::Hotkey(14)),
    ("INPUT", Item::Hotkey(15)),
    ("INPUT", Item::Hotkey(16)),
    ("INPUT", Item::Hotkey(17)),
    ("INPUT", Item::Hotkey(18)),
    ("INPUT", Item::Hotkey(19)),
    ("INPUT", Item::Hotkey(20)),
    ("INPUT", Item::Hotkey(21)),
    ("INPUT", Item::Hotkey(22)),
    ("INPUT", Item::Hotkey(23)),
    ("INPUT", Item::Hotkey(24)),
    ("INPUT", Item::Hotkey(25)),
    ("INPUT", Item::Hotkey(26)),
    ("INPUT", Item::Hotkey(27)),
    ("INPUT", Item::Hotkey(28)),
    ("INPUT", Item::Hotkey(29)),
    ("INPUT", Item::Hotkey(30)),
    ("INPUT", Item::Hotkey(31)),
    ("INPUT", Item::Hotkey(32)),
    ("INPUT", Item::Hotkey(33)),
    ("INPUT", Item::Hotkey(34)),
    ("INPUT", Item::Hotkey(35)),
    ("VIDEO", Item::Fullscreen),
    ("VIDEO", Item::WindowSize),
    ("VIDEO", Item::FpsCap),
    ("VIDEO", Item::ShowFps),
    ("VIDEO", Item::Animations),
    ("VIDEO", Item::Advanced(3)),
    ("VIDEO", Item::PresentMode),
    ("VIDEO", Item::Renderer),
    ("VIDEO", Item::MenuVsync),
    ("VIDEO", Item::HalfResolution),
    ("VIDEO", Item::Letterbox),
    ("VIDEO", Item::LetterboxSize),
    ("VIDEO", Item::LetterboxX),
    ("VIDEO", Item::LetterboxY),
    ("VIEW", Item::Skin),
    ("VIEW", Item::SkinParts),
    ("VIEW", Item::SkinFolder),
    ("VIEW", Item::MapSkins),
    ("VIEW", Item::NoteColours),
    ("VIEW", Item::DonColour),
    ("VIEW", Item::KatColour),
    ("VIEW", Item::Accent),
    ("VIEW", Item::AccentHue),
    ("VIEW", Item::PlayfieldArea),
    ("VIEW", Item::PlayfieldPreset),
    ("VIEW", Item::PlayfieldReset),
    ("VIEW", Item::ShowPlayfieldSize),
    ("VIEW", Item::WheelResize),
    ("VIEW", Item::BackgroundDim),
    ("VIEW", Item::BackgroundDimBlack),
    ("VIEW", Item::KiaiEffects),
    ("VIEW", Item::HitFlash),
    ("VIEW", Item::HitFlyStyle),
    ("VIEW", Item::PreviewDrum),
    ("VIEW", Item::BlackLane),
    ("VIEW", Item::LegacyMenu),
    ("VIEW", Item::MenuNotes),
    ("VIEW", Item::MenuNotesDim),
    ("VIEW", Item::MenuGlitch),
    ("VIEW", Item::IdleScreen),
    ("LIBRARY", Item::SongsFolder),
    ("LIBRARY", Item::TjaFolder),
    ("LIBRARY", Item::ShowConverts),
    ("LIBRARY", Item::SongHeadings),
    ("LIBRARY", Item::OriginalNames),
    ("LIBRARY", Item::SelectInfo),
    ("LIBRARY", Item::ClearLamps),
    ("LIBRARY", Item::SongSelectLayout),
    ("LIBRARY", Item::CardFade),
    ("LIBRARY", Item::JourneySaveTo),
    ("LIBRARY", Item::JourneySaveOnLike),
    ("LIBRARY", Item::Advanced(5)),
    ("LIBRARY", Item::DataFolder),
    ("LIBRARY", Item::CustomFolder),
    ("LIBRARY", Item::MoveCustomMaps),
    ("LIBRARY", Item::MoveCustomBack),
    ("LIBRARY", Item::Screenshots),
    ("SYSTEM", Item::Language),
    ("SYSTEM", Item::UiFont),
    ("SYSTEM", Item::Splash),
    ("SYSTEM", Item::EpilepsyWarning),
    ("SYSTEM", Item::Guide),
    ("SYSTEM", Item::ChatFilter),
    ("SYSTEM", Item::MessageSound),
    ("SYSTEM", Item::LobbyAlerts),
    ("SYSTEM", Item::StaffMode),
    ("SYSTEM", Item::KrokodilKoban),
    ("SYSTEM", Item::NotifyMessages),
    ("SYSTEM", Item::NotifyMentions),
    ("SYSTEM", Item::NotifyRequests),
    ("SYSTEM", Item::NotifyOnline),
    ("SYSTEM", Item::NotifyPlaying),
    ("SYSTEM", Item::DiscordPresence),
    ("SYSTEM", Item::CrashReports),
    ("SYSTEM", Item::UpdateChannel),
    ("SYSTEM", Item::Update),
    ("SYSTEM", Item::Changelog),
    ("SYSTEM", Item::CheckUpdates),
];

/// The sections in order, with a one-line summary for the sidebar.
pub const SECTIONS: [(&str, &str); 7] = [
    ("GAMEPLAY", "speed, interface"),
    ("AUDIO", "volume, offset"),
    ("INPUT", "drum keys, hotkeys"),
    ("VIDEO", "display, frame rate"),
    ("VIEW", "skin, colours, playfield"),
    ("LIBRARY", "folders, song list"),
    ("SYSTEM", "language, online"),
];

/// First item of section `s`.
pub fn section_start(s: usize) -> usize {
    ITEMS
        .iter()
        .position(|(sec, _)| *sec == SECTIONS[s].0)
        .unwrap_or(0)
}

/// Section `s`'s name, as shown (`SECTIONS` has the English, which `ITEMS` refers to it by).
pub fn section_name(s: usize) -> &'static str {
    match SECTIONS.get(s).map_or("", |s| s.0) {
        "GAMEPLAY" => tr!("GAMEPLAY", "ゲームプレイ", "ИГРА"),
        "AUDIO" => tr!("AUDIO", "オーディオ", "ЗВУК"),
        "INPUT" => tr!("INPUT", "入力", "УПРАВЛЕНИЕ"),
        "VIDEO" => tr!("VIDEO", "グラフィック", "ГРАФИКА"),
        "VIEW" => tr!("VIEW", "表示", "ВИД"),
        "LIBRARY" => tr!("LIBRARY", "ライブラリ", "БИБЛИОТЕКА"),
        "SYSTEM" => tr!("SYSTEM", "システム", "СИСТЕМА"),
        other => other,
    }
}

/// Section `s`'s one-line summary for the sidebar.
pub fn section_summary(s: usize) -> &'static str {
    match SECTIONS.get(s).map_or("", |s| s.0) {
        "GAMEPLAY" => tr!(
            "speed, interface",
            "速度、インターフェース",
            "скорость, интерфейс"
        ),
        "AUDIO" => tr!("volume, offset", "音量、オフセット", "громкость, смещение"),
        "INPUT" => tr!(
            "drum keys, hotkeys",
            "太鼓のキー、ショートカット",
            "клавиши, горячие клавиши"
        ),
        "VIDEO" => tr!(
            "display, frame rate",
            "画面、フレームレート",
            "экран, частота кадров"
        ),
        "VIEW" => tr!(
            "skin, colours, playfield",
            "スキン、色、プレイフィールド",
            "скин, цвета, поле"
        ),
        "LIBRARY" => tr!(
            "folders, song list",
            "フォルダ、曲リスト",
            "папки, список песен"
        ),
        "SYSTEM" => tr!("language, online", "言語、オンライン", "язык, онлайн"),
        _ => "",
    }
}

/// The section of `ITEMS[i]`.
pub fn section_of(i: usize) -> usize {
    SECTIONS
        .iter()
        .position(|(name, _)| *name == ITEMS[i].0)
        .unwrap_or(0)
}

/// Whether `ITEMS[i]` is in its section's Advanced group: after its `Item::Advanced` row.
pub fn in_advanced(i: usize) -> bool {
    let section = ITEMS[i].0;
    ITEMS[..i]
        .iter()
        .rev()
        .take_while(|(sec, _)| *sec == section)
        .any(|(_, item)| matches!(item, Item::Advanced(_)))
}

/// The small heading above a row that starts a group of its section.
pub fn group_heading(item: Item) -> Option<&'static str> {
    Some(match item {
        Item::FailRestart => tr!("Pause and retry", "ポーズとリトライ", "Пауза и повтор"),
        Item::Interface => tr!("Interface", "インターフェース", "Интерфейс"),
        Item::AutoplayStyle => tr!("Autoplay", "オートプレイ", "Автоигра"),
        Item::Offset => tr!("Offset", "オフセット", "Смещение"),
        Item::VsyncCompensation => tr!("Vsync", "垂直同期", "Vsync"),
        Item::Key(0) => tr!("Drum", "太鼓", "Барабан"),
        Item::PresetKey(0) => tr!(
            "Playfield presets",
            "プレイフィールドのプリセット",
            "Пресеты поля"
        ),
        Item::Hotkey(0) => tr!("In a song", "プレイ中", "В песне"),
        Item::Hotkey(6) => tr!("Song select", "選曲画面", "Выбор песни"),
        Item::Hotkey(18) => tr!("Results", "リザルト", "Результаты"),
        Item::Hotkey(21) => tr!("Anywhere", "どこでも", "Везде"),
        Item::Letterbox => tr!("Black bars", "黒帯", "Чёрные поля"),
        Item::NoteColours => tr!("Colours", "色", "Цвета"),
        Item::PlayfieldArea => tr!("Playfield", "プレイフィールド", "Игровое поле"),
        Item::BackgroundDim => tr!("Background", "背景", "Фон"),
        Item::KiaiEffects => tr!("Effects", "エフェクト", "Эффекты"),
        Item::LegacyMenu => tr!("Main menu", "メインメニュー", "Главное меню"),
        Item::ShowConverts => tr!("Song select", "選曲画面", "Выбор песни"),
        Item::JourneySaveTo => tr!("Journey", "ジャーニー", "Journey"),
        Item::Splash => tr!("Startup", "起動", "Запуск"),
        Item::ChatFilter => tr!("Online", "オンライン", "Онлайн"),
        Item::NotifyMessages => tr!("Notifications", "通知", "Уведомления"),
        Item::DiscordPresence => tr!("Privacy", "プライバシー", "Приватность"),
        Item::UpdateChannel => tr!("Updates", "アップデート", "Обновления"),
        Item::Advanced(_) => tr!("Advanced", "詳細設定", "Дополнительно"),
        _ => return None,
    })
}

/// A line of the settings list.
#[derive(Clone, Copy, Debug)]
pub enum Listed {
    Heading(&'static str),
    /// A row: index into `ITEMS`.
    Row(usize),
}

/// How a row shows its value, besides as text.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Control {
    Text,
    /// A switch, on or off.
    Switch(bool),
    /// A bar from 0 to 1, set by dragging it.
    Level(f32),
    /// A colour shown beside its value.
    Swatch(u32),
}

/// What Enter does to a setting.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Opens a list to pick from.
    List,
    /// Types a value.
    Value,
    /// Flips it on / off.
    Toggle,
    /// Waits for a key to bind.
    Key,
    /// Does something (opens an editor, starts calibration, ...).
    Action,
}

/// Drum key `i`'s name: left rim, left centre, right centre, right rim.
pub fn key_label(i: usize) -> &'static str {
    match i {
        0 => tr!("Left rim (kat)", "左ふち (カッ)", "Левый край (кат)"),
        1 => tr!("Left centre (don)", "左面 (ドン)", "Левый центр (дон)"),
        2 => tr!("Right centre (don)", "右面 (ドン)", "Правый центр (дон)"),
        _ => tr!("Right rim (kat)", "右ふち (カッ)", "Правый край (кат)"),
    }
}

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::ScrollSpeed => tr!("Scroll speed", "スクロール速度", "Скорость прокрутки"),
            Item::PlayfieldArea => tr!(
                "Playfield area",
                "プレイフィールドの範囲",
                "Область игрового поля"
            ),
            Item::InterfaceEditor => tr!(
                "Interface editor",
                "インターフェースエディター",
                "Редактор интерфейса"
            ),
            Item::PlayfieldReset => tr!(
                "Reset playfield area",
                "プレイフィールドを元に戻す",
                "Сбросить игровое поле"
            ),
            Item::PlayfieldPreset => tr!(
                "Playfield preset",
                "プレイフィールドのプリセット",
                "Пресет игрового поля"
            ),
            Item::Rate => tr!("Speed (rate)", "再生速度 (レート)", "Скорость (рейт)"),
            Item::RateKeepPitch => tr!(
                "Rate keeps pitch",
                "レートで音程を保つ",
                "Рейт сохраняет тон"
            ),
            Item::Offset => tr!("Global offset", "全体のオフセット", "Общее смещение"),
            Item::OffsetScale => tr!("Offset scale", "オフセットの基準", "Шкала смещения"),
            Item::VisualOffset => tr!("Visual offset", "表示オフセット", "Смещение картинки"),
            Item::Calibrate => tr!(
                "Offset calibration",
                "オフセット調整",
                "Калибровка смещения"
            ),
            Item::CalibrationBpm => tr!("Calibration tempo", "調整のテンポ", "Темп калибровки"),
            Item::LiveOffset => tr!(
                "Live offset suggestion",
                "プレイ中のオフセット提案",
                "Подсказка смещения в игре"
            ),
            Item::LiveOffsetUr => tr!(
                "Scale suggestion to UR",
                "提案をURに合わせる",
                "Подсказка с учётом UR"
            ),
            Item::VsyncCompensation => {
                tr!("Vsync compensation", "垂直同期の補正", "Компенсация vsync")
            }
            Item::VsyncTune => tr!(
                "Vsync compensation: fine tune",
                "垂直同期の補正: 微調整",
                "Компенсация vsync: точно"
            ),
            Item::VsyncCalibrate => tr!("Vsync calibration", "垂直同期の調整", "Калибровка vsync"),
            Item::ResumeDelay => tr!("Resume delay", "再開までの待ち時間", "Задержка продолжения"),
            Item::Interface => tr!("Interface", "インターフェース", "Интерфейс"),
            Item::InterfaceHides => tr!(
                "Interface toggle hides",
                "切り替えで隠すもの",
                "Что скрывает переключение"
            ),
            Item::InterfaceKey => tr!(
                "Interface toggle key",
                "インターフェースの切替キー",
                "Клавиша интерфейса"
            ),
            Item::SongSelectLayout => tr!(
                "Song select layout",
                "選曲画面のレイアウト",
                "Макет выбора песни"
            ),
            Item::AutoplayStyle => tr!(
                "Autoplay playstyle",
                "オートプレイの叩き方",
                "Стиль автоигры"
            ),
            Item::AutoplayBinding => tr!(
                "Autoplay binding",
                "オートプレイのキー配置",
                "Раскладка автоигры"
            ),
            Item::AutoplayLeftHanded => tr!(
                "Autoplay left-handed",
                "オートプレイを左利きに",
                "Автоигра левой рукой"
            ),
            Item::Key(i) => key_label(i),
            Item::PresetKey(0) => tr!(
                "Previous preset key",
                "前のプリセットのキー",
                "Клавиша: пред. пресет"
            ),
            Item::PresetKey(_) => tr!(
                "Next preset key",
                "次のプリセットのキー",
                "Клавиша: след. пресет"
            ),
            Item::Hotkey(i) => crate::keys::Hotkey::ALL[i].label(),
            Item::TouchLayout => tr!("Touch layout", "タッチの配置", "Сенсорная раскладка"),
            Item::Screenshots => tr!("Screenshots", "スクリーンショット", "Скриншоты"),
            Item::CardFade => tr!(
                "Card colour fade",
                "カードの色フェード",
                "Угасание цвета карточек"
            ),
            // Also in English, so anyone who picked a language by mistake finds their way back.
            Item::Language => tr!("Language", "言語 (Language)", "Язык (Language)"),
            Item::UiFont => tr!("Interface font", "表示フォント", "Шрифт интерфейса"),
            Item::ShowPlayfieldSize => tr!(
                "Show playfield size",
                "プレイフィールドのサイズを表示",
                "Показывать размер поля"
            ),
            Item::WheelResize => tr!(
                "Wheel resizes playfield",
                "ホイールでサイズを変える",
                "Колесо меняет размер поля"
            ),
            Item::KiaiEffects => tr!("Kiai effects", "キアイの演出", "Эффекты киай"),
            Item::PreviewDrum => tr!(
                "Drum in the preview",
                "プレビューの太鼓",
                "Барабан в превью"
            ),
            Item::MenuGlitch => tr!("Menu glitch", "メニューのグリッチ", "Глитч в меню"),
            Item::BlackLane => tr!("Black lane", "黒いレーン", "Чёрная дорожка"),
            Item::DrumMenus => tr!(
                "Drum keys in menus",
                "メニューで太鼓のキーを使う",
                "Клавиши барабана в меню"
            ),
            Item::AltF4LeavesMap => tr!(
                "Alt+F4 leaves the map",
                "Alt+F4で譜面を抜ける",
                "Alt+F4 выходит из карты"
            ),
            Item::CalmMaps => tr!(
                "Reduce map effects",
                "譜面の演出を控えめに",
                "Ослабить эффекты карт"
            ),
            Item::TrueNotes => tr!(
                "Show true notes",
                "本当のノーツを表示",
                "Показывать настоящие ноты"
            ),
            Item::InstantRestart => tr!("Instant restart", "即時リトライ", "Мгновенный рестарт"),
            Item::FailRestart => tr!(
                "Restart on SD/PF fail",
                "SD/PF失敗で即リトライ",
                "Рестарт при провале SD/PF"
            ),
            Item::HideGreat => tr!(
                "Hide GREAT splash",
                "GREATの表示を隠す",
                "Скрыть вспышку GREAT"
            ),
            Item::MapSkins => tr!("Beatmap skins", "譜面のスキン", "Скины карт"),
            Item::HitFlash => tr!("Hit flash", "ヒット時の光", "Вспышка при попадании"),
            Item::HitFlyStyle => tr!("Hit animation", "ヒット時の動き", "Анимация попаданий"),
            Item::ChatFilter => tr!("Chat filter", "チャットフィルター", "Фильтр чата"),
            Item::MessageSound => tr!("Message sound", "メッセージの音", "Звук сообщений"),
            Item::LobbyAlerts => tr!("Lobby alerts", "ロビーの通知", "Уведомления лобби"),
            Item::NotifyMessages => tr!(
                "Notify: messages",
                "通知: メッセージ",
                "Уведомлять: сообщения"
            ),
            Item::NotifyMentions => tr!(
                "Notify: chat mentions",
                "通知: チャットでの呼びかけ",
                "Уведомлять: упоминания"
            ),
            Item::NotifyRequests => tr!(
                "Notify: friend requests",
                "通知: フレンド申請",
                "Уведомлять: заявки в друзья"
            ),
            Item::NotifyOnline => tr!(
                "Notify: friend online",
                "通知: フレンドのログイン",
                "Уведомлять: друг в сети"
            ),
            Item::NotifyPlaying => tr!(
                "Notify: friend playing",
                "通知: フレンドのプレイ",
                "Уведомлять: друг играет"
            ),
            Item::ShowConverts => tr!(
                "Show osu!standard converts",
                "osu!standardの変換譜面を表示",
                "Карты osu!standard (конверты)"
            ),
            Item::SongHeadings => tr!(
                "Song list headings",
                "曲リストの見出し",
                "Заголовки в списке песен"
            ),
            Item::SongsFolder => tr!("Songs folder", "Songsフォルダ", "Папка Songs"),
            Item::JourneySaveTo => tr!(
                "Journey save folder",
                "ジャーニーの保存先",
                "Папка сохранения Journey"
            ),
            Item::JourneySaveOnLike => tr!(
                "Save Journey map on like",
                "いいね時に譜面を保存",
                "Сохранять карту Journey при лайке"
            ),
            Item::TjaFolder => tr!("TJA charts folder", "TJA譜面フォルダ", "Папка TJA-чартов"),
            Item::DataFolder => tr!(
                "Game data folder",
                "ゲームデータのフォルダ",
                "Папка данных игры"
            ),
            Item::CustomFolder => tr!(
                "taiko.rs maps folder",
                "taiko.rsの譜面フォルダ",
                "Папка карт taiko.rs"
            ),
            Item::MoveCustomMaps => tr!(
                "Move taiko.rs maps out of osu!",
                "taiko.rsの譜面をosu!から移動",
                "Перенести карты taiko.rs из osu!"
            ),
            Item::MoveCustomBack => {
                tr!("Move them back to osu!", "osu!に戻す", "Вернуть их в osu!")
            }
            Item::MasterVolume => tr!("Master volume", "全体の音量", "Общая громкость"),
            Item::MusicVolume => tr!("Music volume", "音楽の音量", "Громкость музыки"),
            Item::FxVolume => tr!("Hitsound volume", "ヒット音の音量", "Громкость хитсаундов"),
            Item::AudioBuffer => tr!("Audio buffer", "オーディオバッファ", "Аудиобуфер"),
            Item::BackgroundDim => tr!("Background dim", "背景の暗さ", "Затемнение фона"),
            Item::BackgroundDimBlack => {
                tr!("Dim to black", "黒まで暗くする", "Затемнять до чёрного")
            }
            Item::PresentMode => tr!(
                "Present mode (gameplay)",
                "表示モード (プレイ中)",
                "Режим вывода (в игре)"
            ),
            Item::Renderer => tr!("Renderer", "レンダラー", "Рендер"),
            Item::MenuVsync => tr!("Menus use vsync", "メニューは垂直同期", "Vsync в меню"),
            Item::HalfResolution => tr!("Half resolution", "半分の解像度", "Половинное разрешение"),
            Item::FpsCap => tr!("FPS cap", "FPSの上限", "Ограничение FPS"),
            Item::ShowFps => tr!("FPS overlay", "FPSの表示", "Счётчик FPS"),
            Item::SelectInfo => tr!("Library info", "ライブラリ情報", "Инфо о библиотеке"),
            Item::ClearLamps => tr!("Clear lamps", "クリアランプ", "Лампы прохождения"),
            Item::OriginalNames => tr!("Original names", "原語の曲名", "Названия в оригинале"),
            Item::Animations => tr!("UI animations", "UIのアニメーション", "Анимации интерфейса"),
            Item::Splash => tr!("Startup splash", "起動画面", "Заставка при запуске"),
            Item::EpilepsyWarning => tr!(
                "Epilepsy warning",
                "光過敏性発作の注意",
                "Предупреждение об эпилепсии"
            ),
            Item::LegacyMenu => tr!("Legacy menu", "旧メニュー", "Старое меню"),
            Item::Letterbox => tr!("Letterbox", "レターボックス", "Чёрные поля (letterbox)"),
            Item::LetterboxSize => tr!(
                "Letterbox resolution",
                "レターボックスの解像度",
                "Разрешение с полями"
            ),
            Item::LetterboxX => tr!(
                "Letterbox position: sideways",
                "レターボックスの位置: 横",
                "Положение: по горизонтали"
            ),
            Item::LetterboxY => tr!(
                "Letterbox position: up and down",
                "レターボックスの位置: 縦",
                "Положение: по вертикали"
            ),
            Item::MenuNotes => tr!(
                "Notes behind the main menu",
                "メインメニューの背景のノーツ",
                "Ноты за главным меню"
            ),
            Item::UnfocusedVolume => tr!(
                "Volume in the background",
                "バックグラウンドの音量",
                "Громкость в фоне"
            ),
            Item::MenuNotesDim => tr!(
                "Menu lane notes dim",
                "メニューのレーンのノーツの暗さ",
                "Затемнение нот на дорожке меню"
            ),
            Item::ResetMapOffsets => tr!(
                "Reset map offsets",
                "譜面のオフセットをリセット",
                "Сбросить оффсеты карт"
            ),
            Item::Guide => tr!("First steps guide", "はじめてのガイド", "Первые шаги"),
            Item::UpdateChannel => tr!("Build channel", "ビルドのチャンネル", "Канал сборок"),
            Item::Update => tr!("Update", "アップデート", "Обновление"),
            Item::Changelog => tr!("What's new", "更新内容", "Что нового"),
            Item::KrokodilKoban => tr!(
                "krokodil_koban mode",
                "krokodil_kobanモード",
                "Режим krokodil_koban"
            ),
            Item::StaffMode => tr!("Staff mode", "スタッフモード", "Режим модерации"),
            Item::Advanced(_) => tr!(
                "Show advanced settings",
                "詳細設定を表示",
                "Показать дополнительные"
            ),
            Item::CheckUpdates => tr!("Check at startup", "起動時に確認", "Проверять при запуске"),
            Item::Fullscreen => tr!("Fullscreen", "フルスクリーン", "Полный экран"),
            Item::WindowSize => tr!("Window size", "ウィンドウのサイズ", "Размер окна"),
            Item::DiscordPresence => {
                tr!("Discord status", "Discordのステータス", "Статус в Discord")
            }
            Item::IdleScreen => tr!("Idle screen", "待機画面", "Экран бездействия"),
            Item::CrashReports => tr!(
                "Send crash reports",
                "クラッシュレポートを送る",
                "Отправлять отчёты о вылетах"
            ),
            Item::Skin => tr!("Skin", "スキン", "Скин"),
            Item::SkinParts => tr!("Skin parts", "スキンのパーツ", "Части скина"),
            Item::SkinPart(i) => crate::skin::Part::ALL.get(i).map_or(
                tr!("Skin part", "スキンのパーツ", "Часть скина"),
                |p| p.label(),
            ),
            Item::SkinFolder => tr!("Skins folder", "スキンのフォルダ", "Папка скинов"),
            Item::Accent => tr!("UI colour", "UIの色", "Цвет интерфейса"),
            Item::AccentHue => tr!(
                "UI colour: fine tune",
                "UIの色: 微調整",
                "Цвет интерфейса: точно"
            ),
            Item::NoteColours => tr!("Note colours", "ノーツの色", "Цвета нот"),
            Item::DonColour => tr!("Don colour", "ドンの色", "Цвет дона"),
            Item::KatColour => tr!("Kat colour", "カッの色", "Цвет ката"),
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Item::ScrollSpeed
            | Item::Rate
            | Item::Offset
            | Item::VisualOffset
            | Item::CalibrationBpm
            | Item::ResumeDelay
            | Item::MasterVolume
            | Item::MusicVolume
            | Item::FxVolume
            | Item::UnfocusedVolume
            | Item::BackgroundDim
            | Item::MenuNotesDim
            | Item::FpsCap
            | Item::AccentHue
            | Item::VsyncTune
            | Item::DonColour
            | Item::KatColour
            | Item::LetterboxX
            | Item::LetterboxY => Kind::Value,
            Item::PlayfieldPreset
            | Item::TouchLayout
            | Item::Screenshots
            | Item::CardFade
            | Item::HitFlyStyle
            | Item::IdleScreen
            | Item::Language
            | Item::UiFont
            | Item::AudioBuffer
            | Item::PresentMode
            | Item::Renderer
            | Item::ShowFps
            | Item::UpdateChannel
            | Item::OffsetScale
            | Item::Skin
            | Item::SkinParts
            | Item::SkinPart(_)
            | Item::NoteColours
            | Item::InterfaceHides
            | Item::AutoplayStyle
            | Item::AutoplayBinding
            | Item::WindowSize
            | Item::LetterboxSize
            | Item::Accent
            | Item::SongsFolder
            | Item::JourneySaveTo
            | Item::TjaFolder
            | Item::DataFolder => Kind::List,
            Item::RateKeepPitch
            | Item::LiveOffset
            | Item::LiveOffsetUr
            | Item::VsyncCompensation
            | Item::ShowPlayfieldSize
            | Item::WheelResize
            | Item::BackgroundDimBlack
            | Item::Interface
            | Item::KiaiEffects
            | Item::PreviewDrum
            | Item::MenuGlitch
            | Item::BlackLane
            | Item::DrumMenus
            | Item::AltF4LeavesMap
            | Item::MapSkins
            | Item::AutoplayLeftHanded
            | Item::HideGreat
            | Item::FailRestart
            | Item::InstantRestart
            | Item::TrueNotes
            | Item::CalmMaps
            | Item::HitFlash
            | Item::ChatFilter
            | Item::MessageSound
            | Item::LobbyAlerts
            | Item::NotifyPlaying
            | Item::NotifyOnline
            | Item::NotifyMessages
            | Item::NotifyMentions
            | Item::NotifyRequests
            | Item::ShowConverts
            | Item::JourneySaveOnLike
            | Item::SongHeadings
            | Item::MenuVsync
            | Item::HalfResolution
            | Item::SelectInfo
            | Item::ClearLamps
            | Item::OriginalNames
            | Item::Animations
            | Item::Splash
            | Item::EpilepsyWarning
            | Item::LegacyMenu
            | Item::Letterbox
            | Item::MenuNotes
            | Item::CheckUpdates
            | Item::Fullscreen
            | Item::DiscordPresence
            | Item::StaffMode
            | Item::Advanced(_)
            | Item::CrashReports => Kind::Toggle,
            Item::Key(_) | Item::PresetKey(_) | Item::InterfaceKey | Item::Hotkey(_) => Kind::Key,
            Item::PlayfieldArea
            | Item::InterfaceEditor
            | Item::PlayfieldReset
            | Item::ResetMapOffsets
            | Item::Guide
            | Item::Calibrate
            | Item::VsyncCalibrate
            | Item::Update
            | Item::Changelog
            | Item::KrokodilKoban
            | Item::SongSelectLayout
            | Item::SkinFolder
            | Item::CustomFolder
            | Item::MoveCustomMaps
            | Item::MoveCustomBack => Kind::Action,
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Item::ScrollSpeed => tr!(
                "How fast notes travel. Shortcut: F3 / F4.",
                "ノーツが流れる速さ。ショートカット: F3 / F4。",
                "Как быстро летят ноты. Клавиши: F3 / F4."
            ),
            Item::PlayfieldArea => tr!(
                "Enter: edit where gameplay is drawn (drag, its edges, the wheel). In game: drag it about too.",
                "Enter: プレイを描く範囲を編集 (ドラッグ、端、ホイール)。プレイ中もドラッグで動かせます。",
                "Enter: где рисуется игра (тяните поле, его края, колесо). В игре его тоже можно тянуть."
            ),
            Item::InterfaceEditor => tr!(
                "Enter: move every part of the interface, add the UR and hit counters, and keep layouts as presets.",
                "Enter: インターフェースの各パーツを動かし、URと判定のカウンターを追加し、レイアウトをプリセットとして保存します。",
                "Enter: двигайте любую часть интерфейса, добавляйте счётчики UR и попаданий, храните раскладки в пресетах."
            ),
            Item::PlayfieldReset => tr!(
                "Enter: make gameplay fill the whole screen again.",
                "Enter: プレイ画面を再び全画面にします。",
                "Enter: игра снова на весь экран."
            ),
            Item::PlayfieldPreset => tr!(
                "Enter: pick from a list (grouped by aspect ratio). Left/Right: previous/next.",
                "Enter: リストから選ぶ (縦横比ごと)。左/右: 前/次。",
                "Enter: выбрать из списка (по соотношению сторон). Влево/вправо: пред./след."
            ),
            Item::Rate => tr!(
                "Song speed like DT (1.50x) / HT (0.75x). Song select: [ and ] (Shift = 0.25x steps).",
                "DT (1.50x) / HT (0.75x) のような曲の速さ。選曲画面: [ と ] (Shiftで0.25x刻み)。",
                "Скорость песни, как DT (1.50x) / HT (0.75x). В выборе песни: [ и ] (Shift = шаг 0.25x)."
            ),
            Item::RateKeepPitch => tr!(
                "On: music sounds normal, just faster (DT). Off: pitch rises with speed (nightcore).",
                "オン: 音程はそのまま速くなる (DT)。オフ: 速さと共に音程も上がる (nightcore)。",
                "Вкл: музыка просто быстрее (DT). Выкл: тон растёт со скоростью (nightcore)."
            ),
            Item::Offset => tr!(
                "For every map. Positive brings the notes earlier, so lower it if you hit late. In a song, - / + set that map's own offset on top. Where 0 is depends on the offset scale below.",
                "全譜面に共通。プラスでノーツが早くなるので、叩くのが遅れるなら下げます。曲中の - / + でその譜面だけのオフセットを足せます。0の位置は下のオフセットの基準で決まります。",
                "Для всех карт. Плюс сдвигает ноты раньше, так что уменьшите, если бьёте поздно. В песне - / + (и O) задают смещение этой карты сверху. Где ноль, зависит от шкалы смещения ниже."
            ),
            Item::OffsetScale => tr!(
                "osu!: follows the audio position being mixed. By sound: follows the estimated position you hear. Positive values bring notes earlier on both scales. Switching preserves your current timing.",
                "osu!: ミキサーが処理中の音声位置が基準。音基準: 聞こえている音声の推定位置が基準。どちらもプラスでノーツが早くなります。切り替えても現在のタイミングは変わりません。",
                "osu!: отсчёт от позиции аудио в микшере. По звуку: отсчёт от позиции, которую вы слышите с учётом задержки вывода. На обеих шкалах плюс сдвигает ноты раньше. Переключение сохраняет текущий тайминг."
            ),
            Item::Calibrate => tr!(
                "Enter: measure your offset by ear, then check and fine-tune it on the playfield.",
                "Enter: 耳で合わせてオフセットを測定し、プレイ画面で確認して微調整します。",
                "Enter: замерьте смещение на слух, затем проверьте и подстройте его на дорожке."
            ),
            Item::CalibrationBpm => tr!(
                "Tempo of the calibration click track. Pick one close to the maps you play.",
                "調整用クリック音のテンポ。よく遊ぶ譜面に近いものを選んでください。",
                "Темп метронома для калибровки. Выберите близкий к вашим картам."
            ),
            Item::LiveOffset => tr!(
                "While playing, suggest an offset from your recent hits. To apply it with a key, give \"Song: apply offset suggestion\" one in the hotkeys.",
                "プレイ中、最近の叩きからオフセットを提案します。キーで適用するには、ホットキーで「曲: オフセットの提案を適用」に割り当ててください。",
                "Во время игры подсказывает смещение по последним ударам. Чтобы применять клавишей, назначьте \"Песня: применить подсказку смещения\" в хоткеях."
            ),
            Item::LiveOffsetUr => tr!(
                "On: more hits and a +- margin when your UR is high. Off: plain average of the last 40 hits.",
                "オン: URが高いと多めの叩きと±の幅を使う。オフ: 直近40回の単純な平均。",
                "Вкл: при высоком UR больше ударов и запас +-. Выкл: среднее последних 40 ударов."
            ),
            Item::VsyncCompensation => tr!(
                "With vsync, notes are drawn where they'll be once the frame is on screen, as with unlimited fps.",
                "垂直同期でも、FPS無制限と同じくフレームが映る時の位置にノーツを描きます。",
                "С vsync ноты рисуются там, где будут, когда кадр покажется, как без ограничения FPS."
            ),
            Item::VsyncTune => tr!(
                "Added to the vsync compensation: raise it if you hit late by sight with vsync. Vsync calibration finds it.",
                "垂直同期の補正に足す値。垂直同期で見て叩くと遅れるなら上げます。垂直同期の調整で求まります。",
                "Добавка к компенсации vsync: увеличьте, если с vsync бьёте поздно на глаз. Её находит калибровка vsync."
            ),
            Item::VsyncCalibrate => tr!(
                "Enter: hit notes by sight, sound off, in vsync; it sets the fine tune. Calibrate the offset first.",
                "Enter: 音なし・垂直同期で見て叩き、微調整を設定します。先にオフセットを調整してください。",
                "Enter: бейте ноты на глаз без звука с vsync; выставит точную настройку. Сначала смещение."
            ),
            Item::ResumeDelay => tr!(
                "Countdown before the song continues after the pause menu (0 = at once).",
                "ポーズメニューの後、曲が再開するまでのカウントダウン (0 = すぐ)。",
                "Отсчёт перед продолжением после паузы (0 = сразу)."
            ),
            Item::Interface => tr!(
                "Score, accuracy, bars and more during play. Its key (Shift+Tab unless changed below) toggles it in a song.",
                "プレイ中のスコア、精度、バーなど。そのキー (変更しなければShift+Tab) で曲中に切り替えます。",
                "Счёт, точность, полосы и прочее в игре. Его клавиша (Shift+Tab, если не изменить) переключает в песне."
            ),
            Item::InterfaceHides => tr!(
                "What hiding the interface hides. Enter opens the list; Enter or a click ticks a part on or off.",
                "インターフェースを隠す時に隠すもの。Enterでリスト。Enterかクリックで項目をオン/オフ。",
                "Что прячется вместе с интерфейсом. Enter открывает список; Enter или клик отмечает часть."
            ),
            Item::InterfaceKey => tr!(
                "Enter, then press a key or modifier combination to show / hide the interface in a song. Delete: none.",
                "Enterを押してから、曲中にインターフェースを出し入れするキー (Ctrl / Alt / Shift / Superも可) を押す。Delete: なし。",
                "Enter, затем клавиша (Ctrl / Alt / Shift / Super тоже можно), что прячет / показывает интерфейс в песне. Delete: нет."
            ),
            Item::Key(_) => tr!(
                "Enter, then press the new key, or a button of a gamepad or drum controller (Delete: none, Esc: cancel). Backspace: back to the default.",
                "Enterを押してから新しいキー、またはゲームパッドや太鼓コントローラーのボタンを押す (Delete: なし、Esc: 取消)。Backspace: 初期設定に戻す。",
                "Enter, затем новая клавиша или кнопка геймпада или барабана (Delete: нет, Esc: отмена). Backspace: по умолчанию."
            ),
            Item::PresetKey(_) => tr!(
                "Steps through playfield presets anywhere (also in game). Enter, then press a key or modifier combination. Delete: none.",
                "どこでも (プレイ中も) プレイフィールドのプリセットを切り替えます。Enterの後にキーか修飾キーの組み合わせ。Delete: なし。",
                "Листает пресеты поля везде (и в игре). Enter, затем клавиша или комбинация с модификаторами. Delete: нет."
            ),
            Item::Hotkey(_) => tr!(
                "Enter, then press the new key, Ctrl / Alt / Shift / Super (Cmd) too (Delete: none, Esc: cancel). Backspace: the default.",
                "Enterの後に新しいキー (Ctrl / Alt / Shift / Super (Cmd)も可)。Delete: なし、Esc: 取消。Backspace: 初期設定。",
                "Enter, затем новая клавиша, можно с Ctrl / Alt / Shift / Super (Cmd) (Delete: нет, Esc: отмена). Backspace: исходная."
            ),
            Item::UiFont => tr!(
                "Choose an installed font, or the built-in pixel font. Missing characters use the built-in font.",
                "インストール済みフォントか内蔵ピクセルフォントを選択。足りない文字は内蔵フォントで表示します。",
                "Выберите установленный шрифт или встроенный пиксельный. Недостающие символы рисуются встроенным шрифтом."
            ),
            Item::Language => tr!(
                "The language of menus, settings and messages. Song titles stay as their maps have them.",
                "メニュー、設定、メッセージの言語。曲名は譜面のままです。",
                "Язык меню, настроек и сообщений. Названия песен остаются как в картах."
            ),
            Item::CardFade => tr!(
                "Song select's cards: their picture's colour fades to grey towards one side, keeping it on the other.",
                "選曲画面のカード: 画像の色が片側へ向かってグレーになり、反対側は色のまま。",
                "Карточки в выборе песен: цвет картинки к одному краю уходит в серый, у другого остаётся."
            ),
            Item::Screenshots => tr!(
                "Where a screenshot goes: on the clipboard to paste, as a picture in the Screenshots folder, or both.",
                "スクリーンショットの行き先: 貼り付け用のクリップボード、Screenshotsフォルダの画像、またはその両方。",
                "Куда идёт скриншот: в буфер обмена, картинкой в папку Screenshots или туда и туда."
            ),
            Item::TouchLayout => tr!(
                "Touch screens: the screen is four columns, left to right (K = rim / kat, D = centre / don).",
                "タッチ画面: 画面を左から4列に分けます (K = ふち / カッ、D = 面 / ドン)。",
                "Сенсорный экран: четыре столбца слева направо (K = край / кат, D = центр / дон)."
            ),
            Item::ShowPlayfieldSize => tr!(
                "Show the playfield's resolution in the bottom-right corner during play.",
                "プレイ中、右下にプレイフィールドの解像度を表示します。",
                "Показывать разрешение поля в правом нижнем углу во время игры."
            ),
            Item::WheelResize => tr!(
                "During play, the mouse wheel makes the playfield bigger or smaller (it always does in its editor).",
                "プレイ中、マウスホイールでプレイフィールドを拡大・縮小します (エディタでは常に)。",
                "В игре колесо мыши увеличивает или уменьшает поле (в его редакторе всегда)."
            ),
            Item::ShowConverts => tr!(
                "Also list standard maps, converted to taiko like osu! does.",
                "standardの譜面も、osu!と同じく太鼓に変換して並べます。",
                "Показывать и карты standard, переделанные в taiko, как в osu!."
            ),
            Item::SongHeadings => tr!(
                "Group songs under headings you open and close (stars, letters, BPM...). Off: one list in the sort's order; by difficulty, each difficulty on its own.",
                "曲を開閉できる見出し (星、頭文字、BPMなど) ごとにまとめます。オフ: 並び順のまま一つのリストに。難易度順では難易度ごとに並べます。",
                "Группировать песни под заголовками, которые открываются и закрываются (звёзды, буквы, BPM...). Выкл.: один список по сортировке; по сложности — каждая сложность отдельно."
            ),
            Item::SongsFolder => tr!(
                "The folder your maps are in. Enter: browse, type a path, or go back to finding osu!'s.",
                "譜面のあるフォルダ。Enter: 参照、パスを入力、またはosu!のものを探すに戻す。",
                "Папка с вашими картами. Enter: обзор, ввести путь или снова искать папку osu!."
            ),
            Item::JourneySaveTo => tr!(
                "Where maps saved from Journey go: taiko.rs's own folder (default) or osu!'s Songs folder.",
                "ジャーニーで保存した譜面の保存先: taiko.rsフォルダ（標準）またはosu!のSongsフォルダ。",
                "Куда сохранять карты из Journey: папка taiko.rs (по умолчанию) или папка osu! Songs."
            ),
            Item::JourneySaveOnLike => tr!(
                "Automatically move a cached Journey map into your library when you like it.",
                "ジャーニーでいいねした譜面を自動でライブラリに保存します。",
                "Автоматически переносить карту из кэша Journey в библиотеку при лайке."
            ),
            Item::TjaFolder => tr!(
                "Where your .tja charts are read from (and dropped ones are copied to). They play here only: no online scores yet. Enter: browse, type a path, or go back to Tja beside the taiko.rs maps.",
                ".tja譜面を読み込むフォルダ (ドロップした譜面のコピー先)。このPCでのみ遊べます: オンラインスコアはまだありません。Enter: 参照、パスを入力、またはtaiko.rs譜面の隣のTjaに戻す。",
                "Откуда читаются чарты .tja (и куда копируются брошенные в окно). Играются только здесь: онлайн-рекордов пока нет. Enter: обзор, ввести путь или вернуть Tja рядом с картами taiko.rs."
            ),
            Item::DataFolder => tr!(
                "Replays, scores, videos, downloaded maps, skins and caches. Enter: move them to another folder or drive.",
                "リプレイ、スコア、動画、ダウンロードした譜面、スキン、キャッシュ。Enter: 別のフォルダやドライブへ移動。",
                "Повторы, рекорды, видео, скачанные карты, скины и кэш. Enter: перенести в другую папку или на диск."
            ),
            Item::DrumMenus => tr!(
                "Song select, its mods and the pause menu follow the drum: the rims go up and down, either face picks. In song select Tab moves between the song list and the rows of buttons above and below it, and your drum keys don't type unless the search box is picked.",
                "選曲、Mod選択、ポーズメニューを太鼓で操作します。フチで上下、面で決定。選曲ではTabで曲リストと上下のボタン列を移動します。検索欄を選んでいない間、太鼓のキーは文字を入力しません。",
                "Выбор песни, его моды и меню паузы слушаются барабана: края двигают вверх и вниз, центр выбирает. В выборе песни Tab переключает между списком и рядами кнопок сверху и снизу, а клавиши барабана не печатают, пока не выбрано поле поиска."
            ),
            Item::AltF4LeavesMap => tr!(
                "Like osu!stable: Alt+F4 while playing or watching a replay quits the map back to song select instead of closing the game. Anywhere else it closes the game as usual.",
                "osu!stableと同じ: プレイ中やリプレイ観戦中のAlt+F4で、ゲームを閉じず選曲に戻ります。それ以外の画面では今まで通りゲームを閉じます。",
                "Как в osu!stable: Alt+F4 во время игры или повтора выходит из карты в выбор песни, а не закрывает игру. В остальных местах игра закрывается как обычно."
            ),
            Item::MapSkins => tr!(
                "Maps draw with the skin images in their own folder. Off: your skin everywhere. Right-click a song to turn one map's off.",
                "譜面のフォルダにあるスキン画像で描きます。オフ: 常に自分のスキン。曲を右クリックでその譜面だけオフ。",
                "Карты рисуются картинками скина из своей папки. Выкл.: всегда ваш скин. Правый клик по песне выключает скин одной карты."
            ),
            Item::BlackLane => tr!(
                "The lane the notes scroll on, and the drum's panel, are pure black: no kiai tint, no skin's lane picture.",
                "ノーツが流れるレーンと太鼓のパネルを真っ黒に。キアイの色もスキンのレーン画像もなし。",
                "Дорожка, по которой едут ноты, и панель барабана полностью чёрные: без подсветки киай и картинки дорожки из скина."
            ),
            Item::MenuGlitch => tr!(
                "Notes on the main menu glitch when hit, and the whole screen with them and between menus. Off: they still spin and jump.",
                "メインメニューのノーツが叩くとグリッチし、画面全体もそのときとメニューの切り替えでグリッチします。オフでも回って跳ねます。",
                "Ноты в главном меню глитчат от удара, а весь экран вместе с ними и при переходе между меню. Выкл.: они всё равно крутятся и подпрыгивают."
            ),
            Item::PreviewDrum => tr!(
                "Song select's preview shows the drum at the start of its lane. Off: just the lane.",
                "曲選択のプレビューでレーンの左端に太鼓を表示します。オフ: レーンだけ。",
                "Превью в выборе песни показывает барабан в начале дорожки. Выкл.: только дорожка."
            ),
            Item::KiaiEffects => tr!(
                "During kiai time, tint the lane and pulse the hit target with the beat. The main menu joins in too.",
                "キアイタイム中、レーンに色を付け、判定枠を拍に合わせて脈打たせます。メインメニューも盛り上がります。",
                "В киай подкрашивать дорожку и пульсировать мишень в такт. Главное меню тоже оживает."
            ),
            Item::CalmMaps => tr!(
                ".tko maps flash, glitch and tear the screen a quarter as hard, and turn, zoom and move the playfield half as far. Notes are hit at the same moments.",
                ".tko譜面のフラッシュ、グリッチ、画面の乱れを4分の1に、プレイフィールドの回転、ズーム、移動を半分にします。ノーツを叩くタイミングは変わりません。",
                ".tko-карты вспыхивают, глитчат и рвут экран вчетверо слабее, а поворачивают, приближают и двигают поле вдвое меньше. Ноты бьются в те же моменты."
            ),
            Item::TrueNotes => tr!(
                "Some .tko maps draw notes as another colour or size until just before the hit. On: every note shows what it is.",
                "一部の.tko譜面は叩く直前までノーツを別の色や大きさで描きます。オン: すべてのノーツが本当の姿で表示されます。",
                "Некоторые .tko-карты рисуют ноты другим цветом или размером почти до самого удара. Вкл.: каждая нота видна такой, какая она есть."
            ),
            Item::InstantRestart => tr!(
                "On: restart immediately. Off: hold restart for two seconds while the screen darkens. Release to cancel and fade back in.",
                "オン: 即座にリトライ。オフ: リトライを2秒間押し続けると暗転してリトライ。離すとキャンセルして明るさが戻ります。",
                "Вкл: повтор сразу. Выкл: удерживайте рестарт две секунды до полного затемнения. Отпустите, чтобы отменить рестарт и плавно убрать затемнение."
            ),
            Item::FailRestart => tr!(
                "When Sudden Death or Perfect fails a play, the map starts over straight away instead of going to the results.",
                "Sudden DeathやPerfectで失敗したとき、リザルトに行かずすぐに最初からやり直します。",
                "Когда Sudden Death или Perfect заваливают игру, карта сразу начинается заново, без экрана результатов."
            ),
            Item::HideGreat => tr!(
                "No flash and no \"GREAT\" on 300s, like skins with an empty hit300: only OKs and misses show.",
                "300で光らず\"GREAT\"も出しません (空のhit300のスキンと同じ)。OKとミスだけが出ます。",
                "Без вспышки и \"GREAT\" на 300, как у скинов с пустым hit300: видны только OK и промахи."
            ),
            Item::HitFlash => tr!(
                "The coloured glow on the hit target as a note is hit (OKs light it up orange). Off: none.",
                "ノーツを叩いたときの判定枠の色付きの光 (OKはオレンジ)。オフ: 光りません。",
                "Цветное свечение мишени при попадании (на OK — оранжевое). Выкл.: без него."
            ),
            Item::HitFlyStyle => tr!(
                "How hit notes animate off the drum: arc up, arc right toward the gauge, straight to the top-left corner, bounce and drop, pop in place, or off.",
                "叩いたノーツの動き: 上へ弧を描く、ゲージへ向けて右へ弧を描く、左上へ真っ直ぐ飛ぶ、跳ねて落ちる、その場で拡大、またはオフ。",
                "Как ведут себя сбитые ноты: дуга вверх, дуга вправо к шкале, прямо в левый верхний угол, отскок с падением, вспышка на месте или выкл."
            ),
            Item::ChatFilter => tr!(
                "Stars out swear words in friends' messages, the global chat and lobby chats.",
                "フレンドのメッセージ、全体チャット、ロビーのチャットの悪口を伏せ字にします。",
                "Заменяет мат звёздочками в сообщениях друзей, общем чате и чатах лобби."
            ),
            Item::MessageSound => tr!(
                "A soft chime when a friend messages you (not while you're playing).",
                "フレンドからメッセージが届くと小さく鳴ります (プレイ中は鳴りません)。",
                "Тихий звон, когда друг пишет вам (не во время игры)."
            ),
            Item::LobbyAlerts => tr!(
                "In a multiplayer lobby, a sound (and the taskbar flashing while the game is in the background) when everyone's ready, when everyone waits only for you, and when the match starts.",
                "マルチのロビーで、全員の準備ができた時、あなただけを待っている時、試合が始まる時に音で知らせます (ゲームが裏にある時はタスクバーも点滅)。",
                "В лобби мультиплеера звук (а если игра свёрнута — ещё и мигание на панели задач), когда все готовы, когда ждут только вас и когда начинается матч."
            ),
            Item::NotifyMessages => tr!(
                "A pop-up when a friend messages you (they still count as unread when off).",
                "フレンドからメッセージが届くとポップアップ (オフでも未読として数えます)。",
                "Всплывашка, когда друг пишет вам (выключено — всё равно считаются непрочитанными)."
            ),
            Item::NotifyMentions => tr!(
                "A pop-up when someone says your name in the global chat.",
                "全体チャットで誰かがあなたの名前を出すとポップアップ。",
                "Всплывашка, когда кто-то называет вас в общем чате."
            ),
            Item::NotifyRequests => tr!(
                "A pop-up when someone sends you a friend request.",
                "フレンド申請が届くとポップアップ。",
                "Всплывашка, когда вам присылают заявку в друзья."
            ),
            Item::NotifyOnline => tr!(
                "A pop-up when a friend comes online.",
                "フレンドがログインするとポップアップ。",
                "Всплывашка, когда друг заходит в сеть."
            ),
            Item::NotifyPlaying => tr!(
                "A pop-up each time a friend starts a map (click it to watch).",
                "フレンドが譜面を始めるたびにポップアップ (クリックで観戦)。",
                "Всплывашка, когда друг начинает карту (клик — смотреть)."
            ),
            Item::MasterVolume => tr!(
                "Scales music and hitsounds. Anywhere: hold Alt and scroll the mouse wheel.",
                "音楽とヒット音の音量。どこでも: Altを押しながらマウスホイール。",
                "Громкость музыки и хитсаундов. Везде: Alt и колесо мыши."
            ),
            Item::UnfocusedVolume => tr!(
                "How loud the game stays while another window has focus. 100% doesn't change it.",
                "別のウィンドウを使っている間の音量です。100%で変わりません。",
                "Насколько громкой остаётся игра, пока активно другое окно. 100% ничего не меняет."
            ),
            Item::MusicVolume | Item::FxVolume => tr!(
                "Left / Right to adjust.",
                "左 / 右で調整。",
                "Влево / вправо — изменить."
            ),
            Item::AudioBuffer => tr!(
                "Smaller = less audio latency; raise it if you hear crackling.",
                "小さいほど音の遅延が少ない。ノイズが聞こえたら上げます。",
                "Меньше = меньше задержка звука; увеличьте, если трещит."
            ),
            Item::BackgroundDim => tr!(
                "How dark the map background is during play. 100% hides it.",
                "プレイ中の譜面の背景の暗さ。100%で見えなくなります。",
                "Насколько тёмен фон карты в игре. 100% прячет его."
            ),
            Item::BackgroundDimBlack => tr!(
                "On: in songs the background dims to pure black, and is black when there's none. Off: the interface's grey.",
                "オン: 曲中の背景は真っ黒まで暗くなり、背景がなければ黒。オフ: インターフェースの灰色。",
                "Вкл: в песне фон темнеет до чёрного и чёрный, если фона нет. Выкл: серый цвет интерфейса."
            ),
            Item::PresentMode => tr!(
                "Used during songs. vsync is smoothest on Wayland; mailbox/immediate add judder.",
                "曲中に使います。Waylandではvsyncが一番なめらか。mailbox/immediateはカクつきます。",
                "Для песен. На Wayland плавнее всего vsync; mailbox/immediate дёргаются."
            ),
            Item::Renderer => tr!(
                "What draws the game: picking one restarts it. If it closes right after starting or crashes, try another: Vulkan or DirectX 12 on Windows (Auto picks DirectX 12). OpenGL always uses vsync on Linux.",
                "ゲームを描くグラフィックスAPI: 選ぶと再起動します。起動直後に閉じたりクラッシュしたら別のものを: WindowsならVulkanかDirectX 12 (自動ではDirectX 12)。LinuxのOpenGLは常に垂直同期です。",
                "Чем рисуется игра: при выборе она перезапустится. Если она закрывается сразу после запуска или вылетает, попробуй другой: на Windows Vulkan или DirectX 12 (Авто выбирает DirectX 12). OpenGL на Linux всегда с vsync."
            ),
            Item::MenuVsync => tr!(
                "Everything but playing a song uses vsync: song select (and its autoplay preview), settings, results, replays and autoplay.",
                "曲のプレイ以外は垂直同期: 選曲 (とオートのプレビュー)、設定、リザルト、リプレイ、オート。",
                "Всё, кроме игры, с vsync: выбор песни (и превью автоплея), настройки, итоги, повторы и автоплей."
            ),
            Item::HalfResolution => tr!(
                "Draw at half resolution, scaled up exactly 2x: chunky, crisp pixels and a quarter of the GPU work. For high-DPI screens.",
                "半分の解像度で描き、ちょうど2倍に拡大: くっきり大きな画素、GPUの負荷は1/4。高DPIの画面向け。",
                "Рисовать в половинном разрешении и растягивать ровно в 2x: чёткие крупные пиксели, четверть работы GPU."
            ),
            Item::FpsCap => tr!(
                "mailbox/immediate only. A few times your refresh rate is plenty.",
                "mailbox/immediateのみ。リフレッシュレートの数倍で十分です。",
                "Только mailbox/immediate. Хватит нескольких частот обновления экрана."
            ),
            Item::OriginalNames => tr!(
                "Show songs' titles and artists in their own script (Russian, Japanese...) where the map has them. Off: romanised, as osu! lists them.",
                "譜面にあれば、曲名とアーティストを原語の文字 (日本語、ロシア語など) で表示します。オフ: osu!と同じくローマ字で。",
                "Показывать названия и исполнителей на языке оригинала (русском, японском...), если они есть в карте. Выкл.: латиницей, как в списках osu!."
            ),
            Item::SelectInfo => tr!(
                "Song select shows how many songs and maps there are, and the graphics and audio devices at the bottom.",
                "選曲画面に曲と譜面の数、下にグラフィックとオーディオのデバイスを表示。",
                "Выбор песни показывает число песен и карт, а внизу видеокарту и аудиоустройство."
            ),
            Item::ClearLamps => tr!(
                "Song select shows a coloured lamp by each chart: failed, cleared, full combo or 100%. Adds the Progress panel and random picks of unplayed (Ctrl+F2) or failed (Ctrl+Shift+F2) charts.",
                "選曲画面で各譜面にクリアランプ (失敗・クリア・フルコンボ・100%) を表示。進捗パネルと未プレイ (Ctrl+F2)・失敗 (Ctrl+Shift+F2) 譜面のランダム選択も使えます。",
                "Выбор песни показывает цветную лампу у каждой карты: провал, пройдена, фулл комбо или 100%. Добавляет панель «Прогресс» и случайный выбор несыгранных (Ctrl+F2) или проваленных (Ctrl+Shift+F2) карт."
            ),
            Item::ShowFps => tr!(
                "FPS readout in the corner: off, simple (FPS only), or detailed (frame time, worst frame, mode). Shortcut: F10.",
                "隅のFPS表示: オフ、シンプル（FPSのみ）、詳細（フレーム時間・最悪値・モード）。ショートカット: F10。",
                "Счётчик FPS в углу: выкл, простой (только FPS) или подробный (время кадра, пик, режим). Клавиша: F10."
            ),
            Item::Animations => tr!(
                "Menu motion: screen fades, sliding highlights, opening lists, results count-up. Gameplay is unaffected.",
                "メニューの動き: 画面のフェード、ハイライトの移動、リストの開閉、リザルトのカウント。プレイは変わりません。",
                "Движение меню: переходы, скользящая подсветка, списки, отсчёт итогов. На игру не влияет."
            ),
            Item::Splash => tr!(
                "The animated intro when taiko.rs starts (any key or click skips it).",
                "taiko.rs起動時のアニメーション (キーかクリックで飛ばせます)。",
                "Анимация при запуске taiko.rs (любая клавиша или клик пропускает)."
            ),
            Item::EpilepsyWarning => tr!(
                "A warning about flashing lights before anything else when taiko.rs starts (any key or click closes it).",
                "taiko.rs起動時に最初に出る、点滅する光についての注意 (キーかクリックで閉じます)。",
                "Предупреждение о мигающем свете в самом начале при запуске taiko.rs (любая клавиша или клик закрывает)."
            ),
            Item::ResetMapOffsets => tr!(
                "Clears the offset each map has of its own, back to just the audio offset. Press twice. They're kept in map_offsets.backup.tsv.",
                "譜面ごとのオフセットを消して、全体のオフセットだけに戻します。2回押してください。map_offsets.backup.tsvに残ります。",
                "Убирает оффсеты отдельных карт, остаётся только общий. Нажмите дважды. Копия остаётся в map_offsets.backup.tsv."
            ),
            Item::Guide => tr!(
                "The whole guide: the drum, the offset, songs, mods and every key worth knowing. The first launch shows a short part of it.",
                "ガイドの全ページ: 太鼓、オフセット、曲、Mod、覚えておきたいキーのすべて。初回起動時はその一部だけを表示します。",
                "Весь гид: барабан, оффсет, песни, моды и все полезные клавиши. При первом запуске показывается его короткая часть."
            ),
            Item::Letterbox => tr!(
                "In fullscreen, the whole game runs at a resolution of your own with black around it. Turning it on goes fullscreen.",
                "フルスクリーンで、ゲーム全体を好きな解像度で動かし、周りを黒くします。オンにするとフルスクリーンになります。",
                "В полном экране вся игра идёт в своём разрешении, а вокруг чёрное. Включение переводит в полный экран."
            ),
            Item::LetterboxSize => tr!(
                "Every resolution the monitor reports, custom ones from the graphics driver too, or type your own.",
                "モニターが報告するすべての解像度 (ドライバーで追加したものも含む)。自分で入力もできます。",
                "Все разрешения, что отдаёт монитор, включая кастомные из драйвера. Или введите своё."
            ),
            Item::LetterboxX => tr!(
                "Where the game sits between the sides of the screen: -100 left, 0 the middle, 100 right.",
                "画面の左右のどこに置くか: -100 左、0 中央、100 右。",
                "Где игра стоит по ширине экрана: -100 слева, 0 по центру, 100 справа."
            ),
            Item::LetterboxY => tr!(
                "Where the game sits between the top and the bottom: -100 top, 0 the middle, 100 bottom.",
                "画面の上下のどこに置くか: -100 上、0 中央、100 下。",
                "Где игра стоит по высоте экрана: -100 сверху, 0 по центру, 100 снизу."
            ),
            Item::LegacyMenu => tr!(
                "Song select as 1.0 drew it: a list of rows, the details beside it, Mods, Random and Play under them, and no camera move from the main menu.",
                "1.0の選曲画面: 行のリスト、その横に詳細、下にMod・ランダム・プレイ。メインメニューからのカメラ移動はありません。",
                "Выбор песни как в 1.0: список строк, рядом детали, под ними Моды, Случайная и Играть, без перелёта камеры из главного меню."
            ),
            Item::MenuNotesDim => tr!(
                "How faint the song's notes are on the main menu's lane. 100% hides them. The notes drifting behind the menu stay as they are.",
                "メインメニューのレーンを流れる曲のノーツの薄さ。100%で見えなくなります。背景を流れるノーツは変わりません。",
                "Насколько бледны ноты песни на дорожке главного меню. 100% прячет их. Ноты за меню не меняются."
            ),
            Item::MenuNotes => tr!(
                "The playing song's notes drift along routes behind the main menu, one for each Multiverse universe.",
                "再生中の曲のノーツが、Multiverseのユニバースごとの道筋を流れていきます。",
                "Ноты играющей песни плывут по маршрутам за главным меню, по одному на вселенную Multiverse."
            ),
            Item::VisualOffset => tr!(
                "Draws notes earlier to make up for display lag; raise it if notes reach the drum after the beat. Judging stays on the audio. In a song: Ctrl + - / +.",
                "画面の遅れを補うためノーツを早めに描きます。拍より遅れて届くなら上げます。判定は音のまま。曲中: Ctrl + - / +。",
                "Рисует ноты раньше, чтобы скрыть задержку экрана; увеличьте, если ноты опаздывают. Судит по звуку. В песне: Ctrl + - / +."
            ),
            Item::UpdateChannel => tr!(
                "dev: test builds that haven't reached everyone yet (may break). Switch, then Update installs that channel's build.",
                "dev: まだ全員に届いていない試験ビルド (壊れるかも)。切り替えてからアップデートでそのビルドを入れます。",
                "dev: тестовые сборки, ещё не для всех (могут сломаться). Переключите, и Обновление поставит сборку канала."
            ),
            Item::Update => tr!(
                "Enter: look for a newer build, or install it (Ctrl+U in any menu). taiko.rs restarts into it.",
                "Enter: 新しいビルドを探す、または入れる (どのメニューでもCtrl+U)。taiko.rsが再起動します。",
                "Enter: найти новую сборку или поставить её (Ctrl+U в любом меню). taiko.rs перезапустится."
            ),
            // No explanation: krokodil_koban knows.
            Item::KrokodilKoban => "",
            Item::Advanced(_) => tr!(
                "The rarely needed settings of this section, under this row while it's on. The search finds them either way.",
                "このセクションのあまり使わない設定。オンの間この下に表示されます。検索ではいつでも見つかります。",
                "Редко нужные настройки этого раздела: видны под этой строкой, пока она включена. Поиск находит их всегда."
            ),
            Item::StaffMode => tr!(
                "Shows your staff tools: the ADMIN tab, deleting chat lines, Love and EPIC. Off at every start; Ctrl+Shift+F9 anywhere.",
                "スタッフ用の機能を表示: ADMINタブ、チャットの削除、LoveとEPIC。起動時は毎回オフ。Ctrl+Shift+F9でどこでも。",
                "Инструменты модерации: вкладка ADMIN, удаление сообщений, Love и EPIC. При запуске выключен; Ctrl+Shift+F9 где угодно."
            ),
            Item::AutoplayStyle => tr!(
                "Which hand autoplay hits each note with: kddk full / semi alternate, single tap, roll, or ddkk.",
                "オートプレイが各ノーツをどちらの手で叩くか: kddkのフル/セミ交互、片手、ロール、ddkk。",
                "Какой рукой автоигра бьёт каждую ноту: kddk полное / частичное чередование, одной рукой, ролл или ddkk."
            ),
            Item::AutoplayBinding => tr!(
                "The order autoplay's four keys light the drum in (kddk): 1324 puts each hand's don on the other side.",
                "オートプレイの4つのキーが太鼓を光らせる順番 (kddk): 1324は各手のドンを反対側にします。",
                "Порядок, в котором четыре клавиши автоигры зажигают барабан (kddk): 1324 ставит дон каждой руки на другую сторону."
            ),
            Item::AutoplayLeftHanded => tr!(
                "Autoplay leads with the left hand instead of the right.",
                "オートプレイが右手ではなく左手から叩きます。",
                "Автоигра начинает с левой руки, а не с правой."
            ),
            Item::SongSelectLayout => tr!(
                "Drag the edge between the song list and the map panel. Enter: back to the default.",
                "曲リストと譜面パネルの間の境目をドラッグ。Enter: 初期設定に戻す。",
                "Тяните границу между списком песен и панелью карты. Enter: по умолчанию."
            ),
            Item::Changelog => tr!(
                "Enter: the latest changes. They also show by themselves after an update.",
                "Enter: 最新の変更点。アップデート後にも自動で表示されます。",
                "Enter: последние изменения. После обновления они показываются сами."
            ),
            Item::CheckUpdates => tr!(
                "Look for a newer build each time taiko.rs starts and install it straight away (the game restarts by itself once you're in a menu), and for newer versions of the songs you pick on osu!.",
                "起動のたびに新しいビルドを探してすぐに入れ (メニューにいるときに自動で再起動します)、選んだ曲のosu!での新しい版も探します。",
                "Искать новую сборку при каждом запуске и сразу ставить её (игра перезапустится сама, когда вы в меню), а также новые версии выбранных песен на osu!."
            ),
            Item::Fullscreen => tr!(
                "F11 or Alt+Enter. Rebind in Input > Fullscreen.",
                "F11 または Alt+Enter。入力設定で変更できます。",
                "F11 или Alt+Enter. Переназначение: Ввод > Полный экран."
            ),
            Item::WindowSize => tr!(
                "Enter: pick a size (or type one); Left/Right: the next size. Dragging the window's edges works too.",
                "Enter: サイズを選ぶ (入力も可)。左/右: 次のサイズ。ウィンドウの端のドラッグでも変えられます。",
                "Enter: выбрать размер (или ввести); влево/вправо: следующий. Можно тянуть края окна."
            ),
            Item::CrashReports => tr!(
                "After a crash, the next start sends its report to the developers: the build, the system, the graphics card and where it crashed. No account or folder names.",
                "クラッシュしたら、次の起動時にレポートを開発者に送ります: ビルド、システム、グラフィックカード、落ちた場所。アカウント名やフォルダ名は含みません。",
                "После вылета следующий запуск отправит отчёт разработчикам: сборку, систему, видеокарту и место вылета. Без имени аккаунта и папок."
            ),
            Item::IdleScreen => tr!(
                "After this long without a key, click or move, menus fade away and the song's disc turns over the blurred background. Anything brings them back.",
                "この時間キー・クリック・マウス操作がないと、メニューが消えてぼかした背景の上で曲のディスクが回ります。何か操作すれば戻ります。",
                "Если столько времени не нажимать клавиши и не двигать мышь, меню исчезает и диск песни крутится над размытым фоном. Любое действие всё вернёт."
            ),
            Item::DiscordPresence => tr!(
                "Show the map you're playing, your lobby or who you spectate in your Discord status.",
                "Discordのステータスに、プレイ中の譜面、ロビー、観戦相手を表示します。",
                "Показывать в статусе Discord карту, лобби или того, кого вы смотрите."
            ),
            Item::Skin => tr!(
                "Enter opens the list. osu! skins from osu!'s or taiko.rs's Skins folder.",
                "Enterでリスト。osu!かtaiko.rsのSkinsフォルダにあるosu!のスキン。",
                "Enter открывает список. Скины osu! из папки Skins osu! или taiko.rs."
            ),
            Item::SkinParts | Item::SkinPart(_) => tr!(
                "What's drawn from a skin, and which: the skin above, built-in, or any other (mix them). Enter opens the list.",
                "スキンから描くものとその出どころ: 上のスキン、内蔵、または他のどれか (混ぜられます)。Enterでリスト。",
                "Что берётся из скина и из какого: скин выше, встроенный или любой другой (можно смешивать). Enter: список."
            ),
            Item::CustomFolder => tr!(
                "Enter: open the folder of taiko.rs's own maps (custom sets from the website, your editor maps), kept apart from osu!'s Songs folder.",
                "Enter: taiko.rs独自の譜面 (サイトのカスタムセット、エディターの譜面) のフォルダを開く。osu!のSongsフォルダとは別です。",
                "Enter: открыть папку карт самого taiko.rs (кастомные сеты с сайта, карты из редактора), отдельно от папки Songs osu!."
            ),
            Item::MoveCustomMaps => tr!(
                "Enter: move the website's custom sets, editor maps and .tko sets an older taiko.rs put in osu!'s Songs folder into the taiko.rs maps folder. osu!'s own sets stay; scores and replays follow.",
                "Enter: 古いtaiko.rsがosu!のSongsフォルダに置いたカスタムセット、エディターの譜面、.tkoセットをtaiko.rsの譜面フォルダに移動します。osu!のセットはそのまま、スコアとリプレイはついてきます。",
                "Enter: перенести кастомные сеты с сайта, карты из редактора и сеты .tko, которые старый taiko.rs положил в папку Songs osu!, в папку карт taiko.rs. Сеты osu! остаются, рекорды и реплеи переезжают вместе с картами."
            ),
            Item::MoveCustomBack => tr!(
                "Enter: move what was moved out of osu!'s Songs folder back there.",
                "Enter: osu!のSongsフォルダから移動したものを元に戻します。",
                "Enter: вернуть перенесённое из папки Songs osu! обратно."
            ),
            Item::SkinFolder => tr!(
                "Enter: open taiko.rs's Skins folder. Drop .osk files there, then pick them above.",
                "Enter: taiko.rsのSkinsフォルダを開く。.oskファイルを置いて、上で選びます。",
                "Enter: открыть папку Skins taiko.rs. Положите туда файлы .osk и выберите выше."
            ),
            Item::Accent => tr!(
                "The interface's accent; any but red tints the greys too. Left/Right: presets (or #rrggbb in the config).",
                "インターフェースのアクセント色。赤以外は灰色にも色が付きます。左/右: プリセット (設定ファイルで#rrggbbも可)。",
                "Акцент интерфейса; любой, кроме красного, подкрашивает и серые. Влево/вправо: пресеты (или #rrggbb в конфиге)."
            ),
            Item::AccentHue => tr!(
                "Left/Right: turn the UI colour round the colour wheel, for any colour in between.",
                "左/右: UIの色を色相環で回し、間のどんな色にもできます。",
                "Влево/вправо: крутить цвет интерфейса по цветовому кругу, для любого оттенка."
            ),
            Item::NoteColours => tr!(
                "Dons' and kats' colours (Multiverse's universes have their own: M in the mod select).",
                "ドンとカッの色 (Multiverseの宇宙にはそれぞれの色: Mod選択でM)。",
                "Цвета донов и катов (у вселенных Multiverse свои: M в выборе модов)."
            ),
            Item::DonColour | Item::KatColour => tr!(
                "Enter: type a colour like #eb452c. Left/Right turn it round the colour wheel. Makes the colours your own.",
                "Enter: #eb452cのように色を入力。左/右で色相環を回します。自分だけの色になります。",
                "Enter: введите цвет вроде #eb452c. Влево/вправо крутят его по кругу. Цвета станут вашими."
            ),
        }
    }
}

#[derive(Default)]
pub struct SettingsUi {
    pub cursor: usize,
    /// Waiting for a key press for this item (a drum key or a preset key).
    pub binding: Option<Item>,
    /// Logged in as krokodil_koban: their own setting shows.
    pub krokodil: bool,
    /// The account has staff tools (an admin or a loved nominator): Staff mode shows.
    pub staff: bool,
    /// Each section's Advanced group is open (`Item::Advanced`). Not saved: closed on every start.
    pub advanced: [bool; SECTIONS.len()],
    /// Open resolution dropdown.
    pub dropdown: Option<Dropdown>,
    /// Open list of a setting's choices.
    pub choices: Option<Choices>,
    /// Typing a value for a setting.
    pub editing: Option<Edit>,
    /// Key settings whose key does two jobs (`State::key_clashes`), drawn in red, and the keys
    /// they were worked out for: they're worked out again only when one of those changes.
    pub clashes: Vec<(Item, crate::keys::Clash<Item>)>,
    pub clashes_for: Option<KeySettings>,
    /// What's typed into the search box, and the rows it finds (`ITEMS` indices, best first).
    pub search: String,
    results: Vec<usize>,
    /// What's listed as last drawn (a section, or the search's results: `RESULTS`) and the
    /// animated highlight position in it.
    shown: Cell<Option<usize>>,
    highlight: Cell<f32>,
    /// How far the list is scrolled, and how far it goes.
    scroll: Cell<f32>,
    scroll_max: Cell<f32>,
    /// The list moved by the wheel. Left out, it keeps the cursor in view.
    free: Cell<Option<Glide>>,
    /// Where the bars of `Control::Level` were drawn (x, width).
    track: Cell<(f32, f32)>,
}

/// Every key setting's key: the drums, the preset keys, the interface key and the hotkeys.
pub type KeySettings = (
    [winit::keyboard::KeyCode; 4],
    [crate::keys::Chord; 2],
    crate::keys::Chord,
    crate::keys::Bindings,
);

/// The red of a key that does two jobs.
const CLASH: u32 = 0xff6b6b;

/// Why a key setting's key is drawn in red.
pub fn clash_text(clash: crate::keys::Clash<Item>) -> String {
    match clash {
        crate::keys::Clash::With(other) => {
            tr!("same key as {}", "{}と同じキー", "та же клавиша, что «{}»"; [other.label()] [])
        }
        crate::keys::Clash::Menu(k) => {
            tr!("{} runs the menus", "{}はメニューのキー", "{} нужна меню"; [k.name()] [])
        }
    }
}

/// Top of the settings screen, a row's height, a group heading's height, a wheel notch.
const TOP: f32 = 62.0;
const ROW: f32 = 30.0;
const GROUP_H: f32 = 18.0;
const WHEEL_STEP: f32 = ROW * 2.0;
/// `SettingsUi::shown` for the search's results.
const RESULTS: usize = usize::MAX;

/// A line of the list: a group's heading or a row (`ITEMS` index), and how far down it is.
enum Line {
    Group(&'static str, f32),
    Row(usize, f32),
}

/// The playfield preset dropdown: a cursor over the flattened list, plus where each row was
/// drawn (virtual units) so the mouse can hover and click them. The first group is the player's
/// own saved sizes, which can be added, edited, deleted and reordered.
#[derive(Default)]
pub struct Dropdown {
    pub cursor: usize,
    scroll: f32,
    /// Where the list goes when it next draws: centred on the cursor (just opened), or just far
    /// enough to show it (moved by key). Otherwise it stays where the wheel or the scroll bar left
    /// it: the pointer picking rows never moves it.
    follow: Follow,
    /// How far it scrolls, and the scroll bar's track and thumb height, as last drawn.
    max_scroll: f32,
    bar: Option<[f32; 4]>,
    thumb: f32,
    /// The scroll bar is held: where in the thumb it was grabbed.
    dragging: Option<f32>,
    pub rows: Vec<(usize, [f32; 4])>,
    pub bounds: [f32; 4],
    /// Typing a size: for a new saved one (None) or saved one `i`, and the text so far.
    pub editing: Option<(Option<usize>, String)>,
    /// Where typing goes in that text (a character index).
    pub caret: usize,
    /// Buttons drawn last frame.
    pub buttons: Vec<(PresetAction, [f32; 4])>,
}

/// What the dropdown's buttons (and their keys) do to the saved sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetAction {
    /// Save the playfield's current size.
    SaveCurrent,
    /// Type a new size.
    Add,
    Edit,
    Delete,
    Up,
    Down,
}

/// Name of the saved sizes' group.
pub const SAVED: &str = "Saved";

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Follow {
    #[default]
    Centre,
    Show,
    Stay,
}

/// How far a notch of the wheel moves the dropdown's list (virtual units: three rows).
const DROPDOWN_WHEEL: f32 = 45.0;

impl Dropdown {
    pub fn new(cursor: usize) -> Dropdown {
        Dropdown {
            cursor,
            ..Default::default()
        }
    }

    /// The cursor moved by key: the list scrolls to keep it in sight.
    pub fn show_cursor(&mut self) {
        self.follow = Follow::Show;
    }

    /// The wheel: moves the list `notches` (up positive), the cursor staying where it is.
    pub fn wheel(&mut self, notches: i32) {
        self.scroll = (self.scroll - notches as f32 * DROPDOWN_WHEEL).clamp(0.0, self.max_scroll);
        self.follow = Follow::Stay;
    }

    /// Whether (`x`, `y`) is on the scroll bar.
    pub fn on_bar(&self, x: f32, y: f32) -> bool {
        self.bar
            .is_some_and(|[bx, by, bw, bh]| inside(&[bx - 4.0, by, bw + 8.0, bh], x, y))
    }

    /// A press on the scroll bar: held by the thumb where it was grabbed, or (off the thumb)
    /// with the thumb's middle jumping to the pointer.
    pub fn grab_bar(&mut self, y: f32) {
        let Some([_, top, _, track]) = self.bar else {
            return;
        };
        let thumb_y = top + self.scroll / self.max_scroll.max(1.0) * (track - self.thumb);
        let grip = if (thumb_y..thumb_y + self.thumb).contains(&y) {
            y - thumb_y
        } else {
            self.thumb / 2.0
        };
        self.dragging = Some(grip);
        self.drag_bar(y);
    }

    /// The held scroll bar follows the pointer; false when it isn't held.
    pub fn drag_bar(&mut self, y: f32) -> bool {
        let (Some(grip), Some([_, top, _, track])) = (self.dragging, self.bar) else {
            return false;
        };
        let frac = ((y - grip - top) / (track - self.thumb).max(1.0)).clamp(0.0, 1.0);
        self.scroll = frac * self.max_scroll;
        self.follow = Follow::Stay;
        true
    }

    /// Lets go of the scroll bar; whether it was held.
    pub fn release_bar(&mut self) -> bool {
        self.dragging.take().is_some()
    }

    #[cfg(test)]
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    #[cfg(test)]
    pub fn bar(&self) -> Option<[f32; 4]> {
        self.bar
    }

    #[cfg(test)]
    pub fn max_scroll(&self) -> f32 {
        self.max_scroll
    }

    /// Index of the row under (`x`, `y`) in virtual units.
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        self.rows
            .iter()
            .find(|(_, r)| inside(r, x, y))
            .map(|(i, _)| *i)
    }

    pub fn button_at(&self, x: f32, y: f32) -> Option<PresetAction> {
        self.buttons
            .iter()
            .find(|(_, r)| inside(r, x, y))
            .map(|(a, _)| *a)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        inside(&self.bounds, x, y)
    }

    fn button(&mut self, c: &mut Canvas, x: f32, y: f32, label: &str, action: PresetAction) -> f32 {
        let w = Canvas::text_width(6.0, label) + 10.0;
        let hover = c.hovered(x, y, w, 12.0);
        c.round_rect(
            [x, y],
            [w, 12.0],
            3.0,
            rgba(if hover { 0x4a4a64 } else { 0x2a2a3a }, 1.0),
            rgba(0x5a5a74, 1.0),
            1.0,
        );
        c.text(x + 5.0, y + 3.0, 6.0, rgba(0xffffff, 1.0), label);
        self.buttons.push((action, [x, y, w, 12.0]));
        w
    }

    /// Draws the list centred on screen. `groups`: (aspect name, resolutions), the saved sizes
    /// first when there are any; `saved`: how many; `current`: the preset matching the playfield
    /// now; `playfield`: its size in pixels.
    pub fn draw(
        &mut self,
        c: &mut Canvas,
        groups: &[(&str, Vec<(u32, u32)>)],
        saved: usize,
        current: Option<(u32, u32)>,
        native: (u32, u32),
        playfield: (u32, u32),
    ) {
        const ROW: f32 = 15.0;
        const HEAD: f32 = 16.0;
        enum Line<'a> {
            Head(&'a str),
            Row(usize, u32, u32),
            /// No saved sizes yet.
            Hint,
            /// Typing a new saved size.
            Input,
        }
        let w = c.width;
        c.rect(0.0, 0.0, w, 480.0, rgba(0x000000, 0.55));
        self.buttons.clear();

        // Lay out, then scroll so the cursor row (or the size being typed) stays visible.
        let adding = matches!(self.editing, Some((None, _)));
        let mut layout: Vec<(Line, f32)> = Vec::new();
        let mut y = 0.0;
        if saved == 0 {
            layout.push((Line::Head(SAVED), y));
            layout.push((if adding { Line::Input } else { Line::Hint }, y + HEAD));
            y += HEAD + ROW;
        }
        let mut index = 0;
        for (name, list) in groups {
            layout.push((Line::Head(name), y));
            y += HEAD;
            for &(rw, rh) in list {
                layout.push((Line::Row(index, rw, rh), y));
                index += 1;
                y += ROW;
            }
            // A new saved size is typed below the others.
            if adding && saved > 0 && index == saved {
                layout.push((Line::Input, y));
                y += ROW;
            }
        }

        let (bw, max_h) = (360.0, 390.0);
        let bh = (y + 8.0 + 78.0).min(max_h);
        let (bx, by) = ((w - bw) / 2.0, (480.0 - bh) / 2.0);
        self.bounds = [bx, by, bw, bh];
        c.round_rect(
            [bx, by],
            [bw, bh],
            8.0,
            rgba(0x15151d, 0.98),
            rgba(accent(), 0.8),
            1.5,
        );
        let title_w = c.text(
            bx + 14.0,
            by + 12.0,
            9.0,
            rgba(0xffffff, 1.0),
            Item::PlayfieldPreset.label(),
        );
        let screen = tr!("screen {}x{}", "画面 {}x{}", "экран {}x{}"; [native.0, native.1] []);
        c.text_right(
            bx + bw - 14.0,
            by + 13.0,
            7.0,
            rgba(0x6f6f86, 1.0),
            &Canvas::fit(7.0, bw - 28.0 - title_w - 10.0, &screen),
        );
        let save_label = tr!("+ Save current {}x{}", "+ 今の{}x{}を保存", "+ Сохранить текущий {}x{}"; [playfield.0, playfield.1] []);
        let bw0 = self.button(
            c,
            bx + 14.0,
            by + 28.0,
            &save_label,
            PresetAction::SaveCurrent,
        );
        self.button(
            c,
            bx + 20.0 + bw0,
            by + 28.0,
            tr!("+ Add size", "+ サイズを追加", "+ Добавить размер"),
            PresetAction::Add,
        );

        let (top, view) = (by + 48.0, bh - 78.0);
        let focus = layout.iter().find(|(l, _)| match (l, &self.editing) {
            (Line::Input, _) => true,
            (Line::Row(i, ..), Some((Some(e), _))) => i == e,
            (Line::Row(i, ..), None) => *i == self.cursor,
            _ => false,
        });
        let focus_y = focus.map(|l| l.1).unwrap_or(0.0);
        self.max_scroll = (y - view).max(0.0);
        // A size being typed stays in sight; otherwise the list only moves when asked to.
        let follow = if self.editing.is_some() && self.follow == Follow::Stay {
            Follow::Show
        } else {
            self.follow
        };
        self.scroll = match follow {
            Follow::Centre => focus_y - view / 2.0,
            Follow::Show => self.scroll.min(focus_y).max(focus_y + ROW - view),
            Follow::Stay => self.scroll,
        }
        .clamp(0.0, self.max_scroll);
        if self.editing.is_none() {
            self.follow = Follow::Stay;
        }
        self.rows.clear();
        let text_input = |c: &mut Canvas, ry: f32, text: &str| {
            c.round_rect(
                [bx + 8.0, ry],
                [bw - 16.0, ROW - 2.0],
                4.0,
                rgba(0x1d1d27, 1.0),
                rgba(0xFFD34D, 1.0),
                1.0,
            );
            c.input(
                crate::text_input::Field::Resolution,
                [bx + 22.0, ry + 3.5, (bw - 120.0).max(20.0), 9.0],
                7.0,
                text,
                "",
                rgba(0xFFD34D, 1.0),
                false,
                true,
            );
            c.text_right(
                bx + bw - 22.0,
                ry + 3.5,
                6.0,
                rgba(0x8a8aa0, 1.0),
                tr!("width x height", "幅 x 高さ", "ширина x высота"),
            );
        };
        for (line, ly) in layout {
            let ry = top + ly - self.scroll;
            if ry < top - 1.0 || ry + ROW > top + view + 1.0 {
                continue;
            }
            match line {
                Line::Head(name) => {
                    let name = match name {
                        SAVED => tr!("Saved", "保存済み", "Сохранённые"),
                        "Other" => tr!("Other", "その他", "Другие"),
                        _ => name,
                    };
                    c.text(bx + 14.0, ry + 5.0, 7.0, rgba(accent(), 1.0), name);
                }
                Line::Hint => {
                    let hint = tr!(
                        "none yet: S saves the playfield's size, A adds one",
                        "まだありません: Sで今のサイズを保存、Aで追加",
                        "пока нет: S сохраняет размер поля, A добавляет"
                    );
                    c.text(bx + 22.0, ry + 3.5, 6.0, rgba(0x6f6f86, 1.0), hint);
                }
                Line::Input => {
                    if let Some((_, text)) = &self.editing {
                        text_input(c, ry, text);
                    }
                }
                Line::Row(i, rw, rh) => {
                    if let Some((Some(e), text)) = &self.editing
                        && *e == i
                    {
                        text_input(c, ry, text);
                        continue;
                    }
                    let selected = i == self.cursor && self.editing.is_none();
                    if selected {
                        c.round_rect(
                            [bx + 8.0, ry],
                            [bw - 16.0, ROW - 2.0],
                            4.0,
                            rgba(0x34344a, 1.0),
                            rgba(accent(), 1.0),
                            1.0,
                        );
                    }
                    self.rows.push((i, [bx + 8.0, ry, bw - 16.0, ROW - 2.0]));
                    c.text(
                        bx + 22.0,
                        ry + 3.5,
                        7.0,
                        rgba(if selected { 0xffffff } else { 0xc8c8d8 }, 1.0),
                        &format!("{rw} x {rh}"),
                    );
                    let fits = rw <= native.0 && rh <= native.1;
                    let mut right = bx + bw - 22.0;
                    if selected && i < saved {
                        // Buttons for the saved size, right to left.
                        for (label, action) in [
                            (tr!("del", "削除", "удалить"), PresetAction::Delete),
                            (tr!("edit", "編集", "изменить"), PresetAction::Edit),
                            (tr!("down", "下へ", "вниз"), PresetAction::Down),
                            (tr!("up", "上へ", "вверх"), PresetAction::Up),
                        ] {
                            let lw = Canvas::text_width(6.0, label) + 10.0;
                            right -= lw;
                            self.button(c, right, ry + 0.5, label, action);
                            right -= 4.0;
                        }
                        right -= 6.0;
                    }
                    let (tag, col) = if !fits {
                        (tr!("too big", "大きすぎ", "слишком большой"), 0x8a8aa0)
                    } else if Some((rw, rh)) == current {
                        (current_tag(), 0x86E05A)
                    } else {
                        ("", 0)
                    };
                    c.text_right(right, ry + 3.5, 7.0, rgba(col, 1.0), tag);
                }
            }
        }
        // The scroll bar, when there's more than fits: wheel, click or drag it.
        self.bar = None;
        if self.max_scroll > 0.0 {
            let (bar_x, bar_w) = (bx + bw - 7.0, 4.0);
            let bar = [bar_x, top, bar_w, view];
            self.bar = Some(bar);
            self.thumb = (view * view / (view + self.max_scroll)).clamp(18.0, view);
            let thumb_y = top + self.scroll / self.max_scroll * (view - self.thumb);
            let lit = self.dragging.is_some() || c.hovered(bar_x - 4.0, top, bar_w + 8.0, view);
            c.round_rect(
                [bar_x, top],
                [bar_w, view],
                2.0,
                rgba(0x0e0e14, 0.9),
                rgba(0x2a2a38, 1.0),
                1.0,
            );
            c.round_rect(
                [bar_x, thumb_y],
                [bar_w, self.thumb],
                2.0,
                rgba(if lit { accent() } else { 0x8a8aa8 }, 0.95),
                rgba(0, 0.0),
                0.0,
            );
        }
        let (line1, line2) = if self.editing.is_some() {
            (
                tr!(
                    "type a size like 1280x720   Enter save   Esc cancel",
                    "1280x720のように入力   Enter 保存   Esc 取消",
                    "введите размер вроде 1280x720   Enter сохранить   Esc отмена"
                ),
                "",
            )
        } else {
            (
                tr!(
                    "Up/Down or mouse choose   Enter/click apply   Esc close",
                    "上下かマウスで選択   Enter/クリック 適用   Esc 閉じる",
                    "Вверх/вниз или мышь   Enter/клик применить   Esc закрыть"
                ),
                tr!(
                    "S save current   A add   E edit   Del delete   Shift+Up/Down move",
                    "S 今のを保存   A 追加   E 編集   Del 削除   Shift+上下 移動",
                    "S сохранить   A добавить   E изменить   Del удалить   Shift+вверх/вниз двигать"
                ),
            )
        };
        c.text_centered(w / 2.0, by + bh - 20.0, 6.0, rgba(0x6f6f86, 1.0), line1);
        c.text_centered(w / 2.0, by + bh - 10.0, 6.0, rgba(0x6f6f86, 1.0), line2);
    }
}

/// A value being typed into a setting's row.
pub struct Edit {
    pub item: Item,
    pub text: String,
    /// Where typing goes: a character index into `text`.
    pub caret: usize,
    /// Still the value it opened with: the first key typed replaces it.
    pub fresh: bool,
}

impl Edit {
    pub fn new(item: Item, text: String) -> Edit {
        Edit {
            item,
            caret: text.chars().count(),
            text,
            fresh: true,
        }
    }

    /// Adds typed text at the caret (control characters dropped), up to `max` characters.
    pub fn type_text(&mut self, typed: &str, max: usize) {
        if self.fresh {
            self.text.clear();
            self.caret = 0;
            self.fresh = false;
        }
        caret_insert(&mut self.text, &mut self.caret, typed, max);
    }

    pub fn backspace(&mut self) {
        if self.fresh {
            self.text.clear();
            self.caret = 0;
            self.fresh = false;
        } else {
            caret_backspace(&mut self.text, &mut self.caret);
        }
    }

    /// Left / Right / Home / End move the caret, Delete removes the character after it.
    /// Says whether the key was one of those.
    pub fn nav(&mut self, code: winit::keyboard::KeyCode) -> bool {
        // The value that opened is replaced by typing; moving into it keeps it to edit.
        let used = caret_nav(&mut self.text, &mut self.caret, code);
        if used {
            self.fresh = false;
        }
        used
    }
}

/// Inserts `typed` (control characters dropped) at char index `caret`, up to `max` characters.
pub fn caret_insert(text: &mut String, caret: &mut usize, typed: &str, max: usize) {
    *caret = (*caret).min(text.chars().count());
    for ch in typed.chars().filter(|ch| !ch.is_control()) {
        if text.chars().count() < max {
            text.insert(byte_at(text, *caret), ch);
            *caret += 1;
        }
    }
}

pub fn caret_backspace(text: &mut String, caret: &mut usize) {
    *caret = (*caret).min(text.chars().count());
    if *caret > 0 {
        *caret -= 1;
        text.remove(byte_at(text, *caret));
    }
}

/// Moves the caret (Left, Right, Home, End) or deletes after it (Delete); false for other keys.
pub fn caret_nav(text: &mut String, caret: &mut usize, code: winit::keyboard::KeyCode) -> bool {
    use winit::keyboard::KeyCode::*;
    let len = text.chars().count();
    *caret = (*caret).min(len);
    match code {
        ArrowLeft => *caret = caret.saturating_sub(1),
        ArrowRight => *caret = (*caret + 1).min(len),
        Home => *caret = 0,
        End => *caret = len,
        Delete => {
            if *caret < len {
                text.remove(byte_at(text, *caret));
            }
        }
        _ => return false,
    }
    true
}

fn byte_at(text: &str, caret: usize) -> usize {
    text.char_indices()
        .nth(caret)
        .map_or(text.len(), |(b, _)| b)
}

/// Where the caret is drawn: the text before it, in `size`, from the text's left edge.
pub fn caret_x(size: f32, text: &str, caret: usize) -> f32 {
    Canvas::text_width(size, &text.chars().take(caret).collect::<String>())
}

/// A setting's choices in one list (skins, present modes, ...), so picking one isn't stepping
/// through them all.
pub struct Choices {
    pub item: Item,
    pub names: Vec<String>,
    /// The one in use, marked "current".
    pub current: Option<usize>,
    /// Top right: how many skins are installed, the folder in use, ...
    pub note: String,
    pub cursor: usize,
    pub search: String,
}

impl Choices {
    /// Opens on the choice in use.
    pub fn new(item: Item, names: Vec<String>, current: Option<usize>, note: String) -> Choices {
        Choices {
            item,
            names,
            current,
            note,
            cursor: current.unwrap_or(0),
            search: String::new(),
        }
    }

    /// The lists long enough to search: fonts, and skins (for the whole skin or one part).
    pub fn searchable(&self) -> bool {
        matches!(self.item, Item::UiFont | Item::Skin | Item::SkinPart(_))
    }

    /// Indices stay in the original list, so selecting a filtered row picks the right family.
    pub fn visible(&self) -> Vec<usize> {
        let query = self.search.trim().to_lowercase();
        self.names
            .iter()
            .enumerate()
            .filter(|(_, name)| !self.searchable() || name.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn set_search(&mut self, text: String) {
        self.search = text.chars().filter(|c| !c.is_control()).take(128).collect();
        let visible = self.visible();
        if !visible.contains(&self.cursor) {
            self.cursor = visible.first().copied().unwrap_or(0);
        }
    }

    pub fn selected(&self) -> Option<usize> {
        self.visible().into_iter().find(|&i| i == self.cursor)
    }

    pub fn move_cursor(&mut self, delta: i32) {
        let visible = self.visible();
        if visible.is_empty() {
            return;
        }
        let at = visible.iter().position(|&i| i == self.cursor).unwrap_or(0) as i32;
        self.cursor = visible[(at + delta).clamp(0, visible.len() as i32 - 1) as usize];
    }

    pub fn draw_search(&self, c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, size: f32) {
        c.round_rect(
            [x, y],
            [w, h],
            4.0,
            rgba(0x23232f, 1.0),
            rgba(accent(), 0.8),
            1.0,
        );
        c.hit(x, y, w, h, Hit::ChoiceSearch);
        let placeholder = if self.item == Item::UiFont {
            tr!("Search fonts...", "フォントを検索...", "Поиск шрифтов...")
        } else {
            tr!("Search skins...", "スキンを検索...", "Поиск скинов...")
        };
        c.input(
            crate::text_input::Field::FontSearch,
            [x + 8.0, y + (h - size) / 2.0, w - 16.0, size + 2.0],
            size,
            &self.search,
            placeholder,
            rgba(0xffffff, 1.0),
            false,
            true,
        );
    }

    pub fn draw(&self, c: &mut Canvas) {
        const ROW: f32 = 18.0;
        let w = c.width;
        c.rect(0.0, 0.0, w, 480.0, rgba(0x000000, 0.55));
        let visible = self.visible();
        let n = visible.len();
        let search_h = if self.searchable() { 32.0 } else { 0.0 };
        let (bw, max_h) = ((w - 48.0).min(420.0), 380.0);
        let bh = (self.names.len().max(1) as f32 * ROW + 56.0 + search_h).min(max_h);
        let (bx, by) = ((w - bw) / 2.0, (480.0 - bh) / 2.0);
        c.round_rect(
            [bx, by],
            [bw, bh],
            8.0,
            rgba(0x15151d, 0.98),
            rgba(accent(), 0.8),
            1.5,
        );
        let title_w = c.text(
            bx + 14.0,
            by + 12.0,
            9.0,
            rgba(0xffffff, 1.0),
            self.item.label(),
        );
        c.text_right(
            bx + bw - 14.0,
            by + 13.0,
            7.0,
            rgba(0x6f6f86, 1.0),
            &Canvas::fit_end(7.0, bw - 38.0 - title_w, &self.note),
        );
        if self.searchable() {
            self.draw_search(c, bx + 12.0, by + 32.0, bw - 24.0, 24.0, 8.0);
        }
        let (top, view) = (by + 32.0 + search_h, bh - 50.0 - search_h);
        let at = visible.iter().position(|&i| i == self.cursor).unwrap_or(0);
        let scroll = (at as f32 * ROW - view / 2.0).clamp(0.0, (n as f32 * ROW - view).max(0.0));
        if visible.is_empty() {
            c.text(
                bx + 20.0,
                top + 5.0,
                8.0,
                rgba(0x8a8aa0, 1.0),
                tr!(
                    "No fonts found",
                    "フォントが見つかりません",
                    "Шрифты не найдены"
                ),
            );
        }
        for (row, i) in visible.iter().copied().enumerate() {
            let name = &self.names[i];
            let y = top + row as f32 * ROW - scroll;
            if y < top - 1.0 || y + ROW > top + view + 1.0 {
                continue;
            }
            let selected = i == self.cursor;
            let hover = c.hovered(bx + 8.0, y, bw - 16.0, ROW - 2.0);
            if selected || hover {
                c.round_rect(
                    [bx + 8.0, y],
                    [bw - 16.0, ROW - 2.0],
                    4.0,
                    rgba(0x34344a, 1.0),
                    rgba(if selected { accent() } else { 0x3a3a4e }, 1.0),
                    1.0,
                );
            }
            c.hit(bx + 8.0, y, bw - 16.0, ROW, Hit::ChoiceRow(i));
            let current = self.current == Some(i);
            let room = bw
                - 40.0
                - if current {
                    Canvas::text_width(7.0, current_tag()) + 8.0
                } else {
                    0.0
                };
            c.text(
                bx + 20.0,
                y + 5.0,
                7.0,
                rgba(if selected { 0xffffff } else { 0xc8c8d8 }, 1.0),
                &Canvas::fit(7.0, room, name),
            );
            if current {
                c.text_right(
                    bx + bw - 20.0,
                    y + 5.0,
                    7.0,
                    rgba(0x86E05A, 1.0),
                    current_tag(),
                );
            }
        }
        let hint = if self.searchable() {
            tr!(
                "Type to search   Up/Down select   Enter use   Esc clear/close",
                "入力で検索   上下で選択   Enter決定   Esc消去/閉じる",
                "Введите название   Вверх/вниз выбрать   Enter применить   Esc очистить/закрыть"
            )
        } else {
            tr!(
                "Up/Down or mouse   Enter/click use   Esc close",
                "上下かマウス   Enter/クリック 使う   Esc 閉じる",
                "Вверх/вниз или мышь   Enter/клик выбрать   Esc закрыть"
            )
        };
        c.text_centered(
            w / 2.0,
            by + bh - 11.0,
            6.0,
            rgba(0x6f6f86, 1.0),
            &Canvas::fit_hints(6.0, bw - 16.0, hint),
        );
    }
}

/// The mark on the choice in use.
fn current_tag() -> &'static str {
    tr!("current", "使用中", "текущий")
}

fn inside(r: &[f32; 4], x: f32, y: f32) -> bool {
    x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]
}

impl SettingsUi {
    pub fn item(&self) -> Item {
        ITEMS[self.cursor].1
    }

    pub fn move_cursor(&mut self, delta: i32) {
        self.free.set(None);
        self.editing = None;
        if !self.search.is_empty() {
            let at = self
                .results
                .iter()
                .position(|&i| i == self.cursor)
                .unwrap_or(0) as i32;
            if let Some(&i) = self
                .results
                .get((at + delta).clamp(0, self.results.len() as i32 - 1) as usize)
            {
                self.cursor = i;
            }
            return;
        }
        self.reveal();
        let start = self.cursor;
        self.cursor = (self.cursor as i32 + delta).clamp(0, ITEMS.len() as i32 - 1) as usize;
        // Past a row that isn't shown, or back where it was at the end of the list.
        while !self.lists(self.cursor) {
            let next = self.cursor as i32 + delta.signum();
            self.cursor = if (0..ITEMS.len() as i32).contains(&next) && delta != 0 {
                next as usize
            } else {
                start
            };
            if self.cursor == start {
                break;
            }
        }
    }

    /// The wheel: moves the list `notches` on, within what's listed. The cursor stays.
    pub fn scroll_by(&self, notches: i32) {
        let mut glide = self.free.get().unwrap_or(Glide::at(self.scroll.get()));
        glide.goal = (glide.goal + notches as f32 * WHEEL_STEP).clamp(0.0, self.scroll_max.get());
        self.free.set(Some(glide));
    }

    /// `text` in the search box: lists what it finds and puts the cursor on the best of it.
    /// `key` gives a key setting's key as shown.
    pub fn set_search(&mut self, text: String, key: &dyn Fn(Item) -> String) {
        self.search = text;
        self.free.set(None);
        self.editing = None;
        self.results = if self.search.trim().is_empty() {
            Vec::new()
        } else {
            crate::settings_search::find(&self.search, key, &|item| self.shows(item))
        };
        if let Some(&first) = self.results.first() {
            self.cursor = first;
        }
    }

    /// Back to the sections.
    pub fn clear_search(&mut self) {
        self.search.clear();
        self.results.clear();
        self.free.set(None);
    }

    /// Opens the Advanced group the cursor is in (the search found a row of it), so it stays
    /// listed when the cursor moves out of it.
    fn reveal(&mut self) {
        if in_advanced(self.cursor) {
            self.advanced[section_of(self.cursor)] = true;
        }
    }

    /// Whether `ITEMS[i]` is listed in its section: it `shows`, and if it's in its section's
    /// Advanced group, that's open or has the cursor.
    pub fn lists(&self, i: usize) -> bool {
        self.shows(ITEMS[i].1)
            && (!in_advanced(i)
                || self.advanced[section_of(i)]
                || (in_advanced(self.cursor) && section_of(self.cursor) == section_of(i)))
    }

    /// The bar's value under the pointer at `x`.
    pub fn level_at(&self, x: f32) -> f32 {
        let (left, w) = self.track.get();
        ((x - left) / w.max(1.0)).clamp(0.0, 1.0)
    }

    /// Whether `item` is in the list (krokodil_koban mode is only for them, and a phone's screen
    /// has no use for black bars).
    pub fn shows(&self, item: Item) -> bool {
        let letterbox = matches!(
            item,
            Item::Letterbox | Item::LetterboxSize | Item::LetterboxX | Item::LetterboxY
        );
        (item != Item::KrokodilKoban || self.krokodil)
            && (item != Item::StaffMode || self.staff)
            && !(letterbox && cfg!(target_os = "android"))
    }

    /// Section of the selected item.
    pub fn section(&self) -> usize {
        SECTIONS
            .iter()
            .position(|(name, _)| *name == ITEMS[self.cursor].0)
            .unwrap_or(0)
    }

    /// What's listed for `section`, for a screen with its own row sizes.
    pub fn listed(&self, section: usize) -> Vec<Listed> {
        self.lines(section)
            .0
            .into_iter()
            .map(|line| match line {
                Line::Group(name, _) => Listed::Heading(name),
                Line::Row(i, _) => Listed::Row(i),
            })
            .collect()
    }

    /// Where the bars of the rows are, for `level_at`.
    pub fn set_track(&self, left: f32, w: f32) {
        self.track.set((left, w));
    }

    pub fn track_rect(&self) -> (f32, f32) {
        self.track.get()
    }

    /// What's listed, in order: the section's rows under their groups' headings, or the
    /// search's results.
    fn lines(&self, section: usize) -> (Vec<Line>, f32) {
        let mut y = 0.0;
        if !self.search.is_empty() {
            let lines = self
                .results
                .iter()
                .enumerate()
                .map(|(k, &i)| Line::Row(i, k as f32 * ROW))
                .collect::<Vec<_>>();
            return (lines, self.results.len() as f32 * ROW);
        }
        let mut lines = Vec::new();
        for (i, (sec, item)) in ITEMS.iter().enumerate() {
            if *sec != SECTIONS[section].0 || !self.lists(i) {
                continue;
            }
            if let Some(heading) = group_heading(*item) {
                lines.push(Line::Group(heading, y));
                y += GROUP_H;
            }
            lines.push(Line::Row(i, y));
            y += ROW;
        }
        (lines, y)
    }

    /// A sidebar of sections and the selected section's settings, or what the search found.
    /// `value` gives the current display value of each item, `control` how it's shown.
    pub fn draw(
        &self,
        c: &mut Canvas,
        value: &dyn Fn(Item) -> String,
        control: &dyn Fn(Item) -> Control,
        footer: &str,
    ) {
        let w = c.width;
        let total = (w - 48.0).min(780.0);
        let x0 = (w - total) / 2.0;
        let side_w = 170.0;
        let (cx, col) = (x0 + side_w + 16.0, total - side_w - 16.0);
        let section = self.section();
        let searching = !self.search.is_empty();

        // Sidebar: one panel, each section a note on it (don and kat in turn, like a lane): the
        // open one bigger and lit, the others dimmed, the selector sliding between them. While
        // searching, how much was found in each section.
        const PITCH: f32 = 40.0;
        crate::style::panel(
            c,
            x0 - 6.0,
            TOP - 8.0,
            side_w + 12.0,
            SECTIONS.len() as f32 * PITCH + 4.0,
        );
        let colours = crate::game::note_colours();
        for (i, (id, _)) in SECTIONS.iter().enumerate() {
            let name = section_name(i);
            let found = self.results.iter().filter(|&&r| ITEMS[r].0 == *id).count();
            let about = if searching {
                tr!("found: {found}", "{found}件", "найдено: {found}"; [] [found])
            } else {
                section_summary(i).to_string()
            };
            let y = TOP + i as f32 * PITCH;
            let on = i == section && !searching;
            let hover = !on && c.hovered(x0, y, side_w, 34.0);
            let dim = searching && found == 0;
            if hover {
                c.round_rect(
                    [x0, y],
                    [side_w, 34.0],
                    7.0,
                    rgba(0x262634, 0.6),
                    rgba(0, 0.0),
                    0.0,
                );
            }
            let (nx, ny) = (x0 + 17.0, y + 17.0);
            let col = if i % 2 == 0 {
                colours.don()
            } else {
                colours.kat()
            };
            let r = if on { 11.0 } else { 8.0 };
            if on {
                crate::style::selector(
                    c,
                    "settings-section",
                    [x0 - 2.0, y - 1.0, side_w + 4.0, 36.0],
                );
            }
            crate::style::note(c, nx, ny, r, col, on, if dim { 0.35 } else { 0.6 });
            c.hit(x0, y, side_w, 34.0, Hit::SettingsSection(i));
            let text = if on || hover {
                0xffffff
            } else if dim {
                0x6f6f86
            } else {
                0xa8a8bc
            };
            c.text(x0 + 36.0, y + 7.0, 9.0, rgba(text, 1.0), name);
            c.text(
                x0 + 36.0,
                y + 21.0,
                6.0,
                rgba(0x8a8aa0, 1.0),
                &Canvas::fit(6.0, side_w - 44.0, &about),
            );
        }

        // The list: it scrolls by itself to keep the cursor in sight, and by the wheel.
        let list_top = TOP + 18.0;
        let (lines, height) = self.lines(section);
        // Room for the rows: the panel (help lines under them, however tall the text comes out)
        // ends above the keys' hint at the bottom.
        let help_room = 10.0 + 2.0 * (Canvas::text_height(7.0) + 4.0) + 14.0;
        let view = ((crate::render::VIRTUAL_HEIGHT - 26.0 - help_room - list_top) / ROW)
            .floor()
            .max(1.0)
            * ROW;
        let max = (height - view).max(0.0);
        self.scroll_max.set(max);
        // One panel for the section: its title, its rows and what the selected one does.
        let list_h = height.min(view);
        let glyph_h = Canvas::text_height(7.0);
        let line_h = glyph_h + 4.0;
        let help_y = list_top + list_h.max(ROW) + 10.0;
        crate::style::panel(
            c,
            cx - 10.0,
            TOP - 14.0,
            col + 20.0,
            help_y + line_h * 2.0 + 14.0 - (TOP - 14.0),
        );

        // The title and the search box beside it: typing anywhere goes into it.
        let box_w = (col * 0.5).min(240.0);
        let box_x = cx + col - box_w;
        let n = self.results.len();
        let title = if searching {
            tr!("Found: {n}", "{n}件", "Найдено: {n}"; [] [n])
        } else {
            section_name(section).to_string()
        };
        crate::style::title(
            c,
            cx,
            TOP - 4.0,
            13.0,
            accent(),
            &Canvas::fit(13.0, col - box_w - 8.0, &title),
        );
        c.round_rect(
            [box_x, TOP - 7.0],
            [box_w, 19.0],
            5.0,
            rgba(0x23232f, 0.9),
            rgba(if searching { accent() } else { 0x3a3a4e }, 1.0),
            1.0,
        );
        let (text, col_text) = if searching {
            (Canvas::fit_end(8.0, box_w - 18.0, &self.search), 0xffffff)
        } else {
            (
                Canvas::fit(
                    8.0,
                    box_w - 18.0,
                    tr!(
                        "type to search...",
                        "入力して検索...",
                        "начни печатать для поиска..."
                    ),
                ),
                0x6f6f86,
            )
        };
        if self.binding.is_none()
            && self.editing.is_none()
            && self.choices.is_none()
            && self.dropdown.is_none()
        {
            c.input(
                crate::text_input::Field::SettingsSearch,
                [box_x + 9.0, TOP - 1.5, box_w - 18.0, 10.0],
                8.0,
                &self.search,
                &text,
                rgba(0xffffff, 1.0),
                false,
                true,
            );
        } else {
            c.text(box_x + 9.0, TOP - 1.5, 8.0, rgba(col_text, 1.0), &text);
        }
        c.hit(box_x, TOP - 7.0, box_w, 19.0, Hit::SettingsSearch);

        let listing = if searching { RESULTS } else { section };
        let fresh = self.shown.get() != Some(listing);
        if fresh {
            self.shown.set(Some(listing));
            self.free.set(None);
            self.scroll.set(0.0);
        }
        let cursor_y = lines.iter().find_map(|l| match l {
            Line::Row(i, y) if *i == self.cursor => Some(*y),
            _ => None,
        });
        let mut scroll = self.scroll.get();
        if let Some(mut glide) = self.free.get() {
            glide.settle(max, c.dt_ms, 45.0);
            scroll = glide.now;
            self.free.set(Some(glide));
        } else if let Some(y) = cursor_y {
            let target = if y - GROUP_H < scroll {
                y - GROUP_H
            } else if y + ROW > scroll + view {
                y + ROW - view
            } else {
                scroll
            };
            if fresh {
                scroll = target.clamp(0.0, max);
            } else {
                approach(&mut scroll, target.clamp(0.0, max), c.dt_ms, 35.0);
            }
        }
        scroll = scroll.clamp(0.0, max);
        self.scroll.set(scroll);

        // The highlight glides within a list and jumps when the list changes.
        let mut hl = self.highlight.get();
        if let Some(y) = cursor_y {
            if fresh || !hl.is_finite() {
                hl = y;
            }
            approach(&mut hl, y, c.dt_ms, 35.0);
            self.highlight.set(hl);
        }
        if max > 0.0 {
            // Where the rows shown are in the whole list.
            let bar_h = view - 4.0;
            let (from, len) = (scroll / height * bar_h, (view / height * bar_h).max(12.0));
            c.round_rect(
                [cx + col + 4.0, list_top],
                [3.0, bar_h],
                1.5,
                rgba(0x2a2a38, 1.0),
                rgba(0, 0.0),
                0.0,
            );
            c.round_rect(
                [cx + col + 4.0, list_top + from],
                [3.0, len],
                1.5,
                rgba(accent(), 0.9),
                rgba(0, 0.0),
                0.0,
            );
        }
        if searching && lines.is_empty() {
            c.text(
                cx + 12.0,
                list_top + 10.0,
                8.0,
                rgba(0x8a8aa0, 1.0),
                tr!(
                    "Nothing found.",
                    "見つかりませんでした。",
                    "Ничего не найдено."
                ),
            );
        }
        let track_w = (col * 0.2).clamp(50.0, 110.0);
        self.track.set((
            cx + col - 12.0 - Canvas::text_width(8.0, "100%") - 12.0 - track_w,
            track_w,
        ));
        let in_list = c.hovered(cx, list_top - 2.0, col, list_h + 2.0);
        let mut hovered = None;
        let (start, hits) = (c.shapes.len(), c.hits.len());
        for line in &lines {
            let y = list_top - scroll
                + match line {
                    Line::Group(_, y) | Line::Row(_, y) => *y,
                };
            if y + ROW < list_top - 2.0 || y > list_top + view {
                continue;
            }
            match line {
                Line::Group(heading, _) => {
                    c.text(
                        cx + 2.0,
                        y + 6.0,
                        7.0,
                        rgba(crate::style::selector_colour(), 0.85),
                        heading,
                    );
                }
                Line::Row(i, _) => {
                    let row_hover = in_list && c.hovered(cx, y, col, ROW - 4.0);
                    if row_hover {
                        hovered = Some(ITEMS[*i].1);
                    }
                    self.draw_row(c, *i, [cx, y, col], row_hover, value, control);
                }
            }
        }
        if cursor_y.is_some() {
            crate::style::brackets(
                c,
                [cx - 3.0, list_top + hl - scroll - 3.0, col + 6.0, ROW + 2.0],
                1.0,
            );
        }
        c.clip_since(start, cx - 2.0, list_top - 2.0, col + 4.0, view + 2.0);
        for h in &mut c.hits[hits..] {
            let [_, y, _, hh] = &mut h.rect;
            let (y0, y1) = (y.max(list_top - 2.0), (*y + *hh).min(list_top + view));
            (*y, *hh) = (y0, (y1 - y0).max(0.0));
        }

        // What the setting under the pointer does, or else the selected one: two lines, spaced
        // for however tall the text comes out (taller on a text grid), under a divider.
        c.rect(cx, help_y - 3.0, col, 1.0, rgba(0x2a2a38, 1.0));
        let help = hovered
            .or(cursor_y.map(|_| self.item()))
            .map_or("", Item::help);
        let (line1, line2) = split_help(help, 7.0, col - 20.0);
        // `text` centres taller glyphs on the line; this puts their top 6 below the box's.
        let first = help_y + 6.0 + (glyph_h - 7.0) / 2.0;
        c.text(cx + 10.0, first, 7.0, rgba(0x9a9ab0, 1.0), &line1);
        c.text(cx + 10.0, first + line_h, 7.0, rgba(0x9a9ab0, 1.0), &line2);
        c.text_centered(
            w / 2.0,
            462.0,
            8.0,
            rgba(0x55556a, 1.0),
            &Canvas::fit_hints(8.0, w - 48.0, footer),
        );
    }

    /// Row `i` of `ITEMS` at `[x, y, width]`: its name, and its value in the way that suits it.
    fn draw_row(
        &self,
        c: &mut Canvas,
        i: usize,
        [cx, y, col]: [f32; 3],
        hover: bool,
        value: &dyn Fn(Item) -> String,
        control: &dyn Fn(Item) -> Control,
    ) {
        let item = ITEMS[i].1;
        let selected = i == self.cursor;
        // Rows are lines on the panel: the selected one lit in the selector's colour, a divider under each.
        if selected {
            c.round_rect(
                [cx, y],
                [col, ROW - 4.0],
                6.0,
                rgba(
                    crate::style::selector_colour(),
                    0.10 + 0.05 * crate::style::pulse(),
                ),
                rgba(0, 0.0),
                0.0,
            );
        } else if hover {
            c.round_rect(
                [cx, y],
                [col, ROW - 4.0],
                6.0,
                rgba(0x262634, 0.6),
                rgba(0, 0.0),
                0.0,
            );
        }
        c.rect(
            cx + 8.0,
            y + ROW - 3.0,
            col - 16.0,
            1.0,
            rgba(0x23232f, 1.0),
        );
        c.hit(cx, y - 2.0, col, ROW, Hit::SettingRow(i));
        // Found by a search, the row says which section it's in.
        let mut x = cx + 12.0;
        if !self.search.is_empty() {
            let s = SECTIONS
                .iter()
                .position(|(name, _)| *name == ITEMS[i].0)
                .unwrap_or(0);
            x += c.text(
                x,
                y + 10.5,
                6.0,
                rgba(0x8a8aa0, 1.0),
                &format!("{}  ", section_name(s)),
            );
        }
        let control = control(item);
        let right = cx + col - 12.0;
        let label_right = match control {
            Control::Level(_) => self.track.get().0 - 8.0,
            Control::Switch(_) => right - crate::style::SWITCH[0] - 8.0,
            _ if item == Item::PresentMode => {
                let value_width = Canvas::text_width(8.0, &value(item))
                    + Canvas::text_width(8.0, "<    >")
                    + 12.0;
                right - value_width.min((right - x) / 2.0)
            }
            _ => right - 12.0,
        };
        let label = Canvas::fit(8.0, label_right - x, item.label());
        let label_width = c.text(
            x,
            y + 9.5,
            8.0,
            rgba(if selected { 0xffffff } else { 0xc8c8d8 }, 1.0),
            &label,
        );
        let room = right - x - 12.0 - label_width;
        if let Some(edit) = self.editing.as_ref().filter(|e| selected && e.item == item) {
            // A text box in place of the value; the old value shows selected until typed over.
            let text = Canvas::fit_end(8.0, room - 24.0, &edit.text);
            let tw = Canvas::text_width(8.0, &text);
            let bw = (tw + 24.0).max(90.0).min(room);
            c.round_rect(
                [right + 6.0 - bw, y + 4.0],
                [bw, ROW - 12.0],
                4.0,
                rgba(0x15151d, 1.0),
                rgba(0xFFD34D, 1.0),
                1.0,
            );
            c.input(
                crate::text_input::Field::Setting(edit.item),
                [right - 6.0 - tw, y + 9.5, bw - 18.0, 10.0],
                8.0,
                &edit.text,
                "",
                rgba(0xFFD34D, 1.0),
                false,
                true,
            );
            return;
        }
        if selected && self.binding.is_some() {
            c.text_right(
                right,
                y + 9.5,
                8.0,
                rgba(0xFFD34D, 1.0),
                tr!(
                    "press a key...",
                    "キーを押してください...",
                    "нажмите клавишу..."
                ),
            );
            return;
        }
        let shown = value(item);
        match (item.kind(), control) {
            (_, Control::Switch(on)) => {
                let [sw, sh] = crate::style::SWITCH;
                let (sx, sy) = (right - sw, y + (ROW - 4.0 - sh) / 2.0);
                crate::style::switch(c, [sx, sy], on);
                // The rare switch with more to say than on or off.
                if shown.chars().count() > 4 {
                    c.text_right(
                        sx - 8.0,
                        y + 9.5,
                        8.0,
                        rgba(0xc8c8d8, 1.0),
                        &Canvas::fit(8.0, room - sw - 8.0, &shown),
                    );
                }
            }
            (_, Control::Level(level)) => {
                let (tx, tw) = self.track.get();
                let ty = y + (ROW - 4.0) / 2.0 - 2.0;
                c.round_rect(
                    [tx, ty],
                    [tw, 4.0],
                    2.0,
                    rgba(0x3a3a4e, 1.0),
                    rgba(0, 0.0),
                    0.0,
                );
                c.round_rect(
                    [tx, ty],
                    [(tw * level).max(4.0), 4.0],
                    2.0,
                    rgba(accent(), 1.0),
                    rgba(0, 0.0),
                    0.0,
                );
                c.round_rect(
                    [tx + tw * level - 4.0, ty - 3.0],
                    [8.0, 10.0],
                    3.0,
                    rgba(0xffffff, 1.0),
                    rgba(0, 0.0),
                    0.0,
                );
                c.hit(tx - 5.0, y, tw + 10.0, ROW - 4.0, Hit::SettingLevel(i));
                c.text_right(
                    right,
                    y + 9.5,
                    8.0,
                    rgba(0xffffff, 1.0),
                    &Canvas::fit(8.0, right - tx - tw - 8.0, &shown),
                );
            }
            (Kind::Key, _) => {
                let clash = self
                    .clashes
                    .iter()
                    .find(|(who, _)| *who == item)
                    .map(|&(_, clash)| clash);
                let (fill, edge, ink) = if clash.is_some() {
                    (0x3a1f26, CLASH, 0xffd0d0)
                } else {
                    (0x2a2a3a, 0x5a5a74, 0xffffff)
                };
                let text = Canvas::fit(8.0, room - 12.0, &shown);
                let bw = Canvas::text_width(8.0, &text) + 12.0;
                c.round_rect(
                    [right + 6.0 - bw, y + 5.0],
                    [bw, ROW - 14.0],
                    3.0,
                    rgba(fill, 1.0),
                    rgba(edge, 1.0),
                    1.0,
                );
                c.text_right(right, y + 9.5, 8.0, rgba(ink, 1.0), &text);
                // What else the key does, in the room the label leaves.
                if let Some(clash) = clash {
                    let why = clash_text(clash);
                    let left = room - bw - 16.0;
                    if left > 40.0 {
                        c.text_right(
                            right - bw - 2.0,
                            y + 10.5,
                            6.5,
                            rgba(CLASH, 1.0),
                            &Canvas::fit(6.5, left, &why),
                        );
                    }
                }
            }
            (Kind::Action, _) => {
                let text = Canvas::fit(8.0, room, &shown);
                c.text_right(
                    right,
                    y + 9.5,
                    8.0,
                    rgba(
                        if hover || selected {
                            0xffffff
                        } else {
                            0x9a9ab0
                        },
                        1.0,
                    ),
                    &text,
                );
            }
            (_, control) => {
                let stepped = selected || hover;
                let swatch = if matches!(control, Control::Swatch(_)) {
                    14.0
                } else {
                    0.0
                };
                let arrows = Canvas::text_width(8.0, "<    >");
                let text = Canvas::fit(8.0, room - arrows - swatch, &shown);
                let v = if stepped {
                    format!("<  {text}  >")
                } else {
                    text.clone()
                };
                c.text_right(right, y + 9.5, 8.0, rgba(0xffffff, 1.0), &v);
                let tw = Canvas::text_width(8.0, &v);
                if let Control::Swatch(colour) = control {
                    c.round_rect(
                        [right - tw - 15.0, y + 8.0],
                        [10.0, 10.0],
                        2.0,
                        rgba(colour, 1.0),
                        rgba(0xffffff, 0.6),
                        1.0,
                    );
                }
                if stepped {
                    // The "<" and ">" around the value step it.
                    c.hit(
                        right - tw - 6.0,
                        y,
                        20.0,
                        ROW - 4.0,
                        Hit::SettingStep(i, -1),
                    );
                    c.hit(right - 14.0, y, 24.0, ROW - 4.0, Hit::SettingStep(i, 1));
                }
            }
        }
    }
}

/// Wraps help text onto two lines at most `max_w` wide.
fn split_help(text: &str, size: f32, max_w: f32) -> (String, String) {
    if Canvas::text_width(size, text) <= max_w {
        return (text.to_string(), String::new());
    }
    // After the last space (or Japanese comma or full stop) that keeps the line within the
    // width, else where it's full.
    let full = Canvas::fitting_prefix(size, max_w, text);
    let next = full + text[full..].chars().next().map_or(0, char::len_utf8);
    let cut = text[..next]
        .char_indices()
        .filter_map(|(i, ch)| match ch {
            ' ' => Some(i),
            '、' | '。' => Some(i + ch.len_utf8()).filter(|&end| end <= full),
            _ => None,
        })
        .next_back()
        .filter(|&i| i > 0)
        .unwrap_or(full);
    (
        text[..cut].to_string(),
        Canvas::fit(size, max_w, text[cut..].trim_start()),
    )
}

/// Where the top bar's logo is: left, top and size.
pub const BRAND_LOGO: [f32; 3] = [22.0, 18.0, 26.0];

/// The logo and the name, top left; returns where they end.
pub fn brand(c: &mut Canvas) -> f32 {
    brand_with(c, crate::logo::draw)
}

/// `brand`, with the logo drawn by `logo` (at `BRAND_LOGO`): the main menu's can be broken.
pub fn brand_with(c: &mut Canvas, logo: impl FnOnce(&mut Canvas, f32, f32, f32)) -> f32 {
    let [x, y, size] = BRAND_LOGO;
    logo(c, x, y, size);
    // The name like the wordmark: letters alternating white and red, "-rs" red.
    let mut tx = 54.0;
    for (i, ch) in "taiko.rs".chars().enumerate() {
        let s = ch.to_string();
        let col = match ch {
            '.' => 0x6f6f86,
            'r' | 's' => 0xEB452C,
            _ if i % 2 == 0 => 0xffffff,
            _ => 0xEB452C,
        };
        tx += c.text(tx, 24.0, 16.0, rgba(col, 1.0), &s);
    }
    tx
}

/// The way back, as a button: what Esc does here.
pub fn back_button(c: &mut Canvas, y: f32, label: &str, hit: Hit) -> f32 {
    if crate::mobile::active() {
        c.button(0.0, 0.0, 96.0, 46.0, label, 12.0, hit, false);
        return 72.0;
    }
    let w = Canvas::text_width(8.0, label) + 20.0;
    c.button(24.0, y, w, 20.0, label, 8.0, hit, false);
    w
}

/// Top of a screen: the way back, what the screen is, and `right_text` to the side. Hands back
/// where `right_text` went, as `[x, y, w, h]`.
fn header(c: &mut Canvas, active: usize, right_text: &str) -> [f32; 4] {
    let w = back_button(
        c,
        21.0,
        tr!("< BACK", "< 戻る", "< НАЗАД"),
        Hit::Key(winit::keyboard::KeyCode::Escape),
    );
    let title = [
        tr!("SONGS", "曲", "ПЕСНИ"),
        tr!("SETTINGS", "設定", "НАСТРОЙКИ"),
        tr!("MULTIPLAYER", "マルチ", "МУЛЬТИПЛЕЕР"),
        tr!("DOWNLOAD", "ダウンロード", "ЗАГРУЗКА"),
    ][active.min(3)];
    let x = 24.0 + w + 12.0;
    let phone = crate::mobile::active();
    let (title_y, title_size) = if phone { (14.0, 18.0) } else { (24.0, 13.0) };
    let used = crate::style::title(c, x, title_y, title_size, accent(), title);
    let right = c.width - crate::mobile::pick(24.0, 0.0);
    let room = right - (x + used + 16.0);
    let tw = Canvas::text_width(8.0, right_text);
    if tw <= room {
        let y = crate::mobile::pick(28.0, 16.0);
        c.text_right(right, y, 8.0, rgba(0x9a9ab0, 1.0), right_text);
        [right - tw, y, tw, 8.0]
    } else {
        let shown = Canvas::fit(6.0, c.width - 110.0 - x, right_text);
        let w = c.text(x, 45.0, 6.0, rgba(0x9a9ab0, 1.0), &shown);
        [x, 45.0, w, 6.0]
    }
}

/// Top bar shared by the song list, settings and multiplayer: logo plus the three tabs. Hands
/// back where `right_text` went, as `[x, y, w, h]`.
pub fn tab_bar(c: &mut Canvas, active: usize, right_text: &str) -> [f32; 4] {
    if !crate::render::legacy_menu() {
        return header(c, active, right_text);
    }
    thread_local! {
        /// Where the active tab's highlight is (x, width), so it slides between tabs.
        static PILL: Cell<(f32, f32)> = const { Cell::new((f32::NAN, 0.0)) };
    }
    let x0 = brand(c) + 24.0;
    let names = [
        tr!("SONGS", "曲", "ПЕСНИ"),
        tr!("SETTINGS", "設定", "НАСТРОЙКИ"),
        tr!("MULTIPLAYER", "マルチ", "МУЛЬТИПЛЕЕР"),
        tr!("DOWNLOAD", "ダウンロード", "ЗАГРУЗКА"),
    ];
    let mut x = x0;
    let mut target = (x0, 0.0);
    for (i, name) in names.iter().enumerate() {
        let tw = Canvas::text_width(9.0, name);
        let on = i == active;
        let hover = !on && c.hovered(x, 20.0, tw + 20.0, 22.0);
        let fill = if hover { 0x34344a } else { 0x23232f };
        c.round_rect(
            [x, 20.0],
            [tw + 20.0, 22.0],
            6.0,
            rgba(fill, 1.0),
            rgba(0x3a3a4e, 1.0),
            1.0,
        );
        c.hit(x, 20.0, tw + 20.0, 22.0, Hit::Tab(i));
        if on {
            target = (x, tw + 20.0);
        }
        x += tw + 28.0;
    }
    let (mut px, mut pw) = PILL.with(|p| p.get());
    if !px.is_finite() {
        (px, pw) = target;
    }
    approach(&mut px, target.0, c.dt_ms, 40.0);
    approach(&mut pw, target.1, c.dt_ms, 40.0);
    PILL.with(|p| p.set((px, pw)));
    c.round_rect(
        [px, 20.0],
        [pw, 22.0],
        6.0,
        rgba(accent(), 1.0),
        rgba(accent(), 1.0),
        1.0,
    );
    let mut x = x0;
    for (i, name) in names.iter().enumerate() {
        let tw = Canvas::text_width(9.0, name);
        c.text(
            x + 10.0,
            27.0,
            9.0,
            rgba(if i == active { 0xffffff } else { 0x9a9ab0 }, 1.0),
            name,
        );
        x += tw + 28.0;
    }
    c.text(x + 4.0, 27.0, 8.0, rgba(0x55556a, 1.0), "Tab");
    // Beside the tabs when there's room, else in small print under them (narrow screens),
    // clear of the friends chip in the top-right corner.
    let right = c.width - 24.0;
    let room = right - (x + 4.0 + Canvas::text_width(8.0, "Tab") + 16.0);
    let tw = Canvas::text_width(8.0, right_text);
    if tw <= room {
        c.text_right(right, 28.0, 8.0, rgba(0x9a9ab0, 1.0), right_text);
        [right - tw, 28.0, tw, 8.0]
    } else {
        let shown = Canvas::fit(6.0, c.width - 110.0 - x0, right_text);
        let w = c.text(x0 + 2.0, 45.0, 6.0, rgba(0x9a9ab0, 1.0), &shown);
        [x0 + 2.0, 45.0, w, 6.0]
    }
}
