use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use minifb::{Key, ScaleMode, WindowOptions};
use onedesk::internet::{FrameLatency, Internet, InternetStream, Latency, VideoPreference};
use onedesk::protocol::{self, NativeDecoder};
use onedesk::session::{self, CODE_LEN, Identity, Result};

use crate::capture::{Captured, CapturedFrame, LatestCapture};

mod control_host;
mod control_view;
use onedesk::control_wire;
mod control_clipboard;
mod diagnostics;
mod lanes;
mod probe;
mod video_feedback;
mod viewer_window;
use video_feedback::{Acknowledged, Feedback, SentFrame};

pub(crate) const TEST_LATENCY: u32 = RESIZE_REMOTE_IMAGE + 1;
pub(crate) const RESIZE_REMOTE_IMAGE: u32 =
    windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 0x45;

const USAGE: &str = "Uso: onedesk host-online\n     onedesk view-online\n     onedesk host <IP-local:porta> <certificado.der>\n     onedesk view <IP-do-host:porta> <certificado.der>";
const DEFAULT_PORT: u16 = 47777;
const ADDRESS_ERROR: &str =
    "Use um IPv4 privado da LAN (ou 127.0.0.1 para teste) e uma porta válida.";

pub fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.is_empty() {
        return menu();
    }
    if let [mode] = args.as_slice() {
        return match mode.to_str() {
            Some("--help") => {
                println!("{USAGE}");
                Ok(())
            }
            Some("host-online") => host_online(),
            Some("view-online") => view_online(false, None),
            Some("--menu") => menu(),
            Some("--dashboard-host") => dashboard_host(),
            Some("--control-test-target")
                if std::env::var_os("ONEDESK_INTERNAL_DIAGNOSTICS").is_some() =>
            {
                control_view::test_target()
            }
            _ => Err(USAGE.into()),
        };
    }
    if let [mode, parent] = args.as_slice()
        && mode == "--dashboard-view"
    {
        return view_online(true, Some(parent.to_str().ok_or(USAGE)?.parse()?));
    }
    let [mode, endpoint, certificate] = args.as_slice() else {
        return Err(USAGE.into());
    };
    let addr = checked_address(endpoint.to_str().ok_or(USAGE)?.parse()?)?;
    let certificate = Path::new(certificate);
    match mode.to_str() {
        Some("host") => host(addr, certificate),
        Some("view") => view(addr, certificate),
        _ => Err(USAGE.into()),
    }
}

fn menu() -> Result<()> {
    println!(
        "OneDesk {} | Compartilhamento de tela",
        env!("CARGO_PKG_VERSION")
    );
    loop {
        println!(
            "\n1. Compartilhar minha tela (rede local)\n2. Visualizar outro PC (rede local)\n3. Compartilhar pela internet\n4. Visualizar pela internet\n0. Sair"
        );
        let Some(choice) = prompt("Escolha uma opção: ")? else {
            return Ok(());
        };
        let result = match choice.as_str() {
            "0" => return Ok(()),
            "1" => menu_session(true),
            "2" => menu_session(false),
            "3" => host_online(),
            "4" => view_online(false, None),
            _ => {
                eprintln!("Digite 1, 2, 3, 4 ou 0.");
                continue;
            }
        };
        if let Err(error) = result {
            eprintln!("OneDesk: {error}");
        }
    }
}

fn menu_session(sharing: bool) -> Result<()> {
    let message = if sharing {
        "IPv4 deste PC (consulte 'ipconfig'; Enter cancela): "
    } else {
        "IPv4 do PC que compartilha (Enter cancela): "
    };
    let Some(endpoint) = prompt(message)?.filter(|value| !value.is_empty()) else {
        return Ok(());
    };
    let addr = match endpoint.parse::<Ipv4Addr>() {
        Ok(ip) => SocketAddr::from((ip, DEFAULT_PORT)),
        Err(_) => endpoint.parse().map_err(|_| ADDRESS_ERROR)?,
    };
    let addr = checked_address(addr)?;
    let mut default = std::env::current_exe()?.with_file_name("onedesk.der");
    if sharing && default.try_exists()? {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        default.set_file_name(format!("onedesk-{timestamp}.der"));
    }
    let Some(path) = prompt(&format!(
        "Caminho do certificado [Enter: {}]: ",
        default.display()
    ))?
    else {
        return Ok(());
    };
    let certificate = if path.is_empty() {
        default
    } else {
        PathBuf::from(path.trim_matches('"'))
    };
    if sharing {
        host(addr, &certificate)
    } else {
        view(addr, &certificate)
    }
}

