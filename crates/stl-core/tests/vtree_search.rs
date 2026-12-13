//! Name search over a view tree: the three modes, case, char ranges and the walk.
use stl_core::vtree::search::*;
use stl_core::vtree::tags::{Flag, Tag, TagKind};
use stl_core::vtree::{NodeId, NodeKind, Tree};

fn f(q: &str, mode: Mode, cs: bool, text: &str) -> Option<Vec<(usize, usize)>> {
    Matcher::new(q, mode, cs).unwrap().find(text)
}

fn segs(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| s.to_string()).collect()
}

#[test]
fn word_is_a_substring() {
    assert_eq!(f("orc", Mode::Word, false, "Big Orc Boss"), Some(vec![(4, 7)]));
    assert_eq!(f("ob", Mode::Word, false, "orc boss"), None);
}

#[test]
fn free_is_in_order() {
    assert_eq!(f("obo", Mode::Free, false, "orc boss"), Some(vec![(0, 1), (4, 6)]));
    assert_eq!(f("so", Mode::Free, false, "orc boss"), None);
}

#[test]
fn case_toggle() {
    for mode in [Mode::Word, Mode::Free, Mode::Regexp] {
        assert_eq!(f("Orc", mode, true, "orc"), None, "{mode:?}");
        assert!(f("Orc", mode, false, "orc").is_some(), "{mode:?}");
    }
}

#[test]
fn regexp_matches_and_rejects() {
    assert_eq!(f(r"^\d+ ", Mode::Regexp, false, "565 mira"), Some(vec![(0, 4)]));
    assert!(Matcher::new("(", Mode::Regexp, false).is_err());
}

#[test]
fn empty_regexp_match_has_no_marks() {
    assert_eq!(f("a?", Mode::Regexp, false, "xyz"), Some(vec![]));
}

#[test]
fn chars_not_bytes() {
    assert_eq!(f("fé", Mode::Word, false, "CAFÉ"), Some(vec![(2, 4)]));
    assert_eq!(f("élf", Mode::Free, false, "ÉLF x"), Some(vec![(0, 3)]));
    assert_eq!(f("é", Mode::Regexp, false, "café"), Some(vec![(3, 4)]));
}

/// `vol/coll/{orc/{orc.stl, notes.txt}, elf/elf.stl}`; returns (tree, coll, orc).
fn small() -> (Tree, NodeId, NodeId) {
    let mut t = Tree::new();
    let vol = t.add(0, "vol", NodeKind::Volume);
    let coll = t.add(vol, "coll", NodeKind::Collection);
    let orc = t.add(coll, "orc", NodeKind::Folder);
    t.add(orc, "orc.stl", NodeKind::File);
    t.add(orc, "notes.txt", NodeKind::File);
    let elf = t.add(coll, "elf", NodeKind::Folder);
    t.add(elf, "elf.stl", NodeKind::File);
    (t, coll, orc)
}

#[test]
fn walk_scope_order_keep_and_limit() {
    let (t, coll, orc) = small();
    let m = Matcher::new("o", Mode::Word, false).unwrap();
    let scope = segs(&["vol", "coll"]);
    let all = |_: &stl_core::vtree::Node| true;
    let (hits, truncated) = search(&t, coll, &scope, Some(&m), Field::Name, &all, &none(), 100);
    let names: Vec<&str> = hits.iter().map(|h| t.nodes[h.id].name.as_str()).collect();
    assert_eq!(names, ["orc", "orc.stl", "notes.txt"]);
    assert!(!truncated);
    assert_eq!(hits[1].parent, segs(&["vol", "coll", "orc"]));
    assert_eq!(hits[0].parent, scope);
    let no_orc = |n: &stl_core::vtree::Node| n.name != "orc";
    assert!(search(&t, coll, &scope, Some(&m), Field::Name, &no_orc, &none(), 100).0.is_empty());
    let (one, truncated) = search(&t, coll, &scope, Some(&m), Field::Name, &all, &none(), 1);
    assert_eq!((one.len(), truncated), (1, true));
    assert_eq!(one[0].id, orc);
}

