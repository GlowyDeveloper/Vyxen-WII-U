use alloc::vec;
use alloc::vec::Vec;
use log::debug;
use spin::Once;

use crate::{
    Vector2,
    error::{CoreError, Error},
};

pub const INFO_HEADER: &[u8; 4] = b"IHDR";
pub const END_HEADER: &[u8; 4] = b"IEND";
pub const PALETTE_HEADER: &[u8; 4] = b"PLTE";
pub const DATA_HEADER: &[u8; 4] = b"IDAT";
pub const TRANSPARENCY_HEADER: &[u8; 4] = b"tRNS";

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

const LIT: u32 = 0;
const BASE: u32 = 1;
const END: u32 = 2;
const SUB: u32 = 3;
const BAD: u32 = 4;

const LIT_BITS: u32 = 11;
const DIST_BITS: u32 = 8;
const CLEN_BITS: u32 = 7;

const fn entry(kind: u32, value: u32, extra: u32) -> u32 {
    (value << 16) | (kind << 13) | (extra << 8)
}

#[inline(always)]
fn kind(e: u32) -> u32 {
    (e >> 13) & 7
}

fn lit_entry(sym: usize) -> u32 {
    match sym {
        0..=255 => entry(LIT, sym as u32, 0),
        256 => entry(END, 0, 0),
        257..=285 => entry(
            BASE,
            LEN_BASE[sym - 257] as u32,
            LEN_EXTRA[sym - 257] as u32,
        ),
        _ => entry(BAD, 0, 0),
    }
}

fn dist_entry(sym: usize) -> u32 {
    match sym {
        0..=29 => entry(BASE, DIST_BASE[sym] as u32, DIST_EXTRA[sym] as u32),
        _ => entry(BAD, 0, 0),
    }
}

fn clen_entry(sym: usize) -> u32 {
    entry(LIT, sym as u32, 0)
}

