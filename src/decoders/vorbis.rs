use crate::{
    decoders::{
        AudioRes,
        bitreader::LSBBitReader,
        float32_unpack,
        huffman::{HuffmanTable, decode_huffman_scalar},
        ilog, lookup1_values,
    },
    error::{AudioError, CoreError, Error},
};
use alloc::sync::Arc;
use alloc::{format, vec, vec::Vec};
use hashbrown::HashMap;
use log::debug;

pub struct VorbisCodebook {
    pub dimensions: u16,
    pub entries: u32,
    pub huffman: Option<Arc<HuffmanTable<u32>>>,
    pub lookup_type: u8,
    pub vq_lookup: Option<VqLookup>,
    pub vq_flat: Vec<f32>,
    pub lookup_values: u32,
    pub lut: LsbLut,
}

const LUT_BITS: u8 = 11;

pub struct LsbLut {
    bits: u8,
    table: Vec<u32>,
}

impl LsbLut {
    fn build(entries: &[(u32, u8, u32)]) -> Self {
        let max_len = entries.iter().map(|e| e.1).max().unwrap_or(0);
        let bits = max_len.min(LUT_BITS);
        if bits == 0 {
            return Self {
                bits: 0,
                table: Vec::new(),
            };
        }
        let mut table = vec![0u32; 1usize << bits];
        for &(code, len, value) in entries {
            if len > bits {
                continue;
            }
            let rev = (code.reverse_bits() >> (32 - len as u32)) as usize;
            let packed = (value << 6) | len as u32;
            let step = 1usize << len;
            let mut idx = rev;
            while idx < table.len() {
                table[idx] = packed;
                idx += step;
            }
        }
        Self { bits, table }
    }
}

#[derive(Debug, Clone)]
pub struct VqLookup {
    pub min_value: f32,
    pub delta_value: f32,
    pub sequence_p: bool,
    pub multiplicands: Vec<u32>,
}

fn decode_codebook(reader: &mut LSBBitReader) -> Result<VorbisCodebook, CoreError> {
    let sync = reader.read_bits(24)?;
    if sync != 0x564342 {
        return Err(CoreError::InvalidHuffmanTable("bad codebook sync".into()));
    }

    let dimensions = reader.read_bits(16)? as u16;
    let entries_count = reader.read_bits(24)? as u32;
    let ordered = reader.read_bits(1)? == 1;

    let mut lengths: Vec<Option<u8>> = vec![None; entries_count as usize];

    if ordered {
        let mut current_length = (reader.read_bits(5)? as u8) + 1;
        let mut current_entry: u32 = 0;
        while current_entry < entries_count {
            let bits = ilog(entries_count - current_entry);
            let number = reader.read_bits(bits as u8)? as u32;
            for i in current_entry..(current_entry + number) {
                lengths[i as usize] = Some(current_length);
            }
            current_entry += number;
            current_length += 1;
        }
    } else {
        let sparse = reader.read_bits(1)? == 1;
        for slot in lengths.iter_mut() {
            if sparse {
                if reader.read_bits(1)? == 1 {
                    *slot = Some((reader.read_bits(5)? as u8) + 1);
                }
            } else {
                *slot = Some((reader.read_bits(5)? as u8) + 1);
            }
        }
    }

    let codeword_entries = assign_codewords(&lengths)?;
    let lut = LsbLut::build(&codeword_entries);
    let huffman = if codeword_entries.is_empty() {
        None
    } else {
        Some(Arc::new(HuffmanTable::from_codes(&codeword_entries)?))
    };

    let lookup_type = reader.read_bits(4)? as u8;
    let vq_lookup = match lookup_type {
        0 => None,
        1 | 2 => {
            let min_value = float32_unpack(reader.read_bits(32)? as u32);
            let delta_value = float32_unpack(reader.read_bits(32)? as u32);
            let value_bits = (reader.read_bits(4)? as u8) + 1;
            let sequence_p = reader.read_bits(1)? == 1;

            let lookup_values = if lookup_type == 1 {
                lookup1_values(entries_count, dimensions)
            } else {
                entries_count * dimensions as u32
            };

            let mut multiplicands = Vec::with_capacity(lookup_values as usize);
            for _ in 0..lookup_values {
                multiplicands.push(reader.read_bits(value_bits)? as u32);
            }

            Some(VqLookup {
                min_value,
                delta_value,
                sequence_p,
                multiplicands,
            })
        }
        _ => return Err(CoreError::InvalidHuffmanTable("bad lookup_type".into())),
    };

    let lookup_values = if lookup_type == 1 {
        lookup1_values(entries_count, dimensions)
    } else {
        0
    };
    let cb = VorbisCodebook {
        dimensions,
        entries: entries_count,
        huffman,
        lookup_type,
        vq_lookup,
        vq_flat: Vec::new(),
        lookup_values,
        lut,
    };
    Ok(cb)
}

const VQ_FLAT_MAX: usize = 1 << 22;

impl VorbisCodebook {
    fn build_vq_flat(&mut self) {
        let dims = self.dimensions as usize;
        let total = self.entries as usize * dims;
        let Some(vq) = self.vq_lookup.as_ref() else {
            return;
        };
        if dims == 0 || total == 0 || total > VQ_FLAT_MAX {
            return;
        }
        let mut flat = vec![0f32; total];
        if self.lookup_type == 1 {
            let lv = self.lookup_values as usize;
            let mut digits = vec![0usize; dims];
            for row in flat.chunks_exact_mut(dims) {
                let mut last = 0f32;
                for (v, &d) in row.iter_mut().zip(digits.iter()) {
                    *v = vq.multiplicands[d] as f32 * vq.delta_value + vq.min_value + last;
                    if vq.sequence_p {
                        last = *v;
                    }
                }
                for d in digits.iter_mut() {
                    *d += 1;
                    if *d < lv {
                        break;
                    }
                    *d = 0;
                }
            }
        } else {
            for (row, mult) in flat
                .chunks_exact_mut(dims)
                .zip(vq.multiplicands.chunks_exact(dims))
            {
                let mut last = 0f32;
                for (v, &m) in row.iter_mut().zip(mult) {
                    *v = m as f32 * vq.delta_value + vq.min_value + last;
                    if vq.sequence_p {
                        last = *v;
                    }
                }
            }
        }
        self.vq_flat = flat;
    }

    fn fill_vq(&self, entry: u32, out: &mut [f32]) {
        let vq = self.vq_lookup.as_ref().unwrap();
        let dims = self.dimensions as usize;
        let mut last = 0f32;
        if self.lookup_type == 1 {
            let lookup_values = self.lookup_values;
            let mut divisor = 1u32;
            for v in out.iter_mut().take(dims) {
                let off = (entry / divisor) % lookup_values;
                *v = vq.multiplicands[off as usize] as f32 * vq.delta_value + vq.min_value + last;
                if vq.sequence_p {
                    last = *v;
                }
                divisor = divisor.saturating_mul(lookup_values);
            }
        } else {
            let base = entry as usize * dims;
            for (i, v) in out.iter_mut().take(dims).enumerate() {
                *v = vq.multiplicands[base + i] as f32 * vq.delta_value + vq.min_value + last;
                if vq.sequence_p {
                    last = *v;
                }
            }
        }
    }

    #[inline(always)]
    fn decode_entry(&self, reader: &mut LSBBitReader) -> Result<u32, CoreError> {
        if self.lut.bits != 0 {
            let peek = reader.peek_bits_nonzero(self.lut.bits) as usize;
            let e = self.lut.table[peek];
            let len = (e & 63) as u8;
            if len != 0 {
                reader.consume_bits_fast(len);
                return Ok(e >> 6);
            }
        }
        self.decode_entry_slow(reader)
    }

