//! Native Kuwo KWMv2 key derivation and QMC audio decoding.
//! Ported with the owner's request from cinderhk/go-kuwo-kwmv2 at 46a06d0.
use crate::{
    error::{ApiError, Result},
    kwm_tables::*,
};
use base64::{Engine, engine::general_purpose::STANDARD};

fn invalid() -> ApiError {
    ApiError::upstream("酷我音频 ekey 无效或格式不受支持")
}

/// go-musicapi-backend/kuwo/audio.go buildAudioQuery 的原生 Rust 实现。
pub fn audio_query(
    user: &str,
    source: &str,
    rid: &str,
    br: &str,
    timestamp: u64,
) -> Result<String> {
    let plain = format!(
        "user={user}&android_id={user}&prod=kwplayer_ar_12.0.4.2&corp=kuwo&newver=3&vipver=12.0.4.2&source={source}&p2p=1&q36=31a94ac55b43ed06dfae1cf010001b81931a&approval=false&loginUid=0&loginSid=0&appuid=2842079876&allpay=0&notrace=0&oaid=&type=convert_url_with_sign&format=mp3|aac&sig=0&priority=bitrate&network=WIFI&localUid=-1&mode=audition&token=&bc_token=&uid=2842079876&downloadPay=111111111111&playPay=111111111111&payUid=0&isstar=false&surl=1&apiv=1&aiOp=%7B%22a%22%3A%221%3B1%22%2C%22b%22%3A%220%3B0%3B0%3B0%22%7D&dev_type=Pixel 5&rid={rid}&br={br}&timestamp={timestamp}"
    );
    tracing::debug!(platform = "kw", params = %crate::logging::form(&plain), "Parameters before signing");
    let mut bytes = plain.into_bytes();
    bytes.resize(bytes.len().div_ceil(8) * 8, 0);
    Ok(STANDARD.encode(kwdes(&bytes, false)?))
}
fn permute(table: &[i8], v: u64) -> u64 {
    table.iter().enumerate().fold(0, |out, (i, &bit)| {
        if bit >= 0 && v & (1u64 << bit) != 0 {
            out | (1u64 << i)
        } else {
            out
        }
    })
}
pub(crate) fn kwdes(data: &[u8], decrypt: bool) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() % 8 != 0 {
        return Err(invalid());
    }
    let mut v = permute(&PC1, u64::from_le_bytes(*b"ylzsxkwm"));
    let mut keys = [0; 16];
    for (i, &rotation) in ROTATE_COUNTS.iter().enumerate() {
        let mask = [0, 0x100001, 0x300003][rotation as usize];
        v = ((v & mask) << (28 - rotation)) | ((v & !mask) >> rotation);
        keys[i] = permute(&PC2, v);
    }
    if decrypt {
        keys.reverse();
    }
    let mut out = Vec::with_capacity(data.len());
    for block in data.chunks_exact(8) {
        let value = permute(&INITIAL_PERM, u64::from_le_bytes(block.try_into().unwrap()));
        let (mut l, mut r) = (value & 0xffff_ffff, value >> 32);
        for key in keys {
            let expanded = permute(&EXPANSION, r) ^ key;
            let mut sub = 0u64;
            for s in (0..8).rev() {
                sub = (sub << 4) | S_BOXES[s][((expanded >> (s * 8)) & 0xff) as usize] as u64;
            }
            (l, r) = (r, l ^ permute(&PERM_P, sub));
        }
        out.extend_from_slice(&permute(&INVERSE_PERM, (l << 32) | r).to_le_bytes());
    }
    Ok(out)
}

fn tea_block(block: &[u8], key: &[u8]) -> [u8; 8] {
    let mut y = u32::from_be_bytes(block[..4].try_into().unwrap());
    let mut z = u32::from_be_bytes(block[4..8].try_into().unwrap());
    let k: Vec<u32> = key
        .chunks_exact(4)
        .map(|b| u32::from_be_bytes(b.try_into().unwrap()))
        .collect();
    // golang.org/x/crypto/tea.NewCipherWithRounds(key, 32): 16 Feistel cycles.
    let delta = 0x9e3779b9u32;
    let mut sum = delta.wrapping_mul(16);
    for _ in 0..16 {
        z = z.wrapping_sub(
            (y.wrapping_shl(4).wrapping_add(k[2]))
                ^ (y.wrapping_add(sum))
                ^ (y.wrapping_shr(5).wrapping_add(k[3])),
        );
        y = y.wrapping_sub(
            (z.wrapping_shl(4).wrapping_add(k[0]))
                ^ (z.wrapping_add(sum))
                ^ (z.wrapping_shr(5).wrapping_add(k[1])),
        );
        sum = sum.wrapping_sub(delta);
    }
    let mut out = [0; 8];
    out[..4].copy_from_slice(&y.to_be_bytes());
    out[4..].copy_from_slice(&z.to_be_bytes());
    out
}

