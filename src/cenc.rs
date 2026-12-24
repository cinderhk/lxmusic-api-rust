//! ByteDance single-track MP4 CENC audio, using an authorized per-track spade_a key.
//! Keeps box lengths and chunk offsets intact; encryption boxes become free boxes.
use crate::error::{ApiError, Result};
use aes::{
    Aes128,
    cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray},
};
use base64::{Engine, engine::general_purpose::STANDARD};

fn invalid() -> ApiError {
    ApiError::upstream("汽水加密音频容器或密钥格式不受支持")
}
pub fn spade_key(spade: &str) -> Result<[u8; 16]> {
    let raw = STANDARD.decode(spade.trim()).map_err(|_| invalid())?;
    if raw.len() < 3 {
        return Err(invalid());
    }
    let padding = (raw[0] ^ raw[1] ^ raw[2])
        .checked_sub(48)
        .ok_or_else(invalid)? as usize;
    let end = raw
        .len()
        .checked_sub(padding)
        .filter(|&n| n > 1)
        .ok_or_else(invalid)?;
    let inner = &raw[1..end];
    let mut decoded = Vec::with_capacity(inner.len());
    for (i, &b) in inner.iter().enumerate() {
        let previous = if i == 0 {
            0xfa
        } else if i == 1 {
            0x55
        } else {
            inner[i - 2]
        };
        let mut value = (b ^ previous) as i32 - i.count_ones() as i32 - 21;
        while value < 0 {
            value += 255;
        }
        decoded.push(value as u8);
    }
    let skip = decoded
        .first()
        .copied()
        .and_then(|b| (b as char).to_digit(36))
        .ok_or_else(invalid)? as usize;
    let end = decoded
        .len()
        .checked_sub(skip)
        .filter(|&v| v > 1)
        .ok_or_else(invalid)?;
    let key = hex::decode(&decoded[1..end]).map_err(|_| invalid())?;
    key.try_into().map_err(|_| invalid())
}

