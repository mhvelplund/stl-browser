//! Reveal in Explorer / Finder / the file manager: open the OS file manager on the folder that
//! holds an item, with the item selected.
//!
//! An item's real paths look like `D:\x\Pack.rar!Inner/model.zip!folder/body.stl` (`!` at each
//! archive boundary). Windows Explorer can browse inside zips (and, on recent builds, other
//! archive types), so there the deepest path it can parse is tried first, falling back one
//! archive level at a time. Other targets reveal the archive (or file) on disk.
use stl_core::names::{Kind, kind_of};
use stl_core::vtree::NodeId;

use crate::browse::{Target, View, Views};
use crate::export::nodes_for;
use crate::state::AppState;

/// The parts of a real path: the file or archive on disk, then the path inside each archive
/// below it (`D:\x\a.zip!in.zip!d/f.stl` gives three). A `!` that doesn't follow an archive
/// name is part of a folder name. Empty parts (a trailing `!`) are dropped.
fn segments(real: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, _) in real.match_indices('!') {
        let before = &real[start..i];
        let name = before.rsplit(['\\', '/']).next().unwrap_or(before);
        if kind_of(name) == Kind::Archive {
            out.push(before);
            start = i + 1;
        }
    }
    out.push(&real[start..]);
    out.retain(|s| !s.trim_matches(['\\', '/']).is_empty());
    out
}

/// The paths to hand the file manager for `real`, deepest first: the whole path with every
/// archive boundary turned into a folder separator (what Explorer's shell namespace parses),
/// then the same cut back one archive level at a time, ending at the file or archive on disk.
/// A trailing `/` or `!` (a folder inside an archive) is ignored.
pub fn reveal_candidates(real: &str) -> Vec<String> {
    let segs = segments(real);
    let Some((disk, inner)) = segs.split_first() else {
        return Vec::new();
    };
    let sep = if disk.starts_with('/') { '/' } else { '\\' };
    let mut path = disk.trim_end_matches(['\\', '/']).to_string();
    if path.is_empty() {
        path.push(sep);
    }
    let mut out = vec![path.clone()];
    for s in inner {
        path.push(sep);
        path.push_str(&s.trim_matches(['\\', '/']).replace(['\\', '/'], &sep.to_string()));
        out.push(path.clone());
    }
    out.reverse();
    out
}

/// The reveal targets of a node's real paths: one candidate list each, leaving out a path that
/// would open the same place as an earlier one (compared case-insensitively).
pub fn reveal_targets(reals: &[String]) -> Vec<Vec<String>> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for r in reals {
        let c = reveal_candidates(r);
        let Some(first) = c.first() else { continue };
        let key = first.to_lowercase();
        if !seen.contains(&key) {
            seen.push(key);
            out.push(c);
        }
    }
    out
}

/// The real paths of the item `name` in the folder at `path` of `view`: one, or several for a
/// merged folder.
pub fn real_paths(views: &Views, view: View, path: &[String], name: &str) -> Result<Vec<String>, String> {
    let ids: Vec<NodeId> = nodes_for(views, view, &[Target { path: path.to_vec(), name: name.to_string() }])?;
    let id = ids.first().ok_or_else(|| format!("{name} no longer exists"))?;
    let real = &views.get(view).tree.nodes[*id].real;
    if real.iter().all(|r| r.is_empty()) {
        return Err(format!("{name} has no place on disk"));
    }
    Ok(real.clone())
}

/// The label of the menu entry for this OS.
pub fn reveal_label() -> &'static str {
    if cfg!(windows) {
        "Reveal in Explorer"
    } else if cfg!(target_os = "macos") {
        "Reveal in Finder"
    } else {
        "Reveal in File System"
    }
}

