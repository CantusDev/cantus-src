use serde_json::{Value, json};
use tokio::process::Command;

pub struct YtdlpState {
    pub enabled: bool,
    pub path: String,
    pub search_limit: u64,
}

impl YtdlpState {
    pub fn new(config: &Value) -> Self {
        let cfg = &config["ytdlp"];
        let enabled = cfg["enabled"].as_bool().unwrap_or(false)
            || config["sources"]["ytdlp"].as_bool().unwrap_or(false);
        let path = cfg["path"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("yt-dlp")
            .to_string();
        let search_limit = cfg["searchLimit"].as_u64().unwrap_or(10).max(1);
        Self {
            enabled,
            path,
            search_limit,
        }
    }
}

pub fn can_handle(state: &YtdlpState, identifier: &str) -> bool {
    state.enabled
        && (identifier.starts_with("ytsearch:")
            || identifier.contains("youtube.com/")
            || identifier.contains("youtu.be/"))
}

fn map_entry(entry: &Value) -> Value {
    let id = entry["id"].as_str().unwrap_or("");
    let title = entry["title"].as_str().unwrap_or("Unknown");
    let author = entry["uploader"]
        .as_str()
        .or_else(|| entry["channel"].as_str())
        .unwrap_or("Unknown");
    let duration_s = entry["duration"].as_u64().unwrap_or(0);
    let url = entry["webpage_url"]
        .as_str()
        .or_else(|| entry["url"].as_str())
        .map_or_else(
            || format!("https://www.youtube.com/watch?v={id}"),
            str::to_string,
        );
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
            "uri": url,
            "sourceName": "youtube",
            "artworkUrl": entry["thumbnail"].as_str(),
            "isrc": Value::Null
        },
        "pluginInfo": {}
    })
}

pub async fn load_item(state: &YtdlpState, identifier: &str) -> Result<Value, String> {
    let target = identifier.strip_prefix("ytsearch:").map_or_else(
        || identifier.to_string(),
        |q| format!("ytsearch{}:{}", state.search_limit, q.trim()),
    );
    let output = Command::new(&state.path)
        .args([
            "-q",
            "--no-warnings",
            "--flat-playlist",
            "--skip-download",
            "-J",
            &target,
        ])
        .output()
        .await
        .map_err(|e| format!("yt-dlp exec failed: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).to_string());
    }
    let val: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    if let Some(entries) = val["entries"].as_array() {
        let tracks: Vec<Value> = entries.iter().map(map_entry).collect();
        if tracks.is_empty() {
            return Ok(json!({ "loadType": "empty", "data": {} }));
        }
        return Ok(json!({ "loadType": "search", "data": tracks }));
    }
    Ok(json!({ "loadType": "track", "data": map_entry(&val) }))
}

pub async fn open_stream(state: &YtdlpState, identifier: &str) -> Result<Value, String> {
    let target = if identifier.starts_with("http") {
        identifier.to_string()
    } else {
        format!("https://www.youtube.com/watch?v={identifier}")
    };
    let output = Command::new(&state.path)
        .args(["-q", "--no-warnings", "-f", "bestaudio", "-J", &target])
        .output()
        .await
        .map_err(|e| format!("yt-dlp exec failed: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).to_string());
    }
    let val: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let url = val["url"]
        .as_str()
        .ok_or_else(|| "yt-dlp: missing stream url".to_string())?;
    let ext = val["ext"].as_str().unwrap_or("webm");
    Ok(json!({ "url": url, "hint_ext": ext }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_by_default() {
        let st = YtdlpState::new(&Value::Null);
        assert!(!st.enabled);
        assert!(!can_handle(&st, "ytsearch:test"));
    }
}
