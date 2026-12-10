use serde_json::{Value, json};

pub fn can_handle(identifier: &str) -> bool { identifier.contains("getyarn.io/yarn-clip/") }

fn extract_id(url: &str) -> Option<String> {
    let rest = url.split("getyarn.io/yarn-clip/").nth(1)?;
    Some(rest.split(['/', '?', '#']).next()?.to_string()).filter(|s| !s.is_empty())
}

pub async fn load_item(_http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    let Some(id) = extract_id(identifier) else { return Ok(Value::Null); };
    let stream = format!("https://y.yarn.co/{id}.mp4");
    Ok(json!({"loadType":"track","data":{"encoded":"","info":{
        "identifier": stream,
        "isSeekable": true,
        "author": "getyarn.io",
        "length": 0,
        "isStream": false,
        "position": 0,
        "title": id.clone(),
        "uri": format!("https://getyarn.io/yarn-clip/{id}"),
        "artworkUrl": format!("https://y.yarn.co/{id}_screenshot.jpg"),
        "isrc": null,
        "sourceName": "getyarn"
    },"pluginInfo":{}}}))
}

pub async fn open_stream(_http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    Ok(json!({"url": identifier, "hint_ext": "mp4"}))
}
#[cfg(test)] mod tests { use super::*; #[test] fn detects(){ assert!(can_handle("https://getyarn.io/yarn-clip/abc")); } }
