use crate::applemusic::{self, AppleMusicState};
use crate::audiomack;
use crate::clypit;
use crate::deezer::{self, DeezerState};
use crate::flowerytts::{self, FloweryTtsState};
use crate::gaana::{self, GaanaState};
use crate::getyarn;
use crate::jiosaavn::{self, JioSaavnState};
use crate::mixcloud;
use crate::ocremix;
use crate::pandora::{self, PandoraState};
use crate::pixeldrain;
use crate::qobuz::{self, QobuzState};
use crate::reddit;
use crate::soundgasm;
use crate::spotify::{self, SpotifyState};
use crate::tidal::{self, TidalState};
use crate::tiktok;
use crate::vkmusic::{self, VkMusicState};
use crate::yandexmusic::{self, YandexMusicState};
use crate::ytdlp::{self, YtdlpState};
use serde_json::{Value, json};

pub fn default_providers() -> Vec<String> {
    vec![
        "ytmsearch:\"%ISRC%\"".into(),
        "ytmsearch:%QUERY%".into(),
        "ytsearch:%QUERY%".into(),
        "scsearch:%QUERY%".into(),
    ]
}

pub fn parse_providers(config: &Value) -> Vec<String> {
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

fn provider_matches_source(source_name: &str, identifier: &str) -> bool {
    match source_name {
        "applemusic" => applemusic::can_handle(identifier),
        "audiomack" => audiomack::can_handle(identifier),
        "deezer" => deezer::can_handle(identifier),
        "flowery-tts" => flowerytts::can_handle(identifier),
        "gaana" => gaana::can_handle(identifier),
        "jiosaavn" => jiosaavn::can_handle(identifier),
        "pandora" => pandora::can_handle(identifier),
        "qobuz" => qobuz::can_handle(identifier),
        "spotify" => spotify::can_handle(identifier),
        "tidal" => tidal::can_handle(identifier),
        "vkmusic" => vkmusic::can_handle(identifier),
        "yandexmusic" => yandexmusic::can_handle(identifier),
        "youtube" => {
            identifier.starts_with("ytsearch:")
                || identifier.contains("youtube.com/")
                || identifier.contains("youtu.be/")
        }
        _ => false,
    }
}

fn is_mirror_only_provider(identifier: &str) -> bool {
    provider_matches_source("applemusic", identifier)
        || provider_matches_source("pandora", identifier)
        || provider_matches_source("spotify", identifier)
        || provider_matches_source("tidal", identifier)
}

pub fn mirror_queries(providers: &[String], params: &Value, source_name: &str) -> Vec<String> {
    let title = params["title"].as_str().unwrap_or("");
    let author = params["author"].as_str().unwrap_or("");
    let isrc = params["isrc"].as_str().unwrap_or("").replace('-', "");
    let query = format!("{title} {author}").trim().to_string();

    providers
        .iter()
        .filter_map(|tpl| {
            if tpl.contains("%ISRC%") && isrc.is_empty() {
                return None;
            }
            if tpl.contains("%QUERY%") && query.is_empty() {
                return None;
            }
            let expanded = tpl.replace("%ISRC%", &isrc).replace("%QUERY%", &query);
            if provider_matches_source(source_name, &expanded) || is_mirror_only_provider(&expanded)
            {
                return None;
            }
            Some(expanded)
        })
        .collect()
}

pub struct Sources<'a> {
    pub spotify: Option<&'a SpotifyState>,
    pub deezer: Option<&'a DeezerState>,
    pub applemusic: Option<&'a AppleMusicState>,
    pub tidal: Option<&'a TidalState>,
    pub flowerytts: Option<&'a FloweryTtsState>,
    pub jiosaavn: Option<&'a JioSaavnState>,
    pub yandexmusic: Option<&'a YandexMusicState>,
    pub vkmusic: Option<&'a VkMusicState>,
    pub qobuz: Option<&'a QobuzState>,
    pub audiomack: bool,
    pub gaana: Option<&'a GaanaState>,
    pub pandora: Option<&'a PandoraState>,
    pub ytdlp: Option<&'a YtdlpState>,
}

pub struct OwnedSources {
    pub spotify: SpotifyState,
    pub deezer: DeezerState,
    pub applemusic: AppleMusicState,
    pub tidal: TidalState,
    pub flowerytts: FloweryTtsState,
    pub jiosaavn: JioSaavnState,
    pub yandexmusic: YandexMusicState,
    pub vkmusic: VkMusicState,
    pub qobuz: QobuzState,
    pub gaana: GaanaState,
    pub pandora: PandoraState,
    pub ytdlp: YtdlpState,
}

