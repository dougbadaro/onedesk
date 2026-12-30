use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use onedesk::control_wire::{
    CLIPBOARD_GREETING, CLIPBOARD_RESPONSE, CLIPBOARD_UPLOAD_GREETING, Event, GREETING,
    MAX_CLIPBOARD, RESPONSE, TEXT_GREETING, clipboard_length, clipboard_upload,
};
use onedesk::internet::ControlStream;

const QUEUE_LIMIT: usize = 128;
const PULSE: Duration = Duration::from_millis(750);
const POLL: Duration = Duration::from_millis(180);
const RETRY: Duration = Duration::from_secs(3);
const SLOW_RETRY: Duration = Duration::from_secs(8);

pub struct Control(Arc<Shared>);

#[derive(Default)]
struct Shared {
    status: AtomicI32,
    stopped: AtomicBool,
    queue: Mutex<InputQueue>,
    clipboard: Mutex<Option<String>>,
    wake: Condvar,
}

#[derive(Default)]
struct InputQueue {
    events: VecDeque<Command>,
    interrupted: bool,
    clipboard_upload: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Input(Event),
    Clipboard { text: String, paste: bool },
}

impl Command {
    fn is_motion(&self) -> bool {
        matches!(self, Self::Input(event) if event.is_motion())
    }

    fn is_clipboard_update(&self) -> bool {
        matches!(self, Self::Clipboard { paste: false, .. })
    }
}

impl InputQueue {
    fn push(&mut self, event: Command) -> bool {
        if self.interrupted {
            return false;
        }
        if self.events.back().is_some_and(|last| {
            (event.is_motion() && last.is_motion())
                || (event.is_clipboard_update() && last.is_clipboard_update())
        }) {
            *self.events.back_mut().unwrap() = event;
            return true;
        }
        if self.events.len() == QUEUE_LIMIT {
            if event.is_motion() {
                return false;
            }
            if let Some(index) = self.events.iter().position(Command::is_motion) {
                self.events.remove(index);
            } else {
                // Reset both ends rather than leave a button or key held.
                self.events.clear();
                self.interrupted = true;
                return false;
            }
        }
        self.events.push_back(event);
        true
    }
}

impl Control {
    pub fn start(open: impl Fn() -> io::Result<ControlStream> + Send + 'static) -> Self {
        let shared = Arc::new(Shared::default());
        let worker = shared.clone();
        thread::spawn(move || reconnect(&worker, &open));
        Self(shared)
    }

    pub fn status(&self) -> i32 {
        self.0.status.load(Ordering::Acquire)
    }

    pub fn take_clipboard(&self) -> Option<String> {
        self.0.clipboard.lock().unwrap().take()
    }

    pub fn can_send_clipboard(&self) -> bool {
        self.0.queue.lock().unwrap().clipboard_upload && self.status() == 1
    }

    pub fn send_clipboard(&self, text: String, paste: bool) -> bool {
        if !(1..=MAX_CLIPBOARD).contains(&text.len()) || text.contains('\0') {
            return false;
        }
        let mut queue = self.0.queue.lock().unwrap();
        if !queue.clipboard_upload || self.status() != 1 {
            return false;
        }
        let queued = queue.push(Command::Clipboard { text, paste });
        self.0.wake.notify_one();
        queued
    }

    pub fn send(&self, event: Event) {
        let mut queue = self.0.queue.lock().unwrap();
        let status = self.status();
        if status <= 0 || (matches!(event, Event::Text(_)) && status != 1) {
            return;
        }
        queue.push(Command::Input(event));
        self.0.wake.notify_one();
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        let _queue = self.0.queue.lock().unwrap();
        self.0.stopped.store(true, Ordering::Release);
        self.0.wake.notify_one();
    }
}