    #[cold]
    #[inline(never)]
    fn decode_entry_slow(&self, reader: &mut LSBBitReader) -> Result<u32, CoreError> {
        let huffman = self.huffman.as_ref().ok_or_else(|| {
            CoreError::InvalidHuffmanTable("codebook has no huffman table".into())
        })?;
        decode_huffman_scalar(reader, huffman)
    }
}

fn assign_codewords(lengths: &[Option<u8>]) -> Result<Vec<(u32, u8, u32)>, CoreError> {
    let mut entries = Vec::new();
    let mut available = [0u32; 33];
    let mut first = true;

    for (i, len) in lengths.iter().enumerate() {
        let Some(len) = *len else { continue };
        let len = len as usize;

        if first {
            first = false;
            entries.push((0, len as u8, i as u32));
            for (j, avail) in available.iter_mut().enumerate().take(len + 1).skip(1) {
                *avail = 1u32 << (32 - j);
            }
            continue;
        }

        let mut z = len;
        while z > 0 && available[z] == 0 {
            z -= 1;
        }
        if z == 0 {
            return Err(CoreError::InvalidHuffmanTable(
                "vorbis codebook: overspecified tree".into(),
            ));
        }
        let res = available[z];
        available[z] = 0;
        entries.push((res >> (32 - len), len as u8, i as u32));
        for (y, avail) in available.iter_mut().enumerate().take(len + 1).skip(z + 1) {
            *avail = res + (1u32 << (32 - y));
        }
    }
    Ok(entries)
}

#[derive(Debug)]
pub struct VorbisMode {
    pub block_flag: bool,
    pub mapping: u8,
}

fn window_bounds(
    n: u32,
    blocksize_0: u32,
    block_flag: bool,
    previous_long: bool,
    next_long: bool,
) -> (usize, usize, usize, usize) {
    let n = n as i64;
    let center = n / 2;
    let half_short = blocksize_0 as i64 / 4;

    let (left_begin, left_end) = if !block_flag || previous_long {
        (0, center)
    } else {
        (center / 2 - half_short, center / 2 + half_short)
    };

    let (right_begin, right_end) = if !block_flag || next_long {
        (center, n)
    } else {
        (n - center / 2 - half_short, n - center / 2 + half_short)
    };

    (
        left_begin as usize,
        left_end as usize,
        right_begin as usize,
        right_end as usize,
    )
}

fn vorbis_window(
    n: usize,
    left_begin: usize,
    left_end: usize,
    right_begin: usize,
    right_end: usize,
) -> Vec<f32> {
    use core::f32::consts::FRAC_PI_2;
    let mut window = vec![0f32; n];

    let left_len = (left_end - left_begin) as f32;
    for (i, window) in window
        .iter_mut()
        .enumerate()
        .take(left_end)
        .skip(left_begin)
    {
        let x = (i - left_begin) as f32 + 0.5;
        let s = (FRAC_PI_2 * (x / left_len)).sin();
        *window = (FRAC_PI_2 * s * s).sin();
    }

    for slot in &mut window[left_end..right_begin] {
        *slot = 1.0;
    }

    let right_len = (right_end - right_begin) as f32;
    for (i, window) in window
        .iter_mut()
        .enumerate()
        .take(right_end)
        .skip(right_begin)
    {
        let x = (right_end - i) as f32 - 0.5;
        let s = (FRAC_PI_2 * (x / right_len)).sin();
        *window = (FRAC_PI_2 * s * s).sin();
    }

    window
}

#[derive(Debug)]
pub struct CouplingStep {
    pub magnitude: u8,
    pub angle: u8,
}

#[derive(Debug)]
pub struct Submap {
    pub floor: u8,
    pub residue: u8,
}

#[derive(Debug)]
pub struct VorbisMapping {
    pub coupling: Vec<CouplingStep>,
    pub mux: Vec<u8>,
    pub submaps: Vec<Submap>,
}

fn decode_mapping(
    reader: &mut LSBBitReader,
    channels: u8,
    floor_count: usize,
    residue_count: usize,
) -> Result<VorbisMapping, CoreError> {
    let has_submaps = reader.read_bits(1)? == 1;
    let submap_count = if has_submaps {
        (reader.read_bits(4)? as u32) + 1
    } else {
        1
    };

    let has_coupling = reader.read_bits(1)? == 1;
    let mut coupling = Vec::new();
    if has_coupling {
        let coupling_steps = (reader.read_bits(8)? as u32) + 1;
        let channel_bits = ilog((channels as u32).saturating_sub(1)) as u8;
        for _ in 0..coupling_steps {
            let magnitude = reader.read_bits(channel_bits)? as u8;
            let angle = reader.read_bits(channel_bits)? as u8;
            if magnitude == angle || magnitude >= channels || angle >= channels {
                return Err(CoreError::InvalidHuffmanTable(
                    "mapping: bad coupling channel pair".into(),
                ));
            }
            coupling.push(CouplingStep { magnitude, angle });
        }
    }

    let reserved = reader.read_bits(2)?;
    if reserved != 0 {
        return Err(CoreError::InvalidHuffmanTable(
            "mapping: reserved bits nonzero".into(),
        ));
    }

    let mut mux = vec![0u8; channels as usize];
    if submap_count > 1 {
        for ch in mux.iter_mut() {
            *ch = reader.read_bits(4)? as u8;
            if *ch as u32 >= submap_count {
                return Err(CoreError::InvalidHuffmanTable(
                    "mapping: mux index out of range".into(),
                ));
            }
        }
    }

    let mut submaps = Vec::with_capacity(submap_count as usize);
    for _ in 0..submap_count {
        let _unused = reader.read_bits(8)?;
        let floor = reader.read_bits(8)? as u8;
        let residue = reader.read_bits(8)? as u8;
        if floor as usize >= floor_count || residue as usize >= residue_count {
            return Err(CoreError::InvalidHuffmanTable(
                "mapping: floor/residue index out of range".into(),
            ));
        }
        submaps.push(Submap { floor, residue });
    }

    Ok(VorbisMapping {
        coupling,
        mux,
        submaps,
    })
}

#[derive(Debug)]
pub struct VorbisResidue {
    pub residue_type: u16,
    pub begin: u32,
    pub end: u32,
    pub partition_size: u32,
    pub classifications: u32,
    pub classbook: u8,
    pub books: Vec<[Option<u8>; 8]>,
}

fn decode_residue(
    reader: &mut LSBBitReader,
    residue_type: u16,
    codebook_count: usize,
) -> Result<VorbisResidue, CoreError> {
    if residue_type > 2 {
        return Err(CoreError::InvalidHuffmanTable("bad residue type".into()));
    }

    let begin = reader.read_bits(24)? as u32;
    let end = reader.read_bits(24)? as u32;
    let partition_size = (reader.read_bits(24)? as u32) + 1;
    let classifications = (reader.read_bits(6)? as u32) + 1;
    let classbook = reader.read_bits(8)? as u8;

    if classbook as usize >= codebook_count {
        return Err(CoreError::InvalidHuffmanTable(
            "residue: classbook index out of range".into(),
        ));
    }

    let mut cascade = Vec::with_capacity(classifications as usize);
    for _ in 0..classifications {
        let low_bits = reader.read_bits(3)? as u8;
        let bitflag = reader.read_bits(1)? == 1;
        let high_bits = if bitflag {
            reader.read_bits(5)? as u8
        } else {
            0
        };
        cascade.push(high_bits * 8 + low_bits);
    }

    let mut books = Vec::with_capacity(classifications as usize);
    for &bits in &cascade {
        let mut row: [Option<u8>; 8] = [None; 8];
        for (j, slot) in row.iter_mut().enumerate() {
            if bits & (1 << j) != 0 {
                let book = reader.read_bits(8)? as u8;
                if book as usize >= codebook_count {
                    return Err(CoreError::InvalidHuffmanTable(
                        "residue: book index out of range".into(),
                    ));
                }
                *slot = Some(book);
            }
        }
        books.push(row);
    }

    Ok(VorbisResidue {
        residue_type,
        begin,
        end,
        partition_size,
        classifications,
        classbook,
        books,
    })
}

