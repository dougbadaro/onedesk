use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use lz4_flex::block;

mod adaptive;
#[cfg(windows)]
mod avc;
const AVC_FLAG: u32 = 1 << 29;
const AVC_LIMIT: usize = 1024 * 1024;
pub struct AvcPacket {
    pub sequence: u32,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}
mod native;
pub use adaptive::AdaptiveEncoder;
pub use native::{NativeDecoder, NativeEncoder};

const HEADER_LEN: usize = 16;
const MAX_PIXELS: usize = 4096 * 2160;
const JPEG_FLAG: u32 = 1 << 31;
const NATIVE_FLAG: u32 = 1 << 30;
const INTERNET_WIDTH: u32 = 1280;
const INTERNET_HEIGHT: u32 = 720;
const MAX_JPEG_BYTES: usize = 512 * 1024;
const MAX_INTERNET_SOURCE_EDGE: u32 = 8192;
const MAX_CAPTURE_ERROR: usize = 512;

#[derive(Clone, Copy, Default)]
pub enum VideoProfile {
    #[default]
    Legacy,
    Fast,
    Balanced,
    Sharp,
    Native,
}

impl VideoProfile {
    fn settings(self) -> (usize, usize, u8) {
        match self {
            Self::Legacy => (960, 540, 65),
            Self::Fast => (640, 360, 68),
            Self::Balanced | Self::Native => (960, 540, 78),
            Self::Sharp => (1280, 720, 82),
        }
    }
}

#[derive(Debug)]
pub struct Frame {
    pub desktop: (usize, usize),
    pub sequence: u32,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Damage {
    pub base: u32,
    pub bounds: [u32; 4],
    pub moved: Option<([u32; 4], i16, i16)>,
}

pub struct ReceivedFrame {
    pub damage: Option<Damage>,
    pub avc: bool,
    pub frame: Frame,
    pub native_tiles: Option<usize>,
    pub native_full: bool,
    pub wire_bytes: usize,
    pub decode_time: Duration,
}

#[derive(Debug)]
struct RemoteCaptureError(String);

impl std::fmt::Display for RemoteCaptureError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "No transmissor: {}", self.0)
    }
}

impl std::error::Error for RemoteCaptureError {}

pub fn acknowledge_capture_error(writer: &mut impl Write, error: &io::Error) {
    if error
        .get_ref()
        .is_some_and(|source| source.is::<RemoteCaptureError>())
    {
        let _ = write_ack(writer, 0);
    }
}

pub fn write_frame(
    writer: &mut impl Write,
    sequence: u32,
    width: u32,
    height: u32,
    bgra: &[u8],
) -> io::Result<()> {
    if sequence == 0 || frame_bytes(width, height)? != bgra.len() {
        return Err(invalid("Sequência ou dimensões do quadro inválidas"));
    }
    write_payload(writer, sequence, width, height, 0, &block::compress(bgra))
}

pub fn write_internet_frame(
    writer: &mut impl Write,
    sequence: u32,
    width: u32,
    height: u32,
    bgra: &[u8],
) -> io::Result<()> {
    write_internet_frame_timed(writer, sequence, width, height, bgra, VideoProfile::Legacy)
        .map(|_| ())
}

pub fn write_internet_frame_timed(
    writer: &mut impl Write,
    sequence: u32,
    width: u32,
    height: u32,
    bgra: &[u8],
    profile: VideoProfile,
) -> io::Result<Duration> {
    let start = Instant::now();
    if sequence == 0
        || width > MAX_INTERNET_SOURCE_EDGE
        || height > MAX_INTERNET_SOURCE_EDGE
        || frame_bytes(width, height)? != bgra.len()
    {
        return Err(invalid("Sequência ou dimensões do quadro inválidas"));
    }
    let (width, height) = (width as usize, height as usize);
    let (max_width, max_height, quality) = profile.settings();
    let fitted_width = width.min(max_width);
    let fitted_height = height.min(max_height);
    let (out_w, out_h) = if fitted_width * height < fitted_height * width {
        (fitted_width, (height * fitted_width / width).max(1))
    } else {
        ((width * fitted_height / height).max(1), fitted_height)
    };
    let mut resized = Vec::new();
    let input = if (width, height) == (out_w, out_h) {
        bgra
    } else {
        let columns: Vec<_> = (0..out_w).map(|x| x * width / out_w * 4).collect();
        resized.reserve_exact(out_w * out_h * 4);
        for y in 0..out_h {
            let start = y * height / out_h * width * 4;
            let row = &bgra[start..start + width * 4];
            for &column in &columns {
                resized.extend_from_slice(&row[column..column + 4]);
            }
        }
        resized.as_slice()
    };
    // Reserve the existing wire header so QUIC receives the header and JPEG in one write.
    let mut jpeg = vec![0; HEADER_LEN];
    jpeg_encoder::Encoder::new(&mut jpeg, quality)
        .encode(
            input,
            out_w as u16,
            out_h as u16,
            jpeg_encoder::ColorType::Bgra,
        )
        .map_err(io::Error::other)?;
    if jpeg.len() - HEADER_LEN > MAX_JPEG_BYTES {
        jpeg.truncate(HEADER_LEN);
        jpeg_encoder::Encoder::new(&mut jpeg, 62)
            .encode(
                input,
                out_w as u16,
                out_h as u16,
                jpeg_encoder::ColorType::Bgra,
            )
            .map_err(io::Error::other)?;
    }
    let length = jpeg.len() - HEADER_LEN;
    if length > MAX_JPEG_BYTES {
        return Err(invalid("Quadro JPEG excede o limite de tamanho"));
    }
    jpeg[..HEADER_LEN].copy_from_slice(&payload_header(
        sequence,
        out_w as u32,
        out_h as u32,
        JPEG_FLAG | length as u32,
    ));
    let preparation = start.elapsed();
    writer.write_all(&jpeg)?;
    writer.flush()?;
    Ok(preparation)
}

