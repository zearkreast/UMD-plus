//! The recordings the user chose for songs, and the ones they turned down.
//!
//! Searching again gives the same answer, so a wrong match is only put right
//! by remembering what the user said about it. Kept by the song's page, in a
//! file of its own beside the database.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};

use crate::log_info;
use crate::model::{MatchConfidence, SongCandidate};

#[derive(Debug, Default, Serialize, Deserialize)]
struct Picks {
    #[serde(default)]
    chosen: HashMap<String, SongCandidate>,
    /// Video ids, by song page.
    #[serde(default)]
    rejected: HashMap<String, Vec<String>>,
}

static PICKS: Lazy<Mutex<Option<Picks>>> = Lazy::new(|| Mutex::new(None));

fn path() -> Option<PathBuf> {
    crate::paths::root().ok().map(|root| root.join("song_picks.json"))
}

fn with<T>(f: impl FnOnce(&mut Picks) -> T) -> T {
    let mut guard = PICKS.lock().unwrap_or_else(|e| e.into_inner());
    let picks = guard.get_or_insert_with(|| {
        path()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    });
    f(picks)
}

fn save(picks: &Picks) {
    let Some(path) = path() else { return };
    let Ok(bytes) = serde_json::to_vec_pretty(picks) else { return };
    let temporary = path.with_extension("json.tmp");
    let written = std::fs::write(&temporary, bytes).and_then(|()| std::fs::rename(&temporary, &path));
    if let Err(err) = written {
        log_info!("spotify", "the chosen recordings could not be saved: {err}");
    }
}

pub fn chosen(page_url: &str) -> Option<SongCandidate> {
    with(|picks| picks.chosen.get(page_url).cloned())
}

pub fn rejected(page_url: &str) -> Vec<String> {
    with(|picks| picks.rejected.get(page_url).cloned().unwrap_or_default())
}

/// Keep `candidate` as the recording of the song at `page_url`, and `turned_down`
/// out of its matches from now on.
pub fn choose(page_url: &str, candidate: SongCandidate, turned_down: Option<&str>) {
    with(|picks| {
        if let Some(video_id) = turned_down.filter(|id| *id != candidate.video_id) {
            let list = picks.rejected.entry(page_url.to_string()).or_default();
            if !list.iter().any(|known| known == video_id) {
                list.push(video_id.to_string());
            }
        }
        if let Some(list) = picks.rejected.get_mut(page_url) {
            list.retain(|known| *known != candidate.video_id);
        }
        picks.chosen.insert(
            page_url.to_string(),
            SongCandidate {
                confidence: MatchConfidence::Picked,
                ..candidate
            },
        );
        save(picks);
    });
}
