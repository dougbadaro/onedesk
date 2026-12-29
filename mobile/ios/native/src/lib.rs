use std::ffi::{CStr, c_char, c_void};
use std::io;
use std::ptr;
use std::sync::Mutex;

use onedesk::internet::{Internet, InternetStream};
use onedesk::protocol;
use onedesk::session::Result;

type FrameCallback = extern "C" fn(*mut c_void, *const u32, u32, u32, i32);
type Close = Box<dyn FnOnce() + Send>;

struct Viewer {
    stream: Mutex<InternetStream>,
    interrupt: Mutex<Option<Close>>,
    internet: Internet,
}

impl Viewer {
    fn open(invite: &str, saved: bool) -> Result<Self> {
        let invite = invite.parse()?;
        let internet = Internet::bind_viewer()?;
        let stream = if saved {
            internet.reconnect(&invite)?
        } else {
            internet.connect(&invite)?
        };
        let interrupt = Box::new(stream.closer());
        Ok(Self {
            stream: Mutex::new(stream),
            interrupt: Mutex::new(Some(interrupt)),
            internet,
        })
    }

    fn receive(&self, context: *mut c_void, draw: FrameCallback) -> io::Result<()> {
        let mut stream = self.stream.lock().unwrap();
        let frame = loop {
            match protocol::read_frame(&mut *stream) {
                Ok(Some(frame)) => break frame,
                Ok(None) => continue,
                Err(error) => {
                    protocol::acknowledge_capture_error(&mut *stream, &error);
                    return Err(error);
                }
            }
        };
        let route = match stream.is_direct() {
            Some(true) => 1,
            Some(false) => 2,
            None => 0,
        };
        draw(
            context,
            frame.pixels.as_ptr(),
            frame.width as u32,
            frame.height as u32,
            route,
        );
        protocol::write_ack(&mut *stream, frame.sequence)
    }

    fn interrupt(&self) {
        if let Some(close) = self.interrupt.lock().unwrap().take() {
            close();
        }
    }
}

// The C caller provides writable error storage and a NUL-terminated invitation.
fn report(error: &dyn std::error::Error, buffer: *mut c_char, capacity: usize) {
    if capacity == 0 {
        return;
    }
    let message = error.to_string();
    let mut len = message.len().min(capacity - 1);
    while !message.is_char_boundary(len) {
        len -= 1;
    }
    // SAFETY: The caller guarantees writable storage of at least capacity bytes.
    unsafe {
        ptr::copy_nonoverlapping(message.as_ptr(), buffer.cast(), len);
        buffer.add(len).write(0);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn onedesk_viewer_open(
    invite: *const c_char,
    saved: bool,
    error: *mut c_char,
    capacity: usize,
) -> *mut Viewer {
    // SAFETY: The caller guarantees a valid NUL-terminated input string.
    let invite = unsafe { CStr::from_ptr(invite) };
    match (|| Viewer::open(invite.to_str()?, saved))() {
        Ok(viewer) => Box::into_raw(Box::new(viewer)),
        Err(cause) => {
            report(cause.as_ref(), error, capacity);
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn onedesk_viewer_receive(
    viewer: *const Viewer,
    context: *mut c_void,
    draw: FrameCallback,
    error: *mut c_char,
    capacity: usize,
) -> bool {
    // SAFETY: The caller keeps the viewer alive until receive and interrupt return.
    match unsafe { &*viewer }.receive(context, draw) {
        Ok(()) => true,
        Err(cause) => {
            report(&cause, error, capacity);
            false
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn onedesk_viewer_interrupt(viewer: *const Viewer) {
    // SAFETY: The caller keeps the viewer alive until this call returns.
    unsafe { &*viewer }.interrupt();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn onedesk_viewer_close(viewer: *mut Viewer) {
    // SAFETY: Only the owner calls close, once all other calls have returned.
    let viewer = unsafe { Box::from_raw(viewer) };
    viewer.interrupt();
    viewer.internet.close();
}
