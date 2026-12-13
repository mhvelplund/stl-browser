//! Duplicate archives: archives whose direct members have the same sizes and CRCs, whatever the
//! archive, its members or its folders are called. A nested archive is one direct member of its
//! parent (with its own size and CRC) and an archive of its own, so a re-zipped copy of an outer
//! archive matches, and so does an inner archive that was copied somewhere else.
use std::collections::{HashMap, HashSet};

/// A direct member of an archive. An empty `crc` means the format gave none (some 7z).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub size: u64,
    pub crc: String,
}

/// An archive that was listed: an outer archive or a nested one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// The key of its Files-view node (`f:<source path>|<path inside>`).
    pub key: String,
    /// Index of the archive that holds it, when it is a nested one.
    pub parent: Option<usize>,
    pub members: Vec<Member>,
}

/// Copies of one content: `copies` index the archives; `size` is the total size of the members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Set {
    pub size: u64,
    pub copies: Vec<usize>,
}

/// The sorted `(size, crc)` list of a listing worth comparing, else `None`: it needs a member
/// with content, and every member with content needs a CRC (size alone is too weak).
fn fingerprint(a: &Archive) -> Option<Vec<(u64, &str)>> {
    if !a.members.iter().any(|m| m.size > 0 && !m.crc.is_empty()) || a.members.iter().any(|m| m.size > 0 && m.crc.is_empty()) {
        return None;
    }
    let mut f: Vec<(u64, &str)> = a.members.iter().map(|m| (m.size, m.crc.as_str())).collect();
    f.sort_unstable();
    Some(f)
}

/// Every content that two or more archives share, by their indexes in ascending order.
pub fn group(archives: &[Archive]) -> Vec<Set> {
    let mut by: HashMap<Vec<(u64, &str)>, Vec<usize>> = HashMap::new();
    for (i, a) in archives.iter().enumerate() {
        if let Some(f) = fingerprint(a) {
            by.entry(f).or_default().push(i);
        }
    }
    let mut sets: Vec<Set> = by
        .into_iter()
        .filter(|(_, c)| c.len() > 1)
        .map(|(f, copies)| Set { size: f.iter().map(|m| m.0).sum(), copies })
        .collect();
    sets.sort_by_key(|s| s.copies[0]);
    sets
}

