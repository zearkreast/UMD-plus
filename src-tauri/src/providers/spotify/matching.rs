//! Finding a song's recording on YouTube.
//!
//! YouTube Music is asked first by the song's ISRC, which names one recording
//! and finds it when YouTube has it; then by who made it and its name. Its
//! song results are rated by name, artists, album and running time, uploads
//! only where no song result will do. The engine's own search is the last
//! resort, for when YouTube Music cannot be asked at all.

use crate::error::{AppError, AppResult};
use crate::model::{CandidateKind, MatchConfidence, MediaMetadata, MusicTags, SongCandidate};
use crate::providers::words::{contains_words, normalize};
use crate::providers::{engine, ytmusic};
use crate::settings::Settings;
use crate::log_debug;

use super::picks;

/// How many of the best candidates are read before giving up: each read is a
/// start of the engine, seconds long.
const READS: usize = 3;
const LISTED: usize = 10;

pub enum Outcome {
    Found {
        recording: Box<MediaMetadata>,
        matched: SongCandidate,
        candidates: Vec<SongCandidate>,
    },
    Missing {
        candidates: Vec<SongCandidate>,
    },
}

/// Find the song's recording and read it.
pub async fn find(song: &MusicTags, settings: &Settings) -> AppResult<Outcome> {
    if let Some(pick) = picks::chosen(&song.page_url) {
        match read(&pick.url, settings).await {
            Ok(recording) => {
                return Ok(Outcome::Found {
                    recording: Box::new(recording),
                    matched: pick,
                    candidates: Vec::new(),
                })
            }
            Err(AppError::Canceled) => return Err(AppError::Canceled),
            Err(err) => log_debug!("spotify", "the chosen recording could not be read ({err}); searching instead"),
        }
    }

    let Some(candidates) = candidates(song, settings).await else {
        return by_engine(song, settings).await;
    };
    for candidate in candidates.iter().take(READS) {
        match read(&candidate.url, settings).await {
            Ok(recording) => {
                return Ok(Outcome::Found {
                    recording: Box::new(recording),
                    matched: candidate.clone(),
                    candidates,
                })
            }
            Err(AppError::Canceled) => return Err(AppError::Canceled),
            Err(err) => log_debug!("spotify", "{} could not be read: {err}", candidate.url),
        }
    }
    Ok(Outcome::Missing { candidates })
}

async fn read(url: &str, settings: &Settings) -> AppResult<MediaMetadata> {
    engine::EngineProvider.analyze(url, settings, None).await
}

/// The recordings that may be the song, best first, without reading any of
/// them. `None` when YouTube Music could not be asked.
pub async fn candidates(song: &MusicTags, settings: &Settings) -> Option<Vec<SongCandidate>> {
    let mut rated: Vec<(f64, SongCandidate)> = Vec::new();
    let mut answered = false;

    if let Some(isrc) = song.isrc.as_deref() {
        match ytmusic::songs(isrc, settings).await {
            Ok(hits) => {
                answered = true;
                if let Some(hit) = hits.iter().take(3).find(|hit| isrc_hit_fits(song, hit)) {
                    rated.push((1000.0, candidate(hit, MatchConfidence::Exact)));
                }
            }
            Err(err) => log_debug!("spotify", "the ISRC search failed: {err}"),
        }
    }

    let query = search_words(song);
    match ytmusic::songs(&query, settings).await {
        Ok(hits) => {
            answered = true;
            rate_all(song, &hits, &mut rated);
        }
        Err(err) => log_debug!("spotify", "the YouTube Music search failed: {err}"),
    }
    if !rated.iter().any(|(_, candidate)| candidate.confidence >= MatchConfidence::Likely) {
        match ytmusic::videos(&query, settings).await {
            Ok(hits) => {
                answered = true;
                rate_all(song, &hits, &mut rated);
            }
            Err(err) => log_debug!("spotify", "the YouTube Music video search failed: {err}"),
        }
    }
    if !answered {
        return None;
    }
    Some(ranked(rated, &picks::rejected(&song.page_url)))
}

