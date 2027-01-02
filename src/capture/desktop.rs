use super::CapturedFrame;
use windows::{
    Win32::{
        Foundation::{E_FAIL, HMODULE, POINT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint},
        },
    },
    core::{Interface, Result},
};

pub struct Desktop {
    duplication: IDXGIOutputDuplication,
    context: ID3D11DeviceContext,
    staging: ID3D11Texture2D,
    width: u32,
    height: u32,
    initialized: bool,
}

impl Desktop {
    pub fn new() -> Result<Self> {
        // A laptop may drive its external and internal displays from different adapters.
        unsafe {
            let primary = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            for i in 0.. {
                let adapter = factory.EnumAdapters1(i)?;
                for j in 0.. {
                    let Ok(output) = adapter.EnumOutputs(j) else {
                        break;
                    };
                    if output.GetDesc()?.Monitor != primary {
                        continue;
                    }
                    let mut device = None;
                    let mut context = None;
                    D3D11CreateDevice(
                        &adapter,
                        D3D_DRIVER_TYPE_UNKNOWN,
                        HMODULE::default(),
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                        None,
                        D3D11_SDK_VERSION,
                        Some(&mut device),
                        None,
                        Some(&mut context),
                    )?;
                    let device = device.ok_or(E_FAIL)?;
                    let duplication = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
                    let d = duplication.GetDesc();
                    let (width, height) = (d.ModeDesc.Width, d.ModeDesc.Height);
                    if d.Rotation != DXGI_MODE_ROTATION_IDENTITY
                        || d.ModeDesc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
                        || width == 0
                        || height == 0
                        || width.saturating_mul(height) > 4096 * 2160
                    {
                        return Err(E_FAIL.into());
                    }
                    let staging = staging_texture(&device, width, height)?;
                    return Ok(Self {
                        duplication,
                        context: context.ok_or(E_FAIL)?,
                        staging,
                        width,
                        height,
                        initialized: false,
                    });
                }
            }
            unreachable!()
        }
    }

    pub fn next(&mut self) -> Result<Option<CapturedFrame>> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        unsafe {
            if let Err(e) = self
                .duplication
                .AcquireNextFrame(16, &mut info, &mut resource)
            {
                if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                    return Ok(None);
                }
                return Err(e);
            }
            // No pixels changed for separate hardware pointer updates.
            let changed = !self.initialized || info.LastPresentTime != 0;
            let copied = if changed {
                resource
                    .ok_or_else(|| windows::core::Error::from(E_FAIL))
                    .and_then(|r| r.cast::<ID3D11Texture2D>())
                    .map(|texture| self.copy(&texture))
            } else {
                Ok(())
            };
            self.duplication.ReleaseFrame()?;
            copied?;
            if !changed {
                return Ok(None);
            }
            let result = readback(&self.context, &self.staging, self.width, self.height)?;
            self.initialized = true;
            Ok(result)
        }
    }

    fn copy(&self, texture: &ID3D11Texture2D) {
        // Always advance the persistent staging image, even when the sender skips frames.
        // Copy destinations from the final DXGI texture, so overlapping moves are safe.
        unsafe {
            let mut dirty = [windows::Win32::Foundation::RECT::default(); 64];
            let mut moves = [DXGI_OUTDUPL_MOVE_RECT::default(); 32];
            let (mut a, mut b) = (0, 0);
            if self.initialized
                && self
                    .duplication
                    .GetFrameDirtyRects(size_of_val(&dirty) as u32, dirty.as_mut_ptr(), &mut a)
                    .is_ok()
                && self
                    .duplication
                    .GetFrameMoveRects(size_of_val(&moves) as u32, moves.as_mut_ptr(), &mut b)
                    .is_ok()
                && (a > 0 || b > 0)
            {
                for r in dirty
                    .iter()
                    .take(a as usize / size_of_val(&dirty[0]))
                    .copied()
                    .chain(
                        moves
                            .iter()
                            .take(b as usize / size_of_val(&moves[0]))
                            .map(|m| m.DestinationRect),
                    )
                {
                    let area = D3D11_BOX {
                        left: r.left as u32,
                        right: r.right as u32,
                        top: r.top as u32,
                        bottom: r.bottom as u32,
                        front: 0,
                        back: 1,
                    };
                    self.context.CopySubresourceRegion(
                        &self.staging,
                        0,
                        area.left,
                        area.top,
                        0,
                        texture,
                        0,
                        Some(&area),
                    );
                }
            } else {
                self.context.CopyResource(&self.staging, texture);
            }
        }
    }
}

pub(super) fn staging_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<ID3D11Texture2D> {
    unsafe {
        let mut staging = None;
        device.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            },
            None,
            Some(&mut staging),
        )?;

        Ok(staging.ok_or(E_FAIL)?)
    }
}
pub(super) fn readback(
    context: &ID3D11DeviceContext,
    staging: &ID3D11Texture2D,
    width: u32,
    height: u32,
) -> Result<Option<CapturedFrame>> {
    unsafe {
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let pitch = map.RowPitch as usize;
        let row = width as usize * 4;
        let mut pixels = Vec::with_capacity(row * height as usize);
        if !map.pData.is_null() && pitch >= row {
            for y in 0..height as usize {
                pixels.extend_from_slice(std::slice::from_raw_parts(
                    map.pData.cast::<u8>().add(y * pitch),
                    row,
                ));
            }
        }
        context.Unmap(staging, 0);
        if pixels.is_empty() {
            return Err(E_FAIL.into());
        }

        Ok(Some(CapturedFrame {
            pixels,
            width,
            height,
        }))
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a live Windows desktop; no screen data saved or transmitted"]
fn primary_dxgi_smoke() {
    let mut capture = Desktop::new().unwrap();
    for _ in 0..120 {
        if let Some(frame) = capture.next().unwrap() {
            assert_eq!(
                frame.pixels.len(),
                frame.width as usize * frame.height as usize * 4
            );
            println!("DXGI {}x{}", frame.width, frame.height);
            return;
        }
    }
    panic!("DXGI did not produce a desktop frame");
}
