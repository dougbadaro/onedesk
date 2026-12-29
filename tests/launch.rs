#![cfg(windows)]

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn legacy_menu_can_still_be_opened_explicitly() {
    let mut process = Command::new(env!("CARGO_BIN_EXE_onedesk"))
        .arg("--menu")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(b"1\nendereco-invalido\n0\n")
        .unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "OneDesk --menu terminou com {}. stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let menu = String::from_utf8(output.stdout).unwrap();
    assert!(menu.contains("1. Compartilhar minha tela"), "{menu}");
    assert!(menu.contains("2. Visualizar outro PC"), "{menu}");
    assert!(menu.contains("3. Compartilhar pela internet"), "{menu}");
    assert!(menu.contains("4. Visualizar pela internet"), "{menu}");
    assert_eq!(menu.matches("Escolha uma opção:").count(), 2, "{menu}");
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(message.contains("IPv4"), "{message}");
}

#[test]
fn help_keeps_the_documented_commands_available() {
    let output = Command::new(env!("CARGO_BIN_EXE_onedesk"))
        .arg("--help")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "OneDesk --help terminou com {}. stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("onedesk host") && help.contains("onedesk view"));
}
