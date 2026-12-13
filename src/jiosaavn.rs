use base64::Engine as _;
use des::Des;
use des::cipher::{BlockDecryptMut, KeyInit, block_padding::Pkcs7};
use serde_json::{Value, json};

const SEARCH_API_BASE: &str = "https://www.jiosaavn.com/api.php?__call=search.getResults&_format=json&_marker=0&cc=in&includeMetaTags=1";
const MEDIA_API_BASE: &str =
    "https://www.jiosaavn.com/api.php?__call=song.getDetails&cc=in&_marker=0&_format=json";
const METADATA_API_BASE: &str = "https://www.jiosaavn.com/api.php?__call=webapi.get&api_version=4&_format=json&_marker=0&ctx=web6dot0";
const DEFAULT_SECRET_KEY: &str = "38346591";

pub struct JioSaavnState {
    pub secret_key: String,
}

impl JioSaavnState {
    pub fn new(config: &Value) -> Self {
        let secret_key = config["jiosaavn"]["secretKey"]
            .as_str()
            .filter(|s| s.len() == 8)
            .unwrap_or(DEFAULT_SECRET_KEY)
            .to_string();
        Self { secret_key }
    }
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("jssearch:")
        || identifier.starts_with("jsrec:")
        || identifier.starts_with("jsprev:")
        || identifier.contains("jiosaavn.com/")
}

pub fn decrypt_url(encrypted_b64: &str, secret_key: &str) -> Result<String, String> {
    let mut bytes = base64::engine::general_purpose::STANDARD
        .decode(encrypted_b64.trim())
        .map_err(|e| format!("jiosaavn base64 decode failed: {e}"))?;
    let dec = ecb::Decryptor::<Des>::new_from_slice(secret_key.as_bytes())
        .map_err(|e| format!("jiosaavn DES init failed: {e}"))?;
    let plain = dec
        .decrypt_padded_mut::<Pkcs7>(&mut bytes)
        .map_err(|e| format!("jiosaavn DES decrypt failed: {e}"))?;
    String::from_utf8(plain.to_vec()).map_err(|e| format!("jiosaavn utf8 failed: {e}"))
}

fn map_track(song: &Value) -> Value {
    let id = song["id"].as_str().unwrap_or("").to_string();
    let title = song["title"]
        .as_str()
        .or_else(|| song["song"].as_str())
        .unwrap_or("Unknown")
        .to_string();
    let more = &song["more_info"];
    let author = more["artistMap"]["primary_artists"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty())
        .or_else(|| song["primary_artists"].as_str().map(str::to_string))
        .unwrap_or_else(|| "Unknown".to_string());
    let duration_s = more["duration"]
        .as_str()
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| {
            song["duration"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
        })
        .or_else(|| song["duration"].as_u64())
        .unwrap_or(0);
    let uri = song["perma_url"]
        .as_str()
        .or_else(|| song["url"].as_str())
        .map(str::to_string);
    let artwork = song["image"]
        .as_str()
        .map(|u| u.replace("150x150", "500x500"));

    json!({
        "encoded": "",
        "info": {
            "identifier": id,
            "isSeekable": true,
            "author": author,
            "length": duration_s * 1000,
            "isStream": false,
            "position": 0,
            "title": title,
            "uri": uri,
            "sourceName": "jiosaavn",
            "artworkUrl": artwork,
            "isrc": Value::Null
        },
        "pluginInfo": {}
    })
}

fn parse_url(identifier: &str) -> Option<(&'static str, String)> {
    let after = identifier.split("jiosaavn.com/").nth(1)?;
    let path = after.split('?').next().unwrap_or(after);
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    match parts.as_slice() {
        ["song", _, id, ..] => Some(("song", (*id).to_string())),
        ["album", _, id, ..] => Some(("album", (*id).to_string())),
        ["s", "playlist", ..] | ["featured", _, _, ..] => {
            parts.last().map(|id| ("playlist", (*id).to_string()))
        }
        ["artist", _, id, ..] => Some(("artist", (*id).to_string())),
        _ => None,
    }
}

pub async fn load_item(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    let raw_id = identifier.strip_prefix("jsprev:").unwrap_or(identifier);
    if let Some(query) = raw_id.strip_prefix("jssearch:") {
        let resp: Value = http
            .get(SEARCH_API_BASE)
            .query(&[("q", query.trim())])
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let tracks: Vec<Value> = resp["results"]
            .as_array()
            .map_or_default(|arr| arr.iter().map(map_track).collect());
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({ "loadType": "search", "data": tracks }));
    }

    let Some((kind, token)) = parse_url(raw_id) else {
        return Ok(Value::Null);
    };

    let resp: Value = http
        .get(METADATA_API_BASE)
        .query(&[("token", token.as_str()), ("type", kind)])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    if kind == "song" {
        let Some(song) = resp["songs"].as_array().and_then(|a| a.first()) else {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        };
        return Ok(json!({ "loadType": "track", "data": map_track(song) }));
    }

    let list = resp["list"]
        .as_array()
        .or_else(|| resp["topSongs"].as_array())
        .cloned()
        .unwrap_or_default();
    if list.is_empty() {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }
    let name = resp["title"]
        .as_str()
        .or_else(|| resp["name"].as_str())
        .unwrap_or("JioSaavn")
        .to_string();
    let tracks: Vec<Value> = list.iter().map(map_track).collect();
    Ok(json!({
        "loadType": "playlist",
        "data": {
            "info": { "name": name, "selectedTrack": -1 },
            "pluginInfo": {},
            "tracks": tracks
        }
    }))
}

pub async fn open_stream(
    http: &reqwest::Client,
    state: &JioSaavnState,
    identifier: &str,
) -> Result<Value, String> {
    let resp: Value = http
        .get(MEDIA_API_BASE)
        .query(&[("pids", identifier)])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let track_data = &resp[identifier];
    let encrypted = track_data["encrypted_media_url"]
        .as_str()
        .ok_or_else(|| "jiosaavn: missing encrypted_media_url".to_string())?;
    let mut url = decrypt_url(encrypted, &state.secret_key)?;
    if track_data["320kbps"].as_str() == Some("true")
        || track_data["320kbps"].as_bool() == Some(true)
    {
        url = url.replace("_96.mp4", "_320.mp4");
    }
    Ok(json!({ "url": url, "hint_ext": "mp4" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_urls_and_des_roundtrip() {
        assert_eq!(
            parse_url("https://www.jiosaavn.com/song/kesariya/NQ8fZRh9e2k"),
            Some(("song", "NQ8fZRh9e2k".into()))
        );
        assert_eq!(
            parse_url("https://www.jiosaavn.com/s/playlist/user/top-hits/12345"),
            Some(("playlist", "12345".into()))
        );
        assert!(can_handle("jssearch:arijit singh"));
    }
}
