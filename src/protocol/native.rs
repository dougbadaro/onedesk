use super::{Frame, HEADER_LEN, NATIVE_FLAG, ReceivedFrame, frame_bytes, invalid, payload_header};
use lz4_flex::block;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

const TILE: usize = 64;
const META: usize = 12;
const MAX_EDGE: u32 = 4096;

struct Grid {
    width: usize,
    height: usize,
    columns: usize,
}

impl Grid {
    fn new(width: u32, height: u32) -> io::Result<Self> {
        if width > MAX_EDGE || height > MAX_EDGE {
            return Err(invalid("Resolução acima do limite do modo nativo"));
        }
        frame_bytes(width, height)?;
        Ok(Self {
            width: width as usize,
            height: height as usize,
            columns: (width as usize).div_ceil(TILE),
        })
    }

    fn count(&self) -> usize {
        self.columns * self.height.div_ceil(TILE)
    }

    fn rows(&self, tile: usize) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
        let x = (tile % self.columns) * TILE;
        let y = (tile / self.columns) * TILE;
        let row_bytes = (self.width - x).min(TILE) * 4;
        (y..(y + TILE).min(self.height)).map(move |row| {
            let start = (row * self.width + x) * 4;
            start..start + row_bytes
        })
    }
}

#[derive(Default)]
struct Reference {
    dimensions: (u32, u32),
    sequence: u32,
    pixels: Vec<u8>,
}

impl Reference {
    fn matches(&self, width: u32, height: u32) -> bool {
        self.sequence != 0 && self.dimensions == (width, height)
    }
}

#[derive(Default)]
pub struct NativeEncoder(Reference);

impl NativeEncoder {
    pub(super) fn reference(&self, w: u32, h: u32) -> Option<&[u8]> {
        self.0.matches(w, h).then_some(&self.0.pixels)
    }

    pub fn supports(width: u32, height: u32) -> bool {
        Grid::new(width, height).is_ok()
    }

    pub fn reset(&mut self) {
        self.0.sequence = 0;
    }

    // None means the screen's captured pixels did not change.
    pub fn write(
        &mut self,
        writer: &mut impl Write,
        sequence: u32,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> io::Result<Option<Duration>> {
        let started = Instant::now();
        let grid = Grid::new(width, height)?;
        if sequence == 0 || frame_bytes(width, height)? != pixels.len() {
            return Err(invalid("Dimensões ou sequência do quadro nativo inválidas"));
        }
        let mut patch = Vec::new();
        let base = if self.0.matches(width, height) {
            for tile in 0..grid.count() {
                if grid
                    .rows(tile)
                    .any(|row| pixels[row.clone()] != self.0.pixels[row])
                {
                    patch.extend_from_slice(&(tile as u16).to_be_bytes());
                    for row in grid.rows(tile) {
                        patch.extend_from_slice(&pixels[row]);
                    }
                }
            }
            if patch.is_empty() {
                return Ok(None);
            }
            if patch.len() >= pixels.len() {
                0
            } else {
                self.0.sequence
            }
        } else {
            0
        };
        let raw = if base == 0 { &pixels } else { &patch };
        let compressed = block::compress(raw);
        let mut packet = Vec::with_capacity(HEADER_LEN + META + compressed.len());
        packet.extend_from_slice(&payload_header(
            sequence,
            width,
            height,
            NATIVE_FLAG | ((META + compressed.len()) as u32),
        ));
        packet.extend_from_slice(&base.to_be_bytes());
        packet.extend_from_slice(&crc32fast::hash(&pixels).to_be_bytes());
        packet.extend_from_slice(&(raw.len() as u32).to_be_bytes());
        packet.extend_from_slice(&compressed);

        let preparation = started.elapsed();
        writer.write_all(&packet)?;
        writer.flush()?;
        self.0 = Reference {
            dimensions: (width, height),
            sequence,
            pixels,
        };
        Ok(Some(preparation))
    }
}

#[derive(Default)]
pub struct NativeDecoder {
    reference: Reference,
    #[cfg(windows)]
    pub(super) avc: super::avc::Decoder,
    pub(super) passthrough: bool,
    pub(super) pending: Option<super::AvcPacket>,
    pub(super) rejected: Option<u32>,
}

impl NativeDecoder {
    #[cfg(windows)]
    pub fn prepare_decoder(&mut self, notify: std::sync::Arc<dyn Fn(u8) + Send + Sync>) {
        if let Some((w, h)) = self.desktop() {
            self.avc.prepare(w as u32, h as u32, notify)
        }
    }