#[derive(Debug)]
pub struct Floor0 {
    pub order: u8,
    pub amplitude_bits: u8,
    pub book_list: Vec<u8>,
}

#[derive(Debug)]
pub struct Floor1Class {
    pub dimension: u8,
    pub subclass_bits: u8,
    pub masterbook: Option<u8>,
    pub subclass_books: Vec<i16>,
}

#[derive(Debug)]
pub struct Floor1 {
    pub partition_class_list: Vec<u8>,
    pub classes: Vec<Floor1Class>,
    pub multiplier: u8,
    pub x_list: Vec<u32>,
    pub neighbors: Vec<(Option<usize>, Option<usize>)>,
    pub sorted: Vec<usize>,
}

#[derive(Debug)]
pub enum VorbisFloor {
    Floor0(Floor0),
    Floor1(Floor1),
}

pub enum FloorCurve {
    Floor0(Vec<f32>),
    Floor1,
}

fn decode_floor0(
    reader: &mut LSBBitReader,
    codebook_count: usize,
) -> Result<VorbisFloor, CoreError> {
    let order = reader.read_bits(8)? as u8;
    reader.read_bits(32)?;
    let amplitude_bits = reader.read_bits(6)? as u8;
    reader.read_bits(8)?;
    let number_of_books = (reader.read_bits(4)? as u32) + 1;

    let mut book_list = Vec::with_capacity(number_of_books as usize);
    for _ in 0..number_of_books {
        let book = reader.read_bits(8)? as u8;
        if book as usize >= codebook_count {
            return Err(CoreError::InvalidHuffmanTable(
                "floor0: book index out of range".into(),
            ));
        }
        book_list.push(book);
    }

    Ok(VorbisFloor::Floor0(Floor0 {
        order,
        amplitude_bits,
        book_list,
    }))
}

fn decode_floor1(
    reader: &mut LSBBitReader,
    codebook_count: usize,
) -> Result<VorbisFloor, CoreError> {
    let partitions = reader.read_bits(5)? as usize;

    let mut partition_class_list = Vec::with_capacity(partitions);
    let mut maximum_class: i32 = -1;
    for _ in 0..partitions {
        let class_num = reader.read_bits(4)? as u8;
        if class_num as i32 > maximum_class {
            maximum_class = class_num as i32;
        }
        partition_class_list.push(class_num);
    }

    let class_count = (maximum_class + 1).max(0) as usize;
    let mut classes = Vec::with_capacity(class_count);
    for _ in 0..class_count {
        let dimension = (reader.read_bits(3)? as u8) + 1;
        let subclass_bits = reader.read_bits(2)? as u8;

        let masterbook = if subclass_bits != 0 {
            let book = reader.read_bits(8)? as u8;
            if book as usize >= codebook_count {
                return Err(CoreError::InvalidHuffmanTable(
                    "floor1: masterbook index out of range".into(),
                ));
            }
            Some(book)
        } else {
            None
        };

        let subclass_count = 1usize << subclass_bits;
        let mut subclass_books = Vec::with_capacity(subclass_count);
        for _ in 0..subclass_count {
            let raw = reader.read_bits(8)? as i16;
            let book = raw - 1;
            if book >= 0 && book as usize >= codebook_count {
                return Err(CoreError::InvalidHuffmanTable(
                    "floor1: subclass book index out of range".into(),
                ));
            }
            subclass_books.push(book);
        }

        classes.push(Floor1Class {
            dimension,
            subclass_bits,
            masterbook,
            subclass_books,
        });
    }

    for &c in &partition_class_list {
        if c as usize >= classes.len() {
            return Err(CoreError::InvalidHuffmanTable(
                "floor1: partition class out of range".into(),
            ));
        }
    }

    let multiplier = (reader.read_bits(2)? as u8) + 1;
    let rangebits = reader.read_bits(4)? as u8;

    let mut x_list = vec![0u32, 1u32 << rangebits];
    for &class_num in &partition_class_list {
        let dim = classes[class_num as usize].dimension;
        for _ in 0..dim {
            x_list.push(reader.read_bits(rangebits)? as u32);
        }
    }

    let neighbors = (0..x_list.len())
        .map(|i| {
            if i < 2 {
                (None, None)
            } else {
                (low_neighbor(&x_list, i), high_neighbor(&x_list, i))
            }
        })
        .collect();
    let mut sorted: Vec<usize> = (0..x_list.len()).collect();
    sorted.sort_by_key(|&i| x_list[i]);

    Ok(VorbisFloor::Floor1(Floor1 {
        partition_class_list,
        classes,
        multiplier,
        x_list,
        neighbors,
        sorted,
    }))
}

fn render_point(x0: i32, y0: i32, x1: i32, y1: i32, x: i32) -> i32 {
    let dy = y1 - y0;
    let adx = x1 - x0;
    let ady = dy.abs();
    let err = ady * (x - x0);
    let off = err / adx;
    if dy < 0 { y0 - off } else { y0 + off }
}

fn low_neighbor(x_list: &[u32], x: usize) -> Option<usize> {
    let mut n = None;
    for i in 0..x {
        if x_list[i] < x_list[x] && (n.is_none() || x_list[i] > x_list[n.unwrap()]) {
            n = Some(i);
        }
    }
    n
}

fn high_neighbor(x_list: &[u32], x: usize) -> Option<usize> {
    let mut n = None;
    for i in 0..x {
        if x_list[i] > x_list[x] && (n.is_none() || x_list[i] < x_list[n.unwrap()]) {
            n = Some(i);
        }
    }
    n
}

#[derive(Default)]
pub struct Floor1Scratch {
    final_y: Vec<i32>,
    step2_flag: Vec<bool>,
    points: Vec<(i32, i32)>,
}

