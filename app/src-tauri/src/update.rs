//! The startup update check: GitHub's releases of the app, what is newer than the running
//! version, its release notes, and the installer to download. Everything but `fetch_releases`,
//! `download` and `launch` is pure, so tests feed canned JSON and never touch the network.
use std::cmp::Reverse;
use std::fmt;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use stl_index::db;
use tauri::Emitter;
use tauri_plugin_opener::OpenerExt;

use crate::commands::app_version;
use crate::state::AppState;

/// Where the releases are listed (newest first, drafts only for the owner).
pub const RELEASES_URL: &str = "https://api.github.com/repos/mhvelplund/stl-browser/releases?per_page=30";
/// The settings key holding the version the user chose to skip.
pub const SKIPPED_KEY: &str = "update.skipped";

/// A release version, `major.minor.patch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl Version {
    /// `1.6.0` or `v1.6.0`; anything else (a pre-release suffix included) is `None`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let s = s.strip_prefix('v').unwrap_or(s);
        let mut parts = s.split('.').map(|p| {
            if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) { p.parse::<u64>().ok() } else { None }
        });
        let v = Version(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(v)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// A file attached to a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
}

/// A published release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// The release page.
    pub url: String,
    /// The release notes (commitizen's markdown for this version only).
    pub body: String,
    pub assets: Vec<Asset>,
}

/// One bullet of the release notes; `scope` is the `**scope**:` it started with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteItem {
    pub scope: Option<String>,
    pub text: String,
}

/// A `### Heading` of the release notes and its bullets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub title: String,
    pub items: Vec<NoteItem>,
}

/// One newer release's notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseNotes {
    pub version: String,
    pub url: String,
    pub sections: Vec<Section>,
}

/// What the update dialog shows: the newest release, and the notes of every release newer than
/// the running one, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    /// The newest release's page.
    pub url: String,
    pub changes: Vec<ReleaseNotes>,
    /// The installer for this OS, if the release has one. Kept here: the UI never names what
    /// gets downloaded and run.
    #[serde(skip)]
    pub download: Option<Asset>,
}

/// The releases in GitHub's JSON, newest first, without drafts, pre-releases and tags that are
/// not a plain version.
pub fn parse_releases(json: &str) -> Result<Vec<Release>, String> {
    #[derive(Deserialize)]
    struct RawAsset {
        name: String,
        browser_download_url: String,
    }
    #[derive(Deserialize)]
    struct RawRelease {
        tag_name: String,
        html_url: String,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        prerelease: bool,
        #[serde(default)]
        assets: Vec<RawAsset>,
    }
    let raw: Vec<RawRelease> = serde_json::from_str(json).map_err(|e| format!("unexpected releases JSON: {e}"))?;
    let mut out: Vec<Release> = raw
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            Some(Release {
                version: Version::parse(&r.tag_name)?,
                url: r.html_url,
                body: r.body.unwrap_or_default(),
                assets: r.assets.into_iter().map(|a| Asset { name: a.name, url: a.browser_download_url }).collect(),
            })
        })
        .collect();
    out.sort_by_key(|r| Reverse(r.version));
    Ok(out)
}

/// A bullet's text, split into its `**scope**:` and the rest.
fn note_item(text: &str) -> NoteItem {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("**")
        && let Some(end) = rest.find("**:")
        && !rest[..end].trim().is_empty()
    {
        return NoteItem { scope: Some(rest[..end].trim().to_string()), text: rest[end + 3..].trim().to_string() };
    }
    NoteItem { scope: None, text: text.to_string() }
}

/// Release notes as sections of bullets: `### Feat` starts a section, `- ` (or `* `) a bullet,
/// and an indented line continues the bullet above. Other headings and text are left out.
pub fn parse_notes(body: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut current: Option<Section> = None;
    let mut in_item = false;
    let close = |s: Option<Section>, out: &mut Vec<Section>| {
        if let Some(s) = s.filter(|s| !s.items.is_empty()) {
            out.push(s);
        }
    };
    for raw in body.lines() {
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.is_empty() {
            in_item = false;
        } else if t.starts_with('#') {
            in_item = false;
            let level = t.bytes().take_while(|&b| b == b'#').count();
            let section = (level >= 3).then(|| Section { title: t[level..].trim().to_string(), items: Vec::new() });
            close(current.take(), &mut out);
            current = section;
        } else if let Some(text) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            let s = current.get_or_insert_with(|| Section { title: "Changes".into(), items: Vec::new() });
            s.items.push(note_item(text));
            in_item = true;
        } else if in_item && line.len() > t.len() {
            if let Some(last) = current.as_mut().and_then(|s| s.items.last_mut()) {
                last.text.push(' ');
                last.text.push_str(t);
            }
        } else {
            in_item = false;
        }
    }
    close(current, &mut out);
    out
}

