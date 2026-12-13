//! Tags: the model, generated variant tags, user overrides and the `tag:` search syntax.
use std::collections::HashMap;

use super::{Node, NodeId, NodeKind, Tree};

/// The tag kinds; the derived order is the dot order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TagKind {
    User,
    Support,
    Creator,
    Edition,
    /// The Hidden flag: the user hid the item (see `hide`). Never generated, and not an ordinary tag.
    Hidden,
}

impl TagKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TagKind::User => "user",
            TagKind::Support => "support",
            TagKind::Creator => "creator",
            TagKind::Edition => "edition",
            TagKind::Hidden => "hidden",
        }
    }

    pub fn parse(s: &str) -> Option<TagKind> {
        Some(match s {
            "user" => TagKind::User,
            "support" => TagKind::Support,
            "creator" => TagKind::Creator,
            "edition" => TagKind::Edition,
            "hidden" => TagKind::Hidden,
            _ => return None,
        })
    }

    /// Editions are generated only.
    pub fn settable(self) -> bool {
        self != TagKind::Edition
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Tag {
    pub kind: TagKind,
    pub name: String,
    pub by_user: bool,
}

/// Trim, lowercase and collapse whitespace runs; `None` for an empty name.
pub fn normalize(name: &str) -> Option<String> {
    let n = name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    (!n.is_empty()).then_some(n)
}

/// The user-data key of a real path: `r:` + lowercase, `/` as `\`, no trailing `\`.
pub fn tag_key(real: &str) -> String {
    format!("r:{}", real.replace('/', "\\").trim_end_matches('\\').to_lowercase())
}

/// One key per real path of the node, deduped.
pub fn tag_keys(n: &Node) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for r in &n.real {
        let k = tag_key(r);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    keys
}

/// Store each node's tag keys, and the owner of each shadowed node: one whose keys are all
/// among its parent's (an `images` folder, a logical variant, a part folder). Its owner is the
/// parent's owner when the parent is shadowed too, else the parent. Top-down, so in the DAG an
/// inner-root volume makes, the first parent reached wins.
pub fn link_tags(t: &mut Tree) {
    for n in &mut t.nodes {
        n.info.tag_keys = tag_keys(n);
        n.info.tag_owner = None;
    }
    let mut seen = vec![false; t.nodes.len()];
    seen[0] = true;
    let mut queue = std::collections::VecDeque::from([0]);
    while let Some(id) = queue.pop_front() {
        for c in t.nodes[id].children.clone() {
            if std::mem::replace(&mut seen[c], true) {
                continue;
            }
            let (parent, child) = (&t.nodes[id].info, &t.nodes[c].info);
            if !child.tag_keys.is_empty() && child.tag_keys.iter().all(|k| parent.tag_keys.contains(k)) {
                t.nodes[c].info.tag_owner = Some(t.nodes[id].info.tag_owner.unwrap_or(id));
            }
            queue.push_back(c);
        }
    }
}

/// Refuse a tag edit on a shadowed node: its folders carry its owner's tags.
pub fn check_writable(t: &Tree, id: NodeId) -> Result<(), String> {
    match t.nodes[id].info.tag_owner {
        Some(o) => {
            let owner = &t.nodes[o].name;
            Err(format!("{} shares its folder with {owner}; tag {owner} instead", t.nodes[id].name))
        }
        None => Ok(()),
    }
}

/// The name of the one tag of the `support` kind: the Supported flag.
pub const SUPPORTED: &str = "supported";

/// The name of the one tag of the `hidden` kind: the Hidden flag.
pub const HIDDEN: &str = "hidden";

/// A yes/no attribute stored as a tag of its own kind, searched with `<key>:yes|no`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flag {
    Supported,
    /// The user hid the item. Unlike Supported it never shows as an ordinary tag; see `hide`.
    Hidden,
}

impl Flag {
    pub const ALL: [Flag; 2] = [Flag::Supported, Flag::Hidden];

