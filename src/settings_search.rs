//! Finding a setting by what it's called, in any of the game's languages whichever one is on, by
//! what people call it instead, by what it says it does, or by the key it's on.

use std::sync::OnceLock;

use crate::lang::{self, Lang};
use crate::settings::{ITEMS, Item, Kind, SECTIONS, section_name};

/// What a setting can be found by, lower case, in all the languages at once.
struct Entry {
    label: String,
    words: String,
    section: String,
    help: String,
}

/// Other words for a setting, for the ones its name doesn't use.
fn words(item: Item) -> &'static str {
    match item {
        Item::ScrollSpeed => "sv speed lane fast slow скорость нот быстро медленно",
        Item::Rate => "dt ht nightcore double half time ускорение замедление",
        Item::RateKeepPitch => "nightcore daycore тон высота",
        Item::Offset | Item::OffsetScale | Item::VisualOffset | Item::Calibrate => {
            "latency delay sync timing universal osu late early задержка рассинхрон тайминг опаздывает раньше позже"
        }
        Item::ResetMapOffsets | Item::LiveOffset | Item::LiveOffsetUr => {
            "latency timing задержка тайминг"
        }
        Item::VsyncCompensation | Item::VsyncTune | Item::VsyncCalibrate => {
            "latency lag input delay задержка лаг"
        }
        Item::AudioBuffer => "latency lag crackle stutter wasapi задержка лаг треск заикание",
        Item::AltF4LeavesMap => "quit exit close stable leave escape выход закрыть выйти",
        Item::DrumMenus => "navigate controller keys tab song select menu барабан меню навигация",
        Item::UnfocusedVolume => "quiet alt tab focus background window lower тихо фон окно",
        Item::MasterVolume | Item::MusicVolume | Item::FxVolume => {
            "sound loud quiet mute audio звук громко тихо мьют ミュート 静音"
        }
        Item::MessageSound => "ping chat звук пинг",
        Item::LobbyAlerts => {
            "multiplayer ready notification sound flash taskbar мультиплеер готов уведомление звук"
        }
        Item::BackgroundDim | Item::BackgroundDimBlack => {
            "background dark brightness фон темнее яркость"
        }
        Item::KiaiEffects | Item::HitFlash | Item::HideGreat => "effects flash эффекты вспышки",
        Item::HitFlyStyle => {
            "hit animation fly arc right linear corner bounce drop gravity pop burst notes effects анимация попадание вылет дуга вправо прямо угол отскок падение вспышка"
        }
        Item::PreviewDrum => "drum preview song select барабан превью выбор песни",
        Item::FailRestart => {
            "auto restart retry sudden death perfect fail sd pf авто рестарт перезапуск провал"
        }
        Item::MenuGlitch => "animation spin transition effects анимация эффекты переход",
        Item::BlackLane => "dark playfield background contrast тёмный фон поле контраст",
        Item::CalmMaps => {
            "tko reduce calm flash glitch shake epilepsy photosensitive motion effects ослабить эффекты вспышки эпилепсия"
        }
        Item::TrueNotes => {
            "tko lie fake colour color size honest truth gimmick настоящие цвет размер обман гиммик"
        }
        Item::Animations => "effects motion эффекты движение",
        Item::SeasonalTheme => {
            "seasonal new year winter christmas snow garland hat holiday новый год зима снег гирлянда шапка оформление"
        }
        Item::PresentMode | Item::MenuVsync => {
            "vsync mailbox immediate fifo tearing фреймрейт разрывы"
        }
        Item::FpsCap => "fps framerate limit lag фпс кадры лимит",
        Item::ShowFps => "fps framerate counter фпс кадры счетчик",
        Item::ClearLamps => {
            "clear lamp fail pass full combo fc progress random unplayed лампа провал пройдено фулл комбо прогресс несыгранные"
        }
        Item::SelectInfo => {
            "songs maps count device gpu status info песни карты число видеокарта инфо"
        }
        Item::OriginalNames => {
            "unicode romanised romaji original language title artist names metadata cyrillic japanese оригинал язык названия исполнитель латиница кириллица японский"
        }
        Item::HalfResolution => "performance weak gpu lag производительность слабый лаги",
        Item::Renderer => {
            "renderer graphics api vulkan directx dx12 opengl metal crash gpu рендер графика вулкан директ вылет краш видеокарта"
        }
        Item::Fullscreen | Item::WindowSize => "resolution borderless windowed разрешение окно",
        Item::Letterbox | Item::LetterboxSize | Item::LetterboxX | Item::LetterboxY => {
            "resolution custom black bars driver window разрешение кастомное черные полосы окно драйвер"
        }
        Item::PlayfieldArea
        | Item::PlayfieldPreset
        | Item::PlayfieldReset
        | Item::ShowPlayfieldSize
        | Item::WheelResize => "size position resolution tablet размер позиция разрешение",
        Item::Skin | Item::SkinParts | Item::SkinFolder => "theme notes look тема внешний вид ноты",
        Item::MapSkins => "beatmap map skin gimmick disable карта скин отключить",
        Item::Accent | Item::AccentHue => "theme color hue тема цвет оттенок",
        Item::NoteColours | Item::DonColour | Item::KatColour => {
            "color palette red blue цвет палитра красный синий"
        }
        Item::Language => "english japanese russian locale английский японский русский",
        Item::TjaFolder => "tja taiko jiro opentaiko charts folder чарты папка",
        Item::SongsFolder | Item::ShowConverts | Item::JourneySaveTo | Item::JourneySaveOnLike => {
            "library beatmaps maps osu stable библиотека карты песни"
        }
        Item::SongHeadings => {
            "song select list groups sort tabs flat difficulty список группы сортировка вкладки сложность"
        }
        Item::DataFolder => "save scores replays path сохранения рекорды реплеи путь",
        Item::MoveCustomMaps | Item::MoveCustomBack => {
            "custom maps move migrate osu songs folder кастомные карты перенести папка"
        }
        Item::CustomFolder => {
            "custom maps tko editor website folder кастомные карты редактор сайт папка"
        }
        Item::Screenshots => "picture clipboard screen картинка буфер экран",
        Item::CardFade => {
            "saturation gradient grey gray colour color card насыщенность градиент серый цвет карточка"
        }
        Item::ChatFilter => "swear profanity мат цензура",
        Item::NotifyMessages
        | Item::NotifyMentions
        | Item::NotifyRequests
        | Item::NotifyOnline
        | Item::NotifyPlaying => "notification ping friends оповещения пинг друзья",
        Item::DiscordPresence => "rich presence статус",
        Item::Advanced(_) => "more expert technical hidden extra ещё эксперт технические скрытые",
        Item::IdleScreen => "afk away screensaver idle timeout отошел заставка простой",
        Item::CrashReports => "crash report bug telemetry вылет краш отчет баг",
        Item::Update | Item::UpdateChannel | Item::CheckUpdates | Item::Changelog => {
            "version release dev latest версия релиз новое"
        }
        Item::Splash => "intro startup tutorial заставка запуск обучение",
        Item::Guide => {
            "intro startup tutorial help hotkeys shortcuts keys заставка запуск обучение помощь горячие клавиши"
        }
        Item::EpilepsyWarning => {
            "epilepsy photosensitive seizure flashing lights startup warning эпилепсия вспышки мигание предупреждение запуск"
        }
        Item::LegacyMenu => {
            "old classic 1.0 song select list rows старый классика выбор песни список строки"
        }
        Item::MenuNotesDim => "lane notes faint dark menu дорожка ноты бледнее меню",
        Item::MenuNotes => "background multiverse route фон мультиверс маршрут",
        Item::Interface | Item::InterfaceHides | Item::InterfaceKey => "hud ui hide скрыть худ",
        Item::InterfaceEditor => {
            "hud ui layout skin editor move ur unstable rate counter 300 100 miss редактор счётчик"
        }
        Item::AutoplayStyle | Item::AutoplayBinding | Item::AutoplayLeftHanded => {
            "auto bot кдд авто бот"
        }
        Item::UiFont => {
            "font typeface system custom pixel шрифт системный свой пиксельный フォント"
        }
        Item::TouchLayout => "phone android tablet телефон андроид планшет",
        Item::Key(_) | Item::PresetKey(_) | Item::Hotkey(_) => {
            "keybind binding shortcut hotkey бинд клавиша кнопка"
        }
        _ => "",
    }
}

