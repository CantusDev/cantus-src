use serde_json::{Value, json};

const THUMB_BASE: &str = "https://thumbnailer.mixcloud.com/unsafe/390x390/";
const GRAPHQL_URL: &str = "https://app.mixcloud.com/graphql";
const QUERY: &str = "query PlayerHeroQuery($lookup: CloudcastLookup!) { cloudcast: cloudcastLookup(lookup: $lookup) { id name picture { urlRoot } owner { displayName username } restrictedReason streamInfo { hlsUrl dashUrl url } audioLength } }";

pub fn can_handle(identifier: &str) -> bool {
    identifier.contains("mixcloud.com/") && !identifier.contains("/stream/")
}

fn parse_slug(url: &str) -> Option<(String, String)> {
    let rest = url.split("mixcloud.com/").nth(1)?;
    let mut parts = rest.split('/').filter(|s| !s.is_empty());
    let user = parts.next()?.to_string();
    let slug = parts.next()?.to_string();
    if ["uploads", "favorites", "listens", "playlists", "stream"].contains(&user.as_str()) {
        return None;
    }
    Some((user, slug))
}

pub async fn load_item(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    let Some((username, slug)) = parse_slug(identifier) else {
        return Ok(Value::Null);
    };
    let body = json!({
        "query": QUERY,
        "variables": { "lookup": { "username": username, "slug": slug } }
    });
    let resp: Value = http
        .post(GRAPHQL_URL)
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let cloud = &resp["data"]["cloudcast"];
    if cloud.is_null() {
        return Ok(json!({ "loadType": "empty", "data": {} }));
    }
    if let Some(reason) = cloud
        .get("restrictedReason")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        return Err(format!("mixcloud: restricted: {reason}"));
    }
    let stream = &cloud["streamInfo"];
    let stream_url = stream
        .get("hlsUrl")
        .or_else(|| stream.get("dashUrl"))
        .or_else(|| stream.get("url"))
        .and_then(Value::as_str)
        .ok_or_else(|| "mixcloud: no stream url".to_string())?;
    let title = cloud
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&slug)
        .to_string();
    let author = cloud
        .pointer("/owner/displayName")
        .or_else(|| cloud.pointer("/owner/username"))
        .and_then(Value::as_str)
        .unwrap_or(&username)
        .to_string();
    let duration = cloud
        .get("audioLength")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        * 1000;
    let picture = cloud
        .pointer("/picture/urlRoot")
        .and_then(Value::as_str)
        .map(|p| format!("{THUMB_BASE}{p}"));
    let uri = format!("https://www.mixcloud.com/{username}/{slug}/");
    Ok(json!({
        "loadType": "track",
        "data": {
            "encoded": "",
            "info": {
                "identifier": stream_url,
                "isSeekable": true,
                "author": author,
                "length": duration,
                "isStream": false,
                "position": 0,
                "title": title,
                "uri": uri,
                "artworkUrl": picture,
                "isrc": null,
                "sourceName": "mixcloud"
            },
            "pluginInfo": {}
        }
    }))
}

pub fn open_stream(_http: &reqwest::Client, identifier: &str) -> Value {
    let ext = if identifier.contains(".m3u8") {
        "m3u8"
    } else {
        "mp4"
    };
    json!({ "url": identifier, "hint_ext": ext, "is_hls": ext == "m3u8" })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_mixcloud() {
        assert!(can_handle("https://www.mixcloud.com/user/some-mix/"));
        assert!(!can_handle("https://www.mixcloud.com/stream/"));
    }
}