fn write_payload(
    writer: &mut impl Write,
    sequence: u32,
    width: u32,
    height: u32,
    flags: u32,
    payload: &[u8],
) -> io::Result<()> {
    let header = payload_header(sequence, width, height, flags | payload.len() as u32);
    writer.write_all(&header)?;
    writer.write_all(payload)?;
    writer.flush()
}

fn payload_header(sequence: u32, width: u32, height: u32, length: u32) -> [u8; HEADER_LEN] {
    let mut header = [0; HEADER_LEN];
    let fields = [sequence, width, height, length];
    for (slot, field) in header.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
        *slot = field.to_be_bytes();
    }
    header
}

pub fn write_heartbeat(writer: &mut impl Write) -> io::Result<()> {
    writer.write_all(&[0; HEADER_LEN])?;
    writer.flush()
}

pub fn write_capture_error(writer: &mut impl Write, message: &str) -> io::Result<()> {
    if message.is_empty()
        || message.len() > MAX_CAPTURE_ERROR
        || message.chars().any(char::is_control)
    {
        return Err(invalid("Mensagem de captura inválida"));
    }
    write_payload(writer, 0, 0, 0, 0, message.as_bytes())
}

pub fn wait_for_first_frame(reader: &mut impl Read) -> io::Result<Frame> {
    wait_for_frame(|| read_frame(reader))
}

pub fn wait_for_first_viewer_frame(
    reader: &mut impl Read,
    native: &mut NativeDecoder,
) -> io::Result<ReceivedFrame> {
    wait_for_frame(|| read_viewer_frame(reader, native))
}

fn wait_for_frame<T>(mut read: impl FnMut() -> io::Result<Option<T>>) -> io::Result<T> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match read() {
            Ok(Some(frame)) => return Ok(frame),
            Ok(None) if Instant::now() < deadline => continue,
            Ok(None) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "O transmissor não enviou o primeiro quadro",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "O transmissor encerrou antes de enviar o primeiro quadro",
                ));
            }
            Err(error) => return Err(error),
        }
    }
}

pub fn read_frame(reader: &mut impl Read) -> io::Result<Option<Frame>> {
    Ok(read_frame_inner(reader, None)?.map(|received| received.frame))
}

pub fn read_viewer_frame(
    reader: &mut impl Read,
    native: &mut NativeDecoder,
) -> io::Result<Option<ReceivedFrame>> {
    read_frame_inner(reader, Some(native))
}

