//! The client's side of the network: the wire format of every message it sends and reads (kept
//! golden, so a rename can't silently break talking to the live server or older builds), and
//! the client against a scripted room that answers like the server does. The server's own logic
//! is not tested here.

use super::harness::{self, *};
use super::maps::{self, Player};
use super::snapshot::assert_snapshot;
use crate::net::{self, ClientMsg, ServerMsg};
use crate::online::{self, Down, Envelope, Reply, Request, Up};
use crate::*;
use std::fmt::Write as _;
use std::io::{BufRead, Write as _};
use std::sync::Mutex;
use taiko_proto::mapping;

// ---------------------------------------------------------------------------------------------
// Wire format.

fn map_info() -> net::MapInfo {
    net::MapInfo {
        hash: 0xfeed_beef_0000_0001,
        artist: "Artist".into(),
        title: "Title".into(),
        version: "Oni".into(),
        rate: 1.5,
        from: Some(30_000.0),
        set_id: Some(123),
        mods: vec!["HD".into(), "DT".into()],
        multiverse: Some("mirror".into()),
        shapeshift: None,
        seed: Some(99),
        defense: Some(net::Defense::DEFAULT),
        stats: Some(Box::new(net::MapStats {
            stars: 5.25,
            length_ms: 120_000.0,
            bpm: 180.0,
            od: 6.0,
            hp: 5.0,
            creator: "mapper".into(),
        })),
        host_mods: true,
        freestyle: true,
    }
}

fn live() -> net::Live {
    net::Live {
        score: 123_456,
        combo: 78,
        accuracy: 0.975,
        miss: 2,
        progress: 0.5,
        great: 70,
        ok: 6,
    }
}

fn result() -> net::Final {
    net::Final {
        score: 900_000,
        accuracy: 0.99,
        max_combo: 300,
        great: 295,
        ok: 5,
        miss: 0,
        ur: 95.5,
        quit: false,
    }
}

fn player(id: u32, name: &str, host: bool) -> net::PlayerInfo {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": name, "host": host, "ready": true, "has_map": true,
        "status": "Lobby", "live": live(), "result": null,
    }))
    .expect("a player as older servers send it")
}

fn part() -> net::MapPart {
    net::MapPart {
        name: "123 Artist - Title".into(),
        total: 10,
        offset: 4,
        data: "AAEC".into(),
        error: None,
    }
}

fn client_messages() -> Vec<ClientMsg> {
    vec![
        ClientMsg::Hello {
            name: "me".into(),
            protocol: net::PROTOCOL,
            host_token: Some(7),
            password: Some("pw".into()),
        },
        ClientMsg::Hello {
            name: "me".into(),
            protocol: net::PROTOCOL,
            host_token: None,
            password: None,
        },
        ClientMsg::Ping { t: 12.5 },
        ClientMsg::SelectMap(map_info()),
        ClientMsg::Difficulty(Some("Hard".into())),
        ClientMsg::Difficulty(None),
        ClientMsg::HasMap(true),
        ClientMsg::Ready(false),
        ClientMsg::StartMatch,
        ClientMsg::Loaded(true),
        ClientMsg::LastManHave {
            hash: 12,
            have: true,
        },
        ClientMsg::LastManLoaded { round: 2, ok: true },
        ClientMsg::LastManStrike {
            round: 2,
            target: 3,
        },
        ClientMsg::LastManVote {
            round: 3,
            twist: taiko_proto::last_man::Twist::Sprint,
        },
        ClientMsg::LastManCheer { target: 3 },
        ClientMsg::LastManReport(taiko_proto::last_man::Report {
            round: 2,
            hp: 7500,
            losses: 1,
            received: 2,
            combo: 100,
            streak_hits: 1,
            great: 97,
            ok: 3,
            miss: 9,
            miss_damage: 1_350,
            finished: false,
        }),
        ClientMsg::Live(live()),
        ClientMsg::Finished(result()),
        ClientMsg::RequestMap,
        ClientMsg::MapFile {
            to: 3,
            part: part(),
        },
        ClientMsg::Inputs {
            inputs: vec![(1023.0, 1), (1100.5, 3)],
            anti_mash: true,
        },
        ClientMsg::Spectate(true),
        ClientMsg::Spectator(false),
        ClientMsg::GiveHost(4),
        ClientMsg::Skipped,
        ClientMsg::Chat("hi".into()),
        ClientMsg::Mods(vec!["HR".into()]),
        ClientMsg::Library {
            maps: vec![(1, 2), (3, 4)],
            done: true,
        },
        ClientMsg::StartGuessr { rounds: 5 },
        ClientMsg::Guess { hash: 9, song: 10 },
        ClientMsg::Defense(net::DefenseAct::Buy {
            item: net::DefenseItem::Shield,
            at: 5000.0,
            until: 0.0,
        }),
        ClientMsg::Defense(net::DefenseAct::TagIn { at: 6000.0 }),
        ClientMsg::SetPassword(Some("secret".into())),
        ClientMsg::SetSlots(8),
        ClientMsg::Kick(5),
        ClientMsg::Picking(true),
    ]
}

fn server_messages() -> Vec<ServerMsg> {
    vec![
        ServerMsg::Welcome { id: 2 },
        ServerMsg::Rejected("full".into()),
        ServerMsg::Pong {
            t: 10.0,
            server: 20.0,
        },
        ServerMsg::Room {
            players: vec![player(1, "host", true), player(2, "me", false)],
            map: Some(map_info()),
            in_match: false,
            mapguessr: false,
            common: Some(3),
            team: Some(net::TeamState::default()),
            locked: true,
            slots: 8,
        },
        ServerMsg::Prepare(map_info()),
        ServerMsg::Start { at: 5000.0 },
        ServerMsg::LastManPrepare {
            round: 1,
            map: map_info(),
            rules: last_man_rules(10_000),
            next_map: Some(net::MapInfo {
                hash: 0xfeed_beef_0000_0002,
                set_id: Some(124),
                ..map_info()
            }),
            twist: Some(taiko_proto::last_man::Twist::Crumble),
        },
        ServerMsg::LastManStart {
            round: 1,
            at: 6000.0,
        },
        ServerMsg::LastManHit {
            round: 1,
            from: 2,
            target: 3,
            amount: 800,
            sequence: 1,
        },
        ServerMsg::LastManState(last_man_snapshot(false)),
        ServerMsg::LastManState(ghost_snapshot(false)),
        ServerMsg::LastManCheer {
            from: "Rin".into(),
            target: 3,
        },
        ServerMsg::LastManStop { round: 1 },
        ServerMsg::Results(vec![player(1, "host", true)]),
        ServerMsg::MapRequested { from: 2 },
        ServerMsg::MapFile(part()),
        ServerMsg::Spectate {
            map: map_info(),
            at: 100.0,
            players: vec![(1, "host".into())],
        },
        ServerMsg::Inputs {
            from: 1,
            inputs: vec![(1000.0, 0)],
            anti_mash: true,
        },
        ServerMsg::Skipped { from: 1, at: None },
        ServerMsg::SkipVotes { votes: 1, of: 2 },
        ServerMsg::SkipNow,
        ServerMsg::Chat {
            from: "host".into(),
            text: "gl".into(),
        },
        ServerMsg::GuessRound {
            round: 1,
            rounds: 5,
            hash: 9,
            from: 0.25,
            seconds: 45,
        },
        ServerMsg::GuessWrong { tries: 2 },
        ServerMsg::GuessReveal {
            hash: 9,
            got: vec![(2, 100)],
            last: false,
        },
        ServerMsg::Defense {
            from: 1,
            act: net::DefenseAct::TagIn { at: 1.0 },
        },
        ServerMsg::Disconnected("gone".into()),
    ]
}

fn requests() -> Vec<Request> {
    vec![
        Request::Register {
            name: "me".into(),
            password: "pw".into(),
            email: Some("a@b.c".into()),
            code: None,
            device: None,
        },
        Request::Login {
            name: "me".into(),
            password: "pw".into(),
            device: Some("0123456789abcdef0123456789abcdef".into()),
        },
        Request::ResetPassword {
            who: "me".into(),
            code: Some("123".into()),
            password: None,
        },
        Request::LinkEmail {
            token: "t".into(),
            email: "a@b.c".into(),
            code: None,
        },
        Request::WhoAmI {
            token: "t".into(),
            device: None,
        },
        Request::Logout { token: "t".into() },
        Request::ListRooms,
        Request::CreateRoom {
            token: "t".into(),
            title: "room".into(),
            mapguessr: false,
            settings: net::RoomSettings {
                password: Some("pw".into()),
                slots: 4,
            },
        },
        crate::last_man::create_request("t".into()),
        crate::last_man::join_request("t".into(), 7),
        Request::JoinRoom {
            token: "t".into(),
            room: 3,
        },
        Request::Connect {
            token: "t".into(),
            device: Some("0123456789abcdef0123456789abcdef".into()),
        },
        Request::SubmitScore {
            token: "t".into(),
            play: Box::new(online::ScoreSubmit {
                map: map_info(),
                score: 900_000,
                accuracy: 0.99,
                max_combo: 300,
                great: 295,
                ok: 5,
                miss: 0,
                pp: Some(123.4),
                date: 1_700_000_000,
                replay_version: crate::scores::new_version(),
                inputs: vec![(1023.0, 1)],
                stars: Some(5.25),
                play_ms: Some(120_000),
                scroll_speed: Some(1.0),
                md5: Some("abc".into()),
                pp_version: online::PP_VERSION,
                timing: None,
                rolls: Some(12),
                operation_key: None,
                tja: None,
                from_journey: false,
                timeline: None,
                play_mark: None,
            }),
        },
        // A play with its timeline.
        Request::SubmitScore {
            token: "t".into(),
            play: Box::new(submit_with_timeline(2)),
        },
        Request::PlayMark {
            token: "t".into(),
            map: 1,
            rate: 1.5,
        },
        // A play with the mark its start got.
        Request::SubmitScore {
            token: "t".into(),
            play: Box::new(online::ScoreSubmit {
                play_mark: Some("0194c1d2-0000-7000-8000-000000000001".into()),
                ..submit_with_timeline(0)
            }),
        },
        // A TJA play, with its course's chart as the board knows it.
        Request::SubmitScore {
            token: "t".into(),
            play: Box::new(online::ScoreSubmit {
                map: map_info(),
                score: 1_000,
                accuracy: 1.0,
                max_combo: 1,
                great: 1,
                ok: 0,
                miss: 0,
                pp: None,
                date: 1_700_000_000,
                replay_version: crate::scores::new_version(),
                inputs: vec![(0.0, 1)],
                stars: None,
                play_ms: Some(2_000),
                scroll_speed: Some(1.0),
                md5: None,
                pp_version: online::PP_VERSION,
                timing: None,
                rolls: Some(0),
                operation_key: Some("k".into()),
                tja: Some(taiko_logic::tja::BoardChart {
                    course: 3,
                    notes: vec![(0.0, 0.0, 0, false, 0.49, 0.0, 0)],
                    barlines: vec![(0.0, 0.49)],
                    points: vec![(0.0, 0.0, 500.0, 1.0, true)],
                    first_velocity: 0.49,
                    branches: None,
                    specials: None,
                }),
                from_journey: false,
                timeline: None,
                play_mark: None,
            }),
        },
        Request::MapScores {
            map: 1,
            relax: false,
        },
        Request::MapScores {
            map: 1,
            relax: true,
        },
        Request::Profile { name: "me".into() },
        Request::Replay { id: 5 },
        Request::Score { id: 5 },
        Request::SetStatuses {
            token: "t".into(),
            maps: vec![(1, 2)],
            pp: false,
        },
        Request::SetStatuses {
            token: "t".into(),
            maps: vec![(1, 2)],
            pp: true,
        },
        Request::LovedSets,
        Request::LovedMaps,
        Request::SetLoved {
            token: "t".into(),
            set: 1,
            loved: true,
            version: Some("Oni".into()),
        },
        Request::EpicMaps,
        Request::SetEpic {
            token: "t".into(),
            map: online::EpicMap::Set {
                set: 1,
                version: Some("Oni".into()),
            },
            epic: true,
        },
        Request::SetEpic {
            token: "t".into(),
            map: online::EpicMap::Set {
                set: 1,
                version: None,
            },
            epic: false,
        },
        Request::SetEpic {
            token: "t".into(),
            map: online::EpicMap::Custom(7),
            epic: true,
        },
        Request::Played {
            token: "t".into(),
            ms: 1000,
            map: None,
            attempt: None,
        },
        Request::Played {
            token: "t".into(),
            ms: 24_000,
            map: Some(online::PlayedMap {
                hash: 0x1f3a,
                name: "Artist - Song [Oni]".into(),
                set_id: Some(1),
            }),
            attempt: Some(online::PlayedAttempt {
                ended: online::AttemptEnd::Quit,
                at_ms: 36_000,
                length_ms: 90_000,
                from_ms: Some(12_000),
                great: 80,
                ok: 10,
                miss: 10,
                max_combo: 50,
                mods: vec!["HR".into()],
                rate: 1.5,
                scroll_speed: 1.2,
                from_journey: false,
            }),
        },
        Request::MapVote {
            token: "t".into(),
            map: online::PlayedMap {
                hash: 0x1f3a,
                name: "Artist - Song [Oni]".into(),
                set_id: Some(1),
            },
            vote: Some(online::MapVote::Dislike),
        },
        Request::MapVote {
            token: "t".into(),
            map: online::PlayedMap {
                hash: 0x1f3a,
                name: "Artist - Song [Oni]".into(),
                set_id: None,
            },
            vote: None,
        },
        Request::Medals { name: "me".into() },
        Request::ClientEvent {
            token: "t".into(),
            event: "ura_logo".into(),
            key: "k".into(),
        },
        Request::OpenMapping {
            token: "t".into(),
            set: mapping::SetDescriptor {
                title: "Artist - Song".into(),
                folder: "1 Artist - Song".into(),
                diffs: vec!["Oni".into(), "Muzukashii".into()],
                assets: vec![mapping::AssetRef {
                    name: "audio.mp3".into(),
                    sha256: "ab".into(),
                    size: 3,
                }],
            },
            mode: mapping::Mode::Guest,
        },
        Request::JoinMapping {
            token: "t".into(),
            session: 9,
        },
        Request::ResumeMapping {
            token: "t".into(),
            session: 9,
            epoch: 2,
            last_seq: 40,
        },
        Request::AcceptTerms {
            token: "t".into(),
            version: 1,
        },
    ]
}

fn ups() -> Vec<Up> {
    vec![
        Up::Status(online::Activity::Menus),
        Up::AddFriend("friend".into()),
        Up::RemoveFriend("friend".into()),
        Up::Watch("friend".into()),
        Up::StopWatching,
        Up::PlayStart(online::SoloPlay {
            map: map_info(),
            anti_mash: true,
        }),
        Up::PlayEnd,
        Up::Ping,
        Up::GlobalChat("hello".into()),
        Up::Features(vec![mapping::FEATURE.into()]),
    ]
}

fn downs() -> Vec<Down> {
    vec![
        Down::Notice("maintenance".into()),
        Down::WatchStart {
            player: "friend".into(),
            play: online::SoloPlay {
                map: map_info(),
                anti_mash: true,
            },
            t: 100.0,
            paused: false,
            inputs: vec![(50.0, 1)],
        },
        Down::WatchFrame {
            t: 200.0,
            paused: true,
            inputs: vec![],
        },
        Down::WatchEnd {
            player: "friend".into(),
        },
        Down::WatchStopped("offline".into()),
        Down::Pong,
        Down::Medals(vec![online::MedalNote::default()]),
        Down::GlobalChatDeleted {
            from: "x".into(),
            at: 5,
        },
        Down::Groups(vec![("dev".into(), vec!["DEV".into()])]),
        Down::MappingInvite {
            from: "host".into(),
            session: 9,
            title: "Artist - Song".into(),
            mode: mapping::Mode::Collab,
        },
        Down::MappingClosed { session: 9 },
        Down::LastManOpen {
            room: 7,
            title: "The Last Man".into(),
        },
        Down::Moving,
    ]
}

fn replies() -> Vec<Reply> {
    vec![
        Reply::CodeSent("a@b.c".into()),
        Reply::EmailLinked("a@b.c".into()),
        Reply::LovedSets(vec![1, 2]),
        Reply::LovedMaps(vec![(1, vec!["Oni".into()])]),
        Reply::EpicMaps(online::EpicList {
            sets: vec![(1, vec![]), (2, vec!["Oni".into()])],
            custom: vec![7],
        }),
        Reply::EpicMaps(online::EpicList::default()),
        Reply::SetStatuses(vec![(1, "ranked".into())]),
        Reply::SetVerdicts(vec![online::SetVerdict {
            set: 1,
            status: "ranked".into(),
            pp: "yes".into(),
        }]),
        Reply::Counted,
        Reply::PlayMark {
            mark: "0194c1d2-0000-7000-8000-000000000001".into(),
        },
        Reply::LoggedOut,
        Reply::Error("nope".into()),
        Reply::Medals(Box::default()),
        Reply::Scores(vec![online::OnlineScore::default()]),
        Reply::Profile(Box::default()),
        Reply::Score(Box::default()),
        Reply::Account {
            name: "a".into(),
            token: "t".into(),
            nominator: false,
            admin: false,
            email: Some(true),
            features: Vec::new(),
            terms: 0,
            server: None,
        },
        Reply::Mapping {
            session: 9,
            epoch: 2,
            me: 2,
            needs: vec!["ab".into()],
            done: 0,
        },
        Reply::Account {
            name: "a".into(),
            token: "t".into(),
            nominator: false,
            admin: false,
            email: Some(true),
            features: vec![mapping::FEATURE.into()],
            terms: 0,
            server: None,
        },
        Reply::Account {
            name: "a".into(),
            token: "t".into(),
            nominator: false,
            admin: false,
            email: Some(true),
            features: vec![online::TERMS_FEATURE.into()],
            terms: 1,
            server: None,
        },
        // A server that moved, telling the game where it is now.
        Reply::Account {
            name: "a".into(),
            token: "t".into(),
            nominator: false,
            admin: false,
            email: Some(true),
            features: Vec::new(),
            terms: 0,
            server: Some("tls://130.78.31.127:17801".into()),
        },
    ]
}

fn mapping_state() -> mapping::SessionState {
    mapping::SessionState {
        session: 9,
        title: "Song".into(),
        mode: mapping::Mode::Guest,
        host: 1,
        participants: vec![mapping::Participant {
            id: 1,
            name: "host".into(),
            role: mapping::Role::Host,
            colour: 0xF2D45C,
            online: true,
        }],
        documents: vec![mapping::Document {
            diff: 0,
            name: "Oni".into(),
            owner: Some(2),
            parts: vec![mapping::Part {
                from: 0.0,
                to: 1000.0,
                assignee: Some(2),
            }],
            locked: false,
            accepted: false,
        }],
        comments: vec![mapping::Comment {
            id: 1,
            diff: 0,
            time: 1000.0,
            author: 1,
            text: "01:00:000 (1) - too dense".into(),
            resolved: false,
        }],
        folder: "1 Artist - Song".into(),
        assets: vec![mapping::AssetRef {
            name: "audio.mp3".into(),
            sha256: "ab".repeat(32),
            size: 1024,
        }],
    }
}

fn mapping_op() -> mapping::MapOp {
    mapping::MapOp::Composite(vec![
        mapping::MapOp::InsertObjects(vec![mapping::Obj {
            id: (2 << mapping::EPOCH_SHIFT) | 1,
            line: "256,192,1000,1,0,0:0:0:0:".into(),
            fake: false,
            group: None,
        }]),
        mapping::MapOp::EditTiming {
            before: vec![mapping::Line {
                id: 1,
                line: "0,500,4,1,0,100,1,0".into(),
            }],
            after: vec![mapping::Line {
                id: 1,
                line: "0,400,4,1,0,100,1,0".into(),
            }],
        },
        mapping::MapOp::SetKey {
            section: "Metadata".into(),
            key: "Version".into(),
            before: Some("Oni".into()),
            after: Some("Guest's Oni".into()),
        },
    ])
}

fn mapping_ups() -> Vec<mapping::MapUp> {
    vec![
        mapping::MapUp::Op {
            client_seq: 3,
            diff: Some(0),
            op: mapping_op(),
        },
        mapping::MapUp::Snapshot {
            seq: 4,
            part: 0,
            parts: 1,
            data: "{}".into(),
        },
        mapping::MapUp::Presence {
            diff: 0,
            time: 1500.0,
            cursor: Some(1750.0),
            selection: vec![5],
        },
        mapping::MapUp::Chat("hi".into()),
        mapping::MapUp::Comment {
            diff: 0,
            time: 1000.0,
            text: "01:00:000 (1) - too dense".into(),
        },
        mapping::MapUp::Resolve {
            comment: 1,
            resolved: true,
        },
        mapping::MapUp::Host(mapping::HostCmd::Invite("anna".into())),
        mapping::MapUp::Host(mapping::HostCmd::Parts {
            diff: 0,
            parts: vec![mapping::Part {
                from: 0.0,
                to: 1000.0,
                assignee: None,
            }],
        }),
        mapping::MapUp::Host(mapping::HostCmd::Lock {
            diff: 1,
            locked: true,
            accepted: true,
        }),
        mapping::MapUp::Host(mapping::HostCmd::Close),
        mapping::MapUp::Asset {
            sha256: "ab".into(),
            offset: 0,
            total: 3,
            data: "AAEC".into(),
        },
        mapping::MapUp::GetAsset {
            sha256: "ab".into(),
            offset: 0,
        },
        mapping::MapUp::Ping,
    ]
}

fn mapping_downs() -> Vec<mapping::MapDown> {
    vec![
        mapping::MapDown::State(mapping_state()),
        mapping::MapDown::Op(mapping::Sequenced {
            seq: 5,
            author: 2,
            epoch: 2,
            client_seq: 3,
            diff: None,
            op: mapping_op(),
        }),
        mapping::MapDown::Refused {
            client_seq: 4,
            why: "only the host changes the timing".into(),
        },
        mapping::MapDown::Presence {
            who: 2,
            diff: 0,
            time: 1500.0,
            cursor: None,
            selection: Vec::new(),
        },
        mapping::MapDown::Chat {
            who: 1,
            text: "ok".into(),
            at: 7,
        },
        mapping::MapDown::SnapshotWanted { seq: 2000 },
        mapping::MapDown::Comment(mapping_state().comments[0].clone()),
        mapping::MapDown::Resolved {
            comment: 1,
            resolved: true,
            by: 1,
        },
        mapping::MapDown::AssetPart {
            sha256: "ab".into(),
            offset: 0,
            total: 3,
            data: "AAEC".into(),
        },
        mapping::MapDown::Closed("the host closed the session".into()),
        mapping::MapDown::Pong,
    ]
}

/// Each message as its JSON line, checked to read back into the same line.
fn wire<T: serde::Serialize + serde::de::DeserializeOwned>(
    out: &mut String,
    title: &str,
    msgs: &[T],
) {
    let _ = writeln!(out, "== {title}");
    for m in msgs {
        let line = serde_json::to_string(m).unwrap();
        let back: T = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line}: {e}"));
        assert_eq!(serde_json::to_string(&back).unwrap(), line, "round trip");
        let _ = writeln!(out, "{line}");
    }
}

#[test]
fn every_message_keeps_its_wire_format() {
    let mut out = format!(
        "room protocol {} | online protocol {} | pp version {}\n",
        net::PROTOCOL,
        online::PROTOCOL,
        online::PP_VERSION
    );
    wire(&mut out, "room: client -> server", &client_messages());
    wire(&mut out, "room: server -> client", &server_messages());
    let envelopes: Vec<Envelope> = requests()
        .into_iter()
        .map(|request| Envelope {
            protocol: online::PROTOCOL,
            request,
        })
        .collect();
    wire(&mut out, "online: requests", &envelopes);
    wire(&mut out, "online: replies", &replies());
    wire(&mut out, "social: up", &ups());
    wire(&mut out, "social: down", &downs());
    wire(&mut out, "mapping: up", &mapping_ups());
    wire(&mut out, "mapping: down", &mapping_downs());
    assert_snapshot("network-wire-format", &out);
}

fn submit_with_timeline(samples: usize) -> online::ScoreSubmit {
    online::ScoreSubmit {
        map: map_info(),
        score: 500_000,
        accuracy: 0.95,
        max_combo: 2,
        great: 1,
        ok: 1,
        miss: 0,
        pp: None,
        date: 1_700_000_000,
        replay_version: crate::scores::new_version(),
        inputs: vec![(1023.0, 1), (1173.5, 2)],
        stars: None,
        play_ms: Some(3_000),
        scroll_speed: Some(1.0),
        md5: None,
        pp_version: online::PP_VERSION,
        timing: None,
        rolls: Some(0),
        operation_key: Some("k2".into()),
        tja: None,
        from_journey: false,
        timeline: Some(taiko_logic::scores::Timeline {
            releases: vec![(1080.0, 1), (1230.5, 2)],
            clock: (0..samples)
                .map(|i| (i as f64 * 250.0, i as f64 * 250.0 - 1000.0))
                .collect(),
            pauses: Vec::new(),
            devices: vec![crate::scores::DEVICE_KEYBOARD.into()],
        }),
        play_mark: None,
    }
}

#[test]
fn a_play_too_long_to_send_with_its_timeline_goes_without_it() {
    let short = submit_with_timeline(40).fit();
    assert!(short.timeline.is_some());
    let long = submit_with_timeline(200_000).fit();
    assert!(long.timeline.is_none());
    assert_eq!(long.inputs, short.inputs);
    let line = serde_json::to_string(&long).unwrap();
    assert!(!line.contains("timeline"), "{line}");
}

#[test]
fn messages_from_older_servers_still_read() {
    let room: online::RoomInfo = serde_json::from_value(serde_json::json!({
        "id": 42, "title": "Ordinary lobby", "host": "Rin", "players": 3,
        "map": null, "in_match": false,
    }))
    .unwrap();
    assert!(!room.last_man);

    let prepare: ServerMsg = serde_json::from_value(serde_json::json!({
        "LastManPrepare": {"round": 1, "map": map_info(), "rules": last_man_rules(10_000)},
    }))
    .unwrap();
    assert!(matches!(
        prepare,
        ServerMsg::LastManPrepare { next_map: None, .. }
    ));

    // A room message from before mapguessr, Defense, passwords and slots.
    let room: ServerMsg = serde_json::from_str(
        r#"{"Room":{"players":[{"id":1,"name":"h","host":true,"ready":false,"has_map":true,"status":"Lobby","live":{"score":0,"combo":0,"accuracy":1.0,"miss":0,"progress":0.0},"result":null}],"map":{"hash":1,"artist":"a","title":"t","version":"v"},"in_match":false}}"#,
    )
    .expect("an old Room message");
    let ServerMsg::Room {
        players,
        map,
        mapguessr,
        locked,
        slots,
        ..
    } = room
    else {
        panic!("not a room");
    };
    assert_eq!(players.len(), 1);
    assert!(!mapguessr && !locked);
    assert_eq!(slots, 16);
    let map = map.unwrap();
    assert!((map.rate - 1.0).abs() < 1e-9, "no rate means 1x");
    assert!(map.mods.is_empty() && map.defense.is_none());
    // An old lobby's Defense settings (before tag-ins, the shop and the maze).
    let d: net::Defense = serde_json::from_str(r#"{"lives":3,"bars":4}"#).unwrap();
    assert_eq!((d.tag_ins, d.shop, d.maze), (2, true, true));
    // A tower bought by an old build (no `until`).
    let act: net::DefenseAct =
        serde_json::from_str(r#"{"Buy":{"item":"Shield","at":1.0}}"#).unwrap();
    assert!(matches!(act, net::DefenseAct::Buy { until, .. } if until == 0.0));
    // An account reply from a server before features: no mapping sessions, so the game never
    // sends it anything about them.
    let account: Reply =
        serde_json::from_str(r#"{"Account":{"name":"a","token":"t","nominator":false}}"#).unwrap();
    let Reply::Account { features, .. } = account else {
        panic!("not an account");
    };
    assert!(features.is_empty() && !mapping::supported(&features));
    // A message this build doesn't know is skipped by the reader, not a disconnect: it just
    // doesn't parse as a ServerMsg.
    assert!(serde_json::from_str::<ServerMsg>(r#"{"FutureThing":{"x":1}}"#).is_err());
}

/// A mapping session's connection against a scripted server: the request and its reply, the
/// stream both ways, and the end of the connection reported.
#[test]
fn a_mapping_session_connects_streams_and_reports_the_end() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let mut out = stream;
        let first = online::read_line(&mut reader).unwrap();
        let env: Envelope = serde_json::from_str(&first).unwrap();
        assert!(matches!(
            env.request,
            Request::JoinMapping { session: 9, .. }
        ));
        online::write_line(
            &mut out,
            &Reply::Mapping {
                session: 9,
                epoch: 3,
                me: 2,
                needs: Vec::new(),
                done: 0,
            },
        )
        .unwrap();
        online::write_line(&mut out, &mapping::MapDown::State(mapping_state())).unwrap();
        // A line from a newer server is passed over, not a disconnect.
        out.write_all(b"{\"FutureThing\":1}\n").unwrap();
        online::write_line(&mut out, &mapping::MapDown::Pong).unwrap();
        let up = online::read_line(&mut reader).unwrap();
        let up: mapping::MapUp = serde_json::from_str(&up).unwrap();
        assert_eq!(up, mapping::MapUp::Chat("hi".into()));
        // The server goes away.
    });
    let link = mapping::Link::start(
        format!("127.0.0.1:{port}"),
        Request::JoinMapping {
            token: "t".into(),
            session: 9,
        },
    );
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while events.len() < 3 && Instant::now() < deadline {
        events.extend(link.poll());
        std::thread::yield_now();
    }
    assert!(matches!(
        events[0],
        mapping::LinkEvent::Joined {
            session: 9,
            epoch: 3,
            me: 2,
            ..
        }
    ));
    assert!(
        matches!(&events[1], mapping::LinkEvent::Down(d) if matches!(**d, mapping::MapDown::State(_)))
    );
    assert!(matches!(&events[2], mapping::LinkEvent::Down(d) if **d == mapping::MapDown::Pong));
    link.send(mapping::MapUp::Chat("hi".into()));
    server.join().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut lost = false;
    while !lost && Instant::now() < deadline {
        lost = link
            .poll()
            .iter()
            .any(|e| matches!(e, mapping::LinkEvent::Lost(_)));
        std::thread::yield_now();
    }
    assert!(lost, "the end of the connection is reported");
}

#[test]
fn chat_and_names_are_cleaned_the_same() {
    let mut out = String::new();
    for text in [
        "hello",
        "  spaced   out  ",
        "tab\tand\nnewline",
        "emoji 🎵 ok",
        "what the fuck",
        "\u{202e}rtl override",
    ] {
        let _ = writeln!(
            out,
            "{text:?} -> chat {:?} censor {:?} clean_text {:?}",
            net::clean_chat(text),
            net::censor(text),
            online::clean_text(text, 20)
        );
    }
    for name in [
        "ok_name",
        "a",
        "has space",
        "x".repeat(40).as_str(),
        "кириллица",
        "-dash-",
    ] {
        let _ = writeln!(out, "valid_name({name:?}) = {}", online::valid_name(name));
    }
    for pw in ["", "short", "long enough password"] {
        let _ = writeln!(
            out,
            "valid_password({pw:?}) = {}",
            online::valid_password(pw)
        );
    }
    let _ = writeln!(
        out,
        "clean_title = {:?}",
        online::clean_title("  My   Room  ", "owner", false)
    );
    let _ = writeln!(out, "map label = {}", map_info().label());
    assert_snapshot("network-text-cleaning", &out);
}

#[test]
fn crash_reports_leave_without_the_players_names() {
    let report = "--- taiko.rs crash at unix 1, build b (0.1.0, windows)\n\
        thread main: panicked at src/editor/mod.rs:42:7:\n\
        could not open C:\\Users\\Kowalski\\AppData\\Roaming\\taiko-rs\\scores.db\n\
        also c:\\users\\kowalski\\Songs\\a.osu and C:/USERS/Kowalski/Songs/b.osu\n\
        mac /Users/anna/Library/taiko-rs, linux /home/anna/.local/share/taiko-rs\n\
        own folder D:\\KOWALSKI\\taiko-rs\\Songs, log: kowalski's map, not kowalskis\n\
        cyrillic C:\\Users\\Ковальски\\x and D:\\ковальски\\y\n\
        scene: Editor, map Artist - Title [Oni]\n";
    let out = crate::app::crash::scrub_report(report, "Kowalski");
    assert_eq!(
        out,
        "--- taiko.rs crash at unix 1, build b (0.1.0, windows)\n\
        thread main: panicked at src/editor/mod.rs:42:7:\n\
        could not open ~\\AppData\\Roaming\\taiko-rs\\scores.db\n\
        also ~\\Songs\\a.osu and ~/Songs/b.osu\n\
        mac ~/Library/taiko-rs, linux ~/.local/share/taiko-rs\n\
        own folder D:\\<user>\\taiko-rs\\Songs, log: <user>'s map, not kowalskis\n\
        cyrillic ~\\x and D:\\ковальски\\y\n\
        scene: Editor, map Artist - Title [Oni]\n",
        "user folders and the system user name are gone, the rest reads as before"
    );
    assert_eq!(
        crate::app::crash::scrub_report("D:\\Ковальски\\y", "КОВАЛЬСКИ"),
        "D:\\<user>\\y",
        "a Cyrillic user name is found in any case"
    );
    assert_eq!(
        crate::app::crash::scrub_report("ed is in the editor", "ed"),
        "ed is in the editor",
        "a name too short to tell from a word stays"
    );
}

#[test]
fn online_lines_are_framed_as_json_lines() {
    let mut buf = Vec::new();
    online::write_line(&mut buf, &Request::ListRooms).unwrap();
    assert_eq!(buf.last(), Some(&b'\n'));
    let mut reader = std::io::BufReader::new(&buf[..]);
    let line = online::read_line(&mut reader).unwrap();
    let back: Request = serde_json::from_str(&line).unwrap();
    assert!(matches!(back, Request::ListRooms));
}

#[test]
fn the_encrypted_connection_does_not_name_the_server() {
    // The first thing the game sends is the handshake's hello, in the clear. A VPN that reads a
    // name there sends the connection to that name instead of the address dialed, which was the
    // old forwarder: the game only saw "the connection dropped". So no name goes out.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let raw = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let client = std::thread::spawn(move || taiko_proto::tls::connect(raw).is_ok());
    let (mut server, _) = listener.accept().unwrap();
    server
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .unwrap();
    let mut header = [0u8; 5];
    std::io::Read::read_exact(&mut server, &mut header).unwrap();
    assert_eq!(header[0], 0x16, "a handshake record comes first");
    let mut hello = vec![0u8; u16::from_be_bytes([header[3], header[4]]) as usize];
    std::io::Read::read_exact(&mut server, &mut hello).unwrap();
    assert_eq!(hello[0], 0x01, "and it's the client's hello");
    let name = taiko_proto::tls::SERVER_HOST.as_bytes();
    assert!(
        !hello.windows(name.len()).any(|w| w == name),
        "the hello names {}",
        taiko_proto::tls::SERVER_HOST
    );
    drop(server);
    assert!(!client.join().unwrap(), "no handshake without a server");
}

// ---------------------------------------------------------------------------------------------
// A scripted room.

/// A room server on this machine that records what the client sends and sends what the test
/// tells it to. It answers pings itself with its clock equal to the client's.
pub struct FakeRoom {
    pub addr: String,
    got: Arc<Mutex<Vec<ClientMsg>>>,
    out: Arc<Mutex<Option<std::net::TcpStream>>>,
    last_ping: Arc<Mutex<f64>>,
}

impl FakeRoom {
    pub fn new() -> FakeRoom {
        Self::with_online_event(None)
    }

    fn with_online_event(event: Option<u32>) -> FakeRoom {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let got = Arc::new(Mutex::new(Vec::new()));
        let out: Arc<Mutex<Option<std::net::TcpStream>>> = Arc::new(Mutex::new(None));
        let last_ping = Arc::new(Mutex::new(0.0));
        let (g, o, p) = (got.clone(), out.clone(), last_ping.clone());
        std::thread::spawn(move || {
            let (reader, out) = loop {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let mut out = stream.try_clone().unwrap();
                let mut reader = std::io::BufReader::new(stream);
                if let Some(room) = event {
                    let line = online::read_line(&mut reader).unwrap();
                    let envelope = serde_json::from_str::<Envelope>(&line).unwrap();
                    if !matches!(envelope.request, Request::JoinLastMan { room: joined, .. } if joined == room)
                    {
                        let _ = online::write_line(
                            &mut out,
                            &Reply::Error("no account services here".into()),
                        );
                        continue;
                    }
                    online::write_line(
                        &mut out,
                        &Reply::Joined {
                            room,
                            title: "The Last Man".into(),
                            host_token: None,
                        },
                    )
                    .unwrap();
                }
                break (reader, out);
            };
            drop(listener);
            *o.lock().unwrap() = Some(out);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                let Ok(msg) = serde_json::from_str::<ClientMsg>(&line) else {
                    continue;
                };
                if let ClientMsg::Ping { t } = msg {
                    *p.lock().unwrap() = t;
                    send_to(&o, &ServerMsg::Pong { t, server: t });
                    continue;
                }
                g.lock().unwrap().push(msg);
            }
        });
        FakeRoom {
            addr,
            got,
            out,
            last_ping,
        }
    }

    pub fn send(&self, msg: &ServerMsg) {
        let until = Instant::now() + Duration::from_secs(5);
        while self.out.lock().unwrap().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        send_to(&self.out, msg);
    }

    /// Everything the client has sent so far (pings left out).
    pub fn received(&self) -> Vec<String> {
        self.got
            .lock()
            .unwrap()
            .iter()
            .map(|m| serde_json::to_string(m).unwrap())
            .collect()
    }

    /// The client's clock (ms since it connected) at its last ping: the room's clock too.
    pub fn clock(&self) -> f64 {
        *self.last_ping.lock().unwrap()
    }

    /// Waits until the client has sent something matching `what`.
    pub fn wait_for_msg(&self, what: impl Fn(&ClientMsg) -> bool) -> bool {
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if self.got.lock().unwrap().iter().any(&what) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    pub fn close(&self) {
        if let Some(s) = self.out.lock().unwrap().take() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }
}

fn send_to(out: &Mutex<Option<std::net::TcpStream>>, msg: &ServerMsg) {
    if let Some(s) = out.lock().unwrap().as_mut() {
        let mut line = serde_json::to_string(msg).unwrap();
        line.push('\n');
        let _ = s.write_all(line.as_bytes());
    }
}

/// Draws frames (the client reads the room in them) until the room got a message matching `what`.
fn pump(
    s: &mut State,
    now: &mut Instant,
    room: &FakeRoom,
    what: impl Fn(&ClientMsg) -> bool,
) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if room.got.lock().unwrap().iter().any(&what) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
        *now += Duration::from_millis(16);
        frame(s, *now);
    }
    false
}

