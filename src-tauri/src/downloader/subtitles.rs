//! Subtitles, fetched after the video and apart from it.
//!
//! A video may have come over the app's own connections, so the engine cannot
//! be asked for them along the way. One short engine run that downloads nothing
//! else serves both paths the same.
//!
//! A track a page named by address is fetched over the app's own connections
//! instead: the engine has no reader for that site.
//!
//! They are an extra: anything that goes wrong here costs the subtitles, never
//! the video.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::model::SubtitleTrack;
use crate::providers::engine;
use crate::settings::Settings;
use crate::{log_info, process, tools};

/// A stuck host cannot hold a finished video back for longer than this.
const RUN_LIMIT: Duration = Duration::from_secs(60);

const EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "ssa", "ttml", "srv3", "json3"];

/// Fonts embedded in an `.ass` file make it large.
const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;

/// The track to fetch for a language: that one exactly, or else a form of it,
/// a person's ahead of a machine's. A list is asked for "en" before any of its
/// videos has been read, and one of them may only have "en-GB".
pub fn pick<'a>(tracks: &'a [SubtitleTrack], wanted: &str) -> Option<&'a SubtitleTrack> {
    fn base(language: &str) -> String {
        language.split('-').next().unwrap_or(language).to_ascii_lowercase()
    }
    let family = base(wanted);
    tracks.iter().find(|track| track.language == wanted).or_else(|| {
        tracks
            .iter()
            .filter(|track| base(&track.language) == family)
            .min_by_key(|track| track.automatic)
    })
}

pub struct FetchTarget<'a> {
    pub page: &'a str,
    /// The file itself, when the track has an address of its own.
    pub file: Option<&'a str>,
    pub language: &'a str,
    pub headers: &'a [(String, String)],
    /// The name is this, a dot, the language and the format.
    pub stem: &'a Path,
}

/// Fetch one track, and say where it landed.
pub async fn fetch(target: FetchTarget<'_>, settings: &Settings) -> Option<PathBuf> {
    if let Some(file) = target.file {
        return match tokio::time::timeout(RUN_LIMIT, fetch_file(file, &target, settings)).await {
            Ok(Ok(path)) => Some(path),
            Ok(Err(reason)) => {
                log_info!("subtitles", "the file could not be had: {reason}");
                None
            }
            Err(_) => {
                log_info!("subtitles", "gave up after {} seconds", RUN_LIMIT.as_secs());
                None
            }
        };
    }
    let binary = tools::engine_path()?;
    let args = fetch_args(&target, engine::base_args(settings), tools::ffmpeg_location());
    engine::log_engine_invocation(&args);

    match tokio::time::timeout(RUN_LIMIT, process::run_tree(&binary, &args)).await {
        Ok(Ok(output)) if output.success() => {}
        Ok(Ok(output)) => log_info!("subtitles", "the engine refused them: {}", engine::classify_engine_error(&output.stderr)),
        Ok(Err(err)) => log_info!("subtitles", "the engine could not run: {err}"),
        Err(_) => log_info!("subtitles", "gave up after {} seconds", RUN_LIMIT.as_secs()),
    }
    written(target.stem)
}

fn fetch_args(target: &FetchTarget<'_>, base: Vec<String>, ffmpeg_location: Option<String>) -> Vec<String> {
    let mut args = base;
    args.extend(
        ["--skip-download", "--no-playlist", "--write-subs", "--write-auto-subs", "--sub-format", "srt/best"]
            .map(str::to_string),
    );
    args.push("--sub-langs".into());
    args.push(target.language.to_string());
    if let Some(location) = ffmpeg_location {
        // Only FFmpeg can convert, and without it the source's own format is
        // still a file a player can read.
        args.push("--convert-subs".into());
        args.push("srt".into());
        args.push("--ffmpeg-location".into());
        args.push(location);
    }
    args.push("-o".into());
    args.push(format!("{}.%(ext)s", target.stem.display()));
    args.extend(engine::header_args(target.headers));
    args.push(target.page.to_string());
    args
}

