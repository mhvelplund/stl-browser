//! Name search over a view tree: Free (letters in order), Word (substring) and Regexp, with
//! the matched char ranges for highlighting.
use std::cell::RefCell;
use std::collections::HashSet;

use regex::{Regex, RegexBuilder};

use super::tags::{Flag, Tag, TagKind};
use super::{is_file_kind, Node, NodeId, NodeKind, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Free,
    Word,
    Regexp,
}

/// Which node text is matched: the lowercase display `name`, or the `label` with its case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Label,
}

pub struct Matcher {
    query: Vec<char>,
    mode: Mode,
    case_sensitive: bool,
    re: Option<Regex>,
}

impl Matcher {
    /// Fails only for a bad regexp.
    pub fn new(query: &str, mode: Mode, case_sensitive: bool) -> Result<Matcher, String> {
        let re = match mode {
            Mode::Regexp => Some(RegexBuilder::new(query).case_insensitive(!case_sensitive).build().map_err(|e| e.to_string())?),
            _ => None,
        };
        Ok(Matcher { query: query.chars().collect(), mode, case_sensitive, re })
    }

    fn same(&self, a: char, b: char) -> bool {
        a == b || (!self.case_sensitive && a.to_lowercase().eq(b.to_lowercase()))
    }

    /// The matched char ranges `[start, end)` in `text`, or `None` when it doesn't match.
    pub fn find(&self, text: &str) -> Option<Vec<(usize, usize)>> {
        if let Some(re) = &self.re {
            let m = re.find(text)?;
            let start = text[..m.start()].chars().count();
            let len = m.as_str().chars().count();
            return Some(if len == 0 { vec![] } else { vec![(start, start + len)] });
        }
        let chars: Vec<char> = text.chars().collect();
        let q = &self.query;
        match self.mode {
            Mode::Word => (0..=chars.len().checked_sub(q.len())?)
                .find(|&i| q.iter().zip(&chars[i..]).all(|(&a, &b)| self.same(a, b)))
                .map(|i| if q.is_empty() { vec![] } else { vec![(i, i + q.len())] }),
            _ => {
                let mut ranges: Vec<(usize, usize)> = Vec::new();
                let mut at = 0;
                for &c in q {
                    let i = at + chars[at..].iter().position(|&t| self.same(c, t))?;
                    match ranges.last_mut() {
                        Some(r) if r.1 == i => r.1 = i + 1,
                        _ => ranges.push((i, i + 1)),
                    }
                    at = i + 1;
                }
                Some(ranges)
            }
        }
    }
}

pub struct Hit {
    pub id: NodeId,
    /// The segments of the hit's parent folder, from the tree root.
    pub parent: Vec<String>,
    /// Char ranges into the node's `name`; empty when they can't be mapped there.
    pub marks: Vec<(usize, usize)>,
    /// What the hit inherits: the scope's start plus the tags of every folder from there to its
    /// parent (the parent's own tags included).
    pub inherited: Inherited,
}

/// The tags a node inherits from its ancestors, and the kinds a user-set tag overrode (which
/// mask generated tags of that kind below; flags are never overridden, they only turn on).
#[derive(Debug, Clone, Default)]
pub struct Inherited {
    tags: HashSet<Tag>,
    overridden: HashSet<TagKind>,
}

impl Inherited {
    fn visible<'a>(&'a self, own: &'a [Tag]) -> impl Iterator<Item = &'a Tag> {
        own.iter().filter(|t| t.by_user || !self.overridden.contains(&t.kind))
    }

    /// What a child of a node with these own (effective) tags inherits. A kind the node sets by
    /// user also drops the generated tags of that kind it inherited.
    pub fn push(&self, own: &[Tag]) -> Inherited {
        let mut next = self.clone();
        let set: Vec<TagKind> = own.iter().filter(|t| t.by_user && t.kind != TagKind::User && Flag::of_kind(t.kind).is_none()).map(|t| t.kind).collect();
        next.tags.retain(|t| t.by_user || !set.contains(&t.kind));
        next.tags.extend(self.visible(own).cloned());
        next.overridden.extend(set);
        next
    }

    /// Everything inherited, sorted by (kind, name). The Hidden flag isn't a tag; see `is_hidden`.
    pub fn tags(&self) -> Vec<Tag> {
        let mut all: Vec<Tag> = self.tags.iter().filter(|t| t.kind != TagKind::Hidden).cloned().collect();
        all.sort();
        all
    }

    /// `own` without the generated tags of a kind a user-set value above overrode: what the
    /// node shows as its own under these ancestors.
    pub fn visible_own(&self, own: &[Tag]) -> Vec<Tag> {
        self.visible(own).cloned().collect()
    }

