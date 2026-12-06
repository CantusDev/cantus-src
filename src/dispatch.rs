use crate::applemusic::{self, AppleMusicState};
use crate::audiomack;
use crate::deezer::{self, DeezerState};
use crate::flowerytts::{self, FloweryTtsState};
use crate::gaana::{self, GaanaState};
use crate::jiosaavn::{self, JioSaavnState};
use crate::pandora::{self, PandoraState};
use crate::qobuz::{self, QobuzState};
use crate::spotify::{self, SpotifyState};
use crate::tidal::{self, TidalState};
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

pub fn mirror_queries(providers: &[String], params: &Value, is_deezer: bool) -> Vec<String> {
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
    if deezer::can_handle(id) {
        return deezer::load_item(http, id).await;
    }
    if spotify::can_handle(id) {
        return spotify::load_item(http, s.spotify.ok_or("spotify not initialized")?, id).await;
    }
    if applemusic::can_handle(id) {
        return applemusic::load_item(
            http,
            s.applemusic.ok_or("applemusic not initialized")?,
            id,
        )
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

pub async fn handle_open_stream(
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
        return try_direct_or_mirror(
            yandexmusic::open_stream(http, st, id).await,
            providers,
            params,
            false,
        );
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
    let source_name = params["sourceName"].as_str().unwrap_or("");
    let is_deezer = source_name == "deezer"
        || uri.contains("deezer.com")
        || (source_name.is_empty() && uri.is_empty() && id.chars().all(|c| c.is_ascii_digit()));
    if is_deezer {
        let st = s.deezer.ok_or("deezer not initialized")?;
        if st.arl.is_some() && st.master_decryption_key.is_some() {
            return try_direct_or_mirror(
                deezer::open_stream(http, st, id).await,
                providers,
                params,
                true,
            );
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
