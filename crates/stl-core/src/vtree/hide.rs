//! Hidden items: the set of real paths the user hid, and which nodes of a view that covers.
//! Not to be confused with hidden *tags* (`UserTags::hidden`): those are generated tags the user
//! removed from a node. A hidden item is a file, folder, archive or model the user hid; it and
//! everything below it is left out unless "Show hidden" is on.
use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use super::tags::{Tag, TagKind, HIDDEN};
use super::{Counts, Node, NodeId, NodeKind, Tree, is_file_kind};

/// The tag keys (real paths) the user hid, with the prefix rule that makes hiding transitive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HiddenItems {
    keys: HashSet<String>,
}

impl HiddenItems {
    pub fn new(keys: impl IntoIterator<Item = String>) -> Self {
        HiddenItems { keys: keys.into_iter().collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Whether `key` is hidden or lies below a hidden key: the key itself, or a prefix of it cut
    /// before a `\` (a folder) or a `!` (an archive boundary).
    pub fn covers(&self, key: &str) -> bool {
        if self.keys.is_empty() {
            return false;
        }
        self.keys.contains(key) || key.match_indices(['\\', '!']).any(|(i, _)| self.keys.contains(&key[..i]))
    }

    /// The node is hidden by what its real paths say: it has tag keys and every one is covered.
    /// A Models node merged from several places is only hidden when all of them are.
    pub fn is_hidden(&self, n: &Node) -> bool {
        !self.keys.is_empty() && !n.info.tag_keys.is_empty() && n.info.tag_keys.iter().all(|k| self.covers(k))
    }

    /// The node itself was hidden (the Hidden checkbox is on): every one of its keys is hidden.
    pub fn is_own(&self, n: &Node) -> bool {
        !self.keys.is_empty() && !n.info.tag_keys.is_empty() && n.info.tag_keys.iter().all(|k| self.keys.contains(k))
    }

    /// A number that is the same for the same set of keys, to tell whether cached counts are stale.
    pub fn fingerprint(&self) -> u64 {
        let mut keys: Vec<&String> = self.keys.iter().collect();
        keys.sort();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        keys.hash(&mut h);
        h.finish()
    }

    /// The tags to feed a search: `own` plus the Hidden flag when the node is hidden, so the flag
    /// is inherited down the walk like the Supported flag.
    pub fn with_flag(&self, n: &Node, mut own: Vec<Tag>) -> Vec<Tag> {
        if self.is_hidden(n) {
            own.push(Tag { kind: TagKind::Hidden, name: HIDDEN.to_string(), by_user: true });
        }
        own
    }
}

/// How an item relates to hiding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HideState {
    /// The item itself is hidden (solid dot, box checked).
    Own,
    /// Hidden through a folder above it or its real path (dotted dot).
    Inherited,
}

impl HideState {
    pub fn as_str(self) -> &'static str {
        match self {
            HideState::Own => "own",
            HideState::Inherited => "inherited",
        }
    }
}

/// The hide state of node `n` listed under a folder that is hidden when `above` is true.
pub fn hide_state(hidden: &HiddenItems, n: &Node, above: bool) -> Option<HideState> {
    if hidden.is_own(n) {
        Some(HideState::Own)
    } else if above || hidden.is_hidden(n) {
        Some(HideState::Inherited)
    } else {
        None
    }
}

/// Counts with the hidden subtrees left out: a hidden child adds nothing to a visible parent. A
/// hidden node keeps the counts of what it holds, so a hidden search hit still shows them.
pub fn counts_visible(t: &Tree, hidden: &HiddenItems) -> Vec<Counts> {
    super::counts_skipping(t, &|parent, child| !hidden.is_hidden(parent) && hidden.is_hidden(child))
}

/// Files (leaves) at or below `id` that `include` accepts, a Models node shared by two parents
/// counted once per call.
pub fn leaf_count(t: &Tree, id: NodeId, include: &dyn Fn(&Node) -> bool) -> u32 {
    let mut n = 0;
    let mut stack = vec![id];
    while let Some(i) = stack.pop() {
        let node = &t.nodes[i];
        if is_file_kind(node.kind) {
            if node.kind != NodeKind::Locked && node.info.entry_id.is_some() {
                n += 1;
            }
        } else {
            stack.extend(node.children.iter().copied().filter(|&c| include(&t.nodes[c])));
        }
    }
    n
}
