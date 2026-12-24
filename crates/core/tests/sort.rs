use procwatch_core::model::ProcessRow;
use procwatch_core::sort::{SortDir, SortKey, StableSorter};
use procwatch_core::tree::{build_tree, TreeNode};

fn row(pid: u32, parent: Option<u32>, cpu: Option<f32>) -> ProcessRow {
    ProcessRow { pid, parent, name: format!("p{pid}"), cpu_percent: cpu, ..Default::default() }
}

fn pids(nodes: &[TreeNode]) -> Vec<u32> {
    nodes.iter().map(|n| n.row.pid).collect()
}

// Catches equal values swapping places every refresh, which makes the list flicker.
#[test]
fn ties_keep_previous_order() {
    let mut s = StableSorter::new();
    let mut t = build_tree(&[row(1, None, Some(1.0)), row(2, None, Some(2.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, false); // 2,1
    let mut t = build_tree(&[row(1, None, Some(3.0)), row(2, None, Some(3.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, false);
    assert_eq!(pids(&t), vec![2, 1]);
}

// Unreadable values ("—") must stay at the bottom; a plain reversed sort would put them on top
// when sorting ascending.
#[test]
fn none_sorts_last_both_directions() {
    for dir in [SortDir::Asc, SortDir::Desc] {
        let mut s = StableSorter::new();
        let mut t = build_tree(&[row(1, None, None), row(2, None, Some(1.0)), row(3, None, Some(2.0))]);
        s.sort(&mut t, SortKey::Cpu, dir, false);
        assert_eq!(*pids(&t).last().unwrap(), 1, "{dir:?}");
    }
}

// While the pointer is over the list, rows must not move under it (a click would hit the wrong
// process); catches the freeze being ignored when values change.
#[test]
fn frozen_keeps_order_even_if_values_change() {
    let mut s = StableSorter::new();
    let mut t = build_tree(&[row(1, None, Some(1.0)), row(2, None, Some(2.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, false); // 2,1
    let mut t = build_tree(&[row(1, None, Some(9.0)), row(2, None, Some(2.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, true);
    assert_eq!(pids(&t), vec![2, 1]);
}

// Catches a frozen list keeping exited processes or inserting new ones above existing rows.
#[test]
fn frozen_appends_new_and_drops_gone() {
    let mut s = StableSorter::new();
    let mut t = build_tree(&[row(1, None, Some(1.0)), row(2, None, Some(2.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, false); // 2,1
    let mut t = build_tree(&[row(1, None, Some(1.0)), row(3, None, Some(50.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, true);
    assert_eq!(pids(&t), vec![1, 3]);
}

// Catches only the top level being sorted, leaving child processes in arbitrary order.
#[test]
fn children_sorted_within_parent() {
    let mut s = StableSorter::new();
    let mut t = build_tree(&[row(1, None, Some(0.0)), row(2, Some(1), Some(1.0)), row(3, Some(1), Some(7.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, false);
    assert_eq!(pids(&t[0].children), vec![3, 2]);
}

// Catches parents sorted by their own value only, which buries an app whose work is in a child.
#[test]
fn parents_sort_by_totals() {
    let mut s = StableSorter::new();
    // pid 1 has small own cpu but a busy child; it must sort above pid 4.
    let mut t = build_tree(&[row(1, None, Some(0.1)), row(2, Some(1), Some(40.0)), row(4, None, Some(10.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, false);
    assert_eq!(pids(&t), vec![1, 4]);
}

// Pointer already over the list when the app opens: nothing to keep, so sort normally; catches
// the first list being left unsorted.
#[test]
fn frozen_with_no_history_still_sorts_new_rows() {
    let mut s = StableSorter::new();
    let mut t = build_tree(&[row(1, None, Some(1.0)), row(2, None, Some(9.0)), row(3, None, Some(5.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, true);
    assert_eq!(pids(&t), vec![2, 3, 1]);
}

// Catches new rows appended in arrival order instead of sorted among themselves.
#[test]
fn frozen_new_rows_go_after_known_rows_in_sorted_order() {
    let mut s = StableSorter::new();
    let mut t = build_tree(&[row(1, None, Some(1.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, false);
    let mut t = build_tree(&[row(1, None, Some(1.0)), row(4, None, Some(2.0)), row(5, None, Some(8.0))]);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, true);
    assert_eq!(pids(&t), vec![1, 5, 4]);
}

// Text and count columns take a different comparison path from the float ones; catches a key
// that silently sorts by something else.
#[test]
fn sorts_by_text_and_count_columns() {
    let mut s = StableSorter::new();
    let mut r1 = row(1, None, None);
    r1.threads = Some(3);
    r1.details.user = Some("bob".into());
    let mut r2 = row(2, None, None);
    r2.threads = Some(9);
    r2.details.user = Some("alice".into());
    let mut t = build_tree(&[r1, r2]);
    s.sort(&mut t, SortKey::Threads, SortDir::Desc, false);
    assert_eq!(pids(&t), vec![2, 1]);
    s.sort(&mut t, SortKey::User, SortDir::Asc, false);
    assert_eq!(pids(&t), vec![2, 1]);
}

// The hold while the pointer is over the list applied inside closed apps too, so opening one
// showed its processes in the order from when the hold began, not the current sort.
#[test]
fn hold_skips_children_of_closed_rows() {
    let tree =
        |a: f32, b: f32| build_tree(&[row(1, None, Some(0.0)), row(2, Some(1), Some(a)), row(3, Some(1), Some(b))]);
    let mut s = StableSorter::new();
    let mut t = tree(1.0, 2.0);
    s.sort(&mut t, SortKey::Cpu, SortDir::Desc, false); // children 3,2
    let closed = std::collections::HashSet::new();
    let mut t = tree(9.0, 2.0);
    s.sort_visible(&mut t, SortKey::Cpu, SortDir::Desc, true, Some(&closed));
    assert_eq!(pids(&t[0].children), vec![2, 3], "closed: sorted now");
    let open = std::collections::HashSet::from([1]);
    let mut t = tree(1.0, 9.0);
    s.sort_visible(&mut t, SortKey::Cpu, SortDir::Desc, true, Some(&open));
    assert_eq!(pids(&t[0].children), vec![2, 3], "open: held");
}
