mod common;

use std::path::Path;

use stl_scan::nested::{ListOptions, list_archive};
use stl_scan::rewrite::{Edit, replace_archive};

/// The listed paths of the archive at `p` (nested levels included), sorted.
fn paths(p: &Path) -> Vec<String> {
    let (entries, warnings) = list_archive(p, &ListOptions::default()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut v: Vec<String> = entries.into_iter().map(|e| e.path).collect();
    v.sort();
    v
}

fn edit(targets: &[&[&str]]) -> Edit {
    let mut e = Edit::default();
    for t in targets {
        e.add(t);
    }
    e
}

/// A recycle bin that moves the file into `bin/` (so tests never touch the real one).
fn fake_bin(bin: &Path) -> impl FnMut(&Path) -> Result<(), String> + '_ {
    move |p: &Path| {
        std::fs::create_dir_all(bin).unwrap();
        std::fs::rename(p, bin.join(p.file_name().unwrap())).map_err(|e| e.to_string())
    }
}

/// Files left in `dir` other than the given names: no temp file may stay behind.
fn leftovers(dir: &Path, keep: &[&str]) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| !keep.contains(&n.as_str()))
        .collect()
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn a_zip_member_and_a_folder_are_removed_and_the_original_goes_to_the_bin() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = common::zip(&[("a.stl", b"a"), ("Dir/", b""), ("Dir/b.stl", b"b"), ("Dir/sub/c.stl", b"c"), ("Dirx/d.stl", b"d")]);
    let p = common::write(dir.path(), "k.zip", &bytes);
    let bin = dir.path().join("bin");
    replace_archive(&p, &edit(&[&["a.stl"], &["Dir"]]), None, &mut fake_bin(&bin)).unwrap();
    assert_eq!(paths(&p), s(&["Dirx/d.stl"]));
    // the original, untouched, is in the bin
    assert_eq!(std::fs::read(bin.join("k.zip")).unwrap(), bytes);
    assert!(leftovers(dir.path(), &["k.zip", "bin"]).is_empty());
}

#[test]
fn zip_members_are_copied_raw() {
    let dir = tempfile::tempdir().unwrap();
    let big = vec![b'x'; 100_000];
    let p = common::write(dir.path(), "k.zip", &common::zip(&[("a.stl", &big), ("b.stl", b"b")]));
    replace_archive(&p, &edit(&[&["b.stl"]]), None, &mut fake_bin(&dir.path().join("bin"))).unwrap();
    let mut z = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
    let f = z.by_name("a.stl").unwrap();
    assert_eq!(f.size(), 100_000);
    assert!(f.compressed_size() < 10_000, "still compressed: {}", f.compressed_size());
}

#[test]
fn a_7z_member_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let p = common::write(dir.path(), "k.7z", &common::sevenz(&[("a.stl", b"a"), ("Dir/b.stl", b"b"), ("Dir/c.stl", b"c")]));
    replace_archive(&p, &edit(&[&["Dir/b.stl"]]), None, &mut fake_bin(&dir.path().join("bin"))).unwrap();
    assert_eq!(paths(&p), s(&["Dir/c.stl", "a.stl"]));
    let mut out = Vec::new();
    stl_scan::extract::extract_entry(stl_scan::extract::SourceKind::Archive, &p, &s(&["Dir/c.stl"]), &mut out).unwrap();
    assert_eq!(out, b"c");
}

#[test]
fn members_inside_nested_archives_are_removed_level_by_level() {
    // o.zip > Pack/inner.7z > Model/deep.zip > part.stl
    let dir = tempfile::tempdir().unwrap();
    let p = common::write(dir.path(), "o.zip", &common::nested_fixture());
    let before = paths(&p);
    assert!(before.contains(&"Pack/inner.7z/Model/deep.zip/part.stl".to_string()), "{before:?}");
    replace_archive(&p, &edit(&[&["Pack/inner.7z", "Model/preview.jpg"]]), None, &mut fake_bin(&dir.path().join("bin"))).unwrap();
    assert_eq!(
        paths(&p),
        s(&["Pack/inner.7z", "Pack/inner.7z/Model/deep.zip", "Pack/inner.7z/Model/deep.zip/part.stl", "Pack/readme.txt"])
    );
    // and one more level down: the zip in the 7z in the zip
    replace_archive(&p, &edit(&[&["Pack/inner.7z", "Model/deep.zip", "part.stl"]]), None, &mut fake_bin(&dir.path().join("bin2"))).unwrap();
    assert_eq!(paths(&p), s(&["Pack/inner.7z", "Pack/inner.7z/Model/deep.zip", "Pack/readme.txt"]));
}

