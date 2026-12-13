mod stream;

pub use stream::open_stream;

use serde_json::{Value, json};
use tokio::sync::Mutex;

const API_BASE: &str = "https://api.deezer.com";

type SessionCache = Mutex<
    Option<(
        Option<std::net::IpAddr>,
        reqwest::Client,
        String,
        String,
        u64,
    )>,
>;

pub struct DeezerState {
    pub arl: Option<String>,
    pub master_decryption_key: Option<String>,
    pub formats: Vec<String>,
    pub(crate) session_cache: SessionCache,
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
            .or_else(|| dz_cfg.get("masterDecryptionKey"))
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
        return Some(
            async {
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
                    .map_or_default(|arr| arr.iter().map(map_track).collect());
                if tracks.is_empty() {
                    return Ok(json!({ "loadType": "empty", "data": {} }));
                }
                Ok(json!({ "loadType": "search", "data": tracks }))
            }
            .await,
        );
    }

    if let Some(isrc) = identifier.strip_prefix("dzisrc:") {
        return Some(
            async {
                let resp: Value = http
                    .get(format!(
                        "{API_BASE}/track/isrc:{}",
                        isrc.trim().trim_matches('"')
                    ))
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
            }
            .await,
        );
    }

    if let Some(rec) = identifier.strip_prefix("dzrec:") {
        return Some(
            async {
                let artist_id = rec
                    .trim()
                    .strip_prefix("artist=")
                    .unwrap_or_else(|| rec.trim());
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
                    .map_or_default(|arr| arr.iter().map(map_track).collect());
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
            }
            .await,
        );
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
        let resp = no_redir
            .get(identifier)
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
                .map_or_default(|arr| arr.iter().map(map_track).collect());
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
}