fn prompt(message: &str) -> io::Result<Option<String>> {
    print!("{message}");
    io::stdout().flush()?;
    let mut answer = String::new();
    if io::stdin().read_line(&mut answer)? == 0 {
        return Ok(None);
    }
    Ok(Some(answer.trim().to_owned()))
}

fn checked_address(addr: SocketAddr) -> Result<SocketAddr> {
    if addr.port() == 0 || !local_address(addr.ip()) {
        return Err(ADDRESS_ERROR.into());
    }
    Ok(addr)
}

fn local_address(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4.is_private() || v4.is_loopback())
}

fn host_online() -> Result<()> {
    println!("Preparando conexão pela internet...");
    let connection = Internet::bind(false)?;
    let mut code = [0; CODE_LEN];
    getrandom::fill(&mut code).map_err(|err| io::Error::other(err.to_string()))?;
    share_online(connection, &code)
}

fn dashboard_host() -> Result<()> {
    let profile = crate::devices::Vault::open()?.profile()?;
    let active = Arc::new(Mutex::new(None::<Box<dyn FnOnce() + Send>>));
    let stopping = Arc::clone(&active);
    let permission = Arc::new(Mutex::new(control_host::Permission::default()));
    let commands = Arc::clone(&permission);
    watch_dashboard(move |command| match command {
        None | Some("disconnect") => {
            commands.lock().unwrap().set_online(false);
            if let Some(close) = stopping.lock().unwrap().take() {
                close();
            }
        }
        Some(_) => {}
    });
    let connection = Internet::bind_saved_host(&profile.key)?;
    println!("{}", connection.invite_with_direct(&profile.code)?);
    connection.serve(&profile.code, |stream| {
        *active.lock().unwrap() = Some(Box::new(stream.closer()));
        println!("Visualizador autorizado.");
        let close = stream.closer();
        let control = stream.control_channel(false);
        let probes = probe::HostProbe::default();
        let input_probes = probes.clone();
        permission.lock().unwrap().set_online(true);
        let grant = Arc::clone(&permission);
        let worker = thread::spawn(move || {
            while let Ok(stream) = control() {
                control_host::serve(stream, &grant, &input_probes);
            }
        });
        let result = share_internet_session(stream, Some(probes));
        active.lock().unwrap().take();
        permission.lock().unwrap().set_online(false);
        close();
        let _ = worker.join();
        match result {
            ShareEnd::Capture(error) => Err(error.into()),
            ShareEnd::Connection(_) => {
                println!("Aguardando nova conexão.");
                Ok(())
            }
        }
    })
}

fn share_online(connection: Internet, code: &[u8; CODE_LEN]) -> Result<()> {
    let invitation = connection.invite(code)?;
    println!(
        "Envie a linha abaixo apenas para a pessoa que vai visualizar sua tela:\n{invitation}"
    );
    println!("Aguardando o visualizador. Ctrl+C encerra o compartilhamento.");
    let stream = connection.accept(code)?;
    println!("Visualizador autorizado.");
    complete_share(share_internet_session(stream, None))
}

