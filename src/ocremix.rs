use serde_json::{Value, json};

pub fn can_handle(identifier: &str) -> bool {
    identifier.contains("ocremix.org/") || identifier.to_ascii_uppercase().contains("OCR")
}

fn extract_id(url: &str) -> Option<String> {
    if let Some(rest) = url.split("ocremix.org/remix/").nth(1) {
        let id = rest.split(['/', '?', '#']).next()?;
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    // raw OCR id
    let up = url.to_ascii_uppercase();
    for token in up.split(|c: char| !c.is_ascii_alphanumeric()) {
        if token.starts_with("OCR") && token.len() > 3 {
            return Some(token.to_string());
        }
    }
    None
}

fn extract_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let i = xml.find(&open)? + open.len();
    let rest = &xml[i..];
    let j = rest.find(&close)?;
    Some(rest[..j].trim().to_string())
}

fn extract_attr(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let needle = format!("<{tag} ");
    let i = xml.find(&needle)?;
    let rest = &xml[i..];
    let end = rest.find('>')?;
    let tag_body = &rest[..end];
    let pat = format!("{attr}=\"");
    let j = tag_body.find(&pat)? + pat.len();
    let rest2 = &tag_body[j..];
    let k = rest2.find('"')?;
    Some(rest2[..k].to_string())
}

fn extract_mp3_from_html(html: &str) -> Option<String> {
    for needle in [
        "https://iterations.org",
        "https://ocrmirror.org",
        "https://ocr.blueblue.fr",
    ] {
        let mut start = 0;
        while let Some(pos) = html[start..].find(needle) {
            let i = start + pos;
            let rest = &html[i..];
            let end = rest.find('"').unwrap_or(rest.len());
            let url = &rest[..end];
            if url.to_ascii_lowercase().contains(".mp3") {
                return Some(url.to_string());
            }
            start = i + needle.len();
        }
    }
    None
}

pub async fn load_item(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    let Some(id) = extract_id(identifier) else {
        return Ok(Value::Null);
    };
    let page_url = format!("https://ocremix.org/remix/{id}");
    let ua = "Mozilla/5.0 (X11; Linux x86_64) Cantus/1.0";

    let api = format!("{page_url}?view=xml");
    let xml = http
        .get(&api)
        .header(reqwest::header::USER_AGENT, ua)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .unwrap_or_default();
    let mut title = extract_tag(&xml, "title").or_else(|| extract_attr(&xml, "remix", "name"));
    let author = extract_tag(&xml, "remixer").or_else(|| extract_attr(&xml, "remixer", "name"));
    let length = extract_tag(&xml, "length")
        .or_else(|| extract_attr(&xml, "remix", "track_length"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
        * 1000;
    let mut artwork = extract_tag(&xml, "primary_image_url");
    let mut mp3 = extract_mp3_from_html(&xml);

    if mp3.is_none() || title.is_none() {
        let html = http
            .get(&page_url)
            .header(reqwest::header::USER_AGENT, ua)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .text()
            .await
            .unwrap_or_default();
        if mp3.is_none() {
            mp3 = extract_mp3_from_html(&html);
        }
        if title.is_none() {
            title = html
                .split("<title>")
                .nth(1)
                .and_then(|r| r.split("</title>").next())
                .map(|t| t.replace(" - OC ReMix", "").trim().to_string());
        }
        if artwork.is_none() {
            artwork = html
                .split("property=\"og:image\" content=\"")
                .nth(1)
                .and_then(|r| r.split('"').next())
                .map(str::to_string);
        }
    }

    let mp3 = mp3.ok_or_else(|| "ocremix: could not find mp3 url".to_string())?;
    Ok(json!({"loadType":"track","data":{"encoded":"","info":{
        "identifier": mp3,
        "isSeekable": true,
        "author": author.unwrap_or_else(|| "OCR".into()),
        "length": length,
        "isStream": false,
        "position": 0,
        "title": title.unwrap_or_else(|| id.clone()),
        "uri": page_url,
        "artworkUrl": artwork,
        "isrc": null,
        "sourceName": "ocremix"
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
        assert!(can_handle("https://ocremix.org/remix/OCR03310"));
    }
}
