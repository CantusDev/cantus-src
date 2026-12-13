use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

const FEED_URL: &str = "https://api16-normal-useast5.tiktokv.us/aweme/v1/feed/";
const UA: &str = "com.zhiliaoapp.musically/300904 (2018111632; U; Android 10; en_US; Pixel 4; Build/QQ3A.200805.001; Cronet/58.0.2991.0)";
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub fn can_handle(identifier: &str) -> bool {
    let id = identifier.to_ascii_lowercase();
    id.contains("tiktok.com/") || id.contains("vm.tiktok.com/") || id.contains("vt.tiktok.com/")
}

fn random_digits(len: usize) -> String {
    let mut n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut out = String::with_capacity(len);
    let chars: Vec<char> = "0123456789".chars().collect();
    for _ in 0..len {
        n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        out.push(chars[(n as usize) % chars.len()]);
    }
    out
}
fn random_hex(len: usize) -> String {
    let mut n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut out = String::with_capacity(len);
    let chars: Vec<char> = "0123456789abcdef".chars().collect();
    for _ in 0..len {
        n = n
            .wrapping_mul(2_862_933_555_777_941_757)
            .wrapping_add(3_037_000_493);
        out.push(chars[(n as usize) % chars.len()]);
    }
    out
}

fn build_feed_url(video_id: &str) -> String {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let mut q = vec![
        ("aweme_id", video_id.to_string()),
        ("version_name", "1.1.9".into()),
        ("version_code", "2018111632".into()),
        ("build_number", "1.1.9".into()),
        ("manifest_version_code", "2018111632".into()),
        ("update_version_code", "2018111632".into()),
        ("openudid", random_hex(16)),
        ("uuid", random_digits(16)),
        ("_rticket", (now_ms * 1000).to_string()),
        ("ts", (now_ms / 1000).to_string()),
        ("device_brand", "Google".into()),
        ("device_type", "Pixel 4".into()),
        ("device_platform", "android".into()),
        ("resolution", "1080*1920".into()),
        ("dpi", "420".into()),
        ("os_version", "10".into()),
        ("os_api", "29".into()),
        ("carrier_region", "US".into()),
        ("sys_region", "US".into()),
        ("region", "US".into()),
        ("app_name", "trill".into()),
        ("app_language", "en".into()),
        ("language", "en".into()),
        ("timezone_name", "America/New_York".into()),
        ("timezone_offset", "-14400".into()),
        ("channel", "googleplay".into()),
        ("ac", "wifi".into()),
        ("mcc_mnc", "310260".into()),
        ("is_my_cn", "0".into()),
        ("aid", "1180".into()),
        ("ssmix", "a".into()),
        ("as", "a1qwert123".into()),
        ("cp", "cbfhckdckkde1".into()),
    ];
    let device_id = random_digits(16);
    q.push(("device_id", device_id.clone()));
    q.push(("iid", device_id));
    let qs: String = q
        .into_iter()
        .map(|(k, v)| format!("{k}={}", urlenc(&v)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{FEED_URL}?{qs}")
}

fn urlenc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(b));
            }
            _ => {
                out.push('%');
                out.push(char::from(b"0123456789ABCDEF"[usize::from(b >> 4)]));
                out.push(char::from(b"0123456789ABCDEF"[usize::from(b & 0xF)]));
            }
        }
    }
    out
}

fn extract_video_id(input: &str) -> Option<String> {
    // direct id
    let t = input.trim();
    if t.chars().all(|c| c.is_ascii_digit()) && t.len() >= 10 {
        return Some(t.to_string());
    }
    for marker in ["/video/", "/photo/", "/v/", "item_id=", "shareId="] {
        if let Some(rest) = input.split(marker).nth(1) {
            let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if id.len() >= 10 {
                return Some(id);
            }
        }
    }
    // fallback: first 17-21 digit run
    let mut cur = String::new();
    let mut best = String::new();
    for ch in input.chars() {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else {
            if cur.len() > best.len() {
                best.clone_from(&cur);
            }
            cur.clear();
        }
    }
    if cur.len() > best.len() {
        best = cur;
    }
    if best.len() >= 15 { Some(best) } else { None }
}

