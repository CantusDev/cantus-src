mod applemusic;
mod deezer;
mod spotify;

use applemusic::AppleMusicState;
use deezer::DeezerState;
use serde_json::{Value, json};
use spotify::SpotifyState;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn default_providers() -> Vec<String> {
    vec![
        "ytmsearch:\"%ISRC%\"".into(),
        "ytmsearch:%QUERY%".into(),
        "ytsearch:%QUERY%".into(),
        "scsearch:%QUERY%".into(),
    ]
}

fn parse_providers(config: &Value) -> Vec<String> {
    config
        .get("providers")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(default_providers)
}

fn mirror_queries(providers: &[String], params: &Value, is_deezer: bool) -> Vec<String> {
    let title = params["title"].as_str().unwrap_or("");
    let author = params["author"].as_str().unwrap_or("");
    let isrc = params["isrc"].as_str().unwrap_or("").replace('-', "");
    let query = format!("{title} {author}").trim().to_string();

    providers
        .iter()
        .filter_map(|tpl| {
            if tpl.starts_with("spsearch:") || tpl.starts_with("amsearch:") {
                return None;
            }
            if is_deezer
                && (tpl.starts_with("dzsearch:")
                    || tpl.starts_with("dzisrc:")
                    || tpl.starts_with("dzrec:"))
            {
                return None;
            }
            if tpl.contains("%ISRC%") && isrc.is_empty() {
                return None;
            }
            if tpl.contains("%QUERY%") && query.is_empty() {
                return None;
            }
            Some(tpl.replace("%ISRC%", &isrc).replace("%QUERY%", &query))
        })
        .collect()
}

#[tokio::main]
async fn main() {
    let http = reqwest::Client::new();
    let mut spotify: Option<SpotifyState> = None;
    let mut deezer: Option<DeezerState> = None;
    let mut applemusic: Option<AppleMusicState> = None;
    let mut providers = default_providers();

    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();
    let mut stdout = tokio::io::stdout();

    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = write_resp(&mut stdout, json!({ "error": e.to_string() })).await;
                continue;
            }
        };

        let method = req["method"].as_str().unwrap_or("");
        let params = &req["params"];

        let resp = match method {
            "handshake" => {
                spotify = Some(SpotifyState::new(&params["config"]));
                deezer = Some(DeezerState::new(&params["config"]));
                applemusic = Some(AppleMusicState::new(&params["config"]));
                providers = parse_providers(&params["config"]);
                json!({
                    "result": {
                        "name": "cantussrc",
                        "version": "0.1.0",
                        "source_names": ["spotify", "deezer", "applemusic"]
                    }
                })
            }
            "load_item" => {
                let id = params["identifier"].as_str().unwrap_or("");
                let res = if deezer::can_handle(id) {
                    deezer::load_item(&http, id).await
                } else if spotify::can_handle(id) {
                    match spotify.as_ref() {
                        Some(st) => spotify::load_item(&http, st, id).await,
                        None => Err("spotify not initialized".into()),
                    }
                } else if applemusic::can_handle(id) {
                    match applemusic.as_ref() {
                        Some(st) => applemusic::load_item(&http, st, id).await,
                        None => Err("applemusic not initialized".into()),
                    }
                } else {
                    Ok(Value::Null)
                };
                match res {
                    Ok(val) => json!({ "result": val }),
                    Err(e) => json!({ "error": e }),
                }
            }
            "open_stream" => {
                let id = params["identifier"].as_str().unwrap_or("");
                let uri = params["uri"].as_str().unwrap_or("");
                let is_deezer = !uri.contains("music.apple.com")
                    && (uri.contains("deezer.com") || id.chars().all(|c| c.is_ascii_digit()));
                let res = if is_deezer {
                    match deezer.as_ref() {
                        Some(st) if st.arl.is_some() && st.master_decryption_key.is_some() => {
                            match deezer::open_stream(&http, st, id).await {
                                Ok(v) => Ok(v),
                                Err(_) => {
                                    let q = mirror_queries(&providers, params, true);
                                    if q.is_empty() {
                                        deezer::open_stream(&http, st, id).await
                                    } else {
                                        Ok(json!({ "mirror": q }))
                                    }
                                }
                            }
                        }
                        Some(st) => {
                            let q = mirror_queries(&providers, params, true);
                            if q.is_empty() {
                                deezer::open_stream(&http, st, id).await
                            } else {
                                Ok(json!({ "mirror": q }))
                            }
                        }
                        None => Err("deezer not initialized".into()),
                    }
                } else {
                    let q = mirror_queries(&providers, params, false);
                    if !q.is_empty() {
                        Ok(json!({ "mirror": q }))
                    } else {
                        match spotify.as_ref() {
                            Some(st) => spotify::open_stream(&http, st, id).await,
                            None => Err("spotify not initialized".into()),
                        }
                    }
                };
                match res {
                    Ok(val) => json!({ "result": val }),
                    Err(e) => json!({ "error": e }),
                }
            }
            "on_event" => json!({ "result": null }),
            _ => json!({ "error": format!("unknown method: {method}") }),
        };

        if write_resp(&mut stdout, resp).await.is_err() {
            break;
        }
    }
}

async fn write_resp(stdout: &mut tokio::io::Stdout, val: Value) -> std::io::Result<()> {
    let mut out = serde_json::to_string(&val).unwrap_or_else(|e| format!(r#"{{"error":"{e}"}}"#));
    out.push('\n');
    stdout.write_all(out.as_bytes()).await?;
    stdout.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_mirror_queries_skipping_empty_isrc_and_loops() {
        let providers = vec![
            "spsearch:%QUERY%".into(),
            "dzisrc:\"%ISRC%\"".into(),
            "ytmsearch:\"%ISRC%\"".into(),
            "ytsearch:%QUERY%".into(),
        ];
        let params = json!({ "title": "Idol", "author": "YOASOBI", "isrc": "JPP-3023-00157" });
        assert_eq!(
            mirror_queries(&providers, &params, true),
            vec![
                "ytmsearch:\"JPP302300157\"",
                "ytsearch:Idol YOASOBI",
            ]
        );
        assert_eq!(
            mirror_queries(&providers, &json!({ "title": "Idol", "author": "YOASOBI", "isrc": "" }), false),
            vec!["ytsearch:Idol YOASOBI"]
        );
    }
}