#[test]
fn cap_with_match_all_regexp() {
    let mut t = Tree::new();
    let dir = t.add(0, "dir", NodeKind::Folder);
    for i in 0..1500 {
        t.add(dir, &format!("f{i}.stl"), NodeKind::File);
    }
    let m = Matcher::new(".*", Mode::Regexp, false).unwrap();
    let (hits, truncated) = search(&t, dir, &segs(&["dir"]), Some(&m), Field::Name, &|_| true, &none(), 1000);
    assert_eq!((hits.len(), truncated), (1000, true));
}

#[test]
fn label_field_marks_map_to_name() {
    let mut t = Tree::new();
    t.add(0, "Orc Band", NodeKind::Folder);
    let cs = |q: &str| Matcher::new(q, Mode::Word, true).unwrap();
    let (hits, _) = search(&t, 0, &[], Some(&cs("Band")), Field::Label, &|_| true, &none(), 10);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].marks, vec![(4, 8)]);
    assert!(search(&t, 0, &[], Some(&cs("band")), Field::Label, &|_| true, &none(), 10).0.is_empty());
}

fn none() -> TagFilter<'static> {
    TagFilter { flags: &[], terms: &[], own: &|_| Vec::new(), start: Inherited::default() }
}

fn tag(kind: TagKind, name: &str, by_user: bool) -> Tag {
    Tag { kind, name: name.to_string(), by_user }
}

fn terms(v: &[&str]) -> Vec<String> {
    segs(v)
}

struct Fixture {
    t: Tree,
    legion: NodeId,
    warrior: NodeId,
    arm: NodeId,
    other_arm: NodeId,
}

/// `vol/{legion/{warrior/{arm.stl, leg.stl}}, other/arm.stl}`; `legion` is tagged `tinmen`.
fn tagged() -> Fixture {
    let mut t = Tree::new();
    let vol = t.add(0, "vol", NodeKind::Volume);
    let legion = t.add(vol, "legion", NodeKind::Folder);
    let warrior = t.add(legion, "warrior", NodeKind::Folder);
    let arm = t.add(warrior, "arm.stl", NodeKind::File);
    t.add(warrior, "leg.stl", NodeKind::File);
    let other = t.add(vol, "other", NodeKind::Folder);
    let other_arm = t.add(other, "arm.stl", NodeKind::File);
    t.nodes[legion].info.tags = vec![tag(TagKind::User, "tinmen", true)];
    Fixture { t, legion, warrior, arm, other_arm }
}

fn own_of(t: &Tree) -> impl Fn(NodeId) -> Vec<Tag> + '_ {
    move |id| t.nodes[id].info.tags.clone()
}

fn ids(hits: &[Hit]) -> Vec<NodeId> {
    hits.iter().map(|h| h.id).collect()
}

#[test]
fn tag_only_search_stops_at_topmost() {
    let fx = tagged();
    let own = own_of(&fx.t);
    let want = terms(&["tinmen"]);
    let filter = TagFilter { flags: &[], terms: &want, own: &own, start: Inherited::default() };
    let (hits, truncated) = search(&fx.t, 0, &[], None, Field::Name, &|_| true, &filter, 100);
    assert_eq!(ids(&hits), [fx.legion]);
    assert!(!truncated);
    assert_eq!(hits[0].parent, segs(&["vol"]));
}

#[test]
fn tag_and_name_search_finds_inside() {
    let fx = tagged();
    let own = own_of(&fx.t);
    let want = terms(&["tinmen"]);
    let filter = TagFilter { flags: &[], terms: &want, own: &own, start: Inherited::default() };
    let m = Matcher::new("arm", Mode::Word, false).unwrap();
    let (hits, _) = search(&fx.t, 0, &[], Some(&m), Field::Name, &|_| true, &filter, 100);
    assert_eq!(ids(&hits), [fx.arm]);
    assert_ne!(fx.arm, fx.other_arm);
}

