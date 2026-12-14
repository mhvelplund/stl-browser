//! Remove members from an archive on disk by writing a new one without them (Delete inside
//! archives). ZIP and 7Z only, nested levels included: each level is rewritten in turn, from the
//! innermost up to the archive on disk.
//!
//! - ZIP members that stay are copied raw (`raw_copy_file`): no recompression, lossless and fast.
//! - 7Z members that stay are decoded and encoded again (one pass, LZMA2, not solid).
//! - A nested archive that holds a change is read (in memory up to the listing's limit, else a
//!   temp file), rewritten to a temp file, and stored again under its raw name.
//! - Locked (password-protected) archives are never opened: a member is removed or copied by its
//!   name only, so a locked nested archive is dropped or kept as it is.
//!
//! `replace_archive` writes the new archive next to the old one, verifies it, moves the original
//! to the recycle bin and renames the new one into its place, so the original is never touched
//! until a complete, verified copy exists, and that copy is never removed once the original is
//! gone.
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use stl_core::names;

use crate::archive::{self, ArchiveInput, normalize_path, sevenz_err, zip_err};
use crate::error::ScanError;
use crate::nested::{ListOptions, spill};

/// What to change in one archive level.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Edit {
    /// Paths to remove (`/`-separated, as listed): a file, or a folder with everything below it.
    pub remove: Vec<String>,
    /// Nested archives to change, by their path in this archive.
    pub nested: BTreeMap<String, Edit>,
}

impl Edit {
    /// Add one removal: `inner` is the path inside each archive level, outermost first, the last
    /// being the member or folder to remove (`["Pack/inner.7z", "Model/a.stl"]`). Leading and
    /// trailing `/` (a folder) are ignored.
    pub fn add<S: AsRef<str>>(&mut self, inner: &[S]) {
        let Some((last, levels)) = inner.split_last() else { return };
        let mut e = self;
        for l in levels {
            e = e.nested.entry(clean(l.as_ref())).or_default();
        }
        let last = clean(last.as_ref());
        if !e.remove.contains(&last) {
            e.remove.push(last);
        }
    }