fn reconnect(shared: &Arc<Shared>, open: &impl Fn() -> io::Result<ControlStream>) {
    let handshake = |greeting: &[u8; 8]| -> io::Result<_> {
        let mut stream = open()?;
        stream.write_packet(greeting)?;
        let mut grant = [0; 8];
        stream.read_packet(&mut grant, Duration::from_secs(3))?;
        Ok((stream, grant))
    };
    let mut failures = 0u32;
    while !shared.stopped.load(Ordering::Acquire) {
        let channel = [
            (CLIPBOARD_UPLOAD_GREETING, 1),
            (CLIPBOARD_GREETING, 1),
            (TEXT_GREETING, 1),
            (GREETING, 2),
        ]
        .into_iter()
        .take_while(|_| !shared.stopped.load(Ordering::Acquire))
        .find_map(|(greeting, mode)| {
            handshake(greeting)
                .ok()
                .map(|(stream, grant)| (stream, grant, mode, greeting))
        });
        if let Some((stream, grant, mode, greeting)) = channel {
            if shared.stopped.load(Ordering::Acquire) {
                break;
            }
            failures = 0;
            let upload = greeting == CLIPBOARD_UPLOAD_GREETING;
            {
                let mut queue = shared.queue.lock().unwrap();
                queue.clipboard_upload = upload;
                shared.status.store(mode, Ordering::Release);
            }
            send_events(
                shared,
                stream,
                grant,
                upload || greeting == CLIPBOARD_GREETING,
            );
        } else {
            failures = failures.saturating_add(1);
        }
        let unavailable = failures >= 3;
        let mut queue = shared.queue.lock().unwrap();
        shared
            .status
            .store(if unavailable { -2 } else { -1 }, Ordering::Release);
        *queue = InputQueue::default();
        let _ = shared
            .wake
            .wait_timeout_while(queue, if unavailable { SLOW_RETRY } else { RETRY }, |_| {
                !shared.stopped.load(Ordering::Acquire)
            })
            .unwrap();
    }
}

