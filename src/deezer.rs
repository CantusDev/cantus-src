use base64::Engine as _;
use blowfish::Blowfish;
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use md5::{Digest, Md5};
use reqwest::cookie::Jar;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const API_BASE: &str = "https://api.deezer.com";
const PRIVATE_API_BASE: &str = "https://www.deezer.com/ajax/gw-light.php";
const MEDIA_BASE: &str = "https://media.deezer.com/v1";
const CHUNK_SIZE: usize = 2048;
const BLOWFISH_IV: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

pub struct DeezerState {
    pub arl: Option<String>,
    pub master_decryption_key: Option<String>,
    pub formats: Vec<String>,
    session_cache: Mutex<Option<(reqwest::Client, String, String, u64)>>,
}

impl DeezerState {
    pub fn new(config: &Value) -> Self {
        let dz_cfg = config.get("deezer").unwrap_or(config);
        let arl = dz_cfg
            .get("arl")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let master_decryption_key = dz_cfg
            .get("master_decryption_key")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let formats = dz_cfg
            .get("formats")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| vec!["MP3_128".into(), "MP3_64".into()]);

        Self {
            arl,
            master_decryption_key,
            formats,
            session_cache: Mutex::new(None),
        }
    }
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("dzsearch:")
        || identifier.starts_with("dzisrc:")
        || identifier.starts_with("dzrec:")
        || identifier.contains("deezer.com/")
        || identifier.contains("deezer.page.link/")
}

fn parse_url_kind_id(identifier: &str) -> Option<(&'static str, String)> {
    let path = identifier.split("deezer.com/").nth(1)?;
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let (kind, id_raw) = match parts.as_slice() {
        [k, id, ..] if matches!(*k, "track" | "album" | "playlist" | "artist") => (*k, *id),
        [_, k, id, ..] if matches!(*k, "track" | "album" | "playlist" | "artist") => (*k, *id),
        _ => return None,
    };
    let id = id_raw.split('?').next()?.to_string();
    Some((
        match kind {
            "track" => "track",
            "album" => "album",
            "artist" => "artist",
            _ => "playlist",
        },
        id,
    ))
}

fn map_track(t: &Value) -> Value {
    let id = t["id"].to_string();
    let title = t["title"].as_str().unwrap_or("Unknown").to_string();
    let author = t["artist"]["name"]
        .as_str()
        .unwrap_or("Unknown")
        .to_string();
    let length = t["duration"].as_u64().unwrap_or(0) * 1000;
    let uri = t["link"].as_str().map(str::to_string);
    let artwork = t["album"]["cover_xl"]
        .as_str()
        .or_else(|| t["album"]["cover_medium"].as_str())
        .map(str::to_string);
    let isrc = t["isrc"].as_str().map(str::to_string);

    json!({
        "encoded": "",
        "info": {
            "identifier": id,
            "isSeekable": true,
            "author": author,
            "length": length,
            "isStream": false,
            "position": 0,
            "title": title,
            "uri": uri,
            "artworkUrl": artwork,
            "isrc": isrc,
            "sourceName": "deezer"
        },
        "pluginInfo": {}
    })
}

async fn load_prefix(http: &reqwest::Client, identifier: &str) -> Option<Result<Value, String>> {
    if let Some(query) = identifier.strip_prefix("dzsearch:") {
        return Some(async {
            let resp: Value = http
                .get(format!("{API_BASE}/search"))
                .query(&[("q", query.trim())])
                .send()
                .await
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            let tracks: Vec<Value> = resp["data"]
                .as_array()
                .map(|arr| arr.iter().map(map_track).collect())
                .unwrap_or_default();
            if tracks.is_empty() {
                return Ok(json!({ "loadType": "empty", "data": {} }));
            }
            Ok(json!({ "loadType": "search", "data": tracks }))
        }.await);
    }

    if let Some(isrc) = identifier.strip_prefix("dzisrc:") {
        return Some(async {
            let resp: Value = http
                .get(format!("{API_BASE}/track/isrc:{}", isrc.trim()))
                .send()
                .await
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            if resp.get("error").is_some() {
                return Ok(json!({ "loadType": "empty", "data": {} }));
            }
            Ok(json!({ "loadType": "track", "data": map_track(&resp) }))
        }.await);
    }

    if let Some(rec) = identifier.strip_prefix("dzrec:") {
        return Some(async {
            let artist_id = rec.trim().strip_prefix("artist=").unwrap_or_else(|| rec.trim());
            let resp: Value = http
                .get(format!("{API_BASE}/artist/{artist_id}/radio"))
                .send()
                .await
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            let tracks: Vec<Value> = resp["data"]
                .as_array()
                .map(|arr| arr.iter().map(map_track).collect())
                .unwrap_or_default();
            if tracks.is_empty() {
                return Ok(json!({ "loadType": "empty", "data": {} }));
            }
            Ok(json!({
                "loadType": "playlist",
                "data": {
                    "info": { "name": "Deezer Recommendations", "selectedTrack": -1 },
                    "pluginInfo": {},
                    "tracks": tracks
                }
            }))
        }.await);
    }

    None
}

