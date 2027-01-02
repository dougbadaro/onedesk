use super::{Frame, HEADER_LEN, NATIVE_FLAG, ReceivedFrame, frame_bytes, invalid, payload_header};
use lz4_flex::block;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

const TILE: usize = 64;
const META: usize = 12;
const FINE: u16 = 0x4000;
const COPY: u16 = 0x8000;
const MOTION: u16 = 0xffff;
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

    // Signed offsets refer to the previous complete frame, never to another
    // destination in this patch. Validate both axes, including partial edge tiles.
    fn offset(&self, tile: usize, (dx, dy): (i16, i16)) -> Option<isize> {
        let x = tile % self.columns * TILE;
        let y = tile / self.columns * TILE;
        let sx = x.checked_add_signed(dx as isize)?;
        let sy = y.checked_add_signed(dy as isize)?;
        if sx + (self.width - x).min(TILE) > self.width
            || sy + (self.height - y).min(TILE) > self.height
        {
            return None;
        }
        Some((dy as isize * self.width as isize + dx as isize) * 4)
    }

    fn identical(&self, tile: usize, shift: isize, old: &[u8], new: &[u8]) -> bool {
        self.rows(tile).all(|r| {
            let start = r.start.wrapping_add_signed(shift);
            new[r.clone()] == old[start..start + r.len()]
        })
    }

    // Find a distinctive horizontal edge inside a changed tile. Search only
    // a bounded neighbourhood, then verify every pixel before encoding a copy.
    fn motion(
        &self,
        tile: usize,
        old: &[u8],
        new: &[u8],
        budget: &mut usize,
    ) -> Option<(i16, i16)> {
        if *budget == 0 {
            return None;
        }
        let x = tile % self.columns * TILE;
        let y = tile / self.columns * TILE;
        if x + TILE > self.width || y + TILE > self.height {
            return None;
        }
        if self.identical(tile, 0, old, new) {
            return None;
        }
        for row in (4..TILE).step_by(8) {
            let pos = ((y + row) * self.width + x) * 4;
            let Some(col) = (0..TILE - 4).find(|c| {
                let a = pos + c * 4;
                new[a..a + 4] != new[a + 4..a + 8] && new[a..a + 16] != old[a..a + 16]
            }) else {
                continue;
            };
            *budget -= 1;
            let anchor = &new[pos + col * 4..pos + col * 4 + 16];
            let mut attempts = 16;
            for sy in y.saturating_sub(128)..=(y + 128).min(self.height - TILE) {
                for sx in x.saturating_sub(160)..=(x + 160).min(self.width - TILE) {
                    let i = ((sy + row) * self.width + sx + col) * 4;
                    if &old[i..i + 16] != anchor {
                        continue;
                    }
                    let mv = (sx as i16 - x as i16, sy as i16 - y as i16);
                    if self.identical(tile, self.offset(tile, mv)?, old, new) {
                        return Some(mv);
                    }
                    attempts -= 1;
                    if attempts == 0 {
                        return None;
                    }
                }
            }
            break;
        }
        None
    }

    fn bounds(&self, tile: usize) -> [u32; 4] {
        let x = tile % self.columns * TILE;
        let y = tile / self.columns * TILE;
        [
            x as u32,
            y as u32,
            (x + TILE).min(self.width) as u32,
            (y + TILE).min(self.height) as u32,
        ]
    }

    fn subrows(
        &self,
        tile: usize,
        sub: usize,
    ) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
        let x = tile % self.columns * TILE + sub % 4 * 16;
        let y = tile / self.columns * TILE + sub / 4 * 16;
        let len = self.width.saturating_sub(x).min(16) * 4;
        (y..(y + 16).min(self.height))
            .filter(move |_| len > 0)
            .map(move |row| {
                let i = (row * self.width + x) * 4;
                i..i + len
            })
    }

    // A mixed edge tile often contains stationary wallpaper, moved text and
    // newly exposed pixels. Only send the 16x16 cells that cannot be reused.
    fn fine(
        &self,
        tile: usize,
        offset: Option<isize>,
        old: &[u8],
        new: &[u8],
        out: &mut Vec<u8>,
    ) -> bool {
        let mut literal = 0u16;
        let mut copied = 0u16;
        for sub in 0..16 {
            if self.subrows(tile, sub).all(|r| new[r.clone()] == old[r]) {
                continue;
            }
            if let Some(shift) = offset
                && self.subrows(tile, sub).all(|r| {
                    let i = r.start.wrapping_add_signed(shift);
                    old[i..i + r.len()] == new[r]
                })
            {
                copied |= 1 << sub;
            } else {
                literal |= 1 << sub;
            }
        }
        if literal == u16::MAX {
            return false;
        }
        for word in [tile as u16 | FINE, literal, copied] {
            out.extend_from_slice(&word.to_be_bytes());
        }
        for sub in 0..16 {
            if literal & (1 << sub) != 0 {
                for r in self.subrows(tile, sub) {
                    out.extend_from_slice(&new[r]);
                }
            }
        }
        true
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
pub struct NativeEncoder(
    Reference,
    bool,
    bool,
    pub(super) Option<(u16, u16)>,
    Option<(u16, u16)>,
);

impl NativeEncoder {
    pub(super) fn set_fine(&mut self, enabled: bool) {
        self.2 = enabled;
    }
    pub(super) fn set_copy_tiles(&mut self, enabled: bool) {
        self.1 = enabled;
    }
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
            let mut motion = None;
            if self.1 {
                // A drag can move farther than the bounded motion search during a
                // network stall. Treat cursor displacement only as a hint, then
                // verify every copied tile against the actual previous pixels.
                if let Some(((ax, ay), (bx, by))) = self.4.zip(self.3) {
                    let dx = ((ax as i64 - bx as i64) * width as i64 / 65536) as i16;
                    let dy = ((ay as i64 - by as i64) * height as i64 / 65536) as i16;
                    let cx = (bx as usize * grid.width / 65536) / TILE;
                    let cy = (by as usize * grid.height / 65536) / TILE;
                    'hint: for row in cy.saturating_sub(1)..=(cy + 4).min((grid.height - 1) / TILE)
                    {
                        for col in cx.saturating_sub(3)..=(cx + 3).min(grid.columns - 1) {
                            let tile = row * grid.columns + col;
                            if grid.identical(tile, 0, &self.0.pixels, &pixels) {
                                continue;
                            }
                            for vx in [dx, dx - 1, dx + 1] {
                                for vy in [dy, dy - 1, dy + 1] {
                                    if let Some(offset) = grid.offset(tile, (vx, vy))
                                        && grid.identical(tile, offset, &self.0.pixels, &pixels)
                                    {
                                        motion = Some((vx, vy));
                                        break 'hint;
                                    }
                                }
                            }
                        }
                    }
                }
                let mut budget = 6;
                // Sample from the interior first. The top row of a moved window
                // often mixes the stationary background and the moving title bar.
                for index in 0..grid.count() {
                    if motion.is_some() {
                        break;
                    }
                    let row = (grid.count() / 2 / grid.columns + index / grid.columns)
                        % (grid.count() / grid.columns);
                    let tile = row * grid.columns + (grid.columns / 2 + index) % grid.columns;
                    if let Some((dx, dy)) = grid.motion(tile, &self.0.pixels, &pixels, &mut budget)
                    {
                        motion = Some((dx, dy));
                        break;
                    }
                    if budget == 0 {
                        break;
                    }
                }
            }
            if let Some((dx, dy)) = motion {
                patch.extend_from_slice(&MOTION.to_be_bytes());
                patch.extend_from_slice(&dx.to_be_bytes());
                patch.extend_from_slice(&dy.to_be_bytes());
            }
            for tile in 0..grid.count() {
                if grid
                    .rows(tile)
                    .any(|row| pixels[row.clone()] != self.0.pixels[row])
                {
                    if let Some(mv) = motion
                        && let Some(offset) = grid.offset(tile, mv)
                        && grid.identical(tile, offset, &self.0.pixels, &pixels)
                    {
                        patch.extend_from_slice(&(COPY | tile as u16).to_be_bytes());
                        continue;
                    }
                    if self.2
                        && grid.fine(
                            tile,
                            motion.and_then(|m| grid.offset(tile, m)),
                            &self.0.pixels,
                            &pixels,
                            &mut patch,
                        )
                    {
                        continue;
                    }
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
        self.4 = self.3;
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
        let mut changed = [width, height, 0, 0];
        let mut moved = [width, height, 0, 0];
        let mut movement = None;
        let mut area = 0;
        let expand = |b: &mut [u32; 4], r: [u32; 4]| {
            b[0] = b[0].min(r[0]);
            b[1] = b[1].min(r[1]);
            b[2] = b[2].max(r[2]);
            b[3] = b[3].max(r[3]);
        };
        let tiles = if base == 0 {
            self.reference.pixels = raw;
            grid.count()
        } else {
            let mut input = raw.as_slice();
            let source = if input.starts_with(&MOTION.to_be_bytes()) {
                let Some(([a, b, c, d], rest)) = input[2..].split_first_chunk::<4>() else {
                    return Err(invalid("Deslocamento incompleto"));
                };
                input = rest;
                if input.is_empty() {
                    return Err(invalid("Deslocamento vazio"));
                }
                Some((
                    (i16::from_be_bytes([*a, *b]), i16::from_be_bytes([*c, *d])),
                    self.reference.pixels.clone(),
                ))
            } else {
                None
            };
            let mut previous = None;
            let mut count = 0;
            while !input.is_empty() {
                let Some((tile, remaining)) = input.split_first_chunk::<2>() else {
                    return Err(invalid("Identificador de região incompleto"));
                };
                let tag = u16::from_be_bytes(*tile);
                let tile = (tag & !(COPY | FINE)) as usize;
                if tile >= grid.count() || previous.is_some_and(|index| index >= tile) {
                    return Err(invalid("Região de imagem nativa inválida"));
                }
                previous = Some(tile);
                input = remaining;
                let bounds = grid.bounds(tile);
                expand(&mut changed, bounds);
                if tag & FINE != 0 {
                    let Some(([a, b, c, d], rest)) = input.split_first_chunk::<4>() else {
                        return Err(invalid("Máscara ausente"));
                    };
                    let literal = u16::from_be_bytes([*a, *b]);
                    let copied = u16::from_be_bytes([*c, *d]);
                    if tag & COPY != 0 || literal & copied != 0 || literal | copied == 0 {
                        return Err(invalid("Máscara inválida"));
                    }
                    input = rest;
                    for sub in 0..16 {
                        let bit = 1 << sub;
                        if (copied | literal) & bit == 0 {
                            continue;
                        }
                        let mut rows = grid.subrows(tile, sub).peekable();
                        if rows.peek().is_none() {
                            return Err(invalid("Bloco fora da imagem"));
                        }
                        if copied & bit != 0 {
                            let Some((mv, old)) = &source else {
                                return Err(invalid("Sem referência"));
                            };
                            let shift = grid
                                .offset(tile, *mv)
                                .ok_or_else(|| invalid("Origem inválida"))?;
                            for row in rows {
                                let i = row.start.wrapping_add_signed(shift);
                                self.reference.pixels[row.clone()]
                                    .copy_from_slice(&old[i..i + row.len()]);
                            }
                        } else {
                            for row in rows {
                                let Some((data, rest)) = input.split_at_checked(row.len()) else {
                                    return Err(invalid("Bloco incompleto"));
                                };
                                self.reference.pixels[row].copy_from_slice(data);
                                input = rest;
                            }
                        }
                    }
                    count += 1;
                    continue;
                }
                if tag & COPY != 0 {
                    let Some((mv, old)) = &source else {
                        return Err(invalid("Deslocamento ausente"));
                    };
                    expand(&mut moved, bounds);
                    movement = Some(*mv);
                    area += (bounds[2] - bounds[0]) * (bounds[3] - bounds[1]);
                    let offset = grid
                        .offset(tile, *mv)
                        .ok_or_else(|| invalid("Origem fora da tela"))?;
                    for row in grid.rows(tile) {
                        let start = row.start.wrapping_add_signed(offset);
                        self.reference.pixels[row.clone()]
                            .copy_from_slice(&old[start..start + row.len()]);
                    }
                    count += 1;
                    continue;
                }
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
        let moved = movement
            .filter(|_| area >= 4 * 4096 && area == (moved[2] - moved[0]) * (moved[3] - moved[1]))
            .map(|(x, y)| (moved, -x, -y));
        Ok(ReceivedFrame {
            damage: (base != 0).then_some(super::Damage {
                base,
                bounds: changed,
                moved,
            }),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::read_viewer_frame;

    #[test]
    fn moving_window_preserves_every_pixel_and_reduces_bytes() {
        let (w, h) = (1366usize, 768usize);
        let image = |x: usize, y: usize| {
            // Detailed stationary background exercises mixed and newly exposed tiles.
            let mut pixels = vec![0; w * h * 4];
            for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                pixel.copy_from_slice(&(i as u32).wrapping_mul(2654435761).to_le_bytes());
            }
            let mut seed = 12345u32;
            for j in y..y + 512 {
                for i in x..x + 896 {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let idx = (j * w + i) * 4;
                    pixels[idx..idx + 4].copy_from_slice(&seed.to_le_bytes());
                }
            }
            pixels
        };
        let mut normal = NativeEncoder::default();
        let mut moves = NativeEncoder::default();
        moves.set_copy_tiles(true);
        let mut fine = NativeEncoder::default();
        fine.set_copy_tiles(true);
        fine.set_fine(true);
        let mut decoded = NativeDecoder::default();
        let mut decoder = NativeDecoder::default();
        for (seq, x, y) in [(1, 171, 119), (2, 197, 136), (3, 169, 105), (4, 470, 256)] {
            let mut old = vec![];
            let mut new = vec![];
            let pixels = image(x, y);
            normal
                .write(&mut old, seq, w as u32, h as u32, pixels.clone())
                .unwrap();
            moves
                .write(&mut new, seq, w as u32, h as u32, pixels.clone())
                .unwrap();
            let received = read_viewer_frame(&mut new.as_slice(), &mut decoder)
                .unwrap()
                .unwrap();
            assert_eq!(received.frame.sequence, seq);
            assert!(decoder.reference.pixels == pixels);
            fine.3 = Some((
                ((x + 100) * 65536 / w) as u16,
                ((y + 30) * 65536 / h) as u16,
            ));
            let mut wire = vec![];
            fine.write(&mut wire, seq, w as u32, h as u32, pixels.clone())
                .unwrap();
            read_viewer_frame(&mut wire.as_slice(), &mut decoded)
                .unwrap()
                .unwrap();
            assert!(decoded.reference.pixels == pixels);
            if seq == 4 {
                assert!(wire.len() < new.len());
            }
            if seq == 2 || seq == 3 {
                println!("fine {seq}: {} -> {} bytes", new.len(), wire.len());
                assert!(wire.len() < new.len());
                println!("drag {seq}: {} -> {} bytes", old.len(), new.len());
                assert!(new.len() * 2 < old.len());
            } else {
                assert_eq!(old, new);
            }
        }
    }

    #[test]
    fn moved_edge_tiles_cannot_cross_frame_boundaries() {
        let grid = Grid::new(1366, 768).unwrap();
        assert!(grid.offset(0, (-1, 0)).is_none());
        assert!(grid.offset(0, (0, -1)).is_none());
        assert!(grid.offset(grid.count() - 1, (1, 0)).is_none());
        assert!(grid.offset(grid.count() - 1, (0, 1)).is_none());
        assert!(grid.offset(1, (i16::MAX, i16::MIN)).is_none());
        assert!(grid.offset(grid.count() - 1, (-5, -1)).is_some());
    }
}
