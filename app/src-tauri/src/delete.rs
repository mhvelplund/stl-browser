//! Delete: files, folders and archives on disk go to the recycle bin (the Trash on macOS); files
//! and folders inside ZIP and 7Z archives (nested ones too) are removed by rewriting the archive,
//! whose original goes to the bin. Everything is planned and checked before anything is touched,
//! and a scoped index run brings the views up to date afterwards.
use std::path::{Path, PathBuf};

use serde::Serialize;
use stl_core::names;
use stl_core::vtree::{NodeId, NodeKind, Tree};
use stl_scan::rewrite::{Edit, can_rewrite, replace_archive};

use crate::browse::{Target, Views, segments};
use crate::export::{INDEX_BUSY, nodes_for};
use crate::state::{AppState, IndexGuard};

pub const EXTRACT_RUNNING: &str = "an extraction is running; try again when it is done";

/// One item the user chose, with the real paths that will be deleted for it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeleteItem {
    pub name: String,
    pub real: Vec<String>,
}

/// What the confirmation shows.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeletePlan {
    pub items: Vec<DeleteItem>,
    /// Bytes: files and archives on disk as they are on disk (a folder summed), members of
    /// archives by their unpacked size.
    pub size: u64,
    /// Every archive that will be rewritten (real paths, each level of a nested one).
    pub archives: Vec<String>,
    /// Merged folders that stand for several folders on disk.
    pub merged: Vec<Merged>,
    /// Where deleted things go ("Recycle Bin", "Trash"); `None` where they are deleted for good.
    pub bin: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Merged {
    pub name: String,
    pub folders: usize,
}

/// The result of a delete.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeleteDone {
    /// The items the user chose.
    pub items: usize,
    /// Real paths deleted, out of `total`.
    pub deleted: usize,
    pub total: usize,
    /// One message per real path or archive that failed.
    pub errors: Vec<String>,
}

/// A checked delete, ready to run.
#[derive(Debug)]
pub struct Planned {
    pub plan: DeletePlan,
    /// Files, folders and whole archives on disk.
    pub disk: Vec<PathBuf>,
    /// Archives on disk to rewrite, with what goes.
    pub archives: Vec<(PathBuf, Edit)>,
}

/// What a real path means for a delete.
#[derive(Debug, PartialEq)]
pub enum Action {
    /// A file, folder or whole archive on disk.
    Disk(String),
    /// Members of the archive on disk: the path inside each level, outermost first.
    Member { archive: String, inner: Vec<String> },
}

/// Classify one real path. Anything inside a RAR, or inside an archive format that can't be
/// rewritten, is refused, naming `name` and the archive.
pub fn classify(real: &str, name: &str) -> Result<Action, String> {
    let segs = segments(real);
    let Some((disk, inner)) = segs.split_first() else {
        return Err(format!("{name} has no place on disk"));
    };
    let disk = trim_folder(disk);
    if inner.is_empty() {
        return Ok(Action::Disk(disk.to_string()));
    }
    // every archive that holds the target: the one on disk and the nested ones above the last part
    let containers = std::iter::once(disk).chain(inner[..inner.len() - 1].iter().map(|s| trim_folder(s)));
    for c in containers {
        let file = c.rsplit(['\\', '/']).next().unwrap_or(c);
        let ext = names::ext(file);
        if ext == ".rar" {
            return Err(format!("{name} is inside the RAR archive {file}: files inside RAR archives can't be deleted"));
        }
        if !can_rewrite(&ext) {
            return Err(format!("{name} is inside {file}: files inside this kind of archive can't be deleted"));
        }
    }
    Ok(Action::Member { archive: disk.to_string(), inner: inner.iter().map(|s| trim_folder(s).to_string()).collect() })
}

fn trim_folder(s: &str) -> &str {
    let t = s.trim_end_matches(['\\', '/']);
    // keep a drive or file-system root (`D:\`, `/`) whole
    if t.is_empty() || t.ends_with(':') { s } else { t }
}

/// A real path to compare: the part on disk ignores case (as Windows and macOS do), member
/// names inside archives don't (`Orc/` and `orc/` are two folders in a zip).
fn compare_key(s: &str) -> String {
    let s = trim_folder(s);
    let d = crate::browse::disk_part(s);
    format!("{}{}", d.to_lowercase(), &s[d.len()..])
}

/// Real paths without repeats and without a path that lies inside another one, in their first
/// order (see `compare_key`).
pub fn dedupe(reals: &[String]) -> Vec<String> {
    let key = |s: &str| compare_key(s);
    let mut out: Vec<String> = Vec::new();
    for r in reals {
        let k = key(r);
        if k.is_empty() || out.iter().any(|o| key(o) == k) {
            continue;
        }
        out.push(r.clone());
    }
    let keys: Vec<String> = out.iter().map(|o| key(o)).collect();
    out.into_iter()
        .zip(keys.iter())
        .filter(|(_, k)| !keys.iter().any(|o| o != *k && inside(k, o)))
        .map(|(r, _)| r)
        .collect()
}

