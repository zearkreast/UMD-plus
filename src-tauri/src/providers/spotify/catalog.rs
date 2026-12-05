//! Spotify's catalogue, read with the anonymous token its embedded player
//! carries.
//!
//! The player's page lists at most a hundred songs and describes each by its
//! name and a line of artists. The catalogue its own client reads has the rest:
//! every song of a playlist, and for each song its album, disc and place on
//! it, every artist by name, its ISRC and its label.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::model::MusicTags;
use crate::settings::Settings;

const SPCLIENT: &str = "https://spclient.wg.spotify.com";

/// A token, and when it stops working in milliseconds since the epoch.
static TOKEN: Lazy<Mutex<Option<(String, u64)>>> = Lazy::new(|| Mutex::new(None));

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Keep the token an embedded player's page came with.
pub fn remember_token(page_state: &Value) {
    let session = page_state.pointer("/settings/session");
    let token = session.and_then(|session| session.get("accessToken")).and_then(Value::as_str);
    let expires = session
        .and_then(|session| session.get("accessTokenExpirationTimestampMs"))
        .and_then(Value::as_u64);
    if let (Some(token), Some(expires)) = (token, expires) {
        *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some((token.to_string(), expires));
    }
}

/// A token that still has a minute left, if one has been seen.
pub fn token() -> Option<String> {
    let guard = TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()
        .filter(|(_, expires)| *expires > now_ms() + 60_000)
        .map(|(token, _)| token.clone())
}

async fn get(path: &str, token: &str, settings: &Settings) -> AppResult<Value> {
    let response = crate::net::client(settings)?
        .get(format!("{SPCLIENT}{path}"))
        .bearer_auth(token)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::from_status(status.as_u16(), "Spotify's catalogue did not answer"));
    }
    Ok(response.json().await?)
}

/// A song's id as the catalogue addresses it: the same number in hex.
pub fn gid(id: &str) -> Option<String> {
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut value: u128 = 0;
    for byte in id.bytes() {
        let digit = DIGITS.iter().position(|d| *d == byte)? as u128;
        value = value.checked_mul(62)?.checked_add(digit)?;
    }
    Some(format!("{value:032x}"))
}

/// Songs already described, by id: each queued song of a playlist lists it
/// again once its analysis is no longer kept.
static TRACKS: Lazy<Mutex<HashMap<String, MusicTags>>> = Lazy::new(|| Mutex::new(HashMap::new()));
const TRACKS_KEPT: usize = 5000;

/// Everything the catalogue says of one song.
pub async fn track(id: &str, page_url: &str, token: &str, settings: &Settings) -> AppResult<MusicTags> {
    let known = TRACKS.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned();
    if let Some(song) = known {
        return Ok(MusicTags {
            page_url: page_url.to_string(),
            ..song
        });
    }
    let gid = gid(id).ok_or_else(|| AppError::InvalidUrl(format!("not a Spotify song id: {id}")))?;
    let root = get(&format!("/metadata/4/track/{gid}?market=from_token"), token, settings).await?;
    let song = parse_track(&root, page_url).ok_or_else(|| AppError::Parse("Spotify's catalogue named no song".into()))?;
    let mut kept = TRACKS.lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() >= TRACKS_KEPT {
        kept.clear();
    }
    kept.insert(id.to_string(), song.clone());
    Ok(song)
}

fn names(list: Option<&Value>) -> Vec<String> {
    list.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("name").and_then(Value::as_str))
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

