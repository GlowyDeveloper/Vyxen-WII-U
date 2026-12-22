use crate::{
    decoders::{
        AudioRes,
        bitreader::MSBBitReader,
        crc::{crc8, crc16},
        read_u64_be, sample_divisor,
    },
    error::{AudioError, CoreError, Error},
};
use alloc::{format, vec, vec::Vec};
use log::debug;

#[derive(Debug)]
pub enum StereoStored {
    Left,
    Right,
    Mid,
}

#[derive(Debug)]
pub struct StreamInfo {
    pub sample_rate: u32,
    pub channels: u8,
    pub bits_per_sample: u8,
    pub interchannel_samples: u64,
}

pub fn decode_metadata_streaminfo(data: &[u8], offset: usize) -> Result<StreamInfo, CoreError> {
    let packed = read_u64_be(data, offset + 10)?;

    let sample_rate = ((packed >> 44) & 0xFFFFF) as u32;

    let channels = (((packed >> 41) & 0x7) + 1) as u8;

    let bits_per_sample = (((packed >> 36) & 0x1F) + 1) as u8;

    let interchannel_samples = packed & 0xFFFFFFFFF;

    Ok(StreamInfo {
        sample_rate,
        channels,
        bits_per_sample,
        interchannel_samples,
    })
}

pub fn read_utf8_uint(reader: &mut MSBBitReader) -> Result<u64, Error> {
    let first = reader.read_bits(8)? as u8;

    if first & 0x80 == 0 {
        return Ok(first as u64);
    }

    let mut mask = 0x80;
    let mut count = 0;

    while first & mask != 0 {
        count += 1;
        mask >>= 1;
    }

    if !(2..=7).contains(&count) {
        return Err(AudioError::InvalidBlockSize.into());
    }

    let mut value = (first & (0x7F >> count)) as u64;

    for _ in 1..count {
        let byte = reader.read_bits(8)? as u8;

        if byte & 0xC0 != 0x80 {
            return Err(AudioError::InvalidBlockSize.into());
        }

        value = (value << 6) | (byte & 0x3F) as u64;
    }

    Ok(value)
}

