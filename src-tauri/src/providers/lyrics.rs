//! Song lyrics from LRCLIB, the open database lrcget reads: no account and no
//! key, lyrics timed line by line where someone has timed them.

use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::model::MusicTags;
use crate::providers::words::{contains_words, normalize};
use crate::settings::Settings;
use crate::log_debug;

const API: &str = "https://lrclib.net/api";
/// LRCLIB asks every client to say what it is.
const AGENT: &str = concat!("UniversalDownloader/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone, PartialEq)]
pub struct Lyrics {
    /// LRC: each line led by the time it is sung at.
    pub synced: Option<String>,
    pub plain: Option<String>,
}

impl Lyrics {
    /// For a file's own tags, which most players show as plain text.
    pub fn text(&self) -> Option<String> {
        self.plain.clone().or_else(|| self.synced.as_deref().map(strip_times))
    }

    /// For an `.lrc` file beside the song.
    pub fn lrc(&self) -> Option<String> {
        self.synced.clone().or_else(|| self.plain.clone())
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    track_name: Option<String>,
    artist_name: Option<String>,
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

impl Record {
    fn lyrics(self) -> Option<Lyrics> {
        let present = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        let lyrics = Lyrics {
            synced: present(self.synced_lyrics),
            plain: present(self.plain_lyrics),
        };
        (!self.instrumental && (lyrics.synced.is_some() || lyrics.plain.is_some())).then_some(lyrics)
    }
}

/// The song's lyrics, or `None` when LRCLIB has none or cannot be reached:
/// a song is never failed over its lyrics.
pub async fn find(song: &MusicTags, settings: &Settings) -> Option<Lyrics> {
    match look_up(song, settings).await {
        Ok(found) => found,
        Err(err) => {
            log_debug!("lyrics", "LRCLIB could not be asked: {err}");
            None
        }
    }
}

async fn look_up(song: &MusicTags, settings: &Settings) -> AppResult<Option<Lyrics>> {
    let artist = song.artists.first().cloned().unwrap_or_default();
    if song.title.trim().is_empty() || artist.is_empty() {
        return Ok(None);
    }
    let client = crate::net::client(settings)?;

    // The exact record, which LRCLIB matches by name, album and a length
    // within two seconds.
    if let Some(seconds) = song.duration_sec {
        let mut query = vec![
            ("track_name", song.title.clone()),
            ("artist_name", artist.clone()),
            ("duration", format!("{}", seconds.round() as u64)),
        ];
        if let Some(album) = &song.album {
            query.push(("album_name", album.clone()));
        }
        let response = client
            .get(format!("{API}/get"))
            .header(reqwest::header::USER_AGENT, AGENT)
            .query(&query)
            .send()
            .await?;
        if response.status().is_success() {
            if let Some(lyrics) = response.json::<Record>().await?.lyrics() {
                return Ok(Some(lyrics));
            }
        } else if response.status().as_u16() != 404 {
            return Err(AppError::from_status(response.status().as_u16(), "LRCLIB did not answer"));
        }
    }

    let response = client
        .get(format!("{API}/search"))
        .header(reqwest::header::USER_AGENT, AGENT)
        .query(&[("track_name", song.title.as_str()), ("artist_name", artist.as_str())])
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(AppError::from_status(response.status().as_u16(), "LRCLIB did not answer"));
    }
    Ok(best(song, response.json::<Vec<Record>>().await?))
}

/// The search result that is the song: its name, one of its artists, the
/// same length; timed lyrics before plain ones.
fn best(song: &MusicTags, records: Vec<Record>) -> Option<Lyrics> {
    let name = normalize(&song.title);
    let fits = |record: &Record| {
        let title = normalize(record.track_name.as_deref().unwrap_or_default());
        let by = normalize(record.artist_name.as_deref().unwrap_or_default());
        let close = match (song.duration_sec, record.duration) {
            (Some(wanted), Some(found)) => (wanted - found).abs() <= 3.0,
            _ => true,
        };
        close
            && !title.is_empty()
            && (contains_words(&title, &name) || contains_words(&name, &title))
            && song
                .artists
                .iter()
                .map(|artist| normalize(artist))
                .any(|artist| !artist.is_empty() && contains_words(&by, &artist))
    };
    let mut found: Vec<Lyrics> = records.into_iter().filter(|record| fits(record)).filter_map(Record::lyrics).collect();
    found.sort_by_key(|lyrics| lyrics.synced.is_none());
    found.into_iter().next()
}

/// LRC without the times: `[01:02.34] words` as `words`.
fn strip_times(lrc: &str) -> String {
    lrc.lines()
        .map(|line| {
            let mut rest = line.trim_start();
            while let Some(after) = rest.strip_prefix('[').and_then(|inner| inner.split_once(']')).map(|(_, after)| after) {
                rest = after;
            }
            rest.trim()
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, seconds: f64) -> MusicTags {
        MusicTags {
            title: title.into(),
            artists: vec![artist.into()],
            duration_sec: Some(seconds),
            ..MusicTags::default()
        }
    }

    fn record(title: &str, artist: &str, seconds: f64, synced: Option<&str>, plain: Option<&str>) -> Record {
        Record {
            track_name: Some(title.into()),
            artist_name: Some(artist.into()),
            duration: Some(seconds),
            instrumental: false,
            plain_lyrics: plain.map(str::to_string),
            synced_lyrics: synced.map(str::to_string),
        }
    }

    #[test]
    fn the_search_result_that_is_the_song_wins_timed_lyrics_first() {
        let wanted = song("Şımarık", "Tarkan", 191.0);
        let records = vec![
            record("Simarik", "Tarkan", 240.0, Some("[00:01.00] long"), None),
            record("Simarik", "Some Cover Band", 191.0, Some("[00:01.00] cover"), None),
            record("Simarik", "Tarkan", 191.0, None, Some("plain")),
            record("Simarik", "Tarkan", 192.0, Some("[00:01.00] timed"), Some("timed")),
        ];
        let found = best(&wanted, records).unwrap();
        assert_eq!(found.synced.as_deref(), Some("[00:01.00] timed"));
    }

    #[test]
    fn an_instrumental_or_empty_record_has_no_lyrics() {
        let mut instrumental = record("Intro", "X", 60.0, None, Some("words"));
        instrumental.instrumental = true;
        assert!(instrumental.lyrics().is_none());
        assert!(record("Intro", "X", 60.0, Some("  "), None).lyrics().is_none());
    }

    #[test]
    fn timed_lyrics_read_as_text_without_their_times() {
        let lyrics = Lyrics {
            synced: Some("[ar: Someone]\n[00:12.30] I been tryna call\n[00:15.00][00:40.00] On my own\n".into()),
            plain: None,
        };
        assert_eq!(lyrics.text().as_deref(), Some("I been tryna call\nOn my own"));
        assert_eq!(lyrics.lrc(), lyrics.synced);
    }
}
