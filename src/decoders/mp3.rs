use crate::{
    decoders::{AudioRes, bitreader::MSBBitReader, huffman::Mp3Tables, mp3_consts::*},
    error::{AudioError, CoreError, Error},
};
use alloc::{boxed::Box, format, vec, vec::Vec};
use core::{f32, f64::consts::PI};
use spin::Once;

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub enum Mode {
    Stereo,
    JointStereo,
    Dual,
    Single,
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub enum Version {
    Mpeg1,
    Mpeg2,
    Mpeg25,
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct SideInfo {
    pub main_data_begin: u16,
    pub scfsi: [[bool; 4]; 2],
    pub granules: [[GranuleInfo; 2]; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct GranuleInfo {
    pub part2_3_length: u16,
    pub big_values: u16,
    pub global_gain: u8,
    pub scalefac_compress: u16,
    pub window_switching: bool,
    pub block_type: u8,
    pub mixed_block_flag: bool,
    pub table_select: [u8; 3],
    pub subblock_gain: [u8; 3],
    pub region0_count: u8,
    pub region1_count: u8,
    pub preflag: bool,
    pub scalefac_scale: bool,
    pub count1table_select: bool,
}

#[inline(always)]
pub fn read_side_info(
    reader: &mut MSBBitReader,
    channels: usize,
    version: Version,
) -> Result<SideInfo, CoreError> {
    let main_data_begin = reader.read_bits(9)? as u16;
    reader.read_bits(if channels == 1 { 5 } else { 3 })?;

    let num_granules = if version == Version::Mpeg1 { 2 } else { 1 };

    let mut scfsi = [[false; 4]; 2];
    if version == Version::Mpeg1 {
        for ch_scfsi in scfsi.iter_mut().take(channels) {
            for bit in ch_scfsi.iter_mut() {
                *bit = reader.read_bits(1)? == 1;
            }
        }
    }

    let mut granules = [[GranuleInfo::default(); 2]; 2];
    for gr_info in granules.iter_mut().take(num_granules) {
        for ch_info in gr_info.iter_mut().take(channels) {
            let part2_3_length = reader.read_bits(12)? as u16;
            let big_values = reader.read_bits(9)? as u16;
            let global_gain = reader.read_bits(8)? as u8;
            let scalefac_compress =
                reader.read_bits(if version == Version::Mpeg1 { 4 } else { 9 })? as u16;
            let window_switching = reader.read_bits(1)? == 1;

            let block_type;
            let mixed_block_flag;
            let table_select;
            let subblock_gain;
            let region0_count;
            let region1_count;
            if window_switching {
                block_type = reader.read_bits(2)? as u8;
                mixed_block_flag = reader.read_bits(1)? == 1;

                let mut ts = [0u8; 3];
                ts[0] = reader.read_bits(5)? as u8;
                ts[1] = reader.read_bits(5)? as u8;
                table_select = ts;

                let mut sg = [0u8; 3];
                for g in &mut sg {
                    *g = reader.read_bits(3)? as u8;
                }
                subblock_gain = sg;

                region0_count = if block_type == 2 && !mixed_block_flag {
                    8
                } else {
                    7
                };
                region1_count = 20 - region0_count;
            } else {
                block_type = 0;
                mixed_block_flag = false;

                let mut ts = [0u8; 3];
                for t in &mut ts {
                    *t = reader.read_bits(5)? as u8;
                }
                table_select = ts;

                subblock_gain = [0; 3];

                region0_count = reader.read_bits(4)? as u8;
                region1_count = reader.read_bits(3)? as u8;
            }

            let preflag = reader.read_bits(1)? == 1;
            let scalefac_scale = reader.read_bits(1)? == 1;
            let count1table_select = reader.read_bits(1)? == 1;

            *ch_info = GranuleInfo {
                part2_3_length,
                big_values,
                global_gain,
                scalefac_compress,
                window_switching,
                block_type,
                mixed_block_flag,
                table_select,
                subblock_gain,
                region0_count,
                region1_count,
                preflag,
                scalefac_scale,
                count1table_select,
            };
        }
    }

    Ok(SideInfo {
        main_data_begin,
        scfsi,
        granules,
    })
}

fn mp3_tables() -> Result<&'static Mp3Tables, CoreError> {
    static TABLES: Once<Result<Mp3Tables, CoreError>> = Once::new();
    match TABLES.get_or_init(Mp3Tables::new) {
        Ok(tables) => Ok(tables),
        Err(e) => Err(e.clone()),
    }
}

const POW43_LEN: usize = 256;
const POW2Q_OFFSET: i32 = 340;
const POW2Q_LEN: usize = 420;

pub struct Dsp {
    pow43: [f32; POW43_LEN],
    pow2q: [f32; POW2Q_LEN],
    imdct18: [[f32; 20]; 18],
    win36: [[f32; 36]; 3],
    imdct12: [[f32; 12]; 6],
    dwin: [f32; 512],
}

impl Dsp {
    fn new() -> Self {
        let mut pow43 = [0f32; POW43_LEN];
        for (i, slot) in pow43.iter_mut().enumerate() {
            let x = i as f64;
            *slot = (x * x.cbrt()) as f32;
        }

        let frac = [
            1.0f64,
            2f64.powf(0.25),
            f64::consts::SQRT_2,
            2f64.powf(0.75),
        ]
        .map(|v| v as f32);
        let mut pow2q = [0f32; POW2Q_LEN];
        for (idx, slot) in pow2q.iter_mut().enumerate() {
            let q = idx as i32 - POW2Q_OFFSET;
            let e = q.div_euclid(4);
            let r = q.rem_euclid(4) as usize;
            let p2 = f32::from_bits(((e + 127) as u32) << 23);
            *slot = frac[r] * p2;
        }

        let mut cos72 = [0f64; 144];
        for (n, c) in cos72.iter_mut().enumerate() {
            *c = (PI * n as f64 / 72.0).cos();
        }
        let mut cos24 = [0f64; 48];
        for (n, c) in cos24.iter_mut().enumerate() {
            *c = (PI * n as f64 / 24.0).cos();
        }

        let mut imdct18 = [[0f32; 20]; 18];
        for (k, row) in imdct18.iter_mut().enumerate() {
            for j in 0..18 {
                row[j] = cos72[((2 * j + 1) * (2 * k + 1)) % 144] as f32;
            }
        }

        let win_normal = |j: usize| (PI / 36.0 * (j as f64 + 0.5)).sin();
        let win_for = |ty: usize, j: usize| -> f64 {
            match ty {
                1 => match j {
                    0..=17 => win_normal(j),
                    18..=23 => 1.0,
                    24..=29 => (PI / 12.0 * (j as f64 - 18.0 + 0.5)).sin(),
                    _ => 0.0,
                },
                2 => match j {
                    0..=5 => 0.0,
                    6..=11 => (PI / 12.0 * (j as f64 - 6.0 + 0.5)).sin(),
                    12..=17 => 1.0,
                    _ => win_normal(j),
                },
                _ => win_normal(j),
            }
        };
        let mut win36 = [[0f32; 36]; 3];
        for (ty, w) in win36.iter_mut().enumerate() {
            for (i, cell) in w.iter_mut().enumerate() {
                let sign = if i < 9 { 1.0 } else { -1.0 };
                *cell = (sign * win_for(ty, i) / 18.0) as f32;
            }
        }

        let mut imdct12 = [[0f32; 12]; 6];
        for (k, row) in imdct12.iter_mut().enumerate() {
            for (i, cell) in row.iter_mut().enumerate() {
                let w = (PI / 12.0 * (i as f64 + 0.5)).sin();
                *cell = (cos24[((2 * i + 7) * (2 * k + 1)) % 48] * w / 6.0) as f32;
            }
        }

        let mut dwin = [0f32; 512];
        for (i, slot) in dwin.iter_mut().enumerate() {
            *slot = D_WINDOW[i] * 36.0;
        }

        Dsp {
            pow43,
            pow2q,
            imdct18,
            win36,
            imdct12,
            dwin,
        }
    }

    #[inline(always)]
    fn pow2q(&self, q: i32) -> f32 {
        let idx = (q + POW2Q_OFFSET).clamp(0, POW2Q_LEN as i32 - 1) as usize;
        self.pow2q[idx]
    }
}

fn dsp() -> &'static Dsp {
    static DSP: Once<Box<Dsp>> = Once::new();
    DSP.get_or_init(|| Box::new(Dsp::new()))
}

pub struct SynthState {
    ring: [f32; 1024],
    off: usize,
}

impl SynthState {
    pub fn new() -> Self {
        Self {
            ring: [0.0; 1024],
            off: 0,
        }
    }
}

impl Default for SynthState {
    fn default() -> Self {
        Self::new()
    }
}

pub fn decode_mp3(bytes: &[u8]) -> Result<AudioRes, Error> {
    let tables = mp3_tables()?;
    let dsp = dsp();
    let mut pos = 0usize;
    let mut reservoir: Vec<u8> = Vec::new();
    let mut reservoir_base: usize = 0;
    let mut total_pushed: usize = 0;

    let mut sample_rate: u32 = 0;
    let mut channels: usize = 0;

    let mut output: Vec<f32> = Vec::new();
    let mut reserved = false;

    let mut imdct_overlap: Vec<[[f32; 18]; 32]> = Vec::new();
    let mut synth_state: Vec<SynthState> = Vec::new();

    let mut spectral = [0i32; 576];
    let mut time_domain = [0f32; TD_LEN];
    let mut pcm = [[0f32; 576]; 2];
    if bytes.starts_with(b"ID3") && bytes.len() >= 10 {
        let tag_size = (((bytes[6] & 0x7F) as usize) << 21)
            | (((bytes[7] & 0x7F) as usize) << 14)
            | (((bytes[8] & 0x7F) as usize) << 7)
            | ((bytes[9] & 0x7F) as usize);
        pos = (10 + tag_size).min(bytes.len());
    }

    while pos + 4 <= bytes.len() {
        let mut reader = MSBBitReader::new(&bytes[pos..]);
        let sync = match reader.read_bits(11) {
            Ok(s) => s,
            Err(_) => break,
        };
        if sync != 0x7FF {
            pos += 1;
            continue;
        }

        let version = match reader.read_bits(2)? {
            0b00 => Version::Mpeg25,
            0b10 => Version::Mpeg2,
            0b11 => Version::Mpeg1,
            _ => {
                pos += 1;
                continue;
            }
        };
        let layer = match reader.read_bits(2)? {
            0b01 => 3,
            0b10 => 2,
            0b11 => 1,
            _ => {
                pos += 1;
                continue;
            }
        };
        if layer != 3 {
            return Err(AudioError::NoAudioCodec.into());
        }
        let uses_crc = reader.read_bits(1)? == 0;

        let bitrate_table = if version == Version::Mpeg1 {
            if layer == 1 {
                MPEG_1_LAYER_1_BITRATE_TABLE
            } else if layer == 2 {
                MPEG_1_LAYER_2_BITRATE_TABLE
            } else {
                MPEG_1_LAYER_3_BITRATE_TABLE
            }
        } else {
            if layer == 1 {
                MPEG_2_LAYER_1_BITRATE_TABLE
            } else if layer == 2 {
                MPEG_2_LAYER_2_BITRATE_TABLE
            } else {
                MPEG_2_LAYER_3_BITRATE_TABLE
            }
        };

        let bitrate_index = reader.read_bits(4)? as usize;
        let bitrate = match bitrate_index {
            0 | 15 => {
                pos += 1;
                continue;
            }
            i => bitrate_table[i - 1],
        };
        let sr_bits = reader.read_bits(2)?;
        let frame_sample_rate = match sr_bits {
            0b00 if version == Version::Mpeg1 => Ok(44100),
            0b00 if version == Version::Mpeg2 => Ok(22050),
            0b00 if version == Version::Mpeg25 => Ok(11025),

            0b01 if version == Version::Mpeg1 => Ok(48000),
            0b01 if version == Version::Mpeg2 => Ok(24000),
            0b01 if version == Version::Mpeg25 => Ok(12000),

            0b10 if version == Version::Mpeg1 => Ok(32000),
            0b10 if version == Version::Mpeg2 => Ok(16000),
            0b10 if version == Version::Mpeg25 => Ok(8000),
            _ => Err(AudioError::InvalidFrequency),
        }?;
        let padding_bit = reader.read_bits(1)? == 1;
        reader.read_bits(1)?;
        let (mode, frame_channels) = match reader.read_bits(2)? {
            0b00 => (Mode::Stereo, 2),
            0b01 => (Mode::JointStereo, 2),
            0b10 => (Mode::Dual, 2),
            0b11 => (Mode::Single, 1),
            _ => unreachable!(),
        };
        let ms_stereo = reader.read_bits(1)? == 1;
        let intensity_stereo = reader.read_bits(1)? == 1;
        reader.read_bits(1)?;
        reader.read_bits(1)?;
        reader.read_bits(2)?;
        if uses_crc {
            reader.read_bits(16)?;
        }

        if sample_rate == 0 {
            sample_rate = frame_sample_rate;
            channels = frame_channels;
            imdct_overlap = vec![[[0.0; 18]; 32]; channels];
            synth_state = (0..channels).map(|_| SynthState::new()).collect();
        }

        let header_len = reader.bytes_consumed();
        let side_info = read_side_info(&mut reader, channels, version)?;
        let side_info_len = reader.bytes_consumed() - header_len;

        let frame_len = frame_length(version, layer, bitrate, sample_rate, padding_bit);
        if frame_len == 0 || pos + frame_len > bytes.len() {
            break;
        }

        if !reserved {
            let est_frames = (bytes.len() - pos) / frame_len + 1;
            output.reserve(est_frames * 1152 * channels);
            reserved = true;
        }

        let main_data_offset = header_len + side_info_len;
        let main_data = &bytes[pos + main_data_offset..pos + frame_len];
        reservoir.extend_from_slice(main_data);
        total_pushed += main_data.len();

        let begin = side_info.main_data_begin as usize;
        let have_enough = total_pushed >= main_data.len() + begin;

        if have_enough {
            let start_abs = total_pushed - main_data.len() - begin;
            let mut main_data_bit_pos = start_abs * 8;

            let num_granules = if version == Version::Mpeg1 { 2 } else { 1 };
            let mut granule0_sf: [Option<ScaleFactors>; 2] = [None, None];

            for gr in 0..num_granules {
                let mut granule_xr: [[f32; 576]; 2] = [[0.0_f32; 576]; 2];
                let mut granule_sf = [ScaleFactors::default(), ScaleFactors::default()];

                for ch in 0..channels {
                    let info = &side_info.granules[gr][ch];
                    let sfb_boundaries =
                        sfb_boundaries_for(sample_rate, info.block_type, info.mixed_block_flag);

                    let byte_pos = main_data_bit_pos / 8;
                    let bit_in_byte = main_data_bit_pos % 8;
                    if byte_pos < reservoir_base || byte_pos - reservoir_base >= reservoir.len() {
                        break;
                    }

                    let mut res_reader = MSBBitReader::new(&reservoir[byte_pos - reservoir_base..]);
                    if bit_in_byte > 0 {
                        res_reader.skip_bits(bit_in_byte)?;
                    }
                    let end_bit = bit_in_byte + info.part2_3_length as usize;

                    let scale_factors = read_scale_factors(
                        &mut res_reader,
                        info,
                        version,
                        gr,
                        &side_info.scfsi[ch],
                        granule0_sf[ch].as_ref(),
                    )?;

                    if gr == 0 {
                        granule0_sf[ch] = Some(scale_factors.clone());
                    }

                    let nz = huffman_decode(
                        &mut res_reader,
                        info,
                        tables,
                        sfb_boundaries,
                        end_bit,
                        &mut spectral,
                    )?;
                    main_data_bit_pos += info.part2_3_length as usize;

                    requantize(
                        &spectral,
                        nz,
                        info,
                        &scale_factors,
                        sample_rate,
                        dsp,
                        &mut granule_xr[ch],
                    );

                    granule_sf[ch] = scale_factors;
                }

                if channels == 2 && mode == Mode::JointStereo && (ms_stereo || intensity_stereo) {
                    apply_joint_stereo(
                        &mut granule_xr,
                        &side_info.granules[gr],
                        &granule_sf,
                        sample_rate,
                        ms_stereo,
                        intensity_stereo,
                    );
                }

                for ch in 0..channels {
                    let info = &side_info.granules[gr][ch];
                    reorder_if_short(&mut granule_xr[ch], info, sample_rate);
                    alias_reduce(&mut granule_xr[ch], info);
                    imdct_and_overlap(
                        &granule_xr[ch],
                        info,
                        &mut imdct_overlap[ch],
                        &mut time_domain,
                        dsp,
                    );
                    synthesis_filterbank(&time_domain, &mut synth_state[ch], dsp, &mut pcm[ch]);
                }

                let out_start = output.len();
                if channels == 1 {
                    output.extend_from_slice(&pcm[0]);
                } else {
                    output.resize(out_start + 576 * 2, 0.0);
                    for (dst, (&l, &r)) in output[out_start..]
                        .chunks_exact_mut(2)
                        .zip(pcm[0].iter().zip(pcm[1].iter()))
                    {
                        dst[0] = l;
                        dst[1] = r;
                    }
                }
            }

            let consumed_bytes = main_data_bit_pos / 8;
            if consumed_bytes > reservoir_base {
                let drop = (consumed_bytes - reservoir_base).min(reservoir.len());
                reservoir.drain(0..drop);
                reservoir_base += drop;
            }
        }

        pos += frame_len;
    }

    Ok(AudioRes {
        sample_rate,
        channels: channels as u16,
        data: output,
    })
}

pub fn sfb_boundaries_for(sample_rate: u32, block_type: u8, mixed: bool) -> &'static [usize] {
    if block_type == 2 && !mixed {
        match sample_rate {
            44100 => &SFB_SHORT_44100,
            48000 => &SFB_SHORT_48000,
            32000 => &SFB_SHORT_32000,
            _ => &SFB_SHORT_44100,
        }
    } else {
        match sample_rate {
            44100 => &SFB_LONG_44100,
            48000 => &SFB_LONG_48000,
            32000 => &SFB_LONG_32000,
            _ => &SFB_LONG_44100,
        }
    }
}

pub fn sfb_long_boundaries_for(sample_rate: u32) -> &'static [usize] {
    match sample_rate {
        44100 => &SFB_LONG_44100,
        48000 => &SFB_LONG_48000,
        32000 => &SFB_LONG_32000,
        _ => &SFB_LONG_44100,
    }
}

