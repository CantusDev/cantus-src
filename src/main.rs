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
mod tidal;
mod tiktok;
mod util;
mod vkmusic;
mod yandexmusic;
mod ytdlp;

use dispatch::{
    OwnedSources, default_providers, handle_load_item, handle_open_stream, parse_providers,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, RwLock};

const PROTOCOL: u32 = 1;
const MAX_INFLIGHT: u32 = 8;
const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Serialize)]
struct RpcError {
    code: &'static str,
    message: String,
}

#[derive(Debug, Serialize)]
struct RpcResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Value>,
    result: Option<Value>,
    error: Option<RpcError>,
}

const fn ok(id: Option<Value>, result: Value) -> RpcResponse {
    RpcResponse {
        id,
        result: Some(result),
        error: None,
    }
}

fn failed(id: Option<Value>, code: &'static str, message: impl Into<String>) -> RpcResponse {
    RpcResponse {
        id,
        result: None,
        error: Some(RpcError {
            code,
            message: message.into(),
        }),
    }
}

#[derive(Clone)]
struct HttpPool {
    default: reqwest::Client,
    bound: Arc<Mutex<HashMap<String, reqwest::Client>>>,
}

impl HttpPool {
    fn new() -> Self {
        Self {
            default: reqwest::Client::new(),
            bound: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    async fn client(&self, address: Option<&str>) -> Result<reqwest::Client, String> {
        let Some(address) = address.map(str::trim).filter(|value| !value.is_empty()) else {
            return Ok(self.default.clone());
        };
        if let Some(client) = self.bound.lock().await.get(address) {
            return Ok(client.clone());
        }
        let ip: IpAddr = address
            .parse()
            .map_err(|_| format!("invalid routePlannerAddress: {address}"))?;
        let client = reqwest::Client::builder()
            .local_address(ip)
            .build()
            .map_err(|error| format!("failed to bind routePlannerAddress {address}: {error}"))?;
        self.bound
            .lock()
            .await
            .insert(address.to_string(), client.clone());
        Ok(client)
    }
}

#[tokio::main]
async fn main() {
    let http = HttpPool::new();
    let state = Arc::new(RwLock::new(None::<OwnedSources>));
    let providers = Arc::new(RwLock::new(default_providers()));
    let stdout = Arc::new(Mutex::new(tokio::io::stdout()));

    eprintln!("INFO cantus-src ready (protocol {PROTOCOL})");

    let stdin = BufReader::new(tokio::io::stdin());
    let mut lines = stdin.lines();

    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                write_response(&stdout, &failed(None, "invalid_request", error.to_string())).await;
                continue;
            }
        };

        let id = req.get("id").cloned();
        let method = req
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let params = req.get("params").cloned().unwrap_or(Value::Null);

        if method == "cancel" {
            continue;
        }

        if method == "handshake" {
            let protocol = params.get("protocol").and_then(Value::as_u64);
            if protocol != Some(u64::from(PROTOCOL)) {
                write_response(
                    &stdout,
                    &failed(
                        id,
                        "unsupported",
                        format!("unsupported protocol {protocol:?}, expected {PROTOCOL}"),
                    ),
                )
                .await;
                std::process::exit(1);
            }
            let owned = OwnedSources::new(&params["config"]);
            let parsed = parse_providers(&params["config"]);
            let youtube_enabled = owned.ytdlp.enabled;
            {
                let mut guard = state.write().await;
                *guard = Some(owned);
            }
            {
                let mut guard = providers.write().await;
                *guard = parsed;
            }
            write_response(&stdout, &ok(id, handshake_result(youtube_enabled))).await;
            continue;
        }

        let http = http.clone();
        let state = Arc::clone(&state);
        let providers = Arc::clone(&providers);
        let stdout = Arc::clone(&stdout);
        tokio::spawn(async move {
            let response = dispatch(&method, &params, &http, &state, &providers, id.clone()).await;
            write_response(&stdout, &response).await;
        });
    }
}

fn handshake_result(youtube_enabled: bool) -> Value {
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
    if youtube_enabled {
        source_names.push("youtube");
    }
    json!({
        "name": "cantus-src",
        "version": "0.1.0",
        "source_names": source_names,
        "protocol": PROTOCOL,
        "capabilities": { "routeplanner": true },
        "limits": {
            "max_inflight": MAX_INFLIGHT,
            "max_response_bytes": MAX_RESPONSE_BYTES
        }
    })
}