    /// `(visible own tags, inherited tags the node doesn't already have)` for a node with these
    /// own (effective) tags under the ancestors this was built from. A tag counts as already had
    /// when `own` holds the same (kind, name); both lists are sorted by (kind, name).
    pub fn split(&self, own: &[Tag]) -> (Vec<Tag>, Vec<Tag>) {
        let mut visible = self.visible_own(own);
        visible.sort();
        let mut extra: Vec<Tag> = Vec::new();
        for t in self.tags() {
            if visible.iter().any(|v| v.kind == t.kind && v.name == t.name) {
                continue;
            }
            // the same (kind, name) both user-set and generated above: show the user-set one
            match extra.last_mut() {
                Some(last) if last.kind == t.kind && last.name == t.name => last.by_user |= t.by_user,
                _ => extra.push(t),
            }
        }
        (visible, extra)
    }

    /// Whether `own` plus what was inherited covers every term. Flags are searched with their
    /// own prefix, so `tag:` terms skip them.
    pub fn covers(&self, own: &[Tag], terms: &[String]) -> bool {
        terms.iter().all(|term| {
            self.tags.iter().chain(self.visible(own)).any(|t| &t.name == term && Flag::of_kind(t.kind).is_none())
        })
    }

    /// Whether a folder above hides what it holds (the walk adds the Hidden flag for hidden folders).
    pub fn is_hidden(&self) -> bool {
        self.tags.iter().any(|t| t.kind == TagKind::Hidden)
    }

    /// Whether the node, with `own` and what was inherited, has the flag on.
    pub fn has_flag(&self, own: &[Tag], flag: Flag) -> bool {
        self.tags.iter().chain(self.visible(own)).any(|t| t.kind == flag.kind() && t.name == flag.name())
    }

    /// Inherited set at the folder `path` (the root to that folder, the folder's own tags included).
    pub fn along(t: &Tree, path: &[String], own: &dyn Fn(NodeId) -> Vec<Tag>) -> Inherited {
        let mut inh = Inherited::default();
        let mut node = 0;
        for part in path {
            let part = part.to_lowercase();
            match t.nodes[node].children.iter().find(|&&c| t.nodes[c].name == part && !is_file_kind(t.nodes[c].kind)) {
                Some(&c) => {
                    inh = inh.push(&own(c));
                    node = c;
                }
                None => break,
            }
        }
        inh
    }
}

/// The tag and flag terms of a search and how to read a node's own tags.
pub struct TagFilter<'a> {
    pub terms: &'a [String],
    /// `supported:yes|no` terms: the flag and whether it must be on.
    pub flags: &'a [(Flag, bool)],
    pub own: &'a dyn Fn(NodeId) -> Vec<Tag>,
    /// What the search root already inherits.
    pub start: Inherited,
}

struct Ctx<'a> {
    m: Option<&'a Matcher>,
    field: Field,
    keep: &'a dyn Fn(&Node) -> bool,
    tags: &'a TagFilter<'a>,
    limit: usize,
    /// Per node, for `no` terms: (bit per `Flag::ALL` on somewhere in its subtree, holds a printable file).
    sub: RefCell<Vec<Option<(u32, bool)>>>,
}

/// A file that gets variant tags: a model or scene.
fn printable(n: &Node) -> bool {
    n.kind == NodeKind::File && matches!(n.info.file_kind.as_deref(), Some("model" | "scene"))
}

impl Ctx<'_> {
    /// What the subtree of `id` (the node itself included) holds; memoised, since the Models
    /// tree is a DAG and the answer doesn't depend on the path.
    fn subtree(&self, t: &Tree, id: NodeId) -> (u32, bool) {
        if let Some(r) = self.sub.borrow()[id] {
            return r;
        }
        let own = (self.tags.own)(id);
        let mut mask = 0u32;
        for (i, f) in Flag::ALL.iter().enumerate() {
            if f.is_on(&own) {
                mask |= 1 << i;
            }
        }
        let mut any = printable(&t.nodes[id]);
        for &c in &t.nodes[id].children {
            let (m, p) = self.subtree(t, c);
            (mask, any) = (mask | m, any | p);
        }
        self.sub.borrow_mut()[id] = Some((mask, any));
        (mask, any)
    }

    /// Whether the node passes every flag term. `no` needs the flag off here and below, and a
    /// printable file to be unsupported.
    fn flags_pass(&self, t: &Tree, id: NodeId, own: &[Tag], inh: &Inherited) -> bool {
        self.tags.flags.iter().all(|&(flag, want)| {
            let on = inh.has_flag(own, flag);
            if want {
                return on;
            }
            if on {
                return false;
            }
            // hidden:no is just "not hidden": no look below, no printable file needed
            if flag == Flag::Hidden {
                return true;
            }
            let (mask, any) = self.subtree(t, id);
            let bit = Flag::ALL.iter().position(|&f| f == flag).unwrap_or(0);
            mask & (1 << bit) == 0 && any
        })
    }
}

