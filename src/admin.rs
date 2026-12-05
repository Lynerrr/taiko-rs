//! Admins' chat commands ("/ban troll", "/mute troll 30m"): typed in any chat box of the F9
//! panel or in its ADMIN tab, sent as `Up::Admin` (the server checks every one).

use crate::online::AdminOp;

/// What a command asks for.
#[derive(Debug, PartialEq)]
pub enum Command {
    Op(AdminOp),
    /// Watch anyone's solo play, without them being told.
    Watch(String),
    /// Clear a map's whole board: the map given by its hash, or else the selected one.
    DeleteBoard(Option<u64>),
    Help,
}

/// The commands, for /help.
pub const HELP: &str = "/ban /unban /kick /mute name 30m|2h|1d /unmute /rename old new /nominator name on|off /rmpfp /purge /lookup /watch /announce text /delplay id /delboard [map hash] /pp id value|reset /roomkick room name /closeroom room /overview";

/// Every command `parse` knows.
const COMMANDS: [&str; 19] = [
    "/ban",
    "/unban",
    "/kick",
    "/mute",
    "/unmute",
    "/rename",
    "/nominator",
    "/rmpfp",
    "/purge",
    "/lookup",
    "/watch",
    "/announce",
    "/delplay",
    "/delboard",
    "/pp",
    "/roomkick",
    "/closeroom",
    "/overview",
    "/help",
];

/// Whether `text` is meant as an admin command (else it's a chat line, `/np` included).
pub fn is_command(text: &str) -> bool {
    let word = text.split_whitespace().next().unwrap_or("");
    COMMANDS.contains(&word.to_ascii_lowercase().as_str())
}

/// The command a chat line starts with ("/bna troll": "/bna"), known or not; None for text
/// that only starts with a slash ("/o\", "/ hi", "/5").
pub fn command_word(text: &str) -> Option<&str> {
    let word = text.split_whitespace().next()?;
    let name = word.strip_prefix('/')?;
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic())).then_some(word)
}

/// A switch's word: on/off, true/false, yes/no or 1/0 (None: none of them).
fn switch(word: &str) -> Option<bool> {
    match word.to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Some(true),
        "off" | "false" | "no" | "0" => Some(false),
        _ => None,
    }
}

/// A mute's length: "30m", "2h", "1d", or plain minutes.
fn minutes(s: &str) -> Result<u32, String> {
    let s = s.trim().to_ascii_lowercase();
    let (n, unit) = match s.char_indices().find(|(_, c)| !c.is_ascii_digit()) {
        Some((i, _)) => (&s[..i], &s[i..]),
        None => (s.as_str(), "m"),
    };
    let n: u32 = n
        .parse()
        .map_err(|_| format!("how long is \"{s}\"? say 30m, 2h or 1d"))?;
    let per = match unit {
        "m" | "min" => 1,
        "h" => 60,
        "d" => 1440,
        _ => return Err(format!("how long is \"{s}\"? say 30m, 2h or 1d")),
    };
    Ok(n.saturating_mul(per))
}