#[test]
fn scope_inside_tagged_folder_lists_children() {
    let fx = tagged();
    let own = own_of(&fx.t);
    let want = terms(&["tinmen"]);
    let scope = segs(&["vol", "legion"]);
    let start = Inherited::along(&fx.t, &scope, &own);
    let filter = TagFilter { flags: &[], terms: &want, own: &own, start };
    let (hits, _) = search(&fx.t, fx.legion, &scope, None, Field::Name, &|_| true, &filter, 100);
    assert_eq!(ids(&hits), [fx.warrior]);
}

#[test]
fn user_override_masks_generated_below() {
    let mut fx = tagged();
    fx.t.nodes[fx.legion].info.tags.push(tag(TagKind::Creator, "zed", true));
    fx.t.nodes[fx.arm].info.tags = vec![tag(TagKind::Creator, "acme", false)];
    let own = own_of(&fx.t);
    let m = Matcher::new("arm", Mode::Word, false).unwrap();
    let run = |q: &[&str]| {
        let want = terms(q);
        let filter = TagFilter { flags: &[], terms: &want, own: &own, start: Inherited::default() };
        ids(&search(&fx.t, 0, &[], Some(&m), Field::Name, &|_| true, &filter, 100).0)
    };
    assert!(run(&["acme"]).is_empty());
    assert_eq!(run(&["zed"]), [fx.arm]);
}

#[test]
fn all_terms_required() {
    let fx = tagged();
    let own = own_of(&fx.t);
    let want = terms(&["tinmen", "supported"]);
    let filter = TagFilter { flags: &[], terms: &want, own: &own, start: Inherited::default() };
    assert!(search(&fx.t, 0, &[], None, Field::Name, &|_| true, &filter, 100).0.is_empty());
    let m = Matcher::new("arm", Mode::Word, false).unwrap();
    assert!(search(&fx.t, 0, &[], Some(&m), Field::Name, &|_| true, &filter, 100).0.is_empty());
}

#[test]
fn no_matcher_and_no_terms_gives_nothing() {
    let fx = tagged();
    assert!(search(&fx.t, 0, &[], None, Field::Name, &|_| true, &none(), 100).0.is_empty());
}

#[test]
fn own_is_read_only_for_the_folders_above_hits_without_tag_terms() {
    let fx = tagged();
    let calls = std::cell::Cell::new(0);
    let own = |id: NodeId| {
        calls.set(calls.get() + 1);
        fx.t.nodes[id].info.tags.clone()
    };
    let filter = TagFilter { flags: &[], terms: &[], own: &own, start: Inherited::default() };
    let m = Matcher::new("arm", Mode::Word, false).unwrap();
    let (hits, _) = search(&fx.t, 0, &[], Some(&m), Field::Name, &|_| true, &filter, 100);
    assert_eq!(ids(&hits), [fx.arm, fx.other_arm]);
    // vol, legion, warrior and other once each; the files and the shared `vol` aren't read again
    assert_eq!(calls.get(), 4);
    calls.set(0);
    let m = Matcher::new("zzz", Mode::Word, false).unwrap();
    assert!(search(&fx.t, 0, &[], Some(&m), Field::Name, &|_| true, &filter, 100).0.is_empty());
    assert_eq!(calls.get(), 0);
}

