use std::collections::HashSet;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use onedesk::internet::ControlStream;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CMONITORS, SM_CXSCREEN, SM_CYSCREEN,
};

use super::control_wire::{Event, GREETING, PACKET, RESPONSE, reply};

#[derive(Default)]
pub(super) struct Permission {
    pub(super) online: bool,
    request: u64,
    approved: bool,
    held: Held,
}

impl Permission {
    pub(super) fn answer(&mut self, request: u64, allow: bool) {
        if self.request == request {
            self.approved = allow;
            if !allow {
                self.revoke();
            }
        }
    }

    pub(super) fn revoke(&mut self) {
        self.held.release();
        self.request = 0;
        self.approved = false;
    }
}

pub(super) fn serve(mut stream: ControlStream, permission: &Arc<Mutex<Permission>>) {
    let _ = run(&mut stream, permission);
    permission.lock().unwrap().revoke();
    println!("Controle remoto encerrado.");
}

fn run(stream: &mut ControlStream, permission: &Mutex<Permission>) -> io::Result<()> {
    let mut greeting = [0; GREETING.len()];
    stream.read_packet(&mut greeting, Duration::from_secs(3))?;
    if &greeting != GREETING || !single_monitor() {
        return Err(io::Error::other(
            "Controle exige um monitor único e compatível.",
        ));
    }
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let request = NEXT.fetch_add(1, Ordering::Relaxed);
    {
        let mut state = permission.lock().unwrap();
        if !state.online {
            return Ok(());
        }
        state.request = request;
    }
    println!("Solicitação de controle {request}");
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        {
            let state = permission.lock().unwrap();
            if state.request != request || Instant::now() >= deadline {
                return Err(io::Error::other("Controle não autorizado."));
            }
            if state.approved {
                break;
            }
        }
        thread::sleep(Duration::from_millis(25));
    }
    let mut grant = [0; 8];
    getrandom::fill(&mut grant).map_err(|error| io::Error::other(error.to_string()))?;
    stream.write_packet(&grant)?;
    println!("Controle remoto ativo.");
    loop {
        let mut packet = [0; PACKET];
        stream.read_packet(&mut packet, Duration::from_secs(3))?;
        let received = Instant::now();
        let (id, event) = Event::decode(packet, grant)
            .ok_or_else(|| io::Error::other("Evento de controle inválido."))?;
        let applied = {
            let mut state = permission.lock().unwrap();
            if state.request != request || !state.approved || !single_monitor() {
                return Ok(());
            }
            state.held.apply(event)
        };
        if id != 0 || matches!(event, Event::Pulse) {
            let elapsed = u32::try_from(received.elapsed().as_micros()).unwrap_or(u32::MAX);
            let response: [u8; RESPONSE] = reply(id, elapsed, applied);
            stream.write_packet(&response)?;
        }
    }
}

fn single_monitor() -> bool {
    unsafe { GetSystemMetrics(SM_CMONITORS) == 1 }
}

#[derive(Default)]
struct Held {
    keys: HashSet<(u8, bool)>,
    buttons: HashSet<u8>,
}

impl Held {
    fn apply(&mut self, event: Event) -> bool {
        match event {
            Event::Key {
                scan,
                extended,
                down,
            } => {
                if !down && !self.keys.contains(&(scan, extended)) {
                    return true;
                }
                let sent = send(&[key(scan, extended, down)]);
                if sent && down {
                    self.keys.insert((scan, extended));
                } else if sent {
                    self.keys.remove(&(scan, extended));
                }
                sent
            }
            Event::Point {
                x,
                y,
                button,
                down,
                wheel,
            } => {
                let (width, height) =
                    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
                if width <= 0 || height <= 0 {
                    return false;
                }
                // Coordinates refer to the image, with half a logical pixel of margin at each edge.
                let position = mouse(
                    MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_MOVE,
                    i32::from(x),
                    i32::from(y),
                    0,
                );
                if button != 0 {
                    if !down && !self.buttons.contains(&button) {
                        return true;
                    }
                    let sent = send(&[position, mouse(button_flag(button, down), 0, 0, 0)]);
                    if sent && down {
                        self.buttons.insert(button);
                    } else if sent {
                        self.buttons.remove(&button);
                    }
                    sent
                } else if wheel != 0 {
                    send(&[
                        position,
                        mouse(MOUSEEVENTF_WHEEL, 0, 0, i32::from(wheel) as u32),
                    ])
                } else {
                    send(&[position])
                }
            }
            Event::Release => {
                self.release();
                true
            }
            Event::Pulse => true,
        }
    }

    fn release(&mut self) {
        for (scan, extended) in self.keys.drain() {
            send(&[key(scan, extended, false)]);
        }
        for button in self.buttons.drain() {
            send(&[mouse(button_flag(button, false), 0, 0, 0)]);
        }
    }
}

fn key(scan: u8, extended: bool, down: bool) -> INPUT {
    let flags = KEYEVENTF_SCANCODE
        | if extended { KEYEVENTF_EXTENDEDKEY } else { 0 }
        | if down { 0 } else { KEYEVENTF_KEYUP };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wScan: u16::from(scan),
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn mouse(flags: u32, x: i32, y: i32, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: data,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn button_flag(button: u8, down: bool) -> u32 {
    match (button, down) {
        (1, true) => MOUSEEVENTF_LEFTDOWN,
        (1, false) => MOUSEEVENTF_LEFTUP,
        (2, true) => MOUSEEVENTF_RIGHTDOWN,
        (2, false) => MOUSEEVENTF_RIGHTUP,
        (_, true) => MOUSEEVENTF_MIDDLEDOWN,
        (_, false) => MOUSEEVENTF_MIDDLEUP,
    }
}

fn send(inputs: &[INPUT]) -> bool {
    // INPUT values are initialized and live until SendInput returns.
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        ) == inputs.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_is_scoped_to_one_request_and_revocation_clears_it() {
        let mut permission = Permission {
            request: 81,
            ..Permission::default()
        };
        permission.answer(80, true);
        assert!(!permission.approved);
        permission.answer(81, true);
        assert!(permission.approved);
        permission.revoke();
        permission.answer(81, true);
        assert!(!permission.approved);
    }
}