/// Open one file-manager window per target (each a candidate list, deepest first). Each runs on
/// its own thread, which COM needs, and the first error is returned after all were tried.
pub fn reveal_all(targets: Vec<Vec<String>>) -> Result<(), String> {
    if targets.is_empty() {
        return Err("nothing to reveal".into());
    }
    let handles: Vec<_> = targets.into_iter().map(|t| std::thread::spawn(move || platform::reveal(&t))).collect();
    let mut first = None;
    for h in handles {
        let r = h.join().unwrap_or_else(|_| Err("internal error".into()));
        if let Err(e) = r {
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(()), Err)
}

#[cfg(windows)]
mod platform {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName};
    use windows::core::HSTRING;

    /// Reveal the first of `candidates` the shell can parse and open.
    pub fn reveal(candidates: &[String]) -> Result<(), String> {
        // S_FALSE (already initialised) is fine too; only a successful call is paired with an uninit
        let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let mut last = String::from("nothing to reveal");
        let mut result = Err(last.clone());
        for c in candidates {
            match reveal_one(c) {
                Ok(()) => {
                    result = Ok(());
                    break;
                }
                Err(e) => {
                    last = format!("{c}: {e}");
                    result = Err(last.clone());
                }
            }
        }
        if init.is_ok() {
            unsafe { CoUninitialize() };
        }
        result
    }

    fn reveal_one(path: &str) -> Result<(), String> {
        unsafe {
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(path), None, &mut pidl, 0, None).map_err(|e| e.message())?;
            let r = SHOpenFolderAndSelectItems(pidl, None, 0).map_err(|e| e.message());
            CoTaskMemFree(Some(pidl as *const _));
            r
        }
    }
}

#[cfg(not(windows))]
mod platform {
    /// Reveal the file or archive on disk (the last candidate); a file manager can't go inside
    /// archives.
    pub fn reveal(candidates: &[String]) -> Result<(), String> {
        let disk = candidates.last().ok_or("nothing to reveal")?;
        if !std::path::Path::new(disk).exists() {
            return Err(format!("{disk} no longer exists"));
        }
        tauri_plugin_opener::reveal_item_in_dir(disk).map_err(|e| e.to_string())
    }
}

/// Reveal the item `name` (in the folder at `path` of `view`) in the OS file manager: one window
/// per real path of the item.
#[tauri::command(async)]
pub fn reveal(state: tauri::State<'_, AppState>, view: View, path: Vec<String>, name: String) -> Result<(), String> {
    let reals = real_paths(&*state.views()?, view, &path, &name)?;
    #[cfg(not(windows))]
    let targets = {
        // the same file on disk may be behind several paths inside archives: one window each is noise
        let mut seen = Vec::new();
        reveal_targets(&reals)
            .into_iter()
            .filter(|t| {
                let k = t.last().map(|d| d.to_lowercase());
                let new = !seen.contains(&k);
                seen.push(k);
                new
            })
            .collect()
    };
    #[cfg(windows)]
    let targets = reveal_targets(&reals);
    reveal_all(targets)
}