fn read_frame_inner(
    reader: &mut impl Read,
    native: Option<&mut NativeDecoder>,
) -> io::Result<Option<ReceivedFrame>> {
    let mut header = [0; HEADER_LEN];
    reader.read_exact(&mut header)?;
    if header == [0; HEADER_LEN] {
        return Ok(None);
    }

    let [sequence, width, height, encoded_length] = [0, 4, 8, 12]
        .map(|offset| u32::from_be_bytes(header[offset..offset + 4].try_into().unwrap()));
    if sequence == 0 && width == 0 && height == 0 {
        let length = encoded_length as usize;
        if length > MAX_CAPTURE_ERROR {
            return Err(invalid("Mensagem de captura excede o tamanho permitido"));
        }
        let mut payload = vec![0; length];
        reader.read_exact(&mut payload)?;
        let message =
            std::str::from_utf8(&payload).map_err(|_| invalid("Mensagem de captura inválida"))?;
        if message.chars().any(char::is_control) {
            return Err(invalid("Mensagem de captura inválida"));
        }
        return Err(io::Error::other(RemoteCaptureError(message.to_owned())));
    }
    let bytes = frame_bytes(width, height)?;
    if encoded_length & AVC_FLAG != 0 {
        let decoder = native.ok_or_else(|| invalid("AVC não negociado"))?;
        let length = (encoded_length & !AVC_FLAG) as usize;
        if sequence == 0
            || !(2..=AVC_LIMIT).contains(&length)
            || !(128..=1920).contains(&width)
            || !(128..=1080).contains(&height)
            || width % 2 + height % 2 != 0
            || decoder.desktop() != Some((width as usize, height as usize))
        {
            return Err(invalid("Quadro AVC inválido"));
        }
        let mut data = vec![0u8; length];
        reader.read_exact(&mut data)?;
        #[cfg(windows)]
        let start = Instant::now();
        decoder.reset();
        if decoder.passthrough {
            decoder.pending = Some(AvcPacket {
                sequence,
                width,
                height,
                data,
            });
            return Ok(None);
        }
        #[cfg(not(windows))]
        return Err(invalid("AVC indisponível"));
        #[cfg(windows)]
        let Some(pixels) = decoder.avc.decode(width, height, data) else {
            decoder.avc.disabled = true;
            decoder.rejected = Some(sequence);
            return Ok(None);
        };
        #[cfg(windows)]
        return Ok(Some(ReceivedFrame {
            damage: None,
            avc: true,
            frame: Frame {
                sequence,
                width: width as usize,
                height: height as usize,
                desktop: (width as usize, height as usize),
                pixels,
            },
            native_tiles: None,
            native_full: false,
            wire_bytes: HEADER_LEN + length,
            decode_time: start.elapsed(),
        }));
    }
    if encoded_length & NATIVE_FLAG != 0 {
        let native = native.ok_or_else(|| invalid("Quadro nativo não negociado"))?;
        if sequence == 0 || encoded_length & JPEG_FLAG != 0 {
            return Err(invalid("Cabeçalho de quadro nativo inválido"));
        }
        return native
            .read(
                reader,
                sequence,
                width,
                height,
                (encoded_length & !NATIVE_FLAG) as usize,
            )
            .map(Some);
    }
    let jpeg = encoded_length & JPEG_FLAG != 0;
    let length = (encoded_length & !JPEG_FLAG) as usize;
    let size_limit = if jpeg {
        MAX_JPEG_BYTES
    } else {
        block::get_maximum_output_size(bytes)
    };
    if sequence == 0
        || length == 0
        || length > size_limit
        || (jpeg && (width > INTERNET_WIDTH || height > INTERNET_HEIGHT))
    {
        return Err(invalid("Cabeçalho de quadro inválido"));
    }

    let mut compressed = vec![0; length];
    reader.read_exact(&mut compressed)?;
    let decoding = Instant::now();
    let pixels = if jpeg {
        decode_jpeg(&compressed, width, height)?
    } else {
        decode_lz4(&compressed, bytes)?
    };
    let mut desktop = (width as usize, height as usize);
    if let Some(native) = native {
        if jpeg && let Some(original) = native.desktop() {
            desktop = original;
        }
        native.reset();
    }
    Ok(Some(ReceivedFrame {
        damage: None,
        avc: false,
        frame: Frame {
            desktop,
            sequence,
            width: width as usize,
            height: height as usize,
            pixels,
        },
        native_tiles: None,
        native_full: false,
        wire_bytes: HEADER_LEN + length,
        decode_time: decoding.elapsed(),
    }))
}

fn decode_lz4(compressed: &[u8], bytes: usize) -> io::Result<Vec<u32>> {
    let mut bgra = vec![0; bytes];
    if block::decompress_into(compressed, &mut bgra).ok() != Some(bytes) {
        return Err(invalid("Quadro LZ4 inválido"));
    }
    Ok(bgra
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| u32::from_le_bytes(*pixel) & 0x00ff_ffff)
        .collect())
}

fn decode_jpeg(compressed: &[u8], width: u32, height: u32) -> io::Result<Vec<u32>> {
    let expected = width as usize * height as usize * 3;
    let mut decoder = jpeg_decoder::Decoder::new(compressed);
    decoder.set_max_decoding_buffer_size(expected);
    decoder
        .read_info()
        .map_err(|_| invalid("Cabeçalho JPEG inválido"))?;
    let valid = decoder.info().is_some_and(|info| {
        u32::from(info.width) == width
            && u32::from(info.height) == height
            && info.pixel_format == jpeg_decoder::PixelFormat::RGB24
    });
    if !valid {
        return Err(invalid("Dimensões ou cores do quadro JPEG inválidas"));
    }
    let rgb = decoder
        .decode()
        .map_err(|_| invalid("Quadro JPEG inválido"))?;
    if rgb.len() != expected {
        return Err(invalid("Tamanho JPEG inválido"));
    }
    Ok(rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|[r, g, b]| u32::from_be_bytes([0, *r, *g, *b]))
        .collect())
}

pub fn write_ack(writer: &mut impl Write, sequence: u32) -> io::Result<()> {
    writer.write_all(&sequence.to_be_bytes())?;
    writer.flush()
}

pub fn read_ack(reader: &mut impl Read, sequence: u32) -> io::Result<()> {
    let mut ack = [0; 4];
    reader.read_exact(&mut ack)?;
    if u32::from_be_bytes(ack) != sequence {
        return Err(invalid("Confirmação de quadro fora de sequência"));
    }
    Ok(())
}

fn frame_bytes(width: u32, height: u32) -> io::Result<usize> {
    match (width as usize).checked_mul(height as usize) {
        Some(pixels @ 1..=MAX_PIXELS) => Ok(pixels * 4),
        _ => Err(invalid("Dimensões do monitor fora do limite do protótipo")),
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
