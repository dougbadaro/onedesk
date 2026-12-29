use std::thread;

use iroh::{RelayMode, SecretKey};
use onedesk::{
    internet::{Internet, Invitation},
    protocol,
    session::CODE_LEN,
};

#[test]
fn invitation_accepts_a_current_public_relay_and_rejects_other_addresses() {
    let key = SecretKey::from_bytes(&[17; 32]).public();
    let relays = RelayMode::Default.relay_map();
    let urls: Vec<_> = relays.urls();
    let relay = urls.first().unwrap();
    let code = "01".repeat(CODE_LEN);
    let valid = format!("onedesk1|{key}|{relay}|{code}");
    assert!(valid.parse::<Invitation>().is_ok());
    let wrapped = valid.replace('|', "|\r\n   ");
    assert_eq!(wrapped.parse::<Invitation>().unwrap().endpoint_id(), key);
    assert!(
        format!("onedesk1|{key}|https://127.0.0.1/|{code}")
            .parse::<Invitation>()
            .is_err()
    );
    assert!(
        format!("onedesk1|{key}|{relay}|0102")
            .parse::<Invitation>()
            .is_err()
    );
    assert!(format!("{valid}|extra").parse::<Invitation>().is_err());
}

#[test]
fn jpeg_frame_is_small_and_keeps_dimensions_and_colors() {
    let input = [8u8, 32, 224, 255].repeat(1920 * 1080);
    let mut packet = Vec::new();
    protocol::write_internet_frame(&mut packet, 7, 1920, 1080, &input).unwrap();
    assert!(packet.len() < 32 * 1024);
    let frame = protocol::read_frame(&mut packet.as_slice())
        .unwrap()
        .unwrap();
    assert_eq!((frame.sequence, frame.width, frame.height), (7, 960, 540));
    let pixel = frame.pixels[0];
    assert!(((pixel >> 16) & 0xff).abs_diff(224) <= 8);
    assert!(((pixel >> 8) & 0xff).abs_diff(32) <= 8);
    assert!((pixel & 0xff).abs_diff(8) <= 8);

    packet[4..8].copy_from_slice(&2u32.to_be_bytes());
    assert!(protocol::read_frame(&mut packet.as_slice()).is_err());

    for (profile, dimensions) in [
        (protocol::VideoProfile::Fast, (640, 360)),
        (protocol::VideoProfile::Balanced, (960, 540)),
        (protocol::VideoProfile::Sharp, (1280, 720)),
    ] {
        packet.clear();
        protocol::write_internet_frame_timed(&mut packet, 8, 1920, 1080, &input, profile).unwrap();
        let frame = protocol::read_frame(&mut packet.as_slice())
            .unwrap()
            .unwrap();
        assert_eq!((frame.width, frame.height), dimensions);
    }
}

#[test]
#[ignore = "usa o relay público Iroh e transmite somente uma imagem sintética"]
fn transfers_a_frame_over_a_real_public_relay_without_direct_paths() {
    let host = Internet::bind(true).unwrap();
    let secret = [51; CODE_LEN];
    let invitation = host.invite(&secret).unwrap();
    let server = thread::spawn(move || {
        let mut stream = host.accept(&secret).unwrap();
        assert!(stream.is_relay_only());
        protocol::write_internet_frame(&mut stream, 1, 32, 32, &[0; 32 * 32 * 4]).unwrap();
        protocol::read_ack(&mut stream, 1).unwrap();
    });

    let viewer = Internet::bind(true).unwrap();
    let (routing, _) = invitation.rsplit_once('|').unwrap();
    let wrong_code = format!("{routing}|{}", "05".repeat(CODE_LEN));
    assert!(viewer.connect(&wrong_code.parse().unwrap()).is_err());
    let mut stream = viewer.connect(&invitation.parse().unwrap()).unwrap();
    assert!(stream.is_relay_only());
    let frame = protocol::read_frame(&mut stream).unwrap().unwrap();
    assert_eq!((frame.width, frame.height), (32, 32));
    protocol::write_ack(&mut stream, frame.sequence).unwrap();
    server.join().unwrap();
    println!("Quadro e confirmação recebidos pelo relay público, com rotas diretas desativadas.");
}
