use base64::Engine as _;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const API_BASE: &str = "https://api.music.apple.com/v1";

pub struct AppleMusicState {
    pub country_code: String,
    token_cache: Mutex<Option<(String, String, u64)>>,
}

impl AppleMusicState {
    pub fn new(config: &Value) -> Self {
        let am_cfg = config.get("applemusic").unwrap_or(config);
        let country_code = am_cfg
            .get("country_code")
            .or_else(|| am_cfg.get("countryCode"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("us")
            .to_lowercase();
        let initial_token = am_cfg
            .get("media_api_token")
            .or_else(|| am_cfg.get("mediaAPIToken"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .and_then(|t| parse_jwt_token(t).ok());
        Self {
            country_code,
            token_cache: Mutex::new(initial_token),
        }
    }

    async fn get_token(&self, http: &reqwest::Client) -> Result<(String, String), String> {
        let now_s = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        {
            let guard = self.token_cache.lock().await;
            if let Some((tok, origin, exp)) = guard.as_ref()
                && now_s + 5 < *exp
            {
                return Ok((tok.clone(), origin.clone()));
            }
        }

        let html = http
            .get("https://music.apple.com")
            .send()
            .await
            .map_err(|e| e.to_string())?
            .text()
            .await
            .map_err(|e| e.to_string())?;

        let script_path = extract_index_script(&html)
            .ok_or_else(|| "applemusic: failed to locate index js bundle".to_string())?;
        let script_url = format!("https://music.apple.com{script_path}");

        let js = http
            .get(&script_url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .text()
            .await
            .map_err(|e| e.to_string())?;

        let jwt = extract_jwt(&js)
            .ok_or_else(|| "applemusic: failed to extract media API token".to_string())?;
        let parsed = parse_jwt_token(&jwt)?;
        let (tok, origin, _) = parsed.clone();
        *self.token_cache.lock().await = Some(parsed);
        Ok((tok, origin))
    }
}

fn extract_index_script(html: &str) -> Option<&str> {
    let mut rest = html;
    while let Some(pos) = rest.find("/assets/index") {
        let candidate = &rest[pos..];
        if let Some(end) = candidate.find('"') {
            let path = &candidate[..end];
            if path
                .rsplit('.')
                .next()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("js"))
            {
                return Some(path);
            }
        }
        rest = &rest[pos + 13..];
    }
    None
}

const fn is_jwt_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.'
}

fn extract_jwt(js: &str) -> Option<String> {
    let bytes = js.as_bytes();
    let mut i = 0;
    while let Some(pos) = js[i..].find("eyJ") {
        let start = i + pos;
        let mut end = start;
        while end < bytes.len() && is_jwt_char(bytes[end]) {
            end += 1;
        }
        let cand = &js[start..end];
        if cand.split('.').count() == 3 && cand.len() > 60 {
            return Some(cand.to_string());
        }
        i = start + 3;
    }
    None
}

fn parse_jwt_token(jwt: &str) -> Result<(String, String, u64), String> {
    let payload_b64 = jwt
        .split('.')
        .nth(1)
        .ok_or_else(|| "applemusic: invalid JWT".to_string())?;
    let payload_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(payload_b64))
        .map_err(|e| format!("applemusic: JWT decode failed: {e}"))?;
    let payload: Value = serde_json::from_slice(&payload_bytes).map_err(|e| e.to_string())?;
    let origin = payload["root_https_origin"][0]
        .as_str()
        .unwrap_or("https://music.apple.com")
        .to_string();
    let exp = payload["exp"].as_u64().unwrap_or(0);
    Ok((jwt.to_string(), origin, exp))
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("amsearch:") || identifier.contains("music.apple.com/")
}

fn parse_url(identifier: &str, default_cc: &str) -> Option<(String, &'static str, String)> {
    let after_host = identifier.split("music.apple.com/").nth(1)?;
    let (path_only, query) = match after_host.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (after_host, None),
    };
    let parts: Vec<&str> = path_only.split('/').filter(|s| !s.is_empty()).collect();
    // Format: /{cc}/{type}/{slug?}/{id} or /{type}/{slug?}/{id}
    let (cc, slice) = if parts.first().is_some_and(|s| s.len() == 2) {
        (parts[0].to_string(), &parts[1..])
    } else {
        (default_cc.to_string(), parts.as_slice())
    };
    let (kind, id) = match slice {
        [k, _, id, ..] | [k, id] => (*k, (*id).to_string()),
        _ => return None,
    };

    if kind == "album"
        && let Some(q) = query
        && let Some(song_id) = q.split('&').find_map(|kv| kv.strip_prefix("i="))
        && !song_id.is_empty()
    {
        return Some((cc, "song", song_id.to_string()));
    }

    let mapped = match kind {
        "song" => "song",
        "album" => "album",
        "playlist" => "playlist",
        "artist" => "artist",
        _ => return None,
    };
    Some((cc, mapped, id))
}

fn format_artwork(art: &Value) -> Option<String> {
    let url = art["url"].as_str()?;
    let w = art["width"].as_u64().unwrap_or(1000).to_string();
    let h = art["height"].as_u64().unwrap_or(1000).to_string();
    let mut out = String::with_capacity(url.len());
    let mut rest = url;
    while let Some(pos) = rest.find('{') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(end) = after.find('}') {
            match &after[..end] {
                "w" => out.push_str(&w),
                "h" => out.push_str(&h),
                other => {
                    out.push('{');
                    out.push_str(other);
                    out.push('}');
                }
            }
            rest = &after[end + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    Some(out)
}

fn map_track(item: &Value) -> Value {
    let attrs = &item["attributes"];
    let id = item["id"].as_str().unwrap_or("").to_string();
    let title = attrs["name"].as_str().unwrap_or("Unknown").to_string();
    let author = attrs["artistName"]
        .as_str()
        .unwrap_or("Unknown")
        .to_string();
    let length = attrs["durationInMillis"].as_u64().unwrap_or(0);
    let uri = attrs["url"].as_str().map(str::to_string);
    let artwork = format_artwork(&attrs["artwork"]);
    let isrc = attrs["isrc"].as_str().map(str::to_string);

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
            "sourceName": "applemusic"
        },
        "pluginInfo": {}
    })
}

