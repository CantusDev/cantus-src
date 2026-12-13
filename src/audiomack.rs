use base64::Engine as _;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

const API_BASE: &str = "https://api.audiomack.com/v1";
const CONSUMER_KEY: &str = "audiomack-web";
const CONSUMER_SECRET: &str = "bd8a07e9f23fbe9d808646b730f89b8e";

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("admsearch:") || identifier.contains("audiomack.com/")
}

fn strict_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(char::from(*b));
            }
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

fn signed_url(method: &str, base_url: &str, params: &[(&str, &str)]) -> Result<String, String> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
        .to_string();
    let nonce = format!("{ts}a1b2c3d4");

    let mut all = BTreeMap::new();
    for (k, v) in params {
        all.insert((*k).to_string(), (*v).to_string());
    }
    all.insert("oauth_consumer_key".into(), CONSUMER_KEY.into());
    all.insert("oauth_nonce".into(), nonce);
    all.insert("oauth_signature_method".into(), "HMAC-SHA1".into());
    all.insert("oauth_timestamp".into(), ts);
    all.insert("oauth_version".into(), "1.0".into());

    let param_str: String = all
        .iter()
        .map(|(k, v)| format!("{}={}", strict_encode(k), strict_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let base = format!(
        "{}&{}&{}",
        method.to_ascii_uppercase(),
        strict_encode(base_url),
        strict_encode(&param_str)
    );
    let key = format!("{}&", strict_encode(CONSUMER_SECRET));
    let mut mac = Hmac::<Sha1>::new_from_slice(key.as_bytes()).map_err(|e| e.to_string())?;
    mac.update(base.as_bytes());
    let sig = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    Ok(format!(
        "{base_url}?{param_str}&oauth_signature={}",
        strict_encode(&sig)
    ))
}

fn map_track(item: &Value) -> Option<Value> {
    let id = item["id"]
        .as_str()
        .map(str::to_string)
        .or_else(|| item["id"].as_u64().map(|n| n.to_string()))?;
    let title = item["title"].as_str().unwrap_or("Unknown").to_string();
    let author = item["artist"]
        .as_str()
        .or_else(|| item["uploader"]["name"].as_str())
        .unwrap_or("Unknown")
        .to_string();
    let duration_s = item["duration"]
        .as_u64()
        .or_else(|| item["duration"].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0);
    let uri = item["url_slug"].as_str().map(|slug| {
        let up = item["uploader"]["url_slug"].as_str().unwrap_or("artist");
        format!("https://audiomack.com/{up}/song/{slug}")
    });
    let artwork = item["image"].as_str().map(str::to_string);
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
            "sourceName": "audiomack",
            "artworkUrl": artwork,
            "isrc": item["isrc"].as_str()
        },
        "pluginInfo": {}
    }))
}

pub async fn load_item(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    if let Some(query) = identifier.strip_prefix("admsearch:") {
        let url = signed_url(
            "GET",
            &format!("{API_BASE}/search"),
            &[
                ("q", query.trim()),
                ("limit", "10"),
                ("show", "music"),
                ("sort", "popular"),
                ("page", "1"),
                ("section", "/search"),
            ],
        )?;
        let resp: Value = http
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let tracks: Vec<Value> = resp["results"].as_array().map_or_default(|arr| {
            arr.iter()
                .filter(|i| {
                    i["type"]
                        .as_str()
                        .is_some_and(|t| t.eq_ignore_ascii_case("song"))
                })
                .filter_map(map_track)
                .collect()
        });
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({ "loadType": "search", "data": tracks }));
    }

    let Some(after) = identifier.split("audiomack.com/").nth(1) else {
        return Ok(Value::Null);
    };
    let path = after.split('?').next().unwrap_or(after);
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 3 && parts[1] == "song" {
        let url = signed_url(
            "GET",
            &format!("{API_BASE}/music/song/{}/{}", parts[0], parts[2]),
            &[("section", path)],
        )?;
        let resp: Value = http
            .get(&url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let Some(track) = map_track(&resp["results"]) else {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        };
        return Ok(json!({ "loadType": "track", "data": track }));
    }
    Ok(Value::Null)
}

pub async fn open_stream(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    let url = signed_url(
        "GET",
        &format!("{API_BASE}/music/play/{identifier}"),
        &[("environment", "desktop-web"), ("section", "/search")],
    )?;
    let resp: Value = http
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let data = resp["results"]
        .as_object()
        .map_or(&resp, |_| &resp["results"]);
    let stream_url = data["signedUrl"]
        .as_str()
        .or_else(|| data["signed_url"].as_str())
        .or_else(|| data["url"].as_str())
        .or_else(|| data["stream_url"].as_str())
        .ok_or_else(|| "audiomack: missing stream url".to_string())?;
    Ok(json!({ "url": stream_url, "hint_ext": "mp3" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_audiomack_request() {
        let u = signed_url(
            "GET",
            &format!("{API_BASE}/search"),
            &[("q", "hello world")],
        )
        .unwrap();
        assert!(u.contains("oauth_signature="));
        assert!(can_handle("admsearch:hello"));
    }
}
