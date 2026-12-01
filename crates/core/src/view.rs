//! What the process list shows: search filtering and the flat list of visible rows.
use crate::model::Pid;
use crate::tree::TreeNode;
use std::collections::HashSet;

/// Keeps nodes that match `query` (name, PID, role or command line, case-insensitive), plus the
/// ancestors needed to reach them. A matching node keeps all its children.
pub fn filter_tree(nodes: &[TreeNode], query: &str) -> Vec<TreeNode> {
    search(nodes, query).nodes
}

/// A search over the process tree.
pub struct Search {
    /// Top-level rows that match or contain a match, best first (equal ones keep their order).
    pub nodes: Vec<TreeNode>,
    /// Rows that match themselves; the others are shown only because a match is inside them.
    pub matched: HashSet<Pid>,
}

/// How well one process matches, 0 = not at all. Names count most (a name that starts with the
/// query most of all), then an exact PID and the app role, and the command line least: it is
/// long and full of paths, so it matches almost anything short.
fn score(n: &TreeNode, q: &str) -> u8 {
    let name = n.row.name.to_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    if stem == q || name == q {
        return 6;
    }
    if name.starts_with(q) {
        return 5;
    }
    // A word inside the name: "host" in "SearchHost", "manager" in "Credential Manager".
    if name.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(q)) || word_start(&n.row.name, q) {
        return 4;
    }
    if name.contains(q) {
        return 3;
    }
    if n.row.pid.to_string() == q {
        return 6;
    }
    if n.row.role.as_deref().is_some_and(|r| r.to_lowercase().contains(q)) {
        return 2;
    }
    if q.len() >= 3 && n.row.cmdline.as_deref().is_some_and(|c| cmdline_matches(c, q)) {
        return 1;
    }
    0
}

/// The command line matches on its path and real arguments (a script, a file), not its switches:
/// browsers start every process with long `--flags` that contain almost any short word.
fn cmdline_matches(cmd: &str, q: &str) -> bool {
    cmd.split_whitespace().filter(|t| !t.trim_matches('"').starts_with('-')).any(|t| t.to_lowercase().contains(q))
}

/// "host" starts a word in "SearchHost.exe" (a capital letter starts one in CamelCase names).
fn word_start(name: &str, q: &str) -> bool {
    let chars: Vec<(usize, char)> = name.char_indices().collect();
    chars
        .windows(2)
        .any(|w| w[0].1.is_lowercase() && w[1].1.is_uppercase() && name[w[1].0..].to_lowercase().starts_with(q))
}

/// Filters and ranks for `query`. Nothing is expanded: an app containing a match stays collapsed
/// at the top level, so the top-level apps stay easy to scan.
pub fn search(nodes: &[TreeNode], query: &str) -> Search {
    let q = query.trim().to_lowercase();
    let mut matched = HashSet::new();
    if q.is_empty() {
        return Search { nodes: nodes.to_vec(), matched };
    }
    let mut ranked: Vec<(u8, TreeNode)> = nodes.iter().filter_map(|n| filter_node(n, &q, &mut matched)).collect();
    // Best first; the sort is stable, so equally good rows keep the list's own sort order.
    ranked.sort_by_key(|r| std::cmp::Reverse(r.0));
    Search { nodes: ranked.into_iter().map(|(_, n)| n).collect(), matched }
}

/// The node's best score anywhere in its subtree, and the node cut down to what matched.
fn filter_node(n: &TreeNode, q: &str, matched: &mut HashSet<Pid>) -> Option<(u8, TreeNode)> {
    let own = score(n, q);
    if own > 0 {
        matched.insert(n.row.pid);
        // Mark matching children too (for dimming), but keep every child, as before.
        let best_child =
            n.children.iter().filter_map(|c| filter_node(c, q, matched)).map(|(s, _)| s).max().unwrap_or(0);
        return Some((own.max(best_child), n.clone()));
    }
    let mut best = 0;
    let mut children = Vec::new();
    for c in &n.children {
        if let Some((s, kept)) = filter_node(c, q, matched) {
            best = best.max(s);
            children.push(kept);
        }
    }
    (!children.is_empty()).then(|| (best, TreeNode { row: n.row.clone(), children, totals: n.totals.clone() }))
}

pub struct VisibleRow<'a> {
    pub node: &'a TreeNode,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
}

/// Rows in display order. Children appear only under expanded nodes (or all, if `expand_all`).
pub fn visible_rows<'a>(nodes: &'a [TreeNode], expanded: &HashSet<Pid>, expand_all: bool) -> Vec<VisibleRow<'a>> {
    let mut out = Vec::new();
    push_rows(nodes, 0, expanded, expand_all, &mut out);
    out
}

fn push_rows<'a>(
    nodes: &'a [TreeNode],
    depth: usize,
    expanded: &HashSet<Pid>,
    all: bool,
    out: &mut Vec<VisibleRow<'a>>,
) {
    for n in nodes {
        let open = all || expanded.contains(&n.row.pid);
        out.push(VisibleRow { node: n, depth, has_children: !n.children.is_empty(), expanded: open });
        if open {
            push_rows(&n.children, depth + 1, expanded, all, out);
        }
    }
}