async fn resolve_url(http: &reqwest::Client, url: &str) -> String {
    let mut u = url.replace("https://vm.", "https://vt.");
    let resp = http
        .get(&u)
        .header(reqwest::header::USER_AGENT, BROWSER_UA)
        .header(
            reqwest::header::ACCEPT,
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .send()
        .await;
    if let Ok(r) = resp {
        u = r.url().as_ref().split('?').next().unwrap_or(&u).to_string();
    }
    u
}

fn pick_url(arr: Option<&Vec<Value>>) -> Option<String> {
    arr?.iter()
        .filter_map(Value::as_str)
        .find(|s| s.starts_with("http"))
        .map(str::to_string)
}

fn build_track(content: &Value, page_url: &str) -> Option<Value> {
    let id = content
        .get("aweme_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let desc = content
        .get("desc")
        .and_then(Value::as_str)
        .unwrap_or("TikTok video")
        .to_string();
    let author = content
        .pointer("/author/unique_id")
        .or_else(|| content.pointer("/author/nickname"))
        .and_then(Value::as_str)
        .unwrap_or("TikTok")
        .to_string();
    let duration = content
        .pointer("/video/duration")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let duration_ms = if duration > 1000 {
        duration
    } else {
        duration * 1000
    };
    let cover = pick_url(
        content
            .pointer("/video/cover/url_list")
            .and_then(Value::as_array),
    )
    .or_else(|| {
        pick_url(
            content
                .pointer("/video/origin_cover/url_list")
                .and_then(Value::as_array),
        )
    });
    let play = pick_url(
        content
            .pointer("/video/play_addr/url_list")
            .and_then(Value::as_array),
    )
    .or_else(|| {
        pick_url(
            content
                .pointer("/video/download_addr/url_list")
                .and_then(Value::as_array),
        )
    })
    .or_else(|| {
        pick_url(
            content
                .pointer("/music/play_url/url_list")
                .and_then(Value::as_array),
        )
    })?;
    let uri = if page_url.is_empty() {
        format!("https://www.tiktok.com/@{author}/video/{id}")
    } else {
        page_url.to_string()
    };
    Some(json!({
        "loadType":"track",
        "data":{
            "encoded":"",
            "info":{
                "identifier": play,
                "isSeekable": true,
                "author": author,
                "length": duration_ms,
                "isStream": false,
                "position": 0,
                "title": desc,
                "uri": uri,
                "artworkUrl": cover,
                "isrc": null,
                "sourceName": "tiktok"
            },
            "pluginInfo": {"tiktokId": id}
        }
    }))
}

async fn load_via_feed(
    http: &reqwest::Client,
    video_id: &str,
    page_url: &str,
) -> Result<Value, String> {
    let url = build_feed_url(video_id);
    let resp: Value = http
        .get(&url)
        .header(reqwest::header::USER_AGENT, UA)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let list = resp
        .get("aweme_list")
        .and_then(Value::as_array)
        .ok_or_else(|| "tiktok: empty aweme_list".to_string())?;
    let content = list
        .iter()
        .find(|v| v.get("aweme_id").and_then(Value::as_str) == Some(video_id))
        .or_else(|| list.first())
        .ok_or_else(|| "tiktok: video not found in feed".to_string())?;
    build_track(content, page_url).ok_or_else(|| "tiktok: missing playable url".to_string())
}

pub async fn load_item(http: &reqwest::Client, identifier: &str) -> Result<Value, String> {
    let mut url = identifier.trim().to_string();
    if url.contains("vm.tiktok.com/") || url.contains("vt.tiktok.com/") || url.contains("/t/") {
        url = resolve_url(http, &url).await;
    }
    let video_id =
        extract_video_id(&url).ok_or_else(|| "tiktok: could not extract video id".to_string())?;

    // v1: official feed API
    if let Ok(v) = load_via_feed(http, &video_id, &url).await {
        return Ok(v);
    }
    Err("tiktok: could not resolve media (feed API failed; page-scrape blocked in this environment)".into())
}

pub fn open_stream(_http: &reqwest::Client, identifier: &str) -> Value {
    let ext = if identifier.contains(".mp3") || identifier.contains("music") {
        "mp3"
    } else {
        "mp4"
    };
    json!({
        "url": identifier,
        "hint_ext": ext,
        "headers": {
            "User-Agent": UA,
            "Referer": "https://www.tiktok.com/"
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects() {
        assert!(can_handle("https://www.tiktok.com/@user/video/1234567890"));
        assert!(can_handle("https://vm.tiktok.com/ZMh1xxxx/"));
    }
    #[test]
    fn extracts_id() {
        assert_eq!(
            extract_video_id("https://www.tiktok.com/@u/video/1234567890123456789?x=1").as_deref(),
            Some("1234567890123456789")
        );
    }
}