/// A track the browser loaded for the page, written from the text it read
/// rather than asked for again.
pub fn write_captured(text: &str, stem: &Path, language: &str) -> Option<PathBuf> {
    let format = format_of(text.as_bytes())?;
    let name = stem.file_name()?.to_str()?;
    let path = stem.with_file_name(format!("{name}.{language}.{format}"));
    std::fs::write(&path, text).ok()?;
    Some(path)
}

/// A page's subtitle address often names no format (`admin-ajax.php?...`), so
/// the downloaded text decides it.
async fn fetch_file(url: &str, target: &FetchTarget<'_>, settings: &Settings) -> Result<PathBuf, String> {
    let client = crate::net::client(settings).map_err(|err| err.to_string())?;
    let mut response = client
        .get(url)
        .headers(crate::net::header_map(target.headers))
        .send()
        .await
        .map_err(|err| err.to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    if response.content_length().is_some_and(|length| length > MAX_FILE_BYTES as u64) {
        return Err("too large to be subtitles".into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|err| err.to_string())? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_FILE_BYTES {
            return Err("too large to be subtitles".into());
        }
    }
    let format = format_of(&body).ok_or("the answer is not a subtitle file")?;
    let stem = target.stem.file_name().and_then(|name| name.to_str()).ok_or("the file has no name")?;
    let path = target.stem.with_file_name(format!("{stem}.{}.{format}", target.language));
    std::fs::write(&path, &body).map_err(|err| err.to_string())?;
    Ok(path)
}

/// None for anything else, most often an error page.
fn format_of(body: &[u8]) -> Option<&'static str> {
    let head = String::from_utf8_lossy(&body[..body.len().min(4096)]);
    let text = head.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with("WEBVTT") {
        return Some("vtt");
    }
    if text.get(..13).is_some_and(|start| start.eq_ignore_ascii_case("[script info]")) {
        let older = text.lines().any(|line| {
            line.trim().strip_prefix("ScriptType:").is_some_and(|kind| kind.trim().eq_ignore_ascii_case("v4.00"))
        });
        return Some(if older { "ssa" } else { "ass" });
    }
    let mut lines = text.lines().map(str::trim);
    let numbered = lines.next().is_some_and(|line| !line.is_empty() && line.chars().all(|ch| ch.is_ascii_digit()));
    let timed = lines.next().is_some_and(|line| line.contains("-->") && line.contains(':'));
    (numbered && timed).then_some("srt")
}

fn written(stem: &Path) -> Option<PathBuf> {
    let prefix = format!("{}.", stem.file_name()?.to_str()?);
    std::fs::read_dir(stem.parent()?)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            let named = path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with(&prefix));
            let extension = path.extension().and_then(|extension| extension.to_str());
            named && extension.is_some_and(|extension| EXTENSIONS.contains(&extension))
        })
}

/// Where subtitles sit beside a video: a player finds `film.tr.srt` for
/// `film.mp4` by itself.
pub fn path_beside(video: &Path, subtitle: &Path, language: &str) -> Option<PathBuf> {
    let stem = video.file_stem()?.to_str()?;
    let extension = subtitle.extension()?.to_str()?;
    Some(video.with_file_name(format!("{stem}.{language}.{extension}")))
}