    pub fn kind(self) -> TagKind {
        match self {
            Flag::Supported => TagKind::Support,
            Flag::Hidden => TagKind::Hidden,
        }
    }

    /// The tag name that means the flag is on.
    pub fn name(self) -> &'static str {
        match self {
            Flag::Supported => SUPPORTED,
            Flag::Hidden => HIDDEN,
        }
    }

    /// The search prefix, without the colon.
    pub fn key(self) -> &'static str {
        match self {
            Flag::Supported => "supported",
            Flag::Hidden => "hidden",
        }
    }

    pub fn parse(s: &str) -> Option<Flag> {
        Flag::ALL.into_iter().find(|f| f.key().eq_ignore_ascii_case(s))
    }

    pub fn of_kind(kind: TagKind) -> Option<Flag> {
        Flag::ALL.into_iter().find(|f| f.kind() == kind)
    }

    /// Whether `tags` have the flag on.
    pub fn is_on(self, tags: &[Tag]) -> bool {
        tags.iter().any(|t| t.kind == self.kind() && t.name == self.name())
    }
}

/// Generated tags of a variant label such as `supported+25mm`: the Supported flag when an atom
/// is `supported`, `lychee` or `chitubox`, unless the label also says `unsupported`.
pub fn variant_tags(label: &str) -> Vec<Tag> {
    let atoms: Vec<String> = label.split('+').map(|a| a.trim().to_lowercase()).collect();
    let on = atoms.iter().any(|a| matches!(a.as_str(), "supported" | "lychee" | "chitubox"));
    if on && !atoms.iter().any(|a| a == "unsupported") {
        vec![Tag { kind: TagKind::Support, name: SUPPORTED.to_string(), by_user: false }]
    } else {
        Vec::new()
    }
}

/// The tags every one of `sets` has; empty when there are no sets.
fn common(sets: &[&Vec<Tag>]) -> Vec<Tag> {
    let Some((first, rest)) = sets.split_first() else { return Vec::new() };
    first.iter().filter(|t| rest.iter().all(|s| s.contains(t))).cloned().collect()
}