fn apply_floor1_curve(
    floor1: &Floor1,
    raw_y: &[u64],
    range: i32,
    out: &mut [f32],
    scratch: &mut Floor1Scratch,
) -> Result<(), CoreError> {
    let n = out.len();
    let count = floor1.x_list.len();

    scratch.final_y.clear();
    scratch.final_y.resize(count, 0);
    scratch.step2_flag.clear();
    scratch.step2_flag.resize(count, false);

    scratch.final_y[0] = raw_y[0] as i32;
    scratch.final_y[1] = raw_y[1] as i32;
    scratch.step2_flag[0] = true;
    scratch.step2_flag[1] = true;

    for i in 2..count {
        let (lo, hi) = floor1.neighbors[i];
        let lo =
            lo.ok_or_else(|| CoreError::InvalidHuffmanTable("floor1: no low neighbor".into()))?;
        let hi =
            hi.ok_or_else(|| CoreError::InvalidHuffmanTable("floor1: no high neighbor".into()))?;

        let predicted = render_point(
            floor1.x_list[lo] as i32,
            scratch.final_y[lo],
            floor1.x_list[hi] as i32,
            scratch.final_y[hi],
            floor1.x_list[i] as i32,
        );

        let val = raw_y[i] as i32;
        let highroom = range - predicted;
        let lowroom = predicted;
        let room = if highroom < lowroom {
            highroom * 2
        } else {
            lowroom * 2
        };

        if val != 0 {
            scratch.step2_flag[lo] = true;
            scratch.step2_flag[hi] = true;
            scratch.step2_flag[i] = true;
            if val >= room {
                scratch.final_y[i] = if highroom > lowroom {
                    val - lowroom + predicted
                } else {
                    predicted - val + highroom - 1
                };
            } else if val & 1 != 0 {
                scratch.final_y[i] = predicted - ((val + 1) / 2);
            } else {
                scratch.final_y[i] = predicted + (val / 2);
            }
        } else {
            scratch.step2_flag[i] = false;
            scratch.final_y[i] = predicted;
        }
    }

    scratch.points.clear();
    let mult = floor1.multiplier as i32;
    for &i in &floor1.sorted {
        if scratch.step2_flag[i] {
            let y = scratch.final_y[i].clamp(0, range - 1) * mult;
            scratch.points.push((floor1.x_list[i] as i32, y));
        }
    }

    for pair in scratch.points.windows(2) {
        let (x0, y0) = pair[0];
        let (x1, y1) = pair[1];
        let start = x0.max(0) as usize;
        let end = (x1 as usize).min(n);
        if start >= end {
            continue;
        }

        let adx = x1 - x0;
        let dy = y1 - y0;
        let base = dy / adx;
        let sy = if dy < 0 { base - 1 } else { base + 1 };
        let ady = dy.abs() - base.abs() * adx;
        let mut err = 0;
        let mut y = y0;

        out[start] *= floor1_inverse_db(y as usize & 255);
        for slot in &mut out[start + 1..end] {
            err += ady;
            if err >= adx {
                err -= adx;
                y += sy;
            } else {
                y += base;
            }
            *slot *= floor1_inverse_db(y as usize & 255);
        }
    }

    Ok(())
}

fn floor1_inverse_db(index: usize) -> f32 {
    FLOOR1_INVERSE_DB_TABLE[index]
}

static FLOOR1_INVERSE_DB_TABLE: [f32; 256] = [
    1.0649863e-07,
    1.1341951e-07,
    1.2079015e-07,
    1.2863978e-07,
    1.369_995e-7,
    1.459_025e-7,
    1.5538408e-07,
    1.6548181e-07,
    1.7623575e-07,
    1.8768855e-07,
    1.998_856e-7,
    2.128753e-07,
    2.2670913e-07,
    2.4144197e-07,
    2.5713223e-07,
    2.7384213e-07,
    2.9163793e-07,
    3.1059021e-07,
    3.307_741e-7,
    3.5226968e-07,
    3.7516214e-07,
    3.995_423e-7,
    4.255_068e-7,
    4.5315863e-07,
    4.8260743e-07,
    5.139_7e-7,
    5.4737065e-07,
    5.829_419e-7,
    6.208_247e-7,
    6.611_694e-7,
    7.041_359e-7,
    7.4989464e-07,
    7.986_27e-7,
    8.505_263e-7,
    9.057_983e-7,
    9.646_621e-7,
    1.0273513e-06,
    1.0941144e-06,
    1.1652161e-06,
    1.2409384e-06,
    1.3215816e-06,
    1.4074654e-06,
    1.4989305e-06,
    1.5963394e-06,
    1.7000785e-06,
    1.8105592e-06,
    1.9282195e-06,
    2.053_526e-6,
    2.1869758e-06,
    2.3290978e-06,
    2.4804557e-06,
    2.6416497e-06,
    2.813_319e-6,
    2.9961443e-06,
    3.1908506e-06,
    3.398_21e-6,
    3.619_045e-6,
    3.8542308e-06,
    4.1047004e-06,
    4.371_447e-6,
    4.6555282e-06,
    4.958_071e-6,
    5.280_274e-6,
    5.623_416e-6,
    5.988_857e-6,
    6.3780469e-06,
    6.7925283e-06,
    7.2339451e-06,
    7.704_048e-6,
    8.204_7e-6,
    8.737_888e-6,
    9.305_725e-6,
    9.910_464e-6,
    1.0554501e-05,
    1.1240392e-05,
    1.1970856e-05,
    1.2748789e-05,
    1.3577278e-05,
    1.4459606e-05,
    1.5399272e-05,
    1.6400004e-05,
    1.7465768e-05,
    1.8600792e-05,
    1.9809576e-05,
    2.1096914e-05,
    2.2467911e-05,
    2.3928002e-05,
    2.5482978e-05,
    2.7139006e-05,
    2.890_265e-5,
    3.078_091e-5,
    3.2781225e-05,
    3.4911534e-05,
    3.718_028e-5,
    3.9596466e-05,
    4.2169667e-05,
    4.491_009e-5,
    4.7828601e-05,
    5.0936773e-05,
    5.424_693e-5,
    5.7772202e-05,
    6.152_657e-5,
    6.552_491e-5,
    6.9783085e-05,
    7.4317983e-05,
    7.914_758e-5,
    8.429_104e-5,
    8.976_875e-5,
    9.560_242e-5,
    0.00010181521,
    0.00010843174,
    0.00011547824,
    0.00012298267,
    0.00013097477,
    0.00013948625,
    0.00014855085,
    0.00015820453,
    0.00016848555,
    0.00017943469,
    0.00019109536,
    0.00020351382,
    0.000_216_739_3,
    0.00023082423,
    0.00024582449,
    0.00026179955,
    0.00027881276,
    0.00029693158,
    0.00031622787,
    0.00033677814,
    0.00035866388,
    0.00038197188,
    0.00040679456,
    0.00043323036,
    0.000_461_384_1,
    0.000_491_367_5,
    0.00052329927,
    0.000_557_306_2,
    0.000_593_523_1,
    0.000_632_093_6,
    0.000_673_170_6,
    0.000_716_917,
    0.000_763_506_3,
    0.00081312324,
    0.00086596457,
    0.00092223983,
    0.000_982_172_2,
    0.0010459992,
    0.0011139742,
    0.0011863665,
    0.0012634633,
    0.0013455702,
    0.0014330129,
    0.0015261382,
    0.0016253153,
    0.0017309374,
    0.0018434235,
    0.0019632195,
    0.0020908006,
    0.0022266726,
    0.0023713743,
    0.0025254795,
    0.0026895994,
    0.0028643847,
    0.0030505286,
    0.003_248_769,
    0.0034598925,
    0.0036847358,
    0.0039241906,
    0.0041792066,
    0.004_450_795,
    0.004_740_033,
    0.005_048_067,
    0.0053761186,
    0.005_725_489,
    0.0060975636,
    0.0064938176,
    0.0069158225,
    0.0073652516,
    0.007_843_887,
    0.008_353_627,
    0.008_896_492,
    0.009474637,
    0.010090352,
    0.010_746_08,
    0.011444421,
    0.012188144,
    0.012980198,
    0.013823725,
    0.014722068,
    0.015678791,
    0.016697687,
    0.017782797,
    0.018938423,
    0.020169149,
    0.021479854,
    0.022875735,
    0.024_362_33,
    0.025945531,
    0.027631618,
    0.029427276,
    0.031339626,
    0.033_376_25,
    0.035545228,
    0.037855157,
    0.040_315_2,
    0.042935108,
    0.045725273,
    0.048696758,
    0.051_861_35,
    0.055_231_59,
    0.058_820_85,
    0.062643361,
    0.066_714_28,
    0.071_049_75,
    0.075666962,
    0.080_584_23,
    0.085_821_05,
    0.091_398_18,
    0.097337747,
    0.103_663_3,
    0.11039993,
    0.11757434,
    0.12521498,
    0.13335215,
    0.14201813,
    0.15124727,
    0.16107617,
    0.171_543_8,
    0.18269168,
    0.19456402,
    0.20720788,
    0.22067342,
    0.23501402,
    0.25028656,
    0.26655159,
    0.28387361,
    0.302_321_3,
    0.32196786,
    0.34289114,
    0.36517414,
    0.388_905_2,
    0.41417847,
    0.44109412,
    0.469_758_9,
    0.50028648,
    0.53279791,
    0.567_422_1,
    0.604_296_4,
    0.64356699,
    0.685_389_6,
    0.72993007,
    0.777_365,
    0.827_882_6,
    0.88168307,
    0.9389798,
    1.0,
];

