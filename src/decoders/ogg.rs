use crate::{
    decoders::{AudioRes, flac::decode_flac, vorbis::decode_vorbis_ogg},
    error::{AudioError, CoreError, Error},
};
use alloc::{borrow::Cow, vec::Vec};
use hashbrown::HashMap;

pub struct OggPage<'a> {
    pub granule_pos: u64,
    pub serial: u32,
    pub segments: &'a [u8],
    pub body: &'a [u8],
}

#[inline]
fn parse_page<'a>(bytes: &'a [u8], offset: &mut usize) -> Result<Option<OggPage<'a>>, CoreError> {
    let pos = *offset;
    if pos >= bytes.len() {
        return Ok(None);
    }
    if pos + 27 > bytes.len() {
        return Err(CoreError::UnexpectedEof(pos, bytes.len()));
    }

    let hdr = &bytes[pos..pos + 27];
    if &hdr[0..4] != b"OggS" || hdr[4] != 0 {
        return Err(CoreError::NotOnByteBoundry);
    }

    let granule_pos = u64::from_le_bytes(hdr[6..14].try_into().unwrap());
    let serial = u32::from_le_bytes(hdr[14..18].try_into().unwrap());
    let num_segments = hdr[26] as usize;

    let seg_start = pos + 27;
    let seg_end = seg_start + num_segments;
    if seg_end > bytes.len() {
        return Err(CoreError::UnexpectedEof(seg_end, bytes.len()));
    }
    let segments = &bytes[seg_start..seg_end];

    let body_len: usize = segments.iter().map(|&s| s as usize).sum();
    let body_end = seg_end + body_len;
    if body_end > bytes.len() {
        return Err(CoreError::UnexpectedEof(body_end, bytes.len()));
    }
    let body = &bytes[seg_end..body_end];

    *offset = body_end;

    Ok(Some(OggPage {
        granule_pos,
        serial,
        segments,
        body,
    }))
}

pub fn decode_ogg(bytes: &[u8]) -> Result<AudioRes, Error> {
    let mut offset = 0usize;
    let mut partial_packets: HashMap<u32, Vec<u8>> = HashMap::new();
    let mut packets: Vec<(u32, Cow<'_, [u8]>, u64)> = Vec::new();

    while let Some(page) = parse_page(bytes, &mut offset)? {
        let buf = partial_packets.entry(page.serial).or_default();
        let mut body_offset = 0usize;

        for (i, &seg_len) in page.segments.iter().enumerate() {
            let len = seg_len as usize;
            let slice = &page.body[body_offset..body_offset + len];
            body_offset += len;

            if seg_len < 255 {
                let is_last = i == page.segments.len() - 1;
                let granule = if is_last { page.granule_pos } else { u64::MAX };

                let packet = if buf.is_empty() {
                    Cow::Borrowed(slice)
                } else {
                    buf.extend_from_slice(slice);
                    Cow::Owned(core::mem::take(buf))
                };
                packets.push((page.serial, packet, granule));
            } else {
                buf.extend_from_slice(slice);
            }
        }
    }

    let Some((target_serial, first_pkt, _)) = packets.first() else {
        return Err(CoreError::UnexpectedEof(0, 0).into());
    };
    let target_serial = *target_serial;

    let stream_packets: Vec<&[u8]> = packets
        .iter()
        .filter(|(serial, _, _)| *serial == target_serial)
        .map(|(_, data, _)| data.as_ref())
        .collect();

    if first_pkt.starts_with(b"\x7fFLAC") {
        let Some(&first_pkt) = stream_packets.first() else {
            return Err(AudioError::NoStreamInfoMetadata.into());
        };

        if first_pkt.len() < 51 || !first_pkt.starts_with(b"\x7fFLAC") {
            return Err(AudioError::NoStreamInfoMetadata.into());
        }

        let total_len: usize = stream_packets.iter().map(|p| p.len()).sum::<usize>() - 9;
        let mut native_flac = Vec::with_capacity(total_len);

        native_flac.extend_from_slice(&first_pkt[9..]);

        for &pkt in &stream_packets[1..] {
            native_flac.extend_from_slice(pkt);
        }

        decode_flac(&native_flac)
    } else if first_pkt.starts_with(b"\x01vorbis") {
        decode_vorbis_ogg(stream_packets)
    } else {
        Err(AudioError::NoAudioCodec.into())
    }
}