#[derive(Clone, Copy)]
struct BoxRef {
    start: usize,
    body: usize,
    end: usize,
    kind: [u8; 4],
}
fn u32_at(data: &[u8], pos: usize) -> Result<usize> {
    Ok(u32::from_be_bytes(
        data.get(pos..pos + 4)
            .ok_or_else(invalid)?
            .try_into()
            .unwrap(),
    ) as usize)
}
fn boxes(data: &[u8], start: usize, end: usize) -> Result<Vec<BoxRef>> {
    let mut pos = start;
    let mut result = Vec::new();
    while pos < end {
        if end - pos < 8 {
            return Err(invalid());
        }
        let mut size = u32_at(data, pos)?;
        let mut header = 8;
        if size == 1 {
            let long = u64::from_be_bytes(
                data.get(pos + 8..pos + 16)
                    .ok_or_else(invalid)?
                    .try_into()
                    .unwrap(),
            );
            size = usize::try_from(long).map_err(|_| invalid())?;
            header = 16;
        } else if size == 0 {
            size = end - pos;
        }
        if size < header || size > end - pos {
            return Err(invalid());
        }
        result.push(BoxRef {
            start: pos,
            body: pos + header,
            end: pos + size,
            kind: data[pos + 4..pos + 8].try_into().unwrap(),
        });
        pos += size;
    }
    Ok(result)
}
fn child(data: &[u8], parent: BoxRef, kind: &[u8; 4]) -> Result<BoxRef> {
    boxes(data, parent.body, parent.end)?
        .into_iter()
        .find(|b| &b.kind == kind)
        .ok_or_else(invalid)
}
fn bounded_count(count: usize) -> Result<usize> {
    if count == 0 || count > 200000 {
        Err(invalid())
    } else {
        Ok(count)
    }
}
fn ctr(data: &mut [u8], key: &[u8; 16], iv: &[u8]) {
    let cipher = Aes128::new_from_slice(key).unwrap();
    let mut counter = [0u8; 16];
    counter[..iv.len()].copy_from_slice(iv);
    for chunk in data.chunks_mut(16) {
        let mut stream = GenericArray::clone_from_slice(&counter);
        cipher.encrypt_block(&mut stream);
        for (b, k) in chunk.iter_mut().zip(stream) {
            *b ^= k;
        }
        for b in counter.iter_mut().rev() {
            let (next, carry) = b.overflowing_add(1);
            *b = next;
            if !carry {
                break;
            }
        }
    }
}
pub fn decode(data: &mut [u8], key: &[u8; 16]) -> Result<()> {
    let top = boxes(data, 0, data.len())?;
    let moov = top
        .iter()
        .copied()
        .find(|b| b.kind == *b"moov")
        .ok_or_else(invalid)?;
    let mdats: Vec<_> = top.iter().copied().filter(|b| b.kind == *b"mdat").collect();
    let tracks: Vec<_> = boxes(data, moov.body, moov.end)?
        .into_iter()
        .filter(|b| b.kind == *b"trak")
        .collect();
    if tracks.len() != 1 || mdats.is_empty() {
        return Err(invalid());
    }
    let mdia = child(data, tracks[0], b"mdia")?;
    let minf = child(data, mdia, b"minf")?;
    let stbl = child(data, minf, b"stbl")?;
    let stsd = child(data, stbl, b"stsd")?;
    if u32_at(data, stsd.body + 4)? != 1 {
        return Err(invalid());
    }
    let entry = boxes(data, stsd.body + 8, stsd.end)?
        .first()
        .copied()
        .ok_or_else(invalid)?;
    if entry.kind != *b"enca" || entry.body + 28 > entry.end {
        return Err(invalid());
    }
    if data[entry.body + 8..entry.body + 10] != [0, 0] {
        return Err(invalid());
    }
    let entry_children = boxes(data, entry.body + 28, entry.end)?;
    let sinf = entry_children
        .iter()
        .copied()
        .find(|b| b.kind == *b"sinf")
        .ok_or_else(invalid)?;
    let frma = child(data, sinf, b"frma")?;
    let codec: [u8; 4] = data
        .get(frma.body..frma.body + 4)
        .ok_or_else(invalid)?
        .try_into()
        .unwrap();
    if ![*b"mp4a", *b"fLaC", *b"Opus"].contains(&codec) {
        return Err(invalid());
    }
    let stsz = child(data, stbl, b"stsz")?;
    let fixed = u32_at(data, stsz.body + 4)?;
    let count = bounded_count(u32_at(data, stsz.body + 8)?)?;
    if fixed == 0 && stsz.body + 12 + count * 4 > stsz.end {
        return Err(invalid());
    }
    let sizes: Vec<usize> = (0..count)
        .map(|i| {
            if fixed == 0 {
                u32_at(data, stsz.body + 12 + 4 * i)
            } else {
                Ok(fixed)
            }
        })
        .collect::<Result<_>>()?;
    let senc = child(data, stbl, b"senc").or_else(|_| child(data, moov, b"senc"))?;
    if u32_at(data, senc.body)? != 0 || u32_at(data, senc.body + 4)? != count {
        return Err(invalid());
    }
    let iv_bytes = senc.end.checked_sub(senc.body + 8).ok_or_else(invalid)?;
    let iv_size = iv_bytes / count;
    if ![8, 16].contains(&iv_size) || iv_bytes % count != 0 {
        return Err(invalid());
    }
    let ivs = data[senc.body + 8..senc.end].to_vec();
    let stsc = child(data, stbl, b"stsc")?;
    let entries = bounded_count(u32_at(data, stsc.body + 4)?)?;
    if stsc.body + 8 + entries * 12 > stsc.end {
        return Err(invalid());
    }
    let runs: Vec<(usize, usize)> = (0..entries)
        .map(|i| {
            Ok((
                u32_at(data, stsc.body + 8 + i * 12)?,
                u32_at(data, stsc.body + 12 + i * 12)?,
            ))
        })
        .collect::<Result<_>>()?;
    if runs[0].0 != 1 || runs.windows(2).any(|w| w[0].0 >= w[1].0) {
        return Err(invalid());
    }
    let offsets_box = child(data, stbl, b"stco").or_else(|_| child(data, stbl, b"co64"))?;
    let chunks = bounded_count(u32_at(data, offsets_box.body + 4)?)?;
    let width = if offsets_box.kind == *b"co64" { 8 } else { 4 };
    if offsets_box.body + 8 + chunks * width > offsets_box.end {
        return Err(invalid());
    }
    let mut ranges = Vec::with_capacity(count);
    let mut sample = 0;
    let mut run = 0;
    for chunk in 1..=chunks {
        while run + 1 < runs.len() && runs[run + 1].0 <= chunk {
            run += 1;
        }
        let at = offsets_box.body + 8 + (chunk - 1) * width;
        let mut pos = if width == 4 {
            u32_at(data, at)?
        } else {
            usize::try_from(u64::from_be_bytes(data[at..at + 8].try_into().unwrap()))
                .map_err(|_| invalid())?
        };
        if runs[run].1 > count - sample {
            return Err(invalid());
        }
        for _ in 0..runs[run].1 {
            let end = pos.checked_add(sizes[sample]).ok_or_else(invalid)?;
            if !mdats.iter().any(|b| pos >= b.body && end <= b.end) {
                return Err(invalid());
            }
            ranges.push((pos, end));
            sample += 1;
            pos = end;
        }
    }
    if sample != count {
        return Err(invalid());
    }
    let mut sorted = ranges.clone();
    sorted.sort_unstable();
    if sorted.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err(invalid());
    }
    for (i, (start, end)) in ranges.into_iter().enumerate() {
        ctr(
            &mut data[start..end],
            key,
            &ivs[i * iv_size..(i + 1) * iv_size],
        );
    }
    data[entry.start + 4..entry.start + 8].copy_from_slice(&codec);
    data[sinf.start + 4..sinf.start + 8].copy_from_slice(b"free");
    for b in boxes(data, stbl.body, stbl.end)?
        .into_iter()
        .chain(boxes(data, moov.body, moov.end)?)
    {
        if [*b"senc", *b"saio", *b"saiz"].contains(&b.kind) {
            data[b.start + 4..b.start + 8].copy_from_slice(b"free");
        }
    }
    Ok(())
}