/// The installer a release ships for `os` (`std::env::consts::OS`): the NSIS setup on Windows,
/// the DMG on macOS, none elsewhere.
pub fn installer_name(version: Version, os: &str) -> Option<String> {
    match os {
        "windows" => Some(format!("stl-browser_{version}_x64-setup.exe")),
        "macos" => Some(format!("stl-browser_{version}_universal.dmg")),
        _ => None,
    }
}

/// The update to offer: the newest release if it is newer than `current` and not the one the
/// user skipped, with the notes of every release newer than `current`.
pub fn pending(current: &str, releases: &[Release], skipped: Option<&str>, os: &str) -> Option<UpdateInfo> {
    let running = Version::parse(current)?;
    let mut newer: Vec<&Release> = releases.iter().filter(|r| r.version > running).collect();
    newer.sort_by_key(|r| Reverse(r.version));
    let latest = *newer.first()?;
    if skipped.and_then(Version::parse) == Some(latest.version) {
        return None;
    }
    let download = installer_name(latest.version, os).and_then(|n| latest.assets.iter().find(|a| a.name == n).cloned());
    Some(UpdateInfo {
        current: running.to_string(),
        latest: latest.version.to_string(),
        url: latest.url.clone(),
        changes: newer
            .iter()
            .map(|r| ReleaseNotes { version: r.version.to_string(), url: r.url.clone(), sections: parse_notes(&r.body) })
            .collect(),
        download,
    })
}

/// Run the check against what `fetch` returns for `RELEASES_URL`. Turned off in `config.yaml`,
/// offline, rate-limited or garbled: `None`, and the reason is only logged. The offer is kept in
/// `state` for Skip this version and Update now.
pub fn check_update_impl(state: &AppState, current: &str, fetch: impl FnOnce(&str) -> Result<String, String>) -> Option<UpdateInfo> {
    if !state.check_for_updates {
        return None;
    }
    let check = || -> Result<Option<UpdateInfo>, String> {
        let releases = parse_releases(&fetch(RELEASES_URL)?)?;
        let skipped = {
            let conn = state.db.lock().map_err(|e| e.to_string())?;
            db::get_setting(&conn, SKIPPED_KEY).map_err(|e| e.to_string())?
        };
        Ok(pending(current, &releases, skipped.as_deref(), std::env::consts::OS))
    };
    let found = check().unwrap_or_else(|e| {
        eprintln!("update check failed: {e}");
        None
    });
    *state.update.lock().unwrap_or_else(|e| e.into_inner()) = found.clone();
    found
}

/// Look for a newer release on GitHub; `null` when there is none to offer or the check failed.
#[tauri::command(async)]
pub fn check_update(state: tauri::State<'_, AppState>) -> Option<UpdateInfo> {
    check_update_impl(&state, app_version(), fetch_releases)
}

/// Don't offer the version on offer again (a newer one still is).
pub fn skip_update_impl(state: &AppState) -> Result<(), String> {
    let latest = state.update.lock().map_err(|e| e.to_string())?.as_ref().map(|u| u.latest.clone()).ok_or("no update on offer")?;
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    db::set_setting(&conn, SKIPPED_KEY, &latest).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn skip_update(state: tauri::State<'_, AppState>) -> Result<(), String> {
    skip_update_impl(&state)
}

/// How Update now went: the installer runs, the release page is to be opened instead, or the user
/// cancelled the download (nothing more happens).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installed {
    Launched,
    Page(String),
    Cancelled,
}

/// The error a download gives when it saw the cancel flag.
pub const CANCELLED: &str = "cancelled";