/// The kind of a client message (its JSON key), for logs that don't depend on timing.
fn kind(json: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    match v {
        serde_json::Value::String(s) => s,
        serde_json::Value::Object(m) => m.keys().next().cloned().unwrap_or_default(),
        _ => "?".into(),
    }
}

/// The kinds in order, repeats of one kind in a row shown once. Live and Inputs are left out:
/// the client batches them on a real-time timer (every 100 ms), so how many go out during a
/// test depends on how fast the machine runs it.
fn kinds(msgs: &[String]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for m in msgs {
        let k = kind(m);
        if k == "Live" || k == "Inputs" {
            continue;
        }
        if v.last() != Some(&k) {
            v.push(k);
        }
    }
    v
}

#[test]
fn the_client_says_hello_and_keeps_its_clock_with_the_room() {
    let room = FakeRoom::new();
    let mut client =
        net::Client::connect_with(&room.addr, "me", Some(42), Some("pw".into())).unwrap();
    assert!(room.wait_for_msg(|m| matches!(m, ClientMsg::Hello { .. })));
    assert_eq!(
        room.received()[0],
        serde_json::to_string(&ClientMsg::Hello {
            name: "me".into(),
            protocol: net::PROTOCOL,
            host_token: Some(42),
            password: Some("pw".into()),
        })
        .unwrap()
    );
    room.send(&ServerMsg::Welcome { id: 7 });
    let until = Instant::now() + Duration::from_secs(5);
    let mut seen = Vec::new();
    while client.id.is_none() && Instant::now() < until {
        seen.extend(client.poll());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(client.id, Some(7), "Welcome gives the client its id");
    assert!(
        seen.iter().all(|m| !matches!(m, ServerMsg::Pong { .. })),
        "pongs stay inside"
    );
    // The room's clock is the client's (see FakeRoom): its times map to local instants as sent.
    let t = room.clock() + 1000.0;
    let at = client.local_instant(t);
    let now = client.local_instant(room.clock());
    let diff = at.duration_since(now).as_secs_f64() * 1000.0;
    assert!(
        (diff - 1000.0).abs() < 50.0,
        "1 s on the room's clock is 1 s here ({diff} ms)"
    );
    // A round that started before we connected (rejoining as a ghost) is that far back here
    // too, not at our connection.
    let started = client.local_instant(room.clock() - 30_000.0);
    let ago = now.duration_since(started).as_secs_f64() * 1000.0;
    assert!(
        (ago - 30_000.0).abs() < 50.0,
        "30 s before the connection is 30 s ago ({ago} ms)"
    );
    // The room going away is reported as a message, not a hang.
    room.close();
    let until = Instant::now() + Duration::from_secs(5);
    let mut gone = false;
    while !gone && Instant::now() < until {
        gone = client
            .poll()
            .iter()
            .any(|m| matches!(m, ServerMsg::Disconnected(_)));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(gone, "a dropped room reads as Disconnected");
}

/// A client on song select with `chart` in its library, joined to `room` as player 2.
fn guest(tag: &str, chart: maps::Chart, room: &FakeRoom) -> (State, Songs, Instant) {
    let songs = Songs::new(tag, &[chart]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    s.mp = Some(multiplayer::joined(client, "regression room"));
    s.scene = crate::screens::lobby::Lobby::scene();
    room.send(&ServerMsg::Welcome { id: 2 });
    now += Duration::from_millis(16);
    frame(&mut s, now);
    (s, songs, now)
}

fn lobby_map(s: &State) -> net::MapInfo {
    entry_map(&s.library[0])
}

fn entry_map(e: &Entry) -> net::MapInfo {
    net::MapInfo {
        hash: e.hash(),
        artist: e.meta.artist.clone(),
        title: e.meta.title.clone(),
        version: e.meta.version.clone(),
        rate: 1.0,
        from: None,
        set_id: None,
        mods: Vec::new(),
        multiverse: None,
        shapeshift: None,
        seed: None,
        defense: None,
        stats: None,
        host_mods: false,
        freestyle: false,
    }
}

fn room_msg(map: Option<net::MapInfo>, in_match: bool) -> ServerMsg {
    ServerMsg::Room {
        players: vec![player(1, "host", true), player(2, "me", false)],
        map,
        in_match,
        mapguessr: false,
        common: None,
        team: None,
        locked: false,
        slots: 16,
    }
}

#[test]
fn a_guest_plays_a_whole_match() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-match", maps::basics(), &room);
    let mut log = String::new();
    let map = lobby_map(&s);
    // The lobby picks our map: we say we have it.
    room.send(&room_msg(Some(map.clone()), false));
    assert!(
        pump(&mut s, &mut now, &room, |m| matches!(
            m,
            ClientMsg::HasMap(true)
        )),
        "HasMap(true)"
    );
    wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map.is_some())
    });
    let _ = writeln!(
        log,
        "lobby: {} have_map {}",
        scene_name(&s),
        s.mp.as_ref().unwrap().have_map
    );
    // The match: load, say so, start when the room says.
    room.send(&ServerMsg::Prepare(map.clone()));
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpWait"));
    let _ = writeln!(log, "prepare: {}", scene_name(&s));
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Loaded(true)
    )));
    room.send(&ServerMsg::Start {
        at: room.clock() + 200.0,
    });
    assert!(
        wait_for(&mut s, &mut now, |s| scene_name(s) == "MpPlay"),
        "the match starts"
    );
    let _ = writeln!(log, "start: {}", scene_name(&s));
    // Play it with the keyboard.
    let beatmap = harness::game(&s).unwrap().map().clone();
    let presses = maps::presses(&beatmap, Player::Perfect);
    let keys = s.cfg.keys;
    let mut next = 0;
    while harness::game(&s).is_some() {
        let horizon = now + Duration::from_millis(4);
        while let Some(&(t, k)) = presses.get(next) {
            let at = instant_of(&s, now, t);
            if at > horizon {
                break;
            }
            press(&mut s, keys[k as usize], at.max(now));
            next += 1;
        }
        now = horizon;
        frame(&mut s, now);
    }
    let _ = writeln!(log, "after the map: {}", scene_name(&s));
    assert!(
        pump(&mut s, &mut now, &room, |m| matches!(
            m,
            ClientMsg::Finished(_)
        )),
        "Finished is sent"
    );
    let finished = room
        .received()
        .into_iter()
        .find(|m| kind(m) == "Finished")
        .unwrap();
    let Ok(ClientMsg::Finished(f)) = serde_json::from_str(&finished) else {
        panic!("not a Finished message: {finished}");
    };
    // Rounded: press instants turn into map times with sub-nanosecond noise.
    let _ = writeln!(
        log,
        "finished: score {} acc {} max combo {} great {} ok {} miss {} ur {} quit {}",
        f.score,
        super::snapshot::num(f.accuracy, 4),
        f.max_combo,
        f.great,
        f.ok,
        f.miss,
        super::snapshot::num(f.ur, 2),
        f.quit
    );
    // The room's results.
    room.send(&ServerMsg::Results(vec![
        player(1, "host", true),
        player(2, "me", false),
    ]));
    wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.results.is_some())
    });
    let _ = writeln!(log, "results: {}", scene_name(&s));
    let _ = writeln!(log, "client sent: {}", kinds(&room.received()).join(" "));
    assert_snapshot("network-guest-match", &log);
}

/// The lobby calls a player back (a sound, and the taskbar while the game is in the background):
/// a guest once everyone else is ready and waits only for them, the host once every other player
/// is ready, everyone in a match as it starts. Once each time it changes, and not when turned off.
#[test]
fn the_lobby_calls_a_player_back_when_everyone_waits_and_as_the_match_starts() {
    use crate::multiplayer::LobbyCall;
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-call", maps::basics(), &room);
    s.focused = false;
    let map = lobby_map(&s);
    let lobby = |me_ready: bool, me_host: bool| {
        let mut me = player(2, "me", me_host);
        me.ready = me_ready;
        ServerMsg::Room {
            players: vec![player(1, "host", !me_host), me],
            map: Some(map.clone()),
            in_match: false,
            mapguessr: false,
            common: None,
            team: None,
            locked: false,
            slots: 16,
        }
    };
    let call = |s: &State| s.mp.as_ref().and_then(|m| m.called);
    // Sends `msg`, and a chat line after it to know when it's been taken.
    let mut lines = 0;
    let mut send = |s: &mut State, now: &mut Instant, msg: ServerMsg| {
        room.send(&msg);
        room.send(&ServerMsg::Chat {
            from: "host".into(),
            text: "-".into(),
        });
        lines += 1;
        assert!(wait_for(s, now, |s| s
            .mp
            .as_ref()
            .is_some_and(|m| m.chat.len() == lines)));
    };

    send(&mut s, &mut now, lobby(false, false));
    assert_eq!(call(&s), Some(LobbyCall::WaitingForYou));
    assert!(std::mem::take(&mut s.want_attention), "the taskbar flashes");
    send(&mut s, &mut now, lobby(false, false));
    assert!(!s.want_attention, "not called again for the same");

    send(&mut s, &mut now, lobby(true, false));
    assert_eq!(call(&s), None, "ready: nothing to call for");
    send(&mut s, &mut now, lobby(false, true));
    assert_eq!(call(&s), Some(LobbyCall::AllReady), "the host, to start");
    assert!(std::mem::take(&mut s.want_attention));

    s.focused = true;
    send(&mut s, &mut now, lobby(true, false));
    send(&mut s, &mut now, lobby(false, false));
    assert_eq!(call(&s), Some(LobbyCall::WaitingForYou));
    assert!(!s.want_attention, "in the foreground: the sound only");

    s.focused = false;
    s.cfg.lobby_alerts = false;
    send(&mut s, &mut now, lobby(true, false));
    send(&mut s, &mut now, lobby(false, false));
    assert!(!s.want_attention, "turned off");

    s.cfg.lobby_alerts = true;
    room.send(&ServerMsg::Prepare(map.clone()));
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Loaded(true)
    )));
    assert!(s.want_attention, "the match starts");
}

#[test]
fn the_lobby_follows_the_room() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-lobby", maps::basics(), &room);
    let mut log = String::new();
    // A map we don't have.
    let mut other = lobby_map(&s);
    other.hash ^= 1;
    room.send(&room_msg(Some(other.clone()), false));
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::HasMap(false)
    )));
    wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map.is_some())
    });
    let _ = writeln!(
        log,
        "unknown map: have_map {}",
        s.mp.as_ref().unwrap().have_map
    );
    // Preparing a match on it: we can't load it.
    room.send(&ServerMsg::Prepare(other));
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Loaded(false)
    )));
    let _ = writeln!(log, "prepare without the map: {}", scene_name(&s));
    // Chat, filtered.
    room.send(&ServerMsg::Chat {
        from: "host".into(),
        text: "what the fuck".into(),
    });
    wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| !m.chat.is_empty())
    });
    let mp = s.mp.as_ref().unwrap();
    let _ = writeln!(log, "chat: {:?} unread {}", mp.chat, mp.chat_unread);
    // Skip votes.
    room.send(&ServerMsg::SkipVotes { votes: 1, of: 2 });
    wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.skip_votes.is_some())
    });
    let _ = writeln!(log, "skip votes: {:?}", s.mp.as_ref().unwrap().skip_votes);
    // Typing in the lobby chat sends a line.
    press(&mut s, KeyCode::KeyT, now);
    type_text(&mut s, "hi all", now);
    press(&mut s, KeyCode::Enter, now);
    let sent = pump(
        &mut s,
        &mut now,
        &room,
        |m| matches!(m, ClientMsg::Chat(t) if t == "hi all"),
    );
    let _ = writeln!(log, "typed chat sent: {sent}");
    // Turned away: back to the multiplayer menu with the reason.
    room.send(&ServerMsg::Rejected("the room is full".into()));
    wait_for(&mut s, &mut now, |s| s.mp.is_none());
    let _ = writeln!(log, "rejected: {} status {:?}", scene_name(&s), s.mp_status);
    let _ = writeln!(log, "client sent: {}", kinds(&room.received()).join(" "));
    assert_snapshot("network-lobby", &log);
}

/// The lobby's chat on screen is read: lines that come while the lobby shows don't light the
/// friends tab, nor do our own lines; ones that come while away do, until the lobby is back.
#[test]
fn lobby_chat_seen_in_the_lobby_or_written_by_us_is_not_unread() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-chat-unread", maps::basics(), &room);
    room.send(&room_msg(Some(lobby_map(&s)), false));
    wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map.is_some())
    });
    let lines = |s: &State| s.mp.as_ref().map_or(0, |m| m.chat.len());
    let unread = |s: &State| s.mp.as_ref().map_or(0, |m| m.chat_unread);
    let say = |from: &str, text: &str| {
        room.send(&ServerMsg::Chat {
            from: from.into(),
            text: text.into(),
        })
    };
    say("host", "hi");
    assert!(wait_for(&mut s, &mut now, |s| lines(s) == 1));
    frame(&mut s, now);
    assert_eq!(unread(&s), 0, "read in the lobby's chat");

    // Away, picking a map in song select.
    s.picking_lobby_map = true;
    s.show_select();
    say("host", "pick oni");
    assert!(wait_for(&mut s, &mut now, |s| lines(s) == 2));
    assert_eq!(unread(&s), 1, "came while away");
    say("me", "ok");
    assert!(wait_for(&mut s, &mut now, |s| lines(s) == 3));
    assert_eq!(unread(&s), 1, "our own line isn't unread");

    s.scene = crate::screens::lobby::Lobby::scene();
    now += Duration::from_millis(16);
    frame(&mut s, now);
    assert_eq!(unread(&s), 0, "read once the lobby is back");
}

/// Reading `# lobby chat` in the F9 sidebar while away from the lobby (or typing in the lobby
/// chat box) never flashes an unread badge on the frame a line arrives.
#[test]
fn lobby_chat_open_in_sidebar_while_away_does_not_flash_unread() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-chat-sidebar-unread", maps::basics(), &room);
    s.mp_menu.account = Some("me".into());
    room.send(&room_msg(Some(lobby_map(&s)), false));
    wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map.is_some())
    });
    let lines = |s: &State| s.mp.as_ref().map_or(0, |m| m.chat.len());
    let unread = |s: &State| s.mp.as_ref().map_or(0, |m| m.chat_unread);
    let say = |from: &str, text: &str| {
        room.send(&ServerMsg::Chat {
            from: from.into(),
            text: text.into(),
        })
    };

    // Send a message through the lobby CHAT panel and receive its echo.
    s.key(KeyCode::KeyT, false, None, now, None);
    for ch in "hello".chars() {
        let t = ch.to_string();
        s.key(KeyCode::KeyA, false, Some(&t), now, None);
    }
    s.key(KeyCode::Enter, false, None, now, None);
    say("me", "hello");
    assert!(wait_for(&mut s, &mut now, |s| lines(s) == 1));
    assert_eq!(unread(&s), 0, "own line echoed in the lobby isn't unread");

    // Away in song select, reading `# lobby chat` in the F9 sidebar.
    s.picking_lobby_map = true;
    s.show_select();
    s.key(KeyCode::F9, false, None, now, None);
    s.key(KeyCode::ArrowDown, false, None, now, None);
    s.key(KeyCode::Enter, false, None, now, None);
    assert!(s.social.open);
    assert_eq!(s.social.row(true), crate::social::Row::Lobby);
    assert!(s.social.in_conversation(true));

    // A line from another player arrives while `# lobby chat` is open: unread must stay 0 on
    // the very frame it arrives (no 1-frame badge flash before the next frame's `poll_social`).
    say("host", "ready?");
    assert!(wait_for(&mut s, &mut now, |s| lines(s) == 2));
    assert_eq!(
        unread(&s),
        0,
        "already reading # lobby chat in the F9 sidebar"
    );

    // Case-insensitive own-name check while away and sidebar closed.
    s.key(KeyCode::F9, false, None, now, None);
    assert!(!s.social.open);
    say("ME", "omw");
    assert!(wait_for(&mut s, &mut now, |s| lines(s) == 3));
    assert_eq!(unread(&s), 0, "own line with different casing isn't unread");
}

/// A chat line longer than the lobby's chat box wraps onto the lines under it: every word of it
/// is on screen, none of it cut off with "...".
#[test]
fn a_long_lobby_chat_line_shows_whole() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-chat-wrap", maps::basics(), &room);
    room.send(&room_msg(Some(lobby_map(&s)), false));
    wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map.is_some())
    });
    let line = "YO 2nd time this has happened to me in a row, the map just skipped to the end";
    room.send(&ServerMsg::Chat {
        from: "RubyDear".into(),
        text: line.into(),
    });
    wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| !m.chat.is_empty())
    });
    let c = frame(&mut s, now);
    let rows: Vec<&str> = c
        .texts
        .iter()
        .map(|(_, t)| t.as_str())
        .skip_while(|t| !t.starts_with(": YO"))
        .collect();
    assert!(!rows.is_empty(), "the chat line is drawn");
    let mut words = line.split_whitespace();
    for row in &rows {
        for w in row.trim_start_matches(": ").split_whitespace() {
            if words.clone().next() == Some(w) {
                words.next();
            }
        }
    }
    assert_eq!(words.next(), None, "every word shows, in order: {rows:?}");
    assert!(
        rows.iter().all(|r| !r.contains("...")),
        "nothing cut: {rows:?}"
    );
}

#[test]
fn a_dropped_connection_mid_match_goes_back_to_the_menu() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-drop", maps::basics(), &room);
    let map = lobby_map(&s);
    room.send(&room_msg(Some(map.clone()), false));
    room.send(&ServerMsg::Prepare(map));
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpWait"));
    room.close();
    assert!(
        wait_for(&mut s, &mut now, |s| scene_name(s) == "MpMenu"),
        "a lost room ends the match: {}",
        scene_name(&s)
    );
    assert!(s.mp.is_none());
    assert!(!s.mp_status.is_empty(), "and says why");
}

/// A scripted mapping server for one game: answers `JoinMapping` for session 9 with a guest
/// difficulty for player 2, the set's music, the snapshot and an op after it; then reads the
/// game's lines until its first edit, and ends the session. Other connections (the account
/// check, the social connection) are dropped. Hands back the game's lines.
fn scripted_mapping_server(
    listener: std::net::TcpListener,
    music: Vec<u8>,
) -> std::thread::JoinHandle<Vec<mapping::MapUp>> {
    use crate::editor::collab::{connect::sha256_hex, host_snapshot};
    use base64::Engine as _;
    std::thread::spawn(move || {
        loop {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let Ok(first) = online::read_line(&mut reader) else {
                continue;
            };
            let Ok(env) = serde_json::from_str::<Envelope>(&first) else {
                continue;
            };
            let Request::JoinMapping { session: 9, .. } = env.request else {
                continue;
            };
            let send = |out: &mut std::net::TcpStream, d: mapping::MapDown| {
                online::write_line(out, &d).unwrap();
            };
            online::write_line(
                &mut out,
                &Reply::Mapping {
                    session: 9,
                    epoch: 2,
                    me: 2,
                    needs: Vec::new(),
                    done: 0,
                },
            )
            .unwrap();
            let mut state = mapping_state();
            state.participants.push(mapping::Participant {
                id: 2,
                name: "anna".into(),
                role: mapping::Role::Mapper,
                colour: 0x5CC8F2,
                online: true,
            });
            state.documents.push(mapping::Document {
                diff: 1,
                name: "Anna's Inner".into(),
                owner: Some(2),
                parts: Vec::new(),
                locked: false,
                accepted: false,
            });
            state.documents[0].owner = None;
            state.documents[0].parts.clear();
            state.assets = vec![mapping::AssetRef {
                name: "audio.mp3".into(),
                sha256: sha256_hex(&music),
                size: music.len() as u64,
            }];
            send(&mut out, mapping::MapDown::State(state));
            let charts = vec![
                (
                    "Oni".to_string(),
                    crate::editor::chart::tests::MAP.to_string(),
                ),
                (
                    "Anna's Inner".to_string(),
                    crate::editor::chart::tests::MAP.replace("Oni", "Anna's Inner"),
                ),
            ];
            let snapshot = host_snapshot(&charts).unwrap();
            for up in mapping::snapshot_lines(4, &snapshot) {
                let mapping::MapUp::Snapshot {
                    seq,
                    part,
                    parts,
                    data,
                } = up
                else {
                    unreachable!()
                };
                send(
                    &mut out,
                    mapping::MapDown::Snapshot {
                        seq,
                        part,
                        parts,
                        data,
                    },
                );
            }
            // The host put a note in our difficulty just after the snapshot.
            send(
                &mut out,
                mapping::MapDown::Op(mapping::Sequenced {
                    seq: 5,
                    author: 1,
                    epoch: 1,
                    client_seq: 7,
                    diff: Some(1),
                    op: mapping::MapOp::InsertObjects(vec![mapping::Obj {
                        id: (1 << mapping::EPOCH_SHIFT) | 50,
                        line: "256,192,7000,1,0,0:0:0:0:".into(),
                        fake: false,
                        group: None,
                    }]),
                }),
            );
            let mut seen = Vec::new();
            loop {
                let line = online::read_line(&mut reader).unwrap();
                let up: mapping::MapUp = serde_json::from_str(&line).unwrap();
                match &up {
                    // As the real server: one piece for each ask.
                    mapping::MapUp::GetAsset { sha256, offset } => {
                        let from = (*offset as usize).min(music.len());
                        let to = (from + mapping::ASSET_PIECE).min(music.len());
                        send(
                            &mut out,
                            mapping::MapDown::AssetPart {
                                sha256: sha256.clone(),
                                offset: *offset,
                                total: music.len() as u64,
                                data: base64::engine::general_purpose::STANDARD
                                    .encode(&music[from..to]),
                            },
                        );
                    }
                    mapping::MapUp::Op { .. } => {
                        seen.push(up);
                        send(
                            &mut out,
                            mapping::MapDown::Closed("the host ended it".into()),
                        );
                        return seen;
                    }
                    _ => {}
                }
                seen.push(up);
            }
        }
    })
}

/// An invite to a mapping session, accepted on its card in the host's conversation: the game
/// fetches the set's music piece by piece and the snapshot
/// from a scripted server, opens the editor on the difficulty given to it with the op that
/// followed the snapshot, sends its own edit, and edits alone again when the session ends.
/// The social connection declares `mapping/1` from its own reply, even while the account check
/// started with it is still out: a game that waited for that check never declared it, and the
/// server sent its invites as a plain notice with nothing to join from.
#[test]
fn the_social_link_declares_mapping_before_the_account_check_answers() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel::<Up>();
    std::thread::spawn(move || {
        // The account checks, held open and never answered.
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let Ok(first) = online::read_line(&mut reader) else {
                continue;
            };
            let Ok(env) = serde_json::from_str::<Envelope>(&first) else {
                continue;
            };
            match env.request {
                Request::Connect { .. } => {
                    online::write_line(
                        &mut out,
                        &Reply::Account {
                            name: "me".into(),
                            token: "t".into(),
                            nominator: false,
                            admin: false,
                            email: Some(true),
                            features: vec![mapping::FEATURE.into()],
                            terms: 0,
                            server: None,
                        },
                    )
                    .unwrap();
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        while let Ok(line) = online::read_line(&mut reader) {
                            if let Ok(up) = serde_json::from_str::<Up>(&line) {
                                let _ = tx.send(up);
                            }
                        }
                    });
                    held.push(out);
                }
                _ => held.push(out),
            }
        }
    });
    let mut cfg = harness::config();
    cfg.online_server = format!("127.0.0.1:{port}");
    cfg.online_user = "me".into();
    cfg.online_token = "t".into();
    let mut s = state_with(cfg, Vec::new());
    let mut now = Instant::now();
    assert!(!s.mapping_sessions, "nothing heard from the server yet");
    assert!(
        wait_for(&mut s, &mut now, |s| s.social.connected),
        "the social link connects"
    );
    assert!(
        s.mp_menu.account_request.is_some(),
        "the account check is still out"
    );
    assert!(s.mapping_sessions, "the social reply's features count");
    let until = Instant::now() + Duration::from_secs(10);
    let mut declared = false;
    while !declared && Instant::now() < until {
        frame(&mut s, now);
        now += Duration::from_millis(16);
        if let Ok(up) = rx.recv_timeout(Duration::from_millis(50)) {
            declared = matches!(up, Up::Features(ref f) if f == &[mapping::FEATURE.to_string()]);
        }
    }
    assert!(declared, "the game declares mapping/1 on the social link");
}

#[test]
fn an_invited_player_joins_a_mapping_session_and_edits_in_it() {
    join_and_edit_a_mapping_session(false);
}

#[test]
fn a_mapping_guest_keeps_the_previous_asset_in_a_legacy_folder() {
    join_and_edit_a_mapping_session(true);
}

fn join_and_edit_a_mapping_session(existing_legacy_set: bool) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // Music longer than one piece, as any song is.
    let music: Vec<u8> = (0..mapping::ASSET_PIECE as u32 * 2 + 5000)
        .map(|i| (i % 253) as u8)
        .collect();
    let server = scripted_mapping_server(listener, music.clone());
    let songs = Songs::new("mapping-join", &[]);
    std::fs::create_dir_all(&songs.dir).unwrap();
    let mut cfg = harness::config();
    cfg.online_server = format!("127.0.0.1:{port}");
    let mut s = state_with(cfg, Vec::new());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    s.songs_dir = songs.dir.clone();
    // A guest's copy goes into taiko.rs's own folder, not osu!'s.
    let custom = songs.dir.with_file_name(format!(
        "{}-custom",
        songs.dir.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&custom);
    s.set_custom_dir(custom.clone());
    s.cfg.online_token = "t".into();
    let legacy = songs.dir.join("1 Artist - Song");
    let folder = if existing_legacy_set {
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("audio.mp3"), b"local arrangement").unwrap();
        std::fs::write(legacy.join("audio.mp3.replaced"), b"older arrangement").unwrap();
        legacy.clone()
    } else {
        custom.join("1 Artist - Song")
    };

    // A server without the feature: the invite (were it sent) leads nowhere.
    s.join_mapping(9);
    assert!(s.mapping_join.is_none(), "nothing asked of a legacy server");
    assert!(s.social_features().is_empty());

    s.mapping_sessions = true;
    assert_eq!(s.social_features(), vec![mapping::FEATURE.to_string()]);
    s.social_down(Down::MappingInvite {
        from: "host".into(),
        session: 9,
        title: "Artist - Song".into(),
        mode: mapping::Mode::Guest,
    });
    // The invite is a card in the conversation with the host (and a notification that opens
    // that conversation); accepting it there joins.
    let note = s
        .social
        .notes
        .iter()
        .position(|n| n.action == social::NoteAction::Chat("host".into()))
        .expect("a notification of the invite");
    assert!(s.social.notes[note].title.contains("host"));
    let line = s.social.chats["host"].last().unwrap().text.clone();
    assert_eq!(line, social::invite_line(9));
    assert!(matches!(
        s.social.card_of(&line),
        Some(social::Card::Invite(9, ref i)) if i.title == "Artist - Song"
            && i.mode == mapping::Mode::Guest
            && i.state == social::InviteState::Open
    ));
    assert_eq!(s.social.unread.get("host"), Some(&1));
    s.click(crate::hit::Hit::MappingInvite(9, true), None);
    assert!(s.mapping_join.is_some(), "joining");
    assert_eq!(s.social.invites[&9].state, social::InviteState::Joined);
    s.click(crate::hit::Hit::MappingInvite(9, true), None);
    let joined = |s: &State| {
        s.scene
            .screen_as::<MapEditor>()
            .is_some_and(|e| e.view.collab.is_some())
    };
    assert!(
        wait_for(&mut s, &mut now, joined),
        "the editor opens on the session"
    );
    assert_eq!(std::fs::read(folder.join("audio.mp3")).unwrap(), music);
    {
        let view = &mut s.scene.screen_mut::<MapEditor>().unwrap().view;
        assert_eq!(
            view.ed.path,
            folder.join("Song [Anna's Inner].osu"),
            "the guest difficulty given to us"
        );
        assert!(
            view.ed.chart.objects.iter().any(|o| o.time == 7000.0),
            "the op after the snapshot"
        );
        // The session panel opens on joining, under its menu-bar button, and says what we map.
        assert!(view.session_panel_open());
        assert_eq!(
            view.collab.as_ref().unwrap().rights(),
            crate::editor::collab::session::Rights::Diff
        );
        view.ed.place_hit(8000.0, false).unwrap();
    }
    let alone = |s: &State| {
        s.scene
            .screen_as::<MapEditor>()
            .is_some_and(|e| e.view.collab.is_none())
    };
    assert!(wait_for(&mut s, &mut now, alone), "the session ends");
    let seen = server.join().unwrap();
    assert!(
        seen.iter().any(|u| matches!(
            u,
            mapping::MapUp::Op {
                client_seq: 1,
                diff: Some(1),
                ..
            }
        )),
        "our edit went out: {seen:?}"
    );
    let view = &s.scene.screen_as::<MapEditor>().unwrap().view;
    assert!(view.ed.chart.objects.iter().any(|o| o.time == 8000.0));
    assert!(view.link.is_none() && view.relink.is_none());
    if existing_legacy_set {
        assert_eq!(
            std::fs::read(folder.join("audio.mp3.replaced")).unwrap(),
            b"older arrangement"
        );
        assert_eq!(
            std::fs::read(folder.join("audio.mp3.replaced.2")).unwrap(),
            b"local arrangement"
        );
        assert!(!custom.exists());
    } else {
        assert!(!legacy.exists());
    }
    let _ = std::fs::remove_dir_all(&custom);
}

/// Sessions live in the server's memory: after a restart, a resume is refused, and the link
/// says so (the game then ends the session instead of trying again).
#[test]
fn a_resume_the_server_refuses_is_reported_as_refused() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let mut out = stream;
        let first = online::read_line(&mut reader).unwrap();
        let env: Envelope = serde_json::from_str(&first).unwrap();
        assert!(matches!(
            env.request,
            Request::ResumeMapping {
                session: 9,
                epoch: 2,
                last_seq: 40,
                ..
            }
        ));
        online::write_line(&mut out, &Reply::Error("no such session".into())).unwrap();
    });
    let link = mapping::Link::start(
        format!("127.0.0.1:{port}"),
        Request::ResumeMapping {
            token: "t".into(),
            session: 9,
            epoch: 2,
            last_seq: 40,
        },
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    while events.is_empty() && Instant::now() < deadline {
        events.extend(link.poll());
        std::thread::yield_now();
    }
    server.join().unwrap();
    assert!(
        matches!(&events[..], [mapping::LinkEvent::Refused(why)] if why == "no such session"),
        "{events:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// The server being updated under the social link.

/// A social server that lists `moving/1`. Once the game declared it on the first connection,
/// the server is updated: it closes that connection, after `Down::Moving` when `says_moving`.
/// Returns its address and how many social connections it took.
fn updated_social_server(says_moving: bool) -> (String, Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let connects = Arc::new(AtomicUsize::new(0));
    let counted = connects.clone();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let Ok(line) = online::read_line(&mut reader) else {
                continue;
            };
            if !matches!(
                serde_json::from_str::<Envelope>(&line).map(|env| env.request),
                Ok(Request::Connect { .. })
            ) {
                held.push(out);
                continue;
            }
            let _ = online::write_line(
                &mut out,
                &Reply::Account {
                    name: "me".into(),
                    token: "t".into(),
                    nominator: false,
                    admin: false,
                    email: Some(true),
                    features: vec![online::MOVING_FEATURE.into()],
                    terms: 0,
                    server: None,
                },
            );
            if counted.fetch_add(1, Ordering::SeqCst) > 0 {
                held.push(out);
                continue;
            }
            // The first connection: wait for the game's features, then move it.
            while let Ok(line) = online::read_line(&mut reader) {
                if let Ok(Up::Features(features)) = serde_json::from_str::<Up>(&line) {
                    assert!(
                        features.iter().any(|f| f == online::MOVING_FEATURE),
                        "the game declares moving/1: {features:?}"
                    );
                    break;
                }
            }
            if says_moving {
                let _ = online::write_line(&mut out, &Down::Moving);
            }
            let _ = out.shutdown(std::net::Shutdown::Both);
        }
    });
    (address, connects)
}

/// Runs the game against an updated social server until its link is back on a second
/// connection. Returns whether the red "offline" note showed on the way, and how long the
/// move took.
fn moved_social_link(says_moving: bool) -> (bool, Duration) {
    let (server, connects) = updated_social_server(says_moving);
    let mut cfg = harness::config();
    cfg.online_server = server;
    cfg.online_user = "me".into();
    cfg.online_token = "t".into();
    let mut s = state_with(cfg, Vec::new());
    let mut now = Instant::now();
    assert!(
        wait_for(&mut s, &mut now, |s| s.social.connected),
        "the social link connects"
    );
    let started = Instant::now();
    let mut offline = false;
    let back = wait_for(&mut s, &mut now, |s| {
        offline |= s.social.notes.iter().any(|note| note.title == "offline");
        connects.load(Ordering::SeqCst) >= 2 && s.social.connected
    });
    assert!(back, "the social link reconnects");
    (offline, started.elapsed())
}

#[test]
fn a_server_update_moves_the_social_link_without_calling_it_lost() {
    let (offline, took) = moved_social_link(true);
    assert!(!offline, "no offline note for a move the server announced");
    assert!(
        took < Duration::from_secs(2),
        "reconnects at once, took {took:?}"
    );
    // The same close without the announcement is a lost connection, as before.
    let (offline, _) = moved_social_link(false);
    assert!(offline, "an unannounced close still shows the offline note");
}

// ---------------------------------------------------------------------------------------------
// The server moving to another address.

