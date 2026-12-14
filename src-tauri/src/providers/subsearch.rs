//! Subtitles for films and series from subtitle sites: OpenSubtitles and SubDL,
//! each asked with the key the user set for it.
//!
//! A downloaded video is no release a site knows, so there is no hash to match
//! by: the user searches by name and picks a file, and the release names it
//! was timed to are what tell a good one from a bad one.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use once_cell::sync::Lazy;
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::model::{ExternalSubtitle, SubtitleFailure, SubtitleHit, SubtitleQuery, SubtitleSearch, SubtitleSource};
use crate::settings::Settings;

/// OpenSubtitles turns away a client that does not name itself as `Name v1.2`.
const AGENT: &str = concat!("UniversalDownloader v", env!("CARGO_PKG_VERSION"));
const OPENSUBTITLES: &str = "https://api.opensubtitles.com/api/v1";
const SUBDL: &str = "https://api.subdl.com/api/v1/subtitles";
const SUBDL_FILES: &str = "https://dl.subdl.com";

const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub"];
const MAX_BYTES: usize = 32 * 1024 * 1024;

/// Search every site that has a key set. One failing leaves the others' results.
pub async fn search(query: &SubtitleQuery, settings: &Settings) -> AppResult<SubtitleSearch> {
    if query.query.trim().is_empty() {
        return Err(AppError::InvalidUrl("no name to search subtitles by".into()));
    }
    let opensubtitles = async {
        if settings.opensubtitles_api_key.trim().is_empty() {
            return None;
        }
        Some((SubtitleSource::OpenSubtitles, search_opensubtitles(query, settings).await))
    };
    let subdl = async {
        if settings.subdl_api_key.trim().is_empty() {
            return None;
        }
        Some((SubtitleSource::Subdl, search_subdl(query, settings).await))
    };
    let (first, second) = tokio::join!(opensubtitles, subdl);
    let answers: Vec<_> = [first, second].into_iter().flatten().collect();
    if answers.is_empty() {
        return Err(AppError::Unsupported("no subtitle site has a key set".into()));
    }

    let mut outcome = SubtitleSearch::default();
    for (source, answer) in answers {
        match answer {
            Ok(hits) => outcome.hits.extend(hits),
            Err(err) => outcome.failures.push(SubtitleFailure {
                source,
                message: err.to_string(),
            }),
        }
    }
    // A person's before a machine's, then the most fetched.
    outcome
        .hits
        .sort_by_key(|hit| (hit.machine, std::cmp::Reverse(hit.trusted), std::cmp::Reverse(hit.downloads.unwrap_or(0))));
    Ok(outcome)
}

/// Fetch a picked subtitle file to `stem` with its own extension.
pub async fn fetch(subtitle: &ExternalSubtitle, stem: &Path, settings: &Settings) -> AppResult<PathBuf> {
    match subtitle.source {
        SubtitleSource::OpenSubtitles => fetch_opensubtitles(&subtitle.id, stem, settings).await,
        SubtitleSource::Subdl => fetch_subdl(&subtitle.id, subtitle.episode, stem, settings).await,
    }
}

// -- OpenSubtitles --------------------------------------------------------------

/// The signed-in session: the host it was handed and its token.
static SESSION: Lazy<Mutex<Option<(String, String, String)>>> = Lazy::new(|| Mutex::new(None));

fn opensubtitles_request(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: String,
    settings: &Settings,
) -> reqwest::RequestBuilder {
    client
        .request(method, url)
        .header("Api-Key", settings.opensubtitles_api_key.trim())
        .header(reqwest::header::USER_AGENT, AGENT)
        .header(reqwest::header::ACCEPT, "application/json")
}

async fn answer(response: reqwest::Response, site: &str) -> AppResult<Value> {
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(body);
    }
    let said = body
        .get("message")
        .or_else(|| body.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("no reason given");
    Err(AppError::from_status(status.as_u16(), &format!("{site} refused: {said}")))
}

