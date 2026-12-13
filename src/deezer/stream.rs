use super::{API_BASE, DeezerState};
use base64::Engine as _;
use blowfish::Blowfish;
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use md5::{Digest, Md5};
use reqwest::cookie::Jar;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const PRIVATE_API_BASE: &str = "https://www.deezer.com/ajax/gw-light.php";
const MEDIA_BASE: &str = "https://media.deezer.com/v1";
const CHUNK_SIZE: usize = 2048;
const BLOWFISH_IV: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

pub fn track_decryption_key(track_id: &str, master_key: &str) -> Result<[u8; 16], String> {
    let mk = master_key.as_bytes();
    if mk.len() != 16 {
        return Err("deezer: master_decryption_key must be 16 bytes".into());
    }
    let hex = format!("{:x}", Md5::digest(track_id.as_bytes()));
    let md5_bytes = hex.as_bytes();
    let mut key = [0u8; 16];
    for i in 0..16 {
        key[i] = md5_bytes[i] ^ md5_bytes[i + 16] ^ mk[i];
    }
    Ok(key)
}

pub fn decrypt_deezer_stream(encrypted: &[u8], key: &[u8; 16]) -> Result<Vec<u8>, String> {
    let mut out = encrypted.to_vec();
    for (idx, chunk) in out.chunks_mut(CHUNK_SIZE).enumerate() {
        if idx % 3 == 0 && chunk.len() == CHUNK_SIZE {
            let mut dec = cbc::Decryptor::<Blowfish>::new_from_slices(key, &BLOWFISH_IV)
                .map_err(|e| format!("blowfish init failed: {e}"))?;
            for block in chunk.as_chunks_mut::<8>().0 {
                dec.decrypt_block_mut(block.into());
            }
        }
    }
    Ok(out)
}

async fn get_deezer_session(
    state: &DeezerState,
    arl: &str,
    address: Option<std::net::IpAddr>,
) -> Result<(reqwest::Client, String, String), String> {
    let now_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    {
        let guard = state.session_cache.lock().await;
        if let Some((cached_address, client, api_token, license_token, exp)) = guard.as_ref()
            && *cached_address == address
            && now_s < *exp
        {
            return Ok((client.clone(), api_token.clone(), license_token.clone()));
        }
    }

    let jar = Arc::new(Jar::default());
    let deezer_url = "https://www.deezer.com".parse::<reqwest::Url>().unwrap();
    jar.add_cookie_str(
        &format!("arl={arl}; Domain=.deezer.com; Path=/"),
        &deezer_url,
    );
    let mut builder = reqwest::Client::builder().cookie_provider(jar);
    if let Some(address) = address {
        builder = builder.local_address(address);
    }
    let client = builder.build().map_err(|e| e.to_string())?;

    let user_data: Value = client
        .get(format!(
            "{PRIVATE_API_BASE}?method=deezer.getUserData&input=3&api_version=1.0&api_token="
        ))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let api_token = user_data["results"]["checkForm"]
        .as_str()
        .ok_or_else(|| "deezer: missing api_token (check arl)".to_string())?
        .to_string();
    let license_token = user_data["results"]["USER"]["OPTIONS"]["license_token"]
        .as_str()
        .ok_or_else(|| "deezer: missing license_token (check arl)".to_string())?
        .to_string();

    let mut guard = state.session_cache.lock().await;
    *guard = Some((
        address,
        client.clone(),
        api_token.clone(),
        license_token.clone(),
        now_s + 3600,
    ));
    drop(guard);
    Ok((client, api_token, license_token))
}

async fn open_full_stream(
    state: &DeezerState,
    arl: &str,
    master_key: &str,
    identifier: &str,
    address: Option<std::net::IpAddr>,
) -> Result<Value, String> {
    let (client, api_token, license_token) = get_deezer_session(state, arl, address).await?;

    let song_data: Value = client
        .post(format!(
            "{PRIVATE_API_BASE}?method=song.getData&input=3&api_version=1.0&api_token={api_token}"
        ))
        .json(&json!({ "sng_id": identifier }))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let track_token = song_data["results"]["TRACK_TOKEN"]
        .as_str()
        .ok_or_else(|| "deezer: missing TRACK_TOKEN".to_string())?;

    let formats_json: Vec<Value> = state
        .formats
        .iter()
        .map(|f| json!({ "cipher": "BF_CBC_STRIPE", "format": f }))
        .collect();

    let media_resp: Value = client
        .post(format!("{MEDIA_BASE}/get_url"))
        .json(&json!({
            "license_token": license_token,
            "media": [{ "type": "FULL", "formats": formats_json }],
            "track_tokens": [track_token]
        }))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let media = &media_resp["data"][0]["media"][0];
    let format = media["format"].as_str().unwrap_or("MP3_128");
    let media_url = media["sources"][0]["url"]
        .as_str()
        .ok_or_else(|| "deezer: missing media stream URL".to_string())?;

    let encrypted = client
        .get(media_url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .bytes()
        .await
        .map_err(|e| e.to_string())?;

    let key = track_decryption_key(identifier, master_key)?;
    let decrypted = decrypt_deezer_stream(&encrypted, &key)?;
    let hint_ext = if format == "FLAC" { "flac" } else { "mp3" };

    Ok(json!({
        "bytes_base64": base64::engine::general_purpose::STANDARD.encode(&decrypted),
        "hint_ext": hint_ext
    }))
}

pub async fn open_stream(
    http: &reqwest::Client,
    state: &DeezerState,
    identifier: &str,
    address: Option<std::net::IpAddr>,
) -> Result<Value, String> {
    if let (Some(arl), Some(mk)) = (&state.arl, &state.master_decryption_key) {
        return open_full_stream(state, arl, mk, identifier, address).await;
    }

    let resp: Value = http
        .get(format!("{API_BASE}/track/{identifier}"))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let preview = resp["preview"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "deezer: no preview stream available (arl/master_decryption_key not configured)"
                .to_string()
        })?;
    Ok(json!({ "url": preview, "hint_ext": "mp3" }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cbc::cipher::BlockEncryptMut;

    #[test]
    fn blowfish_cbc_stripe_roundtrip() {
        let key = track_decryption_key("3135556", "0123456789abcdef").unwrap();
        let plain = vec![0x42u8; CHUNK_SIZE * 2];
        let mut encrypted = plain.clone();
        let mut enc = cbc::Encryptor::<Blowfish>::new_from_slices(&key, &BLOWFISH_IV).unwrap();
        for block in encrypted[..CHUNK_SIZE].as_chunks_mut::<8>().0 {
            enc.encrypt_block_mut(block.into());
        }
        assert_ne!(encrypted[..CHUNK_SIZE], plain[..CHUNK_SIZE]);
        let decrypted = decrypt_deezer_stream(&encrypted, &key).unwrap();
        assert_eq!(decrypted, plain);
    }
}