/// A server that answers every account check for `name` (with `moved_to` as where it says it
/// is now), and holds every other connection open unanswered. Its address, and how many
/// account checks it got.
fn account_server(name: &str, moved_to: Option<String>) -> (String, Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let checks = Arc::new(AtomicUsize::new(0));
    let counted = checks.clone();
    let name = name.to_string();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let Ok(line) = online::read_line(&mut reader) else {
                continue;
            };
            match serde_json::from_str::<Envelope>(&line).map(|env| env.request) {
                Ok(Request::WhoAmI { .. }) => {
                    counted.fetch_add(1, Ordering::SeqCst);
                    let _ = online::write_line(
                        &mut out,
                        &Reply::Account {
                            name: name.clone(),
                            token: "t".into(),
                            nominator: false,
                            admin: false,
                            email: Some(true),
                            features: Vec::new(),
                            terms: 0,
                            server: moved_to.clone(),
                        },
                    );
                }
                _ => held.push(out),
            }
        }
    });
    (address, checks)
}

/// A game logged in on `server` that takes every server for ours, as it does the real ones.
fn logged_in_on(server: &str) -> State {
    let mut cfg = harness::config();
    cfg.online_server = server.into();
    cfg.online_user = "me".into();
    cfg.online_token = "t".into();
    let mut s = state_with(cfg, Vec::new());
    s.trusted_server = |_| true;
    s
}

/// The server moved: its account reply says where it is now. The game checks that address
/// answers for the same account, then makes it its server: settings, the lobby list and the
/// social connection go there from then on.
#[test]
fn the_game_follows_its_server_to_the_address_it_moved_to() {
    let (new, new_checks) = account_server("me", None);
    let (old, _) = account_server("me", Some(new.clone()));
    let mut s = logged_in_on(&old);
    let mut now = Instant::now();
    assert!(
        wait_for(&mut s, &mut now, |s| s.cfg.online_server == new),
        "the game never moved to the new address"
    );
    assert!(
        new_checks.load(Ordering::SeqCst) >= 1,
        "the new address was checked first"
    );
    assert!(s.server_move.is_idle());
    assert_eq!(s.cfg.online_user, "me", "still logged in");
}

/// A new address that doesn't answer, or answers for someone else, isn't followed: the game
/// keeps its server (and asks again at the next login).
#[test]
fn the_game_stays_when_the_new_address_doesnt_answer_for_it() {
    // Nothing listens there.
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("127.0.0.1:{}", listener.local_addr().unwrap().port())
    };
    let (stranger, stranger_checks) = account_server("someone-else", None);
    for (to, checks) in [(closed, None), (stranger, Some(stranger_checks))] {
        let (old, _) = account_server("me", Some(to));
        let mut s = logged_in_on(&old);
        let mut now = Instant::now();
        assert!(
            wait_for(&mut s, &mut now, |s| s.server_move.is_busy()),
            "the new address is checked"
        );
        assert!(
            wait_for(&mut s, &mut now, |s| s.server_move.is_idle()),
            "the check ends"
        );
        if let Some(checks) = checks {
            assert!(checks.load(Ordering::SeqCst) >= 1);
        }
        assert_eq!(s.cfg.online_server, old, "the game kept its server");
    }
}

/// Only our own servers are listened to: one that isn't (a LAN server, or anything reached
/// without our certificate) can't send the game, and its login, somewhere else.
#[test]
fn a_server_that_isnt_ours_cant_move_the_game() {
    let (new, new_checks) = account_server("me", None);
    let (old, old_checks) = account_server("me", Some(new));
    let mut s = logged_in_on(&old);
    s.trusted_server = online::is_official;
    let mut now = Instant::now();
    assert!(
        wait_for(&mut s, &mut now, |s| s.mp_menu.account_request.is_none()
            && old_checks.load(Ordering::SeqCst) >= 1),
        "the account check came back"
    );
    for _ in 0..20 {
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    assert!(s.server_move.is_idle(), "nothing was checked");
    assert_eq!(new_checks.load(Ordering::SeqCst), 0);
    assert_eq!(s.cfg.online_server, old);
}

/// The lobby map's preview (P) opens over the lobby, stays up and goes back to the lobby.
fn lobby_preview_stays(tag: &str, defense: Option<net::Defense>) {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest(tag, maps::basics(), &room);
    let mut map = lobby_map(&s);
    map.defense = defense;
    room.send(&room_msg(Some(map), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map_entry.is_some())
    }));
    press(&mut s, KeyCode::KeyP, now);
    assert_eq!(scene_name(&s), "Preview");
    for _ in 0..120 {
        now += Duration::from_millis(16);
        frame(&mut s, now);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(scene_name(&s), "Preview", "the preview stays up");
    // Past the fade between screens.
    s.scene_since = now - Duration::from_secs(5);
    press(&mut s, KeyCode::Escape, now);
    assert_eq!(scene_name(&s), "Lobby", "Esc goes back to the lobby");
    assert!(s.mp.is_some());
}

#[test]
fn the_mapguessr_host_types_the_rounds_and_right_clicks_them_down() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("guessr-rounds", maps::basics(), &room);
    room.send(&ServerMsg::Room {
        players: vec![player(2, "me", true), player(1, "guest", false)],
        map: None,
        in_match: false,
        mapguessr: true,
        common: None,
        team: None,
        locked: false,
        slots: 16,
    });
    assert!(wait_for(&mut s, &mut now, |s| {
        s.guessr.is_some() && s.mp.as_ref().is_some_and(|m| m.mapguessr && m.is_host())
    }));
    let rounds = |s: &State| s.guessr.as_ref().map(|g| g.rounds);
    assert_eq!(rounds(&s), Some(mapguessr::DEFAULT_ROUNDS));

    press(&mut s, KeyCode::Digit2, now);
    assert_eq!(rounds(&s), Some(2), "the first digit starts a new number");
    press(&mut s, KeyCode::Numpad5, now);
    assert_eq!(rounds(&s), Some(25), "the next goes on its end");
    press(&mut s, KeyCode::Digit7, now);
    assert_eq!(rounds(&s), Some(7), "past the most, a digit starts again");
    press(&mut s, KeyCode::Digit0, now);
    assert_eq!(
        rounds(&s),
        Some(7),
        "70 is past the most and 0 rounds is none: it stays 7"
    );
    press(&mut s, KeyCode::Backspace, now);
    assert_eq!(
        rounds(&s),
        Some(1),
        "Backspace takes the last digit, down to 1"
    );
    press(&mut s, KeyCode::Digit0, now);
    assert_eq!(rounds(&s), Some(10), "1 then 0 is 10");
    press(&mut s, KeyCode::BracketRight, now);
    press(&mut s, KeyCode::Digit3, now);
    assert_eq!(
        rounds(&s),
        Some(3),
        "after another key, a digit starts a new number"
    );

    // The rounds button: a left click counts up, a right click down.
    now += Duration::from_millis(16);
    frame(&mut s, now);
    let button = s
        .hits
        .iter()
        .find(|h| h.hit == crate::hit::Hit::Key(KeyCode::BracketRight))
        .map(|h| h.rect)
        .expect("the host has a rounds button");
    let k = s.window_h / crate::render::VIRTUAL_HEIGHT;
    s.mouse = (
        f64::from((button[0] + button[2] / 2.0) * k),
        f64::from((button[1] + button[3] / 2.0) * k),
    );
    s.right_button(true);
    s.right_button(false);
    assert_eq!(rounds(&s), Some(2), "a right click counts down");
    s.mouse_button(true, None);
    s.mouse_button(false, None);
    assert_eq!(rounds(&s), Some(3), "a left click counts up");
}

#[test]
fn a_lobby_map_previews_and_goes_back_to_the_lobby() {
    lobby_preview_stays("mp-preview", None);
}

#[test]
fn a_defense_lobby_map_previews_and_goes_back_to_the_lobby() {
    lobby_preview_stays("mp-preview-defense", Some(net::Defense::DEFAULT));
}

#[test]
fn the_lobby_map_picker_opens_mods_on_f1_and_picks_from_preview_play() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("lobby-picker-f1-play", maps::basics(), &room);
    room.send(&ServerMsg::Room {
        players: vec![player(2, "me", true), player(1, "guest", false)],
        map: None,
        in_match: false,
        mapguessr: false,
        common: None,
        team: None,
        locked: false,
        slots: 16,
    });
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.is_host())
    }));

    // M opens the lobby map picker; F1 opens Mods (and closes it) without leaving the picker.
    press(&mut s, KeyCode::KeyM, now);
    assert!(s.picking_lobby_map, "M opens the map picker");
    assert_eq!(scene_name(&s), "Select");

    press(&mut s, KeyCode::F1, now);
    assert!(
        s.mod_select.is_some(),
        "F1 opens mods while picking a lobby map"
    );
    assert!(s.picking_lobby_map, "opening mods stays in the map picker");
    assert_eq!(scene_name(&s), "Select");

    press(&mut s, KeyCode::F1, now);
    assert!(s.mod_select.is_none(), "F1 again closes mods");
    assert!(s.picking_lobby_map, "closing mods stays in the map picker");

    // Once the preview has loaded and a start marker is set on its timeline, clicking the
    // preview's Play button picks the map for the lobby instead of starting it solo.
    let selected = s.select.selected().expect("a map is selected");
    s.preview.prime_with_marker(&s.library, selected, 5000.0);
    now += Duration::from_millis(16);
    frame(&mut s, now);
    let (vx, vy) = s
        .preview
        .play_button_virtual()
        .expect("preview play button is shown after seeking");
    let k = s.window_h / crate::render::VIRTUAL_HEIGHT;
    s.mouse = (f64::from(vx * k), f64::from(vy * k));
    s.mouse_button(true, None);
    s.mouse_button(false, None);

    assert_eq!(
        scene_name(&s),
        "Lobby",
        "clicking Play in the preview picks the map for the lobby"
    );
    assert!(!s.picking_lobby_map);
    assert!(
        room.wait_for_msg(|m| matches!(m, ClientMsg::SelectMap(_))),
        "the picked map is sent to the lobby"
    );
}

// Downloads from the mirrors: a mirror can keep serving a set as it was before osu! updated it
// (osu.direct gave Marika - Soul Release with three empty placeholder difficulties and old Oni
// files after the set was ranked), and its description of the set can be years old (catboy.best
// still described that set as it was in 2019).

/// The .osu text of a difficulty, different for each `version` and `notes`.
fn mirror_osu(version: &str, notes: usize) -> Vec<u8> {
    let mut text =
        format!("osu file format v14\n\n[Metadata]\nVersion:{version}\n\n[HitObjects]\n");
    for i in 0..notes {
        let _ = writeln!(text, "256,192,{},1,0", 1000 + i * 250);
    }
    text.into_bytes()
}

/// An `.osz` holding `files` (name, contents).
fn mirror_osz(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// A mirror's description of a set: when osu! last changed it, and each difficulty (beatmap
/// ID, [Version], the .osu it has for it).
fn mirror_json(last_updated: &str, maps: &[(u32, &str, &[u8])]) -> Vec<u8> {
    let beatmaps: Vec<serde_json::Value> = maps
        .iter()
        .map(|(id, version, osu)| {
            serde_json::json!({
                "id": id,
                "version": version,
                "checksum": crate::download::md5_hex(osu),
            })
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "last_updated": last_updated,
        "beatmaps": beatmaps,
    }))
    .unwrap()
}

/// Mirrors on this machine: each path in `routes` answers with its body (JSON when it starts
/// with `{`, else an archive), anything else with 404; every path asked for is passed on.
fn mirror_server(
    routes: Vec<(&'static str, Vec<u8>)>,
) -> (String, std::sync::mpsc::Receiver<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            // The rest of the request's head.
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                    break;
                }
            }
            let _ = tx.send(path.clone());
            let reply = match routes.iter().find(|(p, _)| *p == path) {
                Some((_, body)) => {
                    let kind = if body.first() == Some(&b'{') {
                        "application/json"
                    } else {
                        "application/octet-stream"
                    };
                    let mut r = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .into_bytes();
                    r.extend_from_slice(body);
                    r
                }
                None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_vec(),
            };
            let _ = out.write_all(&reply);
        }
    });
    (base, rx)
}

/// The files in a set's folder: (name, contents), by name.
type SetFiles = Vec<(String, Vec<u8>)>;

/// What a download from mirrors `a` and `b` (in that order; each a description and an archive)
/// unpacks: each file in the set's folder, the paths the mirrors were asked for in order, and
/// whether any archive was left lying in the Songs folder.
fn download_from_mirrors(
    name: &str,
    a: (Vec<u8>, Vec<u8>),
    b: (Vec<u8>, Vec<u8>),
) -> (SetFiles, Vec<String>, bool) {
    let (base, asked) = mirror_server(vec![
        ("/a/s/1", a.0),
        ("/a/d/1", a.1),
        ("/b/s/1", b.0),
        ("/b/d/1", b.1),
    ]);
    let songs = std::env::temp_dir().join(format!(
        "taiko-rs-regression-mirrors-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&songs);
    let sources = [
        ("a", format!("{base}/a/d/1")),
        ("b", format!("{base}/b/d/1")),
    ];
    let mut check = crate::download::Check::new(
        vec![
            ("a", format!("{base}/a/s/1")),
            ("b", format!("{base}/b/s/1")),
        ],
        None,
    );
    let (done, total) = (
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
    );
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let folder = crate::download::fetch(
        &sources,
        "1 Marika - Soul Release",
        &songs,
        &done,
        &total,
        &cancel,
        Some(&mut check),
    )
    .unwrap();
    let mut maps: Vec<(String, Vec<u8>)> = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    maps.sort();
    let left = std::fs::read_dir(&songs)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().contains(".osz"));
    let _ = std::fs::remove_dir_all(&songs);
    (maps, asked.try_iter().collect(), left)
}

#[test]
fn a_mirror_serving_an_old_version_of_a_set_is_passed_over_for_one_with_osus() {
    let (oni, kantan) = (mirror_osu("Oni", 40), mirror_osu("Kantan", 12));
    let (old_oni, empty_kantan) = (mirror_osu("Oni", 39), mirror_osu("Kantan", 0));
    let current = [(1, "Oni", oni.as_slice()), (2, "Kantan", kantan.as_slice())];
    let (maps, asked, left) = download_from_mirrors(
        "old-archive",
        (
            mirror_json("2026-11-04T00:38:02Z", &current),
            mirror_osz(&[("oni.osu", &old_oni), ("kantan.osu", &empty_kantan)]),
        ),
        (
            mirror_json("2019-03-11T04:01:36Z", &[(1, "Oni", old_oni.as_slice())]),
            mirror_osz(&[("oni.osu", &oni), ("kantan.osu", &kantan)]),
        ),
    );
    assert_eq!(
        maps,
        vec![
            ("kantan.osu".to_string(), kantan),
            ("oni.osu".to_string(), oni)
        ],
        "the second mirror's current archive is the one unpacked"
    );
    // The first mirror's archive, its description, then every description (to be sure it's the
    // archive that's old), then the second archive.
    assert_eq!(asked, ["/a/d/1", "/a/s/1", "/a/s/1", "/b/s/1", "/b/d/1"]);
    assert!(!left, "no archive is left in the Songs folder");
}

#[test]
fn a_current_archive_from_the_first_mirror_is_taken_without_asking_the_second() {
    let oni = mirror_osu("Oni", 40);
    let (maps, asked, left) = download_from_mirrors(
        "current",
        (
            mirror_json("2026-11-04T00:38:02Z", &[(1, "Oni", oni.as_slice())]),
            mirror_osz(&[("oni.osu", &oni)]),
        ),
        (b"{}".to_vec(), Vec::new()),
    );
    assert_eq!(maps, vec![("oni.osu".to_string(), oni)]);
    assert_eq!(asked, ["/a/d/1", "/a/s/1"]);
    assert!(!left);
}

#[test]
fn an_old_description_doesnt_make_a_current_archive_look_old() {
    let (oni, old_oni) = (mirror_osu("Oni", 40), mirror_osu("Oni", 39));
    let (maps, asked, _) = download_from_mirrors(
        "old-description",
        (
            mirror_json("2019-03-11T04:01:36Z", &[(1, "Oni", old_oni.as_slice())]),
            mirror_osz(&[("oni.osu", &oni)]),
        ),
        (
            mirror_json("2026-11-04T00:38:02Z", &[(1, "Oni", oni.as_slice())]),
            mirror_osz(&[("oni.osu", &old_oni)]),
        ),
    );
    assert_eq!(maps, vec![("oni.osu".to_string(), oni)]);
    // The second mirror's archive is never downloaded.
    assert_eq!(asked, ["/a/d/1", "/a/s/1", "/a/s/1", "/b/s/1"]);
}

#[test]
fn when_no_mirror_has_the_current_version_the_closest_archive_is_unpacked() {
    let (oni, kantan) = (mirror_osu("Oni", 40), mirror_osu("Kantan", 12));
    let (old_oni, empty_kantan) = (mirror_osu("Oni", 39), mirror_osu("Kantan", 0));
    let current = [(1, "Oni", oni.as_slice()), (2, "Kantan", kantan.as_slice())];
    let (maps, asked, left) = download_from_mirrors(
        "none-current",
        (
            mirror_json("2026-11-04T00:38:02Z", &current),
            mirror_osz(&[("oni.osu", &old_oni), ("kantan.osu", &empty_kantan)]),
        ),
        (
            mirror_json("2026-11-04T00:38:02Z", &current),
            mirror_osz(&[("oni.osu", &oni), ("kantan.osu", &empty_kantan)]),
        ),
    );
    assert_eq!(
        maps,
        vec![
            ("kantan.osu".to_string(), empty_kantan),
            ("oni.osu".to_string(), oni)
        ],
        "the archive with one of osu!'s two files beats the one with none"
    );
    // Each mirror's archive is downloaded once: no loop over old archives.
    assert_eq!(
        asked.iter().filter(|p| p.contains("/d/")).count(),
        2,
        "{asked:?}"
    );
    assert!(!left);
}

#[test]
fn the_newest_description_of_a_set_is_the_one_believed() {
    let (oni, old_oni) = (mirror_osu("Oni", 40), mirror_osu("Oni", 39));
    let (base, _) = mirror_server(vec![
        (
            "/a/s/1",
            mirror_json("2019-03-11T04:01:36Z", &[(1, "Oni", old_oni.as_slice())]),
        ),
        (
            "/b/s/1",
            mirror_json("2026-11-04T00:38:02Z", &[(1, "Oni", oni.as_slice())]),
        ),
    ]);
    let sources = [
        ("a", format!("{base}/a/s/1")),
        ("b", format!("{base}/b/s/1")),
    ];
    let md5 = |set: &crate::download::OnlineSet| set[&1].md5.clone();
    assert_eq!(
        md5(&crate::download::checksums_from(&sources, false).unwrap()),
        crate::download::md5_hex(&old_oni),
        "the first mirror's, when only the first is asked"
    );
    assert_eq!(
        md5(&crate::download::checksums_from(&sources, true).unwrap()),
        crate::download::md5_hex(&oni),
        "the newest, when all are"
    );
}

/// The host takes the mods for everyone (F in the lobby): a guest's mod select shows the
/// host's, the guest can't switch them, the room hears none of the guest's own and the match
/// plays the host's. When the host gives them back, the ones the host had become the guest's
/// own instead of vanishing. OD Override is a mod of a player's own like the rest (a play with
/// it just isn't saved).
#[test]
fn the_host_picks_the_mods_for_everyone_and_gives_them_back() {
    use crate::mods::{Mod, Mods};
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-host-mods", maps::basics(), &room);
    let mut log = String::new();
    s.cfg.mods = Mods::parse("HD");
    let mut map = lobby_map(&s);
    map.host_mods = true;
    map.mods = vec!["DT".into(), "HR".into(), "FL".into()];
    room.send(&room_msg(Some(map.clone()), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .and_then(|m| m.map.as_ref())
            .is_some_and(|m| m.host_mods)
    }));
    let _ = writeln!(log, "host's mods: shown {}", s.shown_mods().label());
    s.toggle_mod(Mod::Easy);
    let _ = writeln!(
        log,
        "guest switches EZ: own {} ({})",
        s.cfg.mods.label(),
        s.toast.as_ref().map_or("", |t| t.text.as_str())
    );
    now += Duration::from_millis(16);
    frame(&mut s, now);
    assert!(
        !room
            .received()
            .iter()
            .any(|m| kind(m) == "Mods" && m.contains("HD")),
        "the guest's own HD isn't told to the room"
    );
    let _ = writeln!(log, "the room hears none of the guest's own");
    // The match plays the host's.
    room.send(&ServerMsg::Prepare(map.clone()));
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Loaded(true)
    )));
    room.send(&ServerMsg::Start {
        at: room.clock() + 200.0,
    });
    assert!(wait_for(&mut s, &mut now, |s| harness::game(s).is_some()));
    let _ = writeln!(
        log,
        "match plays: {}",
        harness::game(&s).unwrap().mods().label()
    );
    // Back in the lobby, the host gives the mods back: the host's others are now ours.
    s.scene = crate::screens::lobby::Lobby::scene();
    s.play = None;
    map.host_mods = false;
    map.mods = vec!["DT".into()];
    room.send(&room_msg(Some(map.clone()), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .and_then(|m| m.map.as_ref())
            .is_some_and(|m| !m.host_mods)
    }));
    let _ = writeln!(
        log,
        "free again: own {}, shown {}",
        s.cfg.mods.label(),
        s.shown_mods().label()
    );
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Mods(list) if list == &["HR", "FL"]
    )));
    let _ = writeln!(log, "the room hears them as the guest's own");
    // OD Override goes with them, and to the match.
    s.toggle_mod(Mod::OdOverride);
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Mods(list) if list.iter().any(|a| a == "OV")
    )));
    let _ = writeln!(
        log,
        "with OV: shown {}, unranked {}",
        s.shown_mods().label(),
        s.shown_mods().unranked()
    );
    assert_snapshot("network-host-mods", &log);
}

/// Keeps what a slow link takes in ahead of it small (connections accepted inherit it): the
/// system would otherwise take megabytes in at once (macOS does on loopback) and stand for a
/// fast link, the backlog left in the sender's socket.
#[cfg(unix)]
fn small_receive_buffer(listener: &std::net::TcpListener) {
    use std::os::fd::AsRawFd;
    let value: libc::c_int = 64 * 1024;
    // SAFETY: a valid socket, and a c_int option given with its size.
    unsafe {
        libc::setsockopt(
            listener.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            (&value as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
}

#[cfg(not(unix))]
fn small_receive_buffer(_listener: &std::net::TcpListener) {}

/// How long a new map may take to come past a set being sent. On macOS the test's slow link
/// doesn't hold the set back the way it does elsewhere (CI took about 3-5 s there, with the
/// client's own limits in place, and it's not known yet where on the way it waits), so there
/// only its coming at all is checked.
fn quick(limit: Duration) -> Duration {
    if cfg!(target_os = "macos") {
        Duration::from_secs(9)
    } else {
        limit
    }
}

/// A way to `to` that carries what the client sends at about `bytes_per_s` (what comes back is
/// passed straight on): a player on a slow upload. Takes one connection.
fn slow_upload(to: String, bytes_per_s: usize) -> String {
    use std::io::Read as _;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    small_receive_buffer(&listener);
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let Ok((mut client, _)) = listener.accept() else {
            return;
        };
        let Ok(mut room) = std::net::TcpStream::connect(&to) else {
            return;
        };
        let (Ok(mut back_from), Ok(mut back_to)) = (room.try_clone(), client.try_clone()) else {
            return;
        };
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut back_from, &mut back_to);
        });
        let mut buf = [0u8; 4096];
        while let Ok(n) = client.read(&mut buf) {
            if n == 0 || room.write_all(&buf[..n]).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_secs_f64(n as f64 / bytes_per_s as f64));
        }
    });
    addr
}

/// Draws a frame of each client at `now` until `done` holds (true) or `limit` of real time
/// passes (false).
fn both_until(
    a: &mut State,
    b: &mut State,
    now: &mut Instant,
    limit: Duration,
    mut done: impl FnMut(&State, &State) -> bool,
) -> bool {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if done(a, b) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
        *now += Duration::from_millis(16);
        frame(a, *now);
        frame(b, *now);
    }
    done(a, b)
}

/// A room with a host on a slow upload (1 MB/s: a 4 MB set takes about 5 s to send) and a
/// guest, both in its lobby. The host has two maps, the first with a big song file; the guest
/// has `guest_has` of them. Hands back (host, guest, both libraries, the frames' clock).
fn slow_host_lobby(
    tag: &str,
    guest_has: &[maps::Chart],
) -> (State, State, (Songs, Songs), Instant) {
    let host_songs = Songs::new(&format!("{tag}-host"), &[maps::basics(), maps::big_notes()]);
    let big_set = host_songs.paths[0].parent().unwrap().to_path_buf();
    std::fs::write(big_set.join("audio.mp3"), vec![7u8; 4 << 20]).unwrap();
    let guest_songs = Songs::new(&format!("{tag}-guest"), guest_has);
    let mut h = state_with(harness::config(), host_songs.entries());
    let mut g = state_with(harness::config(), guest_songs.entries());
    h.song_dirs = vec![host_songs.dir.clone()];
    h.songs_dir = host_songs.dir.clone();
    g.song_dirs = vec![guest_songs.dir.clone()];
    g.songs_dir = guest_songs.dir.clone();
    let mut now = Instant::now();
    ready(&mut h, &mut now);
    ready(&mut g, &mut now);
    let server = net::host(0, false).unwrap();
    let room = format!("127.0.0.1:{}", server.port);
    let link = slow_upload(room.clone(), 1 << 20);
    let mut host = multiplayer::joined(
        net::Client::connect(&link, "host", Some(server.token)).unwrap(),
        "regression room",
    );
    host.server = Some(server);
    h.mp = Some(host);
    h.scene = crate::screens::lobby::Lobby::scene();
    g.mp = Some(multiplayer::joined(
        net::Client::connect(&room, "guest", None).unwrap(),
        "regression room",
    ));
    g.scene = crate::screens::lobby::Lobby::scene();
    let in_room = |s: &State| s.mp.as_ref().is_some_and(|m| m.players.len() == 2);
    assert!(both_until(
        &mut h,
        &mut g,
        &mut now,
        Duration::from_secs(10),
        |h, g| { in_room(h) && in_room(g) && h.mp.as_ref().unwrap().is_host() }
    ));
    (h, g, (host_songs, guest_songs), now)
}

/// The lobby map's title as a client has it.
fn lobby_title(s: &State) -> Option<String> {
    s.mp.as_ref()
        .and_then(|m| m.map.as_ref())
        .map(|m| m.title.clone())
}

/// The host picks the `i`th song of its list for the lobby (M, then Enter).
fn pick_for_lobby(h: &mut State, i: usize, now: Instant) {
    press(h, KeyCode::KeyM, now);
    assert!(h.picking_lobby_map, "M opens the map picker");
    h.select.set_cursor(i);
    frame(h, now);
    press(h, KeyCode::Enter, now);
    assert_eq!(scene_name(h), "Lobby", "a pick goes back to the lobby");
}

/// The host picks the big map, which the guest doesn't have: the guest asks the host for its
/// set, and its first part has arrived.
fn guest_receiving_the_big_set(h: &mut State, g: &mut State, now: &mut Instant) {
    pick_for_lobby(h, 0, *now);
    assert!(
        both_until(h, g, now, Duration::from_secs(10), |_, g| {
            lobby_title(g).as_deref() == Some("basics") && g.host_transfer.is_some()
        }),
        "the guest gets the big set from the host"
    );
}

/// The host picks a map the guest doesn't have, so the guest asks the host for its set and the
/// host starts sending it on a slow upload. The host changes its mind: the new map reaches the
/// room at once, not after the whole set has gone up, and the guest, who has the new map, isn't
/// left waiting on the old one's transfer.
#[test]
fn the_host_changes_the_map_while_sending_a_set() {
    let (mut h, mut g, _songs, mut now) = slow_host_lobby("mp-change", &[maps::big_notes()]);
    let mut log = String::new();
    guest_receiving_the_big_set(&mut h, &mut g, &mut now);
    let _ = writeln!(
        log,
        "guest gets the first map from the host: {}",
        g.host_transfer.is_some()
    );
    // The host picks the map the guest has, while the set is still going up.
    pick_for_lobby(&mut h, 1, now);
    let picked = Instant::now();
    let arrived = both_until(&mut h, &mut g, &mut now, Duration::from_secs(10), |h, g| {
        lobby_title(h).as_deref() == Some("big-notes")
            && lobby_title(g).as_deref() == Some("big-notes")
    });
    let waited = picked.elapsed();
    assert!(arrived, "the new map reaches the room");
    assert!(
        waited < quick(Duration::from_millis(1500)),
        "the new map waited {waited:?} behind the set being sent"
    );
    let _ = writeln!(log, "the room has the new map within 1.5 s: true");
    // The guest has it: no transfer left hanging on the old one, ready to play.
    assert!(both_until(
        &mut h,
        &mut g,
        &mut now,
        Duration::from_secs(5),
        |_, g| {
            g.mp.as_ref()
                .is_some_and(|m| m.have_map && m.me().is_some_and(|p| p.has_map))
        }
    ));
    let _ = writeln!(
        log,
        "guest has the new map: true, still receiving the old one: {}",
        g.host_transfer.is_some()
    );
    press(&mut g, KeyCode::Space, now);
    assert!(
        both_until(&mut h, &mut g, &mut now, Duration::from_secs(2), |h, _| {
            h.mp.as_ref()
                .is_some_and(|m| m.players.iter().any(|p| !p.host && p.ready))
        }),
        "the guest's Ready reaches the room at once too"
    );
    let _ = writeln!(log, "guest ready: true");
    assert_snapshot("network-host-changes-map-mid-transfer", &log);
}

/// As above, but the guest doesn't have the new map either: the host stops sending the old set,
/// and the guest asks for the new one at once and gets it, instead of after the old set has
/// gone up (or never, waiting on it).
#[test]
fn a_new_lobby_map_comes_from_the_host_without_waiting_for_the_old_set() {
    let (mut h, mut g, _songs, mut now) = slow_host_lobby("mp-change-both", &[]);
    let mut log = String::new();
    guest_receiving_the_big_set(&mut h, &mut g, &mut now);
    pick_for_lobby(&mut h, 1, now);
    let picked = Instant::now();
    let have_new = |g: &State| {
        lobby_title(g).as_deref() == Some("big-notes") && g.mp.as_ref().is_some_and(|m| m.have_map)
    };
    let got = both_until(&mut h, &mut g, &mut now, Duration::from_secs(15), |_, g| {
        have_new(g)
    });
    let waited = picked.elapsed();
    assert!(got, "the guest gets the new map from the host");
    // The old set had about 4 s left to go up.
    assert!(
        waited < quick(Duration::from_millis(2500)),
        "the new map came {waited:?} after it was picked: behind the old set"
    );
    let titles: Vec<&str> = g.library.iter().map(|e| e.meta.title.as_str()).collect();
    let _ = writeln!(log, "guest got the new map in time: true");
    let _ = writeln!(log, "guest's library: {titles:?}");
    let _ = writeln!(
        log,
        "downloads left: {}, receiving: {}",
        g.downloads.len(),
        g.host_transfer.is_some()
    );
    assert_snapshot("network-new-lobby-map-skips-the-old-set", &log);
}

/// A TJA chart with two courses that plays `song.ogg`, as a host has it in its TJA folder.
const LOBBY_TJA: &str = "TITLE:Lobby TJA\nSUBTITLE:--Tester\nBPM:120\nWAVE:song.ogg\nOFFSET:0\n\nCOURSE:Oni\nLEVEL:8\n#START\n1020,\n3040,\n#END\n\nCOURSE:Easy\nLEVEL:2\n#START\n1000,\n1000,\n#END\n";

/// A client's map folders (osu!'s Songs, taiko.rs's custom maps, its TJA charts) under `root`,
/// gone when the test is.
struct TjaPlayer {
    root: std::path::PathBuf,
}