/// The API's address and token for the account set, signing in when there is
/// none yet. No account set is no token: downloads then count against the key.
async fn opensubtitles_session(client: &reqwest::Client, settings: &Settings) -> AppResult<(String, Option<String>)> {
    let username = settings.opensubtitles_username.trim();
    if username.is_empty() || settings.opensubtitles_password.is_empty() {
        return Ok((OPENSUBTITLES.to_string(), None));
    }
    if let Some((user, base, token)) = SESSION.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        if user == username {
            return Ok((base, Some(token)));
        }
    }
    let response = opensubtitles_request(client, reqwest::Method::POST, format!("{OPENSUBTITLES}/login"), settings)
        .json(&json!({ "username": username, "password": settings.opensubtitles_password }))
        .send()
        .await?;
    let body = answer(response, "OpenSubtitles").await?;
    let token = body
        .get("token")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::Parse("OpenSubtitles gave no token".into()))?
        .to_string();
    // An account may be served from a host of its own.
    let base = body
        .get("base_url")
        .and_then(Value::as_str)
        .filter(|host| !host.is_empty())
        .map(|host| format!("https://{}/api/v1", host.trim_start_matches("https://").trim_end_matches('/')))
        .unwrap_or_else(|| OPENSUBTITLES.to_string());
    *SESSION.lock().unwrap_or_else(|e| e.into_inner()) = Some((username.to_string(), base.clone(), token.clone()));
    Ok((base, Some(token)))
}

async fn search_opensubtitles(query: &SubtitleQuery, settings: &Settings) -> AppResult<Vec<SubtitleHit>> {
    let client = crate::net::client(settings)?;
    // Asked any other way -- out of order, or with capitals -- the API answers
    // with a redirect rather than results.
    let mut params: Vec<(&str, String)> = vec![
        ("languages", query.language.to_ascii_lowercase()),
        ("query", query.query.trim().to_lowercase()),
    ];
    if let Some(season) = query.season {
        params.push(("season_number", season.to_string()));
    }
    if let Some(episode) = query.episode {
        params.push(("episode_number", episode.to_string()));
    }
    if let Some(year) = query.year {
        params.push(("year", year.to_string()));
    }
    params.sort_by_key(|(key, _)| *key);

    let response = opensubtitles_request(&client, reqwest::Method::GET, format!("{OPENSUBTITLES}/subtitles"), settings)
        .query(&params)
        .send()
        .await?;
    Ok(parse_opensubtitles(&answer(response, "OpenSubtitles").await?))
}

fn parse_opensubtitles(body: &Value) -> Vec<SubtitleHit> {
    let number = |value: Option<&Value>| value.and_then(Value::as_u64).map(|n| n as u32).filter(|n| *n > 0);
    body.get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let attributes = item.get("attributes")?;
            let file = attributes.pointer("/files/0")?;
            let file_id = file.get("file_id").and_then(Value::as_u64)?;
            let details = attributes.get("feature_details");
            let detail = |key: &str| details.and_then(|details| details.get(key));
            let flag = |key: &str| attributes.get(key).and_then(Value::as_bool).unwrap_or(false);
            let release = attributes
                .get("release")
                .and_then(Value::as_str)
                .filter(|release| !release.trim().is_empty())
                .or_else(|| file.get("file_name").and_then(Value::as_str))
                .unwrap_or_default()
                .trim()
                .to_string();
            Some(SubtitleHit {
                subtitle: ExternalSubtitle {
                    source: SubtitleSource::OpenSubtitles,
                    id: file_id.to_string(),
                    language: attributes.get("language").and_then(Value::as_str).unwrap_or_default().to_string(),
                    episode: None,
                },
                release,
                title: detail("parent_title")
                    .or_else(|| detail("title"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                year: number(detail("year")),
                season: number(detail("season_number")),
                episode: number(detail("episode_number")),
                downloads: attributes.get("download_count").and_then(Value::as_u64),
                trusted: flag("from_trusted"),
                machine: flag("ai_translated") || flag("machine_translated"),
                hearing_impaired: flag("hearing_impaired"),
            })
        })
        .collect()
}