/// Whether the compare key `k` lies inside `o`: below a folder, or in an archive (a `!` counts
/// only after an archive name, as in `segments`; elsewhere it is part of a name).
fn inside(k: &str, o: &str) -> bool {
    let Some(rest) = k.strip_prefix(o) else { return false };
    rest.starts_with(['\\', '/']) || (rest.starts_with('!') && names::kind_of(names::basename(o)) == names::Kind::Archive)
}

/// The size of a file, or of everything in a folder, on disk (0 when unreadable).
fn disk_size(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if !m.is_dir() {
        return m.len();
    }
    let mut total = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            match e.metadata() {
                Ok(m) if m.is_dir() && !e.file_type().is_ok_and(|t| t.is_symlink()) => stack.push(e.path()),
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total
}

/// Whether the path on disk `path` is `dir` or lies below it, ignoring case and the kind of
/// separator (as roots are compared when they are added).
fn holds(dir: &str, path: &str) -> bool {
    let key = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let (d, p) = (key(dir), key(path));
    p == d || p.starts_with(&format!("{d}\\"))
}

/// The paths of the folders added to the library.
fn root_paths(state: &AppState) -> Result<Vec<String>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let mut st = conn.prepare("SELECT path FROM roots").map_err(|e| e.to_string())?;
    let rows = st.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

/// The other volumes of a multi-part RAR whose first volume is `p`, in volume order: the
/// files beside it with the same name and `.partN.rar` (any padding and case). Discovery skips
/// them, so they go with the first one.
fn rar_volumes(p: &Path) -> Vec<PathBuf> {
    let Some(name) = p.file_name().map(|n| n.to_string_lossy()) else { return vec![] };
    let Some((base, 1)) = names::rar_volume(&name) else { return vec![] };
    let base = base.to_lowercase();
    let Some(Ok(rd)) = p.parent().map(std::fs::read_dir) else { return vec![] };
    let mut out: Vec<(u32, PathBuf)> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            match names::rar_volume(&n) {
                Some((b, v)) if v != 1 && b.to_lowercase() == base => Some((v, e.path())),
                _ => None,
            }
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, p)| p).collect()
}

/// The indexed sizes of the files at or below `id`.
fn tree_size(t: &Tree, id: NodeId) -> u64 {
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![id];
    let mut total = 0;
    while let Some(n) = stack.pop() {
        if !seen.insert(n) {
            continue;
        }
        let node = &t.nodes[n];
        total += node.info.size.unwrap_or(0);
        stack.extend(node.children.iter().copied());
    }
    total
}

/// The real paths of every archive level `edit` rewrites below `base`, outermost first.
fn rewritten(base: &str, edit: &Edit, out: &mut Vec<String>) {
    out.push(base.to_string());
    for (k, sub) in &edit.nested {
        rewritten(&format!("{base}!{k}"), sub, out);
    }
}

/// Plan the delete of `targets`: resolve them, split their real paths and refuse anything that
/// can't be done, before anything is touched. `roots` are the folders added to the library: a
/// folder that is one or holds one is refused (an inner root also shows as a folder).
pub fn build(views: &Views, roots: &[String], targets: &[Target]) -> Result<Planned, String> {
    if targets.is_empty() {
        return Err("nothing to delete".into());
    }
    let t = &views.files.tree;
    let ids = nodes_for(views, targets)?;
    let mut items = Vec::new();
    let mut merged = Vec::new();
    let mut all: Vec<String> = Vec::new();
    // which item (node and place in `items`) each real path belongs to, for its name in a
    // refusal, its size and the RAR volumes that go with it
    let mut owner: Vec<(String, NodeId, usize)> = Vec::new();
    for &id in &ids {
        let node = &t.nodes[id];
        if matches!(node.kind, NodeKind::Root | NodeKind::Volume) {
            return Err(format!("{} is a folder added to the library; it can't be deleted here", node.name));
        }
        let real = dedupe(&node.real);
        if real.is_empty() {
            return Err(format!("{} has no place on disk", node.name));
        }
        if real.len() > 1 {
            merged.push(Merged { name: node.name.clone(), folders: real.len() });
        }
        for r in &real {
            owner.push((r.clone(), id, items.len()));
        }
        all.extend(real.iter().cloned());
        items.push(DeleteItem { name: node.name.clone(), real });
    }
    let kept = dedupe(&all);
    let mut disk: Vec<PathBuf> = Vec::new();
    let mut archives: Vec<(PathBuf, Edit)> = Vec::new();
    let mut size = 0;
    let mut sized: Vec<NodeId> = Vec::new();
    for r in &kept {
        let (id, item) = owner.iter().find(|(o, ..)| o == r).map(|(_, id, i)| (*id, *i)).unwrap_or((0, 0));
        let name = &t.nodes[id].name;
        match classify(r, name)? {
            Action::Disk(p) => {
                if let Some(root) = roots.iter().find(|root| holds(&p, root)) {
                    return Err(if holds(root, &p) {
                        format!("{name} is a folder added to the library; it can't be deleted here")
                    } else {
                        format!("{name} holds {root}, a folder added to the library; it can't be deleted here")
                    });
                }
                let p = PathBuf::from(p);
                if std::fs::symlink_metadata(&p).is_err() {
                    return Err(format!("{} no longer exists; rescan the folder", p.display()));
                }
                size += disk_size(&p);
                disk.push(p.clone());
                for v in rar_volumes(&p) {
                    size += disk_size(&v);
                    items[item].real.push(v.display().to_string());
                    disk.push(v);
                }
            }
            Action::Member { archive, inner } => {
                let p = PathBuf::from(&archive);
                if !p.is_file() {
                    return Err(format!("{archive} no longer exists; rescan the folder"));
                }
                if !sized.contains(&id) {
                    sized.push(id);
                    size += tree_size(t, id);
                }
                match archives.iter_mut().find(|(a, _)| a.as_os_str().eq_ignore_ascii_case(p.as_os_str())) {
                    Some((_, e)) => e.add(&inner),
                    None => {
                        let mut e = Edit::default();
                        e.add(&inner);
                        archives.push((p, e));
                    }
                }
            }
        }
    }
    let mut shown = Vec::new();
    for (p, e) in &archives {
        rewritten(&p.display().to_string(), e, &mut shown);
    }
    Ok(Planned { plan: DeletePlan { items, size, archives: shown, merged, bin: bin_name() }, disk, archives })
}