fn lower(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ё' { 'е' } else { c })
        .collect()
}

fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        ITEMS
            .iter()
            .map(|&(section, item)| {
                let s = SECTIONS
                    .iter()
                    .position(|(name, _)| *name == section)
                    .unwrap_or(0);
                let all =
                    |text: &dyn Fn() -> String| Lang::ALL.map(|l| lang::with(l, text)).join("\n");
                Entry {
                    label: lower(&all(&|| item.label().to_string())),
                    words: lower(words(item)),
                    section: lower(&all(&|| section_name(s).to_string())),
                    help: lower(&all(&|| item.help().to_string())),
                }
            })
            .collect()
    })
}

/// How well `word` is found in `text`: from its start 0, from a word's start 1, inside a word 2.
fn found(text: &str, word: &str) -> Option<u32> {
    let mut best = None;
    for (at, _) in text.match_indices(word) {
        let tier = match text[..at].chars().next_back() {
            None | Some('\n') => 0,
            Some(c) if !c.is_alphanumeric() => 1,
            _ => 2,
        };
        best = Some(best.map_or(tier, |b: u32| b.min(tier)));
    }
    best
}

/// How far down the list a setting goes for `word`; None if it doesn't have it.
fn rank(entry: &Entry, key: &str, word: &str) -> Option<u32> {
    found(&entry.label, word)
        .or_else(|| {
            (!key.is_empty() && (key == word || key.split('+').any(|part| part == word)))
                .then_some(2)
        })
        .or_else(|| found(&entry.words, word).map(|tier| 3 + tier.min(1)))
        .or_else(|| found(&entry.section, word).map(|_| 5))
        .or_else(|| found(&entry.help, word).map(|_| 6))
}