fn rate_all(song: &MusicTags, hits: &[ytmusic::Hit], out: &mut Vec<(f64, SongCandidate)>) {
    for hit in hits.iter().take(LISTED) {
        if let Some((score, confidence)) = rate(song, hit) {
            out.push((score, candidate(hit, confidence)));
        }
    }
}

/// Best first, each recording once, none the user turned down.
fn ranked(mut rated: Vec<(f64, SongCandidate)>, rejected: &[String]) -> Vec<SongCandidate> {
    rated.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<SongCandidate> = Vec::new();
    for (_, candidate) in rated {
        if rejected.contains(&candidate.video_id) || out.iter().any(|known| known.video_id == candidate.video_id) {
            continue;
        }
        out.push(candidate);
    }
    out.truncate(LISTED);
    out
}

pub fn candidate(hit: &ytmusic::Hit, confidence: MatchConfidence) -> SongCandidate {
    SongCandidate {
        url: hit.url(),
        video_id: hit.video_id.clone(),
        title: hit.title.clone(),
        artists: hit.artists.join(", "),
        album: hit.album.clone(),
        duration_sec: hit.duration_sec,
        thumbnail_url: hit.thumbnail_url.clone(),
        kind: hit.kind,
        confidence,
    }
}

/// A recording described by what reading it found, for one that was not
/// picked from a search.
pub fn candidate_of(recording: &MediaMetadata, confidence: MatchConfidence) -> SongCandidate {
    let url = recording.canonical_url.clone();
    SongCandidate {
        video_id: video_id(&url).unwrap_or_default(),
        url,
        title: recording.title.clone(),
        artists: recording.creator.clone().unwrap_or_default(),
        album: None,
        duration_sec: recording.duration_sec,
        thumbnail_url: recording.thumbnail_url.clone(),
        kind: CandidateKind::Video,
        confidence,
    }
}

pub fn video_id(url: &str) -> Option<String> {
    let after = url.split_once("v=").map(|(_, rest)| rest).or_else(|| url.rsplit_once("youtu.be/").map(|(_, rest)| rest))?;
    let id: String = after.chars().take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_').collect();
    (id.len() == 11).then_some(id)
}

/// The recording is among the first answers to its ISRC when YouTube has it,
/// beside unrelated songs that happen to match the code's characters.
fn isrc_hit_fits(song: &MusicTags, hit: &ytmusic::Hit) -> bool {
    let close = match (song.duration_sec, duration_gap(song, hit.duration_sec)) {
        (Some(length), Some(gap)) => gap <= tight(length),
        _ => true,
    };
    close && (names_the_song(song, &hit.title) || names_an_artist(song, &hit.artists.join(" ")))
}

fn tight(length: f64) -> f64 {
    (length * 0.02).max(3.0)
}

/// How good a result looks as the song, and how sure that is. `None` rules
/// it out.
fn rate(song: &MusicTags, hit: &ytmusic::Hit) -> Option<(f64, MatchConfidence)> {
    if !names_the_song(song, &hit.title) || other_version(&song.title, &hit.title) {
        return None;
    }

    let mut value = 100.0;
    let mut close = true;
    if let (Some(length), Some(gap)) = (song.duration_sec, duration_gap(song, hit.duration_sec)) {
        if gap > (length * 0.1).max(15.0) {
            return None;
        }
        close = gap <= tight(length);
        value -= gap * 2.0;
    }

    let by = hit.artists.join(" ");
    let artist_named = names_an_artist(song, &by);
    if artist_named {
        value += 25.0;
    } else if names_an_artist(song, &hit.title) {
        value += 10.0;
    } else {
        value -= 20.0;
    }

    let same_album = matches!(
        (song.album.as_deref(), hit.album.as_deref()),
        (Some(wanted), Some(found)) if normalize(wanted) == normalize(found)
    );
    if same_album {
        value += 15.0;
    }

    match hit.kind {
        CandidateKind::Song => value += 15.0,
        CandidateKind::Video => {
            if normalize(&by).ends_with(" topic") {
                value += 10.0;
            }
            let title = normalize(&hit.title);
            if contains_words(&title, "official audio") {
                value += 8.0;
            } else if contains_words(&title, "official video") || contains_words(&title, "music video") {
                // Often the song with a scene before or after it.
                value -= 4.0;
            }
        }
    }

    let confidence = if hit.kind == CandidateKind::Song && artist_named && close {
        if same_album {
            MatchConfidence::Exact
        } else {
            MatchConfidence::Likely
        }
    } else {
        MatchConfidence::Guess
    };
    Some((value, confidence))
}

