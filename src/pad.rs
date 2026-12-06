//! Gamepads and drum controllers that show up as one: a button bound to a drum key
//! (`Config::pad_keys`) plays as that key, in songs and, with `Config::drum_menus`, in the menus.

use std::time::Instant;

use winit::window::Window;

use crate::{State, config};

/// The buttons gamepad mappings name, as the config writes them.
const NAMED: [&str; 19] = [
    "South",
    "East",
    "North",
    "West",
    "C",
    "Z",
    "L1",
    "L2",
    "R1",
    "R2",
    "Select",
    "Start",
    "Mode",
    "LeftStick",
    "RightStick",
    "Up",
    "Down",
    "Left",
    "Right",
];

/// A gamepad button: one its mapping names, or, on a pad no mapping knows (many drums), the
/// code the system gives it, which only holds on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadButton {
    Named(&'static str),
    Raw(u32),
}

impl PadButton {
    pub fn parse(s: &str) -> Option<PadButton> {
        if let Some(code) = s.strip_prefix('#') {
            return code.parse().ok().map(PadButton::Raw);
        }
        NAMED
            .iter()
            .find(|n| n.eq_ignore_ascii_case(s))
            .map(|&n| PadButton::Named(n))
    }

    pub fn name(self) -> String {
        match self {
            PadButton::Named(n) => n.to_string(),
            PadButton::Raw(code) => format!("#{code}"),
        }
    }
}

/// L1 and R1 the rims, L2 and R2 the faces: how drums for consoles come mapped, and a gamepad
/// held like one.
pub const DEFAULT_KEYS: [Option<PadButton>; 4] = [
    Some(PadButton::Named("L1")),
    Some(PadButton::Named("L2")),
    Some(PadButton::Named("R2")),
    Some(PadButton::Named("R1")),
];

pub fn keys_text(keys: &[Option<PadButton>; 4]) -> String {
    keys.iter()
        .map(|b| b.map_or("none".to_string(), PadButton::name))
        .collect::<Vec<_>>()
        .join(", ")
}

/// None unless there are four, each a button or `none`.
pub fn parse_keys(s: &str) -> Option<[Option<PadButton>; 4]> {
    let keys: Vec<Option<PadButton>> = s
        .split(',')
        .map(|part| match part.trim() {
            "none" => Some(None),
            name => PadButton::parse(name).map(Some),
        })
        .collect::<Option<_>>()?;
    keys.try_into().ok()
}

pub enum PadEvent {
    Button {
        button: PadButton,
        pressed: bool,
        at: Instant,
    },
    /// How many pads are plugged in now, and the name of one that just was.
    Pads {
        count: usize,
        plugged: Option<String>,
    },
}

/// Starts reading the gamepads on a thread of their own, once; `send` takes what they do.
#[cfg(not(target_os = "android"))]
pub fn listen(send: impl Fn(PadEvent) + Send + 'static) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("gamepads".into())
            .spawn(move || read_pads(send));
        if let Err(e) = spawned {
            eprintln!("gamepads: {e}");
        }
    });
}

#[cfg(not(target_os = "android"))]
fn read_pads(send: impl Fn(PadEvent)) {
    use gilrs::EventType;
    let mut gilrs = match gilrs::Gilrs::new() {
        Ok(gilrs) => gilrs,
        Err(e) => {
            eprintln!("gamepads: {e}");
            return;
        }
    };
    let count = |gilrs: &gilrs::Gilrs| {
        gilrs
            .gamepads()
            .filter(|(_, pad)| pad.is_connected())
            .count()
    };
    let pads = count(&gilrs);
    if pads > 0 {
        send(PadEvent::Pads {
            count: pads,
            plugged: None,
        });
    }
    loop {
        let Some(event) = gilrs.next_event_blocking(None) else {
            continue;
        };
        let at = happened_at(event.time);
        match event.event {
            EventType::ButtonPressed(button, code) | EventType::ButtonReleased(button, code) => {
                send(PadEvent::Button {
                    button: pad_button(button, code),
                    pressed: matches!(event.event, EventType::ButtonPressed(..)),
                    at,
                })
            }
            EventType::Connected => send(PadEvent::Pads {
                count: count(&gilrs),
                plugged: Some(gilrs.gamepad(event.id).name().to_string()),
            }),
            EventType::Disconnected => send(PadEvent::Pads {
                count: count(&gilrs),
                plugged: None,
            }),
            _ => {}
        }
    }
}

/// The instant of a press the system stamped: the window thread gets it a moment later.
#[cfg(not(target_os = "android"))]
fn happened_at(time: std::time::SystemTime) -> Instant {
    // A clock that moved since can make the stamp look far off; then it's now.
    const PLAUSIBLE: std::time::Duration = std::time::Duration::from_millis(100);
    let now = Instant::now();
    match std::time::SystemTime::now().duration_since(time) {
        Ok(ago) if ago <= PLAUSIBLE => now.checked_sub(ago).unwrap_or(now),
        _ => now,
    }
}

