//! What the game reads and writes: `.osu` charts, `config.txt`, replays and mod lists. A change
//! here can make old files unreadable or read differently, so each is kept golden.

use super::maps;
use super::snapshot::{assert_snapshot, num};
use crate::beatmap::{self, Beatmap};
use crate::config::Config;
use crate::mods::{self, Mod, Mods};
use crate::scores::{self, Replay};
use std::fmt::Write as _;

/// Everything judging and drawing take from a parsed chart, one line per object.
pub fn describe(map: &Beatmap) -> String {
    let m = &map.meta;
    let mut out = format!(
        "meta: {} - {} [{}] by {} | mode {} od {} hp {} sm {} tick {} v{} | audio {:?} preview {} \
         lead-in {} | bg {:?} | set {:?} id {:?} | playable {}\n",
        m.artist,
        m.title,
        m.version,
        m.creator,
        m.mode,
        m.od,
        m.hp,
        m.slider_multiplier,
        m.slider_tick_rate,
        m.format_version,
        m.audio_file,
        m.preview_time,
        m.audio_lead_in,
        m.background,
        m.set_id,
        m.beatmap_id,
        m.is_playable(),
    );
    let _ = writeln!(
        out,
        "first velocity {} | {} notes, {} barlines, {} control points, {} fakes",
        num(map.first_velocity, 4),
        map.notes.len(),
        map.barlines.len(),
        map.control_points.len(),
        map.fakes.len()
    );
    for n in &map.notes {
        let _ = write!(
            out,
            "  {} {:?}{} v {}",
            num(n.time, 2),
            n.kind,
            if n.big { " big" } else { "" },
            num(n.velocity, 4)
        );
        if n.end_time != n.time {
            let _ = write!(out, " end {}", num(n.end_time, 2));
        }
        if n.kind == beatmap::Kind::Roll {
            let _ = write!(out, " ticks every {}", num(n.tick_spacing, 3));
        }
        if n.kind == beatmap::Kind::Swell {
            let _ = write!(out, " hits {}", n.required_hits);
        }
        if n.fake_len != 0.0 || n.tiny || n.unhittable {
            let _ = write!(
                out,
                " fake_len {} fades {} tiny {} unhittable {}",
                num(n.fake_len, 3),
                n.fake_fades,
                n.tiny,
                n.unhittable
            );
        }
        out.push('\n');
    }
    out.push_str("  barlines:");
    for b in &map.barlines {
        let _ = write!(out, " {}", num(b.time, 1));
    }
    out.push('\n');
    for c in &map.control_points {
        let _ = writeln!(
            out,
            "  cp {} origin {} beat {} sv {} kiai {} vol {}",
            num(c.time, 2),
            num(c.beat_origin, 2),
            num(c.beat_length, 3),
            num(c.sv, 4),
            c.kiai,
            num(c.volume as f64, 2)
        );
    }
    out
}

#[test]
fn every_test_chart_parses_the_same() {
    let mut out = String::new();
    for chart in maps::all() {
        let _ = writeln!(out, "== {}", chart.name);
        out += &describe(&chart.beatmap());
    }
    assert_snapshot("formats-charts", &out);
}