/// The text of the Reveal menu entry on this OS.
#[tauri::command]
pub fn reveal_menu_label() -> &'static str {
    reveal_label()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::library;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_loose_file_has_one_candidate() {
        assert_eq!(reveal_candidates(r"D:\x\Coll\a.stl"), v(&[r"D:\x\Coll\a.stl"]));
    }

    #[test]
    fn a_file_in_an_archive_goes_deepest_first() {
        assert_eq!(reveal_candidates(r"D:\x\a.zip!dir/b.stl"), v(&[r"D:\x\a.zip\dir\b.stl", r"D:\x\a.zip"]));
        assert_eq!(reveal_candidates(r"D:\x\a.zip!b.stl"), v(&[r"D:\x\a.zip\b.stl", r"D:\x\a.zip"]));
    }

    #[test]
    fn nested_archives_fall_back_one_level_at_a_time() {
        assert_eq!(
            reveal_candidates(r"D:\x\Pack.rar!Inner/model.zip!folder/body.stl"),
            v(&[r"D:\x\Pack.rar\Inner\model.zip\folder\body.stl", r"D:\x\Pack.rar\Inner\model.zip", r"D:\x\Pack.rar"])
        );
    }

    #[test]
    fn a_folder_in_an_archive_ignores_the_trailing_separator() {
        assert_eq!(reveal_candidates(r"D:\x\a.zip!dir/sub/"), v(&[r"D:\x\a.zip\dir\sub", r"D:\x\a.zip"]));
        assert_eq!(reveal_candidates(r"D:\x\a.zip!dir/in.zip!"), v(&[r"D:\x\a.zip\dir\in.zip", r"D:\x\a.zip"]));
        assert_eq!(reveal_candidates(r"D:\x\a.zip!"), v(&[r"D:\x\a.zip"]));
        assert_eq!(reveal_candidates(r"D:\x\Coll\"), v(&[r"D:\x\Coll"]));
    }

    #[test]
    fn a_bang_in_a_folder_name_is_not_a_boundary() {
        assert_eq!(reveal_candidates(r"D:\x\Wow! Pack\a.stl"), v(&[r"D:\x\Wow! Pack\a.stl"]));
        assert_eq!(reveal_candidates(r"D:\x\Wow! Pack\a.zip!b.stl"), v(&[r"D:\x\Wow! Pack\a.zip\b.stl", r"D:\x\Wow! Pack\a.zip"]));
        assert_eq!(reveal_candidates(r"D:\x\a.zip!Hi! there/b.stl"), v(&[r"D:\x\a.zip\Hi! there\b.stl", r"D:\x\a.zip"]));
    }

    #[test]
    fn unix_paths_keep_their_separator() {
        assert_eq!(reveal_candidates("/x/Coll/a.stl"), v(&["/x/Coll/a.stl"]));
        assert_eq!(reveal_candidates("/x/a.zip!in.zip!d/b.stl"), v(&["/x/a.zip/in.zip/d/b.stl", "/x/a.zip/in.zip", "/x/a.zip"]));
    }

    #[test]
    fn nothing_to_reveal_without_a_path() {
        assert!(reveal_candidates("").is_empty());
        assert!(reveal_targets(&v(&[""])).is_empty());
    }

    #[test]
    fn identical_targets_are_opened_once() {
        let t = reveal_targets(&v(&[r"D:\x\Coll", r"d:\X\coll\", r"D:\x\Other", r"D:\x\a.zip!d/f.stl", r"D:\x\a.zip!d\f.stl"]));
        let firsts: Vec<_> = t.iter().map(|c| c[0].as_str()).collect();
        assert_eq!(firsts, [r"D:\x\Coll", r"D:\x\Other", r"D:\x\a.zip\d\f.stl"]);
    }

    #[test]
    fn real_paths_of_a_file_and_stale_names() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let views = state.views().unwrap();
        let p = v(&["vol", "coll", "orc"]);
        let r = real_paths(&views, View::Files, &p, "orc.stl").unwrap();
        assert_eq!(r.len(), 1);
        assert!(r[0].replace('\\', "/").ends_with("lib/Vol/Coll/Orc/orc.stl"), "{r:?}");
        let r = real_paths(&views, View::Files, &v(&["vol", "coll"]), "Orc").unwrap();
        assert!(r[0].replace('\\', "/").ends_with("lib/Vol/Coll/Orc"), "{r:?}");
        assert!(real_paths(&views, View::Files, &p, "gone.stl").is_err());
        assert!(real_paths(&views, View::Files, &v(&["vol", "nope"]), "orc.stl").is_err());
    }

    #[test]
    fn a_virtual_model_node_has_a_real_path() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let views = state.views().unwrap();
        let r = real_paths(&views, View::Models, &v(&["vol", "coll"]), "orc").unwrap();
        assert!(r.iter().all(|p| !p.is_empty()));
        assert!(!reveal_targets(&r).is_empty());
    }

    /// Manual check against the real shell (opens Explorer windows): a file, a folder and a
    /// nested archive member inside a temp zip. Run with
    /// `cargo test -p app --lib reveal_in_a_zip -- --ignored --nocapture`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn reveal_in_a_zip() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap().keep();
        let opts = zip::write::SimpleFileOptions::default();
        let mut inner = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        inner.start_file("deep/d.stl", opts).unwrap();
        inner.write_all(b"d").unwrap();
        let inner = inner.finish().unwrap().into_inner();
        let mut w = zip::ZipWriter::new(std::fs::File::create(dir.join("a.zip")).unwrap());
        w.add_directory("folder/", opts).unwrap();
        w.start_file("folder/body.stl", opts).unwrap();
        w.write_all(b"b").unwrap();
        w.start_file("folder/inner.zip", opts).unwrap();
        w.write_all(&inner).unwrap();
        w.finish().unwrap();
        let base = dir.join("a.zip").display().to_string();
        for real in [format!("{base}!folder/body.stl"), format!("{base}!folder/"), format!("{base}!folder/inner.zip!deep/d.stl"), format!("{base}!nope/x.stl")] {
            let c = reveal_candidates(&real);
            println!("{real}\n  candidates: {c:?}");
            for cand in &c {
                println!("  {cand}: {:?}", platform::reveal(std::slice::from_ref(cand)));
            }
            println!("  reveal: {:?}", platform::reveal(&c));
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }

    #[test]
    fn the_label_follows_the_os() {
        let l = reveal_label();
        assert!(l.starts_with("Reveal in "), "{l}");
    }
}
