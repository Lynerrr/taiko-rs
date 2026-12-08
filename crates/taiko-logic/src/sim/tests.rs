//! The play's own tests: judging, scoring, HP, autoplay, Defense and the mods' rules, with
//! nothing drawn. The ones that draw the play stay in the client (`src/game/tests.rs`).

use super::testing::*;
use super::*;

#[test]
fn short_audio_does_not_end_the_game_before_the_last_note() {
    let mut g = modded("NF");
    g.track_ms = 1_000.0;
    let now = Instant::now();
    g.update(now, None, 0.0);
    let start = g.time();
    let at = |t| now + std::time::Duration::from_secs_f64((t - start) / 1000.0);
    let last = g.map().notes.last().unwrap().time;
    assert!(last > 2_000.0);
    assert!(
        !g.update(at(1_750.0), None, 0.0),
        "the audio is already over"
    );
    assert!(
        !g.update(at(last), None, 0.0),
        "the final note is still playable"
    );
    let drum = if g.map().notes.last().unwrap().kind == Kind::Don {
        1
    } else {
        0
    };
    g.press(drum, at(last), None, 0.0);
    assert_eq!(g.stats().great, 1);
    assert!(g.update(at(last + 650.0), None, 0.0));
}

#[test]
fn the_outro_can_be_skipped_only_once_every_note_is_judged() {
    let mut g = modded("");
    assert!(!g.can_skip_outro());
    assert!(!g.skip_outro(), "a note is still to come");
    g.run_out_of_notes();
    assert!(g.can_skip_outro());
    assert!(g.skip_outro());
}

#[test]
fn random_colours_each_play_its_own_way_and_replays_the_same() {
    let colours = |seed: u64| {
        let g = Game::with_seed(
            beatmap::calibration_map(500.0, 0, 64),
            Arc::new(Silence),
            None,
            Mods::parse("RD"),
            seed,
        );
        g.map
            .notes
            .iter()
            .map(|n| n.kind == Kind::Don)
            .collect::<Vec<_>>()
    };
    // Seed 0 is how every play of a map looked before seeds (replays from then).
    let before: Vec<bool> = modded("RD")
        .map
        .notes
        .iter()
        .map(|n| hash01(n.time + 0.5) < 0.5)
        .collect();
    assert_eq!(colours(0), before);
    assert_eq!(colours(12345), colours(12345));
    let plays: Vec<_> = [1u64, 2, 777, 1 << 40].into_iter().map(colours).collect();
    for (i, a) in plays.iter().enumerate() {
        assert!(
            plays[i + 1..].iter().all(|b| b != a),
            "seeds give different colourings"
        );
        let dons = a.iter().filter(|&&d| d).count();
        assert!((16..=48).contains(&dons), "about half dons: {dons} of 64");
    }
}

#[test]
fn a_press_stamped_before_the_frame_that_closes_its_window_still_hits() {
    let ms = |x: f64| std::time::Duration::from_secs_f64(x / 1000.0);
    // The press comes in first, or waits for the state lock while the frame after it is
    // built: either way it's judged at its own time.
    for press_first in [true, false] {
        let mut g = game();
        let t0 = Instant::now();
        g.update(t0, None, 0.0);
        let start = g.time;
        let at = |t: f64| t0 + ms(t - start);
        let n = g.map.notes[1].time;
        let ok = g.windows.ok;
        let mut t = start;
        while t < n + ok - 3.0 {
            g.update(at(t), None, 0.0);
            t += 4.0;
        }
        let (press, frame) = (at(n + ok - 2.0), at(n + ok + 2.0));
        if press_first {
            g.press(1, press, None, 0.0);
            g.update(frame, None, 0.0);
        } else {
            g.update(frame, None, 0.0);
            g.press(1, press, None, 0.0);
        }
        assert_eq!(
            g.state[1].judged,
            Some(Judge::Ok),
            "press first: {press_first}"
        );
        assert_eq!(
            g.state[2].judged, None,
            "the press went on to the next note"
        );
    }
}

#[test]
fn a_note_nobody_hits_is_a_miss_a_frame_after_its_window() {
    let ms = |x: f64| std::time::Duration::from_secs_f64(x / 1000.0);
    let mut g = game();
    let t0 = Instant::now();
    g.update(t0, None, 0.0);
    let start = g.time;
    let at = |t: f64| t0 + ms(t - start);
    let close = g.map.notes[1].time + g.windows.ok;
    g.update(at(close + 2.0), None, 0.0);
    assert_eq!(g.state[1].judged, None, "gone before the frame after");
    g.update(at(close + 6.0), None, 0.0);
    assert_eq!(g.state[1].judged, Some(Judge::Miss));
}

#[test]
fn plays_judge_with_osus_windows_and_old_replays_with_their_own() {
    let mut g = game();
    let od = g.mods.od(g.map.meta.od);
    let exact = Windows::with_rule(od, WindowRule::Exact);
    let whole = |w: f64| (w + 1e-9).floor() - 0.5;
    assert_eq!(
        (g.windows.great, g.windows.ok, g.windows.miss),
        (whole(exact.great), whole(exact.ok), whole(exact.miss))
    );
    g.set_window_rule(WindowRule::Exact);
    assert_eq!(g.windows.great, exact.great);
}

#[test]
fn tja_charts_judge_with_their_courses_arcade_windows() {
    let map = |course: &str| {
        let text = format!("BPM:120\nOFFSET:-3\nCOURSE:{course}\n#START\n1,\n#END\n");
        crate::tja::parse(&text).unwrap().courses.remove(0).map
    };
    let judged = |course: &str, mods: &str, off: f64| {
        let m = map(course);
        let t = m.notes[0].time + off;
        let mut g = Game::with_mods(m, Arc::new(Silence), None, Mods::parse(mods));
        g.press_at(1, t, None);
        (g.stats.great, g.stats.ok)
    };
    assert_eq!(judged("Oni", "", 24.0), (1, 0));
    assert_eq!(judged("Oni", "", 26.0), (0, 1));
    assert_eq!(judged("Oni", "", -75.0), (0, 1));
    assert_eq!(judged("Easy", "", 41.0), (1, 0));
    assert_eq!(judged("Easy", "", 107.0), (0, 1));
    // HR: x0.83, so 22 ms is still a great and 24 no longer.
    assert_eq!(judged("Oni", "HR", 21.0), (1, 0));
    assert_eq!(judged("Oni", "HR", 23.0), (0, 1));
    // The OD changes nothing, and osu! maps keep the OD's windows.
    let w = |m: &Beatmap, mods: &str| {
        let w = Windows::for_map(&m.meta, Mods::parse(mods), 7.0, WindowRule::Osu);
        (w.great, w.ok, w.miss)
    };
    let mut oni = map("Oni");
    let before = w(&oni, "HR");
    oni.meta.od = 9.0;
    assert_eq!(w(&oni, "HR"), before);
    let osu = game().map.clone();
    for mods in ["", "HR", "EZ", "PR", "OV"] {
        assert_eq!(
            w(&osu, mods),
            {
                let n = Windows::new(Mods::parse(mods).od_with(osu.meta.od, 7.0));
                (n.great, n.ok, n.miss)
            },
            "{mods}"
        );
    }
}

#[test]
fn play_time_leaves_out_pauses_and_the_resume_countdown() {
    let mut g = game();
    let t0 = Instant::now();
    let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
    g.update(at(0), None, 0.0);
    g.update(at(1000), None, 0.0);
    g.update(at(1500), None, 0.0);
    assert!((g.played_ms - 1500.0).abs() < 1.0, "{}", g.played_ms);
    g.paused = Some(0);
    g.update(at(9000), None, 0.0);
    // Counting down to resume doesn't count either.
    g.paused = None;
    g.resuming = Some((at(9000), at(12_000)));
    g.update(at(11_000), None, 0.0);
    g.resuming = None;
    g.update(at(12_000), None, 0.0);
    g.update(at(12_500), None, 0.0);
    assert!((g.played_ms - 2000.0).abs() < 1.0, "{}", g.played_ms);
    // A stall counts as a second at most.
    g.update(at(60_000), None, 0.0);
    assert!((g.played_ms - 3000.0).abs() < 1.0, "{}", g.played_ms);
}

#[test]
fn alternate_lets_either_hand_follow_finishers_drumrolls_and_swells() {
    // Dons 500 ms apart, with a finisher at 1000, a drumroll from 2500 to 3500 and a swell
    // from 5000 to 6000.
    let mut map = beatmap::calibration_map(500.0, 0, 15);
    let base = map.notes[0].clone();
    let at = |t: f64| beatmap::Note {
        time: t,
        end_time: t,
        ..base.clone()
    };
    map.notes = vec![
        at(0.0),
        at(500.0),
        beatmap::Note {
            big: true,
            ..at(1000.0)
        },
        at(1500.0),
        at(2000.0),
        beatmap::Note {
            kind: Kind::Roll,
            end_time: 3500.0,
            tick_spacing: 125.0,
            ..at(2500.0)
        },
        at(4000.0),
        at(4500.0),
        beatmap::Note {
            kind: Kind::Swell,
            end_time: 6000.0,
            required_hits: 6,
            ..at(5000.0)
        },
        at(6500.0),
    ];
    let mut g = Game::with_mods(map, Arc::new(Silence), None, Mods::parse("AL"));
    let (l, r) = (1, 2); // left and right centre
    g.press_time(l, 0.0, None);
    g.press_time(r, 500.0, None);
    // The finisher with the left hand only, then the left hand again.
    g.press_time(l, 1000.0, None);
    g.press_time(l, 1500.0, None);
    // Back to alternating: a second left in a row is ignored, the right then hits.
    g.press_time(l, 1990.0, None);
    g.press_time(r, 2000.0, None);
    // The drumroll mashed with the left hand, then the left hand again after it.
    for k in 0..=8 {
        g.press_time(l, 2500.0 + 125.0 * k as f64, None);
    }
    g.press_time(l, 4000.0, None);
    g.press_time(l, 4490.0, None);
    g.press_time(r, 4500.0, None);
    // The swell with the left hand alone (centre, rim, centre...), then the left again.
    for k in 0..6 {
        g.press_time(
            if k % 2 == 0 { l } else { 0 },
            5100.0 + 100.0 * k as f64,
            None,
        );
    }
    g.press_time(l, 6500.0, None);
    g.set_time(9000.0);
    let s = &g.stats;
    assert_eq!((s.great, s.ok, s.miss), (8, 0, 0), "every don hit");
    assert_eq!((s.roll_ticks, s.swells), (9, 1));
    // Without the finisher, drumroll and swell rule, the same hand twice is still out.
    let mut g = Game::with_mods(
        beatmap::calibration_map(500.0, 0, 4),
        Arc::new(Silence),
        None,
        Mods::parse("AL"),
    );
    g.press_time(l, 0.0, None);
    g.press_time(l, 500.0, None);
    g.set_time(9000.0);
    assert_eq!((g.stats.great, g.stats.miss), (1, 3));
}

#[test]
fn hp_passes_a_clean_play_and_fails_an_empty_one() {
    let mut g = modded("");
    play_all(&mut g, 0.0);
    assert!(g.hp >= 0.99 && !g.failed());
    // Nothing hit: HP never fills.
    let mut g = modded("");
    g.set_time(g.end_time + 2000.0);
    assert!(g.stats.miss == 64 && g.failed());
    // No Fail passes anyway.
    let mut g = modded("NF");
    g.set_time(g.end_time + 2000.0);
    assert!(!g.failed());
}

