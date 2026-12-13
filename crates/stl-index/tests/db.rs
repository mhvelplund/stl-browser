use stl_index::{db, paths};

fn tables(conn: &rusqlite::Connection) -> Vec<String> {
    let mut st = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn open_creates_schema() {
    let dir = tempfile::tempdir().unwrap();
    let conn = db::open(&dir.path().join("index.db")).unwrap();
    let v: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, 8);
    assert_eq!(db::SCHEMA_VERSION, 8);
    let t = tables(&conn);
    for name in [
        "roots",
        "sources",
        "entries",
        "settings",
        "selected_thumb",
        "tags",
        "node_tags",
        "hidden_tags",
        "groups",
        "models",
        "model_files",
        "assets",
        "thumbs",
    ] {
        assert!(t.iter().any(|x| x == name), "missing table {name}: {t:?}");
    }
}

#[test]
fn open_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("index.db");
    {
        let conn = db::open(&p).unwrap();
        db::set_setting(&conn, "k", "v").unwrap();
    }
    let conn = db::open(&p).unwrap();
    assert_eq!(db::get_setting(&conn, "k").unwrap().as_deref(), Some("v"));
}

#[test]
fn settings_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let conn = db::open(&dir.path().join("index.db")).unwrap();
    assert_eq!(db::get_setting(&conn, "x").unwrap(), None);
    db::set_setting(&conn, "x", "1").unwrap();
    db::set_setting(&conn, "x", "2").unwrap();
    assert_eq!(db::get_setting(&conn, "x").unwrap().as_deref(), Some("2"));
}

#[test]
fn app_dir_respects_env() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("h");
    // SAFETY: the only test in this binary that touches the environment.
    unsafe { std::env::set_var("STL_BROWSER_HOME", &home) };
    assert_eq!(paths::app_dir(), home);
    assert!(home.is_dir());
    assert_eq!(paths::db_path(), home.join("index.db"));
}

#[test]
fn deleting_root_cascades() {
    let dir = tempfile::tempdir().unwrap();
    let conn = db::open(&dir.path().join("index.db")).unwrap();
    conn.execute(
        "INSERT INTO roots(id, path, name) VALUES (1, 'D:/x', 'x')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sources(id, root_id, kind, path) VALUES (1, 1, 'archive', 'D:/x/a.zip')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO entries(source_id, path, chain) VALUES (1, 'a.stl', '[\"a.stl\"]')",
        [],
    )
    .unwrap();
    conn.execute("DELETE FROM roots WHERE id = 1", []).unwrap();
    let n: i64 = conn
        .query_row(
            "SELECT (SELECT count(*) FROM sources) + (SELECT count(*) FROM entries)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn thumbs_rows_cascade_with_entries() {
    let dir = tempfile::tempdir().unwrap();
    let conn = db::open(&dir.path().join("index.db")).unwrap();
    conn.execute_batch(
        "INSERT INTO roots(id, path, name) VALUES (1, 'D:/x', 'x');
         INSERT INTO sources(id, root_id, kind, path) VALUES (1, 1, 'archive', 'D:/x/a.zip');
         INSERT INTO entries(id, source_id, path, chain) VALUES (7, 1, 'a.png', '[\"a.png\"]');
         INSERT INTO thumbs(entry_id, cache_rel, status) VALUES (7, '0123456789abcdef/x.webp', 'ok');",
    )
    .unwrap();
    conn.execute("DELETE FROM entries WHERE id = 7", []).unwrap();
    let n: i64 = conn.query_row("SELECT count(*) FROM thumbs", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
}

#[test]
fn open_sets_busy_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let conn = db::open(&dir.path().join("index.db")).unwrap();
    let ms: i64 = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0)).unwrap();
    assert_eq!(ms, 5000);
}

