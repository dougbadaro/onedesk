use super::{Frame, HWND, fit};
use windows::{
    Win32::{
        Foundation::{E_FAIL, HMODULE},
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
        UI::WindowsAndMessaging::GetClientRect,
    },
    core::{Interface, Result},
};

const FORMAT: D2D1_PIXEL_FORMAT = D2D1_PIXEL_FORMAT {
    format: DXGI_FORMAT_B8G8R8A8_UNORM,
    alphaMode: D2D1_ALPHA_MODE_IGNORE,
};

pub(super) struct Renderer {
    factory: ID2D1Factory,
    chain: IDXGISwapChain1,
    size: (u32, u32),
    target: Option<ID2D1RenderTarget>,
    bitmap: Option<ID2D1Bitmap>,
}

impl Renderer {
    pub(super) fn new(hwnd: HWND) -> Result<Self> {
        unsafe {
            let mut device = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
            let device = device.ok_or(E_FAIL)?;
            let dxgi: IDXGIDevice1 = device.cast()?;
            dxgi.SetMaximumFrameLatency(1)?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: 1,
                Height: 1,
                Format: FORMAT.format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let window = windows::Win32::Foundation::HWND(hwnd);
            let chain = factory.CreateSwapChainForHwnd(&device, window, &desc, None, None)?;
            factory.MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER)?;
            Ok(Self {
                factory: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                chain,
                size: (0, 0),
                target: None,
                bitmap: None,
            })
        }
    }

    pub(super) fn present(&mut self, hwnd: HWND, frame: &Frame, enlarge: bool) -> Result<()> {
        unsafe {
            let mut rect = windows::Win32::Foundation::RECT::default();
            GetClientRect(windows::Win32::Foundation::HWND(hwnd), &mut rect)?;
            if rect.right <= 0 || rect.bottom <= 0 {
                return Ok(());
            }
            let size = (rect.right as u32, rect.bottom as u32);
            if size != self.size {
                self.bitmap = None;
                self.target = None;
                self.chain.ResizeBuffers(
                    0,
                    size.0,
                    size.1,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                let surface: IDXGISurface = self.chain.GetBuffer(0)?;
                self.target = Some(self.factory.CreateDxgiSurfaceRenderTarget(
                    &surface,
                    &D2D1_RENDER_TARGET_PROPERTIES {
                        pixelFormat: FORMAT,
                        dpiX: 96.,
                        dpiY: 96.,
                        ..Default::default()
                    },
                )?);
                self.size = size;
            }
            let target = self.target.as_ref().ok_or(E_FAIL)?;
            let image = D2D_SIZE_U {
                width: frame.width as u32,
                height: frame.height as u32,
            };
            if frame.pixels.len() != frame.width * frame.height {
                return Err(E_FAIL.into());
            }
            if self
                .bitmap
                .as_ref()
                .is_none_or(|b| b.GetPixelSize() != image)
            {
                self.bitmap = Some(target.CreateBitmap(
                    image,
                    None,
                    0,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: FORMAT,
                        dpiX: 96.,
                        dpiY: 96.,
                    },
                )?);
            }
            let bitmap = self.bitmap.as_ref().ok_or(E_FAIL)?;
            bitmap.CopyFromMemory(None, frame.pixels.as_ptr().cast(), image.width * 4)?;
            let (x, y, w, h) = fit((rect.right, rect.bottom), frame.desktop, enlarge);
            let dest = D2D_RECT_F {
                left: x as f32,
                top: y as f32,
                right: (x + w) as f32,
                bottom: (y + h) as f32,
            };
            target.BeginDraw();
            target.Clear(Some(&D2D1_COLOR_F {
                a: 1.,
                ..Default::default()
            }));
            target.DrawBitmap(
                bitmap,
                Some(&dest),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
            target.EndDraw(None, None)?;
            self.chain.Present(0, DXGI_PRESENT(0)).ok()
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a Windows desktop and hardware D3D11"]
fn flip_smoke() {
    use std::ptr::null_mut;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            windows_sys::w!("STATIC"),
            windows_sys::w!("OneDesk GPU test"),
            WS_POPUP,
            0,
            0,
            640,
            360,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        );
        assert!(!hwnd.is_null());
        let mut renderer = Renderer::new(hwnd).unwrap();
        for width in [640, 320, 640] {
            let frame = Frame {
                sequence: 1,
                width,
                height: 180,
                desktop: (640, 360),
                pixels: vec![0x00336699; width * 180],
            };
            renderer.present(hwnd, &frame, false).unwrap();
        }
        drop(renderer);
        DestroyWindow(hwnd);
    }
}