/// `text` as a command.
pub fn parse(text: &str) -> Result<Command, String> {
    let mut words = text.split_whitespace();
    let cmd = words.next().unwrap_or("").to_ascii_lowercase();
    let args: Vec<&str> = words.collect();
    let need = |n: usize, usage: &str| {
        if args.len() < n {
            Err(format!("usage: {usage}"))
        } else {
            Ok(())
        }
    };
    let name = |i: usize| args[i].to_string();
    let id = |i: usize| {
        args[i]
            .parse::<u64>()
            .map_err(|_| format!("\"{}\" isn't a play's number", args[i]))
    };
    let op = |o: AdminOp| Ok(Command::Op(o));
    match cmd.as_str() {
        "/help" => Ok(Command::Help),
        "/overview" => op(AdminOp::Overview),
        "/ban" | "/unban" => {
            need(1, &format!("{cmd} name"))?;
            op(AdminOp::Ban {
                name: name(0),
                on: cmd == "/ban",
            })
        }
        "/kick" => {
            need(1, "/kick name")?;
            op(AdminOp::Kick { name: name(0) })
        }
        "/mute" => {
            need(1, "/mute name [30m|2h|1d]")?;
            let m = if args.len() > 1 {
                minutes(args[1])?
            } else {
                30
            };
            if m == 0 {
                return Err("a mute lasts at least a minute (/unmute lets them back)".into());
            }
            op(AdminOp::Mute {
                name: name(0),
                minutes: m,
            })
        }
        "/unmute" => {
            need(1, "/unmute name")?;
            op(AdminOp::Mute {
                name: name(0),
                minutes: 0,
            })
        }
        "/rename" => {
            need(2, "/rename name new_name")?;
            op(AdminOp::Rename {
                name: name(0),
                new: name(1),
            })
        }
        "/nominator" => {
            need(2, "/nominator name on|off")?;
            let on = switch(args[1]).ok_or_else(|| {
                let word = args[1];
                tr!(
                    "\"{word}\" isn't on or off (usage: /nominator name on|off)",
                    "\"{word}\" は on か off ではありません (使い方: /nominator name on|off)",
                    "\"{word}\" — не on и не off (как надо: /nominator name on|off)";
                    [] [word]
                )
            })?;
            op(AdminOp::Nominator { name: name(0), on })
        }
        "/rmpfp" => {
            need(1, "/rmpfp name")?;
            op(AdminOp::RemoveAvatar { name: name(0) })
        }
        "/purge" => {
            need(1, "/purge name")?;
            op(AdminOp::PurgeGlobal { name: name(0) })
        }
        "/lookup" => {
            need(1, "/lookup name")?;
            op(AdminOp::Lookup { name: name(0) })
        }
        "/watch" => {
            need(1, "/watch name")?;
            Ok(Command::Watch(name(0)))
        }
        "/announce" => {
            let rest = text.trim_start().get(cmd.len()..).unwrap_or("").trim();
            if rest.is_empty() {
                return Err("usage: /announce text".into());
            }
            op(AdminOp::Announce(rest.to_string()))
        }
        "/delplay" => {
            need(1, "/delplay id")?;
            op(AdminOp::DeletePlay { id: id(0)? })
        }
        "/delboard" => match args.first() {
            None => Ok(Command::DeleteBoard(None)),
            Some(hash) => u64::from_str_radix(hash.trim_start_matches("0x"), 16)
                .ok()
                .filter(|&map| map != 0)
                .map(|map| Command::DeleteBoard(Some(map)))
                .ok_or_else(|| format!("\"{hash}\" isn't a map hash (16 hex digits)")),
        },
        "/pp" => {
            need(2, "/pp id value|reset")?;
            let pp = if args[1].eq_ignore_ascii_case("reset") {
                None
            } else {
                let pp = args[1]
                    .parse::<f64>()
                    .ok()
                    .filter(|pp| pp.is_finite() && *pp >= 0.0)
                    .ok_or_else(|| {
                        tr!(
                            "pp is a number from 0 up, or reset",
                            "pp は 0 以上の数か reset です",
                            "pp — число от 0 и больше или reset"
                        )
                        .to_string()
                    })?;
                Some(pp)
            };
            op(AdminOp::SetPp { id: id(0)?, pp })
        }
        "/roomkick" => {
            need(2, "/roomkick room name")?;
            let room = args[0]
                .parse()
                .map_err(|_| format!("\"{}\" isn't a lobby's number", args[0]))?;
            op(AdminOp::KickFromRoom {
                room,
                name: name(1),
            })
        }
        "/closeroom" => {
            need(1, "/closeroom room")?;
            let room = args[0]
                .parse()
                .map_err(|_| format!("\"{}\" isn't a lobby's number", args[0]))?;
            op(AdminOp::CloseRoom { room })
        }
        _ => Err(format!("no such command: {cmd} (/help lists them)")),
    }
}

