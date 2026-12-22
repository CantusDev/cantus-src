use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const DEFAULT_API_URL: &str = "http://140.245.249.138:8081";
const DEFAULT_TOKEN_URL: &str = "http://140.245.249.138:8082/api/token";
const SPOTIFY_API_BASE: &str = "https://api.spotify.com/v1";
const SPOTIFY_CLIENT_API_BASE: &str = "https://spclient.wg.spotify.com/";

pub struct SpotifyState {
    pub api_url: String,
    pub token_url: String,
    cache: Mutex<(String, u64)>,
}

impl SpotifyState {
    pub fn new(config: &Value) -> Self {
        let sp_cfg = config.get("spotify").unwrap_or(config);
        let api_url = sp_cfg
            .get("api_url")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_API_URL)
            .trim_end_matches('/')
            .to_string();
        let token_url = sp_cfg
            .get("anonymous_token_url")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_TOKEN_URL)
            .to_string();
        Self {
            api_url,
            token_url,
            cache: Mutex::new((String::new(), 0)),
        }
    }

    async fn access_token(&self, http: &reqwest::Client) -> Result<String, String> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        let mut guard = self.cache.lock().await;
        if !guard.0.is_empty() && now_ms + 5000 < guard.1 {
            let tok = guard.0.clone();
            drop(guard);
            return Ok(tok);
        }

        let resp: Value = http
            .get(&self.token_url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let token_obj = resp
            .get("access")
            .filter(|v| v.is_object())
            .unwrap_or(&resp);
        let token = token_obj["accessToken"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "spotify: missing accessToken from token endpoint".to_string())?
            .to_string();
        let exp = token_obj["accessTokenExpirationTimestampMs"]
            .as_u64()
            .unwrap_or(now_ms + 300_000);
        *guard = (token.clone(), exp);
        drop(guard);
        Ok(token)
    }
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("spsearch:")
        || identifier.starts_with("sprec:")
        || identifier.contains("open.spotify.com/")
        || identifier.contains("spotify.link/")
}

fn parse_mix_query(query: &str) -> Option<(&str, &str)> {
    let (_, rest) = query.split_once("mix:")?;
    let (seed_type, seed) = rest.split_once(':')?;
    if !matches!(seed_type, "album" | "artist" | "track" | "isrc") {
        return None;
    }
    let seed = seed
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .next()
        .unwrap_or("");
    if seed.is_empty() {
        return None;
    }
    Some((seed_type, seed))
}

fn parse_artists(item: &Value) -> String {
    item["artists"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a.as_str().or_else(|| a["name"].as_str()))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown".to_string())
}

fn map_pulselink_item(item: &Value) -> Value {
    let id = item["id"].as_str().unwrap_or("").to_string();
    let title = item["title"].as_str().unwrap_or("Unknown").to_string();
    let author = parse_artists(item);
    let length = item["duration"].as_u64().unwrap_or(0);
    let artwork = item["artwork"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let isrc = item["isrc"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string);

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
            "uri": format!("https://open.spotify.com/track/{id}"),
            "artworkUrl": artwork,
            "isrc": isrc,
            "sourceName": "spotify"
        },
        "pluginInfo": {}
    })
}

fn map_spotify_api_track(t: &Value) -> Value {
    let id = t["id"].as_str().unwrap_or("").to_string();
    let title = t["name"].as_str().unwrap_or("Unknown").to_string();
    let author = parse_artists(t);
    let length = t["duration_ms"].as_u64().unwrap_or(0);
    let uri = t["external_urls"]["spotify"].as_str().map(str::to_string);
    let artwork = t["album"]["images"]
        .as_array()
        .and_then(|imgs| imgs.first())
        .and_then(|i| i["url"].as_str())
        .map(str::to_string);
    let isrc = t["external_ids"]["isrc"].as_str().map(str::to_string);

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
            "sourceName": "spotify"
        },
        "pluginInfo": {}
    })
}

async fn search_item(
    http: &reqwest::Client,
    state: &SpotifyState,
    query: &str,
) -> Result<Value, String> {
    let resp: Value = http
        .get(format!("{}/api/search", state.api_url))
        .query(&[("q", query.trim())])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let tracks: Vec<Value> = resp["items"]
        .as_array()
        .map_or_default(|arr| arr.iter().map(map_pulselink_item).collect());
    if tracks.is_empty() {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }
    Ok(json!({ "loadType": "search", "data": tracks }))
}

async fn isrc_to_track_id(
    http: &reqwest::Client,
    state: &SpotifyState,
    isrc: &str,
) -> Result<Option<String>, String> {
    let resp: Value = http
        .get(format!("{}/api/search", state.api_url))
        .query(&[("q", format!("isrc:{isrc}"))])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    Ok(resp["items"]
        .as_array()
        .and_then(|items| items.first())
        .and_then(|item| item["id"].as_str())
        .map(str::to_string))
}

