use serde_json::{Value, json};
use tokio::sync::Mutex;

const DEFAULT_REMOTE_TOKEN_URL: &str = "https://get.1lucas1apk.fun/pandora/gettoken";

pub struct PandoraState {
    pub remote_token_url: String,
    pub auth_cache: Mutex<Option<(String, String)>>,
}

impl PandoraState {
    pub fn new(config: &Value) -> Self {
        let cfg = &config["pandora"];
        let remote_token_url = cfg["remoteTokenUrl"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_REMOTE_TOKEN_URL)
            .to_string();
        let auth = cfg["authToken"]
            .as_str()
            .filter(|s| !s.is_empty())
            .zip(cfg["csrfToken"].as_str().filter(|s| !s.is_empty()))
            .map(|(a, c)| (a.to_string(), c.to_string()));
        Self {
            remote_token_url,
            auth_cache: Mutex::new(auth),
        }
    }

    async fn ensure_auth(&self, http: &reqwest::Client) -> Result<(String, String), String> {
        {
            let guard = self.auth_cache.lock().await;
            if let Some(pair) = guard.as_ref() {
                return Ok(pair.clone());
            }
        }
        let remote: Value = http
            .get(&self.remote_token_url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let auth = remote["authToken"]
            .as_str()
            .ok_or_else(|| "pandora: missing authToken".to_string())?
            .to_string();
        let csrf = remote["csrfToken"]
            .as_str()
            .ok_or_else(|| "pandora: missing csrfToken".to_string())?
            .to_string();
        let mut guard = self.auth_cache.lock().await;
        *guard = Some((auth.clone(), csrf.clone()));
        drop(guard);
        Ok((auth, csrf))
    }
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with("pdsearch:") || identifier.contains("pandora.com/")
}

fn map_track(item: &Value) -> Option<Value> {
    if item["type"].as_str() != Some("TR") {
        return None;
    }
    let id = item["pandoraId"].as_str().or_else(|| item["id"].as_str())?;
    let title = item["name"].as_str().unwrap_or("Unknown");
    let author = item["artistName"]
        .as_str()
        .or_else(|| item["programName"].as_str())
        .unwrap_or("Unknown");
    let duration_s = item["duration"]
        .as_u64()
        .or_else(|| item["trackLength"].as_u64())
        .unwrap_or(0);
    let uri = item["shareableUrlPath"]
        .as_str()
        .map(|p| format!("https://www.pandora.com{p}"));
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
            "sourceName": "pandora",
            "artworkUrl": Value::Null,
            "isrc": item["isrc"].as_str()
        },
        "pluginInfo": {}
    }))
}

pub async fn load_item(
    http: &reqwest::Client,
    state: &PandoraState,
    identifier: &str,
) -> Result<Value, String> {
    if let Some(query) = identifier.strip_prefix("pdsearch:") {
        let (auth, csrf) = state.ensure_auth(http).await?;
        let payload = json!({
            "query": query.trim(),
            "types": ["TR"],
            "listener": Value::Null,
            "start": 0,
            "count": 10,
            "annotate": true,
            "searchTime": 0,
            "annotationRecipe": "CLASS_OF_2019"
        });
        let resp: Value = http
            .post("https://www.pandora.com/api/v3/sod/search")
            .header("Cookie", format!("csrftoken={csrf}"))
            .header("X-CsrfToken", &csrf)
            .header("X-AuthToken", &auth)
            .json(&payload)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let tracks: Vec<Value> = resp["annotations"]
            .as_object()
            .map(|map| map.values().filter_map(map_track).collect())
            .unwrap_or_default();
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({ "loadType": "search", "data": tracks }));
    }

    let Some(after) = identifier.split("pandora.com/").nth(1) else {
        return Ok(Value::Null);
    };
    let pandora_id = after
        .split('?')
        .next()
        .unwrap_or(after)
        .split('/')
        .rfind(|s| !s.is_empty())
        .unwrap_or("");
    if !pandora_id.starts_with("TR:") {
        return Ok(Value::Null);
    }

    let (auth, csrf) = state.ensure_auth(http).await?;
    let resp: Value = http
        .post("https://www.pandora.com/api/v1/aesop/getDetails")
        .header("Cookie", format!("csrftoken={csrf}"))
        .header("X-CsrfToken", &csrf)
        .header("X-AuthToken", &auth)
        .json(&json!({ "catalogVersion": 4, "pandoraId": pandora_id }))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let Some(track) = map_track(&resp["annotations"][pandora_id]) else {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    };
    Ok(json!({ "loadType": "track", "data": track }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_pandora_prefixes() {
        assert!(can_handle("pdsearch:imagine dragons"));
        assert!(can_handle("https://www.pandora.com/playlist/PL:123"));
    }
}