    /// How many removals this edit holds, nested levels included.
    pub fn len(&self) -> usize {
        self.remove.len() + self.nested.values().map(Edit::len).sum::<usize>()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn clean(p: &str) -> String {
    normalize_path(p).trim_matches('/').to_string()
}

/// Whether the archive format of `ext` (lowercase, with the dot) can be rewritten.
pub fn can_rewrite(ext: &str) -> bool {
    matches!(ext, ".zip" | ".7z")
}

/// Which parts of an edit matched a member, so a stale one is an error.
#[derive(Default)]
struct Used {
    remove: HashSet<String>,
    nested: HashSet<String>,
}

impl Used {
    /// Whether the member at `path` (normalised, trailing `/` trimmed) is removed.
    fn removes(&mut self, edit: &Edit, path: &str) -> bool {
        let hit = edit.remove.iter().find(|r| path == r.as_str() || path.strip_prefix(r.as_str()).is_some_and(|rest| rest.starts_with('/')));
        if let Some(r) = hit {
            self.remove.insert(r.clone());
        }
        hit.is_some()
    }

    /// An error naming the first removal or nested archive that matched nothing.
    fn check(&self, edit: &Edit) -> Result<(), ScanError> {
        if let Some(r) = edit.remove.iter().find(|r| !self.remove.contains(*r)) {
            return Err(ScanError::Format(format!("{r} is no longer in the archive")));
        }
        if let Some(n) = edit.nested.keys().find(|n| !self.nested.contains(*n)) {
            return Err(ScanError::Format(format!("{n} is no longer in the archive")));
        }
        Ok(())
    }
}

/// Write `input` (an archive of format `ext`) without what `edit` removes into `out`. Returns the
/// file and how many file members (not folders) the new archive holds.
pub fn rewrite(input: &ArchiveInput, ext: &str, edit: &Edit, out: File) -> Result<(File, usize), ScanError> {
    match ext {
        ".zip" => rewrite_zip(input, edit, out),
        ".7z" => rewrite_7z(input, edit, out),
        e => Err(ScanError::Unsupported(format!("can't change the inside of a '{e}' archive"))),
    }
}

/// Rewrite the nested archive `path` (its bytes in `data`) into a verified temp file.
fn rewrite_nested(data: &mut dyn Read, path: &str, edit: &Edit) -> Result<tempfile::NamedTempFile, ScanError> {
    let ext = names::ext(path);
    if !can_rewrite(&ext) {
        return Err(ScanError::Unsupported(format!("can't change the inside of {path}")));
    }
    let (input, _temp) = spill(data, &ext, ListOptions::default().mem_limit)?;
    let tmp = tempfile::Builder::new().prefix("stl-browser-").suffix(&ext).tempfile()?;
    let file = tmp.reopen()?;
    let (mut file, kept) = rewrite(&input, &ext, edit, file).map_err(|e| in_nested(path, e))?;
    file.flush()?;
    drop(file);
    verify(tmp.path(), &ext, kept).map_err(|e| in_nested(path, e))?;
    Ok(tmp)
}

fn in_nested(path: &str, e: ScanError) -> ScanError {
    match e {
        ScanError::Format(m) => ScanError::Format(format!("{path}: {m}")),
        ScanError::Unsupported(m) => ScanError::Unsupported(format!("{path}: {m}")),
        other => other,
    }
}

fn rewrite_zip(input: &ArchiveInput, edit: &Edit, out: File) -> Result<(File, usize), ScanError> {
    let mut zip = zip::ZipArchive::new(input.reader()?).map_err(zip_err)?;
    let mut w = zip::ZipWriter::new(out);
    if !zip.comment().is_empty() {
        w.set_raw_comment(zip.comment().to_vec().into_boxed_slice()).map_err(zip_err)?;
    }
    let mut used = Used::default();
    let mut kept = 0;
    for i in 0..zip.len() {
        let (raw, is_dir) = {
            let f = zip.by_index_raw(i).map_err(zip_err)?;
            (f.name().map_err(zip_err)?.into_owned(), f.is_dir())
        };
        let path = normalize_path(&raw);
        let key = path.trim_matches('/');
        if used.removes(edit, key) {
            continue;
        }
        if !is_dir {
            kept += 1;
        }
        if let Some(sub) = edit.nested.get(key) {
            used.nested.insert(key.to_string());
            let opts = zip.by_index_raw(i).map_err(zip_err)?.options();
            let mut tmp = {
                let mut f = zip.by_index(i).map_err(zip_err)?;
                if f.encrypted() {
                    return Err(ScanError::Encrypted);
                }
                rewrite_nested(&mut f, key, sub)?
            };
            let len = tmp.as_file().metadata()?.len();
            tmp.as_file_mut().rewind()?;
            w.start_file(raw.as_str(), opts.large_file(len >= u32::MAX as u64)).map_err(zip_err)?;
            std::io::copy(tmp.as_file_mut(), &mut w)?;
            continue;
        }
        w.raw_copy_file(zip.by_index_raw(i).map_err(zip_err)?).map_err(zip_err)?;
    }
    used.check(edit)?;
    Ok((w.finish().map_err(zip_err)?, kept))
}

fn rewrite_7z(input: &ArchiveInput, edit: &Edit, out: File) -> Result<(File, usize), ScanError> {
    let mut reader = sevenz_rust2::ArchiveReader::new(input.reader()?, sevenz_rust2::Password::empty()).map_err(sevenz_err)?;
    let aes = sevenz_rust2::EncoderMethod::ID_AES256_SHA256;
    if reader.archive().blocks.iter().any(|b| b.coders.iter().any(|c| c.encoder_method_id() == aes)) {
        return Err(ScanError::Encrypted);
    }
    let mut w = sevenz_rust2::ArchiveWriter::new(out).map_err(sevenz_err)?;
    let mut used = Used::default();
    let mut kept = 0;
    let mut failed: Option<ScanError> = None;
    let r = reader.for_each_entries(|entry, data| {
        let path = normalize_path(&entry.name);
        let key = path.trim_matches('/');
        if used.removes(edit, key) {
            std::io::copy(data, &mut std::io::sink()).map_err(|e| sevenz_rust2::Error::Io(e, "skip".into()))?;
            return Ok(true);
        }
        if !entry.is_directory && !entry.is_anti_item {
            kept += 1;
        }
        let step = (|| -> Result<(), ScanError> {
            if let Some(sub) = edit.nested.get(key) {
                used.nested.insert(key.to_string());
                let mut tmp = rewrite_nested(data, key, sub)?;
                tmp.as_file_mut().rewind()?;
                w.push_archive_entry(entry.clone(), Some(tmp.as_file_mut())).map_err(sevenz_err)?;
            } else if entry.has_stream && !entry.is_directory {
                w.push_archive_entry(entry.clone(), Some(data)).map_err(sevenz_err)?;
            } else {
                std::io::copy(data, &mut std::io::sink())?;
                w.push_archive_entry(entry.clone(), None::<&[u8]>).map_err(sevenz_err)?;
            }
            Ok(())
        })();
        match step {
            Ok(()) => Ok(true),
            Err(e) => {
                failed = Some(e);
                Ok(false)
            }
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    r.map_err(sevenz_err)?;
    used.check(edit)?;
    Ok((w.finish()?, kept))
}

/// Check that the archive at `path` (format `ext`) opens and lists `files` file members.
pub fn verify(path: &Path, ext: &str, files: usize) -> Result<(), ScanError> {
    let mut a = archive::open_as(ArchiveInput::Path(path.to_path_buf()), ext)?;
    let n = a.list()?.len();
    if n != files {
        return Err(ScanError::Format(format!("the new archive lists {n} files instead of {files}")));
    }
    Ok(())
}

static TEMPS: AtomicUsize = AtomicUsize::new(0);

/// A new temp file next to `path`: `.<name>.stl-browser-<pid>-<n>.part`.
fn temp_beside(path: &Path) -> Result<(PathBuf, File), ScanError> {
    let dir = path.parent().ok_or_else(|| ScanError::Format(format!("{} has no folder", path.display())))?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    loop {
        let n = TEMPS.fetch_add(1, Ordering::Relaxed);
        let p = dir.join(format!(".{name}.stl-browser-{}-{n}.part", std::process::id()));
        match std::fs::OpenOptions::new().write(true).read(true).create_new(true).open(&p) {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
}

/// Removes the temp file when dropped (an error return or a panic unwinding), unless `placed`:
/// it was moved into place, or the original is gone and it must be kept.
struct TempGuard {
    path: PathBuf,
    placed: bool,
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        if !self.placed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// How often, and how far apart, the rename into place is tried: an antivirus or indexer that
/// briefly holds the file is the usual cause of a failure on Windows.
const RENAME_TRIES: u32 = 5;
const RENAME_PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

/// Rename `from` to `to`, trying again a few times on failure.
fn rename_retrying(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 1;
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(_) if tries < RENAME_TRIES => {
                tries += 1;
                std::thread::sleep(RENAME_PAUSE);
            }
            Err(e) => return Err(e),
        }
    }
}

/// Write a new copy of `path` (resolving `edit`), verify it, then hand the original to `bin`
/// and move the copy into its place. On any failure before the original is handed over, the
/// original is untouched and the temp file is removed; the error says so. The temp file is
/// removed on a panic too. If the copy can't be moved into place after the original was handed
/// over, the copy is kept and the error names it; `bin_name` ("Recycle Bin", "Trash", `None`
/// where `bin` deletes for good) says where the original went.
pub fn replace_archive(
    path: &Path,
    edit: &Edit,
    bin_name: Option<&str>,
    bin: &mut dyn FnMut(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let shown = path.display().to_string();
    let ext = names::ext(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    if !can_rewrite(&ext) {
        return Err(format!("{shown}: can't change the inside of a '{ext}' archive"));
    }
    let (temp, file) = temp_beside(path).map_err(|e| format!("{shown}: {e}"))?;
    // `file` moves into `rewrite`, so it is closed (even when unwinding) before the guard removes
    // the temp (Windows can't remove an open file)
    let mut guard = TempGuard { path: temp, placed: false };
    let temp = guard.path.clone();
    let built = (|| -> Result<(), ScanError> {
        let (mut file, kept) = rewrite(&ArchiveInput::Path(path.to_path_buf()), &ext, edit, file)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        verify(&temp, &ext, kept)
    })();
    if let Err(e) = built {
        return Err(format!("{shown}: {e}; the archive was not changed"));
    }
    if let Err(e) = bin(path) {
        return Err(format!("{shown}: {e}; the archive was not changed"));
    }
    // from here on the verified copy is the only one left outside the bin: keep it whatever happens
    guard.placed = true;
    if let Err(e) = rename_retrying(&temp, path) {
        let original = match bin_name {
            Some(b) => format!("; the original is in the {b}"),
            None => String::new(),
        };
        return Err(format!(
            "{shown}: the new copy could not be put in its place ({e}); it was kept as {}{original}",
            temp.display()
        ));
    }
    Ok(())
}
