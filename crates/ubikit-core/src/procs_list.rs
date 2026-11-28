// SPDX-License-Identifier: GPL-3.0-or-later
//! The kill_process list: rows, app groups, sorting and the filter (§8.2).
//! The daemon builds the rows; the clients sort and filter them.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::procs_kill::Identity;

/// One process (§8.2, §15.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub pid: u32,
    pub start: u64,
    pub ppid: u32,
    pub uid: u32,
    pub user: String,
    pub name: String,
    pub cpu: Option<f64>,
    pub rss: Option<u64>,
    pub app_key: String,
    pub app_name: String,
    pub own: bool,
    pub ubikit: bool,
    pub protected: bool,
    pub warn: Option<String>,
    pub service: Option<String>,
}

/// The processes of one app (`app:<id>` key).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub key: String,
    pub name: String,
    pub cpu: f64,
    pub rss: u64,
    pub count: u32,
    pub pids: Vec<u32>,
    pub desktop: bool,
    pub scopes: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortColumn {
    Cpu,
    Memory,
    Pid,
    Name,
}

impl SortColumn {
    /// The `sort-column` value; unknown → `Cpu`.
    pub fn parse(s: &str) -> SortColumn {
        match s {
            "memory" => SortColumn::Memory,
            "pid" => SortColumn::Pid,
            "name" => SortColumn::Name,
            _ => SortColumn::Cpu,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SortColumn::Cpu => "cpu",
            SortColumn::Memory => "memory",
            SortColumn::Pid => "pid",
            SortColumn::Name => "name",
        }
    }
}

pub const ROW_LIMIT: usize = 5000;

/// `app:` keys only, in key order; `desktop`/`scopes` are false/0 (the daemon fills them).
pub fn group(rows: &[Row]) -> Vec<Group> {
    let mut groups: BTreeMap<&str, Group> = BTreeMap::new();
    for r in rows.iter().filter(|r| r.app_key.starts_with("app:")) {
        let g = groups.entry(&r.app_key).or_insert_with(|| Group {
            key: r.app_key.clone(),
            name: r.app_name.clone(),
            cpu: 0.0,
            rss: 0,
            count: 0,
            pids: Vec::new(),
            desktop: false,
            scopes: 0,
        });
        g.cpu += r.cpu.unwrap_or(0.0);
        g.rss += r.rss.unwrap_or(0);
        g.count += 1;
        g.pids.push(r.pid);
    }
    groups.into_values().collect()
}

/// Larger first, `None` last.
fn descending<T: PartialOrd>(a: Option<T>, b: Option<T>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => b.partial_cmp(&a).unwrap_or(Ordering::Equal),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Numbers descending (`None` last), name A-Z ignoring case; ties by pid.
pub fn sort(rows: &mut [Row], col: SortColumn) {
    rows.sort_by(|a, b| {
        let first = match col {
            SortColumn::Cpu => descending(a.cpu, b.cpu),
            SortColumn::Memory => descending(a.rss, b.rss),
            SortColumn::Pid => b.pid.cmp(&a.pid),
            SortColumn::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        };
        first.then_with(|| a.pid.cmp(&b.pid))
    });
}

/// Empty → all; all digits → that exact pid; else a name substring (ASCII case-insensitive).
pub fn filter<'a>(rows: &'a [Row], query: &str) -> Vec<&'a Row> {
    let q = query.trim();
    if q.is_empty() {
        return rows.iter().collect();
    }
    if q.bytes().all(|b| b.is_ascii_digit()) {
        let pid = q.parse::<u32>().ok();
        return rows.iter().filter(|r| Some(r.pid) == pid).collect();
    }
    let q = q.to_ascii_lowercase();
    rows.iter()
        .filter(|r| r.name.to_ascii_lowercase().contains(&q))
        .collect()
}

/// The processes "Kill all “%s”" stops (§8.3, §5.3): the user's own rows
/// named exactly `name` that are neither protected nor Ubikit windows, in
/// row order. The action is offered for two or more; the daemon refuses
/// any other identity.
pub fn same_name(rows: &[Row], name: &str) -> Vec<Identity> {
    rows.iter()
        .filter(|r| r.own && !r.protected && !r.ubikit && !name.is_empty() && r.name == name)
        .map(|r| Identity {
            pid: r.pid,
            start: r.start,
        })
        .collect()
}

