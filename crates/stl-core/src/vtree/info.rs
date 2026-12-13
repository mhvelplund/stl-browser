//! What a folder holds, for its info box: the mesh files below it (exactly the leaves
//! `Counts.files` counts), their total size, and how many of those files carry each tag, own or
//! inherited (also from the folders above the hovered one).
use std::collections::BTreeSet;
use std::rc::Rc;

use super::search::Inherited;
use super::tags::{Tag, TagKind, HIDDEN};
use super::{Node, NodeId, NodeKind, Tree};

/// How many of a folder's mesh files have the tag (kind, name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagCount {
    pub kind: TagKind,
    pub name: String,
    pub count: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderInfo {
    /// Mesh files (`model` / `scene`) at or below the node, as `counts` counts them.
    pub files: u32,
    /// Their size in bytes (a file the index has no size for adds nothing).
    pub bytes: u64,
    /// One row per (kind, name) found on those files, ordered by kind, then count (most first),
    /// then name. The Hidden flag is a row of kind `Hidden`; the Supported flag one of kind `Support`.
    pub tags: Vec<TagCount>,
}

fn is_mesh(n: &Node) -> bool {
    n.kind == NodeKind::File && matches!(n.info.file_kind.as_deref(), Some("model" | "scene"))
}

/// Walk the subtree of `id` once. `start` is what the node inherits from the folders above it
/// (not its own tags); `own` gives a node's effective tags with the Hidden flag added when the
/// node is hidden; `skip(parent, child)` leaves a child out, as the listing and counts do.
pub fn folder_info(
    t: &Tree,
    id: NodeId,
    start: &Inherited,
    own: &dyn Fn(NodeId) -> Vec<Tag>,
    skip: &dyn Fn(&Node, &Node) -> bool,
) -> FolderInfo {
    let mut out = FolderInfo::default();
    let mut counts: std::collections::HashMap<(TagKind, String), u32> = std::collections::HashMap::new();
    // each frame holds what its node inherits from above
    let mut stack: Vec<(NodeId, Rc<Inherited>)> = vec![(id, Rc::new(start.clone()))];
    while let Some((i, above)) = stack.pop() {
        let n = &t.nodes[i];
        if is_mesh(n) {
            out.files += 1;
            out.bytes += n.info.size.unwrap_or(0);
            let own = own(i);
            let mut set: BTreeSet<(TagKind, String)> = BTreeSet::new();
            for tag in above.visible_own(&own).into_iter().chain(above.tags()) {
                if tag.kind != TagKind::Hidden {
                    set.insert((tag.kind, tag.name));
                }
            }
            if above.is_hidden() || own.iter().any(|t| t.kind == TagKind::Hidden) {
                set.insert((TagKind::Hidden, HIDDEN.to_string()));
            }
            for key in set {
                *counts.entry(key).or_default() += 1;
            }
            continue;
        }
        if n.children.is_empty() {
            continue;
        }
        let below = Rc::new(above.push(&own(i)));
        for &c in n.children.iter().filter(|&&c| !skip(n, &t.nodes[c])) {
            stack.push((c, below.clone()));
        }
    }
    let mut tags: Vec<TagCount> = counts.into_iter().map(|((kind, name), count)| TagCount { kind, name, count }).collect();
    tags.sort_by(|a, b| a.kind.cmp(&b.kind).then(b.count.cmp(&a.count)).then_with(|| a.name.cmp(&b.name)));
    out.tags = tags;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vtree::counts_skipping;
    use crate::vtree::tags::{Flag, SUPPORTED};
    use std::collections::HashMap;

    fn tag(kind: TagKind, name: &str, by_user: bool) -> Tag {
        Tag { kind, name: name.into(), by_user }
    }

    fn mesh(t: &mut Tree, parent: NodeId, name: &str, size: Option<u64>) -> NodeId {
        let id = t.add(parent, name, NodeKind::File);
        t.nodes[id].info.file_kind = Some("model".into());
        t.nodes[id].info.entry_id = Some(id as i64);
        t.nodes[id].info.size = size;
        id
    }

    /// Per-node own tags by id.
    fn owns(map: Vec<(NodeId, Vec<Tag>)>) -> impl Fn(NodeId) -> Vec<Tag> {
        let m: HashMap<NodeId, Vec<Tag>> = map.into_iter().collect();
        move |id| m.get(&id).cloned().unwrap_or_default()
    }

    fn rows(i: &FolderInfo) -> Vec<(TagKind, &str, u32)> {
        i.tags.iter().map(|t| (t.kind, t.name.as_str(), t.count)).collect()
    }

    fn run(t: &Tree, id: NodeId, start: &Inherited, own: &dyn Fn(NodeId) -> Vec<Tag>) -> FolderInfo {
        folder_info(t, id, start, own, &|_, _| false)
    }

    #[test]
    fn counts_and_sizes_only_mesh_files() {
        let mut t = Tree::new();
        let m = t.add(0, "m", NodeKind::Model);
        mesh(&mut t, m, "a.stl", Some(1_000_000));
        mesh(&mut t, m, "b.stl", None);
        let imgs = t.add(m, "images", NodeKind::Images);
        t.add(imgs, "p.jpg", NodeKind::Image);
        for (n, k) in [("c.mtl", "companion"), ("p.png", "image"), ("n.txt", "doc")] {
            let id = t.add(m, n, NodeKind::File);
            t.nodes[id].info.file_kind = Some(k.into());
            t.nodes[id].info.size = Some(77);
        }
        let l = t.add(m, "x.lys", NodeKind::File);
        t.nodes[l].info.file_kind = Some("scene".into());
        t.nodes[l].info.size = Some(500_000);
        t.add(m, "locked", NodeKind::Locked);
        let i = run(&t, m, &Inherited::default(), &owns(vec![]));
        assert_eq!((i.files, i.bytes), (3, 1_500_000));
        assert!(i.tags.is_empty());
    }

    #[test]
    fn an_empty_folder_is_zero() {
        let mut t = Tree::new();
        let f = t.add(0, "f", NodeKind::Folder);
        assert_eq!(run(&t, f, &Inherited::default(), &owns(vec![])), FolderInfo::default());
    }

    #[test]
    fn the_file_count_equals_the_tile_count_with_and_without_skips() {
        let mut t = Tree::new();
        let c = t.add(0, "c", NodeKind::Collection);
        let a = t.add(c, "a", NodeKind::Model);
        let b = t.add(c, "b", NodeKind::Model);
        let part = t.add(b, "part", NodeKind::Part);
        mesh(&mut t, a, "1.stl", Some(1));
        mesh(&mut t, a, "2.stl", Some(1));
        mesh(&mut t, part, "3.stl", Some(1));
        let img = t.add(b, "z.png", NodeKind::File);
        t.nodes[img].info.file_kind = Some("image".into());
        let skip_part: &dyn Fn(&Node, &Node) -> bool = &|_, child| child.name == "part";
        for skip in [&(|_: &Node, _: &Node| false) as &dyn Fn(&Node, &Node) -> bool, skip_part] {
            let counts = counts_skipping(&t, skip);
            for id in [c, a, b, part] {
                let i = folder_info(&t, id, &Inherited::default(), &owns(vec![]), skip);
                assert_eq!(i.files, counts[id].files, "node {id}");
            }
        }
    }

    #[test]
    fn skipped_children_are_neither_counted_nor_sized() {
        let mut t = Tree::new();
        let m = t.add(0, "m", NodeKind::Model);
        mesh(&mut t, m, "keep.stl", Some(10));
        mesh(&mut t, m, "gone.stl", Some(90));
        let i = folder_info(&t, m, &Inherited::default(), &owns(vec![]), &|_, child| child.name == "gone.stl");
        assert_eq!((i.files, i.bytes), (1, 10));
    }

    #[test]
    fn tags_count_files_that_have_them_own_or_from_any_folder_above() {
        let mut t = Tree::new();
        let top = t.add(0, "top", NodeKind::Group);
        let hov = t.add(top, "hov", NodeKind::Model);
        let sub = t.add(hov, "sub", NodeKind::Variant);
        let a = mesh(&mut t, hov, "a.stl", Some(1));
        let b = mesh(&mut t, sub, "b.stl", Some(1));
        mesh(&mut t, sub, "c.stl", Some(1));
        let own = owns(vec![
            (top, vec![tag(TagKind::Creator, "ann", false)]),
            (hov, vec![tag(TagKind::User, "orc", true)]),
            (sub, vec![tag(TagKind::User, "elf", true)]),
            (a, vec![tag(TagKind::User, "solo", true), tag(TagKind::User, "orc", true)]),
            (b, vec![tag(TagKind::Edition, "5e", false)]),
        ]);
        // what the hovered folder inherits: the folders above it, `top` included
        let start = Inherited::default().push(&own(top));
        let i = run(&t, hov, &start, &own);
        assert_eq!(i.files, 3);
        assert_eq!(
            rows(&i),
            [
                (TagKind::User, "orc", 3),
                (TagKind::User, "elf", 2),
                (TagKind::User, "solo", 1),
                (TagKind::Creator, "ann", 3),
                (TagKind::Edition, "5e", 1),
            ]
        );
    }

    #[test]
    fn a_tag_present_twice_on_a_file_counts_once() {
        let mut t = Tree::new();
        let f = t.add(0, "f", NodeKind::Folder);
        let a = mesh(&mut t, f, "a.stl", None);
        let own = owns(vec![(f, vec![tag(TagKind::User, "x", true)]), (a, vec![tag(TagKind::User, "x", true), tag(TagKind::User, "x", false)])]);
        assert_eq!(rows(&run(&t, f, &Inherited::default(), &own)), [(TagKind::User, "x", 1)]);
    }

    #[test]
    fn a_user_set_creator_above_overrides_generated_ones_below() {
        let mut t = Tree::new();
        let top = t.add(0, "top", NodeKind::Group);
        let hov = t.add(top, "hov", NodeKind::Model);
        let a = mesh(&mut t, hov, "a.stl", None);
        let own = owns(vec![(top, vec![tag(TagKind::Creator, "mine", true)]), (a, vec![tag(TagKind::Creator, "parsed", false)])]);
        let start = Inherited::default().push(&own(top));
        assert_eq!(rows(&run(&t, hov, &start, &own)), [(TagKind::Creator, "mine", 1)]);
        // a user-set creator on the hovered folder masks the generated one on its file too
        let own = owns(vec![(hov, vec![tag(TagKind::Creator, "mine", true)]), (a, vec![tag(TagKind::Creator, "parsed", false)])]);
        assert_eq!(rows(&run(&t, hov, &Inherited::default(), &own)), [(TagKind::Creator, "mine", 1)]);
    }

    #[test]
    fn the_supported_flag_counts_from_the_file_or_a_folder_above() {
        let mut t = Tree::new();
        let hov = t.add(0, "hov", NodeKind::Model);
        let sup = t.add(hov, "sup", NodeKind::Variant);
        mesh(&mut t, hov, "a.stl", None);
        mesh(&mut t, sup, "b.stl", None);
        mesh(&mut t, sup, "c.stl", None);
        let flag = tag(TagKind::Support, SUPPORTED, false);
        let own = owns(vec![(sup, vec![flag.clone()])]);
        let i = run(&t, hov, &Inherited::default(), &own);
        assert_eq!(rows(&i), [(TagKind::Support, SUPPORTED, 2)]);
        assert!(Inherited::default().push(&[flag]).has_flag(&[], Flag::Supported));
    }

    #[test]
    fn hidden_files_and_folders_count_as_hidden_rows() {
        let mut t = Tree::new();
        let hov = t.add(0, "hov", NodeKind::Folder);
        let hid_dir = t.add(hov, "hid", NodeKind::Folder);
        let a = mesh(&mut t, hov, "a.stl", None);
        mesh(&mut t, hov, "b.stl", None);
        mesh(&mut t, hid_dir, "c.stl", None);
        let hidden = tag(TagKind::Hidden, HIDDEN, true);
        let own = owns(vec![(a, vec![hidden.clone()]), (hid_dir, vec![hidden])]);
        let i = run(&t, hov, &Inherited::default(), &own);
        assert_eq!(i.files, 3);
        assert_eq!(rows(&i), [(TagKind::Hidden, HIDDEN, 2)]);
        // hovering a hidden folder: everything in it is hidden through it
        let start = Inherited::default();
        let i = run(&t, hid_dir, &start, &own);
        assert_eq!(rows(&i), [(TagKind::Hidden, HIDDEN, 1)]);
    }

    #[test]
    fn rows_order_by_kind_then_count_then_name() {
        let mut t = Tree::new();
        let f = t.add(0, "f", NodeKind::Folder);
        let a = mesh(&mut t, f, "a.stl", None);
        let b = mesh(&mut t, f, "b.stl", None);
        let own = owns(vec![
            (a, vec![tag(TagKind::User, "zed", true), tag(TagKind::User, "amy", true), tag(TagKind::Edition, "8e", false)]),
            (b, vec![tag(TagKind::User, "zed", true), tag(TagKind::User, "bob", true), tag(TagKind::Support, SUPPORTED, false)]),
        ]);
        assert_eq!(
            rows(&run(&t, f, &Inherited::default(), &own)),
            [
                (TagKind::User, "zed", 2),
                (TagKind::User, "amy", 1),
                (TagKind::User, "bob", 1),
                (TagKind::Support, SUPPORTED, 1),
                (TagKind::Edition, "8e", 1),
            ]
        );
    }

    #[test]
    fn a_shared_subtree_is_walked_per_path() {
        // an inner-root volume shares children with another folder: each hover walks its own subtree once
        let mut t = Tree::new();
        let outer = t.add(0, "outer", NodeKind::Volume);
        let m = t.add(outer, "m", NodeKind::Model);
        mesh(&mut t, m, "a.stl", Some(5));
        let inner = t.add(0, "inner", NodeKind::Volume);
        t.nodes[inner].children = vec![m];
        let (o, i) = (run(&t, outer, &Inherited::default(), &owns(vec![])), run(&t, inner, &Inherited::default(), &owns(vec![])));
        assert_eq!((o.files, o.bytes), (1, 5));
        assert_eq!(o, i);
    }
}