/// The regression: a user-set creator on a variant didn't mask the model's generated creator, so
/// `tag:acme` still found the variant's subtree.
#[test]
fn user_value_masks_generated_inherited_from_above() {
    let mut t = Tree::new();
    let vol = t.add(0, "vol", NodeKind::Volume);
    let model = t.add(vol, "warrior", NodeKind::Model);
    let va = t.add(model, "a", NodeKind::Variant);
    let arm_a = t.add(va, "arm.stl", NodeKind::File);
    let vb = t.add(model, "b", NodeKind::Variant);
    let arm_b = t.add(vb, "arm.stl", NodeKind::File);
    t.nodes[model].info.tags = vec![tag(TagKind::Creator, "acme", false)];
    t.nodes[va].info.tags = vec![tag(TagKind::Creator, "zed", true)];
    let own = own_of(&t);
    let m = Matcher::new("arm", Mode::Word, false).unwrap();
    let run = |q: &[&str]| {
        let want = terms(q);
        let filter = TagFilter { flags: &[], terms: &want, own: &own, start: Inherited::default() };
        ids(&search(&t, 0, &[], Some(&m), Field::Name, &|_| true, &filter, 100).0)
    };
    assert_eq!(run(&["acme"]), [arm_b]);
    assert_eq!(run(&["zed"]), [arm_a]);
    // the same through a scope inside the variant
    let scope = segs(&["vol", "warrior", "a"]);
    let start = Inherited::along(&t, &scope, &own);
    let want = terms(&["acme"]);
    let filter = TagFilter { flags: &[], terms: &want, own: &own, start };
    assert!(search(&t, va, &scope, Some(&m), Field::Name, &|_| true, &filter, 100).0.is_empty());
}

/// A file and a folder sharing a name must not stop the walk to the scope.
#[test]
fn along_skips_a_file_with_the_folders_name() {
    let mut t = Tree::new();
    let vol = t.add(0, "vol", NodeKind::Volume);
    t.add(vol, "legion", NodeKind::File);
    let legion = t.add(vol, "legion", NodeKind::Folder);
    let arm = t.add(legion, "arm.stl", NodeKind::File);
    t.nodes[legion].info.tags = vec![tag(TagKind::User, "tinmen", true)];
    let own = own_of(&t);
    let scope = segs(&["vol", "legion"]);
    let want = terms(&["tinmen"]);
    let filter = TagFilter { flags: &[], terms: &want, own: &own, start: Inherited::along(&t, &scope, &own) };
    assert_eq!(ids(&search(&t, legion, &scope, None, Field::Name, &|_| true, &filter, 100).0), [arm]);
}

struct Flagged {
    t: Tree,
    pack: NodeId,
    warrior: NodeId,
    sup: NodeId,
    unsup: NodeId,
    mage: NodeId,
    notes: NodeId,
}

/// `vol/{pack/{warrior/{sup/arm.stl (supported), unsup/arm.stl}, mage/arm.stl (supported)}, notes/readme.pdf, empty}`.
fn flagged() -> Flagged {
    let mut t = Tree::new();
    let vol = t.add(0, "vol", NodeKind::Volume);
    let pack = t.add(vol, "pack", NodeKind::Folder);
    let warrior = t.add(pack, "warrior", NodeKind::Model);
    let sup = t.add(warrior, "sup", NodeKind::Variant);
    let unsup = t.add(warrior, "unsup", NodeKind::Variant);
    let mage = t.add(pack, "mage", NodeKind::Model);
    let notes = t.add(vol, "notes", NodeKind::Folder);
    t.add(vol, "empty", NodeKind::Folder);
    for (parent, name, kind, on) in [(sup, "arm.stl", "model", true), (unsup, "arm.stl", "model", false), (mage, "arm.stl", "model", true), (notes, "readme.pdf", "doc", false)] {
        let id = t.add(parent, name, NodeKind::File);
        t.nodes[id].info.file_kind = Some(kind.to_string());
        if on {
            t.nodes[id].info.tags = vec![tag(TagKind::Support, "supported", false)];
        }
    }
    t.nodes[sup].info.tags = vec![tag(TagKind::Support, "supported", false)];
    t.nodes[mage].info.tags = vec![tag(TagKind::Support, "supported", false)];
    Flagged { t, pack, warrior, sup, unsup, mage, notes }
}