/// The engine's YouTube search, for when YouTube Music cannot be asked.
async fn by_engine(song: &MusicTags, settings: &Settings) -> AppResult<Outcome> {
    let query = search_words(song);
    let hits = engine::search(&format!("ytsearch10:{query}"), 10, settings).await?;
    let mut rated = Vec::new();
    for hit in &hits {
        let hit = ytmusic::Hit {
            video_id: hit.id.clone(),
            title: hit.title.clone(),
            artists: hit.channel.clone().into_iter().collect(),
            album: None,
            duration_sec: hit.duration_sec,
            thumbnail_url: hit.thumbnail_url.clone(),
            kind: CandidateKind::Video,
        };
        if let Some((score, confidence)) = rate(song, &hit) {
            let mut found = candidate(&hit, confidence);
            found.url = format!("https://www.youtube.com/watch?v={}", hit.video_id);
            rated.push((score, found));
        }
    }
    let candidates = ranked(rated, &picks::rejected(&song.page_url));
    for candidate in candidates.iter().take(2) {
        match read(&candidate.url, settings).await {
            Ok(recording) => {
                return Ok(Outcome::Found {
                    recording: Box::new(recording),
                    matched: candidate.clone(),
                    candidates,
                })
            }
            Err(AppError::Canceled) => return Err(AppError::Canceled),
            Err(err) => log_debug!("spotify", "a YouTube result could not be read: {err}"),
        }
    }
    Ok(Outcome::Missing { candidates })
}

/// The words a song is searched for by: who made it, then its name without
/// the version notes Spotify appends.
pub fn search_words(song: &MusicTags) -> String {
    let artists = song.artists.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
    format!("{artists} {}", base_title(&song.title)).trim().to_string()
}

