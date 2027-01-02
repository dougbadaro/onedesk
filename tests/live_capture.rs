#![cfg(windows)]

use std::fs;
use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use onedesk::{protocol, session};

struct Host {
    child: Child,
    certificate: PathBuf,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(&self.certificate);
    }
}

#[test]
#[ignore = "requer uma sessão gráfica Windows desbloqueada; captura um monitor em loopback"]
fn executable_sends_a_real_desktop_frame() {
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = port.local_addr().unwrap();
    drop(port);
    let certificate =
        std::env::temp_dir().join(format!("onedesk-smoke-{}.der", std::process::id()));
    let child = Command::new(env!("CARGO_BIN_EXE_onedesk"))
        .args(["host", &addr.to_string()])
        .arg(&certificate)
        .stdout(Stdio::piped())
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .spawn()
        .unwrap();
    let mut host = Host { child, certificate };
    let mut output = BufReader::new(host.child.stdout.take().unwrap());
    let code_hex = (&mut output)
        .lines()
        .map_while(std::result::Result::ok)
        .find_map(|line| {
            line.strip_prefix("Código desta sessão: ")
                .map(str::to_owned)
        })
        .expect("O transmissor não mostrou o código de pareamento");
    let code =
        std::array::from_fn(|i| u8::from_str_radix(&code_hex[2 * i..2 * i + 2], 16).unwrap());
    let cert = fs::read(&host.certificate).unwrap();
    let mut stream = session::connect(TcpStream::connect(addr).unwrap(), cert, &code).unwrap();
    let frame = protocol::read_frame(&mut stream)
        .unwrap()
        .expect("O transmissor não enviou um quadro inicial");
    assert_eq!(frame.pixels.len(), frame.width * frame.height);
    protocol::write_ack(&mut stream, frame.sequence).unwrap();
    println!(
        "Quadro recebido em loopback: {}x{}",
        frame.width, frame.height
    );
}