async fn fetch_api(
    http: &reqwest::Client,
    state: &AppleMusicState,
    url: &str,
) -> Result<Value, String> {
    let (token, origin) = state.get_token(http).await?;
    let origin_header = if origin.starts_with("http") {
        origin
    } else {
        format!("https://{origin}")
    };
    http.get(url)
        .bearer_auth(&token)
        .header("Origin", origin_header)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())
}

pub async fn load_item(
    http: &reqwest::Client,
    state: &AppleMusicState,
    identifier: &str,
) -> Result<Value, String> {
    if let Some(query) = identifier.strip_prefix("amsearch:") {
        let (token, origin) = state.get_token(http).await?;
        let origin_header = if origin.starts_with("http") {
            origin
        } else {
            format!("https://{origin}")
        };
        let resp: Value = http
            .get(format!("{API_BASE}/catalog/{}/search", state.country_code))
            .bearer_auth(&token)
            .header("Origin", origin_header)
            .query(&[("term", query.trim()), ("types", "songs"), ("limit", "25")])
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let tracks: Vec<Value> = resp["results"]["songs"]["data"]
            .as_array()
            .map_or_default(|arr| arr.iter().map(map_track).collect());
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({ "loadType": "search", "data": tracks }));
    }

    let Some((cc, kind, id)) = parse_url(identifier, &state.country_code) else {
        return Ok(Value::Null);
    };

    let url = match kind {
        "song" => format!("{API_BASE}/catalog/{cc}/songs/{id}"),
        "album" => format!("{API_BASE}/catalog/{cc}/albums/{id}"),
        "playlist" => format!("{API_BASE}/catalog/{cc}/playlists/{id}"),
        "artist" => format!("{API_BASE}/catalog/{cc}/artists/{id}/view/top-songs"),
        _ => return Ok(Value::Null),
    };

    let resp = fetch_api(http, state, &url).await?;
    let data = &resp["data"];
    if data.as_array().is_none_or(Vec::is_empty) {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }

    match kind {
        "song" => Ok(json!({ "loadType": "track", "data": map_track(&data[0]) })),
        "artist" => {
            let tracks: Vec<Value> = data
                .as_array()
                .map_or_default(|arr| arr.iter().map(map_track).collect());
            Ok(json!({
                "loadType": "playlist",
                "data": {
                    "info": { "name": "Apple Music Artist Top Songs", "selectedTrack": -1 },
                    "pluginInfo": {},
                    "tracks": tracks
                }
            }))
        }
        "album" | "playlist" => {
            let item = &data[0];
            let name = item["attributes"]["name"]
                .as_str()
                .unwrap_or("Apple Music")
                .to_string();
            let tracks: Vec<Value> = item["relationships"]["tracks"]["data"]
                .as_array()
                .map_or_default(|arr| arr.iter().map(map_track).collect());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_apple_music_urls() {
        assert_eq!(
            parse_url(
                "https://music.apple.com/us/album/starboy/1440871397?i=1440871401",
                "us"
            ),
            Some(("us".into(), "song", "1440871401".into()))
        );
        assert_eq!(
            parse_url(
                "https://music.apple.com/id/playlist/top-100/pl.u-1234",
                "us"
            ),
            Some(("id".into(), "playlist", "pl.u-1234".into()))
        );
        assert!(can_handle("amsearch:yoasobi"));
    }
}