/// Give each Files node without generated tags the tags its Models counterparts have in common:
/// leaves match on their `f:` key first, then every node matches on its real paths.
pub fn copy_tags(models: &Tree, files: &mut Tree) {
    let mut by_key: HashMap<&str, Vec<&Vec<Tag>>> = HashMap::new();
    let mut by_real: HashMap<String, Vec<&Vec<Tag>>> = HashMap::new();
    for n in models.nodes.iter().skip(1) {
        if n.key.starts_with("f:") {
            by_key.entry(n.key.as_str()).or_default().push(&n.info.tags);
        }
        let counts = match n.kind {
            NodeKind::Model | NodeKind::Variant | NodeKind::File => true,
            NodeKind::Group | NodeKind::Collection => !n.info.tags.is_empty(),
            _ => false,
        };
        if counts {
            for k in tag_keys(n) {
                by_real.entry(k).or_default().push(&n.info.tags);
            }
        }
    }
    for n in files.nodes.iter_mut().skip(1) {
        if !n.info.tags.is_empty() {
            continue;
        }
        if let Some(sets) = by_key.get(n.key.as_str()) {
            n.info.tags = common(sets);
            continue;
        }
        let mut sets: Vec<&Vec<Tag>> = Vec::new();
        for k in tag_keys(n) {
            if let Some(found) = by_real.get(&k) {
                sets.extend(found.iter().copied());
            }
        }
        // a node reached through several of its paths counts once per path; the intersection is unchanged
        n.info.tags = common(&sets);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedQuery {
    /// The name text: every term that is not a `tag:` or flag term, joined by single spaces.
    pub text: String,
    /// Normalised tag names.
    pub tags: Vec<String>,
    /// `supported:yes|no` terms: the flag and whether it must be on.
    pub flags: Vec<(Flag, bool)>,
}

/// Split `tag:x` / `tag:"x y"` and `supported:yes|no` terms from the name text.
pub fn parse_query(q: &str) -> ParsedQuery {
    let mut text: Vec<&str> = Vec::new();
    let mut tags = Vec::new();
    let mut flags = Vec::new();
    let mut rest = q;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let prefix = rest.split_once(':').map(|(p, _)| p).and_then(|p| {
            if p.eq_ignore_ascii_case("tag") {
                Some(None)
            } else {
                Flag::parse(p).map(Some)
            }
        });
        if let Some(flag) = prefix {
            let after = &rest[rest.find(':').unwrap() + 1..];
            let (value, tail) = if let Some(quoted) = after.strip_prefix('"') {
                quoted.split_once('"').unwrap_or((quoted, ""))
            } else {
                after.split_once(char::is_whitespace).unwrap_or((after, ""))
            };
            match flag {
                None => tags.extend(normalize(value)),
                Some(f) => match normalize(value).as_deref() {
                    Some("yes") => flags.push((f, true)),
                    Some("no") => flags.push((f, false)),
                    _ => {}
                },
            }
            rest = tail;
        } else {
            let (term, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            text.push(term);
            rest = tail;
        }
    }
    ParsedQuery { text: text.join(" "), tags, flags }
}

/// The user's tag edits, keyed by `tag_key`.
#[derive(Debug, Clone, Default)]
pub struct UserTags {
    /// Tag key -> user-set tags (`by_user = true`).
    pub set: HashMap<String, Vec<Tag>>,
    /// Tag key -> generated tags the user hid.
    pub hidden: HashMap<String, Vec<(TagKind, String)>>,
}

impl UserTags {
    /// The keys the user hid as items (the Hidden flag), not to be confused with `hidden` tags.
    pub fn hidden_items(&self) -> super::hide::HiddenItems {
        super::hide::HiddenItems::new(
            self.set.iter().filter(|(_, tags)| tags.iter().any(|t| t.kind == TagKind::Hidden)).map(|(k, _)| k.clone()),
        )
    }

    /// The node's own tags (the Hidden flag is not one): generated ones minus hidden tags and minus kinds the user overrode,
    /// plus the user-set ones, sorted by (kind, name). A shadowed node has its generated tags
    /// only: its folders' user tags and hides belong to its owner.
    pub fn effective(&self, n: &Node) -> Vec<Tag> {
        let mut out: Vec<Tag> = if n.info.tag_owner.is_some() {
            n.info.tags.clone()
        } else {
            let keys = &n.info.tag_keys;
            let user: Vec<&Tag> =
                keys.iter().filter_map(|k| self.set.get(k)).flatten().filter(|t| t.kind != TagKind::Hidden).collect();
            let hidden = self.hidden_pairs(keys);
            let mut out: Vec<Tag> = n
                .info
                .tags
                .iter()
                .filter(|t| !hidden.iter().any(|(k, name)| *k == t.kind && *name == t.name))
                .filter(|t| !user.iter().any(|u| u.kind == t.kind && u.kind != TagKind::User))
                .cloned()
                .collect();
            out.extend(user.into_iter().cloned());
            out
        };
        out.sort();
        out.dedup();
        out
    }

    /// The node's generated tags that the user hid (none for a shadowed node).
    pub fn hidden_of(&self, n: &Node) -> Vec<Tag> {
        if n.info.tag_owner.is_some() {
            return Vec::new();
        }
        let hidden = self.hidden_pairs(&n.info.tag_keys);
        let mut out: Vec<Tag> = n
            .info
            .tags
            .iter()
            .filter(|t| hidden.iter().any(|(k, name)| *k == t.kind && *name == t.name))
            .cloned()
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn hidden_pairs(&self, keys: &[String]) -> Vec<&(TagKind, String)> {
        keys.iter().filter_map(|k| self.hidden.get(k)).flatten().collect()
    }
}
