use serde_json::{Value, json};

const DEFAULT_API_BASE: &str = "https://gaanapi-wine.vercel.app/api";

pub struct GaanaState {
    pub api_base: String,
}

impl GaanaState {
    pub fn new(config: &Value) -> Self {
        let raw = config["gaana"]["apiUrl"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(DEFAULT_API_BASE)
            .trim()
            .trim_end_matches('/');
        let api_base = if raw.ends_with("/api") {
            raw.to_string()
        } else {
            format!("{raw}/api")
        };
        Self { api_base }
    }
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("gnsearch:") || identifier.contains("gaana.com/")
}

fn map_track(track: &Value) -> Option<Value> {
    let title = track["title"]
        .as_str()
        .or_else(|| track["name"].as_str())?
        .to_string();
    let id = track["track_id"]
        .as_str()
        .or_else(|| track["id"].as_str())
        .or_else(|| track["seokey"].as_str())
        .map(str::to_string)
        .or_else(|| track["track_id"].as_u64().map(|n| n.to_string()))?;
    let duration_s = track["duration"]
        .as_u64()
        .or_else(|| track["duration"].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0);
    if duration_s == 0 {
        return None;
    }
    let author = track["artists"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a["name"].as_str().or_else(|| a.as_str()))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty())
        .or_else(|| track["artist"].as_str().map(str::to_string))
        .unwrap_or_else(|| "Unknown".to_string());
    let uri = track["song_url"]
        .as_str()
        .or_else(|| track["url"].as_str())
        .map_or_else(|| format!("https://gaana.com/song/{id}"), str::to_string);
    let artwork = track["artworkUrl"]
        .as_str()
        .or_else(|| track["artwork"].as_str())
        .map(str::to_string);
    Some(json!({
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
            "sourceName": "gaana",
            "artworkUrl": artwork,
            "isrc": track["isrc"].as_str()
        },
        "pluginInfo": {}
    }))
}

async fn get_json(http: &reqwest::Client, url: &str) -> Result<Value, String> {
    let resp = http
        .get(url)
        .header("Origin", "https://gaana.com")
        .header("Referer", "https://gaana.com/")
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
    state: &GaanaState,
    identifier: &str,
) -> Result<Value, String> {
    if let Some(query) = identifier.strip_prefix("gnsearch:") {
        let mut url = reqwest::Url::parse(&format!("{}/search/songs", state.api_base))
            .map_err(|e| e.to_string())?;
        url.query_pairs_mut()
            .append_pair("q", query.trim())
            .append_pair("limit", "10");
        let resp = get_json(http, url.as_str()).await?;
        let data = if resp["data"].is_null() {
            &resp
        } else {
            &resp["data"]
        };
        let tracks: Vec<Value> = data
            .as_array()
            .or_else(|| data["tracks"].as_array())
            .map_or_default(|arr| arr.iter().filter_map(map_track).collect());
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({ "loadType": "search", "data": tracks }));
    }

    let Some(after) = identifier.split("gaana.com/").nth(1) else {
        return Ok(Value::Null);
    };
    let path = after.split('?').next().unwrap_or(after);
    let mut parts = path.split('/').filter(|s| !s.is_empty());
    let (Some(kind), Some(seokey)) = (parts.next(), parts.next()) else {
        return Ok(Value::Null);
    };
    if kind == "song" {
        let resp = get_json(http, &format!("{}/songs?seokey={seokey}", state.api_base)).await?;
        let data = if resp["data"].is_null() {
            &resp
        } else {
            &resp["data"]
        };
        let Some(track) = map_track(data) else {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        };
        return Ok(json!({ "loadType": "track", "data": track }));
    }
    Ok(Value::Null)
}

pub async fn open_stream(
    http: &reqwest::Client,
    state: &GaanaState,
    identifier: &str,
) -> Result<Value, String> {
    let resp = get_json(
        http,
        &format!("{}/stream/{identifier}?quality=high", state.api_base),
    )
    .await?;
    let data = if resp["data"].is_null() {
        &resp
    } else {
        &resp["data"]
    };
    let url = data["url"]
        .as_str()
        .or_else(|| data["stream_url"].as_str())
        .or_else(|| data["hlsUrl"].as_str())
        .ok_or_else(|| "gaana: missing stream url".to_string())?;
    Ok(json!({ "url": url, "hint_ext": "mp4" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_api_url() {
        let st =
            GaanaState::new(&json!({ "gaana": { "apiUrl": "https://gaanapi-wine.vercel.app/" } }));
        assert_eq!(st.api_base, "https://gaanapi-wine.vercel.app/api");
        assert!(can_handle("gnsearch:tum hi ho"));
    }
}
