use crate::decoders::markers::*;
use crate::error::{AudioError, CoreError, Error};
use alloc::vec::Vec;

pub mod bitreader;
pub mod crc;
pub mod huffman;
pub mod markers;
pub mod mp3_consts;

pub mod flac;
pub mod mp3;
pub mod ogg;
pub mod png;
pub mod vorbis;
pub mod wav;

#[derive(Debug)]
pub struct AudioRes {
    pub sample_rate: u32,
    pub channels: u16,
    pub data: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub enum AudioFormats {
    Wav,
    Flac,
    Mp3,
    Ogg,
    Unsupported,
}

pub fn get_audio_format(data: &[u8]) -> AudioFormats {
    if data.starts_with(RIFF_MARKER) && data.get(8..12) == Some(RIFF_WAV_FORM) {
        AudioFormats::Wav
    } else if data.starts_with(FLAC_HEADER) {
        AudioFormats::Flac
    } else if data.starts_with(MP3_HEADER_1_CRC)
        || data.starts_with(MP3_HEADER_1_NOCRC)
        || data.starts_with(MP3_HEADER_2_CRC)
        || data.starts_with(MP3_HEADER_2_NOCRC)
        || data.starts_with(MP3_HEADER_2_5_CRC)
        || data.starts_with(MP3_HEADER_2_5_NOCRC)
    {
        AudioFormats::Mp3
    } else if data.starts_with(OGG_HEADER) {
        AudioFormats::Ogg
    } else {
        AudioFormats::Unsupported
    }
}

pub fn read_u16_le(bytes: &[u8], offset: usize) -> Result<u16, CoreError> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or(CoreError::UnexpectedEof(2, bytes.len()))?;

    Ok(u16::from_le_bytes(slice.try_into().unwrap()))
}

pub fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, CoreError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or(CoreError::UnexpectedEof(4, bytes.len()))?;

    Ok(u32::from_le_bytes(slice.try_into().unwrap()))
}

pub fn read_u64_be(bytes: &[u8], offset: usize) -> Result<u64, CoreError> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or(CoreError::UnexpectedEof(8, bytes.len()))?;

    Ok(u64::from_be_bytes(slice.try_into().unwrap()))
}

pub fn find_chunk(bytes: &[u8], id: &[u8; 4], name: &'static str) -> Result<(usize, u32), Error> {
    let mut pos: usize = 12;

    loop {
        let header = bytes
            .get(pos..pos + 8)
            .ok_or(AudioError::MissingChunk(name))?;

        let chunk_id = &header[0..4];
        let chunk_size = read_u32_le(bytes, pos + 4)?;

        if chunk_id == id {
            return Ok((pos, chunk_size));
        }

        let padded_size = chunk_size as usize + (chunk_size as usize & 1);

        pos = pos
            .checked_add(8)
            .and_then(|p| p.checked_add(padded_size))
            .ok_or(AudioError::ArithmeticOverflow)?;
    }
}

pub fn sample_divisor(bits: u8) -> Result<f32, AudioError> {
    if bits == 0 || bits > 32 {
        return Err(AudioError::UnsupportedBitDepth(bits as u16));
    }

    Ok(2f32.powi((bits - 1) as i32))
}

fn ilog(x: u32) -> u32 {
    32 - x.leading_zeros()
}

fn float32_unpack(x: u32) -> f32 {
    let sign = if (x & 0x8000_0000) != 0 { -1.0 } else { 1.0 };
    let exponent = ((x >> 21) & 0x3FF) as i32 - 788;
    let mantissa = (x & 0x1F_FFFF) as f32;
    sign * mantissa * 2f32.powi(exponent)
}

fn lookup1_values(entries: u32, dimensions: u16) -> u32 {
    let mut v = 1u32;
    while (v + 1).pow(dimensions as u32) <= entries {
        v += 1;
    }
    v
}
