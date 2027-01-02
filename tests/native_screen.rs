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

#[test]
#[ignore = "benchmark sintético, executar com --release --ignored --nocapture"]
fn latency_local_codec() {
    use std::time::Instant;
    for adaptive in [false, true] {
        let mut original = NativeEncoder::default();
        let mut source = vec![255u8; 1920 * 1080 * 4];
        let mut enc = protocol::AdaptiveEncoder::default();
        let mut dec = NativeDecoder::default();
        let mut packet = Vec::new();
        for motion in [false, true] {
            let mut samples = Vec::new();
            for i in 1..=45u32 {
                let len = if motion { 1920 * 800 * 4 } else { 64 * 4 };
                for (j, p) in source[..len].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    p[0] = (j / 73 + i as usize) as u8;
                    p[1] = (j / 131 + i as usize) as u8;
                }
                packet.clear();
                let pixels = source.clone();
                let start = Instant::now();
                let seq = i + if motion { 45 } else { 0 };
                if adaptive {
                    enc.write(&mut packet, seq, 1920, 1080, pixels)
                } else {
                    original.write(&mut packet, seq, 1920, 1080, pixels)
                }
                .unwrap()
                .unwrap();
                let received = protocol::read_viewer_frame(&mut packet.as_slice(), &mut dec)
                    .unwrap()
                    .unwrap();
                let elapsed = start.elapsed().as_micros();
                if !motion {
                    assert_eq!(received.frame.pixels[0], rgb(&source[..4])[0]);
                }
                if i > 5 {
                    samples.push((elapsed, packet.len()));
                }
            }
            samples.sort_unstable();
            println!(
                "adaptive={adaptive} motion={motion} median_us={} p95_us={} bytes={}",
                samples[20].0, samples[37].0, samples[20].1
            );
        }
    }
}

#[test]
fn android_surface_requires_a_matching_desktop_and_resets_delta_reference() {
    let mut enc = NativeEncoder::default();
    let mut decoder = NativeDecoder::default();
    decoder.use_surface();
    let mut bytes = Vec::new();
    let packet = |width: u32| {
        let mut data: Vec<u8> = [2, width, 256, (1 << 29) | 6]
            .into_iter()
            .flat_map(u32::to_be_bytes)
            .collect();
        data.extend_from_slice(&[1, 0, 0, 0, 1, 0x65]);
        data
    };
    let read =
        |buf: &[u8], dec: &mut NativeDecoder| protocol::read_viewer_frame(&mut &buf[..], dec);
    assert!(read(&packet(256), &mut decoder).is_err());
    let mut pixels = vec![0; 256 * 256 * 4];
    enc.write(&mut bytes, 1, 256, 256, pixels.clone())
        .unwrap()
        .unwrap();
    assert!(read(&bytes, &mut decoder).unwrap().unwrap().native_full);
    assert!(read(&packet(128), &mut decoder).is_err());
    assert!(read(&packet(256), &mut decoder).unwrap().is_none());
    let avc = decoder.take_avc().unwrap();
    assert_eq!((avc.sequence, avc.width, avc.height), (2, 256, 256));
    assert_eq!(avc.data, [1, 0, 0, 0, 1, 0x65]);
    assert!(decoder.take_avc().is_none());
    pixels[0] = 1;
    bytes.clear();
    enc.write(&mut bytes, 3, 256, 256, pixels.clone())
        .unwrap()
        .unwrap();
    assert!(read(&bytes, &mut decoder).is_err());
    enc.reset();
    bytes.clear();
    enc.write(&mut bytes, 4, 256, 256, pixels).unwrap().unwrap();
    assert!(read(&bytes, &mut decoder).unwrap().unwrap().native_full);
}

#[test]
fn rapid_drag_reversals_keep_pixels_and_reduce_traffic() {
    let (w, h) = (960usize, 540usize);
    let mut window = vec![0u8; 480 * 320 * 4];
    let mut seed = 177u32;
    for pixel in window.as_chunks_mut::<4>().0 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *pixel = seed.to_le_bytes();
    }
    let mut encoders = [
        protocol::AdaptiveEncoder::default(),
        protocol::AdaptiveEncoder::default(),
    ];
    for e in &mut encoders {
        e.set_copy_tiles(true);
        e.set_fine(true);
        e.set_lossless_only(true);
        e.feedback(std::time::Duration::from_millis(115));
    }
    let mut totals = [0usize; 2];
    let mut decoder = NativeDecoder::default();
    for i in 0..120 {
        let x = [28, 51, 275, 300, 62, 305, 102, 93, 415, 220][i % 10];
        let y = 20 + i * 13 % 140;
        let mut pixels = vec![0; w * h * 4];
        for (r, row) in window.as_chunks::<{ 480 * 4 }>().0.iter().enumerate() {
            let start = ((y + r) * w + x) * 4;
            pixels[start..start + row.len()].copy_from_slice(row);
        }
        encoders[1].set_pointer(Some((
            ((x + 95) * 65536 / w) as u16,
            ((y + 27) * 65536 / h) as u16,
        )));
        for (k, e) in encoders.iter_mut().enumerate() {
            let mut packet = Vec::new();
            e.write(
                &mut packet,
                i as u32 + 1,
                w as u32,
                h as u32,
                pixels.clone(),
            )
            .unwrap()
            .unwrap();
            totals[k] += packet.len();
            if k == 1 {
                let frame = protocol::read_viewer_frame(&mut packet.as_slice(), &mut decoder)
                    .unwrap()
                    .unwrap();
                assert_eq!(frame.frame.sequence, i as u32 + 1);
                assert!(frame.frame.pixels == rgb(&pixels));
            }
        }
    }
    println!(
        "120 frames, baseline {} B, cursor hint {} B",
        totals[0], totals[1]
    );
    assert!(totals[1] < totals[0]);
}
