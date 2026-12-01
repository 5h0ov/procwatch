use procwatch_core::model::ProcessRow;
use procwatch_core::tree::build_tree;
use procwatch_core::view::{filter_tree, visible_rows};
use std::collections::HashSet;

fn row(pid: u32, parent: Option<u32>, name: &str, cmd: &str) -> ProcessRow {
    ProcessRow { pid, parent, name: name.into(), cmdline: Some(cmd.into()), ..Default::default() }
}

fn tree() -> Vec<procwatch_core::tree::TreeNode> {
    build_tree(&[
        row(1, None, "Code.exe", ""),
        row(2, Some(1), "Code.exe", "tsserver.js"),
        row(3, Some(1), "node.exe", ""),
        row(9, None, "notepad.exe", "notepad a.txt"),
    ])
}

// A matching child must stay visible under its parent, without the parent's other children;
// also catches case-sensitive matching.
#[test]
fn match_keeps_ancestors_only_matching_branch() {
    let t = filter_tree(&tree(), "TSSERVER");
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].row.pid, 1);
    assert_eq!(t[0].children.len(), 1);
    assert_eq!(t[0].children[0].row.pid, 2);
}

// Searching an app's name must show all its processes; catches children being filtered out.
#[test]
fn matching_parent_keeps_all_children() {
    let t = filter_tree(&tree(), "code");
    assert_eq!(t[0].children.len(), 2);
}

// Catches typing a PID finding nothing because only names are searched.
#[test]
fn matches_pid() {
    let t = filter_tree(&tree(), "9");
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].row.pid, 9);
}

// Searching "pro" used to bury procwatch under apps whose children merely had "pro" somewhere in
// their command line (paths like "C:\Program Files"). Name matches must come first, and an app
// shown only for a match inside it must not count as matching itself.
#[test]
fn name_matches_rank_above_command_line_matches() {
    let t = build_tree(&[
        row(1, None, "Code.exe", ""),
        row(2, Some(1), "node.exe", "C:\\Program Files\\nodejs\\node.exe"),
        row(5, None, "procwatch.exe", ""),
    ]);
    let s = procwatch_core::view::search(&t, "pro");
    assert_eq!(s.nodes.iter().map(|n| n.row.pid).collect::<Vec<_>>(), vec![5, 1]);
    assert!(s.matched.contains(&5) && s.matched.contains(&2) && !s.matched.contains(&1));
    // Two letters are too few to search command lines.
    assert_eq!(procwatch_core::view::search(&t, "pr").nodes.len(), 1);
}

// Brave/Chrome renderers matched "proc" through switches like `--renderer-client-id` and
// `--enable-features=...Process...`; switches don't count, real arguments still do.
#[test]
fn command_line_switches_are_not_searched() {
    let t = build_tree(&[
        row(1, None, "brave.exe", "\"C:\\Brave\\brave.exe\" --type=renderer --enable-features=ProcessPerSite"),
        row(2, None, "node.exe", "node.exe C:\\work\\tsserver.js --max-old-space"),
    ]);
    assert!(procwatch_core::view::search(&t, "proc").nodes.is_empty());
    assert_eq!(procwatch_core::view::search(&t, "tsserver").nodes.len(), 1);
}

// Catches collapsed parents still drawing their children, or losing the expand arrow.
#[test]
fn collapsed_rows_hide_children() {
    let t = tree();
    let rows = visible_rows(&t, &HashSet::new(), false);
    assert_eq!(rows.iter().map(|r| r.node.row.pid).collect::<Vec<_>>(), vec![1, 9]);
    assert!(rows[0].has_children);
}

// Catches children drawn after the wrong parent or at the wrong indent.
#[test]
fn expanded_rows_show_children_with_depth() {
    let t = tree();
    let rows = visible_rows(&t, &HashSet::from([1]), false);
    let got: Vec<_> = rows.iter().map(|r| (r.node.row.pid, r.depth)).collect();
    assert_eq!(got, vec![(1, 0), (2, 1), (3, 1), (9, 0)]);
}