fn tencent_tea(data: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    if data.len() < 16 || data.len() % 8 != 0 || key.len() != 16 {
        return Err(invalid());
    }
    let mut previous_cipher = [0u8; 8];
    let mut previous_plain = [0u8; 8];
    let mut plain = Vec::with_capacity(data.len());
    for block in data.chunks_exact(8) {
        let mut input = [0; 8];
        for i in 0..8 {
            input[i] = block[i] ^ previous_plain[i];
        }
        let decoded = tea_block(&input, key);
        for i in 0..8 {
            plain.push(decoded[i] ^ previous_cipher[i]);
        }
        previous_cipher.copy_from_slice(block);
        previous_plain = decoded;
    }
    let padding = (plain[0] & 7) as usize;
    let start = padding + 3;
    let end = plain.len() - 7;
    if start > end || plain[end..].iter().any(|&b| b != 0) {
        return Err(invalid());
    }
    Ok(plain[start..end].to_vec())
}

pub fn derive_key(ekey: &str) -> Result<Vec<u8>> {
    if ekey.len() > 16384 {
        return Err(invalid());
    }
    let raw = STANDARD.decode(ekey).map_err(|_| invalid())?;
    let mut outer = kwdes(&raw, true)?;
    while outer.last() == Some(&0) {
        outer.pop();
    }
    let sec = outer.get(16..).ok_or_else(invalid)?;
    let mut raw = STANDARD.decode(sec).map_err(|_| invalid())?;
    if raw.starts_with(b"QQMusic EncV2,Key:") {
        let first = tencent_tea(&raw[b"QQMusic EncV2,Key:".len()..], b"386ZJY!@#*$%^&)(")?;
        raw = STANDARD
            .decode(tencent_tea(&first, b"**#!(#$%&^a1cZ,T")?)
            .map_err(|_| invalid())?;
    }
    if raw.len() < 24 {
        return Err(invalid());
    }
    let simple = [0x69, 0x56, 0x46, 0x38, 0x2b, 0x20, 0x15, 0x0b];
    let mut key = [0; 16];
    for i in 0..8 {
        key[2 * i] = simple[i];
        key[2 * i + 1] = raw[i];
    }
    let mut result = raw[..8].to_vec();
    result.extend(tencent_tea(&raw[8..], &key)?);
    if result.is_empty() {
        return Err(invalid());
    }
    Ok(result)
}

pub fn decode(data: &mut [u8], key: &[u8], offset: usize) -> Result<()> {
    if key.is_empty() {
        return Err(invalid());
    }
    let n = key.len();
    if n <= 300 {
        for (i, b) in data.iter_mut().enumerate() {
            let mut position = offset + i;
            if position > 0x7fff {
                position %= 0x7fff;
            }
            let index = (position * position + 71214) % n;
            // QMC 的 map 变换是同位数双向移位 OR，不是标准循环右移。
            let shift = ((index as u32 & 7) + 4) % 8;
            *b ^= key[index].wrapping_shl(shift) | key[index].wrapping_shr(shift);
        }
        return Ok(());
    }
    let mut ksa: Vec<u8> = (0..n).map(|i| i as u8).collect();
    let mut j = 0;
    for i in 0..n {
        j = (j + ksa[i] as usize + key[i] as usize) % n;
        ksa.swap(i, j);
    }
    let mut hash = 1u32;
    for &v in key {
        if v == 0 {
            continue;
        }
        let next = hash.wrapping_mul(v as u32);
        if next == 0 || next <= hash {
            break;
        }
        hash = next;
    }
    let skip = |id: usize| -> usize {
        let seed = key[id % n] as usize;
        if seed == 0 {
            0
        } else {
            ((hash as f64 / ((id + 1) * seed) as f64 * 100.0) as u64 % n as u64) as usize
        }
    };
    let mut position = offset;
    let mut processed = 0;
    while processed < data.len() {
        if position < 128 {
            data[processed] ^= key[skip(position)];
            position += 1;
            processed += 1;
            continue;
        }
        let count = (5120 - position % 5120).min(data.len() - processed);
        let mut box_ = ksa.clone();
        let (mut j, mut k) = (0, 0);
        let burn = position % 5120 + skip(position / 5120);
        for i in 0..burn + count {
            j = (j + 1) % n;
            k = (k + box_[j] as usize) % n;
            box_.swap(j, k);
            if i >= burn {
                data[processed + i - burn] ^= box_[(box_[j] as usize + box_[k] as usize) % n];
            }
        }
        position += count;
        processed += count;
    }
    Ok(())
}
