use std::io::{self, Read, Write};

use lz4_flex::block;

const HEADER_LEN: usize = 16;
const MAX_PIXELS: usize = 4096 * 2160;

#[derive(Debug)]
pub struct Frame {
    pub sequence: u32,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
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
    let compressed = block::compress(bgra);
    for field in [sequence, width, height, compressed.len() as u32] {
        writer.write_all(&field.to_be_bytes())?;
    }
    writer.write_all(&compressed)?;
    writer.flush()
}

pub fn write_heartbeat(writer: &mut impl Write) -> io::Result<()> {
    writer.write_all(&[0; HEADER_LEN])?;
    writer.flush()
}

pub fn read_frame(reader: &mut impl Read) -> io::Result<Option<Frame>> {
    let mut header = [0; HEADER_LEN];
    reader.read_exact(&mut header)?;
    if header == [0; HEADER_LEN] {
        return Ok(None);
    }

    let [sequence, width, height, length] = [0, 4, 8, 12]
        .map(|offset| u32::from_be_bytes(header[offset..offset + 4].try_into().unwrap()));
    let bytes = frame_bytes(width, height)?;
    let length = length as usize;
    if sequence == 0 || length == 0 || length > block::get_maximum_output_size(bytes) {
        return Err(invalid("Cabeçalho de quadro inválido"));
    }

    let mut compressed = vec![0; length];
    reader.read_exact(&mut compressed)?;
    let mut bgra = vec![0; bytes];
    if block::decompress_into(&compressed, &mut bgra).ok() != Some(bytes) {
        return Err(invalid("Quadro LZ4 inválido"));
    }
    let pixels = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| u32::from_le_bytes(*pixel) & 0x00ff_ffff)
        .collect();
    Ok(Some(Frame {
        sequence,
        width: width as usize,
        height: height as usize,
        pixels,
    }))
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