/// Move them there. Across volumes a rename fails, as it does for the video.
pub fn keep_beside(video: &Path, subtitle: &Path, language: &str) {
    let Some(target) = path_beside(video, subtitle, language) else {
        return;
    };
    if std::fs::rename(subtitle, &target).is_err() && std::fs::copy(subtitle, &target).is_ok() {
        let _ = std::fs::remove_file(subtitle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(language: &str, automatic: bool) -> SubtitleTrack {
        SubtitleTrack {
            language: language.into(),
            name: None,
            automatic,
            url: None,
        }
    }

    #[test]
    fn the_language_asked_for_is_taken_before_any_form_of_it() {
        let tracks = [track("en-GB", false), track("en", true), track("tr", false)];
        assert_eq!(pick(&tracks, "en").unwrap().language, "en");
        assert_eq!(pick(&tracks, "tr").unwrap().language, "tr");
        assert!(pick(&tracks, "de").is_none());
    }

    #[test]
    fn of_the_forms_of_a_language_a_person_comes_before_a_machine() {
        let tracks = [track("en-orig", true), track("en-GB", false), track("en-US", false)];
        assert_eq!(pick(&tracks, "en").unwrap().language, "en-GB");
        assert_eq!(pick(&[track("tr-TR", true)], "tr").unwrap().language, "tr-TR");
    }

    #[test]
    fn a_run_asks_for_subtitles_and_nothing_else() {
        let headers = vec![("Referer".to_string(), "https://site.example/".to_string())];
        let target = FetchTarget {
            page: "https://site.example/watch/5",
            file: None,
            language: "tr",
            headers: &headers,
            stem: Path::new("temp/dl_1.subtitle"),
        };
        let args = fetch_args(&target, vec!["--ignore-config".into()], Some("tools".into()));
        let after = |flag: &str| {
            args.iter().position(|arg| arg == flag).and_then(|at| args.get(at + 1)).map(String::as_str)
        };

        assert!(args.iter().any(|arg| arg == "--skip-download"));
        assert!(args.iter().any(|arg| arg == "--write-subs"));
        assert!(args.iter().any(|arg| arg == "--write-auto-subs"));
        assert_eq!(after("--sub-langs"), Some("tr"));
        assert_eq!(after("--convert-subs"), Some("srt"));
        assert_eq!(after("--referer"), Some("https://site.example/"));
        assert!(after("-o").unwrap().ends_with("dl_1.subtitle.%(ext)s"));
        assert_eq!(args.last().map(String::as_str), Some("https://site.example/watch/5"));

        let plain = fetch_args(&target, Vec::new(), None);
        assert!(!plain.iter().any(|arg| arg == "--convert-subs"), "there is nothing to convert with");
    }

    #[test]
    fn a_file_from_a_page_is_known_by_its_text() {
        assert_eq!(format_of("\u{feff}[Script Info]\r\nScriptType: v4.00+\r\n".as_bytes()), Some("ass"));
        assert_eq!(format_of(b"[Script Info]\nScriptType: v4.00\n"), Some("ssa"));
        assert_eq!(format_of(b"WEBVTT\n\n00:01.000 --> 00:02.000\nMerhaba"), Some("vtt"));
        assert_eq!(format_of(b"1\r\n00:00:01,000 --> 00:00:02,000\r\nMerhaba\r\n"), Some("srt"));
        assert_eq!(format_of(b"<!doctype html><title>403</title>"), None);
        assert_eq!(format_of(b"0"), None);
    }

    #[test]
    fn subtitles_are_found_by_their_stem_and_named_for_the_video() {
        let dir = std::env::temp_dir().join(format!("ud-subtitles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stem = dir.join("dl_1.subtitle");

        std::fs::write(dir.join("dl_1.v.mp4"), b"not this").unwrap();
        std::fs::write(dir.join("dl_1.subtitle.tr.srt"), b"1").unwrap();
        let found = written(&stem).unwrap();
        assert!(found.ends_with("dl_1.subtitle.tr.srt"));

        let video = dir.join("Film [1080p].mp4");
        assert_eq!(path_beside(&video, &found, "tr"), Some(dir.join("Film [1080p].tr.srt")));
        keep_beside(&video, &found, "tr");
        assert!(dir.join("Film [1080p].tr.srt").is_file());
        assert!(!found.exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_captured_track_is_written_from_its_text_and_anything_else_is_not() {
        let dir = std::env::temp_dir().join(format!("ud-captured-subtitle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let stem = dir.join("task.subtitle");

        let path = write_captured("WEBVTT\n\n00:00:00.500 --> 00:00:03.000\nMerhaba\n", &stem, "tr-forced").unwrap();
        assert_eq!(path.file_name().unwrap(), "task.subtitle.tr-forced.vtt");
        assert!(std::fs::read_to_string(&path).unwrap().contains("Merhaba"));
        assert!(write_captured("<html>", &stem, "tr").is_none());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