fn build_table(
    table: &mut Vec<u32>,
    lengths: &[u8],
    primary: u32,
    make: fn(usize) -> u32,
) -> Result<(), CoreError> {
    let mut count = [0u32; 16];
    for &len in lengths {
        count[len as usize] += 1;
    }
    count[0] = 0;

    let mut next = [0u32; 16];
    let mut left = 1i32;
    for bits in 1..16 {
        next[bits] = (next[bits - 1] + count[bits - 1]) << 1;
        left = (left << 1) - count[bits] as i32;
        if left < 0 {
            return Err(CoreError::InvalidHuffmanTable("bad deflate table".into()));
        }
    }

    let size = 1usize << primary;
    let mask = size - 1;
    table.clear();
    table.resize(size, entry(BAD, 0, 0));

    let mut codes = [0u32; 288];
    let mut sub_bits = [0u8; 1 << LIT_BITS];
    for (sym, &len) in lengths.iter().enumerate() {
        if len == 0 {
            continue;
        }
        let len = len as u32;
        let code = next[len as usize].reverse_bits() >> (32 - len);
        next[len as usize] += 1;
        codes[sym] = code;
        if len > primary {
            let slot = &mut sub_bits[code as usize & mask];
            *slot = (*slot).max((len - primary) as u8);
        }
    }

    for (prefix, &bits) in sub_bits[..size].iter().enumerate() {
        if bits > 0 {
            table[prefix] = entry(SUB, table.len() as u32, bits as u32);
            table.resize(table.len() + (1 << bits), entry(BAD, 0, 0));
        }
    }

    for (sym, &len) in lengths.iter().enumerate() {
        if len == 0 {
            continue;
        }
        let len = len as u32;
        let code = codes[sym] as usize;
        let e = make(sym) | len;
        if len <= primary {
            for i in (code..size).step_by(1 << len) {
                table[i] = e;
            }
        } else {
            let link = table[code & mask];
            let start = (link >> 16) as usize;
            let sub_size = 1usize << ((link >> 8) & 31);
            for i in ((code >> primary)..sub_size).step_by(1 << (len - primary)) {
                table[start + i] = e;
            }
        }
    }
    Ok(())
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            count: 0,
        }
    }

    fn eof(&self) -> CoreError {
        CoreError::UnexpectedEof(self.pos, self.data.len())
    }

    #[inline(always)]
    fn refill(&mut self) {
        if let Some(chunk) = self.data.get(self.pos..self.pos + 8) {
            self.buf |= u64::from_le_bytes(chunk.try_into().unwrap()) << self.count;
            self.pos += ((63 - self.count) >> 3) as usize;
            self.count |= 56;
        } else {
            while self.count <= 55 {
                let Some(&byte) = self.data.get(self.pos) else {
                    break;
                };
                self.buf |= (byte as u64) << self.count;
                self.pos += 1;
                self.count += 8;
            }
        }
    }

    #[inline(always)]
    fn consume(&mut self, n: u32) -> Result<(), CoreError> {
        if n > self.count {
            return Err(self.eof());
        }
        self.buf >>= n;
        self.count -= n;
        Ok(())
    }

    #[inline(always)]
    fn take(&mut self, n: u32) -> Result<usize, CoreError> {
        let v = self.buf & ((1u64 << n) - 1);
        self.consume(n)?;
        Ok(v as usize)
    }

    fn read(&mut self, n: u32) -> Result<usize, CoreError> {
        self.refill();
        self.take(n)
    }

    fn stored_block(&mut self) -> Result<&'a [u8], CoreError> {
        self.consume(self.count % 8)?;
        let len = self.read(16)?;
        let nlen = self.read(16)?;
        if len != !nlen & 0xFFFF {
            return Err(CoreError::InvalidHuffmanTable("bad deflate data".into()));
        }
        let start = self.pos - (self.count / 8) as usize;
        let data = self.data;
        let bytes = data.get(start..start + len).ok_or_else(|| self.eof())?;
        self.pos = start + len;
        self.buf = 0;
        self.count = 0;
        Ok(bytes)
    }

    #[inline(always)]
    fn lookup(&self, table: &[u32], primary: u32) -> u32 {
        let e = table[self.buf as usize & ((1 << primary) - 1)];
        if kind(e) != SUB {
            return e;
        }
        let mask = (1usize << ((e >> 8) & 31)) - 1;
        table[(e >> 16) as usize + ((self.buf >> primary) as usize & mask)]
    }

    #[inline(always)]
    fn symbol(&mut self, table: &[u32], primary: u32) -> Result<u32, CoreError> {
        let e = self.lookup(table, primary);
        if kind(e) == BAD {
            return Err(CoreError::InvalidHuffmanTable("bad deflate data".into()));
        }
        self.consume(e & 0xFF)?;
        Ok(e)
    }
}

const SLACK: usize = 8;

#[inline(always)]
fn copy_match(out: &mut [u8], pos: usize, distance: usize, len: usize) {
    let start = pos - distance;
    if distance >= 8 {
        let mut done = 0;
        while done < len {
            let chunk: [u8; 8] = out[start + done..start + done + 8].try_into().unwrap();
            out[pos + done..pos + done + 8].copy_from_slice(&chunk);
            done += 8;
        }
    } else if distance == 1 {
        let byte = out[start];
        out[pos..pos + len].fill(byte);
    } else {
        for i in pos..pos + len {
            out[i] = out[i - distance];
        }
    }
}

