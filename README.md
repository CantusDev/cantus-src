# cantus-src

just a bunch of extra audio sources for **Cantus**

## Supported Sources

| Source | Prefixes / URLs | Notes |
| :--- | :--- | :--- |
| **Spotify** | `spsearch:`, `sprec:`, `open.spotify.com/`, `spotify.link/` | Metadata via `api_url` / `anonymous_token_url`, playback via `providers` |
| **Deezer** | `dzsearch:`, `dzisrc:`, `dzrec:`, `deezer.com/`, `deezer.page.link/` | 0-config public metadata; optional `BF_CBC_STRIPE` full stream with `arl` & `master_decryption_key` |
| **Apple Music** | `amsearch:`, `music.apple.com/` | 0-config auto JWT (or optional `media_api_token` & `country_code`), playback via `providers` |
| **Mirror Fallback** | `providers` | Resolves `open_stream` through `SourceManagerRegistry` with `%ISRC%` dash-stripping and loop protection |

## Configuration (`cantus.toml`)

```toml
[server]
port = 2333
address = "0.0.0.0"

[cantus.server]
password = "youshallnotpass"
playerUpdateInterval = 5
trackStuckThresholdMs = 10000

[cantus.server.sources]
http = true
local = false
soundcloud = true
bandcamp = true

[plugins.cantussrc]
providers = [
    "dzisrc:\"%ISRC%\"",
    "ytmsearch:\"%ISRC%\"",
    "ytmsearch:%QUERY%",
    "scsearch:%QUERY%",
    "ytsearch:%QUERY%",
]

[plugins.cantussrc.spotify]
api_url = "https://your-lavatools.example.com/api/pulselink"
anonymous_token_url = "https://your-lavatools.example.com/api/spotify/token"

[plugins.cantussrc.deezer]
arl = ""    
master_decryption_key = ""
formats = ["MP3_128", "MP3_64"]

[plugins.cantussrc.applemusic]
country_code = "us"
media_api_token = ""
```

## Build

```bash
cargo build --release
```

## Credits

`cantus-src` is primarily based on **[LavaSrc](https://github.com/topi314/LavaSrc)**, with additional references from **[PulseLink](https://github.com/ItzRandom23/PulseLink)**.

## License

Licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)** — see [`LICENSE`](LICENSE) for details.
