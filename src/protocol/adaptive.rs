use super::{NativeEncoder, VideoProfile, write_internet_frame_timed};
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

const SETTLE: Duration = Duration::from_millis(180);

#[derive(Default)]
pub struct AdaptiveEncoder {
    candidate: Option<Instant>,
    lossless: NativeEncoder,
    preview: Option<(u32, u32, Vec<u8>, Instant)>,
    delay_us: u64,
    deferred: Option<(u32, u32, Vec<u8>)>,
    dragging: bool,
    lossless_only: bool,
    #[cfg(windows)]
    hardware: bool,
    #[cfg(windows)]
    preload: bool,
    #[cfg(windows)]
    avc: super::avc::Encoder,
}

impl AdaptiveEncoder {
    #[cfg(windows)]
    pub fn set_hardware(&mut self, value: bool) {
        self.hardware = value;
        self.preload = true;
    }
    pub fn set_pointer(&mut self, point: Option<(u16, u16)>) {
        self.lossless.3 = point;
    }
    pub fn set_fine(&mut self, enabled: bool) {
        self.lossless.set_fine(enabled);
    }
    pub fn set_copy_tiles(&mut self, enabled: bool) {
        self.dragging = enabled;
        self.lossless.set_copy_tiles(enabled);
    }
    pub fn set_lossless_only(&mut self, value: bool) {
        self.lossless_only = value;
    }
    // Do not treat the fixed round trip as an encoder backlog. Cap the
    // discount because a smoothed path RTT may itself contain queueing.
    pub fn path_feedback(&mut self, delay: Duration, path_rtt: Option<Duration>) {
        let baseline = path_rtt.unwrap_or_default().min(Duration::from_millis(40));
        self.feedback(delay.saturating_sub(baseline));
    }
    pub fn feedback(&mut self, delay: Duration) {
        let sample = delay.as_micros().min(250_000) as u64;
        self.delay_us = if sample >= self.delay_us {
            sample
        } else {
            (7 * self.delay_us + sample) / 8
        };
    }

    pub fn reset(&mut self) {
        self.deferred = None;
        self.preview = None;
        self.candidate = None;
        self.lossless.reset();
    }

    // A static desktop may never produce another DXGI update. Refresh on idle too.
    pub fn refresh(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        if self.deferred.is_some() {
            return self.deferred.take();
        }
        if self.preview.as_ref()?.3.elapsed() < SETTLE {
            return None;
        }
        self.preview.take().map(|(w, h, p, _)| (w, h, p))
    }