/// How long ago, or how long for, in a few characters: "3h 12m", "2d 4h", "45s".
pub fn span(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        3600..86400 => format!("{}h {}m", secs / 3600, secs / 60 % 60),
        _ => format!("{}d {}h", secs / 86400, secs / 3600 % 24),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_become_admin_ops() {
        assert_eq!(
            parse("/ban troll"),
            Ok(Command::Op(AdminOp::Ban {
                name: "troll".into(),
                on: true
            }))
        );
        assert_eq!(
            parse("/UNBAN troll"),
            Ok(Command::Op(AdminOp::Ban {
                name: "troll".into(),
                on: false
            }))
        );
        assert_eq!(
            parse("/mute troll 2h"),
            Ok(Command::Op(AdminOp::Mute {
                name: "troll".into(),
                minutes: 120
            }))
        );
        assert_eq!(
            parse("/mute troll"),
            Ok(Command::Op(AdminOp::Mute {
                name: "troll".into(),
                minutes: 30
            }))
        );
        assert_eq!(
            parse("/mute troll 1d"),
            Ok(Command::Op(AdminOp::Mute {
                name: "troll".into(),
                minutes: 1440
            }))
        );
        assert_eq!(
            parse("/unmute troll"),
            Ok(Command::Op(AdminOp::Mute {
                name: "troll".into(),
                minutes: 0
            }))
        );
        assert_eq!(
            parse("/nominator ann off"),
            Ok(Command::Op(AdminOp::Nominator {
                name: "ann".into(),
                on: false
            }))
        );
        assert_eq!(
            parse("/announce  restart in 5 minutes!"),
            Ok(Command::Op(AdminOp::Announce(
                "restart in 5 minutes!".into()
            )))
        );
        assert_eq!(
            parse("/pp 12 reset"),
            Ok(Command::Op(AdminOp::SetPp { id: 12, pp: None }))
        );
        assert_eq!(
            parse("/pp 12 345.5"),
            Ok(Command::Op(AdminOp::SetPp {
                id: 12,
                pp: Some(345.5)
            }))
        );
        assert_eq!(
            parse("/roomkick 3 troll"),
            Ok(Command::Op(AdminOp::KickFromRoom {
                room: 3,
                name: "troll".into()
            }))
        );
        assert_eq!(parse("/watch bob"), Ok(Command::Watch("bob".into())));
        assert!(parse("/ban").unwrap_err().starts_with("usage"));
        assert!(parse("/mute troll forever").is_err());
        assert!(parse("/delplay x").is_err());
        assert_eq!(parse("/delboard"), Ok(Command::DeleteBoard(None)));
        assert_eq!(
            parse("/delboard 00ab12cd34ef5678"),
            Ok(Command::DeleteBoard(Some(0x00ab_12cd_34ef_5678)))
        );
        assert_eq!(
            parse("/delboard 0xff"),
            Ok(Command::DeleteBoard(Some(0xff)))
        );
        assert!(parse("/delboard nope").is_err());
        assert!(parse("/delboard 0").is_err());
        assert!(parse("/frobnicate").is_err());
    }

    #[test]
    fn nominator_takes_only_a_clear_on_or_off() {
        let nominator = |text: &str| match parse(text) {
            Ok(Command::Op(AdminOp::Nominator { on, .. })) => Ok(on),
            Ok(other) => panic!("{text}: {other:?}"),
            Err(e) => Err(e),
        };
        for word in ["on", "ON", "true", "yes", "1"] {
            assert_eq!(nominator(&format!("/nominator ann {word}")), Ok(true));
        }
        for word in ["off", "False", "false", "no", "0"] {
            assert_eq!(nominator(&format!("/nominator ann {word}")), Ok(false));
        }
        for text in [
            "/nominator ann nope",
            "/nominator ann revoke",
            "/nominator ann",
        ] {
            assert!(nominator(text).is_err(), "{text} must not grant");
        }
    }

    #[test]
    fn pp_must_be_a_real_number_from_zero_up() {
        for value in [
            "NaN", "nan", "inf", "-inf", "infinity", "-5", "-0.1", "1e400",
        ] {
            assert!(parse(&format!("/pp 12 {value}")).is_err(), "/pp 12 {value}");
        }
        assert_eq!(
            parse("/pp 12 0"),
            Ok(Command::Op(AdminOp::SetPp {
                id: 12,
                pp: Some(0.0)
            }))
        );
    }

    #[test]
    fn only_admin_commands_are_taken_from_chat() {
        assert!(is_command("/ban troll") && is_command("  /help"));
        assert!(!is_command("/np") && !is_command("hello /ban") && !is_command(""));
    }

    #[test]
    fn help_lists_every_command() {
        let listed: Vec<&str> = HELP
            .split_whitespace()
            .filter(|w| w.starts_with('/'))
            .collect();
        for command in COMMANDS.iter().filter(|&&c| c != "/help") {
            assert!(listed.contains(command), "/help leaves out {command}");
            assert!(
                !matches!(parse(command), Err(e) if e.starts_with("no such command")),
                "{command} parses"
            );
        }
    }

    #[test]
    fn a_slash_word_is_a_command_but_a_slash_face_is_not() {
        assert_eq!(command_word("/bna troll"), Some("/bna"));
        assert_eq!(command_word("  /Hello"), Some("/Hello"));
        for text in ["/o\\", "/ hi", "/5", "hi /ban", "", "/"] {
            assert_eq!(command_word(text), None, "{text}");
        }
    }

    #[test]
    fn spans_are_short() {
        assert_eq!(span(42), "42s");
        assert_eq!(span(5 * 60), "5m");
        assert_eq!(span(3 * 3600 + 12 * 60), "3h 12m");
        assert_eq!(span(2 * 86400 + 4 * 3600), "2d 4h");
    }
}
