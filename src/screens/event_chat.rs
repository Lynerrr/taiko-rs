use super::screen::Key;
use crate::{Canvas, State, hit::Hit, multiplayer};
use winit::keyboard::KeyCode;

#[derive(Default)]
pub(crate) struct EventChat {
    pub(crate) open: bool,
}

impl EventChat {
    pub(crate) fn toggle(&mut self, room: &mut multiplayer::Session) {
        self.open = !self.open;
        if self.open {
            room.focus_chat();
        } else {
            room.chat_input = None;
        }
    }

    pub(crate) fn key(&mut self, state: &mut State, key: Key) -> bool {
        let Some(room) = &mut state.mp else {
            return false;
        };
        if self.open && key.code == KeyCode::Escape {
            if !key.repeat {
                self.toggle(room);
            }
        } else if self.open && room.chat_input.is_some() {
            state.lobby_chat_key(key.code, key.text);
        } else if key.code == KeyCode::KeyT {
            if !key.repeat {
                if self.open {
                    room.focus_chat();
                } else {
                    self.toggle(room);
                }
            }
        } else {
            return false;
        }
        true
    }

    pub(crate) fn draw(
        &self,
        canvas: &mut Canvas,
        room: &mut multiplayer::Session,
        [x, y, width, height]: [f32; 4],
    ) {
        let chat = tr!("CHAT", "チャット", "ЧАТ");
        let label = if self.open {
            tr!("Close  [Esc]").to_owned()
        } else if room.chat_unread > 0 {
            format!("{chat}  {}", room.chat_unread)
        } else {
            format!("{chat}  [T]")
        };
        canvas.button(
            x,
            y,
            72.0,
            18.0,
            &label,
            7.0,
            Hit::EventChatToggle,
            self.open,
        );
        if self.open {
            room.chat_unread = 0;
            canvas.hit(x, y + 22.0, width, height, Hit::EventChatPanel);
            multiplayer::draw_room_chat(canvas, room, [x, y + 22.0, width, height]);
        }
    }
}