#[cfg(not(target_os = "android"))]
fn pad_button(button: gilrs::Button, code: gilrs::ev::Code) -> PadButton {
    use gilrs::Button as B;
    let name = match button {
        B::South => "South",
        B::East => "East",
        B::North => "North",
        B::West => "West",
        B::C => "C",
        B::Z => "Z",
        B::LeftTrigger => "L1",
        B::LeftTrigger2 => "L2",
        B::RightTrigger => "R1",
        B::RightTrigger2 => "R2",
        B::Select => "Select",
        B::Start => "Start",
        B::Mode => "Mode",
        B::LeftThumb => "LeftStick",
        B::RightThumb => "RightStick",
        B::DPadUp => "Up",
        B::DPadDown => "Down",
        B::DPadLeft => "Left",
        B::DPadRight => "Right",
        B::Unknown => return PadButton::Raw(code.into_u32()),
    };
    PadButton::Named(name)
}

impl State {
    pub(crate) fn pad_event(&mut self, event: PadEvent, window: Option<&Window>) {
        match event {
            PadEvent::Button {
                button,
                pressed,
                at,
            } => self.pad_button(button, pressed, at, window),
            PadEvent::Pads { count, plugged } => {
                self.pads = count;
                if let Some(name) = plugged {
                    self.toast(
                        tr!("{name} connected", "{name}が接続されました", "{name} подключён"; [] [name]),
                    );
                }
            }
        }
    }

    pub(crate) fn pad_button(
        &mut self,
        button: PadButton,
        pressed: bool,
        at: Instant,
        window: Option<&Window>,
    ) {
        // The pads are read whatever window is in front: a game played with one elsewhere
        // mustn't play this one. The window's own answer, as a false focus loss on Windows
        // (`press_from_window`) leaves `focused` wrong with no key to put it right.
        if !window.map_or(self.focused, Window::has_focus) {
            return;
        }
        if pressed && let Some(slot) = self.drum_being_bound() {
            self.bind_pad_button(slot, button);
            return;
        }
        let Some(slot) = self.cfg.pad_keys.iter().position(|&b| b == Some(button)) else {
            return;
        };
        let code = self.cfg.keys[slot];
        if code == config::NO_KEY && !self.in_song() {
            return;
        }
        self.pad_drum = (code == config::NO_KEY).then_some(slot);
        if pressed {
            if !self.focused {
                self.focus_gained(at);
            }
            self.key(code, false, None, at, window);
        } else {
            self.key_released_at(code, at);
        }
        self.pad_drum = None;
    }

    /// The drum (0 to 3) waiting in Settings or in the guide for its new key.
    fn drum_being_bound(&self) -> Option<usize> {
        match self.settings_ui.binding {
            Some(crate::settings::Item::Key(slot)) => Some(slot),
            _ => self.guide.binding.filter(|_| self.guide.page.is_some()),
        }
    }

    fn bind_pad_button(&mut self, slot: usize, button: PadButton) {
        self.settings_ui.binding = None;
        self.guide.binding = None;
        if let Some(other) = self.cfg.pad_keys.iter().position(|&b| b == Some(button)) {
            self.cfg.pad_keys[other] = self.cfg.pad_keys[slot];
        }
        self.cfg.pad_keys[slot] = Some(button);
        self.cfg.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_keys_round_trip_through_the_config_text() {
        let keys = [
            Some(PadButton::Named("L1")),
            None,
            Some(PadButton::Raw(305)),
            Some(PadButton::Named("Left")),
        ];
        assert_eq!(keys_text(&keys), "L1, none, #305, Left");
        assert_eq!(parse_keys(&keys_text(&keys)), Some(keys));
        assert_eq!(parse_keys(&keys_text(&DEFAULT_KEYS)), Some(DEFAULT_KEYS));
        assert_eq!(
            parse_keys("l2, r2 ,none,south"),
            Some([
                Some(PadButton::Named("L2")),
                Some(PadButton::Named("R2")),
                None,
                Some(PadButton::Named("South")),
            ])
        );
    }

    #[test]
    fn a_broken_pad_keys_line_is_not_taken() {
        assert_eq!(parse_keys("L1,L2,R2"), None, "three");
        assert_eq!(parse_keys("L1,L2,R2,R1,South"), None, "five");
        assert_eq!(parse_keys("L1,L2,Trigger,R1"), None, "no such button");
        assert_eq!(parse_keys("L1,L2,#x,R1"), None, "no code");
    }
}