fn inflate_block(
    bits: &mut Bits,
    lit: &[u32],
    dist: &[u32],
    out: &mut [u8],
    mut pos: usize,
    limit: usize,
) -> Result<usize, CoreError> {
    macro_rules! put {
        ($e:expr) => {{
            if pos >= limit {
                return Err(CoreError::InvalidHuffmanTable("bad deflate data".into()));
            }
            out[pos] = ($e >> 16) as u8;
            pos += 1;
        }};
    }

    loop {
        bits.refill();
        let mut e = bits.symbol(lit, LIT_BITS)?;
        if kind(e) == LIT {
            put!(e);
            e = bits.symbol(lit, LIT_BITS)?;
            if kind(e) == LIT {
                put!(e);
                e = bits.symbol(lit, LIT_BITS)?;
                if kind(e) == LIT {
                    put!(e);
                    continue;
                }
            }
            bits.refill();
        }
        if kind(e) == END {
            return Ok(pos);
        }

        let len = (e >> 16) as usize + bits.take((e >> 8) & 31)?;
        let d = bits.symbol(dist, DIST_BITS)?;
        let distance = (d >> 16) as usize + bits.take((d >> 8) & 31)?;

        if distance > pos || len > limit - pos {
            return Err(CoreError::InvalidHuffmanTable("bad deflate data".into()));
        }
        copy_match(out, pos, distance, len);
        pos += len;
    }
}

const CLEN_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn read_dynamic_tables(
    bits: &mut Bits,
    lit: &mut Vec<u32>,
    dist: &mut Vec<u32>,
) -> Result<(), CoreError> {
    let hlit = bits.read(5)? + 257;
    let hdist = bits.read(5)? + 1;
    let hclen = bits.read(4)? + 4;
    if hlit > 288 {
        return Err(CoreError::InvalidHuffmanTable("bad deflate table".into()));
    }

    let mut clen = [0u8; 19];
    for &i in &CLEN_ORDER[..hclen] {
        clen[i] = bits.read(3)? as u8;
    }
    let mut clen_table = Vec::new();
    build_table(&mut clen_table, &clen, CLEN_BITS, clen_entry)?;

    let total = hlit + hdist;
    let mut lengths = [0u8; 288 + 32];
    let mut n = 0;
    while n < total {
        bits.refill();
        let sym = bits.symbol(&clen_table, CLEN_BITS)? >> 16;
        let (value, repeat) = match sym {
            0..=15 => (sym as u8, 1),
            16 if n > 0 => (lengths[n - 1], 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            _ => return Err(CoreError::InvalidHuffmanTable("bad deflate table".into())),
        };
        if n + repeat > total {
            return Err(CoreError::InvalidHuffmanTable("bad deflate table".into()));
        }
        lengths[n..n + repeat].fill(value);
        n += repeat;
    }

    build_table(lit, &lengths[..hlit], LIT_BITS, lit_entry)?;
    build_table(dist, &lengths[hlit..total], DIST_BITS, dist_entry)
}

fn fixed_tables() -> Result<&'static (Vec<u32>, Vec<u32>), CoreError> {
    static FIXED: Once<(Vec<u32>, Vec<u32>)> = Once::new();
    if let Some(tables) = FIXED.get() {
        return Ok(tables);
    }
    let mut lengths = [8u8; 288];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    let (mut lit, mut dist) = (Vec::new(), Vec::new());
    build_table(&mut lit, &lengths, LIT_BITS, lit_entry)?;
    build_table(&mut dist, &[5; 32], DIST_BITS, dist_entry)?;
    Ok(FIXED.get_or_init(|| (lit, dist)))
}

