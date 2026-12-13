//! Folder listings for the UI, served from the cached view trees, with each item's carousel:
//! an optional composite (slot 0) and the pictures nested in it.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use stl_core::vtree::filter::Shown;
use stl_core::vtree::hide::{HiddenItems, hide_state};
use stl_core::vtree::info::folder_info as folder_info_of;
use stl_core::vtree::search::{Field, Inherited, Matcher, Mode, TagFilter, search as vtree_search};
use stl_core::vtree::tags::{Flag, Tag, UserTags, copy_tags, link_tags, parse_query};
use stl_core::vtree::{Counts, Node, NodeId, NodeKind, Tree, counts, is_file_kind};
use stl_thumb::{ThumbKind, thumb_kind};
use stl_index::scanstore::IndexError;
use stl_index::views::{files_view, models_view};

use crate::state::Dupes;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(usize)]
pub enum View {
    Models,
    Files,
}

/// One view's tree with the counts of every node.
pub struct ViewTree {
    pub tree: Tree,
    pub counts: Vec<Counts>,
}

impl ViewTree {
    fn new(tree: Tree) -> Self {
        let counts = counts(&tree);
        ViewTree { tree, counts }
    }
}

/// How a listing, search or export treats hidden items (the Hidden flag; not hidden tags).
pub struct Hide {
    pub items: HiddenItems,
    /// Show hidden is on: hidden items are listed, dimmed.
    pub show: bool,
    /// The view's counts with the hidden subtrees left out; set when hidden items are left out.
    pub counts: Option<Arc<Vec<Counts>>>,
}

impl Hide {
    /// Nothing is hidden or left out.
    #[cfg(test)]
    pub fn none() -> Hide {
        Hide { items: HiddenItems::default(), show: true, counts: None }
    }

    /// Hidden items are left out: some are hidden and Show hidden is off.
    pub fn prunes(&self) -> bool {
        !self.show && !self.items.is_empty()
    }

    /// Whether `child` is left out of `parent`'s listing, counts, carousel and walks: it is hidden
    /// and the parent isn't (what a hidden folder holds is shown with it).
    pub fn skips(&self, parent: &Node, child: &Node) -> bool {
        self.prunes() && !self.items.is_hidden(parent) && self.items.is_hidden(child)
    }

    fn counts<'a>(&'a self, vt: &'a ViewTree) -> &'a [Counts] {
        self.counts.as_deref().map_or(&vt.counts, |c| c.as_slice())
    }

    /// `Tree::walk` that stops in front of a hidden folder, as if it didn't exist.
    pub fn walk(&self, t: &Tree, parts: &[String]) -> (NodeId, usize) {
        let mut node = 0;
        for (i, part) in parts.iter().enumerate() {
            let part = part.to_lowercase();
            match t.nodes[node].children.iter().find(|&&c| t.nodes[c].name == part) {
                Some(&c) if !is_file_kind(t.nodes[c].kind) && !self.skips(&t.nodes[node], &t.nodes[c]) => node = c,
                _ => return (node, i),
            }
        }
        (node, parts.len())
    }
}

pub struct Views {
    pub models: ViewTree,
    pub files: ViewTree,
    /// Every generated tag in the Models tree (distinct, sorted).
    pub generated: Vec<Tag>,
}

impl Views {
    pub fn get(&self, view: View) -> &ViewTree {
        match view {
            View::Models => &self.models,
            View::Files => &self.files,
        }
    }
}

pub fn build_views(conn: &Connection) -> Result<Views, IndexError> {
    let mut models = models_view(conn)?;
    let mut files = files_view(conn)?;
    copy_tags(&models, &mut files);
    link_tags(&mut models);
    link_tags(&mut files);
    let generated = generated_tags(&models);
    Ok(Views { models: ViewTree::new(models), files: ViewTree::new(files), generated })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub name: String,
    pub kind: &'static str,
    pub key: String,
    pub real: Vec<String>,
    pub badge: Option<String>,
    pub file_kind: Option<String>,
    pub openable: bool,
    /// Visible children.
    pub children: u32,
    pub models: u32,
    pub files: u32,
    pub images: u32,
    /// The composite's cells (2–4); empty when the item has no composite slot.
    pub composite: Vec<Thumb>,
    /// The pictures after the composite: nested images, else nested meshes; a file shows itself.
    pub pics: Vec<Thumb>,
    /// The chosen slot in `[composite?] ++ pics`.
    pub slot: usize,
    /// `"own"` when the item is hidden itself, `"inherited"` when a folder above or its real
    /// path hides it (listed only with Show hidden on, or as a `hidden:` search hit).
    pub hide: Option<&'static str>,
    /// The item's own effective tags as visible under its ancestors: generated tags of a kind a
    /// folder above set by the user are left out.
    pub tags: Vec<TagView>,
    /// What it inherits from the folders above, minus what it has itself (same kind and name);
    /// sorted by kind, then name.
    pub inherited: Vec<TagView>,
}

/// A tag as the UI sees it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TagView {
    pub kind: String,
    pub name: String,
    pub by_user: bool,
}

impl From<&Tag> for TagView {
    fn from(t: &Tag) -> Self {
        TagView { kind: t.kind.as_str().to_string(), name: t.name.clone(), by_user: t.by_user }
    }
}

/// A tag a node gets from the folder `from` (path segments).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InheritedTag {
    pub tag: TagView,
    pub from: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct NodeTags {
    pub own: Vec<TagView>,
    pub inherited: Vec<InheritedTag>,
    /// Generated tags the user hid on this node.
    pub hidden: Vec<TagView>,
    /// The Hidden flag (hidden items, not hidden tags): `"own"` when the node is hidden itself,
    /// `"inherited"` when a folder above or its real path hides it.
    pub hide: Option<String>,
    /// The folder (path segments) above that hides it, when there is one.
    pub hide_from: Option<Vec<String>>,
    /// For a node that shares its folder with the node above, the one to tag instead.
    pub owner: Option<Owner>,
}

/// An item the UI points at: `name` in the folder at `path` (`name == ""` is that folder).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub path: Vec<String>,
    pub name: String,
}

/// A node by its name and the path of the folder that lists it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub name: String,
    pub path: Vec<String>,
}

fn tag_views(tags: &[Tag]) -> Vec<TagView> {
    tags.iter().map(TagView::from).collect()
}

/// The node at `(path, name)`; `name == ""` is the folder at `path` itself. `ancestors` are the
/// nodes above it from the root, each with the path segments that lead to it.
pub struct Located {
    pub id: NodeId,
    pub ancestors: Vec<(NodeId, Vec<String>)>,
}

pub fn locate_node(views: &Views, view: View, path: &[String], name: &str) -> Result<Located, String> {
    let t = &views.get(view).tree;
    let gone = || format!("{} no longer exists", if name.is_empty() { path.last().map_or("the library", String::as_str) } else { name });
    let mut chain = vec![(0, Vec::new())];
    for (i, part) in path.iter().enumerate() {
        let part = part.to_lowercase();
        let cur = chain[i].0;
        match t.nodes[cur].children.iter().find(|&&c| t.nodes[c].name == part && !is_file_kind(t.nodes[c].kind)) {
            Some(&c) => chain.push((c, path[..=i].to_vec())),
            None => return Err(gone()),
        }
    }
    if name.is_empty() {
        let (id, _) = chain.pop().expect("chain has the root");
        return Ok(Located { id, ancestors: chain });
    }
    let name = name.to_lowercase();
    let id = t.nodes[chain[chain.len() - 1].0]
        .children
        .iter()
        .copied()
        .find(|&c| t.nodes[c].name == name)
        .ok_or_else(gone)?;
    Ok(Located { id, ancestors: chain })
}

/// A node's own, inherited and hidden tags.
pub fn node_tags(views: &Views, view: View, path: &[String], name: &str, user: &UserTags) -> Result<NodeTags, String> {
    let t = &views.get(view).tree;
    let at = locate_node(views, view, path, name)?;
    let items = user.hidden_items();
    let mut inherited = Vec::new();
    let mut hide_from = None;
    for (id, from) in &at.ancestors {
        for tag in user.effective(&t.nodes[*id]) {
            inherited.push(InheritedTag { tag: TagView::from(&tag), from: from.clone() });
        }
        if hide_from.is_none() && items.is_hidden(&t.nodes[*id]) {
            hide_from = Some(from.clone());
        }
    }
    let hide = hide_state(&items, &t.nodes[at.id], hide_from.is_some()).map(|h| h.as_str().to_string());
    Ok(NodeTags {
        hide,
        hide_from,
        own: tag_views(&user.effective(&t.nodes[at.id])),
        inherited,
        hidden: tag_views(&user.hidden_of(&t.nodes[at.id])),
        owner: t.nodes[at.id].info.tag_owner.map(|o| owner(t, &at, o)),
    })
}

/// The owner `o` of the located node: found among its ancestors (the path the user came by),
/// else along the first path from the root.
fn owner(t: &Tree, at: &Located, o: NodeId) -> Owner {
    let path = match at.ancestors.iter().find(|(id, _)| *id == o) {
        Some((_, from)) => from[..from.len() - 1].to_vec(),
        None => path_to(t, o).unwrap_or_default(),
    };
    Owner { name: t.nodes[o].name.clone(), path }
}

/// The segments of the folder that lists `target`, on the first path from the root.
fn path_to(t: &Tree, target: NodeId) -> Option<Vec<String>> {
    fn go(t: &Tree, id: NodeId, target: NodeId, path: &mut Vec<String>) -> bool {
        for &c in &t.nodes[id].children {
            if c == target {
                return true;
            }
            path.push(t.nodes[c].name.clone());
            if go(t, c, target, path) {
                return true;
            }
            path.pop();
        }
        false
    }
    let mut path = Vec::new();
    go(t, 0, target, &mut path).then_some(path)
}

/// Every generated tag in a tree (distinct, `by_user` false).
fn generated_tags(t: &Tree) -> Vec<Tag> {
    let mut all: Vec<Tag> = t.nodes.iter().flat_map(|n| n.info.tags.iter().cloned()).collect();
    all.sort();
    all.dedup();
    all
}

/// A file that has (or will get) a thumbnail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Thumb {
    pub entry_id: i64,
    /// Its `f:` key: what a saved selection stores.
    pub key: String,
}

/// The saved selection that means "slot 0, the composite".
pub const COMPOSITE: &str = "composite";
const MAX_IMAGES: usize = 11;
const MAX_MESHES: usize = 6;
const CELLS: usize = 4;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub view: View,
    /// The segments actually listed: a prefix of the request when part of it no longer exists.
    pub path: Vec<String>,
    /// `""` at the root.
    pub name: String,
    /// The listed folder's node key (what a saved thumbnail choice is stored under).
    pub key: String,
    pub real: Vec<String>,
    pub models: u32,
    pub files: u32,
    pub images: u32,
    pub items: Vec<Item>,
}

fn kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Root => "root",
        NodeKind::Volume => "volume",
        NodeKind::Collection => "collection",
        NodeKind::Group => "group",
        NodeKind::Model => "model",
        NodeKind::Images => "images",
        NodeKind::Docs => "docs",
        NodeKind::Variant => "variant",
        NodeKind::Part => "part",
        NodeKind::Folder => "folder",
        NodeKind::Archive => "archive",
        NodeKind::File => "file",
        NodeKind::Image => "image",
        NodeKind::Locked => "locked",
    }
}

/// Both views list folders, archives and the files whose ending is shown (`config.yaml`).
pub(crate) fn visible(shown: &Shown, n: &Node) -> bool {
    shown.shows(n)
}

fn leaf_thumb(n: &Node) -> Option<(ThumbKind, Thumb)> {
    if !is_file_kind(n.kind) {
        return None;
    }
    Some((thumb_kind(&n.name)?, Thumb { entry_id: n.info.entry_id?, key: n.key.clone() }))
}