/// A song's name without what is written after it: " - Remastered 2011",
/// "(feat. Someone)", "[Live]". Used to recognise the song, never to decide
/// which version of it is wanted.
fn base_title(title: &str) -> String {
    let before_dash = title.split(" - ").next().unwrap_or(title);
    let mut out = String::with_capacity(before_dash.len());
    let mut depth = 0usize;
    for ch in before_dash.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        before_dash.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

/// Versions that are not the recording unless the song's own name says so.
const OTHER_VERSIONS: &[&str] = &[
    "live", "remix", "cover", "karaoke", "instrumental", "sped up", "slowed", "reverb", "8d",
    "nightcore", "acoustic", "edit", "extended", "mashup", "bass boosted", "trailer", "reaction",
    "tutorial", "lesson", "1 hour", "loop", "choreography", "dance practice", "behind the scenes",
    "concert", "teaser", "snippet", "unplugged", "piano version", "guitar", "drum cover", "funk",
];

fn other_version(song_title: &str, candidate_title: &str) -> bool {
    let wanted = normalize(song_title);
    let candidate = normalize(candidate_title);
    OTHER_VERSIONS
        .iter()
        .any(|marker| contains_words(&candidate, marker) && !contains_words(&wanted, marker))
}

fn names_the_song(song: &MusicTags, candidate_title: &str) -> bool {
    let name = normalize(&base_title(&song.title));
    let candidate = normalize(candidate_title);
    if contains_words(&candidate, &name) {
        return true;
    }
    // Word by word, for a name the upload spells a little differently.
    let words: Vec<&str> = name.split(' ').filter(|word| !word.is_empty()).collect();
    if words.is_empty() {
        return false;
    }
    let present = words.iter().filter(|word| contains_words(&candidate, word)).count();
    present * 4 >= words.len() * 3
}

fn names_an_artist(song: &MusicTags, text: &str) -> bool {
    let text = normalize(text);
    song.artists
        .iter()
        .map(|artist| normalize(artist))
        .any(|artist| !artist.is_empty() && contains_words(&text, &artist))
}

fn duration_gap(song: &MusicTags, duration: Option<f64>) -> Option<f64> {
    Some((song.duration_sec? - duration?).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artists: &[&str], seconds: f64) -> MusicTags {
        MusicTags {
            title: title.into(),
            artists: artists.iter().map(|name| name.to_string()).collect(),
            duration_sec: Some(seconds),
            ..MusicTags::default()
        }
    }

    fn video(title: &str, channel: &str, seconds: f64) -> ytmusic::Hit {
        ytmusic::Hit {
            video_id: format!("{:0>11}", title.len()),
            title: title.into(),
            artists: vec![channel.into()],
            album: None,
            duration_sec: Some(seconds),
            thumbnail_url: None,
            kind: CandidateKind::Video,
        }
    }

    fn track(title: &str, artist: &str, album: &str, seconds: f64) -> ytmusic::Hit {
        ytmusic::Hit {
            album: Some(album.into()),
            kind: CandidateKind::Song,
            ..video(title, artist, seconds)
        }
    }

    fn best<'a>(wanted: &MusicTags, hits: &'a [ytmusic::Hit]) -> Option<&'a str> {
        hits.iter()
            .filter_map(|hit| rate(wanted, hit).map(|(value, _)| (value, hit)))
            .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
            .map(|(_, hit)| hit.title.as_str())
    }

    #[test]
    fn the_studio_recording_wins_over_a_live_one_that_runs_closer() {
        // YouTube's own results for this song on 2026-10-01.
        let hits = [
            video("The Weeknd - Blinding Lights (Official Video)", "The Weeknd", 263.0),
            video("The Weeknd - Blinding Lights (Official Audio)", "The Weeknd", 204.0),
            video("The Weeknd - Blinding Lights (Lyrics)", "7clouds", 200.0),
            video("The Weeknd - Blinding Lights (Live On The 2020 MTV VMAs)", "The Weeknd", 199.0),
            video("The Weeknd - Blinding Lights (Fideles Edit)", "Fideles Music", 302.0),
        ];
        let wanted = song("Blinding Lights", &["The Weeknd"], 200.04);
        assert_eq!(best(&wanted, &hits), Some("The Weeknd - Blinding Lights (Official Audio)"));
    }

    #[test]
    fn the_song_itself_wins_over_uploads_of_it() {
        let wanted = MusicTags {
            album: Some("DeBÍ TiRAR MáS FOToS".into()),
            ..song("DtMF", &["Bad Bunny"], 237.1)
        };
        let hits = [
            video("BAD BUNNY - DtMF (Music Video)", "MVC", 241.0),
            track("DtMF bunny", "TRILLBILL", "DtMF bunny", 239.0),
            track("DtMF", "Bad Bunny", "DeBÍ TiRAR MáS FOToS", 238.0),
            track("DtMF FUNK", "ANMANE & KAKV", "DtMF FUNK", 66.0),
        ];
        assert_eq!(best(&wanted, &hits), Some("DtMF"));
        assert_eq!(rate(&wanted, &hits[2]).unwrap().1, MatchConfidence::Exact);
        assert_eq!(rate(&wanted, &hits[1]).unwrap().1, MatchConfidence::Guess, "not by the artist");
        assert!(rate(&wanted, &hits[3]).is_none());
    }

    #[test]
    fn a_name_spelled_without_its_accents_is_the_same_name() {
        let hits = [
            video("TARKAN - Şımarık (Official Music Video)", "Tarkan", 192.0),
            track("Simarik", "Tarkan", "Ölürüm Sana", 193.0),
            video("TARKAN : THE WORLD MUSIC AWARDS IN MONACO 1999", "F6FGrumman", 209.0),
        ];
        let wanted = song("Şımarık", &["Tarkan"], 193.0);
        assert_eq!(best(&wanted, &hits), Some("Simarik"));
    }

    #[test]
    fn a_version_the_song_itself_names_is_not_held_against_it() {
        let wanted = song("Blinding Lights - Live", &["The Weeknd"], 199.0);
        assert!(rate(&wanted, &video("The Weeknd - Blinding Lights (Live On The 2020 MTV VMAs)", "The Weeknd", 199.0)).is_some());

        let studio = song("Blinding Lights", &["The Weeknd"], 200.0);
        assert!(rate(&studio, &video("The Weeknd - Blinding Lights (Live)", "The Weeknd", 200.0)).is_none());
        assert!(rate(&studio, &video("Alive", "The Weeknd", 200.0)).is_none(), "not the song at all");
    }

    #[test]
    fn a_result_far_from_the_songs_length_is_ruled_out() {
        let wanted = song("Nicole Kidman", &["ADÈLA"], 181.27);
        assert!(rate(&wanted, &video("ADÈLA - \"Nicole Kidman\" (Official Trailer)", "ADÈLA", 8.0)).is_none());
        assert!(rate(&wanted, &video("Nicole Kidman", "Adela", 182.0)).is_some());
    }

    #[test]
    fn an_isrc_answer_counts_only_when_it_is_plausibly_the_song() {
        let wanted = song("DtMF", &["Bad Bunny"], 237.1);
        assert!(isrc_hit_fits(&wanted, &track("DtMF", "Bad Bunny", "DeBÍ TiRAR MáS FOToS", 238.0)));
        assert!(!isrc_hit_fits(&wanted, &track("Sesin Kaldı Bu Evde", "Geceye 3 Kala", "Yokluğuna", 228.0)));
    }

    #[test]
    fn a_recording_turned_down_is_never_offered_again() {
        let wanted = song("DtMF", &["Bad Bunny"], 237.1);
        let hits = [track("DtMF", "Bad Bunny", "A", 238.0), video("Bad Bunny - DtMF", "Bad Bunny", 237.0)];
        let mut rated = Vec::new();
        rate_all(&wanted, &hits, &mut rated);
        rated.push(rated[0].clone());
        let rejected = vec![hits[0].video_id.clone()];
        let listed = ranked(rated, &rejected);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].video_id, hits[1].video_id);
    }

    #[test]
    fn version_notes_are_left_out_of_the_name_that_is_searched_for() {
        assert_eq!(base_title("Here Comes The Sun - Remastered 2019"), "Here Comes The Sun");
        assert_eq!(base_title("One Of The Girls (with JENNIE, Lily Rose Depp)"), "One Of The Girls");
        assert_eq!(base_title("(I Can't Get No) Satisfaction"), "Satisfaction");
        assert_eq!(base_title("(untitled)"), "(untitled)");
        assert_eq!(
            search_words(&song("Starboy (feat. Daft Punk)", &["The Weeknd", "Daft Punk"], 230.0)),
            "The Weeknd Daft Punk Starboy"
        );
    }

    #[test]
    fn reads_a_video_id_from_its_address() {
        assert_eq!(video_id("https://music.youtube.com/watch?v=TiebZllW8As&list=x").as_deref(), Some("TiebZllW8As"));
        assert_eq!(video_id("https://youtu.be/TiebZllW8As?t=3").as_deref(), Some("TiebZllW8As"));
        assert_eq!(video_id("https://example.test/"), None);
    }
}