#[test]
fn upgrade_from_v5_keeps_user_data() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("index.db");
    {
        let conn = rusqlite::Connection::open(&p).unwrap();
        for step in &db::MIGRATIONS[..5] {
            conn.execute_batch(step).unwrap();
        }
        conn.pragma_update(None, "user_version", 5).unwrap();
        conn.execute_batch(
            "INSERT INTO selected_thumb(node_key, image_key) VALUES ('m:coll/orc', 'f:k|orc.jpg');
             INSERT INTO settings(key, value) VALUES ('k', 'v');",
        )
        .unwrap();
    }
    let conn = db::open(&p).unwrap();
    let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 8);
    let thumb: String = conn
        .query_row("SELECT image_key FROM selected_thumb WHERE node_key = 'm:coll/orc'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(thumb, "f:k|orc.jpg");
    assert_eq!(db::get_setting(&conn, "k").unwrap().as_deref(), Some("v"));
    assert!(tables(&conn).iter().any(|t| t == "hidden_tags"));
    // v6 replaced the v1 `node_tags` with one keyed by tag key
    let cols: i64 = conn
        .query_row("SELECT count(*) FROM pragma_table_info('node_tags') WHERE name = 'tag_key'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(cols, 1);
}

#[test]
fn upgrade_from_v6_drops_scale_tags() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("index.db");
    {
        let conn = rusqlite::Connection::open(&p).unwrap();
        for step in &db::MIGRATIONS[..6] {
            conn.execute_batch(step).unwrap();
        }
        conn.pragma_update(None, "user_version", 6).unwrap();
        conn.execute_batch(
            "INSERT INTO tags(id, kind, name) VALUES (1, 'scale', '32mm'), (2, 'user', 'tinmen'), (3, 'creator', 'acme');
             INSERT INTO node_tags(tag_key, tag_id) VALUES ('r:a', 1), ('r:a', 2), ('r:b', 3);
             INSERT INTO hidden_tags(tag_key, kind, name) VALUES ('r:a', 'scale', '25mm'), ('r:a', 'support', 'supported');",
        )
        .unwrap();
    }
    let conn = db::open(&p).unwrap();
    let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 8);
    let col = |sql: &str| -> Vec<String> {
        let mut st = conn.prepare(sql).unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    };
    assert_eq!(col("SELECT kind || ':' || name FROM tags ORDER BY id"), ["user:tinmen", "creator:acme"]);
    assert_eq!(col("SELECT tag_key || ':' || tag_id FROM node_tags ORDER BY 1"), ["r:a:2", "r:b:3"]);
    assert_eq!(col("SELECT kind || ':' || name FROM hidden_tags"), ["support:supported"]);
}

#[test]
fn upgrade_from_v7_turns_support_values_into_the_flag() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("index.db");
    {
        let conn = rusqlite::Connection::open(&p).unwrap();
        for step in &db::MIGRATIONS[..7] {
            conn.execute_batch(step).unwrap();
        }
        conn.pragma_update(None, "user_version", 7).unwrap();
        conn.execute_batch(
            "INSERT INTO tags(id, kind, name) VALUES (1, 'support', 'unsupported'), (2, 'support', 'lychee'),
                 (3, 'support', 'chitubox'), (4, 'support', 'supported'), (5, 'user', 'tinmen'), (6, 'creator', 'acme');
             INSERT INTO node_tags(tag_key, tag_id) VALUES ('r:a', 1), ('r:b', 2), ('r:c', 3), ('r:d', 4), ('r:a', 5), ('r:b', 6);
             INSERT INTO hidden_tags(tag_key, kind, name) VALUES ('r:e', 'support', 'supported'), ('r:e', 'support', 'lychee'),
                 ('r:f', 'user', 'x');",
        )
        .unwrap();
    }
    let conn = db::open(&p).unwrap();
    let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(v, 8);
    let col = |sql: &str| -> Vec<String> {
        let mut st = conn.prepare(sql).unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    };
    assert_eq!(
        col("SELECT nt.tag_key || '=' || t.kind || ':' || t.name FROM node_tags nt JOIN tags t ON t.id = nt.tag_id ORDER BY 1"),
        ["r:a=user:tinmen", "r:b=creator:acme", "r:b=support:supported", "r:c=support:supported", "r:d=support:supported"]
    );
    assert_eq!(
        col("SELECT tag_key || '=' || kind || ':' || name FROM hidden_tags ORDER BY 1"),
        ["r:a=support:supported", "r:e=support:supported", "r:f=user:x"]
    );
    assert_eq!(col("SELECT kind || ':' || name FROM tags ORDER BY 1"), ["creator:acme", "support:supported", "user:tinmen"]);
}