/// Refused while an index run or an extraction is busy.
fn not_busy(state: &AppState) -> Result<(), String> {
    if state.is_indexing() {
        return Err(INDEX_BUSY.into());
    }
    if state.is_extracting() {
        return Err(EXTRACT_RUNNING.into());
    }
    Ok(())
}

/// What the confirmation shows for `targets`, or why they can't be deleted.
pub fn delete_plan_impl(state: &AppState, targets: &[Target]) -> Result<DeletePlan, String> {
    not_busy(state)?;
    Ok(build(&*state.views()?, &root_paths(state)?, targets)?.plan)
}

/// Run a planned delete: disk items to `bin`, archives rewritten (their originals to `bin`).
/// A failure is reported and the rest still runs; each archive is all or nothing. A panic (an
/// archive parser's, say) fails only the disk item or archive it happened in.
pub fn execute(p: &Planned, bin: &mut dyn FnMut(&Path) -> Result<(), String>) -> DeleteDone {
    let mut done = DeleteDone { items: p.plan.items.len(), ..Default::default() };
    for d in &p.disk {
        done.total += 1;
        match caught(|| bin(d)) {
            Some(Ok(())) => done.deleted += 1,
            Some(Err(e)) => done.errors.push(format!("{}: {e}", d.display())),
            None => done.errors.push(format!("{}: {INTERNAL}", d.display())),
        }
    }
    for (a, edit) in &p.archives {
        let n = edit.len();
        done.total += n;
        match caught(|| replace_archive(a, edit, p.plan.bin, bin)) {
            Some(Ok(())) => done.deleted += n,
            // replace_archive's own errors name the archive
            Some(Err(e)) => done.errors.push(e),
            None => done.errors.push(format!("{}: {INTERNAL}", a.display())),
        }
    }
    done
}

const INTERNAL: &str = "internal error";

/// Run `f`; `None` when it panicked.
fn caught<T>(f: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()
}

/// What to rescan after a delete: the folders that held deleted disk items and the rewritten
/// archives, none inside another.
pub fn rescan_scope(p: &Planned) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = p.disk.iter().map(|d| d.parent().map(Path::to_path_buf).unwrap_or_else(|| d.clone())).collect();
    paths.extend(p.archives.iter().map(|(a, _)| a.clone()));
    let reals: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    dedupe(&reals).into_iter().map(PathBuf::from).collect()
}

/// Claim the index, plan `targets` again and run the delete. The guard and the rescan scope are
/// handed back for the index run that follows.
pub fn delete_items_impl(
    state: &AppState,
    targets: &[Target],
    bin: &mut dyn FnMut(&Path) -> Result<(), String>,
) -> Result<(DeleteDone, IndexGuard, Vec<PathBuf>), String> {
    if state.is_extracting() {
        return Err(EXTRACT_RUNNING.into());
    }
    let guard = state.try_begin_index().ok_or(INDEX_BUSY)?;
    let planned = build(&*state.views()?, &root_paths(state)?, targets)?;
    // a panic is caught per item inside
    let done = execute(&planned, bin);
    Ok((done, guard, rescan_scope(&planned)))
}

/// Where `to_bin` puts things, as the OS calls it.
pub fn bin_name() -> Option<&'static str> {
    if cfg!(windows) {
        Some("Recycle Bin")
    } else if cfg!(target_os = "macos") {
        Some("Trash")
    } else {
        None
    }
}

