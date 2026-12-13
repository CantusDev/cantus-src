use serde_json::{Value, json};

const PUBLIC_API_BASE: &str = "https://api.tidal.com/v1";
const DEFAULT_TIDAL_TOKEN: &str = "i4ZDjcyhed7Mu47q";
const USER_AGENT: &str = "TIDAL/3704 CFNetwork/1220.1 Darwin/20.3.0";

pub struct TidalState {
    pub token: String,
    pub country_code: String,
}

impl TidalState {
    pub fn new(config: &Value) -> Self {
        let cfg = &config["tidal"];
        let token = cfg["token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_TIDAL_TOKEN)
            .to_string();
        let country_code = cfg["countryCode"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("US")
            .to_string();
        Self {
            token,
            country_code,
        }
    }
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("tdsearch:")
        || identifier.starts_with("tdrec:")
        || identifier.contains("tidal.com/")
}

fn parse_url(identifier: &str) -> Option<(&'static str, String)> {
    let after = identifier.split("tidal.com/").nth(1)?;
    let path = after.split('?').next().unwrap_or(after);
    let path = path.strip_prefix("browse/").unwrap_or(path);
    let mut parts = path.split('/').filter(|s| !s.is_empty());
    let kind = match parts.next()? {
        "track" => "track",
        "album" => "album",
        "playlist" => "playlist",
        "mix" => "mix",
        _ => return None,
    };
    let id = parts.next()?.to_string();
    Some((kind, id))
}

fn map_track(audio: &Value) -> Option<Value> {
    let duration_s = audio["duration"].as_u64()?;
    if duration_s == 0 {
        return None;
    }
    let id = audio["id"].to_string().trim_matches('"').to_string();
    let title = audio["title"].as_str().unwrap_or("Unknown").to_string();
    let uri = audio["url"].as_str().map(str::to_string);
    let artists: Vec<&str> = audio["artists"]
        .as_array()
        .map_or_default(|arr| arr.iter().filter_map(|a| a["name"].as_str()).collect());
    let author = if artists.is_empty() {
        "Unknown".to_string()
    } else {
        artists.join(", ")
    };
    let artwork_url = audio["album"]["cover"].as_str().map_or_else(
        || "https://tidal.com/_nuxt/img/logos.d8ce10b.jpg".to_string(),
        |c| {
            format!(
                "https://resources.tidal.com/images/{}/1280x1280.jpg",
                c.replace('-', "/")
            )
        },
    );
    let isrc = audio["isrc"].as_str().map(str::to_string);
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
            "sourceName": "tidal",
            "artworkUrl": artwork_url,
            "isrc": isrc
        },
        "pluginInfo": {}
    }))
}

async fn get_json(http: &reqwest::Client, state: &TidalState, url: &str) -> Result<Value, String> {
    let resp = http
        .get(url)
        .header("user-agent", USER_AGENT)
        .header("x-tidal-token", &state.token)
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
    state: &TidalState,
    identifier: &str,
) -> Result<Value, String> {
    if let Some(query) = identifier.strip_prefix("tdsearch:") {
        let mut url =
            reqwest::Url::parse(&format!("{PUBLIC_API_BASE}/search")).map_err(|e| e.to_string())?;
        url.query_pairs_mut()
            .append_pair("query", query.trim())
            .append_pair("offset", "0")
            .append_pair("limit", "6")
            .append_pair("countryCode", &state.country_code);
        let json = get_json(http, state, url.as_str()).await?;
        let tracks: Vec<Value> = json["tracks"]["items"]
            .as_array()
            .map_or_default(|arr| arr.iter().filter_map(map_track).collect());
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({ "loadType": "search", "data": tracks }));
    }

    if let Some(track_id) = identifier.strip_prefix("tdrec:") {
        let url = format!(
            "{PUBLIC_API_BASE}/tracks/{}?countryCode={}",
            track_id.trim(),
            state.country_code
        );
        let track_json = get_json(http, state, &url).await?;
        let Some(mix_id) = track_json["mixes"]["TRACK_MIX"].as_str() else {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        };
        return load_mix(http, state, mix_id).await;
    }

    let Some((kind, id)) = parse_url(identifier) else {
        return Ok(Value::Null);
    };

    match kind {
        "track" => {
            let url = format!(
                "{PUBLIC_API_BASE}/tracks/{id}?countryCode={}",
                state.country_code
            );
            let json = get_json(http, state, &url).await?;
            Ok(map_track(&json).map_or_else(
                || json!({ "loadType": "empty", "data": {} }),
                |t| json!({ "loadType": "track", "data": t }),
            ))
        }
        "mix" => load_mix(http, state, &id).await,
        "album" | "playlist" => {
            let url = format!(
                "{PUBLIC_API_BASE}/{kind}s/{id}/tracks?countryCode={}&limit=120",
                state.country_code
            );
            let json = get_json(http, state, &url).await?;
            let tracks: Vec<Value> = json["items"]
                .as_array()
                .map_or_default(|arr| arr.iter().filter_map(map_track).collect());
            if tracks.is_empty() {
                return Ok(json!({ "loadType": "empty", "data": {} }));
            }
            Ok(json!({
                "loadType": "playlist",
                "data": {
                    "info": { "name": format!("Tidal {kind}"), "selectedTrack": -1 },
                    "pluginInfo": {},
                    "tracks": tracks
                }
            }))
        }
        _ => Ok(Value::Null),
    }
}

async fn load_mix(
    http: &reqwest::Client,
    state: &TidalState,
    mix_id: &str,
) -> Result<Value, String> {
    let url = format!(
        "{PUBLIC_API_BASE}/mixes/{mix_id}/items?countryCode={}&limit=100",
        state.country_code
    );
    let json = get_json(http, state, &url).await?;
    let tracks: Vec<Value> = json["items"].as_array().map_or_default(|arr| {
        arr.iter()
            .filter_map(|item| map_track(&item["item"]))
            .collect()
    });
    if tracks.is_empty() {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }
    Ok(json!({
        "loadType": "playlist",
        "data": {
            "info": { "name": "Tidal Mix", "selectedTrack": -1 },
            "pluginInfo": {},
            "tracks": tracks
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tidal_urls() {
        assert_eq!(
            parse_url("https://tidal.com/browse/track/12345"),
            Some(("track", "12345".into()))
        );
        assert_eq!(
            parse_url("https://listen.tidal.com/album/999?u=1"),
            Some(("album", "999".into()))
        );
        assert!(can_handle("tdsearch:daft punk"));
    }
}
