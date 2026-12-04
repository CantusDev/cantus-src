use md5::{Digest, Md5};
use serde_json::{Value, json};

const API_BASE: &str = "https://api.music.yandex.net";

pub struct YandexMusicState {
    pub access_token: Option<String>,
}

impl YandexMusicState {
    pub fn new(config: &Value) -> Self {
        let access_token = config["yandexmusic"]["accessToken"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Self { access_token }
    }
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("ymsearch:")
        || identifier.starts_with("ymrec:")
        || identifier.contains("music.yandex.")
}

fn parse_url(identifier: &str) -> Option<(&'static str, String, Option<String>)> {
    let after = identifier.split("music.yandex.").nth(1)?;
    let (_, path) = after.split_once('/')?;
    let path = path.split('?').next().unwrap_or(path);
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    match parts.as_slice() {
        ["users", user, "playlists", kind_id, ..] => {
            Some(("user_playlist", (*user).to_string(), Some((*kind_id).to_string())))
        }
        ["playlists", uuid, ..] => Some(("playlist_uuid", (*uuid).to_string(), None)),
        ["album", _, "track", track_id, ..] | ["track", track_id, ..] => {
            Some(("track", (*track_id).to_string(), None))
        }
        ["album", album_id, ..] => Some(("album", (*album_id).to_string(), None)),
        ["artist", artist_id, ..] => Some(("artist", (*artist_id).to_string(), None)),
        _ => None,
    }
}

fn map_track(track: &Value) -> Option<Value> {
    let id = track["id"].to_string().trim_matches('"').to_string();
    let duration_ms = track["durationMs"].as_u64().unwrap_or(0);
    if duration_ms == 0 {
        return None;
    }
    let title = track["title"].as_str().unwrap_or("Unknown").to_string();
    let artists: Vec<&str> = track["artists"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|a| a["name"].as_str()).collect())
        .unwrap_or_default();
    let author = if artists.is_empty() {
        "Unknown".to_string()
    } else {
        artists.join(", ")
    };
    let uri = Some(format!("https://music.yandex.ru/track/{id}"));
    let artwork = track["coverUri"]
        .as_str()
        .map(|c| format!("https://{}", c.replace("%%", "400x400")));
    Some(json!({
        "encoded": "",
        "info": {
            "identifier": id,
            "isSeekable": true,
            "author": author,
            "length": duration_ms,
            "isStream": false,
            "position": 0,
            "title": title,
            "uri": uri,
            "sourceName": "yandexmusic",
            "artworkUrl": artwork,
            "isrc": Value::Null
        },
        "pluginInfo": {}
    }))
}

