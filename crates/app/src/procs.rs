//! The Processes screen's rows: which processes show, in what order, and how deep in the tree.

use kounter_proto::ProcessInfo;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Processes under their parents.
    Tree,
    /// Every process on its own.
    Flat,
    /// Desktop applications, each with its processes under it.
    Apps,
}

impl View {
    pub const ALL: [View; 3] = [View::Tree, View::Flat, View::Apps];

    pub fn label(self) -> &'static str {
        match self {
            View::Tree => "Tree",
            View::Flat => "Flat",
            View::Apps => "Apps only",
        }
    }

    /// The name app.conf keeps it by.
    pub fn key(self) -> &'static str {
        match self {
            View::Tree => "tree",
            View::Flat => "flat",
            View::Apps => "apps",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.key() == key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Pid,
    Cpu,
    Memory,
    Gpu,
    Disk,
    Threads,
}

impl Column {
    pub const ALL: [Column; 7] = [
        Column::Name,
        Column::Pid,
        Column::Cpu,
        Column::Memory,
        Column::Gpu,
        Column::Disk,
        Column::Threads,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Pid => "PID",
            Column::Cpu => "CPU",
            Column::Memory => "Memory",
            Column::Gpu => "GPU",
            Column::Disk => "Disk",
            Column::Threads => "Threads",
        }
    }

    /// Names and PIDs read best A to Z; amounts, biggest first.
    pub fn descending_first(self) -> bool {
        !matches!(self, Column::Name | Column::Pid)
    }

    fn value(self, p: &ProcessInfo) -> f64 {
        match self {
            Column::Name => 0.0,
            Column::Pid => f64::from(p.pid),
            Column::Cpu => p.cpu,
            Column::Memory => p.memory as f64,
            Column::Gpu => p.gpu,
            Column::Disk => p.disk,
            Column::Threads => f64::from(p.threads),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

impl Sort {
    /// The name app.conf keeps it by: `memory desc`.
    pub fn key(self) -> String {
        let direction = if self.descending { "desc" } else { "asc" };
        format!("{} {direction}", self.column.label().to_lowercase())
    }

    pub fn from_key(key: &str) -> Option<Self> {
        let (column, direction) = key.split_once(' ')?;
        Some(Self {
            column: Column::ALL
                .into_iter()
                .find(|c| c.label().eq_ignore_ascii_case(column))?,
            descending: match direction {
                "desc" => true,
                "asc" => false,
                _ => return None,
            },
        })
    }
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            column: Column::Cpu,
            descending: true,
        }
    }
}

/// What to show.
#[derive(Debug, Clone)]
pub struct Options {
    pub view: View,
    pub sort: Sort,
    /// Only processes that have the GPU open.
    pub gpu_only: bool,
    /// Only processes owned by `uid`.
    pub mine_only: bool,
    pub uid: u32,
    /// Parents whose children show. A filter in effect shows every match, so it opens all.
    pub expanded: HashSet<u32>,
    pub expand_all: bool,
}

/// One line of the table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    pub pid: u32,
    pub depth: u16,
    /// Children shown under it when expanded.
    pub children: u32,
    pub expanded: bool,
    /// In the apps view, an app's row: what all its processes use together.
    pub total: Option<Total>,
}

/// What several processes use together.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Total {
    pub cpu: f64,
    pub memory: u64,
    /// Negative when none of them has the GPU open.
    pub gpu: f64,
    /// Negative when none of them could be read.
    pub disk: f64,
    pub threads: u32,
}

impl Total {
    /// One process's own.
    pub fn of(p: &ProcessInfo) -> Self {
        Self {
            cpu: p.cpu,
            memory: p.memory,
            gpu: p.gpu,
            disk: p.disk,
            threads: p.threads,
        }
    }

    fn add(&mut self, p: &ProcessInfo) {
        self.cpu += p.cpu;
        self.memory += p.memory;
        if p.gpu >= 0.0 {
            self.gpu = self.gpu.max(0.0) + p.gpu;
        }
        if p.disk >= 0.0 {
            self.disk = self.disk.max(0.0) + p.disk;
        }
        self.threads += p.threads;
    }
}

