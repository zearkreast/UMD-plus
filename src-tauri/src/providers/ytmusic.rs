//! YouTube Music's own search, asked over HTTP the way its web page asks.
//!
//! One request, under a second, where the engine's search starts a process
//! and takes several. Its song results are the recordings labels publish,
//! each with its artists, album and running time, which is what a song from
//! Spotify is matched by.

use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::model::CandidateKind;
use crate::settings::Settings;

const SEARCH_URL: &str = "https://music.youtube.com/youtubei/v1/search?prettyPrint=false";
const CLIENT_VERSION: &str = "1.20241127.01.00";

/// The search page's own filters.
const SONGS_ONLY: &str = "EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ==";
const VIDEOS_ONLY: &str = "EgWKAQIQAWoQEAMQBBAJEAoQBRAREBAQFQ==";

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub video_id: String,
    pub title: String,
    /// The artists of a song; the channel of a video.
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_sec: Option<f64>,
    pub thumbnail_url: Option<String>,
    pub kind: CandidateKind,
}

impl Hit {
    pub fn url(&self) -> String {
        format!("https://music.youtube.com/watch?v={}", self.video_id)
    }
}

pub async fn songs(query: &str, settings: &Settings) -> AppResult<Vec<Hit>> {
    search(query, SONGS_ONLY, settings).await
}

pub async fn videos(query: &str, settings: &Settings) -> AppResult<Vec<Hit>> {
    search(query, VIDEOS_ONLY, settings).await
}

async fn search(query: &str, filter: &str, settings: &Settings) -> AppResult<Vec<Hit>> {
    let body = json!({
        "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": CLIENT_VERSION, "hl": "en", "gl": "US" } },
        "query": query,
        "params": filter,
    });
    let response = crate::net::client(settings)?
        .post(SEARCH_URL)
        .header(reqwest::header::ORIGIN, "https://music.youtube.com")
        .json(&body)
        .send()
        .await?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::from_status(status.as_u16(), "YouTube Music did not answer the search"));
    }
    let root: Value = response.json().await?;
    Ok(parse(&root))
}

fn parse(root: &Value) -> Vec<Hit> {
    let mut rows = Vec::new();
    collect_rows(root, &mut rows);
    rows.into_iter().filter_map(parse_row).collect()
}

fn collect_rows<'a>(value: &'a Value, out: &mut Vec<&'a Value>) {
    match value {
        Value::Object(map) => {
            if let Some(row) = map.get("musicResponsiveListItemRenderer") {
                out.push(row);
                return;
            }
            map.values().for_each(|child| collect_rows(child, out));
        }
        Value::Array(items) => items.iter().for_each(|child| collect_rows(child, out)),
        _ => {}
    }
}

