use std::collections::HashSet;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use onedesk::internet::ControlStream;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

use super::control_clipboard::Clipboard;
use super::control_wire::LANES_GREETING;
use super::control_wire::{
    CLIPBOARD_GREETING, CLIPBOARD_PROBE_GREETING, CLIPBOARD_UPLOAD_GREETING, Event, GREETING,
    LEGACY_GREETING, PACKET, PREVIOUS_GREETING, TEXT_GREETING, clipboard_header,
    clipboard_upload_details, reply,
};
use super::lanes::{ClipboardLane, Motion};
use super::probe::HostProbe;

#[derive(Default)]
pub(super) struct Permission {
    online: bool,
    held: Held,
    motion: Motion,
}

impl Permission {
    pub(super) fn set_online(&mut self, online: bool) {
        self.online = online;
        if !online {
            self.held.release();
        }
    }

    fn allows_control(&self) -> bool {
        self.online
    }
}

pub(super) fn serve(
    mut stream: ControlStream,
    permission: &Arc<Mutex<Permission>>,
    probes: &HostProbe,
) {
    let _ = run(&mut stream, permission, probes);
    probes.clear();
    probes.reset_input();
    permission.lock().unwrap().held.release();
}

fn run(
    stream: &mut ControlStream,
    permission: &Arc<Mutex<Permission>>,
    probes: &HostProbe,
) -> io::Result<()> {
    let mut greeting = [0; GREETING.len()];
    stream.read_packet(&mut greeting, Duration::from_secs(3))?;
    if ![
        LANES_GREETING,
        CLIPBOARD_PROBE_GREETING,
        CLIPBOARD_GREETING,
        CLIPBOARD_UPLOAD_GREETING,
        TEXT_GREETING,
        GREETING,
        PREVIOUS_GREETING,
        LEGACY_GREETING,
    ]
    .contains(&&greeting)
    {
        return Err(io::Error::other("Protocolo de controle incompatível."));
    }
    if !permission.lock().unwrap().allows_control() {
        return Err(io::Error::other("Sessão de visualização encerrada."));
    }
    let mut grant = [0; 8];
    getrandom::fill(&mut grant).map_err(|error| io::Error::other(error.to_string()))?;
    let separate = &greeting == LANES_GREETING;
    let clipboard_probes = separate || &greeting == CLIPBOARD_PROBE_GREETING;
    let upload = clipboard_probes || &greeting == CLIPBOARD_UPLOAD_GREETING;
    let clipboard = (upload || &greeting == CLIPBOARD_GREETING).then(Clipboard::start);
    stream.write_packet(&grant)?;
    let mut lane = None;
    let mut lease = None;
    if separate {
        lane = Some(ClipboardLane::open(stream, false, grant)?);
        let active = permission.clone();
        active.lock().unwrap().motion = Motion::default();
        let signal = probes.clone();
        lease = Some(stream.listen_motion(move |packet| {
            if let Ok(mut state) = active.try_lock()
                && state.allows_control()
                && let Some(event) = state.motion.accept(grant, packet)
                && state.held.apply(event)
                && !state.held.buttons.is_empty()
            {
                if let Event::Point { x, y, .. } = event {
                    signal.point(x, y);
                }
                signal.clicked(Instant::now());
            }
        }));
    }
    println!("Controle remoto ativo.");
    let result = input_loop(
        stream,
        permission,
        grant,
        (clipboard_probes || &greeting == GREETING).then_some(probes),
        &greeting == TEXT_GREETING || clipboard.is_some(),
        clipboard,
        (upload, lane),
    );
    drop(lease);
    println!("Controle remoto encerrado.");
    result
}