async fn get_json(
    http: &reqwest::Client,
    state: &YandexMusicState,
    url: &str,
) -> Result<Value, String> {
    let token = state
        .access_token
        .as_deref()
        .ok_or_else(|| "yandexmusic: accessToken not configured".to_string())?;
    let resp = http
        .get(url)
        .header("Authorization", format!("OAuth {token}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Ok(Value::Null);
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn load_item(
    http: &reqwest::Client,
    state: &YandexMusicState,
    identifier: &str,
) -> Result<Value, String> {
    if let Some(query) = identifier.strip_prefix("ymsearch:") {
        let mut url = reqwest::Url::parse(&format!("{API_BASE}/search"))
            .map_err(|e| e.to_string())?;
        url.query_pairs_mut()
            .append_pair("text", query.trim())
            .append_pair("type", "track")
            .append_pair("page", "0");
        let resp = get_json(http, state, url.as_str()).await?;
        let tracks: Vec<Value> = resp["result"]["tracks"]["results"]
            .as_array()
            .map(|arr| arr.iter().filter_map(map_track).collect())
            .unwrap_or_default();
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({ "loadType": "search", "data": tracks }));
    }

    if let Some(track_id) = identifier.strip_prefix("ymrec:") {
        let url = format!("{API_BASE}/tracks/{}/similar", track_id.trim());
        let resp = get_json(http, state, &url).await?;
        let tracks: Vec<Value> = resp["result"]["similarTracks"]
            .as_array()
            .map(|arr| arr.iter().filter_map(map_track).collect())
            .unwrap_or_default();
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({
            "loadType": "playlist",
            "data": {
                "info": { "name": "Yandex Music Recommendations", "selectedTrack": -1 },
                "pluginInfo": {},
                "tracks": tracks
            }
        }));
    }

    let Some((kind, id1, id2)) = parse_url(identifier) else {
        return Ok(Value::Null);
    };
    let url = match kind {
        "track" => format!("{API_BASE}/tracks/{id1}"),
        "album" => format!("{API_BASE}/albums/{id1}/with-tracks"),
        "artist" => format!("{API_BASE}/artists/{id1}/tracks?page-size=50"),
        "playlist_uuid" => format!("{API_BASE}/playlist/{id1}"),
        "user_playlist" => {
            let kind_id = id2.unwrap_or_default();
            format!("{API_BASE}/users/{id1}/playlists/{kind_id}")
        }
        _ => return Ok(Value::Null),
    };
    let resp = get_json(http, state, &url).await?;
    let result = &resp["result"];
    if kind == "track" {
        let Some(track) = result
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(map_track)
        else {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        };
        return Ok(json!({ "loadType": "track", "data": track }));
    }

    let tracks: Vec<Value> = match kind {
        "album" => result["volumes"]
            .as_array()
            .map(|vols| {
                vols.iter()
                    .filter_map(|v| v.as_array())
                    .flatten()
                    .filter_map(map_track)
                    .collect()
            })
            .unwrap_or_default(),
        "artist" => result["tracks"]
            .as_array()
            .map(|arr| arr.iter().filter_map(map_track).collect())
            .unwrap_or_default(),
        _ => result["tracks"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| map_track(&item["track"]))
                    .collect()
            })
            .unwrap_or_default(),
    };
    if tracks.is_empty() {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }
    let name = result["title"].as_str().unwrap_or("Yandex Music").to_string();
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
    state: &YandexMusicState,
    identifier: &str,
) -> Result<Value, String> {
    let url = format!("{API_BASE}/tracks/{identifier}/download-info");
    let info = get_json(http, state, &url).await?;
    let items = info["result"]
        .as_array()
        .ok_or_else(|| "yandexmusic: no download info".to_string())?;
    let best = items
        .iter()
        .filter(|i| i["codec"].as_str() == Some("mp3"))
        .max_by_key(|i| i["bitrateInKbps"].as_u64().unwrap_or(0))
        .or_else(|| items.first())
        .ok_or_else(|| "yandexmusic: empty download info".to_string())?;
    let download_info_url = best["downloadInfoUrl"]
        .as_str()
        .ok_or_else(|| "yandexmusic: missing downloadInfoUrl".to_string())?;

    let token = state.access_token.as_deref().unwrap_or("");
    let xml = http
        .get(format!("{download_info_url}&format=json"))
        .header("Authorization", format!("OAuth {token}"))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json::<Value>()
        .await
        .map_err(|e| e.to_string())?;

    let host = xml["host"].as_str().ok_or("yandexmusic: missing host")?;
    let path = xml["path"].as_str().ok_or("yandexmusic: missing path")?;
    let ts = xml["ts"].as_str().ok_or("yandexmusic: missing ts")?;
    let s = xml["s"].as_str().ok_or("yandexmusic: missing s")?;
    let sign_input = format!("XGRlBW9FXlekgbPrRHuSiA{}{}", path.trim_start_matches('/'), s);
    let sign = format!("{:x}", Md5::digest(sign_input.as_bytes()));
    let direct_url = format!("https://{host}/get-mp3/{sign}/{ts}{path}");
    Ok(json!({ "url": direct_url, "hint_ext": "mp3" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yandex_urls() {
        assert_eq!(
            parse_url("https://music.yandex.ru/album/123/track/456"),
            Some(("track", "456".into(), None))
        );
        assert_eq!(
            parse_url("https://music.yandex.com/users/user1/playlists/42"),
            Some(("user_playlist", "user1".into(), Some("42".into())))
        );
        assert!(can_handle("ymsearch:kino"));
    }
}
