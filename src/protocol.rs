use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use lz4_flex::block;

const HEADER_LEN: usize = 16;
const MAX_PIXELS: usize = 4096 * 2160;
const JPEG_FLAG: u32 = 1 << 31;
const INTERNET_WIDTH: u32 = 960;
const INTERNET_HEIGHT: u32 = 540;
const MAX_JPEG_BYTES: usize = 512 * 1024;
const MAX_INTERNET_SOURCE_EDGE: u32 = 8192;
const MAX_CAPTURE_ERROR: usize = 512;

#[derive(Debug)]
pub struct Frame {
    pub sequence: u32,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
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
    if sequence == 0
        || width > MAX_INTERNET_SOURCE_EDGE
        || height > MAX_INTERNET_SOURCE_EDGE
        || frame_bytes(width, height)? != bgra.len()
    {
        return Err(invalid("Sequência ou dimensões do quadro inválidas"));
    }
    let (width, height) = (width as usize, height as usize);
    let fitted_width = width.min(INTERNET_WIDTH as usize);
    let fitted_height = height.min(INTERNET_HEIGHT as usize);
    let (out_w, out_h) = if fitted_width * height < fitted_height * width {
        (fitted_width, (height * fitted_width / width).max(1))
    } else {
        ((width * fitted_height / height).max(1), fitted_height)
    };
    let mut rgb = Vec::with_capacity(out_w * out_h * 3);
    for y in 0..out_h {
        let row = y * height / out_h * width;
        for x in 0..out_w {
            let offset = (row + x * width / out_w) * 4;
            rgb.extend_from_slice(&[bgra[offset + 2], bgra[offset + 1], bgra[offset]]);
        }
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 65)
        .encode(
            &rgb,
            out_w as u16,
            out_h as u16,
            jpeg_encoder::ColorType::Rgb,
        )
        .map_err(io::Error::other)?;
    if jpeg.len() > MAX_JPEG_BYTES {
        return Err(invalid("Quadro JPEG excede o limite de tamanho"));
    }
    write_payload(
        writer,
        sequence,
        out_w as u32,
        out_h as u32,
        JPEG_FLAG,
        &jpeg,
    )
}

fn write_payload(
    writer: &mut impl Write,
    sequence: u32,
    width: u32,
    height: u32,
    flags: u32,
    payload: &[u8],
) -> io::Result<()> {
    let mut header = [0; HEADER_LEN];
    let fields = [sequence, width, height, flags | payload.len() as u32];
    for (slot, field) in header.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
        *slot = field.to_be_bytes();
    }
    writer.write_all(&header)?;
    writer.write_all(payload)?;
    writer.flush()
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
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match read_frame(reader) {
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
    let pixels = if jpeg {
        decode_jpeg(&compressed, width, height)?
    } else {
        decode_lz4(&compressed, bytes)?
    };
    Ok(Some(Frame {
        sequence,
        width: width as usize,
        height: height as usize,
        pixels,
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