fn send_events(shared: &Arc<Shared>, stream: ControlStream, grant: [u8; 8], clipboard: bool) {
    let (mut writer, mut reader) = stream.split();
    let connected = Arc::new(AtomicBool::new(true));
    let receiving = connected.clone();
    let incoming = shared.clone();
    thread::spawn(move || {
        while receiving.load(Ordering::Acquire) {
            let mut header = [0; RESPONSE];
            if reader
                .read_packet(&mut header, Duration::from_secs(4))
                .is_err()
            {
                break;
            }
            if clipboard && header[8] == CLIPBOARD_RESPONSE {
                let Some(length) = clipboard_length(header) else {
                    break;
                };
                let mut bytes = vec![0; length];
                if reader
                    .read_packet(&mut bytes, Duration::from_secs(4))
                    .is_err()
                {
                    break;
                }
                if let Ok(text) = String::from_utf8(bytes) {
                    let mut latest = incoming.clipboard.lock().unwrap();
                    if receiving.load(Ordering::Acquire) {
                        *latest = Some(text);
                    }
                }
            }
        }
        receiving.store(false, Ordering::Release);
    });
    let mut pulse = Instant::now();
    while connected.load(Ordering::Acquire) {
        let event = {
            let queue = shared.queue.lock().unwrap();
            let (mut queue, _) = shared
                .wake
                .wait_timeout_while(queue, POLL, |queue| {
                    queue.events.is_empty()
                        && !queue.interrupted
                        && !shared.stopped.load(Ordering::Acquire)
                })
                .unwrap();
            if queue.interrupted || shared.stopped.load(Ordering::Acquire) {
                break;
            }
            queue.events.pop_front()
        };
        let result = match event {
            Some(Command::Input(event)) => writer.write_packet(&event.encode(grant, 0)),
            Some(Command::Clipboard { text, paste }) => {
                let mut packet = clipboard_upload(grant, text.len(), paste).to_vec();
                packet.extend_from_slice(text.as_bytes());
                writer.write_packet(&packet)
            }
            None => Ok(()),
        };
        if result.is_err() {
            break;
        }
        if pulse.elapsed() >= PULSE {
            if writer.write_packet(&Event::Pulse.encode(grant, 0)).is_err() {
                break;
            }
            pulse = Instant::now();
        }
    }
    connected.store(false, Ordering::Release);
    shared.clipboard.lock().unwrap().take();
    let _ = writer.write_packet(&Event::Release.encode(grant, 0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use onedesk::control_wire::{PACKET, clipboard_header, clipboard_upload_details, reply};
    use onedesk::internet::Internet;
    use onedesk::session::CODE_LEN;
    use std::sync::mpsc;

    fn point(x: u16, button: u8, down: bool) -> Event {
        Event::Point {
            x,
            y: 24000,
            button,
            down,
            wheel: 0,
        }
    }

    #[test]
    fn coalesces_a_swipe_without_dropping_clicks_or_drag_transitions() {
        let mut queue = InputQueue::default();
        for x in 0..1000 {
            queue.push(Command::Input(point(x, 0, false)));
        }
        queue.push(Command::Input(point(1000, 1, true)));
        for x in 1001..2000 {
            queue.push(Command::Input(point(x, 0, false)));
        }
        queue.push(Command::Input(point(2000, 1, false)));
        assert_eq!(
            queue.events.into_iter().collect::<Vec<_>>(),
            [
                point(999, 0, false),
                point(1000, 1, true),
                point(1999, 0, false),
                point(2000, 1, false)
            ]
            .map(Command::Input)
        );
        assert!(!queue.interrupted);
    }

    #[test]
    #[ignore = "precisa acessar o relay para criar o convite de uma sessão sintética"]
    fn sends_touch_and_text_through_an_authenticated_session() {
        let host = Internet::bind(false).unwrap();
        let code = [42; CODE_LEN];
        let invite = host.invite_with_direct(&code).unwrap().parse().unwrap();
        let (observed, actions) = mpsc::channel();
        let (uploads, copied_from_tablet) = mpsc::channel();
        let server = thread::spawn(move || {
            let video = host.accept(&code).unwrap();
            for number in 1..=2 {
                let mut input = video.control_channel(false)().unwrap();
                let mut greeting = [0; 8];
                input
                    .read_packet(&mut greeting, Duration::from_secs(4))
                    .unwrap();
                assert_eq!(&greeting, CLIPBOARD_UPLOAD_GREETING);
                let grant = [number; 8];
                input.write_packet(&grant).unwrap();
                if number == 1 {
                    let text = "Seleção do PC\nà bientôt".as_bytes();
                    let mut copied = clipboard_header(text.len()).to_vec();
                    copied.extend_from_slice(text);
                    input.write_packet(&copied).unwrap();
                }
                loop {
                    let mut packet = [0; PACKET];
                    input
                        .read_packet(&mut packet, Duration::from_secs(9))
                        .unwrap();
                    if let Some((size, paste)) = clipboard_upload_details(packet, grant) {
                        let mut body = vec![0; size];
                        input
                            .read_packet(&mut body, Duration::from_secs(2))
                            .unwrap();
                        uploads
                            .send((String::from_utf8(body).unwrap(), paste))
                            .unwrap();
                        continue;
                    }
                    let (_, event) = Event::decode(packet, grant).unwrap();
                    if matches!(event, Event::Pulse) {
                        input.write_packet(&reply(0, 0, true)).unwrap();
                        continue;
                    }
                    observed.send(event).unwrap();
                    if event == Event::Release || (number == 1 && event == Event::Text('á')) {
                        break;
                    }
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
        let copied = loop {
            if let Some(text) = control.take_clipboard() {
                break text;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(copied, "Seleção do PC\nà bientôt");
        assert_eq!(control.take_clipboard(), None);
        assert!(control.can_send_clipboard());
        let selection = "Texto do tablet com ação 📋".to_owned();
        assert!(control.send_clipboard(selection.clone(), false));
        assert!(control.send_clipboard(selection.clone(), true));
        assert_eq!(
            copied_from_tablet
                .recv_timeout(Duration::from_secs(2))
                .unwrap(),
            (selection.clone(), false)
        );
        assert_eq!(
            copied_from_tablet
                .recv_timeout(Duration::from_secs(2))
                .unwrap(),
            (selection, true)
        );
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
        let retry_deadline = Instant::now() + Duration::from_secs(10);
        while control.status() == 1 && Instant::now() < retry_deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(control.status(), -1);
        while control.status() != 1 && Instant::now() < retry_deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(control.status(), 1);
        let click = point(19, 1, true);
        control.send(click);
        assert_eq!(actions.recv_timeout(Duration::from_secs(2)).unwrap(), click);
        drop(control);
        assert_eq!(
            actions.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Release
        );
        server.join().unwrap();
    }
}