#[test]
fn event_health_scales_ranked_deltas_and_counts_combo_milestones() {
    let mut ranked = modded("AH");
    let mut event = modded("AH");
    ranked.hp = 0.8;
    event.set_event_health(
        0.8,
        3,
        EventHealthRules {
            respawn_hp: 0.5,
            regen_scale: 0.15,
            miss_scale: 1.4,
            combo_step: 100,
            grace_ms: 0.0,
        },
    );
    event.take_event_hit(0.08);
    assert!((event.hp - 0.72).abs() < 1e-12);

    event.stats.combo = 99;
    for game in [&mut ranked, &mut event] {
        game.apply(0, Judge::Great, game.map.notes[0].time, None);
        game.apply(1, Judge::Miss, game.map.notes[1].time, None);
    }
    assert_eq!(event.event_health().unwrap().streak_hits, 1);
    let expected_ranked = 0.8 + ranked.active_hp_great - ranked.active_hp_miss;
    let expected_event = 0.72 + ranked.active_hp_great * 0.15 - ranked.active_hp_miss * 1.4;
    assert!((ranked.hp - expected_ranked).abs() < 1e-12);
    assert!((event.hp - expected_event).abs() < 1e-12);

    event.take_event_hit(1.0);
    assert_eq!(event.hp, 0.5);
    assert_eq!(event.event_health().unwrap().lives, 2);
    assert!(!event.failed());
    assert_eq!(event.stats.miss, 1);
}

#[test]
fn a_life_lost_buys_a_grace_in_real_time_before_misses_and_strikes_cost_again() {
    let mut g = modded("AH");
    g.speed = Speed::constant(1.5);
    g.set_event_health(
        0.1,
        3,
        EventHealthRules {
            respawn_hp: 0.5,
            regen_scale: 0.15,
            miss_scale: 1.0,
            combo_step: 100,
            grace_ms: 2000.0,
        },
    );
    let rate = g.speed.rate_at(0.0);
    assert!(rate > 1.0);
    g.put_at(1000.0);
    g.take_event_hit(1.0);
    assert_eq!((g.hp, g.event_health().unwrap().lives), (0.5, 2));
    assert!((g.event_grace_left_ms() - 2000.0).abs() < 1e-9);

    g.take_event_hit(1.0);
    g.apply(0, Judge::Miss, 1000.0 + 1900.0 * rate, None);
    assert_eq!(
        (g.hp, g.event_health().unwrap().lives),
        (0.5, 2),
        "a strike and a miss in it"
    );
    g.apply(1, Judge::Great, 1000.0 + 1950.0 * rate, None);
    assert!(g.hp > 0.5, "hits still heal");

    let before = g.hp;
    g.apply(2, Judge::Miss, 1000.0 + 2000.0 * rate, None);
    assert!(g.hp < before, "a miss once the grace is over");
    g.put_at(1000.0 + 2500.0 * rate);
    assert_eq!(g.event_grace_left_ms(), 0.0);
    let before = g.hp;
    g.take_event_hit(0.02);
    assert!((g.hp - (before - 0.02)).abs() < 1e-9);
    assert_eq!(g.event_health().unwrap().lives, 2);
}

#[test]
fn sudden_death_and_perfect_fail_early() {
    let mut g = modded("SD");
    let first = g.map.notes[0].time;
    g.press_at(1, first + 80.0, None); // an OK: fine for SD
    assert!(!g.failed_early());
    g.set_time(g.map.notes[2].time + 500.0); // lets a note pass
    assert!(g.failed_early());
    // Nothing after the failing miss counts.
    assert_eq!(g.stats.miss, 1);
    let mut g = modded("PF");
    g.press_at(1, first + 80.0, None);
    assert!(g.failed_early());
}

#[test]
fn note_and_judging_mods() {
    // Great or Nothing: an OK is a miss.
    let mut g = modded("GN");
    g.press_at(1, g.map.notes[0].time + 80.0, None);
    assert_eq!((g.stats.ok, g.stats.miss), (0, 1));
    // Swap turns the dons into kats; Half leaves notes a beat apart alone.
    assert!(modded("SW").map.notes.iter().all(|n| n.kind == Kind::Kat));
    assert_eq!(modded("HA").map.notes.len(), 64);
    assert!(modded("AB").map.notes.iter().all(|n| n.big));
    // Random: a mix, the same every time.
    let kinds = |g: &Game| g.map.notes.iter().map(|n| n.kind).collect::<Vec<_>>();
    let r = kinds(&modded("RD"));
    assert!(r.contains(&Kind::Don) && r.contains(&Kind::Kat) && r == kinds(&modded("RD")));
    // Relax: rim keys on dons still hit.
    let mut g = modded("RX");
    let times: Vec<f64> = g.map.notes.iter().map(|n| n.time).collect();
    for t in times {
        g.press_at(0, t, None);
    }
    assert_eq!(g.stats.great, 64);
    // HR tightens the windows, EZ widens them, and both change the score multiplier.
    let great = |m: &str| Windows::new(Mods::parse(m).od(5.0)).great;
    assert!(great("HR") < great("") && great("EZ") > great("") && great("PR") < great(""));
    let (mut plain, mut hd) = (modded(""), modded("HD"));
    play_all(&mut plain, 0.0);
    play_all(&mut hd, 0.0);
    assert!(hd.stats.score > plain.stats.score);
}

#[test]
fn a_clean_play_is_a_million_and_mods_go_above_or_below_it() {
    let mut g = modded("");
    let mut last = 0;
    let times: Vec<(f64, bool)> = g
        .map
        .notes
        .iter()
        .filter(|n| matches!(n.kind, Kind::Don | Kind::Kat))
        .map(|n| (n.time, n.kind == Kind::Kat))
        .collect();
    for (t, kat) in times {
        g.press_at(if kat { 0 } else { 1 }, t, None);
        assert!(
            g.stats.score >= last,
            "the score only grows while nothing is missed"
        );
        last = g.stats.score;
    }
    assert_eq!(g.stats.score, 1_000_000);
    // Rolls and swells left alone add nothing to it, and take nothing off.
    g.set_time(g.end_time + 2000.0);
    assert_eq!(g.stats.score, 1_000_000);
    let mut hard = modded("HD,HR");
    play_all(&mut hard, 0.0);
    assert!(hard.stats.score > 1_000_000);
    let mut easy = modded("EZ");
    play_all(&mut easy, 0.0);
    assert!(easy.stats.score < 1_000_000);
    // An OK, and a miss, each cost something; a miss more.
    let mut ok = modded("");
    let first = ok.map.notes[0].time;
    ok.press_at(1, first + 80.0, None);
    let mut miss = modded("");
    miss.set_time(first + 500.0);
    assert!(ok.stats.ok == 1 && miss.stats.miss == 1);
    play_all(&mut ok, 0.0);
    play_all(&mut miss, 0.0);
    assert!(
        miss.stats.score < ok.stats.score && ok.stats.score < 1_000_000,
        "{} {}",
        miss.stats.score,
        ok.stats.score
    );
}

#[test]
fn wind_up_maps_song_time_to_faster_map_time() {
    let mut g = modded("WU");
    let last = g.end_time;
    // By the end the map runs 1.5x: a song second is 1.5 map seconds.
    let t = g.track_at(last);
    assert!(((g.speed.map(t + 1000.0) - last) - 1500.0).abs() < 1.0);
    play_all(&mut g, 0.0);
    assert_eq!(g.stats.great, 64);
}

/// Deterministic spread around `mean` with standard deviation close to `sd`.
fn spread(mean: f64, sd: f64, n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| mean + if i % 2 == 0 { sd } else { -sd })
        .collect()
}

#[test]
fn replay_reproduces_the_play() {
    // A sloppy play: early, late, wrong colour, doubled hits.
    let mut live = game();
    live.record = true;
    let notes: Vec<(f64, bool)> = live
        .map
        .notes
        .iter()
        .filter(|n| matches!(n.kind, Kind::Don | Kind::Kat))
        .map(|n| (n.time, n.kind == Kind::Kat))
        .collect();
    for (k, &(t, kat)) in notes.iter().enumerate() {
        let jitter = [-30.0, 12.0, 45.0, -70.0, 0.0, 100.0][k % 6];
        let key = if (k % 7 == 3) != kat { 0 } else { 1 };
        let at = t + jitter;
        live.inputs.push((at, key as u8));
        live.press_at(key, at, None);
        if k % 5 == 0 {
            live.inputs.push((at + 8.0, 2));
            live.press_at(2, at + 8.0, None);
        }
    }
    let end = notes.last().unwrap().0 + 1000.0;
    live.time = end;
    live.expire(end);

    let mut back = game();
    back.replay = Some((live.inputs.clone(), 0));
    back.time = end;
    back.feed_replay(None);
    back.expire(end);
    let (a, b) = (&live.stats, &back.stats);
    assert_eq!(
        (a.great, a.ok, a.miss, a.score, a.max_combo),
        (b.great, b.ok, b.miss, b.score, b.max_combo)
    );
    assert!(
        a.miss > 0 && a.great > 0,
        "the test play should mix judgements"
    );
}

#[test]
fn a_replay_knows_its_misses_ahead_and_stays_where_it_was() {
    let mut g = game();
    // Every fifth hit note left alone: those are the misses.
    let hits: Vec<&crate::beatmap::Note> = g
        .map
        .notes
        .iter()
        .filter(|n| matches!(n.kind, Kind::Don | Kind::Kat))
        .collect();
    let inputs: Vec<(f64, u8)> = (hits.iter().enumerate())
        .filter(|(k, _)| k % 5 != 0)
        .map(|(_, n)| (n.time, if n.kind == Kind::Kat { 0 } else { 1 }))
        .collect();
    let skipped: Vec<f64> = (hits.iter().enumerate())
        .filter(|(k, _)| k % 5 == 0)
        .map(|(_, n)| n.time)
        .collect();
    g.replay = Some((inputs, 0));
    let (start, end) = g.span();
    let mid = (start + end) / 2.0;
    g.seek(mid, None, 0.0);
    let before = (g.time, g.stats.great, g.stats.miss, g.stats.score);
    let misses = g.replay_misses();
    assert!(!skipped.is_empty());
    assert_eq!(misses, skipped);
    assert_eq!(
        (g.time, g.stats.great, g.stats.miss, g.stats.score),
        before,
        "still in the middle, judged as before"
    );
}

#[test]
fn seeking_a_replay_back_and_forth_lands_on_the_same_state() {
    let mut g = game();
    let inputs: Vec<(f64, u8)> = g
        .map
        .notes
        .iter()
        .filter(|n| matches!(n.kind, Kind::Don | Kind::Kat))
        .enumerate()
        .map(|(k, n)| {
            (
                n.time + [-20.0, 10.0, 60.0][k % 3],
                if n.kind == Kind::Kat { 0 } else { 1 },
            )
        })
        .collect();
    g.replay = Some((inputs, 0));
    let (start, end) = g.span();
    let mid = (start + end) / 2.0;
    g.seek(mid, None, 0.0);
    let at_mid = (
        g.stats.great,
        g.stats.ok,
        g.stats.miss,
        g.stats.score,
        g.stats.combo,
    );
    assert!(at_mid.0 > 0);
    g.seek(end, None, 0.0);
    assert!(g.stats.score > at_mid.3);
    // Back to the middle: rebuilt from the start, same as getting there directly.
    g.seek(mid, None, 0.0);
    assert_eq!(
        (
            g.stats.great,
            g.stats.ok,
            g.stats.miss,
            g.stats.score,
            g.stats.combo
        ),
        at_mid
    );
    assert_eq!(g.time, mid);
    g.seek(start - 10_000.0, None, 0.0);
    assert_eq!((g.stats.score, g.time), (0, start));
}