fn view_online(saved_route: bool, parent: Option<usize>) -> Result<()> {
    let Some(text) = prompt("Cole a linha completa do convite (Enter cancela): ")?
        .filter(|text| !text.is_empty())
    else {
        return Ok(());
    };
    let invitation = text.parse()?;
    println!("Conectando ao transmissor...");
    let connection = if saved_route {
        watch_dashboard(|_| {});
        Internet::bind_viewer()?
    } else {
        Internet::bind(false)?
    };
    let stream = if saved_route {
        connection.reconnect(&invitation)?
    } else {
        connection.connect(&invitation)?
    };
    let close = stream.closer();
    let network = ViewerNetwork {
        latency: stream.watch_latency(),
        trace: Box::new(stream.request_trace()),
        profile: Arc::new(stream.profile_sender()),
        route: Box::new(stream.route_reader()),
        control: saved_route.then(|| Arc::new(stream.control_channel(true)) as control_view::Open),
    };
    (network.profile)(NATIVE_PROFILE);
    let result = display(stream, close, Some(network), parent);
    connection.close();
    result
}

fn watch_dashboard(mut on_command: impl FnMut(Option<&str>) + Send + 'static) {
    // The pipe closes even if Windows terminates the dashboard unexpectedly.
    thread::spawn(move || {
        for line in io::stdin()
            .lock()
            .lines()
            .map_while(std::result::Result::ok)
        {
            on_command(Some(&line));
        }
        on_command(None);
        std::process::exit(0);
    });
}

fn host(addr: SocketAddr, certificate: &Path) -> Result<()> {
    let listener = TcpListener::bind(addr)?;
    let identity = Identity::generate()?;
    let mut code = [0; CODE_LEN];
    getrandom::fill(&mut code).map_err(|err| io::Error::other(err.to_string()))?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(certificate)?
        .write_all(identity.certificate())?;
    let code_text: String = code.iter().map(|byte| format!("{byte:02x}")).collect();
    println!("OneDesk aguardando um visualizador em {addr}");
    println!(
        "Copie o certificado {} para o outro PC por um meio confiável.",
        certificate.display()
    );
    println!("Código desta sessão: {code_text}\nCtrl+C encerra o compartilhamento.");

    let stream = loop {
        let (socket, peer) = listener.accept()?;
        match identity.authorize(socket, &code) {
            Ok(stream) => {
                println!("Visualizador autorizado: {peer}");
                break stream;
            }
            Err(error) => eprintln!("Conexão recusada de {peer}: {error}"),
        }
    };
    drop(listener);
    complete_share(share_session(
        stream,
        false,
        |_, _| {},
        VideoPreference::default(),
        video_feedback::synchronous,
        None,
        |_, _, _, _| (false, false),
    ))
}

enum ShareEnd {
    Capture(io::Error),
    Connection(io::Error),
}

fn share_internet_session(stream: InternetStream, probes: Option<probe::HostProbe>) -> ShareEnd {
    let latency = stream.latency_sender();
    let profile = stream.watch_profile();
    let send_probe = stream.capture_probe_sender();
    let path = stream.path_sample();
    let traces = stream.trace_sender();
    let observing = profile.clone();
    let mut current = None;
    let (writer, reader) = stream.split_video();
    let mut pipeline = video_feedback::Pipeline::new(reader);
    share_session(
        writer,
        true,
        latency,
        profile,
        |_, event| {
            if matches!(event, Feedback::BeforeCapture) {
                current = path();
                pipeline.path(current);
            }
            if let Feedback::Frame(f) = &event
                && observing.tracing()
            {
                let s = current.unwrap_or_default();
                let us = |d: Duration| d.as_micros() as u64;
                traces([
                    f.sequence as u64,
                    f.backend as u64,
                    us(f.capture_time),
                    us(f.queue),
                    us(f.preparation),
                    us(f.write_time),
                    f.bytes as u64,
                    pipeline.inflight as u64,
                    pipeline.byte_limit as u64,
                    us(s.rtt),
                    s.cwnd,
                    s.bandwidth,
                    s.sent,
                    s.lost,
                    s.congestion,
                    s.family,
                    probes.as_ref().map_or(0, |p| p.paint_us(f.sequence)),
                ]);
            }
            pipeline.feedback(event)
        },
        probes.clone(),
        |frame, sequence, backend, captured| {
            if let Some(probe) = probes
                .as_ref()
                .and_then(|probes| probes.captured(frame, sequence, backend, captured))
            {
                send_probe(probe);
            }
            probes.as_ref().map_or((false, false), |p| {
                (p.preserve_detail(captured), p.dragging())
            })
        },
    )
}

