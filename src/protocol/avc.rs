//! Hardware H.264 for negotiated motion bursts. Native refreshes always
//! invalidate the reference chain. A slow or absent codec falls back per session.
mod mf;
use hwmedia::*;
use std::sync::mpsc::{self, Receiver, SyncSender};
struct Worker {
    input: SyncSender<(Vec<u8>, bool, u64)>,
    output: Receiver<Vec<u8>>,
    ready: Receiver<()>,
    initialized: bool,
}
impl Worker {
    fn new(w: u32, h: u32, bitrate: u32) -> Self {
        let (tx, rx) = mpsc::sync_channel::<(Vec<u8>, bool, u64)>(1);
        let (output, result) = mpsc::sync_channel(1);
        let (start, ready) = mpsc::sync_channel(1);
        // Create, use and destroy the transform in the same COM apartment.
        std::thread::spawn(move || {
            let Ok(mut encoder) = mf::Encoder::new(w, h, bitrate) else {
                return;
            };
            // Negotiate the stream with a synthetic NV12 frame before real motion.
            // The first user frame is forced to be an independent IDR.
            let black = vec![128; w as usize * h as usize * 3 / 2];
            if encoder.encode(&black, true).is_err() || start.send(()).is_err() {
                return;
            }
            while let Ok((data, key, delay)) = rx.recv() {
                encoder.adapt(delay);
                let Ok(packet) = encoder.encode(&data, key) else {
                    break;
                };
                if output.send(packet).is_err() {
                    break;
                }
            }
        });
        Self {
            input: tx,
            output: result,
            ready,
            initialized: false,
        }
    }
    fn encode(&self, data: Vec<u8>, first: bool, delay: u64) -> Option<Vec<u8>> {
        self.input.try_send((data, first, delay)).ok()?;
        self.output
            .recv_timeout(Duration::from_millis(if first { 110 } else { 28 }))
            .ok()
    }
}
use std::time::{Duration, Instant};
use yuv::*;

use super::AVC_LIMIT as LIMIT;

fn output<I: Instance + ?Sized>(codec: &mut I, first: bool) -> Option<I::Output> {
    let deadline = Instant::now() + Duration::from_millis(if first { 100 } else { 24 });
    loop {
        match codec.poll() {
            Some(Event::Output(frame)) => return Some(frame),
            Some(Event::Error(error)) => {
                eprintln!("AVC: {error:?}");
                return None;
            }
            _ if Instant::now() >= deadline => {
                eprintln!("AVC timeout");
                return None;
            }
            _ => std::thread::sleep(Duration::from_micros(200)),
        }
    }
}

#[cfg(windows)]
#[derive(Default)]
pub(super) struct Encoder {
    codec: Option<Worker>,
    size: (u32, u32),
    disabled: bool,
    index: i64,
}

#[cfg(windows)]
impl Encoder {
    pub fn restart(&mut self) {
        self.index = 0;
    }
    pub fn prepare(&mut self, w: u32, h: u32, delay: u64) {
        if self.disabled || w % 2 + h % 2 != 0 || w > 1920 || h > 1080 || w < 128 || h < 128 {
            return;
        }
        if self.size != (w, h) {
            self.codec = Some(Worker::new(
                w,
                h,
                if delay > 40_000 { 3_000_000 } else { 8_000_000 },
            ));
            self.size = (w, h);
            self.index = 0;
        }
    }
    pub fn encode(&mut self, w: u32, h: u32, pixels: &[u8], delay: u64) -> Option<Vec<u8>> {
        self.prepare(w, h, delay);
        if self.size != (w, h) || pixels.len() != w as usize * h as usize * 4 {
            return None;
        }
        let worker = self.codec.as_mut()?;
        if !worker.initialized {
            worker.ready.try_recv().ok()?;
            worker.initialized = true;
        }
        let packet = self.try_encode(w, h, pixels, delay);
        if packet.is_none() {
            self.disabled = true;
            self.codec = None;
        }
        packet
    }
    fn try_encode(&mut self, w: u32, h: u32, pixels: &[u8], delay: u64) -> Option<Vec<u8>> {
        let mut data = vec![0; w as usize * h as usize * 3 / 2];
        let (luma, chroma) = data.split_at_mut(w as usize * h as usize);
        bgra_to_yuv_nv12(
            &mut YuvBiPlanarImageMut {
                width: w,
                height: h,
                y_plane: BufferStoreMut::Borrowed(luma),
                uv_plane: BufferStoreMut::Borrowed(chroma),
                y_stride: w,
                uv_stride: w,
            },
            pixels,
            w * 4,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Balanced,
        )
        .ok()?;
        let codec = self.codec.as_mut()?;
        let first = self.index == 0;
        let packet = codec.encode(data, first, delay)?;
        self.index += 1;
        Some(packet)
    }
}