pub fn sfb_short_boundaries_for(sample_rate: u32) -> &'static [usize] {
    match sample_rate {
        44100 => &SFB_SHORT_44100,
        48000 => &SFB_SHORT_48000,
        32000 => &SFB_SHORT_32000,
        _ => &SFB_SHORT_44100,
    }
}

#[inline(always)]
pub fn huffman_decode(
    reader: &mut MSBBitReader,
    info: &GranuleInfo,
    tables: &Mp3Tables,
    sfb_boundaries: &[usize],
    end_bit: usize,
    out: &mut [i32; 576],
) -> Result<usize, CoreError> {
    out.fill(0);
    let big_values_count = (info.big_values as usize * 2).min(576);
    let is_short = info.block_type == 2;

    let regions: [(usize, usize, u8); 3] = if is_short {
        let r0_end = 36usize.min(big_values_count);
        [
            (0, r0_end, info.table_select[0]),
            (r0_end, big_values_count, info.table_select[1]),
            (big_values_count, big_values_count, info.table_select[2]),
        ]
    } else {
        let region0_end = sfb_boundaries
            .get(info.region0_count as usize + 1)
            .copied()
            .unwrap_or(big_values_count)
            .min(big_values_count);
        let region1_end = sfb_boundaries
            .get(info.region0_count as usize + info.region1_count as usize + 2)
            .copied()
            .unwrap_or(big_values_count)
            .min(big_values_count);
        [
            (0, region0_end, info.table_select[0]),
            (region0_end, region1_end, info.table_select[1]),
            (region1_end, big_values_count, info.table_select[2]),
        ]
    };

    for (start, end, table_idx) in regions {
        if start >= end || table_idx == 0 {
            continue;
        }
        let table = tables.big_value_tables[table_idx as usize].as_ref().ok_or(
            CoreError::InvalidHuffmanTable(format!("Invalid index: {table_idx}")),
        )?;
        let linbits = tables.linbits[table_idx as usize];
        let fast = table.fast();
        let ml = fast.max_len() as u32;
        if ml == 0 {
            return Err(CoreError::HuffmanDecodeError);
        }

        let mut i = start;
        while i < end && reader.bits_read() < end_bit {
            reader.refill();
            let w = reader.peek_bits((ml + 2) as u8);
            let Some(((x, y), len)) = fast.lookup(w >> 2) else {
                return Err(CoreError::HuffmanDecodeError);
            };
            if linbits == 0 || (x < 15 && y < 15) {
                let nx = (x != 0) as u32;
                let ny = (y != 0) as u32;
                let nsig = nx + ny;
                let s = (w >> (ml + 2 - len as u32 - nsig)) as u32;
                reader.consume_bits(len + nsig as u8);
                let sx = ((s >> ny) & 1) & nx;
                let sy = (s & 1) & ny;
                out[i] = (x as i32 ^ -(sx as i32)) + sx as i32;
                out[i + 1] = (y as i32 ^ -(sy as i32)) + sy as i32;
            } else {
                reader.consume_bits(len);
                out[i] = read_signed_value(reader, x as i32, linbits)?;
                out[i + 1] = read_signed_value(reader, y as i32, linbits)?;
            }
            i += 2;
        }
    }

    let quad_table = if info.count1table_select {
        &tables.quad_table_b
    } else {
        &tables.quad_table_a
    };
    let qfast = quad_table.fast();
    let qml = qfast.max_len() as u32;
    if qml == 0 {
        return Err(CoreError::HuffmanDecodeError);
    }
    let mut i = big_values_count;
    while i + 4 <= 576 && reader.bits_read() < end_bit {
        reader.refill();
        let w = reader.peek_bits((qml + 4) as u8);
        let Some((q, len)) = qfast.lookup(w >> 4) else {
            return Err(CoreError::HuffmanDecodeError);
        };

        let n0 = (q.v != 0) as u32;
        let n1 = (q.w != 0) as u32;
        let n2 = (q.x != 0) as u32;
        let n3 = (q.y != 0) as u32;
        let nsig = n0 + n1 + n2 + n3;
        let s = (w >> (qml + 4 - len as u32 - nsig)) as u32;
        reader.consume_bits(len + nsig as u8);

        let g0 = ((s >> (n1 + n2 + n3)) & 1) & n0;
        let g1 = ((s >> (n2 + n3)) & 1) & n1;
        let g2 = ((s >> n3) & 1) & n2;
        let g3 = (s & 1) & n3;
        out[i] = (q.v ^ -(g0 as i32)) + g0 as i32;
        out[i + 1] = (q.w ^ -(g1 as i32)) + g1 as i32;
        out[i + 2] = (q.x ^ -(g2 as i32)) + g2 as i32;
        out[i + 3] = (q.y ^ -(g3 as i32)) + g3 as i32;
        i += 4;
    }

    Ok(i)
}

