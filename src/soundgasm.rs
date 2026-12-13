use serde_json::{Value, json};

pub fn can_handle(identifier: &str) -> bool {
    identifier.contains("soundgasm.net/u/")
}

pub async fn load_item(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    let html = http
        .get(identifier)
        .header(reqwest::header::USER_AGENT, "Mozilla/5.0")
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let media = extract_between(&html, "m4a: \"", "\"")
        .or_else(|| extract_between(&html, "m4a: '", "'"))
        .ok_or_else(|| "soundgasm: media url not found".to_string())?;
    let title = extract_between(&html, "aria-label=\"title\">", "<")
        .unwrap_or_else(|| "Soundgasm".to_string());
    let author = identifier
        .split("soundgasm.net/u/")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .unwrap_or("soundgasm")
        .to_string();
    Ok(json!({"loadType":"track","data":{"encoded":"","info":{
        "identifier": media,
        "isSeekable": true,
        "author": author,
        "length": 0,
        "isStream": false,
        "position": 0,
        "title": title,
        "uri": identifier,
        "artworkUrl": null,
        "isrc": null,
        "sourceName": "soundgasm"
    },"pluginInfo":{}}}))
}

fn extract_between(s: &str, start: &str, end: &str) -> Option<String> {
    let i = s.find(start)? + start.len();
    let rest = &s[i..];
    let j = rest.find(end)?;
    Some(rest[..j].to_string())
}

pub fn open_stream(_http: &reqwest::Client, identifier: &str) -> Value {
    json!({"url": identifier, "hint_ext": "m4a", "headers": {"User-Agent":"Mozilla/5.0"}})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects() {
        assert!(can_handle("https://soundgasm.net/u/a/b"));
    }
}