fn parse_track(root: &Value, page_url: &str) -> Option<MusicTags> {
    let title = root.get("name").and_then(Value::as_str)?.trim().to_string();
    if title.is_empty() {
        return None;
    }
    let album = root.get("album");
    let album_artists = names(album.and_then(|album| album.get("artist")));
    let number = |value: Option<&Value>| value.and_then(Value::as_u64).map(|n| n as u32).filter(|n| *n > 0);

    Some(MusicTags {
        title,
        artists: names(root.get("artist")),
        album: album
            .and_then(|album| album.get("name"))
            .and_then(Value::as_str)
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty()),
        album_artist: (!album_artists.is_empty()).then(|| album_artists.join(", ")),
        track_number: number(root.get("number")),
        disc_number: number(root.get("disc_number")),
        release_date: album.and_then(|album| album.get("date")).and_then(release_date),
        duration_sec: root
            .get("duration")
            .and_then(Value::as_f64)
            .filter(|ms| *ms > 0.0)
            .map(|ms| ms / 1000.0),
        cover_url: album.and_then(cover),
        isrc: root
            .get("external_id")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|id| id.get("type").and_then(Value::as_str) == Some("isrc"))
            .and_then(|id| id.get("id").and_then(Value::as_str))
            .map(str::to_string),
        label: album
            .and_then(|album| album.get("label"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|label| !label.trim().is_empty()),
        page_url: page_url.to_string(),
        ..MusicTags::default()
    })
}

/// `{year, month, day}` as `YYYY-MM-DD`, or as much of it as is given.
fn release_date(date: &Value) -> Option<String> {
    let part = |key: &str| date.get(key).and_then(Value::as_u64);
    let year = part("year")?;
    Some(match (part("month"), part("day")) {
        (Some(month), Some(day)) => format!("{year:04}-{month:02}-{day:02}"),
        (Some(month), None) => format!("{year:04}-{month:02}"),
        _ => format!("{year:04}"),
    })
}

fn cover(album: &Value) -> Option<String> {
    album
        .pointer("/cover_group/image")
        .and_then(Value::as_array)?
        .iter()
        .max_by_key(|image| image.get("width").and_then(Value::as_u64).unwrap_or(0))
        .and_then(|image| image.get("file_id").and_then(Value::as_str))
        .map(|file| format!("https://i.scdn.co/image/{file}"))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Track(String),
    /// A file from someone's own computer, named by what its tags said.
    Local { artist: String, album: String, title: String, seconds: Option<f64> },
}

/// Every item of a playlist, however long it is.
pub async fn playlist(id: &str, token: &str, settings: &Settings) -> AppResult<Vec<Item>> {
    const PAGE: usize = 1000;
    let mut items = Vec::new();
    loop {
        let root = get(
            &format!("/playlist/v2/playlist/{id}?from={}&length={PAGE}", items.len()),
            token,
            settings,
        )
        .await?;
        let (page, truncated) = parse_playlist(&root);
        let read = page.len();
        items.extend(page);
        if !truncated || read == 0 || items.len() >= 20_000 {
            return Ok(items);
        }
    }
}

