//! Teaching each browser where the host is.
//!
//! Native messaging has no discovery: a browser starts a host only when a
//! registry value under the user's own hive names a manifest, and that manifest
//! names both the executable and the extension ids allowed to reach it. Two
//! files and one value are the whole mechanism, which is what makes it safe --
//! nothing listens, nothing is reachable from a web page -- and also what makes
//! it fragile, because anything that can write to `HKCU` can point a browser
//! somewhere else. The app rewrites its values on every launch and shows the
//! path the host actually ran from, so a value that has been taken is visible
//! rather than merely broken.
//!
//! Only `HKEY_CURRENT_USER`, never the machine hive: this is a per-user app
//! that installs without administrator rights, and a machine-wide value would
//! point every account on the computer at one user's copy.

use std::path::{Path, PathBuf};

use serde::Serialize;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

use crate::bridge::protocol;
use crate::error::{AppError, AppResult};

/// Where each Chromium family looks, and who each entry actually serves.
///
/// Chrome, Vivaldi and Opera all read Chrome's key on Windows -- neither
/// Vivaldi nor Opera defines a hive of its own there, which is why there is no
/// entry for them. Edge, Brave and plain Chromium each do. Getting one of these
/// wrong is invisible until a user reports that the link works in one browser
/// and not in another, so they are written out rather than derived.
const VENDORS: &[(&str, &str)] = &[
    (
        "Chrome, Vivaldi and Opera",
        r"Software\Google\Chrome\NativeMessagingHosts",
    ),
    ("Edge", r"Software\Microsoft\Edge\NativeMessagingHosts"),
    (
        "Brave",
        r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts",
    ),
    ("Chromium", r"Software\Chromium\NativeMessagingHosts"),
];

/// Firefox's key, which names a manifest of its own: Firefox lists the
/// extensions it lets in under `allowed_extensions`, by id, where every
/// Chromium reads `allowed_origins`, and neither family accepts the other's
/// field in its place.
const FIREFOX: (&str, &str) = ("Firefox", r"Software\Mozilla\NativeMessagingHosts");

/// The manifest Chrome reads before it will start anything.
#[derive(Serialize)]
struct HostManifest {
    name: &'static str,
    description: &'static str,
    path: String,
    /// Chrome accepts exactly one value here.
    #[serde(rename = "type")]
    kind: &'static str,
    allowed_origins: Vec<String>,
}

/// The manifest Firefox reads.
#[derive(Serialize)]
struct FirefoxManifest {
    name: &'static str,
    description: &'static str,
    path: String,
    #[serde(rename = "type")]
    kind: &'static str,
    allowed_extensions: Vec<String>,
}

const DESCRIPTION: &str =
    "Lets this browser send videos to UMD+, and lend it your YouTube and TikTok sessions if you turn them on.";

fn manifest_path() -> AppResult<PathBuf> {
    Ok(super::dir()?.join("host-manifest.json"))
}

fn firefox_manifest_path() -> AppResult<PathBuf> {
    Ok(super::dir()?.join("host-manifest-firefox.json"))
}

fn firefox_extensions() -> Vec<String> {
    vec![protocol::FIREFOX_EXTENSION_ID.to_string()]
}

/// Point every supported browser at `host`.
///
/// A failure for one vendor is not a failure overall. These keys live under the
/// user's own hive and are created whether or not the browser is installed, so
/// a single refusal means something specific -- a policy, a locked hive -- and
/// the browsers that did take the value still work. Only a clean sweep of
/// failures is worth telling the user about.
pub fn register(host: &Path) -> AppResult<()> {
    let manifest = HostManifest {
        name: protocol::HOST_NAME,
        description: DESCRIPTION,
        path: host.to_string_lossy().into_owned(),
        kind: "stdio",
        allowed_origins: protocol::allowed_origins(),
    };
    let firefox = FirefoxManifest {
        name: protocol::HOST_NAME,
        description: DESCRIPTION,
        path: host.to_string_lossy().into_owned(),
        kind: "stdio",
        allowed_extensions: firefox_extensions(),
    };

    // Written through a temporary file like everything else under `bridge/`:
    // this runs on every launch, and a browser that reads the manifest halfway
    // through a rewrite refuses to start the host rather than waiting.
    let path = manifest_path()?;
    let text = serde_json::to_string_pretty(&manifest)?;
    crate::bridge::state::write_atomic(&path, text.as_bytes())?;
    let firefox_path = firefox_manifest_path()?;
    let text = serde_json::to_string_pretty(&firefox)?;
    crate::bridge::state::write_atomic(&firefox_path, text.as_bytes())?;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let mut failures = Vec::new();

    let entries = VENDORS
        .iter()
        .map(|vendor| (*vendor, &path))
        .chain(std::iter::once((FIREFOX, &firefox_path)));
    for ((vendor, subkey), manifest) in entries {
        let key = format!(r"{subkey}\{}", protocol::HOST_NAME);
        // The default (unnamed) value is where a browser looks; a named one is
        // ignored, silently.
        let value = manifest.to_string_lossy().into_owned();
        let written = hkcu
            .create_subkey(&key)
            .and_then(|(key, _)| key.set_value("", &value));
        if let Err(err) = written {
            failures.push(format!("{vendor}: {err}"));
        }
    }

    if failures.len() == VENDORS.len() + 1 {
        return Err(AppError::Other(format!(
            "no browser could be pointed at the bridge helper ({})",
            failures.join("; ")
        )));
    }
    if !failures.is_empty() {
        crate::log_warn!(
            "bridge",
            "some browsers were not registered: {}",
            failures.join("; ")
        );
    }

    Ok(())
}