async fn fetch_opensubtitles(file_id: &str, stem: &Path, settings: &Settings) -> AppResult<PathBuf> {
    let client = crate::net::client(settings)?;
    let id: u64 = file_id
        .parse()
        .map_err(|_| AppError::Parse(format!("not an OpenSubtitles file id: {file_id}")))?;
    let (base, token) = opensubtitles_session(&client, settings).await?;
    let mut request = opensubtitles_request(&client, reqwest::Method::POST, format!("{base}/download"), settings)
        .json(&json!({ "file_id": id }));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let body = answer(request.send().await?, "OpenSubtitles").await?;
    let link = body
        .get("link")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::Parse("OpenSubtitles gave no link to the file".into()))?;
    let name = body.get("file_name").and_then(Value::as_str).unwrap_or("subtitle.srt");
    let bytes = get_bytes(&client, link).await?;
    write_subtitle(stem, extension_of(name).unwrap_or("srt"), &bytes)
}

// -- SubDL ----------------------------------------------------------------------

async fn search_subdl(query: &SubtitleQuery, settings: &Settings) -> AppResult<Vec<SubtitleHit>> {
    let client = crate::net::client(settings)?;
    let mut params: Vec<(&str, String)> = vec![
        ("api_key", settings.subdl_api_key.trim().to_string()),
        ("film_name", query.query.trim().to_string()),
        ("languages", subdl_language(&query.language)),
        ("subs_per_page", "30".to_string()),
    ];
    if let Some(season) = query.season {
        params.push(("type", "tv".to_string()));
        params.push(("season_number", season.to_string()));
    }
    if let Some(episode) = query.episode {
        params.push(("episode_number", episode.to_string()));
    }
    if let Some(year) = query.year {
        params.push(("year", year.to_string()));
    }
    let response = client
        .get(SUBDL)
        .header(reqwest::header::USER_AGENT, AGENT)
        .query(&params)
        .send()
        .await?;
    let body = answer(response, "SubDL").await?;
    // A search that finds nothing is an error to SubDL.
    if body.get("status").and_then(Value::as_bool) == Some(false) {
        let said = body.get("error").and_then(Value::as_str).unwrap_or_default();
        if said.to_ascii_lowercase().contains("not found") || said.is_empty() {
            return Ok(Vec::new());
        }
        return Err(AppError::Other(format!("SubDL refused: {said}")));
    }
    Ok(parse_subdl(&body, query))
}

/// SubDL names languages in capitals, and Brazilian Portuguese its own way.
fn subdl_language(language: &str) -> String {
    match language.to_ascii_lowercase().as_str() {
        "pt-br" => "BR_PT".to_string(),
        other => other.split('-').next().unwrap_or(other).to_ascii_uppercase(),
    }
}

