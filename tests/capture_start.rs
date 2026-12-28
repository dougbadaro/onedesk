use std::io::{self, Cursor};

use onedesk::protocol;

#[test]
fn viewer_receives_the_source_capture_error_before_any_frame() {
    let mut wire = Vec::new();
    protocol::write_heartbeat(&mut wire).unwrap();
    protocol::write_capture_error(&mut wire, "O Windows não disponibilizou um monitor").unwrap();
    let err = protocol::wait_for_first_frame(&mut Cursor::new(wire)).unwrap_err();
    assert!(
        err.to_string()
            .contains("O Windows não disponibilizou um monitor")
    );
}

#[test]
fn viewer_skips_heartbeat_and_waits_for_the_first_image() {
    let mut wire = Vec::new();
    protocol::write_heartbeat(&mut wire).unwrap();
    protocol::write_frame(&mut wire, 1, 1, 1, &[1, 2, 3, 255]).unwrap();
    let frame = protocol::wait_for_first_frame(&mut Cursor::new(wire)).unwrap();
    assert_eq!(frame.pixels, [0x00030201]);
}

#[test]
fn rejects_oversized_capture_error_before_allocating_payload() {
    let mut header = [0; 16];
    header[12..].copy_from_slice(&u32::MAX.to_be_bytes());
    let err = protocol::read_frame(&mut Cursor::new(header)).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
}
