use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use dxgi_capture_rs::{CaptureError, DXGIManager};
use minifb::{Key, ScaleMode, Window, WindowOptions};
use onedesk::protocol::{self, Frame};
use onedesk::session::{self, CODE_LEN, Identity, Result};

const USAGE: &str = "Uso: onedesk host <IP-local:porta> <certificado.der>\n     onedesk view <IP-do-host:porta> <certificado.der>";

pub fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.is_empty() || (args.len() == 1 && args[0] == "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    let [mode, endpoint, certificate] = args.as_slice() else {
        return Err(USAGE.into());
    };
    let addr: SocketAddr = endpoint.to_str().ok_or(USAGE)?.parse()?;
    if addr.port() == 0 || !local_address(addr.ip()) {
        return Err(
            "Use um IPv4 privado da LAN (ou 127.0.0.1 para teste) e uma porta explícita".into(),
        );
    }
    let certificate = Path::new(certificate);
    match mode.to_str() {
        Some("host") => host(addr, certificate),
        Some("view") => view(addr, certificate),
        _ => Err(USAGE.into()),
    }
}

fn local_address(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4.is_private() || v4.is_loopback())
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

    let mut stream = loop {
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

    let mut capture = DXGIManager::new(16).map_err(capture_error)?;
    let mut sequence = 1u32;
    let mut last_send = Instant::now();
    let mut samples = Samples::new();
    let result = loop {
        match capture.capture_frame_components() {
            Ok((bgra, (width, height))) => {
                let captured = Instant::now();
                if let Err(error) =
                    protocol::write_frame(&mut stream, sequence, width as u32, height as u32, &bgra)
                        .and_then(|()| protocol::read_ack(&mut stream, sequence))
                {
                    break Err(error);
                }
                samples.push(captured.elapsed());
                last_send = Instant::now();
                sequence = sequence.checked_add(1).unwrap_or(1);
            }
            Err(CaptureError::Timeout) => {
                if last_send.elapsed() >= Duration::from_secs(1) {
                    if let Err(error) = protocol::write_heartbeat(&mut stream) {
                        break Err(error);
                    }
                    last_send = Instant::now();
                }
            }
            Err(error) => break Err(capture_error(error)),
        }
    };
    samples.report();
    match result {
        Err(error)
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
        other => other.map_err(Into::into),
    }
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
    let mut stream = session::connect(socket, cert, &code)?;

    // The Windows backend retains the last buffer pointer for later WM_PAINT events.
    let mut displayed = None;
    let mut window = Window::new(
        "OneDesk | Visualizador",
        960,
        540,
        WindowOptions {
            resize: true,
            scale_mode: ScaleMode::AspectRatioStretch,
            ..WindowOptions::default()
        },
    )?;
    window.set_target_fps(0);

    let (frame_sender, frames) = sync_channel::<Frame>(0);
    let (ack_sender, acks) = sync_channel::<u32>(1);
    let receiver = thread::spawn(move || -> Result<()> {
        loop {
            let frame = match protocol::read_frame(&mut stream) {
                Ok(Some(frame)) => frame,
                Ok(None) => continue,
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                Err(error) => return Err(error.into()),
            };
            if frame_sender.send(frame).is_err() {
                return Ok(());
            }
            let Ok(sequence) = acks.recv() else {
                return Ok(());
            };
            protocol::write_ack(&mut stream, sequence)?;
        }
    });

    let mut source_closed = false;
    let mut display = Ok(());
    while window.is_open() && !window.is_key_down(Key::Escape) {
        match frames.recv_timeout(Duration::from_millis(8)) {
            Ok(frame) => {
                display = window.update_with_buffer(&frame.pixels, frame.width, frame.height);
                if display.is_err() {
                    break;
                }
                let sequence = frame.sequence;
                drop(displayed.replace(frame));
                if ack_sender.send(sequence).is_err() {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => window.update(),
            Err(RecvTimeoutError::Disconnected) => {
                source_closed = true;
                break;
            }
        }
    }
    drop(window);
    drop(displayed);
    drop(frames);
    drop(ack_sender);
    let _ = shutdown.shutdown(Shutdown::Both);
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

fn capture_error(error: impl std::fmt::Debug) -> io::Error {
    io::Error::other(format!("Captura DXGI: {error:?}"))
}

struct Samples {
    started: Instant,
    durations: Vec<Duration>,
}

impl Samples {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            durations: Vec::new(),
        }
    }

    fn push(&mut self, sample: Duration) {
        self.durations.push(sample);
        if self.started.elapsed() >= Duration::from_secs(2) {
            self.report();
        }
    }

    fn report(&mut self) {
        let count = self.durations.len();
        if count == 0 {
            return;
        }
        self.durations.sort_unstable();
        let p50 = self.durations[(count * 50).div_ceil(100) - 1];
        let p95 = self.durations[(count * 95).div_ceil(100) - 1];
        println!(
            "Captura→ACK | {count} quadros | p50 {:.1} ms | p95 {:.1} ms",
            p50.as_secs_f64() * 1000.0,
            p95.as_secs_f64() * 1000.0
        );
        self.durations.clear();
        self.started = Instant::now();
    }
}