fn complete_share(result: ShareEnd) -> Result<()> {
    match result {
        ShareEnd::Connection(error)
            if matches!(
                error.kind(),
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::BrokenPipe
            ) =>
        {
            println!("Visualizador desconectado. Compartilhamento encerrado.");
            Ok(())
        }
        ShareEnd::Capture(error) | ShareEnd::Connection(error) => Err(error.into()),
    }
}

struct Meter<'a, W>(&'a mut W, usize);
impl<W: Write> Write for Meter<'_, W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.0.write(b)?;
        self.1 += n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
fn share_session<W: Write>(
    mut stream: W,
    internet: bool,
    mut latency: impl FnMut(u32, FrameLatency),
    profile: VideoPreference,
    mut feedback: impl FnMut(&mut W, Feedback) -> io::Result<Option<Acknowledged>>,
    signals: Option<probe::HostProbe>,
    mut observe_capture: impl FnMut(&CapturedFrame, u32, u32, Instant) -> (bool, bool),
) -> ShareEnd {
    let pointer = signals.clone();
    let capture = match LatestCapture::start(move |last, kind| {
        signals.as_ref().and_then(|p| {
            if let Some(at) = last {
                p.frame_received(at);
            }
            p.choose(kind)
        })
    }) {
        Ok(capture) => capture,
        Err(error) => {
            return ShareEnd::Capture(report_capture_failure(&mut stream, error, &mut feedback));
        }
    };
    let mut sequence = 1u32;
    let mut first = true;
    let mut last_send = Instant::now();
    let mut samples = Samples::new();
    let mut update_latency = |ack: Option<Acknowledged>, native: &mut protocol::AdaptiveEncoder| {
        if let Some(Acknowledged {
            frame,
            elapsed,
            path_rtt,
        }) = ack
        {
            native.path_feedback(elapsed, path_rtt);
            if let Some(report) = samples.push(elapsed, frame.preparation) {
                latency(frame.sequence, report);
            } else if first {
                latency(
                    frame.sequence,
                    FrameLatency {
                        median: elapsed,
                        mean: elapsed,
                        preparation: frame.preparation,
                        p95: elapsed,
                        frames: 1,
                    },
                );
            }
            first = false;
        }
    };
    let mut native = protocol::AdaptiveEncoder::default();
    let result = loop {
        match feedback(&mut stream, Feedback::BeforeCapture) {
            Ok(Some(ack)) => {
                update_latency(Some(ack), &mut native);
                continue;
            }
            Ok(None) => {}
            Err(error) => break ShareEnd::Connection(error),
        }
        let next = capture.next().map(|item| {
            item.or_else(|| {
                native.refresh().map(|(width, height, pixels)| Captured {
                    frame: CapturedFrame {
                        width,
                        height,
                        pixels,
                    },
                    at: Instant::now(),
                    backend: 0,
                    capture_time: Duration::ZERO,
                })
            })
        });
        match next {
            Ok(Some(Captured {
                frame,
                at: captured,
                backend,
                capture_time,
            })) => {
                let queue = captured.elapsed();
                let begin = Instant::now();
                let mut meter = Meter(&mut stream, 0);
                let selected = profile.get();
                let sent = if internet
                    && matches!(selected, protocol::VideoProfile::Native)
                    && protocol::NativeEncoder::supports(frame.width, frame.height)
                {
                    let (interacting, dragging) =
                        observe_capture(&frame, sequence, backend, captured);
                    native.set_lossless_only(interacting || !profile.adaptive());
                    native.set_copy_tiles(dragging && profile.copy_tiles());
                    native.set_fine(profile.fine());
                    native.set_pointer(if backend != 0 && interacting && profile.fine() {
                        pointer.as_ref().and_then(|p| p.pointer())
                    } else {
                        None
                    });
                    native.set_hardware(profile.hardware());
                    native.write(
                        &mut meter,
                        sequence,
                        frame.width,
                        frame.height,
                        frame.pixels,
                    )
                } else {
                    native.reset();
                    if internet {
                        protocol::write_internet_frame_timed(
                            &mut meter,
                            sequence,
                            frame.width,
                            frame.height,
                            &frame.pixels,
                            selected,
                        )
                        .map(Some)
                    } else {
                        protocol::write_frame(
                            &mut meter,
                            sequence,
                            frame.width,
                            frame.height,
                            &frame.pixels,
                        )
                        .map(|()| Some(Duration::ZERO))
                    }
                };
                let preparation = match sent {
                    Ok(Some(preparation)) => preparation,
                    Ok(None) => {
                        if last_send.elapsed() >= Duration::from_secs(1) {
                            if let Err(error) = protocol::write_heartbeat(&mut stream) {
                                break ShareEnd::Connection(error);
                            }
                            last_send = Instant::now();
                        }
                        continue;
                    }
                    Err(error) => break ShareEnd::Connection(error),
                };
                let frame = SentFrame {
                    sequence,
                    captured,
                    preparation,
                    bytes: meter.1,
                    capture_time,
                    queue,
                    backend,
                    write_time: begin.elapsed().saturating_sub(preparation),
                };
                match feedback(&mut stream, Feedback::Frame(frame)) {
                    Ok(ack) => update_latency(ack, &mut native),
                    Err(error) => break ShareEnd::Connection(error),
                }
                last_send = Instant::now();
                sequence = sequence.checked_add(1).unwrap_or(1);
            }
            Ok(None) => {
                if last_send.elapsed() >= Duration::from_secs(1) {
                    if let Err(error) = protocol::write_heartbeat(&mut stream) {
                        break ShareEnd::Connection(error);
                    }
                    last_send = Instant::now();
                }
            }
            Err(error) => {
                break ShareEnd::Capture(report_capture_failure(&mut stream, error, &mut feedback));
            }
        }
    };
    let _ = samples.report();
    result
}