fn run_flags(fx: &Flagged, flags: &[(Flag, bool)], scope: &[&str], from: NodeId) -> Vec<NodeId> {
    let own = own_of(&fx.t);
    let scope = segs(scope);
    let filter = TagFilter { flags, terms: &[], own: &own, start: Inherited::along(&fx.t, &scope, &own) };
    ids(&search(&fx.t, from, &scope, None, Field::Name, &|_| true, &filter, 100).0)
}

#[test]
fn supported_yes_lists_topmost_flagged() {
    let fx = flagged();
    assert_eq!(run_flags(&fx, &[(Flag::Supported, true)], &[], 0), [fx.sup, fx.mage]);
}

#[test]
fn supported_no_lists_topmost_fully_unsupported() {
    let fx = flagged();
    // the model mixes variants so its unsupported variant is the hit; docs and empty folders never are
    assert_eq!(run_flags(&fx, &[(Flag::Supported, false)], &[], 0), [fx.unsup]);
    assert_ne!(fx.warrior, fx.pack);
    assert_ne!(fx.notes, fx.unsup);
}

#[test]
fn yes_and_no_together_give_nothing() {
    let fx = flagged();
    assert!(run_flags(&fx, &[(Flag::Supported, true), (Flag::Supported, false)], &[], 0).is_empty());
}

#[test]
fn supported_scope_inherits_the_flag() {
    let fx = flagged();
    let hits = run_flags(&fx, &[(Flag::Supported, true)], &["vol", "pack", "mage"], fx.mage);
    assert_eq!(hits.len(), 1);
    assert!(run_flags(&fx, &[(Flag::Supported, false)], &["vol", "pack", "mage"], fx.mage).is_empty());
}

#[test]
fn flag_with_name_term_finds_inside() {
    let fx = flagged();
    let own = own_of(&fx.t);
    let m = Matcher::new("arm", Mode::Word, false).unwrap();
    let run = |want: bool| {
        let filter = TagFilter { flags: &[(Flag::Supported, want)], terms: &[], own: &own, start: Inherited::default() };
        search(&fx.t, 0, &[], Some(&m), Field::Name, &|_| true, &filter, 100).0.len()
    };
    assert_eq!(run(true), 2);
    assert_eq!(run(false), 1);
}

#[test]
fn tag_terms_skip_the_flag_kind() {
    let fx = flagged();
    let own = own_of(&fx.t);
    let want = terms(&["supported"]);
    let filter = TagFilter { flags: &[], terms: &want, own: &own, start: Inherited::default() };
    assert!(search(&fx.t, 0, &[], None, Field::Name, &|_| true, &filter, 100).0.is_empty());
}

// ---- the inherited read side (dots for tags from folders above) ----

fn names(tags: &[Tag]) -> Vec<(TagKind, &str, bool)> {
    tags.iter().map(|t| (t.kind, t.name.as_str(), t.by_user)).collect()
}

#[test]
fn split_with_nothing_inherited_keeps_own() {
    let own = vec![tag(TagKind::User, "wip", true)];
    let (vis, extra) = Inherited::default().split(&own);
    assert_eq!(vis, own);
    assert!(extra.is_empty());
    assert!(Inherited::default().tags().is_empty());
}

#[test]
fn split_lists_what_comes_from_above_sorted() {
    let above = Inherited::default().push(&[tag(TagKind::Creator, "acme", true), tag(TagKind::User, "tinmen", true)]);
    assert_eq!(names(&above.tags()), [(TagKind::User, "tinmen", true), (TagKind::Creator, "acme", true)]);
    let (vis, extra) = above.split(&[]);
    assert!(vis.is_empty());
    assert_eq!(names(&extra), [(TagKind::User, "tinmen", true), (TagKind::Creator, "acme", true)]);
}

#[test]
fn split_drops_inherited_tags_the_item_already_has() {
    let above = Inherited::default().push(&[tag(TagKind::User, "tinmen", true), tag(TagKind::User, "wip", true)]);
    // the same (kind, name) generated or user-set: own wins whatever `by_user` says
    let own = vec![tag(TagKind::User, "tinmen", true)];
    let (vis, extra) = above.split(&own);
    assert_eq!(vis, own);
    assert_eq!(names(&extra), [(TagKind::User, "wip", true)]);
}

