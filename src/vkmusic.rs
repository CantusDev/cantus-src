use serde_json::{Value, json};

const API_BASE: &str = "https://api.vk.com/method";
const API_VERSION: &str = "5.199";
const VK_USER_AGENT: &str = "KateMobileAndroid/56 lite-460 (Android 4.4.2; SDK 19; x86; unknown Android SDK built for x86; en)";

pub struct VkMusicState {
    pub user_token: Option<String>,
}

impl VkMusicState {
    pub fn new(config: &Value) -> Self {
        let user_token = config["vkmusic"]["userToken"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Self { user_token }
    }
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("vksearch:")
        || identifier.starts_with("vkrec:")
        || identifier.contains("vk.com/")
        || identifier.contains("vk.ru/")
}

fn parse_url(identifier: &str) -> Option<(&'static str, String)> {
    let after = identifier
        .split("vk.com/")
        .nth(1)
        .or_else(|| identifier.split("vk.ru/").nth(1))?;
    let path = after.split('?').next().unwrap_or(after);
    if let Some(id) = path.strip_prefix("audio") {
        let id = id.split(&['/', '#'][..]).next().unwrap_or(id);
        return Some(("track", id.to_string()));
    }
    if let Some(rest) = path
        .strip_prefix("music/playlist/")
        .or_else(|| path.strip_prefix("music/album/"))
    {
        let id = rest.split(&['/', '#'][..]).next().unwrap_or(rest);
        return Some(("playlist", id.to_string()));
    }
    if let Some(artist) = path.strip_prefix("artist/") {
        let id = artist.split(&['/', '#'][..]).next().unwrap_or(artist);
        return Some(("artist", id.to_string()));
    }
    None
}

fn map_track(item: &Value) -> Option<Value> {
    let owner_id = item["owner_id"].as_i64()?;
    let id = item["id"].as_i64()?;
    let duration_s = item["duration"].as_u64().unwrap_or(0);
    if duration_s == 0 {
        return None;
    }
    let full_id = format!("{owner_id}_{id}");
    let title = item["title"].as_str().unwrap_or("Unknown").to_string();
    let author = item["artist"].as_str().unwrap_or("Unknown").to_string();
    let uri = Some(format!("https://vk.com/audio{full_id}"));
    let artwork = item["album"]["thumb"]["photo_600"]
        .as_str()
        .or_else(|| item["album"]["thumb"]["photo_300"].as_str())
        .map(str::to_string);
    Some(json!({
        "encoded": "",
        "info": {
            "identifier": full_id,
            "isSeekable": true,
            "author": author,
            "length": duration_s * 1000,
            "isStream": false,
            "position": 0,
            "title": title,
            "uri": uri,
            "sourceName": "vkmusic",
            "artworkUrl": artwork,
            "isrc": Value::Null
        },
        "pluginInfo": {}
    }))
}

async fn call_vk(
    http: &reqwest::Client,
    state: &VkMusicState,
    method: &str,
    extra: &[(&str, &str)],
) -> Result<Value, String> {
    let token = state
        .user_token
        .as_deref()
        .ok_or_else(|| "vkmusic: userToken not configured".to_string())?;
    let mut url =
        reqwest::Url::parse(&format!("{API_BASE}/{method}")).map_err(|e| e.to_string())?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("access_token", token)
            .append_pair("v", API_VERSION);
        for (k, v) in extra {
            q.append_pair(k, v);
        }
    }
    let resp: Value = http
        .get(url)
        .header("User-Agent", VK_USER_AGENT)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    if let Some(msg) = resp["error"]["error_msg"].as_str() {
        return Err(format!("vkmusic API error: {msg}"));
    }
    Ok(resp["response"].clone())
}

async fn search_item(
    http: &reqwest::Client,
    state: &VkMusicState,
    query: &str,
) -> Result<Value, String> {
    let resp = call_vk(
        http,
        state,
        "audio.search",
        &[("q", query.trim()), ("count", "20")],
    )
    .await?;
    let tracks: Vec<Value> = resp["items"]
        .as_array()
        .map_or_default(|arr| arr.iter().filter_map(map_track).collect());
    if tracks.is_empty() {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }
    Ok(json!({ "loadType": "search", "data": tracks }))
}

