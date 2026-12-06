use procwatch_core::model::ProcessRow;
use procwatch_core::tree::{build_tree, group_by_app, TreeNode};
use std::path::PathBuf;

const MB: u64 = 1024 * 1024;

fn row(pid: u32, parent: Option<u32>, name: &str, mem_mb: Option<u64>) -> ProcessRow {
    ProcessRow {
        pid,
        parent,
        name: name.into(),
        private_bytes: mem_mb.map(|m| m * MB),
        exe_path: Some(PathBuf::from(format!("C:\\apps\\{name}"))),
        ..Default::default()
    }
}

fn count(nodes: &[TreeNode]) -> usize {
    nodes.iter().map(|n| 1 + count(&n.children)).sum()
}

// A process whose parent has exited still names that parent's PID; catches it vanishing from
// the list because no row claims it.
#[test]
fn orphan_becomes_root() {
    let t = build_tree(&[row(5, Some(99), "orphan", None)]);
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].row.pid, 5);
}

// The orphan's dead parent PID was reused by a newer, unrelated process (a game launcher landed
// under a terminal that had taken its launcher-starter's PID): the newcomer isn't its parent.
#[test]
fn reused_parent_pid_is_not_a_parent() {
    let game = ProcessRow { start_time: Some(1_000), ..row(5, Some(99), "launcher.exe", None) };
    let newcomer = ProcessRow { start_time: Some(2_000), ..row(99, None, "conhost.exe", None) };
    let t = build_tree(&[newcomer, game]);
    assert_eq!(t.len(), 2, "both are roots");
}

// PID reuse can make two processes each other's parent; catches an endless loop (or both rows
// lost) when building the tree.
#[test]
fn cycle_does_not_loop() {
    let t = build_tree(&[row(1, Some(2), "a", None), row(2, Some(1), "b", None)]);
    assert_eq!(count(&t), 2);
}

// Windows reports System Idle (PID 0) as its own parent; catches that hanging the tree build.
#[test]
fn self_parent_does_not_loop() {
    let t = build_tree(&[row(7, Some(7), "self", None)]);
    assert_eq!(count(&t), 1);
}

// Catches one unreadable value blanking a whole total, and an all-unreadable total shown as 0.
#[test]
fn totals_none_only_if_all_none() {
    let t = build_tree(&[row(1, None, "a", None), row(2, Some(1), "b", Some(5))]);
    assert_eq!(t[0].totals.private_bytes, Some(5 * MB));
    let t = build_tree(&[row(1, None, "a", None), row(2, Some(1), "b", None)]);
    assert_eq!(t[0].totals.private_bytes, None);
}

// explorer -> Code -> Code -> node: "By app" must show Code as a top-level app holding everything
// below it; catches it staying nested under explorer or split into two Code apps.
#[test]
fn group_by_app_merges_same_exe_chain() {
    let rows = vec![
        row(10, None, "explorer.exe", Some(50)),
        row(1, Some(10), "Code.exe", Some(100)),
        row(2, Some(1), "Code.exe", Some(200)),
        row(3, Some(2), "node.exe", Some(300)),
    ];
    let t = group_by_app(&rows);
    let code = t.iter().find(|n| n.row.name == "Code.exe").expect("Code is a root app");
    assert_eq!(code.totals.private_bytes, Some(600 * MB));
    assert_eq!(count(std::slice::from_ref(code)), 3);
    let explorer = t.iter().find(|n| n.row.name == "explorer.exe").unwrap();
    assert!(explorer.children.is_empty());
}
