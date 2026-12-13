//! Hidden items: the real-path prefix rule, own vs inherited state, pruned counts, the Hidden
//! flag in searches and the export plan that leaves hidden items out.
use stl_core::vtree::export::{ExportKind, export_plan_hiding};
use stl_core::vtree::hide::{HideState, HiddenItems, counts_visible, hide_state};
use stl_core::vtree::search::{Field, Inherited, TagFilter, search};
use stl_core::vtree::tags::{Flag, HIDDEN, Tag, TagKind, UserTags, link_tags, parse_query, tag_key};
use stl_core::vtree::{Node, NodeId, NodeKind, Tree, counts};

fn hidden(keys: &[&str]) -> HiddenItems {
    HiddenItems::new(keys.iter().map(|k| tag_key(k)))
}

/// `vol/{pack/{orc/orc.stl, elf/elf.stl}, loose/x.stl}`; every node's real path is under `C:\Lib`.
struct Fx {
    t: Tree,
    pack: NodeId,
    orc: NodeId,
    elf: NodeId,
    orc_stl: NodeId,
    loose: NodeId,
}

fn fx() -> Fx {
    let mut t = Tree::new();
    let vol = t.add(0, "vol", NodeKind::Volume);
    t.nodes[vol].real = vec![r"C:\Lib".into()];
    let pack = t.add(vol, "pack", NodeKind::Folder);
    t.nodes[pack].real = vec![r"C:\Lib\Pack".into()];
    let orc = t.add(pack, "orc", NodeKind::Folder);
    t.nodes[orc].real = vec![r"C:\Lib\Pack\Orc".into()];
    let elf = t.add(pack, "elf", NodeKind::Folder);
    t.nodes[elf].real = vec![r"C:\Lib\Pack\Elf".into()];
    let loose = t.add(vol, "loose", NodeKind::Folder);
    t.nodes[loose].real = vec![r"C:\Lib\Loose".into()];
    let leaf = |t: &mut Tree, parent: NodeId, name: &str, real: &str, entry: i64| {
        let id = t.add(parent, name, NodeKind::File);
        t.nodes[id].real = vec![real.into()];
        t.nodes[id].info.entry_id = Some(entry);
        t.nodes[id].info.file_kind = Some("model".into());
        id
    };
    let orc_stl = leaf(&mut t, orc, "orc.stl", r"C:\Lib\Pack\Orc\orc.stl", 1);
    leaf(&mut t, elf, "elf.stl", r"C:\Lib\Pack\Elf\elf.stl", 2);
    leaf(&mut t, loose, "x.stl", r"C:\Lib\Loose\x.stl", 3);
    link_tags(&mut t);
    Fx { t, pack, orc, elf, orc_stl, loose }
}

#[test]
fn covers_equal_or_below_cut_at_folders_and_archives() {
    let h = hidden(&[r"C:\Lib\Pack.zip"]);
    assert!(h.covers(&tag_key(r"C:\Lib\Pack.zip")));
    assert!(h.covers(&tag_key(r"C:\Lib\Pack.zip!a\b.stl")));
    assert!(h.covers(&tag_key(r"C:\Lib\Pack.zip\x")));
    assert!(!h.covers(&tag_key(r"C:\Lib\Pack.zip2")));
    assert!(!h.covers(&tag_key(r"C:\Lib")));
    assert!(!HiddenItems::default().covers("r:c:\\lib"));
}

#[test]
fn a_node_is_hidden_only_when_every_key_is_covered() {
    let mut f = fx();
    let h = hidden(&[r"C:\Lib\Pack\Orc"]);
    assert!(h.is_hidden(&f.t.nodes[f.orc]));
    assert!(h.is_hidden(&f.t.nodes[f.orc_stl]));
    assert!(!h.is_hidden(&f.t.nodes[f.pack]));
    assert!(!h.is_hidden(&f.t.nodes[f.elf]));
    // a node merged from a hidden and a visible place is visible
    f.t.nodes[f.pack].real = vec![r"C:\Lib\Pack\Orc".into(), r"C:\Lib\Other".into()];
    link_tags(&mut f.t);
    assert!(!h.is_hidden(&f.t.nodes[f.pack]));
    // a node without keys (the root) is never hidden
    assert!(!hidden(&[r"C:\Lib"]).is_hidden(&f.t.nodes[0]));
}

#[test]
fn own_means_every_key_is_itself_hidden() {
    let f = fx();
    let h = hidden(&[r"C:\Lib\Pack\Orc"]);
    assert_eq!(hide_state(&h, &f.t.nodes[f.orc], false), Some(HideState::Own));
    assert_eq!(hide_state(&h, &f.t.nodes[f.orc_stl], false), Some(HideState::Inherited));
    assert_eq!(hide_state(&h, &f.t.nodes[f.elf], false), None);
    // listed under a hidden folder
    assert_eq!(hide_state(&h, &f.t.nodes[f.elf], true), Some(HideState::Inherited));
    assert_eq!(HideState::Own.as_str(), "own");
    assert_eq!(HideState::Inherited.as_str(), "inherited");
}

