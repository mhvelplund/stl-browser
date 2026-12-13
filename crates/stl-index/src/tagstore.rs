//! User tag edits: user-set tags (`tags` + `node_tags`, which also hold the Hidden flag of hidden
//! items) and hidden generated tags (`hidden_tags`),
//! keyed by tag key. All of it is user data, so a re-index never touches it.
use rusqlite::{Connection, params};
use stl_core::vtree::tags::{HIDDEN, SUPPORTED, Tag, TagKind, UserTags, normalize};

use crate::scanstore::IndexError;

fn parse_kind(s: &str) -> Option<TagKind> {
    TagKind::parse(s)
}

/// Every user-set and hidden tag, with `by_user` set on the former.
pub fn load(conn: &Connection) -> Result<UserTags, IndexError> {
    let mut out = UserTags::default();
    let mut st = conn.prepare(
        "SELECT nt.tag_key, t.kind, t.name FROM node_tags nt JOIN tags t ON t.id = nt.tag_id ORDER BY nt.tag_key, t.kind, t.name",
    )?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    for row in rows {
        let (key, kind, name) = row?;
        if let Some(kind) = parse_kind(&kind) {
            out.set.entry(key).or_default().push(Tag { kind, name, by_user: true });
        }
    }
    let mut st = conn.prepare("SELECT tag_key, kind, name FROM hidden_tags ORDER BY tag_key, kind, name")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    for row in rows {
        let (key, kind, name) = row?;
        if let Some(kind) = parse_kind(&kind) {
            out.hidden.entry(key).or_default().push((kind, name));
        }
    }
    for tags in out.set.values_mut() {
        tags.sort();
    }
    Ok(out)
}

fn clean(kind: TagKind, name: &str) -> Result<String, IndexError> {
    if !kind.settable() {
        return Err(IndexError::Invalid(format!("{} tags can't be set", kind.as_str())));
    }
    let name = normalize(name).ok_or_else(|| IndexError::Invalid("a tag name can't be empty".into()))?;
    check_flag(kind, &name)?;
    Ok(name)
}

/// The `support` kind is a flag with the one name `supported`, the `hidden` kind one with the
/// name `hidden`.
fn check_flag(kind: TagKind, name: &str) -> Result<(), IndexError> {
    if kind == TagKind::Support && name != SUPPORTED {
        return Err(IndexError::Invalid(format!("support is a flag; \"{name}\" isn't a value of it")));
    }
    if kind == TagKind::Hidden && name != HIDDEN {
        return Err(IndexError::Invalid(format!("hidden is a flag; \"{name}\" isn't a value of it")));
    }
    Ok(())
}

/// Delete `tags` rows no key uses any more.
fn prune(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM tags WHERE id NOT IN (SELECT tag_id FROM node_tags)", [])?;
    Ok(())
}

/// Tag every key with `name`. A kind other than `User` and `Support` keeps one user-set value, replacing the old.
pub fn add(conn: &Connection, keys: &[String], kind: TagKind, name: &str) -> Result<(), IndexError> {
    let name = clean(kind, name)?;
    let tx = conn.unchecked_transaction()?;
    tx.execute("INSERT OR IGNORE INTO tags(kind, name) VALUES (?1, ?2)", params![kind.as_str(), name])?;
    let id: i64 = tx.query_row("SELECT id FROM tags WHERE kind = ?1 AND name = ?2", params![kind.as_str(), name], |r| r.get(0))?;
    for key in keys {
        if !matches!(kind, TagKind::User | TagKind::Support | TagKind::Hidden) {
            tx.execute(
                "DELETE FROM node_tags WHERE tag_key = ?1 AND tag_id != ?2 AND tag_id IN (SELECT id FROM tags WHERE kind = ?3)",
                params![key, id, kind.as_str()],
            )?;
        }
        tx.execute("INSERT OR IGNORE INTO node_tags(tag_key, tag_id) VALUES (?1, ?2)", params![key, id])?;
    }
    prune(&tx)?;
    tx.commit()?;
    Ok(())
}

/// Remove a user-set tag from every key; names left unused are deleted.
pub fn remove(conn: &Connection, keys: &[String], kind: TagKind, name: &str) -> Result<(), IndexError> {
    let Some(name) = normalize(name) else { return Ok(()) };
    let tx = conn.unchecked_transaction()?;
    for key in keys {
        tx.execute(
            "DELETE FROM node_tags WHERE tag_key = ?1 AND tag_id IN (SELECT id FROM tags WHERE kind = ?2 AND name = ?3)",
            params![key, kind.as_str(), name],
        )?;
    }
    prune(&tx)?;
    tx.commit()?;
    Ok(())
}

/// Hide a generated tag on every key (not to be confused with hiding an item: that is the
/// `hidden` flag, set with `add`).
pub fn hide(conn: &Connection, keys: &[String], kind: TagKind, name: &str) -> Result<(), IndexError> {
    if kind == TagKind::Hidden {
        return Err(IndexError::Invalid("the hidden flag is not a generated tag".into()));
    }
    let Some(name) = normalize(name) else {
        return Err(IndexError::Invalid("a tag name can't be empty".into()));
    };
    check_flag(kind, &name)?;
    let tx = conn.unchecked_transaction()?;
    for key in keys {
        tx.execute(
            "INSERT OR IGNORE INTO hidden_tags(tag_key, kind, name) VALUES (?1, ?2, ?3)",
            params![key, kind.as_str(), name],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Show a hidden generated tag again on every key.
pub fn unhide(conn: &Connection, keys: &[String], kind: TagKind, name: &str) -> Result<(), IndexError> {
    let Some(name) = normalize(name) else { return Ok(()) };
    let tx = conn.unchecked_transaction()?;
    for key in keys {
        tx.execute(
            "DELETE FROM hidden_tags WHERE tag_key = ?1 AND kind = ?2 AND name = ?3",
            params![key, kind.as_str(), name],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// The user-set names in use, sorted by (kind, name).
pub fn names(conn: &Connection) -> Result<Vec<(TagKind, String)>, IndexError> {
    let mut st = conn.prepare("SELECT DISTINCT t.kind, t.name FROM tags t JOIN node_tags nt ON nt.tag_id = t.id")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (kind, name) = row?;
        if let Some(kind) = parse_kind(&kind) {
            out.push((kind, name));
        }
    }
    out.sort();
    Ok(out)
}