/// Whether every vendor value still names our manifest.
///
/// All of them, not any: the point of this answer is whether the link will work
/// in whichever browser the user happens to open, and one stale hive is exactly
/// the case that presents as "it stopped working" for no visible reason. The
/// manifest itself has to be there too -- a value naming a file that an
/// uninstall took is registered and dead.
pub fn is_registered() -> bool {
    let (Ok(expected), Ok(firefox)) = (manifest_path(), firefox_manifest_path()) else {
        return false;
    };
    if !manifest_is_current(&expected, "allowed_origins", &protocol::allowed_origins())
        || !manifest_is_current(&firefox, "allowed_extensions", &firefox_extensions())
    {
        return false;
    }

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let names = |subkey: &str, manifest: &Path| {
        let key = format!(r"{subkey}\{}", protocol::HOST_NAME);
        hkcu.open_subkey(&key)
            .and_then(|key| key.get_value::<String, _>(""))
            .map(|value| same_path(&value, manifest))
            .unwrap_or(false)
    };
    VENDORS.iter().all(|(_, subkey)| names(subkey, &expected)) && names(FIREFOX.1, &firefox)
}

/// Whether the manifest at `path` is the one this installation would write.
fn manifest_is_current(path: &Path, field: &str, allowed: &[String]) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    super::host_path()
        .map(|host| manifest_lists(&text, &host, field, allowed))
        .unwrap_or(false)
}

/// Whether `text` names `host` and lets in exactly `origins`.
///
/// The file is read rather than assumed, because rewriting the `path` inside it
/// redirects the browser just as effectively as changing the registry value and
/// is quieter: the value still points where we put it, so a check that compared
/// only the value would report a healthy link while the browser started someone
/// else's program.
///
/// The origins are compared for the opposite reason. A manifest an older build
/// wrote names only the extension ids that build knew, and Chrome refuses every
/// other id before the host ever starts -- which is how the copy from the store
/// was turned away while Settings called the link healthy. Order does not
/// matter to Chrome, so it does not matter here either.
#[cfg(test)]
fn manifest_matches(text: &str, host: &Path, origins: &[String]) -> bool {
    manifest_lists(text, host, "allowed_origins", origins)
}

/// `manifest_matches` for either family: Chrome's list is `allowed_origins`,
/// Firefox's `allowed_extensions`.
fn manifest_lists(text: &str, host: &Path, field: &str, origins: &[String]) -> bool {
    let Ok(body) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    let Some(named) = body.get("path").and_then(|value| value.as_str()) else {
        return false;
    };
    let Some(listed) = body.get(field).and_then(|value| value.as_array()) else {
        return false;
    };

    let mut listed: Vec<&str> = listed.iter().filter_map(|value| value.as_str()).collect();
    let mut wanted: Vec<&str> = origins.iter().map(String::as_str).collect();
    listed.sort_unstable();
    wanted.sort_unstable();

    same_path(named, host) && listed == wanted
}

/// Every vendor's current value, for the support paste. A stale or hijacked
/// entry is invisible in the interface and obvious here, which is the whole
/// reason these lines are in the paste at all.
pub fn describe() -> Vec<(String, String)> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    VENDORS
        .iter()
        .chain(std::iter::once(&FIREFOX))
        .map(|(vendor, subkey)| {
            let key = format!(r"{subkey}\{}", protocol::HOST_NAME);
            let value = hkcu
                .open_subkey(&key)
                .and_then(|key| key.get_value::<String, _>(""))
                .unwrap_or_else(|_| "not set".to_string());
            ((*vendor).to_string(), value)
        })
        .collect()
}

