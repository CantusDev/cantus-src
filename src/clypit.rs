use serde_json::{Value, json};

pub fn can_handle(identifier: &str) -> bool {
    identifier.contains("clyp.it/")
}

fn extract_id(url: &str) -> Option<String> {
    let rest = url.split("clyp.it/").nth(1)?;
    Some(rest.split(['/', '?', '#']).next()?.to_string()).filter(|s| !s.is_empty())
}

pub async fn load_item(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    let Some(id) = extract_id(identifier) else {
        return Ok(Value::Null);
    };
    let api = format!("https://api.clyp.it/{id}");
    let resp: Value = http
        .get(&api)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let title = resp
        .get("Title")
        .and_then(Value::as_str)
        .unwrap_or("Clyp")
        .to_string();
    let mp3 = resp
        .get("SecureMp3Url")
        .or_else(|| resp.get("Mp3Url"))
        .and_then(Value::as_str)
        .ok_or_else(|| "clypit: missing mp3 url".to_string())?;
    let duration = resp.get("Duration").and_then(Value::as_f64).unwrap_or(0.0);
    let artwork = resp
        .get("ArtworkPictureUrl")
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok(json!({"loadType":"track","data":{"encoded":"","info":{
        "identifier": mp3,
        "isSeekable": true,
        "author": "Clyp.it",
        "length": crate::util::millis_from_secs(duration),
        "isStream": false,
        "position": 0,
        "title": title,
        "uri": format!("https://clyp.it/{id}"),
        "artworkUrl": artwork,
        "isrc": null,
        "sourceName": "clypit"
    },"pluginInfo":{}}}))
}

pub fn open_stream(_http: &reqwest::Client, identifier: &str) -> Value {
    json!({"url": identifier, "hint_ext": "mp3"})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects() {
        assert!(can_handle("https://clyp.it/abc"));
    }
}