impl TjaPlayer {
    fn new(tag: &str, who: &str) -> TjaPlayer {
        let root = std::env::temp_dir().join(format!(
            "taiko-rs-regression-mp-tja-{tag}-{who}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["Songs", "Custom", "Tja"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        TjaPlayer { root }
    }

    fn songs(&self) -> std::path::PathBuf {
        self.root.join("Songs")
    }

    fn tja(&self) -> std::path::PathBuf {
        self.root.join("Tja")
    }

    /// Writes `bytes` as `Tja/<path>`.
    fn put(&self, path: &str, bytes: &[u8]) {
        let p = self.tja().join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    /// A client looking through these folders.
    fn client(&self, now: &mut Instant) -> State {
        let mut s = state_with(harness::config(), Vec::new());
        s.songs_dir = self.songs();
        s.song_dirs = vec![self.songs()];
        s.set_custom_dir(self.root.join("Custom"));
        s.tja_dir = Some(self.tja());
        ready(&mut s, now);
        s.refresh_library(true);
        assert!(
            wait_for(&mut s, now, |s| !s.scan.is_running()),
            "the scan ends"
        );
        s
    }
}

impl Drop for TjaPlayer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The files under `dir`, by their paths from it, sorted.
fn files_under(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                let rel = e.path().strip_prefix(dir).unwrap().to_path_buf();
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

/// A room of a host whose TJA folder holds `LOBBY_TJA` (beside a file it doesn't name) and a
/// guest whose holds `guest_has` (path, contents), with the host picking its Oni course;
/// `tja_files`: the host's server lets TJA charts through.
fn tja_lobby(
    tag: &str,
    guest_has: &[(&str, &[u8])],
    tja_files: bool,
) -> (State, State, TjaPlayer, TjaPlayer, Instant) {
    let (host_dirs, guest_dirs) = (TjaPlayer::new(tag, "host"), TjaPlayer::new(tag, "guest"));
    // Named like an osu! set's folder, which it isn't.
    host_dirs.put("1234 Lobby Song/song.tja", LOBBY_TJA.as_bytes());
    host_dirs.put("1234 Lobby Song/song.ogg", &[7u8; 64 << 10]);
    host_dirs.put("1234 Lobby Song/notes.txt", b"not the chart's");
    for (path, bytes) in guest_has {
        guest_dirs.put(path, bytes);
    }
    let mut now = Instant::now();
    let mut h = host_dirs.client(&mut now);
    let mut g = guest_dirs.client(&mut now);
    // The server lets TJA charts through (`online::TJA_LOBBY_FILES_FEATURE`).
    h.tja_lobby_files = tja_files;
    let server = net::host(0, false).unwrap();
    let room = format!("127.0.0.1:{}", server.port);
    let mut host = multiplayer::joined(
        net::Client::connect(&room, "host", Some(server.token)).unwrap(),
        "regression room",
    );
    host.server = Some(server);
    h.mp = Some(host);
    h.scene = crate::screens::lobby::Lobby::scene();
    g.mp = Some(multiplayer::joined(
        net::Client::connect(&room, "guest", None).unwrap(),
        "regression room",
    ));
    g.scene = crate::screens::lobby::Lobby::scene();
    let in_room = |s: &State| s.mp.as_ref().is_some_and(|m| m.players.len() == 2);
    assert!(both_until(
        &mut h,
        &mut g,
        &mut now,
        Duration::from_secs(10),
        |h, g| { in_room(h) && in_room(g) && h.mp.as_ref().unwrap().is_host() }
    ));
    press(&mut h, KeyCode::KeyM, now);
    assert!(h.picking_lobby_map, "M opens the map picker");
    let oni = h
        .select
        .rows()
        .iter()
        .position(|&i| h.library[i].is_tja() && h.library[i].meta.version == "Oni")
        .expect("the host lists the chart's Oni course");
    h.select.set_cursor(oni);
    frame(&mut h, now);
    press(&mut h, KeyCode::Enter, now);
    assert_eq!(scene_name(&h), "Lobby", "a pick goes back to the lobby");
    (h, g, host_dirs, guest_dirs, now)
}

/// Whether `s` has the lobby map and the room knows it.
fn has_lobby_map(s: &State) -> bool {
    s.mp.as_ref()
        .is_some_and(|m| m.have_map && m.me().is_some_and(|p| p.has_map))
}

/// The host picks a course of a TJA chart the guest doesn't have: the guest gets it from the
/// host like any lobby map, as the chart with the music and pictures it names, into its TJA
/// folder (the only place charts are read from), and can play it.
#[test]
fn a_tja_chart_comes_from_the_lobby_host_into_the_tja_folder() {
    let (mut h, mut g, _host_dirs, guest_dirs, mut now) = tja_lobby("get", &[], true);
    assert!(
        both_until(&mut h, &mut g, &mut now, Duration::from_secs(15), |_, g| {
            has_lobby_map(g)
        }),
        "the guest gets the chart from the host"
    );
    let map =
        h.mp.as_ref()
            .and_then(|m| m.map.clone())
            .expect("the lobby map");
    let mut log = String::new();
    let _ = writeln!(
        log,
        "lobby map: {} - {} [{}], osu! set: {:?}",
        map.artist, map.title, map.version, map.set_id
    );
    let _ = writeln!(log, "guest has the map: true");
    let _ = writeln!(
        log,
        "guest's TJA folder: {:?}",
        files_under(&guest_dirs.tja())
    );
    let _ = writeln!(
        log,
        "guest's Songs folder: {:?}",
        files_under(&guest_dirs.songs())
    );
    let got = &g.library[library::find_map(&g.library, &map).expect("in the guest's list")];
    assert!(got.is_tja());
    let _ = writeln!(
        log,
        "guest's entry: {} [{}], TJA: {}",
        got.meta.title,
        got.meta.version,
        got.is_tja()
    );
    let host_entry = &h.library[library::find_map(&h.library, &map).unwrap()];
    let times = |p: &std::path::Path| -> Vec<f64> {
        beatmap::load(p)
            .unwrap()
            .notes
            .iter()
            .map(|n| n.time)
            .collect()
    };
    assert_eq!(
        times(&got.path),
        times(&host_entry.path),
        "the guest plays the host's chart"
    );
    // A match on it stays off the online server, like a TJA play on its own.
    assert!(
        h.live_is_tja() && g.live_is_tja(),
        "the lobby's map is a TJA chart"
    );
    assert_snapshot("network-tja-chart-from-the-host", &log);
}

/// A guest with the same chart written otherwise (CRLF, a comment, another folder) has the
/// host's course already: nothing is sent.
#[test]
fn a_guest_with_the_same_tja_chart_plays_it_without_a_transfer() {
    let copy = format!("// my copy\r\n{}", LOBBY_TJA.replace('\n', "\r\n"));
    // On a server that passes no TJA charts on: none is needed.
    let (mut h, mut g, _host_dirs, guest_dirs, mut now) = tja_lobby(
        "have",
        &[
            ("Mine/chart.tja", copy.as_bytes()),
            ("Mine/song.ogg", &[7u8; 64 << 10]),
        ],
        false,
    );
    assert!(
        both_until(&mut h, &mut g, &mut now, Duration::from_secs(10), |_, g| {
            has_lobby_map(g)
        }),
        "the guest's own copy is the lobby's map"
    );
    assert!(g.host_transfer.is_none() && g.downloads.is_empty());
    assert_eq!(
        files_under(&guest_dirs.tja()),
        ["Mine/chart.tja", "Mine/song.ogg"],
        "nothing came from the host"
    );
}

/// On a server that doesn't list `TJA_LOBBY_FILES_FEATURE` (switched off) the host sends no TJA
/// chart: the guest is told so, gets nothing, and doesn't look for it on the mirrors.
#[test]
fn a_host_sends_no_tja_chart_through_a_server_that_doesnt_pass_them_on() {
    let (mut h, mut g, _host_dirs, guest_dirs, mut now) = tja_lobby("off", &[], false);
    let told = "the server doesn't pass the host's TJA chart on";
    let toast = |g: &State| g.toast.as_ref().map(|t| t.text.clone());
    assert!(
        both_until(&mut h, &mut g, &mut now, Duration::from_secs(10), |_, g| {
            toast(g).as_deref() == Some(told)
        }),
        "the guest is told the host can't send it: {:?}",
        toast(&g)
    );
    // A little longer: nothing more comes.
    let _ = both_until(
        &mut h,
        &mut g,
        &mut now,
        Duration::from_millis(500),
        |_, _| false,
    );
    assert!(!has_lobby_map(&g));
    assert!(
        files_under(&guest_dirs.tja()).is_empty(),
        "nothing came from the host"
    );
    assert!(
        g.downloads.is_empty() && g.host_transfer.is_none() && !g.lobby_lookup.is_busy(),
        "no download, no mirror search"
    );
}

/// A difficulty as osu! serves it: its beatmap ID, the music it plays and `notes` notes.
fn osu_diff(id: u32, version: &str, audio: &str, notes: usize) -> Vec<u8> {
    let mut text = format!(
        "osu file format v14\n\n[General]\nAudioFilename: {audio}\nMode: 1\n\n[Metadata]\nTitle:Song\nArtist:Band\nCreator:me\nVersion:{version}\nBeatmapID:{id}\nBeatmapSetID:1\n\n[HitObjects]\n"
    );
    for i in 0..notes {
        let _ = writeln!(text, "256,192,{},1,0", 1000 + i * 250);
    }
    text.into_bytes()
}

/// What a download unpacks when the first mirror (`a`: description, archive) may hold an old
/// version of the set and osu! answers `osu` (beatmap ID, file) for its own files: the set's
/// folder, the paths asked for in order, and whether it's flagged as an older version.
fn download_with_osus_files(
    name: &str,
    a: (Vec<u8>, Vec<u8>),
    b: (Vec<u8>, Vec<u8>),
    osu: &[(u32, Vec<u8>)],
) -> (SetFiles, Vec<String>, bool) {
    let mut routes = vec![
        ("/a/s/1", a.0),
        ("/a/d/1", a.1),
        ("/b/s/1", b.0),
        ("/b/d/1", b.1),
    ];
    for (id, file) in osu {
        let path: &'static str = Box::leak(format!("/osu/{id}").into_boxed_str());
        routes.push((path, file.clone()));
    }
    let (base, asked) = mirror_server(routes);
    let songs = std::env::temp_dir().join(format!(
        "taiko-rs-regression-osus-files-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&songs);
    let sources = [
        ("a", format!("{base}/a/d/1")),
        ("b", format!("{base}/b/d/1")),
    ];
    let mut check = crate::download::Check::new(
        vec![
            ("a", format!("{base}/a/s/1")),
            ("b", format!("{base}/b/s/1")),
        ],
        None,
    )
    .with_osu_files(format!("{base}/osu/"));
    let (done, total) = (
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
    );
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let folder = crate::download::fetch(
        &sources,
        "1 Band - Song",
        &songs,
        &done,
        &total,
        &cancel,
        Some(&mut check),
    )
    .unwrap();
    let mut files: SetFiles = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    let left: Vec<String> = std::fs::read_dir(&songs)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".osz") || n.contains("partial"))
        .collect();
    assert!(left.is_empty(), "left in the Songs folder: {left:?}");
    let _ = std::fs::remove_dir_all(&songs);
    (files, asked.try_iter().collect(), check.older)
}

#[test]
fn an_old_archive_is_made_current_with_osus_own_files_without_asking_the_next_mirror() {
    let (oni, kantan) = (
        osu_diff(1, "Oni", "audio.mp3", 40),
        osu_diff(2, "Kantan", "audio.mp3", 12),
    );
    // As osu.direct had a set ranked a week before: the Oni before its last fix, the Kantan an
    // empty placeholder.
    let (old_oni, empty_kantan) = (
        osu_diff(1, "Oni", "audio.mp3", 39),
        osu_diff(2, "Kantan", "audio.mp3", 0),
    );
    let current = [(1, "Oni", oni.as_slice()), (2, "Kantan", kantan.as_slice())];
    let (files, asked, older) = download_with_osus_files(
        "patched",
        (
            mirror_json("2026-11-04T00:38:02Z", &current),
            mirror_osz(&[
                ("Band - Song (me) [Oni].osu", &old_oni),
                ("Band - Song (me) [Kantan].osu", &empty_kantan),
                ("audio.mp3", b"mp3"),
            ]),
        ),
        (
            mirror_json("2026-11-04T00:38:02Z", &current),
            mirror_osz(&[("never.osu", &oni)]),
        ),
        &[(1, oni.clone()), (2, kantan.clone())],
    );
    assert_eq!(
        files,
        vec![
            ("Band - Song (me) [Kantan].osu".to_string(), kantan),
            ("Band - Song (me) [Oni].osu".to_string(), oni),
            ("audio.mp3".to_string(), b"mp3".to_vec()),
        ],
        "osu!'s files take the old ones' places, the music stays"
    );
    assert!(
        !asked.iter().any(|p| p == "/b/d/1"),
        "the second mirror's archive isn't needed: {asked:?}"
    );
    assert!(asked.iter().any(|p| p == "/osu/1") && asked.iter().any(|p| p == "/osu/2"));
    assert!(!older);
}

#[test]
fn osus_file_needing_music_the_archive_lacks_leaves_it_to_the_next_mirror() {
    // The update brought new music: an old archive can't be made current with .osu files.
    let oni = osu_diff(1, "Oni", "new.mp3", 40);
    let old_oni = osu_diff(1, "Oni", "audio.mp3", 39);
    let current = [(1, "Oni", oni.as_slice())];
    let (files, asked, older) = download_with_osus_files(
        "new-music",
        (
            mirror_json("2026-11-04T00:38:02Z", &current),
            mirror_osz(&[("oni.osu", &old_oni), ("audio.mp3", b"old")]),
        ),
        (
            mirror_json("2026-11-04T00:38:02Z", &current),
            mirror_osz(&[("oni.osu", &oni), ("new.mp3", b"new")]),
        ),
        &[(1, oni.clone())],
    );
    assert_eq!(
        files,
        vec![
            ("new.mp3".to_string(), b"new".to_vec()),
            ("oni.osu".to_string(), oni),
        ]
    );
    assert!(asked.iter().any(|p| p == "/b/d/1"), "{asked:?}");
    assert!(!older);
}

#[test]
fn an_empty_answer_from_osu_leaves_it_to_the_next_mirror() {
    // osu! answers a difficulty it can't hand out with an empty file.
    let oni = osu_diff(1, "Oni", "audio.mp3", 40);
    let old_oni = osu_diff(1, "Oni", "audio.mp3", 39);
    let current = [(1, "Oni", oni.as_slice())];
    let (files, asked, older) = download_with_osus_files(
        "empty-answer",
        (
            mirror_json("2026-11-04T00:38:02Z", &current),
            mirror_osz(&[("oni.osu", &old_oni), ("audio.mp3", b"mp3")]),
        ),
        (
            mirror_json("2026-11-04T00:38:02Z", &current),
            mirror_osz(&[("oni.osu", &oni), ("audio.mp3", b"mp3")]),
        ),
        &[(1, Vec::new())],
    );
    assert_eq!(
        files,
        vec![
            ("audio.mp3".to_string(), b"mp3".to_vec()),
            ("oni.osu".to_string(), oni),
        ]
    );
    assert!(asked.iter().any(|p| p == "/b/d/1"), "{asked:?}");
    assert!(!older);
}

#[test]
fn an_old_version_unpacked_for_want_of_a_current_one_is_said_to_be_old() {
    // Song select would offer the update again on every launch: the game must not call it done.
    let oni = osu_diff(1, "Oni", "audio.mp3", 40);
    let old_oni = osu_diff(1, "Oni", "audio.mp3", 39);
    let current = [(1, "Oni", oni.as_slice())];
    let old_set = || {
        (
            mirror_json("2026-11-04T00:38:02Z", &current),
            mirror_osz(&[("oni.osu", &old_oni), ("audio.mp3", b"mp3")]),
        )
    };
    let (files, _, older) = download_with_osus_files("all-old", old_set(), old_set(), &[]);
    assert_eq!(
        files,
        vec![
            ("audio.mp3".to_string(), b"mp3".to_vec()),
            ("oni.osu".to_string(), old_oni),
        ]
    );
    assert!(older);
}

/// A set's folder for an update: each file (name, contents).
fn set_folder(name: &str, files: &[(&str, &[u8])]) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "taiko-rs-regression-update-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (n, bytes) in files {
        std::fs::write(dir.join(n), bytes).unwrap();
    }
    dir
}

fn online_set(maps: &[(u32, &str, &[u8])]) -> crate::download::OnlineSet {
    maps.iter()
        .map(|(id, version, osu)| {
            (
                *id,
                crate::download::OnlineDiff {
                    md5: crate::download::md5_hex(osu),
                    version: Some(version.to_string()),
                },
            )
        })
        .collect()
}

fn folder_contents(dir: &std::path::Path) -> SetFiles {
    let mut files: SetFiles = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn an_update_takes_only_the_changed_files_from_osu_and_leaves_edits_alone() {
    let (old_oni, oni) = (
        osu_diff(1, "Oni", "audio.mp3", 39),
        osu_diff(1, "Oni", "audio.mp3", 40),
    );
    let kantan = osu_diff(2, "Kantan", "audio.mp3", 12);
    // A copy with a rate baked in keeps the original's IDs under another name.
    let rate = osu_diff(1, "Oni 1.2x", "audio.mp3", 39);
    let dir = set_folder(
        "only-changed",
        &[
            ("Band - Song (me) [Oni].osu", &old_oni),
            ("Band - Song (me) [Oni 1.2x].osu", &rate),
            ("audio.mp3", b"mp3"),
        ],
    );
    let (base, asked) = mirror_server(vec![("/osu/1", oni.clone()), ("/osu/2", kantan.clone())]);
    let own = vec![crate::download::LocalDiff {
        id: Some(1),
        version: "Oni".into(),
        path: dir.join("Band - Song (me) [Oni].osu"),
    }];
    let online = online_set(&[(1, "Oni", &oni), (2, "Kantan", &kantan)]);
    crate::download::update_from_osu(&dir, &own, &online, &format!("{base}/osu/")).unwrap();
    assert_eq!(
        folder_contents(&dir),
        vec![
            ("Band - Song (me) [Kantan].osu".to_string(), kantan),
            ("Band - Song (me) [Oni 1.2x].osu".to_string(), rate),
            ("Band - Song (me) [Oni].osu".to_string(), oni),
            ("audio.mp3".to_string(), b"mp3".to_vec()),
        ],
        "the old Oni is replaced in place, the rate copy stays, no .osu.old is left"
    );
    assert_eq!(asked.try_iter().collect::<Vec<_>>(), ["/osu/1", "/osu/2"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_update_needing_new_music_leaves_the_folder_as_it_was() {
    let old_oni = osu_diff(1, "Oni", "audio.mp3", 39);
    let oni = osu_diff(1, "Oni", "new.mp3", 40);
    let dir = set_folder(
        "new-music",
        &[
            ("Band - Song (me) [Oni].osu", &old_oni),
            ("audio.mp3", b"mp3"),
        ],
    );
    let before = folder_contents(&dir);
    let (base, _) = mirror_server(vec![("/osu/1", oni.clone())]);
    let own = vec![crate::download::LocalDiff {
        id: Some(1),
        version: "Oni".into(),
        path: dir.join("Band - Song (me) [Oni].osu"),
    }];
    let online = online_set(&[(1, "Oni", &oni)]);
    let got = crate::download::update_from_osu(&dir, &own, &online, &format!("{base}/osu/"));
    assert!(got.is_err_and(|e| e.contains("new.mp3")));
    assert_eq!(folder_contents(&dir), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_difficulty_uploaded_again_under_a_new_id_replaces_its_old_file_by_name() {
    // Fractal Vertex: the archive's Endless Vortex still has the ID of the upload osu! deleted.
    let vortex = osu_diff(5939066, "Endless Vortex", "audio.mp3", 40);
    let old_vortex = osu_diff(5776969, "Endless Vortex", "audio.mp3", 39);
    let current = [(5939066, "Endless Vortex", vortex.as_slice())];
    let (files, asked, older) = download_with_osus_files(
        "new-id",
        (
            mirror_json("2026-11-13T18:40:28Z", &current),
            mirror_osz(&[
                ("Band - Song (me) [Endless Vortex].osu", &old_vortex),
                ("audio.mp3", b"mp3"),
            ]),
        ),
        (
            mirror_json("2026-11-13T18:40:28Z", &current),
            mirror_osz(&[("never.osu", &vortex)]),
        ),
        &[(5939066, vortex.clone())],
    );
    assert_eq!(
        files,
        vec![
            ("Band - Song (me) [Endless Vortex].osu".to_string(), vortex),
            ("audio.mp3".to_string(), b"mp3".to_vec()),
        ]
    );
    assert!(!asked.iter().any(|p| p == "/b/d/1"), "{asked:?}");
    assert!(!older);
}

#[test]
fn an_update_replaces_the_old_file_of_a_difficulty_uploaded_again_under_a_new_id() {
    // TUYU - Kako ni Torawarete Iru: the folder's [Bow down] has the ID osu! deleted with it.
    let old_bow = osu_diff(2250000, "Bow down", "audio.mp3", 39);
    let bow = osu_diff(2589409, "Bow down", "audio.mp3", 40);
    // A home-made difficulty without an ID, and one that's another set's, stay.
    let mine = osu_diff(0, "Bow down", "audio.mp3", 10);
    let dir = set_folder(
        "uploaded-again",
        &[
            ("Band - Song (me) [Bow down].osu", &old_bow),
            ("mine.osu", &mine),
            ("audio.mp3", b"mp3"),
        ],
    );
    let (base, _) = mirror_server(vec![("/osu/2589409", bow.clone())]);
    let online = online_set(&[(2589409, "Bow down", &bow)]);
    crate::download::update_from_osu(&dir, &[], &online, &format!("{base}/osu/")).unwrap();
    assert_eq!(
        folder_contents(&dir),
        vec![
            ("Band - Song (me) [Bow down].osu".to_string(), bow),
            ("audio.mp3".to_string(), b"mp3".to_vec()),
            ("mine.osu".to_string(), mine),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_update_goes_by_the_name_in_osus_file_not_the_mirrors_wording_of_it() {
    // osu.direct calls a mania difficulty "[4K] Bow down"; its file says "Bow down".
    let old_bow = osu_diff(2589409, "Bow down", "audio.mp3", 39);
    let bow = osu_diff(2589409, "Bow down", "audio.mp3", 40);
    let rate = osu_diff(2589409, "Bow down 1.2x", "audio.mp3", 39);
    let dir = set_folder(
        "mirror-wording",
        &[
            ("Band - Song (me) [Bow down].osu", &old_bow),
            ("Band - Song (me) [Bow down 1.2x].osu", &rate),
            ("audio.mp3", b"mp3"),
        ],
    );
    let (base, _) = mirror_server(vec![("/osu/2589409", bow.clone())]);
    let online = online_set(&[(2589409, "[4K] Bow down", &bow)]);
    crate::download::update_from_osu(&dir, &[], &online, &format!("{base}/osu/")).unwrap();
    assert_eq!(
        folder_contents(&dir),
        vec![
            ("Band - Song (me) [Bow down 1.2x].osu".to_string(), rate),
            ("Band - Song (me) [Bow down].osu".to_string(), bow),
            ("audio.mp3".to_string(), b"mp3".to_vec()),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn update_from_mirrors_falls_back_when_first_mirror_has_stale_osu() {
    let old_bow = osu_diff(2589409, "Bow down", "audio.mp3", 39);
    let bow = osu_diff(2589409, "Bow down", "audio.mp3", 40);
    let dir = set_folder(
        "mirror-osu-fallback",
        &[
            ("Band - Song (me) [Bow down].osu", &old_bow),
            ("audio.mp3", b"mp3"),
        ],
    );
    let (base, asked) = mirror_server(vec![
        ("/stale/osu/2589409", old_bow.clone()),
        ("/fresh/osu/2589409", bow.clone()),
    ]);
    let online = online_set(&[(2589409, "Bow down", &bow)]);
    crate::download::update_from_mirrors(
        &dir,
        &[],
        &online,
        &[format!("{base}/stale/osu/"), format!("{base}/fresh/osu/")],
    )
    .unwrap();
    let paths: Vec<String> = asked.try_iter().collect();
    assert_eq!(paths, vec!["/stale/osu/2589409", "/fresh/osu/2589409"]);
    assert_eq!(
        folder_contents(&dir),
        vec![
            ("Band - Song (me) [Bow down].osu".to_string(), bow),
            ("audio.mp3".to_string(), b"mp3".to_vec()),
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A mirror that turns the game away (403, catboy.best's guard) is asked once per download, not
/// again on every pass: asking again only keeps the guard shut, and the waits between passes
/// held the error back for no gain.
#[test]
fn a_mirror_refusing_a_download_is_not_asked_again() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (tx, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                    break;
                }
            }
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let reply: &[u8] = if path.starts_with("/guard/") {
                b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            };
            let _ = tx.send(path);
            let _ = out.write_all(reply);
        }
    });
    let songs = std::env::temp_dir().join(format!(
        "taiko-rs-regression-mirror-403-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&songs);
    let sources = [
        ("none", format!("{base}/none/d/1")),
        ("guard", format!("{base}/guard/d/1")),
    ];
    let (done, total) = (
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
    );
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let started = std::time::Instant::now();
    let result = crate::download::fetch(
        &sources,
        "1 Marika - Soul Release",
        &songs,
        &done,
        &total,
        &cancel,
        None,
    );
    let _ = std::fs::remove_dir_all(&songs);
    let err = result.unwrap_err();
    assert!(err.contains("403"), "{err}");
    let asked: Vec<String> = asked.try_iter().collect();
    assert_eq!(asked, ["/none/d/1", "/guard/d/1"]);
    // No pass after the first, so none of the waits between them.
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
}

/// When the primary mirror fails (e.g. osu.direct 503) and a fallback (mirror.nekoha.moe)
/// answers, future searches — including after a restart — go straight to the working mirror
/// instead of stalling on the broken one every time.
#[test]
fn failing_mirror_switches_search_permanently_to_nekoha_fallback() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (tx, asked) = std::sync::mpsc::channel();
    let nekoha_body = r#"{"beatmapsets":[{"id":2617901,"artist":"kaitendaentai","title":"Hubris","creator":"ulko","status":"ranked","ranked_date":"2026-11-24T00:03:28Z","beatmaps":[{"id":5872564,"version":"Oni","mode":"taiko","mode_int":1,"difficulty_rating":6.2}]}]}"#;
    let nekoha_resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        nekoha_body.len(),
        nekoha_body
    );
    std::thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                    break;
                }
            }
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let _ = tx.send(path.clone());
            let reply = if path.starts_with("/primary/") {
                "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else if path.starts_with("/blocked/") {
                "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                &nekoha_resp
            };
            let _ = out.write_all(reply.as_bytes());
        }
    });

    let primary_search: &'static str = Box::leak(format!("{base}/primary/search").into_boxed_str());
    let nekoha_search: &'static str = Box::leak(format!("{base}/nekoha/search").into_boxed_str());
    let blocked_search: &'static str = Box::leak(format!("{base}/blocked/search").into_boxed_str());
    let mirrors = [
        crate::download::Mirror {
            name: "osu.direct",
            search: primary_search,
            search_style: crate::download::SearchStyle::V2 {
                query_key: "query",
                amount_key: "amount",
                server_sort: true,
                server_genre_lang: false,
            },
            set: "",
            download: "",
            osu: "",
        },
        crate::download::Mirror {
            name: "mirror.nekoha.moe",
            search: nekoha_search,
            search_style: crate::download::SearchStyle::Nekoha,
            set: "",
            download: "",
            osu: "",
        },
        crate::download::Mirror {
            name: "catboy.best",
            search: blocked_search,
            search_style: crate::download::SearchStyle::V2 {
                query_key: "q",
                amount_key: "limit",
                server_sort: false,
                server_genre_lang: false,
            },
            set: "",
            download: "",
            osu: "",
        },
    ];

    let dir = std::env::temp_dir().join(format!(
        "taiko-rs-regression-mirror-switch-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let state_path = dir.join("mirror-order");
    let defaults: Vec<String> = mirrors.iter().map(|m| m.name.to_string()).collect();
    let router = std::sync::Mutex::new(crate::download::MirrorRouter::new(
        defaults.clone(),
        Some(state_path.clone()),
    ));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(5)))
        .build()
        .into();

    // First search: primary 503s -> falls back to nekoha -> succeeds and switches permanently.
    let (sets, more) = crate::download::search_status_from(
        &agent,
        &mirrors,
        &router,
        "hubris",
        Some(1),
        (crate::download::SortKey::Ranked, true),
        crate::download::SearchFilter::default(),
        0,
    )
    .unwrap();
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].id, 2617901);
    assert!(!more);

    let first_round: Vec<String> = asked.try_iter().collect();
    assert_eq!(first_round.len(), 2);
    assert!(first_round[0].starts_with("/primary/search?"));
    assert!(first_round[1].starts_with("/nekoha/search?"));
    assert!(first_round[1].contains("mode=taiko"));
    assert!(first_round[1].contains("page=1"));
    assert!(first_round[1].contains("status=ranked"));
    assert!(first_round[1].contains("sort=ranked"));
    assert!(first_round[1].contains("order=desc"));
    assert!(first_round[1].contains("q=hubris"));

    // Second search: goes straight to nekoha without touching the failing primary.
    let (sets2, _) = crate::download::search_status_from(
        &agent,
        &mirrors,
        &router,
        "hubris",
        Some(1),
        (crate::download::SortKey::Ranked, true),
        crate::download::SearchFilter::default(),
        0,
    )
    .unwrap();
    assert_eq!(sets2[0].id, 2617901);
    let second_round: Vec<String> = asked.try_iter().collect();
    assert_eq!(second_round.len(), 1);
    assert!(second_round[0].starts_with("/nekoha/search?"));

    // Fresh router (simulated restart): loads persisted order and still goes straight to nekoha.
    let restarted = std::sync::Mutex::new(crate::download::MirrorRouter::new(
        defaults,
        Some(state_path),
    ));
    let (sets3, _) = crate::download::search_status_from(
        &agent,
        &mirrors,
        &restarted,
        "hubris",
        Some(1),
        (crate::download::SortKey::Ranked, true),
        crate::download::SearchFilter::default(),
        0,
    )
    .unwrap();
    assert_eq!(sets3[0].id, 2617901);
    let third_round: Vec<String> = asked.try_iter().collect();
    assert_eq!(third_round.len(), 1);
    assert!(third_round[0].starts_with("/nekoha/search?"));

    let _ = std::fs::remove_dir_all(&dir);
}

/// A geo-blocked mirror (403) is demoted and skipped on subsequent `set_status` calls, while a
/// 404 on one set does not demote a healthy mirror.
#[test]
fn blocked_mirror_is_skipped_on_subsequent_set_status_lookups() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (tx, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                    break;
                }
            }
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let _ = tx.send(path.clone());
            let reply = if path.starts_with("/blocked/") {
                "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else if path.ends_with("/999") {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 19\r\nConnection: close\r\n\r\n{\"status\":\"ranked\"}"
            };
            let _ = out.write_all(reply.as_bytes());
        }
    });

    let blocked_set: &'static str = Box::leak(format!("{base}/blocked/s/").into_boxed_str());
    let good_set: &'static str = Box::leak(format!("{base}/good/s/").into_boxed_str());
    let mirrors = [
        crate::download::Mirror {
            name: "catboy.best",
            search: "",
            search_style: crate::download::SearchStyle::V2 {
                query_key: "q",
                amount_key: "limit",
                server_sort: false,
                server_genre_lang: false,
            },
            set: blocked_set,
            download: "",
            osu: "",
        },
        crate::download::Mirror {
            name: "mirror.nekoha.moe",
            search: "",
            search_style: crate::download::SearchStyle::Nekoha,
            set: good_set,
            download: "",
            osu: "",
        },
    ];
    let defaults: Vec<String> = mirrors.iter().map(|m| m.name.to_string()).collect();
    let router = std::sync::Mutex::new(crate::download::MirrorRouter::new(defaults, None));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(5)))
        .build()
        .into();

    // First lookup: blocked returns 403 -> good returns ranked -> blocked is demoted & cooled down.
    assert_eq!(
        crate::download::set_status_from(&agent, &mirrors, &router, 1).unwrap(),
        "ranked"
    );
    assert_eq!(
        asked.try_iter().collect::<Vec<_>>(),
        ["/blocked/s/1", "/good/s/1"]
    );

    // Next lookup skips the blocked mirror completely; 404 returns MISSING without hurting good.
    assert_eq!(
        crate::download::set_status_from(&agent, &mirrors, &router, 999).unwrap(),
        crate::setstatus::MISSING
    );
    assert_eq!(asked.try_iter().collect::<Vec<_>>(), ["/good/s/999"]);
}

/// A mirror cooling down after a transient failure is still asked when the healthy ones don't
/// have the set: only when every mirror that could answer said 404 is the set missing (that
/// answer is kept for two weeks).
#[test]
fn a_set_only_a_cooling_mirror_has_is_not_marked_missing() {
    let (base, asked) = mirror_server(vec![("/primary/s/7", br#"{"status":"ranked"}"#.to_vec())]);
    let primary: &'static str = Box::leak(format!("{base}/primary/s/").into_boxed_str());
    let fallback: &'static str = Box::leak(format!("{base}/fallback/s/").into_boxed_str());
    let mirror = |name: &'static str, set: &'static str| crate::download::Mirror {
        name,
        search: "",
        search_style: crate::download::SearchStyle::Nekoha,
        set,
        download: "",
        osu: "",
    };
    let mirrors = [
        mirror("osu.direct", primary),
        mirror("mirror.nekoha.moe", fallback),
    ];
    let defaults: Vec<String> = mirrors.iter().map(|m| m.name.to_string()).collect();
    let router = std::sync::Mutex::new(crate::download::MirrorRouter::new(defaults, None));
    router.lock().unwrap().record_failure(
        "osu.direct",
        crate::download::FailureKind::Transient,
        std::time::Instant::now(),
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(5)))
        .build()
        .into();
    assert_eq!(
        crate::download::set_status_from(&agent, &mirrors, &router, 7).unwrap(),
        "ranked"
    );
    assert_eq!(
        asked.try_iter().collect::<Vec<_>>(),
        ["/fallback/s/7", "/primary/s/7"]
    );
    // Its answer ended osu.direct's cooldown: it's asked first again. A set neither has is
    // missing, once both were asked.
    assert_eq!(
        crate::download::set_status_from(&agent, &mirrors, &router, 8).unwrap(),
        crate::setstatus::MISSING
    );
    assert_eq!(
        asked.try_iter().collect::<Vec<_>>(),
        ["/primary/s/8", "/fallback/s/8"]
    );
}

/// Unpacking failing on this computer (here the folder it's unpacked into first can't be made)
/// is no fault of the
/// mirror that sent a good archive: it isn't put on cooldown, while one that sends something
/// that isn't an archive is.
#[test]
fn a_local_unpacking_failure_does_not_cool_down_the_mirror() {
    let good = mirror_osz(&[("a.osu", b"osu file format v14\n"), ("audio.mp3", b"mp3")]);
    let (base, _) = mirror_server(vec![
        ("/good/d/1", good),
        ("/broken/d/2", b"PK not an archive".to_vec()),
    ]);
    let songs = std::env::temp_dir().join(format!(
        "taiko-rs-regression-unpack-blame-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&songs);
    std::fs::create_dir_all(&songs).unwrap();
    // A file where the set is unpacked first. Not where the set's folder itself goes: Windows
    // renames the unpacked folder over a file there, so nothing would fail.
    std::fs::write(songs.join("1 Artist - Title.partial"), b"in the way").unwrap();
    let (done, total) = (
        std::sync::atomic::AtomicU64::new(0),
        std::sync::atomic::AtomicU64::new(0),
    );
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let fetch = |name: &str, source: &str, url: String| {
        crate::download::fetch(&[(source, url)], name, &songs, &done, &total, &cancel, None)
    };
    assert!(
        fetch(
            "1 Artist - Title",
            "mirror.nekoha.moe",
            format!("{base}/good/d/1")
        )
        .is_err()
    );
    assert!(!crate::download::mirror_cooling("mirror.nekoha.moe"));
    assert!(
        fetch(
            "2 Artist - Title",
            "mirror.hinamizawa.ai",
            format!("{base}/broken/d/2")
        )
        .is_err()
    );
    assert!(crate::download::mirror_cooling("mirror.hinamizawa.ai"));
    let _ = std::fs::remove_dir_all(&songs);
}

#[test]
fn refreshing_the_library_in_a_lobby_re_resolves_the_lobby_map_entry() {
    let room = FakeRoom::new();
    let songs = Songs::new("mp-lib-refresh", &maps::all());
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    s.mp = Some(multiplayer::joined(client, "regression room"));
    s.scene = crate::screens::lobby::Lobby::scene();
    room.send(&ServerMsg::Welcome { id: 2 });
    now += Duration::from_millis(16);
    frame(&mut s, now);

    // Pick library[1] as the lobby map.
    let e = &s.library[1];
    let map = net::MapInfo {
        hash: e.hash(),
        artist: e.meta.artist.clone(),
        title: e.meta.title.clone(),
        version: e.meta.version.clone(),
        rate: 1.0,
        from: None,
        set_id: None,
        mods: Vec::new(),
        multiverse: None,
        shapeshift: None,
        seed: None,
        defense: None,
        stats: None,
        host_mods: false,
        freestyle: false,
    };
    room.send(&room_msg(Some(map), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map_entry == Some(1))
    }));
    assert!(s.mp.as_ref().unwrap().have_map);

    // 1. Replacing the library with the lobby map shifted to index 0 updates map_entry.
    let shifted = vec![songs.entries().swap_remove(1)];
    s.use_library(shifted, None);
    assert_eq!(s.mp.as_ref().unwrap().map_entry, Some(0));
    assert!(s.mp.as_ref().unwrap().have_map);

    // 2. Replacing the library without the lobby map clears map_entry and reports HasMap(false).
    s.mp.as_mut().unwrap().ready = true;
    let other = vec![songs.entries().swap_remove(0)];
    s.use_library(other, None);
    let mp = s.mp.as_ref().unwrap();
    assert_eq!(mp.map_entry, None);
    assert!(!mp.have_map);
    assert!(!mp.ready);
    assert!(room.wait_for_msg(|m| matches!(m, ClientMsg::HasMap(false))));
}

#[test]
fn leaving_or_disconnecting_aborts_in_progress_host_transfer() {
    let room = FakeRoom::new();
    let (mut s, songs, mut now) = guest("mp-transfer-leave", maps::basics(), &room);
    // The transfer's part file needs a Songs folder it can write to: with none, its thread
    // fails at once and drops the transfer before the test sees it (macOS runners).
    s.songs_dir = songs.dir.clone();
    let missing = net::MapInfo {
        hash: 0xdead_beef_1234_5678,
        artist: "Other".into(),
        title: "Missing".into(),
        version: "Oni".into(),
        rate: 1.0,
        from: None,
        set_id: Some(999999),
        mods: Vec::new(),
        multiverse: None,
        shapeshift: None,
        seed: None,
        defense: None,
        stats: None,
        host_mods: false,
        freestyle: false,
    };
    room.send(&room_msg(Some(missing.clone()), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map.is_some())
    }));
    // Start a partial host map transfer (first 16 bytes of 1000).
    s.host_map_asked = true;
    room.send(&ServerMsg::MapFile(net::MapPart {
        name: "999999 Other - Missing".into(),
        total: 1000,
        offset: 0,
        data: download::base64_encode(&[b'x'; 16]),
        error: None,
    }));
    assert!(wait_for(&mut s, &mut now, |s| s.host_transfer.is_some()));
    assert!(!s.downloads.is_empty());

    // Leaving the room aborts the transfer and removes the dead download entry.
    s.leave_room("left the room");
    assert!(s.host_transfer.is_none());
    assert!(s.downloads.is_empty());

    // Disconnecting mid-transfer does the same.
    let room2 = FakeRoom::new();
    let client2 = net::Client::connect(&room2.addr, "me", None).unwrap();
    s.mp = Some(multiplayer::joined(client2, "regression room 2"));
    s.scene = crate::screens::lobby::Lobby::scene();
    room2.send(&ServerMsg::Welcome { id: 2 });
    room2.send(&room_msg(Some(missing), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map.is_some())
    }));
    s.host_map_asked = true;
    room2.send(&ServerMsg::MapFile(net::MapPart {
        name: "999999 Other - Missing".into(),
        total: 1000,
        offset: 0,
        data: download::base64_encode(&[b'y'; 16]),
        error: None,
    }));
    assert!(wait_for(&mut s, &mut now, |s| s.host_transfer.is_some()));
    s.handle_server_msg(ServerMsg::Disconnected("connection lost".into()));
    assert!(s.host_transfer.is_none());
    assert!(s.downloads.is_empty());
}

