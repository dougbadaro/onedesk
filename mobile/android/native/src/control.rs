use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use onedesk::control_wire::{Event, GREETING, RESPONSE, TEXT_GREETING};
use onedesk::internet::ControlStream;

pub struct Control {
    state: Arc<AtomicI32>,
    input: SyncSender<Event>,
}

impl Control {
    pub fn start(open: impl Fn() -> io::Result<ControlStream> + Send + 'static) -> Self {
        let state = Arc::new(AtomicI32::new(0));
        let worker = state.clone();
        let (input, events) = mpsc::sync_channel::<Event>(128);
        thread::spawn(move || {
            let handshake = |greeting: &[u8; 8]| -> io::Result<_> {
                let mut stream = open()?;
                stream.write_packet(greeting)?;
                let mut grant = [0; 8];
                stream.read_packet(&mut grant, Duration::from_secs(3))?;
                Ok((stream, grant))
            };
            let (channel, mode) = match handshake(TEXT_GREETING) {
                Ok(channel) => (Ok(channel), 1),
                Err(_) => (handshake(GREETING), 2),
            };
            let Ok((stream, grant)) = channel else {
                worker.store(-1, Ordering::Release);
                return;
            };
            let (mut writer, mut reader) = stream.split();
            if worker
                .compare_exchange(0, mode, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return;
            }
            let reader_state = worker.clone();
            thread::spawn(move || {
                while reader_state.load(Ordering::Acquire) > 0 {
                    if reader
                        .read_packet(&mut [0; RESPONSE], Duration::from_secs(4))
                        .is_err()
                    {
                        reader_state.store(-1, Ordering::Release);
                        break;
                    }
                }
            });
            let mut pulse = Instant::now();
            while worker.load(Ordering::Acquire) > 0 {
                match events.recv_timeout(Duration::from_millis(180)) {
                    Ok(event) => {
                        if writer.write_packet(&event.encode(grant, 0)).is_err() {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                if pulse.elapsed() >= Duration::from_millis(750) {
                    if writer.write_packet(&Event::Pulse.encode(grant, 0)).is_err() {
                        break;
                    }
                    pulse = Instant::now();
                }
            }
            let _ = writer.write_packet(&Event::Release.encode(grant, 0));
            worker.store(-1, Ordering::Release);
        });
        Self { state, input }
    }

    pub fn status(&self) -> i32 {
        self.state.load(Ordering::Acquire)
    }

    pub fn send(&self, event: Event) {
        let status = self.status();
        if status <= 0 || (matches!(event, Event::Text(_)) && status != 1) {
            return;
        }
        if let Err(TrySendError::Full(event)) = self.input.try_send(event)
            && !event.is_motion()
        {
            // Cancel instead of leaving a key or mouse button held.
            self.state.store(-1, Ordering::Release);
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        self.state.store(-1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use onedesk::control_wire::{PACKET, reply};
    use onedesk::internet::Internet;
    use onedesk::session::CODE_LEN;

    #[test]
    #[ignore = "precisa acessar o relay para criar o convite de uma sessão sintética"]
    fn sends_touch_and_text_through_an_authenticated_session() {
        let host = Internet::bind(false).unwrap();
        let code = [42; CODE_LEN];
        let invite = host.invite_with_direct(&code).unwrap().parse().unwrap();
        let (observed, actions) = mpsc::channel();
        let server = thread::spawn(move || {
            let video = host.accept(&code).unwrap();
            let mut input = video.control_channel(false)().unwrap();
            let mut greeting = [0; 8];
            input
                .read_packet(&mut greeting, Duration::from_secs(4))
                .unwrap();
            assert_eq!(&greeting, TEXT_GREETING);
            let grant = [6; 8];
            input.write_packet(&grant).unwrap();
            loop {
                let mut packet = [0; PACKET];
                input
                    .read_packet(&mut packet, Duration::from_secs(4))
                    .unwrap();
                let (_, event) = Event::decode(packet, grant).unwrap();
                if matches!(event, Event::Pulse) {
                    input.write_packet(&reply(0, 0, true)).unwrap();
                    continue;
                }
                observed.send(event).unwrap();
                if matches!(event, Event::Release) {
                    break;
                }
            }
        });
        let viewer = Internet::bind_viewer().unwrap();
        let video = viewer.connect(&invite).unwrap();
        let control = Control::start(video.control_channel(true));
        let deadline = Instant::now() + Duration::from_secs(5);
        while control.status() == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(control.status(), 1);
        for event in [
            Event::Point {
                x: 32000,
                y: 32000,
                button: 1,
                down: true,
                wheel: 0,
            },
            Event::Point {
                x: 32000,
                y: 32000,
                button: 1,
                down: false,
                wheel: 0,
            },
            Event::Text('á'),
        ] {
            control.send(event);
            assert_eq!(actions.recv_timeout(Duration::from_secs(2)).unwrap(), event);
        }
        drop(control);
        assert_eq!(
            actions.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Release
        );
        server.join().unwrap();
    }
}