fn input_loop(
    stream: &mut ControlStream,
    permission: &Mutex<Permission>,
    grant: [u8; 8],
    probes: Option<&HostProbe>,
    text: bool,
    mut clipboard: Option<Clipboard>,
    transfer: (bool, Option<ClipboardLane>),
) -> io::Result<()> {
    let (upload, lane) = transfer;
    let mut pending = std::collections::VecDeque::new();
    let mut target = None;
    loop {
        let mut packet = [0; PACKET];
        stream.read_packet(&mut packet, Duration::from_secs(3))?;
        if upload
            && let Some(clipboard) = &mut clipboard
            && let Some((size, paste)) = clipboard_upload_details(packet, grant)
        {
            if lane.is_some() {
                if paste || pending.len() >= 8 {
                    return Err(io::Error::other("Transferência fora de ordem"));
                }
                pending.push_back(size);
                continue;
            }
            let mut bytes = vec![0; size];
            stream.read_packet(&mut bytes, Duration::from_secs(3))?;
            let state = permission.lock().unwrap();
            if !state.allows_control() {
                return Ok(());
            }
            if let Ok(text) = String::from_utf8(bytes)
                && clipboard.set_text(&text)
            {
                if paste {
                    state.held.paste();
                }
                drop(state);
                if probes.is_some() {
                    // The host confirms the last text it applied, in stream order.
                    send_clipboard(stream, &text)?;
                }
            }
            continue;
        }
        let received = Instant::now();
        let flag = if probes.is_some() {
            std::mem::take(&mut packet[PACKET - 1])
        } else {
            0
        };
        let (id, event) = Event::decode(packet, grant)
            .ok_or_else(|| io::Error::other("Evento de controle inválido."))?;
        if !text && matches!(event, Event::Text(_)) {
            return Err(io::Error::other("Sessão sem suporte a texto."));
        }
        if let (Some(channel), Some(clipboard)) = (&lane, &mut clipboard) {
            let barrier = matches!(
                event,
                Event::Key {
                    scan: 0x2f | 0x52,
                    down: true,
                    ..
                } | Event::Point {
                    button: 1..=3,
                    down: true,
                    ..
                }
            );
            while let Some(size) = pending.front().copied() {
                let Some(text) = channel.take(barrier)? else {
                    break;
                };
                if text.len() != size {
                    return Err(io::Error::other("Transferência inconsistente"));
                }
                let state = permission.lock().unwrap();
                if !state.allows_control() {
                    return Ok(());
                }
                if !clipboard.set_text(&text) {
                    return Err(io::Error::other("Área de transferência indisponível"));
                }
                drop(state);
                pending.pop_front();
                channel.send(text)?;
            }
        }
        // Probe-aware older hosts strip this spare byte and simply echo a normal heartbeat.
        if matches!(event, Event::Pulse)
            && let Some(probes) = probes
            && flag >= super::probe::STOP
        {
            if !permission.lock().unwrap().allows_control() {
                return Ok(());
            }
            if flag == super::probe::STOP {
                target = None;
                probes.clear();
                continue;
            }
            probes.clicked(received);
            probes.automatic(flag, received);
            let painter = target.get_or_insert_with(|| super::probe::painter(Some(probes.clone())));
            let applied = painter.try_send(super::probe::auto_color(flag)).is_ok();
            stream.write_packet(&reply(
                super::probe::auto_id(flag),
                received.elapsed().as_micros() as u32,
                applied,
            ))?;
            continue;
        }
        let applied = {
            let mut state = permission.lock().unwrap();
            if !state.allows_control() {
                return Ok(());
            }
            if let Some(probes) = probes
                && id != 0
                && flag != 0
                && let Event::Point {
                    x,
                    y,
                    button: 1,
                    down: true,
                    ..
                } = event
            {
                probes.arm(id, x, y, flag, received);
            }
            state.motion.advance(event);
            let sent = state.held.apply(event);
            if sent && let Some(p) = probes {
                if let Event::Point { x, y, .. } = event {
                    p.point(x, y);
                }
                match event {
                    Event::Key { down: true, .. }
                    | Event::Text(_)
                    | Event::Point { wheel: 1.., .. }
                    | Event::Point { wheel: ..=-1, .. } => p.clicked(received),
                    Event::Point { button: 1..=3, .. } | Event::Release => {
                        p.buttons(!state.held.buttons.is_empty(), received)
                    }
                    Event::Point { .. } if !state.held.buttons.is_empty() => p.clicked(received),
                    _ => {}
                }
            }
            sent
        };
        if id != 0 || matches!(event, Event::Pulse) {
            let elapsed = u32::try_from(received.elapsed().as_micros()).unwrap_or(u32::MAX);
            stream.write_packet(&reply(id, elapsed, applied))?;
        }
        if matches!(event, Event::Pulse)
            && let Some(clipboard) = &mut clipboard
            && let Some(text) = clipboard.take_text()
        {
            let online = permission.lock().unwrap().allows_control();
            if online {
                if let Some(channel) = &lane {
                    channel.send(text)?;
                } else {
                    send_clipboard(stream, &text)?;
                }
            }
        }
    }
}