async fn dispatch(
    method: &str,
    params: &Value,
    http: &HttpPool,
    state: &Arc<RwLock<Option<OwnedSources>>>,
    providers: &Arc<RwLock<Vec<String>>>,
    id: Option<Value>,
) -> RpcResponse {
    if method == "ping" {
        return ok(id, json!("pong"));
    }
    if method == "on_event" {
        return ok(id, Value::Null);
    }
    if method == "handle_http" {
        return ok(id, json!({ "status": 404, "headers": {}, "body": [] }));
    }

    let address = route_address(params);
    let client = match http.client(address).await {
        Ok(client) => client,
        Err(error) => return failed(id, "invalid_request", error),
    };

    match method {
        "load_item" => {
            let guard = state.read().await;
            let Some(owned) = guard.as_ref() else {
                return failed(id, "internal", "plugin not initialized");
            };
            let sources = owned.as_refs();
            let identifier = params
                .get("identifier")
                .and_then(Value::as_str)
                .unwrap_or("");
            let response = match handle_load_item(&client, &sources, identifier).await {
                Ok(mut value) => {
                    attach_local_address(&mut value, address);
                    ok(id, value)
                }
                Err(error) => failed(id, "source_error", error),
            };
            drop(guard);
            response
        }
        "open_stream" => {
            let guard = state.read().await;
            let Some(owned) = guard.as_ref() else {
                return failed(id, "internal", "plugin not initialized");
            };
            let providers = providers.read().await;
            let sources = owned.as_refs();
            let response = match handle_open_stream(&client, &sources, &providers, params).await {
                Ok(mut value) => {
                    attach_local_address(&mut value, address);
                    ok(id, value)
                }
                Err(error) => failed(id, "source_error", error),
            };
            drop(providers);
            drop(guard);
            response
        }
        "load_lyrics" => match lyrics::load_lyrics(&client, params).await {
            Ok(mut value) => {
                attach_local_address(&mut value, address);
                ok(id, value)
            }
            Err(error) => failed(id, "source_error", error),
        },
        other => failed(id, "unknown_method", format!("unknown method: {other}")),
    }
}

fn route_address(params: &Value) -> Option<&str> {
    params
        .get("routePlannerAddress")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|address| !address.is_empty())
}

fn attach_local_address(value: &mut Value, address: Option<&str>) {
    if let (Some(address), Some(object)) = (address, value.as_object_mut()) {
        object.insert("local_address".to_string(), json!(address));
    }
}

async fn write_response(stdout: &Mutex<tokio::io::Stdout>, response: &RpcResponse) {
    let out = serde_json::to_string(response).unwrap_or_else(|_| "{}".into());
    let mut stdout = stdout.lock().await;
    let _ = stdout.write_all(format!("{out}\n").as_bytes()).await;
    let _ = stdout.flush().await;
    drop(stdout);
}

#[cfg(test)]
mod tests {
    use super::dispatch::{default_providers, mirror_queries};
    use super::*;
    use serde_json::json;

    #[test]
    fn default_providers_match_lavasrc() {
        assert_eq!(
            default_providers(),
            vec!["ytsearch:\"%ISRC%\"", "ytsearch:%QUERY%"]
        );
    }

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
            mirror_queries(&providers, &params, "deezer"),
            vec!["ytmsearch:\"JPP302300157\"", "ytsearch:Idol YOASOBI"]
        );
        assert_eq!(
            mirror_queries(
                &providers,
                &json!({ "title": "Idol", "author": "YOASOBI", "isrc": "" }),
                "jiosaavn"
            ),
            vec!["ytsearch:Idol YOASOBI"]
        );
    }

    #[test]
    fn mirror_queries_skip_the_current_source() {
        let providers = vec![
            "admsearch:%QUERY%".into(),
            "ytmsearch:\"%ISRC%\"".into(),
            "ytsearch:%QUERY%".into(),
        ];
        let params = json!({ "title": "Idol", "author": "YOASOBI", "isrc": "JPP-3023-00157" });
        assert_eq!(
            mirror_queries(&providers, &params, "audiomack"),
            vec!["ytmsearch:\"JPP302300157\"", "ytsearch:Idol YOASOBI"]
        );
        assert_eq!(
            mirror_queries(&providers, &params, "deezer"),
            vec![
                "admsearch:Idol YOASOBI",
                "ytmsearch:\"JPP302300157\"",
                "ytsearch:Idol YOASOBI"
            ]
        );
    }

    #[test]
    fn mirror_queries_skip_mirror_only_sources() {
        let providers = vec![
            "tdsearch:%QUERY%".into(),
            "pdsearch:%QUERY%".into(),
            "sprec:%QUERY%".into(),
            "amsearch:%QUERY%".into(),
            "ytsearch:%QUERY%".into(),
        ];
        let params = json!({ "title": "Idol", "author": "YOASOBI", "isrc": "" });
        assert_eq!(
            mirror_queries(&providers, &params, "jiosaavn"),
            vec!["ytsearch:Idol YOASOBI"]
        );
    }

    #[test]
    fn route_address_is_trimmed_and_filtered() {
        assert_eq!(
            route_address(&json!({ "routePlannerAddress": " 127.0.0.1 " })),
            Some("127.0.0.1")
        );
        assert_eq!(route_address(&json!({ "routePlannerAddress": "  " })), None);
        assert_eq!(route_address(&json!({})), None);
    }

    #[test]
    fn local_address_is_attached_to_objects_only() {
        let mut object = json!({ "url": "https://example.invalid" });
        attach_local_address(&mut object, Some("127.0.0.1"));
        assert_eq!(object["local_address"], json!("127.0.0.1"));

        let mut null = Value::Null;
        attach_local_address(&mut null, Some("127.0.0.1"));
        assert!(null.is_null());
    }

    #[tokio::test]
    async fn http_pool_accepts_a_bindable_address() {
        let pool = HttpPool::new();
        assert!(pool.client(Some("127.0.0.1")).await.is_ok());
        assert!(pool.client(Some("not-an-ip")).await.is_err());
        assert!(pool.client(None).await.is_ok());
    }
}
