use serde_json::{Value, json};

pub fn can_handle(identifier: &str) -> bool {
    identifier.contains("reddit.com/r/")
        || identifier.starts_with("https://v.redd.it/")
        || identifier.starts_with("http://v.redd.it/")
}

fn extract_post_id(url: &str) -> Option<String> {
    if let Some(rest) = url.split("reddit.com/r/").nth(1) {
        let mut parts = rest.split('/').filter(|s| !s.is_empty());
        let _sub = parts.next()?;
        let next = parts.next()?;
        let id = if next == "comments" {
            parts.next()?
        } else {
            next
        };
        return Some(id.split(['?', '#']).next()?.to_string());
    }
    if let Some(rest) = url.split("v.redd.it/").nth(1) {
        return Some(rest.split(['/', '?', '#']).next()?.to_string());
    }
    None
}

async fn resolve_vreddit(http: &reqwest::Client, url: &str) -> Result<String, String> {
    let resp = http
        .get(url)
        .header(reqwest::header::USER_AGENT, "Mozilla/5.0")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    Ok(resp.url().to_string())
}

fn pick_media_url(data: &Value) -> Option<String> {
    let post = data.pointer("/0/data/children/0/data")?;
    if let Some(url) = post
        .pointer("/secure_media/reddit_video/hls_url")
        .and_then(Value::as_str)
        .or_else(|| {
            post.pointer("/secure_media/reddit_video/fallback_url")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            post.pointer("/preview/reddit_video_preview/hls_url")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            post.pointer("/preview/reddit_video_preview/fallback_url")
                .and_then(Value::as_str)
        })
    {
        return Some(url.to_string());
    }
    let url = post
        .get("url_overridden_by_dest")
        .or_else(|| post.get("url"))
        .and_then(Value::as_str)?;
    if url.to_ascii_lowercase().contains(".mp4")
        || url.to_ascii_lowercase().contains(".mp3")
        || url.to_ascii_lowercase().contains(".m4a")
    {
        return Some(url.to_string());
    }
    None
}

fn ext_from_url(url: &str) -> &str {
    let lower = url.to_ascii_lowercase();
    if lower.contains(".m3u8") {
        "m3u8"
    } else if lower.contains(".mp3") {
        "mp3"
    } else {
        "mp4"
    }
}

pub async fn load_item(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    let mut post_url = identifier.to_string();
    if identifier.starts_with("https://v.redd.it/") || identifier.starts_with("http://v.redd.it/") {
        post_url = resolve_vreddit(http, identifier).await.unwrap_or(post_url);
    }
    let post_id = extract_post_id(&post_url)
        .ok_or_else(|| "reddit: could not extract post id".to_string())?;
    let api = format!("https://old.reddit.com/comments/{post_id}.json");
    let data: Value = http
        .get(&api)
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (compatible; Cantus/1.0)",
        )
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let post = data
        .pointer("/0/data/children/0/data")
        .ok_or_else(|| "reddit: post not found".to_string())?;
    let media_url =
        pick_media_url(&data).ok_or_else(|| "reddit: no playable media found".to_string())?;
    let title = post
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Reddit video")
        .to_string();
    let author = post
        .get("author")
        .and_then(Value::as_str)
        .unwrap_or("reddit")
        .to_string();
    let duration = post
        .pointer("/secure_media/reddit_video/duration")
        .or_else(|| post.pointer("/preview/reddit_video_preview/duration"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
        * 1000;
    let artwork = post
        .get("thumbnail")
        .and_then(Value::as_str)
        .filter(|s| s.starts_with("http"))
        .map(str::to_string);
    let permalink = post
        .get("permalink")
        .and_then(Value::as_str)
        .map(|p| format!("https://www.reddit.com{p}"))
        .unwrap_or(post_url);

    Ok(json!({
        "loadType": "track",
        "data": {
            "encoded": "",
            "info": {
                "identifier": media_url,
                "isSeekable": true,
                "author": author,
                "length": duration,
                "isStream": false,
                "position": 0,
                "title": title,
                "uri": permalink,
                "artworkUrl": artwork,
                "isrc": null,
                "sourceName": "reddit"
            },
            "pluginInfo": {}
        }
    }))
}

pub fn open_stream(_http: &reqwest::Client, identifier: &str) -> Value {
    let ext = ext_from_url(identifier);
    json!({
        "url": identifier,
        "hint_ext": ext,
        "headers": { "User-Agent": "Mozilla/5.0" }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_reddit() {
        assert!(can_handle(
            "https://www.reddit.com/r/videos/comments/abc123/foo/"
        ));
        assert!(can_handle("https://v.redd.it/abc123"));
    }
}