fn parse_subdl(body: &Value, query: &SubtitleQuery) -> Vec<SubtitleHit> {
    let show = body.pointer("/results/0");
    let title = show.and_then(|show| show.get("name")).and_then(Value::as_str).map(str::to_string);
    let year = show
        .and_then(|show| show.get("year"))
        .and_then(|year| year.as_u64().or_else(|| year.as_str().and_then(|text| text.parse().ok())))
        .map(|year| year as u32);
    let number = |value: Option<&Value>| value.and_then(Value::as_u64).map(|n| n as u32).filter(|n| *n > 0);

    body.get("subtitles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let url = item.get("url").and_then(Value::as_str)?.to_string();
            let episode = number(item.get("episode"));
            Some(SubtitleHit {
                subtitle: ExternalSubtitle {
                    source: SubtitleSource::Subdl,
                    id: url,
                    language: query.language.clone(),
                    // A whole season's archive is cut down to the episode asked for.
                    episode: episode.or(query.episode),
                },
                release: item
                    .get("release_name")
                    .or_else(|| item.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                title: title.clone(),
                year,
                season: number(item.get("season")),
                episode,
                downloads: None,
                trusted: false,
                machine: false,
                hearing_impaired: item.get("hi").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect()
}

async fn fetch_subdl(path: &str, episode: Option<u32>, stem: &Path, settings: &Settings) -> AppResult<PathBuf> {
    if !path.starts_with('/') || path.contains("..") {
        return Err(AppError::InvalidUrl(format!("not a SubDL file: {path}")));
    }
    let client = crate::net::client(settings)?;
    let bytes = get_bytes(&client, &format!("{SUBDL_FILES}{path}")).await?;
    let (extension, contents) = from_archive(&bytes, episode)?;
    write_subtitle(stem, &extension, &contents)
}

/// The subtitle file an archive holds, or the one for `episode` when it
/// holds a season's.
fn from_archive(bytes: &[u8], episode: Option<u32>) -> AppResult<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|err| AppError::Parse(format!("the subtitle archive could not be opened: {err}")))?;
    let mut files: Vec<(usize, String, u64)> = (0..archive.len())
        .filter_map(|index| {
            let file = archive.by_index(index).ok()?;
            let name = file.name().ok()?.into_owned();
            extension_of(&name)?;
            Some((index, name, file.size()))
        })
        .collect();
    if files.is_empty() {
        return Err(AppError::Parse("the subtitle archive held no subtitles".into()));
    }
    if let Some(episode) = episode {
        if files.len() > 1 {
            let named: Vec<_> = files.iter().filter(|(_, name, _)| names_episode(name, episode)).cloned().collect();
            if !named.is_empty() {
                files = named;
            }
        }
    }
    // Of several for the same thing, the largest is the full one, not the
    // forced-only cut.
    files.sort_by_key(|(_, _, size)| std::cmp::Reverse(*size));
    let (index, name, _) = files.swap_remove(0);
    let mut file = archive
        .by_index(index)
        .map_err(|err| AppError::Parse(format!("the subtitle archive could not be read: {err}")))?;
    let mut contents = Vec::new();
    file.by_ref()
        .take(MAX_BYTES as u64)
        .read_to_end(&mut contents)
        .map_err(|err| AppError::Parse(format!("the subtitle archive could not be read: {err}")))?;
    Ok((extension_of(&name).unwrap_or("srt").to_string(), contents))
}

/// `S01E05`, `1x05` or `E05` in a file name.
fn names_episode(name: &str, episode: u32) -> bool {
    let name = name.to_ascii_lowercase();
    let bytes = name.as_bytes();
    let number_after = |at: usize| -> Option<u32> {
        let digits: String = name[at..].chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    (0..bytes.len()).any(|at| {
        let marked = bytes[at] == b'e' || (bytes[at] == b'x' && at > 0 && bytes[at - 1].is_ascii_digit());
        marked && number_after(at + 1) == Some(episode) && (bytes[at] == b'x' || at == 0 || !bytes[at - 1].is_ascii_alphabetic())
    })
}

// -- shared ---------------------------------------------------------------------

async fn get_bytes(client: &reqwest::Client, url: &str) -> AppResult<Vec<u8>> {
    let response = client.get(url).header(reqwest::header::USER_AGENT, AGENT).send().await?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::from_status(status.as_u16(), "the subtitle file could not be fetched"));
    }
    let bytes = response.bytes().await?;
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(AppError::Parse("the subtitle file was empty or far too large".into()));
    }
    Ok(bytes.to_vec())
}

fn extension_of(name: &str) -> Option<&'static str> {
    let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
    SUBTITLE_EXTENSIONS.iter().copied().find(|known| *known == extension)
}

