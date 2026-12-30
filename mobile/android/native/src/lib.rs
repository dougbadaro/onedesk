use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use jni::JNIEnv;
use jni::objects::{JClass, JIntArray, JObject, JString, JValue};
use jni::sys::{jboolean, jint, jlong, jstring};
use onedesk::control_wire::Event;
use onedesk::internet::{Internet, InternetStream, Latency};
use onedesk::protocol;
use onedesk::session::Result;
mod control;

type Close = Box<dyn FnOnce() + Send>;
type SendProfile = Box<dyn Fn(u8) + Send + Sync>;

struct Session {
    stream: Mutex<InternetStream>,
    close: Mutex<Option<Close>>,
    internet: Internet,
    latency: Latency,
    send_profile: SendProfile,
    native: Mutex<protocol::NativeDecoder>,
    control: control::Control,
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
    let send_profile = Box::new(stream.profile_sender());
    let control = control::Control::start(stream.control_channel(true));
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
    SESSIONS.lock().unwrap().insert(
        handle,
        Arc::new(Session {
            stream: Mutex::new(stream),
            close: Mutex::new(Some(close)),
            internet,
            latency,
            send_profile,
            native: Mutex::new(protocol::NativeDecoder::default()),
            control,
        }),
    );
    Ok(handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeControlStatus(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jint {
    SESSIONS
        .lock()
        .unwrap()
        .get(&handle)
        .map_or(-1, |session| session.control.status())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeTakeClipboard(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jstring {
    let text = SESSIONS
        .lock()
        .unwrap()
        .get(&handle)
        .and_then(|session| session.control.take_clipboard());
    text.and_then(|text| env.new_string(text).ok())
        .map_or(std::ptr::null_mut(), JString::into_raw)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeCanSendClipboard(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) -> jboolean {
    SESSIONS
        .lock()
        .unwrap()
        .get(&handle)
        .is_some_and(|session| session.control.can_send_clipboard())
        .into()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeSendClipboard(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    text: JString<'_>,
    paste: jboolean,
) -> jboolean {
    let Ok(text) = env.get_string(&text) else {
        return 0;
    };
    let text: String = text.into();
    SESSIONS
        .lock()
        .unwrap()
        .get(&handle)
        .is_some_and(|session| session.control.send_clipboard(text, paste != 0))
        .into()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativePoint(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    x: jint,
    y: jint,
    button: jint,
    down: jboolean,
    wheel: jint,
) {
    if let (Ok(x), Ok(y), Ok(wheel), 0..=3) = (
        u16::try_from(x),
        u16::try_from(y),
        i16::try_from(wheel),
        button,
    ) && (button == 0 && down == 0 || button != 0 && wheel == 0)
        && let Some(session) = SESSIONS.lock().unwrap().get(&handle)
    {
        session.control.send(Event::Point {
            x,
            y,
            button: button as u8,
            down: down != 0,
            wheel,
        });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeKey(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    scan: jint,
    extended: jboolean,
    down: jboolean,
) {
    if (1..=127).contains(&scan)
        && let Some(session) = SESSIONS.lock().unwrap().get(&handle)
    {
        session.control.send(Event::Key {
            scan: scan as u8,
            extended: extended != 0,
            down: down != 0,
        });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeText(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    text: JString<'_>,
) {
    let Ok(value) = env.get_string(&text) else {
        return;
    };
    let value: String = value.into();
    if let Some(session) = SESSIONS.lock().unwrap().get(&handle) {
        for character in value.chars() {
            match character {
                '\n' | '\t' => {
                    let scan = if character == '\n' { 28 } else { 15 };
                    for down in [true, false] {
                        session.control.send(Event::Key {
                            scan,
                            extended: false,
                            down,
                        });
                    }
                }
                _ => session.control.send(Event::Text(character)),
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeRelease(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
) {
    if let Some(session) = SESSIONS.lock().unwrap().get(&handle) {
        session.control.send(Event::Release);
    }
}

fn receive(
    env: &mut JNIEnv<'_>,
    handle: jlong,
    screen: &JObject<'_>,
    reporting: bool,
) -> Result<()> {
    let session = SESSIONS
        .lock()
        .unwrap()
        .get(&handle)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "A sessão foi encerrada."))?;
    let mut stream = session.stream.lock().unwrap();
    let mut decoder = session.native.lock().unwrap();
    let (received, read_time) = loop {
        let started = Instant::now();
        match protocol::read_viewer_frame(&mut *stream, &mut decoder) {
            Ok(Some(frame)) => break (frame, started.elapsed()),
            Ok(None) => continue,
            Err(error) => {
                protocol::acknowledge_capture_error(&mut *stream, &error);
                return Err(error.into());
            }
        }
    };
    let frame = received.frame;
    let kind = if received.native_full {
        1
    } else if received.native_tiles.is_some() {
        2
    } else {
        0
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
        "([IIIII)V",
        &[
            JValue::Object(pixels.as_ref()),
            JValue::Int(frame.width as i32),
            JValue::Int(frame.height as i32),
            JValue::Int(route),
            JValue::Int(kind),
        ],
    )?;
    protocol::write_ack(&mut *stream, frame.sequence)?;
    if reporting {
        let micros =
            |duration: std::time::Duration| i32::try_from(duration.as_micros()).unwrap_or(i32::MAX);
        env.call_method(
            screen,
            "recordFrame",
            "(IIIIIIIII)V",
            &[
                JValue::Int(frame.sequence as i32),
                JValue::Int(frame.width as i32),
                JValue::Int(frame.height as i32),
                JValue::Int(route),
                JValue::Int(kind),
                JValue::Int(received.wire_bytes as i32),
                JValue::Int(received.native_tiles.map_or(-1, |count| count as i32)),
                JValue::Int(micros(read_time)),
                JValue::Int(micros(received.decode_time)),
            ],
        )?;
    }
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
    reporting: jboolean,
) {
    if let Err(error) = receive(&mut env, handle, &screen, reporting != 0) {
        throw_io(&mut env, error.as_ref());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeLatency(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    output: JIntArray<'_>,
) -> jboolean {
    let session = SESSIONS.lock().unwrap().get(&handle).cloned();
    let Some(reading) = session.and_then(|session| session.latency.reading()) else {
        return 0;
    };
    let values = [
        reading.millis as i32,
        reading.preparation_millis.map_or(-1, |value| value as i32),
        reading.rtt_millis.map_or(-1, |value| value as i32),
        reading.sequence as i32,
        reading
            .window
            .map_or(-1, |window| window.median_millis as i32),
        reading.window.map_or(-1, |window| window.p95_millis as i32),
        reading.window.map_or(0, |window| window.frames as i32),
    ];
    match env.set_int_array_region(&output, 0, &values) {
        Ok(()) => 1,
        Err(error) => {
            throw_io(&mut env, &error);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_dougbadaro_onedesk_SessionActivity_nativeProfile(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    handle: jlong,
    profile: i32,
) {
    let session = SESSIONS.lock().unwrap().get(&handle).cloned();
    if let Some(session) = session.filter(|_| (1..=4).contains(&profile)) {
        (session.send_profile)(profile as u8);
    }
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
