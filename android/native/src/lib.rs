use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use jni::JNIEnv;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::jlong;
use onedesk::internet::{Internet, InternetStream};
use onedesk::protocol;
use onedesk::session::Result;

type Close = Box<dyn FnOnce() + Send>;

struct Session {
    stream: Mutex<InternetStream>,
    close: Mutex<Option<Close>>,
    _internet: Internet,
}

static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);
static SESSIONS: LazyLock<Mutex<HashMap<jlong, Arc<Session>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn open(env: &mut JNIEnv<'_>, invite: &JString<'_>) -> Result<jlong> {
    let invite: String = env.get_string(invite)?.into();
    let invite = invite.parse()?;
    let internet = Internet::bind(false)?;
    let stream = internet.connect(&invite)?;
    let close = Box::new(stream.closer());
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    SESSIONS.lock().unwrap().insert(
        handle,
        Arc::new(Session {
            stream: Mutex::new(stream),
            close: Mutex::new(Some(close)),
            _internet: internet,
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
    env.call_method(
        screen,
        "drawFrame",
        "([III)V",
        &[
            JValue::Object(pixels.as_ref()),
            JValue::Int(frame.width as i32),
            JValue::Int(frame.height as i32),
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
pub extern "system" fn Java_com_dougbadaro_onedesk_MainActivity_nativeOpen(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    invite: JString<'_>,
) -> jlong {
    open(&mut env, &invite).unwrap_or_else(|error| {
        throw_io(&mut env, error.as_ref());
        0
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_MainActivity_nativeReceive(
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
pub extern "system" fn Java_com_dougbadaro_onedesk_MainActivity_nativeClose(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) {
    let session = SESSIONS.lock().unwrap().remove(&handle);
    if let Some(session) = session
        && let Some(close) = session.close.lock().unwrap().take()
    {
        close();
    }
}