fn inflate_zlib(data: &[u8], expected: usize) -> Result<Vec<u8>, CoreError> {
    let mut bits = Bits::new(data);
    bits.read(16)?;

    let mut out = vec![0u8; expected + SLACK];
    let mut pos = 0;
    let (mut lit, mut dist) = (Vec::new(), Vec::new());

    loop {
        let is_final = bits.read(1)? == 1;
        match bits.read(2)? {
            0 => {
                let bytes = bits.stored_block()?;
                if bytes.len() > expected - pos {
                    return Err(CoreError::InvalidHuffmanTable("bad deflate data".into()));
                }
                out[pos..pos + bytes.len()].copy_from_slice(bytes);
                pos += bytes.len();
            }
            1 => {
                let (lit, dist) = fixed_tables()?;
                pos = inflate_block(&mut bits, lit, dist, &mut out, pos, expected)?;
            }
            2 => {
                read_dynamic_tables(&mut bits, &mut lit, &mut dist)?;
                pos = inflate_block(&mut bits, &lit, &dist, &mut out, pos, expected)?;
            }
            _ => return Err(CoreError::InvalidHuffmanTable("bad deflate data".into())),
        }
        if is_final {
            break;
        }
    }

    if pos != expected {
        return Err(CoreError::InvalidHuffmanTable("bad deflate data".into()));
    }
    out.truncate(expected);
    Ok(out)
}

const ADAM7: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

fn channels_for(color_type: u8) -> Result<usize, CoreError> {
    match color_type {
        0 | 3 => Ok(1),
        4 => Ok(2),
        2 => Ok(3),
        6 => Ok(4),
        _ => Err(CoreError::AlignmentDrifted),
    }
}

fn expected_raw_len(
    width: usize,
    height: usize,
    depth: usize,
    color_type: u8,
    interlaced: bool,
) -> Result<usize, CoreError> {
    if ![1, 2, 4, 8, 16].contains(&depth) {
        return Err(CoreError::AlignmentDrifted);
    }
    let bits_pp = channels_for(color_type)? * depth;
    let passes: &[_] = if interlaced { &ADAM7 } else { &[(0, 0, 1, 1)] };

    let mut total = 0usize;
    for &(x0, y0, dx, dy) in passes {
        let pw = width.saturating_sub(x0).div_ceil(dx);
        let ph = height.saturating_sub(y0).div_ceil(dy);
        if pw > 0 && ph > 0 {
            let row_len = (pw * bits_pp).div_ceil(8);
            total = total
                .checked_add((1 + row_len) * ph)
                .ok_or(CoreError::AlignmentDrifted)?;
        }
    }
    Ok(total)
}

pub fn decode_png(data: &[u8]) -> Result<(Vec<u8>, Vector2), Error> {
    let bad = || CoreError::AlignmentDrifted;
    if data.len() < 8 {
        return Err(bad().into());
    }

    let mut pos = 8;
    let mut height: u32 = 0;
    let mut width: u32 = 0;
    let mut bit_depth: u8 = 0;
    let mut color_type: u8 = 0;
    let mut adam7_interlaced: bool = false;
    let mut idat = Vec::new();
    let mut trns = Vec::new();
    let mut palette: Option<Vec<[u8; 3]>> = None;

    loop {
        let header = data.get(pos..pos + 8).ok_or_else(bad)?;
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let chunk_type = [header[4], header[5], header[6], header[7]];

        let body = data.get(pos + 8..pos + 8 + length).ok_or_else(bad)?;
        data.get(pos + 8 + length..pos + 12 + length)
            .ok_or_else(bad)?;

        match &chunk_type {
            INFO_HEADER => {
                if body.len() < 13 {
                    return Err(bad().into());
                }
                width = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                height = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
                bit_depth = body[8];
                color_type = body[9];
                adam7_interlaced = body[12] == 1;
            }
            END_HEADER => {
                break;
            }
            PALETTE_HEADER => {
                if length % 3 != 0 {
                    return Err(bad().into());
                }
                let mut vec = Vec::with_capacity(length / 3);
                for rgb in body.chunks_exact(3) {
                    vec.push([rgb[0], rgb[1], rgb[2]]);
                }
                palette = Some(vec);
            }
            DATA_HEADER => {
                idat.extend_from_slice(body);
            }
            TRANSPARENCY_HEADER => {
                trns.extend_from_slice(body);
            }
            _ => {}
        }

        pos += 12 + length;
    }

    debug!(
        "Width: {}
        Height: {}
        Bit depth: {}
        Color type: {}
        Interlaced: {}
        Palette: {:?}
        trns: {:?}",
        width,
        height,
        bit_depth,
        color_type,
        adam7_interlaced,
        palette.as_ref().map(|p| p.len()),
        trns.len()
    );

    let raw_len = expected_raw_len(
        width as usize,
        height as usize,
        bit_depth as usize,
        color_type,
        adam7_interlaced,
    )?;
    let mut raw = inflate_zlib(&idat, raw_len)?;

    let rgba = to_rgba(
        &mut raw,
        width as usize,
        height as usize,
        bit_depth as usize,
        color_type,
        adam7_interlaced,
        palette.as_deref(),
        &trns,
    )?;

    Ok((
        rgba,
        Vector2 {
            x: width as f32,
            y: height as f32,
        },
    ))
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (wa, wb, wc) = (a as i16, b as i16, c as i16);
    let (da, db) = (wb - wc, wa - wc);
    let (pa, pb, pc) = (da.abs(), db.abs(), (da + db).abs());
    let (best, dist) = if pb < pa { (b, pb) } else { (a, pa) };
    if pc < dist { c } else { best }
}