/// A service manager (`systemd`, the system's and each user's): everything descends from one,
/// so its children are shown as top-level rows rather than under it.
fn is_manager(p: &ProcessInfo) -> bool {
    p.name == "systemd"
}

/// Lay out `procs` as `opts` asks.
pub fn rows(procs: &[ProcessInfo], opts: &Options) -> Vec<Row> {
    let shown: Vec<&ProcessInfo> = procs
        .iter()
        .filter(|p| !opts.gpu_only || p.gpu >= 0.0)
        .filter(|p| !opts.mine_only || p.uid == opts.uid)
        .filter(|p| opts.view != View::Apps || !p.app.is_empty())
        .collect();
    let by_pid: HashMap<u32, &ProcessInfo> = shown.iter().map(|p| (p.pid, *p)).collect();
    let cmp = |a: &ProcessInfo, b: &ProcessInfo, va: f64, vb: f64| {
        let o = match opts.sort.column {
            Column::Name => cmp_name(&a.name, &b.name),
            _ => va.total_cmp(&vb),
        };
        let o = if opts.sort.descending { o.reverse() } else { o };
        o.then(a.pid.cmp(&b.pid))
    };

    if opts.view == View::Flat {
        let mut flat = shown;
        let col = opts.sort.column;
        flat.sort_by(|a, b| cmp(a, b, col.value(a), col.value(b)));
        return flat
            .into_iter()
            .map(|p| Row {
                pid: p.pid,
                depth: 0,
                children: 0,
                expanded: false,
                total: None,
            })
            .collect();
    }

    let parent_of = |p: &ProcessInfo| -> Option<u32> {
        let parent = by_pid.get(&p.ppid)?;
        if parent.pid == p.pid || is_manager(parent) {
            return None;
        }
        // In the apps view, an app's top process is a root even if another app started it.
        if opts.view == View::Apps && parent.app != p.app {
            return None;
        }
        Some(parent.pid)
    };
    let mut parent: HashMap<u32, Option<u32>> =
        shown.iter().map(|p| (p.pid, parent_of(p))).collect();
    // In the apps view, one row per app: an app's other top processes (started apart, or
    // left behind by a parent that exited) go under its oldest.
    if opts.view == View::Apps {
        let mut leaders: HashMap<&str, u32> = HashMap::new();
        for p in &shown {
            if parent[&p.pid].is_none() {
                let leader = leaders.entry(&p.app).or_insert(p.pid);
                *leader = (*leader).min(p.pid);
            }
        }
        for p in &shown {
            let leader = leaders[&*p.app];
            if parent[&p.pid].is_none() && leader != p.pid {
                parent.insert(p.pid, Some(leader));
            }
        }
    }
    // A PID reused mid-scan can make a loop with no way up to a root; cut it, so its
    // processes still show.
    for p in &shown {
        let mut at = p.pid;
        for _ in 0..=shown.len() {
            match parent.get(&at).copied().flatten() {
                Some(up) if up == p.pid => {
                    parent.insert(p.pid, None);
                    break;
                }
                Some(up) => at = up,
                None => break,
            }
        }
    }
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut roots = Vec::new();
    for p in &shown {
        match parent[&p.pid] {
            Some(up) => children.entry(up).or_default().push(p.pid),
            None => roots.push(p.pid),
        }
    }

    // Siblings sort by their whole subtree, so a quiet parent of a busy child rises with it.
    let col = opts.sort.column;
    let mut totals: HashMap<u32, f64> = HashMap::with_capacity(shown.len());
    fn total(
        pid: u32,
        col: Column,
        by_pid: &HashMap<u32, &ProcessInfo>,
        children: &HashMap<u32, Vec<u32>>,
        totals: &mut HashMap<u32, f64>,
        depth: usize,
    ) -> f64 {
        if let Some(&t) = totals.get(&pid) {
            return t;
        }
        let own = by_pid.get(&pid).map_or(0.0, |p| col.value(p));
        let mut t = own;
        // Name and PID don't add up; a cycle (from a PID reused mid-scan) must end.
        if !matches!(col, Column::Name | Column::Pid) && depth < 256 {
            for &c in children.get(&pid).map_or(&[][..], |v| v) {
                t += total(c, col, by_pid, children, totals, depth + 1).max(0.0);
            }
        }
        totals.insert(pid, t);
        t
    }
    for p in &shown {
        total(p.pid, col, &by_pid, &children, &mut totals, 0);
    }
    let order = |a: &u32, b: &u32| -> Ordering {
        match (by_pid.get(a), by_pid.get(b)) {
            (Some(pa), Some(pb)) => cmp(pa, pb, totals[a], totals[b]),
            _ => a.cmp(b),
        }
    };
    roots.sort_by(order);
    for list in children.values_mut() {
        list.sort_by(order);
    }

    let mut out = Vec::with_capacity(shown.len());
    let mut seen = HashSet::with_capacity(shown.len());
    let mut stack: Vec<(u32, u16)> = roots.iter().rev().map(|&pid| (pid, 0)).collect();
    while let Some((pid, depth)) = stack.pop() {
        if !seen.insert(pid) {
            continue;
        }
        let kids = children.get(&pid).map_or(&[][..], |v| v);
        let expanded = !kids.is_empty() && (opts.expand_all || opts.expanded.contains(&pid));
        let total = (opts.view == View::Apps && depth == 0).then(|| {
            let mut total = Total {
                gpu: -1.0,
                disk: -1.0,
                ..Total::default()
            };
            let mut todo = vec![pid];
            let mut counted = HashSet::new();
            while let Some(at) = todo.pop() {
                if counted.insert(at)
                    && let Some(p) = by_pid.get(&at)
                {
                    total.add(p);
                    todo.extend(children.get(&at).map_or(&[][..], |v| v));
                }
            }
            total
        });
        out.push(Row {
            pid,
            depth,
            children: kids.len() as u32,
            expanded,
            total,
        });
        if expanded {
            stack.extend(kids.iter().rev().map(|&c| (c, depth + 1)));
        }
    }
    out
}

