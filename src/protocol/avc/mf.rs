use std::{
    mem::ManuallyDrop,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::E_FAIL,
        Media::MediaFoundation::*,
        System::{Com::*, Variant::VARIANT},
    },
    core::{GUID, Interface, Result},
};

struct Runtime(bool);
impl Runtime {
    fn start() -> Result<Self> {
        unsafe {
            let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Err(err) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                if initialized {
                    CoUninitialize();
                }
                return Err(err);
            }
            Ok(Self(initialized))
        }
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            if self.0 {
                CoUninitialize();
            }
        }
    }
}

pub(super) struct Encoder {
    transform: IMFTransform,
    events: IMFMediaEventGenerator,
    activation: IMFActivate,
    ready: usize,
    bitrate: u32,
    adjusted: Instant,
    tick: i64,
    _runtime: Runtime,
}
impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.activation.ShutdownObject();
        }
    }
}

fn media_type(w: u32, h: u32, format: &GUID) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, format)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, (u64::from(w) << 32) | u64::from(h))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, (60 << 32) | 1)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        Ok(t)
    }
}
impl Encoder {
    pub fn new(w: u32, h: u32, bitrate: u32) -> Result<Self> {
        let runtime = Runtime::start()?;
        unsafe {
            let mut raw = std::ptr::null_mut();
            let mut count = 0;
            let ty = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_H264,
            };
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                None,
                Some(&ty),
                &mut raw,
                &mut count,
            )?;
            if raw.is_null() {
                return Err(E_FAIL.into());
            }
            let list: Vec<_> = std::slice::from_raw_parts_mut(raw, count as usize)
                .iter_mut()
                .filter_map(Option::take)
                .collect();
            CoTaskMemFree(Some(raw.cast()));
            for activation in list {
                if let Ok((transform, events)) = Self::configure(&activation, w, h, bitrate) {
                    return Ok(Self {
                        transform,
                        events,
                        activation,
                        ready: 0,
                        bitrate,
                        adjusted: Instant::now(),
                        tick: 0,
                        _runtime: runtime,
                    });
                }
                let _ = activation.ShutdownObject();
            }
        }
        Err(E_FAIL.into())
    }
    // Hysteresis avoids oscillating between bitrates during brief network spikes.
    pub fn adapt(&mut self, delay_us: u64) {
        if self.adjusted.elapsed() < Duration::from_secs(1) {
            return;
        }
        let next = match delay_us {
            0..=25_000 => 8_000_000u32,
            50_000..=90_000 => 4_000_000,
            90_001.. => 2_000_000,
            _ => return,
        };
        if next == self.bitrate {
            return;
        }
        self.adjusted = Instant::now();
        if let Ok(api) = self.transform.cast::<ICodecAPI>()
            && unsafe { api.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(next)) }
                .is_ok()
        {
            self.bitrate = next;
        }
    }
    fn configure(
        a: &IMFActivate,
        w: u32,
        h: u32,
        bitrate: u32,
    ) -> Result<(IMFTransform, IMFMediaEventGenerator)> {
        unsafe {
            let t: IMFTransform = a.ActivateObject()?;
            let attrs = t.GetAttributes()?;
            attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            let events = t.cast()?;
            let api: ICodecAPI = t.cast()?;
            let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
            let _ = api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &VARIANT::from(0u32));
            let _ = api.SetValue(
                &CODECAPI_AVEncCommonRateControlMode,
                &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
            );
            let out = media_type(w, h, &MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
            t.SetOutputType(0, &out, 0)?;
            t.SetInputType(0, &media_type(w, h, &MFVideoFormat_NV12)?, 0)?;
            t.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            t.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok((t, events))
        }
    }
    pub fn encode(&mut self, data: &[u8], first: bool) -> Result<Vec<u8>> {
        let deadline = Instant::now() + Duration::from_millis(if first { 100 } else { 24 });
        let mut submitted = false;
        unsafe {
            loop {
                if Instant::now() >= deadline {
                    return Err(E_FAIL.into());
                }
                if self.ready > 0 && !submitted {
                    let input = MFCreateSample()?;
                    let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
                    let mut dest = std::ptr::null_mut();
                    buffer.Lock(&mut dest, None, None)?;
                    std::ptr::copy_nonoverlapping(data.as_ptr(), dest, data.len());
                    buffer.Unlock()?;
                    buffer.SetCurrentLength(data.len() as u32)?;
                    input.AddBuffer(&buffer)?;
                    input.SetSampleTime(self.tick)?;
                    input.SetSampleDuration(166667)?;
                    self.tick += 166667;
                    if first {
                        let api: ICodecAPI = self.transform.cast()?;
                        let _ =
                            api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
                    }
                    self.transform.ProcessInput(0, &input, 0)?;
                    self.ready -= 1;
                    submitted = true;
                }
                let event = match self.events.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                    Ok(event) => event,
                    Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => {
                        std::thread::sleep(Duration::from_micros(200));
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                event.GetStatus()?.ok()?;
                let kind = event.GetType()? as i32;
                if kind == METransformNeedInput.0 {
                    self.ready += 1;
                }
                if kind == METransformHaveOutput.0 && submitted {
                    match self.read(first) {
                        Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                            let output = self.transform.GetOutputAvailableType(0, 0)?;
                            self.transform.SetOutputType(0, &output, 0)?;
                            match self.read(first) {
                                Err(e)
                                    if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT
                                        || e.code() == windows::Win32::Foundation::E_UNEXPECTED =>
                                {
                                    continue;
                                }
                                result => return result,
                            }
                        }
                        result => return result,
                    }
                }
            }
        }
    }
    fn read(&self, first: bool) -> Result<Vec<u8>> {
        unsafe {
            let mut outputs = [MFT_OUTPUT_DATA_BUFFER::default()];
            let result = self.transform.ProcessOutput(0, &mut outputs, &mut 0);
            let sample = ManuallyDrop::take(&mut outputs[0].pSample);
            ManuallyDrop::drop(&mut outputs[0].pEvents);
            result?;
            let sample = sample.ok_or(E_FAIL)?;
            let buffer = sample.ConvertToContiguousBuffer()?;
            let length = buffer.GetCurrentLength()? as usize;
            if length == 0 || length >= super::LIMIT {
                return Err(E_FAIL.into());
            }
            let mut packet = Vec::with_capacity(length + 1);
            packet.push(0);
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            packet.extend_from_slice(std::slice::from_raw_parts(ptr, length));
            buffer.Unlock()?;
            let key = packet[1..]
                .windows(4)
                .any(|nal| nal[..3] == [0, 0, 1] && nal[3] & 31 == 5);
            if first && !key {
                return Err(E_FAIL.into());
            }
            packet[0] = u8::from(key);
            Ok(packet)
        }
    }
}