fn view(addr: SocketAddr, certificate: &Path) -> Result<()> {
    let cert = fs::read(certificate)?;
    print!("Código da sessão: ");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let code = parse_code(input.trim())?;
    let socket = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
    let shutdown = socket.try_clone()?;
    let stream = session::connect(socket, cert, &code)?;
    display(
        stream,
        move || {
            let _ = shutdown.shutdown(Shutdown::Both);
        },
        None,
        None,
    )
}

const NATIVE_PROFILE: u8 = 4;

struct ViewerNetwork {
    trace: Box<dyn Fn()>,
    latency: Latency,
    profile: Arc<dyn Fn(u8) + Send + Sync>,
    route: Box<dyn Fn() -> Option<bool>>,
    control: Option<control_view::Open>,
}

// Predict only verified rectangular movement that follows the held mouse.
// Never count an interpolated paint as a new remote frame.
fn drag_delta(
    damage: Option<protocol::Damage>,
    anchor: Option<(i32, i32)>,
    point: Option<(i32, i32)>,
) -> Option<(i32, i32)> {
    let ([l, t, r, b], vx, vy) = damage?.moved?;
    let (x, y) = anchor?;
    let (nx, ny) = point?;
    if x < l as i32 - 64 || x > r as i32 + 64 || y < t as i32 - 64 || y > b as i32 + 64 {
        return None;
    }
    let (dx, dy) = ((nx - x).clamp(-36, 36), (ny - y).clamp(-36, 36));
    (dx * vx as i32 + dy * vy as i32 > 0).then_some((dx, dy))
}

#[test]
fn preview_requires_a_nearby_drag_in_the_confirmed_direction() {
    let d = Some(protocol::Damage {
        base: 1,
        bounds: [0, 0, 400, 400],
        moved: Some(([100, 100, 300, 300], 12, 0)),
    });
    let p = Some((150, 150));
    assert_eq!(drag_delta(d, p, Some((190, 150))), Some((36, 0)));
    assert_eq!(drag_delta(d, p, Some((130, 150))), None);
    assert_eq!(drag_delta(d, Some((0, 0)), p), None);
    assert_eq!(drag_delta(d, p, None), None);
}