#[test]
fn a_zip_in_a_zip_and_a_7z_in_a_zip() {
    let dir = tempfile::tempdir().unwrap();
    let inner_zip = common::zip(&[("x.stl", b"x"), ("y.stl", b"y")]);
    let inner_7z = common::sevenz(&[("m.stl", b"m"), ("n.stl", b"n")]);
    let p = common::write(dir.path(), "o.zip", &common::zip(&[("in.zip", &inner_zip), ("in.7z", &inner_7z), ("top.stl", b"t")]));
    replace_archive(&p, &edit(&[&["in.zip", "x.stl"], &["in.7z", "n.stl"]]), None, &mut fake_bin(&dir.path().join("bin"))).unwrap();
    assert_eq!(paths(&p), s(&["in.7z", "in.7z/m.stl", "in.zip", "in.zip/y.stl", "top.stl"]));
}

#[test]
fn a_nested_archive_is_removed_as_a_member() {
    let dir = tempfile::tempdir().unwrap();
    let p = common::write(dir.path(), "o.zip", &common::nested_fixture());
    replace_archive(&p, &edit(&[&["Pack/inner.7z"]]), None, &mut fake_bin(&dir.path().join("bin"))).unwrap();
    assert_eq!(paths(&p), s(&["Pack/readme.txt"]));
}

#[test]
fn backslash_member_names_match_their_slash_paths() {
    let dir = tempfile::tempdir().unwrap();
    let p = common::write(dir.path(), "k.zip", &common::zip(&[("S\\body.stl", b"b"), ("S\\arm.stl", b"a"), ("T\\x.stl", b"x")]));
    replace_archive(&p, &edit(&[&["S/body.stl"], &["T"]]), None, &mut fake_bin(&dir.path().join("bin"))).unwrap();
    let (entries, _) = list_archive(&p, &ListOptions::default()).unwrap();
    let raw: Vec<_> = entries.iter().map(|e| e.chain[0].as_str()).collect();
    assert_eq!(raw, ["S\\arm.stl"], "the kept member keeps its raw name");
}

#[test]
fn a_locked_nested_archive_is_removed_or_kept_without_being_opened() {
    let dir = tempfile::tempdir().unwrap();
    let locked = common::zip_encrypted();
    let p = common::write(dir.path(), "o.zip", &common::zip(&[("locked.zip", &locked), ("a.stl", b"a")]));
    // kept: copied as it is
    replace_archive(&p, &edit(&[&["a.stl"]]), None, &mut fake_bin(&dir.path().join("bin"))).unwrap();
    let (entries, _) = list_archive(&p, &ListOptions::default()).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].locked);
    let mut out = Vec::new();
    stl_scan::extract::extract_entry(stl_scan::extract::SourceKind::Archive, &p, &s(&["locked.zip"]), &mut out).unwrap();
    assert_eq!(out, locked);
    // removed
    let p = common::write(dir.path(), "q.7z", &common::sevenz(&[("locked.zip", &locked), ("a.stl", b"a")]));
    replace_archive(&p, &edit(&[&["locked.zip"]]), None, &mut fake_bin(&dir.path().join("bin2"))).unwrap();
    assert_eq!(paths(&p), s(&["a.stl"]));
}

#[test]
fn a_failing_bin_leaves_the_original_and_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = common::zip(&[("a.stl", b"a"), ("b.stl", b"b")]);
    let p = common::write(dir.path(), "k.zip", &bytes);
    let err = replace_archive(&p, &edit(&[&["a.stl"]]), None, &mut |_: &Path| Err("no bin here".to_string())).unwrap_err();
    assert!(err.contains("no bin here"), "{err}");
    assert_eq!(std::fs::read(&p).unwrap(), bytes);
    assert!(leftovers(dir.path(), &["k.zip"]).is_empty());
}

#[test]
fn a_panic_while_replacing_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = common::zip(&[("a.stl", b"a"), ("b.stl", b"b")]);
    let p = common::write(dir.path(), "k.zip", &bytes);
    // the temp copy is written and verified by the time the bin is called
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        replace_archive(&p, &edit(&[&["a.stl"]]), None, &mut |_: &Path| -> Result<(), String> { panic!("bin blew up") })
    }));
    assert!(r.is_err());
    assert_eq!(std::fs::read(&p).unwrap(), bytes);
    assert!(leftovers(dir.path(), &["k.zip"]).is_empty(), "{:?}", leftovers(dir.path(), &["k.zip"]));
}

/// A bin that takes the original away, then leaves a non-empty folder at its path so the rename
/// of the new copy into place fails.
fn blocking_bin(bin: &Path) -> impl FnMut(&Path) -> Result<(), String> + '_ {
    move |p: &Path| {
        fake_bin(bin)(p)?;
        std::fs::create_dir(p).unwrap();
        std::fs::write(p.join("blocker.txt"), b"x").unwrap();
        Ok(())
    }
}

