mod applemusic;
mod audiomack;
mod deezer;
mod flowerytts;
mod gaana;
mod jiosaavn;
mod lyrics;
mod pandora;
mod qobuz;
mod spotify;
mod tidal;
mod vkmusic;
mod yandexmusic;
mod ytdlp;

use applemusic::AppleMusicState;
use deezer::DeezerState;
use flowerytts::FloweryTtsState;
use gaana::GaanaState;
use jiosaavn::JioSaavnState;
use pandora::PandoraState;
use qobuz::QobuzState;
use serde_json::{Value, json};
use spotify::SpotifyState;
use tidal::TidalState;
use vkmusic::VkMusicState;
use yandexmusic::YandexMusicState;
use ytdlp::YtdlpState;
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

struct Sources<'a> {
    spotify: Option<&'a SpotifyState>,
    deezer: Option<&'a DeezerState>,
    applemusic: Option<&'a AppleMusicState>,
    tidal: Option<&'a TidalState>,
    flowerytts: Option<&'a FloweryTtsState>,
    jiosaavn: Option<&'a JioSaavnState>,
    yandexmusic: Option<&'a YandexMusicState>,
    vkmusic: Option<&'a VkMusicState>,
    qobuz: Option<&'a QobuzState>,
    audiomack: bool,
    gaana: Option<&'a GaanaState>,
    pandora: Option<&'a PandoraState>,
    ytdlp: Option<&'a YtdlpState>,
}

async fn handle_load_item(http: &reqwest::Client, s: &Sources<'_>, id: &str) -> Result<Value, String> {
    if deezer::can_handle(id) {
        return deezer::load_item(http, id).await;
    }
    if spotify::can_handle(id) {
        return spotify::load_item(http, s.spotify.ok_or("spotify not initialized")?, id).await;
    }
    if applemusic::can_handle(id) {
        return applemusic::load_item(http, s.applemusic.ok_or("applemusic not initialized")?, id).await;
    }
    if tidal::can_handle(id) {
        return tidal::load_item(http, s.tidal.ok_or("tidal not initialized")?, id).await;
    }
    if flowerytts::can_handle(id) {
        return flowerytts::load_item(id);
    }
    if jiosaavn::can_handle(id) {
        return jiosaavn::load_item(http, id).await;
    }
    if yandexmusic::can_handle(id) {
        return yandexmusic::load_item(http, s.yandexmusic.ok_or("yandexmusic not initialized")?, id).await;
    }
    if vkmusic::can_handle(id) {
        return vkmusic::load_item(http, s.vkmusic.ok_or("vkmusic not initialized")?, id).await;
    }
    if qobuz::can_handle(id) {
        return qobuz::load_item(http, s.qobuz.ok_or("qobuz not initialized")?, id).await;
    }
    if s.audiomack && audiomack::can_handle(id) {
        return audiomack::load_item(http, id).await;
    }
    if gaana::can_handle(id) {
        return gaana::load_item(http, s.gaana.ok_or("gaana not initialized")?, id).await;
    }
    if pandora::can_handle(id) {
        return pandora::load_item(http, s.pandora.ok_or("pandora not initialized")?, id).await;
    }
    if let Some(yt) = s.ytdlp
        && ytdlp::can_handle(yt, id)
    {
        return ytdlp::load_item(yt, id).await;
    }
    Ok(Value::Null)
}

fn try_direct_or_mirror(
    direct: Result<Value, String>,
    providers: &[String],
    params: &Value,
    is_deezer: bool,
) -> Result<Value, String> {
    if let Ok(v) = direct {
        return Ok(v);
    }
    let q = mirror_queries(providers, params, is_deezer);
    if q.is_empty() {
        direct
    } else {
        Ok(json!({ "mirror": q }))
    }
}