fn display(
    mut stream: impl Read + Write + Send + 'static,
    close: impl FnOnce(),
    network: Option<ViewerNetwork>,
    parent: Option<usize>,
) -> Result<()> {
    println!("Aguardando o primeiro quadro do transmissor...");
    let mut native = NativeDecoder::default();
    let first =
        protocol::wait_for_first_viewer_frame(&mut stream, &mut native).inspect_err(|error| {
            protocol::acknowledge_capture_error(&mut stream, error);
        })?;
    // The Windows backend retains the last buffer pointer for later WM_PAINT events.
    let mut displayed = Rc::new(first);
    let mut window = viewer_window::ViewerWindow::new(
        parent,
        WindowOptions {
            resize: true,
            scale_mode: ScaleMode::AspectRatioStretch,
            ..WindowOptions::default()
        },
    )?;
    let mut control = network
        .as_ref()
        .and_then(|state| state.control.as_ref())
        .and_then(|open| {
            control_view::Viewer::new(window.handle(), Arc::clone(open), window.enlarge()).ok()
        });
    window.update(Some(&displayed))?;
    protocol::write_ack(&mut stream, displayed.frame.sequence)?;
    println!("Tela conectada.");

    let (frame_sender, frames) = sync_channel(1);
    if let Some(n) = &network {
        native.prepare_decoder(n.profile.clone());
    }
    // Rendezvous bounds decoded frames. Read the next delta while the UI draws.
    let downgrade = network.as_ref().map(|n| n.profile.clone());
    let receiver = thread::spawn(move || -> Result<()> {
        loop {
            let reading = Instant::now();
            let frame = match protocol::read_viewer_frame(&mut stream, &mut native) {
                Ok(Some(frame)) => frame,
                Ok(None) => {
                    if let Some(sequence) = native.take_rejected() {
                        if let Some(profile) = &downgrade {
                            profile(7);
                        }
                        protocol::write_ack(&mut stream, sequence)?;
                    }
                    continue;
                }
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                Err(error) => {
                    protocol::acknowledge_capture_error(&mut stream, &error);
                    return Err(error.into());
                }
            };
            if frame.native_full
                && let Some(notify) = &downgrade
            {
                native.prepare_decoder(notify.clone())
            }
            let sequence = frame.frame.sequence;
            if frame_sender
                .send((frame, reading.elapsed(), Instant::now()))
                .is_err()
            {
                return Ok(());
            }
            protocol::write_ack(&mut stream, sequence)?;
        }
    });

    let mut source_closed = false;
    let mut display = Ok(());
    let profile = if network.is_some() { NATIVE_PROFILE } else { 0 };
    let mut last_profile = Instant::now();
    let internal_diagnostics = std::env::var_os("ONEDESK_INTERNAL_DIAGNOSTICS").is_some();
    let mut report: Option<diagnostics::Report> = None;
    let mut test_status = String::new();
    let mut last_trace = None::<Instant>;
    let mut report_label = "";
    let mut previous_caption = None;
    let mut anchor = None;
    let mut confirmed = Instant::now();
    let mut last_paint = confirmed;
    let mut predicted = None;
    let animation = unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let mut enabled = 0i32;
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        ) != 0
            && enabled != 0
    };
    let mut route = 0;
    while window.is_open()
        && (control.as_ref().is_some_and(|control| control.active())
            || !window.pressed(Key::Escape))
    {
        route = match network.as_ref().map_or(Some(true), |state| (state.route)()) {
            Some(true) => 1,
            Some(false) => 2,
            None => 0,
        };
        if let Some(network) = &network
            && last_profile.elapsed() >= Duration::from_secs(3)
        {
            (network.profile)(profile);
            last_profile = Instant::now();
        }
        if let Some(n) = &network {
            let traces = n.latency.take_traces();
            if let Some(active) = report.as_mut() {
                if last_trace.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                    (n.trace)();
                    last_trace = Some(Instant::now());
                }
                if traces
                    .into_iter()
                    .try_for_each(|row| active.trace(row))
                    .is_err()
                {
                    report = None;
                    report_label = " · Falha ao gravar CSV";
                }
            } else {
                last_trace = None;
            }
        }
        let reading = network.as_ref().and_then(|state| state.latency.reading());
        if let Some(control) = &mut control {
            if let Some(network) = &network {
                for sample in network.latency.take_capture_probes() {
                    control.capture_probe(sample);
                }
            }
            if window.pressed(Key::F6) {
                control.toggle();
            }
            if control
                .poll(&displayed.frame, report.as_mut(), route)
                .is_err()
            {
                report = None;
                report_label = " · Falha ao gravar CSV";
            }
        }
        if internal_diagnostics && window.pressed(Key::F9) && diagnostics::open_directory().is_err()
        {
            report_label = " · Falha ao abrir a pasta";
        }
        let requested = window.test_requested();
        let automatic = report.as_ref().is_some_and(|r| r.benchmark.is_some());
        let enabled = control.as_ref().is_some_and(|c| c.active());
        let toggle = (requested && (enabled || automatic))
            || (internal_diagnostics && window.pressed(Key::F8));
        let complete = report
            .as_ref()
            .and_then(|r| r.benchmark.as_ref())
            .is_some_and(|t| t.done() || !enabled);
        if report
            .as_ref()
            .is_some_and(|active| active.expired() || toggle || complete)
        {
            let mut finished = report.take().unwrap();
            if let Some(control) = &mut control {
                let _ = control.write_ready(&mut finished, route, true);
            }
            if let Some(test) = &finished.benchmark {
                if let Some(c) = &control {
                    c.stop_benchmark();
                }
                test_status = if toggle {
                    "Teste cancelado".into()
                } else if !enabled {
                    "Controle interrompido".into()
                } else {
                    test.summary()
                };
            }
            report_label = finish_report(finished);
            if automatic {
                if report_label.contains("Falha") {
                    test_status.push_str(report_label);
                }
                println!("Teste visual: {test_status}");
            }
        } else if toggle {
            match diagnostics::Report::start() {
                Ok(mut active) => {
                    if requested {
                        active.benchmark = Some(diagnostics::Benchmark::default());
                        test_status.clear();
                    }
                    report = Some(active);
                    report_label = " · Gravando";
                }
                Err(_) => {
                    report_label = " · Falha ao criar CSV";
                    println!("Teste visual: Falha ao criar CSV");
                }
            }
        }
        if let Some(active) = &mut report
            && reading
                .map_or(Ok(()), |reading| active.window(reading, route, profile))
                .and_then(|()| active.flush_periodically())
                .is_err()
        {
            report = None;
            report_label = " · Falha ao gravar CSV";
        }
        if let Some(test) = report.as_ref().and_then(|r| r.benchmark.as_ref()) {
            let progress = test.progress();
            if progress != test_status {
                test_status = progress;
                println!("Teste visual: {test_status}");
            }
        } else if report.is_none()
            && report_label == " · Falha ao gravar CSV"
            && !test_status.is_empty()
        {
            if let Some(c) = &control {
                c.stop_benchmark();
            }
            test_status.clear();
            println!("Teste visual: Falha ao registrar teste");
        }
        let caption = control
            .as_ref()
            .map_or("Visualizador remoto", |control| control.label());
        let caption_state = (caption, report_label);
        if previous_caption != Some(caption_state) {
            previous_caption = Some(caption_state);
            window.title(&format!("OneDesk · {caption}{report_label}"));
        }
        let input_active = control.as_ref().is_some_and(|control| control.active());
        let event_interval = Duration::from_millis(if input_active { 2 } else { 8 });
        match frames.recv_timeout(event_interval) {
            Ok((mut frame, mut read_time, queued)) => {
                // Decode every delta, but avoid presenting a superseded frame after a UI stall.
                if report.is_none()
                    && queued.elapsed() > Duration::from_millis(8)
                    && let Ok((latest, elapsed, _)) = frames.try_recv()
                {
                    frame = latest;
                    read_time = elapsed;
                }
                let started = Instant::now();
                let frame = Rc::new(frame);
                display = window.update(Some(&frame));
                let submit_time = started.elapsed();
                if display.is_err() {
                    break;
                }
                displayed = frame;
                anchor = control.as_ref().and_then(|c| c.drag_position());
                predicted = None;
                confirmed = Instant::now();
                if let Some(control) = &mut control
                    && window.visible()
                {
                    control.inspect(&displayed.frame);
                }
                if let Some(active) = &mut report
                    && active
                        .frame(&displayed, route, profile, read_time, submit_time)
                        .is_err()
                {
                    report = None;
                    report_label = " · Falha ao gravar CSV";
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                display = window.update(None);
                let pointer = control.as_ref().and_then(|c| c.drag_position());
                if pointer.is_none() {
                    anchor = None;
                }
                let delta = if animation
                    && report.is_none()
                    && confirmed.elapsed() < Duration::from_millis(72)
                {
                    drag_delta(displayed.damage, anchor, pointer)
                } else {
                    None
                };
                if predicted != delta
                    && (delta.is_none() || last_paint.elapsed() >= Duration::from_millis(8))
                {
                    window.preview(delta);
                    last_paint = Instant::now();
                    predicted = delta;
                }
                if display.is_err() {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                source_closed = true;
                break;
            }
        }
    }
    if let Some(mut active) = report {
        if let Some(control) = &mut control {
            let _ = control.write_ready(&mut active, route, true);
        }
        let _ = finish_report(active);
    }
    drop(control);
    drop(window);
    drop(displayed);
    drop(frames);

    close();
    let network = receiver
        .join()
        .map_err(|_| io::Error::other("Falha na thread de recepção"))?;
    display?;
    if source_closed {
        network?;
        println!("O transmissor encerrou a sessão.");
    }
    Ok(())
}