/// The descendants of `root` (at `root_path`) that match, depth-first in tree order, at most
/// `limit` of them; `true` when more were left out. A node failing `keep` is skipped with
/// everything below it. A hit needs a name match (when `m` is given) and every tag and flag
/// term; with no matcher, a hit is the topmost passing node and the walk doesn't descend into
/// it, and with neither matcher nor terms there are no hits. `supported:yes` passes a node that
/// has the flag or inherits it; `supported:no` one with no flag on it, above it or below it that
/// holds a printable file. `hidden:yes` / `hidden:no` pass nodes that are / are not hidden, here
/// or above.
#[allow(clippy::too_many_arguments)]
pub fn search(
    t: &Tree,
    root: NodeId,
    root_path: &[String],
    m: Option<&Matcher>,
    field: Field,
    keep: &dyn Fn(&Node) -> bool,
    tags: &TagFilter,
    limit: usize,
) -> (Vec<Hit>, bool) {
    let mut hits = Vec::new();
    if m.is_none() && tags.terms.is_empty() && tags.flags.is_empty() {
        return (hits, false);
    }
    let mut path = root_path.to_vec();
    let sub = RefCell::new(if tags.flags.iter().any(|f| !f.1) { vec![None; t.nodes.len()] } else { Vec::new() });
    let ctx = Ctx { m, field, keep, tags, limit, sub };
    let truncated = walk(t, root, &mut path, &ctx, &mut Chain::default(), &mut hits);
    (hits, truncated)
}

/// The folders from the scope down to the one being walked, with what each adds to the
/// inherited set, filled in on demand: without tag terms no node needs it, only a hit does,
/// and the folders above the next hit usually served the last one too.
#[derive(Default)]
struct Chain {
    ids: Vec<NodeId>,
    /// `inh[i]`: the set after `ids[i]`; never longer than `ids`.
    inh: Vec<Inherited>,
}

impl Chain {
    /// What the walked folder's children inherit.
    fn current<'a>(&'a mut self, cx: &'a Ctx) -> &'a Inherited {
        while self.inh.len() < self.ids.len() {
            let next = self.inh.last().unwrap_or(&cx.tags.start).push(&(cx.tags.own)(self.ids[self.inh.len()]));
            self.inh.push(next);
        }
        self.inh.last().unwrap_or(&cx.tags.start)
    }

    /// Step into `id`; `own` are its tags when the caller has them already.
    fn enter(&mut self, cx: &Ctx, id: NodeId, own: Option<&[Tag]>) {
        if let Some(own) = own {
            let next = self.current(cx).push(own);
            self.ids.push(id);
            self.inh.push(next);
        } else {
            self.ids.push(id);
        }
    }

    fn leave(&mut self) {
        self.ids.pop();
        self.inh.truncate(self.ids.len());
    }
}

fn walk(t: &Tree, id: NodeId, path: &mut Vec<String>, cx: &Ctx, chain: &mut Chain, hits: &mut Vec<Hit>) -> bool {
    for &c in &t.nodes[id].children {
        let n = &t.nodes[c];
        if !(cx.keep)(n) {
            continue;
        }
        // without tag terms nothing reads the tags, so skip the (costly) lookup
        let by_tags = !cx.tags.terms.is_empty() || !cx.tags.flags.is_empty();
        let own = if by_tags { (cx.tags.own)(c) } else { Vec::new() };
        let covered = !by_tags || {
            let inh = chain.current(cx);
            inh.covers(&own, cx.tags.terms) && cx.flags_pass(t, c, &own, inh)
        };
        let mut marks = None;
        match cx.m {
            Some(m) => {
                let text = match cx.field {
                    Field::Name => &n.name,
                    Field::Label => &n.label,
                };
                if covered {
                    marks = m.find(text);
                }
            }
            None => marks = covered.then(Vec::new),
        }
        if let Some(marks) = marks {
            if hits.len() == cx.limit {
                return true;
            }
            // a label's ranges fit the name when the name is the label lowercased (plus a suffix)
            // and lowercasing kept the char count
            let fits = cx.field == Field::Name || {
                let lower = n.label.to_lowercase();
                n.name.starts_with(&lower) && lower.chars().count() == n.label.chars().count()
            };
            hits.push(Hit { id: c, parent: path.clone(), marks: if fits { marks } else { vec![] }, inherited: chain.current(cx).clone() });
            if cx.m.is_none() {
                continue;
            }
        }
        if n.children.is_empty() {
            continue;
        }
        path.push(n.name.clone());
        chain.enter(cx, c, by_tags.then_some(own.as_slice()));
        let full = walk(t, c, path, cx, chain, hits);
        chain.leave();
        path.pop();
        if full {
            return true;
        }
    }
    false
}
