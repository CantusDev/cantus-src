<div align="center">

# cantus-src

**every music source you'd ever need, packed into one cantus plugin.**

[![Rust](https://img.shields.io/badge/Rust-2024-000000?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Cantus](https://img.shields.io/badge/Cantus-Plugin-5865F2)](https://github.com/CantusDev/Cantus)
[![License](https://img.shields.io/badge/license-AGPL--3.0-blue)](LICENSE)

[Sources](#supported-sources) · [Configuration](#configuration) · [Build](#build) · [Credits](#credits)

</div>

---

`cantus-src` adds 13 music/TTS sources, ISRC-aware mirror fallback (`providers`), and LRCLIB synced lyrics support to Cantus over `stdin`/`stdout` JSON-RPC.

## Supported Sources

| Source | Prefixes / URLs | Notes |
| --- | --- | --- |
| **Spotify** | `spsearch:`, `sprec:`, `open.spotify.com/`, `spotify.link/` | Metadata via `api_url` / `anonymous_token_url`, playback via `providers` |
| **Deezer** | `dzsearch:`, `dzisrc:`, `dzrec:`, `deezer.com/`, `deezer.page.link/` | 0-config public metadata; full `BF_CBC_STRIPE` streams with `arl` & `master_decryption_key` |
| **Apple Music** | `amsearch:`, `music.apple.com/` | 0-config auto JWT (or `media_api_token` & `country_code`), playback via `providers` |
| **Tidal** | `tdsearch:`, `tdrec:`, `tidal.com/` | Metadata via Tidal API (`token`, `countryCode`), playback via `providers` |
| **Flowery TTS** | `ftts://` | Direct TTS audio (`voice`, `translate`, `silence`, `speed`, `audioFormat`) |
| **JioSaavn** | `jssearch:`, `jsrec:`, `jsprev:`, `jiosaavn.com/` | Direct stream decryption (`secretKey`) with `providers` fallback |
| **Yandex Music** | `ymsearch:`, `ymrec:`, `music.yandex.*` | Requires `accessToken`; direct stream with `providers` fallback |
| **VK Music** | `vksearch:`, `vkrec:`, `vk.com/`, `vk.ru/` | Requires `userToken`; direct stream with `providers` fallback |
| **Qobuz** | `qbsearch:`, `qbisrc:`, `qbrec:`, `qobuz.com/` | Optional `userOauthToken`, `appId`, `appSecret` with `providers` fallback |
| **Audiomack** | `admsearch:`, `audiomack.com/` | 0-config direct stream with `providers` fallback |
| **Gaana** | `gnsearch:`, `gaana.com/` | Optional `apiUrl` with `providers` fallback |
| **Pandora** | `pdsearch:`, `pandora.com/` | Optional `remoteTokenUrl` or `authToken` + `csrfToken`, playback via `providers` |
| **yt-dlp** | `ytsearch:`, `youtube.com/`, `youtu.be/` | Disabled by default (`ytdlp.enabled = true`) |
| **Mirror Fallback** | `providers` | Resolves `open_stream` through `SourceManagerRegistry` with `%ISRC%` / `%QUERY%` and loop protection |
| **Lyrics** | `/v4/lyrics` | Synced & plain lyrics via [LRCLIB](https://lrclib.net) |

## Configuration

Add under `[plugins.cantus-src]` in `cantus.toml` and place the plugin folder in `plugins/cantus-src/`.

<details>
<summary>View example cantus.toml configuration</summary>

```toml
[plugins.cantus-src]
providers = [
    "dzisrc:%ISRC%",
    "ytmsearch:\"%ISRC%\"",
    "ytmsearch:%QUERY%",
    "scsearch:%QUERY%",
    "ytsearch:%QUERY%",
]

[plugins.cantus-src.spotify]
api_url = "https://your-lavatools.example.com/api/pulselink"
anonymous_token_url = "https://your-lavatools.example.com/api/spotify/token"

[plugins.cantus-src.deezer]
arl = ""
master_decryption_key = ""
formats = ["MP3_128", "MP3_64"]

[plugins.cantus-src.applemusic]
country_code = "us"
media_api_token = ""

# Optional source-specific settings:
# [plugins.cantus-src.tidal]
# countryCode = "US"
# token = ""
#
# [plugins.cantus-src.flowerytts]
# voice = ""
# translate = false
# silence = 0
# speed = 1.0
# audioFormat = "mp3"
#
# [plugins.cantus-src.jiosaavn]
# secretKey = ""
#
# [plugins.cantus-src.yandexmusic]
# accessToken = ""
#
# [plugins.cantus-src.vkmusic]
# userToken = ""
#
# [plugins.cantus-src.qobuz]
# userOauthToken = ""
# appId = ""
# appSecret = ""
#
# [plugins.cantus-src.gaana]
# apiUrl = "https://gaanapi-wine.vercel.app/api"
#
# [plugins.cantus-src.pandora]
# remoteTokenUrl = "https://get.1lucas1apk.fun/pandora/gettoken"
# authToken = ""
# csrfToken = ""
#
# [plugins.cantus-src.ytdlp]
# enabled = false
# path = "yt-dlp"
# searchLimit = 10
```

</details>

`ytdlp` can also be enabled with `[plugins.cantus-src.sources] ytdlp = true`;
keep it off while `cantus-yt` is installed. `applemusic` also accepts
`countryCode`/`mediaAPIToken`, and `deezer` accepts `masterDecryptionKey`.

## Build

```bash
cargo build --release
```

## Credits

Based on **[LavaSrc](https://github.com/topi314/LavaSrc)** and **[PulseLink](https://github.com/ItzRandom23/PulseLink)**.

## License

Licensed under **AGPL-3.0** — see [`LICENSE`](LICENSE).
