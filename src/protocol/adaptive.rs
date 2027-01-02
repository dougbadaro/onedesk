use super::{NativeEncoder, VideoProfile, write_internet_frame_timed};
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

const SETTLE: Duration = Duration::from_millis(180);

#[derive(Default)]
pub struct AdaptiveEncoder {
    lossless: NativeEncoder,
    preview: Option<(u32, u32, Vec<u8>, Instant)>,
    delay_us: u64,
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
    pub fn set_lossless_only(&mut self, value: bool) {
        self.lossless_only = value;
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
        self.preview = None;
        self.lossless.reset();
    }

    // A static desktop may never produce another DXGI update. Refresh on idle too.
    pub fn refresh(&mut self) -> Option<(u32, u32, Vec<u8>)> {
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
        pixels: Vec<u8>,
    ) -> io::Result<Option<Duration>> {
        #[cfg(windows)]
        if !self.lossless_only && self.preload {
            self.avc.prepare(width, height, self.delay_us);
        }
        let start = Instant::now();
        let old = match &self.preview {
            Some((w, h, p, _)) if (*w, *h) == (width, height) => Some(p.as_slice()),
            _ => self.lossless.reference(width, height),
        };
        if !self.lossless_only
            && let Some(previous) = old.filter(|p| p.len() == pixels.len())
        {
            let motion = widespread(previous, &pixels, self.delay_us);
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
fn widespread(a: &[u8], b: &[u8], delay: u64) -> bool {
    if a.len() < 256 * 1024 {
        return false;
    }
    let limit = if delay > 40_000 { 32 } else { 128 };
    let mut changed = 0;
    let step = (a.len() / 4 / 1024).max(1) * 4;
    for i in (0..a.len()).step_by(step).take(1024) {
        if a[i..i + 4] != b[i..i + 4] {
            changed += 1;
            if changed >= limit {
                return true;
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
    fn motion_then_idle_restores_exact_reference() {
        let mut enc = AdaptiveEncoder::default();
        let mut dec = NativeDecoder::default();
        let mut packet = Vec::new();
        for (seq, value) in [(1, 0), (2, 128)] {
            packet.clear();
            enc.write(&mut packet, seq, 800, 600, vec![value; 800 * 600 * 4])
                .unwrap()
                .unwrap();
            let result = read_viewer_frame(&mut packet.as_slice(), &mut dec)
                .unwrap()
                .unwrap();
            assert_eq!(result.native_full, seq == 1);
            assert_eq!(result.frame.desktop, (800, 600));
        }
        assert!(enc.refresh().is_none());
        enc.preview.as_mut().unwrap().3 -= SETTLE;
        let (w, h, mut pixels) = enc.refresh().unwrap();
        packet.clear();
        enc.write(&mut packet, 3, w, h, pixels.clone())
            .unwrap()
            .unwrap();
        let result = read_viewer_frame(&mut packet.as_slice(), &mut dec)
            .unwrap()
            .unwrap();
        assert!(result.native_full);
        assert_eq!(result.frame.pixels[0], 0x808080);
        pixels[0] = 0;
        packet.clear();
        enc.write(&mut packet, 4, w, h, pixels).unwrap().unwrap();
        let result = read_viewer_frame(&mut packet.as_slice(), &mut dec)
            .unwrap()
            .unwrap();
        assert_eq!(result.native_tiles, Some(1));
        assert_eq!(result.frame.pixels[0], 0x808000);
    }
}