fn send_clipboard(stream: &mut ControlStream, text: &str) -> io::Result<()> {
    let mut packet = clipboard_header(text.len()).to_vec();
    packet.extend_from_slice(text.as_bytes());
    stream.write_packet(&packet)
}

#[derive(Default)]
struct Held {
    keys: HashSet<(u8, bool)>,
    buttons: HashSet<u8>,
}

impl Held {
    fn paste(&self) {
        let letter = [key(47, false, true), key(47, false, false)];
        if self.keys.iter().any(|(scan, _)| *scan == 29) {
            send(&letter);
        } else {
            send(&[
                key(29, false, true),
                letter[0],
                letter[1],
                key(29, false, false),
            ]);
        }
    }

    fn apply(&mut self, event: Event) -> bool {
        match event {
            Event::Text(character) => {
                let mut utf16 = [0; 2];
                let mut input = [INPUT::default(); 4];
                let units = character.encode_utf16(&mut utf16);
                for (pair, &unit) in input.as_chunks_mut::<2>().0.iter_mut().zip(units.iter()) {
                    pair[0] = keyboard(unit, KEYEVENTF_UNICODE);
                    pair[1] = keyboard(unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
                }
                send(&input[..units.len() * 2])
            }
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
                // Without VIRTUALDESK, Windows maps absolute input to the primary
                // monitor, matching the screen selected by the capture backend.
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
    keyboard(u16::from(scan), flags)
}

fn keyboard(scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wScan: scan,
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
    use onedesk::control_wire::RESPONSE;

    #[test]
    fn control_requires_an_active_authenticated_session() {
        let mut controlled = Permission::default();
        assert!(!controlled.allows_control());
        controlled.set_online(true);
        assert!(controlled.allows_control());
        controlled.set_online(false);
        assert!(!controlled.allows_control());
    }

    #[test]
    #[ignore = "requer dois monitores ativos no Windows e acesso ao relay para o convite de teste"]
    fn accepts_control_on_a_windows_pc_with_multiple_monitors() {
        use onedesk::internet::Internet;
        use onedesk::session::CODE_LEN;
        assert!(
            unsafe { GetSystemMetrics(windows_sys::Win32::UI::WindowsAndMessaging::SM_CMONITORS) }
                > 1
        );
        let host = Internet::bind(false).unwrap();
        let code = [24; CODE_LEN];
        let invitation = host.invite_with_direct(&code).unwrap().parse().unwrap();
        let server = std::thread::spawn(move || {
            let video = host.accept(&code).unwrap();
            let control = video.control_channel(false)().unwrap();
            let mut permission = Permission::default();
            permission.set_online(true);
            serve(
                control,
                &Arc::new(Mutex::new(permission)),
                &HostProbe::default(),
            );
        });
        let viewer = Internet::bind_viewer().unwrap();
        let video = viewer.connect(&invitation).unwrap();
        let mut control = video.control_channel(true)().unwrap();
        control.write_packet(TEXT_GREETING).unwrap();
        let mut grant = [0; 8];
        control
            .read_packet(&mut grant, Duration::from_secs(4))
            .unwrap();
        control
            .write_packet(&Event::Pulse.encode(grant, 0))
            .unwrap();
        let mut response = [0; RESPONSE];
        control
            .read_packet(&mut response, Duration::from_secs(4))
            .unwrap();
        assert_eq!(response[8], 1);
        drop(control);
        server.join().unwrap();
    }
}