/// The one temp file left in `dir` (other than `keep`).
fn the_temp(dir: &Path, keep: &[&str]) -> std::path::PathBuf {
    let left = leftovers(dir, keep);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].ends_with(".part"), "{left:?}");
    dir.join(&left[0])
}

#[test]
fn a_failed_rename_after_the_bin_keeps_the_new_copy_and_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = common::zip(&[("a.stl", b"a"), ("b.stl", b"b")]);
    let p = common::write(dir.path(), "k.zip", &bytes);
    let bin = dir.path().join("bin");
    let err = replace_archive(&p, &edit(&[&["a.stl"]]), Some("Recycle Bin"), &mut blocking_bin(&bin)).unwrap_err();
    // the original is in the bin, untouched
    assert_eq!(std::fs::read(bin.join("k.zip")).unwrap(), bytes);
    // the verified new copy is kept, and the error names it in full
    let temp = the_temp(dir.path(), &["k.zip", "bin"]);
    let mut z = zip::ZipArchive::new(std::fs::File::open(&temp).unwrap()).unwrap();
    assert_eq!(z.len(), 1);
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut z.by_name("b.stl").unwrap(), &mut out).unwrap();
    assert_eq!(out, b"b");
    assert!(err.contains(&temp.display().to_string()), "{err}");
    assert!(err.contains("the original is in the Recycle Bin"), "{err}");
    assert!(!err.contains("restore it"), "{err}");
}

#[test]
fn a_failed_rename_without_a_bin_does_not_mention_one() {
    let dir = tempfile::tempdir().unwrap();
    let p = common::write(dir.path(), "k.7z", &common::sevenz(&[("a.stl", b"a"), ("b.stl", b"b")]));
    let bin = dir.path().join("gone");
    let err = replace_archive(&p, &edit(&[&["a.stl"]]), None, &mut blocking_bin(&bin)).unwrap_err();
    let temp = the_temp(dir.path(), &["k.7z", "gone"]);
    assert!(err.contains(&temp.display().to_string()), "{err}");
    let rest = err.replace(&temp.display().to_string(), "");
    assert!(!rest.to_lowercase().contains("bin"), "{err}");
    assert!(!rest.contains("Trash"), "{err}");
    stl_scan::rewrite::verify(&temp, ".7z", 1).unwrap();
}

#[test]
fn a_stale_target_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = common::nested_fixture();
    let p = common::write(dir.path(), "o.zip", &bytes);
    let mut called = false;
    let mut bin = |_: &Path| {
        called = true;
        Ok(())
    };
    for t in [&["gone.stl"][..], &["Pack/inner.7z", "nope.stl"], &["nope.zip", "x.stl"]] {
        let err = replace_archive(&p, &edit(&[t]), None, &mut bin).unwrap_err();
        assert!(err.contains("no longer"), "{err}");
    }
    assert!(!called);
    assert_eq!(std::fs::read(&p).unwrap(), bytes);
    assert!(leftovers(dir.path(), &["o.zip"]).is_empty());
}

#[test]
fn a_broken_archive_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let p = common::write(dir.path(), "k.zip", b"not a zip at all");
    let err = replace_archive(&p, &edit(&[&["a.stl"]]), None, &mut |_: &Path| Ok(())).unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(std::fs::read(&p).unwrap(), b"not a zip at all");
    assert!(leftovers(dir.path(), &["k.zip"]).is_empty());
}

#[test]
fn verification_rejects_an_archive_that_does_not_list_as_expected() {
    let dir = tempfile::tempdir().unwrap();
    let p = common::write(dir.path(), "k.zip", &common::zip(&[("a.stl", b"a"), ("b.stl", b"b")]));
    stl_scan::rewrite::verify(&p, ".zip", 2).unwrap();
    assert!(stl_scan::rewrite::verify(&p, ".zip", 3).is_err());
    let cut = std::fs::read(&p).unwrap();
    let q = common::write(dir.path(), "cut.zip", &cut[..cut.len() / 2]);
    assert!(stl_scan::rewrite::verify(&q, ".zip", 2).is_err());
}

#[test]
fn rar_and_unknown_archives_are_not_rewritten() {
    let dir = tempfile::tempdir().unwrap();
    let p = common::write(dir.path(), "k.rar", b"Rar!");
    let err = replace_archive(&p, &edit(&[&["a.stl"]]), None, &mut |_: &Path| Ok(())).unwrap_err();
    assert!(err.to_lowercase().contains("rar"), "{err}");
    assert!(leftovers(dir.path(), &["k.rar"]).is_empty());
}

#[test]
fn edit_add_trims_folder_separators() {
    let mut e = Edit::default();
    e.add(&["Pack/inner.7z", "Model/"]);
    e.add(&["/a.stl"]);
    assert_eq!(e.remove, s(&["a.stl"]));
    assert_eq!(e.nested["Pack/inner.7z"].remove, s(&["Model"]));
}
