use md5::{Digest, Md5};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

const API_URL: &str = "https://www.qobuz.com/api.json/0.2";

pub struct QobuzState {
    pub user_oauth_token: Option<String>,
    pub app_id: Option<String>,
    pub app_secret: Option<String>,
}

impl QobuzState {
    pub fn new(config: &Value) -> Self {
        let cfg = &config["qobuz"];
        Self {
            user_oauth_token: cfg["userOauthToken"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            app_id: cfg["appId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            app_secret: cfg["appSecret"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        }
    }
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("qbsearch:")
        || identifier.starts_with("qbisrc:")
        || identifier.starts_with("qbrec:")
        || identifier.contains("qobuz.com/")
}

fn parse_url(identifier: &str) -> Option<(&'static str, String)> {
    let after = identifier.split("qobuz.com/").nth(1)?;
    let path = after.split('?').next().unwrap_or(after);
    let mut parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if parts.first().is_some_and(|p| p.len() == 5 && p.contains('-')) {
        parts.remove(0);
    }
    let kind = match *parts.first()? {
        "track" => "track",
        "album" => "album",
        "playlist" => "playlist",
        "artist" => "artist",
        _ => return None,
    };
    let id = (*parts.last()?).to_string();
    Some((kind, id))
}

fn map_track(item: &Value) -> Value {
    let id = item["id"].to_string().trim_matches('"').to_string();
    let title = item["title"].as_str().unwrap_or("Unknown").to_string();
    let author = item["performer"]["name"]
        .as_str()
        .or_else(|| item["album"]["artist"]["name"].as_str())
        .unwrap_or("Unknown")
        .to_string();
    let duration_s = item["duration"].as_u64().unwrap_or(0);
    let artwork = item["album"]["image"]["large"].as_str().map(str::to_string);
    let isrc = item["isrc"].as_str().map(str::to_string);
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
            "uri": format!("https://open.qobuz.com/track/{id}"),
            "sourceName": "qobuz",
            "artworkUrl": artwork,
            "isrc": isrc
        },
        "pluginInfo": {}
    })
}

async fn get_json(http: &reqwest::Client, state: &QobuzState, url: &str) -> Result<Value, String> {
    let app_id = state
        .app_id
        .as_deref()
        .ok_or_else(|| "qobuz: appId not configured".to_string())?;
    let mut req = http.get(url).header("X-App-Id", app_id);
    if let Some(tok) = state.user_oauth_token.as_deref() {
        req = req.header("X-User-Auth-Token", tok);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Ok(Value::Null);
    }
    resp.json().await.map_err(|e| e.to_string())
}

pub async fn load_item(
    http: &reqwest::Client,
    state: &QobuzState,
    identifier: &str,
) -> Result<Value, String> {
    if let Some(query) = identifier.strip_prefix("qbsearch:") {
        let mut url = reqwest::Url::parse(&format!("{API_URL}/track/search"))
            .map_err(|e| e.to_string())?;
        url.query_pairs_mut()
            .append_pair("query", query.trim())
            .append_pair("limit", "20");
        let resp = get_json(http, state, url.as_str()).await?;
        let tracks: Vec<Value> = resp["tracks"]["items"]
            .as_array()
            .map(|arr| arr.iter().map(map_track).collect())
            .unwrap_or_default();
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({ "loadType": "search", "data": tracks }));
    }

    if let Some(isrc) = identifier.strip_prefix("qbisrc:") {
        let mut url = reqwest::Url::parse(&format!("{API_URL}/track/search"))
            .map_err(|e| e.to_string())?;
        url.query_pairs_mut()
            .append_pair("query", isrc.trim())
            .append_pair("limit", "1");
        let resp = get_json(http, state, url.as_str()).await?;
        let Some(first) = resp["tracks"]["items"].as_array().and_then(|a| a.first()) else {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        };
        return Ok(json!({ "loadType": "track", "data": map_track(first) }));
    }

    let Some((kind, id)) = parse_url(identifier) else {
        return Ok(Value::Null);
    };
    let url = match kind {
        "track" => format!("{API_URL}/track/get?track_id={id}"),
        "album" => format!("{API_URL}/album/get?album_id={id}"),
        "playlist" => format!("{API_URL}/playlist/get?playlist_id={id}&extra=tracks"),
        "artist" => format!("{API_URL}/artist/get?artist_id={id}&extra=tracks"),
        _ => return Ok(Value::Null),
    };
    let resp = get_json(http, state, &url).await?;
    if kind == "track" {
        if resp["id"].is_null() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({ "loadType": "track", "data": map_track(&resp) }));
    }
    let tracks: Vec<Value> = resp["tracks"]["items"]
        .as_array()
        .map(|arr| arr.iter().map(map_track).collect())
        .unwrap_or_default();
    if tracks.is_empty() {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }
    let name = resp["title"]
        .as_str()
        .or_else(|| resp["name"].as_str())
        .unwrap_or("Qobuz")
        .to_string();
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
    state: &QobuzState,
    identifier: &str,
) -> Result<Value, String> {
    let secret = state
        .app_secret
        .as_deref()
        .ok_or_else(|| "qobuz: appSecret not configured".to_string())?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let raw_sig = format!("trackgetFileUrlformat_id27intentstreamtrack_id{identifier}{ts}{secret}");
    let sig = format!("{:x}", Md5::digest(raw_sig.as_bytes()));
    let url = format!(
        "{API_URL}/track/getFileUrl?track_id={identifier}&format_id=27&intent=stream&request_ts={ts}&request_sig={sig}"
    );
    let resp = get_json(http, state, &url).await?;
    let stream_url = resp["url"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "qobuz: missing stream url".to_string())?;
    Ok(json!({ "url": stream_url, "hint_ext": "flac" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_qobuz_urls() {
        assert_eq!(
            parse_url("https://open.qobuz.com/track/123456"),
            Some(("track", "123456".into()))
        );
        assert_eq!(
            parse_url("https://www.qobuz.com/us-en/album/some-name/abc123"),
            Some(("album", "abc123".into()))
        );
        assert!(can_handle("qbsearch:daft punk"));
    }
}