fn runs(row: &Value, column: usize) -> Vec<&Value> {
    row.pointer(&format!("/flexColumns/{column}/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .and_then(Value::as_array)
        .map(|runs| runs.iter().collect())
        .unwrap_or_default()
}

fn page_type(run: &Value) -> Option<&str> {
    run.pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
        .and_then(Value::as_str)
}

fn parse_row(row: &Value) -> Option<Hit> {
    let title_runs = runs(row, 0);
    let first = title_runs.first()?;
    let video_id = row
        .pointer("/playlistItemData/videoId")
        .or_else(|| first.pointer("/navigationEndpoint/watchEndpoint/videoId"))
        .and_then(Value::as_str)?
        .to_string();
    let title: String = title_runs.iter().filter_map(|run| run.get("text").and_then(Value::as_str)).collect();
    let kind = match first
        .pointer("/navigationEndpoint/watchEndpoint/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType")
        .and_then(Value::as_str)
    {
        Some("MUSIC_VIDEO_TYPE_ATV") => CandidateKind::Song,
        _ => CandidateKind::Video,
    };

    let mut artists = Vec::new();
    let mut album = None;
    let mut duration_sec = None;
    for run in runs(row, 1) {
        let text = run.get("text").and_then(Value::as_str).unwrap_or_default().trim();
        match page_type(run) {
            Some("MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL") => artists.push(text.to_string()),
            Some("MUSIC_PAGE_TYPE_ALBUM") => album = Some(text.to_string()),
            _ => {
                if let Some(seconds) = clock(text) {
                    duration_sec = Some(seconds);
                }
            }
        }
    }
    // An artist with no page of their own is named in plain text, before the
    // first separator.
    if artists.is_empty() {
        if let Some(name) = runs(row, 1)
            .first()
            .and_then(|run| run.get("text").and_then(Value::as_str))
            .filter(|text| clock(text).is_none() && !text.trim().is_empty())
        {
            artists.push(name.trim().to_string());
        }
    }

    let thumbnail_url = row
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(Value::as_array)
        .and_then(|thumbnails| thumbnails.last())
        .and_then(|thumbnail| thumbnail.get("url").and_then(Value::as_str))
        .map(str::to_string);

    Some(Hit {
        video_id,
        title: title.trim().to_string(),
        artists,
        album,
        duration_sec,
        thumbnail_url,
        kind,
    })
}

/// `3:58` or `1:02:03` as seconds.
fn clock(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let mut seconds = 0u64;
    for part in parts {
        if part.is_empty() || part.len() > 2 || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        seconds = seconds * 60 + part.parse::<u64>().ok()?;
    }
    Some(seconds as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Value {
        json!({ "text": text })
    }

    fn linked(text: &str, page: &str) -> Value {
        json!({
            "text": text,
            "navigationEndpoint": { "browseEndpoint": { "browseEndpointContextSupportedConfigs": {
                "browseEndpointContextMusicConfig": { "pageType": page }
            } } }
        })
    }

    fn row(id: &str, title: &str, video_type: &str, details: Vec<Value>) -> Value {
        json!({ "musicResponsiveListItemRenderer": {
            "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                { "url": "https://lh3.test/small" }, { "url": "https://lh3.test/large" }
            ] } } },
            "flexColumns": [
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{
                    "text": title,
                    "navigationEndpoint": { "watchEndpoint": { "videoId": id,
                        "watchEndpointMusicSupportedConfigs": { "watchEndpointMusicConfig": { "musicVideoType": video_type } } } }
                }] } } },
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": details } } },
            ],
            "playlistItemData": { "videoId": id },
        } })
    }

    /// The shape of the answer to a songs search on 2026-12-05, cut down.
    #[test]
    fn reads_songs_and_videos_from_a_results_page() {
        let page = json!({ "contents": { "tabbedSearchResultsRenderer": { "tabs": [{ "content": { "sections": [
            { "musicShelfRenderer": { "contents": [
                row("TiebZllW8As", "DtMF", "MUSIC_VIDEO_TYPE_ATV", vec![
                    linked("Bad Bunny", "MUSIC_PAGE_TYPE_ARTIST"), run(" • "),
                    linked("DeBÍ TiRAR MáS FOToS", "MUSIC_PAGE_TYPE_ALBUM"), run(" • "), run("3:58"),
                ]),
                row("7zwjmiHSX5Q", "BAD BUNNY - DtMF (Music Video)", "MUSIC_VIDEO_TYPE_UGC", vec![
                    linked("MVC", "MUSIC_PAGE_TYPE_USER_CHANNEL"), run(" • "), run("19K views"), run(" • "), run("4:01"),
                ]),
            ] } }
        ] } }] } } });

        let hits = parse(&page);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].video_id, "TiebZllW8As");
        assert_eq!(hits[0].kind, CandidateKind::Song);
        assert_eq!(hits[0].artists, ["Bad Bunny"]);
        assert_eq!(hits[0].album.as_deref(), Some("DeBÍ TiRAR MáS FOToS"));
        assert_eq!(hits[0].duration_sec, Some(238.0));
        assert_eq!(hits[0].thumbnail_url.as_deref(), Some("https://lh3.test/large"));
        assert_eq!(hits[1].kind, CandidateKind::Video);
        assert_eq!(hits[1].artists, ["MVC"]);
        assert_eq!(hits[1].album, None);
        assert_eq!(hits[1].url(), "https://music.youtube.com/watch?v=7zwjmiHSX5Q");
    }

    #[test]
    fn reads_running_times() {
        assert_eq!(clock("3:58"), Some(238.0));
        assert_eq!(clock("1:02:03"), Some(3723.0));
        assert_eq!(clock("1B plays"), None);
        assert_eq!(clock("12:345"), None);
    }
}