/// The same keys pressed on the other keyboard layout (`pderr` for `звук`).
fn other_layout(text: &str) -> String {
    const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";
    const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбюе";
    text.chars()
        .map(|c| {
            let swap = |from: &str, to: &str| {
                from.chars()
                    .position(|f| f == c)
                    .and_then(|i| to.chars().nth(i))
            };
            swap(EN, RU).or_else(|| swap(RU, EN)).unwrap_or(c)
        })
        .collect()
}

/// The rows of `ITEMS` matching `query`, best first. `key` gives a key setting's key as shown and
/// `shown` whether a row is in the list at all.
pub fn find(query: &str, key: &dyn Fn(Item) -> String, shown: &dyn Fn(Item) -> bool) -> Vec<usize> {
    let run = |query: &str| {
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut hits: Vec<(u32, usize)> = entries()
            .iter()
            .enumerate()
            .filter(|(i, _)| shown(ITEMS[*i].1))
            .filter_map(|(i, entry)| {
                let item = ITEMS[i].1;
                let key = if item.kind() == Kind::Key {
                    lower(&key(item))
                } else {
                    String::new()
                };
                let total = words
                    .iter()
                    .try_fold(0, |sum, word| rank(entry, &key, word).map(|r| sum + r))?;
                Some((total, i))
            })
            .collect();
        // A tie goes to the setting itself over a hotkey for it.
        hits.sort_by_key(|&(rank, i)| (rank, ITEMS[i].1.kind() == Kind::Key));
        hits.into_iter().map(|(_, i)| i).collect::<Vec<usize>>()
    };
    let query = lower(query);
    let hits = run(&query);
    if hits.is_empty() {
        run(&other_layout(&query))
    } else {
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(query: &str) -> Option<Item> {
        find(
            query,
            &|item| {
                if item == Item::Hotkey(8) {
                    "F2".into()
                } else {
                    "Ctrl+Q".into()
                }
            },
            &|_| true,
        )
        .first()
        .map(|&i| ITEMS[i].1)
    }

    #[test]
    fn settings_search_finds_a_complete_key_chord() {
        let matches = find(
            "ctrl+q",
            &|item| {
                if item == Item::Hotkey(0) {
                    "Ctrl+Q".into()
                } else {
                    String::new()
                }
            },
            &|_| true,
        );
        assert_eq!(
            matches.iter().map(|&i| ITEMS[i].1).collect::<Vec<_>>(),
            [Item::Hotkey(0)]
        );
    }

    #[test]
    fn a_setting_is_found_by_its_name_in_any_language_whichever_is_on() {
        for query in ["music volume", "громкость музыки", "音楽の音量", "MUSIC"]
        {
            assert_eq!(first(query), Some(Item::MusicVolume), "{query}");
        }
    }

    #[test]
    fn the_start_of_a_name_beats_the_inside_of_one_and_those_beat_the_help() {
        assert_eq!(first("fps"), Some(Item::FpsCap));
        assert_eq!(first("songs"), Some(Item::SongsFolder));
    }

    #[test]
    fn other_words_for_a_setting_find_it_and_every_word_has_to_match() {
        assert_eq!(first("мат"), Some(Item::ChatFilter));
        assert_eq!(first("volume nonsense"), None);
        assert_eq!(first("ёлка"), None);
    }

    #[test]
    fn audio_settings_are_found_by_mute_in_japanese_and_chinese() {
        for query in ["ミュート", "静音"] {
            let matches = find(query, &|_| String::new(), &|_| true);
            for item in [Item::MasterVolume, Item::MusicVolume, Item::FxVolume] {
                assert!(
                    matches.iter().any(|&i| ITEMS[i].1 == item),
                    "{query}: {item:?}"
                );
            }
        }
    }

    #[test]
    fn a_key_finds_what_it_is_bound_to() {
        assert_eq!(first("f2"), Some(Item::Hotkey(8)));
    }

    #[test]
    fn the_wrong_keyboard_layout_still_finds_it() {
        assert_eq!(other_layout("pderr"), "звукк");
        assert!(
            first("uhjvrjcnm").is_some(),
            "громкость typed on the English layout"
        );
    }

    #[test]
    fn every_setting_is_found_by_its_name_in_every_language_and_by_its_other_words() {
        let all = |query: &str| find(query, &|_| String::new(), &|_| true);
        for (i, &(_, item)) in ITEMS.iter().enumerate() {
            for l in Lang::ALL {
                let name = lang::with(l, || item.label().to_string());
                assert!(all(&name).contains(&i), "{item:?} by its name {name:?}");
            }
            for word in words(item).split_whitespace() {
                assert!(all(word).contains(&i), "{item:?} by {word:?}");
            }
        }
    }

    #[test]
    fn a_row_not_in_the_list_is_not_found() {
        let hits = find("krokodil", &|_| String::new(), &|item| {
            item != Item::KrokodilKoban
        });
        assert!(hits.is_empty());
    }
}