#[inline(always)]
fn unfilter_sub<const N: usize>(row: &mut [u8]) {
    let mut a = [0u8; N];
    for x in row.chunks_exact_mut(N) {
        for i in 0..N {
            a[i] = a[i].wrapping_add(x[i]);
            x[i] = a[i];
        }
    }
}

#[inline(always)]
fn unfilter_average<const N: usize>(row: &mut [u8], prev: &[u8]) {
    let mut a = [0u8; N];
    for (x, b) in row.chunks_exact_mut(N).zip(prev.chunks_exact(N)) {
        for i in 0..N {
            a[i] = x[i].wrapping_add(((a[i] as u16 + b[i] as u16) / 2) as u8);
            x[i] = a[i];
        }
    }
}

#[inline(always)]
fn unfilter_paeth<const N: usize>(row: &mut [u8], prev: &[u8]) {
    let mut a = [0u8; N];
    let mut c = [0u8; N];
    for (x, b) in row.chunks_exact_mut(N).zip(prev.chunks_exact(N)) {
        for i in 0..N {
            a[i] = x[i].wrapping_add(paeth(a[i], b[i], c[i]));
            x[i] = a[i];
            c[i] = b[i];
        }
    }
}

fn unfilter_row<const N: usize>(filter: u8, row: &mut [u8], prev: &[u8]) -> Result<(), CoreError> {
    match filter {
        0 => {}
        1 => unfilter_sub::<N>(row),
        2 => {
            for (x, &b) in row.iter_mut().zip(prev) {
                *x = x.wrapping_add(b);
            }
        }
        3 => unfilter_average::<N>(row, prev),
        4 => unfilter_paeth::<N>(row, prev),
        _ => return Err(CoreError::AlignmentDrifted),
    }
    Ok(())
}

#[inline(always)]
fn unfilter(filter: u8, row: &mut [u8], prev: &[u8], bpp: usize) -> Result<(), CoreError> {
    match bpp {
        1 => unfilter_row::<1>(filter, row, prev),
        2 => unfilter_row::<2>(filter, row, prev),
        3 => unfilter_row::<3>(filter, row, prev),
        4 => unfilter_row::<4>(filter, row, prev),
        6 => unfilter_row::<6>(filter, row, prev),
        8 => unfilter_row::<8>(filter, row, prev),
        _ => Err(CoreError::AlignmentDrifted),
    }
}

