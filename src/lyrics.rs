use serde_json::{Value, json};

const LRCLIB_SEARCH_URL: &str = "https://lrclib.net/api/search";

fn parse_lrc_timestamp_ms(tag: &str) -> Option<u64> {
    let inner = tag.strip_prefix('[')?.strip_suffix(']')?;
    let (min_str, sec_str) = inner.split_once(':')?;
    let mins: u64 = min_str.parse().ok()?;
    let (sec_part, frac_part) = sec_str.split_once('.').unwrap_or((sec_str, "0"));
    let secs: u64 = sec_part.parse().ok()?;
    let millis: u64 = match frac_part.len() {
        0 => 0,
        1 => frac_part.parse::<u64>().ok()? * 100,
        2 => frac_part.parse::<u64>().ok()? * 10,
        _ => frac_part[..3].parse::<u64>().ok()?,
    };
    Some(mins * 60_000 + secs * 1_000 + millis)
}

fn parse_lrc_lines(synced: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for raw_line in synced.lines() {
        let Some((tag, text)) = raw_line.split_once(' ') else {
            continue;
        };
        if let Some(timestamp) = parse_lrc_timestamp_ms(tag) {
            out.push(json!({
                "timestamp": timestamp,
                "duration": Value::Null,
                "line": text,
                "plugin": {}
            }));
        }
    }
    out
}

fn has_lyrics(item: &Value) -> bool {
    item["plainLyrics"]
        .as_str()
        .is_some_and(|s| !s.trim().is_empty())
        || item["syncedLyrics"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
}

pub async fn load_lyrics(http: &reqwest::Client, params: &Value) -> Result<Value, String> {
    let title = params["title"].as_str().unwrap_or("").trim();
    if title.is_empty() {
        return Ok(Value::Null);
    }
    let author = params["author"].as_str().unwrap_or("").trim();

    let mut req = http.get(LRCLIB_SEARCH_URL).query(&[("track_name", title)]);
    if !author.is_empty() {
        req = req.query(&[("artist_name", author)]);
    }

    let resp = req.send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Ok(Value::Null);
    }
    let items: Value = resp.json().await.map_err(|e| e.to_string())?;
    let Some(item) = items
        .as_array()
        .and_then(|arr| arr.iter().find(|item| has_lyrics(item)))
    else {
        return Ok(Value::Null);
    };

    let plain = item["plainLyrics"].as_str().map(str::to_string);
    let lines = item["syncedLyrics"]
        .as_str()
        .map_or_default(parse_lrc_lines);

    if plain.is_none() && lines.is_empty() {
        return Ok(Value::Null);
    }

    Ok(json!({
        "sourceName": "LRCLIB",
        "provider": "LRCLIB",
        "text": plain,
        "lines": lines,
        "plugin": {}
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_instrumental_results_without_lyrics() {
        let items = json!([
            { "instrumental": true, "plainLyrics": null, "syncedLyrics": null },
            { "instrumental": false, "plainLyrics": "la la", "syncedLyrics": null }
        ]);
        let picked = items
            .as_array()
            .and_then(|arr| arr.iter().find(|item| has_lyrics(item)))
            .unwrap();
        assert_eq!(picked["plainLyrics"], "la la");
    }

    #[test]
    fn parses_lrc_timestamps_and_lines() {
        assert_eq!(parse_lrc_timestamp_ms("[00:16.77]"), Some(16_770));
        assert_eq!(parse_lrc_timestamp_ms("[03:34.480]"), Some(214_480));
        assert_eq!(parse_lrc_timestamp_ms("invalid"), None);

        let lines = parse_lrc_lines("[00:16.77] Took a walk\n[03:34.48] ");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["timestamp"], 16_770);
        assert_eq!(lines[0]["line"], "Took a walk");
        assert_eq!(lines[1]["timestamp"], 214_480);
        assert_eq!(lines[1]["line"], "");
    }
}