/// Charts people really have: odd versions, converts, gimmicks, broken lines.
fn odd_charts() -> Vec<(&'static str, String)> {
    let head = |mode: u8, extra: &str| {
        format!(
            "osu file format v14\n\n[General]\nMode: {mode}\n\n[Metadata]\nTitle:t\nArtist:a\n\
             Creator:c\nVersion:v\n\n[Difficulty]\nHPDrainRate:5\nOverallDifficulty:5\n\
             SliderMultiplier:1.4\nSliderTickRate:1\n\n[Events]\n0,0,\"bg.jpg\",0,0\n\n\
             [TimingPoints]\n0,500,4,1,0,100,1,0\n{extra}\n[HitObjects]\n"
        )
    };
    vec![
        (
            "osu!standard convert (circles, a slider with repeats, a spinner)",
            head(0, "")
                + "100,100,1000,1,0,0:0:0:0:\n200,100,1500,1,8,0:0:0:0:\n\
                   100,100,2000,2,0,B|200:100|300:200,2,140\n256,192,4000,12,0,5000,0:0:0:0:\n",
        ),
        (
            "osu!mania chart (not playable)",
            head(3, "") + "64,192,1000,1,0,0:0:0:0:\n",
        ),
        (
            "fake sliders: negative, tiny and NaN lengths",
            head(1, "")
                + "256,192,1000,1,0,0:0:0:0:\n256,192,1500,2,0,L|300:192,1,-50\n\
                   256,192,2000,2,0,L|300:192,1,0.05\n256,192,2500,1,2,0:0:0:0:\n\
                   256,192,3000,2,0,L|300:192,1,nan\n256,192,3500,1,0,0:0:0:0:\n",
        ),
        (
            "no timing points",
            "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nOverallDifficulty:5\n\n\
             [HitObjects]\n256,192,1000,1,0,0:0:0:0:\n"
                .into(),
        ),
        (
            "old format v5, extreme SV, kiai, omitted barline",
            head(1, "1000,-10,4,1,0,100,0,1\n2000,-1000,4,1,0,100,0,8\n").replace("v14", "v5")
                + "256,192,500,1,0,0:0:0:0:\n256,192,1200,1,4,0:0:0:0:\n\
                   256,192,2200,1,6,0:0:0:0:\n",
        ),
        (
            "a note 0.1 ms before a resnapped red line, under a 10x start",
            head(
                1,
                "0,-10,4,1,0,100,0,0\n41.1037077104643,500,4,1,0,100,1,0\n",
            ) + "256,192,41,1,0,0:0:0:0:\n256,192,541,1,0,0:0:0:0:\n",
        ),
        (
            "a red line 1.7 s before the song at 3x: no bars before 0",
            head(
                1,
                "-1712,270.27027027027,4,1,0,100,1,8\n-1712,-33.3333333333333,4,1,0,100,0,8\n\
                 179,-133.333333333333,4,1,0,100,0,8\n",
            )
            .replace("0,500,4,1,0,100,1,0\n", "")
                + "256,192,855,1,0,0:0:0:0:\n256,192,3000,1,0,0:0:0:0:\n",
        ),
        (
            "garbage lines are skipped",
            head(1, "nonsense\n")
                + "256,192,1000,1,0,0:0:0:0:\nnot,a,note\n256,192,x,1,0\n\
                   256,192,1300,1,2,0:0:0:0:\n",
        ),
        (
            "CRLF line endings and a BOM",
            format!("\u{feff}{}", head(1, "") + "256,192,1000,1,0,0:0:0:0:\n")
                .replace('\n', "\r\n"),
        ),
    ]
}

#[test]
fn odd_charts_parse_the_same() {
    let mut out = String::new();
    for (what, text) in odd_charts() {
        let _ = writeln!(out, "== {what}");
        match beatmap::from_text(&text) {
            Ok(map) => out += &describe(&map),
            Err(e) => {
                let _ = writeln!(out, "error: {e}");
            }
        }
        let meta = beatmap::read_meta(&text);
        let _ = writeln!(
            out,
            "read_meta: {} - {} [{}] mode {} od {} bg {:?}",
            meta.artist, meta.title, meta.version, meta.mode, meta.od, meta.background
        );
    }
    assert_snapshot("formats-odd-charts", &out);
}

#[test]
fn chart_helpers() {
    let mut out = String::new();
    for od in [0.0, 5.0, 10.0] {
        let _ = writeln!(
            out,
            "od {od}: range {} window {} judged {}",
            num(beatmap::difficulty_range(od, 50.0, 35.0, 20.0), 3),
            num(beatmap::window_ms(od, 50.0, 35.0, 20.0), 3),
            num(beatmap::judged_window_ms(od, 50.0, 35.0, 20.0), 3)
        );
    }
    for (first, lead) in [(500.0, 0.0), (5000.0, 0.0), (1000.0, 3000.0)] {
        let _ = writeln!(
            out,
            "play_start({first}, {lead}) = {}",
            beatmap::play_start(first, lead)
        );
    }
    let cal = beatmap::calibration_map(500.0, 4, 8);
    let _ = writeln!(out, "calibration map:\n{}", describe(&cal));
    assert_snapshot("formats-chart-helpers", &out);
}