fn parse_playlist(root: &Value) -> (Vec<Item>, bool) {
    let contents = root.get("contents");
    let truncated = contents
        .and_then(|contents| contents.get("truncated"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let items = contents
        .and_then(|contents| contents.get("items"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("uri").and_then(Value::as_str))
        .filter_map(parse_uri)
        .collect();
    (items, truncated)
}

fn parse_uri(uri: &str) -> Option<Item> {
    if let Some(id) = uri.strip_prefix("spotify:track:") {
        return Some(Item::Track(id.to_string()));
    }
    // spotify:local:<artist>:<album>:<title>:<seconds>, each part URL-encoded
    // with `+` for a space.
    let rest = uri.strip_prefix("spotify:local:")?;
    let parts: Vec<String> = rest
        .splitn(4, ':')
        .map(|part| {
            urlencoding::decode(&part.replace('+', " "))
                .map(|decoded| decoded.trim().to_string())
                .unwrap_or_default()
        })
        .collect();
    let [artist, album, title, seconds] = parts.as_slice() else {
        return None;
    };
    if title.is_empty() {
        return None;
    }
    Some(Item::Local {
        artist: artist.clone(),
        album: album.clone(),
        title: title.clone(),
        seconds: seconds.parse::<f64>().ok().filter(|seconds| *seconds > 0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_id_is_the_same_number_in_hex() {
        assert_eq!(gid("3sK8wGT43QFpWrvNQsrQya").as_deref(), Some("71cdb2e0b0e94ccd97080b357a36703e"));
        assert_eq!(gid("not-an-id"), None);
    }

    /// The catalogue's answer for a song on 2026-12-05, cut down.
    #[test]
    fn reads_a_song_with_its_album_and_isrc() {
        let root = serde_json::json!({
            "name": "DtMF",
            "album": {
                "name": "DeBÍ TiRAR MáS FOToS",
                "artist": [{ "name": "Bad Bunny" }],
                "label": "Rimas Entertainment LLC.",
                "date": { "year": 2025, "month": 1, "day": 5 },
                "cover_group": { "image": [
                    { "file_id": "ab67616d00001e02bb", "width": 300 },
                    { "file_id": "ab67616d0000b273bb", "width": 640 },
                    { "file_id": "ab67616d00004851bb", "width": 64 },
                ] },
            },
            "artist": [{ "name": "Bad Bunny" }, { "name": "Someone Else" }],
            "number": 16,
            "disc_number": 1,
            "duration": 237117,
            "external_id": [{ "type": "isrc", "id": "QMFMF2447070" }],
        });
        let song = parse_track(&root, "https://open.spotify.com/track/3sK8wGT43QFpWrvNQsrQya").unwrap();
        assert_eq!(song.title, "DtMF");
        assert_eq!(song.artists, ["Bad Bunny", "Someone Else"]);
        assert_eq!(song.album.as_deref(), Some("DeBÍ TiRAR MáS FOToS"));
        assert_eq!(song.album_artist.as_deref(), Some("Bad Bunny"));
        assert_eq!(song.track_number, Some(16));
        assert_eq!(song.disc_number, Some(1));
        assert_eq!(song.release_date.as_deref(), Some("2025-01-05"));
        assert_eq!(song.duration_sec, Some(237.117));
        assert_eq!(song.cover_url.as_deref(), Some("https://i.scdn.co/image/ab67616d0000b273bb"));
        assert_eq!(song.isrc.as_deref(), Some("QMFMF2447070"));
        assert_eq!(song.label.as_deref(), Some("Rimas Entertainment LLC."));
    }

    #[test]
    fn a_playlist_lists_songs_and_local_files_and_skips_the_rest() {
        let root = serde_json::json!({ "length": 4, "contents": { "pos": 0, "truncated": true, "items": [
            { "uri": "spotify:track:3sK8wGT43QFpWrvNQsrQya" },
            { "uri": "spotify:episode:0VjIjW4GlUZAMYd2vXMi3b" },
            { "uri": "spotify:local:Barı%C5%9F+Man%C3%A7o:2023+Alb%C3%BCm%C3%BC:Gül+Pembe:245" },
            { "uri": "spotify:local:::Untagged+file:0" },
        ] } });
        let (items, truncated) = parse_playlist(&root);
        assert!(truncated);
        assert_eq!(
            items,
            [
                Item::Track("3sK8wGT43QFpWrvNQsrQya".into()),
                Item::Local {
                    artist: "Barış Manço".into(),
                    album: "2023 Albümü".into(),
                    title: "Gül Pembe".into(),
                    seconds: Some(245.0),
                },
                Item::Local { artist: String::new(), album: String::new(), title: "Untagged file".into(), seconds: None },
            ]
        );
    }

    #[test]
    fn a_token_is_kept_until_a_minute_before_it_ends() {
        let state = |expires: u64| serde_json::json!({ "settings": { "session": {
            "accessToken": "abc", "accessTokenExpirationTimestampMs": expires
        } } });
        remember_token(&state(now_ms() + 30_000));
        assert_eq!(token(), None);
        remember_token(&state(now_ms() + 3_600_000));
        assert_eq!(token().as_deref(), Some("abc"));
    }
}