fn synthesize_floor0_curve(lsp_coeffs: &[f32], order: usize, n: usize) -> Vec<f32> {
    let cos_lsp: Vec<f32> = lsp_coeffs
        .iter()
        .take(order)
        .map(|&v| 2.0 * v.cos())
        .collect();
    let mut curve = vec![0f32; n];

    for (i, out) in curve.iter_mut().enumerate() {
        let cos_w = 2.0 * (f32::consts::PI * i as f32 / n as f32).cos();
        let mut p = 1.0f32;
        let mut q = 1.0f32;
        let mut j = 0;
        while j + 1 < order {
            q *= cos_w - cos_lsp[j];
            p *= cos_w - cos_lsp[j + 1];
            j += 2;
        }
        if order % 2 == 1 {
            p *= cos_w - cos_lsp[order - 1];
            p *= p;
            q = q * q * (4.0 - cos_w * cos_w);
        } else {
            p = p * p * (2.0 - cos_w);
            q = q * q * (2.0 + cos_w);
        }
        *out = 1.0 / (p + q).abs().sqrt().max(1e-9);
    }

    curve
}

fn apply_inverse_coupling(spectral: &mut [Vec<f32>], mapping: &VorbisMapping, n: usize) {
    for step in mapping.coupling.iter().rev() {
        let (mag_idx, ang_idx) = (step.magnitude as usize, step.angle as usize);

        let (mag, ang): (&mut Vec<f32>, &mut Vec<f32>) = if mag_idx < ang_idx {
            let (left, right) = spectral.split_at_mut(ang_idx);
            (&mut left[mag_idx], &mut right[0])
        } else {
            let (left, right) = spectral.split_at_mut(mag_idx);
            (&mut right[0], &mut left[ang_idx])
        };

        for (m, a) in mag[..n].iter_mut().zip(ang[..n].iter_mut()) {
            let mv = *m;
            let av = *a;
            let sa = if mv > 0.0 { av } else { -av };
            let pos = av > 0.0;
            *a = if pos { mv - sa } else { mv };
            *m = if pos { mv } else { mv + sa };
        }
    }
}

fn read_large_bits(reader: &mut LSBBitReader, count: u16) -> Result<u64, CoreError> {
    let remainder = count % 56;
    let evens = (count - remainder) / 56;
    let mut sum = 0_u64;
    for i in 0..evens {
        sum += reader.read_bits(56)? << (i * 56);
    }
    sum += reader.read_bits(remainder as u8)?;
    Ok(sum)
}

#[inline]
fn vq_vector<'a>(
    cb: &'a VorbisCodebook,
    entry: u32,
    tmp: &'a mut Vec<f32>,
) -> Result<&'a [f32], CoreError> {
    let d = cb.dimensions as usize;
    if !cb.vq_flat.is_empty() {
        let start = entry as usize * d;
        return cb
            .vq_flat
            .get(start..start + d)
            .ok_or_else(|| CoreError::InvalidHuffmanTable("vq entry out of range".into()));
    }
    if cb.vq_lookup.is_none() {
        return Err(CoreError::InvalidHuffmanTable(
            "codebook has no vq_lookup".into(),
        ));
    }
    tmp.clear();
    tmp.resize(d, 0.0);
    cb.fill_vq(entry, tmp);
    Ok(&tmp[..])
}

#[derive(Default)]
pub struct ResidueScratch {
    interleaved: Vec<f32>,
    classifications: Vec<u32>,
    do_not_decode: Vec<bool>,
    vq_tmp: Vec<f32>,
    digits: Vec<u32>,
}

#[allow(clippy::too_many_arguments)]
fn decode_residue_packet(
    reader: &mut LSBBitReader,
    residue_spec: &VorbisResidue,
    channels_in_submap: &[usize],
    floor_results: &[bool],
    codebooks: &[VorbisCodebook],
    blocksize: u32,
    out: &mut [Vec<f32>],
    scratch: &mut ResidueScratch,
) -> Result<(), CoreError> {
    let nch = channels_in_submap.len();
    let n = (blocksize / 2) as usize;

    for row in out.iter_mut().take(nch) {
        row.clear();
        row.resize(n, 0.0);
    }

    let any_used = channels_in_submap.iter().any(|&ch| floor_results[ch]);
    if !any_used {
        return Ok(());
    }

    let classbook = codebooks
        .get(residue_spec.classbook as usize)
        .ok_or_else(|| {
            CoreError::InvalidHuffmanTable("residue: classbook index out of range".into())
        })?;
    if classbook.huffman.is_none() {
        return Err(CoreError::InvalidHuffmanTable(
            "residue: classbook has no huffman table".into(),
        ));
    }
    let classword_per_codeword = classbook.dimensions as u32;
    if classword_per_codeword == 0 {
        return Err(CoreError::InvalidHuffmanTable(
            "residue: classbook has zero dimensions".into(),
        ));
    }

    let is_type2 = residue_spec.residue_type == 2;
    let actual_size = if is_type2 { (n * nch) as u32 } else { n as u32 };
    let limit_begin = residue_spec.begin.min(actual_size) as usize;
    let limit_end = residue_spec.end.min(actual_size);
    if limit_end as usize <= limit_begin {
        return Ok(());
    }

    let n_to_read = limit_end - limit_begin as u32;
    let partition_size = residue_spec.partition_size;
    let ps = partition_size as usize;
    let partitions_to_read = (n_to_read / partition_size) as usize;

    let vector_count = if is_type2 { 1 } else { nch };
    scratch.do_not_decode.clear();
    if is_type2 {
        scratch.do_not_decode.push(false);
    } else {
        for &ch in channels_in_submap {
            scratch.do_not_decode.push(!floor_results[ch]);
        }
    }

    let total_len = partitions_to_read * ps;
    if is_type2 {
        scratch.interleaved.clear();
        scratch.interleaved.resize(total_len, 0.0);
    }

    scratch.classifications.clear();
    scratch
        .classifications
        .resize(vector_count * partitions_to_read, 0);

    scratch.digits.clear();
    scratch.digits.resize(classword_per_codeword as usize, 0);

    let mut pass_used = [false; 8];
    pass_used[0] = true;
    for row in &residue_spec.books {
        for (pass, b) in row.iter().enumerate() {
            if b.is_some() {
                pass_used[pass] = true;
            }
        }
    }

    let class_count = residue_spec.classifications;
    for pass in 0..8usize {
        if !pass_used[pass] {
            continue;
        }
        for partition_count in 0..partitions_to_read {
            if pass == 0 && (partition_count as u32).is_multiple_of(classword_per_codeword) {
                for v in 0..vector_count {
                    if scratch.do_not_decode[v] {
                        continue;
                    }
                    let mut temp = classbook.decode_entry(reader)?;
                    for d in scratch.digits.iter_mut().rev() {
                        *d = temp % class_count;
                        temp /= class_count;
                    }
                    let row_base = v * partitions_to_read;
                    for (k, &d) in scratch.digits.iter().enumerate() {
                        let idx = partition_count + k;
                        if idx < partitions_to_read {
                            scratch.classifications[row_base + idx] = d;
                        }
                    }
                }
            }

            let base = partition_count * ps;
            for v in 0..vector_count {
                if scratch.do_not_decode[v] {
                    continue;
                }
                let class =
                    scratch.classifications[v * partitions_to_read + partition_count] as usize;
                let Some(vqbook_idx) = residue_spec.books[class][pass] else {
                    continue;
                };
                let vqbook_cb = &codebooks[vqbook_idx as usize];
                if vqbook_cb.huffman.is_none() {
                    return Err(CoreError::InvalidHuffmanTable(
                        "residue: book has no huffman table".into(),
                    ));
                }
                let dims = vqbook_cb.dimensions as usize;
                if dims == 0 {
                    return Err(CoreError::InvalidHuffmanTable(
                        "residue: book has zero dimensions".into(),
                    ));
                }

                let dst: &mut [f32] = if is_type2 {
                    &mut scratch.interleaved[base..base + ps]
                } else {
                    &mut out[v][limit_begin + base..limit_begin + base + ps]
                };

                if !vqbook_cb.vq_flat.is_empty() {
                    let flat = &vqbook_cb.vq_flat;
                    for dchunk in dst.chunks_mut(dims) {
                        let entry = vqbook_cb.decode_entry(reader)? as usize;
                        let start = entry * dims;
                        let chunk = &flat[start..start + dims];
                        let len = dchunk.len().min(dims);
                        for i in 0..len {
                            dchunk[i] += chunk[i];
                        }
                    }
                } else {
                    scratch.vq_tmp.clear();
                    scratch.vq_tmp.resize(dims, 0.0);
                    for dchunk in dst.chunks_mut(dims) {
                        let entry = vqbook_cb.decode_entry(reader)?;
                        vqbook_cb.fill_vq(entry, &mut scratch.vq_tmp);
                        let len = dchunk.len().min(dims);
                        for i in 0..len {
                            dchunk[i] += scratch.vq_tmp[i];
                        }
                    }
                }
            }
        }
    }

    if is_type2 {
        let mut c = limit_begin % nch;
        let mut off = limit_begin / nch;
        for &val in &scratch.interleaved {
            if off < n {
                out[c][off] += val;
            }
            c += 1;
            if c == nch {
                c = 0;
                off += 1;
            }
        }
    }

    Ok(())
}

