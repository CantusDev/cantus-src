mod applemusic;
mod audiomack;
mod clypit;
mod deezer;
mod dispatch;
mod flowerytts;
mod gaana;
mod getyarn;
mod jiosaavn;
mod lyrics;
mod mixcloud;
mod ocremix;
mod pandora;
mod pixeldrain;
mod qobuz;
mod reddit;
mod soundgasm;
mod spotify;
mod tiktok;
mod tidal;
mod vkmusic;
mod yandexmusic;
mod ytdlp;

use dispatch::{
    OwnedSources, default_providers, handle_load_item, handle_open_stream, parse_providers,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[tokio::main]
async fn main() {
    let http = reqwest::Client::new();
    let mut state: Option<OwnedSources> = None;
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
                let owned = OwnedSources::new(&params["config"]);
                providers = parse_providers(&params["config"]);
                let mut source_names = vec![
                    "spotify",
                    "deezer",
                    "applemusic",
                    "tidal",
                    "flowery-tts",
                    "jiosaavn",
                    "yandexmusic",
                    "vkmusic",
                    "qobuz",
                    "audiomack",
                    "gaana",
                    "pandora",
                    "reddit",
                    "mixcloud",
                    "clypit",
                    "soundgasm",
                    "pixeldrain",
                    "getyarn",
                    "ocremix",
                    "tiktok",
                ];
                if owned.ytdlp.enabled {
                    source_names.push("youtube");
                }
                state = Some(owned);
                json!({
                    "result": {
                        "name": "cantussrc",
                        "version": "0.1.0",
                        "source_names": source_names
                    }
                })
            }
            "load_item" | "open_stream" => {
                let res = if let Some(owned) = state.as_ref() {
                    let s = owned.as_refs();
                    if method == "load_item" {
                        handle_load_item(&http, &s, params["identifier"].as_str().unwrap_or("")).await
                    } else {
                        handle_open_stream(&http, &s, &providers, params).await
                    }
                } else {
                    Err("plugin not initialized".into())
                };
                match res {
                    Ok(val) => json!({ "result": val }),
                    Err(e) => json!({ "error": e }),
                }
            }
            "load_lyrics" => match lyrics::load_lyrics(&http, params).await {
                Ok(val) => json!({ "result": val }),
                Err(e) => json!({ "error": e }),
            },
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
    use super::dispatch::mirror_queries;
    use serde_json::json;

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