pub fn decode_flac(bytes: &[u8]) -> Result<AudioRes, Error> {
    let mut offset = 0x4;
    let mut stream_info = None;
    loop {
        let is_last = (bytes[offset] & 0x80) != 0;
        let type_u8 = bytes[offset] & 0x7F;

        let size = u32::from_be_bytes([0, bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]]);

        offset += 4;

        if type_u8 == 0 {
            stream_info = Some(decode_metadata_streaminfo(bytes, offset)?);
        }

        offset += size as usize;

        if is_last {
            break;
        }
    }

    debug!("{:#?}", stream_info);

    if stream_info.is_none() {
        return Err(AudioError::NoStreamInfoMetadata.into());
    }
    let stream_info = stream_info.unwrap();

    let len = bytes[offset..].len();

    let mut reader = MSBBitReader::new(&bytes[offset..]);

    let mut samples: Vec<f32> = Vec::with_capacity(
        stream_info.interchannel_samples as usize * stream_info.channels as usize,
    );

    let mut chans: Vec<Vec<i32>> = vec![Vec::new(); 8];

    let mut consumed = 0;

    while consumed < len {
        let sync_code = reader.read_bits(16)?;
        if sync_code != 0xFFF8 && sync_code != 0xFFF9 {
            return Err(CoreError::NotOnByteBoundry.into());
        }

        let block_size_bits_unchanged = reader.read_bits(4)? as u8;
        let mut block_size_bits: (u32, bool) = match block_size_bits_unchanged {
            0b0000 => Err(AudioError::InvalidBlockSize),
            0b0001 => Ok((192, false)),
            0b0010..=0b0101 => Ok((144 * (2_u32.pow(block_size_bits_unchanged as u32)), false)),
            0b0110 | 0b0111 => Ok((block_size_bits_unchanged as u32, true)),
            _ => Ok((2_u32.pow(block_size_bits_unchanged as u32), false)),
        }?;

        let sample_rate_bits_unchanged = reader.read_bits(4)? as u8;
        let sample_rate_bits: (u32, bool) = match sample_rate_bits_unchanged {
            0b0000 => Ok((stream_info.sample_rate, false)),
            0b0001 => Ok((88200, false)),
            0b0010 => Ok((176400, false)),
            0b0011 => Ok((192000, false)),
            0b0100 => Ok((8000, false)),
            0b0101 => Ok((16000, false)),
            0b0110 => Ok((22050, false)),
            0b0111 => Ok((24000, false)),
            0b1000 => Ok((32000, false)),
            0b1001 => Ok((44100, false)),
            0b1010 => Ok((48000, false)),
            0b1011 => Ok((96000, false)),
            0b1100..=0b1110 => Ok((sample_rate_bits_unchanged as u32, true)),
            _ => Err(AudioError::InvalidFrequency),
        }?;

        let (channel_amount, channel_side): (u8, Option<StereoStored>) =
            match reader.read_bits(4)? {
                0b0000 => Ok((1, None)),
                0b0001 => Ok((2, None)),
                0b0010 => Ok((3, None)),
                0b0011 => Ok((4, None)),
                0b0100 => Ok((5, None)),
                0b0101 => Ok((6, None)),
                0b0110 => Ok((7, None)),
                0b0111 => Ok((8, None)),
                0b1000 => Ok((2, Some(StereoStored::Left))),
                0b1001 => Ok((2, Some(StereoStored::Right))),
                0b1010 => Ok((2, Some(StereoStored::Mid))),
                _ => Err(AudioError::InvalidChannelBits),
            }?;

        let bit_depth = match reader.read_bits(3)? {
            0b000 => Ok(stream_info.bits_per_sample),
            0b001 => Ok(8),
            0b010 => Ok(12),
            0b100 => Ok(16),
            0b101 => Ok(20),
            0b110 => Ok(24),
            0b111 => Ok(32),
            _ => Err(AudioError::InvalidBitDepth),
        }?;

        if reader.read_bits(1)? == 1 {
            return Err(CoreError::AlignmentDrifted.into());
        }

        let _full_coded_number = read_utf8_uint(&mut reader)?;

        if block_size_bits.1 {
            match block_size_bits_unchanged {
                0b0110 => {
                    block_size_bits.0 = reader.read_bits(8)? as u32 + 1;
                }
                0b0111 => {
                    let b0 = reader.read_bits(8)? as u8;
                    let b1 = reader.read_bits(8)? as u8;
                    block_size_bits.0 = u16::from_be_bytes([b0, b1]) as u32 + 1;
                }
                _ => {}
            }
        }

        if sample_rate_bits.1 {
            let bits_to_drop = match sample_rate_bits_unchanged {
                0b1100 => 8,
                0b1101 | 0b1110 => 16,
                _ => 0,
            };
            reader.read_bits(bits_to_drop)?;
        }

        let computed = crc8(reader.data_read());
        let crc_byte = reader.read_bits(8)? as u8;

        if computed != crc_byte {
            return Err(AudioError::CrcMismatch.into());
        }

        let block_size = block_size_bits.0 as usize;
        let n_ch = channel_amount as usize;

        for (ch, buf) in chans.iter_mut().enumerate().take(n_ch) {
            let subframe_bit_depth = match (&channel_side, ch) {
                (Some(StereoStored::Left), 1) => bit_depth + 1,
                (Some(StereoStored::Right), 0) => bit_depth + 1,
                (Some(StereoStored::Mid), 1) => bit_depth + 1,
                _ => bit_depth,
            };

            if buf.len() != block_size {
                buf.resize(block_size, 0);
            }
            decode_subframe(&mut reader, buf, subframe_bit_depth)?;
        }

        let padding_bits = (8 - (reader.bits_read() % 8)) % 8;

        if padding_bits != 0 {
            let padding = reader.read_bits(padding_bits as u8)?;

            if padding != 0 {
                return Err(CoreError::AlignmentDrifted.into());
            }
        }

        consumed += reader.bytes_consumed() + 2;

        let frame_data = reader.drain_read();

        let computed_crc = crc16(frame_data);

        let stored_crc = reader.read_bits(16)? as u16;

        if computed_crc != stored_crc {
            return Err(AudioError::CrcMismatch.into());
        }

        reader.drain_read();

        let recip = 1.0 / sample_divisor(bit_depth)?;
        let frame_start = samples.len();
        samples.resize(frame_start + block_size * n_ch, 0.0);
        write_interleaved(
            &mut samples[frame_start..],
            &chans[..n_ch],
            channel_side.as_ref(),
            recip,
        );
    }

    Ok(AudioRes {
        sample_rate: stream_info.sample_rate,
        channels: stream_info.channels as u16,
        data: samples,
    })
}