/// `/etc/passwd` → uid → user name; the first entry of a uid wins.
pub fn passwd(text: &str) -> BTreeMap<u32, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        let mut f = line.split(':');
        let (Some(name), Some(_), Some(uid)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let Ok(uid) = uid.parse::<u32>() else {
            continue;
        };
        if !name.is_empty() {
            map.entry(uid).or_insert_with(|| name.to_string());
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pid: u32, name: &str, app_key: &str, cpu: Option<f64>, rss: Option<u64>) -> Row {
        Row {
            pid,
            start: 100,
            ppid: 1,
            uid: 1000,
            user: "furkan".into(),
            name: name.into(),
            cpu,
            rss,
            app_key: app_key.into(),
            app_name: app_key.trim_start_matches("app:").into(),
            own: true,
            ubikit: false,
            protected: false,
            warn: None,
            service: None,
        }
    }

    fn pids(rows: &[Row]) -> Vec<u32> {
        rows.iter().map(|r| r.pid).collect()
    }

    #[test]
    fn app_rows_group_and_others_stay_single() {
        let rows = [
            row(10, "bash", "app:org.gnome.Terminal", Some(1.5), Some(100)),
            row(11, "yes", "app:org.gnome.Terminal", Some(40.0), Some(50)),
            row(
                12,
                "gnome-text-editor",
                "app:org.gnome.TextEditor",
                None,
                Some(7),
            ),
            row(13, "pipewire", "exe:pipewire", Some(0.5), Some(9)),
            row(14, "kworker/0:1", "kernel", None, None),
        ];
        let groups = group(&rows);
        assert_eq!(groups.len(), 2);
        let term = groups
            .iter()
            .find(|g| g.key == "app:org.gnome.Terminal")
            .unwrap();
        assert_eq!(
            (
                term.name.as_str(),
                term.cpu,
                term.rss,
                term.count,
                term.pids.clone()
            ),
            ("org.gnome.Terminal", 41.5, 150, 2, vec![10, 11])
        );
        assert!(!term.desktop && term.scopes == 0);
        let editor = groups
            .iter()
            .find(|g| g.key == "app:org.gnome.TextEditor")
            .unwrap();
        assert_eq!((editor.cpu, editor.rss, editor.count), (0.0, 7, 1));
        assert!(groups.iter().all(|g| g.key.starts_with("app:")));
    }

    #[test]
    fn sort_by_each_column() {
        let mut rows = vec![
            row(30, "beta", "exe:beta", Some(5.0), Some(10)),
            row(10, "Alpha", "exe:alpha", None, Some(30)),
            row(20, "gamma", "exe:gamma", Some(5.0), None),
            row(40, "alpha", "exe:alpha", Some(9.0), Some(30)),
        ];
        sort(&mut rows, SortColumn::Cpu);
        assert_eq!(pids(&rows), [40, 20, 30, 10]); // ties by pid, None last
        sort(&mut rows, SortColumn::Memory);
        assert_eq!(pids(&rows), [10, 40, 30, 20]);
        sort(&mut rows, SortColumn::Pid);
        assert_eq!(pids(&rows), [40, 30, 20, 10]);
        sort(&mut rows, SortColumn::Name);
        assert_eq!(pids(&rows), [10, 40, 30, 20]); // case-insensitive A-Z
        for (s, c) in [
            ("cpu", SortColumn::Cpu),
            ("memory", SortColumn::Memory),
            ("pid", SortColumn::Pid),
            ("name", SortColumn::Name),
        ] {
            assert_eq!(SortColumn::parse(s), c);
            assert_eq!(c.as_str(), s);
        }
        assert_eq!(SortColumn::parse("bogus"), SortColumn::Cpu);
    }

    #[test]
    fn filter_exact_pid_and_name() {
        let rows = [
            row(12, "bash", "exe:bash", None, None),
            row(
                123,
                "gnome-text-editor",
                "app:org.gnome.TextEditor",
                None,
                None,
            ),
            row(7, "Xwayland", "exe:Xwayland", None, None),
        ];
        let got = |q: &str| filter(&rows, q).iter().map(|r| r.pid).collect::<Vec<_>>();
        assert_eq!(got("12"), [12]);
        assert_eq!(got("123"), [123]);
        assert!(got("1").is_empty());
        assert_eq!(got("edit"), [123]);
        assert_eq!(got("XWAY"), [7]);
        assert_eq!(got(""), [12, 123, 7]);
        assert!(got("nope").is_empty());
    }

    #[test]
    fn passwd_maps_uids_to_names() {
        let text = "root:x:0:0:root:/root:/bin/bash\n\
                    # a comment\n\
                    \n\
                    broken line\n\
                    gdm:x:120:125:Gnome Display Manager:/var/lib/gdm3:/bin/false\n\
                    furkan:x:1000:1000:Furkan,,,:/home/furkan:/bin/bash\n\
                    again:x:1000:1000::/:/bin/sh\n\
                    bad:x:notanumber:0::/:/bin/sh\n";
        let map = passwd(text);
        assert_eq!(map.len(), 3);
        assert_eq!(map[&0], "root");
        assert_eq!(map[&120], "gdm");
        assert_eq!(map[&1000], "furkan"); // the first entry wins, as getpwuid
        assert_eq!(ROW_LIMIT, 5000);
    }

    #[test]
    fn same_name_takes_only_own_unprotected_rows_of_that_name() {
        let mut rows = vec![
            row(10, "python3", "exe:python3", None, None),
            row(11, "python3", "exe:python3", None, None),
            row(12, "python", "exe:python", None, None),
            row(13, "python3", "exe:python3", None, None),
            row(14, "python3", "exe:python3", None, None),
            row(15, "python3", "exe:python3", None, None),
        ];
        rows[3].own = false;
        rows[4].protected = true;
        rows[5].ubikit = true;
        rows[1].start = 200;
        assert_eq!(
            same_name(&rows, "python3"),
            [
                Identity {
                    pid: 10,
                    start: 100
                },
                Identity {
                    pid: 11,
                    start: 200
                }
            ]
        );
        assert!(same_name(&rows, "pyth").is_empty(), "the whole name");
        assert!(same_name(&rows, "").is_empty());
    }

    #[test]
    fn rows_round_trip_as_json() {
        let r = row(12, "bash", "exe:bash", Some(1.0), None);
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["app_key"], "exe:bash");
        assert_eq!(v["rss"], serde_json::Value::Null);
        assert_eq!(serde_json::from_value::<Row>(v).unwrap(), r);
    }
}
