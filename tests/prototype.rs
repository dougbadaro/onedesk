use std::io::{self, Cursor};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::thread;

use onedesk::{protocol, session};

#[test]
fn transfers_pixels_and_receives_display_ack_over_tls() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let identity = session::Identity::generate().unwrap();
    let cert = identity.certificate().to_vec();
    let code = [173; session::CODE_LEN];
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        let mut stream = identity.authorize(socket, &code).unwrap();
        protocol::write_heartbeat(&mut stream).unwrap();
        protocol::write_frame(&mut stream, 1, 2, 1, &[30, 20, 10, 255, 3, 2, 1, 0]).unwrap();
        protocol::read_ack(&mut stream, 1).unwrap();
    });

    let mut viewer = session::connect(TcpStream::connect(addr).unwrap(), cert, &code).unwrap();
    assert!(protocol::read_frame(&mut viewer).unwrap().is_none());
    let frame = protocol::read_frame(&mut viewer).unwrap().unwrap();
    assert_eq!((frame.sequence, frame.width, frame.height), (1, 2, 1));
    assert_eq!(frame.pixels, [0x000a141e, 0x00010203]);
    protocol::write_ack(&mut viewer, frame.sequence).unwrap();
    server.join().unwrap();
}

#[test]
fn rejects_an_oversized_frame_before_reading_its_payload() {
    let header = [1u32, 1, 1, u32::MAX]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect::<Vec<_>>();
    let err = protocol::read_frame(&mut Cursor::new(header)).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn rejects_pairing_with_the_wrong_code() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let identity = session::Identity::generate().unwrap();
    let cert = identity.certificate().to_vec();
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        assert!(identity.authorize(socket, &[1; session::CODE_LEN]).is_err());
    });
    assert!(
        session::connect(
            TcpStream::connect(addr).unwrap(),
            cert,
            &[2; session::CODE_LEN]
        )
        .is_err()
    );
    server.join().unwrap();
}