/// Move a file or folder to the recycle bin (Windows) or the Trash (macOS); other targets
/// delete it for good.
#[cfg(windows)]
pub fn to_bin(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW,
        SHFileOperationW,
    };
    // a list of paths, each NUL-terminated, ending with an empty one
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    from.extend([0, 0]);
    // FOF_WANTNUKEWARNING: where there is no recycle bin (a network share), Windows asks before
    // deleting for good instead of doing it silently
    let flags = FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOF_SILENT.0 | FOF_WANTNUKEWARNING.0;
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(from.as_ptr()),
        fFlags: flags as u16,
        ..Default::default()
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r != 0 {
        return Err(format!("could not move it to the recycle bin (error {r:#x})"));
    }
    if op.fAnyOperationsAborted.as_bool() {
        return Err("moving it to the recycle bin was cancelled".into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn to_bin(path: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSURL};
    let url = NSURL::from_file_path(path).ok_or("not a file path")?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| format!("could not move it to the Trash: {}", e.localizedDescription()))
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn to_bin(path: &Path) -> Result<(), String> {
    let r = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    r.map_err(|e| e.to_string())
}

/// What the confirmation shows for `targets`; an error says why they can't be deleted.
#[tauri::command(async)]
pub fn delete_plan(state: tauri::State<'_, AppState>, targets: Vec<Target>) -> Result<DeletePlan, String> {
    delete_plan_impl(&state, &targets)
}

/// Delete `targets` (after the user confirmed), then rescan what changed in the background
/// (`index-progress`, `index-done`).
#[tauri::command(async)]
pub fn delete_items(app: tauri::AppHandle, state: tauri::State<'_, AppState>, targets: Vec<Target>) -> Result<DeleteDone, String> {
    let (done, guard, scope) = delete_items_impl(&state, &targets, &mut to_bin)?;
    crate::indexer::start_index_with(app, guard, Some(scope));
    Ok(done)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::testutil::{library, library_of, zip};

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    fn tg(path: &[&str], name: &str) -> Target {
        Target { path: v(path), name: name.into() }
    }

    /// A disk path written Windows-style (`D:\x\a.stl`), as this OS spells it (`/D/x/a.stl`
    /// elsewhere), so `Path::parent` splits it.
    fn native(p: &str) -> PathBuf {
        if cfg!(windows) { PathBuf::from(p) } else { PathBuf::from(format!("/{}", p.replace(':', "").replace('\\', "/"))) }
    }

    /// A recycle bin that moves things into `bin/` under a fresh number.
    fn fake_bin(bin: PathBuf) -> impl FnMut(&Path) -> Result<(), String> {
        let mut n = 0;
        move |p: &Path| {
            n += 1;
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::rename(p, bin.join(format!("{n}-{}", p.file_name().unwrap().to_string_lossy()))).map_err(|e| e.to_string())
        }
    }

    /// Delete, then run the scoped index the command would start, and install its views.
    fn delete(state: &AppState, targets: &[Target], bin: &Path) -> DeleteDone {
        let (done, guard, scope) = delete_items_impl(state, targets, &mut fake_bin(bin.to_path_buf())).unwrap();
        drop(guard);
        let (r, views) = crate::indexer::run_index(&state.db_path(), Some(&scope), &AtomicBool::new(false), &mut |_| {});
        assert!(r.ok, "{:?}", r.error);
        state.set_views(views.unwrap());
        done
    }

    fn names(state: &AppState, path: &[&str]) -> Vec<String> {
        let l = crate::commands::list_folder_impl(state, v(path), true).unwrap();
        l.items.into_iter().map(|i| i.name).collect()
    }

    #[test]
    fn classify_splits_disk_and_archive_paths() {
        assert_eq!(classify(r"D:\x\Coll\a.stl", "a.stl"), Ok(Action::Disk(r"D:\x\Coll\a.stl".into())));
        assert_eq!(classify(r"D:\x\Coll\Kit.rar", "kit"), Ok(Action::Disk(r"D:\x\Coll\Kit.rar".into())));
        assert_eq!(classify(r"D:\x\Coll\", "coll"), Ok(Action::Disk(r"D:\x\Coll".into())));
        assert_eq!(
            classify(r"D:\x\Kit.zip!Inner Folder/Kit_2.7z!a/b.stl", "b.stl"),
            Ok(Action::Member { archive: r"D:\x\Kit.zip".into(), inner: v(&["Inner Folder/Kit_2.7z", "a/b.stl"]) })
        );
        assert_eq!(
            classify(r"D:\x\Kit.zip!Inner/", "inner"),
            Ok(Action::Member { archive: r"D:\x\Kit.zip".into(), inner: v(&["Inner"]) })
        );
        // a RAR nested in a zip is a member of that zip
        assert_eq!(
            classify(r"D:\x\Kit.zip!sub/Pack.rar", "pack"),
            Ok(Action::Member { archive: r"D:\x\Kit.zip".into(), inner: v(&["sub/Pack.rar"]) })
        );
        assert_eq!(classify("/x/Kit.7z!a.stl", "a.stl"), Ok(Action::Member { archive: "/x/Kit.7z".into(), inner: v(&["a.stl"]) }));
    }

    #[test]
    fn anything_inside_a_rar_is_refused_naming_the_item_and_the_rar() {
        for real in [r"D:\x\Pack.rar!a.stl", r"D:\x\Pack.rar!in.zip!a.stl", r"D:\x\a.zip!Pack.rar!b.stl", r"D:\x\a.zip!in.7z!Pack.RAR!c/"] {
            let e = classify(real, "thing").unwrap_err();
            assert!(e.contains("thing") && e.to_lowercase().contains("pack.rar"), "{real}: {e}");
        }
    }

    #[test]
    fn dedupe_drops_repeats_and_paths_inside_others() {
        let r = dedupe(&v(&[r"D:\x\Coll\Orc", r"d:\x\coll\orc\", r"D:\x\Coll\Orc\a.stl", r"D:\x\Coll\Orcs", r"D:\x\k.zip!a", r"D:\x\k.zip"]));
        assert_eq!(r, v(&[r"D:\x\Coll\Orc", r"D:\x\Coll\Orcs", r"D:\x\k.zip"]));
        // inside an archive the case counts
        let r = dedupe(&v(&[r"D:\x\K.zip!Orc", r"d:\x\k.zip!orc", r"D:\x\k.ZIP!Orc/a.stl"]));
        assert_eq!(r, v(&[r"D:\x\K.zip!Orc", r"d:\x\k.zip!orc"]));
        assert_eq!(dedupe(&v(&["", r"D:\a"])), v(&[r"D:\a"]));
    }

    #[test]
    fn dedupe_treats_a_bang_as_a_boundary_only_after_an_archive() {
        // sibling folders on disk, one with a `!` in its name
        let r = dedupe(&v(&[r"D:\x\Grove", r"D:\x\Grove!extra"]));
        assert_eq!(r, v(&[r"D:\x\Grove", r"D:\x\Grove!extra"]));
        // and a folder inside an archive named like that
        let r = dedupe(&v(&[r"D:\x\k.zip!Grove", r"D:\x\k.zip!Grove!extra"]));
        assert_eq!(r, v(&[r"D:\x\k.zip!Grove", r"D:\x\k.zip!Grove!extra"]));
        // after an archive (on disk or nested) the `!` is a boundary
        let r = dedupe(&v(&[r"D:\x\k.zip!in.7z!a.stl", r"D:\x\k.zip!in.7z", r"D:\x\Kit.ZIP!b.stl", r"D:\x\kit.zip"]));
        assert_eq!(r, v(&[r"D:\x\k.zip!in.7z", r"D:\x\kit.zip"]));
    }

    #[test]
    fn the_scope_keeps_a_sibling_folder_with_a_bang() {
        let p = Planned {
            plan: DeletePlan { items: vec![], size: 0, archives: vec![], merged: vec![], bin: None },
            disk: vec![native(r"D:\x\Grove\a.stl"), native(r"D:\x\Grove!extra\b.stl")],
            archives: vec![],
        };
        assert_eq!(rescan_scope(&p), [native(r"D:\x\Grove"), native(r"D:\x\Grove!extra")]);
    }

    #[test]
    fn plan_of_files_and_folders_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let p = delete_plan_impl(&state, &[tg(&["vol", "coll"], "orc"), tg(&["vol", "coll", "elf"], "elf.stl")]).unwrap();
        let names: Vec<_> = p.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["orc", "elf.stl"]);
        assert!(p.items[0].real[0].replace('\\', "/").ends_with("lib/Vol/Coll/Orc"), "{:?}", p.items[0].real);
        // orc.stl + notes.txt + the PNG, and elf.stl
        assert_eq!(p.size, 1 + 1 + crate::testutil::TINY_PNG.len() as u64 + 1);
        assert!(p.archives.is_empty() && p.merged.is_empty());
    }

    #[test]
    fn the_plan_is_refused_while_busy_or_for_a_volume() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let t = [tg(&["vol", "coll", "orc"], "orc.stl")];
        let g = state.try_begin_index().unwrap();
        assert_eq!(delete_plan_impl(&state, &t).unwrap_err(), INDEX_BUSY);
        assert_eq!(delete_items_impl(&state, &t, &mut |_: &Path| Ok(())).err().map(|e| e.to_string()), Some(INDEX_BUSY.to_string()));
        drop(g);
        let x = state.try_begin_extract().unwrap();
        assert_eq!(delete_plan_impl(&state, &t).unwrap_err(), EXTRACT_RUNNING);
        assert!(delete_items_impl(&state, &t, &mut |_: &Path| Ok(())).is_err());
        drop(x);
        let e = delete_plan_impl(&state, &[tg(&[], "vol")]).unwrap_err();
        assert!(e.contains("added to the library"), "{e}");
        assert!(delete_plan_impl(&state, &[]).is_err());
        assert!(delete_plan_impl(&state, &[tg(&["vol", "coll"], "gone")]).is_err());
        assert!(dir.path().join("lib/Vol/Coll/Orc/orc.stl").exists());
    }

    #[test]
    fn deleting_files_and_folders_on_disk_then_rescanning() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let bin = dir.path().join("bin");
        // search-style targets from two folders
        let done = delete(&state, &[tg(&["vol", "coll", "orc"], "orc.stl"), tg(&["vol", "coll"], "elf")], &bin);
        assert_eq!(done, DeleteDone { items: 2, deleted: 2, total: 2, errors: vec![] });
        assert!(!dir.path().join("lib/Vol/Coll/Orc/orc.stl").exists());
        assert!(!dir.path().join("lib/Vol/Coll/Elf").exists());
        assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 2);
        assert_eq!(names(&state, &["vol", "coll"]), ["orc"]);
        assert_eq!(names(&state, &["vol", "coll", "orc"]), ["notes.txt", "orc.jpg"]);
    }

    #[test]
    fn a_failing_bin_is_reported_and_the_rest_still_goes() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let t = [tg(&["vol", "coll", "orc"], "orc.stl"), tg(&["vol", "coll", "orc"], "notes.txt")];
        let (done, _g, _) = delete_items_impl(&state, &t, &mut |p: &Path| {
            if p.ends_with("orc.stl") { Err("locked by another app".into()) } else { std::fs::remove_file(p).map_err(|e| e.to_string()) }
        })
        .unwrap();
        assert_eq!((done.deleted, done.total), (1, 2));
        assert!(done.errors[0].contains("locked by another app"), "{:?}", done.errors);
        assert!(dir.path().join("lib/Vol/Coll/Orc/orc.stl").exists());
    }

    #[test]
    fn a_panic_fails_only_its_own_item() {
        let dir = tempfile::tempdir().unwrap();
        let kit = zip(&[("a.stl", b"a"), ("b.stl", b"b")]);
        let other = zip(&[("c.stl", b"c"), ("d.stl", b"d")]);
        let state = library_of(dir.path(), &[("Coll/Kit.zip", &kit), ("Coll/Other.zip", &other), ("Coll/x.stl", b"x"), ("Coll/y.stl", b"y")]);
        let t = [tg(&["vol", "coll"], "x.stl"), tg(&["vol", "coll"], "y.stl"), tg(&["vol", "coll", "kit"], "a.stl"), tg(&["vol", "coll", "other"], "c.stl")];
        let (done, _g, _) = delete_items_impl(&state, &t, &mut |p: &Path| {
            let n = p.file_name().unwrap().to_string_lossy().into_owned();
            if n == "x.stl" || n == "Kit.zip" {
                panic!("bin blew up on {n}");
            }
            std::fs::remove_file(p).map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!((done.items, done.deleted, done.total), (4, 2, 4), "{:?}", done.errors);
        assert_eq!(done.errors.len(), 2, "{:?}", done.errors);
        assert!(done.errors[0].contains("x.stl") && done.errors[1].contains("Kit.zip"), "{:?}", done.errors);
        let coll = dir.path().join("lib/Vol/Coll");
        assert!(coll.join("x.stl").exists() && !coll.join("y.stl").exists());
        assert_eq!(std::fs::read(coll.join("Kit.zip")).unwrap(), kit);
        let rewritten = zip::ZipArchive::new(std::fs::File::open(coll.join("Other.zip")).unwrap()).unwrap();
        assert_eq!(rewritten.file_names().map(|n| n.unwrap().into_owned()).collect::<Vec<_>>(), ["d.stl"]);
        // no temp copy is left beside the archives
        let mut left: Vec<String> = std::fs::read_dir(&coll).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["Kit.zip", "Other.zip", "x.stl"]);
    }

    #[test]
    fn deleting_inside_a_zip_rewrites_it_and_rescans() {
        let dir = tempfile::tempdir().unwrap();
        let inner = crate::testutil::sevenz(&[("m.stl", b"m"), ("n.stl", b"nn")]);
        let kit = zip(&[("kit/a.stl", b"aaa"), ("kit/b.stl", b"b"), ("kit/in.7z", &inner), ("other/c.stl", b"c")]);
        let state = library_of(dir.path(), &[("Coll/Kit.zip", &kit)]);
        assert_eq!(names(&state, &["vol", "coll", "kit", "kit"]), ["in", "a.stl", "b.stl"]);
        let t = [tg(&["vol", "coll", "kit", "kit"], "a.stl"), tg(&["vol", "coll", "kit", "kit", "in"], "n.stl"), tg(&["vol", "coll", "kit"], "other")];
        let p = delete_plan_impl(&state, &t).unwrap();
        assert_eq!(p.size, 3 + 2 + 1);
        let shown: Vec<String> = p.archives.iter().map(|a| a.replace('\\', "/")).collect();
        let base = dir.path().join("lib/Vol/Coll/Kit.zip").display().to_string().replace('\\', "/");
        assert_eq!(shown, [base.clone(), format!("{base}!kit/in.7z")]);
        let bin = dir.path().join("bin");
        let done = delete(&state, &t, &bin);
        assert_eq!((done.deleted, done.total, done.errors.len()), (3, 3, 0), "{:?}", done.errors);
        assert_eq!(names(&state, &["vol", "coll", "kit"]), ["kit"]);
        assert_eq!(names(&state, &["vol", "coll", "kit", "kit"]), ["in", "b.stl"]);
        assert_eq!(names(&state, &["vol", "coll", "kit", "kit", "in"]), ["m.stl"]);
        // the original went to the bin whole
        assert_eq!(std::fs::read(bin.join("1-Kit.zip")).unwrap(), kit);
    }

    #[test]
    fn a_merged_folder_in_an_archive_deletes_every_spelling() {
        let dir = tempfile::tempdir().unwrap();
        let kit = zip(&[("Orc/a.stl", b"a"), ("orc/b.stl", b"b"), ("keep.stl", b"k")]);
        let state = library_of(dir.path(), &[("Kit.zip", &kit)]);
        let t = [tg(&["vol", "kit"], "orc")];
        let p = delete_plan_impl(&state, &t).unwrap();
        assert_eq!(p.merged, [Merged { name: "orc".into(), folders: 2 }]);
        assert_eq!(p.items[0].real.len(), 2);
        let done = delete(&state, &t, &dir.path().join("bin"));
        assert_eq!((done.deleted, done.errors.len()), (2, 0), "{:?}", done.errors);
        assert_eq!(names(&state, &["vol", "kit"]), ["keep.stl"]);
    }

    #[test]
    fn a_locked_archive_in_a_zip_is_removed_without_being_opened() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let locked = zip::write::SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, "pw");
        w.start_file("secret.stl", locked).unwrap();
        std::io::Write::write_all(&mut w, b"secret").unwrap();
        let secret = w.finish().unwrap().into_inner();
        let kit = zip(&[("Secret.zip", &secret), ("open.stl", b"o")]);
        let state = library_of(dir.path(), &[("Kit.zip", &kit), ("Loose.zip", &secret)]);
        let l = crate::commands::list_folder_impl(&state, v(&["vol", "kit"]), true).unwrap();
        assert!(l.items.iter().any(|i| i.kind == "locked"), "{:?}", l.items.iter().map(|i| (&i.name, i.kind)).collect::<Vec<_>>());
        let locked_name = l.items.iter().find(|i| i.kind == "locked").unwrap().name.clone();
        let loose = crate::commands::list_folder_impl(&state, v(&["vol"]), true).unwrap();
        let loose_name = loose.items.iter().find(|i| i.kind == "locked").unwrap().name.clone();
        let done = delete(&state, &[tg(&["vol", "kit"], &locked_name), tg(&["vol"], &loose_name)], &dir.path().join("bin"));
        assert_eq!((done.deleted, done.errors.len()), (2, 0), "{:?}", done.errors);
        assert_eq!(names(&state, &["vol", "kit"]), ["open.stl"]);
        assert!(!dir.path().join("lib/Vol/Loose.zip").exists());
    }

    #[test]
    fn a_stale_archive_member_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let kit = zip(&[("a.stl", b"a"), ("b.stl", b"b")]);
        let state = library_of(dir.path(), &[("Kit.zip", &kit)]);
        // the archive changed on disk since it was indexed
        let changed = zip(&[("b.stl", b"b")]);
        std::fs::write(dir.path().join("lib/Vol/Kit.zip"), &changed).unwrap();
        let (done, _g, _) = delete_items_impl(&state, &[tg(&["vol", "kit"], "a.stl")], &mut |_: &Path| -> Result<(), String> { panic!("nothing goes to the bin") }).unwrap();
        assert_eq!(done.deleted, 0);
        assert!(done.errors[0].contains("no longer"), "{:?}", done.errors);
        assert_eq!(std::fs::read(dir.path().join("lib/Vol/Kit.zip")).unwrap(), changed);
    }

    #[test]
    fn the_scope_holds_parent_folders_and_rewritten_archives() {
        let p = Planned {
            plan: DeletePlan { items: vec![], size: 0, archives: vec![], merged: vec![], bin: None },
            disk: vec![native(r"D:\x\Coll\Orc\a.stl"), native(r"D:\x\Coll\Orc")],
            archives: vec![(native(r"D:\x\Coll\Orc\k.zip"), Edit::default()), (native(r"D:\y\k.7z"), Edit::default())],
        };
        assert_eq!(rescan_scope(&p), [native(r"D:\x\Coll"), native(r"D:\y\k.7z")]);
    }

    #[test]
    fn holds_is_boundary_aware_and_ignores_case() {
        assert!(holds(r"D:\Lib\Coll", r"D:\Lib\Coll"));
        assert!(holds(r"D:\Lib\Coll", r"d:\lib\coll\"));
        assert!(holds(r"D:\Lib\Coll", r"D:\Lib\Coll\x"));
        assert!(holds(r"D:\Lib", r"D:/Lib/Coll/x"));
        assert!(holds(r"D:\", r"D:\Lib"));
        assert!(!holds(r"D:\Lib\Coll", r"D:\Lib\Collection"));
        assert!(!holds(r"D:\Lib\Coll\x", r"D:\Lib\Coll"));
        assert!(holds("/lib/coll", "/lib/coll/x"));
        assert!(!holds("/lib/coll", "/lib/collection"));
    }

    /// `library`, with `<dir>/lib/Vol/<inner>` added as a second root.
    fn with_inner_root(dir: &Path, inner: &str) -> AppState {
        drop(library(dir));
        let home = dir.join("home");
        let mut conn = stl_index::db::open(&home.join("index.db")).unwrap();
        stl_index::scanstore::add_root(&conn, &dir.join("lib/Vol").join(inner)).unwrap();
        stl_index::resolvestore::index_all(&mut conn, &stl_scan::nested::ListOptions::default(), &mut |_| {}).unwrap();
        drop(conn);
        AppState::open(home).unwrap()
    }

    #[test]
    fn a_folder_that_is_or_holds_an_inner_root_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let state = with_inner_root(dir.path(), "Coll/Orc");
        // the inner root itself, seen as a folder of the outer volume
        let e = delete_plan_impl(&state, &[tg(&["vol", "coll"], "orc")]).unwrap_err();
        assert!(e.contains("orc") && e.contains("added to the library"), "{e}");
        // a folder above it
        let e = delete_plan_impl(&state, &[tg(&["vol"], "coll")]).unwrap_err();
        assert!(e.contains("coll") && e.contains("Orc"), "{e}");
        assert!(delete_items_impl(&state, &[tg(&["vol"], "coll")], &mut |_: &Path| -> Result<(), String> { panic!("nothing goes to the bin") }).is_err());
        assert!(dir.path().join("lib/Vol/Coll/Orc/orc.stl").exists());
        // a sibling folder and a file inside the inner root are fine
        assert!(delete_plan_impl(&state, &[tg(&["vol", "coll"], "elf")]).is_ok());
        assert!(delete_plan_impl(&state, &[tg(&["vol", "coll", "orc"], "orc.stl")]).is_ok());
    }

    #[test]
    fn a_folder_named_like_an_inner_root_but_longer_is_not_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("lib/Vol/Coll/Or")).unwrap();
        std::fs::write(dir.path().join("lib/Vol/Coll/Or/or.stl"), b"r").unwrap();
        let state = with_inner_root(dir.path(), "Coll/Or");
        assert!(delete_plan_impl(&state, &[tg(&["vol", "coll"], "orc")]).is_ok());
    }

    #[test]
    fn deleting_a_split_rar_takes_every_volume() {
        let dir = tempfile::tempdir().unwrap();
        let state = library_of(
            dir.path(),
            &[
                ("Coll/Kit.part01.rar", b"11"),
                ("Coll/Kit.part02.rar", b"222"),
                ("Coll/kit.PART3.rar", b"3333"),
                ("Coll/Kit.part02.rar.txt", b"x"),
                ("Coll/Kitten.part02.rar", b"y"),
                ("Coll/Other.part1.rar", b"o"),
                ("Coll/Other.part2.rar", b"oo"),
            ],
        );
        let l = names(&state, &["vol", "coll"]);
        let kit = l.iter().find(|n| n.to_lowercase().starts_with("kit") && !n.to_lowercase().starts_with("kitten")).cloned().unwrap_or_else(|| panic!("{l:?}"));
        let t = [tg(&["vol", "coll"], &kit)];
        let p = delete_plan_impl(&state, &t).unwrap();
        let real: Vec<String> = p.items[0].real.iter().map(|r| r.rsplit(['\\', '/']).next().unwrap().to_string()).collect();
        assert_eq!(real, ["Kit.part01.rar", "Kit.part02.rar", "kit.PART3.rar"]);
        assert_eq!(p.size, 2 + 3 + 4);
        let bin = dir.path().join("bin");
        let (done, _g, _) = delete_items_impl(&state, &t, &mut fake_bin(bin.clone())).unwrap();
        assert_eq!((done.deleted, done.total, done.errors.len()), (3, 3, 0), "{:?}", done.errors);
        let mut left: Vec<String> = std::fs::read_dir(dir.path().join("lib/Vol/Coll")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["Kit.part02.rar.txt", "Kitten.part02.rar", "Other.part1.rar", "Other.part2.rar"]);
        assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 3);
    }

    /// Moves a temp file to the real recycle bin. Run by hand:
    /// `cargo test -p app --lib real_recycle_bin -- --ignored`.
    #[test]
    #[ignore]
    fn real_recycle_bin() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("stl-browser delete check.txt");
        std::fs::write(&p, b"x").unwrap();
        to_bin(&p).unwrap();
        assert!(!p.exists());
    }
}