/// The file with this key below `id`, if it has a thumbnail.
fn find_leaf(t: &Tree, id: NodeId, key: &str, hide: &Hide) -> Option<(ThumbKind, Thumb)> {
    let mut stack = vec![id];
    while let Some(n) = stack.pop() {
        let node = &t.nodes[n];
        if is_file_kind(node.kind) {
            if node.key == key {
                return leaf_thumb(node);
            }
        } else {
            stack.extend(node.children.iter().rev().filter(|&&c| !hide.skips(node, &t.nodes[c])));
        }
    }
    None
}

/// The picture saved for folder `id`, if it is still a file below it (`composite` is not one).
fn chosen_pic(t: &Tree, id: NodeId, selected: &HashMap<String, String>, hide: &Hide) -> Option<(ThumbKind, Thumb)> {
    let key = selected.get(&t.nodes[id].key).filter(|k| *k != COMPOSITE)?;
    find_leaf(t, id, key, hide)
}

/// The images and meshes below `id` (up to their caps), depth-first in tree order, one per
/// entry. A folder below with a saved picture stands for itself with just that picture.
fn nested(t: &Tree, id: NodeId, selected: &HashMap<String, String>, hide: &Hide) -> (Vec<Thumb>, Vec<Thumb>) {
    let (mut images, mut meshes, mut seen) = (Vec::new(), Vec::new(), HashSet::new());
    let mut stack: Vec<NodeId> = t.nodes[id].children.iter().rev().copied().filter(|&c| !hide.skips(&t.nodes[id], &t.nodes[c])).collect();
    while let Some(n) = stack.pop() {
        if images.len() >= MAX_IMAGES && meshes.len() >= MAX_MESHES {
            break;
        }
        let node = &t.nodes[n];
        let found = if is_file_kind(node.kind) { leaf_thumb(node) } else { chosen_pic(t, n, selected, hide) };
        match found {
            Some((kind, th)) => {
                let (list, cap) = match kind {
                    ThumbKind::Image => (&mut images, MAX_IMAGES),
                    // a scene's own preview pictures the model like a render does
                    ThumbKind::Mesh | ThumbKind::Preview => (&mut meshes, MAX_MESHES),
                };
                if list.len() < cap && seen.insert(th.entry_id) {
                    list.push(th);
                }
            }
            None if !is_file_kind(node.kind) => stack.extend(node.children.iter().rev().filter(|&&c| !hide.skips(node, &t.nodes[c]))),
            None => {}
        }
    }
    (images, meshes)
}

/// A node's pictures: a file shows itself; a folder its nested images (the hero first if it
/// lives elsewhere), then its nested meshes. A saved picture deeper down than those comes first.
fn pics(t: &Tree, id: NodeId, selected: &HashMap<String, String>, hide: &Hide) -> Vec<Thumb> {
    let n = &t.nodes[id];
    if is_file_kind(n.kind) {
        return leaf_thumb(n).map(|(_, th)| vec![th]).unwrap_or_default();
    }
    let (mut images, meshes) = nested(t, id, selected, hide);
    if let (Some(entry_id), Some(key)) = (n.info.hero_entry_id, &n.info.hero_key) {
        if !images.iter().any(|p| p.entry_id == entry_id) {
            images.insert(0, Thumb { entry_id, key: key.clone() });
            images.truncate(MAX_IMAGES);
        }
    }
    images.extend(meshes);
    if let Some((_, th)) = chosen_pic(t, id, selected, hide) {
        if !images.iter().any(|p| p.entry_id == th.entry_id) {
            images.insert(0, th);
        }
    }
    images
}

fn hero_index(n: &Node, pics: &[Thumb]) -> Option<usize> {
    n.info.hero_entry_id.and_then(|e| pics.iter().position(|p| p.entry_id == e))
}

/// The one picture a node shows as a cell of its parent's composite: its chosen picture, else
/// its hero, else its first.
fn shown_pic(t: &Tree, id: NodeId, selected: &HashMap<String, String>, hide: &Hide) -> Option<Thumb> {
    let n = &t.nodes[id];
    let pics = pics(t, id, selected, hide);
    let chosen = selected.get(&n.key).and_then(|k| pics.iter().position(|p| &p.key == k));
    chosen.or_else(|| hero_index(n, &pics)).or((!pics.is_empty()).then_some(0)).map(|i| pics[i].clone())
}

/// `(composite cells, pics, slot)` for one item.
fn carousel(t: &Tree, id: NodeId, selected: &HashMap<String, String>, hide: &Hide) -> (Vec<Thumb>, Vec<Thumb>, usize) {
    let n = &t.nodes[id];
    let pics = pics(t, id, selected, hide);
    if is_file_kind(n.kind) {
        // a file's own extra pictures (a 3MF's plates and photos) come with its thumbnail;
        // `<its key>#<n>` saves the n-th of them, slot 0 is the file's still
        let slot = pics
            .first()
            .zip(selected.get(&n.key))
            .and_then(|(p, k)| k.strip_prefix(p.key.as_str())?.strip_prefix('#')?.parse().ok())
            .unwrap_or(0);
        return (Vec::new(), pics, slot);
    }
    let mut cells: Vec<Thumb> = Vec::new();
    for &c in &n.children {
        if cells.len() == CELLS {
            break;
        }
        if is_file_kind(t.nodes[c].kind) || hide.skips(n, &t.nodes[c]) {
            continue;
        }
        if let Some(p) = shown_pic(t, c, selected, hide) {
            if !cells.iter().any(|x| x.entry_id == p.entry_id) {
                cells.push(p);
            }
        }
    }
    if !cells.is_empty() {
        // fill with images, or with meshes when there are none (a mesh cell next to the
        // folder's one image is not worth a composite)
        let is_image = |p: &Thumb| thumb_kind(&p.key) == Some(ThumbKind::Image);
        let any_image = pics.iter().any(is_image);
        for p in pics.iter().filter(|p| !any_image || is_image(p)) {
            if cells.len() == CELLS {
                break;
            }
            if !cells.iter().any(|x| x.entry_id == p.entry_id) {
                cells.push(p.clone());
            }
        }
    }
    // a "2×2" of one picture is just a worse copy of that picture
    if cells.len() < 2 {
        cells.clear();
    }
    let offset = usize::from(!cells.is_empty());
    let default = hero_index(n, &pics).map_or(0, |i| i + offset);
    let slot = match selected.get(&n.key).map(String::as_str) {
        Some(COMPOSITE) if offset == 1 => 0,
        Some(k) => pics.iter().position(|p| p.key == k).map_or(default, |i| i + offset),
        None => default,
    };
    (cells, pics, slot)
}

/// The tile for node `c`, with its carousel. `inh` is what the folder listing it passes down.
fn item(vt: &ViewTree, c: NodeId, shown: &Shown, selected: &HashMap<String, String>, user: &UserTags, inh: &Inherited, hide: &Hide) -> Item {
    let t = &vt.tree;
    let n = &t.nodes[c];
    let k = hide.counts(vt)[c];
    let (composite, pics, slot) = carousel(t, c, selected, hide);
    let (own, inherited) = inh.split(&user.effective(n));
    Item {
        name: n.name.clone(),
        kind: kind_name(n.kind),
        key: n.key.clone(),
        real: n.real.clone(),
        badge: n.info.badge.clone(),
        file_kind: n.info.file_kind.clone(),
        openable: !is_file_kind(n.kind),
        children: n.children.iter().filter(|&&g| visible(shown, &t.nodes[g]) && !hide.skips(n, &t.nodes[g])).count() as u32,
        models: k.models,
        files: k.files,
        images: k.images,
        composite,
        pics,
        slot,
        hide: hide_state(&hide.items, n, inh.is_hidden()).map(|h| h.as_str()),
        tags: tag_views(&own),
        inherited: tag_views(&inherited),
    }
}

/// What the folder at `path` (from the root, its own tags included) passes down to what it
/// holds; the building block for dots, hidden state and folder counts of tags from above.
pub fn inherited_along(t: &Tree, path: &[String], user: &UserTags, hide: &HiddenItems) -> Inherited {
    Inherited::along(t, path, &|id| own_tags(t, id, user, hide))
}

/// A node's effective tags, plus the Hidden flag when it is hidden, so that the flag is
/// inherited down a walk like the Supported flag. (`Inherited` keeps it out of the tag lists.)
fn own_tags(t: &Tree, id: NodeId, user: &UserTags, hide: &HiddenItems) -> Vec<Tag> {
    hide.with_flag(&t.nodes[id], user.effective(&t.nodes[id]))
}

/// List the deepest folder along `path` that exists. `selected` maps node keys to their saved
/// carousel choice (an image key or `composite`).
pub fn list(
    views: &Views,
    view: View,
    path: &[String],
    selected: &HashMap<String, String>,
    user: &UserTags,
    shown: &Shown,
    hide: &Hide,
) -> Listing {
    let vt = views.get(view);
    let t = &vt.tree;
    let (id, used) = hide.walk(t, path);
    // what the listed folder passes down: computed once for all its items
    let inh = inherited_along(t, &path[..used], user, &hide.items);
    let items = t.nodes[id]
        .children
        .iter()
        .filter(|&&c| visible(shown, &t.nodes[c]) && !hide.skips(&t.nodes[id], &t.nodes[c]))
        .map(|&c| item(vt, c, shown, selected, user, &inh, hide))
        .collect();
    let (n, k) = (&t.nodes[id], hide.counts(vt)[id]);
    Listing {
        view,
        path: path[..used].to_vec(),
        name: n.name.clone(),
        key: n.key.clone(),
        real: n.real.clone(),
        models: k.models,
        files: k.files,
        images: k.images,
        items,
    }
}

/// One row of a folder's tag section: `count` of its mesh files have the tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagCountView {
    pub kind: String,
    pub name: String,
    pub count: u32,
}

/// What a folder holds, for its hover box: its mesh files (what the tile's `files` counts), their
/// total size and the tags found on them, ordered by kind, then count, then name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderInfoView {
    pub files: u32,
    pub bytes: u64,
    pub tags: Vec<TagCountView>,
}

