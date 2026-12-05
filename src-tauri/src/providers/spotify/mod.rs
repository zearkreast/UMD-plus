//! Songs shared from Spotify.
//!
//! Spotify's own audio is encrypted, and nothing here goes near it. What a
//! Spotify link gives this app is a description: the song, who made it, the
//! album it is on and how long it runs. The sound is the same recording as
//! published on YouTube, found by that description and downloaded like any
//! other YouTube audio; the description then names the file and becomes its
//! tags.
//!
//! The description comes from pages Spotify serves to anyone, with no account
//! and no key: the embedded player for an album, playlist or artist, which
//! lists their songs, and the catalogue its client reads with the anonymous
//! token that page carries (see [`catalog`]). A song's own page is the fallback
//! when the catalogue does not answer.
//!
//! Finding the recording is the expensive part, so an album is listed without
//! it and each song is looked for only when its own download starts.

mod catalog;
mod matching;
mod picks;

use futures_util::{stream, StreamExt};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::model::{
    FormatKind, MatchConfidence, MediaFormat, MediaKind, MediaMetadata, MusicTags, PlatformId, SongCandidate,
    TrackSummary, WatermarkSupport,
};
use crate::providers::{detect, engine, generic};
use crate::settings::Settings;
use crate::{log_debug, log_info};

pub const PROVIDER_ID: &str = "spotify";

/// The format a song is listed with before its recording has been found. It
/// stands for the AAC stream every YouTube upload carries, which is what the
/// download will take unless another format is asked for.
const PENDING_FORMAT_ID: &str = "spotify-pending";

/// A playlist listed only as far as the embedded player goes.
const WARN_LIMITED: &str = "spotifyLimited";
/// Songs of a playlist the catalogue would not describe, left out.
const WARN_PARTIAL: &str = "spotifyPartial";

/// The embedded player stops listing here.
const EMBED_LIMIT: usize = 100;

/// Songs described by the catalogue at once while a playlist is listed.
const CATALOG_READS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Track,
    Album,
    Playlist,
    Artist,
}

impl Kind {
    fn path(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Playlist => "playlist",
            Self::Artist => "artist",
        }
    }
}

#[derive(Debug, PartialEq)]
struct Link {
    kind: Kind,
    id: String,
}

/// An `open.spotify.com` address of a song, album, playlist or artist, in any
/// of the forms the app shares: with a language prefix, a tracking query, or
/// both.
fn parse_link(url: &str) -> Option<Link> {
    let info = detect::classify(url)?;
    if info.host != "open.spotify.com" && info.host != "play.spotify.com" {
        return None;
    }
    let path = info.path.split(['?', '#']).next().unwrap_or_default();
    let mut segments = path.split('/').filter(|segment| !segment.is_empty()).peekable();
    if segments.peek().is_some_and(|segment| segment.starts_with("intl-")) {
        segments.next();
    }
    let kind = match segments.next()? {
        "track" => Kind::Track,
        "album" => Kind::Album,
        "playlist" => Kind::Playlist,
        "artist" => Kind::Artist,
        _ => return None,
    };
    let id = segments.next()?;
    if id.len() < 10 || !id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    Some(Link {
        kind,
        id: id.to_string(),
    })
}

fn page_url(kind: Kind, id: &str) -> String {
    format!("https://open.spotify.com/{}/{id}", kind.path())
}

/// Read a Spotify link, or `None` when it is not one.
///
/// A song is looked for at once, so it previews with the recording it will
/// download, or as not found. An album, playlist or artist is only listed.
pub async fn analyze(url: &str, settings: &Settings) -> AppResult<Option<MediaMetadata>> {
    let Some(link) = parse_link(url) else {
        return Ok(None);
    };

    if link.kind == Kind::Track {
        let tags = read_song(&link.id, settings).await?;
        return match look_up(pending_song(tags), settings).await? {
            Ok(song) | Err(song) => Ok(Some(song)),
        };
    }

    let state = read_embed(link.kind, &link.id, settings).await?;
    let entity = state
        .pointer("/data/entity")
        .ok_or_else(|| AppError::Parse("the Spotify player page had no song list".into()))?;
    let listed = list_collection(entity, link.kind)
        .ok_or_else(|| AppError::Unsupported("Spotify listed no songs for this link".into()))?;
    let listed = match link.kind {
        Kind::Playlist => complete_playlist(listed, &link.id, settings).await,
        _ => listed,
    };
    collection(listed, link.kind, &link.id)
        .map(Some)
        .ok_or_else(|| AppError::Unsupported("Spotify listed no songs for this link".into()))
}

/// Whether a song still has to be looked for before it can be downloaded.
pub fn is_pending(metadata: &MediaMetadata) -> bool {
    metadata
        .music
        .as_ref()
        .is_some_and(|music| music.stream_page.is_none())
}

// -- reading Spotify ----------------------------------------------------------

