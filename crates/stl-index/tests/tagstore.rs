mod common;

use common::{put, rewrite, zip};
use stl_core::vtree::tags::{Tag, TagKind};
use stl_index::resolvestore;
use stl_index::tagstore;
use stl_index::{db, scanstore};
use stl_scan::nested::ListOptions;

fn open() -> (tempfile::TempDir, rusqlite::Connection) {
    let dir = tempfile::tempdir().unwrap();
    let conn = db::open(&dir.path().join("index.db")).unwrap();
    (dir, conn)
}

fn keys(k: &[&str]) -> Vec<String> {
    k.iter().map(|s| s.to_string()).collect()
}

#[test]
fn add_and_load() {
    let (_d, conn) = open();
    tagstore::add(&conn, &keys(&["r:a", "r:b"]), TagKind::User, "  Tinmen ").unwrap();
    let t = tagstore::load(&conn).unwrap();
    let want = vec![Tag { kind: TagKind::User, name: "tinmen".into(), by_user: true }];
    assert_eq!(t.set["r:a"], want);
    assert_eq!(t.set["r:b"], want);
}

#[test]
fn setting_a_kind_replaces_the_old_value() {
    let (_d, conn) = open();
    let k = keys(&["r:a"]);
    tagstore::add(&conn, &k, TagKind::Creator, "acme").unwrap();
    tagstore::add(&conn, &k, TagKind::Creator, "zed").unwrap();
    let t = tagstore::load(&conn).unwrap();
    assert_eq!(t.set["r:a"], vec![Tag { kind: TagKind::Creator, name: "zed".into(), by_user: true }]);
    assert_eq!(tagstore::names(&conn).unwrap(), vec![(TagKind::Creator, "zed".to_string())]);
}

#[test]
fn user_tags_accumulate() {
    let (_d, conn) = open();
    let k = keys(&["r:a"]);
    tagstore::add(&conn, &k, TagKind::User, "one").unwrap();
    tagstore::add(&conn, &k, TagKind::User, "two").unwrap();
    assert_eq!(tagstore::load(&conn).unwrap().set["r:a"].len(), 2);
}

#[test]
fn remove_drops_unused_names() {
    let (_d, conn) = open();
    let k = keys(&["r:a"]);
    tagstore::add(&conn, &k, TagKind::User, "x").unwrap();
    tagstore::remove(&conn, &k, TagKind::User, "X").unwrap();
    assert!(tagstore::names(&conn).unwrap().is_empty());
    assert!(tagstore::load(&conn).unwrap().set.is_empty());
}

#[test]
fn remove_keeps_names_still_in_use() {
    let (_d, conn) = open();
    tagstore::add(&conn, &keys(&["r:a", "r:b"]), TagKind::User, "x").unwrap();
    tagstore::remove(&conn, &keys(&["r:a"]), TagKind::User, "x").unwrap();
    assert_eq!(tagstore::names(&conn).unwrap().len(), 1);
    assert!(tagstore::load(&conn).unwrap().set.contains_key("r:b"));
}

#[test]
fn hide_and_unhide() {
    let (_d, conn) = open();
    let k = keys(&["r:a"]);
    tagstore::hide(&conn, &k, TagKind::Support, "supported").unwrap();
    assert_eq!(tagstore::load(&conn).unwrap().hidden["r:a"], vec![(TagKind::Support, "supported".to_string())]);
    tagstore::unhide(&conn, &k, TagKind::Support, "supported").unwrap();
    assert!(tagstore::load(&conn).unwrap().hidden.is_empty());
}

#[test]
fn support_only_accepts_the_supported_flag() {
    let (_d, conn) = open();
    let k = keys(&["r:a"]);
    assert!(tagstore::add(&conn, &k, TagKind::Support, "lychee").is_err());
    assert!(tagstore::add(&conn, &k, TagKind::Support, "unsupported").is_err());
    assert!(tagstore::hide(&conn, &k, TagKind::Support, "lychee").is_err());
    assert!(tagstore::load(&conn).unwrap().set.is_empty());
    tagstore::add(&conn, &k, TagKind::Support, " Supported ").unwrap();
    assert_eq!(tagstore::load(&conn).unwrap().set["r:a"][0].name, "supported");
    tagstore::remove(&conn, &k, TagKind::Support, "supported").unwrap();
    assert!(tagstore::names(&conn).unwrap().is_empty());
}

#[test]
fn hidden_only_accepts_the_hidden_flag_and_is_kept_with_other_tags() {
    let (_d, conn) = open();
    let k = keys(&["r:a", "r:b"]);
    assert!(tagstore::add(&conn, &k, TagKind::Hidden, "secret").is_err());
    // it is a flag of items, never a generated tag to hide
    assert!(tagstore::hide(&conn, &k, TagKind::Hidden, "hidden").is_err());
    tagstore::add(&conn, &k, TagKind::User, "wip").unwrap();
    tagstore::add(&conn, &k, TagKind::Hidden, " Hidden ").unwrap();
    let u = tagstore::load(&conn).unwrap();
    assert_eq!(u.set["r:a"].len(), 2);
    assert_eq!(u.hidden_items().is_empty(), false);
    assert!(u.hidden_items().covers("r:a\\x"));
    tagstore::remove(&conn, &keys(&["r:a"]), TagKind::Hidden, "hidden").unwrap();
    let u = tagstore::load(&conn).unwrap();
    assert!(!u.hidden_items().covers("r:a"));
    assert!(u.hidden_items().covers("r:b"));
    assert_eq!(u.set["r:a"], vec![Tag { kind: TagKind::User, name: "wip".into(), by_user: true }]);
}

#[test]
fn edition_and_empty_are_refused() {
    let (_d, conn) = open();
    let k = keys(&["r:a"]);
    assert!(tagstore::add(&conn, &k, TagKind::Edition, "5e").is_err());
    assert!(tagstore::add(&conn, &k, TagKind::User, "  ").is_err());
    assert!(tagstore::load(&conn).unwrap().set.is_empty());
}

#[test]
fn user_data_survives_reindex() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Vol");
    put(&root, "A/Kit.zip", &zip(&[("Kit/a.stl", b"a")]));
    let mut conn = db::open(&tmp.path().join("index.db")).unwrap();
    scanstore::add_root(&conn, &root).unwrap();
    resolvestore::index_all(&mut conn, &ListOptions::default(), &mut |_| {}).unwrap();
    tagstore::add(&conn, &keys(&["r:vol\\a\\kit.zip"]), TagKind::User, "painted").unwrap();
    tagstore::hide(&conn, &keys(&["r:vol\\a\\kit.zip"]), TagKind::Support, "supported").unwrap();
    rewrite(&root, "A/Kit.zip", &zip(&[("Kit/a.stl", b"a"), ("Kit/b.stl", b"b")]));
    resolvestore::index_all(&mut conn, &ListOptions::default(), &mut |_| {}).unwrap();
    let t = tagstore::load(&conn).unwrap();
    assert_eq!(t.set["r:vol\\a\\kit.zip"].len(), 1);
    assert_eq!(t.hidden["r:vol\\a\\kit.zip"].len(), 1);
}