/// Crawling or rate-limited mirrors fail over promptly without leaving a reserve-only mirror
/// promoted ahead of healthy full mirrors.
#[test]
fn slow_and_rate_limited_mirrors_fail_over_without_promoting_reserve() {
    use std::io::{BufRead, Write};

    let good = mirror_osz(&[("a.osu", b"osu file format v14\n"), ("audio.mp3", b"mp3")]);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let good_reply = good.clone();
    std::thread::spawn(move || {
        for _ in 0..4 {
            let Ok((stream, _)) = listener.accept() else {
                break;
            };
            let good = good_reply.clone();
            std::thread::spawn(move || {
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut out = stream;
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                }
                let path = line.split_whitespace().nth(1).unwrap_or("");
                match path {
                    "/limited" => {
                        let _ = out.write_all(
                            b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 3600\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                    "/slow" => {
                        let header = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 524288\r\nConnection: close\r\n\r\n";
                        if out.write_all(header.as_bytes()).is_err() {
                            return;
                        }
                        let chunk = [b'x'; 1024];
                        for _ in 0..512 {
                            if out.write_all(&chunk).is_err() || out.flush().is_err() {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(30));
                        }
                    }
                    _ => {
                        let _ = write!(
                            out,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            good.len()
                        );
                        let _ = out.write_all(&good);
                    }
                }
            });
        }
    });

    let songs = std::env::temp_dir().join(format!(
        "taiko-rs-regression-slow-mirror-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&songs);
    let done = std::sync::atomic::AtomicU64::new(0);
    let total = std::sync::atomic::AtomicU64::new(0);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let sources = [
        ("osu.direct", format!("{base}/limited")),
        ("beatconnect.io", format!("{base}/slow")),
        ("mirror.nekoha.moe", format!("{base}/fast")),
    ];
    let policy = crate::download::SpeedPolicy {
        grace: std::time::Duration::from_millis(120),
        min_bytes_per_sec: 128 * 1024,
        read_timeout: std::time::Duration::from_secs(2),
    };
    let dest = crate::download::fetch_with_policy(
        &sources,
        "42 Artist - Title",
        &songs,
        &done,
        &total,
        &cancel,
        None,
        Some(policy),
    )
    .expect("should skip 429 and slow mirrors and unpack from nekoha");
    assert!(dest.join("a.osu").is_file());
    assert!(crate::download::mirror_cooling("osu.direct"));
    assert!(crate::download::mirror_cooling("beatconnect.io"));
    let _ = std::fs::remove_dir_all(&songs);
}

#[test]
fn the_host_picking_a_map_shows_in_everyones_lobby() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-picking", maps::basics(), &room);
    let map = lobby_map(&s);
    let lobby = |me_host: bool, host_picking: bool| {
        let mut host = player(1, "host", !me_host);
        host.picking = host_picking && !me_host;
        ServerMsg::Room {
            players: vec![host, player(2, "me", me_host)],
            map: Some(map.clone()),
            in_match: false,
            mapguessr: false,
            common: None,
            team: None,
            locked: false,
            slots: 16,
        }
    };
    let texts = |s: &State| {
        let mut c = Canvas {
            audit: true,
            ..Default::default()
        };
        c.clear(853.3);
        multiplayer::draw_lobby(&mut c, s.mp.as_ref().unwrap(), true, None, None);
        c.texts.into_iter().map(|(_, t)| t).collect::<Vec<_>>()
    };

    room.send(&lobby(false, true));
    assert!(wait_for(&mut s, &mut now, |s| s
        .mp
        .as_ref()
        .is_some_and(|m| m.host_picking())));
    let shown = texts(&s);
    assert!(shown.iter().any(|t| t == "picking a map"), "{shown:?}");
    assert!(
        shown
            .iter()
            .any(|t| t == "the host is picking another map..."),
        "{shown:?}"
    );
    room.send(&lobby(false, false));
    assert!(wait_for(&mut s, &mut now, |s| s
        .mp
        .as_ref()
        .is_some_and(|m| !m.host_picking())));
    assert!(!texts(&s).iter().any(|t| t.contains("picking")));

    // Our turn as host: the room hears when we go to pick and when we're back.
    room.send(&lobby(true, false));
    assert!(wait_for(&mut s, &mut now, |s| s
        .mp
        .as_ref()
        .is_some_and(|m| m.is_host())));
    press(&mut s, KeyCode::KeyM, now);
    assert!(s.scene.is_select());
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Picking(true)
    )));
    press(&mut s, KeyCode::Escape, now);
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Picking(false)
    )));
}

#[test]
fn the_lobby_previews_its_map_and_its_ready_button_turns_green_once_ready() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-lobby-look", maps::basics(), &room);
    let map = lobby_map(&s);
    let room_with = |ready: bool| {
        let mut msg = room_msg(Some(map.clone()), false);
        if let ServerMsg::Room { players, .. } = &mut msg {
            players[1].ready = ready;
        }
        msg
    };
    room.send(&room_with(false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map_entry.is_some())
    }));
    let mut c = frame(&mut s, now);
    for _ in 0..600 {
        if harness::shows(&c, "notes/s") {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
        now += Duration::from_millis(16);
        c = frame(&mut s, now);
    }
    assert!(
        harness::shows(&c, "notes/s"),
        "the lobby shows the map's timeline"
    );
    assert!(!harness::shows(&c, "last match"));

    // The Ready button's block: the shape filling its hit area.
    let ready_fill = |c: &crate::hit::Canvas| {
        let rect = c
            .hits
            .iter()
            .find(|h| h.hit == crate::hit::Hit::Key(KeyCode::Space))
            .map(|h| h.rect)
            .expect("a Ready button");
        let mid = [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0];
        c.shapes
            .iter()
            .find(|sh| {
                (sh.center[0] - mid[0]).abs() < 1.0
                    && (sh.center[1] - mid[1]).abs() < 1.0
                    && (sh.half[0] * 2.0 - rect[2]).abs() < 1.0
            })
            .map(|sh| sh.fill)
            .expect("the Ready button's block")
    };
    let fill = ready_fill(&c);
    assert!(fill[0] > fill[1] * 1.5, "not ready: red ({fill:?})");
    assert!(harness::shows(&c, "Ready"));

    room.send(&room_with(true));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().and_then(|m| m.me()).is_some_and(|p| p.ready)
    }));
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    let fill = ready_fill(&c);
    assert!(fill[1] > fill[0] * 1.5, "ready: green ({fill:?})");
    assert!(harness::shows(&c, "Unready"));
}

/// Freestyle: a guest picks another difficulty of the set in the lobby, the room hears which,
/// the match plays it, and the results go by accuracy.
#[test]
fn a_freestyle_guest_plays_the_difficulty_they_picked_and_accuracy_wins() {
    let room = FakeRoom::new();
    let mut songs = Songs::new("mp-freestyle", &[maps::basics()]);
    let first = songs.paths[0].clone();
    let hard = first.with_file_name("hard.osu");
    let text = std::fs::read_to_string(&first).unwrap();
    let version = text
        .lines()
        .find(|l| l.starts_with("Version:"))
        .unwrap()
        .to_string();
    std::fs::write(&hard, text.replace(&version, "Version:Hard")).unwrap();
    songs.paths.push(hard);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    s.mp = Some(multiplayer::joined(client, "regression room"));
    s.scene = crate::screens::lobby::Lobby::scene();
    room.send(&ServerMsg::Welcome { id: 2 });
    let host = s
        .library
        .iter()
        .position(|e| e.meta.version != "Hard")
        .unwrap();
    let other = s
        .library
        .iter()
        .position(|e| e.meta.version == "Hard")
        .unwrap();
    let e = &s.library[host];
    let mut map = net::MapInfo {
        hash: e.hash(),
        artist: e.meta.artist.clone(),
        title: e.meta.title.clone(),
        version: e.meta.version.clone(),
        ..lobby_map(&s)
    };
    map.freestyle = true;
    room.send(&room_msg(Some(map.clone()), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map_entry == Some(host))
    }));
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    for i in [host, other] {
        assert!(
            c.hits
                .iter()
                .any(|h| h.hit == crate::hit::Hit::LobbyDifficulty(i)),
            "the set's difficulties are there to pick"
        );
    }
    assert!(harness::shows(&c, "each their own"));

    s.click(crate::hit::Hit::LobbyDifficulty(other), None);
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Difficulty(Some(v)) if v == "Hard"
    )));
    room.send(&ServerMsg::Prepare(map.clone()));
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpWait"));
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Loaded(true)
    )));
    room.send(&ServerMsg::Start {
        at: room.clock() + 200.0,
    });
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpPlay"));
    assert_eq!(
        harness::game(&s).unwrap().map().meta.version,
        "Hard",
        "the match plays the difficulty picked"
    );

    // The results: a better score doesn't beat better accuracy.
    let finished = |id: u32, name: &str, score: u64, accuracy: f64| {
        let mut p = player(id, name, id == 1);
        p.result = Some(net::Final {
            score,
            accuracy,
            max_combo: 10,
            great: 10,
            ok: 0,
            miss: 0,
            ur: 100.0,
            quit: false,
        });
        p.difficulty = (id == 2).then(|| "Hard".to_string());
        p
    };
    let mp = s.mp.as_mut().unwrap();
    mp.results = Some(vec![
        finished(1, "host", 900_000, 0.90),
        finished(2, "me", 800_000, 0.99),
    ]);
    let mut c = crate::hit::Canvas {
        audit: true,
        ..Default::default()
    };
    c.clear(harness::WIDTH);
    multiplayer::draw_results(&mut c, s.mp.as_ref().unwrap());
    assert!(harness::shows(&c, "1  me"), "the best accuracy is first");
    assert!(harness::shows(&c, "2  host"));
    assert!(harness::shows(&c, "[Hard]"), "who played which difficulty");
}

#[test]
fn the_host_turns_freestyle_on_with_v_and_defense_turns_it_off() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-freestyle-host", maps::basics(), &room);
    let as_host = |map: net::MapInfo| ServerMsg::Room {
        players: vec![player(2, "me", true), player(1, "guest", false)],
        map: Some(map),
        in_match: false,
        mapguessr: false,
        common: None,
        team: None,
        locked: false,
        slots: 16,
    };
    let map = lobby_map(&s);
    room.send(&as_host(map.clone()));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .is_some_and(|m| m.is_host() && m.map.is_some())
    }));
    press(&mut s, KeyCode::KeyV, now);
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::SelectMap(m) if m.freestyle
    )));
    let mut on = map.clone();
    on.freestyle = true;
    room.send(&as_host(on));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .and_then(|m| m.map.as_ref())
            .is_some_and(|m| m.freestyle)
    }));
    now += Duration::from_millis(16);
    assert!(harness::shows(&frame(&mut s, now), "each their own"));
    press(&mut s, KeyCode::KeyC, now);
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::SelectMap(m) if m.defense.is_some() && !m.freestyle
    )));
}

/// A player's card keeps its width for their name and difficulty: the host's kick and host
/// buttons only come up over it while it's under the pointer.
#[test]
fn the_host_sees_each_players_whole_difficulty_and_their_buttons_on_hover() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-freestyle-cards", maps::basics(), &room);
    let mut map = lobby_map(&s);
    map.freestyle = true;
    let mut other = player(1, "guest", false);
    other.difficulty = Some("Muzukashii".into());
    other.mods = vec!["HD".into()];
    room.send(&ServerMsg::Room {
        players: vec![player(2, "me", true), other],
        map: Some(map),
        in_match: false,
        mapguessr: false,
        common: None,
        team: None,
        locked: false,
        slots: 16,
    });
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .is_some_and(|m| m.is_host() && m.players.len() == 2)
    }));
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    let difficulty = c
        .texts
        .iter()
        .find(|(_, t)| t == "Muzukashii")
        .and_then(|(r, _)| c.shapes.get(r.start))
        .map(|sh| sh.center)
        .expect("the guest's whole difficulty on their card");
    assert!(
        !c.hits
            .iter()
            .any(|h| matches!(h.hit, crate::hit::Hit::Kick(1))),
        "no kick button while the card isn't hovered"
    );

    let k = s.window_h / crate::render::VIRTUAL_HEIGHT;
    s.mouse = (f64::from(difficulty[0] * k), f64::from(difficulty[1] * k));
    // A frame hands back the hits of the one before it.
    for _ in 0..2 {
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    let c = frame(&mut s, now);
    for hit in [crate::hit::Hit::Kick(1), crate::hit::Hit::GiveHost(1)] {
        assert!(
            c.hits.iter().any(|h| h.hit == hit),
            "{hit:?} over the hovered card"
        );
    }
}

/// The lobby's buttons carry their own keys, so no line of hotkeys runs under them, and Start is
/// a flat button in the accent like the rest.
#[test]
fn the_lobby_buttons_name_their_keys_and_start_is_a_flat_accent_button() {
    let room = FakeRoom::new();
    let (mut s, _songs, mut now) = guest("mp-lobby-keys", maps::basics(), &room);
    room.send(&ServerMsg::Room {
        players: vec![player(2, "me", true), player(1, "guest", false)],
        map: Some(lobby_map(&s)),
        in_match: false,
        mapguessr: false,
        common: None,
        team: None,
        locked: false,
        slots: 16,
    });
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .is_some_and(|m| m.is_host() && m.map.is_some())
    }));
    // A frame hands back the hits of the one before it.
    now += Duration::from_millis(16);
    frame(&mut s, now);
    now += Duration::from_millis(16);
    let c = frame(&mut s, now);
    for key in ["Esc", "M", "P", "F1", "Space", "S", "Enter"] {
        assert!(
            c.texts.iter().any(|(_, t)| t == key),
            "the {key} key on its button"
        );
    }
    assert!(
        !harness::shows(&c, "pick map   P preview"),
        "no line of hotkeys under the buttons"
    );
    assert!(
        harness::shows(&c, "Write a message..."),
        "the chat's own key cap"
    );
    // The buttons left of Start keep within the players' column.
    let column_end = 24.0 + ((c.width - 64.0) * 0.6).max(300.0);
    for h in c.hits.iter().filter(|h| h.rect[1] == 424.0) {
        if h.hit != crate::hit::Hit::Key(KeyCode::Enter) {
            assert!(
                h.rect[0] + h.rect[2] <= column_end + 0.01,
                "{:?} ends at {} past the column's {column_end}",
                h.hit,
                h.rect[0] + h.rect[2]
            );
        }
    }
    let start = c
        .hits
        .iter()
        .find(|h| h.hit == crate::hit::Hit::Key(KeyCode::Enter))
        .map(|h| h.rect)
        .expect("a Start button");
    let centre = [start[0] + start[2] / 2.0, start[1] + start[3] / 2.0];
    let shape = c
        .shapes
        .iter()
        .find(|sh| {
            (sh.center[0] - centre[0]).abs() < 0.5
                && (sh.center[1] - centre[1]).abs() < 0.5
                && (sh.half[0] * 2.0 - start[2]).abs() < 0.5
        })
        .expect("Start's own shape");
    let accent = crate::render::rgba(crate::render::accent(), 1.0);
    assert!(
        shape
            .fill
            .iter()
            .zip(accent)
            .take(3)
            .all(|(a, b)| (a - b).abs() < 0.02),
        "Start is filled with the accent: {:?}",
        shape.fill
    );
}

/// Freestyle with many long difficulty names: inline chips and the overflow button stay inside the
/// map panel across 4:3, 16:10, 16:9 and ultrawide, and every difficulty (including the last) is
/// reachable and selectable by mouse and keyboard.
#[test]
fn freestyle_many_long_difficulties_stay_in_bounds_and_remain_selectable() {
    let room = FakeRoom::new();
    let mut songs = Songs::new("mp-freestyle-overflow", &[maps::basics()]);
    let first = songs.paths[0].clone();
    let base_text = std::fs::read_to_string(&first).unwrap();
    let base_version = base_text
        .lines()
        .find(|l| l.starts_with("Version:"))
        .unwrap()
        .to_string();
    let mut extra_versions = Vec::new();
    for k in 1..=13 {
        let name = format!("Diff {k:02} - Extended Marathon Challenge Arrangement");
        let path = first.with_file_name(format!("diff_{k:02}.osu"));
        std::fs::write(
            &path,
            base_text.replace(&base_version, &format!("Version:{name}")),
        )
        .unwrap();
        songs.paths.push(path);
        extra_versions.push(name);
    }

    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    s.mp = Some(multiplayer::joined(client, "overflow room"));
    s.scene = crate::screens::lobby::Lobby::scene();
    room.send(&ServerMsg::Welcome { id: 2 });

    let host = s
        .library
        .iter()
        .position(|e| !e.meta.version.starts_with("Diff "))
        .unwrap();
    let e = &s.library[host];
    let mut map = net::MapInfo {
        hash: e.hash(),
        artist: e.meta.artist.clone(),
        title: e.meta.title.clone(),
        version: e.meta.version.clone(),
        ..lobby_map(&s)
    };
    map.freestyle = true;
    room.send(&room_msg(Some(map), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map_entry == Some(host))
    }));

    let choices = s.lobby_freestyle_choices();
    assert_eq!(
        choices.len(),
        14,
        "all 14 difficulties of the set are loaded"
    );
    let last_idx = choices.last().unwrap().0;
    let last_name = choices.last().unwrap().1.clone();
    let first_idx = choices.first().unwrap().0;

    // 1. Across 4:3, 16:10, 16:9 and ultrawide: every inline difficulty chip and the overflow
    // toggle stay strictly inside the map panel's inner horizontal bounds `[ix, ix + iw]`.
    for width in [640.0_f32, 768.0, 853.3, 1120.0] {
        now += Duration::from_millis(16);
        let _ = harness::frame_on(&mut s, now, width);
        let lx = 24.0_f32;
        let lw = ((width - 64.0) * 0.6).max(300.0);
        let (ix, iw) = (lx + 14.0, lw - 28.0);
        let menu_hit = s
            .hits
            .iter()
            .find(|h| h.hit == crate::hit::Hit::LobbyDifficultyMenu)
            .expect("overflow toggle button must be present when 14 long diffs overflow");
        assert!(
            menu_hit.rect[0] >= ix - 0.1 && menu_hit.rect[0] + menu_hit.rect[2] <= ix + iw + 0.1,
            "overflow toggle {:?} out of map panel [{ix}, {}] at width {width}",
            menu_hit.rect,
            ix + iw
        );
        for h in s
            .hits
            .iter()
            .filter(|h| matches!(h.hit, crate::hit::Hit::LobbyDifficulty(_)))
        {
            assert!(
                h.rect[0] >= ix - 0.1 && h.rect[0] + h.rect[2] <= ix + iw + 0.1,
                "difficulty chip {:?} overflows map panel [{ix}, {}] at width {width}",
                h.rect,
                ix + iw
            );
        }
    }

    // 2. Open the popover via click and verify it fits inside the viewport across all aspects.
    s.click(crate::hit::Hit::LobbyDifficultyMenu, None);
    for width in [640.0_f32, 768.0, 853.3, 1120.0] {
        now += Duration::from_millis(16);
        let _ = harness::frame_on(&mut s, now, width);
        let overlay = s
            .hits
            .iter()
            .rev()
            .find(|h| h.hit == crate::hit::Hit::Overlay)
            .expect("open difficulty popover surface");
        assert!(
            overlay.rect[0] >= 7.9
                && overlay.rect[0] + overlay.rect[2] <= width - 7.9
                && overlay.rect[1] >= 7.9
                && overlay.rect[1] + overlay.rect[3] <= 418.1,
            "popover {:?} clips outside viewport at width {width}",
            overlay.rect
        );
    }

    // 3. Mouse path: scroll down in the popover until the last difficulty is visible, then click it.
    let mut found_last = false;
    for _ in 0..8 {
        now += Duration::from_millis(16);
        let _ = frame(&mut s, now);
        if s.hits
            .iter()
            .any(|h| h.hit == crate::hit::Hit::LobbyDifficulty(last_idx))
        {
            found_last = true;
            break;
        }
        assert!(
            s.hits
                .iter()
                .any(|h| matches!(h.hit, crate::hit::Hit::LobbyDifficultyScroll(d) if d > 0)),
            "scroll-down button must be available while more difficulties remain below"
        );
        s.click(crate::hit::Hit::LobbyDifficultyScroll(3), None);
    }
    assert!(
        found_last,
        "last difficulty must be reachable by scrolling the popover"
    );

    s.click(crate::hit::Hit::LobbyDifficulty(last_idx), None);
    assert!(
        s.mp.as_ref().is_some_and(|m| m.difficulty_menu.is_none()),
        "picking a difficulty closes the popover"
    );
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Difficulty(Some(v)) if v == &last_name
    )));

    // After picking the last difficulty, it stays visible as an inline chip on the row.
    now += Duration::from_millis(16);
    let _ = frame(&mut s, now);
    assert!(
        s.hits
            .iter()
            .any(|h| h.hit == crate::hit::Hit::LobbyDifficulty(last_idx)),
        "selected difficulty stays visible on the inline row"
    );

    // 4. Keyboard path: open popover, navigate to the first difficulty with Home + Enter, and
    // verify Escape closes the popover without leaving the lobby.
    s.click(crate::hit::Hit::LobbyDifficultyMenu, None);
    s.key(KeyCode::Home, false, None, now, None);
    s.key(KeyCode::Enter, false, None, now, None);
    assert!(s.mp.as_ref().is_some_and(|m| m.difficulty_menu.is_none()));
    assert_eq!(
        s.mp.as_ref().and_then(|m| m.difficulty.or(m.map_entry)),
        Some(first_idx),
        "Home + Enter selects the first difficulty"
    );

    s.click(crate::hit::Hit::LobbyDifficultyMenu, None);
    assert!(s.mp.as_ref().is_some_and(|m| m.difficulty_menu.is_some()));
    // Mouse wheel scrolls the open popover down so the last difficulty becomes visible.
    for _ in 0..4 {
        s.wheel(-1);
    }
    now += Duration::from_millis(16);
    let _ = frame(&mut s, now);
    assert!(
        s.hits
            .iter()
            .any(|h| h.hit == crate::hit::Hit::LobbyDifficulty(last_idx)),
        "mouse wheel scrolling reveals the last difficulty"
    );
    // Clicking outside closes the popover without leaving the lobby.
    s.click(crate::hit::Hit::LobbyDifficultyMenuClose, None);
    assert!(s.mp.as_ref().is_some_and(|m| m.difficulty_menu.is_none()));
    assert_eq!(scene_name(&s), "Lobby");

    s.click(crate::hit::Hit::LobbyDifficultyMenu, None);
    assert!(s.mp.as_ref().is_some_and(|m| m.difficulty_menu.is_some()));
    s.key(KeyCode::Escape, false, None, now, None);
    assert!(
        s.mp.as_ref().is_some_and(|m| m.difficulty_menu.is_none()),
        "Escape closes the popover"
    );
    assert_eq!(
        scene_name(&s),
        "Lobby",
        "Escape on the popover does not leave the lobby"
    );
}

fn freestyle_pair_songs(
    tag: &str,
    host: maps::Chart,
    own: maps::Chart,
) -> (Songs, Vec<library::Entry>) {
    let mut songs = Songs::new(tag, &[host]);
    let own_path = songs.paths[0].with_file_name("picked.osu");
    std::fs::write(&own_path, own.text()).unwrap();
    songs.paths.push(own_path);
    let entries = songs.entries();
    (songs, entries)
}

fn pump_online(s: &mut State, now: &mut Instant, mut done: impl FnMut(&State) -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        s.poll_social();
        s.poll_online_scores();
        s.poll_me();
        if done(s) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
        *now += Duration::from_millis(16);
        frame(s, *now);
    }
    done(s)
}

fn connect_logged_in(server: &str, entries: Vec<library::Entry>) -> (State, Instant) {
    let mut cfg = harness::config();
    cfg.online_server = server.into();
    cfg.online_user = "me".into();
    cfg.online_token = "t".into();
    cfg.terms_version = crate::terms::VERSION;
    let mut s = state_with(cfg, entries);
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    assert!(
        pump_online(&mut s, &mut now, |s| s.social.connected && s.submit_keys),
        "social link connects and receives submit keys"
    );
    (s, now)
}

fn freestyle_lobby_map(e: &library::Entry, freestyle: bool) -> net::MapInfo {
    net::MapInfo {
        hash: e.hash(),
        artist: e.meta.artist.clone(),
        title: e.meta.title.clone(),
        version: e.meta.version.clone(),
        rate: 1.0,
        from: None,
        set_id: e.meta.set_id,
        mods: Vec::new(),
        multiverse: None,
        shapeshift: None,
        seed: Some(77),
        defense: None,
        stats: None,
        host_mods: false,
        freestyle,
    }
}

fn play_mp_notes(
    s: &mut State,
    now: &mut Instant,
    player: Player,
    stop_at_note: Option<usize>,
    from_ms: Option<f64>,
) {
    let beatmap = harness::game(s).unwrap().map().clone();
    let stop_ms = stop_at_note.and_then(|n| beatmap.notes.get(n).map(|note| note.time - 5.0));
    let mut presses = maps::presses(&beatmap, player);
    if let Some(f) = from_ms {
        presses.retain(|(t, _)| *t >= f - 5.0);
    }
    let keys = s.cfg.keys;
    let mut next = 0;
    while harness::game(s).is_some_and(|g| stop_ms.is_none_or(|limit| g.time() < limit)) {
        let horizon = *now + Duration::from_millis(4);
        while let Some(&(t, k)) = presses.get(next) {
            if stop_ms.is_some_and(|limit| t >= limit) {
                break;
            }
            let at = instant_of(s, *now, t);
            if at > horizon {
                break;
            }
            let code = keys[k as usize];
            s.key(code, false, None, at, None);
            next += 1;
        }
        *now += Duration::from_millis(4);
        frame(s, *now);
    }
}

fn reference_live_pp(
    path: &std::path::Path,
    g: &crate::game::Game,
    great: u32,
    ok: u32,
    miss: u32,
    max_combo: u32,
) -> f64 {
    let mut live = crate::pp::Live::start(
        path.to_path_buf(),
        crate::stars::read,
        g.rate(),
        g.mods(),
        g.scroll_speed(),
        g.seed(),
        g.half(),
    )
    .expect("live pp counter starts on rankable .osu");
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        let val = live.update(great, ok, miss, max_combo);
        if !live.is_busy()
            && let Some(pp) = val
        {
            return pp;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("reference live pp timed out");
}

#[test]
fn a_freestyle_players_live_pp_and_match_state_follow_their_picked_difficulty() {
    let host_chart = maps::low_od();
    let own_chart = maps::stream();
    let host_version = host_chart.name.to_string();
    let own_version = own_chart.name.to_string();
    let (songs, entries) = freestyle_pair_songs("mp-freestyle-live-pp", host_chart, own_chart);
    let room = FakeRoom::new();
    let mut s = state_with(harness::config(), entries);
    let mut now = Instant::now();
    ready(&mut s, &mut now);

    let find_ver = |lib: &[library::Entry], v: &str| {
        lib.iter()
            .position(|e| e.meta.version == v)
            .expect("difficulty present")
    };
    let mut host_idx = find_ver(&s.library, &host_version);
    let mut own_idx = find_ver(&s.library, &own_version);
    assert_ne!(host_idx, own_idx);

    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    s.mp = Some(multiplayer::joined(client, "freestyle pp"));
    s.scene = crate::screens::lobby::Lobby::scene();
    room.send(&ServerMsg::Welcome { id: 2 });

    let host_map = freestyle_lobby_map(&s.library[host_idx], true);
    room.send(&room_msg(Some(host_map.clone()), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map_entry == Some(host_idx))
    }));
    now += Duration::from_millis(16);
    frame(&mut s, now);

    s.click(crate::hit::Hit::LobbyDifficulty(own_idx), None);
    assert!(pump(&mut s, &mut now, &room, |m| {
        matches!(m, ClientMsg::Difficulty(Some(v)) if v == &own_version)
    }));
    assert_eq!(s.mp.as_ref().unwrap().playing_entry(), Some(own_idx));
    assert_eq!(s.offset_entry(), Some(own_idx));

    // Refreshing the library mid-lobby re-resolves both map_entry and picked difficulty.
    let mut reversed = songs.entries();
    reversed.reverse();
    s.use_library(reversed, None);
    host_idx = find_ver(&s.library, &host_version);
    own_idx = find_ver(&s.library, &own_version);
    assert_eq!(s.mp.as_ref().unwrap().map_entry, Some(host_idx));
    assert_eq!(s.mp.as_ref().unwrap().difficulty, Some(own_idx));
    assert_eq!(s.mp.as_ref().unwrap().playing_entry(), Some(own_idx));

    // Preparing with the host's map still loads the player's picked freestyle difficulty.
    room.send(&ServerMsg::Prepare(host_map.clone()));
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpWait"));
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Loaded(true)
    )));
    assert_eq!(
        s.scene.screen().and_then(|sc| sc.map_entry()),
        Some(own_idx)
    );
    assert_eq!(s.song_entry(), Some(own_idx));
    assert_eq!(s.offset_entry(), Some(own_idx));
    assert_eq!(
        s.live_map().map(|m| m.hash),
        Some(s.library[own_idx].hash())
    );
    let wait_presence = s.presence_text().expect("presence while waiting");
    assert!(
        wait_presence.0.contains(&own_version) || wait_presence.1.contains(&own_version),
        "presence names picked diff {own_version}: {wait_presence:?}"
    );

    room.send(&ServerMsg::Start {
        at: room.clock() + 100.0,
    });
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpPlay"));

    // Refreshing the library during active MpPlay updates the screen's entry index in place.
    s.use_library(songs.entries(), None);
    host_idx = find_ver(&s.library, &host_version);
    own_idx = find_ver(&s.library, &own_version);
    assert_eq!(
        s.scene.screen().and_then(|sc| sc.map_entry()),
        Some(own_idx)
    );

    // Hit 80 notes on stream (past low_od's 24 total notes) and read live PP while still playing.
    play_mp_notes(&mut s, &mut now, Player::Perfect, Some(80), None);
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        frame(&mut s, now);
        if harness::game(&s).is_some_and(|g| !g.live_pp_busy() && g.live_pp_value().is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let g = harness::game(&s).expect("still in MpPlay after 80 stream notes");
    let live = g.live_pp_value().expect("live pp calculated");
    let st = g.stats();
    let expected = reference_live_pp(
        &s.library[own_idx].path,
        g,
        st.great,
        st.ok,
        st.miss,
        st.max_combo,
    );
    let wrong_host = reference_live_pp(
        &s.library[host_idx].path,
        g,
        st.great,
        st.ok,
        st.miss,
        st.max_combo,
    );
    assert!(
        (live - expected).abs() < 1e-6,
        "live pp {live} should match picked difficulty {expected}"
    );
    assert!(
        (live - wrong_host).abs() > 1.0,
        "live pp {live} should not evaluate host difficulty {wrong_host}"
    );

    // Host preview set_match_start uses playing_entry (the host's freestyle pick).
    let host_room = FakeRoom::new();
    let (_h_songs, h_entries) =
        freestyle_pair_songs("mp-freestyle-host-preview", maps::low_od(), maps::stream());
    let mut hs = state_with(harness::config(), h_entries);
    let mut hnow = Instant::now();
    ready(&mut hs, &mut hnow);
    let h_host_idx = find_ver(&hs.library, &host_version);
    let h_own_idx = find_ver(&hs.library, &own_version);
    let h_client = net::Client::connect(&host_room.addr, "host", None).unwrap();
    hs.mp = Some(multiplayer::joined(h_client, "host preview"));
    hs.scene = crate::screens::lobby::Lobby::scene();
    host_room.send(&ServerMsg::Welcome { id: 1 });
    let mut h_map = freestyle_lobby_map(&hs.library[h_host_idx], true);
    h_map.from = Some(1234.0);
    host_room.send(&ServerMsg::Room {
        players: vec![player(1, "host", true)],
        map: Some(h_map),
        in_match: false,
        mapguessr: false,
        common: None,
        team: None,
        locked: false,
        slots: 16,
    });
    assert!(wait_for(&mut hs, &mut hnow, |s| {
        s.mp.as_ref()
            .is_some_and(|m| m.map_entry == Some(h_host_idx))
    }));
    hnow += Duration::from_millis(16);
    frame(&mut hs, hnow);
    hs.click(crate::hit::Hit::LobbyDifficulty(h_own_idx), None);
    assert!(pump(&mut hs, &mut hnow, &host_room, |m| {
        matches!(m, ClientMsg::Difficulty(Some(v)) if v == &own_version)
    }));
    press(&mut hs, KeyCode::KeyP, hnow);
    assert_eq!(scene_name(&hs), "Preview");
    assert_eq!(hs.preview_target(), Some(h_own_idx));
    let expected_from = hs.preview.marker(&hs.library[h_own_idx]);
    hs.set_match_start();
    assert!(pump(&mut hs, &mut hnow, &host_room, |m| matches!(
        m,
        ClientMsg::SelectMap(info) if info.from == expected_from
    )));
}

#[test]
fn a_finished_multiplayer_match_submits_its_score_and_clears() {
    let (server, score_seen) = super::flows::score_server(super::flows::FirstPlay::Kept);
    let host_chart = maps::low_od();
    let own_chart = maps::stream();
    let host_version = host_chart.name.to_string();
    let own_version = own_chart.name.to_string();
    let (_songs, entries) = freestyle_pair_songs("mp-score-submit", host_chart, own_chart);
    let (mut s, mut now) = connect_logged_in(&server, entries);

    let find_ver = |lib: &[library::Entry], v: &str| {
        lib.iter()
            .position(|e| e.meta.version == v)
            .expect("difficulty present")
    };
    let host_idx = find_ver(&s.library, &host_version);
    let own_idx = find_ver(&s.library, &own_version);
    let host_hash = s.library[host_idx].hash();
    let own_hash = s.library[own_idx].hash();

    let room = FakeRoom::new();
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    s.mp = Some(multiplayer::joined(client, "ranked lobby"));
    s.scene = crate::screens::lobby::Lobby::scene();
    room.send(&ServerMsg::Welcome { id: 2 });

    let host_map = freestyle_lobby_map(&s.library[host_idx], true);
    room.send(&room_msg(Some(host_map.clone()), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|m| m.map_entry == Some(host_idx))
    }));
    now += Duration::from_millis(16);
    frame(&mut s, now);
    s.click(crate::hit::Hit::LobbyDifficulty(own_idx), None);
    assert!(pump(&mut s, &mut now, &room, |m| {
        matches!(m, ClientMsg::Difficulty(Some(v)) if v == &own_version)
    }));

    room.send(&ServerMsg::Prepare(host_map));
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpWait"));
    assert!(pump(&mut s, &mut now, &room, |m| matches!(
        m,
        ClientMsg::Loaded(true)
    )));
    room.send(&ServerMsg::Start {
        at: room.clock() + 100.0,
    });
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpPlay"));

    play_mp_notes(&mut s, &mut now, Player::Perfect, None, None);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpResults"));

    assert_eq!(
        s.select.clears.get(own_hash),
        Some(crate::clears::Lamp::Perfect)
    );
    assert_eq!(
        s.select.clears.get(host_hash),
        None,
        "host diff must not receive clear lamp"
    );

    assert!(
        pump_online(&mut s, &mut now, |s| {
            s.submits.is_empty() && s.me.is_some() && !score_seen.lock().unwrap().submits.is_empty()
        }),
        "score submits online and updates player profile"
    );

    let seen = score_seen.lock().unwrap();
    assert_eq!(seen.marks_given.len(), 1);
    assert_eq!(seen.marks_given[0].0, own_hash);
    assert_eq!(seen.submits.len(), 1);
    let submit = &seen.submits[0];
    assert_eq!(submit.map.hash, own_hash);
    assert_eq!(submit.map.version, own_version);
    assert_eq!(submit.play_mark.as_deref(), Some("mark-1"));
    assert!(submit.pp.is_some(), "submitted score includes pp");
    assert!(
        seen.played.is_empty(),
        "submitted match must not also report Request::Played: {:?}",
        seen.played
    );
}

