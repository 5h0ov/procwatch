//! Turns a flat process list into parent/child trees with summed totals.
use crate::model::{Pid, ProcessRow};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Totals {
    pub private_bytes: Option<u64>,
    pub cpu_percent: Option<f32>,
    pub power_watts: Option<f32>,
    pub disk_bps: Option<f64>,
    pub disk_read_bps: Option<f64>,
    pub disk_write_bps: Option<f64>,
    /// Summed across the group and capped at 100%.
    pub gpu_percent: Option<f32>,
    pub gpu_dedicated: Option<u64>,
    pub net_bps: Option<f64>,
    pub net_send_bps: Option<f64>,
    pub net_recv_bps: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeNode {
    pub row: ProcessRow,
    pub children: Vec<TreeNode>,
    /// Self plus all descendants. A field is `None` only if every value in the subtree is `None`.
    pub totals: Totals,
}

/// Processes that start other apps on the user's behalf. In "By app" view their children
/// are shown as separate apps instead of being folded inside them.
const LAUNCHERS: &[&str] = &[
    "explorer.exe",
    "services.exe",
    "svchost.exe",
    "wininit.exe",
    "winlogon.exe",
    "userinit.exe",
    "sihost.exe",
    "smss.exe",
];

/// Parent/child trees. Roots are rows whose parent is missing, unknown, or part of a cycle.
pub fn build_tree(rows: &[ProcessRow]) -> Vec<TreeNode> {
    let index: HashMap<Pid, usize> = rows.iter().enumerate().map(|(i, r)| (r.pid, i)).collect();
    let mut children: HashMap<Pid, Vec<usize>> = HashMap::new();
    let mut is_root = vec![true; rows.len()];
    for (i, r) in rows.iter().enumerate() {
        if let Some(p) = r.parent {
            // Windows keeps a process's parent PID after the parent exits, and reuses PIDs: a
            // newer, unrelated process can hold that number now (a game's launcher showed up
            // under a terminal that took its dead parent's PID). A real parent started first.
            let real = index.get(&p).is_some_and(|&j| match (rows[j].start_time, r.start_time) {
                (Some(parent), Some(child)) => parent <= child,
                _ => true,
            });
            if p != r.pid && real && !reaches_self(rows, &index, i) {
                children.entry(p).or_default().push(i);
                is_root[i] = false;
            }
        }
    }
    let mut visited = HashSet::new();
    (0..rows.len()).filter(|&i| is_root[i]).map(|i| build_node(rows, &children, i, &mut visited)).collect()
}

/// True if following parents from `start` comes back to `start` (a cycle).
/// The member of a cycle with the lowest index is kept as a root, which breaks it.
fn reaches_self(rows: &[ProcessRow], index: &HashMap<Pid, usize>, start: usize) -> bool {
    let mut seen = HashSet::new();
    let mut cur = start;
    let mut min_in_cycle = start;
    while let Some(&p) = rows[cur].parent.as_ref().and_then(|p| index.get(p)) {
        if p == start {
            return start == min_in_cycle;
        }
        if !seen.insert(p) {
            return false; // cycle further up that doesn't include start
        }
        min_in_cycle = min_in_cycle.min(p);
        cur = p;
    }
    false
}

fn build_node(
    rows: &[ProcessRow],
    children: &HashMap<Pid, Vec<usize>>,
    i: usize,
    visited: &mut HashSet<usize>,
) -> TreeNode {
    visited.insert(i);
    let kids: Vec<TreeNode> = children
        .get(&rows[i].pid)
        .into_iter()
        .flatten()
        .filter(|&&c| !visited.contains(&c))
        .copied()
        .collect::<Vec<_>>()
        .into_iter()
        .map(|c| build_node(rows, children, c, visited))
        .collect();
    let mut node = TreeNode { row: rows[i].clone(), children: kids, totals: Totals::default() };
    node.totals = compute_totals(&node);
    node
}

fn compute_totals(node: &TreeNode) -> Totals {
    let mut t = Totals {
        private_bytes: node.row.private_bytes,
        cpu_percent: node.row.cpu_percent,
        power_watts: node.row.power_watts,
        disk_bps: node.row.disk_bps,
        disk_read_bps: node.row.disk_read_bps,
        disk_write_bps: node.row.disk_write_bps,
        gpu_percent: node.row.gpu_percent,
        gpu_dedicated: node.row.gpu_dedicated,
        net_bps: node.row.net_bps,
        net_send_bps: node.row.net_send_bps,
        net_recv_bps: node.row.net_recv_bps,
    };
    for c in &node.children {
        t.private_bytes = add(t.private_bytes, c.totals.private_bytes);
        t.cpu_percent = add(t.cpu_percent, c.totals.cpu_percent);
        t.power_watts = add(t.power_watts, c.totals.power_watts);
        t.disk_bps = add(t.disk_bps, c.totals.disk_bps);
        t.disk_read_bps = add(t.disk_read_bps, c.totals.disk_read_bps);
        t.disk_write_bps = add(t.disk_write_bps, c.totals.disk_write_bps);
        t.gpu_percent = add(t.gpu_percent, c.totals.gpu_percent).map(|g| g.min(100.0));
        t.gpu_dedicated = add(t.gpu_dedicated, c.totals.gpu_dedicated);
        t.net_bps = add(t.net_bps, c.totals.net_bps);
        t.net_send_bps = add(t.net_send_bps, c.totals.net_send_bps);
        t.net_recv_bps = add(t.net_recv_bps, c.totals.net_recv_bps);
    }
    t
}

fn add<T: std::ops::Add<Output = T>>(a: Option<T>, b: Option<T>) -> Option<T> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a + b),
        (a, None) => a,
        (None, b) => b,
    }
}

/// "By app" view: each app the user started is its own top-level entry, holding all of its
/// helper processes. Children of tree roots and of launchers (explorer, services, ...) that run a
/// different program are lifted to the top level.
pub fn group_by_app(rows: &[ProcessRow]) -> Vec<TreeNode> {
    let mut out = Vec::new();
    for root in build_tree(rows) {
        split_apps(root, true, &mut out);
    }
    out
}

fn split_apps(mut node: TreeNode, is_root: bool, out: &mut Vec<TreeNode>) {
    let detach_children = is_root || is_launcher(&node.row.name);
    let mut kept = Vec::new();
    let mut lifted = Vec::new();
    for c in std::mem::take(&mut node.children) {
        if detach_children && !same_program(&node.row, &c.row) {
            lifted.push(c);
        } else {
            kept.push(keep_inside(c, &mut lifted));
        }
    }
    node.children = kept;
    node.totals = compute_totals(&node);
    out.push(node);
    for c in lifted {
        split_apps(c, false, out);
    }
}

/// Inside an app, children of launchers still get lifted out.
fn keep_inside(mut node: TreeNode, lifted: &mut Vec<TreeNode>) -> TreeNode {
    if is_launcher(&node.row.name) {
        lifted.append(&mut node.children);
    } else {
        node.children = std::mem::take(&mut node.children).into_iter().map(|c| keep_inside(c, lifted)).collect();
    }
    node.totals = compute_totals(&node);
    node
}

fn is_launcher(name: &str) -> bool {
    LAUNCHERS.iter().any(|l| l.eq_ignore_ascii_case(name))
}

fn same_program(a: &ProcessRow, b: &ProcessRow) -> bool {
    match (&a.exe_path, &b.exe_path) {
        (Some(x), Some(y)) => x == y,
        _ => a.name.eq_ignore_ascii_case(&b.name),
    }
}