/// Windows paths differ in case and in stray quoting without differing in
/// meaning, and a value written by an older build of this app may well be
/// spelled differently from one written today.
fn same_path(value: &str, expected: &Path) -> bool {
    let value = value.trim().trim_matches('"');
    let expected = expected.to_string_lossy();
    value.eq_ignore_ascii_case(expected.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_vendor_key_ends_at_the_host_name() {
        for (_, subkey) in VENDORS {
            assert!(subkey.ends_with("NativeMessagingHosts"), "{subkey}");
            assert!(!subkey.starts_with('\\'), "{subkey}");
        }
    }

    #[test]
    fn a_path_compares_the_same_however_it_is_spelled() {
        let expected = PathBuf::from(r"C:\Users\Someone\AppData\Roaming\UD\host-manifest.json");
        assert!(same_path(
            r"c:\users\someone\appdata\roaming\ud\host-manifest.json",
            &expected
        ));
        assert!(same_path(
            "\"C:\\Users\\Someone\\AppData\\Roaming\\UD\\host-manifest.json\" ",
            &expected
        ));
        assert!(!same_path(
            r"C:\Somewhere\Else\host-manifest.json",
            &expected
        ));
    }

    #[test]
    fn the_manifest_names_what_chrome_reads() {
        let manifest = HostManifest {
            name: protocol::HOST_NAME,
            description: "test",
            path: r"C:\app\ud-bridge.exe".to_string(),
            kind: "stdio",
            allowed_origins: vec!["chrome-extension://abc/".to_string()],
        };
        let json = serde_json::to_string(&manifest).unwrap();
        assert!(json.contains(r#""type":"stdio""#), "{json}");
        assert!(json.contains(r#""allowed_origins""#), "{json}");
    }

    #[test]
    fn a_manifest_that_lets_in_other_extensions_is_not_current() {
        let host = PathBuf::from(r"C:\app\ud-bridge.exe");
        let ours = protocol::allowed_origins();
        let written = |origins: Vec<String>, path: &str| {
            serde_json::to_string(&HostManifest {
                name: protocol::HOST_NAME,
                description: "test",
                path: path.to_string(),
                kind: "stdio",
                allowed_origins: origins,
            })
            .unwrap()
        };

        assert!(manifest_matches(&written(ours.clone(), r"C:\app\ud-bridge.exe"), &host, &ours));
        // The same ids in another order are the same manifest to Chrome.
        let reversed: Vec<String> = ours.iter().rev().cloned().collect();
        assert!(manifest_matches(&written(reversed, r"c:\APP\ud-bridge.exe"), &host, &ours));

        // What a build from before the store listing wrote: the development
        // id alone, which Chrome uses to turn the published copy away.
        let stale = vec![format!("chrome-extension://{}/", protocol::EXTENSION_ID_DEV)];
        assert!(!manifest_matches(&written(stale, r"C:\app\ud-bridge.exe"), &host, &ours));

        let mut extra = ours.clone();
        extra.push("chrome-extension://somebodyelse/".to_string());
        assert!(!manifest_matches(&written(extra, r"C:\app\ud-bridge.exe"), &host, &ours));

        assert!(!manifest_matches(&written(ours.clone(), r"C:\elsewhere\ud-bridge.exe"), &host, &ours));
        assert!(!manifest_matches(r#"{"path":"C:\\app\\ud-bridge.exe"}"#, &host, &ours));
        assert!(!manifest_matches("not json", &host, &ours));
    }

    #[test]
    fn firefox_reads_its_own_manifest_shape() {
        let host = PathBuf::from(r"C:\app\ud-bridge.exe");
        let json = serde_json::to_string(&FirefoxManifest {
            name: protocol::HOST_NAME,
            description: "test",
            path: r"C:\app\ud-bridge.exe".to_string(),
            kind: "stdio",
            allowed_extensions: firefox_extensions(),
        })
        .unwrap();
        assert!(json.contains(r#""allowed_extensions":["connector@umdplus.app"]"#), "{json}");
        assert!(!json.contains("allowed_origins"), "{json}");
        assert!(manifest_lists(&json, &host, "allowed_extensions", &firefox_extensions()));
        // A Chrome manifest is not a Firefox one, whatever its path says.
        assert!(!manifest_lists(&json, &host, "allowed_origins", &firefox_extensions()));
        assert!(FIREFOX.1.ends_with("NativeMessagingHosts"));
    }

    #[test]
    fn both_extension_ids_are_let_in() {
        let origins = protocol::allowed_origins();
        assert!(origins.contains(&"chrome-extension://bkoicficlaelgjpjhlddhloepoocpfoj/".to_string()));
        assert!(origins.contains(&"chrome-extension://oikcjjcihkfmgmmmjagilnfgnfilghic/".to_string()));
        assert!(protocol::origin_allowed("chrome-extension://oikcjjcihkfmgmmmjagilnfgnfilghic/"));
        assert!(!protocol::origin_allowed("chrome-extension://oikcjjcihkfmgmmmjagilnfgnfilghicx/"));
    }
}
