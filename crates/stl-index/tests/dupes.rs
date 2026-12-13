mod common;

use std::path::Path;

use common::{put, zip, zip_encrypted};
use rusqlite::Connection;
use stl_core::vtree::dupes::{Archive, group, visible};
use stl_index::{db, dupes, resolvestore, scanstore};
use stl_scan::nested::ListOptions;

fn indexed(tmp: &Path) -> Connection {
    let mut conn = db::open(&tmp.join("index.db")).unwrap();
    scanstore::add_root(&conn, &tmp.join("Vol")).unwrap();
    resolvestore::index_all(&mut conn, &ListOptions::default(), &mut |_| {}).unwrap();
    conn
}

fn keys(all: &[Archive]) -> Vec<String> {
    all.iter().map(|a| a.key.trim_end_matches('|').rsplit(['\\', '/']).next().unwrap().to_string()).collect()
}

/// The keys (file name part) of each shown set's copies.
fn shown(all: &[Archive]) -> Vec<Vec<String>> {
    let names = keys(all);
    visible(all, &group(all), &|_| true).iter().map(|s| s.copies.iter().map(|&c| names[c].clone()).collect()).collect()
}

#[test]
fn renamed_and_repacked_copies_match_whatever_the_member_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let vol = tmp.path().join("Vol");
    put(&vol, "A/Kit.zip", &zip(&[("a.stl", b"aaa"), ("b.stl", b"bbb")]));
    put(&vol, "B/Other Name.zip", &zip(&[("sub/x.stl", b"bbb"), ("y.stl", b"aaa")]));
    put(&vol, "B/Different.zip", &zip(&[("a.stl", b"aaa"), ("b.stl", b"bbc")]));
    let all = dupes::load(&indexed(tmp.path())).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(shown(&all), [["Kit.zip", "Other Name.zip"]]);
    assert!(all.iter().all(|a| a.parent.is_none() && a.key.starts_with("f:")));
}

#[test]
fn nested_archives_are_archives_and_members_of_their_parent() {
    let tmp = tempfile::tempdir().unwrap();
    let vol = tmp.path().join("Vol");
    let inner = zip(&[("m.stl", b"mesh"), ("m.jpg", b"pic")]);
    // two different outer archives that hold the same inner one, and a loose copy of it
    put(&vol, "One.zip", &zip(&[("kit/inner.zip", &inner), ("a.txt", b"1")]));
    put(&vol, "Two.zip", &zip(&[("in.zip", &inner), ("b.txt", b"22")]));
    put(&vol, "Loose Inner.zip", &inner);
    let all = dupes::load(&indexed(tmp.path())).unwrap();
    // three outer archives and two nested ones
    assert_eq!(all.len(), 5);
    let nested: Vec<&Archive> = all.iter().filter(|a| a.parent.is_some()).collect();
    assert_eq!(nested.len(), 2);
    assert!(nested.iter().any(|a| a.key.ends_with("One.zip|kit/inner.zip")), "{:?}", nested.iter().map(|a| &a.key).collect::<Vec<_>>());
    assert!(nested.iter().any(|a| a.key.ends_with("Two.zip|in.zip")));
    // the outer archives differ; the inner one matches the loose archive
    assert_eq!(shown(&all).len(), 1);
    assert_eq!(shown(&all)[0].len(), 3);
}

#[test]
fn duplicated_outer_archives_hide_their_inner_sets() {
    let tmp = tempfile::tempdir().unwrap();
    let vol = tmp.path().join("Vol");
    let outer = zip(&[("inner.zip", &zip(&[("m.stl", b"mesh")])), ("readme.txt", b"hi")]);
    put(&vol, "A/Pack.zip", &outer);
    put(&vol, "B/Pack copy.zip", &outer);
    let all = dupes::load(&indexed(tmp.path())).unwrap();
    assert_eq!(all.len(), 4);
    assert_eq!(group(&all).len(), 2);
    assert_eq!(shown(&all), [["Pack.zip", "Pack copy.zip"]]);
}

#[test]
fn locked_empty_and_loose_sources_are_left_out() {
    let tmp = tempfile::tempdir().unwrap();
    let vol = tmp.path().join("Vol");
    put(&vol, "A/Locked.zip", &zip_encrypted());
    put(&vol, "B/Locked.zip", &zip_encrypted());
    put(&vol, "A/Empty.zip", &zip(&[("e.txt", b"")]));
    put(&vol, "B/Empty.zip", &zip(&[("e.txt", b"")]));
    put(&vol, "A/Broken.zip", b"not a zip");
    put(&vol, "B/Broken.zip", b"not a zip");
    put(&vol, "A/loose.stl", b"same");
    put(&vol, "B/loose.stl", b"same");
    let all = dupes::load(&indexed(tmp.path())).unwrap();
    // only the empty-ish zips have rows, and they don't compare
    assert!(all.iter().all(|a| a.key.contains("Empty.zip")), "{:?}", keys(&all));
    assert!(shown(&all).is_empty());
}