#[test]
fn a_long_combo_broken_plays_the_combo_break_once() {
    let mut g = game();
    g.sfx_log = Some(Vec::new());
    let notes: Vec<(f64, bool)> = g
        .map
        .notes
        .iter()
        .filter(|n| matches!(n.kind, Kind::Don | Kind::Kat))
        .map(|n| (n.time, n.kind == Kind::Kat))
        .collect();
    // 25 good hits, then let notes pass: one combo break, nothing for the misses after it.
    for &(t, kat) in &notes[..25] {
        g.press_at(if kat { 0 } else { 1 }, t, None);
    }
    g.set_time(notes[28].0 + 1000.0);
    let log = g.sfx_log.take().unwrap();
    let breaks: Vec<f64> = log
        .iter()
        .filter(|e| matches!(e.1, Sound::ComboBreak))
        .map(|e| e.0)
        .collect();
    assert_eq!(breaks.len(), 1, "{breaks:?}");
    assert!(
        log.iter()
            .filter(|e| !matches!(e.1, Sound::ComboBreak))
            .all(|e| e.2 == 1.0)
    );
}

#[test]
fn version_1_replays_keep_their_mash_setting() {
    let mut g = game();
    let first = g
        .map
        .notes
        .iter()
        .position(|n| matches!(n.kind, Kind::Don | Kind::Kat))
        .unwrap();
    let (t0, kat) = (
        g.map.notes[first].time,
        g.map.notes[first].kind == Kind::Kat,
    );
    let early = t0 - (g.windows.ok + g.windows.miss) / 2.0;
    // Off: too early or the wrong colour does nothing, the right hit still counts.
    g.mash = Mash::legacy(false);
    g.judge_press(1, kat, early);
    g.judge_press(1, !kat, t0);
    assert_eq!((g.stats.miss, g.state[first].judged), (0, None));
    g.judge_press(1, kat, t0);
    assert_eq!(g.state[first].judged, Some(Judge::Great));
    // On: the early hit is a miss, like osu!.
    let mut g = game();
    g.mash = Mash::legacy(true);
    g.judge_press(1, kat, early);
    assert_eq!(
        (g.stats.miss, g.state[first].judged),
        (1, Some(Judge::Miss))
    );
}

#[test]
fn one_slip_in_a_stream_costs_at_most_one_note() {
    for spacing in [60.0, 75.0, 90.0, 110.0] {
        let notes: Vec<(f64, bool)> = stream(spacing)
            .map
            .notes
            .iter()
            .map(|n| (n.time, n.kind == Kind::Kat))
            .collect();
        // An extra tap of the same colour right after the 5th note.
        let mut g = stream(spacing);
        let mut presses = notes.clone();
        presses.insert(5, (notes[4].0 + 12.0, notes[4].1));
        play(&mut g, &presses);
        assert_eq!(
            (g.stats.miss, g.stats.great),
            (0, 24),
            "extra tap @{spacing}"
        );
        // An extra tap of the other colour: still nothing, it's nearer the note just hit.
        let mut g = stream(spacing);
        let mut presses = notes.clone();
        presses.insert(5, (notes[4].0 + 12.0, !notes[4].1));
        play(&mut g, &presses);
        assert_eq!(g.stats.miss, 0, "extra wrong tap @{spacing}");
        // The 5th note skipped: that one misses, the rest are hit.
        let mut g = stream(spacing);
        let mut presses = notes.clone();
        presses.remove(4);
        play(&mut g, &presses);
        assert_eq!(
            (g.stats.miss, g.stats.great),
            (1, 23),
            "skipped note @{spacing}"
        );
        // The 5th note hit with the wrong colour, on time: that one misses.
        let mut g = stream(spacing);
        let mut presses = notes.clone();
        presses[4].1 = !presses[4].1;
        play(&mut g, &presses);
        assert_eq!(
            (g.stats.miss, g.stats.great),
            (1, 23),
            "wrong colour @{spacing}"
        );
    }
}

#[test]
fn mashing_is_still_punished() {
    // Both colours as fast as possible all through a stream.
    let mut g = stream(90.0);
    let end = g.map.notes.last().unwrap().time;
    let presses: Vec<(f64, bool)> = (0..)
        .map(|k| (1950.0 + k as f64 * 20.0, k % 2 == 1))
        .take_while(|p| p.0 < end + 50.0)
        .collect();
    play(&mut g, &presses);
    // No GREATs, some misses: worse than presses that would just be ignored (all OKs).
    let mut ignored = stream(90.0);
    ignored.mash = Mash::Ignore;
    play(&mut ignored, &presses);
    assert!(
        g.stats.great == 0 && g.stats.miss >= 4,
        "{:?}",
        (g.stats.great, g.stats.ok, g.stats.miss)
    );
    assert!(g.stats.accuracy() < ignored.stats.accuracy() - 0.05);
    // A right colour too early, with nothing else near, misses like osu!.
    let mut g = stream(200.0);
    let t0 = g.map.notes[0].time;
    g.judge_press(1, false, t0 - (g.windows.ok + g.windows.miss) / 2.0);
    assert_eq!(g.state[0].judged, Some(Judge::Miss));
}

#[test]
fn a_late_hitter_is_advised_a_lower_shown_offset() {
    let mut g = game();
    hits(&mut g, &spread(8.0, 2.0, 25), 0.0);
    g.shown_offset = 5.0;
    let h = g.offset_suggestion(0.0).unwrap();
    // Late by 8: the clock's offset +8 is the osu! one -8, whatever the map's own offset.
    assert_eq!(h.estimate.suggested_offset, 8.0);
    assert_eq!(g.suggested_shown_offset(h.estimate.suggested_offset), -3.0);
}

#[test]
fn needs_ten_hits() {
    let mut g = game();
    hits(&mut g, &[9.0; 9], 0.0);
    assert!(g.offset_suggestion(0.0).is_none());
}

#[test]
fn consistent_player_gets_full_correction_quickly() {
    let mut g = game();
    hits(&mut g, &spread(8.0, 2.0, 25), 0.0);
    let h = g.offset_suggestion(0.0).unwrap();
    assert!(h.significant);
    assert_eq!(h.needed, 20);
    assert_eq!(h.estimate.suggested_offset, 8.0);
}

#[test]
fn noisy_player_needs_more_hits_and_gets_no_false_alarm() {
    let mut g = game();
    // UR ~200 with a 4 ms bias: over 30 hits that is within the noise.
    hits(&mut g, &spread(4.0, 20.0, 30), 0.0);
    let h = g.offset_suggestion(0.0).unwrap();
    assert!(h.needed > 100, "needed {}", h.needed);
    assert!(!h.significant);
    // A real 12 ms bias at the same UR, once enough hits exist, is flagged but shrunk a little.
    let mut g = game();
    hits(&mut g, &spread(12.0, 20.0, 200), 0.0);
    let h = g.offset_suggestion(0.0).unwrap();
    assert!(h.significant);
    assert!(
        (11.0..=12.0).contains(&h.estimate.suggested_offset),
        "{}",
        h.estimate.suggested_offset
    );
}

#[test]
fn simple_mode_uses_plain_last_40_average() {
    let mut g = game();
    g.ur_scaled_hint = false;
    hits(&mut g, &spread(4.0, 20.0, 30), 0.0);
    let h = g.offset_suggestion(0.0).unwrap();
    // Same noisy hits the UR-scaled mode calls "looks good": simple mode flags and applies all of it.
    assert!(h.significant);
    assert_eq!(h.estimate.suggested_offset, 4.0);
    assert_eq!(h.estimate.hits, 30);
}

#[test]
fn applying_mid_song_does_not_double_count() {
    let mut g = game();
    hits(&mut g, &spread(10.0, 1.0, 30), 20.0);
    assert_eq!(
        g.offset_suggestion(20.0).unwrap().estimate.suggested_offset,
        30.0
    );
    // After applying, the same hits re-expressed under +30 suggest staying at +30.
    let h = g.offset_suggestion(30.0).unwrap();
    assert_eq!(h.estimate.suggested_offset, 30.0);
    assert!(!h.significant);
}

#[test]
fn a_note_before_a_nan_slider_cannot_be_hit() {
    let mut map = beatmap::calibration_map(500.0, 0, 64);
    map.notes[4].unhittable = true;
    let t = map.notes[4].time;
    let mut g = Game::new(map, Arc::new(Silence), None);
    g.press_at(1, t, None);
    g.press_at(1, t + 500.0, None);
    // The four before it went unpressed; it isn't a fifth miss.
    assert_eq!(
        (g.state[4].judged, g.stats.miss),
        (None, 4),
        "not even a miss"
    );
    assert_eq!(
        g.state[5].judged,
        Some(Judge::Great),
        "the press went on to the next note"
    );
    // Nor under autoplay.
    let mut map = beatmap::calibration_map(500.0, 0, 64);
    map.notes[4].unhittable = true;
    let mut g = Game::new(map, Arc::new(Silence), None);
    for k in 0..800 {
        g.time = k as f64 * 10.0;
        g.autoplay(None);
        g.expire(g.time);
    }
    assert_eq!((g.state[4].judged, g.stats.miss), (None, 0));
    assert_eq!(g.state[5].judged, Some(Judge::Great));
}

#[test]
fn autoplay_leaves_a_sub_ms_fake_slider_alone() {
    // Notes 4 and 5 become tiny rolls (written 0.1 to -0.1 long), one with a tick to play.
    let mut map = beatmap::calibration_map(500.0, 0, 64);
    for (i, len) in [(4, 0.001), (5, 0.0)] {
        let n = &mut map.notes[i];
        (n.kind, n.end_time, n.tick_spacing, n.tiny) = (Kind::Roll, n.time + len, 125.0, true);
    }
    let mut g = Game::new(map, Arc::new(Silence), None);
    for k in 0..800 {
        g.time = k as f64 * 10.0;
        g.autoplay(None);
        g.expire(g.time);
    }
    for i in [4, 5] {
        assert!(
            g.state[i].ticks.iter().all(|hit| !hit),
            "roll {i} was played"
        );
    }
    assert_eq!((g.state[6].judged, g.stats.miss), (Some(Judge::Great), 0));
}