fn write_subtitle(stem: &Path, extension: &str, bytes: &[u8]) -> AppResult<PathBuf> {
    let path = stem.with_extension(extension);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(season: Option<u32>, episode: Option<u32>) -> SubtitleQuery {
        SubtitleQuery {
            query: "Breaking Bad".into(),
            season,
            episode,
            language: "tr".into(),
            ..SubtitleQuery::default()
        }
    }

    #[test]
    fn reads_an_opensubtitles_answer() {
        let body = json!({ "data": [{
            "id": "123",
            "attributes": {
                "language": "tr",
                "download_count": 5400,
                "from_trusted": true,
                "ai_translated": false,
                "machine_translated": false,
                "hearing_impaired": false,
                "release": "Breaking.Bad.S01E05.720p.BluRay.x264",
                "feature_details": { "title": "Gray Matter", "parent_title": "Breaking Bad", "year": 2008, "season_number": 1, "episode_number": 5 },
                "files": [{ "file_id": 998877, "file_name": "Breaking.Bad.S01E05.srt" }],
            },
        }, { "attributes": { "files": [] } }] });
        let hits = parse_opensubtitles(&body);
        assert_eq!(hits.len(), 1);
        let hit = &hits[0];
        assert_eq!(hit.subtitle.id, "998877");
        assert_eq!(hit.subtitle.source, SubtitleSource::OpenSubtitles);
        assert_eq!(hit.title.as_deref(), Some("Breaking Bad"));
        assert_eq!((hit.season, hit.episode, hit.year), (Some(1), Some(5), Some(2008)));
        assert_eq!(hit.downloads, Some(5400));
        assert!(hit.trusted && !hit.machine);
    }

    #[test]
    fn reads_a_subdl_answer() {
        let body = json!({
            "status": true,
            "results": [{ "name": "Breaking Bad", "year": 2008 }],
            "subtitles": [
                { "release_name": "Breaking.Bad.S01.COMPLETE.720p", "url": "/subtitle/3197651-3213944.zip", "season": 1, "episode": null, "hi": false },
                { "release_name": "Breaking.Bad.S01E05.HDTV", "url": "/subtitle/1-2.zip", "season": 1, "episode": 5, "hi": true },
            ],
        });
        let hits = parse_subdl(&body, &query(Some(1), Some(5)));
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].subtitle.id, "/subtitle/3197651-3213944.zip");
        assert_eq!(hits[0].subtitle.episode, Some(5), "a season's archive is cut down to the episode");
        assert_eq!(hits[1].episode, Some(5));
        assert!(hits[1].hearing_impaired);
        assert_eq!(hits[0].year, Some(2008));
        assert_eq!(subdl_language("tr"), "TR");
        assert_eq!(subdl_language("pt-BR"), "BR_PT");
    }

    fn archive(files: &[(&str, &str)]) -> Vec<u8> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            for (name, body) in files {
                writer
                    .start_file(*name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored))
                    .unwrap();
                std::io::Write::write_all(&mut writer, body.as_bytes()).unwrap();
            }
            writer.finish().unwrap();
        }
        buffer.into_inner()
    }

    #[test]
    fn a_seasons_archive_gives_the_episode_asked_for() {
        let bytes = archive(&[
            ("Breaking.Bad.S01E04.srt", "four"),
            ("Breaking.Bad.S01E05.srt", "five"),
            ("Breaking.Bad.S01E15.srt", "fifteen fifteen"),
            ("readme.txt", "x"),
        ]);
        let (extension, contents) = from_archive(&bytes, Some(5)).unwrap();
        assert_eq!(extension, "srt");
        assert_eq!(contents, b"five");

        let (_, largest) = from_archive(&bytes, None).unwrap();
        assert_eq!(largest, b"fifteen fifteen");
        assert!(from_archive(&archive(&[("readme.txt", "x")]), None).is_err());
    }

    #[test]
    fn recognises_episode_marks_in_file_names() {
        assert!(names_episode("Show.S01E05.srt", 5));
        assert!(names_episode("show 1x05.srt", 5));
        assert!(!names_episode("Show.S01E15.srt", 5));
        assert!(!names_episode("Release.srt", 5));
    }
}