pub async fn load_item(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    if let Some(res) = load_prefix(http, identifier).await {
        return res;
    }

    let resolved = if identifier.contains("deezer.page.link/") {
        let no_redir = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        let resp = no_redir.get(identifier).send().await.map_err(|e| e.to_string())?;
        resp.headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .unwrap_or(identifier)
            .to_string()
    } else {
        identifier.to_string()
    };

    let Some((kind, id)) = parse_url_kind_id(&resolved) else {
        return Ok(Value::Null);
    };

    let url = match kind {
        "artist" => format!("{API_BASE}/artist/{id}/top?limit=50"),
        _ => format!("{API_BASE}/{kind}/{id}"),
    };
    let resp: Value = http
        .get(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    if resp.get("error").is_some() {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }

    match kind {
        "track" => Ok(json!({ "loadType": "track", "data": map_track(&resp) })),
        "artist" => {
            let tracks: Vec<Value> = resp["data"]
                .as_array()
                .map(|arr| arr.iter().map(map_track).collect())
                .unwrap_or_default();
            Ok(json!({
                "loadType": "playlist",
                "data": {
                    "info": { "name": "Deezer Artist Top Tracks", "selectedTrack": -1 },
                    "pluginInfo": {},
                    "tracks": tracks
                }
            }))
        }
        "album" | "playlist" => {
            let name = resp["title"].as_str().unwrap_or("Deezer").to_string();
            let tracks: Vec<Value> = resp["tracks"]["data"]
                .as_array()
                .map(|arr| arr.iter().map(map_track).collect())
                .unwrap_or_default();
            Ok(json!({
                "loadType": "playlist",
                "data": {
                    "info": { "name": name, "selectedTrack": -1 },
                    "pluginInfo": {},
                    "tracks": tracks
                }
            }))
        }
        _ => Ok(Value::Null),
    }
}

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
) -> Result<(reqwest::Client, String, String), String> {
    let now_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    {
        let guard = state.session_cache.lock().await;
        if let Some((client, api_token, license_token, exp)) = guard.as_ref()
            && now_s < *exp
        {
            return Ok((client.clone(), api_token.clone(), license_token.clone()));
        }
    }

    let jar = Arc::new(Jar::default());
    let deezer_url = "https://www.deezer.com".parse::<reqwest::Url>().unwrap();
    jar.add_cookie_str(&format!("arl={arl}; Domain=.deezer.com; Path=/"), &deezer_url);
    let client = reqwest::Client::builder()
        .cookie_provider(jar)
        .build()
        .map_err(|e| e.to_string())?;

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
    *guard = Some((client.clone(), api_token.clone(), license_token.clone(), now_s + 3600));
    drop(guard);
    Ok((client, api_token, license_token))
}

async fn open_full_stream(
    state: &DeezerState,
    arl: &str,
    master_key: &str,
    identifier: &str,
) -> Result<Value, String> {
    let (client, api_token, license_token) = get_deezer_session(state, arl).await?;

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
) -> Result<Value, String> {
    if let (Some(arl), Some(mk)) = (&state.arl, &state.master_decryption_key) {
        return open_full_stream(state, arl, mk, identifier).await;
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
        .ok_or_else(|| "deezer: no preview stream available (arl/master_decryption_key not configured)".to_string())?;
    Ok(json!({ "url": preview, "hint_ext": "mp3" }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cbc::cipher::BlockEncryptMut;

    #[test]
    fn parses_deezer_urls() {
        assert_eq!(
            parse_url_kind_id("https://www.deezer.com/track/3135556?utm_source=x"),
            Some(("track", "3135556".into()))
        );
        assert_eq!(
            parse_url_kind_id("https://www.deezer.com/en/album/302127"),
            Some(("album", "302127".into()))
        );
        assert!(can_handle("dzsearch:daft punk"));
    }

    #[test]
    fn blowfish_cbc_stripe_roundtrip() {
        let key = track_decryption_key("3135556", "0123456789abcdef").unwrap();
        let plain = vec![0x42u8; CHUNK_SIZE * 2];
        let mut encrypted = plain.clone();
        // Only chunk 0 (idx % 3 == 0 && len == 2048) is encrypted.
        let mut enc = cbc::Encryptor::<Blowfish>::new_from_slices(&key, &BLOWFISH_IV).unwrap();
        for block in encrypted[..CHUNK_SIZE].as_chunks_mut::<8>().0 {
            enc.encrypt_block_mut(block.into());
        }
        assert_ne!(encrypted[..CHUNK_SIZE], plain[..CHUNK_SIZE]);
        let decrypted = decrypt_deezer_stream(&encrypted, &key).unwrap();
        assert_eq!(decrypted, plain);
    }
}