/// The info of the node `name` listed by the folder at `path` (`name == ""` is that folder). Hidden
/// items are left out as the listing leaves them out; the tags are what each file has itself plus
/// everything it inherits, from the folders above the node included.
pub fn folder_info(views: &Views, view: View, path: &[String], name: &str, user: &UserTags, hide: &Hide) -> Result<FolderInfoView, String> {
    let t = &views.get(view).tree;
    let at = locate_node(views, view, path, name)?;
    // what the node inherits: its ancestors from the root down to the folder that lists it
    let above = if name.is_empty() { &path[..path.len().saturating_sub(1)] } else { path };
    let start = inherited_along(t, above, user, &hide.items);
    let own = |id: NodeId| own_tags(t, id, user, &hide.items);
    let info = folder_info_of(t, at.id, &start, &own, &|p, c| hide.skips(p, c));
    Ok(FolderInfoView {
        files: info.files,
        bytes: info.bytes,
        tags: info.tags.into_iter().map(|c| TagCountView { kind: c.kind.as_str().to_string(), name: c.name, count: c.count }).collect(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchMode {
    Free,
    Word,
    Regexp,
}

/// One search result: the tile its folder would show, and `parent`, the folder that lists it,
/// so the per-folder commands (open, drag, extract) work on it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    #[serde(flatten)]
    pub item: Item,
    pub parent: Vec<String>,
    /// Char ranges `[start, end)` into `name` to highlight.
    pub marks: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    /// The scope actually searched: a prefix of the request when part of it no longer exists.
    pub path: Vec<String>,
    pub hits: Vec<Hit>,
    pub truncated: bool,
}

pub const SEARCH_LIMIT: usize = 1000;

/// What a search asks for.
pub struct Query<'a> {
    pub text: &'a str,
    pub mode: SearchMode,
    pub case_sensitive: bool,
}

/// The shown folders and files below `path` whose names match the query. The Files view matches
/// names with their case; the Models view's names are lowercase, so it always ignores case.
pub fn search(
    views: &Views,
    view: View,
    path: &[String],
    q: &Query,
    selected: &HashMap<String, String>,
    user: &UserTags,
    shown: &Shown,
    hide: &Hide,
) -> Result<Found, String> {
    let (mode, case_sensitive) = (q.mode, q.case_sensitive);
    let vt = views.get(view);
    let t = &vt.tree;
    // a `hidden:` term overrides Show hidden: such a search walks hidden folders too
    let hide_override = parse_query(q.text).flags.iter().any(|f| f.0 == Flag::Hidden);
    let walk_hide = Hide { items: hide.items.clone(), show: hide.show || hide_override, counts: if hide_override { None } else { hide.counts.clone() } };
    // the override only steers the walk; hits are built with the real state (pruned counts)
    let (id, used) = walk_hide.walk(t, path);
    let path = path[..used].to_vec();
    // `tag:` and `supported:` terms are split off; a query without any keeps its text exactly
    let parsed = parse_query(q.text);
    let text = if parsed.tags.is_empty() && parsed.flags.is_empty() && parsed.text.split_whitespace().eq(q.text.split_whitespace()) {
        q.text
    } else {
        parsed.text.as_str()
    };
    if text.is_empty() && parsed.tags.is_empty() && parsed.flags.is_empty() {
        return Ok(Found { path, hits: Vec::new(), truncated: false });
    }
    let mode = match mode {
        SearchMode::Free => Mode::Free,
        SearchMode::Word => Mode::Word,
        SearchMode::Regexp => Mode::Regexp,
    };
    let (field, case_sensitive) = match view {
        View::Files => (Field::Label, case_sensitive),
        View::Models => (Field::Name, false),
    };
    let m = if text.is_empty() { None } else { Some(Matcher::new(text, mode, case_sensitive)?) };
    let own = |id: NodeId| own_tags(t, id, user, &walk_hide.items);
    let filter = TagFilter { terms: &parsed.tags, flags: &parsed.flags, own: &own, start: inherited_along(t, &path, user, &walk_hide.items) };
    // hidden nodes aren't hits and aren't descended into, unless shown (or a `hidden:` term asks)
    let keep = |n: &Node| visible(shown, n) && !(walk_hide.prunes() && walk_hide.items.is_hidden(n));
    let (found, truncated) = vtree_search(t, id, &path, m.as_ref(), field, &keep, &filter, SEARCH_LIMIT);
    let hits = found
        .into_iter()
        .map(|h| Hit { item: item(vt, h.id, shown, selected, user, &h.inherited, hide), parent: h.parent, marks: h.marks })
        .collect();
    Ok(Found { path, hits, truncated })
}

/// Copies of one content: `size` is the total size of the members (the same for every copy).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DupeSet {
    pub size: u64,
    /// The copies in scope by path; `marks` are empty.
    pub hits: Vec<Hit>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Duplicates {
    /// The scope actually searched: a prefix of the request when part of it no longer exists.
    pub path: Vec<String>,
    /// Largest first; whole sets only, `SEARCH_LIMIT` hits at most.
    pub sets: Vec<DupeSet>,
    pub truncated: bool,
}

/// The listed archives below `id` that the duplicate groups know, depth-first in tree order,
/// each once (an inner root shows the same archive twice): archive index, node, parent path.
fn archives_below(t: &Tree, id: NodeId, path: &mut Vec<String>, d: &Dupes, keep: &dyn Fn(&Node) -> bool, out: &mut Vec<(usize, NodeId, Vec<String>)>) {
    for &c in &t.nodes[id].children {
        let n = &t.nodes[c];
        if is_file_kind(n.kind) || !keep(n) {
            continue;
        }
        if n.kind == NodeKind::Archive {
            if let Some(&a) = d.by_key.get(&n.key) {
                if !out.iter().any(|o| o.0 == a) {
                    out.push((a, c, path.clone()));
                }
            }
        }
        path.push(n.name.clone());
        archives_below(t, c, path, d, keep, out);
        path.pop();
    }
}

/// The archives below `path` (never the folder itself) that have a copy with the same content,
/// also below `path`, grouped per content (Files view). Hidden items don't count unless Show
/// hidden is on, where they are listed dimmed. Whole sets only, `limit` hits at most (the first
/// set is always listed).
pub fn find_duplicates(
    views: &Views,
    d: &Dupes,
    path: &[String],
    selected: &HashMap<String, String>,
    user: &UserTags,
    shown: &Shown,
    hide: &Hide,
    limit: usize,
) -> Duplicates {
    let vt = views.get(View::Files);
    let t = &vt.tree;
    let (id, used) = hide.walk(t, path);
    let path = path[..used].to_vec();
    let keep = |n: &Node| visible(shown, n) && !(hide.prunes() && hide.items.is_hidden(n));
    let mut found = Vec::new();
    archives_below(t, id, &mut path.clone(), d, &keep, &mut found);
    let present: HashMap<usize, (NodeId, Vec<String>)> = found.into_iter().map(|(a, n, p)| (a, (n, p))).collect();
    let mut inherited: HashMap<Vec<String>, Inherited> = HashMap::new();
    let mut sets = Vec::new();
    let mut count = 0;
    let mut truncated = false;
    for set in stl_core::vtree::dupes::visible(&d.archives, &d.sets, &|a| present.contains_key(&a)) {
        if count > 0 && count + set.copies.len() > limit {
            truncated = true;
            break;
        }
        let mut copies: Vec<&(NodeId, Vec<String>)> = set.copies.iter().map(|a| &present[a]).collect();
        copies.sort_by_cached_key(|(n, p)| (p.join("/").to_lowercase(), t.nodes[*n].name.clone()));
        let hits: Vec<Hit> = copies
            .into_iter()
            .map(|(n, parent)| {
                let inh = inherited.entry(parent.clone()).or_insert_with(|| inherited_along(t, parent, user, &hide.items));
                Hit { item: item(vt, *n, shown, selected, user, inh, hide), parent: parent.clone(), marks: Vec::new() }
            })
            .collect();
        count += hits.len();
        sets.push(DupeSet { size: set.size, hits });
    }
    Duplicates { path, sets, truncated }
}

/// The disk part of a hover path: up to and including the first archive (`…\Pack.rar!a/b.stl`
/// gives `…\Pack.rar`). A `!` that doesn't follow an archive name is part of a folder name.
pub fn disk_part(real: &str) -> &str {
    for (i, _) in real.match_indices('!') {
        let before = &real[..i];
        let name = before.rsplit(['\\', '/']).next().unwrap_or(before);
        if stl_core::names::kind_of(name) == stl_core::names::Kind::Archive {
            return before;
        }
    }
    real
}

/// What a rescan of the folder at `path` must look at: the disk folders and archives behind it
/// (several for a merged Models folder), none inside another. `None` at the library root
/// (everything); an error when the folder is gone or has no real place.
pub fn scope(views: &Views, view: View, path: &[String]) -> Result<Option<Vec<PathBuf>>, String> {
    if path.is_empty() {
        return Ok(None);
    }
    let t = &views.get(view).tree;
    let (id, used) = t.walk(path);
    if used != path.len() {
        return Err(format!("the folder {} no longer exists", path.join("/")));
    }
    let mut paths: Vec<String> = t.nodes[id].real.iter().map(|r| disk_part(r).to_string()).collect();
    paths.sort_by_key(|p| p.len());
    let mut out: Vec<String> = Vec::new();
    for p in paths {
        let k = p.to_lowercase();
        let covered = out.iter().any(|o| {
            let o = o.to_lowercase();
            k == o || k.strip_prefix(&o).is_some_and(|r| r.starts_with(['\\', '/']))
        });
        if !covered {
            out.push(p);
        }
    }
    if out.is_empty() {
        return Err(format!("{} has no folder on disk to rescan", path.join("/")));
    }
    Ok(Some(out.into_iter().map(PathBuf::from).collect()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::commands::list_folder_impl as list_folder_with;
    use crate::state::AppState;
    use crate::testutil::library;

    fn segs(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
    }

    /// A listing with Show hidden off, as the app starts.
    fn list_folder_impl(state: &AppState, view: View, path: Vec<String>) -> Result<Listing, String> {
        list_folder_with(state, view, path, false)
    }

    #[test]
    fn root_lists_volumes() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let l = list_folder_impl(&state, View::Models, vec![]).unwrap();
        assert_eq!(l.path, Vec::<String>::new());
        assert_eq!(l.name, "");
        assert_eq!(l.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["vol"]);
        assert_eq!(l.items[0].kind, "volume");
        assert!(l.items[0].openable);
        assert_eq!(l.items[0].models, 2);
        assert_eq!(l.items[0].children, 1);
    }

    #[test]
    fn models_view_shows_docs_and_counts() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let l = list_folder_impl(&state, View::Models, segs(&["vol", "coll", "orc"])).unwrap();
        let names: Vec<_> = l.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["images", "docs", "orc.stl"]);
        assert_eq!((l.models, l.files, l.images), (1, 1, 1));
        let coll = list_folder_impl(&state, View::Models, segs(&["vol", "coll"])).unwrap();
        assert_eq!(coll.items[1].kind, "model");
        assert_eq!((coll.items[1].images, coll.items[1].files), (1, 1));
    }

    #[test]
    fn files_view_lists_shown_files_and_real_paths() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = library(dir.path());
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll", "orc"])).unwrap();
        let names: Vec<_> = l.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["notes.txt", "orc.jpg", "orc.stl"]);
        let stl = item(&l, "orc.stl");
        assert!(std::path::Path::new(&stl.real[0]).ends_with("Coll/Orc/orc.stl"), "{:?}", stl.real);
        assert_eq!(stl.file_kind.as_deref(), Some("model"));
        assert!(!stl.openable);
        let coll = list_folder_impl(&state, View::Files, segs(&["vol", "coll"])).unwrap();
        assert_eq!(item(&coll, "orc").children, 3);
        // without `txt` in the config the notes are hidden, and not counted as children
        state.shown = Shown::new(["stl", "jpg"]);
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll", "orc"])).unwrap();
        assert_eq!(l.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["orc.jpg", "orc.stl"]);
        let coll = list_folder_impl(&state, View::Files, segs(&["vol", "coll"])).unwrap();
        assert_eq!(item(&coll, "orc").children, 2);
        let l = list_folder_impl(&state, View::Models, segs(&["vol", "coll", "orc"])).unwrap();
        assert_eq!(item(&l, "docs").children, 0);
    }

    #[test]
    fn list_falls_back_to_deepest_existing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll", "gone", "x"])).unwrap();
        assert_eq!(l.path, ["vol", "coll"]);
        assert_eq!(l.name, "coll");
    }

    #[test]
    fn list_on_a_file_lists_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll", "elf", "elf.stl"])).unwrap();
        assert_eq!(l.path, ["vol", "coll", "elf"]);
    }

    #[test]
    fn empty_db_lists_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(dir.path().to_path_buf()).unwrap();
        for v in [View::Models, View::Files] {
            assert!(list_folder_impl(&state, v, vec![]).unwrap().items.is_empty());
        }
    }

    #[test]
    fn views_are_cached_until_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let a = state.views().unwrap();
        assert!(Arc::ptr_eq(&a, &state.views().unwrap()));
        let conn = stl_index::db::open(&state.db_path()).unwrap();
        state.set_views(build_views(&conn).unwrap());
        assert!(!Arc::ptr_eq(&a, &state.views().unwrap()));
    }

    fn item<'a>(l: &'a Listing, name: &str) -> &'a Item {
        l.items.iter().find(|i| i.name == name).unwrap_or_else(|| panic!("no item {name}"))
    }

    fn select(state: &AppState, node_key: &str, image_key: &str) {
        crate::commands::select_thumb_impl(state, node_key.into(), image_key.into()).unwrap();
    }

    #[test]
    fn model_with_image_defaults_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let l = list_folder_impl(&state, View::Models, segs(&["vol", "coll"])).unwrap();
        let orc = item(&l, "orc");
        assert!(orc.pics[0].key.ends_with("orc.jpg"), "{:?}", orc.pics);
        assert!(orc.composite.is_empty()); // one child folder with a picture is not a composite
        assert_eq!(orc.slot, 0);
        let elf = item(&l, "elf");
        assert_eq!(elf.pics.len(), 1);
        assert!(elf.pics[0].key.ends_with("elf.stl")); // meshes when there are no images
    }

    #[test]
    fn collection_composite_from_children() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let l = list_folder_impl(&state, View::Models, segs(&["vol"])).unwrap();
        let coll = item(&l, "coll");
        let cells: Vec<&str> = coll.composite.iter().map(|t| t.key.rsplit('|').next().unwrap()).collect();
        assert_eq!(cells, ["Elf/elf.stl", "Orc/orc.jpg"]);
        assert_eq!(coll.pics.len(), 3); // the one nested image, then the meshes
        assert_eq!(coll.slot, 0);
    }

    #[test]
    fn stale_selection_falls_back_to_default() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let vol = list_folder_impl(&state, View::Models, segs(&["vol"])).unwrap();
        let coll = item(&vol, "coll").clone();
        select(&state, &coll.key, &coll.pics[0].key);
        assert_eq!(item(&list_folder_impl(&state, View::Models, segs(&["vol"])).unwrap(), "coll").slot, 1);
        select(&state, &coll.key, "composite");
        assert_eq!(item(&list_folder_impl(&state, View::Models, segs(&["vol"])).unwrap(), "coll").slot, 0);
        select(&state, &coll.key, "f:gone|x.jpg");
        assert_eq!(item(&list_folder_impl(&state, View::Models, segs(&["vol"])).unwrap(), "coll").slot, 0);
        // a model with no composite ignores "composite"
        let l = list_folder_impl(&state, View::Models, segs(&["vol", "coll"])).unwrap();
        select(&state, &item(&l, "orc").key, "composite");
        assert_eq!(item(&list_folder_impl(&state, View::Models, segs(&["vol", "coll"])).unwrap(), "orc").slot, 0);
    }

    #[test]
    fn parent_cell_shows_the_childs_picture() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        std::fs::write(dir.path().join("lib/Vol/Coll/Elf/elf.png"), b"p").unwrap();
        let (done, views) = crate::indexer::run_index(&state.db_path(), None, &Default::default(), &mut |_| {});
        assert!(done.ok, "{:?}", done.error);
        state.set_views(views.unwrap());
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll"])).unwrap();
        let elf = item(&l, "elf").clone();
        assert!(elf.pics[0].key.ends_with("elf.png")); // images before meshes
        let cell = |s: &AppState| {
            let vol = list_folder_impl(s, View::Files, segs(&["vol"])).unwrap();
            item(&vol, "coll").composite.iter().map(|t| t.key.rsplit('|').next().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(cell(&state)[0], "Elf/elf.png");
    }

    #[test]
    fn meshes_follow_the_images() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll"])).unwrap();
        let orc = item(&l, "orc");
        let names: Vec<&str> = orc.pics.iter().map(|t| t.key.rsplit('/').next().unwrap()).collect();
        assert_eq!(names, ["orc.jpg", "orc.stl"]);
        assert_eq!(orc.slot, 0); // the image stays the default
        // the mesh can be chosen
        select(&state, &orc.key, &orc.pics[1].key);
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll"])).unwrap();
        assert_eq!(item(&l, "orc").slot, 1);
    }

    #[test]
    fn a_files_own_picture_choice_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let at = |s: &AppState| list_folder_impl(s, View::Files, segs(&["vol", "coll", "orc"])).unwrap();
        let file = item(&at(&state), "orc.stl").clone();
        assert_eq!((file.pics.len(), file.slot), (1, 0));
        select(&state, &file.key, &format!("{}#3", file.pics[0].key));
        assert_eq!(item(&at(&state), "orc.stl").slot, 3);
        select(&state, &file.key, "f:other|x.3mf#3");
        assert_eq!(item(&at(&state), "orc.stl").slot, 0);
        select(&state, &file.key, &format!("{}#x", file.pics[0].key));
        assert_eq!(item(&at(&state), "orc.stl").slot, 0);
    }

    #[test]
    fn a_folders_choice_stands_for_it_in_its_parents() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let names = |s: &AppState| {
            let l = list_folder_impl(s, View::Files, segs(&["vol"])).unwrap();
            item(&l, "coll").pics.iter().map(|t| t.key.rsplit('/').next().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(names(&state), ["orc.jpg", "elf.stl", "orc.stl"]);
        // Orc's choice is its mesh: Coll sees only that from Orc
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll"])).unwrap();
        let orc = item(&l, "orc").clone();
        select(&state, &orc.key, &orc.pics[1].key);
        assert_eq!(names(&state), ["elf.stl", "orc.stl"]);
        // a stale choice is ignored
        select(&state, &orc.key, "f:gone|x.stl");
        assert_eq!(names(&state), ["orc.jpg", "elf.stl", "orc.stl"]);
    }

    #[test]
    fn a_deep_choice_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll", "orc"])).unwrap();
        let stl = item(&l, "orc.stl").key.clone();
        // chosen for Vol (two levels up) from the right-click menu
        let vol = list_folder_impl(&state, View::Files, vec![]).unwrap();
        select(&state, &item(&vol, "vol").key, &stl);
        let vol = list_folder_impl(&state, View::Files, vec![]).unwrap();
        let v = item(&vol, "vol");
        let slot = v.slot - usize::from(!v.composite.is_empty());
        assert_eq!(v.pics[slot].key, stl);
        assert_eq!(l.key, item(&list_folder_impl(&state, View::Files, segs(&["vol", "coll"])).unwrap(), "orc").key);
    }

    #[test]
    fn leaf_files_show_themselves() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll", "orc"])).unwrap();
        let stl = item(&l, "orc.stl");
        assert_eq!(stl.pics, [Thumb { entry_id: stl.pics[0].entry_id, key: stl.key.clone() }]);
        assert!(stl.composite.is_empty());
        let jpg = item(&l, "orc.jpg");
        assert_eq!(jpg.pics.len(), 1);
    }

    #[test]
    fn disk_part_stops_at_the_first_archive() {
        assert_eq!(disk_part(r"D:\Models\Vol\Grimlax.rar!Grimlax/842.zip!a/body.stl"), r"D:\Models\Vol\Grimlax.rar");
        assert_eq!(disk_part(r"D:\Models\Wow!\Orc"), r"D:\Models\Wow!\Orc");
        assert_eq!(disk_part(r"D:\Models\Wow!\P.zip!x.stl"), r"D:\Models\Wow!\P.zip");
    }

    #[test]
    fn scope_of_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let views = state.views().unwrap();
        assert_eq!(scope(&views, View::Models, &[]).unwrap(), None);
        let s = scope(&views, View::Files, &segs(&["vol", "coll", "orc"])).unwrap().unwrap();
        assert_eq!(s.len(), 1);
        assert!(s[0].ends_with("Vol/Coll/Orc"), "{s:?}");
        let s = scope(&views, View::Models, &segs(&["vol", "coll"])).unwrap().unwrap();
        assert!(s.iter().all(|p| !p.to_string_lossy().contains('!')), "{s:?}");
        assert!(scope(&views, View::Files, &segs(&["vol", "gone"])).is_err());
    }

    #[test]
    fn serializes_camel_case() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let l = list_folder_impl(&state, View::Files, segs(&["vol", "coll", "orc"])).unwrap();
        let v = serde_json::to_value(&l).unwrap();
        assert_eq!(v["view"], "files");
        assert_eq!(v["items"][2]["name"], "orc.stl");
        assert_eq!(v["items"][2]["fileKind"], "model");
        assert_eq!(v["items"][2]["openable"], false);
        assert!(v["items"][2]["tags"].is_array());
        let view: View = serde_json::from_str("\"models\"").unwrap();
        assert_eq!(view, View::Models);
    }
    fn find(state: &AppState, view: View, path: &[&str], q: &str, mode: SearchMode, cs: bool) -> Found {
        crate::commands::search_impl(state, view, segs(path), q.into(), mode, cs, false).unwrap()
    }

    fn hit_names(f: &Found) -> Vec<&str> {
        f.hits.iter().map(|h| h.item.name.as_str()).collect()
    }

    #[test]
    fn search_scope_excludes_itself() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let f = find(&state, View::Files, &["vol", "coll"], "o", SearchMode::Word, false);
        assert_eq!(hit_names(&f), ["orc", "notes.txt", "orc.jpg", "orc.stl"]);
        assert_eq!(f.path, ["vol", "coll"]);
    }

    /// The regression: `.exe$` found exes in Models but not in Files. Both views now list (and
    /// search) the same endings.
    #[test]
    fn both_views_search_the_shown_endings() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = library(dir.path());
        std::fs::write(dir.path().join("lib/Vol/Coll/Orc/setup.exe"), b"x").unwrap();
        let (done, views) = crate::indexer::run_index(&state.db_path(), None, &Default::default(), &mut |_| {});
        assert!(done.ok, "{:?}", done.error);
        state.set_views(views.unwrap());
        let exes = |s: &AppState, v| find(s, v, &[], r"\.exe$", SearchMode::Regexp, false).hits.len();
        assert_eq!((exes(&state, View::Models), exes(&state, View::Files)), (0, 0));
        assert_eq!(find(&state, View::Models, &[], "notes", SearchMode::Word, false).hits.len(), 1);
        assert_eq!(find(&state, View::Files, &[], "notes", SearchMode::Word, false).hits.len(), 1);
        state.shown = Shown::new(["exe"]);
        assert_eq!((exes(&state, View::Models), exes(&state, View::Files)), (1, 1));
        assert!(find(&state, View::Files, &[], "notes", SearchMode::Word, false).hits.is_empty());
    }

    #[test]
    fn hits_carry_their_carousel() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let f = find(&state, View::Models, &[], "orc", SearchMode::Word, false);
        let orc = f.hits.iter().find(|h| h.item.name == "orc").unwrap();
        let listed = list_folder_impl(&state, View::Models, orc.parent.clone()).unwrap();
        let same = item(&listed, "orc");
        assert_eq!((orc.item.pics.clone(), orc.item.slot, orc.item.children), (same.pics.clone(), same.slot, same.children));
    }

    #[test]
    fn models_view_ignores_case_flag() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        assert!(hit_names(&find(&state, View::Models, &[], "ORC", SearchMode::Word, true)).contains(&"orc"));
    }

    #[test]
    fn files_view_case_sensitive_uses_disk_case() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        assert_eq!(hit_names(&find(&state, View::Files, &[], "Orc", SearchMode::Word, true)), ["orc"]);
        assert!(find(&state, View::Files, &[], "ORC", SearchMode::Word, true).hits.is_empty());
    }

    #[test]
    fn parent_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let f = find(&state, View::Models, &[], "o", SearchMode::Free, false);
        assert!(!f.hits.is_empty());
        for h in &f.hits {
            let l = list_folder_impl(&state, View::Models, h.parent.clone()).unwrap();
            assert!(l.items.iter().any(|i| i.name == h.item.name), "{} not in {:?}", h.item.name, h.parent);
        }
    }

    #[test]
    fn vanished_scope_falls_back() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let f = find(&state, View::Files, &["vol", "gone"], "orc", SearchMode::Word, false);
        assert_eq!(f.path, ["vol"]);
        assert!(!f.hits.is_empty());
    }

    #[test]
    fn bad_regexp_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        assert!(crate::commands::search_impl(&state, View::Files, vec![], "(".into(), SearchMode::Regexp, false, false).is_err());
    }

    #[test]
    fn empty_query_finds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        assert!(find(&state, View::Files, &[], "", SearchMode::Free, false).hits.is_empty());
    }

    fn tv(kind: &str, name: &str) -> TagView {
        TagView { kind: kind.into(), name: name.into(), by_user: true }
    }

    fn tags_of(state: &AppState, view: View, path: &[&str], name: &str) -> Vec<TagView> {
        item(&list_folder_impl(state, view, segs(path)).unwrap(), name).tags.clone()
    }

    fn tag(state: &AppState, view: View, path: &[&str], name: &str, kind: &str, tag: &str) {
        crate::commands::add_tag_impl(state, view, segs(path), name.into(), kind.into(), tag.into()).unwrap();
    }

    #[test]
    fn tag_shows_in_both_views() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        tag(&state, View::Models, &["vol", "coll"], "orc", "user", "Tinmen");
        assert_eq!(tags_of(&state, View::Models, &["vol", "coll"], "orc"), [tv("user", "tinmen")]);
        assert_eq!(tags_of(&state, View::Files, &["vol", "coll"], "orc"), [tv("user", "tinmen")]);
        assert!(tags_of(&state, View::Files, &["vol", "coll"], "elf").is_empty());
    }

    #[test]
    fn remove_clears_every_real_path() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        tag(&state, View::Models, &["vol", "coll"], "orc", "user", "Tinmen");
        crate::commands::remove_tag_impl(&state, View::Models, segs(&["vol", "coll"]), "orc".into(), "user".into(), "tinmen".into())
            .unwrap();
        assert!(tags_of(&state, View::Models, &["vol", "coll"], "orc").is_empty());
        assert!(tags_of(&state, View::Files, &["vol", "coll"], "orc").is_empty());
    }

    #[test]
    fn tag_search_topmost_and_inside() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        tag(&state, View::Models, &["vol", "coll"], "orc", "user", "Tinmen");
        let run = |q: &str| find(&state, View::Models, &[], q, SearchMode::Word, false);
        assert_eq!(hit_names(&run("tag:tinmen")), ["orc"]);
        assert_eq!(hit_names(&run("tag:tinmen orc.stl")), ["orc.stl"]);
        assert!(run("tag:tinmen elf").hits.is_empty());
        assert!(run("tag:").hits.is_empty());
    }

    #[test]
    fn node_tags_lists_inherited() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        tag(&state, View::Models, &["vol", "coll"], "orc", "user", "Tinmen");
        let n = crate::commands::node_tags_impl(&state, View::Files, segs(&["vol", "coll", "orc"]), "orc.stl".into()).unwrap();
        assert!(n.own.is_empty());
        assert_eq!(n.inherited, [InheritedTag { tag: tv("user", "tinmen"), from: segs(&["vol", "coll", "orc"]) }]);
        // the folder itself: its own tag is own, nothing is inherited
        let n = crate::commands::node_tags_impl(&state, View::Files, segs(&["vol", "coll", "orc"]), String::new()).unwrap();
        assert_eq!(n.own, [tv("user", "tinmen")]);
        assert!(n.inherited.is_empty());
    }

    #[test]
    fn setting_a_creator_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        tag(&state, View::Models, &["vol", "coll"], "orc", "creator", "acme");
        tag(&state, View::Models, &["vol", "coll"], "orc", "creator", "zed");
        assert_eq!(tags_of(&state, View::Models, &["vol", "coll"], "orc"), [tv("creator", "zed")]);
        let all = crate::commands::all_tags_impl(&state).unwrap();
        assert!(all.contains(&tv("creator", "zed")));
        assert!(!all.contains(&tv("creator", "acme")));
    }

    #[test]
    fn tag_writes_check_the_node() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let add = |path: &[&str], name: &str, kind: &str| {
            crate::commands::add_tag_impl(&state, View::Models, segs(path), name.into(), kind.into(), "x".into())
        };
        assert!(add(&["vol", "coll"], "gone", "user").unwrap_err().contains("no longer exists"));
        assert!(add(&[], "", "user").unwrap_err().contains("can't be tagged"));
        assert!(add(&["vol", "coll"], "orc", "edition").is_err());
        assert!(add(&["vol", "coll"], "orc", "bogus").is_err());
    }

    #[test]
    fn shadowed_folders_name_their_owner() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        // with a second picture `images` gets the model's folder as its own
        std::fs::write(dir.path().join("lib/Vol/Coll/Orc/orc2.png"), crate::testutil::TINY_PNG).unwrap();
        let (done, views) = crate::indexer::run_index(&state.db_path(), None, &Default::default(), &mut |_| {});
        assert!(done.ok, "{:?}", done.error);
        state.set_views(views.unwrap());
        let orc = segs(&["vol", "coll", "orc"]);
        // `images` shares the model's folder: the model's tag shows only on the model
        tag(&state, View::Models, &["vol", "coll"], "orc", "user", "Tinmen");
        assert_eq!(tags_of(&state, View::Models, &["vol", "coll"], "orc"), [tv("user", "tinmen")]);
        assert!(tags_of(&state, View::Models, &["vol", "coll", "orc"], "images").is_empty());
        let refused = "images shares its folder with orc; tag orc instead";
        let add = crate::commands::add_tag_impl(&state, View::Models, orc.clone(), "images".into(), "user".into(), "x".into());
        assert_eq!(add.unwrap_err(), refused);
        let hide = crate::commands::hide_tag_impl(&state, View::Models, orc.clone(), "images".into(), "support".into(), "x".into());
        assert_eq!(hide.unwrap_err(), refused);
        let n = crate::commands::node_tags_impl(&state, View::Models, orc.clone(), "images".into()).unwrap();
        assert_eq!(n.owner, Some(Owner { name: "orc".into(), path: segs(&["vol", "coll"]) }));
        assert!(n.own.is_empty());
        assert_eq!(n.inherited, [InheritedTag { tag: tv("user", "tinmen"), from: orc.clone() }]);
        let v = serde_json::to_value(&n).unwrap();
        assert_eq!(v["owner"], serde_json::json!({ "name": "orc", "path": ["vol", "coll"] }));
        // the owner itself has none
        let n = crate::commands::node_tags_impl(&state, View::Models, segs(&["vol", "coll"]), "orc".into()).unwrap();
        assert_eq!(n.owner, None);
    }

    #[test]
    fn search_serializes_camel_case() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let v = serde_json::to_value(find(&state, View::Files, &[], "orc.stl", SearchMode::Word, false)).unwrap();
        assert_eq!(v["hits"][0]["fileKind"], "model");
        assert_eq!(v["hits"][0]["parent"], serde_json::json!(["vol", "coll", "orc"]));
        assert_eq!(v["hits"][0]["marks"], serde_json::json!([[0, 7]]));
        assert_eq!(serde_json::from_str::<SearchMode>("\"regexp\"").unwrap(), SearchMode::Regexp);
    }

    // ---- bulk tags (multi-select) ----

    use crate::commands::{EditOp, EditResult, edit_tags_impl, nodes_tags_impl};

    fn tgt(path: &[&str], name: &str) -> Target {
        Target { path: segs(path), name: name.into() }
    }

    fn orc_elf() -> Vec<Target> {
        vec![tgt(&["vol", "coll"], "orc"), tgt(&["vol", "coll"], "elf")]
    }

    fn has(tags: &[TagView], kind: &str, name: &str) -> bool {
        tags.iter().any(|t| t.kind == kind && t.name == name)
    }

    fn reindex(state: &AppState) {
        let (done, views) = crate::indexer::run_index(&state.db_path(), None, &Default::default(), &mut |_| {});
        assert!(done.ok, "{:?}", done.error);
        state.set_views(views.unwrap());
    }

    /// Adds the model `gob` with a single `Supported` variant: a generated `support:supported`.
    fn with_gob(dir: &std::path::Path, state: &AppState) -> Target {
        let p = dir.join("lib/Vol/Coll/Gob/Supported/gob.stl");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"g").unwrap();
        reindex(state);
        let gob = tgt(&["vol", "coll"], "gob");
        let n = &nodes_tags_impl(state, View::Models, vec![gob.clone()]).unwrap()[0];
        assert!(n.own.iter().any(|t| t.kind == "support" && t.name == "supported" && !t.by_user), "{:?}", n.own);
        gob
    }

    fn edit(state: &AppState, targets: Vec<Target>, op: EditOp, kind: &str, name: &str) -> EditResult {
        edit_tags_impl(state, View::Models, targets, op, kind.into(), name.into()).unwrap()
    }

    // ---- hidden items ----

    fn hide_in(state: &AppState, view: View, path: &[&str], name: &str, op: EditOp) -> EditResult {
        edit_tags_impl(state, view, vec![tgt(path, name)], op, "hidden".into(), "hidden".into()).unwrap()
    }

    fn names_of(l: &Listing) -> Vec<&str> {
        l.items.iter().map(|i| i.name.as_str()).collect()
    }

    fn list_show(state: &AppState, view: View, path: &[&str], show: bool) -> Listing {
        list_folder_with(state, view, segs(path), show).unwrap()
    }

    #[test]
    fn a_hidden_model_is_left_out_unless_shown() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        assert_eq!(hide_in(&state, View::Models, &["vol", "coll"], "orc", EditOp::Fill).changed, 1);
        let l = list_show(&state, View::Models, &["vol", "coll"], false);
        assert_eq!(names_of(&l), ["elf"]);
        assert_eq!((l.models, l.files), (1, 1));
        let l = list_show(&state, View::Models, &["vol", "coll"], true);
        assert_eq!(names_of(&l), ["elf", "orc"]);
        assert_eq!(item(&l, "orc").hide, Some("own"));
        assert_eq!(item(&l, "elf").hide, None);
        // what it holds is hidden through it
        let l = list_show(&state, View::Models, &["vol", "coll", "orc"], true);
        assert!(l.items.iter().all(|i| i.hide == Some("inherited")), "{:?}", l.items.iter().map(|i| (&i.name, i.hide)).collect::<Vec<_>>());
        assert_eq!((l.models, l.files), (1, 1));
        // the flag isn't a tag
        assert!(l.items.iter().all(|i| i.tags.iter().chain(&i.inherited).all(|t| t.kind != "hidden")));
    }

    #[test]
    fn counts_of_folders_leave_out_hidden_items() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let root = |show| {
            let l = list_show(&state, View::Models, &[], show);
            let v = item(&l, "vol");
            (v.models, v.files, v.images)
        };
        assert_eq!(root(false), (2, 2, 1));
        hide_in(&state, View::Models, &["vol", "coll"], "orc", EditOp::Fill);
        assert_eq!(root(false), (1, 1, 0));
        // shown, nothing is left out
        assert_eq!(root(true), (2, 2, 1));
        // un-hiding restores them (the cached counts follow the flag)
        assert_eq!(hide_in(&state, View::Models, &["vol", "coll"], "orc", EditOp::Remove).changed, 1);
        assert_eq!(root(false), (2, 2, 1));
    }

    #[test]
    fn hiding_a_folder_of_the_files_view_hides_its_models() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        hide_in(&state, View::Files, &["vol", "coll"], "orc", EditOp::Fill);
        assert_eq!(names_of(&list_show(&state, View::Files, &["vol", "coll"], false)), ["elf"]);
        assert_eq!(names_of(&list_show(&state, View::Models, &["vol", "coll"], false)), ["elf"]);
        let l = list_show(&state, View::Models, &["vol", "coll"], true);
        // the model lives in that very folder, so it counts as hidden itself
        assert_eq!(item(&l, "orc").hide, Some("own"));
    }

    #[test]
    fn a_hidden_file_is_left_out_of_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        hide_in(&state, View::Files, &["vol", "coll", "orc"], "notes.txt", EditOp::Fill);
        let l = list_show(&state, View::Files, &["vol", "coll", "orc"], false);
        assert_eq!(names_of(&l), ["orc.jpg", "orc.stl"]);
        let coll = list_show(&state, View::Files, &["vol", "coll"], false);
        assert_eq!(item(&coll, "orc").children, 2);
    }

    #[test]
    fn walking_into_a_hidden_folder_stops_above_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        hide_in(&state, View::Files, &["vol", "coll"], "orc", EditOp::Fill);
        let l = list_show(&state, View::Files, &["vol", "coll", "orc"], false);
        assert_eq!(l.path, ["vol", "coll"]);
        assert_eq!(list_show(&state, View::Files, &["vol", "coll", "orc"], true).path, ["vol", "coll", "orc"]);
    }

    #[test]
    fn carousels_skip_pictures_of_hidden_items() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let pics = |show| item(&list_show(&state, View::Models, &["vol"], show), "coll").pics.len();
        let shown = pics(true);
        assert!(shown >= 1);
        hide_in(&state, View::Models, &["vol", "coll"], "orc", EditOp::Fill);
        // the only picture sits in the hidden model; the other model contributes its mesh
        let hidden_keys: Vec<_> = item(&list_show(&state, View::Models, &["vol"], false), "coll").pics.iter().map(|p| p.key.clone()).collect();
        assert!(hidden_keys.iter().all(|k| !k.ends_with("orc.jpg") && !k.ends_with("orc.stl")), "{hidden_keys:?}");
        assert!(item(&list_show(&state, View::Models, &["vol"], true), "coll").pics.iter().any(|p| p.key.ends_with("orc.jpg")));
    }

    fn info_of(state: &AppState, view: View, path: &[&str], name: &str, show: bool) -> FolderInfoView {
        crate::commands::folder_info_impl(state, view, segs(path), name.into(), show).unwrap()
    }

    fn rows_of(i: &FolderInfoView) -> Vec<(&str, &str, u32)> {
        i.tags.iter().map(|t| (t.kind.as_str(), t.name.as_str(), t.count)).collect()
    }

    #[test]
    fn folder_info_counts_the_files_the_tile_counts() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        for view in [View::Models, View::Files] {
            for path in [&[][..], &["vol"], &["vol", "coll"]] {
                let l = list_show(&state, view, path, false);
                for it in l.items.iter().filter(|i| i.openable) {
                    let i = info_of(&state, view, path, &it.name, false);
                    assert_eq!(i.files, it.files, "{view:?} {path:?} {}", it.name);
                }
            }
        }
        // the sizes come from the index: each fixture mesh is one byte
        let i = info_of(&state, View::Files, &["vol", "coll"], "orc", false);
        assert_eq!((i.files, i.bytes), (1, 1));
        let i = info_of(&state, View::Models, &["vol"], "coll", false);
        assert_eq!((i.files, i.bytes), (2, 2));
        // the folder itself
        let i = info_of(&state, View::Files, &["vol", "coll"], "", false);
        assert_eq!((i.files, i.bytes), (2, 2));
        assert!(i.tags.is_empty());
    }

    #[test]
    fn folder_info_tags_count_own_and_inherited_files() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        tag(&state, View::Files, &["vol", "coll"], "orc", "user", "Tinmen");
        tag(&state, View::Files, &["vol"], "coll", "creator", "acme");
        // below the tagged folder, and from a folder above the hovered one
        let orc = info_of(&state, View::Files, &["vol", "coll"], "orc", false);
        assert_eq!(rows_of(&orc), [("user", "tinmen", 1), ("creator", "acme", 1)]);
        let elf = info_of(&state, View::Files, &["vol", "coll"], "elf", false);
        assert_eq!(rows_of(&elf), [("creator", "acme", 1)]);
        let coll = info_of(&state, View::Files, &["vol"], "coll", false);
        assert_eq!(rows_of(&coll), [("user", "tinmen", 1), ("creator", "acme", 2)]);
        // the same through the folder itself, and in the Models view
        assert_eq!(info_of(&state, View::Files, &["vol", "coll", "orc"], "", false), orc);
        let m = info_of(&state, View::Models, &["vol", "coll"], "orc", false);
        assert_eq!(rows_of(&m), rows_of(&orc));
        // a flag
        crate::commands::edit_tags_impl(&state, View::Models, vec![tgt(&["vol", "coll"], "elf")], EditOp::Add, "support".into(), "supported".into()).unwrap();
        let coll = info_of(&state, View::Models, &["vol"], "coll", false);
        assert_eq!(rows_of(&coll), [("user", "tinmen", 1), ("support", "supported", 1), ("creator", "acme", 2)]);
    }

    #[test]
    fn folder_info_leaves_out_hidden_files_unless_shown() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        hide_in(&state, View::Files, &["vol", "coll", "orc"], "orc.stl", EditOp::Fill);
        let tile = |show| item(&list_show(&state, View::Files, &["vol", "coll"], show), "orc").files;
        let hidden = info_of(&state, View::Files, &["vol", "coll"], "orc", false);
        assert_eq!((hidden.files, hidden.bytes, tile(false)), (0, 0, 0));
        assert!(hidden.tags.is_empty());
        let shown = info_of(&state, View::Files, &["vol", "coll"], "orc", true);
        assert_eq!((shown.files, shown.bytes, tile(true)), (1, 1, 1));
        assert_eq!(rows_of(&shown), [("hidden", "hidden", 1)]);
        // a hidden folder: counted through it with Show hidden on, and nothing in the parent without
        hide_in(&state, View::Files, &["vol", "coll"], "elf", EditOp::Fill);
        let coll = |show| info_of(&state, View::Files, &["vol"], "coll", show);
        assert_eq!(coll(false).files, 0);
        assert_eq!(item(&list_show(&state, View::Files, &["vol"], false), "coll").files, 0);
        assert_eq!((coll(true).files, rows_of(&coll(true))), (2, vec![("hidden", "hidden", 2)]));
        // hovering the hidden folder itself (found by a `hidden:` search) shows what it holds
        let elf = info_of(&state, View::Files, &["vol", "coll"], "elf", false);
        assert_eq!((elf.files, rows_of(&elf)), (1, vec![("hidden", "hidden", 1)]));
    }

    #[test]
    fn folder_info_of_a_vanished_node_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let r = crate::commands::folder_info_impl(&state, View::Files, segs(&["vol", "coll"]), "gone".into(), false);
        assert!(r.unwrap_err().contains("no longer exists"));
    }

    #[test]
    fn folder_info_serializes_camel_case() {
        let i = FolderInfoView { files: 2, bytes: 3, tags: vec![TagCountView { kind: "user".into(), name: "x".into(), count: 2 }] };
        assert_eq!(serde_json::to_string(&i).unwrap(), r#"{"files":2,"bytes":3,"tags":[{"kind":"user","name":"x","count":2}]}"#);
    }

    #[test]
    fn search_skips_hidden_items_unless_shown_or_asked() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        hide_in(&state, View::Models, &["vol", "coll"], "orc", EditOp::Fill);
        let run = |q: &str, show: bool| {
            crate::commands::search_impl(&state, View::Models, vec![], q.into(), SearchMode::Word, false, show).unwrap()
        };
        let names = |f: &Found| f.hits.iter().map(|h| h.item.name.clone()).collect::<Vec<_>>();
        assert!(names(&run("orc", false)).is_empty());
        assert_eq!(names(&run("orc", true)), ["orc", "orc.jpg", "orc.stl"]);
        assert_eq!(run("orc", true).hits[0].item.hide, Some("own"));
        // `hidden:yes` finds them with Show hidden off, and returns their state
        let f = run("hidden:yes", false);
        assert_eq!(names(&f), ["orc"]);
        assert_eq!(f.hits[0].item.hide, Some("own"));
        assert_eq!(f.hits[0].item.models, 1);
        assert_eq!(names(&run("orc hidden:yes", false)), ["orc", "orc.jpg", "orc.stl"]);
        let f = run("orc.stl hidden:yes", false);
        assert_eq!(names(&f), ["orc.stl"]);
        assert_eq!(f.hits[0].item.hide, Some("inherited"));
        // `hidden:no` finds what isn't hidden even with Show hidden on
        assert_eq!(names(&run("hidden:no", true)), ["vol"]);
        assert_eq!(names(&run("stl hidden:no", true)), ["elf.stl"]);
    }

    #[test]
    fn hidden_term_hits_render_with_hidden_aware_counts() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let listed = item(&list_show(&state, View::Models, &["vol"], false), "coll").clone();
        let full = item(&list_show(&state, View::Models, &["vol"], true), "coll").clone();
        hide_in(&state, View::Models, &["vol", "coll"], "orc", EditOp::Fill);
        let pruned = item(&list_show(&state, View::Models, &["vol"], false), "coll").clone();
        assert!(pruned.models < full.models, "{} vs {}", pruned.models, full.models);
        let _ = listed;
        let run = |q: &str| crate::commands::search_impl(&state, View::Models, segs(&["vol"]), q.into(), SearchMode::Word, false, false).unwrap();
        for q in ["hidden:no", "coll hidden:no"] {
            let f = run(q);
            let hit = f.hits.iter().find(|h| h.item.name == "coll").unwrap_or_else(|| panic!("{q}: no coll hit"));
            assert_eq!((hit.item.models, hit.item.files), (pruned.models, pruned.files), "{q}");
            assert_eq!(hit.item.pics.iter().map(|p| p.key.clone()).collect::<Vec<_>>(), pruned.pics.iter().map(|p| p.key.clone()).collect::<Vec<_>>(), "{q}");
            assert!(hit.item.pics.iter().all(|p| !p.key.ends_with("orc.jpg") && !p.key.ends_with("orc.stl")), "{q}");
        }
        // a hidden hit keeps its own counts and pictures
        let f = run("hidden:yes");
        let orc = f.hits.iter().find(|h| h.item.name == "orc").unwrap();
        assert_eq!(orc.item.models, 1);
        assert!(orc.item.pics.iter().any(|p| p.key.ends_with("orc.jpg")));
    }

    #[test]
    fn tag_panel_data_reports_the_hide_state() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        hide_in(&state, View::Files, &["vol", "coll"], "orc", EditOp::Fill);
        let own = crate::commands::node_tags_impl(&state, View::Files, segs(&["vol", "coll"]), "orc".into()).unwrap();
        assert_eq!((own.hide.as_deref(), own.hide_from), (Some("own"), None));
        let below = crate::commands::node_tags_impl(&state, View::Files, segs(&["vol", "coll", "orc"]), "orc.stl".into()).unwrap();
        assert_eq!((below.hide.as_deref(), below.hide_from), (Some("inherited"), Some(segs(&["vol", "coll", "orc"]))));
        let t = nodes_tags_impl(&state, View::Files, vec![tgt(&["vol", "coll"], "orc"), tgt(&["vol", "coll"], "elf"), tgt(&["vol", "coll", "orc"], "orc.stl")]).unwrap();
        assert_eq!(t.iter().map(|t| t.hide.as_deref()).collect::<Vec<_>>(), [Some("own"), None, Some("inherited")]);
        // the flag is no ordinary tag
        assert!(t.iter().all(|t| t.own.is_empty()));
    }

    #[test]
    fn toggling_the_flag_counts_only_real_changes() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let both = orc_elf();
        let go = |op| edit_tags_impl(&state, View::Models, both.clone(), op, "hidden".into(), "hidden".into()).unwrap();
        assert_eq!(go(EditOp::Fill).changed, 2);
        assert_eq!(go(EditOp::Fill).changed, 0);
        assert_eq!(go(EditOp::Remove).changed, 2);
        assert_eq!(go(EditOp::Remove).changed, 0);
        assert!(edit_tags_impl(&state, View::Models, both, EditOp::Add, "hidden".into(), "secret".into()).is_err());
        // hiding a tag is another thing and stays refused for the flag
        assert!(crate::commands::hide_tag_impl(&state, View::Models, segs(&["vol", "coll"]), "orc".into(), "hidden".into(), "hidden".into()).is_err());
    }

    #[test]
    fn hidden_items_survive_a_reindex() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        hide_in(&state, View::Models, &["vol", "coll"], "orc", EditOp::Fill);
        reindex(&state);
        assert_eq!(names_of(&list_show(&state, View::Models, &["vol", "coll"], false)), ["elf"]);
    }

    #[test]
    fn nodes_tags_reports_each_target() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        tag(&state, View::Models, &["vol", "coll"], "orc", "user", "wip");
        let n = nodes_tags_impl(&state, View::Models, orc_elf()).unwrap();
        assert_eq!(n.len(), 2);
        assert!(has(&n[0].own, "user", "wip"));
        assert!(!has(&n[1].own, "user", "wip"));
        assert!(n.iter().all(|t| t.editable && !t.covered));
    }

    #[test]
    fn edit_tags_add_tags_all() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        assert_eq!(edit(&state, orc_elf(), EditOp::Add, "user", "Paint"), EditResult { changed: 2, skipped: 0 });
        let n = nodes_tags_impl(&state, View::Models, orc_elf()).unwrap();
        assert!(n.iter().all(|t| has(&t.own, "user", "paint")));
    }

    #[test]
    fn edit_tags_fill_adds_where_missing() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        tag(&state, View::Models, &["vol", "coll"], "orc", "user", "wip");
        assert_eq!(edit(&state, orc_elf(), EditOp::Fill, "user", "wip").changed, 1);
        let n = nodes_tags_impl(&state, View::Models, orc_elf()).unwrap();
        assert!(n.iter().all(|t| has(&t.own, "user", "wip")));
    }

    #[test]
    fn edit_tags_remove_only_where_present() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        tag(&state, View::Models, &["vol", "coll"], "orc", "user", "wip");
        assert_eq!(edit(&state, orc_elf(), EditOp::Remove, "user", "wip").changed, 1);
        let n = nodes_tags_impl(&state, View::Models, orc_elf()).unwrap();
        assert!(n.iter().all(|t| !has(&t.own, "user", "wip")));
        assert!(n.iter().all(|t| t.hidden.is_empty()));
    }

    #[test]
    fn edit_tags_remove_clears_set_and_generated() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let gob = with_gob(dir.path(), &state);
        tag(&state, View::Models, &["vol", "coll"], "gob", "support", "supported");
        let targets = vec![gob.clone(), tgt(&["vol", "coll"], "orc")];
        assert_eq!(edit(&state, targets, EditOp::Remove, "support", "supported").changed, 1);
        let n = &nodes_tags_impl(&state, View::Models, vec![gob]).unwrap()[0];
        assert!(!has(&n.own, "support", "supported"), "{:?}", n.own);
        assert!(has(&n.hidden, "support", "supported"), "{:?}", n.hidden);
    }

    #[test]
    fn supported_toggles_on_and_off_a_plain_model() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let orc = vec![tgt(&["vol", "coll"], "orc")];
        assert_eq!(edit(&state, orc.clone(), EditOp::Fill, "support", "supported").changed, 1);
        let n = &nodes_tags_impl(&state, View::Models, orc.clone()).unwrap()[0];
        assert!(n.own.iter().any(|t| t.kind == "support" && t.name == "supported" && t.by_user), "{:?}", n.own);
        // already on: nothing to do
        assert_eq!(edit(&state, orc.clone(), EditOp::Fill, "support", "supported").changed, 0);
        assert_eq!(edit(&state, orc.clone(), EditOp::Remove, "support", "supported").changed, 1);
        let n = &nodes_tags_impl(&state, View::Models, orc.clone()).unwrap()[0];
        assert!(!has(&n.own, "support", "supported") && n.hidden.is_empty(), "{:?}", n);
        // already off: nothing to do
        assert_eq!(edit(&state, orc, EditOp::Remove, "support", "supported").changed, 0);
    }

    #[test]
    fn supported_off_then_on_again_on_a_generated_model() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let gob = with_gob(dir.path(), &state);
        assert_eq!(edit(&state, vec![gob.clone()], EditOp::Remove, "support", "supported").changed, 1);
        assert_eq!(edit(&state, vec![gob.clone()], EditOp::Remove, "support", "supported").changed, 0);
        assert_eq!(edit(&state, vec![gob.clone()], EditOp::Fill, "support", "supported").changed, 1);
        let n = &nodes_tags_impl(&state, View::Models, vec![gob]).unwrap()[0];
        assert!(has(&n.own, "support", "supported") && n.hidden.is_empty(), "{:?}", n);
    }

    #[test]
    fn supported_is_searchable_and_not_a_tag_name() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        with_gob(dir.path(), &state);
        let run = |q: &str| -> Vec<String> {
            hit_names(&find(&state, View::Models, &[], q, SearchMode::Word, false)).into_iter().map(String::from).collect()
        };
        assert_eq!(run("supported:yes"), ["gob"]);
        let no = run("supported:no");
        assert!(no.contains(&"orc".to_string()) && no.contains(&"elf".to_string()) && !no.contains(&"gob".to_string()), "{no:?}");
        assert!(run("supported:yes supported:no").is_empty());
        assert!(run("supported:").is_empty());
        assert!(run("tag:supported").is_empty());
        tag(&state, View::Models, &["vol", "coll"], "orc", "support", "supported");
        assert_eq!(run("SUPPORTED:Yes"), ["gob", "orc"]);
        assert_eq!(run("supported:yes orc.stl"), ["orc.stl"]); // inherited from the model
        let all = crate::commands::all_tags_impl(&state).unwrap();
        assert!(all.iter().all(|t| t.kind != "support"), "{all:?}");
    }

    #[test]
    fn support_values_other_than_the_flag_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        assert!(edit_tags_impl(&state, View::Models, orc_elf(), EditOp::Add, "support".into(), "lychee".into()).is_err());
    }

    #[test]
    fn edit_tags_fill_unhides() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        let gob = with_gob(dir.path(), &state);
        crate::commands::hide_tag_impl(&state, View::Models, segs(&["vol", "coll"]), "gob".into(), "support".into(), "supported".into()).unwrap();
        assert_eq!(edit(&state, vec![gob.clone()], EditOp::Fill, "support", "supported").changed, 1);
        let n = &nodes_tags_impl(&state, View::Models, vec![gob]).unwrap()[0];
        assert!(n.own.iter().any(|t| t.kind == "support" && t.name == "supported" && !t.by_user), "{:?}", n.own);
        assert!(n.hidden.is_empty());
    }

    #[test]
    fn edit_tags_skips_shadowed() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        std::fs::write(dir.path().join("lib/Vol/Coll/Orc/orc2.png"), crate::testutil::TINY_PNG).unwrap();
        reindex(&state);
        let images = tgt(&["vol", "coll", "orc"], "images");
        let elf = tgt(&["vol", "coll"], "elf");
        let orc = tgt(&["vol", "coll"], "orc");
        assert_eq!(edit(&state, vec![images.clone(), elf.clone()], EditOp::Add, "user", "x"), EditResult { changed: 1, skipped: 1 });
        let all = vec![images.clone(), elf, orc];
        assert_eq!(edit(&state, all.clone(), EditOp::Add, "user", "y"), EditResult { changed: 2, skipped: 0 });
        let n = nodes_tags_impl(&state, View::Models, all).unwrap();
        assert!(!n[0].editable && n[0].covered);
        let n = nodes_tags_impl(&state, View::Models, vec![images]).unwrap();
        assert!(!n[0].editable && !n[0].covered);
    }

    #[test]
    fn edit_tags_refuses_edition() {
        let dir = tempfile::tempdir().unwrap();
        let state = library(dir.path());
        assert!(edit_tags_impl(&state, View::Models, orc_elf(), EditOp::Add, "edition".into(), "x".into()).is_err());
        assert!(edit_tags_impl(&state, View::Models, orc_elf(), EditOp::Fill, "edition".into(), "x".into()).is_err());
        let n = nodes_tags_impl(&state, View::Models, orc_elf()).unwrap();
        assert!(n.iter().all(|t| !has(&t.own, "edition", "x")));
    }

    // ---- inherited dots ----

    use stl_core::vtree::tags::TagKind;

    fn gtag(kind: TagKind, name: &str, by_user: bool) -> Tag {
        Tag { kind, name: name.into(), by_user }
    }

    fn tvu(kind: &str, name: &str, by_user: bool) -> TagView {
        TagView { kind: kind.into(), name: name.into(), by_user }
    }

    /// `vol/pack/{gob/gob.stl, plain/plain.stl}` in both views. `pack` has the user-set creator
    /// `zed` and tag `wip`; `gob` has the generated creator `acme` and flag `supported`.
    fn inherit_fixture() -> (Views, UserTags) {
        let mut t = Tree::new();
        let vol = t.add(0, "vol", NodeKind::Volume);
        let pack = t.add(vol, "Pack", NodeKind::Folder);
        let gob = t.add(pack, "gob", NodeKind::Model);
        let gob_stl = t.add(gob, "gob.stl", NodeKind::File);
        let plain = t.add(pack, "plain", NodeKind::Folder);
        let plain_stl = t.add(plain, "plain.stl", NodeKind::File);
        for (id, key) in [(pack, "kp"), (gob, "kg"), (gob_stl, "kf"), (plain, "kl"), (plain_stl, "kq")] {
            t.nodes[id].info.tag_keys = vec![key.to_string()];
            t.nodes[id].key = key.to_string();
        }
        t.nodes[gob].info.tags = vec![gtag(TagKind::Creator, "acme", false), gtag(TagKind::Support, "supported", false)];
        let mut user = UserTags::default();
        user.set.insert("kp".into(), vec![gtag(TagKind::Creator, "zed", true), gtag(TagKind::User, "wip", true)]);
        let views = Views { models: ViewTree::new(t.clone()), files: ViewTree::new(t), generated: Vec::new() };
        (views, user)
    }

    fn list_at(views: &Views, view: View, user: &UserTags, path: &[&str]) -> Listing {
        list(views, view, &segs(path), &HashMap::new(), user, &Shown::new(["stl"]), &Hide::none())
    }

    fn inherited_of(l: &Listing, name: &str) -> Vec<TagView> {
        item(l, name).inherited.clone()
    }

    #[test]
    fn items_inherit_the_tags_of_the_folders_above() {
        let (views, user) = inherit_fixture();
        for view in [View::Models, View::Files] {
            let l = list_at(&views, view, &user, &["vol", "pack"]);
            // a user-set creator above masks the model's generated one
            assert_eq!(item(&l, "gob").tags, [tvu("support", "supported", false)], "{view:?}");
            assert_eq!(inherited_of(&l, "gob"), [tvu("user", "wip", true), tvu("creator", "zed", true)], "{view:?}");
            assert!(item(&l, "plain").tags.is_empty());
            assert_eq!(inherited_of(&l, "plain"), [tvu("user", "wip", true), tvu("creator", "zed", true)]);
            // the folder's own tags are its own, nothing is inherited at the top
            let l = list_at(&views, view, &user, &["vol"]);
            assert_eq!(item(&l, "pack").tags, [tvu("user", "wip", true), tvu("creator", "zed", true)]);
            assert!(inherited_of(&l, "pack").is_empty());
            assert!(inherited_of(&list_at(&views, view, &user, &[]), "vol").is_empty());
        }
    }

    #[test]
    fn inheritance_reaches_through_several_levels_and_carries_flags() {
        let (views, user) = inherit_fixture();
        for view in [View::Models, View::Files] {
            let l = list_at(&views, view, &user, &["vol", "pack", "gob"]);
            let stl = item(&l, "gob.stl");
            assert!(stl.tags.is_empty());
            // `acme` stays masked all the way down; the flag turns on below the model
            assert_eq!(
                stl.inherited,
                [tvu("user", "wip", true), tvu("support", "supported", false), tvu("creator", "zed", true)],
                "{view:?}"
            );
        }
    }

    #[test]
    fn an_inherited_tag_the_item_has_too_is_shown_once() {
        let (views, mut user) = inherit_fixture();
        user.set.insert("kg".into(), vec![gtag(TagKind::User, "wip", true)]);
        let l = list_at(&views, View::Models, &user, &["vol", "pack"]);
        let gob = item(&l, "gob");
        assert_eq!(gob.tags, [tvu("user", "wip", true), tvu("support", "supported", false)]);
        assert_eq!(gob.inherited, [tvu("creator", "zed", true)]);
        // a flag set by the user above and generated here is the same tag: own wins
        user.set.get_mut("kp").unwrap().push(gtag(TagKind::Support, "supported", true));
        let l = list_at(&views, View::Models, &user, &["vol", "pack"]);
        assert_eq!(item(&l, "gob").inherited, [tvu("creator", "zed", true)]);
        assert_eq!(item(&l, "plain").inherited, [tvu("user", "wip", true), tvu("support", "supported", true), tvu("creator", "zed", true)]);
    }

    #[test]
    fn hits_inherit_from_all_their_ancestors_not_just_the_scope() {
        let (views, user) = inherit_fixture();
        fn q(text: &str) -> Query<'_> {
            Query { text, mode: SearchMode::Word, case_sensitive: false }
        }
        for view in [View::Models, View::Files] {
            let at = |scope: &[&str], text: &str| {
                search(&views, view, &segs(scope), &q(text), &HashMap::new(), &user, &Shown::new(["stl"]), &Hide::none()).unwrap()
            };
            let f = at(&[], "gob");
            assert_eq!(hit_names(&f), ["gob", "gob.stl"]);
            assert_eq!(f.hits[0].item.inherited, [tvu("user", "wip", true), tvu("creator", "zed", true)]);
            assert_eq!(f.hits[0].item.tags, [tvu("support", "supported", false)]);
            assert_eq!(f.hits[1].item.inherited.len(), 3, "{view:?}");
            // a scope inside the pack still sees the pack's tags
            let f = at(&["vol", "pack", "gob"], "gob.stl");
            assert_eq!(hit_names(&f), ["gob.stl"]);
            assert_eq!(f.hits[0].item.inherited, [tvu("user", "wip", true), tvu("support", "supported", false), tvu("creator", "zed", true)]);
            // tag terms don't change what a hit inherits
            let f = at(&[], "tag:wip plain");
            assert_eq!(hit_names(&f), ["plain", "plain.stl"]);
            assert_eq!(f.hits[1].item.inherited, [tvu("user", "wip", true), tvu("creator", "zed", true)]);
        }
    }

    #[test]
    fn inherited_serializes_camel_case() {
        let (views, user) = inherit_fixture();
        let l = list_at(&views, View::Models, &user, &["vol", "pack"]);
        let v = serde_json::to_value(&l).unwrap();
        assert_eq!(v["items"][1]["inherited"][0], serde_json::json!({ "kind": "user", "name": "wip", "byUser": true }));
        let f = search(&views, View::Models, &[], &Query { text: "gob", mode: SearchMode::Word, case_sensitive: false }, &HashMap::new(), &user, &Shown::new(["stl"]), &Hide::none()).unwrap();
        assert!(serde_json::to_value(&f).unwrap()["hits"][0]["inherited"].is_array());
    }

    // ---- find duplicates ----

    use crate::testutil::{library_of, zip as zip_of};

    fn dupes_at(state: &AppState, path: &[&str], show: bool) -> Duplicates {
        crate::commands::find_duplicates_impl(state, segs(path), show).unwrap()
    }

    /// `(parent path, name)` of every hit, set by set.
    fn dupe_names(d: &Duplicates) -> Vec<Vec<String>> {
        d.sets.iter().map(|s| s.hits.iter().map(|h| format!("{}/{}", h.parent.join("/"), h.item.name)).collect()).collect()
    }

    /// Three renamed copies of one kit and a different one, in four folders.
    fn kits() -> Vec<(&'static str, Vec<u8>)> {
        vec![
            ("A/Kit.zip", zip_of(&[("a.stl", b"aaa"), ("b.stl", b"bbbb")])),
            ("B/Other name.zip", zip_of(&[("sub/x.stl", b"bbbb"), ("y.stl", b"aaa")])),
            ("C/Third.zip", zip_of(&[("p.stl", b"aaa"), ("q.stl", b"bbbb")])),
            ("D/Different.zip", zip_of(&[("a.stl", b"aaa"), ("b.stl", b"zzzz")])),
        ]
    }

    fn kit_state(dir: &std::path::Path) -> AppState {
        let files = kits();
        library_of(dir, &files.iter().map(|(n, b)| (*n, b.as_slice())).collect::<Vec<_>>())
    }

    #[test]
    fn duplicates_group_renamed_copies_by_path() {
        let dir = tempfile::tempdir().unwrap();
        let state = kit_state(dir.path());
        let d = dupes_at(&state, &[], false);
        assert_eq!(d.path, Vec::<String>::new());
        assert!(!d.truncated);
        assert_eq!(dupe_names(&d), [["vol/a/kit", "vol/b/other name", "vol/c/third"]]);
        assert_eq!(d.sets[0].size, 7);
        let h = &d.sets[0].hits[0];
        assert_eq!((h.item.kind, h.item.badge.as_deref(), h.item.openable), ("archive", Some("zip"), true));
        assert!(h.marks.is_empty());
        // a hit works with (parent, name), like a search hit
        let l = list_folder_impl(&state, View::Files, h.parent.clone()).unwrap();
        assert!(l.items.iter().any(|i| i.name == h.item.name));
    }

    #[test]
    fn duplicates_scope_is_the_open_folder_and_below() {
        let dir = tempfile::tempdir().unwrap();
        let state = kit_state(dir.path());
        // one copy in scope is no duplicate, and the folder itself is never a copy
        assert!(dupes_at(&state, &["vol", "a"], false).sets.is_empty());
        assert!(dupes_at(&state, &["vol", "a", "kit"], false).sets.is_empty());
        // a vanished scope falls back to its deepest folder
        let d = dupes_at(&state, &["vol", "gone"], false);
        assert_eq!(d.path, ["vol"]);
        assert_eq!(d.sets.len(), 1);
    }

    #[test]
    fn duplicates_scope_lists_only_the_copies_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let files = vec![
            ("A/Kit.zip", zip_of(&[("a.stl", b"aaa")])),
            ("A/More/Kit again.zip", zip_of(&[("m.stl", b"aaa")])),
            ("B/Kit.zip", zip_of(&[("a.stl", b"aaa")])),
        ];
        let state = library_of(dir.path(), &files.iter().map(|(n, b)| (*n, b.as_slice())).collect::<Vec<_>>());
        assert_eq!(dupe_names(&dupes_at(&state, &[], false)), [["vol/a/kit", "vol/a/more/kit again", "vol/b/kit"]]);
        assert_eq!(dupe_names(&dupes_at(&state, &["vol", "a"], false)), [["vol/a/kit", "vol/a/more/kit again"]]);
    }

    #[test]
    fn hidden_archives_dont_count_unless_shown() {
        let dir = tempfile::tempdir().unwrap();
        let state = kit_state(dir.path());
        hide_in(&state, View::Files, &["vol", "b"], "other name", EditOp::Fill);
        assert_eq!(dupe_names(&dupes_at(&state, &[], false)), [["vol/a/kit", "vol/c/third"]]);
        let d = dupes_at(&state, &[], true);
        assert_eq!(dupe_names(&d), [["vol/a/kit", "vol/b/other name", "vol/c/third"]]);
        assert_eq!(d.sets[0].hits.iter().map(|h| h.item.hide).collect::<Vec<_>>(), [None, Some("own"), None]);
        // two hidden leave one: no set
        hide_in(&state, View::Files, &["vol", "c"], "third", EditOp::Fill);
        assert!(dupes_at(&state, &[], false).sets.is_empty());
        assert_eq!(dupes_at(&state, &[], true).sets[0].hits.len(), 3);
    }

    #[test]
    fn archives_under_a_hidden_folder_dont_count_and_show_dimmed() {
        let dir = tempfile::tempdir().unwrap();
        let state = kit_state(dir.path());
        hide_in(&state, View::Files, &["vol"], "b", EditOp::Fill);
        assert_eq!(dupe_names(&dupes_at(&state, &[], false)), [["vol/a/kit", "vol/c/third"]]);
        let d = dupes_at(&state, &[], true);
        assert_eq!(d.sets[0].hits.iter().map(|h| h.item.hide).collect::<Vec<_>>(), [None, Some("inherited"), None]);
    }

    #[test]
    fn inner_archives_of_duplicated_archives_are_not_listed_again() {
        let dir = tempfile::tempdir().unwrap();
        let inner = zip_of(&[("m.stl", b"mesh")]);
        let outer = zip_of(&[("inner.zip", &inner), ("readme.txt", b"hi")]);
        let files = vec![("A/Pack.zip", outer.clone()), ("B/Pack copy.zip", outer), ("C/Alone.zip", inner)];
        let state = library_of(dir.path(), &files.iter().map(|(n, b)| (*n, b.as_slice())).collect::<Vec<_>>());
        // the outer copies are the set; the inner ones are inside them, but the loose inner archive
        // is a third copy of that content, so its set stays
        let d = dupes_at(&state, &[], false);
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(dupe_names(&d), [names(&["vol/a/pack", "vol/b/pack copy"]), names(&["vol/a/pack/inner", "vol/b/pack copy/inner", "vol/c/alone"])]);
    }

    #[test]
    fn duplicates_stop_at_whole_sets_within_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let files = vec![
            ("A/Big 1.zip", zip_of(&[("a.stl", b"aaaaaaaa")])),
            ("A/Big 2.zip", zip_of(&[("b.stl", b"aaaaaaaa")])),
            ("B/Big 3.zip", zip_of(&[("c.stl", b"aaaaaaaa")])),
            ("A/Small 1.zip", zip_of(&[("a.stl", b"aa")])),
            ("B/Small 2.zip", zip_of(&[("b.stl", b"aa")])),
        ];
        let state = library_of(dir.path(), &files.iter().map(|(n, b)| (*n, b.as_slice())).collect::<Vec<_>>());
        let views = state.views().unwrap();
        let d = state.dupes(&views).unwrap();
        let user = crate::commands::user_tags(&state).unwrap();
        let hide = state.hide(&views, View::Files, &user, false);
        let run = |limit| find_duplicates(&views, &d, &[], &HashMap::new(), &user, &state.shown, &hide, limit);
        let all = run(5);
        assert_eq!((all.sets.len(), all.truncated), (2, false));
        // the second set doesn't fit whole: left out, and the note says so
        let cut = run(4);
        assert_eq!((cut.sets.len(), cut.sets[0].hits.len(), cut.truncated), (1, 3, true));
        // the first set is listed whole even when it is over the limit
        let first = run(1);
        assert_eq!((first.sets.len(), first.sets[0].hits.len(), first.truncated), (1, 3, true));
    }

    #[test]
    fn duplicates_serialize_camel_case() {
        let dir = tempfile::tempdir().unwrap();
        let state = kit_state(dir.path());
        let v = serde_json::to_value(dupes_at(&state, &[], false)).unwrap();
        assert_eq!(v["path"], serde_json::json!([]));
        assert_eq!(v["truncated"], false);
        assert_eq!(v["sets"][0]["size"], 7);
        assert_eq!(v["sets"][0]["hits"][0]["parent"], serde_json::json!(["vol", "a"]));
        assert_eq!(v["sets"][0]["hits"][0]["name"], "kit");
        assert!(v["sets"][0]["hits"][0]["marks"].is_array());
    }

    #[test]
    fn the_duplicate_index_follows_the_views() {
        let dir = tempfile::tempdir().unwrap();
        let state = kit_state(dir.path());
        let views = state.views().unwrap();
        assert!(Arc::ptr_eq(&state.dupes(&views).unwrap(), &state.dupes(&views).unwrap()));
        // a new set of views (an index run) gets a fresh index
        let fresh = {
            let conn = state.db.lock().unwrap();
            build_views(&conn).unwrap()
        };
        state.set_views(fresh);
        let views2 = state.views().unwrap();
        assert!(!Arc::ptr_eq(&state.dupes(&views2).unwrap(), &state.dupes(&views).unwrap()));
    }
}