async fn handle_open_stream(
    http: &reqwest::Client,
    s: &Sources<'_>,
    providers: &[String],
    params: &Value,
) -> Result<Value, String> {
    let id = params["identifier"].as_str().unwrap_or("");
    let uri = params["uri"].as_str().unwrap_or("");
    if flowerytts::can_handle(id) {
        return flowerytts::open_stream(s.flowerytts.ok_or("flowerytts not initialized")?, id);
    }
    if uri.contains("jiosaavn.com") {
        let st = s.jiosaavn.ok_or("jiosaavn not initialized")?;
        return try_direct_or_mirror(jiosaavn::open_stream(http, st, id).await, providers, params, false);
    }
    if uri.contains("music.yandex.") {
        let st = s.yandexmusic.ok_or("yandexmusic not initialized")?;
        return try_direct_or_mirror(yandexmusic::open_stream(http, st, id).await, providers, params, false);
    }
    if uri.contains("vk.com/") || uri.contains("vk.ru/") {
        let st = s.vkmusic.ok_or("vkmusic not initialized")?;
        return try_direct_or_mirror(vkmusic::open_stream(http, st, id).await, providers, params, false);
    }
    if uri.contains("qobuz.com/") {
        let st = s.qobuz.ok_or("qobuz not initialized")?;
        return try_direct_or_mirror(qobuz::open_stream(http, st, id).await, providers, params, false);
    }
    if uri.contains("audiomack.com/") {
        return try_direct_or_mirror(audiomack::open_stream(http, id).await, providers, params, false);
    }
    if uri.contains("gaana.com/") {
        let st = s.gaana.ok_or("gaana not initialized")?;
        return try_direct_or_mirror(gaana::open_stream(http, st, id).await, providers, params, false);
    }
    if let Some(yt) = s.ytdlp
        && yt.enabled
        && (uri.contains("youtube.com/") || uri.contains("youtu.be/"))
    {
        return ytdlp::open_stream(yt, id).await;
    }
    let is_deezer = !uri.contains("music.apple.com")
        && (uri.contains("deezer.com") || id.chars().all(|c| c.is_ascii_digit()));
    if is_deezer {
        let st = s.deezer.ok_or("deezer not initialized")?;
        if st.arl.is_some() && st.master_decryption_key.is_some() {
            return try_direct_or_mirror(deezer::open_stream(http, st, id).await, providers, params, true);
        }
        let q = mirror_queries(providers, params, true);
        return if q.is_empty() {
            deezer::open_stream(http, st, id).await
        } else {
            Ok(json!({ "mirror": q }))
        };
    }
    let q = mirror_queries(providers, params, false);
    if q.is_empty() {
        spotify::open_stream(http, s.spotify.ok_or("spotify not initialized")?, id).await
    } else {
        Ok(json!({ "mirror": q }))
    }
}

struct OwnedSources {
    spotify: SpotifyState,
    deezer: DeezerState,
    applemusic: AppleMusicState,
    tidal: TidalState,
    flowerytts: FloweryTtsState,
    jiosaavn: JioSaavnState,
    yandexmusic: YandexMusicState,
    vkmusic: VkMusicState,
    qobuz: QobuzState,
    gaana: GaanaState,
    pandora: PandoraState,
    ytdlp: YtdlpState,
}

impl OwnedSources {
    fn new(config: &Value) -> Self {
        Self {
            spotify: SpotifyState::new(config),
            deezer: DeezerState::new(config),
            applemusic: AppleMusicState::new(config),
            tidal: TidalState::new(config),
            flowerytts: FloweryTtsState::new(config),
            jiosaavn: JioSaavnState::new(config),
            yandexmusic: YandexMusicState::new(config),
            vkmusic: VkMusicState::new(config),
            qobuz: QobuzState::new(config),
            gaana: GaanaState::new(config),
            pandora: PandoraState::new(config),
            ytdlp: YtdlpState::new(config),
        }
    }

    const fn as_refs(&self) -> Sources<'_> {
        Sources {
            spotify: Some(&self.spotify),
            deezer: Some(&self.deezer),
            applemusic: Some(&self.applemusic),
            tidal: Some(&self.tidal),
            flowerytts: Some(&self.flowerytts),
            jiosaavn: Some(&self.jiosaavn),
            yandexmusic: Some(&self.yandexmusic),
            vkmusic: Some(&self.vkmusic),
            qobuz: Some(&self.qobuz),
            audiomack: true,
            gaana: Some(&self.gaana),
            pandora: Some(&self.pandora),
            ytdlp: Some(&self.ytdlp),
        }
    }
}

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
