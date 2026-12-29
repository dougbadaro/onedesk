use crate::capture::CapturedFrame;
use onedesk::{internet::CaptureProbe, protocol::Frame};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) const FIRST_COLOR: u32 = 0x1961da;
pub(super) const SECOND_COLOR: u32 = 0xc22f76;

#[derive(Clone, Default)]
pub(super) struct HostProbe(Arc<Mutex<Option<Click>>>);

struct Click {
    id: u32,
    x: u16,
    y: u16,
    expected: u32,
    received: Instant,
}

impl HostProbe {
    pub(super) fn arm(&self, id: u32, x: u16, y: u16, color: u8, received: Instant) {
        let expected = match color {
            1 => SECOND_COLOR,
            2 => FIRST_COLOR,
            _ => return,
        };
        *self.0.lock().unwrap() = Some(Click {
            id,
            x,
            y,
            expected,
            received,
        });
    }

    pub(super) fn clear(&self) {
        self.0.lock().unwrap().take();
    }

    pub(super) fn captured(
        &self,
        frame: &CapturedFrame,
        sequence: u32,
        backend: u32,
        at: Instant,
    ) -> Option<CaptureProbe> {
        let mut pending = self.0.lock().unwrap();
        let click = pending.as_ref()?;
        let elapsed = at.checked_duration_since(click.received)?;
        if elapsed >= Duration::from_secs(3) {
            pending.take();
            return None;
        }
        let color = match_patch(
            frame.width as usize,
            frame.height as usize,
            click.x,
            click.y,
            |index| {
                let start = index * 4;
                let pixel = frame.pixels.get(start..start + 4)?.try_into().ok()?;
                Some(u32::from_le_bytes(pixel))
            },
        );
        if color != Some(click.expected) {
            return None;
        }
        let result = CaptureProbe {
            id: click.id,
            sequence,
            host_capture_us: elapsed.as_micros() as u32,
            backend,
        };
        pending.take();
        Some(result)
    }
}

pub(super) fn opposite(color: u32) -> u32 {
    if color == FIRST_COLOR {
        SECOND_COLOR
    } else {
        FIRST_COLOR
    }
}

pub(super) fn marker(frame: &Frame, x: u16, y: u16) -> Option<u32> {
    match_patch(frame.width, frame.height, x, y, |index| {
        frame.pixels.get(index).copied()
    })
}

fn match_patch(
    width: usize,
    height: usize,
    x: u16,
    y: u16,
    pixel: impl Fn(usize) -> Option<u32>,
) -> Option<u32> {
    let x = usize::from(x) * width / 65536;
    let y = usize::from(y) * height / 65536;
    if x < 12 || y < 12 || x + 12 >= width || y + 12 >= height {
        return None;
    }
    let color = pixel(y * width + x)? & 0x00ff_ffff;
    if ![FIRST_COLOR, SECOND_COLOR].contains(&color) {
        return None;
    }
    for row in [y - 12, y, y + 12] {
        for column in [x - 12, x, x + 12] {
            if pixel(row * width + column)? & 0x00ff_ffff != color {
                return None;
            }
        }
    }
    Some(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_marker_correlates_only_the_changed_pixels_with_the_click() {
        let probe = HostProbe::default();
        let receipt = Instant::now();
        probe.arm(7, 32768, 32768, 1, receipt);
        let frame = |color: u32| CapturedFrame {
            width: 32,
            height: 32,
            pixels: color.to_le_bytes().repeat(32 * 32),
        };
        assert!(probe.captured(&frame(FIRST_COLOR), 1, 1, receipt).is_none());
        let result = probe
            .captured(
                &frame(SECOND_COLOR),
                2,
                1,
                receipt + Duration::from_millis(12),
            )
            .unwrap();
        assert_eq!(
            (result.id, result.sequence, result.host_capture_us),
            (7, 2, 12000)
        );
        assert!(
            probe
                .captured(&frame(SECOND_COLOR), 3, 1, receipt)
                .is_none()
        );
    }
}