pub async fn load_item(
    http: &reqwest::Client,
    state: &VkMusicState,
    identifier: &str,
) -> Result<Value, String> {
    if let Some(query) = identifier.strip_prefix("vksearch:") {
        return search_item(http, state, query).await;
    }

    if let Some(audio_id) = identifier.strip_prefix("vkrec:") {
        let resp = call_vk(
            http,
            state,
            "audio.getRecommendations",
            &[("target_audio", audio_id.trim()), ("count", "20")],
        )
        .await?;
        let tracks: Vec<Value> = resp["items"]
            .as_array()
            .map_or_default(|arr| arr.iter().filter_map(map_track).collect());
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({
            "loadType": "playlist",
            "data": {
                "info": { "name": "VK Music Recommendations", "selectedTrack": -1 },
                "pluginInfo": {},
                "tracks": tracks
            }
        }));
    }

    let Some((kind, id)) = parse_url(identifier) else {
        return Ok(Value::Null);
    };
    match kind {
        "track" => {
            let resp = call_vk(http, state, "audio.getById", &[("audios", &id)]).await?;
            let Some(track) = resp.as_array().and_then(|a| a.first()).and_then(map_track) else {
                return Ok(json!({ "loadType": "empty", "data": {} }));
            };
            Ok(json!({ "loadType": "track", "data": track }))
        }
        "artist" => {
            let resp = call_vk(
                http,
                state,
                "audio.getAudiosByArtist",
                &[("artist_id", &id), ("count", "50")],
            )
            .await?;
            let tracks: Vec<Value> = resp["items"]
                .as_array()
                .map_or_default(|arr| arr.iter().filter_map(map_track).collect());
            if tracks.is_empty() {
                return Ok(json!({ "loadType": "empty", "data": {} }));
            }
            Ok(json!({
                "loadType": "playlist",
                "data": {
                    "info": { "name": "VK Artist", "selectedTrack": -1 },
                    "pluginInfo": {},
                    "tracks": tracks
                }
            }))
        }
        "playlist" => {
            let parts: Vec<&str> = id.split('_').collect();
            if parts.len() < 2 {
                return Ok(json!({ "loadType": "empty", "data": {} }));
            }
            let mut params = vec![
                ("owner_id", parts[0]),
                ("album_id", parts[1]),
                ("count", "100"),
            ];
            if let Some(key) = parts.get(2) {
                params.push(("access_key", key));
            }
            let resp = call_vk(http, state, "audio.get", &params).await?;
            let tracks: Vec<Value> = resp["items"]
                .as_array()
                .map_or_default(|arr| arr.iter().filter_map(map_track).collect());
            if tracks.is_empty() {
                return Ok(json!({ "loadType": "empty", "data": {} }));
            }
            Ok(json!({
                "loadType": "playlist",
                "data": {
                    "info": { "name": "VK Playlist", "selectedTrack": -1 },
                    "pluginInfo": {},
                    "tracks": tracks
                }
            }))
        }
        _ => Ok(Value::Null),
    }
}

pub async fn open_stream(
    http: &reqwest::Client,
    state: &VkMusicState,
    identifier: &str,
) -> Result<Value, String> {
    let resp = call_vk(http, state, "audio.getById", &[("audios", identifier)]).await?;
    let url = resp
        .as_array()
        .and_then(|a| a.first())
        .and_then(|t| t["url"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "vkmusic: missing stream url".to_string())?;
    Ok(json!({ "url": url, "hint_ext": "mp3" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vk_urls() {
        assert_eq!(
            parse_url("https://vk.com/audio12345_67890"),
            Some(("track", "12345_67890".into()))
        );
        assert_eq!(
            parse_url("https://vk.com/music/playlist/-2000123_456_abc"),
            Some(("playlist", "-2000123_456_abc".into()))
        );
        assert!(can_handle("vksearch:miyagi"));
    }
}
