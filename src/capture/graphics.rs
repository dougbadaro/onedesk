//! Event-driven capture of the primary monitor.
use super::{
    CapturedFrame,
    desktop::{Readback, staging_texture},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{E_FAIL, HMODULE, POINT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::IDXGIDevice,
            Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint},
        },
        System::WinRT::{
            Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop, RO_INIT_MULTITHREADED,
            RoInitialize, RoUninitialize,
        },
    },
    core::{Interface, Result, factory},
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

pub struct Graphics {
    pub(super) read: Readback,
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    context: ID3D11DeviceContext,
    staging: ID3D11Texture2D,
    size: windows::Graphics::SizeInt32,
    available: Receiver<()>,
    closed: Arc<AtomicBool>,
    arrived_token: i64,
    closed_token: i64,
    deadline: Option<Instant>,
    _apartment: Apartment,
}
impl Graphics {
    pub fn new() -> Result<Self> {
        // The WinRT activation factories cached by windows-rs outlive individual
        // capture workers. Keep one MTA reference for the process lifetime so
        // closing the last worker cannot unload them before the next session.
        static MTA: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*MTA
            .get_or_init(|| unsafe { windows::Win32::System::Com::CoIncrementMTAUsage().is_ok() })
        {
            return Err(E_FAIL.into());
        }
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        let apartment = Apartment;
        if !GraphicsCaptureSession::IsSupported()? {
            return Err(E_FAIL.into());
        }
        let interop: IGraphicsCaptureItemInterop = factory::<GraphicsCaptureItem, _>()?;
        let item: GraphicsCaptureItem = unsafe {
            interop
                .CreateForMonitor(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY))?
        };
        let size = item.Size()?;
        if size.Width <= 0
            || size.Height <= 0
            || size.Width.saturating_mul(size.Height) > 4096 * 2160
        {
            return Err(E_FAIL.into());
        }
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?
        };
        let device = device.ok_or(E_FAIL)?;
        let context = context.ok_or(E_FAIL)?;
        let dxgi: IDXGIDevice = device.cast()?;
        let runtime: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let staging = staging_texture(&device, size.Width as u32, size.Height as u32)?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &runtime,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        let (tx, available) = mpsc::sync_channel(2);
        let arrived_token = pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = tx.try_send(());
            Ok(())
        }))?;
        let closed = Arc::new(AtomicBool::new(false));
        let end = closed.clone();
        let closed_token = item.Closed(&TypedEventHandler::new(move |_, _| {
            end.store(true, Ordering::Release);
            Ok(())
        }))?;
        let result = Self {
            read: Readback::default(),
            item,
            pool,
            session,
            staging,
            context,
            size,
            available,
            closed,
            arrived_token,
            closed_token,
            deadline: Some(Instant::now() + Duration::from_secs(2)),
            _apartment: apartment,
        };
        result.session.StartCapture()?;
        Ok(result)
    }

    pub fn next(&mut self) -> Result<Option<CapturedFrame>> {
        if self.read.pending() {
            return self.read.poll(
                &self.context,
                &self.staging,
                self.size.Width as u32,
                self.size.Height as u32,
            );
        }
        if self.closed.load(Ordering::Acquire) || self.deadline.is_some_and(|t| Instant::now() >= t)
        {
            return Err(E_FAIL.into());
        }
        if self
            .available
            .recv_timeout(Duration::from_millis(16))
            .is_err()
        {
            return Ok(None);
        }
        let mut frame = self.pool.TryGetNextFrame()?;
        // Keep only the newest complete image, never queue behind GPU readback.
        if self.available.try_recv().is_ok()
            && let Ok(next) = self.pool.TryGetNextFrame()
        {
            frame.Close()?;
            frame = next;
        }
        if frame.ContentSize()? != self.size {
            return Err(E_FAIL.into());
        }
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        unsafe {
            let texture: ID3D11Texture2D = access.GetInterface()?;
            self.context.CopyResource(&self.staging, &texture);
        }
        frame.Close()?;
        self.deadline = None;
        self.read.poll(
            &self.context,
            &self.staging,
            self.size.Width as u32,
            self.size.Height as u32,
        )
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.pool.RemoveFrameArrived(self.arrived_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires an interactive Windows desktop; no pixels saved or transmitted"]
fn primary_wgc_smoke() {
    for _ in 0..2 {
        std::thread::spawn(capture_once).join().unwrap();
    }
}

#[cfg(test)]
fn capture_once() {
    let mut capture = Graphics::new().unwrap();
    loop {
        if let Some(frame) = capture.next().unwrap() {
            assert_eq!(
                frame.pixels.len(),
                frame.width as usize * frame.height as usize * 4
            );
            println!("WGC {}x{}", frame.width, frame.height);
            break;
        }
    }
}