fn cmp_name(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_and_sort_keys_read_back() {
        for view in View::ALL {
            assert_eq!(View::from_key(view.key()), Some(view));
        }
        for column in Column::ALL {
            for descending in [false, true] {
                let sort = Sort { column, descending };
                assert_eq!(Sort::from_key(&sort.key()), Some(sort));
            }
        }
        assert_eq!(Sort::from_key("cpu sideways"), None);
        assert_eq!(View::from_key("Tree"), None);
    }

    fn p(pid: u32, ppid: u32, name: &str, cpu: f64) -> ProcessInfo {
        ProcessInfo {
            pid,
            ppid,
            uid: 1000,
            name: name.to_owned(),
            state: b'S',
            cpu,
            memory: u64::from(pid),
            gpu: -1.0,
            disk: 0.0,
            threads: 1,
            app: String::new(),
        }
    }

    fn opts(view: View) -> Options {
        Options {
            view,
            sort: Sort::default(),
            gpu_only: false,
            mine_only: false,
            uid: 1000,
            expanded: HashSet::new(),
            expand_all: false,
        }
    }

    /// systemd (1) → systemd --user (10) → plasmashell (20), firefox (30) → content (31, 32);
    /// kthreadd (2) → kworker (3).
    fn machine() -> Vec<ProcessInfo> {
        let mut v = vec![
            p(1, 0, "systemd", 0.0),
            p(2, 0, "kthreadd", 0.0),
            p(3, 2, "kworker", 0.5),
            p(10, 1, "systemd", 0.0),
            p(20, 10, "plasmashell", 2.0),
            p(30, 10, "firefox", 1.0),
            p(31, 30, "Web Content", 3.0),
            p(32, 30, "Web Content", 0.2),
        ];
        v[1].uid = 0;
        v[2].uid = 0;
        v
    }

    fn pids(rows: &[Row]) -> Vec<u32> {
        rows.iter().map(|r| r.pid).collect()
    }

    #[test]
    fn tree_lifts_children_of_service_managers() {
        let rows = rows(&machine(), &opts(View::Tree));
        // firefox's subtree (4.2%) outranks plasmashell (2.0%); children start collapsed.
        assert_eq!(pids(&rows), vec![30, 20, 2, 1, 10]);
        assert_eq!(rows[0].children, 2);
        assert!(!rows[0].expanded);
    }

    #[test]
    fn expanded_parents_show_children_in_order() {
        let mut o = opts(View::Tree);
        o.expanded.insert(30);
        let rows = rows(&machine(), &o);
        assert_eq!(pids(&rows[..3]), vec![30, 31, 32]);
        assert_eq!(rows[1].depth, 1);
        assert!(rows[0].expanded);
    }

    #[test]
    fn flat_sorts_everything() {
        let rows = rows(&machine(), &opts(View::Flat));
        assert_eq!(pids(&rows[..3]), vec![31, 20, 30]);
        let mut o = opts(View::Flat);
        o.sort = Sort {
            column: Column::Name,
            descending: false,
        };
        let names: Vec<u32> = pids(&super::rows(&machine(), &o));
        assert_eq!(names[0], 30); // firefox
    }

    #[test]
    fn apps_view_groups_by_app() {
        let mut procs = machine();
        for p in procs.iter_mut().filter(|p| p.pid >= 30) {
            p.app = "org.mozilla.firefox".into();
        }
        procs[4].app = "org.kde.plasmashell".into();
        let mut o = opts(View::Apps);
        o.expand_all = true;
        let rows = rows(&procs, &o);
        assert_eq!(pids(&rows), vec![30, 31, 32, 20]);
        let total = rows[0].total.unwrap();
        assert!((total.cpu - 4.2).abs() < 1e-9);
        assert_eq!(total.memory, 30 + 31 + 32);
        assert_eq!(total.gpu, -1.0);
        assert!(rows[1].total.is_none());
    }

    #[test]
    fn apps_view_has_one_row_per_app() {
        // Two Konsole windows started apart, and a helper whose parent exited.
        let mut procs = machine();
        procs.push(p(40, 10, "konsole", 1.0));
        procs.push(p(41, 10, "konsole", 2.0));
        procs.push(p(42, 999, "kio-worker", 0.5));
        for p in procs.iter_mut().filter(|p| p.pid >= 40) {
            p.app = "org.kde.konsole".into();
        }
        procs[41 - 40 + 8].gpu = 3.0;
        let rows = rows(&procs, &opts(View::Apps));
        assert_eq!(pids(&rows), vec![40]);
        assert_eq!(rows[0].children, 2);
        let total = rows[0].total.unwrap();
        assert!((total.cpu - 3.5).abs() < 1e-9);
        assert_eq!(total.gpu, 3.0);
        assert_eq!(total.threads, 3);
    }

    #[test]
    fn filters() {
        let mut o = opts(View::Flat);
        o.mine_only = true;
        assert!(!pids(&rows(&machine(), &o)).contains(&2));
        let mut o = opts(View::Flat);
        o.gpu_only = true;
        assert!(rows(&machine(), &o).is_empty());
        // An idle process with the GPU open still counts.
        let mut procs = machine();
        procs[4].gpu = 0.0;
        assert_eq!(pids(&rows(&procs, &o)), vec![20]);
    }

    #[test]
    fn survives_a_cycle() {
        let procs = vec![p(5, 6, "a", 1.0), p(6, 5, "b", 1.0)];
        let mut o = opts(View::Tree);
        o.expand_all = true;
        let mut shown = pids(&rows(&procs, &o));
        shown.sort();
        assert_eq!(shown, vec![5, 6]);
    }
}