fn to_rgba(
    raw: &mut [u8],
    width: usize,
    height: usize,
    depth: usize,
    color_type: u8,
    interlaced: bool,
    palette: Option<&[[u8; 3]]>,
    trns: &[u8],
) -> Result<Vec<u8>, CoreError> {
    let bad = || CoreError::AlignmentDrifted;

    let channels = channels_for(color_type)?;
    if ![1, 2, 4, 8, 16].contains(&depth) {
        return Err(bad());
    }

    let bits_pp = channels * depth;
    let bpp = (bits_pp / 8).max(1);
    let passes: &[_] = if interlaced { &ADAM7 } else { &[(0, 0, 1, 1)] };

    let mut out = vec![0u8; width * height * 4];
    let mut pos = 0;

    for &(x0, y0, dx, dy) in passes {
        let pw = width.saturating_sub(x0).div_ceil(dx);
        let ph = height.saturating_sub(y0).div_ceil(dy);
        if pw == 0 || ph == 0 {
            continue;
        }

        let row_len = (pw * bits_pp).div_ceil(8);
        let stride = 1 + row_len;
        let pass_bytes = ph * stride;
        let pass_slice = raw.get_mut(pos..pos + pass_bytes).ok_or_else(bad)?;
        pos += pass_bytes;

        let zero_row = vec![0u8; row_len];

        for py in 0..ph {
            let (prev_part, rest) = pass_slice.split_at_mut(py * stride);
            let prev = if py == 0 {
                &zero_row[..]
            } else {
                &prev_part[(py - 1) * stride + 1..py * stride]
            };

            let (filter_byte, row_with_tail) = rest.split_first_mut().ok_or_else(bad)?;
            let row = &mut row_with_tail[..row_len];

            unfilter(*filter_byte, row, prev, bpp)?;

            if !interlaced && depth == 8 && (color_type == 6 || color_type == 2 && trns.is_empty())
            {
                let dst_stride = width * 4;
                let dst = &mut out[py * dst_stride..(py + 1) * dst_stride];
                if color_type == 6 {
                    dst.copy_from_slice(row);
                } else {
                    for (d, s) in dst.chunks_exact_mut(4).zip(row.chunks_exact(3)) {
                        d.copy_from_slice(&[s[0], s[1], s[2], 255]);
                    }
                }
                continue;
            }

            let sample = |n: usize| -> u8 {
                match depth {
                    16 => row[n * 2],
                    8 => row[n],
                    _ => {
                        let shift = 8 - depth - (n * depth % 8);
                        (row[n * depth / 8] >> shift) & ((1u8 << depth) - 1)
                    }
                }
            };
            let scale = if depth < 8 {
                255 / ((1u8 << depth) - 1)
            } else {
                1
            };

            let is_key = |n: usize, count: usize| -> bool {
                trns.len() >= count * 2
                    && (0..count).all(|c| {
                        let v = if depth == 16 {
                            u16::from_be_bytes([row[(n + c) * 2], row[(n + c) * 2 + 1]])
                        } else {
                            sample(n + c) as u16
                        };
                        v == u16::from_be_bytes([trns[c * 2], trns[c * 2 + 1]])
                    })
            };

            for px in 0..pw {
                let n = px * channels;
                let pixel = match color_type {
                    0 => {
                        let g = sample(n) * scale;
                        [g, g, g, if is_key(n, 1) { 0 } else { 255 }]
                    }
                    2 => {
                        let a = if is_key(n, 3) { 0 } else { 255 };
                        [sample(n), sample(n + 1), sample(n + 2), a]
                    }
                    3 => {
                        let i = sample(n) as usize;
                        let [r, g, b] = *palette.and_then(|p| p.get(i)).ok_or_else(bad)?;
                        [r, g, b, trns.get(i).copied().unwrap_or(255)]
                    }
                    4 => {
                        let g = sample(n);
                        [g, g, g, sample(n + 1)]
                    }
                    _ => [sample(n), sample(n + 1), sample(n + 2), sample(n + 3)],
                };

                let at = ((y0 + py * dy) * width + x0 + px * dx) * 4;
                out[at..at + 4].copy_from_slice(&pixel);
            }
        }
    }

    Ok(out)
}