/// How the app introduces itself to Spotify. A browser's name is answered
/// with the web player, an empty shell its script fills in; a program that
/// says what it is gets the page with the song's tags in its head, the one
/// link previews are made from.
const AGENT: &str = concat!("Mozilla/5.0 (compatible; UniversalDownloader/", env!("CARGO_PKG_VERSION"), ")");

async fn fetch_page(url: &str, settings: &Settings) -> AppResult<String> {
    let client = crate::net::client(settings)?;
    let response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml")
        .header(reqwest::header::ACCEPT_LANGUAGE, "en")
        .send()
        .await?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::from_status(status.as_u16(), "Spotify did not serve the page"));
    }
    Ok(response.text().await?)
}

static NEXT_DATA: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?s)<script id="__NEXT_DATA__" type="application/json">(.*?)</script>"#)
        .expect("next data pattern is valid")
});

/// The embedded player's page state, its catalogue token kept on the way.
async fn read_embed(kind: Kind, id: &str, settings: &Settings) -> AppResult<Value> {
    let html = fetch_page(&format!("https://open.spotify.com/embed/{}/{id}", kind.path()), settings).await?;
    let state = embed_state(&html).ok_or_else(|| AppError::Parse("the Spotify player page had no song list".into()))?;
    catalog::remember_token(&state);
    Ok(state)
}

fn embed_state(html: &str) -> Option<Value> {
    let json = NEXT_DATA.captures(html)?.get(1)?.as_str();
    let root: Value = serde_json::from_str(json).ok()?;
    root.pointer("/props/pageProps/state").cloned()
}

static META: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"<meta\s+(?:property|name)="([^"]+)"\s+content="([^"]*)""#).expect("meta pattern is valid")
});

/// A song as the catalogue describes it. Without the catalogue, its own page
/// still names its album and place, and the embedded player its artists and
/// length.
async fn read_song(id: &str, settings: &Settings) -> AppResult<MusicTags> {
    let url = page_url(Kind::Track, id);
    if let Some(token) = catalog::token() {
        match catalog::track(id, &url, &token, settings).await {
            Ok(song) => return Ok(song),
            Err(err) => log_debug!("spotify", "the catalogue did not describe the song: {err}"),
        }
    }

    let embed = read_embed(Kind::Track, id, settings).await;
    if let (Ok(_), Some(token)) = (&embed, catalog::token()) {
        match catalog::track(id, &url, &token, settings).await {
            Ok(song) => return Ok(song),
            Err(err) => log_debug!("spotify", "the catalogue did not describe the song: {err}"),
        }
    }

    match fetch_page(&url, settings).await.map(|html| song_from_page(&html, &url)) {
        Ok(Some(song)) => return Ok(song),
        Ok(None) => log_debug!("spotify", "the song page carried no tags; reading the player instead"),
        Err(err) => log_debug!("spotify", "the song page could not be read ({err}); reading the player instead"),
    }
    let state = embed?;
    state
        .pointer("/data/entity")
        .and_then(|entity| song_from_embed(entity, &url))
        .ok_or_else(|| AppError::Parse("Spotify named no song for this link".into()))
}

fn song_from_embed(entity: &Value, page_url: &str) -> Option<MusicTags> {
    let title = entity
        .get("name")
        .or_else(|| entity.get("title"))
        .and_then(Value::as_str)?
        .trim()
        .to_string();
    let artists: Vec<String> = entity
        .get("artists")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|artist| artist.get("name").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    Some(MusicTags {
        title,
        album_artist: artists.first().cloned(),
        artists,
        release_date: entity
            .pointer("/releaseDate/isoString")
            .and_then(Value::as_str)
            .and_then(|iso| iso.get(..10))
            .map(str::to_string),
        duration_sec: entity
            .get("duration")
            .and_then(Value::as_f64)
            .filter(|ms| *ms > 0.0)
            .map(|ms| ms / 1000.0),
        cover_url: largest_image(entity),
        page_url: page_url.to_string(),
        ..MusicTags::default()
    })
}