async fn load_mix(
    http: &reqwest::Client,
    state: &SpotifyState,
    seed_type: &str,
    seed: &str,
) -> Result<Value, String> {
    let (seed_type, seed) = if seed_type == "isrc" {
        let Some(track_id) = isrc_to_track_id(http, state, seed).await? else {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        };
        ("track", track_id)
    } else {
        (seed_type, seed.to_string())
    };

    let token = state.access_token(http).await?;
    let resp: Value = http
        .get(format!(
            "{SPOTIFY_CLIENT_API_BASE}inspiredby-mix/v2/seed_to_playlist/spotify:{seed_type}:{seed}?response-format=json"
        ))
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let Some(playlist_id) = resp["mediaItems"]
        .as_array()
        .and_then(|items| items.first())
        .and_then(|item| item["uri"].as_str())
        .and_then(|uri| uri.split(':').nth(2))
        .filter(|id| !id.is_empty())
    else {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    };

    let resp: Value = http
        .get(format!("{}/api/resolve", state.api_url))
        .query(&[(
            "url",
            format!("https://open.spotify.com/playlist/{playlist_id}"),
        )])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let tracks: Vec<Value> = resp["items"]
        .as_array()
        .map_or_default(|arr| arr.iter().map(map_pulselink_item).collect());
    if tracks.is_empty() {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }
    let name = resp["name"].as_str().unwrap_or("Spotify Mix").to_string();
    Ok(json!({
        "loadType": "playlist",
        "data": {
            "info": { "name": name, "selectedTrack": -1 },
            "pluginInfo": {},
            "tracks": tracks
        }
    }))
}

pub async fn load_item(
    http: &reqwest::Client,
    state: &SpotifyState,
    identifier: &str,
) -> Result<Value, String> {
    if let Some(query) = identifier.strip_prefix("spsearch:") {
        return search_item(http, state, query).await;
    }

    if let Some(query) = identifier.strip_prefix("sprec:") {
        let query = query.trim();
        if let Some((seed_type, seed)) = parse_mix_query(query) {
            return load_mix(http, state, seed_type, seed).await;
        }
        let token = state.access_token(http).await?;
        let resp: Value = http
            .get(format!("{SPOTIFY_API_BASE}/recommendations?{}", query))
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        if let Some(err) = resp.get("error") {
            let status = err["status"].as_u64().unwrap_or(0);
            let msg = err["message"].as_str().unwrap_or("unknown error");
            return Err(format!("spotify api error ({status}): {msg}"));
        }
        let tracks: Vec<Value> = resp["tracks"]
            .as_array()
            .map_or_default(|arr| arr.iter().map(map_spotify_api_track).collect());
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({
            "loadType": "playlist",
            "data": {
                "info": { "name": "Spotify Recommendations", "selectedTrack": -1 },
                "pluginInfo": {},
                "tracks": tracks
            }
        }));
    }

    let resolved = if identifier.contains("spotify.link/") {
        let no_redir = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        let resp = no_redir
            .head(identifier)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        resp.headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .unwrap_or(identifier)
            .to_string()
    } else {
        identifier.to_string()
    };

    if !resolved.contains("open.spotify.com/") {
        return Ok(Value::Null);
    }

    let resp: Value = http
        .get(format!("{}/api/resolve", state.api_url))
        .query(&[("url", resolved.as_str())])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let tracks: Vec<Value> = resp["items"]
        .as_array()
        .map_or_default(|arr| arr.iter().map(map_pulselink_item).collect());
    if tracks.is_empty() {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }
    if tracks.len() == 1 {
        return Ok(json!({ "loadType": "track", "data": tracks.into_iter().next().unwrap() }));
    }
    let name = resp["name"].as_str().unwrap_or("Spotify").to_string();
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
    state: &SpotifyState,
    identifier: &str,
) -> Result<Value, String> {
    let token = state.access_token(http).await?;
    let resp: Value = http
        .get(format!("{SPOTIFY_API_BASE}/tracks/{identifier}"))
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let preview = resp["preview_url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "spotify: no preview_url available (use mirror/YouTube)".to_string())?;
    Ok(json!({ "url": preview, "hint_ext": "mp3" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_pulselink_item() {
        let item = json!({
            "id": "3dPtXHP0oXQ4HCWHsOA9js",
            "title": "夜に駆ける",
            "artists": ["YOASOBI"],
            "duration": 261_013,
            "artwork": "https://i.scdn.co/image/test",
            "isrc": "JPP301900716"
        });
        let mapped = map_pulselink_item(&item);
        assert_eq!(mapped["info"]["author"], "YOASOBI");
        assert_eq!(mapped["info"]["sourceName"], "spotify");
        assert!(can_handle("spsearch:yoasobi"));
    }

    #[test]
    fn parses_mix_queries() {
        assert_eq!(
            parse_mix_query("mix:track:4PTG3Z6ehGkBFwjybzWkR8?si=abc"),
            Some(("track", "4PTG3Z6ehGkBFwjybzWkR8"))
        );
        assert_eq!(
            parse_mix_query("mix:album:4aawyAB9vmqN3uQ7FjRGTy"),
            Some(("album", "4aawyAB9vmqN3uQ7FjRGTy"))
        );
        assert_eq!(
            parse_mix_query("mix:isrc:US-ABC-12-34567"),
            Some(("isrc", "US-ABC-12-34567"))
        );
        assert_eq!(parse_mix_query("mix:playlist:abc"), None);
        assert_eq!(parse_mix_query("mix:track:"), None);
        assert_eq!(parse_mix_query("seed_tracks=abc"), None);
    }
}