#[test]
fn ineligible_multiplayer_matches_do_not_submit_scores() {
    #[derive(Clone, Copy)]
    enum Case {
        Defense,
        StartPoint,
        Forfeit,
        FailedPlay,
        UnrankedMod,
    }

    let cases = [
        ("mp-ineligible-defense", Case::Defense),
        ("mp-ineligible-from", Case::StartPoint),
        ("mp-ineligible-forfeit", Case::Forfeit),
        ("mp-ineligible-failed", Case::FailedPlay),
        ("mp-ineligible-ov", Case::UnrankedMod),
    ];

    for (tag, case) in cases {
        let (server, score_seen) = super::flows::score_server(super::flows::FirstPlay::Kept);
        let chart = maps::basics();
        let beatmap = chart.beatmap();
        let start_ms = beatmap.notes[2].time;
        let songs = Songs::new(tag, &[chart]);
        let (mut s, mut now) = connect_logged_in(&server, songs.entries());
        let hash = s.library[0].hash();

        let room = FakeRoom::new();
        let client = net::Client::connect(&room.addr, "me", None).unwrap();
        s.mp = Some(multiplayer::joined(client, tag));
        s.scene = crate::screens::lobby::Lobby::scene();
        room.send(&ServerMsg::Welcome { id: 2 });

        let mut map = lobby_map(&s);
        match case {
            Case::Defense => map.defense = Some(net::Defense::DEFAULT),
            Case::StartPoint => map.from = Some(start_ms),
            Case::UnrankedMod => {
                map.host_mods = true;
                map.mods = vec!["OV".into()];
            }
            Case::Forfeit | Case::FailedPlay => {}
        }
        room.send(&room_msg(Some(map.clone()), false));
        assert!(wait_for(&mut s, &mut now, |s| {
            s.mp.as_ref().is_some_and(|m| m.map_entry == Some(0))
        }));
        room.send(&ServerMsg::Prepare(map));
        assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpWait"));
        assert!(pump(&mut s, &mut now, &room, |m| matches!(
            m,
            ClientMsg::Loaded(true)
        )));
        room.send(&ServerMsg::Start {
            at: room.clock() + 100.0,
        });
        assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpPlay"));

        match case {
            Case::Forfeit => {
                let target_note = beatmap
                    .notes
                    .iter()
                    .position(|n| n.time > 1500.0)
                    .unwrap_or(beatmap.notes.len() / 2);
                play_mp_notes(&mut s, &mut now, Player::Perfect, Some(target_note), None);
                press(&mut s, KeyCode::Escape, now);
                press(&mut s, KeyCode::Escape, now);
                assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpResults"));
            }
            Case::FailedPlay => {
                play_mp_notes(&mut s, &mut now, Player::Idle, None, None);
                assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpResults"));
            }
            Case::StartPoint => {
                play_mp_notes(&mut s, &mut now, Player::Perfect, None, Some(start_ms));
                assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpResults"));
            }
            Case::Defense | Case::UnrankedMod => {
                play_mp_notes(&mut s, &mut now, Player::Perfect, None, None);
                assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "MpResults"));
            }
        }

        assert!(
            pump_online(&mut s, &mut now, |_| {
                score_seen
                    .lock()
                    .unwrap()
                    .played
                    .contains(&(Some(hash), Some(online::AttemptEnd::Match)))
            }),
            "{tag}: Request::Played reports AttemptEnd::Match"
        );
        assert!(s.play_mark.is_none(), "{tag}: play_mark cleared");
        assert!(s.pp_prepared.is_idle(), "{tag}: pp_prepared cleared");
        assert!(s.submits.is_empty(), "{tag}: no pending score submits");

        let expected_lamp = match case {
            Case::FailedPlay => Some(crate::clears::Lamp::Failed),
            _ => None,
        };
        assert_eq!(
            s.select.clears.get(hash),
            expected_lamp,
            "{tag}: clear lamp"
        );

        let seen = score_seen.lock().unwrap();
        assert!(
            seen.submits.is_empty(),
            "{tag}: ineligible match must not submit a score: {:?}",
            seen.submits.len()
        );
        if matches!(case, Case::Defense | Case::StartPoint | Case::UnrankedMod) {
            assert!(
                seen.marks_given.is_empty(),
                "{tag}: ineligible match must not request PlayMark"
            );
        }
    }
}

#[test]
fn screenshot_uploads_and_downloads_time_out_when_the_body_stalls() {
    use std::io::{BufRead, Write};
    let stalled = |call: &dyn Fn(&str) -> Result<(), String>| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/shot", listener.local_addr().unwrap());
        let (release, waiting) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(&stream);
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\na")
                .unwrap();
            let _ = waiting.recv_timeout(std::time::Duration::from_secs(2));
        });
        let result = call(&url);
        let _ = release.send(());
        server.join().unwrap();
        result.unwrap_err().to_lowercase()
    };
    let timeout = std::time::Duration::from_millis(150);
    let upload = stalled(&|url| {
        crate::shots::upload_shot_to(url, "test-token", b"image", timeout).map(drop)
    });
    let download = stalled(&|url| crate::shots::fetch_shot_from(url, timeout).map(drop));
    let timed_out = |error: &str| error.contains("timeout") || error.contains("timed out");
    assert!(timed_out(&upload), "upload error: {upload}");
    assert!(timed_out(&download), "download error: {download}");
}

fn last_man_rules(hp: u16) -> taiko_proto::last_man::RoundRules {
    taiko_proto::last_man::RoundRules {
        hp,
        lives: 3,
        respawn_hp: 5000,
        regen_scale: 0.15,
        miss_scale: 1.0,
        combo_step: 100,
        grace_ms: 0,
    }
}

fn last_man_snapshot(finished: bool) -> taiko_proto::last_man::Snapshot {
    use taiko_proto::last_man::{Snapshot, Standing};

    let players = [
        ("Maeko", 9630, 3, None, 9981),
        ("Rin", 8200, 3, None, 9912),
        ("Kitsune", 6120, 2, None, 9720),
        ("Oniko", 3540, 1, None, 9503),
        ("Yuki", 2180, 1, None, 9155),
        ("Shiro", 0, 0, Some(5), 9215),
        ("Amane", 0, 0, Some(4), 8910),
        ("Kuro", 0, 0, Some(3), 8257),
    ];
    Snapshot {
        round: 6,
        rounds: 10,
        started: true,
        finished,
        winners: if finished { vec![1] } else { Vec::new() },
        players: players
            .into_iter()
            .enumerate()
            .map(
                |(index, (name, hp, lives, eliminated, accuracy))| Standing {
                    cheers: 0,
                    id: index as u32 + 1,
                    name: name.into(),
                    hp,
                    lives,
                    eliminated,
                    accuracy,
                    done: finished,
                    struck: false,
                    shielded: false,
                    curse: None,
                    lost: 0,
                    danger: false,
                    cut: None,
                },
            )
            .collect(),
        ..Default::default()
    }
}

/// Round 6 with us (Rin, id 2) out: a ghost, with the next round's twists to vote for.
fn ghost_snapshot(struck: bool) -> taiko_proto::last_man::Snapshot {
    use taiko_proto::last_man::Twist;

    let mut snapshot = last_man_snapshot(false);
    for row in &mut snapshot.players {
        if row.id == 2 {
            row.hp = 0;
            row.lives = 0;
            row.eliminated = Some(5);
            row.struck = struck;
        }
    }
    snapshot.twist = Some(Twist::Sprint);
    snapshot.twists = vec![Twist::Crumble, Twist::Sprint, Twist::Precision];
    snapshot
}

fn prepare_last_man(
    s: &mut State,
    now: &mut Instant,
    room: &FakeRoom,
    rules: taiko_proto::last_man::RoundRules,
    next_map: Option<net::MapInfo>,
) {
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    let mut session = multiplayer::joined(client, "The Last Man");
    session.last_man = Some(last_man::Session::default());
    s.mp = Some(session);
    s.scene = Lobby::scene();
    room.send(&ServerMsg::Welcome { id: 2 });
    let mut map = lobby_map(s);
    map.mods = vec!["AH".into()];
    map.host_mods = true;
    room.send(&room_msg(Some(map.clone()), true));
    assert!(pump(s, now, room, |msg| matches!(
        msg,
        ClientMsg::LastManHave { have: true, .. }
    )));
    room.send(&ServerMsg::LastManState(last_man_snapshot(false)));
    room.send(&ServerMsg::LastManPrepare {
        round: 6,
        map,
        rules,
        next_map,
        twist: None,
    });
    assert!(pump(s, now, room, |msg| matches!(
        msg,
        ClientMsg::LastManLoaded { round: 6, ok: true }
    )));
}

#[test]
fn a_map_downloaded_in_the_last_man_lobby_is_reported_for_the_event() {
    let room = FakeRoom::new();
    let songs = Songs::new("mp-last-man-download", &[maps::basics()]);
    let downloaded = songs.entries().remove(0);
    let mut s = state_with(harness::config(), Vec::new());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    let mut session = multiplayer::joined(client, "The Last Man");
    session.last_man = Some(last_man::Session::default());
    s.mp = Some(session);
    s.scene = Lobby::scene();
    room.send(&ServerMsg::Welcome { id: 2 });
    room.send(&room_msg(Some(entry_map(&downloaded)), false));
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg,
        ClientMsg::LastManHave { have: false, .. }
    )));

    let set = download::SetInfo {
        id: 1,
        artist: downloaded.meta.artist.clone(),
        title: downloaded.meta.title.clone(),
        creator: String::new(),
        status: String::new(),
        diffs: Vec::new(),
        play_count: 0,
        favourite_count: 0,
        rating: 0.0,
        ranked_date: String::new(),
        genre_id: None,
        language_id: None,
        custom: None,
    };
    s.add_downloaded(&set, downloaded.path.parent().unwrap());
    assert!(
        pump(&mut s, &mut now, &room, |msg| matches!(
            msg,
            ClientMsg::LastManHave { have: true, hash } if *hash == downloaded.hash()
        )),
        "the event lobby only takes LastManHave"
    );
}

fn start_last_man(
    s: &mut State,
    now: &mut Instant,
    room: &FakeRoom,
    rules: taiko_proto::last_man::RoundRules,
) {
    prepare_last_man(s, now, room, rules, None);
    start_prepared_last_man(s, now, room);
}

fn start_prepared_last_man(s: &mut State, now: &mut Instant, room: &FakeRoom) {
    room.send(&ServerMsg::LastManStart {
        round: 6,
        at: room.clock() + 150.0,
    });
    assert!(wait_for(s, now, |s| scene_name(s) == "MpPlay"));
}

#[test]
fn the_last_man_previews_round_one_then_shows_the_next_chart_and_its_download() {
    let songs = Songs::new("last-man-map-card", &[maps::basics()]);
    let path = &songs.paths[0];
    let text = std::fs::read_to_string(path)
        .unwrap()
        .replace("[Events]\n", "[Events]\n0,0,\"cover.png\",0,0\n");
    std::fs::write(path, text).unwrap();
    image::RgbImage::new(16, 9)
        .save(path.with_file_name("cover.png"))
        .unwrap();

    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    let mut session = multiplayer::joined(client, "The Last Man");
    session.last_man = Some(last_man::Session::default());
    s.mp = Some(session);
    s.scene = Lobby::scene();
    room.send(&ServerMsg::Welcome { id: 2 });
    let mut first = lobby_map(&s);
    first.rate = 1.25;
    first.mods = vec!["HD".into()];
    room.send(&room_msg(Some(first.clone()), false));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|mp| mp.have_map)
    }));
    settle(&mut s, &mut now);
    let card = frame(&mut s, now);
    assert!(
        card.pictures_wanted
            .contains(&render::path_picture_key(&path.with_file_name("cover.png")))
    );
    assert_eq!(s.preview_target(), Some(0));
    assert_eq!(s.preview_rate().0, 1.25);
    for text in [
        &first.title,
        &first.artist,
        "NOTES",
        "OD",
        "BPM",
        "LENGTH",
        "HD",
        "1.25x",
    ] {
        assert!(shows(&card, text), "missing {text}");
    }

    let problems = reviewed(&card, "lm-map-card", card.width);
    assert!(problems.is_empty(), "{problems:#?}");

    let mut next = map_info();
    next.title = "The next round".into();
    room.send(&ServerMsg::LastManPrepare {
        round: 1,
        map: first,
        rules: last_man_rules(10_000),
        next_map: Some(next.clone()),
        twist: None,
    });
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg,
        ClientMsg::LastManLoaded { round: 1, ok: true }
    )));
    assert!(shows(&frame(&mut s, now), "NOTES"));
    room.send(&ServerMsg::LastManStop { round: 1 });
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Lobby"));
    assert_eq!(s.preview_target(), None);
    let card = frame(&mut s, now);
    assert!(shows(&card, "The next round"));
    assert!(shows(&card, "5.25"));
    assert!(shows(&card, "Download map"));

    let (_download, rx) = std::sync::mpsc::channel();
    s.downloads.push(download::Job {
        set: download::SetInfo {
            id: next.set_id.unwrap(),
            title: next.title.clone(),
            artist: next.artist.clone(),
            ..Default::default()
        },
        done: Arc::new(std::sync::atomic::AtomicU64::new(42)),
        total: Arc::new(std::sync::atomic::AtomicU64::new(100)),
        rx,
        maps: Vec::new(),
        update: false,
        cancel: Arc::default(),
        old_version: Arc::default(),
    });
    let downloading = frame(&mut s, now);
    assert!(shows(&downloading, "downloading 42%"));
    #[cfg(target_os = "linux")]
    assert_snapshot("last-man-map-card", &screen(&downloading, &["fps"]));

    room.send(&room_msg(Some(next.clone()), true));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .and_then(|mp| mp.map.as_ref())
            .is_some_and(|map| map.hash == next.hash)
    }));
    assert!(shows(&frame(&mut s, now), "The next round"));
}

#[test]
fn the_last_man_waiting_card_has_falling_notes_behind_it_and_a_moving_disc_in_silence() {
    let songs = Songs::new("last-man-waiting-visuals", &[maps::basics()]);
    let mut config = harness::config();
    config.animations = true;
    let mut s = state_with(config, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    prepare_last_man(&mut s, &mut now, &room, last_man_rules(10_000), None);
    now += Duration::from_secs(1);
    let canvas = frame(&mut s, now);
    let notes = |c: &Canvas| {
        c.shapes
            .iter()
            .enumerate()
            .filter(|(_, shape)| {
                [rgba(crate::game::DON, 0.13), rgba(crate::game::KAT, 0.13)].contains(&shape.fill)
            })
            .map(|(i, shape)| (i, shape.center))
            .collect::<Vec<_>>()
    };
    let falling = notes(&canvas);
    let card = canvas
        .shapes
        .iter()
        .position(|shape| shape.fill == rgba(style::PANEL, 0.95) && shape.half == [210.0, 100.0])
        .unwrap();
    assert!(!falling.is_empty() && falling.iter().all(|(index, _)| *index < card));
    assert_eq!(falling, notes(&frame(&mut s, now)));
    let later = frame(&mut s, now + Duration::from_millis(350));
    let moved = notes(&later);
    assert_eq!(falling.len(), moved.len());
    assert!(
        falling
            .iter()
            .zip(moved)
            .all(|((_, [x, y]), (_, [x2, y2]))| {
                (*x - x2).abs() < 0.01 && (y2 > *y || *y > 480.0)
            })
    );
    let disc = |c: &Canvas| {
        c.shapes
            .iter()
            .filter(|shape| shape.fill == rgba(0x34344a, 0.86))
            .map(|shape| shape.center)
            .collect::<Vec<_>>()
    };
    let silent = disc(&canvas);
    assert!(!silent.is_empty());
    assert!(
        silent
            .iter()
            .all(|[x, y]| (*x - canvas.width / 2.0).abs() < 22.0 && (234.0..276.0).contains(y))
    );
    assert_ne!(silent, disc(&later));
}

#[test]
fn last_man_waiting_chat_shares_the_room_and_stays_beside_the_card() {
    let songs = Songs::new("last-man-wait-chat", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    prepare_last_man(&mut s, &mut now, &room, last_man_rules(10_000), None);
    let mut standings = last_man_snapshot(false);
    standings.load_left_ms = Some(32_000);
    room.send(&ServerMsg::LastManState(standings));
    room.send(&ServerMsg::Chat {
        from: "Maeko".into(),
        text: "still downloading".into(),
    });
    assert!(wait_for(&mut s, &mut now, |s| s
        .mp
        .as_ref()
        .unwrap()
        .chat_unread
        == 1));
    let closed = frame(&mut s, now);
    assert!(shows(&closed, "CHAT  1") && !shows(&closed, "still downloading"));

    press(&mut s, KeyCode::KeyT, now);
    for width in crate::layout_tests::WIDTHS.into_iter().chain([360.0]) {
        let c = frame_on(&mut s, now, width);
        assert!(
            shows(&c, "still") && shows(&c, "downloading") && shows(&c, "left to load the map"),
            "{width}: {}",
            screen(&c, &[])
        );
        let panel = s
            .hits
            .iter()
            .find(|h| h.hit == hit::Hit::EventChatPanel)
            .unwrap()
            .rect;
        let intro = c
            .shapes
            .iter()
            .find(|shape| {
                shape.fill == rgba(style::PANEL, 0.95)
                    && shape.center[1] > 230.0
                    && shape.half[1] > 80.0
            })
            .unwrap();
        assert!(panel[0] > intro.center[0] + intro.half[0] && panel[0] + panel[2] < width);
    }
    assert_eq!(s.mp.as_ref().unwrap().chat_unread, 0);
    type_text(&mut s, "take your time", now);
    press(&mut s, KeyCode::Tab, now);
    press(&mut s, KeyCode::Enter, now);
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg, ClientMsg::Chat(text) if text == "take your time"
    )));
    assert_eq!(scene_name(&s), "MpWait");

    press(&mut s, KeyCode::Escape, now);
    assert!(!shows(&frame(&mut s, now), "still downloading"));
    assert_eq!(scene_name(&s), "MpWait");
    click_drawn(&mut s, hit::Hit::EventChatToggle);
    type_text(&mut s, "draft", now);
    start_prepared_last_man(&mut s, &mut now, &room);
    assert!(s.mp.as_ref().unwrap().chat_input.is_none());
}

#[test]
fn a_last_man_round_plays_at_its_own_rate_and_mods_whatever_song_select_holds() {
    let songs = Songs::new("last-man-own-settings", &[maps::basics()]);
    let mut config = harness::config();
    config.rate = 1.4;
    config.mods.toggle(mods::Mod::Hidden);
    config.scroll_speed = 1.7;
    let mut s = state_with(config, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    prepare_last_man(&mut s, &mut now, &room, last_man_rules(10_000), None);
    start_prepared_last_man(&mut s, &mut now, &room);
    let game = harness::game(&s).unwrap();
    assert_eq!(game.rate(), 1.0);
    assert_eq!(game.mods().list(), ["AH"]);
    // Scroll speed only changes how far ahead the notes show: it stays the player's own.
    assert_eq!(game.scroll_speed(), 1.7);
}

#[test]
fn between_last_man_rounds_a_player_stays_on_the_card_while_the_next_map_comes() {
    use screens::mp_wait::MpWait;

    let songs = Songs::new("last-man-between-rounds", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    prepare_last_man(&mut s, &mut now, &room, last_man_rules(10_000), None);
    start_prepared_last_man(&mut s, &mut now, &room);
    room.send(&ServerMsg::LastManStop { round: 6 });
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "LastManFinale"));

    let mut missing = map_info();
    missing.set_id = Some(987_654);
    missing.title = "The next round".into();
    room.send(&room_msg(Some(missing), true));
    let mut next_round = last_man_snapshot(false);
    next_round.round = 7;
    room.send(&ServerMsg::LastManState(next_round));
    assert!(wait_for(&mut s, &mut now, |s| s
        .scene
        .screen_as::<MpWait>()
        .is_some_and(MpWait::is_fetching)));
    let card = frame(&mut s, now);
    assert!(shows(&card, "The next round") && shows(&card, "ROUND 7/10"));
    press(&mut s, KeyCode::KeyT, now);
    assert!(s.scene.screen_as::<MpWait>().unwrap().chat.open);

    let mut map = lobby_map(&s);
    map.mods = vec!["AH".into()];
    map.host_mods = true;
    room.send(&room_msg(Some(map.clone()), true));
    room.send(&ServerMsg::LastManPrepare {
        round: 7,
        map,
        rules: last_man_rules(10_000),
        next_map: None,
        twist: None,
    });
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg,
        ClientMsg::LastManLoaded { round: 7, ok: true }
    )));
    let waiting = s.scene.screen_as::<MpWait>().unwrap();
    assert_eq!(waiting.event_round(), Some(7));
    assert!(waiting.chat.open, "the card keeps its chat");
}

#[test]
fn a_last_man_round_does_not_fetch_the_next_chart_while_it_plays() {
    let songs = Songs::new("last-man-no-prefetch", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    let mut next = map_info();
    next.title = "The next round".into();
    next.set_id = Some(987_654);
    prepare_last_man(&mut s, &mut now, &room, last_man_rules(10_000), Some(next));
    start_prepared_last_man(&mut s, &mut now, &room);
    assert!(s.downloads.is_empty());
    assert!(!s.lobby_lookup.is_busy());
}

#[test]
fn the_last_man_cues_the_server_countdown_once_for_both_start_leads() {
    for lead in [10_u32, 5, 3] {
        let songs = Songs::new("last-man-countdown", &[maps::basics()]);
        let mut s = state_with(harness::config(), songs.entries());
        s.focused = false;
        s.cfg.lobby_alerts = true;
        let mut now = Instant::now();
        ready(&mut s, &mut now);
        let room = FakeRoom::new();
        prepare_last_man(&mut s, &mut now, &room, last_man_rules(10_000), None);
        let audio = audio::Engine::silent_for_tests(48_000);
        let commands = audio.commands_for_tests();
        s.audio = Some(audio);
        let sounds = || {
            commands
                .try_iter()
                .filter_map(|cmd| match cmd {
                    audio::Cmd::Sfx(sound, _) => Some(sound),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(!s.want_attention, "loading is silent");
        assert!(sounds().is_empty());
        let ahead = now.saturating_duration_since(Instant::now());
        let at = room.clock() + (ahead.as_secs_f64() + f64::from(lead)) * 1000.0 - 100.0;
        room.send(&ServerMsg::LastManStart { round: 5, at });
        room.send(&ServerMsg::LastManStart { round: 6, at });
        let start_time = |s: &State| {
            s.scene
                .screen_as::<screens::mp_wait::MpWait>()
                .and_then(|wait| wait.start)
        };
        assert!(wait_for(&mut s, &mut now, |s| start_time(s).is_some()));
        assert!(
            std::mem::take(&mut s.want_attention),
            "the match-start alert fired"
        );
        let start = start_time(&s).unwrap();
        // The start is placed by the wall clock and the frames run on their own clock, so on a
        // slow runner the frame that met the start can already stand in a ticked second (the
        // lead's, or the one before it): that second's tick is heard there, not again later.
        let first = crate::last_man::round_seconds(start.saturating_duration_since(now));
        let early: &[audio::Sfx] = if first <= crate::last_man::TICKED_SECONDS {
            &[audio::Sfx::LastManTick]
        } else {
            &[]
        };
        assert_eq!(
            sounds(),
            early,
            "the frame that met the start, {first} s before it"
        );
        room.send(&ServerMsg::LastManStart {
            round: 6,
            at: at + 1000.0,
        });
        for seconds in (1..=lead).rev() {
            let tick = start - Duration::from_millis(u64::from(seconds) * 1000 - 250);
            let countdown = frame(&mut s, tick);
            assert!(
                countdown
                    .texts
                    .iter()
                    .any(|(_, text)| text == &seconds.to_string())
            );
            assert_eq!(scene_name(&s), "MpWait");
            let heard: &[audio::Sfx] = if seconds < first {
                &[audio::Sfx::LastManTick]
            } else {
                &[]
            };
            assert_eq!(sounds(), heard, "count {seconds}");
            frame(&mut s, tick + Duration::from_millis(25));
            assert!(sounds().is_empty(), "count {seconds} repeated");
            #[cfg(target_os = "linux")]
            if lead == 5 && seconds == 5 {
                assert_snapshot("last-man-countdown", &screen(&countdown, &["fps"]));
            }
        }
        assert_eq!(start_time(&s), Some(start));
        assert!(!s.want_attention, "duplicate start is silent");
        frame(&mut s, start);
        assert_eq!(scene_name(&s), "MpPlay");
        assert_eq!(sounds(), [audio::Sfx::LastManGo]);
        frame(&mut s, start + Duration::from_millis(50));
        assert!(sounds().is_empty());
    }
}

#[test]
fn last_man_spectators_and_ghosts_do_not_hear_the_round_countdown() {
    for spectator in [false, true] {
        let (mut s, mut now, room) = ghost_lobby(true);
        let mut lobby = room_msg(None, true);
        if let ServerMsg::Room { players, .. } = &mut lobby {
            players[0].status = net::Status::Playing;
            players[1].spectator = spectator;
        }
        room.send(&lobby);
        let mut standings = ghost_snapshot(false);
        if spectator {
            standings.players.retain(|p| p.id != 2);
        }
        room.send(&ServerMsg::LastManState(standings));
        assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.round == 6));
        let audio = audio::Engine::silent_for_tests(48_000);
        let commands = audio.commands_for_tests();
        s.audio = Some(audio);
        room.send(&ServerMsg::LastManStart {
            round: 6,
            at: room.clock() + 3000.0,
        });
        room.send(&ServerMsg::Chat {
            from: "host".into(),
            text: "go".into(),
        });
        assert!(wait_for(&mut s, &mut now, |s| !s
            .mp
            .as_ref()
            .unwrap()
            .chat
            .is_empty()));
        for seconds in 0..=4 {
            frame(&mut s, now + Duration::from_secs(seconds));
        }
        assert_eq!(scene_name(&s), "Lobby");
        assert!(
            commands
                .try_iter()
                .all(|cmd| !matches!(cmd, audio::Cmd::Sfx(..)))
        );
    }
}

#[test]
fn the_last_man_countdown_ticks_nothing_before_its_ten_seconds() {
    let songs = Songs::new("last-man-countdown-offset", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    prepare_last_man(&mut s, &mut now, &room, last_man_rules(10_000), None);
    let audio = audio::Engine::silent_for_tests(48_000);
    let commands = audio.commands_for_tests();
    s.audio = Some(audio);
    let ticks = || {
        commands
            .try_iter()
            .filter(|cmd| matches!(cmd, audio::Cmd::Sfx(audio::Sfx::LastManTick, _)))
            .count()
    };
    // A clock offset puts the start a bit over the server's ten-second lead away.
    let ahead = now.saturating_duration_since(Instant::now());
    room.send(&ServerMsg::LastManStart {
        round: 6,
        at: room.clock() + (ahead.as_secs_f64() + 10.6) * 1000.0,
    });
    let start_time = |s: &State| {
        s.scene
            .screen_as::<screens::mp_wait::MpWait>()
            .and_then(|wait| wait.start)
    };
    assert!(wait_for(&mut s, &mut now, |s| start_time(s).is_some()));
    let start = start_time(&s).unwrap();
    frame(&mut s, start - Duration::from_millis(10_400));
    assert_eq!(ticks(), 0, "no tick for an eleventh second");
    frame(&mut s, start - Duration::from_millis(9_750));
    assert_eq!(ticks(), 1);
}

#[test]
fn the_last_man_skips_a_long_intro_once_more_than_half_of_the_round_asks() {
    let mut chart = maps::basics();
    chart.name = "long-intro";
    chart.objects = (0..32).map(|k| maps::Obj::Don(8_000 + k * 150)).collect();
    let songs = Songs::new("last-man-intro-skip", &[chart]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    prepare_last_man(&mut s, &mut now, &room, last_man_rules(10_000), None);
    // Frames run ahead of the wall clock: the start is a second past the frames' time.
    let ahead = now.saturating_duration_since(Instant::now());
    room.send(&ServerMsg::LastManStart {
        round: 6,
        at: room.clock() + ahead.as_secs_f64() * 1000.0 + 1000.0,
    });
    let start_time = |s: &State| {
        s.scene
            .screen_as::<screens::mp_wait::MpWait>()
            .and_then(|wait| wait.start)
    };
    assert!(wait_for(&mut s, &mut now, |s| start_time(s).is_some()));
    let start = start_time(&s).unwrap();
    frame(&mut s, start);
    assert_eq!(scene_name(&s), "MpPlay");
    now = start + Duration::from_millis(500);
    assert!(shows(
        &frame(&mut s, now),
        "Space: vote to skip (more than half must)"
    ));

    press(&mut s, KeyCode::Space, now);
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg,
        ClientMsg::Skipped
    )));
    room.send(&ServerMsg::SkipVotes { votes: 1, of: 3 });
    assert!(wait_for(&mut s, &mut now, |s| s
        .mp
        .as_ref()
        .is_some_and(|mp| mp.skip_votes.is_some())));
    now += Duration::from_millis(100);
    assert!(shows(
        &frame(&mut s, now),
        "SKIP 1/3  more than half skips it"
    ));
    let time = |s: &State| s.play.as_deref().map_or(0.0, |game| game.time());
    assert!(time(&s) < 3_000.0);

    room.send(&ServerMsg::SkipNow);
    assert!(
        wait_for(&mut s, &mut now, |s| time(s) > 5_000.0),
        "skipped to the notes"
    );
    assert!(s.mp.as_ref().unwrap().skip_votes.is_none());
}

#[test]
fn the_last_man_lobby_says_a_lone_player_plays_a_solo_run_in_each_language() {
    use crate::lang::Lang;

    let mut s = state_with(harness::config(), Vec::new());
    let room = FakeRoom::new();
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    let mut session = multiplayer::joined(client, "The Last Man");
    session.last_man = Some(last_man::Session::default());
    s.mp = Some(session);
    s.scene = Lobby::scene();

    for (language, minimum) in [
        (Lang::En, "alone: a solo run, no winner"),
        (Lang::Ru, "в одиночку: соло-забег без победителя"),
        (Lang::Ja, "1人ならソロラン（勝者なし）"),
        (Lang::ZhCn, "一人则为单人挑战，不设胜者"),
    ] {
        s.cfg.language = language;
        let canvas = frame(&mut s, Instant::now());
        assert!(
            screen(&canvas, &[]).contains(minimum),
            "{}",
            language.code()
        );
    }

    s.cfg.language = Lang::En;
    let mut forming = last_man_snapshot(false);
    forming.started = false;
    forming.finished = false;
    s.mp.as_mut().unwrap().last_man.as_mut().unwrap().snapshot = forming;
    let text = screen(&frame(&mut s, Instant::now()), &[]);
    assert!(text.contains("Saturday 15:00 UTC"), "{text}");
    assert!(!text.contains("solo run"), "{text}");
}

#[test]
fn the_last_man_hit_drains_hp_and_a_miss_spends_a_life_without_restarting() {
    let songs = Songs::new("last-man-lives", &[maps::stream()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(1800));
    room.send(&ServerMsg::LastManHit {
        round: 6,
        from: 1,
        target: 2,
        amount: 800,
        sequence: 1,
    });
    assert!(wait_for(&mut s, &mut now, |s| {
        harness::game(s).is_some_and(|g| (g.hp() - 0.1).abs() < 1e-8)
    }));
    assert!(shows(&frame(&mut s, now), "Hit by Maeko"));
    assert!(wait_for(&mut s, &mut now, |s| {
        harness::game(s)
            .and_then(Game::event_health)
            .is_some_and(|hp| hp.losses == 1)
    }));
    let shown = screen(&frame(&mut s, now), &[]);
    assert!(shown.contains("Life lost: 2 left"), "{shown}");
    let g = harness::game(&s).unwrap();
    assert_eq!(g.hp(), 0.5);
    assert_eq!(g.event_health().unwrap().lives, 2);
    assert!(!g.failed());
    assert!(g.time() > g.map().notes[0].time);
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg, ClientMsg::LastManReport(report) if report.received == 1 && report.losses == 1
    )));
}

#[test]
fn the_last_man_life_loss_pulses_twice_and_shows_the_respawn_grace() {
    let songs = Songs::new("last-man-grace", &[maps::stream()]);
    let mut cfg = harness::config();
    cfg.animations = true;
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    let mut rules = last_man_rules(1_800);
    rules.grace_ms = 2_400;
    prepare_last_man(&mut s, &mut now, &room, rules, None);
    assert!(shows(
        &frame(&mut s, now),
        "After losing a life · 2.4s safe"
    ));
    start_prepared_last_man(&mut s, &mut now, &room);
    room.send(&ServerMsg::LastManHit {
        round: 6,
        from: 1,
        target: 2,
        amount: 2_000,
        sequence: 1,
    });
    assert!(wait_for(&mut s, &mut now, |s| {
        harness::game(s).is_some_and(|g| g.event_grace_left_ms() > 0.0)
    }));
    let pulse = |canvas: &Canvas| {
        let rgb = rgba(0xff3055, 1.0);
        canvas.shapes.iter().any(|shape| {
            shape.fill[..3] == rgb[..3] && shape.fill[3] > 0.04 && shape.half[1] > 200.0
        })
    };
    let lost = now;
    let at = |ms| lost + Duration::from_millis(ms);
    let first = frame(&mut s, at(150));
    assert!(pulse(&first));
    assert!(shows(&first, "Life lost: 2 left"));
    assert!(shows(&first, "Invulnerable "));
    assert!(!pulse(&frame(&mut s, at(320))));
    assert!(pulse(&frame(&mut s, at(450))));
    s.cfg.calm_maps = true;
    let calm = frame(&mut s, at(480));
    assert!(!pulse(&calm));
    assert!(shows(&calm, "Invulnerable "));
    s.cfg.calm_maps = false;
    assert!(!pulse(&frame(&mut s, at(660))));
    assert!(!shows(&frame(&mut s, at(2_500)), "Invulnerable "));
}

#[test]
fn the_last_life_pulses_before_the_last_man_returns_an_eliminated_player_to_the_lobby() {
    let songs = Songs::new("last-man-final-life", &[maps::stream()]);
    let mut cfg = harness::config();
    cfg.animations = true;
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    let mut rules = last_man_rules(4_000);
    rules.lives = 1;
    start_last_man(&mut s, &mut now, &room, rules);
    room.send(&ServerMsg::LastManHit {
        round: 6,
        from: 1,
        target: 2,
        amount: 5_000,
        sequence: 1,
    });
    room.send(&ServerMsg::LastManState(ghost_snapshot(false)));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).is_eliminated(Some(2))));
    assert_eq!(scene_name(&s), "LastManFinale");
    let impact = frame(&mut s, now + Duration::from_millis(150));
    assert!(shows(&impact, "Last life lost: you're out"));
    assert!(impact.shapes.iter().any(|shape| {
        shape.fill[..3] == rgba(0xff3055, 1.0)[..3] && shape.fill[3] > 0.04 && shape.half[1] > 200.0
    }));
    frame(&mut s, now + Duration::from_millis(700));
    assert_eq!(scene_name(&s), "Lobby");
}

fn finish_last_man_ceremony(s: &mut State, now: &mut Instant) {
    assert_eq!(scene_name(s), "LastManFinale");
    frame(s, *now);
    *now += Duration::from_secs(2);
    frame(s, *now);
    assert_eq!(scene_name(s), "LastManResults");
    settle(s, now);
}

#[test]
fn the_last_man_finishes_in_the_room_without_ranked_submission() {
    let (server, score_seen) = super::flows::score_server(super::flows::FirstPlay::Kept);
    let songs = Songs::new("last-man-finish", &[maps::basics()]);
    let (mut s, mut now) = connect_logged_in(&server, songs.entries());
    let hash = s.library[0].hash();
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(10_000));
    play_mp_notes(&mut s, &mut now, Player::Perfect, None, None);
    assert!(
        pump(&mut s, &mut now, &room, |msg| matches!(
            msg, ClientMsg::LastManReport(report) if report.finished && report.great > 0
        )),
        "no completed event report from {}: {:?}",
        scene_name(&s),
        room.received().iter().rev().take(4).collect::<Vec<_>>()
    );
    room.send(&ServerMsg::LastManStop { round: 6 });
    room.send(&ServerMsg::LastManState(last_man_snapshot(true)));
    assert!(wait_for(&mut s, &mut now, |s| s
        .mp
        .as_ref()
        .and_then(|mp| mp.last_man.as_ref())
        .is_some_and(|event| event.snapshot.finished)));
    finish_last_man_ceremony(&mut s, &mut now);
    assert!(shows(&frame(&mut s, now), "Final standings"));
    assert!(s.select.clears.get(hash).is_none());
    assert!(s.play_mark.is_none());
    assert!(s.submits.is_empty());
    let seen = score_seen.lock().unwrap();
    assert!(seen.marks_given.is_empty());
    assert!(seen.submits.is_empty());
    assert!(seen.played.is_empty());
}