#[derive(Default)]
pub struct ImdctScratch {
    re: Vec<f32>,
    im: Vec<f32>,
    u: Vec<f32>,
}

pub struct ImdctTable {
    n: usize,
    half: usize,
    pre: Vec<[f32; 2]>,
    post: Vec<[f32; 2]>,
    stages: Vec<(Vec<f32>, Vec<f32>)>,
    rev: Vec<u32>,
}

impl ImdctTable {
    pub fn new(n: usize) -> Self {
        let m = n / 2;
        let q = m / 2;
        debug_assert!(q >= 8 && q.is_power_of_two());
        let mf = m as f64;
        let pi = f64::consts::PI;

        let pre = (0..q)
            .map(|i| {
                let a = -pi * (i as f64 + 0.25) / mf;
                [a.cos() as f32, a.sin() as f32]
            })
            .collect();
        let post = (0..q)
            .map(|i| {
                let a = -pi * i as f64 / mf;
                [a.cos() as f32, a.sin() as f32]
            })
            .collect();

        let mut stages = Vec::new();
        let mut len = 8;
        while len <= q {
            let half = len / 2;
            let mut wr = Vec::with_capacity(half);
            let mut wi = Vec::with_capacity(half);
            for j in 0..half {
                let a = -2.0 * pi * j as f64 / len as f64;
                wr.push(a.cos() as f32);
                wi.push(a.sin() as f32);
            }
            stages.push((wr, wi));
            len *= 2;
        }

        let bits = q.trailing_zeros();
        let rev = (0..q as u32)
            .map(|i| i.reverse_bits() >> (32 - bits))
            .collect();

        Self {
            n,
            half: m,
            pre,
            post,
            stages,
            rev,
        }
    }

    pub fn transform(&self, input: &[f32], out: &mut [f32], scratch: &mut ImdctScratch) {
        debug_assert_eq!(input.len(), self.half);
        debug_assert_eq!(out.len(), self.n);
        let m = self.half;
        let q = m / 2;

        let re = &mut scratch.re;
        let im = &mut scratch.im;
        if re.len() != q {
            re.resize(q, 0.0);
            im.resize(q, 0.0);
        }

        for (dst, (re_slot, im_slot)) in re.iter_mut().zip(im.iter_mut()).enumerate() {
            let i = self.rev[dst] as usize;
            let xr = input[2 * i];
            let xi = input[m - 1 - 2 * i];
            let [tc, ts] = self.pre[i];
            *re_slot = xr * tc - xi * ts;
            *im_slot = xr * ts + xi * tc;
        }

        for (r, i) in re.chunks_exact_mut(4).zip(im.chunks_exact_mut(4)) {
            let (a0r, a0i) = (r[0] + r[1], i[0] + i[1]);
            let (a1r, a1i) = (r[0] - r[1], i[0] - i[1]);
            let (a2r, a2i) = (r[2] + r[3], i[2] + i[3]);
            let (a3r, a3i) = (r[2] - r[3], i[2] - i[3]);
            r[0] = a0r + a2r;
            i[0] = a0i + a2i;
            r[2] = a0r - a2r;
            i[2] = a0i - a2i;
            r[1] = a1r + a3i;
            i[1] = a1i - a3r;
            r[3] = a1r - a3i;
            i[3] = a1i + a3r;
        }

        let mut len = 8;
        for (twr, twi) in &self.stages {
            let half = len / 2;
            for (cr, ci) in re.chunks_exact_mut(len).zip(im.chunks_exact_mut(len)) {
                let (lr, hr) = cr.split_at_mut(half);
                let (li, hi) = ci.split_at_mut(half);
                for ((((ar, ai), br), bi), (&wr, &wi)) in lr
                    .iter_mut()
                    .zip(li.iter_mut())
                    .zip(hr.iter_mut())
                    .zip(hi.iter_mut())
                    .zip(twr.iter().zip(twi.iter()))
                {
                    let tr = *br * wr - *bi * wi;
                    let ti = *br * wi + *bi * wr;
                    *br = *ar - tr;
                    *bi = *ai - ti;
                    *ar += tr;
                    *ai += ti;
                }
            }
            len *= 2;
        }

        let u = &mut scratch.u;
        if u.len() != m {
            u.resize(m, 0.0);
        }
        for k in 0..q {
            let [pc, ps] = self.post[k];
            let (zr, zi) = (re[k], im[k]);
            u[2 * k] = zr * pc - zi * ps;
            u[m - 1 - 2 * k] = -(zr * ps + zi * pc);
        }

        let h = m / 2;
        out[..h].copy_from_slice(&u[h..m]);
        for i in h..(m + h) {
            out[i] = -u[m + h - 1 - i];
        }
        for i in (m + h)..self.n {
            out[i] = -u[i - m - h];
        }
    }
}

type WindowCache = HashMap<(u32, bool, bool), (Vec<f32>, usize, usize)>;