    pub fn write(
        &mut self,
        writer: &mut impl Write,
        sequence: u32,
        width: u32,
        height: u32,
        mut pixels: Vec<u8>,
    ) -> io::Result<Option<Duration>> {
        #[cfg(windows)]
        if !self.lossless_only && self.preload {
            self.avc.prepare(width, height, self.delay_us);
        }
        let start = Instant::now();
        // Prioritize a small lossless response to a click/scroll under pressure.
        // Never cut a moving window in half. Complete the desktop on the next
        // update, or from the deferred snapshot if the source goes idle.
        let finishing = self.deferred.take().is_some();
        if !finishing
            && !self.dragging
            && self.lossless_only
            && self.delay_us > 25000
            && let Some((x, y)) = self.lossless.3
            && let Some(old) = self.lossless.reference(width, height)
            && old.len() == pixels.len()
            && widespread(old, &pixels, width, height)
        {
            let (w, h) = (width as usize, height as usize);
            let (cx, cy) = (x as usize * w / 65536, y as usize * h / 65536);
            let mut region = old.to_vec();
            let mut changed = false;
            for row in cy.saturating_sub(64)..(cy + 64).min(h) {
                let r = (row * w + cx.saturating_sub(96)) * 4..(row * w + (cx + 96).min(w)) * 4;
                changed |= region[r.clone()] != pixels[r.clone()];
                region[r.clone()].copy_from_slice(&pixels[r]);
            }
            if changed {
                self.deferred = Some((width, height, std::mem::replace(&mut pixels, region)));
            }
        }
        let old = match &self.preview {
            Some((w, h, p, _)) if (*w, *h) == (width, height) => Some(p.as_slice()),
            _ => self.lossless.reference(width, height),
        };
        if !self.lossless_only
            && let Some(previous) = old.filter(|p| p.len() == pixels.len())
        {
            let broad = widespread(previous, &pixels, width, height);
            let motion = broad
                && (self.preview.is_some()
                    || self
                        .candidate
                        .is_some_and(|t| start.duration_since(t) < Duration::from_millis(120)));
            self.candidate = broad.then_some(start);
            let last_motion = if motion {
                start
            } else {
                self.preview.as_ref().map_or(start, |p| p.3)
            };
            if self.preview.is_some() && previous == pixels {
                if self.refresh().is_none() {
                    return Ok(None);
                }
            } else if motion || (self.preview.is_some() && last_motion.elapsed() < SETTLE) {
                #[cfg(windows)]
                if self.hardware
                    && let Some(data) = self.avc.encode(width, height, &pixels, self.delay_us)
                {
                    let prep = start.elapsed();
                    super::write_payload(writer, sequence, width, height, super::AVC_FLAG, &data)?;
                    self.lossless.reset();
                    self.preview = Some((width, height, pixels, last_motion));
                    return Ok(Some(prep));
                }
                let quality = match self.delay_us {
                    0..=28_000 => VideoProfile::Balanced,
                    _ => VideoProfile::Fast,
                };
                let check = start.elapsed();
                let prep =
                    write_internet_frame_timed(writer, sequence, width, height, &pixels, quality)?;
                // JPEG resets the receiver's reference. Never send a delta against it.
                self.lossless.reset();
                self.preview = Some((width, height, pixels, last_motion));
                return Ok(Some(check + prep));
            }
        } else {
            self.candidate = None;
        }
        #[cfg(windows)]
        self.avc.restart();
        self.preview = None;
        let check = start.elapsed();
        self.lossless
            .write(writer, sequence, width, height, pixels)
            .map(|d| d.map(|d| d + check))
    }
}

