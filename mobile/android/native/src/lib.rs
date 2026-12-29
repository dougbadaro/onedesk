use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use jni::JNIEnv;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jlong};
use onedesk::internet::{Internet, InternetStream, Latency};
use onedesk::protocol;
use onedesk::session::Result;

type Close = Box<dyn FnOnce() + Send>;

struct Session {
    stream: Mutex<InternetStream>,
    close: Mutex<Option<Close>>,
    internet: Internet,
    latency: Latency,
}

impl Session {
    fn interrupt(&self) {
        if let Some(close) = self.close.lock().unwrap().take() {
            close();
        }
    }
}

static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);
static SESSIONS: LazyLock<Mutex<HashMap<jlong, Arc<Session>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn open(env: &mut JNIEnv<'_>, invite: &JString<'_>, saved: bool) -> Result<jlong> {
    let invite: String = env.get_string(invite)?.into();
    let invite = invite.parse()?;
    let internet = Internet::bind_viewer()?;
    let stream = if saved {
        internet.reconnect(&invite)?
    } else {
        internet.connect(&invite)?
    };
    let close = Box::new(stream.closer());
    let latency = stream.watch_latency();
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    SESSIONS.lock().unwrap().insert(
        handle,
        Arc::new(Session {
            stream: Mutex::new(stream),
            close: Mutex::new(Some(close)),
            internet,
            latency,
        }),
    );
    Ok(handle)
}

fn receive(env: &mut JNIEnv<'_>, handle: jlong, screen: &JObject<'_>) -> Result<()> {
    let session = SESSIONS
        .lock()
        .unwrap()
        .get(&handle)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "A sessão foi encerrada."))?;
    let mut stream = session.stream.lock().unwrap();
    let frame = loop {
        match protocol::read_frame(&mut *stream) {
            Ok(Some(frame)) => break frame,
            Ok(None) => continue,
            Err(error) => {
                protocol::acknowledge_capture_error(&mut *stream, &error);
                return Err(error.into());
            }
        }
    };
    let colors: Vec<i32> = frame
        .pixels
        .iter()
        .map(|pixel| (pixel | 0xff00_0000) as i32)
        .collect();
    let pixels = env.new_int_array(colors.len() as i32)?;
    env.set_int_array_region(&pixels, 0, &colors)?;
    let route = match stream.is_direct() {
        Some(true) => 1,
        Some(false) => 2,
        None => 0,
    };
    env.call_method(
        screen,
        "drawFrame",
        "([IIII)V",
        &[
            JValue::Object(pixels.as_ref()),
            JValue::Int(frame.width as i32),
            JValue::Int(frame.height as i32),
            JValue::Int(route),
        ],
    )?;
    protocol::write_ack(&mut *stream, frame.sequence)?;
    Ok(())
}

fn throw_io(env: &mut JNIEnv<'_>, error: &dyn std::error::Error) {
    if matches!(env.exception_check(), Ok(false)) {
        let _ = env.throw_new("java/io/IOException", error.to_string());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeOpen(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    invite: JString<'_>,
    saved: jboolean,
) -> jlong {
    open(&mut env, &invite, saved != 0).unwrap_or_else(|error| {
        throw_io(&mut env, error.as_ref());
        0
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeReceive(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    screen: JObject<'_>,
) {
    if let Err(error) = receive(&mut env, handle, &screen) {
        throw_io(&mut env, error.as_ref());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeLatency(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> i32 {
    let session = SESSIONS.lock().unwrap().get(&handle).cloned();
    session
        .and_then(|session| session.latency.millis())
        .map_or(-1, |millis| millis as i32)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeInterrupt(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) {
    let session = SESSIONS.lock().unwrap().get(&handle).cloned();
    if let Some(session) = session {
        session.interrupt();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeClose(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) {
    let session = SESSIONS.lock().unwrap().remove(&handle);
    if let Some(session) = session {
        session.interrupt();
        session.internet.close();
    }
}