#[test]
fn autoplay_hands_each_sound_over_once_at_its_notes_place_in_the_song() {
    // A don, a kat, a big don and a roll.
    let osu = "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nSliderMultiplier:1.4\nOverallDifficulty:5\n\n[TimingPoints]\n0,500,4,1,0,100,1,0\n\n[HitObjects]\n256,192,1000,1,0,0:0:0:0:\n256,192,1500,1,2,0:0:0:0:\n256,192,2000,1,4,0:0:0:0:\n256,192,3000,2,0,L|356:192,1,70\n";
    let mut g = quiet_game(osu);
    g.offset = 30.0;
    g.time = 700.0;
    // Nothing within the lead yet.
    assert!(g.plan_auto_sounds(200.0).is_empty());
    g.time = 850.0;
    let got = g.plan_auto_sounds(200.0);
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].0, got[0].1), (1030.0, Sound::Don));
    // Not twice, however often it is asked.
    assert!(g.plan_auto_sounds(200.0).is_empty());
    g.time = 1400.0;
    let got = g.plan_auto_sounds(200.0);
    assert_eq!(
        got.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(),
        [(1530.0, Sound::Kat)]
    );
    // The hit finds its sound already sent and leaves it be.
    g.time = 1000.0;
    g.autoplay(None);
    assert!(!g.auto_sched.contains(&(0, 0)));
    assert!(g.auto_sched.contains(&(1, 0)));
    // A big note: the second hand's press is the finisher.
    g.time = 1900.0;
    let got = g.plan_auto_sounds(200.0);
    assert!(!got.is_empty() && got.iter().all(|s| s.0 == 2030.0));
    assert_eq!(got[0].1, Sound::Don);
    assert!(got[1..].iter().all(|s| s.1 == Sound::BigDon));
    // Roll ticks, each at its own place.
    g.time = 2900.0;
    let ticks = g.plan_auto_sounds(600.0);
    assert!(ticks.len() >= 2);
    assert_eq!(ticks[0].0, 3030.0);
    assert_eq!(ticks[1].0, 3030.0 + g.map.notes[3].tick_spacing);
    assert!(g.plan_auto_sounds(600.0).is_empty());
}

#[test]
fn autoplay_sounds_follow_the_speed_and_start_again_after_a_seek() {
    let osu = "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nSliderMultiplier:1.4\nOverallDifficulty:5\n\n[TimingPoints]\n0,500,4,1,0,100,1,0\n\n[HitObjects]\n256,192,3000,1,0,0:0:0:0:\n";
    let mut g = quiet_game(osu);
    g.speed = Speed::constant(1.5);
    g.offset = -20.0;
    // Map time 2700 is song time 1800; the lead is song time.
    g.time = 2700.0;
    assert!(g.plan_auto_sounds(100.0).is_empty());
    g.time = 2900.0;
    let got = g.plan_auto_sounds(100.0);
    assert_eq!(got.len(), 1);
    assert!((got[0].0 - (3000.0 / 1.5 - 20.0)).abs() < 1e-9);
    assert!(g.plan_auto_sounds(100.0).is_empty());
    // The engine drops what waits when the song moves; the game plans it again.
    g.drop_scheduled();
    assert_eq!(g.plan_auto_sounds(100.0).len(), 1);
}

#[test]
fn autoplay_never_misses_over_a_negative_fake_slider() {
    // A -50 fake slider (a zero-length roll, as parsed) 50 ms before a kat.
    let osu = "osu file format v14\n\n[General]\nMode: 1\n\n[Difficulty]\nSliderMultiplier:1.4\nOverallDifficulty:5\n\n[TimingPoints]\n0,500,4,1,0,100,1,0\n\n[HitObjects]\n256,192,1000,1,0,0:0:0:0:\n256,192,1450,2,0,L|356:192,1,-50\n256,192,1500,1,2,0:0:0:0:\n256,192,2000,1,0,0:0:0:0:\n";
    let map = beatmap::parse_raw(osu);
    let mut g = Game::new(map, Arc::new(Silence), None);
    for k in 0..300 {
        g.time = k as f64 * 10.0;
        g.autoplay(None);
        g.expire(g.time);
    }
    assert_eq!(g.stats.miss, 0);
}

#[test]
fn notes_under_a_swell_still_take_their_hits() {
    let mut map = beatmap::calibration_map(500.0, 0, 64);
    let swell = beatmap::Note {
        time: 1900.0,
        end_time: 4100.0,
        kind: Kind::Swell,
        required_hits: 50,
        ..map.notes[0].clone()
    };
    map.notes.insert(4, swell);
    let mut g = Game::new(map, Arc::new(Silence), None);
    for t in [2000.0, 2500.0, 3000.0, 3500.0, 4000.0] {
        g.press_at(1, t, None);
    }
    let under: Vec<_> = (0..g.map.notes.len())
        .filter(|&i| {
            g.map.notes[i].kind == Kind::Don && (2000.0..=4000.0).contains(&g.map.notes[i].time)
        })
        .collect();
    assert_eq!(under.len(), 5);
    assert!(
        under
            .iter()
            .all(|&i| g.state[i].judged == Some(Judge::Great)),
        "notes under the swell were swallowed"
    );
    // Each counts for the swell too when it swaps colour: five dons are one swap.
    assert_eq!(g.state[4].hits, 1);
}

#[test]
fn autoplay_hits_the_notes_under_a_swell_and_spins_it_between() {
    // A swell from 1900 to 4100 over the calibration dons, one of them a kat.
    let mut map = beatmap::calibration_map(500.0, 0, 64);
    let kat = map.notes.iter().position(|n| n.time == 3000.0).unwrap();
    map.notes[kat].kind = Kind::Kat;
    let swell = beatmap::Note {
        time: 1900.0,
        end_time: 4100.0,
        kind: Kind::Swell,
        required_hits: 1000,
        ..map.notes[0].clone()
    };
    map.notes.insert(4, swell);
    let mut g = Game::new(map, Arc::new(Silence), None);
    let mut t = 1800.0;
    while t < 4300.0 {
        g.time = t;
        g.autoplay(None);
        t += 4.0;
    }
    let under: Vec<_> = (0..g.map.notes.len())
        .filter(|&i| {
            matches!(g.map.notes[i].kind, Kind::Don | Kind::Kat)
                && (2000.0..=4000.0).contains(&g.map.notes[i].time)
        })
        .map(|i| g.state[i].judged)
        .collect();
    assert_eq!(under, vec![Some(Judge::Great); 5]);
    // 2.2 s at one press per 40+ ms: dozens of swaps, but nowhere near 1000.
    let hits = g.state[4].hits;
    assert!(
        (30..60).contains(&hits) && g.state[4].judged.is_none(),
        "{hits}"
    );
}

#[test]
fn a_roll_over_notes_is_played_as_the_notes() {
    // A roll from 1900 to 4100 over the calibration dons, one of them a kat.
    let mut map = beatmap::calibration_map(500.0, 0, 64);
    let kat = map.notes.iter().position(|n| n.time == 3000.0).unwrap();
    map.notes[kat].kind = Kind::Kat;
    let roll = beatmap::Note {
        time: 1900.0,
        end_time: 4100.0,
        kind: Kind::Roll,
        tick_spacing: 125.0,
        ..map.notes[0].clone()
    };
    map.notes.insert(4, roll);
    let under = |g: &Game| -> Vec<Option<Judge>> {
        (0..g.map.notes.len())
            .filter(|&i| {
                matches!(g.map.notes[i].kind, Kind::Don | Kind::Kat)
                    && (2000.0..=4000.0).contains(&g.map.notes[i].time)
            })
            .map(|i| g.state[i].judged)
            .collect()
    };
    // Autoplay: every note Great, no tick taken.
    let mut g = Game::new(map.clone(), Arc::new(Silence), None);
    let mut t = 1800.0;
    while t < 4300.0 {
        g.time = t;
        g.autoplay(None);
        t += 4.0;
    }
    assert_eq!(under(&g), vec![Some(Judge::Great); 5]);
    assert_eq!(g.stats.roll_ticks, 0);
    // A player: a press on the kat inside the roll is the kat's, not a tick.
    let mut g = Game::new(map, Arc::new(Silence), None);
    g.press_at(0, 3000.0, None);
    assert_eq!(g.state[kat + 1].judged, Some(Judge::Great));
}

#[test]
fn a_lobby_hosts_mod_settings_are_what_the_match_plays_with() {
    let mut g = kiai_game("MV");
    g.use_mod_settings(Some(multiverse::classic()), None);
    assert_eq!(g.universes, Some(multiverse::classic()));
    let mut g = kiai_game("SS");
    let host = shapeshift::Config::parse(
        "every=4 order=fixed shapes=spiral,loop,-zigzag,-uturn,-elbow,-straight",
    );
    g.use_mod_settings(None, Some(host));
    assert_eq!(g.shapeshift.bars(), 4);
    assert_eq!(&g.shape_order[..4], &[2, 3, 2, 3]);
    // Settings the host didn't send stay the player's own.
    let mut g = kiai_game("SS");
    let own = g.shape_order.clone();
    g.use_mod_settings(None, None);
    assert_eq!((g.universes, g.shape_order.clone()), (None, own));
}

#[test]
fn rails_leave_the_hit_target_heading_right_and_never_jump() {
    for shape in [
        RailShape::Zigzag,
        RailShape::UTurn,
        RailShape::Spiral,
        RailShape::Loop,
        RailShape::Elbow,
        RailShape::Maze,
        RailShape::Meadow,
    ] {
        let len = shape.length(853.3);
        let rail = Rail::build(|s| shape.bend(s), len);
        assert_eq!(rail.at(0.0), (HIT_X, LANE_Y, 0.0));
        assert_eq!(rail.at(-50.0), (HIT_X - 50.0, LANE_Y, 0.0));
        // One unit along the lane is one unit on screen (give or take the corners).
        let mut prev = rail.at(0.0);
        for k in 1..(len as usize + 100) {
            let p = rail.at(k as f32);
            let step = (p.0 - prev.0).hypot(p.1 - prev.1);
            assert!((0.9..=1.01).contains(&step), "{shape:?} at {k}: {step}");
            prev = p;
        }
    }
}

#[test]
fn defense_takes_turns_by_bars_and_fails_the_team_when_the_lives_run_out() {
    // A don every 500 ms, a bar every 2 s: with 4-bar turns, notes 0-15 are the first
    // player's and 16-31 ours.
    let map = beatmap::calibration_map(500.0, 0, 64);
    let mut g = Game::new(map, Arc::new(Silence), None);
    g.set_defense(
        vec![(3, "a".into()), (7, "b".into())],
        1,
        Defense {
            lives: 5,
            bars: 4,
            ..Defense::DEFAULT
        },
    );
    assert_eq!(g.defense_turn_at(0.0), Some((0, 4)));
    assert_eq!(g.defense_turn_at(2500.0), Some((0, 3)));
    assert_eq!(g.defense_turn_at(8000.0), Some((1, 0)));
    assert_eq!(g.defense_turn_at(16000.0), Some((0, 4)));
    // Their notes take none of our presses and aren't our misses.
    g.press_at(1, 0.0, None);
    g.expire(7900.0);
    assert_eq!((g.state[0].judged, g.stats.miss), (None, 0));
    g.press_at(1, 8000.0, None);
    assert_eq!(g.state[16].judged, Some(Judge::Great));
    // Two of ours get through: misses, which the room turns into lives.
    g.expire(9000.0 + g.windows.ok + 1.0);
    assert_eq!(g.stats.miss, 2);
    // HP isn't what fails it: the team's lives are, as the room counts them.
    assert!(!g.failed());
    g.set_team(TeamState {
        lives: 1,
        max: 5,
        ..TeamState::default()
    });
    assert_eq!(g.lives_left(), Some(1));
    assert!(!g.failed_early());
    g.set_team(TeamState {
        lives: 0,
        max: 5,
        ..TeamState::default()
    });
    assert!(g.failed_early());
}

