use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use onedesk::control_wire::{Event, GREETING, RESPONSE, TEXT_GREETING};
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
    wake: Condvar,
}

#[derive(Default)]
struct InputQueue {
    events: VecDeque<Event>,
    interrupted: bool,
}

impl InputQueue {
    fn push(&mut self, event: Event) {
        if self.interrupted {
            return;
        }
        if event.is_motion() && self.events.back().is_some_and(|last| last.is_motion()) {
            *self.events.back_mut().unwrap() = event;
            return;
        }
        if self.events.len() == QUEUE_LIMIT {
            if event.is_motion() {
                return;
            }
            if let Some(index) = self.events.iter().position(|queued| queued.is_motion()) {
                self.events.remove(index);
            } else {
                // Reset both ends rather than leave a button or key held.
                self.events.clear();
                self.interrupted = true;
                return;
            }
        }
        self.events.push_back(event);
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

    pub fn send(&self, event: Event) {
        let mut queue = self.0.queue.lock().unwrap();
        let status = self.status();
        if status <= 0 || (matches!(event, Event::Text(_)) && status != 1) {
            return;
        }
        queue.push(event);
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

fn reconnect(shared: &Shared, open: &impl Fn() -> io::Result<ControlStream>) {
    let handshake = |greeting: &[u8; 8]| -> io::Result<_> {
        let mut stream = open()?;
        stream.write_packet(greeting)?;
        let mut grant = [0; 8];
        stream.read_packet(&mut grant, Duration::from_secs(3))?;
        Ok((stream, grant))
    };
    let mut failures = 0u32;
    while !shared.stopped.load(Ordering::Acquire) {
        let (channel, mode) = match handshake(TEXT_GREETING) {
            Ok(channel) => (Ok(channel), 1),
            Err(_) if !shared.stopped.load(Ordering::Acquire) => (handshake(GREETING), 2),
            Err(error) => (Err(error), 0),
        };
        if let Ok((stream, grant)) = channel {
            if shared.stopped.load(Ordering::Acquire) {
                break;
            }
            failures = 0;
            shared.status.store(mode, Ordering::Release);
            send_events(shared, stream, grant);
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

fn send_events(shared: &Shared, stream: ControlStream, grant: [u8; 8]) {
    let (mut writer, mut reader) = stream.split();
    let connected = Arc::new(AtomicBool::new(true));
    let receiving = connected.clone();
    thread::spawn(move || {
        while receiving.load(Ordering::Acquire) {
            if reader
                .read_packet(&mut [0; RESPONSE], Duration::from_secs(4))
                .is_err()
            {
                receiving.store(false, Ordering::Release);
                break;
            }
        }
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
        if let Some(event) = event
            && writer.write_packet(&event.encode(grant, 0)).is_err()
        {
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
    let _ = writer.write_packet(&Event::Release.encode(grant, 0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use onedesk::control_wire::{PACKET, reply};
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
            queue.push(point(x, 0, false));
        }
        queue.push(point(1000, 1, true));
        for x in 1001..2000 {
            queue.push(point(x, 0, false));
        }
        queue.push(point(2000, 1, false));
        assert_eq!(
            queue.events.into_iter().collect::<Vec<_>>(),
            [
                point(999, 0, false),
                point(1000, 1, true),
                point(1999, 0, false),
                point(2000, 1, false)
            ]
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
        let server = thread::spawn(move || {
            let video = host.accept(&code).unwrap();
            for number in 1..=2 {
                let mut input = video.control_channel(false)().unwrap();
                let mut greeting = [0; 8];
                input
                    .read_packet(&mut greeting, Duration::from_secs(4))
                    .unwrap();
                assert_eq!(&greeting, TEXT_GREETING);
                let grant = [number; 8];
                input.write_packet(&grant).unwrap();
                loop {
                    let mut packet = [0; PACKET];
                    input
                        .read_packet(&mut packet, Duration::from_secs(9))
                        .unwrap();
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