#[test]
fn every_mod_keeps_its_acronym_name_and_multiplier() {
    let mut out = String::new();
    for m in mods::ALL {
        let alone = Mods::default().flip(m);
        let incompatible: Vec<&str> = mods::ALL
            .iter()
            .filter(|o| **o != m && alone.incompatible(**o))
            .map(|o| o.acronym())
            .collect();
        let _ = writeln!(
            out,
            "{} {:?} \"{}\" x{} unranked {} relax {} hp(5) {} scroll {} od(5) {} rate {} | \
             not with {}",
            m.acronym(),
            m,
            m.name(),
            num(m.multiplier(), 4),
            alone.unranked(),
            alone.relax(),
            num(alone.hp(5.0), 3),
            num(alone.scroll(), 3),
            num(alone.od(5.0), 3),
            num(alone.speed(1.0, true).0, 3),
            incompatible.join(",")
        );
        assert_eq!(Mod::from_acronym(m.acronym()), Some(m));
        assert_eq!(Mods::parse(m.acronym()), alone, "{m:?}");
    }
    assert_snapshot("formats-mods", &out);
}

#[test]
fn mod_lists_round_trip() {
    let many = Mods::parse("HD,HR,DT,FL,PR,AC,WV,PY,SU,MR");
    for set in [
        Mods::default(),
        Mods::parse("HD,HR,DT"),
        Mods::parse("EZ,NF,HT"),
        Mods::parse("hd, hr ,fl"),
        many,
    ] {
        assert_eq!(Mods::parse(&set.to_config()), set);
        assert_eq!(Mods::from_list(&set.list()), set);
    }
    // Unknown acronyms are dropped, not an error.
    assert_eq!(Mods::parse("HD,??,,"), Mods::parse("HD"));
    // Turning a mod on takes its incompatible ones off.
    let mut m = Mods::parse("HR");
    m.toggle(Mod::Easy);
    assert!(m.has(Mod::Easy) && !m.has(Mod::HardRock));
    let mut m = Mods::parse("DT");
    m.toggle(Mod::HalfTime);
    assert!(m.has(Mod::HalfTime) && !m.has(Mod::DoubleTime));
    let mut out = String::new();
    for seed in 1..=6 {
        let _ = writeln!(out, "shuffle({seed}) = {}", Mods::shuffle(seed).label());
    }
    let _ = writeln!(
        out,
        "label HD,HR,DT,FL = {}",
        Mods::parse("HD,HR,DT,FL").label()
    );
    let _ = writeln!(
        out,
        "config HD,HR,DT,FL = {}",
        Mods::parse("HD,HR,DT,FL").to_config()
    );
    // Mods taken out of the game: old plays still read them, a player's settings drop them.
    let gone = "HD,AB,BO,SH,CK,DR,AC";
    let _ = writeln!(out, "replay {gone} = {}", Mods::parse(gone).label());
    let cfg = crate::config::Config::parse_text(&format!(
        "mods={gone}\nfavourite_mods=MM,HD\nmod_preset=1.5|{gone}|old\n"
    ));
    let _ = writeln!(
        out,
        "settings {gone} = {} | favourites {} | preset {}",
        cfg.mods.label(),
        cfg.favourite_mods.label(),
        cfg.mod_presets
            .first()
            .map_or("-".into(), |p| p.mods.label())
    );
    let _ = writeln!(
        out,
        "rework TC {} | AC {} | taken out {}",
        Mods::parse("TC").in_rework(),
        Mods::parse("AC").in_rework(),
        mods::REMOVED.map(Mod::acronym).join(",")
    );
    assert_snapshot("formats-mod-lists", &out);
}

fn sample_replay() -> Replay {
    let mut r = super::gameplay::replay(
        vec![(1023.0, 1), (1173.5, 0), (1324.25, 2), (1473.0, 3)],
        &["HD", "DT"],
        scores::new_version(),
    );
    r.map_hash = 0x1234_5678_9abc_def0;
    r.map_path = "/songs/set/map.osu".into();
    r.date = 1_700_000_000;
    r.score = 987_654;
    r.accuracy = 0.987;
    r.max_combo = 4;
    r.great = 3;
    r.ok = 1;
    r.ur = 85.25;
    r
}