#[test]
fn split_masks_generated_own_under_a_user_set_value() {
    let above = Inherited::default().push(&[tag(TagKind::Creator, "zed", true)]);
    let own = vec![tag(TagKind::Creator, "acme", false), tag(TagKind::User, "wip", true)];
    let (vis, extra) = above.split(&own);
    assert_eq!(names(&vis), [(TagKind::User, "wip", true)]);
    assert_eq!(names(&extra), [(TagKind::Creator, "zed", true)]);
    assert_eq!(above.visible_own(&own), vis);
    // a user-set value of the same kind below stays visible, and replaces nothing above it
    let own = vec![tag(TagKind::Creator, "acme", true)];
    let (vis, extra) = above.split(&own);
    assert_eq!(vis, own);
    assert_eq!(names(&extra), [(TagKind::Creator, "zed", true)]);
}

#[test]
fn split_drops_generated_inherited_masked_by_a_user_value_further_down() {
    let above = Inherited::default().push(&[tag(TagKind::Creator, "acme", false)]).push(&[tag(TagKind::Creator, "zed", true)]);
    assert_eq!(names(&above.tags()), [(TagKind::Creator, "zed", true)]);
}

#[test]
fn split_flags_are_never_overridden() {
    let flag = tag(TagKind::Support, "supported", false);
    let above = Inherited::default().push(&[tag(TagKind::Support, "supported", true)]);
    // a generated flag below a user-set one is the same tag: deduped, not masked
    let (vis, extra) = above.split(std::slice::from_ref(&flag));
    assert_eq!(vis, [flag.clone()]);
    assert!(extra.is_empty());
    // with only the flag above, it is the inherited one
    let (vis, extra) = above.split(&[]);
    assert!(vis.is_empty());
    assert_eq!(names(&extra), [(TagKind::Support, "supported", true)]);
}

#[test]
fn hits_carry_the_inherited_set_of_their_parent() {
    let fx = tagged();
    let own = own_of(&fx.t);
    let m = Matcher::new("arm", Mode::Word, false).unwrap();
    // no tag terms: the walk still carries what each hit inherits
    let (hits, _) = search(&fx.t, 0, &[], Some(&m), Field::Name, &|_| true, &none_with(&own), 100);
    assert_eq!(ids(&hits), [fx.arm, fx.other_arm]);
    assert_eq!(names(&hits[0].inherited.tags()), [(TagKind::User, "tinmen", true)]);
    assert!(hits[1].inherited.tags().is_empty());
    // with tag terms too
    let want = terms(&["tinmen"]);
    let filter = TagFilter { flags: &[], terms: &want, own: &own, start: Inherited::default() };
    let (hits, _) = search(&fx.t, 0, &[], Some(&m), Field::Name, &|_| true, &filter, 100);
    assert_eq!(ids(&hits), [fx.arm]);
    assert_eq!(names(&hits[0].inherited.tags()), [(TagKind::User, "tinmen", true)]);
    // a hit's own tags are not in its set, and a scope's start is
    let scope = segs(&["vol", "legion"]);
    let filter = TagFilter { flags: &[], terms: &[], own: &own, start: Inherited::along(&fx.t, &scope, &own) };
    let (hits, _) = search(&fx.t, fx.legion, &scope, Some(&m), Field::Name, &|_| true, &filter, 100);
    assert_eq!(ids(&hits), [fx.arm]);
    assert_eq!(names(&hits[0].inherited.tags()), [(TagKind::User, "tinmen", true)]);
}

fn none_with<'a>(own: &'a dyn Fn(NodeId) -> Vec<Tag>) -> TagFilter<'a> {
    TagFilter { flags: &[], terms: &[], own, start: Inherited::default() }
}