pub fn write_interleaved(
    out: &mut [f32],
    chans: &[Vec<i32>],
    side: Option<&StereoStored>,
    recip: f32,
) {
    match (chans, side) {
        ([a, b], Some(StereoStored::Left)) => {
            for ((o, &l), &s) in out.chunks_exact_mut(2).zip(a).zip(b) {
                o[0] = l as f32 * recip;
                o[1] = l.wrapping_sub(s) as f32 * recip;
            }
        }
        ([a, b], Some(StereoStored::Right)) => {
            for ((o, &s), &r) in out.chunks_exact_mut(2).zip(a).zip(b) {
                o[0] = s.wrapping_add(r) as f32 * recip;
                o[1] = r as f32 * recip;
            }
        }
        ([a, b], Some(StereoStored::Mid)) => {
            for ((o, &m), &s) in out.chunks_exact_mut(2).zip(a).zip(b) {
                let mid = m.wrapping_shl(1) | (s & 1);
                o[0] = (mid.wrapping_add(s) >> 1) as f32 * recip;
                o[1] = (mid.wrapping_sub(s) >> 1) as f32 * recip;
            }
        }
        ([a], _) => {
            for (o, &s) in out.iter_mut().zip(a) {
                *o = s as f32 * recip;
            }
        }
        ([a, b], None) => {
            for ((o, &l), &r) in out.chunks_exact_mut(2).zip(a).zip(b) {
                o[0] = l as f32 * recip;
                o[1] = r as f32 * recip;
            }
        }
        (chans, _) => {
            let n = chans.len();
            for (ch, c) in chans.iter().enumerate() {
                for (o, &s) in out[ch..].iter_mut().step_by(n).zip(c) {
                    *o = s as f32 * recip;
                }
            }
        }
    }
}

pub fn sign_extend(raw: u32, bits: u32) -> i32 {
    let shift = 32 - bits;
    ((raw << shift) as i32) >> shift
}

#[inline]
pub fn read_signed(reader: &mut MSBBitReader, bits: u32) -> Result<i32, CoreError> {
    Ok(sign_extend(reader.read_bits(bits as u8)? as u32, bits))
}

pub fn decode_subframe(reader: &mut MSBBitReader, buf: &mut [i32], bits: u8) -> Result<(), Error> {
    let header = reader.read_bits(8)? as u8;
    let kind = (header >> 1) & 0x3F;

    let wasted: u32 = if header & 1 == 1 {
        reader.read_unary()? + 1
    } else {
        0
    };

    if wasted >= bits as u32 {
        return Err(AudioError::InvalidBitDepth.into());
    }
    let eff = bits as u32 - wasted;
    if eff > 32 {
        return Err(AudioError::InvalidBitDepth.into());
    }

    match kind {
        0b000000 => {
            let v = read_signed(reader, eff)?;
            buf.fill(v);
        }
        0b000001 => {
            for s in buf.iter_mut() {
                *s = read_signed(reader, eff)?;
            }
        }
        0b000010..=0b000111 => return Err(AudioError::InvalidSubFrameType(kind).into()),
        0b001000..=0b001100 => {
            let order = (kind - 0b001000) as usize;
            if order > buf.len() {
                return Err(AudioError::InvalidBlockSize.into());
            }
            for s in &mut buf[..order] {
                *s = read_signed(reader, eff)?;
            }
            decode_residuals(reader, buf, order)?;
            fixed_restore(buf, order);
        }
        0b001101..=0b011111 => return Err(AudioError::InvalidSubFrameType(kind).into()),
        _ => {
            let order = (kind - 31) as usize;
            if order > buf.len() {
                return Err(AudioError::InvalidBlockSize.into());
            }
            for s in &mut buf[..order] {
                *s = read_signed(reader, eff)?;
            }

            let precision_raw = reader.read_bits(4)? as u32;
            if precision_raw == 0b1111 {
                return Err(AudioError::InvalidBitDepth.into());
            }
            let precision = precision_raw + 1;
            let shift = sign_extend(reader.read_bits(5)? as u32, 5);

            let mut coeffs = [0i32; 32];
            for j in 0..order {
                let raw = reader.read_bits(precision as u8)? as u32;
                coeffs[order - 1 - j] = sign_extend(raw, precision);
            }
            let coeffs = &coeffs[..order];

            decode_residuals(reader, buf, order)?;

            let ceil_log2 = 32 - (order as u32 - 1).leading_zeros();
            if shift >= 0 && eff + precision + ceil_log2 <= 32 {
                lpc_narrow(buf, coeffs, shift as u32);
            } else {
                lpc_wide(buf, coeffs, shift);
            }
        }
    }

    if wasted > 0 {
        for s in buf.iter_mut() {
            *s <<= wasted;
        }
    }
    Ok(())
}