impl OwnedSources {
    pub fn new(config: &Value) -> Self {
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

    pub const fn as_refs(&self) -> Sources<'_> {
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

pub async fn handle_load_item(
    http: &reqwest::Client,
    s: &Sources<'_>,
    id: &str,
) -> Result<Value, String> {
    eprintln!("DEBUG cantus-src: load_item id={id}");
    let result = load_item_inner(http, s, id).await;
    match &result {
        Ok(value) => {
            let load_type = value.get("loadType").and_then(Value::as_str).unwrap_or("-");
            let mirror = value
                .get("mirror")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            eprintln!(
                "DEBUG cantus-src: load_item ok id={id} load_type={load_type} mirror={mirror}"
            );
        }
        Err(error) => eprintln!("WARN cantus-src: load_item failed id={id} err={error}"),
    }
    result
}

async fn load_item_inner(
    http: &reqwest::Client,
    s: &Sources<'_>,
    id: &str,
) -> Result<Value, String> {
    if reddit::can_handle(id) {
        return reddit::load_item(http, id).await;
    }
    if tiktok::can_handle(id) {
        return tiktok::load_item(http, id).await;
    }
    if mixcloud::can_handle(id) {
        return mixcloud::load_item(http, id).await;
    }
    if clypit::can_handle(id) {
        return clypit::load_item(http, id).await;
    }
    if soundgasm::can_handle(id) {
        return soundgasm::load_item(http, id).await;
    }
    if pixeldrain::can_handle(id) {
        return pixeldrain::load_item(http, id).await;
    }
    if getyarn::can_handle(id) {
        return Ok(getyarn::load_item(http, id));
    }
    if ocremix::can_handle(id) {
        return ocremix::load_item(http, id).await;
    }
    if deezer::can_handle(id) {
        return deezer::load_item(http, id).await;
    }
    if spotify::can_handle(id) {
        return spotify::load_item(http, s.spotify.ok_or("spotify not initialized")?, id).await;
    }
    if applemusic::can_handle(id) {
        return applemusic::load_item(http, s.applemusic.ok_or("applemusic not initialized")?, id)
            .await;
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
        return yandexmusic::load_item(
            http,
            s.yandexmusic.ok_or("yandexmusic not initialized")?,
            id,
        )
        .await;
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
    source_name: &str,
) -> Result<Value, String> {
    if let Ok(v) = direct {
        return Ok(v);
    }
    let q = mirror_queries(providers, params, source_name);
    if q.is_empty() {
        direct
    } else {
        Ok(json!({ "mirror": q }))
    }
}

async fn try_builtin_stream(
    http: &reqwest::Client,
    s: &Sources<'_>,
    providers: &[String],
    params: &Value,
    id: &str,
    uri: &str,
) -> Result<Option<Value>, String> {
    if flowerytts::can_handle(id) {
        let st = s.flowerytts.ok_or("flowerytts not initialized")?;
        return flowerytts::open_stream(st, id).map(Some);
    }
    if uri.contains("jiosaavn.com") {
        let st = s.jiosaavn.ok_or("jiosaavn not initialized")?;
        return try_direct_or_mirror(
            jiosaavn::open_stream(http, st, id).await,
            providers,
            params,
            "jiosaavn",
        )
        .map(Some);
    }
    if uri.contains("music.yandex.") {
        let st = s.yandexmusic.ok_or("yandexmusic not initialized")?;
        return try_direct_or_mirror(
            yandexmusic::open_stream(http, st, id).await,
            providers,
            params,
            "yandexmusic",
        )
        .map(Some);
    }
    if uri.contains("vk.com/") || uri.contains("vk.ru/") {
        let st = s.vkmusic.ok_or("vkmusic not initialized")?;
        return try_direct_or_mirror(
            vkmusic::open_stream(http, st, id).await,
            providers,
            params,
            "vkmusic",
        )
        .map(Some);
    }
    if uri.contains("qobuz.com/") {
        let st = s.qobuz.ok_or("qobuz not initialized")?;
        return try_direct_or_mirror(
            qobuz::open_stream(http, st, id).await,
            providers,
            params,
            "qobuz",
        )
        .map(Some);
    }
    if uri.contains("audiomack.com/") {
        return try_direct_or_mirror(
            audiomack::open_stream(http, id).await,
            providers,
            params,
            "audiomack",
        )
        .map(Some);
    }
    if uri.contains("gaana.com/") {
        let st = s.gaana.ok_or("gaana not initialized")?;
        return try_direct_or_mirror(
            gaana::open_stream(http, st, id).await,
            providers,
            params,
            "gaana",
        )
        .map(Some);
    }
    if let Some(yt) = s.ytdlp
        && yt.enabled
        && (uri.contains("youtube.com/") || uri.contains("youtu.be/"))
    {
        return ytdlp::open_stream(yt, id).await.map(Some);
    }
    let source_name = params["sourceName"].as_str().unwrap_or("");
    if source_name == "reddit" || reddit::can_handle(id) || reddit::can_handle(uri) {
        return Ok(Some(reddit::open_stream(http, id)));
    }
    if source_name == "tiktok" || tiktok::can_handle(id) || tiktok::can_handle(uri) {
        return Ok(Some(tiktok::open_stream(http, id)));
    }
    if source_name == "mixcloud" || mixcloud::can_handle(uri) {
        return Ok(Some(mixcloud::open_stream(http, id)));
    }
    if source_name == "clypit" || uri.contains("clyp.it/") {
        return Ok(Some(clypit::open_stream(http, id)));
    }
    if source_name == "soundgasm" || uri.contains("soundgasm.net/") {
        return Ok(Some(soundgasm::open_stream(http, id)));
    }
    if source_name == "pixeldrain" || uri.contains("pixeldrain.com/") {
        return Ok(Some(pixeldrain::open_stream(http, id)));
    }
    if source_name == "getyarn" || uri.contains("getyarn.io/") {
        return Ok(Some(getyarn::open_stream(http, id)));
    }
    if source_name == "ocremix" || uri.contains("ocremix.org/") {
        return Ok(Some(ocremix::open_stream(http, id)));
    }
    Ok(None)
}

pub async fn handle_open_stream(
    http: &reqwest::Client,
    s: &Sources<'_>,
    providers: &[String],
    params: &Value,
) -> Result<Value, String> {
    let source_name = params["sourceName"].as_str().unwrap_or("");
    let id = params["identifier"].as_str().unwrap_or("");
    eprintln!("DEBUG cantus-src: open_stream source={source_name} id={id}");
    let result = open_stream_inner(http, s, providers, params).await;
    match &result {
        Ok(value) => {
            let hint = value.get("hint_ext").and_then(Value::as_str).unwrap_or("-");
            let mirror = value
                .get("mirror")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            eprintln!(
                "DEBUG cantus-src: open_stream ok source={source_name} hint={hint} mirror={mirror}"
            );
        }
        Err(error) => {
            eprintln!("WARN cantus-src: open_stream failed source={source_name} err={error}");
        }
    }
    result
}

async fn open_stream_inner(
    http: &reqwest::Client,
    s: &Sources<'_>,
    providers: &[String],
    params: &Value,
) -> Result<Value, String> {
    let id = params["identifier"].as_str().unwrap_or("");
    let uri = params["uri"].as_str().unwrap_or("");
    if let Some(value) = try_builtin_stream(http, s, providers, params, id, uri).await? {
        return Ok(value);
    }
    let source_name = params["sourceName"].as_str().unwrap_or("");
    let local_address = params
        .get("routePlannerAddress")
        .and_then(Value::as_str)
        .and_then(|address| address.trim().parse::<std::net::IpAddr>().ok());
    let is_deezer = source_name == "deezer"
        || uri.contains("deezer.com")
        || (source_name.is_empty() && uri.is_empty() && id.chars().all(|c| c.is_ascii_digit()));
    if is_deezer {
        let st = s.deezer.ok_or("deezer not initialized")?;
        if st.arl.is_some() && st.master_decryption_key.is_some() {
            return try_direct_or_mirror(
                deezer::open_stream(http, st, id, local_address).await,
                providers,
                params,
                "deezer",
            );
        }
        let q = mirror_queries(providers, params, "deezer");
        return if q.is_empty() {
            deezer::open_stream(http, st, id, local_address).await
        } else {
            Ok(json!({ "mirror": q }))
        };
    }

    // Apple Music/Tidal/Pandora/Spotify have no direct playable URL here; mirror them.
    let mirror_only = matches!(source_name, "applemusic" | "tidal" | "pandora" | "spotify")
        || applemusic::can_handle(id)
        || applemusic::can_handle(uri);
    let q = mirror_queries(providers, params, source_name);
    if mirror_only {
        return if q.is_empty() {
            Err(format!(
                "no direct stream or mirror providers configured for {source_name}:{id}"
            ))
        } else {
            Ok(json!({ "mirror": q }))
        };
    }

    if q.is_empty() {
        spotify::open_stream(http, s.spotify.ok_or("spotify not initialized")?, id).await
    } else {
        Ok(json!({ "mirror": q }))
    }
}