fn song_from_page(html: &str, page_url: &str) -> Option<MusicTags> {
    let head = &html[..head_end(html)];
    let meta: Vec<(String, String)> = META
        .captures_iter(head)
        .filter_map(|capture| {
            Some((
                capture.get(1)?.as_str().to_string(),
                generic::decode_entities(capture.get(2)?.as_str()),
            ))
        })
        .collect();
    let first = |key: &str| {
        meta.iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };

    let title = first("og:title")?;
    // "Artist, Artist · Album · Song · 2020"
    let description = first("og:description").unwrap_or_default();
    let parts: Vec<&str> = description.split(" · ").map(str::trim).collect();

    let mut artists: Vec<String> = meta
        .iter()
        .filter(|(name, _)| name == "music:musician_description")
        .map(|(_, value)| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect();
    if artists.is_empty() {
        artists = parts.first().map(|line| split_artists(line)).unwrap_or_default();
    }

    Some(MusicTags {
        title,
        album_artist: artists.first().cloned(),
        artists,
        album: (parts.len() >= 3).then(|| parts[1].to_string()).filter(|album| !album.is_empty()),
        track_number: first("music:album:track").and_then(|value| value.parse().ok()),
        release_date: first("music:release_date"),
        duration_sec: first("music:duration").and_then(|value| value.parse().ok()),
        cover_url: first("og:image"),
        page_url: page_url.to_string(),
        ..MusicTags::default()
    })
}

/// Where `<head>` ends, or the whole page when that cannot be found. Keeps
/// the tag search off the hundreds of kilobytes of script that follow.
fn head_end(html: &str) -> usize {
    html.find("</head>").unwrap_or(html.len())
}

fn split_artists(line: &str) -> Vec<String> {
    line.split(", ")
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

/// The largest picture the embedded player lists.
fn largest_image(entity: &Value) -> Option<String> {
    let from_identity = entity
        .pointer("/visualIdentity/image")
        .and_then(Value::as_array)
        .and_then(|images| {
            images
                .iter()
                .max_by_key(|image| image.get("maxWidth").and_then(Value::as_u64).unwrap_or(0))
        })
        .and_then(|image| image.get("url").and_then(Value::as_str));
    let from_cover = entity
        .pointer("/coverArt/sources")
        .and_then(Value::as_array)
        .and_then(|sources| sources.first())
        .and_then(|source| source.get("url").and_then(Value::as_str));
    from_identity.or(from_cover).map(str::to_string)
}

/// An album, playlist or artist as listed, before it is made metadata.
struct Listed {
    name: String,
    subtitle: Option<String>,
    cover: Option<String>,
    songs: Vec<MusicTags>,
    warnings: Vec<String>,
}

fn list_collection(entity: &Value, kind: Kind) -> Option<Listed> {
    let text = |key: &str| {
        entity
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let name = text("name").or_else(|| text("title"))?;
    let subtitle = text("subtitle");
    let cover = largest_image(entity);

    let songs: Vec<MusicTags> = entity
        .get("trackList")
        .and_then(Value::as_array)?
        .iter()
        .enumerate()
        .filter_map(|(index, track)| {
            let title = track.get("title").and_then(Value::as_str)?.trim().to_string();
            let song_id = track
                .get("uri")
                .and_then(Value::as_str)?
                .strip_prefix("spotify:track:")?
                .to_string();
            let artists = track
                .get("subtitle")
                .and_then(Value::as_str)
                .map(split_artists)
                .unwrap_or_default();
            // Only an album says what album its songs are on; a playlist's
            // and an artist's songs each have their own, read from the
            // catalogue when the song is downloaded.
            let on_album = kind == Kind::Album;
            Some(MusicTags {
                title,
                artists,
                album: on_album.then(|| name.clone()),
                album_artist: if on_album { subtitle.clone() } else { None },
                track_number: on_album.then_some(index as u32 + 1),
                duration_sec: track
                    .get("duration")
                    .and_then(Value::as_f64)
                    .filter(|ms| *ms > 0.0)
                    .map(|ms| ms / 1000.0),
                cover_url: if on_album { cover.clone() } else { None },
                page_url: page_url(Kind::Track, &song_id),
                collection: Some(name.clone()),
                ..MusicTags::default()
            })
        })
        .filter(|song| !song.title.is_empty())
        .collect();

    Some(Listed {
        name,
        subtitle,
        cover,
        songs,
        warnings: Vec::new(),
    })
}

/// A playlist as the catalogue lists it: every song, in order, local files
/// included, where the embedded player stops at a hundred.
async fn complete_playlist(mut listed: Listed, id: &str, settings: &Settings) -> Listed {
    let items = match catalog::token() {
        Some(token) => catalog::playlist(id, &token, settings).await,
        None => Err(AppError::Other("no catalogue token".into())),
    };
    let items = match items {
        Ok(items) if !items.is_empty() => items,
        Ok(_) => return listed,
        Err(err) => {
            log_debug!("spotify", "the catalogue did not list the playlist: {err}");
            if listed.songs.len() >= EMBED_LIMIT {
                listed.warnings.push(WARN_LIMITED.to_string());
            }
            return listed;
        }
    };
    let token = catalog::token().unwrap_or_default();
    let playlist_url = page_url(Kind::Playlist, id);
    let embedded = std::mem::take(&mut listed.songs);
    let name = listed.name.clone();

    let reads = items.into_iter().enumerate().map(|(index, item)| {
        let known = match &item {
            catalog::Item::Track(track) => {
                let url = page_url(Kind::Track, track);
                embedded.iter().find(|song| song.page_url == url).cloned()
            }
            catalog::Item::Local { .. } => None,
        };
        let token = token.clone();
        let playlist_url = playlist_url.clone();
        let name = name.clone();
        async move {
            match item {
                _ if known.is_some() => known,
                catalog::Item::Track(track) => {
                    let url = page_url(Kind::Track, &track);
                    match catalog::track(&track, &url, &token, settings).await {
                        Ok(song) => Some(MusicTags {
                            collection: Some(name),
                            ..song
                        }),
                        Err(err) => {
                            log_debug!("spotify", "{url} was not described: {err}");
                            None
                        }
                    }
                }
                catalog::Item::Local { artist, album, title, seconds } => Some(MusicTags {
                    title,
                    artists: (!artist.is_empty()).then_some(artist).into_iter().collect(),
                    album: (!album.is_empty()).then_some(album),
                    duration_sec: seconds,
                    page_url: format!("{playlist_url}#local-{}", index + 1),
                    collection: Some(name),
                    ..MusicTags::default()
                }),
            }
        }
    });
    let read: Vec<Option<MusicTags>> = stream::iter(reads).buffered(CATALOG_READS).collect().await;
    let missing = read.iter().filter(|song| song.is_none()).count();
    if missing > 0 {
        log_info!("spotify", "{missing} songs of the playlist could not be described");
        listed.warnings.push(WARN_PARTIAL.to_string());
    }
    listed.songs = read.into_iter().flatten().collect();
    listed
}

fn collection(listed: Listed, kind: Kind, id: &str) -> Option<MediaMetadata> {
    let Listed {
        name,
        subtitle,
        cover,
        songs,
        warnings,
    } = listed;
    if songs.is_empty() {
        return None;
    }
    let url = page_url(kind, id);

    let tracks = songs
        .iter()
        .enumerate()
        .map(|(index, song)| TrackSummary {
            position: index as u32 + 1,
            title: song.title.clone(),
            artists: song.artist_line(),
            duration_sec: song.duration_sec,
            url: None,
        })
        .collect();
    let entries: Vec<MediaMetadata> = songs
        .into_iter()
        .map(|song| {
            // The name its download goes by in the list, where a title alone
            // says little.
            let shown = match song.artist_line() {
                artists if artists.is_empty() => song.title.clone(),
                artists => format!("{artists} - {}", song.title),
            };
            MediaMetadata {
                title: shown,
                ..pending_song(song)
            }
        })
        .collect();

    // An artist's "subtitle" is the heading of the list, not a person.
    let creator = match kind {
        Kind::Artist => Some(name.clone()),
        _ => subtitle,
    };

    Some(MediaMetadata {
        url: url.clone(),
        canonical_url: url,
        media_kind: MediaKind::Gallery,
        title: name,
        creator,
        thumbnail_url: cover,
        duration_sec: None,
        entry_count: Some(entries.len() as u32),
        tracks,
        music: None,
        entries,
        warnings,
        ..pending_song(MusicTags::default())
    })
}

/// A song as listed, before its recording has been looked for.
fn pending_song(tags: MusicTags) -> MediaMetadata {
    MediaMetadata {
        url: tags.page_url.clone(),
        canonical_url: tags.page_url.clone(),
        platform: PlatformId::Spotify,
        platform_label: PlatformId::Spotify.label().to_string(),
        provider_id: PROVIDER_ID.to_string(),
        media_kind: MediaKind::Audio,
        title: tags.title.clone(),
        creator: (!tags.artists.is_empty()).then(|| tags.artist_line()),
        description: None,
        thumbnail_url: tags.cover_url.clone(),
        duration_sec: tags.duration_sec,
        view_count: None,
        like_count: None,
        upload_date: upload_date(tags.release_date.as_deref()),
        is_live: false,
        formats: vec![pending_format()],
        entry_count: None,
        watermark_support: WatermarkSupport::NotApplicable,
        range_fetchable: false,
        warnings: Vec::new(),
        entries: Vec::new(),
        tracks: Vec::new(),
        items: Vec::new(),
        music: Some(tags),
        listing: false,
        list_url: None,
        subtitles: Vec::new(),
        file_tags: Default::default(),
    }
}

fn pending_format() -> MediaFormat {
    MediaFormat {
        id: PENDING_FORMAT_ID.to_string(),
        kind: FormatKind::Audio,
        container: "m4a".to_string(),
        protocol: "https".to_string(),
        has_video: false,
        has_audio: true,
        width: None,
        height: None,
        fps: None,
        vcodec: None,
        acodec: Some("mp4a.40.2".to_string()),
        tbr: None,
        vbr: None,
        abr: None,
        filesize: None,
        filesize_approx: None,
        quality_label: "AAC".to_string(),
        watermarked: None,
        note: None,
        needs_engine_download: false,
        language: None,
        language_preference: None,
        url: None,
        http_headers: Vec::new(),
    }
}

/// `2020-03-20` as the `20200320` the rest of the app keeps dates in. A bare
/// year is not a day, and is left out rather than pinned to the first of
/// January.
fn upload_date(release: Option<&str>) -> Option<String> {
    let release = release?;
    let digits: String = release.chars().filter(char::is_ascii_digit).collect();
    (digits.len() == 8).then_some(digits)
}

// -- finding the recording ----------------------------------------------------

/// Find a pending song's recording and read it, so it can be downloaded.
pub async fn resolve(item: MediaMetadata, settings: &Settings) -> AppResult<MediaMetadata> {
    match look_up(item, settings).await? {
        Ok(song) => Ok(song),
        Err(song) => {
            let words = song.music.as_ref().map(matching::search_words).unwrap_or_default();
            Err(AppError::NoMatch(format!("no recording of \"{words}\" was found on YouTube")))
        }
    }
}

/// A pending song with its recording found, or as not found: still described,
/// with what the search turned up to pick from.
async fn look_up(item: MediaMetadata, settings: &Settings) -> AppResult<Result<MediaMetadata, MediaMetadata>> {
    let Some(tags) = item.music.clone() else {
        return Ok(Ok(item));
    };
    if tags.stream_page.is_some() {
        return Ok(Ok(item));
    }
    let tags = described(tags, settings).await;

    match matching::find(&tags, settings).await? {
        matching::Outcome::Found { recording, matched, candidates } => {
            log_info!("spotify", "matched \"{}\" to {}", tags.title, recording.canonical_url);
            Ok(Ok(merge(
                MusicTags {
                    matched: Some(matched),
                    candidates,
                    ..tags
                },
                *recording,
            )))
        }
        matching::Outcome::Missing { candidates } => {
            log_info!("spotify", "found no recording of \"{}\"", tags.title);
            Ok(Err(pending_song(MusicTags {
                candidates,
                not_found: true,
                ..tags
            })))
        }
    }
}

/// A listed song with what the catalogue adds to it: the album and place of a
/// playlist's song, every artist by name, its ISRC and label. Failing costs
/// the tags, not the song.
async fn described(tags: MusicTags, settings: &Settings) -> MusicTags {
    if tags.isrc.is_some() {
        return tags;
    }
    let Some(link) = parse_link(&tags.page_url).filter(|link| link.kind == Kind::Track) else {
        return tags;
    };
    match read_song(&link.id, settings).await {
        Ok(page) => complete(tags, page),
        Err(err) => {
            log_debug!("spotify", "the song could not be described: {err}");
            tags
        }
    }
}

/// What the catalogue adds to a song listed from an album or playlist. The
/// listing's own name for it and the list it came from stand.
fn complete(listed: MusicTags, page: MusicTags) -> MusicTags {
    MusicTags {
        title: listed.title,
        collection: listed.collection,
        page_url: listed.page_url,
        artists: if page.artists.is_empty() { listed.artists } else { page.artists },
        album: page.album.or(listed.album),
        album_artist: page.album_artist.or(listed.album_artist),
        track_number: page.track_number.or(listed.track_number),
        disc_number: page.disc_number.or(listed.disc_number),
        release_date: page.release_date.or(listed.release_date),
        duration_sec: listed.duration_sec.or(page.duration_sec),
        cover_url: page.cover_url.or(listed.cover_url),
        ..page
    }
}

/// The recording's streams under the song's own description.
///
/// Only its sound is kept, and of that the AAC renditions when there are any:
/// they go into an M4A file as they are, where Opus would have to be
/// re-encoded to become one. A rendition with its loudness compressed is
/// dropped when the original is also offered.
fn merge(mut tags: MusicTags, found: MediaMetadata) -> MediaMetadata {
    let audio: Vec<MediaFormat> = found
        .formats
        .iter()
        .filter(|format| format.kind == FormatKind::Audio)
        .cloned()
        .collect();
    let uncompressed: Vec<MediaFormat> = audio.iter().filter(|format| !is_drc(format)).cloned().collect();
    let audio = if uncompressed.is_empty() { audio } else { uncompressed };
    let aac: Vec<MediaFormat> = audio
        .iter()
        .filter(|format| format.container == "m4a" || format.acodec.as_deref().is_some_and(|codec| codec.starts_with("mp4a")))
        .cloned()
        .collect();
    let formats = if !aac.is_empty() {
        aac
    } else if !audio.is_empty() {
        audio
    } else {
        found.formats.clone()
    };

    tags.stream_page = Some(found.canonical_url.clone());
    tags.not_found = false;
    if tags.duration_sec.is_none() {
        tags.duration_sec = found.duration_sec;
    }
    if tags.cover_url.is_none() {
        tags.cover_url = found.thumbnail_url.clone();
    }

    let mut song = pending_song(tags);
    song.provider_id = found.provider_id;
    song.formats = formats;
    song.duration_sec = song.duration_sec.or(found.duration_sec);
    song
}

fn is_drc(format: &MediaFormat) -> bool {
    format.id.to_ascii_lowercase().ends_with("-drc")
        || format.note.as_deref().is_some_and(|note| note.to_ascii_lowercase().contains("drc"))
}

// -- choosing the recording ---------------------------------------------------

/// A song with the recordings it may be, to choose from: what its own lookup
/// found, or a search made now without reading any of them.
pub async fn choices(item: MediaMetadata, settings: &Settings) -> AppResult<MusicTags> {
    let tags = item
        .music
        .ok_or_else(|| AppError::Unsupported("this is not a song from Spotify".into()))?;
    let mut tags = described(tags, settings).await;
    if tags.candidates.is_empty() {
        tags.candidates = matching::candidates(&tags, settings).await.unwrap_or_default();
    }
    if let Some(pick) = picks::chosen(&tags.page_url) {
        tags.matched = Some(pick);
    }
    Ok(tags)
}

/// Keep `url` as the recording of the song at `page_url`. `listed` is how a
/// search described it; a link pasted by hand is read to describe it.
pub async fn choose(
    page_url: &str,
    url: &str,
    listed: Option<SongCandidate>,
    turned_down: Option<&str>,
    settings: &Settings,
) -> AppResult<()> {
    let candidate = match listed.filter(|candidate| candidate.url == url) {
        Some(candidate) => candidate,
        None => {
            if detect::detect_platform(url) != PlatformId::Youtube {
                return Err(AppError::InvalidUrl(format!("not a YouTube link: {url}")));
            }
            let recording = engine::EngineProvider.analyze(url, settings, None).await?;
            matching::candidate_of(&recording, MatchConfidence::Picked)
        }
    };
    let turned_down = turned_down.and_then(matching::video_id);
    picks::choose(page_url, candidate, turned_down.as_deref());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_the_addresses_spotify_shares() {
        let link = |url: &str| parse_link(url).map(|link| (link.kind, link.id));
        assert_eq!(
            link("https://open.spotify.com/track/0VjIjW4GlUZAMYd2vXMi3b?si=abc123"),
            Some((Kind::Track, "0VjIjW4GlUZAMYd2vXMi3b".into()))
        );
        assert_eq!(
            link("https://open.spotify.com/intl-tr/album/4yP0hdKOZPNshxUOjY0cZj"),
            Some((Kind::Album, "4yP0hdKOZPNshxUOjY0cZj".into()))
        );
        assert_eq!(
            link("open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M"),
            Some((Kind::Playlist, "37i9dQZF1DXcBWIGoYBM5M".into()))
        );
        assert_eq!(
            link("https://open.spotify.com/artist/1Xyo4u8uXC1ZmMpatF05PJ"),
            Some((Kind::Artist, "1Xyo4u8uXC1ZmMpatF05PJ".into()))
        );
        assert_eq!(link("https://open.spotify.com/episode/0VjIjW4GlUZAMYd2vXMi3b"), None);
        assert_eq!(link("https://open.spotify.com/track/"), None);
        assert_eq!(link("https://notspotify.com/track/0VjIjW4GlUZAMYd2vXMi3b"), None);
    }

    /// The head of a song page as Spotify served it on 2026-10-01, cut down to
    /// the tags this reads.
    const SONG_PAGE: &str = r#"<html><head>
        <meta property="og:title" content="Blinding Lights"/>
        <meta property="og:description" content="The Weeknd · After Hours · Song · 2020"/>
        <meta property="og:image" content="https://i.scdn.co/image/ab67616d0000b2738863bc11d2aa12b54f5aeb36"/>
        <meta name="music:duration" content="200"/>
        <meta name="music:album:track" content="9"/>
        <meta name="music:release_date" content="2020-03-20"/>
        <meta name="music:musician_description" content="The Weeknd"/>
        </head><body><meta property="og:title" content="Something else"/></body></html>"#;

    #[test]
    fn the_player_still_names_a_song_whose_page_has_no_tags() {
        let state = embed_state(&embed(serde_json::json!({
            "type": "track",
            "name": "Blinding Lights",
            "artists": [{ "name": "The Weeknd", "uri": "spotify:artist:1Xyo4u8uXC1ZmMpatF05PJ" }],
            "releaseDate": { "isoString": "2020-03-20T00:00:00Z" },
            "duration": 200040,
            "visualIdentity": { "image": [{ "url": "https://image-cdn-fa.spotifycdn.com/image/ab67616d0000b273aa", "maxWidth": 640 }] },
        })))
        .unwrap();
        let entity = state.pointer("/data/entity").unwrap();
        let song = song_from_embed(entity, "https://open.spotify.com/track/0VjIjW4GlUZAMYd2vXMi3b").unwrap();
        assert_eq!(song.title, "Blinding Lights");
        assert_eq!(song.artists, ["The Weeknd"]);
        assert_eq!(song.release_date.as_deref(), Some("2020-03-20"));
        assert_eq!(song.duration_sec, Some(200.04));
        assert_eq!(song.album, None);

        // The web player's shell: no song to read.
        assert!(song_from_page("<html><head><title>Spotify – Web Player</title></head></html>", "x").is_none());
    }

    #[test]
    fn a_song_page_gives_the_album_and_its_place_on_it() {
        let song = song_from_page(SONG_PAGE, "https://open.spotify.com/track/0VjIjW4GlUZAMYd2vXMi3b").unwrap();
        assert_eq!(song.title, "Blinding Lights");
        assert_eq!(song.artists, ["The Weeknd"]);
        assert_eq!(song.album.as_deref(), Some("After Hours"));
        assert_eq!(song.track_number, Some(9));
        assert_eq!(song.release_date.as_deref(), Some("2020-03-20"));
        assert_eq!(song.duration_sec, Some(200.0));
        assert!(song.cover_url.as_deref().is_some_and(|url| url.contains("ab67616d0000b273")));
        assert_eq!(upload_date(song.release_date.as_deref()).as_deref(), Some("20200320"));
        assert_eq!(upload_date(Some("2020")), None);
    }

    fn embed(entity: Value) -> String {
        format!(
            r#"<html><script id="__NEXT_DATA__" type="application/json">{}</script></html>"#,
            serde_json::json!({ "props": { "pageProps": { "state": { "data": { "entity": entity } } } } })
        )
    }

    fn album_entity() -> Value {
        serde_json::json!({
            "type": "album",
            "name": "Starboy",
            "subtitle": "The Weeknd",
            "visualIdentity": { "image": [
                { "url": "https://image-cdn-fa.spotifycdn.com/image/ab67616d00001e02aa", "maxWidth": 300 },
                { "url": "https://image-cdn-fa.spotifycdn.com/image/ab67616d0000b273aa", "maxWidth": 640 },
                { "url": "https://image-cdn-fa.spotifycdn.com/image/ab67616d00004851aa", "maxWidth": 64 },
            ]},
            "trackList": [
                { "uri": "spotify:track:7MXVkk9YMctZqd1Srtv4MB", "title": "Starboy", "subtitle": "The Weeknd, Daft Punk", "duration": 230453 },
                { "uri": "spotify:track:1U6hk5hXyEKM8jJBCuWYWb", "title": "Party Monster", "subtitle": "The Weeknd", "duration": 249213 },
            ],
        })
    }

    fn listed(entity: &Value, kind: Kind, id: &str) -> MediaMetadata {
        collection(list_collection(entity, kind).unwrap(), kind, id).unwrap()
    }

    #[test]
    fn an_album_lists_its_songs_with_their_album_and_places() {
        let state = embed_state(&embed(album_entity())).unwrap();
        let album = listed(state.pointer("/data/entity").unwrap(), Kind::Album, "2ODvWsOgouMbaA5xf0RkJe");

        assert_eq!(album.media_kind, MediaKind::Gallery);
        assert_eq!(album.platform, PlatformId::Spotify);
        assert_eq!(album.title, "Starboy");
        assert_eq!(album.creator.as_deref(), Some("The Weeknd"));
        assert_eq!(album.entry_count, Some(2));
        assert_eq!(album.thumbnail_url.as_deref(), Some("https://image-cdn-fa.spotifycdn.com/image/ab67616d0000b273aa"));
        assert_eq!(album.tracks[0].artists, "The Weeknd, Daft Punk");
        assert_eq!(album.tracks[1].position, 2);
        assert_eq!(album.entries[0].title, "The Weeknd, Daft Punk - Starboy");

        let second = album.entries[1].music.as_ref().unwrap();
        assert_eq!(second.album.as_deref(), Some("Starboy"));
        assert_eq!(second.track_number, Some(2));
        assert_eq!(second.collection.as_deref(), Some("Starboy"));
        assert_eq!(second.page_url, "https://open.spotify.com/track/1U6hk5hXyEKM8jJBCuWYWb");
        assert!(is_pending(&album.entries[1]));
        assert_eq!(album.entries[0].music.as_ref().unwrap().artists, ["The Weeknd", "Daft Punk"]);
    }

    #[test]
    fn a_playlists_songs_take_their_albums_from_the_catalogue() {
        let mut entity = album_entity();
        entity["type"] = "playlist".into();
        entity["subtitle"] = "Spotify".into();
        let playlist = listed(&entity, Kind::Playlist, "37i9dQZF1DXcBWIGoYBM5M");
        let first = playlist.entries[0].music.as_ref().unwrap();
        assert_eq!(first.album, None);
        assert_eq!(first.track_number, None);
        assert_eq!(first.collection.as_deref(), Some("Starboy"));

        let page = MusicTags {
            title: "Starboy".into(),
            artists: vec!["The Weeknd".into(), "Daft Punk".into()],
            album: Some("Starboy".into()),
            track_number: Some(1),
            disc_number: Some(1),
            isrc: Some("USUG11601012".into()),
            label: Some("Republic Records".into()),
            page_url: first.page_url.clone(),
            ..MusicTags::default()
        };
        let completed = complete(first.clone(), page);
        assert_eq!(completed.album.as_deref(), Some("Starboy"));
        assert_eq!(completed.track_number, Some(1));
        assert_eq!(completed.disc_number, Some(1));
        assert_eq!(completed.isrc.as_deref(), Some("USUG11601012"));
        assert_eq!(completed.label.as_deref(), Some("Republic Records"));
        // The listing's own description of the song stands.
        assert_eq!(completed.collection.as_deref(), Some("Starboy"));
        assert_eq!(completed.duration_sec, Some(230.453));
    }

    #[test]
    fn an_artist_with_a_comma_in_the_name_stays_one_artist_once_described() {
        let listed = MusicTags {
            title: "EARFQUAKE".into(),
            artists: vec!["Tyler".into(), "The Creator".into()],
            page_url: "https://open.spotify.com/track/5hVghJ4KaYES3BFUATCYn0".into(),
            ..MusicTags::default()
        };
        let page = MusicTags {
            artists: vec!["Tyler, The Creator".into()],
            ..listed.clone()
        };
        assert_eq!(complete(listed, page).artists, ["Tyler, The Creator"]);
    }

    fn found(title: &str, creator: &str, seconds: f64) -> MediaMetadata {
        MediaMetadata {
            title: title.into(),
            creator: Some(creator.into()),
            duration_sec: Some(seconds),
            canonical_url: "https://music.youtube.com/watch?v=J7p4bzqLvCw".into(),
            provider_id: engine::PROVIDER_ID.into(),
            ..pending_song(MusicTags::default())
        }
    }

    fn audio(id: &str, container: &str, codec: &str, abr: f64) -> MediaFormat {
        MediaFormat {
            id: id.into(),
            container: container.into(),
            acodec: Some(codec.into()),
            abr: Some(abr),
            quality_label: format!("{abr} kbps"),
            url: Some(format!("https://rr.googlevideo.test/{id}")),
            ..pending_format()
        }
    }

    #[test]
    fn a_found_recording_keeps_its_aac_sound_under_the_songs_description() {
        let mut recording = found("Blinding Lights", "The Weeknd - Topic", 201.0);
        recording.formats = vec![
            audio("251", "webm", "opus", 135.0),
            audio("140", "m4a", "mp4a.40.2", 129.5),
            audio("140-drc", "m4a", "mp4a.40.2", 129.5),
            MediaFormat {
                id: "137".into(),
                kind: FormatKind::Video,
                has_video: true,
                has_audio: false,
                ..pending_format()
            },
        ];
        let wanted = MusicTags {
            title: "Blinding Lights".into(),
            artists: vec!["The Weeknd".into()],
            duration_sec: Some(200.04),
            page_url: "https://open.spotify.com/track/0VjIjW4GlUZAMYd2vXMi3b".into(),
            not_found: true,
            ..MusicTags::default()
        };

        let song = merge(wanted, recording);
        let ids: Vec<&str> = song.formats.iter().map(|format| format.id.as_str()).collect();
        assert_eq!(ids, ["140"]);
        assert_eq!(song.title, "Blinding Lights");
        assert_eq!(song.creator.as_deref(), Some("The Weeknd"));
        assert_eq!(song.platform, PlatformId::Spotify);
        assert_eq!(song.canonical_url, "https://open.spotify.com/track/0VjIjW4GlUZAMYd2vXMi3b");
        assert_eq!(song.stream_page(), "https://music.youtube.com/watch?v=J7p4bzqLvCw");
        assert_eq!(song.provider_id, engine::PROVIDER_ID);
        assert!(!is_pending(&song));
        assert!(!song.music.as_ref().unwrap().not_found);
    }

    #[test]
    fn a_pending_song_plans_as_an_m4a_file() {
        let pending = pending_song(MusicTags {
            title: "Blinding Lights".into(),
            artists: vec!["The Weeknd".into()],
            duration_sec: Some(200.0),
            ..MusicTags::default()
        });
        let plan = crate::downloader::plan::build(
            &pending,
            crate::model::DownloadMode::Audio,
            crate::model::QualityPreference::Best,
            None,
            None,
            None,
            crate::model::WatermarkPreference::Any,
        )
        .unwrap();
        assert_eq!(plan.container, "m4a");
        assert!(plan.convert_to.is_none());
    }

    #[test]
    fn a_song_is_shown_to_the_interface_and_never_taken_back_from_it() {
        let song = pending_song(MusicTags {
            title: "DtMF".into(),
            not_found: true,
            ..MusicTags::default()
        });
        let shown = serde_json::to_value(&song).unwrap();
        assert_eq!(shown["song"]["title"], "DtMF");
        assert_eq!(shown["song"]["notFound"], true);
        let back: MediaMetadata = serde_json::from_value(shown).unwrap();
        assert!(back.music.is_none());
    }
}