#[derive(Default)]
pub(super) struct Decoder {
    codec: Option<Box<VideoDecoder>>,
    size: (u32, u32),
    index: i64,
    pub disabled: bool,
    warming: Option<Receiver<(u32, u32, Box<VideoDecoder>)>>,
}
impl Decoder {
    fn open(w: u32, h: u32) -> Option<Box<VideoDecoder>> {
        backend()
            .open_video_decoder(VideoDecoderConfig {
                codec: Codec::H264,
                width: w,
                height: h,
                bit_depth: 8,
                low_latency: true,
                output: OutputPreference::Cpu(PixelFormat::Nv12),
                ..Default::default()
            })
            .inspect_err(|e| eprintln!("AVC setup: {e:?}"))
            .ok()
    }
    pub fn prepare(&mut self, w: u32, h: u32, notify: std::sync::Arc<dyn Fn(u8) + Send + Sync>) {
        if self.disabled
            || self.warming.is_some()
            || self.codec.is_some()
            || w > 1920
            || h > 1080
            || w % 2 + h % 2 != 0
        {
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.warming = Some(rx);
        std::thread::spawn(move || {
            if let Some(decoder) = Self::open(w, h)
                && tx.send((w, h, decoder)).is_ok()
            {
                notify(6);
                std::thread::sleep(Duration::from_millis(300));
                notify(6);
            }
        });
    }

    pub fn restart(&mut self) {
        self.index = 0;
    }
    pub fn decode(&mut self, w: u32, h: u32, mut data: Vec<u8>) -> Option<Vec<u32>> {
        if self.disabled {
            return None;
        }
        let key = data.remove(0) != 0;
        if self.size != (w, h) {
            self.codec = None;
            self.codec = Some(if let Some(rx) = self.warming.take() {
                let (width, height, codec) = rx.try_recv().ok()?;
                if (w, h) != (width, height) {
                    return None;
                }
                codec
            } else {
                Self::open(w, h)?
            });
            self.size = (w, h);
            self.index = 0;
        }
        let first = self.index == 0;
        if first && !key {
            return None;
        }
        let codec = self.codec.as_mut()?;
        codec
            .submit(Chunk::new(data, self.index * 16_667, key))
            .ok()?;
        let frame = output(codec.as_mut(), first)?;
        if (frame.width, frame.height) != (w, h) {
            return None;
        }
        self.index += 1;
        let FrameData::Cpu {
            format: PixelFormat::Nv12,
            planes,
        } = frame.data
        else {
            return None;
        };
        let (y_plane, uv_plane, y_stride, uv_stride) = match planes.as_slice() {
            [p] => {
                let (a, b) = p.data.split_at_checked(p.stride.checked_mul(h as usize)?)?;
                (a, b, p.stride, p.stride)
            }
            [a, b] => (&a.data[..], &b.data[..], a.stride, b.stride),
            _ => return None,
        };
        let mut pixels = vec![0u32; w as usize * h as usize];
        yuv_nv12_to_bgra(
            &YuvBiPlanarImage {
                width: w,
                height: h,
                y_plane,
                uv_plane,
                y_stride: y_stride.try_into().ok()?,
                uv_stride: uv_stride.try_into().ok()?,
            },
            bytemuck::cast_slice_mut(&mut pixels),
            w * 4,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Balanced,
        )
        .ok()?;
        Some(pixels)
    }
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "requires hardware AVC encoder and decoder"]
fn hardware_roundtrip() {
    let mut encoder = Encoder::default();
    let mut decoder = Decoder::default();
    encoder.prepare(1920, 1080, 0);
    let worker = encoder.codec.as_mut().unwrap();
    worker.ready.recv_timeout(Duration::from_secs(5)).unwrap();
    worker.initialized = true;
    let (tx, rx) = std::sync::mpsc::channel();
    decoder.prepare(
        1920,
        1080,
        std::sync::Arc::new(move |mode| {
            let _ = tx.send(mode);
        }),
    );
    assert_eq!(rx.recv_timeout(Duration::from_secs(8)).unwrap(), 6);
    for i in 0..32 {
        if i == 16 {
            encoder.restart();
            decoder.restart();
        }
        let src = vec![if i % 2 == 0 { 32 } else { 192 }; 1920 * 1080 * 4];
        let start = Instant::now();
        let packet = encoder.encode(1920, 1080, &src, 0).expect("AVC encoder");
        let encoded = start.elapsed();
        let decoded = decoder.decode(1920, 1080, packet).expect("AVC decoder");
        println!("frame={i} encode={encoded:?} total={:?}", start.elapsed());
        assert!((decoded[0] as u8).abs_diff(src[0]) < 10);
    }
}