fn finish_report(report: diagnostics::Report) -> &'static str {
    if report.finish().is_ok() {
        " · CSV salvo"
    } else {
        " · Falha ao finalizar CSV"
    }
}

fn parse_code(input: &str) -> Result<[u8; CODE_LEN]> {
    let invalid = "O código deve ter 32 caracteres hexadecimais";
    if input.len() != CODE_LEN * 2 || !input.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid.into());
    }
    let mut code = [0; CODE_LEN];
    for (index, byte) in code.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&input[index * 2..index * 2 + 2], 16)?;
    }
    Ok(code)
}

fn report_capture_failure<W: Write>(
    stream: &mut W,
    error: io::Error,
    feedback: &mut impl FnMut(&mut W, Feedback) -> io::Result<Option<Acknowledged>>,
) -> io::Error {
    let message = "O Windows não conseguiu capturar a tela. Verifique se o monitor está ativo e a área de trabalho está desbloqueada.";
    if protocol::write_capture_error(stream, message).is_ok() {
        let _ = feedback(stream, Feedback::CaptureError);
    }
    error
}

struct Samples {
    started: Instant,
    durations: Vec<Duration>,
    preparation: Duration,
}

impl Samples {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            durations: Vec::new(),
            preparation: Duration::ZERO,
        }
    }

    fn push(&mut self, sample: Duration, preparation: Duration) -> Option<FrameLatency> {
        self.durations.push(sample);
        self.preparation += preparation;
        if self.started.elapsed() >= Duration::from_secs(2) {
            self.report()
        } else {
            None
        }
    }

    fn report(&mut self) -> Option<FrameLatency> {
        let count = self.durations.len();
        if count == 0 {
            return None;
        }
        self.durations.sort_unstable();
        let p50 = self.durations[(count * 50).div_ceil(100) - 1];
        let p95 = self.durations[(count * 95).div_ceil(100) - 1];
        let mean = self.durations.iter().copied().sum::<Duration>() / count as u32;
        let preparation = self.preparation / count as u32;
        println!(
            "Captura→ACK | {count} quadros | p50 {:.1} ms | p95 {:.1} ms",
            p50.as_secs_f64() * 1000.0,
            p95.as_secs_f64() * 1000.0
        );
        self.durations.clear();
        self.preparation = Duration::ZERO;
        self.started = Instant::now();
        Some(FrameLatency {
            median: p50,
            mean,
            preparation,
            p95,
            frames: count as u32,
        })
    }
}
