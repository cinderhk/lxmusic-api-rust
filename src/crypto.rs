//! Platform request encodings, adapted from MeoProject/lx-music-api-server (MIT).
use aes::{
    Aes128,
    cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use md5::{Digest, Md5};
use serde_json::Value;
use sha1::Sha1;
use std::collections::BTreeMap;

pub fn md5_hex(data: impl AsRef<[u8]>) -> String {
    hex::encode(Md5::digest(data.as_ref()))
}

pub fn netease_eapi(path: &str, value: &Value) -> String {
    let text = value.to_string();
    let digest = md5_hex(format!("nobody{path}use{text}md5forencrypt"));
    let mut data = format!("{path}-36cd479b6b5-{text}-36cd479b6b5-{digest}").into_bytes();
    let pad = 16 - data.len() % 16;
    data.extend(std::iter::repeat_n(pad as u8, pad));
    let cipher = Aes128::new_from_slice(b"e82ckenh8dichen8").unwrap();
    for block in data.chunks_exact_mut(16) {
        cipher.encrypt_block(GenericArray::from_mut_slice(block));
    }
    hex::encode_upper(data)
}

pub fn tencent_sign(payload: &str) -> String {
    let digest = Sha1::digest(payload.as_bytes());
    let hash = hex::encode_upper(digest);
    let part1: String = [23, 14, 6, 36, 16, 7, 19]
        .iter()
        .map(|&i| hash.as_bytes()[i] as char)
        .collect();
    let part2: String = [16, 1, 32, 12, 19, 27, 8, 5]
        .iter()
        .map(|&i| hash.as_bytes()[i] as char)
        .collect();
    let scramble = [
        89, 39, 179, 150, 218, 82, 58, 252, 177, 52, 186, 123, 120, 64, 242, 133, 143, 161, 121,
        179,
    ];
    let bytes: Vec<u8> = digest.iter().zip(scramble).map(|(&a, b)| a ^ b).collect();
    let middle = STANDARD.encode(bytes).replace(['/', '+', '='], "");
    format!("zzc{part1}{middle}{part2}").to_ascii_lowercase()
}

pub fn kugou_sign(params: &BTreeMap<String, String>) -> String {
    let joined = params
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<String>();
    md5_hex(format!(
        "OIlwieks28dk2k092lksi2UIkp{joined}OIlwieks28dk2k092lksi2UIkp"
    ))
}