pub fn decode_residuals(
    reader: &mut MSBBitReader,
    buf: &mut [i32],
    order: usize,
) -> Result<(), Error> {
    let coded_residual = reader.read_bits(2)?;
    let param_bits = match coded_residual {
        0b00 => Ok(4_u8),
        0b01 => Ok(5_u8),
        _ => Err(AudioError::InvalidCodedResidual(format!(
            "method {} is not allowed",
            coded_residual
        ))),
    }?;
    let escape_code = (1u32 << param_bits) - 1;

    let partition_order = reader.read_bits(4)? as u32;
    let partitions = 1usize << partition_order;
    let block_size = buf.len();

    if !block_size.is_multiple_of(partitions) {
        return Err(AudioError::InvalidBlockSize.into());
    }
    let per_partition = block_size / partitions;
    if per_partition < order {
        return Err(AudioError::InvalidBlockSize.into());
    }

    let mut pos = order;
    for p in 0..partitions {
        let count = if p == 0 {
            per_partition - order
        } else {
            per_partition
        };
        let part = &mut buf[pos..pos + count];
        pos += count;

        let parameter = reader.read_bits(param_bits)? as u32;
        if parameter == escape_code {
            let depth = reader.read_bits(5)? as u8;
            if depth == 0 {
                part.fill(0);
            } else {
                for s in part {
                    *s = sign_extend(reader.read_bits(depth)? as u32, depth as u32);
                }
            }
        } else {
            for s in part {
                let folded = reader.read_rice(parameter)?;
                *s = ((folded >> 1) as i32) ^ -((folded & 1) as i32);
            }
        }
    }
    Ok(())
}

pub fn fixed_restore(buf: &mut [i32], order: usize) {
    match order {
        0 => {}
        1 => {
            let mut p1 = buf[0];
            for x in &mut buf[1..] {
                p1 = x.wrapping_add(p1);
                *x = p1;
            }
        }
        2 => {
            let (mut p2, mut p1) = (buf[0], buf[1]);
            for x in &mut buf[2..] {
                let v = x.wrapping_add(p1.wrapping_mul(2)).wrapping_sub(p2);
                *x = v;
                p2 = p1;
                p1 = v;
            }
        }
        3 => {
            let (mut p3, mut p2, mut p1) = (buf[0], buf[1], buf[2]);
            for x in &mut buf[3..] {
                let pred = p1
                    .wrapping_mul(3)
                    .wrapping_sub(p2.wrapping_mul(3))
                    .wrapping_add(p3);
                let v = x.wrapping_add(pred);
                *x = v;
                p3 = p2;
                p2 = p1;
                p1 = v;
            }
        }
        4 => {
            let (mut p4, mut p3, mut p2, mut p1) = (buf[0], buf[1], buf[2], buf[3]);
            for x in &mut buf[4..] {
                let pred = p1
                    .wrapping_mul(4)
                    .wrapping_sub(p2.wrapping_mul(6))
                    .wrapping_add(p3.wrapping_mul(4))
                    .wrapping_sub(p4);
                let v = x.wrapping_add(pred);
                *x = v;
                p4 = p3;
                p3 = p2;
                p2 = p1;
                p1 = v;
            }
        }
        _ => unreachable!(),
    }
}

#[inline]
pub fn lpc_const<const N: usize>(buf: &mut [i32], c: &[i32; N], shift: u32) {
    for i in N..buf.len() {
        let win: &[i32; N] = (&buf[i - N..i]).try_into().unwrap();
        let mut sum = 0i32;
        for j in 0..N {
            sum = sum.wrapping_add(c[j].wrapping_mul(win[j]));
        }
        buf[i] = buf[i].wrapping_add(sum >> shift);
    }
}

pub fn lpc_narrow(buf: &mut [i32], c: &[i32], shift: u32) {
    macro_rules! dispatch {
        ($($n:literal)*) => {
            match c.len() {
                $($n => lpc_const::<$n>(buf, c.try_into().unwrap(), shift),)*
                _ => unreachable!(),
            }
        };
    }
    dispatch!(1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32)
}

pub fn lpc_wide(buf: &mut [i32], c: &[i32], shift: i32) {
    let n = c.len();
    for i in n..buf.len() {
        let mut sum = 0i64;
        for (&k, &x) in c.iter().zip(&buf[i - n..i]) {
            sum += k as i64 * x as i64;
        }
        let pred = (if shift >= 0 {
            sum >> shift
        } else {
            sum << (-shift)
        }) as i32;
        buf[i] = buf[i].wrapping_add(pred);
    }
}