/// The sets with only the copies for which `keep` holds, dropping those left with fewer than
/// two, then those that are just the insides of duplicated archives (every copy lies in a copy
/// of one same other set). Largest first.
pub fn visible(archives: &[Archive], sets: &[Set], keep: &dyn Fn(usize) -> bool) -> Vec<Set> {
    let sets: Vec<Set> = sets
        .iter()
        .map(|s| Set { size: s.size, copies: s.copies.iter().copied().filter(|&c| keep(c)).collect() })
        .filter(|s| s.copies.len() > 1)
        .collect();
    let set_of: HashMap<usize, usize> = sets.iter().enumerate().flat_map(|(i, s)| s.copies.iter().map(move |&c| (c, i))).collect();
    // the sets of the archives around a copy
    let around = |c: usize| -> HashSet<usize> {
        let mut out = HashSet::new();
        let mut at = archives[c].parent;
        while let Some(p) = at {
            out.extend(set_of.get(&p));
            at = archives[p].parent;
        }
        out
    };
    let mut out: Vec<Set> = sets
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            let mut inside: Option<HashSet<usize>> = None;
            for &c in &s.copies {
                let a = around(c);
                inside = Some(match inside {
                    None => a,
                    Some(prev) => prev.intersection(&a).copied().collect(),
                });
            }
            inside.is_none_or(|t| t.is_empty())
        })
        .map(|(_, s)| s.clone())
        .collect();
    out.sort_by(|a, b| b.size.cmp(&a.size).then(a.copies[0].cmp(&b.copies[0])));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(size: u64, crc: &str) -> Member {
        Member { size, crc: crc.into() }
    }

    fn a(key: &str, parent: Option<usize>, members: &[(u64, &str)]) -> Archive {
        Archive { key: key.into(), parent, members: members.iter().map(|&(s, c)| m(s, c)).collect() }
    }

    fn copies(sets: &[Set]) -> Vec<Vec<usize>> {
        sets.iter().map(|s| s.copies.clone()).collect()
    }

    #[test]
    fn same_members_match_whatever_the_order() {
        let all = [a("a", None, &[(3, "A"), (5, "B")]), a("b", None, &[(5, "B"), (3, "A")]), a("c", None, &[(3, "A")])];
        let sets = group(&all);
        assert_eq!(copies(&sets), [vec![0, 1]]);
        assert_eq!(sets[0].size, 8);
    }

    #[test]
    fn a_different_crc_or_size_or_count_does_not_match() {
        let all = [
            a("a", None, &[(3, "A"), (5, "B")]),
            a("b", None, &[(3, "A"), (5, "C")]),
            a("c", None, &[(3, "A"), (6, "B")]),
            a("d", None, &[(3, "A"), (5, "B"), (5, "B")]),
        ];
        assert!(group(&all).is_empty());
    }

    #[test]
    fn a_repeated_member_is_a_multiset() {
        let all = [a("a", None, &[(3, "A"), (3, "A")]), a("b", None, &[(3, "A"), (3, "A")]), a("c", None, &[(3, "A")])];
        assert_eq!(copies(&group(&all)), [vec![0, 1]]);
    }

    #[test]
    fn empty_and_zero_byte_archives_are_left_out() {
        let all = [a("a", None, &[]), a("b", None, &[]), a("c", None, &[(0, "00000000")]), a("d", None, &[(0, "00000000")])];
        assert!(group(&all).is_empty());
    }

    #[test]
    fn a_non_empty_member_without_a_crc_leaves_the_archive_out() {
        let all = [a("a", None, &[(3, "A"), (5, "")]), a("b", None, &[(3, "A"), (5, "")]), a("c", None, &[(5, ""), (3, "")])];
        assert!(group(&all).is_empty());
        // an empty member needs no CRC
        let ok = [a("a", None, &[(3, "A"), (0, "")]), a("b", None, &[(3, "A"), (0, "")])];
        assert_eq!(copies(&group(&ok)), [vec![0, 1]]);
    }

    #[test]
    fn a_nested_archive_is_a_member_of_its_parent() {
        // two zips holding the same inner archive (3 bytes) next to different files
        let all = [
            a("o1", None, &[(9, "X"), (1, "P")]),
            a("o1|in", Some(0), &[(2, "A"), (3, "B")]),
            a("o2", None, &[(9, "X"), (1, "Q")]),
            a("o2|in", Some(2), &[(2, "A"), (3, "B")]),
        ];
        assert_eq!(copies(&group(&all)), [vec![1, 3]]);
        let seen = visible(&all, &group(&all), &|_| true);
        assert_eq!(copies(&seen), [vec![1, 3]]);
    }

    #[test]
    fn inner_sets_of_duplicated_outer_archives_are_hidden() {
        let all = [
            a("o1", None, &[(9, "X")]),
            a("o1|in", Some(0), &[(2, "A"), (3, "B")]),
            a("o2", None, &[(9, "X")]),
            a("o2|in", Some(2), &[(2, "A"), (3, "B")]),
        ];
        let sets = group(&all);
        assert_eq!(copies(&sets), [vec![0, 2], vec![1, 3]]);
        assert_eq!(copies(&visible(&all, &sets, &|_| true)), [vec![0, 2]]);
    }

    #[test]
    fn inner_sets_two_levels_down_are_hidden_too() {
        let all = [
            a("o1", None, &[(9, "X")]),
            a("o1|mid", Some(0), &[(7, "Y")]),
            a("o1|mid|in", Some(1), &[(2, "A")]),
            a("o2", None, &[(9, "X")]),
            a("o2|mid", Some(3), &[(7, "Y")]),
            a("o2|mid|in", Some(4), &[(2, "A")]),
        ];
        assert_eq!(copies(&visible(&all, &group(&all), &|_| true)), [vec![0, 3]]);
    }

    #[test]
    fn an_inner_copy_outside_the_duplicated_archives_keeps_its_set() {
        let all = [
            a("o1", None, &[(9, "X")]),
            a("o1|in", Some(0), &[(2, "A")]),
            a("o2", None, &[(9, "X")]),
            a("o2|in", Some(2), &[(2, "A")]),
            a("loose", None, &[(2, "A")]),
        ];
        let seen = visible(&all, &group(&all), &|_| true);
        assert_eq!(copies(&seen), [vec![0, 2], vec![1, 3, 4]]);
    }

    #[test]
    fn two_copies_inside_one_archive_are_not_hidden() {
        let all = [a("o", None, &[(9, "X")]), a("o|a", Some(0), &[(2, "A")]), a("o|b", Some(0), &[(2, "A")])];
        assert_eq!(copies(&visible(&all, &group(&all), &|_| true)), [vec![1, 2]]);
    }

    #[test]
    fn copies_that_are_kept_decide_whether_a_set_shows() {
        let all = [a("a", None, &[(3, "A")]), a("b", None, &[(3, "A")]), a("c", None, &[(3, "A")])];
        let sets = group(&all);
        assert_eq!(copies(&visible(&all, &sets, &|c| c != 1)), [vec![0, 2]]);
        assert!(visible(&all, &sets, &|c| c == 0).is_empty());
    }

    #[test]
    fn a_duplicated_parent_out_of_scope_does_not_hide_the_inner_set() {
        let all = [
            a("o1", None, &[(9, "X")]),
            a("o1|in", Some(0), &[(2, "A")]),
            a("o2", None, &[(9, "X")]),
            a("o2|in", Some(2), &[(2, "A")]),
        ];
        // only one outer copy is kept: it is no duplicate, but the inner archives are
        let seen = visible(&all, &group(&all), &|c| c != 2);
        assert_eq!(copies(&seen), [vec![1, 3]]);
    }

    #[test]
    fn largest_set_first() {
        let all = [
            a("a", None, &[(3, "A")]),
            a("b", None, &[(3, "A")]),
            a("c", None, &[(30, "C")]),
            a("d", None, &[(30, "C")]),
        ];
        assert_eq!(copies(&visible(&all, &group(&all), &|_| true)), [vec![2, 3], vec![0, 1]]);
    }
}