#[test]
fn a_don_tower_shoots_every_don_for_four_bars_and_ours_count_as_greats() {
    let mut g = defense_game(2);
    // Bought at 6.6 s: from the first barline 1.5 s on (10 s) for 4 bars, every don: notes
    // 20-35, ours up to bar 8 (16 s), p0's after.
    g.defense_act(
        1,
        DefenseAct::Buy {
            item: DefenseItem::DonTower,
            at: 6600.0,
            until: 0.0,
        },
    );
    // One tower at a time: it stands from the purchase until its fourth bar is over.
    let until = g.tower_until(6600.0);
    assert_eq!(until, g.defense.as_ref().unwrap().towers[0].to);
    assert!(g.tower_active(6600.0) && g.tower_active(until - 1.0));
    assert!(!g.tower_active(until));
    let d = g.defense.as_ref().unwrap();
    let taken: Vec<usize> = (0..64).filter(|&i| d.shot[i].is_some()).collect();
    assert_eq!(taken, (20..36).collect::<Vec<_>>());
    // They don't take our presses; the tower hits ours on time.
    g.press_at(1, 10_000.0, None);
    g.expire(18_000.0);
    assert!((20..32).all(|i| g.state[i].judged == Some(Judge::Great)));
    assert_eq!(
        (g.stats.great, g.stats.miss),
        (12, 4),
        "16-19 went by unpressed"
    );
    // The map has no kats: a kat tower shoots nothing (but stands).
    g.defense_act(
        2,
        DefenseAct::Buy {
            item: DefenseItem::KatTower,
            at: 20_000.0,
            until: 0.0,
        },
    );
    assert!(g.defense.as_ref().unwrap().towers[1].notes.is_empty());
    // From someone not in the team: nothing.
    g.defense_act(
        99,
        DefenseAct::Buy {
            item: DefenseItem::DonTower,
            at: 0.0,
            until: 0.0,
        },
    );
    assert_eq!(g.defense.as_ref().unwrap().towers.len(), 2);
}

#[test]
fn tag_ins_run_out_for_the_map() {
    // Three players, 4-bar turns, one tag-in each: p2 takes over p0's first turn, but not
    // its next one (bars 12-15).
    let map = beatmap::calibration_map(500.0, 0, 64);
    let mut g = Game::new(map, Arc::new(Silence), None);
    let team = (0..3u32).map(|k| (k + 1, format!("p{k}"))).collect();
    g.set_defense(
        team,
        1,
        Defense {
            bars: 4,
            tag_ins: 1,
            ..Defense::DEFAULT
        },
    );
    g.defense_act(3, DefenseAct::TagIn { at: 500.0 });
    g.defense_act(3, DefenseAct::TagIn { at: 24_500.0 });
    assert_eq!(
        g.defense.as_ref().unwrap().tags.len(),
        1,
        "p2 has none left"
    );
    // Ours: one, then none.
    assert_eq!(g.tag_ins_left(), 1);
    assert!(g.can_tag_in(24_500.0));
    g.defense_act(2, DefenseAct::TagIn { at: 24_500.0 });
    assert_eq!(g.tag_ins_left(), 0);
    assert!(!g.can_tag_in(48_500.0));
    // With none allowed, nobody tags in at all.
    let map = beatmap::calibration_map(500.0, 0, 64);
    let mut g = Game::new(map, Arc::new(Silence), None);
    let team = (0..2u32).map(|k| (k + 1, format!("p{k}"))).collect();
    g.set_defense(
        team,
        1,
        Defense {
            bars: 4,
            tag_ins: 0,
            ..Defense::DEFAULT
        },
    );
    assert!(!g.can_tag_in(500.0));
    g.defense_act(1, DefenseAct::TagIn { at: 8500.0 });
    assert!(g.defense.as_ref().unwrap().tags.is_empty());
}

#[test]
fn a_tag_in_takes_the_rest_of_the_turn_from_the_next_barline_once() {
    // Three players: the turns go p0 (bars 0-3), us (4-7), p2 (8-11).
    let mut g = defense_game(3);
    assert_eq!(g.defense_turn_at(500.0), Some((0, 4)));
    assert!(g.can_tag_in(500.0));
    assert!(!g.can_tag_in(8500.0), "our own turn");
    assert!(!g.can_tag_in(7500.0), "no barline left in the turn");
    // At 0.5 s: from bar 1 (2 s, the first barline over a second on) to the end of the turn.
    g.defense_act(2, DefenseAct::TagIn { at: 500.0 });
    // Ours now: the rest of p0's turn and our own after it.
    assert!(
        g.map
            .notes
            .iter()
            .all(|n| n.unhittable == !(n.time >= 2000.0 && n.time < 16_000.0))
    );
    assert_eq!(
        g.defense_turn_at(500.0),
        Some((0, 1)),
        "ours from the next bar"
    );
    assert_eq!(g.defense_turn_at(2500.0), Some((1, 0)));
    // p2 can't take it from us now: one tag-in a turn.
    g.defense_act(3, DefenseAct::TagIn { at: 600.0 });
    assert_eq!(g.defense.as_ref().unwrap().tags.len(), 1);
    assert!(!g.can_tag_in(700.0));
}

#[test]
fn the_meadow_turns_square_corners_and_fits_on_screen() {
    use std::f32::consts::FRAC_PI_2;
    let shape = RailShape::Meadow;
    let (len, zoom, drop) = (shape.length(853.3), shape.zoom(853.3), shape.drop());
    let rail = Rail::build(|s| shape.bend(s), len);
    // Every run is square to the screen: the heading a whole number of quarter turns.
    let mut at = 0.0;
    for (run, _) in MEADOW {
        let a = rail.at(at + run / 2.0).2 / FRAC_PI_2;
        assert!(
            (a - a.round()).abs() < 1e-3,
            "run at {at}: heading {a} quarters"
        );
        at += run + MEADOW_TURN;
    }
    // Out of the bottom of the screen.
    assert!((rail.at(len).2 + FRAC_PI_2).abs() < 1e-3);
    // Both loops' holes are alike, and so are the gaps between the three stacked lanes.
    let run = |i: usize| MEADOW[i].0;
    assert_eq!((run(2), run(1)), (run(4), run(5)));
    let corner = 2.0 * MEADOW_TURN / FRAC_PI_2;
    let (middle, bottom) = (run(3) - run(1) - run(5) - corner, run(9) - run(7));
    assert!(
        (middle - bottom).abs() < 2.0,
        "gaps {middle} and {bottom} apart"
    );
    // All but the lane out is on screen and clear of the hit error meter (ticks up to 419).
    let out = len - MEADOW[MEADOW.len() - 1].0;
    let mut s = 0.0;
    while s < out {
        let (x, y, a) = rail.at(s);
        for side in [-62.0, 62.0] {
            let (x, y) = (x - a.sin() * side, y - a.cos() * side);
            let (x, y) = (
                HIT_X + zoom * (x - HIT_X),
                LANE_Y + drop + zoom * (y - LANE_Y),
            );
            assert!(
                x > 0.0 && x < 853.3 && y > 4.0 && y < 419.0,
                "at {s}: ({x}, {y})"
            );
        }
        s += 2.0;
    }
}

#[test]
fn a_miss_cracks_the_lane_and_50_hits_mend_it() {
    let mut g = kiai_game("CK");
    let times: Vec<f64> = g.map.notes.iter().map(|n| n.time).collect();
    g.set_time(times[0] + 200.0);
    assert_eq!(g.stats.miss, 1);
    assert_eq!(g.cracks_at(times[0] + 400.0, 700.0).len(), 1);
    for &t in &times[1..52] {
        g.press_at(1, t, None);
    }
    assert!(g.cracks_at(times[51], 700.0).is_empty());
}

#[test]
fn every_hit_crumbles_the_lane_by_its_rhythm_and_it_settles_back() {
    let mut g = kiai_game("CR");
    let times: Vec<f64> = g.map.notes.iter().map(|n| n.time).collect();
    // A 1/1 note knocks out a bigger piece, further, for longer, than a 1/4 one.
    g.flows[0] = 1;
    g.flows[1] = 4;
    g.press_at(1, times[0], None);
    g.press_at(1, times[1], None);
    assert_eq!(g.crumbs.len(), 2);
    let (slow, fast) = (g.crumbs[0], g.crumbs[1]);
    assert!(slow.len > fast.len && slow.shift.abs() > fast.shift.abs() && slow.life > fast.life);
    // Never near the drum, and never further out than the cap however many pile up.
    for &t in &times[2..40] {
        g.press_at(1, t, None);
        let geo = LaneGeo {
            rail: None,
            len: 700.0,
            shatter: [0.0; 4],
            cracks: g.cracks_at(t + 80.0, 700.0),
        };
        for s in (0..700).step_by(5) {
            assert!(geo.shift(s as f32).abs() <= CRUMBLE_MAX_SHIFT);
        }
        assert!(
            geo.cracks
                .iter()
                .all(|&(a, ..)| a >= 700.0 * CRUMBLE_SPAN.0 - 0.01)
        );
    }
    assert!(g.cracks_at(times[39] + 3000.0, 700.0).is_empty());
}

#[test]
fn crumble_grows_with_the_combo_and_a_miss_puts_it_back() {
    assert!(crumble_power(0) < 0.3 && crumble_power(200) == 1.0 && crumble_power(1000) > 1.3);
    let mut g = kiai_game("CR");
    let times: Vec<f64> = g.map.notes.iter().map(|n| n.time).collect();
    g.flows.iter_mut().for_each(|f| *f = 1);
    // A miss knocks nothing out.
    g.set_time(times[0] + 200.0);
    assert!(g.stats.miss == 1 && g.crumbs.is_empty());
    // The same 1/1 note knocks out more at a higher combo.
    g.press_at(1, times[1], None);
    let low = g.crumbs[0];
    g.stats.combo = 300;
    g.press_at(1, times[2], None);
    let high = *g.crumbs.last().unwrap();
    assert!(high.len > low.len && high.shift.abs() > low.shift.abs() && high.life > low.life);
    // A miss snaps the pieces still out back into line.
    let out = |g: &Game, t: f64| g.crumbs_at(t, 700.0).map(|c| c.2.abs()).fold(0.0, f32::max);
    g.set_time(times[3] + 200.0);
    assert_eq!(g.stats.miss, 2);
    let miss = *g.misses.back().unwrap();
    assert!(out(&g, miss - 1.0) > 10.0);
    assert_eq!(out(&g, miss + CRUMBLE_MEND_MS), 0.0);
}

#[test]
fn overtime_screams_once_per_scare() {
    let mut g = kiai_game("OT");
    g.sfx_log = Some(Vec::new());
    assert_eq!(g.scares.len(), 1);
    let at = g.scares[0];
    assert!(at > g.first_note + 8000.0 && at < g.end_time);
    for k in 0..200 {
        g.set_time(at - 1000.0 + k as f64 * 10.0);
    }
    let screams = |g: &Game| {
        g.sfx_log
            .as_ref()
            .unwrap()
            .iter()
            .filter(|e| matches!(e.1, Sound::Scream))
            .count()
    };
    assert_eq!(screams(&g), 1);
    // Jumping past one leaves it quiet.
    let mut g = kiai_game("OT");
    g.sfx_log = Some(Vec::new());
    g.set_time(at + 5000.0);
    assert_eq!(screams(&g), 0);
}