// Sparse sampling only chooses the codec. Native compression still compares all tiles.
fn widespread(a: &[u8], b: &[u8], width: u32, height: u32) -> bool {
    if a.len() < 256 * 1024 || width as u64 * height as u64 != (a.len() / 4) as u64 {
        return false;
    }
    // A uniform grid avoids aliasing with the row stride on common resolutions.
    let (w, h) = (width as usize, height as usize);
    let mut changed = 0;
    for row in 0..32 {
        let y = (2 * row + 1) * h / 64;
        for col in 0..32 {
            let x = (2 * col + 1) * w / 64;
            let i = (y * w + x) * 4;
            if a[i..i + 3] != b[i..i + 3] {
                changed += 1;
                if changed >= 128 {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{NativeDecoder, read_viewer_frame};
    #[test]
    fn urgent_region_is_completed_on_idle_and_never_splits_a_drag() {
        for drag in [false, true] {
            let mut enc = AdaptiveEncoder::default();
            enc.set_fine(true);
            enc.set_lossless_only(true);
            enc.set_copy_tiles(drag);
            enc.set_pointer(Some((32768, 32768)));
            enc.feedback(Duration::from_millis(95));
            let mut dec = NativeDecoder::default();
            for seq in 1..=2 {
                let mut wire = Vec::new();
                enc.write(&mut wire, seq, 640, 360, vec![seq as u8; 640 * 360 * 4])
                    .unwrap()
                    .unwrap();
                let frame = read_viewer_frame(&mut wire.as_slice(), &mut dec)
                    .unwrap()
                    .unwrap()
                    .frame;
                if seq == 2 {
                    assert_eq!(frame.pixels[180 * 640 + 320] & 255, 2);
                    assert_eq!(frame.pixels[0] & 255, if drag { 2 } else { 1 });
                }
            }
            if drag {
                assert!(enc.refresh().is_none());
                continue;
            }
            let (w, h, p) = enc.refresh().unwrap();
            enc.set_pointer(None);
            let mut wire = Vec::new();
            enc.write(&mut wire, 3, w, h, p).unwrap().unwrap();
            let frame = read_viewer_frame(&mut wire.as_slice(), &mut dec)
                .unwrap()
                .unwrap()
                .frame;
            assert!(frame.pixels.iter().all(|p| p & 255 == 2));
        }
    }
    #[test]
    fn legacy_viewer_keeps_native_frames() {
        let mut enc = AdaptiveEncoder::default();
        enc.set_lossless_only(true);
        let mut dec = NativeDecoder::default();
        for seq in 1..=2 {
            let mut bytes = Vec::new();
            enc.write(&mut bytes, seq, 640, 360, vec![seq as u8; 640 * 360 * 4])
                .unwrap()
                .unwrap();
            let result = read_viewer_frame(&mut bytes.as_slice(), &mut dec)
                .unwrap()
                .unwrap();
            assert!(result.native_full);
        }
    }

    #[test]
    fn a_steady_round_trip_does_not_force_low_resolution() {
        let mut enc = AdaptiveEncoder::default();
        enc.path_feedback(Duration::from_millis(50), Some(Duration::from_millis(34)));
        assert_eq!(enc.delay_us, 16000);
        enc.path_feedback(Duration::from_millis(120), Some(Duration::from_millis(110)));
        assert_eq!(enc.delay_us, 80000);
    }

    #[test]
    fn repeated_local_clicks_stay_native_on_slow_links() {
        for (w, h) in [(1366, 768), (1920, 1080)] {
            let mut enc = AdaptiveEncoder::default();
            enc.feedback(Duration::from_millis(97));
            let mut dec = NativeDecoder::default();
            let mut pixels = vec![0; w * h * 4];
            for seq in 1..=5 {
                if seq > 1 {
                    for y in 100..320 {
                        pixels[(y * w + 100) * 4..(y * w + 480) * 4].fill(seq as u8);
                    }
                }
                let mut packet = vec![];
                enc.write(&mut packet, seq, w as u32, h as u32, pixels.clone())
                    .unwrap()
                    .unwrap();
                let result = read_viewer_frame(&mut packet.as_slice(), &mut dec)
                    .unwrap()
                    .unwrap();
                assert!(result.native_tiles.is_some());
                assert!(enc.candidate.is_none());
                assert_eq!(
                    result.frame.pixels[110 * w + 110],
                    if seq == 1 { 0 } else { seq * 0x010101 }
                );
            }
        }
    }

    #[test]
    fn motion_then_idle_restores_exact_reference() {
        let mut enc = AdaptiveEncoder::default();
        let mut dec = NativeDecoder::default();
        let mut packet = Vec::new();
        for (seq, value) in [(1, 0), (2, 64), (3, 128)] {
            if seq == 3 {
                assert!(enc.candidate.is_some());
                enc.candidate = Some(Instant::now());
            }
            packet.clear();
            enc.write(&mut packet, seq, 800, 600, vec![value; 800 * 600 * 4])
                .unwrap()
                .unwrap();
            let result = read_viewer_frame(&mut packet.as_slice(), &mut dec)
                .unwrap()
                .unwrap();
            assert_eq!(result.native_tiles.is_some(), seq < 3);
            assert_eq!(result.frame.desktop, (800, 600));
        }
        assert!(enc.refresh().is_none());
        enc.preview.as_mut().unwrap().3 -= SETTLE;
        let (w, h, mut pixels) = enc.refresh().unwrap();
        packet.clear();
        enc.write(&mut packet, 4, w, h, pixels.clone())
            .unwrap()
            .unwrap();
        let result = read_viewer_frame(&mut packet.as_slice(), &mut dec)
            .unwrap()
            .unwrap();
        assert!(result.native_full);
        assert_eq!(result.frame.pixels[0], 0x808080);
        pixels[0] = 0;
        packet.clear();
        enc.write(&mut packet, 5, w, h, pixels).unwrap().unwrap();
        let result = read_viewer_frame(&mut packet.as_slice(), &mut dec)
            .unwrap()
            .unwrap();
        assert_eq!(result.native_tiles, Some(1));
        assert_eq!(result.frame.pixels[0], 0x808000);
    }
}