/// Download the offered installer into `dir` and `launch` it. `download` gets the cancel flag
/// (cleared here first) and stops when it is set; a cancelled install launches nothing, leaves no
/// installer and doesn't open the release page. With no installer for this system, or when the
/// download or the launch fails, the answer is the release page.
pub fn install_update_impl(
    state: &AppState,
    dir: &Path,
    download: impl FnOnce(&str, &Path, &AtomicBool) -> Result<(), String>,
    launch: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<Installed, String> {
    let info = state.update.lock().map_err(|e| e.to_string())?.clone().ok_or("no update on offer")?;
    let cancel = &state.cancel_update;
    cancel.store(false, Ordering::SeqCst);
    let run = || -> Result<(), String> {
        let asset = info.download.as_ref().ok_or("no installer for this system")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        // the name is the one `installer_name` made, so it is a plain file name
        let file = dir.join(&asset.name);
        let got = download(&asset.url, &file, cancel);
        if cancel.load(Ordering::SeqCst) {
            let _ = std::fs::remove_file(&file);
            return Err(CANCELLED.into());
        }
        got?;
        launch(&file)
    };
    match run() {
        Ok(()) => Ok(Installed::Launched),
        Err(_) if cancel.load(Ordering::SeqCst) => Ok(Installed::Cancelled),
        Err(e) => {
            eprintln!("update {} not installed: {e}", info.latest);
            Ok(Installed::Page(info.url))
        }
    }
}

/// Stop the running Update now download before its next chunk.
pub fn cancel_update_impl(state: &AppState) {
    state.cancel_update.store(true, Ordering::SeqCst);
}

#[tauri::command(async)]
pub fn cancel_update(state: tauri::State<'_, AppState>) {
    cancel_update_impl(&state);
}

/// Download progress of Update now (`update-progress`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub received: u64,
    pub total: Option<u64>,
}

/// Update now: download the installer to a temp folder, start it and quit. When that can't be
/// done, open the release page in the browser and answer `"page"`; after `cancel_update`, answer
/// `"cancelled"` and do nothing more.
#[tauri::command(async)]
pub fn install_update(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<String, String> {
    let dir = std::env::temp_dir().join("stl-browser-update");
    let mut last = 0;
    let progress = |received: u64, total: Option<u64>| {
        // an event per half megabyte is plenty for a progress line
        if received - last >= 512 * 1024 || Some(received) == total {
            last = received;
            let _ = app.emit("update-progress", UpdateProgress { received, total });
        }
    };
    let launch = |file: &Path| app.opener().open_path(file.display().to_string(), None::<&str>).map_err(|e| e.to_string());
    match install_update_impl(&state, &dir, |url, dest, cancel| download(url, dest, cancel, progress), launch)? {
        Installed::Launched => {
            app.exit(0);
            Ok("launched".into())
        }
        Installed::Page(url) => {
            app.opener().open_url(&url, None::<&str>).map_err(|e| format!("Could not open {url}: {e}"))?;
            Ok("page".into())
        }
        Installed::Cancelled => Ok("cancelled".into()),
    }
}

/// The releases JSON (the app's only request besides an installer download); the whole request
/// gives up after 10 s.
pub fn fetch_releases(url: &str) -> Result<String, String> {
    let agent: ureq::Agent =
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).user_agent("stl-browser").build().into();
    agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())
}

