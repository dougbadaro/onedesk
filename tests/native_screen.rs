use onedesk::protocol::{self, NativeDecoder, NativeEncoder};

fn rgb(bgra: &[u8]) -> Vec<u32> {
    bgra.as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| u32::from_le_bytes(*pixel) & 0x00ff_ffff)
        .collect()
}

#[test]
fn reconstructs_native_pixels_at_full_hd_and_sends_only_changed_tiles() {
    let (width, height) = (1920u32, 1080u32);
    let mut source = vec![0; (width * height * 4) as usize];
    for (index, pixel) in source.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel.copy_from_slice(&[(index / 13) as u8, (index / 97) as u8, index as u8, 255]);
    }

    let mut encoder = NativeEncoder::default();
    let mut decoder = NativeDecoder::default();
    let mut packet = Vec::new();
    encoder
        .write(&mut packet, 1, width, height, source.clone())
        .unwrap()
        .unwrap();
    let full = protocol::read_viewer_frame(&mut packet.as_slice(), &mut decoder)
        .unwrap()
        .unwrap();
    assert!(full.native_full);
    assert_eq!((full.frame.width, full.frame.height), (1920, 1080));
    assert_eq!(full.frame.pixels, rgb(&source));
    assert!(protocol::read_frame(&mut packet.as_slice()).is_err());

    packet.clear();
    assert!(
        encoder
            .write(&mut packet, 2, width, height, source.clone())
            .unwrap()
            .is_none()
    );
    assert!(packet.is_empty());

    // Two distant changes, including a tile truncated at the right/bottom edge.
    source[2] ^= 0xff;
    let last = source.len() - 4;
    source[last] ^= 0xff;
    encoder
        .write(&mut packet, 2, width, height, source.clone())
        .unwrap()
        .unwrap();
    let mut no_baseline = NativeDecoder::default();
    assert!(protocol::read_viewer_frame(&mut packet.as_slice(), &mut no_baseline).is_err());
    let delta = protocol::read_viewer_frame(&mut packet.as_slice(), &mut decoder)
        .unwrap()
        .unwrap();
    assert!(!delta.native_full);
    assert_eq!(delta.native_tiles, Some(2));
    assert!(delta.wire_bytes < full.wire_bytes / 4);
    assert_eq!(delta.frame.pixels, rgb(&source));

    packet.clear();
    encoder.reset();
    encoder
        .write(&mut packet, 3, width, height, source)
        .unwrap()
        .unwrap();
    packet[20] ^= 1;
    assert!(protocol::read_viewer_frame(&mut packet.as_slice(), &mut decoder).is_err());
}

#[test]
fn viewer_switches_between_jpeg_and_native_and_handles_resolution_changes() {
    let mut encoder = NativeEncoder::default();
    let mut decoder = NativeDecoder::default();
    let mut packet = Vec::new();
    for (i, (width, height)) in [(80, 71), (90, 83)].into_iter().enumerate() {
        packet.clear();
        let source = [51, 62, 173, 255].repeat((width * height) as usize);
        protocol::write_internet_frame(&mut packet, (i * 2 + 1) as u32, width, height, &source)
            .unwrap();
        encoder.reset();
        encoder
            .write(
                &mut packet,
                (i * 2 + 2) as u32,
                width,
                height,
                source.clone(),
            )
            .unwrap()
            .unwrap();

        let mut stream = packet.as_slice();
        assert!(
            protocol::read_viewer_frame(&mut stream, &mut decoder)
                .unwrap()
                .unwrap()
                .native_tiles
                .is_none()
        );
        let native = protocol::read_viewer_frame(&mut stream, &mut decoder)
            .unwrap()
            .unwrap();
        assert!(native.native_full);
        assert_eq!(native.frame.pixels, rgb(&source));
        assert!(stream.is_empty());
    }
}
