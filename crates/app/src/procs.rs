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
    pub const ALL: [View; 3] = [View::Flat, View::Tree, View::Apps];

    pub fn label(self) -> &'static str {
        match self {
            View::Tree => "Tree",
            View::Flat => "Flat",
            View::Apps => "Apps",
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
    /// Parents opened in the unfiltered tree.
    pub expanded: HashSet<u32>,
    /// A search opens all branches except those collapsed during that search.
    pub collapsed_in_search: Option<HashSet<u32>>,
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
    // Only app roots display totals. Elsewhere each row sorts by its own readings.
    let mut totals = HashMap::new();
    let cmp = |a: &ProcessInfo, b: &ProcessInfo, totals: &HashMap<u32, Total>| {
        let usage = |p: &ProcessInfo| totals.get(&p.pid).copied().unwrap_or_else(|| Total::of(p));
        let (x, y) = (usage(a), usage(b));
        let order = match opts.sort.column {
            Column::Name => cmp_name(&a.name, &b.name),
            Column::Pid => a.pid.cmp(&b.pid),
            Column::Cpu => x.cpu.total_cmp(&y.cpu),
            Column::Memory => x.memory.cmp(&y.memory),
            Column::Threads => x.threads.cmp(&y.threads),
            col @ (Column::Gpu | Column::Disk) => {
                let (v, w) = if col == Column::Gpu {
                    (x.gpu, y.gpu)
                } else {
                    (x.disk, y.disk)
                };
                // Unknown readings go last in both directions.
                if (v < 0.) != (w < 0.) {
                    return (v < 0.).cmp(&(w < 0.));
                }
                v.total_cmp(&w)
            }
        };
        let order = if opts.sort.descending {
            order.reverse()
        } else {
            order
        };
        order.then(a.pid.cmp(&b.pid))
    };

    if opts.view == View::Flat {
        let mut flat = shown;
        flat.sort_by(|a, b| cmp(a, b, &totals));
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

    let by_pid: HashMap<u32, &ProcessInfo> = shown.iter().map(|p| (p.pid, *p)).collect();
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
    // In the apps view, one row per app: an app's other top processes (started apart, or
    // left behind by a parent that exited) go under its lowest PID.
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
            totals
                .entry(leader)
                .and_modify(|t| t.add(p))
                .or_insert_with(|| Total::of(p));
            if parent[&p.pid].is_none() && leader != p.pid {
                parent.insert(p.pid, Some(leader));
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

    let order = |a: &u32, b: &u32| cmp(by_pid[a], by_pid[b], &totals);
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
        let expanded = !kids.is_empty()
            && match &opts.collapsed_in_search {
                Some(collapsed) => !collapsed.contains(&pid),
                None => opts.expanded.contains(&pid),
            };
        out.push(Row {
            pid,
            depth,
            children: kids.len() as u32,
            expanded,
            total: totals.get(&pid).copied(),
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
            collapsed_in_search: None,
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
        // Firefox's busy children aren't part of its own displayed CPU reading.
        assert_eq!(pids(&rows), vec![20, 30, 1, 2, 10]);
        assert_eq!(rows[1].children, 2);
        assert!(!rows[1].expanded);
    }

    #[test]
    fn expanded_parents_show_children_in_order() {
        let mut o = opts(View::Tree);
        o.expanded.insert(30);
        let rows = rows(&machine(), &o);
        assert_eq!(pids(&rows[..4]), vec![20, 30, 31, 32]);
        assert_eq!(rows[2].depth, 1);
        assert!(rows[1].expanded);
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
        o.collapsed_in_search = Some(HashSet::new());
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
    fn grouped_sort_uses_the_same_gpu_and_disk_totals_as_the_rows() {
        let mut procs = machine();
        procs[4].app = "shell".into();
        procs[4].gpu = 0.75;
        procs[4].disk = 0.75;
        procs[5].app = "browser".into();
        procs[5].disk = -1.;
        procs[6].app = "browser".into();
        procs[6].gpu = 1.;
        procs[6].disk = 1.;
        procs[7].app = "other".into();
        procs[7].disk = -1.;
        let mut o = opts(View::Apps);
        for column in [Column::Gpu, Column::Disk] {
            o.sort = Sort {
                column,
                descending: true,
            };
            assert_eq!(pids(&rows(&procs, &o)), vec![30, 20, 32]);
            o.sort.descending = false;
            assert_eq!(pids(&rows(&procs, &o)), vec![20, 30, 32]);
        }
    }

    #[test]
    fn app_without_a_root_survives_a_parent_cycle() {
        let mut procs = vec![p(5, 6, "a", 1.0), p(6, 5, "b", 1.0)];
        for p in &mut procs {
            p.app = "same".into();
        }
        let rows = rows(&procs, &opts(View::Apps));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].total.unwrap().cpu, 2.);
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
        o.collapsed_in_search = Some(HashSet::new());
        let mut shown = pids(&rows(&procs, &o));
        shown.sort();
        assert_eq!(shown, vec![5, 6]);
    }
}