#[test]
fn the_flag_is_not_an_ordinary_tag() {
    let f = fx();
    let key = tag_key(r"C:\Lib\Pack\Orc");
    let mut u = UserTags::default();
    let flag = Tag { kind: TagKind::Hidden, name: HIDDEN.into(), by_user: true };
    let wip = Tag { kind: TagKind::User, name: "wip".into(), by_user: true };
    u.set.insert(key.clone(), vec![wip.clone(), flag]);
    assert_eq!(u.effective(&f.t.nodes[f.orc]), vec![wip]);
    assert_eq!(u.hidden_items(), hidden(&[r"C:\Lib\Pack\Orc"]));
    assert_eq!(TagKind::parse("hidden"), Some(TagKind::Hidden));
    assert_eq!(Flag::parse("Hidden"), Some(Flag::Hidden));
    assert_eq!((Flag::Hidden.key(), Flag::Hidden.name(), Flag::Hidden.kind()), ("hidden", HIDDEN, TagKind::Hidden));
    assert_eq!(parse_query("orc hidden:yes").flags, vec![(Flag::Hidden, true)]);
}

#[test]
fn counts_leave_out_hidden_subtrees() {
    let f = fx();
    let all = counts(&f.t);
    assert_eq!(all[0].files, 3);
    let h = hidden(&[r"C:\Lib\Pack\Orc"]);
    let pruned = counts_visible(&f.t, &h);
    assert_eq!(pruned[0].files, 2);
    assert_eq!(pruned[f.pack].files, 1);
    // the hidden node still knows its own counts
    assert_eq!(pruned[f.orc].files, 1);
    assert_eq!(counts_visible(&f.t, &HiddenItems::default()), all);
}

fn run(f: &Fx, h: &HiddenItems, flags: &[(Flag, bool)], prune: bool, text_hit_all: bool) -> Vec<NodeId> {
    let own = |id: NodeId| h.with_flag(&f.t.nodes[id], Vec::new());
    let filter = TagFilter { flags, terms: &[], own: &own, start: Inherited::default() };
    let keep = |n: &Node| !(prune && h.is_hidden(n));
    let m = text_hit_all.then(|| stl_core::vtree::search::Matcher::new(".stl", stl_core::vtree::search::Mode::Word, false).unwrap());
    search(&f.t, 0, &[], m.as_ref(), Field::Name, &keep, &filter, 100).0.iter().map(|x| x.id).collect()
}

#[test]
fn a_name_search_skips_hidden_nodes_when_pruned() {
    let f = fx();
    let h = hidden(&[r"C:\Lib\Pack\Orc"]);
    assert_eq!(run(&f, &h, &[], true, true).len(), 2);
    assert_eq!(run(&f, &h, &[], false, true).len(), 3);
}

#[test]
fn hidden_terms_pass_hidden_nodes_and_what_inherits_it() {
    let f = fx();
    let h = hidden(&[r"C:\Lib\Pack\Orc"]);
    // topmost hidden node; the walk doesn't descend into a hit
    assert_eq!(run(&f, &h, &[(Flag::Hidden, true)], false, false), [f.orc]);
    // not hidden: the topmost visible ones
    assert_eq!(run(&f, &h, &[(Flag::Hidden, false)], false, false), [1]);
    // with a name match the hidden file below is found, with the flag inherited
    let h = hidden(&[r"C:\Lib\Pack"]);
    assert_eq!(run(&f, &h, &[(Flag::Hidden, true)], false, true).len(), 2);
    assert_eq!(run(&f, &h, &[(Flag::Hidden, false)], false, true), [f.t.nodes[f.loose].children[0]]);
}

#[test]
fn hits_know_when_a_folder_above_hides_them() {
    let f = fx();
    let h = hidden(&[r"C:\Lib\Pack\Orc"]);
    let own = |id: NodeId| h.with_flag(&f.t.nodes[id], Vec::new());
    let filter = TagFilter { flags: &[(Flag::Hidden, true)], terms: &[], own: &own, start: Inherited::default() };
    let m = stl_core::vtree::search::Matcher::new("orc.stl", stl_core::vtree::search::Mode::Word, false).unwrap();
    let (hits, _) = search(&f.t, 0, &[], Some(&m), Field::Name, &|_| true, &filter, 100);
    assert_eq!(hits.len(), 1);
    assert!(hits[0].inherited.is_hidden());
    // the flag is not listed as an inherited tag
    assert!(hits[0].inherited.tags().is_empty());
}

fn plan_rels(p: &stl_core::vtree::export::ExportPlan) -> Vec<&str> {
    p.items.iter().map(|i| i.rel.as_str()).collect()
}

#[test]
fn an_export_leaves_out_hidden_items_below_the_targets_and_counts_their_files() {
    let f = fx();
    let h = hidden(&[r"C:\Lib\Pack\Orc"]);
    let p = export_plan_hiding(&f.t, &[f.pack], &|_| true, &|n| h.is_hidden(n));
    assert_eq!(plan_rels(&p), ["pack", "pack/elf", "pack/elf/elf.stl"]);
    assert_eq!(p.hidden, 1);
    assert!(p.items.iter().all(|i| i.kind != ExportKind::File { entry_id: 1 }));
}

#[test]
fn a_hidden_target_is_written_whole() {
    let f = fx();
    let h = hidden(&[r"C:\Lib\Pack\Orc"]);
    let p = export_plan_hiding(&f.t, &[f.orc], &|_| true, &|n| h.is_hidden(n));
    assert_eq!(plan_rels(&p), ["orc", "orc/orc.stl"]);
    assert_eq!(p.hidden, 0);
}

#[test]
fn a_hidden_item_inside_a_hidden_target_is_kept_with_it() {
    let f = fx();
    let h = hidden(&[r"C:\Lib\Pack"]);
    let p = export_plan_hiding(&f.t, &[f.pack], &|_| true, &|n| h.is_hidden(n));
    assert_eq!(plan_rels(&p), ["pack", "pack/orc", "pack/orc/orc.stl", "pack/elf", "pack/elf/elf.stl"]);
}