    pub fn use_surface(&mut self) {
        self.passthrough = true;
    }
    pub fn take_avc(&mut self) -> Option<super::AvcPacket> {
        self.pending.take()
    }
    pub fn take_rejected(&mut self) -> Option<u32> {
        self.rejected.take()
    }
    pub(super) fn desktop(&self) -> Option<(usize, usize)> {
        let (w, h) = self.reference.dimensions;
        (w != 0 && h != 0).then_some((w as usize, h as usize))
    }
    pub(super) fn reset(&mut self) {
        self.reference.sequence = 0;
    }

    pub(super) fn read(
        &mut self,
        reader: &mut impl Read,
        sequence: u32,
        width: u32,
        height: u32,
        length: usize,
    ) -> io::Result<ReceivedFrame> {
        let grid = Grid::new(width, height)?;
        let bytes = frame_bytes(width, height)?;
        if length <= META || length > META + block::get_maximum_output_size(bytes) {
            return Err(invalid("Tamanho de quadro nativo inválido"));
        }
        let mut metadata = [0; META];
        reader.read_exact(&mut metadata)?;
        let [base, checksum, raw_len] = [0, 4, 8]
            .map(|offset| u32::from_be_bytes(metadata[offset..offset + 4].try_into().unwrap()));
        let raw_len = raw_len as usize;
        if base == 0 {
            if raw_len != bytes {
                return Err(invalid("Imagem nativa inicial incompleta"));
            }
        } else if !self.reference.matches(width, height)
            || self.reference.sequence != base
            || !(3..bytes).contains(&raw_len)
        {
            return Err(invalid("Quadro nativo fora da sequência"));
        }

        let mut encoded = vec![0; length - META];
        reader.read_exact(&mut encoded)?;
        let decoding = Instant::now();
        let raw = block::decompress(&encoded, raw_len)
            .map_err(|_| invalid("Dados LZ4 do quadro nativo inválidos"))?;
        if raw.len() != raw_len {
            return Err(invalid("Tamanho descomprimido do quadro nativo inválido"));
        }
        #[cfg(windows)]
        self.avc.restart();
        let tiles = if base == 0 {
            self.reference.pixels = raw;
            grid.count()
        } else {
            let mut input = raw.as_slice();
            let mut previous = None;
            let mut count = 0;
            while !input.is_empty() {
                let Some((tile, remaining)) = input.split_first_chunk::<2>() else {
                    return Err(invalid("Identificador de região incompleto"));
                };
                let tile = u16::from_be_bytes(*tile) as usize;
                if tile >= grid.count() || previous.is_some_and(|index| index >= tile) {
                    return Err(invalid("Região de imagem nativa inválida"));
                }
                previous = Some(tile);
                input = remaining;
                for row in grid.rows(tile) {
                    let Some((data, remaining)) = input.split_at_checked(row.len()) else {
                        return Err(invalid("Região de imagem nativa incompleta"));
                    };
                    self.reference.pixels[row].copy_from_slice(data);
                    input = remaining;
                }
                count += 1;
            }
            count
        };
        if crc32fast::hash(&self.reference.pixels) != checksum {
            return Err(invalid("A verificação dos pixels do quadro nativo falhou"));
        }
        self.reference.dimensions = (width, height);
        self.reference.sequence = sequence;
        let pixels = self
            .reference
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| u32::from_le_bytes(*pixel) & 0x00ff_ffff)
            .collect();
        Ok(ReceivedFrame {
            avc: false,
            frame: Frame {
                desktop: (grid.width, grid.height),
                sequence,
                width: grid.width,
                height: grid.height,
                pixels,
            },
            native_tiles: Some(tiles),
            native_full: base == 0,
            wire_bytes: HEADER_LEN + length,
            decode_time: decoding.elapsed(),
        })
    }
}
