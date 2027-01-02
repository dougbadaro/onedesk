pub const LANES_GREETING: &[u8; 8] = b"ODCTRL08";
pub const CLIPBOARD_PROBE_GREETING: &[u8; 8] = b"ODCTRL07";
pub const CLIPBOARD_UPLOAD_GREETING: &[u8; 8] = b"ODCTRL06";
pub const CLIPBOARD_GREETING: &[u8; 8] = b"ODCTRL05";
pub const TEXT_GREETING: &[u8; 8] = b"ODCTRL04";
pub const GREETING: &[u8; 8] = b"ODCTRL03";
pub const PREVIOUS_GREETING: &[u8; 8] = b"ODCTRL02";
pub const LEGACY_GREETING: &[u8; 8] = b"ODCTRL01";
pub const PACKET: usize = 22;
pub const RESPONSE: usize = 9;
pub const MAX_CLIPBOARD: usize = 64 * 1024;
pub const CLIPBOARD_RESPONSE: u8 = 2;

pub fn clipboard_header(length: usize) -> [u8; RESPONSE] {
    let mut packet = reply(0, length as u32, false);
    packet[8] = CLIPBOARD_RESPONSE;
    packet
}

pub fn clipboard_length(header: [u8; RESPONSE]) -> Option<usize> {
    let length = u32::from_be_bytes(header[4..8].try_into().unwrap()) as usize;
    (header[..4] == [0; 4]
        && header[8] == CLIPBOARD_RESPONSE
        && (1..=MAX_CLIPBOARD).contains(&length))
    .then_some(length)
}

pub fn clipboard_upload(grant: [u8; 8], length: usize, paste: bool) -> [u8; PACKET] {
    let mut packet = [0; PACKET];
    packet[..8].copy_from_slice(&grant);
    packet[12] = 6;
    packet[13..17].copy_from_slice(&(length as u32).to_be_bytes());
    packet[17] = paste.into();
    packet
}

pub fn clipboard_upload_details(packet: [u8; PACKET], grant: [u8; 8]) -> Option<(usize, bool)> {
    if packet[..8] != grant || packet[8..12] != [0; 4] {
        return None;
    }
    let [6, a, b, c, d, paste @ 0..=1, 0, 0, 0, 0] = packet[12..] else {
        return None;
    };
    let length = u32::from_be_bytes([a, b, c, d]) as usize;
    (1..=MAX_CLIPBOARD)
        .contains(&length)
        .then_some((length, paste == 1))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Key {
        scan: u8,
        extended: bool,
        down: bool,
    },
    Point {
        x: u16,
        y: u16,
        button: u8,
        down: bool,
        wheel: i16,
    },
    Text(char),
    Pulse,
    Release,
}

impl Event {
    pub fn is_motion(self) -> bool {
        matches!(
            self,
            Self::Point {
                button: 0,
                wheel: 0,
                ..
            }
        )
    }

    pub fn encode(self, grant: [u8; 8], id: u32) -> [u8; PACKET] {
        let mut packet = [0; PACKET];
        packet[..8].copy_from_slice(&grant);
        packet[8..12].copy_from_slice(&id.to_be_bytes());
        let tail = &mut packet[12..];
        match self {
            Self::Key {
                scan,
                extended,
                down,
            } => tail[..4].copy_from_slice(&[1, scan, extended.into(), down.into()]),
            Self::Point {
                x,
                y,
                button,
                down,
                wheel,
            } => {
                tail[0] = 2;
                tail[1..3].copy_from_slice(&x.to_be_bytes());
                tail[3..5].copy_from_slice(&y.to_be_bytes());
                tail[5] = button;
                tail[6] = down.into();
                tail[7..9].copy_from_slice(&wheel.to_be_bytes());
            }
            Self::Text(character) => {
                tail[0] = 5;
                tail[1..5].copy_from_slice(&(character as u32).to_be_bytes());
            }
            Self::Pulse => tail[0] = 3,
            Self::Release => tail[0] = 4,
        }
        packet
    }

    pub fn decode(packet: [u8; PACKET], grant: [u8; 8]) -> Option<(u32, Self)> {
        if packet[..8] != grant {
            return None;
        }
        let id = u32::from_be_bytes(packet[8..12].try_into().unwrap());
        let tail = &packet[12..];
        let event = match *tail {
            [
                1,
                scan @ 1..=127,
                extended @ 0..=1,
                down @ 0..=1,
                0,
                0,
                0,
                0,
                0,
                0,
            ] => Self::Key {
                scan,
                extended: extended != 0,
                down: down != 0,
            },
            [2, x1, x2, y1, y2, button @ 0..=3, down @ 0..=1, w1, w2, 0]
                if (button == 0 && down == 0) || (button != 0 && w1 == 0 && w2 == 0) =>
            {
                Self::Point {
                    x: u16::from_be_bytes([x1, x2]),
                    y: u16::from_be_bytes([y1, y2]),
                    button,
                    down: down != 0,
                    wheel: i16::from_be_bytes([w1, w2]),
                }
            }
            [5, a, b, c, d, 0, 0, 0, 0, 0] => {
                Self::Text(char::from_u32(u32::from_be_bytes([a, b, c, d]))?)
            }
            [3, 0, 0, 0, 0, 0, 0, 0, 0, 0] if id == 0 => Self::Pulse,
            [4, 0, 0, 0, 0, 0, 0, 0, 0, 0] if id == 0 => Self::Release,
            _ => return None,
        };
        Some((id, event))
    }
}

pub fn reply(id: u32, micros: u32, applied: bool) -> [u8; RESPONSE] {
    let mut packet = [0; RESPONSE];
    packet[..4].copy_from_slice(&id.to_be_bytes());
    packet[4..8].copy_from_slice(&micros.to_be_bytes());
    packet[8] = applied.into();
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_clipboard_frames_from_acknowledgements_and_bounds_the_payload() {
        assert_eq!(clipboard_length(clipboard_header(80)), Some(80));
        assert_eq!(clipboard_length(clipboard_header(0)), None);
        assert_eq!(clipboard_length(clipboard_header(MAX_CLIPBOARD + 1)), None);
        assert_eq!(clipboard_length(reply(0, 80, true)), None);
    }

    #[test]
    fn clipboard_upload_requires_the_current_grant_and_a_bounded_body() {
        let grant = [23; 8];
        let paste = clipboard_upload(grant, 100, true);
        assert_eq!(clipboard_upload_details(paste, grant), Some((100, true)));
        assert_eq!(clipboard_upload_details(paste, [24; 8]), None);
        assert_eq!(
            clipboard_upload_details(clipboard_upload(grant, MAX_CLIPBOARD + 1, false), grant),
            None
        );
        assert!(Event::decode(paste, grant).is_none());
    }

    #[test]
    fn accepts_only_events_with_the_current_grant() {
        let point = Event::Point {
            x: 20,
            y: 30,
            button: 1,
            down: true,
            wheel: 0,
        };
        let packet = point.encode([7; 8], 9);
        assert_eq!(Event::decode(packet, [7; 8]), Some((9, point)));
        assert_eq!(Event::decode(packet, [8; 8]), None);
        let typed = Event::Text('é');
        assert_eq!(
            Event::decode(typed.encode([7; 8], 0), [7; 8]),
            Some((0, typed))
        );
        let mut invalid = packet;
        invalid[17] = 4;
        assert_eq!(Event::decode(invalid, [7; 8]), None);
    }
}
