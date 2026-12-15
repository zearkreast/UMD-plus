//! Filesystem layout.
//!
//! Everything the app writes lives under one roaming-data root so uninstalling
//! is a single directory removal, with the exception of downloads themselves,
//! which go to the user's own Downloads folder by default.

use std::path::{Path, PathBuf};

use once_cell::sync::OnceCell;

use crate::error::{AppError, AppResult};

#[cfg(not(feature = "debug-edition"))]
const APP_DIR_NAME: &str = "UniversalDownloader";
/// A test copy keeps a library, settings and bridge folder of its own, so it
/// never opens the installed copy's database.
#[cfg(feature = "debug-edition")]
const APP_DIR_NAME: &str = "UniversalDownloaderDebug";

static ROOT: OnceCell<PathBuf> = OnceCell::new();
static DOWNLOADS: OnceCell<PathBuf> = OnceCell::new();

/// Supply the two locations a mobile OS decides for itself: the app's private
/// data directory and the shared folder downloads should land in. There is no
/// `%APPDATA%` to derive them from, so this has to run before anything reads
/// `root()` -- which on Android means before the database is opened.
pub fn set_platform_dirs(data: PathBuf, downloads: PathBuf) -> AppResult<()> {
    std::fs::create_dir_all(&data)?;
    let _ = ROOT.set(data);
    let _ = DOWNLOADS.set(downloads);
    Ok(())
}

/// `%APPDATA%\UniversalDownloader`, created on first access.
pub fn root() -> AppResult<&'static Path> {
    let path = ROOT.get_or_try_init(|| {
        let base = dirs::data_dir()
            .ok_or_else(|| AppError::Other("could not locate the application data folder".into()))?;
        let dir = base.join(APP_DIR_NAME);
        std::fs::create_dir_all(&dir)?;
        Ok::<PathBuf, AppError>(dir)
    })?;
    Ok(path.as_path())
}

fn subdir(name: &str) -> AppResult<PathBuf> {
    let dir = root()?.join(name);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Managed copies of yt-dlp / ffmpeg.
pub fn tools_dir() -> AppResult<PathBuf> {
    subdir("tools")
}

pub fn cache_dir() -> AppResult<PathBuf> {
    subdir("cache")
}

pub fn thumbnail_cache_dir() -> AppResult<PathBuf> {
    let dir = cache_dir()?.join("thumbnails");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// What the editor's timeline is drawn from: tiled sprites of frames and the
/// audio peaks beside them.
///
/// Kept apart from the thumbnails because the two are nothing like the same
/// size -- one sprite is worth about fifty thumbnails -- and sharing a
/// directory would let an afternoon's editing quietly evict every thumbnail in
/// History. The two are still weighed together against one budget; see
/// [`crate::cache::enforce_limit`].
pub fn editor_cache_dir() -> AppResult<PathBuf> {
    let dir = cache_dir()?.join("editor");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn logs_dir() -> AppResult<PathBuf> {
    subdir("logs")
}

/// Scratch space for in-flight downloads. Partial files live here so an
/// interrupted download never leaves a half-written file in the user's
/// Downloads folder.
pub fn temp_dir() -> AppResult<PathBuf> {
    subdir("temp")
}

/// Where the desktop app stages the installer of a newer build. Not
/// `temp_dir()`: the sweep there would take a verified installer away between
/// the download and the moment the app is idle enough to run it.
pub fn updates_dir() -> AppResult<PathBuf> {
    subdir("updates")
}

pub fn database_path() -> AppResult<PathBuf> {
    Ok(root()?.join("library.db"))
}

/// The user's own Downloads folder, falling back to the home directory.
pub fn default_download_dir() -> PathBuf {
    if let Some(dir) = DOWNLOADS.get() {
        return dir.clone();
    }
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Remove temp artifacts left behind by a hard crash. Files belonging to a
/// resumable download are recognised by their `.part` sidecar and preserved.
pub fn sweep_temp(max_age_secs: u64) -> AppResult<u64> {
    let dir = temp_dir()?;
    let now = std::time::SystemTime::now();
    let mut removed = 0u64;

    for entry in std::fs::read_dir(&dir)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        if is_resume_state(&path) {
            continue;
        }
        let age = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if age > max_age_secs && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }

    Ok(removed)
}

/// `.part` and its `.meta` and `.segs` sidecars are resume state, not garbage.
/// A split `.part` is full length from its first byte, so without its `.segs`
/// nothing says which of those bytes are real.
fn is_resume_state(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("part") | Some("meta") | Some("segs")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sweep_leaves_a_resumable_download_whole() {
        for name in ["job.v.mp4.part", "job.v.mp4.part.meta", "job.v.mp4.part.segs"] {
            assert!(is_resume_state(Path::new(name)), "{name}");
        }
        for name in ["job.v.mp4", "job.v.mp4.part.segs.tmp"] {
            assert!(!is_resume_state(Path::new(name)), "{name}");
        }
    }
}
