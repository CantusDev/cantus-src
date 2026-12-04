use serde_json::{Value, json};

const API_BASE: &str = "https://api.flowery.pw/v1/tts";
const TTS_PREFIX: &str = "ftts://";
const CHAR_MAX: usize = 2048;

pub struct FloweryTtsState {
    pub voice: Option<String>,
    pub translate: bool,
    pub silence: u32,
    pub speed: f64,
    pub audio_format: String,
}

impl FloweryTtsState {
    pub fn new(config: &Value) -> Self {
        let cfg = &config["flowerytts"];
        Self {
            voice: cfg["voice"].as_str().map(str::to_string),
            translate: cfg["translate"].as_bool().unwrap_or(false),
            silence: u32::try_from(cfg["silence"].as_u64().unwrap_or(0)).unwrap_or(10_000).min(10_000),
            speed: cfg["speed"].as_f64().unwrap_or(1.0).clamp(0.5, 10.0),
            audio_format: cfg["audioFormat"]
                .as_str()
                .unwrap_or("mp3")
                .to_string(),
        }
    }
}

pub fn can_handle(identifier: &str) -> bool {
    identifier.starts_with(TTS_PREFIX)
}

pub fn load_item(identifier: &str) -> Result<Value, String> {
    let Some(rest) = identifier.strip_prefix(TTS_PREFIX) else {
        return Ok(Value::Null);
    };
    let text = rest.split('?').next().unwrap_or("").trim();
    if text.is_empty() {
        return Ok(Value::Null);
    }
    if text.len() > CHAR_MAX {
        return Err("Character limit per request exceeded".into());
    }
    Ok(json!({
        "loadType": "track",
        "data": {
            "encoded": "",
            "info": {
                "identifier": identifier,
                "isSeekable": true,
                "author": "flowery-tts",
                "length": 0,
                "isStream": false,
                "position": 0,
                "title": text,
                "uri": Value::Null,
                "sourceName": "flowery-tts",
                "artworkUrl": Value::Null,
                "isrc": Value::Null
            },
            "pluginInfo": {}
        }
    }))
}

pub fn open_stream(state: &FloweryTtsState, identifier: &str) -> Result<Value, String> {
    let rest = identifier
        .strip_prefix(TTS_PREFIX)
        .ok_or_else(|| "invalid ftts identifier".to_string())?;
    let (text, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut url = reqwest::Url::parse(API_BASE).map_err(|e| e.to_string())?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("text", text);
        if let Some(voice) = &state.voice {
            pairs.append_pair("voice", voice);
        }
        pairs.append_pair("translate", &state.translate.to_string());
        pairs.append_pair("silence", &state.silence.to_string());
        pairs.append_pair("speed", &state.speed.to_string());
        pairs.append_pair("audio_format", &state.audio_format);
        for kv in query.split('&').filter(|s| !s.is_empty()) {
            if let Some((k, v)) = kv.split_once('=') {
                pairs.append_pair(k, v);
            }
        }
    }
    Ok(json!({
        "url": url.to_string(),
        "hint_ext": state.audio_format
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_and_builds_ftts_url() {
        let item = load_item("ftts://hello%20world").unwrap();
        assert_eq!(item["loadType"], "track");
        assert_eq!(item["data"]["info"]["sourceName"], "flowery-tts");

        let state = FloweryTtsState::new(&Value::Null);
        let stream = open_stream(&state, "ftts://hello").unwrap();
        assert!(stream["url"].as_str().unwrap().starts_with(API_BASE));
    }
}
