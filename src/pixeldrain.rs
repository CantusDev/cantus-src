use serde_json::{Value, json};

pub fn can_handle(identifier: &str) -> bool {
    identifier.contains("pixeldrain.com/u/") || identifier.contains("pixeldrain.com/file/")
}

fn extract_id(url: &str) -> Option<String> {
    for p in ["/u/", "/file/"] {
        if let Some(rest) = url.split(p).nth(1) {
            return Some(rest.split(['/', '?', '#']).next()?.to_string());
        }
    }
    None
}

pub async fn load_item(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    let Some(id) = extract_id(identifier) else {
        return Ok(Value::Null);
    };
    let api = format!("https://pixeldrain.com/api/file/{id}/info");
    let resp: Value = http
        .get(&api)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let name = resp
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Pixeldrain file")
        .to_string();
    let duration_ms =
        crate::util::millis_from_secs(resp.get("duration").and_then(Value::as_f64).unwrap_or(0.0));
    let mime = resp.get("mime_type").and_then(Value::as_str).unwrap_or("");
    let is_audio = mime.starts_with("audio/")
        || mime.starts_with("video/")
        || resp
            .get("can_preview")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    if !is_audio && !mime.is_empty() {
        return Ok(Value::Null);
    }
    let stream = format!("https://pixeldrain.com/api/file/{id}?download");
    let thumb = format!("https://pixeldrain.com/api/file/{id}/thumbnail?width=400&height=400");
    Ok(json!({"loadType":"track","data":{"encoded":"","info":{
        "identifier": stream,
        "isSeekable": true,
        "author": "Pixeldrain",
        "length": duration_ms,
        "isStream": false,
        "position": 0,
        "title": name,
        "uri": format!("https://pixeldrain.com/u/{id}"),
        "artworkUrl": thumb,
        "isrc": null,
        "sourceName": "pixeldrain"
    },"pluginInfo":{}}}))
}

pub fn open_stream(_http: &reqwest::Client, identifier: &str) -> Value {
    let ext = if identifier.contains(".mp3") {
        "mp3"
    } else {
        "mp4"
    };
    json!({"url": identifier, "hint_ext": ext})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects() {
        assert!(can_handle("https://pixeldrain.com/u/abc"));
    }
}