thread_local! {
    static LOGGED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn record(line: &str) {
    LOGGED.with(|l| l.borrow_mut().push(line.to_owned()));
}

#[test]
fn a_play_s_end_goes_to_the_log_it_was_handed() {
    // The client hands over its audio log (`Settings::log`); a play's line goes wherever it's
    // told. Here: 40 hits 12 ms late under a -2 ms offset wanted an offset of 10 ms.
    let mut p = game().with_settings(&Settings {
        log: Some(record),
        ..Settings::default()
    });
    p.stats.errors = vec![12.0; 40];
    p.stats.error_offsets = vec![-2.0; 40];
    drop(p);
    let logged = LOGGED.with(|l| l.take());
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(
        logged[0].starts_with("end ")
            && logged[0].contains(" hits=40 ")
            && logged[0].contains(" wanted=10.0 "),
        "{}",
        logged[0]
    );
}

fn hits(g: &mut Game, errors: &[f64], offset: f64) {
    g.stats.errors.extend_from_slice(errors);
    g.stats
        .error_offsets
        .extend(std::iter::repeat_n(offset, errors.len()));
}

#[test]
fn notes_under_a_long_roll_are_missed_once_and_not_looked_at_again() {
    let mut g = stream(100.0);
    let mut map = g.map.clone();
    let first = map.notes[0].clone();
    // A roll from before the stream to after it: it holds the cursor back the whole time.
    map.notes.insert(
        0,
        beatmap::Note {
            time: 1999.0,
            end_time: 6000.0,
            kind: Kind::Roll,
            tick_spacing: 100.0,
            ..first
        },
    );
    g = Game::with_mods(map, Arc::new(Silence), None, Mods::parse("NF"));
    // The dons and kats whose hit window has gone by at `t`.
    let gone = |g: &Game, t: f64| {
        (g.map.notes.iter())
            .filter(|n| n.judged() && t - n.time > g.windows.ok)
            .count() as u32
    };
    let t = 2000.0 + 10.0 * 100.0 + 500.0;
    g.set_time(t);
    let missed = gone(&g, t);
    assert!(missed > 10, "{missed}");
    assert_eq!(g.stats().miss, missed, "the notes whose window went by");
    assert_eq!(g.cursor, 0, "the roll is still going");
    assert_eq!(
        g.expire_open[0], 0,
        "the roll stays in play behind the scan"
    );
    assert!(
        g.expire_open[1..]
            .iter()
            .all(|&i| t - g.map.notes[i].time <= g.windows.ok),
        "and the notes that can still be hit, nothing else: {:?}",
        g.expire_open
    );
    g.set_time(t);
    assert_eq!(g.stats().miss, missed, "nothing is missed twice");
    g.set_time(2000.0 + 23.0 * 100.0 + 500.0);
    assert_eq!(g.stats().miss, 24);
    g.set_time(6100.0);
    assert_eq!(
        g.cursor,
        g.map.notes.len(),
        "the roll over, every note is behind"
    );
    assert!(g.expire_open.is_empty());
}

#[test]
fn a_note_in_its_hit_window_stays_in_play_until_it_is_missed() {
    let mut g = stream(100.0);
    g.set_time(2000.0 + 10.0);
    assert_eq!(g.expire_open, [0], "the first note can still be hit");
    assert_eq!(g.stats().miss, 0);
    g.set_time(2000.0 + 400.0);
    assert!(g.stats().miss > 0 && g.expire_open.len() <= 2);
    // Played again from the start, every note is looked at anew.
    g.rewind();
    assert_eq!((g.expire_scan, g.expire_open.len()), (0, 0));
}

/// A stream of alternating dons and kats, `spacing` ms apart, at OD 5.
fn stream(spacing: f64) -> Game {
    let notes = (0..24)
        .map(|k| beatmap::Note {
            time: 2000.0 + k as f64 * spacing,
            end_time: 2000.0 + k as f64 * spacing,
            kind: if k % 2 == 0 { Kind::Don } else { Kind::Kat },
            big: false,
            velocity: 0.5,
            tick_spacing: 0.0,
            required_hits: 0,
            fake_len: 0.0,
            fake_fades: false,
            fake_length: 0.0,
            tiny: false,
            unhittable: false,
            special: crate::beatmap::Special::None,
        })
        .collect();
    let mut map = beatmap::calibration_map(500.0, 4, 1);
    map.notes = notes;
    map.meta.od = 5.0;
    Game::with_mods(map, Arc::new(Silence), None, Mods::NONE)
}

fn play(g: &mut Game, presses: &[(f64, bool)]) {
    for &(t, kat) in presses {
        g.judge_press(if kat { 0 } else { 1 }, kat, t);
    }
    g.set_time(g.map.notes.last().unwrap().time + 1000.0);
}

/// Dons at 0 and 500, a finisher at 1000, a drumroll from 2500 to 3500, a big drumroll from
/// 4500 to 5000, a swell of 6 hits from 6000 to 7000 and a don at 8000.
fn bonus_map() -> beatmap::Beatmap {
    let mut map = beatmap::calibration_map(500.0, 0, 15);
    let base = map.notes[0].clone();
    let at = |t: f64| beatmap::Note {
        time: t,
        end_time: t,
        ..base.clone()
    };
    map.notes = vec![
        at(0.0),
        at(500.0),
        beatmap::Note {
            big: true,
            ..at(1000.0)
        },
        beatmap::Note {
            kind: Kind::Roll,
            end_time: 3500.0,
            tick_spacing: 125.0,
            ..at(2500.0)
        },
        beatmap::Note {
            kind: Kind::Roll,
            big: true,
            end_time: 5000.0,
            tick_spacing: 125.0,
            ..at(4500.0)
        },
        beatmap::Note {
            kind: Kind::Swell,
            end_time: 7000.0,
            required_hits: 6,
            ..at(6000.0)
        },
        at(8000.0),
    ];
    map
}

/// Plays `bonus_map`: every don GREAT, and the finisher with both hands, every drumroll tick and
/// the swell when `bonus`.
fn play_bonus_map(scoring: Scoring, bonus: bool) -> Game {
    let mut g = Game::new(bonus_map(), Arc::new(Silence), None);
    g.set_scoring(scoring);
    g.press_time(1, 0.0, None);
    g.press_time(1, 500.0, None);
    g.press_time(1, 1000.0, None);
    if bonus {
        g.press_time(2, 1010.0, None);
        for roll in [3, 4] {
            let (start, ticks) = (g.map.notes[roll].time, g.state[roll].ticks.len());
            for k in 0..ticks {
                g.press_time(k % 2 + 1, start + 125.0 * k as f64, None);
            }
        }
        for k in 0..6 {
            g.press_time(
                if k % 2 == 0 { 1 } else { 0 },
                6100.0 + 100.0 * k as f64,
                None,
            );
        }
    }
    g.press_time(1, 8000.0, None);
    g.set_time(10_000.0);
    g
}

#[test]
fn lazer_scoring_puts_drumrolls_finishers_and_swells_on_top_of_the_million() {
    let plain = play_bonus_map(Scoring::Lazer, false);
    assert_eq!((plain.stats.great, plain.stats.miss), (4, 0));
    assert_eq!(
        plain.stats.score, 1_000_000,
        "a clean play of the notes alone"
    );
    let full = play_bonus_map(Scoring::Lazer, true);
    let (small, big) = (full.state[3].ticks.len(), full.state[4].ticks.len());
    assert!(small > 0 && big > 0);
    assert_eq!(
        (
            full.stats.great,
            full.stats.miss,
            full.stats.strong,
            full.stats.swells
        ),
        (4, 0, 1, 1)
    );
    assert_eq!(full.stats.roll_ticks as usize, small + big);
    // 350 for the finisher, 10 a tick, 160 a big tick, 50 for the swell (osu!lazer's).
    let bonus = 350 + 10 * small as u64 + 160 * big as u64 + 50;
    assert_eq!(full.stats.score, 1_000_000 + bonus);
    // Standard scoring (replays of versions 3 to 5) still gives nothing for them.
    assert_eq!(
        play_bonus_map(Scoring::Standard, true).stats.score,
        1_000_000
    );
}

#[test]
fn lazer_scoring_weighs_hits_by_log4_of_the_combo_after_them() {
    let w = lazer_combo_weight;
    assert_eq!((w(0), w(1), w(2)), (0.5, 0.5, 0.5), "a miss counts 0.5 too");
    assert!((w(4) - 1.0).abs() < 1e-12 && (w(16) - 2.0).abs() < 1e-12);
    assert!((w(400) - 400f64.ln() / 4f64.ln()).abs() < 1e-12);
    assert_eq!(w(400), w(5000), "capped at a combo of 400");
    // An OK costs only accuracy, a miss more; mods multiply the total.
    let mut ok = modded("");
    let first = ok.map.notes[0].time;
    ok.press_at(1, first + 80.0, None);
    play_all(&mut ok, 0.0);
    let mut miss = modded("");
    miss.set_time(first + 500.0);
    play_all(&mut miss, 0.0);
    assert!(ok.stats.ok == 1 && miss.stats.miss == 1);
    assert!(miss.stats.score < ok.stats.score && ok.stats.score < 1_000_000);
    let mut hard = modded("HD,HR");
    play_all(&mut hard, 0.0);
    assert_eq!(
        hard.stats.score,
        (1_000_000.0 * Mods::parse("HD,HR").multiplier()).round() as u64
    );
}

#[test]
fn lazer_scoring_gives_nothing_for_a_miss() {
    // Reported: the score still went up while missing every note.
    let missing = |scoring| {
        let mut g = Game::new(
            beatmap::calibration_map(500.0, 0, 64),
            Arc::new(Silence),
            None,
        );
        g.set_scoring(scoring);
        let times: Vec<f64> = g.map.notes.iter().map(|n| n.time).collect();
        for &t in &times[..16] {
            g.press_time(1, t, None);
        }
        assert_eq!(g.stats.great, 16);
        let mut scores = vec![g.stats.score];
        for &t in &times[16..] {
            g.set_time(t + 200.0);
            scores.push(g.stats.score);
        }
        assert_eq!(g.stats.miss, 48);
        scores
    };
    let now = missing(Scoring::Lazer);
    assert!(
        now.windows(2).all(|w| w[1] <= w[0]),
        "a miss never raises the score: {now:?}"
    );
    // Version 6 replays play back as they were scored: there a miss added to the combo part.
    let v6 = missing(Scoring::LazerV6);
    assert!(v6.windows(2).any(|w| w[1] > w[0]), "{v6:?}");
    assert!(v6.last() > now.last());
}

#[test]
fn an_ok_adds_half_a_great_to_lazer_scorings_combo_part() {
    let all = |scoring, late: f64| {
        let mut g = Game::new(
            beatmap::calibration_map(500.0, 0, 64),
            Arc::new(Silence),
            None,
        );
        g.set_scoring(scoring);
        let times: Vec<f64> = g.map.notes.iter().map(|n| n.time).collect();
        for t in times {
            g.press_time(1, t + late, None);
        }
        g.set_time(60_000.0);
        g.stats.clone()
    };
    let oks = all(Scoring::Lazer, 80.0);
    assert_eq!(oks.ok, 64);
    // 125,000 of the combo part (half) and 750,000 · 0.5^3.6 of the accuracy part.
    let want = 125_000.0 + 750_000.0 * 0.5f64.powf(3.6);
    assert!(
        (oks.score as f64 - want).abs() <= 1.0,
        "{} vs {want}",
        oks.score
    );
    let v6 = all(Scoring::LazerV6, 80.0);
    assert!(
        (v6.score as f64 - (want + 125_000.0)).abs() <= 1.0,
        "{}",
        v6.score
    );
}

#[test]
fn a_swell_left_alone_drains_hp_with_lazer_scoring_only() {
    let hp = |scoring| {
        let mut g = Game::new(bonus_map(), Arc::new(Silence), None);
        g.set_scoring(scoring);
        for t in [0.0, 500.0, 1000.0] {
            g.press_time(1, t, None);
        }
        g.set_time(7500.0);
        (g.hp, g.hp_miss)
    };
    let ((lazer, hp_miss), (standard, _)) = (hp(Scoring::Lazer), hp(Scoring::Standard));
    assert!(standard > 0.0);
    assert!(
        (standard - lazer - 0.65 * hp_miss).abs() < 1e-12,
        "{standard} {lazer}"
    );
}

#[test]
fn a_map_with_no_notes_to_fill_hp_fails_only_old_replays() {
    let mut map = bonus_map();
    map.notes.retain(|n| n.kind == Kind::Swell);
    let failed = |scoring| {
        let mut g = Game::new(map.clone(), Arc::new(Silence), None);
        g.set_scoring(scoring);
        g.set_time(10_000.0);
        g.failed()
    };
    assert!(!failed(Scoring::Lazer));
    assert!(
        failed(Scoring::Standard),
        "versions 3 to 5 judged it as they did"
    );
}

#[test]
fn note_speeds_change_with_the_speed_mods_and_no_others() {
    let mut map = beatmap::calibration_map(500.0, 0, 64);
    for (k, n) in map.notes.iter_mut().enumerate() {
        n.kind = if k % 2 == 0 { Kind::Don } else { Kind::Kat };
    }
    let factors = |m: Mod| note_speed_factors(&map, Mods::NONE.flip(m));
    // Split: dons faster, kats slower.
    let split = factors(Mod::Split);
    assert_eq!(split.len(), map.notes.len());
    assert!(
        split.iter().step_by(2).all(|f| (f.1 - 1.2).abs() < 1e-9),
        "{split:?}"
    );
    assert!(
        split
            .iter()
            .skip(1)
            .step_by(2)
            .all(|f| (f.1 - 0.85).abs() < 1e-9)
    );
    // Wave swings the speed with time.
    assert!(factors(Mod::Wave).iter().any(|f| (f.1 - 1.0).abs() > 0.05));
    // A mod that isn't a speed mod leaves every note as fast as the map has it: a new speed mod
    // belongs in SPEED_MODS.
    for m in crate::mods::ALL
        .into_iter()
        .filter(|m| !SPEED_MODS.contains(m))
    {
        let off: Vec<_> = factors(m)
            .into_iter()
            .filter(|f| (f.1 - 1.0).abs() > 1e-9)
            .collect();
        assert!(off.is_empty(), "{}: {off:?}", m.acronym());
    }
}

/// A one-course Oni TJA chart at 120 BPM (a bar is 2 s), `body` between #START and #END.
fn tja_game(body: &str) -> Game {
    let text = format!("TITLE:T\nBPM:120\nOFFSET:0\nCOURSE:Oni\nLEVEL:8\n\n#START\n{body}\n#END\n");
    let mut song = crate::tja::parse(&text).expect("parses");
    Game::new(song.courses.remove(0).map, Arc::new(Silence), None)
}

/// Presses `key` at each time, then plays the chart to its end.
fn press_through(g: &mut Game, presses: &[(f64, usize)]) {
    for &(t, key) in presses {
        g.set_time(t - 1.0);
        g.press_at(key, t, None);
    }
    let end = g.end_time + 2000.0;
    g.set_time(end);
}

#[test]
fn a_bomb_hit_breaks_the_combo_and_one_let_by_costs_nothing() {
    // Dons at 0, 1000 and 2000, a bomb at 500.
    let dons = [(0.0, 1), (1000.0, 1), (2000.0, 1)];
    let mut hit = tja_game("1C10,\n1,");
    press_through(&mut hit, &[dons[0], (500.0, 1), dons[1], dons[2]]);
    let s = &hit.stats;
    assert_eq!((s.great, s.miss, s.bombs, s.max_combo), (3, 0, 1, 2));
    assert_eq!(s.accuracy(), 1.0, "a bomb is no note to hit");
    // It drains HP as a miss does.
    let mut hp = tja_game("1C10,\n1,");
    hp.set_time(-1.0);
    hp.press_at(1, 0.0, None);
    let before = hp.hp;
    hp.set_time(499.0);
    hp.press_at(1, 500.0, None);
    assert!(hp.hp < before, "{} after {before}", hp.hp);
    // Either colour sets it off.
    let mut rim = tja_game("1C10,\n1,");
    press_through(&mut rim, &[dons[0], (500.0, 0), dons[1], dons[2]]);
    assert_eq!(rim.stats.bombs, 1);
    let mut by = tja_game("1C10,\n1,");
    press_through(&mut by, &dons);
    let s = &by.stats;
    assert_eq!((s.great, s.miss, s.bombs, s.max_combo), (3, 0, 0, 3));
    // A full combo past it scores as much as the chart without it.
    let mut plain = tja_game("1010,\n1,");
    press_through(&mut plain, &dons);
    assert_eq!(by.stats.score, plain.stats.score);
    // Sudden Death fails on one.
    let map = hit.map.clone();
    let mut sd = Game::with_mods(map, Arc::new(Silence), None, crate::mods::Mods::parse("SD"));
    press_through(&mut sd, &[dons[0], (500.0, 1)]);
    assert!(sd.failed.is_some());
}

#[test]
fn an_adlib_hit_is_a_bonus_and_one_let_by_no_miss() {
    let dons = [(0.0, 1), (1000.0, 1), (2000.0, 1)];
    let mut hit = tja_game("1F10,\n1,");
    press_through(&mut hit, &[dons[0], (520.0, 0), dons[1], dons[2]]);
    let s = &hit.stats;
    assert_eq!((s.great, s.miss, s.adlib, s.max_combo), (3, 0, 1, 3));
    let mut by = tja_game("1F10,\n1,");
    press_through(&mut by, &dons);
    assert_eq!(
        (by.stats.miss, by.stats.adlib, by.stats.max_combo),
        (0, 0, 3)
    );
    assert!(hit.stats.score > by.stats.score, "the bonus");
    // A press nearer the don (at 0) than the ADLib (at 250) goes to the don.
    let mut near = tja_game("1F000000,");
    press_through(&mut near, &[(20.0, 1)]);
    assert_eq!((near.stats.great + near.stats.ok, near.stats.adlib), (1, 0));
}

#[test]
fn a_kadon_takes_either_colour_and_the_other_one_after_for_the_finisher() {
    for first in [0, 1] {
        let other = if first == 0 { 2 } else { 3 };
        let mut g = tja_game("G,");
        press_through(&mut g, &[(0.0, first), (10.0, other)]);
        assert_eq!(
            (g.stats.great, g.stats.strong),
            (1, 1),
            "{first} then {other}"
        );
        // The same colour with the other hand is no finisher on it.
        let same = if first == 0 { 3 } else { 2 };
        let mut g = tja_game("G,");
        press_through(&mut g, &[(0.0, first), (10.0, same)]);
        assert_eq!(
            (g.stats.great, g.stats.strong),
            (1, 0),
            "{first} then {same}"
        );
    }
}

#[test]
fn a_fuse_balloon_not_popped_blows_up() {
    // 5 pops (no BALLOON:), from 0 to 1500; a don at 2000.
    let mut by = tja_game("D008,\n1,");
    press_through(&mut by, &[(2000.0, 1)]);
    assert_eq!((by.stats.bombs, by.stats.swells, by.stats.great), (1, 0, 1));
    let mut popped = tja_game("D008,\n1,");
    let pops: Vec<(f64, usize)> = (0..6).map(|k| (100.0 + 100.0 * k as f64, k % 2)).collect();
    press_through(&mut popped, &[pops, vec![(2000.0, 1)]].concat());
    assert_eq!((popped.stats.bombs, popped.stats.swells), (0, 1));
    // A plain balloon left alone doesn't.
    let mut plain = tja_game("7008,\n1,");
    press_through(&mut plain, &[(2000.0, 1)]);
    assert_eq!(plain.stats.bombs, 0);
}

#[test]
fn autoplay_leaves_bombs_and_adlibs_and_plays_a_kadon_whole() {
    let mut g = tja_game("1C2F,\nG,\n1,");
    for k in 0..600 {
        g.time = k as f64 * 10.0;
        g.autoplay(None);
        g.expire(g.time);
    }
    let s = &g.stats;
    assert_eq!(
        (s.great, s.miss, s.bombs, s.adlib, s.strong),
        (4, 0, 0, 0, 1)
    );
}

#[test]
fn rewind_and_replay_misses_reset_tko_play_events() {
    use crate::tko::gimmick::{FieldProp, Gimmick};
    use crate::tko::graph::{Graph, Kind as NodeKind, Target};

    let mut graph = Graph::default();
    let on_hit = graph.add(NodeKind::OnHit, 0.0, 0.0).unwrap();
    let counter = graph.add(NodeKind::Counter, 0.0, 0.0).unwrap();
    graph.node_mut(counter).unwrap().p = vec![2.0];
    let pulse = graph.add(NodeKind::Pulse, 0.0, 0.0).unwrap();
    graph.node_mut(pulse).unwrap().p = vec![10.0, 200.0];
    graph.node_mut(pulse).unwrap().target = Some(Target::Field(FieldProp::X));
    graph.connect(on_hit, counter, 0).unwrap();
    graph.connect(counter, pulse, 0).unwrap();

    let mut map = beatmap::calibration_map(500.0, 0, 3);
    map.gimmick = Some(Arc::new(Gimmick {
        graph,
        ..Gimmick::default()
    }));
    let note_times: Vec<f64> = map.notes.iter().map(|n| n.time).collect();

    let mut g = Game::new(map, Arc::new(Silence), None);
    let inputs: Vec<(f64, u8)> = note_times.iter().map(|&t| (t, 1)).collect();
    g.set_replay(Some((inputs, 0)));

    // Drawing the replay bar simulates the whole replay via `replay_misses()` and rewinds back.
    assert!(g.replay_misses().is_empty());

    // Replaying only the first note must not fire a 2-hit Counter (would fire if events from
    // `replay_misses()` were retained and duplicated).
    let after_first = note_times[0] + 50.0;
    g.set_time(after_first);
    let tko = g.tko.as_mut().unwrap();
    tko.prepare(after_first);
    assert_eq!(tko.field(after_first).x, 0.0);

    // Hitting the second note fires the 2-hit Counter once.
    let after_second = note_times[1] + 50.0;
    g.set_time(after_second);
    let tko = g.tko.as_mut().unwrap();
    tko.prepare(after_second);
    assert!(tko.field(after_second).x > 0.0);

    // Rewinding and replaying only the first note again must still not fire the 2-hit Counter.
    g.rewind();
    g.set_time(after_first);
    let tko = g.tko.as_mut().unwrap();
    tko.prepare(after_first);
    assert_eq!(tko.field(after_first).x, 0.0);
}

#[test]
fn alternation_rate_and_key_press_counts() {
    let empty = Stats::default();
    assert_eq!(empty.key_presses, [0, 0, 0, 0]);
    assert_eq!(empty.alternation_rate(), None);

    let mut one = Stats::default();
    one.record_press(1);
    assert_eq!(one.key_presses, [0, 1, 0, 0]);
    assert_eq!(one.alternation_rate(), None);

    let mut full_alt = Stats::default();
    for key in [0, 2, 1, 3, 0] {
        full_alt.record_press(key);
    }
    assert_eq!(full_alt.key_presses, [2, 1, 1, 1]);
    assert_eq!(full_alt.alternation_rate(), Some(100.0));

    let mut single_hand = Stats::default();
    for key in [1, 1, 0, 1] {
        single_hand.record_press(key);
    }
    assert_eq!(single_hand.key_presses, [1, 3, 0, 0]);
    assert_eq!(single_hand.alternation_rate(), Some(0.0));

    let mut mixed = Stats::default();
    for key in [1, 2, 1, 1, 3] {
        mixed.record_press(key);
    }
    // 4 consecutive pairs: L->R (alt), R->L (alt), L->L (same), L->R (alt) => 3/4 = 75%.
    assert_eq!(mixed.key_presses, [0, 3, 1, 1]);
    assert_eq!(mixed.alternation_rate(), Some(75.0));

    // Out-of-range key indices are ignored.
    mixed.record_press(4);
    assert_eq!(mixed.key_presses, [0, 3, 1, 1]);
    assert_eq!(mixed.alternation_rate(), Some(75.0));
}

#[test]
fn gameplay_and_replay_record_key_presses_and_alternation() {
    let mut g = tja_game("1212,");
    press_through(&mut g, &[(0.0, 1), (500.0, 3), (1000.0, 1), (1500.0, 0)]);
    // Pairs: LD->RK (alt), RK->LD (alt), LD->LK (same) => 2/3.
    assert_eq!(g.stats.key_presses, [1, 2, 0, 1]);
    let rate = g.stats.alternation_rate().expect("4 presses");
    assert!((rate - 200.0 / 3.0).abs() < 1e-9);
}

#[test]
fn seeking_autoplay_back_and_forth_lands_on_the_same_state() {
    let mut g = game();
    let mut mods = Mods::default();
    mods.toggle(Mod::Autoplay);
    g.set_mods(mods);
    let (start, end) = g.span();
    let mid = (start + end) / 2.0;

    g.seek(mid, None, 0.0);
    let at_mid = (
        g.stats.great,
        g.stats.ok,
        g.stats.miss,
        g.stats.score,
        g.stats.combo,
    );
    assert!(at_mid.0 > 0, "autoplay hit notes before mid");
    assert_eq!(at_mid.1, 0, "autoplay has no oks");
    assert_eq!(at_mid.2, 0, "autoplay has no misses");
    assert!(at_mid.3 > 0 && at_mid.4 > 0);

    g.seek(end, None, 0.0);
    assert!(g.stats.score > at_mid.3);
    assert_eq!(
        g.stats.miss, 0,
        "seeking forward in autoplay misses nothing"
    );

    // Back to the middle: rebuilt from the start, same as getting there directly.
    g.seek(mid, None, 0.0);
    assert_eq!(
        (
            g.stats.great,
            g.stats.ok,
            g.stats.miss,
            g.stats.score,
            g.stats.combo,
        ),
        at_mid
    );
    assert_eq!(g.time, mid);

    g.seek(start - 10_000.0, None, 0.0);
    assert_eq!((g.stats.score, g.stats.miss, g.time), (0, 0, start));
}

#[test]
fn autoplay_does_not_hit_while_held() {
    let mut g = game();
    let mut mods = Mods::default();
    mods.toggle(Mod::Autoplay);
    g.set_mods(mods);
    let first = g.map.notes[0].time;
    g.time = first + 10.0;
    g.toggle_held(None);
    g.autoplay(None);
    assert_eq!(g.stats.great, 0, "held autoplay does not hit notes");

    g.toggle_held(None);
    g.autoplay(None);
    assert!(g.stats.great > 0, "resumed autoplay hits notes");
}

#[test]
fn active_health_starts_full_recovers_on_hits_and_fails_at_zero() {
    let mut notes = String::new();
    for i in 0..30 {
        notes.push_str(&format!("256,192,{},1,0,0:0:0:0:\n", 1000 + i * 250));
    }
    let osu = format!(
        "osu file format v14\n[General]\nMode: 1\n[Difficulty]\nHPDrainRate:5\nOverallDifficulty:5\n[TimingPoints]\n0,500,4,1,0,100,1,0\n[HitObjects]\n{notes}"
    );
    let map = beatmap::parse_raw(&osu);

    // Starts at 100% HP, drains on misses, recovers on GREATs, and passes if ending above 0% (even < 50%).
    let mut g = Game::with_mods(map, Arc::new(Silence), None, Mods::parse("AH"));
    assert_eq!(g.hp(), 1.0);
    assert!(!g.mods.unranked());
    // Miss 8 notes: at HP 5 each miss drains 0.08 -> 0.36 remaining, still alive.
    for i in 0..8 {
        g.apply(i, Judge::Miss, 1000.0 + i as f64 * 250.0, None);
    }
    assert!(!g.failed_early(), "still alive above 0% HP");
    assert!(
        !g.failed(),
        "Active Health passes if above 0% even below 50%"
    );
    let after_misses = g.hp();
    assert!(after_misses > 0.3 && after_misses < 0.4, "{after_misses}");

    // GREAT recovers HP, OK recovers less than GREAT.
    g.apply(8, Judge::Great, 3000.0, Some(0.0));
    let after_great = g.hp();
    g.apply(9, Judge::Ok, 3250.0, Some(30.0));
    let after_ok = g.hp();
    assert!(after_great > after_misses);
    assert!(after_ok > after_great);
    assert!(after_ok - after_great < after_great - after_misses);

    // Draining all the way to 0% fails immediately.
    for i in 10..20 {
        g.apply(i, Judge::Miss, 1000.0 + i as f64 * 250.0, None);
    }
    assert_eq!(g.hp(), 0.0);
    assert!(g.failed_early(), "hitting 0% HP fails immediately");
    assert!(g.failed());

    // Seeking back before the start resets full HP and clears fail state.
    g.time = 5000.0;
    g.seek(-10_000.0, None, 0.0);
    assert_eq!(g.hp(), 1.0);
    assert!(!g.failed_early());
}

#[test]
fn first_audio_callback_does_not_jump_clock_backwards() {
    use std::cell::Cell;

    /// Simulates `audio::Engine`: `position_ms` is `None` until the first audio callback after a
    /// `play` or `seek`, then returns `target_ms + (now - callback_at) - latency_ms`.
    struct LatencyAudio {
        latency_ms: f64,
        target_ms: Cell<f64>,
        callback_at: Cell<Option<Instant>>,
    }

    impl LatencyAudio {
        fn new(latency_ms: f64) -> Self {
            Self {
                latency_ms,
                target_ms: Cell::new(0.0),
                callback_at: Cell::new(None),
            }
        }

        fn fire_callback(&self, at: Instant) {
            self.callback_at.set(Some(at));
        }
    }

    impl Audio for LatencyAudio {
        fn rate(&self) -> u32 {
            48_000
        }
        fn play(&self, _: Arc<dyn Song>, start_ms: f64) {
            self.target_ms.set(start_ms);
            self.callback_at.set(None);
        }
        fn seek(&self, ms: f64) {
            self.target_ms.set(ms);
            self.callback_at.set(None);
        }
        fn set_paused(&self, _: bool) {}
        fn sfx_at(&self, _: Sound, _: f32) {}
        fn sfx_at_song(&self, _: Sound, _: f32, _: f64) {}
        fn latencies_ms(&self) -> (f64, f64) {
            (self.latency_ms, self.latency_ms)
        }
        fn position_ms(&self, now: Instant) -> Option<f64> {
            let cb = self.callback_at.get()?;
            let since = now.saturating_duration_since(cb).as_secs_f64() * 1000.0 - self.latency_ms;
            Some(self.target_ms.get() + since)
        }
    }

    let ms = |x: u64| std::time::Duration::from_millis(x);
    let check_no_backwards_jump =
        |g: &mut Game, audio: &LatencyAudio, base: Instant, label: &str| {
            // Two frames before the first audio callback arrives (`position_ms` == None).
            g.update(base + ms(1), Some(audio), 0.0);
            let t1 = g.raw_time();
            g.update(base + ms(5), Some(audio), 0.0);
            let t2 = g.raw_time();
            assert!(
                t2 >= t1,
                "{label}: jumped backwards before callback: {t1} -> {t2}"
            );

            // First audio callback fires at +8 ms, next frame reads it at +9 ms.
            audio.fire_callback(base + ms(8));
            g.update(base + ms(9), Some(audio), 0.0);
            let t3 = g.raw_time();
            assert!(
                t3 >= t2,
                "{label}: jumped backwards on first audio callback: {t2} -> {t3}"
            );
            assert!(
                (t3 - t2 - 1.0).abs() < 0.01,
                "{label}: expected smooth +1 ms step, got {} ms ({t2} -> {t3})",
                t3 - t2
            );

            g.update(base + ms(19), Some(audio), 0.0);
            let t4 = g.raw_time();
            assert!(
                t4 >= t3,
                "{label}: jumped backwards after sync: {t3} -> {t4}"
            );
        };

    let map = beatmap::parse_raw(
        "osu file format v14\n[General]\nMode: 1\n[Difficulty]\nHPDrainRate:5\nOverallDifficulty:5\n[TimingPoints]\n0,500,4,1,0,100,1,0\n[HitObjects]\n256,192,10000,1,0,0:0:0:0:\n256,192,20000,1,0,0:0:0:0:\n",
    );
    let audio = LatencyAudio::new(32.0);
    let t0 = Instant::now();

    // 1. Initial map start (`Game::new`).
    let mut g = Game::new(map, Arc::new(Silence), Some(&audio));
    check_no_backwards_jump(&mut g, &audio, t0, "Game::new");

    // 2. Intro skip (`Game::skip`).
    assert!(g.skip(Some(&audio), 0.0));
    check_no_backwards_jump(&mut g, &audio, t0 + ms(100), "Game::skip");

    // 3. Seek (`Game::seek`).
    g.seek(12_000.0, Some(&audio), 0.0);
    check_no_backwards_jump(&mut g, &audio, t0 + ms(200), "Game::seek");

    // 4. Practice slice (`Game::start_from`).
    g.start_from(15_000.0, Some(&audio), 0.0);
    check_no_backwards_jump(&mut g, &audio, t0 + ms(300), "Game::start_from");

    // 5. Replay speed change (`Game::change_speed`).
    g.change_speed(Arc::new(Silence), 1.5, Some(&audio), 0.0);
    check_no_backwards_jump(&mut g, &audio, t0 + ms(400), "Game::change_speed");
}
