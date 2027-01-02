use onedesk::{
    control_wire::{Event, MAX_CLIPBOARD},
    internet::ControlStream,
};
use std::{
    io,
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::Duration,
};

pub(super) struct ClipboardLane {
    output: SyncSender<String>,
    input: Receiver<String>,
}

impl ClipboardLane {
    pub fn open(stream: &ControlStream, viewer: bool, grant: [u8; 8]) -> io::Result<Self> {
        let (mut tx, mut rx) = stream.clipboard(viewer, grant)?;
        let (output, send) = mpsc::sync_channel::<String>(4);
        let (incoming, input) = mpsc::sync_channel(4);
        thread::spawn(move || {
            while let Ok(text) = send.recv() {
                let mut packet = (text.len() as u32).to_be_bytes().to_vec();
                packet.extend_from_slice(text.as_bytes());
                if tx.write_packet(&packet).is_err() {
                    break;
                }
            }
        });
        thread::spawn(move || {
            loop {
                let mut header = [0; 4];
                if rx
                    .read_packet(&mut header, Duration::from_secs(86400))
                    .is_err()
                {
                    break;
                }
                let size = u32::from_be_bytes(header) as usize;
                if !(1..=MAX_CLIPBOARD).contains(&size) {
                    break;
                }
                let mut bytes = vec![0; size];
                if rx.read_packet(&mut bytes, Duration::from_secs(3)).is_err() {
                    break;
                }
                let Ok(text) = String::from_utf8(bytes) else {
                    break;
                };
                if text.contains('\0') || incoming.send(text).is_err() {
                    break;
                }
            }
        });
        Ok(Self { output, input })
    }
    pub fn send(&self, text: String) -> io::Result<()> {
        self.output
            .try_send(text)
            .map_err(|_| io::Error::other("Fila de transferência indisponível"))
    }
    pub fn take(&self, wait: bool) -> io::Result<Option<String>> {
        if wait {
            return self
                .input
                .recv_timeout(Duration::from_secs(3))
                .map(Some)
                .map_err(io::Error::other);
        }
        match self.input.try_recv() {
            Ok(text) => Ok(Some(text)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(e) => Err(io::Error::other(e)),
        }
    }
}

// Every reliable input advances an epoch. Late positions from a previous
// click, drag, or control session must never move the active pointer.
#[derive(Default)]
pub(super) struct Motion {
    epoch: u32,
    serial: u32,
}
impl Motion {
    pub fn advance(&mut self, event: Event) {
        if !matches!(event, Event::Pulse) {
            self.epoch = self.epoch.wrapping_add(1);
            self.serial = 0;
        }
    }
    pub fn packet(&mut self, grant: [u8; 8], x: u16, y: u16) -> [u8; 20] {
        self.serial = self.serial.wrapping_add(1);
        let mut data = [0; 20];
        data[..8].copy_from_slice(&grant);
        data[8..12].copy_from_slice(&self.epoch.to_be_bytes());
        data[12..16].copy_from_slice(&self.serial.to_be_bytes());
        data[16..18].copy_from_slice(&x.to_be_bytes());
        data[18..].copy_from_slice(&y.to_be_bytes());
        data
    }
    pub fn accept(&mut self, grant: [u8; 8], packet: [u8; 20]) -> Option<Event> {
        if packet[..8] != grant || packet[8..12] != self.epoch.to_be_bytes() {
            return None;
        }
        let serial = u32::from_be_bytes(packet[12..16].try_into().ok()?);
        if serial <= self.serial {
            return None;
        }
        self.serial = serial;
        Some(Event::Point {
            x: u16::from_be_bytes([packet[16], packet[17]]),
            y: u16::from_be_bytes([packet[18], packet[19]]),
            button: 0,
            down: false,
            wheel: 0,
        })
    }
}

#[test]
fn delayed_positions_cannot_cross_reliable_input_or_sessions() {
    let (mut tx, mut rx) = (Motion::default(), Motion::default());
    let first = tx.packet([1; 8], 7, 8);
    let next = tx.packet([1; 8], 9, 10);
    assert!(rx.accept([2; 8], first).is_none());
    assert!(rx.accept([1; 8], next).unwrap().is_motion());
    assert!(rx.accept([1; 8], first).is_none());
    let last = tx.packet([1; 8], 2, 3);
    rx.advance(Event::Release);
    assert!(rx.accept([1; 8], last).is_none());
    tx.advance(Event::Release);
    assert!(rx.accept([1; 8], tx.packet([1; 8], 4, 4)).is_some());
}