fn read_signed_value(
    reader: &mut MSBBitReader,
    magnitude: i32,
    linbits: u8,
) -> Result<i32, CoreError> {
    if magnitude == 0 {
        return Ok(0);
    }
    let magnitude = if magnitude == 15 && linbits > 0 {
        15 + reader.read_bits(linbits)? as i32
    } else {
        magnitude
    };
    let sign = reader.read_bits(1)?;
    Ok(if sign == 1 { -magnitude } else { magnitude })
}

fn frame_length(
    version: Version,
    layer: u8,
    bitrate: u16,
    sample_rate: u32,
    padding: bool,
) -> usize {
    let pad = if padding { 1 } else { 0 };
    if layer == 1 {
        (12_000 * bitrate as usize / sample_rate as usize + pad) * 4
    } else {
        let slot_divisor = if version == Version::Mpeg1 {
            144_000
        } else {
            72_000
        };
        slot_divisor * bitrate as usize / sample_rate as usize + pad
    }
}

fn slen_for(scalefac_compress: u16, version: Version) -> (u8, u8) {
    if version == Version::Mpeg1 {
        SLEN_TABLE[scalefac_compress as usize]
    } else {
        (0, 0)
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScaleFactors {
    pub long: [u8; 22],
    pub short: [[u8; 13]; 3],
}

#[inline(always)]
pub fn read_scale_factors(
    reader: &mut MSBBitReader,
    info: &GranuleInfo,
    version: Version,
    gr: usize,
    scfsi: &[bool; 4],
    prev_granule: Option<&ScaleFactors>,
) -> Result<ScaleFactors, CoreError> {
    let (slen1, slen2) = slen_for(info.scalefac_compress, version);
    let mut sf = ScaleFactors::default();

    let is_short = info.block_type == 2;
    let is_mixed = info.mixed_block_flag;

    if is_short && !is_mixed {
        for sfb in 0..12 {
            let bits = if sfb < 6 { slen1 } else { slen2 };
            for win in &mut sf.short {
                win[sfb] = reader.read_bits(bits)? as u8;
            }
        }
    } else if is_mixed {
        for (sfb, long_sf) in sf.long.iter_mut().enumerate().take(8) {
            let bits = if sfb < 6 { slen1 } else { slen2 };
            *long_sf = reader.read_bits(bits)? as u8;
        }

        for sfb in 3..12 {
            let bits = if sfb < 6 { slen1 } else { slen2 };
            for win in &mut sf.short {
                win[sfb] = reader.read_bits(bits)? as u8;
            }
        }
    } else {
        let groups: [(core::ops::Range<usize>, u8); 4] = [
            (0..6, slen1),
            (6..11, slen1),
            (11..16, slen2),
            (16..21, slen2),
        ];
        for (group_idx, (range, bits)) in groups.into_iter().enumerate() {
            let reuse = version == Version::Mpeg1 && gr == 1 && scfsi[group_idx];
            if reuse {
                if let Some(prev) = prev_granule {
                    for sfb in range {
                        sf.long[sfb] = prev.long[sfb];
                    }
                }
            } else {
                for sfb in range {
                    sf.long[sfb] = reader.read_bits(bits)? as u8;
                }
            }
        }
        sf.long[21] = sf.long[20];
    }

    Ok(sf)
}

#[inline(always)]
fn dequant(is: i32, scale: f32, pow43: &[f32; POW43_LEN]) -> f32 {
    let mag = is.unsigned_abs() as usize;
    let p = if mag < POW43_LEN {
        pow43[mag]
    } else {
        let m = mag as f64;
        (m * m.cbrt()) as f32
    };
    f32::from_bits((p * scale).to_bits() ^ (is as u32 & 0x8000_0000))
}

#[inline(always)]
pub fn requantize(
    spectral: &[i32; 576],
    nz: usize,
    info: &GranuleInfo,
    sf: &ScaleFactors,
    sample_rate: u32,
    dsp: &Dsp,
    out: &mut [f32; 576],
) {
    let long_b = sfb_long_boundaries_for(sample_rate);
    let short_b = sfb_short_boundaries_for(sample_rate);
    let pow43 = &dsp.pow43;

    let m: i32 = if info.scalefac_scale { 4 } else { 2 };
    let base_q = info.global_gain as i32 - 210;

    let is_short = info.block_type == 2;
    let is_mixed = info.mixed_block_flag;
    let nz = nz.min(576);

    let write_short_region =
        |out: &mut [f32; 576], sfb_from: usize, sfb_to: usize, base_index: usize| {
            let mut idx = base_index;
            for sfb in sfb_from..sfb_to {
                if idx >= nz {
                    break;
                }
                let width = short_b[sfb + 1] - short_b[sfb];
                for win in 0..3 {
                    let q =
                        base_q - 8 * info.subblock_gain[win] as i32 - m * sf.short[win][sfb] as i32;
                    let scale = dsp.pow2q(q);
                    let end = (idx + width).min(576).min(nz);
                    for i in idx..end {
                        out[i] = dequant(spectral[i], scale, pow43);
                    }
                    idx += width;
                }
            }
        };

    if is_short && !is_mixed {
        write_short_region(out, 0, 12, 0);
    } else {
        let (long_bands, pretab_all) = if is_mixed { (8, true) } else { (22, false) };
        for sfb in 0..long_bands {
            let start = long_b[sfb];
            if start >= nz {
                break;
            }
            let end = long_b[sfb + 1].min(576).min(nz);
            let pre = if info.preflag && (pretab_all || sfb < PRETAB.len()) {
                PRETAB[sfb] as i32
            } else {
                0
            };
            let scale = dsp.pow2q(base_q - m * (sf.long[sfb] as i32 + pre));
            for i in start..end {
                out[i] = dequant(spectral[i], scale, pow43);
            }
        }
        if is_mixed {
            write_short_region(out, 3, 12, long_b[8]);
        }
    }
}

#[inline(always)]
pub fn reorder_if_short(xr: &mut [f32; 576], info: &GranuleInfo, sample_rate: u32) {
    if info.block_type != 2 {
        return;
    }

    let short_b = sfb_short_boundaries_for(sample_rate);
    let src_copy = *xr;

    let (sfb_from, sfb_to, base_index) = if info.mixed_block_flag {
        (3usize, 12usize, sfb_long_boundaries_for(sample_rate)[8])
    } else {
        (0usize, 12usize, 0usize)
    };

    let mut src = base_index;
    let mut dst_base = base_index;
    for sfb in sfb_from..sfb_to {
        let width = short_b[sfb + 1] - short_b[sfb];
        for l in 0..width {
            for win in 0..3 {
                let from = src + win * width + l;
                let to = dst_base + 3 * l + win;
                if from < 576 && to < 576 {
                    xr[to] = src_copy[from];
                }
            }
        }
        src += width * 3;
        dst_base += width * 3;
    }
}

#[inline(always)]
pub fn alias_reduce(xr: &mut [f32; 576], info: &GranuleInfo) {
    let is_short = info.block_type == 2;

    let num_boundaries = if is_short && !info.mixed_block_flag {
        0
    } else if info.mixed_block_flag {
        1
    } else {
        31
    };

    for sb in 0..num_boundaries {
        let lo = 18 * sb + 10;
        let hi = 18 * (sb + 1);
        for i in 0..8 {
            let lower_idx = lo + (7 - i);
            let upper_idx = hi + i;
            let bu = xr[lower_idx];
            let bd = xr[upper_idx];
            xr[lower_idx] = bu * ALIAS_CS[i] - bd * ALIAS_CA[i];
            xr[upper_idx] = bd * ALIAS_CS[i] + bu * ALIAS_CA[i];
        }
    }
}

const TD_STRIDE: usize = 20;
const TD_LEN: usize = 32 * TD_STRIDE;

#[inline(always)]
pub fn imdct_and_overlap(
    xr: &[f32; 576],
    info: &GranuleInfo,
    overlap: &mut [[f32; 18]; 32],
    out: &mut [f32; TD_LEN],
    dsp: &Dsp,
) {
    for sb in 0..32 {
        let base = 18 * sb;
        let input = &xr[base..base + 18];
        let ov = &mut overlap[sb];
        let sgn = if sb & 1 == 1 { -1.0f32 } else { 1.0f32 };
        let sg = [1.0f32, sgn];

        let Some(last) = input.iter().rposition(|&v| v != 0.0) else {
            for t in 0..18 {
                out[sb * TD_STRIDE + t] = ov[t] * sg[t & 1];
            }
            *ov = [0.0; 18];
            continue;
        };

        let mut block = [0f32; 36];
        let use_short = info.block_type == 2 && !(info.mixed_block_flag && sb < 2);

        if use_short {
            for w in 0..3 {
                let mut y = [0f32; 12];
                for line in 0..6 {
                    let v = input[3 * line + w];
                    let row = &dsp.imdct12[line];
                    for i in 0..12 {
                        y[i] += v * row[i];
                    }
                }
                let offset = 6 + 6 * w;
                for i in 0..12 {
                    block[offset + i] += y[i];
                }
            }
        } else {
            let effective_block_type = if info.mixed_block_flag && sb < 2 {
                0
            } else {
                info.block_type
            };
            let ty = match effective_block_type {
                1 => 1,
                3 => 2,
                _ => 0,
            };

            let mut y = [0f32; 20];
            for k in 0..=last {
                let v = input[k];
                let row = &dsp.imdct18[k];
                for j in 0..20 {
                    y[j] += v * row[j];
                }
            }
            let w = &dsp.win36[ty];
            for i in 0..9 {
                block[i] = w[i] * y[9 + i];
            }
            for i in 9..27 {
                block[i] = w[i] * y[26 - i];
            }
            for i in 27..36 {
                block[i] = w[i] * y[i - 27];
            }
        }

        for t in 0..18 {
            let v = block[t] + ov[t];
            ov[t] = block[18 + t];
            out[sb * TD_STRIDE + t] = v * sg[t & 1];
        }
    }
}

#[derive(Clone, Copy)]
#[repr(align(16))]
struct F4([f32; 4]);

impl F4 {
    const ZERO: F4 = F4([0.0; 4]);
}
impl core::ops::Add for F4 {
    type Output = F4;
    #[inline(always)]
    fn add(self, o: F4) -> F4 {
        F4([
            self.0[0] + o.0[0],
            self.0[1] + o.0[1],
            self.0[2] + o.0[2],
            self.0[3] + o.0[3],
        ])
    }
}
impl core::ops::Sub for F4 {
    type Output = F4;
    #[inline(always)]
    fn sub(self, o: F4) -> F4 {
        F4([
            self.0[0] - o.0[0],
            self.0[1] - o.0[1],
            self.0[2] - o.0[2],
            self.0[3] - o.0[3],
        ])
    }
}
impl core::ops::Mul<f32> for F4 {
    type Output = F4;
    #[inline(always)]
    fn mul(self, k: f32) -> F4 {
        F4([self.0[0] * k, self.0[1] * k, self.0[2] * k, self.0[3] * k])
    }
}

const TW4: [f32; 2] = [0.541_196_1, 1.306_563];
const TW8: [f32; 4] = [0.509_795_6, 0.601_344_9, 0.899_976_2, 2.562_915_6];
const TW16: [f32; 8] = [
    0.502_419_3,
    0.522_498_6,
    0.566_944_06,
    0.646_821_8,
    0.788_154_6,
    1.060_677_6,
    1.722_447_2,
    5.101_148_6,
];
const TW32: [f32; 16] = [
    0.500_603,
    0.505_470_93,
    0.515_447_3,
    0.531_042_6,
    0.553_103_9,
    0.582_935,
    0.622_504_1,
    0.674_808_3,
    0.744_536_3,
    0.839_349_6,
    0.972_568_2,
    1.169_439_9,
    1.484_164_6,
    2.057_781,
    3.407_608_5,
    10.190_008,
];

#[inline(always)]
fn dct2_2(x: &[F4; 2]) -> [F4; 2] {
    [x[0] + x[1], (x[0] - x[1]) * f32::consts::FRAC_1_SQRT_2]
}

macro_rules! dct2 {
    ($name:ident, $n:expr, $h:expr, $lower:ident, $tw:ident) => {
        #[inline(always)]
        fn $name(x: &[F4; $n]) -> [F4; $n] {
            let mut a = [F4::ZERO; $h];
            let mut b = [F4::ZERO; $h];
            for k in 0..$h {
                a[k] = x[k] + x[$n - 1 - k];
                b[k] = (x[k] - x[$n - 1 - k]) * $tw[k];
            }
            let a = $lower(&a);
            let b = $lower(&b);
            let mut out = [F4::ZERO; $n];
            for m in 0..$h {
                out[2 * m] = a[m];
                out[2 * m + 1] = if m + 1 < $h { b[m] + b[m + 1] } else { b[m] };
            }
            out
        }
    };
}
dct2!(dct2_4, 4, 2, dct2_2, TW4);
dct2!(dct2_8, 8, 4, dct2_4, TW8);
dct2!(dct2_16, 16, 8, dct2_8, TW16);
dct2!(dct2_32, 32, 16, dct2_16, TW32);

#[inline(always)]
pub fn synthesis_filterbank(
    td: &[f32; TD_LEN],
    st: &mut SynthState,
    dsp: &Dsp,
    pcm: &mut [f32; 576],
) {
    for g in 0..5 {
        let t0 = 4 * g;

        let mut s = [F4::ZERO; 32];
        for k in 0..32 {
            let p = &td[k * TD_STRIDE + t0..k * TD_STRIDE + t0 + 4];
            s[k] = F4([p[0], p[1], p[2], p[3]]);
        }
        let d = dct2_32(&s);

        for lane in 0..4 {
            let t = t0 + lane;
            if t >= 18 {
                break;
            }

            st.off = (st.off + 1024 - 64) & 1023;
            let v = &mut st.ring[st.off..st.off + 64];
            for i in 0..16 {
                let x = d[16 + i].0[lane];
                v[i] = x;
                v[32 - i] = -x;
            }
            v[16] = 0.0;
            for i in 33..48 {
                let val = -d[48 - i].0[lane];
                v[i] = val;
                v[96 - i] = val;
            }
            v[48] = -d[0].0[lane];

            let mut o = [0.0_f32; 32];
            for j in 0..8 {
                let a = (st.off + 128 * j) & 1023;
                let b = (st.off + 128 * j + 96) & 1023;
                let va = &st.ring[a..a + 32];
                let vb = &st.ring[b..b + 32];
                let da = &dsp.dwin[64 * j..64 * j + 32];
                let db = &dsp.dwin[64 * j + 32..64 * j + 64];
                for i in 0..32 {
                    o[i] += da[i] * va[i] + db[i] * vb[i];
                }
            }
            pcm[t * 32..t * 32 + 32].copy_from_slice(&o);
        }
    }
}

#[inline(always)]
pub fn apply_joint_stereo(
    xr: &mut [[f32; 576]],
    infos: &[GranuleInfo; 2],
    sfs: &[ScaleFactors; 2],
    sample_rate: u32,
    ms_stereo: bool,
    intensity_stereo: bool,
) {
    let mut is_intensity_line = [false; 576];

    if intensity_stereo {
        let info_r = &infos[1];
        let sf_r = &sfs[1];
        let long_b = sfb_long_boundaries_for(sample_rate);
        let short_b = sfb_short_boundaries_for(sample_rate);

        let intensity_ratios = |is_pos: u8| -> (f32, f32) {
            static TABLE: Once<[(f32, f32); 7]> = Once::new();
            TABLE.get_or_init(|| {
                let mut t = [(0f32, 0f32); 7];
                for (i, slot) in t.iter_mut().enumerate() {
                    let angle = (i as f64) * f64::consts::PI / 12.0;
                    let tan_val = angle.tan();
                    let k_l = (tan_val / (1.0 + tan_val)) as f32;
                    let k_r = (1.0 / (1.0 + tan_val)) as f32;
                    *slot = (k_l, k_r);
                }
                t
            })[is_pos as usize]
        };

        if info_r.block_type == 2 {
            let (sfb_start, base_idx) = if info_r.mixed_block_flag {
                (3, long_b[8])
            } else {
                (0, 0)
            };

            let mut is_bound = [sfb_start; 3];
            for (win, bound) in is_bound.iter_mut().enumerate() {
                let mut idx = base_idx;
                for sfb in sfb_start..12 {
                    let width = short_b[sfb + 1] - short_b[sfb];
                    let win_start = idx + win * width;
                    let win_end = (win_start + width).min(576);
                    if xr[1][win_start..win_end].iter().any(|&v| v != 0.0) {
                        *bound = sfb + 1;
                    }
                    idx += width * 3;
                }
            }

            let mut idx = base_idx;
            for sfb in sfb_start..12 {
                let width = short_b[sfb + 1] - short_b[sfb];
                for (win, &bound) in is_bound.iter().enumerate() {
                    if sfb >= bound {
                        let is_pos = sf_r.short[win][sfb];
                        if is_pos < 7 {
                            let (k_l, k_r) = intensity_ratios(is_pos);
                            let win_start = idx + win * width;
                            let win_end = (win_start + width).min(576);
                            for i in win_start..win_end {
                                let m = xr[0][i];
                                xr[0][i] = m * k_l;
                                xr[1][i] = m * k_r;
                                is_intensity_line[i] = true;
                            }
                        }
                    }
                }
                idx += width * 3;
            }
        } else {
            let mut is_bound = 21usize;
            for sfb in 0..21 {
                let start = long_b[sfb];
                let end = long_b[sfb + 1].min(576);
                if xr[1][start..end].iter().any(|&v| v != 0.0) {
                    is_bound = sfb + 1;
                }
            }

            for sfb in is_bound..21 {
                let is_pos = sf_r.long[sfb];
                if is_pos < 7 {
                    let (k_l, k_r) = intensity_ratios(is_pos);
                    let start = long_b[sfb];
                    let end = long_b[sfb + 1].min(576);
                    for i in start..end {
                        let m = xr[0][i];
                        xr[0][i] = m * k_l;
                        xr[1][i] = m * k_r;
                        is_intensity_line[i] = true;
                    }
                }
            }
        }
    }

    if ms_stereo {
        let inv_sqrt2 = f32::consts::FRAC_1_SQRT_2;
        let (left, right) = xr.split_at_mut(1);
        let (l, r) = (&mut left[0], &mut right[0]);
        if !intensity_stereo {
            for i in 0..576 {
                let m = l[i];
                let s = r[i];
                l[i] = (m + s) * inv_sqrt2;
                r[i] = (m - s) * inv_sqrt2;
            }
        } else {
            for i in 0..576 {
                if !is_intensity_line[i] {
                    let m = l[i];
                    let s = r[i];
                    l[i] = (m + s) * inv_sqrt2;
                    r[i] = (m - s) * inv_sqrt2;
                }
            }
        }
    }
}