#[test]
fn the_last_man_freezes_the_chart_and_shows_the_winner_stats_and_medals() {
    use crate::screens::last_man_results::Finale;
    let songs = Songs::new("last-man-ceremony", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(10_000));
    for (from, target) in [(1, 2), (2, 3), (2, 3)] {
        room.send(&ServerMsg::LastManHit {
            round: 6,
            from,
            target,
            amount: 300,
            sequence: 1,
        });
    }
    let before = harness::game(&s).unwrap().time();
    room.send(&ServerMsg::LastManStop { round: 6 });
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "LastManFinale"));
    let frozen = |s: &State| s.scene.screen_as::<Finale>().and_then(Finale::frozen_time);
    let chart_time = frozen(&s).unwrap();
    assert!(chart_time >= before);
    let mut standings = last_man_snapshot(true);
    standings.players.swap(0, 1);
    standings.winners = vec![2];
    room.send(&ServerMsg::LastManState(standings.clone()));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s)
        .snapshot
        .finished));
    let finale = frame(&mut s, now);
    assert!(shows(&finale, "LAST ONE STANDING"));
    now += Duration::from_millis(200);
    frame(&mut s, now);
    assert_eq!(frozen(&s), Some(chart_time), "the chart stays frozen");

    let medal = online::MedalNote {
        id: "v_last_man_winner".into(),
        name: std::array::from_fn(|_| "A golden crown".into()),
        tier: 4,
        ..Default::default()
    };
    s.social_down(Down::Medals(vec![medal.clone()]));
    finish_last_man_ceremony(&mut s, &mut now);
    s.social_down(Down::Medals(vec![medal]));
    assert!(!s.unlock.busy());
    let ceremony = frame(&mut s, now);
    for key in [KeyCode::Enter, KeyCode::Escape] {
        assert!(
            ceremony
                .hits
                .iter()
                .any(|hit| hit.hit == crate::hit::Hit::Key(key))
        );
    }
    for label in [
        "1. Rin",
        "Placed #1",
        "Rounds survived 6/6",
        "Accuracy 99.12%",
        "1 dealt · 1 received",
        "Medals earned",
        "A golden crown",
    ] {
        assert!(shows(&ceremony, label), "missing {label}");
    }
    assert_eq!(event_of(&s).medals.len(), 1);
    #[cfg(target_os = "linux")]
    assert_snapshot("last-man-ceremony", &screen(&ceremony, &["fps"]));

    s.click(crate::hit::Hit::Key(KeyCode::Enter), None);
    assert_eq!(scene_name(&s), "Lobby");
    room.send(&ServerMsg::LastManState(standings));
    let lobby = frame(&mut s, now);
    assert!(shows(&lobby, "View results"));
    s.click(crate::hit::Hit::Key(KeyCode::Enter), None);
    assert_eq!(scene_name(&s), "LastManResults");
    frame(&mut s, now);
    s.click(crate::hit::Hit::Key(KeyCode::Escape), None);
    assert_eq!(scene_name(&s), "MpMenu");
    assert!(s.mp.is_none());
}

#[test]
fn the_last_man_presents_solo_runs_spectators_and_eliminated_players() {
    for (count, id, eliminated, finale, summary) in [
        (1, 1, false, "Solo run complete", "Your run"),
        (8, 99, false, "Event complete", "Spectator"),
        (8, 2, true, "ELIMINATED · #4", "Placed #4"),
    ] {
        let (mut s, mut now, room) = ghost_lobby(true);
        room.send(&ServerMsg::Welcome { id });
        let mut standings = last_man_snapshot(true);
        standings.players.truncate(count);
        if count == 1 {
            standings.winners.clear();
        }
        if eliminated {
            standings.players.swap(1, 3);
            standings.players[3].eliminated = Some(5);
        }
        room.send(&ServerMsg::LastManState(standings));
        assert!(wait_for(&mut s, &mut now, |s| event_of(s)
            .snapshot
            .finished));
        assert!(shows(&frame(&mut s, now), finale));
        finish_last_man_ceremony(&mut s, &mut now);
        let card = frame(&mut s, now);
        assert!(shows(&card, summary));
        assert_eq!(event_of(&s).winners().len(), usize::from(count > 1));
        if eliminated {
            assert!(shows(&card, "Rounds survived 4/6"));
        }
        if id == 99 {
            assert!(!shows(&card, "Rounds survived"));
        }
    }
}

#[test]
fn the_last_man_finale_and_ceremony_use_the_declared_shared_winners() {
    for winners in [vec![3, 2], vec![2, 3, 4, 5], Vec::new()] {
        let (mut s, mut now, room) = ghost_lobby(true);
        let mut standings = last_man_snapshot(true);
        standings.winners.clone_from(&winners);
        if winners.is_empty() {
            for player in &mut standings.players {
                player.lives = 0;
                player.hp = 0;
                player.eliminated = Some(6);
            }
        }
        room.send(&ServerMsg::LastManState(standings));
        assert!(wait_for(&mut s, &mut now, |s| event_of(s)
            .snapshot
            .finished));
        let finale = frame(&mut s, now);
        assert!(!shows(&finale, "LAST ONE STANDING"));
        if !winners.is_empty() {
            assert!(shows(&finale, "Shared win"));
            assert!(shows(&finale, "Rin, Kitsune"));
        }
        finish_last_man_ceremony(&mut s, &mut now);
        let ceremony = frame(&mut s, now);
        if winners.is_empty() {
            assert!(shows(&ceremony, "No winner"));
            assert!(!shows(&ceremony, "Shared win"));
        } else {
            assert!(shows(&ceremony, "Shared win"));
            assert!(shows(&ceremony, "Placed #1"));
            assert!(shows(&ceremony, "1. Rin"));
            assert!(shows(&ceremony, "1. Kitsune"));
            assert!(!shows(&ceremony, "1. Maeko"));
            if winners.len() > 3 {
                assert!(shows(&ceremony, "1. Oniko"));
                assert!(shows(&ceremony, "1. Yuki"));
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_last_man_sidebar_and_final_standings_fit_at_every_lobby_width() {
    let songs = Songs::new("last-man-layout", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(8200));
    let first = harness::game(&s).unwrap().map().notes[0].time;
    assert!(run_until(
        &mut s,
        &mut now,
        Duration::from_millis(16),
        500,
        |s| { harness::game(s).is_some_and(|g| g.time() >= first - 240.0) }
    ));
    let mut audit = String::new();
    for width in crate::layout_tests::WIDTHS {
        writeln!(audit, "playing {width}").unwrap();
        let c = frame_on(&mut s, now, width);
        let event_text = screen(&c, &[])
            .lines()
            .filter(|line| {
                let y = line.get(10..14).and_then(|y| y.trim().parse::<i32>().ok());
                y.is_some_and(|y| (265..415).contains(&y))
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(event_text.contains("Maeko"));
        assert!(event_text.contains("> Rin"));
        assert!(!event_text.contains("Kuro"));
        assert_eq!(event_text.matches("> ").count(), 1);
        writeln!(audit, "{event_text}").unwrap();
    }
    room.send(&ServerMsg::LastManStop { round: 6 });
    room.send(&ServerMsg::LastManState(last_man_snapshot(true)));
    assert!(wait_for(&mut s, &mut now, |s| s
        .mp
        .as_ref()
        .and_then(|mp| mp.last_man.as_ref())
        .is_some_and(|event| event.snapshot.finished)));
    finish_last_man_ceremony(&mut s, &mut now);
    press(&mut s, KeyCode::Enter, now);
    assert_eq!(scene_name(&s), "Lobby");
    for width in crate::layout_tests::WIDTHS {
        writeln!(audit, "standings {width}").unwrap();
        settle_on(&mut s, &mut now, width);
        let c = frame_on(&mut s, now, width);
        let standings = screen(&c, &["fps"]);
        assert!(standings.contains("> 2. Rin"));
        assert_eq!(standings.matches("> ").count(), 1);
        write!(audit, "{standings}").unwrap();
    }
    assert_snapshot("last-man-layout", &audit);
}

fn ghost_lobby(ghosts: bool) -> (State, Instant, FakeRoom) {
    ghost_lobby_with_library(ghosts, Vec::new())
}

fn ghost_lobby_with_library(ghosts: bool, library: Vec<Entry>) -> (State, Instant, FakeRoom) {
    let mut s = state_with(harness::config(), library);
    let now = Instant::now();
    let room = FakeRoom::new();
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    let mut session = multiplayer::joined(client, "The Last Man");
    session.last_man = Some(last_man::Session::default());
    s.mp = Some(session);
    s.scene = Lobby::scene();
    s.last_man_ghosts = ghosts;
    room.send(&ServerMsg::Welcome { id: 2 });
    let mut playing = player(1, "Maeko", false);
    playing.status = net::Status::Playing;
    room.send(&ServerMsg::Room {
        players: vec![playing, player(2, "me", false)],
        map: None,
        in_match: true,
        mapguessr: false,
        common: None,
        team: None,
        locked: false,
        slots: 46,
    });
    (s, now, room)
}

fn strike_targets(c: &Canvas) -> Vec<u32> {
    c.hits
        .iter()
        .filter_map(|h| match h.hit {
            crate::hit::Hit::LastManStrike(id) => Some(id),
            _ => None,
        })
        .collect()
}

#[test]
fn a_last_man_ghost_strikes_an_alive_player_and_votes_for_the_next_twist() {
    use taiko_proto::last_man::Twist;

    let (mut s, mut now, room) = ghost_lobby(true);
    room.send(&ServerMsg::LastManState(ghost_snapshot(false)));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|mp| {
            mp.players.len() == 2 && mp.last_man.as_ref().unwrap().snapshot.round == 6
        })
    }));
    let c = frame(&mut s, now);
    assert!(shows(&c, "click a player to strike"));
    assert!(shows(&c, "The Last Man"));
    assert!(shows(&c, "R6/10"));
    assert!(shows(&c, "Sprint"));
    // Alive players only, never ourselves.
    assert_eq!(strike_targets(&c), [1, 3, 4, 5]);
    assert_snapshot("last-man-ghost", &screen(&c, &["fps"]));

    s.click(crate::hit::Hit::LastManStrike(3), None);
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg,
        ClientMsg::LastManStrike {
            round: 6,
            target: 3
        }
    )));
    s.click(crate::hit::Hit::LastManVote(2), None);
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg,
        ClientMsg::LastManVote {
            round: 6,
            twist: Twist::Precision
        }
    )));

    // The strike is spent for this round: the board says so and takes no more.
    room.send(&ServerMsg::LastManState(ghost_snapshot(true)));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .unwrap()
            .last_man
            .as_ref()
            .unwrap()
            .snapshot
            .players[1]
            .struck
    }));
    let c = frame(&mut s, now);
    assert!(strike_targets(&c).is_empty());
    assert!(shows(&c, "you strike once in each round"));
}

#[test]
fn the_last_man_play_overlay_cycles_with_tab_and_respects_scoreboard_hud() {
    let songs = Songs::new("last-man-tab", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(8200));

    // Compact mode (default): shows neighbors around Rin, hides distant eliminated Kuro.
    let c = frame(&mut s, now);
    assert!(shows(&c, "R6/10"));
    assert!(shows(&c, "> Rin"));
    assert!(!shows(&c, "Kuro"));

    // Tab -> Minimal: keeps round/alive pill, drops individual rows.
    press(&mut s, KeyCode::Tab, now);
    let c = frame(&mut s, now);
    assert!(shows(&c, "R6/10"));
    assert!(!shows(&c, "> Rin"));

    // Tab -> Hidden: hides the overlay completely.
    press(&mut s, KeyCode::Tab, now);
    let c = frame(&mut s, now);
    assert!(!shows(&c, "R6/10"));
    assert!(!shows(&c, "> Rin"));

    // Tab -> Compact again.
    press(&mut s, KeyCode::Tab, now);
    let c = frame(&mut s, now);
    assert!(shows(&c, "R6/10"));
    assert!(shows(&c, "> Rin"));

    // Shift+Tab (interface hidden) hides the overlay via Part::Scoreboard.
    s.cfg.interface_hidden = true;
    let c = frame(&mut s, now);
    assert!(!shows(&c, "R6/10"));
    assert!(!shows(&c, "> Rin"));
}

#[test]
fn the_last_man_play_panel_ranks_the_table_by_points_lost_and_marks_strike_relationships() {
    let songs = Songs::new("last-man-play-ranks", &[maps::stream()]);
    let mut cfg = harness::config();
    cfg.animations = true;
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(8_200));
    let mut standings = last_man_snapshot(false);
    // Points lost order the table whatever the HP: Maeko, Kitsune, Rin, Oniko, Yuki.
    for (row, lost) in standings.players.iter_mut().zip([2, 6, 4, 8, 10]) {
        row.lost = lost;
    }
    standings.players[2].shielded = true;
    standings.players.reverse();
    room.send(&ServerMsg::LastManState(standings.clone()));
    assert!(wait_for(&mut s, &mut now, |s| {
        event_of(s).snapshot.players[0].name == "Kuro"
    }));
    let position = |c: &Canvas, name: &str| {
        c.texts.iter().find_map(|(range, text)| {
            let shape = c.shapes.get(range.start)?;
            (text == name && shape.center[1] > 298.0).then_some(shape.center)
        })
    };
    now += Duration::from_millis(500);
    let before = frame(&mut s, now);
    assert!(shows(&before, "3 out"));
    assert!(!shows(&before, "Kuro"));
    assert!(shows(&before, "You strike") && shows(&before, "Strikes you"));
    let maeko = position(&before, "Maeko").unwrap()[1];
    let kitsune = position(&before, "Kitsune").unwrap()[1];
    assert!(maeko < kitsune);
    let outgoing = position(&before, "You strike").unwrap()[1];
    let incoming = position(&before, "Strikes you").unwrap()[1];
    assert!(
        (outgoing - maeko - 7.0).abs() < 4.0,
        "{}",
        screen(&before, &[])
    );
    assert!((incoming - position(&before, "Oniko").unwrap()[1] - 7.0).abs() < 4.0);

    standings
        .players
        .iter_mut()
        .find(|p| p.id == 3)
        .unwrap()
        .lost = 0;
    room.send(&ServerMsg::LastManState(standings.clone()));
    assert!(wait_for(&mut s, &mut now, |s| {
        event_of(s)
            .snapshot
            .players
            .iter()
            .any(|p| p.id == 3 && p.lost == 0)
    }));
    let moving = position(&frame(&mut s, now), "Kitsune").unwrap()[1];
    assert!((maeko..kitsune).contains(&moving));
    for _ in 0..30 {
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    let after = frame(&mut s, now);
    assert!(position(&after, "Kitsune").unwrap()[1] < position(&after, "Maeko").unwrap()[1]);

    room.send(&ServerMsg::LastManHit {
        round: 6,
        from: 4,
        target: 2,
        amount: 700,
        sequence: 1,
    });
    assert!(wait_for(&mut s, &mut now, |s| event_of(s)
        .observed_strikes()
        == Some((0, 1))));
    let hit = frame(&mut s, now);
    // The header calls the hit out; the rows show no numbers.
    assert!(shows(&hit, "Hit by Oniko"));
    assert_eq!(
        hit.texts
            .iter()
            .filter(|(range, text)| {
                text == "-7%"
                    && hit
                        .shapes
                        .get(range.start)
                        .is_some_and(|shape| shape.center[0] < 180.0)
            })
            .count(),
        1
    );
    assert!(!shows(&hit, "-6") && !shows(&hit, "-2"));

    let eliminated = standings.players.iter_mut().find(|p| p.id == 3).unwrap();
    eliminated.eliminated = Some(6);
    eliminated.lives = 0;
    room.send(&ServerMsg::LastManState(standings));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).is_eliminated(Some(3))));
    let departing = frame(&mut s, now);
    assert!(position(&departing, "Kitsune").unwrap()[0] > position(&after, "Kitsune").unwrap()[0]);
    for _ in 0..20 {
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    let collapsed = frame(&mut s, now);
    assert!(shows(&collapsed, "4 out"));
    assert!(!shows(&collapsed, "Kitsune"));
}

#[test]
fn a_last_man_ghost_can_watch_the_live_round_and_returns_on_stop() {
    let songs = Songs::new("last-man-watch-ghost", &[maps::basics()]);
    let (mut s, mut now, room) = ghost_lobby_with_library(true, songs.entries());
    s.mp.as_mut().unwrap().have_map = true;
    room.send(&ServerMsg::LastManState(ghost_snapshot(false)));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|mp| {
            mp.players.len() == 2 && mp.last_man.as_ref().unwrap().snapshot.round == 6
        })
    }));
    let c = frame(&mut s, now);
    assert!(shows(&c, "Watch live  (W)"));

    press(&mut s, KeyCode::KeyW, now);
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg,
        ClientMsg::Spectate(true)
    )));
    start_last_man_spectate(&mut s, &mut now, &room, vec![(1, "Maeko".into())]);
    assert!(shows(&frame(&mut s, now), "Watch all ·"));
    assert_eq!(watch_tiles(&s), [1, 3, 4, 5]);
    room.send(&ServerMsg::LastManStop { round: 6 });
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Lobby"));
}

#[test]
fn a_last_man_watch_plays_out_a_stopped_round_before_its_results() {
    let songs = Songs::new("last-man-watch-linger", &[maps::basics()]);
    let (mut s, mut now, room) = ghost_lobby_with_library(true, songs.entries());
    s.mp.as_mut().unwrap().have_map = true;
    room.send(&ServerMsg::LastManState(ghost_snapshot(false)));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .is_some_and(|mp| mp.last_man.as_ref().unwrap().snapshot.round == 6)
    }));
    press(&mut s, KeyCode::KeyW, now);
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg,
        ClientMsg::Spectate(true)
    )));
    start_last_man_spectate(&mut s, &mut now, &room, vec![(1, "Maeko".into())]);
    let stopped = now;
    room.send(&ServerMsg::LastManStop { round: 6 });
    // The players are SPECTATE_DELAY ahead: the stop must not cut the watch off at once.
    assert!(wait_for(&mut s, &mut now, |s| s
        .scene
        .screen_as::<Spectate>()
        .is_some_and(|watch| watch.view.finale == Some(6))));
    while now < stopped + Duration::from_secs(3) {
        now += Duration::from_millis(16);
        frame(&mut s, now);
        assert_eq!(scene_name(&s), "Spectate");
    }
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "LastManFinale"));
    assert!(now <= stopped + Duration::from_secs(9));
}

#[test]
fn last_man_watch_all_shares_room_chat_and_keeps_spectate_keys_out_of_it() {
    let songs = Songs::new("last-man-watch-chat", &[maps::basics()]);
    let (mut s, mut now, room) = ghost_lobby_with_library(true, songs.entries());
    room.send(&ServerMsg::LastManState(ghost_snapshot(false)));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.round == 6));
    start_last_man_spectate(&mut s, &mut now, &room, vec![(1, "Maeko".into())]);

    let counts = |s: &State| {
        let room = s.mp.as_ref().unwrap();
        (room.chat.len(), room.chat_unread)
    };
    let say = |text: &str| {
        room.send(&ServerMsg::Chat {
            from: "Maeko".into(),
            text: text.into(),
        });
    };
    say("good luck");
    assert!(wait_for(&mut s, &mut now, |s| counts(s) == (1, 1)));
    let closed = frame(&mut s, now);
    assert!(shows(&closed, "CHAT  1"));
    assert!(!shows(&closed, "good luck"));

    click_drawn(&mut s, hit::Hit::EventChatToggle);
    let opened = frame(&mut s, now);
    assert!(shows(&opened, "good luck"));
    assert_eq!(counts(&s), (1, 0));
    let tiles = watch_tiles(&s);
    assert!(!tiles.is_empty());
    say("new message");
    assert!(wait_for(&mut s, &mut now, |s| counts(s).0 == 2));
    assert_eq!(counts(&s), (2, 0));
    type_text(&mut s, "watch again", now);
    press(&mut s, KeyCode::ArrowLeft, now);
    press(&mut s, KeyCode::ArrowRight, now);
    press(&mut s, KeyCode::Tab, now);
    assert_eq!(watch_tiles(&s), tiles);
    press(&mut s, KeyCode::Enter, now);
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg, ClientMsg::Chat(text) if text == "watch again"
    )));
    assert_eq!(watch_tiles(&s), tiles);
    assert!(!room.received().iter().any(|line| line.contains("Spectate")));

    press(&mut s, KeyCode::Escape, now);
    let closed = frame(&mut s, now);
    assert_eq!(scene_name(&s), "Spectate");
    assert!(!shows(&closed, "new message"));
    press(&mut s, KeyCode::KeyT, now);
    assert!(shows(&frame(&mut s, now), "new message"));
    click_drawn(&mut s, hit::Hit::EventChatToggle);
    press(&mut s, KeyCode::ArrowRight, now);
    frame(&mut s, now);
    assert!(watch_tiles(&s).is_empty());
}

#[test]
fn last_man_eliminations_collapse_in_watch_all_then_release_their_tile() {
    for animations in [true, false] {
        let songs = Songs::new("last-man-watch-knockout", &[maps::basics()]);
        let (mut s, mut now, room) = ghost_lobby_with_library(true, songs.entries());
        s.cfg.animations = animations;
        let mut standings = ghost_snapshot(false);
        room.send(&ServerMsg::LastManState(standings.clone()));
        assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.round == 6));
        start_last_man_spectate(&mut s, &mut now, &room, vec![(1, "Maeko".into())]);
        frame(&mut s, now);
        let tile = |s: &State, id| {
            s.hits
                .iter()
                .find(|h| h.hit == hit::Hit::LastManWatch(id))
                .unwrap()
                .rect
        };
        let before = tile(&s, 3);
        let [x, y, w, h] = tile(&s, 1);
        let out = standings.players.iter_mut().find(|p| p.id == 1).unwrap();
        out.eliminated = Some(6);
        out.lives = 0;
        room.send(&ServerMsg::LastManState(standings.clone()));
        assert!(wait_for(&mut s, &mut now, |s| watch_tiles(s) == [3, 4, 5]));
        let flash = frame(&mut s, now);
        assert_eq!(shows(&flash, "OUT"), animations);
        if animations {
            assert_eq!(tile(&s, 3), before);
            let crt = |c: &Canvas| {
                c.shapes
                    .iter()
                    .find(|shape| {
                        shape.center == [x + w / 2.0, y + h / 2.0]
                            && shape.fill[..3] == rgba(0xffe4ef, 1.0)[..3]
                    })
                    .map(|shape| shape.half)
                    .unwrap()
            };
            let open = crt(&flash);
            let line = crt(&frame(&mut s, now + Duration::from_millis(330)));
            let dot = crt(&frame(&mut s, now + Duration::from_millis(770)));
            assert!(open[1] > line[1] * 5.0 && line[0] > dot[0] * 10.0);
            room.send(&ServerMsg::LastManState(standings));
        }
        let settled = frame(&mut s, now + Duration::from_secs(1));
        assert!(!shows(&settled, "OUT"));
        assert_ne!(tile(&s, 3), before);
    }
}

#[test]
fn last_man_eliminations_flash_in_a_contestants_table() {
    for animations in [true, false] {
        let songs = Songs::new("last-man-play-knockout", &[maps::basics()]);
        let mut config = harness::config();
        config.animations = animations;
        let mut s = state_with(config, songs.entries());
        let mut now = Instant::now();
        ready(&mut s, &mut now);
        let room = FakeRoom::new();
        start_last_man(&mut s, &mut now, &room, last_man_rules(10_000));
        assert!(shows(&frame(&mut s, now), "Maeko"));
        let mut standings = last_man_snapshot(false);
        standings.players[0].eliminated = Some(6);
        standings.players[0].lives = 0;
        room.send(&ServerMsg::LastManState(standings));
        assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.players
            [0]
        .eliminated
        .is_some()));
        let effect = frame(&mut s, now);
        assert_eq!(shows(&effect, "OUT"), animations);
        assert_eq!(shows(&effect, "Maeko"), animations);
        let still = frame(&mut s, now + Duration::from_millis(320));
        assert_eq!(shows(&still, "OUT"), animations);
        assert!(!shows(&still, "Maeko"));
        assert!(!shows(&frame(&mut s, now + Duration::from_secs(1)), "OUT"));
    }
}

#[test]
fn last_man_watch_all_centres_large_duel_and_solo_tiles_at_every_width() {
    let songs = Songs::new("last-man-watch-duel", &[maps::stream()]);
    let (mut s, mut now, room) = ghost_lobby_with_library(true, songs.entries());
    let mut standings = ghost_snapshot(false);
    standings.players.retain(|p| p.id <= 3);
    standings.duel = true;
    room.send(&ServerMsg::LastManState(standings.clone()));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.duel));
    start_last_man_spectate(
        &mut s,
        &mut now,
        &room,
        vec![(1, "Maeko".into()), (3, "Kitsune".into())],
    );

    for count in [2, 1] {
        for width in crate::layout_tests::WIDTHS {
            let c = frame_on(&mut s, now, width);
            let tiles: Vec<_> = s
                .hits
                .iter()
                .filter(|hit| matches!(hit.hit, hit::Hit::LastManWatch(_)))
                .collect();
            assert_eq!(tiles.len(), count);
            let mut bounds = [width, 480.0_f32, 0.0_f32, 0.0_f32];
            for tile in tiles {
                let [x, y, w, h] = tile.rect;
                assert!(w >= 300.0 && h >= 170.0, "{width} {count} {:?}", tile.rect);
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x + w),
                    bounds[3].max(y + h),
                ];
            }
            assert!((bounds[0] + bounds[2] - width).abs() < 0.01, "{bounds:?}");
            assert!((bounds[1] + bounds[3] - 460.0).abs() < 0.01, "{bounds:?}");
            assert!(bounds[1] >= 36.0 && bounds[3] <= 424.01);
            let problems = reviewed(&c, "lm-watch-duel", width);
            assert!(problems.is_empty(), "{}", problems.join("\n"));
        }
        if count == 2 {
            standings.players[2].eliminated = Some(6);
            standings.players[2].lives = 0;
            room.send(&ServerMsg::LastManState(standings.clone()));
            assert!(wait_for(&mut s, &mut now, |s| watch_tiles(s) == [1]));
        }
    }
}

#[test]
fn last_man_watch_tiles_show_more_approaching_notes_at_a_smaller_scale() {
    let songs = Songs::new("last-man-watch-zoom", &[maps::stream()]);
    let (mut s, mut now, room) = ghost_lobby_with_library(true, songs.entries());
    let mut standings = ghost_snapshot(false);
    standings.players.retain(|p| p.id <= 3);
    room.send(&ServerMsg::LastManState(standings));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.round == 6));
    start_last_man_spectate(
        &mut s,
        &mut now,
        &room,
        vec![(1, "Maeko".into()), (3, "Kitsune".into())],
    );
    let shown = frame(&mut s, now + Duration::from_secs(7));
    let [x, y, w, h] = s
        .hits
        .iter()
        .find(|area| area.hit == hit::Hit::LastManWatch(1))
        .unwrap()
        .rect;
    let lane = [x + 2.0, y + 18.0, w - 4.0, h - 18.0];
    let [left, top, width, height] = lane;
    let colours = crate::game::note_colours();
    let notes = |canvas: &Canvas| {
        let mut count = 0;
        let mut radius = 0.0_f32;
        for note in &canvas.shapes {
            let [cx, cy] = note.center;
            if (left..left + width).contains(&cx)
                && (top..top + height).contains(&cy)
                && note.params[1] > 0.0
                && [rgba(colours.don(), 1.0), rgba(colours.kat(), 1.0)].contains(&note.fill)
            {
                count += 1;
                radius = radius.max(note.half[0]);
            }
        }
        (count, radius)
    };
    let mut normal = Canvas::default();
    normal.clear(shown.width);
    let game = &mut s.scene.screen_mut::<Spectate>().unwrap().view.games[0].1;
    crate::screens::play::draw_spectate_lane(
        &mut normal,
        game,
        s.cfg.scroll_speed,
        lane,
        &mut [f32::NAN; 4],
        0.0,
        1.0,
    );
    let (zoomed_count, zoomed_radius) = notes(&shown);
    let (normal_count, normal_radius) = notes(&normal);
    assert!(
        normal_count > 0 && zoomed_count > normal_count,
        "{zoomed_count} vs {normal_count}"
    );
    assert!(
        zoomed_radius < normal_radius * 0.75,
        "{zoomed_radius} vs {normal_radius}"
    );
}

#[test]
fn last_man_spectators_and_ghosts_cheer_from_tiles_and_focus_with_a_cooldown() {
    for ghost in [false, true] {
        let songs = Songs::new("last-man-cheer-watch", &[maps::basics()]);
        let (mut s, mut now, room) = ghost_lobby_with_library(true, songs.entries());
        ready(&mut s, &mut now);
        s.last_man_cheers = true;
        let mut standings = ghost_snapshot(false);
        if !ghost {
            standings.players.retain(|p| p.id != 2);
            frame(&mut s, now);
            let mut update = room_msg(Some(lobby_map(&s)), true);
            if let ServerMsg::Room { players, .. } = &mut update {
                players[0].status = net::Status::Playing;
                players[1].spectator = true;
            }
            room.send(&update);
        }
        room.send(&ServerMsg::LastManState(standings));
        start_last_man_spectate(
            &mut s,
            &mut now,
            &room,
            vec![(1, "Maeko".into()), (3, "Kitsune".into())],
        );
        let c = frame(&mut s, now);
        assert!(shows(&c, "Click a heart to cheer"));
        click_drawn(&mut s, hit::Hit::LastManCheer(1));
        let sent_at = Instant::now();
        click_drawn(&mut s, hit::Hit::LastManWatch(3));
        assert!(shows(&frame(&mut s, now), "Cheer  (C)"));
        press(&mut s, KeyCode::KeyC, sent_at + Duration::from_millis(75));
        press(&mut s, KeyCode::KeyC, sent_at + Duration::from_millis(250));
        assert!(pump(&mut s, &mut now, &room, |msg| matches!(
            msg,
            ClientMsg::LastManCheer { target: 3 }
        )));
        let sent: Vec<_> = room
            .got
            .lock()
            .unwrap()
            .iter()
            .filter_map(|msg| match msg {
                ClientMsg::LastManCheer { target } => Some(*target),
                _ => None,
            })
            .collect();
        assert_eq!(sent, [1, 3]);

        press(&mut s, KeyCode::KeyA, now);
        frame(&mut s, now);
        let [x, y, w, h] = s
            .hits
            .iter()
            .find(|h| h.hit == hit::Hit::LastManWatch(1))
            .unwrap()
            .rect;
        let floating = |shape: &render::Shape| {
            let [sx, sy] = shape.center;
            (x..x + w).contains(&sx)
                && (y..y + h).contains(&sy)
                && shape.fill[..3] == rgba(last_man::CHEER_INK, 1.0)[..3]
                && (0.1..0.85).contains(&shape.fill[3])
                && shape.half[0] < 1.0
                && shape.half[1] < 1.0
        };
        assert!(!frame(&mut s, now).shapes.iter().any(floating));
        room.send(&ServerMsg::LastManCheer {
            from: "Fan".into(),
            target: 1,
        });
        assert!(wait_for(&mut s, &mut now, |s| event_of(s).has_recent_cheer(1)));
        assert!(frame(&mut s, now).shapes.iter().any(floating));
        now += Duration::from_millis(1050);
        assert!(!frame(&mut s, now).shapes.iter().any(floating));
    }
}

#[test]
fn a_last_man_contestant_can_receive_hearts_near_hp_and_cannot_send_them() {
    let songs = Songs::new("last-man-cheer-play", &[maps::stream()]);
    let mut s = state_with(harness::config(), songs.entries());
    s.last_man_cheers = true;
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(10_000));
    s.click(hit::Hit::LastManCheer(1), None);
    s.mp.as_ref()
        .unwrap()
        .client
        .send(ClientMsg::Spectate(false));
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg,
        ClientMsg::Spectate(false)
    )));
    assert!(
        !room
            .got
            .lock()
            .unwrap()
            .iter()
            .any(|msg| matches!(msg, ClientMsg::LastManCheer { .. }))
    );

    room.send(&ServerMsg::LastManCheer {
        from: "Fan".into(),
        target: 2,
    });
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).has_recent_cheer(2)));
    let received = frame(&mut s, now);
    assert!(shows(&received, "Fan"));
    assert!(received.shapes.iter().any(|shape| {
        shape.fill[..3] == rgba(last_man::CHEER_INK, 1.0)[..3]
            && shape.center[0] > received.width / 2.0
            && shape.center[1] < 140.0
            && shape.half[0] < 1.0
    }));
    room.send(&ServerMsg::LastManCheer {
        from: "Another fan".into(),
        target: 2,
    });
    room.send(&ServerMsg::LastManHit {
        round: 6,
        from: 1,
        target: 2,
        amount: 300,
        sequence: 1,
    });
    assert!(wait_for(&mut s, &mut now, |s| event_of(s)
        .observed_strikes()
        == Some((0, 1))));
    let in_quick_succession = frame(&mut s, now);
    assert!(shows(&in_quick_succession, "Fan"));
    assert!(!shows(&in_quick_succession, "Another fan"));
}

#[test]
fn the_last_man_ceremony_shows_cheer_counts_and_the_crowd_favourite() {
    let (mut s, mut now, room) = ghost_lobby(true);
    let mut standings = crowd_snapshot(50, true, true);
    standings.players[23].name = "Favourite".into();
    standings.players[23].cheers = 17;
    standings.players[1].cheers = 4;
    room.send(&ServerMsg::LastManState(standings));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s)
        .snapshot
        .finished));
    finish_last_man_ceremony(&mut s, &mut now);
    let ceremony = frame(&mut s, now);
    assert!(shows(&ceremony, "Crowd favourite · Favourite"));
    click_drawn(&mut s, hit::Hit::Key(KeyCode::KeyC));
    let cheers = frame(&mut s, now);
    assert!(shows(&cheers, "Cheers received"));
    assert!(shows(&cheers, "Favourite"));
    for (count, players) in [("0", 48), ("4", 1), ("17", 1)] {
        assert_eq!(
            cheers
                .texts
                .iter()
                .filter(|(_, text)| text == count)
                .count(),
            players
        );
    }
    press(&mut s, KeyCode::KeyC, now);
    assert!(shows(&frame(&mut s, now), "Cheers  (C)"));
}

#[test]
fn a_late_last_man_spectator_finds_the_players_past_a_skipped_intro() {
    let mut chart = maps::basics();
    chart.name = "long-intro-watch";
    chart.objects = (0..300).map(|k| maps::Obj::Don(30_000 + k * 150)).collect();
    let songs = Songs::new("last-man-late-skip", &[chart]);
    let (mut s, mut now, room) = ghost_lobby_with_library(true, songs.entries());
    ready(&mut s, &mut now);
    let mut map = lobby_map(&s);
    map.mods = vec!["AH".into()];
    map.host_mods = true;
    // The round started 20 s ago; its intro was skipped 5 s in, to 2 s before the first note.
    let clock = room.clock();
    room.send(&ServerMsg::Spectate {
        map,
        at: clock - 20_000.0,
        players: vec![(1, "Maeko".into())],
    });
    room.send(&ServerMsg::Skipped {
        from: 1,
        at: Some(clock - 15_000.0),
    });
    assert!(wait_for(&mut s, &mut now, |s| s
        .scene
        .screen_as::<Spectate>()
        .is_some_and(|watch| !watch.view.games.is_empty())));
    let time = s.scene.screen_as::<Spectate>().unwrap().view.games[0]
        .1
        .time();
    // The harness clock runs ahead of the wall clock: measure the time since the skip on it. A
    // game without audio still keeps some wall-clock time, hence the loose bound; ignoring the
    // skip is off by the whole intro (15 s here).
    let skipped =
        s.mp.as_ref()
            .unwrap()
            .client
            .local_instant(clock - 15_000.0);
    let since_skip = now.duration_since(skipped).as_secs_f64() * 1000.0;
    let delay = screens::spectate::SPECTATE_DELAY.as_secs_f64() * 1000.0;
    let players_at = 28_000.0 + since_skip - delay;
    assert!(
        (time - players_at).abs() < 1000.0,
        "watching at {time} ms, the players were at {players_at} ms"
    );
}

fn start_last_man_spectate(
    s: &mut State,
    now: &mut Instant,
    room: &FakeRoom,
    players: Vec<(u32, String)>,
) {
    let count = players.len();
    let mut map = lobby_map(s);
    map.mods = vec!["AH".into()];
    map.host_mods = true;
    room.send(&ServerMsg::Spectate {
        map,
        at: room.clock(),
        players,
    });
    assert!(wait_for(s, now, |s| s
        .scene
        .screen_as::<Spectate>()
        .is_some_and(|watch| watch.view.games.len() == count)));
}

fn watch_tiles(s: &State) -> Vec<u32> {
    s.hits
        .iter()
        .filter_map(|hit| match hit.hit {
            hit::Hit::LastManWatch(id) => Some(id),
            _ => None,
        })
        .collect()
}

fn click_drawn(s: &mut State, target: hit::Hit) {
    let [x, y, w, h] = s.hits.iter().find(|hit| hit.hit == target).unwrap().rect;
    let scale = s.window_h / render::VIRTUAL_HEIGHT;
    s.mouse_moved(
        f64::from((x + w / 2.0) * scale),
        f64::from((y + h / 2.0) * scale),
    );
    s.mouse_button(true, None);
    s.mouse_button(false, None);
}