#[test]
fn replays_with_a_timeline_keep_their_file_format() {
    let mut replay = sample_replay();
    replay.timeline = Some(taiko_logic::scores::Timeline {
        releases: vec![(1080.5, 1), (1210.0, 0)],
        clock: vec![(0.0, -1500.0), (250.125, -1125.0), (500.25, -750.0)],
        pauses: vec![(612.5, 2400.0)],
        devices: vec![scores::DEVICE_KEYBOARD.into(), scores::DEVICE_TOUCH.into()],
    });
    let json = serde_json::to_string_pretty(&replay).unwrap();
    assert_snapshot("formats-replay-timeline-json", &json);
    let back = Replay::from_json(json.as_bytes()).unwrap();
    assert_eq!(back.timeline, replay.timeline);
}

#[test]
fn replays_keep_their_file_format() {
    let json = serde_json::to_string_pretty(&sample_replay()).unwrap();
    assert_snapshot("formats-replay-json", &json);
    let dir =
        std::env::temp_dir().join(format!("taiko-rs-regression-replay-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Version 1, from before mods, scroll speed and seeds: still loads, with their defaults.
    let old = dir.join("v1.json");
    std::fs::write(
        &old,
        r#"{"version":1,"map_hash":1,"map_path":"","map_label":"m","player":"p","date":0,"rate":1.0,"anti_mash":false,"score":0,"accuracy":1.0,"max_combo":0,"great":0,"ok":0,"miss":0,"ur":0.0,"inputs":[[1000.0,1]]}"#,
    )
    .unwrap();
    let r = scores::load_replay(&old).expect("an old replay loads");
    assert!(r.mods.is_empty() && r.seed == 0 && !r.keep_pitch);
    assert!((r.scroll_speed - 1.0).abs() < 1e-9);
    assert_eq!(r.mash(), crate::game::Mash::legacy(false));
    // From a newer build: refused instead of misread.
    let newer = dir.join("newer.json");
    let mut future = sample_replay();
    future.version = scores::new_version() + 1;
    std::fs::write(&newer, serde_json::to_vec(&future).unwrap()).unwrap();
    assert!(scores::load_replay(&newer).is_err());
    // Not a replay at all.
    let junk = dir.join("junk.json");
    std::fs::write(&junk, b"{ nope").unwrap();
    assert!(scores::load_replay(&junk).is_err());
    let mut rules = String::new();
    for v in 1..=scores::new_version() {
        let mut r = sample_replay();
        r.version = v;
        let _ = writeln!(
            rules,
            "v{v}: mash {:?} half {:?} windows {:?} scoring {:?}",
            r.mash(),
            r.half_rule(),
            r.window_rule(),
            r.scoring()
        );
    }
    assert_snapshot("formats-replay-rules", &rules);
}

/// A config with every kind of value away from its default.
fn changed_config() -> Config {
    Config {
        mods: Mods::parse("HD,HR"),
        master_volume: 0.35,
        animations: false,
        song_headings: true,
        select_info: true,
        clear_lamps: true,
        check_updates: false,
        online_server: "example.org:7800".into(),
        idle_minutes: 5,
        random_seed: 5,
        mp_name: "tester".into(),
        ..Config::default()
    }
}

#[test]
fn the_config_file_reads_back_what_was_saved() {
    for cfg in [Config::default(), changed_config()] {
        let text = cfg.to_text();
        let back = Config::parse_text(&text);
        assert_eq!(back.to_text(), text, "config.txt round trip");
    }
    // Unknown lines and bad values don't lose the rest.
    let text = changed_config().to_text();
    let noisy = format!("some_future_setting = 42\n{text}\nmaster_volume = loud\n= nothing\n");
    let back = Config::parse_text(&noisy);
    assert_eq!(back.mods, Mods::parse("HD,HR"));
    assert_eq!(back.online_server, "example.org:7800");
    assert_eq!(back.idle_minutes, 5);
}

#[test]
fn a_config_on_the_old_forwarder_moves_to_the_server_itself() {
    // Every config saved before the move names the forwarder box: it reads back as the server
    // it forwarded to, logged in as before, and is saved that way.
    for old in [
        "jashincraft.space:7800",
        "jashincraft.space:7801",
        "tls://jashincraft.space:7801",
    ] {
        let cfg = Config::parse_text(&format!(
            "online_server = {old}\nonline_user = tester\nonline_token = abc\n"
        ));
        assert_eq!(cfg.online_server, crate::online::DEFAULT_SERVER, "{old}");
        assert_eq!((&*cfg.online_user, &*cfg.online_token), ("tester", "abc"));
        assert!(
            cfg.to_text()
                .contains("online_server = tls://130.78.31.127:17801\n"),
            "{old} is saved moved"
        );
    }
    // A server of your own stays where it is.
    for own in [
        "192.168.1.5:7800",
        "example.org:7800",
        "tls://game.example:17801",
    ] {
        let cfg = Config::parse_text(&format!("online_server = {own}\n"));
        assert_eq!(cfg.online_server, own);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_default_config_file_stays_the_same() {
    // The Random seed is drawn from the clock for every new config, and the multiplayer name is
    // the system's user name.
    let text: String = Config::default()
        .to_text()
        .lines()
        .filter(|l| !l.starts_with("random_seed") && !l.starts_with("mp_name"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_snapshot("formats-default-config", &text);
    assert_snapshot("formats-changed-config", &changed_config().to_text());
}

/// Every key of `config.txt` away from its default, the way a player's file could have it.
const EVERY_KEY_CHANGED: &str = "\
keys = A, S, K, L
pad_keys = #305, none, Left, South
preset_keys = F7, F8
touch_layout = DKKD
screenshot_to = both
language = ru
ui_font = Abel
show_playfield_size = false
saved_presets = 1600x900, 1024x768
preset_spots = 1600x900@0.1000/0.2000
offset_scale = sound
offset_version = 2
offset = 33
offset_ms = -50
offset_latency_ms = 17
visual_offset_ms = 8
scroll_speed = 1.35
scroll_speed_osu = true
master_volume = 0.35
music_volume = 0.45
unfocused_volume = 0.10
fx_volume = 0.55
present_mode = vsync
menu_vsync = false
half_resolution = true
graphics_api = gl
fps_cap = 240
calibration_bpm = 150
playfield_area = 0.100,0.050,0.800,0.900
bg_dim = 0.25
rate = 1.25
rate_keep_pitch = false
audio_buffer = 512
show_fps = detailed
fullscreen = false
animations = false
splash = false
epilepsy_warning = false
main_menu = false
legacy_menu = true
menu_notes = false
menu_notes_dim = 0.40
guide_seen = true
check_updates = false
resume_delay_ms = 1500
sort = title
collection = own:Warm Up
download_hide_installed = true
kiai_effects = false
preview_drum = false
hide_great = false
fail_restart = true
instant_restart = false
black_lane = true
true_notes = true
calm_maps = true
drum_menus = true
alt_f4_leaves_map = true
hit_flash = false
hit_fly_style = linear
show_offset_hint = false
offset_hint_ur_scaled = false
show_map_info = false
mods = HR,HD
mp_scoreboard = false
autoplay_style = semi
autoplay_binding = 4231
autoplay_left_handed = true
skin = Rafis
skin_part = notes = <built-in>
map_skins = false
menu_glitch = false
accent = #123456
discord_presence = false
discord_app_id = 1234567890
idle_minutes = 5
send_crash_reports = false
editor_tour_done = true
editor_left_pan = true
editor_follow_timing = true
editor_snap_preset = 3,6,12|Triplets
editor_snap_active = Triplets
editor_recent = /maps/a.osu
editor_recent = /maps/b.osu
chat_filter = false
message_sound = false
lobby_alerts = false
notify_playing = true
notify_online = false
notify_messages = false
notify_mentions = false
notify_requests = false
mp_name = tester
mp_port = 7788
mp_address = 10.0.0.2:7777
online_server = example.org:7800
online_user = someone
terms_version = 3
install_id = 0123456789abcdef0123456789abcdef
vsync_compensation = false
vsync_tune_ms = -12
letterbox = true
letterbox_size = 1600x900
letterbox_x = 10
letterbox_y = -20
window_size = 1600x900
data_folder = /games/taiko-data
wheel_resizes_playfield = true
show_converts = true
song_headings = true
original_names = true
select_info = true
clear_lamps = true
card_fade = left
song_order = title desc
song_source = tja
lens_osu = status stars desc headings
lens_tja = title bpm asc flat
lens_own = recently_played added desc headings
custom_move_asked = true
bg_dim_black = false
interface_hidden = true
interface_hides = score,combo,!pp,!scoreboard,!spectators,!ur,!counts
interface_key = F9
song_list_share = 0.600
song_preview_size = 0.500
hotkey.scroll_slower = Ctrl+F1
hotkey.quit = none
last_build = abc1234
video_size = 1920x1080
video_fps = 30
video_quality = best
video_target_mb = 25
video_speed = slow
video_blur = light
video_hud = false
video_hitsounds = false
multiverse = classic round 1x -; neon diamond 1x -; ice ring 0.9x WV; forest pill 1x SK; classic round 1x -; candy round 1x PY; ember diamond 1.25x AC; mono square 1x BL
hud_layout = off=counts
hud_preset = Mine: off=ur
multiverse_preset = Calm: classic round 1x -; neon diamond 1x -; ice ring 0.9x WV; forest pill 1x SK; classic round 1x -; candy round 1x PY; ember diamond 1.25x AC; mono square 1x BL
random_seed = 77
shapeshift = every=8 morph=1 order=fixed shapes=zigzag,uturn,spiral,loop,elbow,straight,meadow
tact = 1beat
od_override = 7.5
favourite_mods = DT,HD
mod_preset = 1.5|HR,HD|Speedy
note_colours = neon
songs_folder = /games/osu/Songs
journey_save_to = osu
journey_save_on_like = false
journey_focus = long-streams
journey_length = standard
journey_rates = on
journey_chill = true
journey_flow = marathon
journey_hardcore = true
journey_skip_intro = false
journey_up_next = false
journey_gap = seamless
journey_marathon_save = true
tja_folder = /games/tja
songs = /games/more-songs
songs = /games/one.osz
";

/// The keys of a config file's settings lines, in order.
fn config_keys(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('=').map(|(k, _)| k.trim()))
        .collect()
}

#[test]
fn every_key_of_the_config_file_reads_back_what_was_saved() {
    let cfg = Config::parse_text(EVERY_KEY_CHANGED);
    let text = cfg.to_text();
    assert_eq!(
        Config::parse_text(&text).to_text(),
        text,
        "config.txt round trip"
    );
    // Each key the game writes is in the file above, and away from its default there, so a key
    // that stopped being read or written shows up here.
    let line = |text: &str, key: &str| {
        text.lines()
            .filter(|l| !l.starts_with('#'))
            .filter(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == key))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let default = Config::default().to_text();
    let written = config_keys(&text);
    let mut wrong = Vec::new();
    for key in config_keys(&default) {
        if !written.contains(&key) {
            wrong.push(format!("{key} isn't written"));
        } else if !matches!(key, "scroll_speed_osu" | "offset_version")
            && line(&default, key) == line(&text, key)
        {
            wrong.push(format!("{key} is at its default"));
        }
    }
    // And what the file says is what is saved again, key for key.
    for key in config_keys(EVERY_KEY_CHANGED) {
        let (given, saved) = (line(EVERY_KEY_CHANGED, key), line(&text, key));
        if given != saved {
            wrong.push(format!(
                "{key} reads back differently: {given:?} -> {saved:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}\n\n{text}", wrong.join("\n"));
    // Like the default file's golden, kept on Linux only.
    if cfg!(target_os = "linux") {
        assert_snapshot("formats-every-key-config", &text);
    }
}

/// Players send their config.txt with bug reports: the login's token is kept in a file of its own
/// beside it, and a config.txt from before gives its token up on the first save.
#[test]
fn the_login_token_is_kept_out_of_config_txt() {
    use crate::config::ONLINE_TOKEN_FILE;
    let dir = std::env::temp_dir().join(format!("taiko-login-token-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.txt");
    let token_path = dir.join(ONLINE_TOKEN_FILE);
    std::fs::write(&path, "online_user = me\nonline_token = abc\n").unwrap();
    let cfg = Config::load_from(&path);
    assert_eq!(cfg.online_token, "abc", "still logged in after the update");

    cfg.save_to(&path);
    crate::config::flush_saves();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("abc"), "{text}");
    assert!(text.contains("\nonline_user = me\n"), "{text}");
    assert_eq!(std::fs::read_to_string(&token_path).unwrap(), "abc\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&token_path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(Config::load_from(&path).online_token, "abc");

    // A login an older build saved into config.txt again is the newer one.
    std::fs::write(&path, format!("{text}online_token = newer\n")).unwrap();
    assert_eq!(Config::load_from(&path).online_token, "newer");

    let mut logged_out = cfg;
    logged_out.online_token.clear();
    logged_out.save_to(&path);
    crate::config::flush_saves();
    assert!(!token_path.exists());
    assert!(!std::fs::read_to_string(&path).unwrap().contains("newer"));
    assert!(Config::load_from(&path).online_token.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

/// The server links accounts played on one install by this ID, so it is made once and then kept.
#[test]
fn an_install_gets_its_id_once_and_keeps_it() {
    let mut cfg = Config::default();
    assert!(cfg.install_id.is_empty());
    assert!(cfg.ensure_install_id());
    let id = cfg.install_id.clone();
    assert_eq!(id.len(), 32);
    assert!(!cfg.ensure_install_id());
    let mut again = Config::parse_text(&cfg.to_text());
    assert!(!again.ensure_install_id());
    assert_eq!(again.install_id, id);
    let mut broken = Config::parse_text("install_id = not an id\n");
    assert!(broken.ensure_install_id());
    assert_ne!(broken.install_id, id);
}

/// "Legacy menu" took the main menu away before 1.2 (`main_menu = false`). It now means 1.0's
/// song select, which has the main menu: a config from before comes up in it.
#[test]
fn a_config_from_before_with_the_legacy_menu_gets_1_0s_song_select() {
    let old = Config::parse_text("main_menu = false\n");
    assert!(old.legacy_menu && old.main_menu);
    let new = Config::parse_text("main_menu = false\nlegacy_menu = false\n");
    assert!(
        !new.legacy_menu && !new.main_menu,
        "a config of 1.2 on reads as it is"
    );
    assert!(!Config::parse_text("").legacy_menu);
}

/// osu!lazer exports a set as `.olz`: the same zip as an `.osz`, files untouched. The game
/// reads its maps as it does an `.osz`'s.
#[test]
fn an_olz_export_from_osu_lazer_holds_the_same_maps_as_an_osz() {
    use std::io::Write as _;
    let chart = maps::basics().text();
    let dir = std::env::temp_dir().join(format!("taiko-regression-olz-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut read = Vec::new();
    for ext in ["osz", "olz"] {
        let archive = dir.join(format!("set.{ext}"));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        zip.start_file("basics.osu", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(chart.as_bytes()).unwrap();
        zip.finish().unwrap();
        assert!(crate::library::is_map_archive(&archive), ".{ext}");
        let maps = crate::download::archive_maps(&archive).unwrap();
        assert_eq!(maps.len(), 1, ".{ext} holds the chart");
        read.push((maps[0].0.title.clone(), maps[0].1));
    }
    assert_eq!(read[0], read[1]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn installed_font_choice_survives_config_round_trip() {
    assert!(Config::default().ui_font.is_empty());
    assert!(Config::parse_text("language = en\n").ui_font.is_empty());
    let c = Config::parse_text("ui_font = Abel\n");
    assert_eq!(c.ui_font, "Abel");
    assert_eq!(Config::parse_text(&c.to_text()).ui_font, "Abel");
    let c = Config::parse_text("ui_font = Uninstalled Family\n");
    assert_eq!(
        Config::parse_text(&c.to_text()).ui_font,
        "Uninstalled Family"
    );
}
