//! The archives of the index with the sizes and CRCs of their direct members, for finding
//! duplicates (`stl_core::vtree::dupes`). Read from `entries` in one pass; nothing is stored.
use std::collections::HashMap;

use rusqlite::Connection;
use stl_core::vtree::dupes::{Archive, Member};

use crate::scanstore::IndexError;

struct Row {
    path: String,
    chain: Vec<String>,
    member: Member,
}

/// Every archive that was listed: each outer archive and each nested archive that has members.
/// Locked archives, folder sources and sources that failed to list have no entries to read and
/// are left out. `Archive::key` is the node key the Files view gives the archive.
pub fn load(conn: &Connection) -> Result<Vec<Archive>, IndexError> {
    let mut st = conn.prepare(
        "SELECT s.id, s.path, e.path, e.chain, e.size, e.crc FROM entries e JOIN sources s ON s.id = e.source_id
         WHERE s.kind = 'archive' AND s.locked = 0 AND s.error IS NULL ORDER BY s.id, e.id",
    )?;
    let mut rows = st.query([])?;
    let mut out = Vec::new();
    let mut source: Option<(i64, String, Vec<Row>)> = None;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let chain: String = r.get(3)?;
        let row = Row {
            path: r.get(2)?,
            chain: serde_json::from_str(&chain).unwrap_or_default(),
            member: Member { size: r.get::<_, Option<i64>>(4)?.unwrap_or(0).max(0) as u64, crc: r.get::<_, Option<String>>(5)?.unwrap_or_default() },
        };
        match &mut source {
            Some((sid, _, rows)) if *sid == id => rows.push(row),
            _ => {
                if let Some((_, path, rows)) = source.take() {
                    archives_of(&path, rows, &mut out);
                }
                source = Some((id, r.get(1)?, vec![row]));
            }
        }
    }
    if let Some((_, path, rows)) = source {
        archives_of(&path, rows, &mut out);
    }
    Ok(out)
}

/// The archives of one source: the outer one, then each member that has members itself. The
/// entries of an archive are those whose chain is its own chain plus one.
fn archives_of(source_path: &str, rows: Vec<Row>, out: &mut Vec<Archive>) {
    let mut members: HashMap<Vec<String>, Vec<Member>> = HashMap::new();
    for r in &rows {
        if let Some((_, owner)) = r.chain.split_last() {
            members.entry(owner.to_vec()).or_default().push(r.member.clone());
        }
    }
    let mut at: HashMap<Vec<String>, usize> = HashMap::new();
    // the outer archive, then (listing order puts an archive's own entry before the ones in it) each member that has members
    let own = std::iter::once((Vec::new(), format!("f:{source_path}|")))
        .chain(rows.iter().map(|r| (r.chain.clone(), format!("f:{source_path}|{}", r.path))));
    for (chain, key) in own {
        let Some(m) = members.remove(&chain) else { continue };
        let parent = chain.split_last().and_then(|(_, owner)| at.get(owner).copied());
        at.insert(chain, out.len());
        out.push(Archive { key, parent, members: m });
    }
}