#[test]
fn a_last_man_ghost_on_an_older_server_gets_no_strikes_or_votes() {
    let (mut s, mut now, room) = ghost_lobby(false);
    room.send(&ServerMsg::LastManState(ghost_snapshot(false)));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|mp| {
            mp.players.len() == 2 && mp.last_man.as_ref().unwrap().snapshot.round == 6
        })
    }));
    let c = frame(&mut s, now);
    assert!(strike_targets(&c).is_empty());
    assert!(!shows(&c, "twist:"));
    s.click(crate::hit::Hit::LastManStrike(3), None);
    s.click(crate::hit::Hit::LastManVote(0), None);
    s.poll_multiplayer(now);
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        !room
            .received()
            .iter()
            .any(|line| line.contains("LastManStrike") || line.contains("LastManVote"))
    );
}

#[test]
fn the_last_man_hit_takes_and_shows_the_amount_the_server_sent() {
    let songs = Songs::new("last-man-amount", &[maps::stream()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(10_000));
    room.send(&ServerMsg::LastManHit {
        round: 6,
        from: 1,
        target: 2,
        amount: 300,
        sequence: 1,
    });
    assert!(wait_for(&mut s, &mut now, |s| {
        harness::game(s).is_some_and(|g| (g.hp() - 0.97).abs() < 1e-8)
    }));
    let c = frame(&mut s, now);
    assert!(shows(&c, "Hit by Maeko"));
    assert!(shows(&c, "-3%"));
}

#[test]
fn an_opened_last_man_is_a_note_that_joins_it_in_one_click() {
    let mut s = state_with(harness::config(), Vec::new());
    s.cfg.online_token = "t".into();
    s.cfg.online_server = "127.0.0.1:9".into();
    s.social_down(Down::LastManOpen {
        room: 7,
        title: "The Last Man".into(),
    });
    let note = s
        .social
        .notes
        .iter()
        .position(|n| n.action == social::NoteAction::JoinLastMan(7))
        .expect("a notification of the opened event");
    assert_eq!(s.social.notes[note].title, "The Last Man is open");
    s.click(crate::hit::Hit::SocialNote(note), None);
    assert!(s.mp_connecting.is_some(), "joining");
    assert_eq!(scene_name(&s), "MpMenu");
    assert_eq!(s.mp_status, "joining The Last Man...");
}

/// An online server that refuses every request, and the lobbies The Last Man was joined in.
fn refusing_event_server() -> (String, Arc<Mutex<Vec<u32>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let joins = Arc::new(Mutex::new(Vec::new()));
    let seen = joins.clone();
    std::thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let Ok(line) = online::read_line(&mut reader) else {
                continue;
            };
            if let Ok(Request::JoinLastMan { room, .. }) =
                serde_json::from_str::<Envelope>(&line).map(|env| env.request)
            {
                seen.lock().unwrap().push(room);
            }
            let _ = online::write_line(&mut out, &Reply::Error("the lobby is busy".into()));
        }
    });
    (address, joins)
}

#[test]
fn multiplayer_features_the_last_man_through_its_weekly_window() {
    use crate::hit::Hit;
    let (server, joins) = refusing_event_server();
    let mut s = state_with(harness::config(), Vec::new());
    s.cfg.online_server = server;
    s.cfg.online_token = "token".into();
    s.mp_menu.account = Some("Rin".into());
    s.mp_menu.last_refresh = Some(Instant::now());
    s.scene = MpMenu::scene();
    let mut now = Instant::now();
    let saturday = 1_797_087_600;
    let room = |id, title: &str, last_man| online::RoomInfo {
        id,
        title: title.into(),
        host: "Maeko".into(),
        players: 3,
        map: None,
        in_match: false,
        mapguessr: false,
        locked: false,
        slots: 16,
        defense: false,
        last_man,
    };
    s.mp_menu.rooms = vec![room(1, "Normal lobby", false)];
    s.event_clock = Some(saturday - 86_401);
    assert!(!shows(&frame(&mut s, now), "The Last Man"));
    s.event_clock = Some(saturday - 86_400);
    let soon = frame(&mut s, now);
    assert!(shows(&soon, "Starts in 24h 0m"));
    assert!(shows(&soon, "Normal lobby"));
    assert!(!s.mp_menu.rows().contains(&multiplayer::Row::LastMan));

    s.event_clock = Some(saturday - 60);
    s.social_down(Down::LastManOpen {
        room: 7,
        title: "The Last Man".into(),
    });
    s.social.notes.clear();
    assert!(shows(&frame(&mut s, now), "Lobby is open"));
    press(&mut s, KeyCode::Enter, now);
    assert!(wait_for(&mut s, &mut now, |_| joins
        .lock()
        .unwrap()
        .as_slice()
        == [7]));
    assert!(wait_for(&mut s, &mut now, |s| s.mp_connecting.is_none()));

    s.mp_menu
        .rooms
        .push(room(7, "Event room (hidden from lobby rows)", true));
    let open = frame(&mut s, now);
    assert!(shows(&open, "Open · 3 players"));
    assert!(!shows(&open, "Event room (hidden"));
    #[cfg(target_os = "linux")]
    assert_snapshot("last-man-featured-open", &screen(&open, &["fps"]));

    let problems = reviewed(&open, "lm-featured-card", open.width);
    assert!(problems.is_empty(), "{problems:#?}");

    s.mp_menu.rooms[1].in_match = true;
    let live = frame(&mut s, now);
    assert!(shows(&live, "In progress"));
    assert!(shows(&live, "Watch"));
    let card = live.hits.iter().find(|h| h.hit == Hit::MpRow(0)).unwrap();
    assert!(card.rect[3] >= last_man::FEATURED_HEIGHT);
    s.click(card.hit, None);
    assert!(wait_for(&mut s, &mut now, |_| joins
        .lock()
        .unwrap()
        .as_slice()
        == [7, 7]));
    assert!(wait_for(&mut s, &mut now, |s| s.mp_connecting.is_none()));

    s.event_clock = Some(saturday + 45 * 60);
    let running_late = frame(&mut s, now);
    assert!(shows(&running_late, "In progress"), "listed, it's still on");
    s.mp_menu.rooms.truncate(1);
    let gone = frame(&mut s, now);
    assert!(!shows(&gone, "The Last Man"));
    assert!(!shows(&gone, "Event room (hidden"));
    assert!(shows(&gone, "Normal lobby"));

    s.event_clock = Some(saturday - 3 * 86_400);
    s.mp_menu.rooms.push(room(8, "Weekday event room", true));
    let weekday = frame(&mut s, now);
    assert!(
        shows(&weekday, "Open · 3 players"),
        "a staff-opened event any day"
    );
    assert!(!shows(&weekday, "Weekday event room"));
}

#[test]
fn the_live_featured_card_starts_spectating_once_the_map_is_available() {
    let room = FakeRoom::with_online_event(Some(7));
    let songs = Songs::new("last-man-watch", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    s.event_clock = Some(1_797_087_600 + 11 * 60);
    s.cfg.online_server = room.addr.clone();
    s.cfg.online_token = "token".into();
    s.mp_menu.session_loaded = true;
    s.mp_menu.account = Some("Rin".into());
    s.mp_menu.last_refresh = Some(Instant::now());
    s.mp_menu.rooms = vec![online::RoomInfo {
        id: 7,
        title: "The Last Man".into(),
        host: "Maeko".into(),
        players: 1,
        map: None,
        in_match: true,
        mapguessr: false,
        locked: false,
        slots: 16,
        defense: false,
        last_man: true,
    }];
    s.scene = MpMenu::scene();
    let mut now = Instant::now();
    assert!(shows(&frame(&mut s, now), "Watch"));
    press(&mut s, KeyCode::Enter, now);
    assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Lobby"));

    room.send(&ServerMsg::Welcome { id: 2 });
    let mut playing = player(1, "Maeko", false);
    playing.status = net::Status::Playing;
    let mut spectator = player(2, "Rin", false);
    spectator.spectator = true;
    let mut update = room_msg(Some(lobby_map(&s)), true);
    if let ServerMsg::Room { players, .. } = &mut update {
        *players = vec![playing, spectator];
    }
    room.send(&update);
    assert!(pump(&mut s, &mut now, &room, |message| matches!(
        message,
        ClientMsg::Spectate(true)
    )));
    for _ in 0..12 {
        now += Duration::from_millis(16);
        frame(&mut s, now);
    }
    assert_eq!(
        room.received()
            .iter()
            .filter(|line| line.contains("Spectate"))
            .count(),
        1
    );

    let mut standings = crowd_snapshot(32, true, false);
    standings.players.retain(|p| p.id != 2);
    for player in &mut standings.players {
        if player.id < 32 {
            player.eliminated = None;
            player.lives = 3;
            player.hp = 10_000 - player.id as u16 * 150;
        }
        if player.id == 1 {
            player.name = "Maeko".into();
        }
    }
    let players = standings
        .players
        .iter()
        .filter(|p| p.eliminated.is_none())
        .rev()
        .map(|p| (p.id, p.name.clone()))
        .collect();
    standings.players.reverse();
    room.send(&ServerMsg::LastManState(standings.clone()));
    start_last_man_spectate(&mut s, &mut now, &room, players);
    let c = frame(&mut s, now);
    let ids: Vec<_> = (1..32).filter(|&id| id != 2).collect();
    assert_eq!(watch_tiles(&s), ids);
    assert!(shows(&c, "Watch all ·"));
    assert!(shows(&c, "Maeko"));
    assert_eq!(c.texts.iter().filter(|(_, text)| text == "0x").count(), 30);
    for width in [360.0, 640.0, 853.0] {
        let c = frame_on(&mut s, now, width);
        assert_eq!(watch_tiles(&s), ids);
        let problems = reviewed(&c, "lm-watch-all", width);
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
    click_drawn(&mut s, hit::Hit::LastManWatch(3));
    let c = frame(&mut s, now);
    assert!(shows(&c, "DrumMasterTheGreat03") && shows(&c, "Watch all  (A)"));
    assert!(watch_tiles(&s).is_empty());
    press(&mut s, KeyCode::ArrowRight, now);
    assert!(shows(&frame(&mut s, now), "DrumMasterTheGreat04"));
    click_drawn(&mut s, hit::Hit::Key(KeyCode::KeyA));
    frame(&mut s, now);
    assert_eq!(watch_tiles(&s), ids);
    press(&mut s, KeyCode::ArrowRight, now);
    assert!(shows(&frame(&mut s, now), "Maeko"));

    let player = standings.players.iter_mut().find(|p| p.id == 1).unwrap();
    player.eliminated = Some(6);
    player.lives = 0;
    room.send(&ServerMsg::LastManState(standings));
    assert!(wait_for(&mut s, &mut now, |s| watch_tiles(s) == ids[1..]));

    // A survivor's stream can resume scoring after the misses that would end an ordinary AH run.
    room.send(&ServerMsg::Inputs {
        from: 3,
        inputs: vec![(7000.0, 1)],
        anti_mash: true,
    });
    let combo = |s: &State| {
        s.scene
            .screen_as::<Spectate>()
            .unwrap()
            .view
            .games
            .iter()
            .find(|(id, _)| *id == 3)
            .unwrap()
            .1
            .stats()
            .combo
    };
    assert!(wait_for(&mut s, &mut now, |s| combo(s) == 1));
    assert!(
        frame(&mut s, now)
            .texts
            .iter()
            .any(|(_, text)| text == "1x")
    );
}

#[test]
fn a_dropped_last_man_connection_joins_the_event_again_for_a_while() {
    let songs = Songs::new("last-man-rejoin", &[maps::basics()]);
    let (server, joins) = refusing_event_server();
    let mut cfg = harness::config();
    cfg.online_server = server;
    cfg.online_token = "token".into();
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);

    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(10_000));
    s.mp.as_mut().unwrap().online_room = Some(42);
    room.close();
    assert!(wait_for(&mut s, &mut now, |_| !joins
        .lock()
        .unwrap()
        .is_empty()));
    assert_eq!(*joins.lock().unwrap(), [42]);
    assert!(wait_for(&mut s, &mut now, |_| joins.lock().unwrap().len() >= 2));
    assert_eq!(*joins.lock().unwrap(), [42, 42], "tried again");

    for _ in 0..40 {
        now += Duration::from_secs(1);
        frame(&mut s, now);
    }
    let tries = joins.lock().unwrap().len();
    for _ in 0..10 {
        now += Duration::from_secs(1);
        frame(&mut s, now);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        joins.lock().unwrap().len(),
        tries,
        "gives up once the room no longer keeps the run"
    );
}

#[test]
fn a_finished_last_man_is_not_joined_again_when_its_connection_drops() {
    let songs = Songs::new("last-man-no-rejoin", &[maps::basics()]);
    let (server, joins) = refusing_event_server();
    let mut cfg = harness::config();
    cfg.online_server = server;
    cfg.online_token = "token".into();
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);

    let room = FakeRoom::new();
    prepare_last_man(&mut s, &mut now, &room, last_man_rules(10_000), None);
    s.mp.as_mut().unwrap().online_room = Some(42);
    room.send(&ServerMsg::LastManState(last_man_snapshot(true)));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .and_then(|mp| mp.last_man.as_ref())
            .is_some_and(|event| event.snapshot.finished)
    }));
    room.close();
    assert!(wait_for(&mut s, &mut now, |s| s.mp.is_none()));
    for _ in 0..5 {
        now += Duration::from_secs(1);
        frame(&mut s, now);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(joins.lock().unwrap().is_empty());
}

/// An online server that lets every Last Man join in and then closes the link: a lobby that
/// keeps dropping its players.
fn flapping_event_server() -> (String, Arc<Mutex<Vec<u32>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let joins = Arc::new(Mutex::new(Vec::new()));
    let seen = joins.clone();
    std::thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut out = stream;
            let Ok(line) = online::read_line(&mut reader) else {
                continue;
            };
            let Ok(Request::JoinLastMan { room, .. }) =
                serde_json::from_str::<Envelope>(&line).map(|env| env.request)
            else {
                continue;
            };
            seen.lock().unwrap().push(room);
            let joined = Reply::Joined {
                room,
                title: "The Last Man".into(),
                host_token: None,
            };
            if online::write_line(&mut out, &joined).is_err() {
                continue;
            }
            let out = Mutex::new(Some(out));
            send_to(&out, &ServerMsg::Welcome { id: 2 });
            if let Some(stream) = out.lock().unwrap().take() {
                let _ = stream.shutdown(std::net::Shutdown::Write);
            }
            std::thread::spawn(move || {
                let mut sink = Vec::new();
                let _ = std::io::Read::read_to_end(&mut reader, &mut sink);
            });
        }
    });
    (address, joins)
}

#[test]
fn a_last_man_lobby_that_keeps_dropping_the_link_is_not_joined_forever() {
    let songs = Songs::new("last-man-flapping", &[maps::basics()]);
    let (server, joins) = flapping_event_server();
    let mut cfg = harness::config();
    cfg.online_server = server;
    cfg.online_token = "token".into();
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);

    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(10_000));
    s.mp.as_mut().unwrap().online_room = Some(42);
    room.close();
    assert!(wait_for(&mut s, &mut now, |_| joins.lock().unwrap().len() >= 2));
    for _ in 0..60 {
        now += Duration::from_secs(1);
        frame(&mut s, now);
        std::thread::sleep(Duration::from_millis(20));
    }
    let tries = joins.lock().unwrap().len();
    for _ in 0..20 {
        now += Duration::from_secs(1);
        frame(&mut s, now);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        joins.lock().unwrap().len(),
        tries,
        "gives up once the first drop's half minute is over"
    );
}

#[test]
fn a_dropped_last_man_link_is_joined_again_without_leaving_the_screen() {
    let songs = Songs::new("last-man-rejoin-in-place", &[maps::basics()]);
    let (server, joins) = refusing_event_server();
    let mut cfg = harness::config();
    cfg.online_server = server;
    cfg.online_token = "token".into();
    let mut s = state_with(cfg, songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);

    let room = FakeRoom::new();
    prepare_last_man(&mut s, &mut now, &room, last_man_rules(10_000), None);
    s.mp.as_mut().unwrap().online_room = Some(42);
    s.scene = SongSelect::scene();
    let before = scene_name(&s);
    room.close();
    assert!(wait_for(&mut s, &mut now, |_| !joins
        .lock()
        .unwrap()
        .is_empty()));
    assert_eq!(scene_name(&s), before);
}

#[test]
fn a_room_link_that_drops_before_the_clock_syncs_still_reports_the_drop() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let out = Mutex::new(Some(stream));
        send_to(&out, &ServerMsg::Welcome { id: 1 });
        send_to(
            &out,
            &ServerMsg::LastManStart {
                round: 1,
                at: 10_000.0,
            },
        );
        std::thread::sleep(Duration::from_millis(50));
        if let Some(stream) = out.lock().unwrap().take() {
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
        // Pings are read and never answered: the clock never syncs.
        let mut sink = Vec::new();
        let _ = std::io::Read::read_to_end(&mut reader, &mut sink);
    });
    let mut client = net::Client::connect(&addr, "me", None).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let mut got = Vec::new();
    while Instant::now() < until
        && !got
            .iter()
            .any(|msg| matches!(msg, ServerMsg::Disconnected(_)))
    {
        got.extend(client.poll());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        got.iter()
            .any(|msg| matches!(msg, ServerMsg::Disconnected(_))),
        "the drop came out"
    );
}

#[test]
fn joining_a_lobby_known_to_run_the_last_man_asks_for_the_event() {
    let (server, joins) = refusing_event_server();
    let mut s = state_with(harness::config(), Vec::new());
    s.cfg.online_server = server;
    s.cfg.online_token = "token".into();
    s.mp_menu.rooms = vec![online::RoomInfo {
        id: 42,
        title: "The Last Man".into(),
        host: "Maeko".into(),
        players: 3,
        map: None,
        in_match: false,
        mapguessr: false,
        locked: false,
        slots: 50,
        defense: false,
        last_man: true,
    }];
    let mut now = Instant::now();
    s.join_room(42, "The Last Man".into());
    assert!(wait_for(&mut s, &mut now, |_| !joins
        .lock()
        .unwrap()
        .is_empty()));
    assert_eq!(*joins.lock().unwrap(), [42]);
}

#[test]
fn a_shared_last_man_win_shows_the_others_their_own_place() {
    let (mut s, mut now, room) = ghost_lobby(true);
    let mut standings = last_man_snapshot(true);
    standings.winners = vec![3, 4];
    room.send(&ServerMsg::LastManState(standings));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s)
        .snapshot
        .finished));
    let finale = frame(&mut s, now);
    assert!(!shows(&finale, "Shared win"));
    assert!(shows(&finale, "Placed #"));
    assert!(shows(&finale, "Kitsune, Oniko"));
}

#[test]
fn last_man_state_reads_shields_curses_the_duel_and_the_load_clock_and_older_states() {
    let newer: ServerMsg = serde_json::from_value(serde_json::json!({"LastManState": {
        "round": 5, "rounds": 10, "started": true, "finished": false, "duel": true,
        "load_left_ms": 42_000,
        "players": [{"id": 1, "name": "Rin", "hp": 5000, "lives": 1, "eliminated": null,
            "accuracy": 9000, "done": false, "shielded": true, "curse": 5}],
    }}))
    .unwrap();
    let ServerMsg::LastManState(snapshot) = newer else {
        panic!("not a Last Man state");
    };
    assert!(snapshot.duel);
    assert_eq!(snapshot.load_left_ms, Some(42_000));
    assert!(snapshot.players[0].shielded);
    assert_eq!(snapshot.players[0].curse, Some(5));

    let ServerMsg::LastManState(older) =
        serde_json::from_value(serde_json::json!({"LastManState": {
            "round": 5, "rounds": 10, "started": true, "finished": false,
            "players": [{"id": 1, "name": "Rin", "hp": 5000, "lives": 1, "eliminated": null,
                "accuracy": 9000, "done": false}],
        }}))
        .unwrap()
    else {
        panic!("not a Last Man state");
    };
    assert!(!older.duel && older.load_left_ms.is_none());
    assert!(!older.players[0].shielded && older.players[0].curse.is_none());
    let sent = serde_json::to_value(&older).unwrap();
    assert!(sent.get("duel").is_none() && sent["players"][0].get("curse").is_none());
}

#[test]
fn a_contestant_still_without_the_map_sees_the_load_clock_and_a_retry() {
    let songs = Songs::new("last-man-retry", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    let client = net::Client::connect(&room.addr, "me", None).unwrap();
    let mut session = multiplayer::joined(client, "The Last Man");
    session.last_man = Some(last_man::Session::default());
    s.mp = Some(session);
    s.scene = Lobby::scene();
    let missing = map_info();
    s.auto_fetched = Some(missing.hash);
    room.send(&ServerMsg::Welcome { id: 2 });
    room.send(&room_msg(Some(missing), true));
    room.send(&ServerMsg::LastManState(taiko_proto::last_man::Snapshot {
        load_left_ms: Some(60_000),
        ..last_man_snapshot(false)
    }));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .and_then(|mp| mp.last_man.as_ref())
            .is_some_and(|event| event.load_left(Instant::now()).is_some())
    }));
    let canvas = frame(&mut s, now);
    let shown = screen(&canvas, &[]);
    assert!(shown.contains("s left to load the map"), "{shown}");
    assert!(shown.contains("Retry download  (D)"), "{shown}");

    press(&mut s, KeyCode::KeyD, now);
    assert!(
        s.lobby_download_status().is_some() || !s.downloads.is_empty(),
        "D downloads the map again"
    );

    room.send(&ServerMsg::LastManState(last_man_snapshot(false)));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref()
            .and_then(|mp| mp.last_man.as_ref())
            .is_some_and(|event| event.load_left(Instant::now()).is_none())
    }));
}

/// `count` contestants with long names, Rin (us, id 2) among them.
fn crowd_snapshot(count: u32, started: bool, finished: bool) -> taiko_proto::last_man::Snapshot {
    use taiko_proto::last_man::{Snapshot, Standing};

    Snapshot {
        round: if started { 6 } else { 0 },
        rounds: 10,
        started,
        finished,
        winners: if finished { vec![1] } else { Vec::new() },
        players: (1..=count)
            .map(|id| {
                let out = started && id > count / 2;
                Standing {
                    cheers: 0,
                    id,
                    name: if id == 2 {
                        "Rin".into()
                    } else {
                        format!("DrumMasterTheGreat{id:02}")
                    },
                    hp: if out { 0 } else { 10_000 - id as u16 * 150 },
                    lives: if out { 0 } else { 3 - (id % 3) as u8 },
                    eliminated: out.then_some((id % 5) as u8 + 1),
                    accuracy: 9_990 - id as u16 * 17,
                    done: finished,
                    struck: false,
                    shielded: false,
                    curse: None,
                    lost: 0,
                    danger: false,
                    cut: None,
                }
            })
            .collect(),
        ..Default::default()
    }
}

/// Saves `c` as `name`-`width`.png under `TAIKO_LAYOUT_SHOTS` and returns what the layout
/// audit finds wrong with it.
fn reviewed(c: &Canvas, name: &str, width: f32) -> Vec<String> {
    if let Some(dir) = std::env::var_os("TAIKO_LAYOUT_SHOTS") {
        let (w, h, rgb) = crate::debug::rasterize(c, 2.0);
        let path = std::path::Path::new(&dir).join(format!("{name}-{width:.0}.png"));
        crate::debug::write_png(&path, w, h, &rgb).unwrap();
    }
    crate::debug::layout_problems(c)
        .into_iter()
        .map(|p| format!("[{name} @{width:.0}] {p}"))
        .collect()
}

fn event_of(s: &State) -> &last_man::Session {
    s.mp.as_ref().unwrap().last_man.as_ref().unwrap()
}

#[test]
fn the_last_man_screens_fit_every_width_with_a_full_field() {
    let mut problems = Vec::new();

    // The event lobby before the start, 50 players, the map loaded by some.
    let (mut s, mut now, room) = ghost_lobby(true);
    let upcoming = map_info();
    s.auto_fetched = Some(upcoming.hash);
    room.send(&room_msg(Some(upcoming), false));
    room.send(&ServerMsg::LastManState(crowd_snapshot(50, false, false)));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s)
        .snapshot
        .players
        .len()
        == 50));
    for width in crate::layout_tests::WIDTHS {
        problems.extend(reviewed(&frame_on(&mut s, now, width), "lm-lobby", width));
    }

    // A ghost's lobby mid-event: strikes and the twist vote.
    room.send(&ServerMsg::LastManState(ghost_snapshot(false)));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.round == 6));
    for width in crate::layout_tests::WIDTHS {
        problems.extend(reviewed(&frame_on(&mut s, now, width), "lm-ghost", width));
    }

    // The final standings of a full field.
    room.send(&ServerMsg::LastManState(crowd_snapshot(50, true, true)));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s)
        .snapshot
        .finished));
    finish_last_man_ceremony(&mut s, &mut now);
    for width in crate::layout_tests::WIDTHS {
        problems.extend(reviewed(
            &frame_on(&mut s, now, width),
            "lm-ceremony",
            width,
        ));
    }
    press(&mut s, KeyCode::Enter, now);
    for width in crate::layout_tests::WIDTHS {
        problems.extend(reviewed(
            &frame_on(&mut s, now, width),
            "lm-standings",
            width,
        ));
    }

    // Playing, hit by a player with a long name.
    let songs = Songs::new("last-man-review", &[maps::stream()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(10_000));
    let mut crowd = crowd_snapshot(50, true, false);
    crowd.players[0].name = "AnExtremelyLongPlayerName".into();
    room.send(&ServerMsg::LastManState(crowd));
    room.send(&ServerMsg::LastManHit {
        round: 6,
        from: 1,
        target: 2,
        amount: 800,
        sequence: 1,
    });
    assert!(wait_for(&mut s, &mut now, |s| {
        harness::game(s).is_some_and(|g| g.hp() < 1.0)
    }));
    for width in crate::layout_tests::WIDTHS {
        problems.extend(reviewed(&frame_on(&mut s, now, width), "lm-play", width));
    }

    // The same game watched by a ghost: the spectating banner over it. A spectating view
    // only starts with audio, which tests don't have, so the banner is put on the play.
    s.play.as_mut().unwrap().view.banner =
        Some("SPECTATING  (1/50)  -  AnExtremelyLongPlayerName".into());
    for width in crate::layout_tests::WIDTHS {
        problems.extend(reviewed(&frame_on(&mut s, now, width), "lm-watch", width));
    }

    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_last_man_lobby_shows_who_has_the_map_before_the_start() {
    let (mut s, mut now, room) = ghost_lobby(true);
    let mut maeko = player(1, "Maeko", false);
    maeko.has_map = true;
    let mut me = player(2, "me", false);
    me.has_map = false;
    room.send(&ServerMsg::Room {
        players: vec![maeko, me],
        map: None,
        in_match: false,
        mapguessr: false,
        common: None,
        team: None,
        locked: false,
        slots: 46,
    });
    let mut snapshot = crowd_snapshot(2, false, false);
    snapshot.players[0].name = "Maeko".into();
    room.send(&ServerMsg::LastManState(snapshot));
    assert!(wait_for(&mut s, &mut now, |s| {
        s.mp.as_ref().is_some_and(|mp| {
            mp.players.len() == 2
                && !mp.in_match
                && mp.last_man.as_ref().unwrap().snapshot.players.len() == 2
        })
    }));
    let shown = screen(&frame(&mut s, now), &[]);
    assert!(shown.contains("1/2 have the map"), "{shown}");
    assert_eq!(shown.matches(" MAP\n").count(), 1, "{shown}");
    assert_eq!(shown.matches(" --\n").count(), 1, "{shown}");
    assert!(!shown.contains("READY"), "{shown}");
}

#[test]
fn the_last_man_round_intro_calls_out_the_duel_the_catch_up_and_a_curse() {
    let songs = Songs::new("last-man-intro", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    let mut rules = last_man_rules(8_200);
    rules.combo_step = 50;
    prepare_last_man(&mut s, &mut now, &room, rules, None);
    assert_eq!(scene_name(&s), "MpWait");
    let shown = screen(&frame(&mut s, now), &[]);
    assert!(
        shown.contains("Strike the player above every 50 combo"),
        "{shown}"
    );
    assert!(
        !shown.contains("Misses hurt"),
        "level on lives, not cursed: {shown}"
    );

    // Two lives behind Maeko's three.
    let mut snapshot = last_man_snapshot(false);
    snapshot.players[1].lives = 1;
    room.send(&ServerMsg::LastManState(snapshot.clone()));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.players
        [1]
    .lives
        == 1));
    let shown = screen(&frame(&mut s, now), &[]);
    assert!(
        shown.contains("2 lives behind · Misses hurt less"),
        "{shown}"
    );

    // A ghost's curse for this round, level on lives.
    snapshot.players[1].lives = 3;
    snapshot.players[1].curse = Some(6);
    room.send(&ServerMsg::LastManState(snapshot.clone()));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.players
        [1]
    .curse
        == Some(6)));
    let shown = screen(&frame(&mut s, now), &[]);
    assert!(shown.contains("Ghost curse · Misses hurt more"), "{shown}");

    // The final duel.
    snapshot.players[1].curse = None;
    snapshot.duel = true;
    room.send(&ServerMsg::LastManState(snapshot));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.duel));
    let shown = screen(&frame(&mut s, now), &[]);
    assert!(shown.contains("FINAL DUEL"), "{shown}");
    assert!(
        shown.contains("One life · No HP recovery")
            && shown.contains("Strike the player above every 50 combo"),
        "{shown}"
    );
}

#[test]
fn the_last_man_round_intro_draws_a_localized_icon_for_each_rule() {
    let songs = Songs::new("last-man-intro-rules", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    let mut rules = last_man_rules(8200);
    rules.grace_ms = 2400;
    prepare_last_man(&mut s, &mut now, &room, rules, None);
    let mut snapshot = last_man_snapshot(false);
    snapshot.cut = true;
    snapshot.twist = Some(taiko_proto::last_man::Twist::Crumble);
    snapshot.players[1].curse = Some(6);
    room.send(&ServerMsg::LastManState(snapshot));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.cut));

    use crate::lang::Lang;
    for language in [Lang::En, Lang::Ru, Lang::Ja, Lang::ZhCn] {
        s.cfg.language = language;
        for width in crate::layout_tests::WIDTHS {
            let canvas = frame_on(&mut s, now, width);
            let mut rows = canvas
                .texts
                .iter()
                .filter(|(range, _)| {
                    canvas
                        .shapes
                        .get(range.start)
                        .is_some_and(|shape| shape.center[1] > 331.0)
                })
                .collect::<Vec<_>>();
            rows.sort_by(|(a, _), (b, _)| {
                canvas.shapes[a.start].center[1].total_cmp(&canvas.shapes[b.start].center[1])
            });
            assert_eq!(
                rows.len(),
                6,
                "{}: {}",
                language.code(),
                screen(&canvas, &[])
            );
            if language == Lang::En {
                assert_eq!(
                    rows.iter()
                        .map(|(_, text)| text.as_str())
                        .collect::<Vec<_>>(),
                    [
                        "Run out of HP and you lose a life",
                        "Strike the player above every 100 combo",
                        "Cut · Bottom players lose a life",
                        "Crumble · lane breaks",
                        "After losing a life · 2.4s safe",
                        "Ghost curse · Misses hurt more",
                    ]
                );
            }
            for ((range, text), ink) in rows.into_iter().zip([
                0xff5575,
                last_man::OPEN_COLOUR,
                0xff5575,
                0xf5a95c,
                0xa3e8ff,
                0xb59cff,
            ]) {
                let [x, y] = canvas.shapes[range.start].center;
                assert!(
                    canvas.shapes[..range.start].iter().any(|shape| {
                        shape.fill == rgba(ink, 0.96)
                            && (x - 23.0..x - 7.0).contains(&shape.center[0])
                            && (shape.center[1] - y).abs() < 7.0
                    }),
                    "{}: missing icon for {text}",
                    language.code()
                );
                assert!(
                    text.chars().all(crate::font::drawable),
                    "{}: {text}",
                    language.code()
                );
            }
            let problems = reviewed(&canvas, "lm-waiting-rules", width);
            assert!(
                problems.is_empty(),
                "{}: {}",
                language.code(),
                problems.join("\n")
            );
        }
    }
}

#[test]
fn the_last_man_reports_what_misses_cost_and_reads_the_cut() {
    let songs = Songs::new("last-man-miss-damage", &[maps::stream()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(10_000));
    assert!(pump(&mut s, &mut now, &room, |msg| matches!(
        msg,
        ClientMsg::LastManReport(report) if report.miss > 0 && report.miss_damage > 0
    )));

    let state: ServerMsg = serde_json::from_value(serde_json::json!({"LastManState": {
        "round": 6, "rounds": 10, "started": true, "finished": false, "cut": true,
        "players": [{"id": 1, "name": "Rin", "hp": 5000, "lives": 2, "eliminated": null,
            "accuracy": 9000, "done": false, "lost": 21, "danger": true, "cut": 4}],
    }}))
    .unwrap();
    let ServerMsg::LastManState(snapshot) = state else {
        panic!("not a Last Man state");
    };
    assert!(snapshot.cut);
    let row = &snapshot.players[0];
    assert_eq!((row.lost, row.danger, row.cut), (21, true, Some(4)));
    let older = serde_json::to_value(last_man_snapshot(false)).unwrap();
    assert!(older.get("cut").is_none());
    assert!(older["players"][0].get("danger").is_none());
}

#[test]
fn the_last_man_play_panel_marks_the_cut_zone() {
    let songs = Songs::new("last-man-cut-zone", &[maps::stream()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(8_200));
    let mut standings = last_man_snapshot(false);
    standings.cut = true;
    standings.players[4].danger = true;
    room.send(&ServerMsg::LastManState(standings));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.players
        [4]
    .danger));
    now += Duration::from_millis(500);
    let shown = screen(&frame(&mut s, now), &[]);
    assert!(shown.contains("Cut zone"), "{shown}");
    assert!(shown.contains("3 above the cut"), "{shown}");
}

#[test]
fn the_last_man_round_intro_explains_the_cut_and_who_it_took() {
    let songs = Songs::new("last-man-cut-intro", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    prepare_last_man(&mut s, &mut now, &room, last_man_rules(8_200), None);
    let shown = screen(&frame(&mut s, now), &[]);
    assert!(!shown.contains("Cut ·"), "no cut announced: {shown}");

    let mut snapshot = last_man_snapshot(false);
    snapshot.cut = true;
    snapshot.players[1].cut = Some(5);
    snapshot.players[1].lives = 2;
    room.send(&ServerMsg::LastManState(snapshot.clone()));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.cut));
    let canvas = frame(&mut s, now);
    let shown = screen(&canvas, &[]);
    assert!(
        shown.contains("Cut · Bottom players lose a life"),
        "{shown}"
    );
    assert!(shown.contains("Last cut cost you a life"), "{shown}");
    assert!(
        shown.contains("Strike the player above every 100 combo"),
        "{shown}"
    );
    assert!(crate::debug::layout_problems(&canvas).is_empty(), "{shown}");

    snapshot.duel = true;
    room.send(&ServerMsg::LastManState(snapshot));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.duel));
    let shown = screen(&frame(&mut s, now), &[]);
    assert!(!shown.contains("Cut ·"), "the duel has no cut: {shown}");
}

#[test]
fn the_last_man_sidebar_shows_the_duel_and_who_is_cursed() {
    let songs = Songs::new("last-man-curse-sidebar", &[maps::basics()]);
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    let room = FakeRoom::new();
    start_last_man(&mut s, &mut now, &room, last_man_rules(8_200));
    let mut snapshot = last_man_snapshot(false);
    snapshot.players[0].curse = Some(6);
    snapshot.duel = true;
    room.send(&ServerMsg::LastManState(snapshot));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.duel));
    let c = frame(&mut s, now);
    assert!(shows(&c, "FINAL DUEL"));
    assert!(!shows(&c, "R6/10"));
    // The cursed row (Maeko) gets a ghost mark before its stats.
    let curse_marks = c.shapes.len();
    let mut uncursed = last_man_snapshot(false);
    uncursed.duel = true;
    room.send(&ServerMsg::LastManState(uncursed));
    assert!(wait_for(&mut s, &mut now, |s| event_of(s).snapshot.players
        [0]
    .curse
    .is_none()));
    assert!(
        frame(&mut s, now).shapes.len() < curse_marks,
        "the curse mark is drawn"
    );
}