/// Download `url` to `dest`. There is no total time limit, so a slow link that keeps delivering
/// finishes; a stalled one fails: 15 s to look up the host and 15 s to connect, 30 s for the
/// response headers, and 30 s for any one read of the connection.
fn download(url: &str, dest: &Path, cancel: &AtomicBool, progress: impl FnMut(u64, Option<u64>)) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_resolve(Some(Duration::from_secs(15)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .user_agent("stl-browser")
        .build()
        .into();
    let mut res = agent.get(url).call().map_err(|e| e.to_string())?;
    let total = res.body().content_length();
    let reader = res.body_mut().with_config().limit(u64::MAX).reader();
    save(reader, total, dest, cancel, progress)
}

/// Copy `reader` to `dest` through `dest.part`, checking `cancel` before each chunk. A cancelled
/// (`CANCELLED`), broken or short download leaves neither file.
fn save(
    mut reader: impl Read,
    total: Option<u64>,
    dest: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<(), String> {
    let part = dest.with_file_name(format!("{}.part", dest.file_name().unwrap_or_default().to_string_lossy()));
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut copy = || -> Result<(), String> {
        let mut buf = vec![0; 64 * 1024];
        let mut received = 0u64;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(CANCELLED.into());
            }
            let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            received += n as u64;
            progress(received, total);
        }
        if total.is_some_and(|t| t != received) {
            return Err(format!("download cut short at {received} bytes"));
        }
        Ok(())
    };
    let copied = copy();
    drop(file);
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    let _ = std::fs::remove_file(dest);
    std::fs::rename(&part, dest).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASES: &str = r####"[
      {"tag_name": "v1.8.0-rc1", "html_url": "https://example.test/r/rc", "draft": false, "prerelease": true,
       "body": "### Feat\n\n- not out yet\n", "assets": []},
      {"tag_name": "v1.8.0", "html_url": "https://example.test/r/draft", "draft": true, "prerelease": false,
       "body": "", "assets": []},
      {"tag_name": "v1.7.0", "html_url": "https://example.test/r/1.7.0", "draft": false, "prerelease": false,
       "body": "\n### Feat\n\n- dragon gallery view\n- **deps**: upgrade the widget crate\n\n### Fix\n\n- tiles flicker on scroll\n",
       "assets": [
         {"name": "stl-browser-1.7.0.exe", "browser_download_url": "https://example.test/d/stl-browser-1.7.0.exe"},
         {"name": "stl-browser_1.7.0_x64-setup.exe", "browser_download_url": "https://example.test/d/setup.exe"},
         {"name": "stl-browser_1.7.0_universal.dmg", "browser_download_url": "https://example.test/d/app.dmg"}
       ]},
      {"tag_name": "v1.6.1", "html_url": "https://example.test/r/1.6.1", "draft": false, "prerelease": false,
       "body": "\n### Fix\n\n- goblin names lose their case\n", "assets": [], "extra": {"ignored": true}},
      {"tag_name": "v1.6.0", "html_url": "https://example.test/r/1.6.0", "draft": false, "prerelease": false,
       "body": null, "assets": []},
      {"tag_name": "nightly", "html_url": "https://example.test/r/n", "draft": false, "prerelease": false,
       "body": "", "assets": []}
    ]"####;

    #[test]
    fn versions_parse_and_order() {
        assert_eq!(Version::parse("1.6.0"), Some(Version(1, 6, 0)));
        assert_eq!(Version::parse("v12.0.3"), Some(Version(12, 0, 3)));
        assert_eq!(Version::parse(" v1.2.3 "), Some(Version(1, 2, 3)));
        for bad in ["", "v", "1.6", "1.6.0.1", "1.6.x", "1.6.0-rc1", "nightly", "v-1.0.0"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert!(Version(1, 10, 0) > Version(1, 9, 9));
        assert!(Version(2, 0, 0) > Version(1, 99, 99));
        assert_eq!(Version(1, 6, 0).to_string(), "1.6.0");
    }

    #[test]
    fn releases_skip_drafts_prereleases_and_odd_tags() {
        let r = parse_releases(RELEASES).unwrap();
        let versions: Vec<_> = r.iter().map(|r| r.version.to_string()).collect();
        assert_eq!(versions, ["1.7.0", "1.6.1", "1.6.0"]);
        assert_eq!(r[0].url, "https://example.test/r/1.7.0");
        assert_eq!(r[0].assets.len(), 3);
        assert_eq!(r[0].assets[1], Asset { name: "stl-browser_1.7.0_x64-setup.exe".into(), url: "https://example.test/d/setup.exe".into() });
        // a null body is an empty one
        assert_eq!(r[2].body, "");
    }

    #[test]
    fn releases_come_out_newest_first() {
        let json = r#"[
          {"tag_name": "v1.6.0", "html_url": "a", "draft": false, "prerelease": false, "body": "", "assets": []},
          {"tag_name": "v1.10.0", "html_url": "b", "draft": false, "prerelease": false, "body": "", "assets": []}
        ]"#;
        let r = parse_releases(json).unwrap();
        assert_eq!(r.iter().map(|r| r.version).collect::<Vec<_>>(), [Version(1, 10, 0), Version(1, 6, 0)]);
    }

    #[test]
    fn broken_json_is_an_error() {
        assert!(parse_releases("").is_err());
        assert!(parse_releases("{\"message\": \"API rate limit exceeded\"}").is_err());
        assert!(parse_releases("[{\"tag_name\": 3}]").is_err());
        assert_eq!(parse_releases("[]").unwrap(), []);
    }

    fn item(scope: Option<&str>, text: &str) -> NoteItem {
        NoteItem { scope: scope.map(String::from), text: text.into() }
    }

    #[test]
    fn notes_parse_into_sections() {
        let body = "\n### Feat\n\n- dragon gallery view\n- **deps**: upgrade the widget crate\n\n### Fix\n\n- tiles flicker on scroll\n";
        assert_eq!(
            parse_notes(body),
            [
                Section { title: "Feat".into(), items: vec![item(None, "dragon gallery view"), item(Some("deps"), "upgrade the widget crate")] },
                Section { title: "Fix".into(), items: vec![item(None, "tiles flicker on scroll")] },
            ]
        );
    }

    #[test]
    fn notes_handle_windows_newlines_stars_continuations_and_stray_text() {
        let body = "## v1.7.0 (2026-01-02)\r\n\r\nSome intro.\r\n### BREAKING CHANGE\r\n* **ui**: the old orc layout\r\n  is gone\r\n### Empty\r\n\r\n### Fix\r\n-   spaced  out \r\n- **broken scope with no colon\r\n";
        assert_eq!(
            parse_notes(body),
            [
                Section { title: "BREAKING CHANGE".into(), items: vec![item(Some("ui"), "the old orc layout is gone")] },
                Section { title: "Fix".into(), items: vec![item(None, "spaced  out"), item(None, "**broken scope with no colon")] },
            ]
        );
    }

    #[test]
    fn bullets_before_any_heading_get_a_plain_section() {
        assert_eq!(parse_notes("- one thing\n"), [Section { title: "Changes".into(), items: vec![item(None, "one thing")] }]);
        assert_eq!(parse_notes(""), []);
    }

    #[test]
    fn installers_per_os() {
        let v = Version(1, 7, 0);
        assert_eq!(installer_name(v, "windows").as_deref(), Some("stl-browser_1.7.0_x64-setup.exe"));
        assert_eq!(installer_name(v, "macos").as_deref(), Some("stl-browser_1.7.0_universal.dmg"));
        assert_eq!(installer_name(v, "linux"), None);
    }

    #[test]
    fn pending_lists_every_newer_release_newest_first() {
        let r = parse_releases(RELEASES).unwrap();
        let u = pending("1.6.0", &r, None, "windows").unwrap();
        assert_eq!((u.current.as_str(), u.latest.as_str()), ("1.6.0", "1.7.0"));
        assert_eq!(u.url, "https://example.test/r/1.7.0");
        assert_eq!(u.changes.iter().map(|c| c.version.as_str()).collect::<Vec<_>>(), ["1.7.0", "1.6.1"]);
        assert_eq!(u.changes[1].url, "https://example.test/r/1.6.1");
        assert_eq!(u.changes[1].sections, [Section { title: "Fix".into(), items: vec![item(None, "goblin names lose their case")] }]);
        assert_eq!(u.download.unwrap().url, "https://example.test/d/setup.exe");
        assert_eq!(pending("1.6.0", &r, None, "macos").unwrap().download.unwrap().url, "https://example.test/d/app.dmg");
        assert_eq!(pending("1.6.0", &r, None, "linux").unwrap().download, None);
        // only what is newer than the running version
        let u = pending("1.6.1", &r, None, "windows").unwrap();
        assert_eq!(u.changes.len(), 1);
    }

    #[test]
    fn nothing_pending_when_up_to_date_or_ahead() {
        let r = parse_releases(RELEASES).unwrap();
        assert_eq!(pending("1.7.0", &r, None, "windows"), None);
        assert_eq!(pending("1.9.0", &r, None, "windows"), None);
        assert_eq!(pending("1.6.0", &[], None, "windows"), None);
        assert_eq!(pending("not a version", &r, None, "windows"), None);
    }

    #[test]
    fn a_skipped_version_is_not_offered_but_a_newer_one_is() {
        let r = parse_releases(RELEASES).unwrap();
        assert_eq!(pending("1.6.0", &r, Some("1.7.0"), "windows"), None);
        // skipping an older version doesn't hide the newest
        let u = pending("1.6.0", &r, Some("1.6.1"), "windows").unwrap();
        assert_eq!(u.latest, "1.7.0");
        // a newer release after a skip lists every change since the running version
        let u = pending("1.6.0", &r, Some("garbage"), "windows").unwrap();
        assert_eq!(u.changes.len(), 2);
    }

    #[test]
    fn a_release_without_its_installer_has_no_download() {
        let json = r#"[{"tag_name": "v2.0.0", "html_url": "p", "draft": false, "prerelease": false, "body": "",
          "assets": [{"name": "stl-browser_1.9.0_x64-setup.exe", "browser_download_url": "old"}]}]"#;
        let r = parse_releases(json).unwrap();
        let u = pending("1.0.0", &r, None, "windows").unwrap();
        assert_eq!(u.download, None);
        assert_eq!(u.changes[0].sections, []);
    }

    fn state(dir: &Path) -> AppState {
        AppState::open(dir.to_path_buf()).unwrap()
    }

    fn canned(url: &str) -> Result<String, String> {
        assert_eq!(url, RELEASES_URL);
        Ok(RELEASES.to_string())
    }

    #[test]
    fn check_offers_the_update_and_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let s = state(dir.path());
        let u = check_update_impl(&s, "1.6.0", canned).unwrap();
        assert_eq!(u.latest, "1.7.0");
        assert_eq!(u.download.is_some(), installer_name(Version(1, 7, 0), std::env::consts::OS).is_some());
        assert_eq!(s.update.lock().unwrap().as_ref(), Some(&u));
        assert_eq!(check_update_impl(&s, "1.7.0", canned), None);
        assert_eq!(*s.update.lock().unwrap(), None);
    }

    #[test]
    fn a_failed_check_shows_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let s = state(dir.path());
        assert_eq!(check_update_impl(&s, "1.6.0", |_| Err("offline".into())), None);
        assert_eq!(check_update_impl(&s, "1.6.0", |_| Ok("{\"message\": \"API rate limit exceeded\"}".into())), None);
        assert_eq!(check_update_impl(&s, "1.6.0", |_| Ok("<html>".into())), None);
        assert_eq!(*s.update.lock().unwrap(), None);
    }

    #[test]
    fn the_config_switch_turns_the_check_off() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(stl_index::config::FILE_NAME), "check_for_updates: false\n").unwrap();
        let s = state(dir.path());
        assert!(!s.check_for_updates);
        assert_eq!(check_update_impl(&s, "1.6.0", |_| panic!("no request when the check is off")), None);
    }

    #[test]
    fn skip_stores_the_offered_version_until_a_newer_one() {
        let dir = tempfile::tempdir().unwrap();
        let s = state(dir.path());
        assert!(skip_update_impl(&s).is_err(), "nothing offered yet");
        check_update_impl(&s, "1.6.0", canned).unwrap();
        skip_update_impl(&s).unwrap();
        assert_eq!(stl_index::db::get_setting(&s.db.lock().unwrap(), SKIPPED_KEY).unwrap().as_deref(), Some("1.7.0"));
        assert_eq!(check_update_impl(&s, "1.6.0", canned), None);
        // a newer release than the skipped one is offered again, with every change since 1.6.0
        let newer = RELEASES.replacen(
            "[",
            r#"[{"tag_name": "v1.7.1", "html_url": "https://example.test/r/1.7.1", "draft": false, "prerelease": false, "body": "- fixed elves", "assets": []},"#,
            1,
        );
        let u = check_update_impl(&s, "1.6.0", |_| Ok(newer.clone())).unwrap();
        assert_eq!(u.changes.iter().map(|c| c.version.as_str()).collect::<Vec<_>>(), ["1.7.1", "1.7.0", "1.6.1"]);
    }

    fn offer(s: &AppState, download: Option<Asset>) {
        let mut u = pending("1.6.0", &parse_releases(RELEASES).unwrap(), None, "linux").unwrap();
        u.download = download;
        *s.update.lock().unwrap() = Some(u);
    }

    fn setup() -> Asset {
        Asset { name: "stl-browser_1.7.0_x64-setup.exe".into(), url: "https://example.test/d/setup.exe".into() }
    }

    #[test]
    fn install_downloads_then_launches_the_installer() {
        let dir = tempfile::tempdir().unwrap();
        let s = state(dir.path());
        let into = dir.path().join("updates");
        assert!(install_update_impl(&s, &into, |_, _, _| unreachable!(), |_| unreachable!()).is_err(), "nothing offered");
        offer(&s, Some(setup()));
        let mut launched = None;
        let got = install_update_impl(
            &s,
            &into,
            |url, dest, _| {
                assert_eq!(url, "https://example.test/d/setup.exe");
                std::fs::write(dest, b"installer").map_err(|e| e.to_string())
            },
            |path| {
                launched = Some(path.to_path_buf());
                Ok(())
            },
        );
        assert_eq!(got, Ok(Installed::Launched));
        let path = launched.unwrap();
        assert_eq!(path, into.join("stl-browser_1.7.0_x64-setup.exe"));
        assert_eq!(std::fs::read(path).unwrap(), b"installer");
    }

    #[test]
    fn install_falls_back_to_the_release_page() {
        let dir = tempfile::tempdir().unwrap();
        let s = state(dir.path());
        let page = Ok(Installed::Page("https://example.test/r/1.7.0".into()));
        // no installer for this system: nothing is downloaded
        offer(&s, None);
        assert_eq!(install_update_impl(&s, dir.path(), |_, _, _| unreachable!(), |_| unreachable!()), page);
        offer(&s, Some(setup()));
        assert_eq!(install_update_impl(&s, dir.path(), |_, _, _| Err("offline".into()), |_| unreachable!()), page);
        assert_eq!(install_update_impl(&s, dir.path(), |_, _, _| Ok(()), |_| Err("refused".into())), page);
    }

    #[test]
    fn a_cancelled_install_neither_launches_nor_opens_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let s = state(dir.path());
        offer(&s, Some(setup()));
        // the user cancels while the download runs: it sees the flag and stops
        let got = install_update_impl(
            &s,
            dir.path(),
            |_, _, cancel| {
                cancel_update_impl(&s);
                assert!(cancel.load(Ordering::SeqCst));
                Err(CANCELLED.into())
            },
            |_| unreachable!(),
        );
        assert_eq!(got, Ok(Installed::Cancelled));
        // cancelled just as the download finished: the installer isn't started, and is removed
        let got = install_update_impl(
            &s,
            dir.path(),
            |_, dest, _| {
                std::fs::write(dest, b"installer").unwrap();
                cancel_update_impl(&s);
                Ok(())
            },
            |_| unreachable!(),
        );
        assert_eq!(got, Ok(Installed::Cancelled));
        assert!(!dir.path().join(setup().name).exists());
    }

    #[test]
    fn each_install_starts_uncancelled() {
        let dir = tempfile::tempdir().unwrap();
        let s = state(dir.path());
        offer(&s, Some(setup()));
        cancel_update_impl(&s);
        let got = install_update_impl(
            &s,
            dir.path(),
            |_, _, cancel| {
                assert!(!cancel.load(Ordering::SeqCst), "a cancel from before this install is forgotten");
                Ok(())
            },
            |_| Ok(()),
        );
        assert_eq!(got, Ok(Installed::Launched));
    }

    #[test]
    fn save_writes_through_a_part_file_with_progress() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("setup.exe");
        let data = vec![7u8; 150 * 1024];
        let mut seen = Vec::new();
        save(&data[..], Some(data.len() as u64), &dest, &AtomicBool::new(false), |r, t| seen.push((r, t))).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!dir.path().join("setup.exe.part").exists());
        assert_eq!(seen.last(), Some(&(data.len() as u64, Some(data.len() as u64))));
    }

    #[test]
    fn a_cancelled_or_broken_save_leaves_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("setup.exe");
        let part = dir.path().join("setup.exe.part");
        let data = vec![7u8; 300 * 1024];
        // cancelled after the first chunk
        let cancel = AtomicBool::new(false);
        let got = save(&data[..], Some(data.len() as u64), &dest, &cancel, |_, _| cancel.store(true, Ordering::SeqCst));
        assert_eq!(got, Err(CANCELLED.to_string()));
        assert!(!dest.exists() && !part.exists());
        // cut short
        let got = save(&data[..1000], Some(data.len() as u64), &dest, &AtomicBool::new(false), |_, _| {});
        assert!(got.is_err());
        assert!(!dest.exists() && !part.exists());
        // a read error (a stalled connection timing out)
        struct Stalled;
        impl Read for Stalled {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out"))
            }
        }
        assert!(save(Stalled, None, &dest, &AtomicBool::new(false), |_, _| {}).is_err());
        assert!(!dest.exists() && !part.exists());
    }
}