pub fn decode_vorbis_ogg(stream_packets: Vec<&[u8]>) -> Result<AudioRes, Error> {
    let mut reader = LSBBitReader::new(stream_packets[0]);
    reader.skip_bits(88)?;

    let channels = reader.read_bits(8)? as u8;
    let sample_rate = reader.read_bits(32)? as u32;
    let bitrate_max = reader.read_bits(32)? as u32;
    let bitrate_nom = reader.read_bits(32)? as u32;
    let bitrate_min = reader.read_bits(32)? as u32;

    let exp0 = reader.read_bits(4)?;
    let exp1 = reader.read_bits(4)?;

    let blocksize_0: u32 = 1 << exp0;
    let blocksize_1: u32 = 1 << exp1;

    if !(6..=13).contains(&exp0) || !(6..=13).contains(&exp1) || blocksize_0 > blocksize_1 {
        return Err(AudioError::InvalidBlockSize.into());
    }

    let framing_flag = reader.read_bits(1)? == 1;
    if !framing_flag {
        return Err(CoreError::InvalidHuffmanTable(
            "identification header framing bit mismatch".into(),
        )
        .into());
    }

    debug!(
        "channels: {channels}
        sample_rate: {sample_rate}
        bitrate_max: {bitrate_max}
        bitrate_nom: {bitrate_nom}
        bitrate_min: {bitrate_min}
        blocksize_0: {blocksize_0}
        blocksize_1: {blocksize_1}
        framing_flag: {framing_flag}"
    );

    let mut reader = LSBBitReader::new(stream_packets[2]);
    reader.skip_bits(56)?;
    let codebook_count = (reader.read_bits(8)? as u32) + 1;

    let mut codebooks = Vec::with_capacity(codebook_count as usize);
    for _ in 0..codebook_count {
        codebooks.push(decode_codebook(&mut reader)?);
    }

    let time_count = (reader.read_bits(6)? as u32) + 1;
    for _ in 0..time_count {
        let placeholder = reader.read_bits(16)?;
        if placeholder != 0 {
            return Err(
                CoreError::InvalidHuffmanTable("nonzero time-domain transform".into()).into(),
            );
        }
    }

    let floor_count = (reader.read_bits(6)? as u32) + 1;
    let mut floors = Vec::with_capacity(floor_count as usize);
    for _ in 0..floor_count {
        let floor_type = reader.read_bits(16)? as u16;
        floors.push(match floor_type {
            0 => decode_floor0(&mut reader, codebooks.len())?,
            1 => decode_floor1(&mut reader, codebooks.len())?,
            _ => return Err(CoreError::InvalidHuffmanTable("bad floor type".into()).into()),
        });
    }
    let residue_count = (reader.read_bits(6)? as u32) + 1;
    let mut residues = Vec::with_capacity(residue_count as usize);
    for _ in 0..residue_count {
        let residue_type = reader.read_bits(16)? as u16;
        residues.push(decode_residue(&mut reader, residue_type, codebooks.len())?);
    }

    let mut needs_vq_flat = vec![false; codebooks.len()];
    for floor in &floors {
        if let VorbisFloor::Floor0(floor0) = floor {
            for &book in &floor0.book_list {
                if let Some(flag) = needs_vq_flat.get_mut(book as usize) {
                    *flag = true;
                }
            }
        }
    }
    for residue in &residues {
        for row in &residue.books {
            for &book in row.iter().flatten() {
                if let Some(flag) = needs_vq_flat.get_mut(book as usize) {
                    *flag = true;
                }
            }
        }
    }
    for (cb, &needed) in codebooks.iter_mut().zip(&needs_vq_flat) {
        if needed {
            cb.build_vq_flat();
        }
    }

    let mapping_count = (reader.read_bits(6)? as u32) + 1;
    let mut mappings = Vec::with_capacity(mapping_count as usize);
    for _ in 0..mapping_count {
        let mapping_type = reader.read_bits(16)?;
        if mapping_type != 0 {
            return Err(CoreError::InvalidHuffmanTable("bad mapping type".into()).into());
        }
        mappings.push(decode_mapping(
            &mut reader,
            channels,
            floors.len(),
            residues.len(),
        )?);
    }

    let mode_count = (reader.read_bits(6)? as u32) + 1;
    let mut modes = Vec::with_capacity(mode_count as usize);
    for _ in 0..mode_count {
        let block_flag = reader.read_bits(1)? == 1;
        let window_type = reader.read_bits(16)?;
        let transform_type = reader.read_bits(16)?;
        if window_type != 0 || transform_type != 0 {
            return Err(CoreError::InvalidHuffmanTable(
                "mode: nonzero window/transform type".into(),
            )
            .into());
        }
        let mapping = reader.read_bits(8)? as u8;
        if mapping as usize >= mappings.len() {
            return Err(
                CoreError::InvalidHuffmanTable("mode: mapping index out of range".into()).into(),
            );
        }
        modes.push(VorbisMode {
            block_flag,
            mapping,
        });
    }

    if reader.read_bits(1)? != 1 {
        return Err(
            CoreError::InvalidHuffmanTable("setup header framing bit mismatch".into()).into(),
        );
    }

    let mode_bits = ilog(mode_count - 1) as u8;
    let mut imdct_cache: HashMap<usize, ImdctTable> = HashMap::new();
    let mut window_cache: WindowCache = HashMap::new();
    let mut imdct_scratch = ImdctScratch::default();
    let mut floor1_scratch = Floor1Scratch::default();
    let mut residue_scratch = ResidueScratch::default();
    let mut floor1_raw_y: Vec<Vec<u64>> = vec![Vec::new(); channels as usize];
    let mut floor_active: Vec<bool> = vec![false; channels as usize];
    let mut submap_out: Vec<Vec<f32>> = Vec::new();
    let mut time_buf: Vec<f32> = Vec::new();
    let max_n = blocksize_1 as usize;
    let center_w = max_n / 2;
    let mut accum: Vec<Vec<f32>> = vec![vec![0f32; max_n]; channels as usize];
    let nch = channels as usize;

    let mut total_frames = 0usize;
    {
        let mut prev: Option<u32> = None;
        for packet in stream_packets[3..].iter() {
            let mut r = LSBBitReader::new(packet);
            if r.read_bits(1)? != 0 {
                continue;
            }
            let mode_number = r.read_bits(mode_bits)? as usize;
            let mode = modes.get(mode_number).ok_or_else(|| {
                CoreError::InvalidHuffmanTable("audio packet: bad mode number".into())
            })?;
            let bs = if mode.block_flag {
                blocksize_1
            } else {
                blocksize_0
            };
            if let Some(p) = prev {
                total_frames += ((p + bs) / 4) as usize;
            }
            prev = Some(bs);
        }
        if let Some(last) = prev {
            total_frames += last as usize / 2;
        }
    }
    let mut data = vec![0f32; total_frames * nch];
    let mut out_frame = 0usize;
    let mut prev_block_size: Option<u32> = None;

    for packet in stream_packets[3..].iter() {
        let mut reader = LSBBitReader::new(packet);
        if reader.read_bits(1)? != 0 {
            continue;
        }

        let mode_number = reader.read_bits(mode_bits)? as usize;
        let mode = modes.get(mode_number).ok_or_else(|| {
            CoreError::InvalidHuffmanTable("audio packet: bad mode number".into())
        })?;

        let mapping = &mappings[mode.mapping as usize];
        let block_size = if mode.block_flag {
            blocksize_1
        } else {
            blocksize_0
        };

        let (previous_long, next_long) = if mode.block_flag {
            let previous_window_flag = reader.read_bits(1)? == 1;
            let next_window_flag = reader.read_bits(1)? == 1;
            (previous_window_flag, next_window_flag)
        } else {
            (false, false)
        };

        let (window, _, _) = window_cache
            .entry((block_size, previous_long, next_long))
            .or_insert_with(|| {
                let (lb, le, rb, re) = window_bounds(
                    block_size,
                    blocksize_0,
                    mode.block_flag,
                    previous_long,
                    next_long,
                );
                (vorbis_window(block_size as usize, lb, le, rb, re), lb, re)
            });

        floor_active.fill(false);

        let mut floor_results: Vec<Option<FloorCurve>> = Vec::with_capacity(channels as usize);
        for i in 0..channels {
            let submap_idx = *mapping.mux.get(i as usize).ok_or_else(|| {
                CoreError::InvalidHuffmanTable(format!(
                    "audio packet: missing mux for channel {}",
                    i
                ))
            })? as usize;

            let submap = mapping.submaps.get(submap_idx).ok_or_else(|| {
                CoreError::InvalidHuffmanTable(format!(
                    "audio packet: bad submap for channel {}",
                    i
                ))
            })?;

            let floor_number = floors.get(submap.floor as usize).ok_or_else(|| {
                CoreError::InvalidHuffmanTable(format!(
                    "audio packet: missing floor for channel {}",
                    i
                ))
            })?;
            let curve = match floor_number {
                VorbisFloor::Floor0(floor0) => {
                    let amplitude = reader.read_bits(floor0.amplitude_bits)? as u32;
                    if amplitude > 0 {
                        floor_active[i as usize] = true;
                        let book_bits =
                            ilog((floor0.book_list.len() as u32).saturating_sub(1)) as u8;
                        let booknumber = reader.read_bits(book_bits)? as usize;
                        let book_idx = *floor0.book_list.get(booknumber).ok_or_else(|| {
                            CoreError::InvalidHuffmanTable("floor0: booknumber out of range".into())
                        })?;
                        let codebook = &codebooks[book_idx as usize];

                        let mut coefficients: Vec<f32> =
                            Vec::with_capacity(floor0.order as usize + 8);
                        let mut vq_tmp: Vec<f32> = Vec::new();
                        while coefficients.len() < floor0.order as usize {
                            let entry_index = codebook.decode_entry(&mut reader)?;
                            let vector = vq_vector(codebook, entry_index, &mut vq_tmp)?;
                            coefficients.extend_from_slice(vector);
                        }
                        Some(FloorCurve::Floor0(synthesize_floor0_curve(
                            &coefficients,
                            floor0.order as usize,
                            (block_size / 2) as usize,
                        )))
                    } else {
                        floor_active[i as usize] = false;
                        None
                    }
                }
                VorbisFloor::Floor1(floor1) => {
                    if reader.read_bits(1)? != 1 {
                        floor_active[i as usize] = false;
                        None
                    } else {
                        let range = [256, 128, 86, 64][floor1.multiplier as usize - 1];
                        let raw_y = &mut floor1_raw_y[i as usize];
                        raw_y.clear();
                        raw_y.resize(floor1.x_list.len(), 0);
                        raw_y[0] = read_large_bits(&mut reader, ilog(range - 1) as u16)?;
                        raw_y[1] = read_large_bits(&mut reader, ilog(range - 1) as u16)?;

                        let mut offset = 2;
                        for p in 0..floor1.partition_class_list.len() {
                            let class_index = floor1.partition_class_list[p];
                            let class = &floor1.classes[class_index as usize];
                            let cdim = class.dimension;
                            let cbits = class.subclass_bits;
                            let csub = 2_u16.pow(cbits as u32) - 1;
                            let mut cval: i16 = 0;
                            if cbits > 0 {
                                let masterbook_idx = class.masterbook.ok_or_else(|| {
                                    CoreError::InvalidHuffmanTable(
                                        "floor1: missing masterbook".into(),
                                    )
                                })?;
                                cval = codebooks[masterbook_idx as usize]
                                    .decode_entry(&mut reader)?
                                    as i16;
                            }
                            for j in 0..cdim {
                                let book = class.subclass_books[(cval & csub as i16) as usize];
                                cval >>= cbits;

                                if book >= 0 {
                                    let codebook = &codebooks[book as usize];
                                    raw_y[(j + offset) as usize] =
                                        codebook.decode_entry(&mut reader)? as u64;
                                }
                            }
                            offset += cdim;
                        }

                        floor_active[i as usize] = true;
                        Some(FloorCurve::Floor1)
                    }
                }
            };
            floor_results.push(curve);
        }

        let n = (block_size / 2) as usize;
        let mut residue_out: Vec<Vec<f32>> = vec![Vec::new(); channels as usize];

        for (submap_idx, submap) in mapping.submaps.iter().enumerate() {
            let channels_in_submap: Vec<usize> = (0..channels as usize)
                .filter(|&ch| mapping.mux.get(ch).copied().unwrap_or(0) as usize == submap_idx)
                .collect();

            let residue_spec = &residues[submap.residue as usize];
            submap_out.resize_with(channels_in_submap.len(), Vec::new);
            decode_residue_packet(
                &mut reader,
                residue_spec,
                &channels_in_submap,
                &floor_active,
                &codebooks,
                block_size,
                &mut submap_out,
                &mut residue_scratch,
            )?;
            for (local, &ch) in channels_in_submap.iter().enumerate() {
                residue_out[ch] = core::mem::take(&mut submap_out[local]);
            }
        }

        apply_inverse_coupling(&mut residue_out, mapping, n);

        let imdct_table = imdct_cache
            .entry(block_size as usize)
            .or_insert_with(|| ImdctTable::new(block_size as usize));

        if let Some(prev_n) = prev_block_size {
            let hop = ((prev_n + block_size) / 4) as usize;
            for acc in accum.iter_mut().take(channels as usize) {
                acc.copy_within(hop.., 0);
                let len = acc.len();
                for v in &mut acc[len - hop..] {
                    *v = 0.0;
                }
            }
        }

        let place_offset = center_w - (block_size as usize / 2);
        time_buf.resize(block_size as usize, 0.0);
        for ch in 0..channels as usize {
            match &floor_results[ch] {
                None => continue,
                Some(FloorCurve::Floor0(curve)) => {
                    for (r, &f) in residue_out[ch].iter_mut().zip(curve.iter()) {
                        *r *= f;
                    }
                }
                Some(FloorCurve::Floor1) => {
                    let submap_idx = mapping.mux[ch] as usize;
                    let floor_idx = mapping.submaps[submap_idx].floor as usize;
                    let VorbisFloor::Floor1(floor1) = &floors[floor_idx] else {
                        unreachable!();
                    };
                    let range = [256, 128, 86, 64][floor1.multiplier as usize - 1];
                    apply_floor1_curve(
                        floor1,
                        &floor1_raw_y[ch],
                        range,
                        &mut residue_out[ch],
                        &mut floor1_scratch,
                    )?;
                }
            }

            imdct_table.transform(&residue_out[ch], &mut time_buf, &mut imdct_scratch);
            for (acc, (&t, &w)) in accum[ch][place_offset..place_offset + block_size as usize]
                .iter_mut()
                .zip(time_buf.iter().zip(window.iter()))
            {
                *acc += t * w;
            }
        }

        if let Some(prev_n) = prev_block_size {
            let hop = ((prev_n + block_size) / 4) as usize;
            for ch in 0..nch {
                let src = &accum[ch][center_w - hop..center_w];
                let dst = &mut data[out_frame * nch..(out_frame + hop) * nch];
                for (frame, &smp) in dst.chunks_exact_mut(nch).zip(src) {
                    frame[ch] = smp;
                }
            }
            out_frame += hop;
        }

        prev_block_size = Some(block_size);
    }

    if let Some(last_n) = prev_block_size {
        let tail = last_n as usize / 2;
        for ch in 0..nch {
            let src = &accum[ch][..tail];
            let dst = &mut data[out_frame * nch..(out_frame + tail) * nch];
            for (frame, &smp) in dst.chunks_exact_mut(nch).zip(src) {
                frame[ch] = smp;
            }
        }
    }

    Ok(AudioRes {
        sample_rate,
        channels: channels as u16,
        data,
    })
}
