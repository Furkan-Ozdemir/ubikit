// SPDX-License-Identifier: GPL-3.0-or-later
//! Kill Process settings (spec §8, §17.3): every process, grouped by app,
//! and what can be done to each.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::procs_kill::{self, Identity, UnitOp, RECONCILE_MS};
use ubikit_core::procs_list::{self, Group, Row, SortColumn};
use ubikit_core::settings::{KEY_ENABLED, KP_GROUP_RELATED, KP_ONLY_MINE, KP_SORT_COLUMN};

use crate::app_mgmt::confirm::{self, ConfirmSpec};
use crate::app_mgmt::{columns, size};
use crate::client::UbikitProxy;
use crate::i18n::fill;
use crate::live;
use crate::schemas;

const ID: &str = "kill_process";
/// The page lists every 3 s while it is seen in the focused window (§8.2).
const POLL: Duration = Duration::from_secs(3);

/// One `list` reply (spec §15.3). An action on one of its rows or groups
/// sends its `rev` (D17), never a newer one.
struct Listing {
    rev: u64,
    measured: bool,
    truncated: u64,
    rows: Vec<Row>,
    groups: Vec<Group>,
    /// Exe paths of the user's own processes, by pid.
    paths: HashMap<u32, String>,
}

impl Listing {
    /// The reply's rows and groups; one that does not read is dropped, not
    /// the whole list. `None` without a `rev`.
    fn parse(reply: &Value) -> Option<Listing> {
        fn each<T: serde::de::DeserializeOwned>(v: &Value) -> Vec<T> {
            v.as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| serde_json::from_value(x.clone()).ok())
                        .collect()
                })
                .unwrap_or_default()
        }
        let paths = reply["paths"]
            .as_object()
            .map(|m| {
                m.iter()
                    .filter_map(|(pid, p)| Some((pid.parse().ok()?, p.as_str()?.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        Some(Listing {
            rev: reply["rev"].as_u64()?,
            measured: reply["measured"] == true,
            truncated: reply["truncated"].as_u64().unwrap_or(0),
            rows: each(&reply["rows"]),
            groups: each(&reply["groups"]),
            paths,
        })
    }

    /// Row index by pid (pids are unique within one listing).
    fn index(&self) -> HashMap<u32, usize> {
        self.rows
            .iter()
            .enumerate()
            .map(|(i, r)| (r.pid, i))
            .collect()
    }
}

/// What the page knows beside the list: whether System Monitor is there
/// (D19) and the processes the last result could not kill (read-only).
#[derive(Default)]
struct Marks {
    system_monitor: bool,
    failed: HashMap<u32, String>,
    /// The processes of accepted actions, out of the list until their
    /// result (never a failed one).
    hidden: HashSet<Identity>,
}

impl Marks {
    /// Whether the user sees `r` and may act on it: neither dropped for an
    /// action in flight nor marked by the last result.
    fn usable(&self, r: &Row) -> bool {
        !self.hidden.contains(&identity(r)) && !self.failed.contains_key(&r.pid)
    }
}

fn identity(r: &Row) -> Identity {
    Identity {
        pid: r.pid,
        start: r.start,
    }
}

/// What the row menus offer (spec §8.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Kill,
    ForceKill,
    KillName,
    KillTree,
    KillApp,
    Restart,
    StopService,
    SystemMonitor,
    CopyPid,
    CopyPath,
}

/// The rows "Kill Process Tree" stops: `row` and its descendants among
/// the rows the user can act on, deepest first (the daemon reads the tree
/// again).
fn tree_of(l: &Listing, marks: &Marks, row: usize) -> Vec<usize> {
    let ppids: Vec<(u32, u32)> = l
        .rows
        .iter()
        .filter(|r| marks.usable(r))
        .map(|r| (r.pid, r.ppid))
        .collect();
    let index = l.index();
    procs_kill::tree(l.rows[row].pid, &ppids)
        .into_iter()
        .filter_map(|pid| index.get(&pid).copied())
        .collect()
}

/// Whether the user may signal `r` at all: their own, not protected.
fn killable(r: &Row) -> bool {
    r.own && !r.protected
}

/// The processes "Kill All “name”" stops (`procs_list::same_name`) among
/// the rows the user can act on.
fn same_name_of(l: &Listing, marks: &Marks, name: &str) -> Vec<Identity> {
    let rows: Vec<Row> = l
        .rows
        .iter()
        .filter(|r| r.name == name && marks.usable(r))
        .cloned()
        .collect();
    procs_list::same_name(&rows, name)
}

/// The menu of the process `row`. Protected rows and rows the last result
/// could not kill offer only copies; other users' rows only stopping their
/// systemd service and System Monitor (D7); a Ubikit window only Kill,
/// which quits it (§3.3). Group, name and tree actions never take in a
/// Ubikit window. `app` is the row's app group in a flat list, whose
/// actions the row then carries.
fn row_actions(l: &Listing, marks: &Marks, row: usize, app: Option<usize>) -> Vec<Action> {
    let r = &l.rows[row];
    let mut out = Vec::new();
    if killable(r) && marks.usable(r) {
        if r.ubikit {
            out.push(Action::Kill);
        } else {
            out.extend([Action::Kill, Action::ForceKill]);
            if same_name_of(l, marks, &r.name).len() >= 2 {
                out.push(Action::KillName);
            }
            let tree = tree_of(l, marks, row);
            if tree.len() >= 2
                && tree
                    .iter()
                    .all(|&i| killable(&l.rows[i]) && !l.rows[i].ubikit)
            {
                out.push(Action::KillTree);
            }
            if let Some(g) = app {
                out.extend(group_actions(l, marks, g));
            }
        }
    }
    // A protected row has no actions (§3.3), only the copy.
    if !r.own && !r.protected {
        if r.service
            .as_deref()
            .is_some_and(|u| procs_kill::unit_allowed(UnitOp::StopSystem, u))
        {
            out.push(Action::StopService);
        }
        if marks.system_monitor {
            out.push(Action::SystemMonitor);
        }
    }
    out.push(Action::CopyPid);
    if r.own && l.paths.contains_key(&r.pid) {
        out.push(Action::CopyPath);
    }
    out
}

/// The rows of the app group `g` in the listing.
fn members(l: &Listing, g: usize) -> impl Iterator<Item = &Row> {
    let key = l.groups[g].key.as_str();
    l.rows.iter().filter(move |r| r.app_key == key)
}

/// "Quit App" and "Restart" (§8.3, §15.3): only for a group with a scope,
/// all of whose rows are the user's, unprotected, no Ubikit window and not
/// marked by the last result; Restart also needs its desktop file.
fn group_actions(l: &Listing, marks: &Marks, g: usize) -> Vec<Action> {
    let group = &l.groups[g];
    let mut rows = members(l, g).peekable();
    if group.scopes == 0
        || rows.peek().is_none()
        || !rows.all(|r| killable(r) && !r.ubikit && !marks.failed.contains_key(&r.pid))
    {
        return Vec::new();
    }
    let mut out = vec![Action::KillApp];
    if group.desktop {
        out.push(Action::Restart);
    }
    out
}

/// The confirmation of `action` on `row` (spec §8.3). `group` is the set
/// the action covers: the app group for `kill_app`/`restart`, and for
/// `kill_name`/`kill_tree` the target set, read for its `count`. Every
/// text is plain: names are filled in, never parsed as markup (D16).
pub fn confirm_for(action: &str, row: &Value, group: Option<&Value>) -> ConfirmSpec {
    let name = row["name"].as_str().unwrap_or_default();
    let count = group.and_then(|g| g["count"].as_u64()).unwrap_or(1);
    let n = u32::try_from(count).unwrap_or(u32::MAX);
    let group_name = group.and_then(|g| g["name"].as_str()).unwrap_or(name);
    let will_be_killed = || {
        fill(
            // Translators: {} is a number of processes.
            &ngettext(
                "{} process will be killed.",
                "{} processes will be killed.",
                n,
            ),
            &[&count.to_string()],
        )
    };
    let (heading, body, accept) = match action {
        "force_kill" => (
            fill(&gettext("Force kill “{}”?"), &[name]),
            gettext("The process gets no chance to close itself; unsaved changes are lost."),
            gettext("Force Kill"),
        ),
        "kill_name" => (
            fill(&gettext("Kill all “{}” processes?"), &[name]),
            will_be_killed(),
            gettext("Kill All"),
        ),
        "kill_tree" => (
            fill(&gettext("Kill {} and all its child processes?"), &[name]),
            will_be_killed(),
            gettext("Kill Process Tree"),
        ),
        "kill_app" => (
            fill(&gettext("Quit “{}” completely?"), &[group_name]),
            fill(
                // Translators: {} is a number of processes.
                &ngettext(
                    "This app's {} process (all its windows and tabs) will close.",
                    "This app's {} processes (all its windows and tabs) will close.",
                    n,
                ),
                &[&count.to_string()],
            ),
            gettext("Quit App"),
        ),
        "restart" => (
            fill(&gettext("Restart “{}”?"), &[group_name]),
            gettext("The app is closed and opened again; unsaved changes may be lost."),
            gettext("Restart"),
        ),
        "stop_service" => (
            fill(
                &gettext("Stop the “{}” service?"),
                &[row["service"].as_str().unwrap_or_default()],
            ),
            gettext(
                "Stopping the service may also affect programs that depend on it. Your administrator password may be asked.",
            ),
            gettext("Stop service"),
        ),
        other => {
            debug_assert_eq!(other, "kill", "no confirmation for {other}");
            (
                fill(&gettext("Kill “{}”?"), &[name]),
                gettext(
                    "Unsaved changes may be lost. If the process does not close within 5 seconds, it is force killed.",
                ),
                gettext("Kill"),
            )
        }
    };
    // The daemon's warning for this process ("Sound stops…", §3.3).
    let signals = matches!(action, "kill" | "force_kill" | "kill_name" | "kill_tree");
    let body = match row["warn"].as_str() {
        Some(warn) if signals && !warn.is_empty() => format!("{body} {warn}"),
        _ => body,
    };
    ConfirmSpec {
        heading,
        body,
        details: None,
        cancel: gettext("Cancel"),
        accept,
        destructive: true,
        second: None,
    }
}

/// A line of the list: an app group with its shown rows, or a process
/// (`group`: its app group in a flat list, for the app actions).
#[derive(Clone, Debug, PartialEq)]
enum Top {
    Group { group: usize, children: Vec<usize> },
    Process { row: usize, group: Option<usize> },
}

/// The pids of `rows` in `sort` order (`procs_list::sort`).
fn sorted_pids(mut rows: Vec<Row>, sort: SortColumn) -> Vec<u32> {
    procs_list::sort(&mut rows, sort);
    rows.into_iter().map(|r| r.pid).collect()
}

/// Whether an app's `name` passes the name filter (`procs_list::filter`).
fn name_matches(name: &str, query: &str) -> bool {
    let probe = Row {
        pid: 0,
        start: 0,
        ppid: 0,
        uid: 0,
        user: String::new(),
        name: name.to_string(),
        cpu: None,
        rss: None,
        app_key: String::new(),
        app_name: String::new(),
        own: false,
        ubikit: false,
        protected: false,
        warn: None,
        service: None,
    };
    !procs_list::filter(std::slice::from_ref(&probe), query).is_empty()
}

/// What the list shows (spec §8.2): the rows that pass `query`
/// (`procs_list::filter`) and are not `hidden`, under their app group when
/// `grouped` (a group whose name matches shows all its rows), sorted by
/// `sort` with groups ranked by their totals.
fn top_entries(
    l: &Listing,
    grouped: bool,
    sort: SortColumn,
    query: &str,
    hidden: &HashSet<Identity>,
) -> Vec<Top> {
    let shown: Vec<Row> = l
        .rows
        .iter()
        .filter(|r| !hidden.contains(&identity(r)))
        .cloned()
        .collect();
    let matched: HashSet<u32> = procs_list::filter(&shown, query)
        .into_iter()
        .map(|r| r.pid)
        .collect();
    let group_of: HashMap<&str, usize> = l
        .groups
        .iter()
        .enumerate()
        .map(|(i, g)| (g.key.as_str(), i))
        .collect();
    let index = l.index();
    let q = query.trim();
    let by_name = !q.is_empty() && !q.bytes().all(|b| b.is_ascii_digit());
    let mut tops: HashMap<u32, Top> = HashMap::new();
    let mut proxies: Vec<Row> = Vec::new();
    if grouped {
        for (gi, g) in l.groups.iter().enumerate() {
            let name_matches = by_name && name_matches(&g.name, q);
            let rows: Vec<Row> = shown
                .iter()
                .filter(|r| r.app_key == g.key && (name_matches || matched.contains(&r.pid)))
                .cloned()
                .collect();
            let Some(top_pid) = rows.iter().map(|r| r.pid).max() else {
                continue;
            };
            proxies.push(Row {
                pid: top_pid,
                name: g.name.clone(),
                cpu: l.measured.then_some(g.cpu),
                rss: Some(g.rss),
                ..rows[0].clone()
            });
            let children = sorted_pids(rows, sort)
                .into_iter()
                .filter_map(|pid| index.get(&pid).copied())
                .collect();
            tops.insert(
                top_pid,
                Top::Group {
                    group: gi,
                    children,
                },
            );
        }
    }
    for r in shown.iter().filter(|r| matched.contains(&r.pid)) {
        let group = group_of.get(r.app_key.as_str()).copied();
        if grouped && group.is_some() {
            continue;
        }
        let Some(&row) = index.get(&r.pid) else {
            continue;
        };
        proxies.push(r.clone());
        let group = if grouped { None } else { group };
        tops.insert(r.pid, Top::Process { row, group });
    }
    sorted_pids(proxies, sort)
        .into_iter()
        .filter_map(|pid| tops.remove(&pid))
        .collect()
}

/// The header arrow of each sort column: numbers largest first, names A-Z
/// (spec §13.2: the column sets the direction).
fn sort_order(col: SortColumn) -> gtk::SortType {
    match col {
        SortColumn::Name => gtk::SortType::Ascending,
        _ => gtk::SortType::Descending,
    }
}

/// The CPU share with one decimal in the locale's `percent` pattern and
/// decimal separator; "Measuring…" until the daemon has two samples.
fn cpu_text(cpu: Option<f64>, measured: bool, percent: &str, radix: char) -> String {
    match cpu {
        Some(v) if measured => {
            let number = format!("{v:.1}").replace('.', &radix.to_string());
            fill(percent, &[&number])
        }
        _ => gettext("Measuring…"),
    }
}

/// The locale's decimal separator.
fn radix() -> char {
    // SAFETY: nl_langinfo returns a pointer to static storage that stays
    // valid until the next setlocale; it is copied at once, and the app
    // calls setlocale only at start-up (i18n::init).
    let p = unsafe { libc::nl_langinfo(libc::RADIXCHAR) };
    if p.is_null() {
        return '.';
    }
    // SAFETY: non-null and NUL-terminated per nl_langinfo's contract.
    let text = unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy();
    text.chars().next().unwrap_or('.')
}

// ---- the list widgets ---------------------------------------------------

/// A line of the tree list: a `Top` of one listing, with the marks the
/// page had when it was shown.
struct Entry {
    listing: Rc<Listing>,
    marks: Rc<Marks>,
    top: Top,
}

impl Entry {
    fn row(&self) -> Option<&Row> {
        match self.top {
            Top::Process { row, .. } => self.listing.rows.get(row),
            Top::Group { .. } => None,
        }
    }

    fn group(&self) -> Option<&Group> {
        match self.top {
            Top::Group { group, .. } => self.listing.groups.get(group),
            Top::Process { .. } => None,
        }
    }

    fn actions(&self) -> Vec<Action> {
        match self.top {
            Top::Group { group, .. } => group_actions(&self.listing, &self.marks, group),
            Top::Process { row, group } => row_actions(&self.listing, &self.marks, row, group),
        }
    }

    fn name(&self) -> String {
        match (self.row(), self.group()) {
            (Some(r), _) => r.name.clone(),
            (_, Some(g)) => g.name.clone(),
            _ => String::new(),
        }
    }

    fn cpu(&self) -> String {
        let cpu = match (self.row(), self.group()) {
            (Some(r), _) => r.cpu,
            (_, Some(g)) => Some(g.cpu),
            _ => None,
        };
        // Translators: a percentage; Turkish puts the sign first ("%{}").
        cpu_text(cpu, self.listing.measured, &gettext("{}%"), radix())
    }

    fn memory(&self) -> String {
        let rss = match (self.row(), self.group()) {
            (Some(r), _) => r.rss,
            (_, Some(g)) => Some(g.rss),
            _ => None,
        };
        rss.map(size::format).unwrap_or_default()
    }

    fn pid(&self) -> String {
        match (self.row(), self.group()) {
            (Some(r), _) => r.pid.to_string(),
            (_, Some(g)) => fill(
                // Translators: the processes of an app group.
                &ngettext("{} process", "{} processes", g.count),
                &[&g.count.to_string()],
            ),
            _ => String::new(),
        }
    }

    fn user(&self) -> String {
        self.row().map(|r| r.user.clone()).unwrap_or_default()
    }
}

/// The `Entry` object a tree list item shows.
fn entry_of(item: &gtk::ListItem) -> Option<glib::BoxedAnyObject> {
    item.item()
        .and_downcast::<gtk::TreeListRow>()?
        .item()
        .and_downcast::<glib::BoxedAnyObject>()
}

/// A header the user can click to pick `sort` (the order itself is the
/// page's: `procs_list::sort`, so the sorter compares nothing).
fn sortable(column: &gtk::ColumnViewColumn, sort: SortColumn) {
    column.set_id(Some(sort.as_str()));
    column.set_sorter(Some(&gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal)));
}

/// A plain-text column.
fn text_column(
    title: &str,
    text: fn(&Entry) -> String,
    sort: Option<SortColumn>,
) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let label = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        // User names are not ours: never markup.
        label.set_use_markup(false);
        item.set_child(Some(&label));
    });
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(object), Some(label)) =
            (entry_of(item), item.child().and_downcast::<gtk::Label>())
        else {
            return;
        };
        let shown = object.try_borrow::<Entry>().map(|entry| text(&entry));
        if let Ok(shown) = shown {
            label.set_text(&shown);
        }
    });
    let column = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    column.set_resizable(true);
    if let Some(sort) = sort {
        sortable(&column, sort);
    }
    column
}

/// The process or app name with the group's expander and, on a protected
/// row, a lock.
fn process_column() -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let lock = gtk::Image::builder()
            .icon_name("changes-prevent-symbolic")
            .visible(false)
            .build();
        let label = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        // Process and app names are not ours: never markup.
        label.set_use_markup(false);
        let cell = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        cell.append(&lock);
        cell.append(&label);
        let expander = gtk::TreeExpander::new();
        expander.set_child(Some(&cell));
        item.set_child(Some(&expander));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(tree_row), Some(expander)) = (
            item.item().and_downcast::<gtk::TreeListRow>(),
            item.child().and_downcast::<gtk::TreeExpander>(),
        ) else {
            return;
        };
        expander.set_list_row(Some(&tree_row));
        let (Some(object), Some(cell)) = (entry_of(item), expander.child()) else {
            return;
        };
        let (Some(lock), Some(label)) = (
            cell.first_child(),
            cell.last_child().and_downcast::<gtk::Label>(),
        ) else {
            return;
        };
        let Ok(entry) = object.try_borrow::<Entry>() else {
            return;
        };
        label.set_text(&entry.name());
        let protected = entry.row().is_some_and(|r| r.protected);
        let failed = entry
            .row()
            .and_then(|r| entry.marks.failed.get(&r.pid))
            .cloned();
        lock.set_visible(protected);
        if failed.is_some() {
            label.add_css_class("dim-label");
        } else {
            label.remove_css_class("dim-label");
        }
        let tip = match failed {
            _ if protected => Some(gettext("This process is needed for your session.")),
            Some(reason) => Some(reason),
            None => None,
        };
        cell.set_tooltip_text(tip.as_deref());
    });
    factory.connect_unbind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        if let Some(expander) = item.child().and_downcast::<gtk::TreeExpander>() {
            expander.set_list_row(None);
        }
    });
    let column = gtk::ColumnViewColumn::new(Some(&gettext("Process")), Some(factory));
    column.set_resizable(true);
    column.set_expand(true);
    sortable(&column, SortColumn::Name);
    column
}

/// A menu button per line, hidden when the line offers nothing; its
/// popover is made for the line when opened.
fn menu_column(page: &Rc<Page>) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    let weak = Rc::downgrade(page);
    factory.connect_setup(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let button = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text(gettext("Actions"))
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .build();
        let (item_ref, page) = (item.downgrade(), weak.clone());
        button.set_create_popup_func(move |button| {
            let (Some(item), Some(page)) = (item_ref.upgrade(), page.upgrade()) else {
                return;
            };
            let Some(object) = entry_of(&item) else {
                return;
            };
            let popover = page.menu(&object);
            button.set_popover(Some(&popover));
        });
        item.set_child(Some(&button));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(button) = item.child().and_downcast::<gtk::MenuButton>() else {
            return;
        };
        // A recycled line makes its menu anew for its new entry.
        button.set_popover(None::<&gtk::Popover>);
        let offers = entry_of(item)
            .and_then(|o| {
                o.try_borrow::<Entry>()
                    .ok()
                    .map(|e| !e.actions().is_empty())
            })
            .unwrap_or(false);
        button.set_visible(offers);
    });
    gtk::ColumnViewColumn::new(None, Some(factory))
}

/// Shows `sort` in the header (its column and direction).
fn show_sort(view: &gtk::ColumnView, sort: SortColumn) {
    let Some(sorter) = view.sorter().and_downcast::<gtk::ColumnViewSorter>() else {
        return;
    };
    let current = sorter.primary_sort_column().and_then(|c| c.id());
    if current.as_deref() == Some(sort.as_str()) && sorter.primary_sort_order() == sort_order(sort)
    {
        return;
    }
    let columns = view.columns();
    for i in 0..columns.n_items() {
        if let Some(column) = columns.item(i).and_downcast::<gtk::ColumnViewColumn>() {
            if column.id().as_deref() == Some(sort.as_str()) {
                view.sort_by_column(Some(&column), sort_order(sort));
                return;
            }
        }
    }
}

/// The list's model: the root lines, and the tree that opens app groups.
struct Lines {
    store: gio::ListStore,
    tree: gtk::TreeListModel,
}

impl Lines {
    fn new() -> Lines {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let tree = gtk::TreeListModel::new(store.clone(), false, false, children_of);
        Lines { store, tree }
    }

    /// The app group key of root line `i`.
    fn group_key(&self, i: u32) -> Option<String> {
        let object = self.store.item(i).and_downcast::<glib::BoxedAnyObject>()?;
        let entry = object.try_borrow::<Entry>().ok()?;
        entry.group().map(|g| g.key.clone())
    }

    /// The group keys of the root lines that are open.
    fn expanded(&self) -> HashSet<String> {
        (0..self.store.n_items())
            .filter(|&i| self.tree.child_row(i).is_some_and(|r| r.is_expanded()))
            .filter_map(|i| self.group_key(i))
            .collect()
    }

    /// Replaces the lines with `tops` of `listing`; the groups the user
    /// opened stay open.
    fn fill(&self, listing: &Rc<Listing>, marks: &Rc<Marks>, tops: Vec<Top>) {
        let open = self.expanded();
        let objects: Vec<glib::BoxedAnyObject> = tops
            .into_iter()
            .map(|top| {
                glib::BoxedAnyObject::new(Entry {
                    listing: listing.clone(),
                    marks: marks.clone(),
                    top,
                })
            })
            .collect();
        self.store.splice(0, self.store.n_items(), &objects);
        if open.is_empty() {
            return;
        }
        for i in 0..self.store.n_items() {
            if self.group_key(i).is_some_and(|k| open.contains(&k)) {
                if let Some(row) = self.tree.child_row(i) {
                    row.set_expanded(true);
                }
            }
        }
    }
}

/// A header click picks the sort column, written to `sort-column` (a plain
/// key, §13.2); the direction is always the column's own (`sort_order`).
fn follow_sort(view: &gtk::ColumnView, settings: &gio::Settings) {
    show_sort(view, SortColumn::parse(&settings.string(KP_SORT_COLUMN)));
    let Some(sorter) = view.sorter().and_downcast::<gtk::ColumnViewSorter>() else {
        return;
    };
    let (view_ref, settings) = (view.downgrade(), settings.clone());
    sorter.connect_changed(move |sorter, _| {
        let Some(column) = sorter.primary_sort_column() else {
            return;
        };
        let Some(id) = column.id() else { return };
        let sort = SortColumn::parse(&id);
        if sorter.primary_sort_order() != sort_order(sort) {
            if let Some(view) = view_ref.upgrade() {
                view.sort_by_column(Some(&column), sort_order(sort));
            }
            return;
        }
        if settings.string(KP_SORT_COLUMN) != sort.as_str() {
            let _ = settings.set_string(KP_SORT_COLUMN, sort.as_str());
        }
    });
}

// ---- the page -----------------------------------------------------------

/// How long an accepted action's processes stay out of the list at most:
/// longer than the TERM grace (5 s) plus the restart wait (10 s).
const HIDE_MS: u64 = 15_000;

/// The monotonic clock in ms, for `Pending::until`.
fn now_ms() -> u64 {
    u64::try_from(glib::monotonic_time() / 1000).unwrap_or(0)
}

/// An accepted action whose result has not come yet.
struct Pending {
    /// The client key (`kill:<pid>:<start>`, `app:<key>`, …).
    key: String,
    /// The daemon action, as `last.action` names it.
    action: &'static str,
    /// Its processes, dropped from the list meanwhile (§8.3).
    ids: Vec<Identity>,
    /// Past this (monotonic ms) they show again whatever happened.
    until: u64,
}

/// What the page does after a state (`Data::on_state`).
#[derive(Debug, Default, PartialEq)]
struct Effects {
    /// List again: the service started or the `rev` moved (D17).
    relist: bool,
    /// Fill the list again: hidden or read-only rows changed.
    reshow: bool,
    /// Show "Couldn't kill process".
    failure: bool,
    /// The result's own sentence to show.
    message: Option<String>,
}

/// The page's state machine (spec §8.2, §8.3, §15.3, D17), free of GTK.
#[derive(Default)]
struct Data {
    /// The last `list` reply; kept when a list fails (R§6).
    listing: Option<Rc<Listing>>,
    /// A `list` call is running.
    listing_now: bool,
    /// The state's `rev`, and the one the last `list` was asked under.
    state_rev: Option<u64>,
    asked_rev: Option<u64>,
    running: bool,
    busy: bool,
    system_monitor: bool,
    /// Actions sent whose reply has not come.
    sending: HashSet<String>,
    /// Accepted actions whose result has not come.
    pending: Vec<Pending>,
    /// The processes the last result could not kill, with its reason.
    failed: HashMap<u32, String>,
    /// The `last` result seen, so only new ones are shown.
    last: Option<Value>,
    /// A row menu is open: the list is not rebuilt under it.
    menu_open: bool,
    /// The list changed while a menu was open.
    stale: bool,
}

impl Data {
    /// Whether a `list` may start: the feature runs and none is running.
    fn begin_list(&mut self) -> bool {
        if !self.running || self.listing_now {
            return false;
        }
        self.listing_now = true;
        self.asked_rev = self.state_rev;
        true
    }

    /// A `list` came back (`None`: it failed and the good list stays).
    /// `true`: list once more, for a `rev` that came while it ran.
    fn end_list(&mut self, listing: Option<Listing>) -> bool {
        self.listing_now = false;
        let Some(listing) = listing else {
            return false;
        };
        let rev = listing.rev;
        self.listing = Some(Rc::new(listing));
        self.state_rev.is_some_and(|s| s != rev) && self.state_rev != self.asked_rev
    }

    fn on_state(&mut self, state: &Value) -> Effects {
        let mut fx = Effects::default();
        let running = state["status"] == "running";
        let rev = state["rev"].as_u64();
        let started = running && !self.running;
        self.running = running;
        self.system_monitor = state["env"]["system_monitor"] == true;
        self.state_rev = rev;
        self.busy = state["busy"] == true;
        // A (re)started service lists anew; a pid marked before means
        // nothing now (it may be reused).
        if started && !self.failed.is_empty() {
            self.failed.clear();
            fx.reshow = true;
        }
        // Nothing runs in the service: no accepted action waits any more.
        if !self.busy {
            fx.reshow |= self.settle(|_| true);
        }
        let last = state["last"].clone();
        if !last.is_null() && self.last.is_some() && self.last.as_ref() != Some(&last) {
            // A result: the processes of that kind of action settled.
            if let Some(action) = last["action"].as_str() {
                fx.reshow |= self.settle(|p| p.action == action);
            }
            let failed: HashMap<u32, String> = last["failed"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|f| {
                            let pid = u32::try_from(f["pid"].as_u64()?).ok()?;
                            Some((pid, f["reason"].as_str().unwrap_or_default().to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default();
            fx.reshow |= failed != self.failed;
            fx.failure = !failed.is_empty();
            fx.message = last["message"].as_str().map(str::to_string);
            self.failed = failed;
        }
        if !last.is_null() || self.last.is_none() {
            self.last = Some(last);
        }
        // A new rev makes the shown rows stale: list again, once.
        let listed = self.listing.as_ref().map(|l| l.rev);
        fx.relist = running
            && !self.listing_now
            && (started || (listed.is_some() && rev != listed && rev != self.asked_rev));
        fx
    }

    /// Drops the pending actions `which` picks; `true` if any.
    fn settle(&mut self, which: impl Fn(&Pending) -> bool) -> bool {
        let before = self.pending.len();
        self.pending.retain(|p| !which(p));
        self.pending.len() != before
    }

    /// Drops the pending actions whose time is up; `true` if any.
    fn expire(&mut self, now: u64) -> bool {
        self.settle(|p| p.until <= now)
    }

    /// Whether an action on `key` was sent and has not settled.
    fn in_flight(&self, key: &str) -> bool {
        self.sending.contains(key) || self.pending.iter().any(|p| p.key == key)
    }

    /// Records `key` as sent; `false` when it already is in flight.
    fn claim(&mut self, key: &str) -> bool {
        !self.in_flight(key) && self.sending.insert(key.to_string())
    }

    /// The service refused the action: `key` is free again. `true`: list
    /// again, the refusal says the shown list is stale.
    fn refused(&mut self, key: &str) -> bool {
        self.sending.remove(key);
        self.running
    }

    /// The service accepted the action. While it runs (`busy`), its
    /// processes leave the list until its result or `HIDE_MS`; `true` when
    /// they did.
    fn accepted(
        &mut self,
        key: &str,
        action: &'static str,
        ids: Vec<Identity>,
        busy: bool,
        now: u64,
    ) -> bool {
        self.sending.remove(key);
        if !busy || ids.is_empty() {
            return false;
        }
        self.pending.push(Pending {
            key: key.to_string(),
            action,
            ids,
            until: now + HIDE_MS,
        });
        true
    }

    /// The processes out of the list: those of pending actions, but never
    /// one the last result could not kill (it shows, read-only).
    fn hidden(&self) -> HashSet<Identity> {
        self.pending
            .iter()
            .flat_map(|p| p.ids.iter().copied())
            .filter(|id| !self.failed.contains_key(&id.pid))
            .collect()
    }
}

struct Page {
    proxy: UbikitProxy<'static>,
    settings: gio::Settings,
    root: glib::WeakRef<adw::ToastOverlay>,
    lines: Lines,
    view: glib::WeakRef<gtk::ColumnView>,
    list_group: glib::WeakRef<adw::PreferencesGroup>,
    count: glib::WeakRef<gtk::Label>,
    more: glib::WeakRef<gtk::Label>,
    empty: glib::WeakRef<gtk::Label>,
    filter: glib::WeakRef<gtk::SearchEntry>,
    data: RefCell<Data>,
}

impl Page {
    fn toast(&self, text: &str) {
        if let Some(root) = self.root.upgrade() {
            live::toast(&root, text);
        }
    }

    fn mapped(&self) -> bool {
        self.root.upgrade().is_some_and(|r| r.is_mapped())
    }

    /// "Couldn't kill process" with its explanation (§8.3), plain text.
    fn failure_toast(&self) {
        let Some(root) = self.root.upgrade() else {
            return;
        };
        let heading = gtk::Label::builder()
            .xalign(0.0)
            .css_classes(["heading"])
            .build();
        heading.set_use_markup(false);
        heading.set_text(&gettext("Couldn't kill process"));
        let body = gtk::Label::builder().xalign(0.0).wrap(true).build();
        body.set_use_markup(false);
        body.set_text(&gettext(
            "The process may have already exited or require additional privileges.",
        ));
        let title = gtk::Box::new(gtk::Orientation::Vertical, 2);
        title.append(&heading);
        title.append(&body);
        root.add_toast(adw::Toast::builder().custom_title(&title).build());
    }

    /// Asks for the list (on open, every 3 s while seen, after an action
    /// and once per new `rev`); never while a list is running.
    fn list(self: &Rc<Self>) {
        if !self.data.borrow_mut().begin_list() {
            return;
        }
        let (page, proxy) = (Rc::downgrade(self), self.proxy.clone());
        glib::spawn_future_local(async move {
            let result = live::invoke(&proxy, ID, "list", json!({})).await;
            let Some(page) = page.upgrade() else { return };
            let listing = match result {
                Ok(reply) => Listing::parse(&reply),
                // A failed read keeps the good list (R§6).
                Err(e) => {
                    if page.mapped() {
                        page.toast(&e);
                    }
                    None
                }
            };
            let shown = listing.is_some();
            let again = page.data.borrow_mut().end_list(listing);
            if shown {
                page.show_rows();
            }
            if again && page.mapped() {
                page.list();
            }
        });
    }

    /// The 3 s tick: not under an open menu.
    fn poll(self: &Rc<Self>) {
        if !self.data.borrow().menu_open {
            self.list();
        }
    }

    /// Fills the list with what passes the filter, keeping the groups the
    /// user opened open.
    fn show_rows(&self) {
        let query = self
            .filter
            .upgrade()
            .map(|f| f.text().to_string())
            .unwrap_or_default();
        let grouped = self.settings.boolean(KP_GROUP_RELATED);
        let sort = SortColumn::parse(&self.settings.string(KP_SORT_COLUMN));
        let (listing, marks, tops) = {
            let mut d = self.data.borrow_mut();
            if d.menu_open {
                d.stale = true;
                return;
            }
            d.stale = false;
            let Some(listing) = d.listing.clone() else {
                return;
            };
            let marks = Rc::new(Marks {
                system_monitor: d.system_monitor,
                failed: d.failed.clone(),
                hidden: d.hidden(),
            });
            let tops = top_entries(&listing, grouped, sort, &query, &marks.hidden);
            (listing, marks, tops)
        };
        let shown: usize = tops
            .iter()
            .map(|t| match t {
                Top::Group { children, .. } => children.len(),
                Top::Process { .. } => 1,
            })
            .sum();
        self.lines.fill(&listing, &marks, tops);
        if let Some(count) = self.count.upgrade() {
            count.set_visible(true);
            count.set_text(&fill(&gettext("Processes: {}"), &[&shown.to_string()]));
        }
        if let Some(more) = self.more.upgrade() {
            let n = listing.truncated;
            more.set_visible(n > 0);
            more.set_text(&fill(
                // Translators: the processes past the first 5,000 (§8.2).
                &ngettext(
                    "and {} more process",
                    "and {} more processes",
                    u32::try_from(n).unwrap_or(u32::MAX),
                ),
                &[&n.to_string()],
            ));
        }
        if let Some(empty) = self.empty.upgrade() {
            empty.set_visible(shown == 0);
        }
    }

    fn on_state(self: &Rc<Self>, state: &Value) {
        let fx = self.data.borrow_mut().on_state(state);
        if let Some(group) = self.list_group.upgrade() {
            group.set_sensitive(state["status"] == "running");
        }
        // Only while the page is seen: a result that came while it was
        // hidden would show up long after its action.
        if self.mapped() {
            if fx.failure {
                self.failure_toast();
            }
            if let Some(message) = &fx.message {
                self.toast(message);
            }
        }
        if fx.relist && self.mapped() {
            self.list();
        } else if fx.reshow {
            self.show_rows();
        }
    }

    /// Whether an action on `key` is in flight (and then says so).
    fn in_flight(&self, key: &str) -> bool {
        let busy = self.data.borrow().in_flight(key);
        if busy {
            self.toast(&gettext("This is already in progress."));
        }
        busy
    }

    /// Sends a confirmed action. Accepted, its processes leave the list at
    /// once until its result (or `HIDE_MS`), and a list `RECONCILE_MS`
    /// later shows the truth (§8.3). A refusal (an old `rev`, a target
    /// already in progress) is shown and the list renewed.
    fn run(self: &Rc<Self>, action: &'static str, key: String, args: Value, hide: Vec<Identity>) {
        if !self.data.borrow_mut().claim(&key) {
            self.toast(&gettext("This is already in progress."));
            return;
        }
        let (page, proxy) = (Rc::downgrade(self), self.proxy.clone());
        glib::spawn_future_local(async move {
            let result = live::invoke(&proxy, ID, action, args).await;
            let Some(page) = page.upgrade() else { return };
            match result {
                Ok(reply) => {
                    let busy = reply["busy"] == true;
                    let hid = page
                        .data
                        .borrow_mut()
                        .accepted(&key, action, hide, busy, now_ms());
                    if hid {
                        page.show_rows();
                        let weak = Rc::downgrade(&page);
                        glib::timeout_add_local_once(Duration::from_millis(HIDE_MS), move || {
                            let Some(page) = weak.upgrade() else { return };
                            if page.data.borrow_mut().expire(now_ms()) {
                                page.show_rows();
                            }
                        });
                    }
                    let weak = Rc::downgrade(&page);
                    glib::timeout_add_local_once(Duration::from_millis(RECONCILE_MS), move || {
                        let Some(page) = weak.upgrade() else { return };
                        // The result may have come before the reply.
                        let settled = {
                            let mut d = page.data.borrow_mut();
                            !d.busy && d.settle(|_| true)
                        };
                        if page.mapped() {
                            page.list();
                        } else if settled {
                            page.show_rows();
                        }
                    });
                }
                Err(e) => {
                    let again = page.data.borrow_mut().refused(&key);
                    page.toast(&e);
                    if again {
                        page.list();
                    }
                }
            }
        });
    }

    /// Confirms and sends a destructive `action` on `entry`, with the
    /// `rev` of the list it was shown in (D17).
    fn ask(self: &Rc<Self>, entry: &Entry, action: Action) {
        let l = &entry.listing;
        let rev = l.rev;
        let ids = |rows: Vec<&Row>| rows.into_iter().map(identity).collect::<Vec<_>>();
        let (shown, daemon, key, args, hide, target, set) = match (action, entry.row()) {
            (Action::Kill | Action::ForceKill, Some(r)) => {
                let force = action == Action::ForceKill;
                (
                    if force { "force_kill" } else { "kill" },
                    "kill",
                    format!("kill:{}:{}", r.pid, r.start),
                    json!({"rev": rev, "pid": r.pid, "start": r.start,
                           "signal": if force { "kill" } else { "term" }, "confirmed": true}),
                    vec![identity(r)],
                    json!(r),
                    None,
                )
            }
            (Action::KillName, Some(r)) => {
                let pids = same_name_of(l, &entry.marks, &r.name);
                (
                    "kill_name",
                    "kill_name",
                    format!("name:{}", r.name),
                    json!({"rev": rev, "name": r.name, "pids": pids, "confirmed": true}),
                    pids.clone(),
                    json!(r),
                    Some(json!({"count": pids.len()})),
                )
            }
            (Action::KillTree, Some(r)) => {
                let Top::Process { row, .. } = entry.top else {
                    return;
                };
                let tree = ids(tree_of(l, &entry.marks, row)
                    .into_iter()
                    .map(|i| &l.rows[i])
                    .collect());
                (
                    "kill_tree",
                    "kill_tree",
                    format!("tree:{}:{}", r.pid, r.start),
                    json!({"rev": rev, "pid": r.pid, "start": r.start, "confirmed": true}),
                    tree.clone(),
                    json!(r),
                    Some(json!({"count": tree.len()})),
                )
            }
            (Action::KillApp | Action::Restart, _) => {
                let g = match entry.top {
                    Top::Group { group, .. }
                    | Top::Process {
                        group: Some(group), ..
                    } => group,
                    Top::Process { group: None, .. } => return,
                };
                let name = if action == Action::KillApp {
                    "kill_app"
                } else {
                    "restart"
                };
                let group = &l.groups[g];
                (
                    name,
                    name,
                    format!("app:{}", group.key),
                    json!({"rev": rev, "app_key": group.key, "confirmed": true}),
                    ids(members(l, g).collect()),
                    json!(group),
                    Some(json!(group)),
                )
            }
            (Action::StopService, Some(r)) => {
                let Some(unit) = r.service.clone() else {
                    return;
                };
                let rows = l
                    .rows
                    .iter()
                    .filter(|o| !o.own && o.service.as_deref() == Some(unit.as_str()))
                    .collect();
                (
                    "stop_service",
                    "stop_service",
                    format!("unit:{unit}"),
                    json!({"rev": rev, "unit": unit, "confirmed": true}),
                    ids(rows),
                    json!(r),
                    None,
                )
            }
            _ => return,
        };
        if self.in_flight(&key) {
            return;
        }
        // A Ubikit window's Kill quits it, saving, with no dialog (§3.3,
        // D27). `confirmed` still goes along so that an old `rev` reads as
        // "no longer valid".
        if action == Action::Kill && entry.row().is_some_and(|r| r.ubikit) {
            self.run(daemon, key, args, hide);
            return;
        }
        let Some(root) = self.root.upgrade() else {
            return;
        };
        let spec = confirm_for(shown, &target, set.as_ref());
        let page = Rc::downgrade(self);
        confirm::show(&root, spec, move || {
            if let Some(page) = page.upgrade() {
                page.run(daemon, key, args, hide);
            }
        });
    }

    /// The menu of `object` (an `Entry`).
    fn menu(self: &Rc<Self>, object: &glib::BoxedAnyObject) -> gtk::Popover {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let popover = gtk::Popover::builder()
            .child(&column)
            .css_classes(["menu"])
            .build();
        // The list is not rebuilt under an open menu.
        let page = Rc::downgrade(self);
        popover.connect_show(move |_| {
            if let Some(page) = page.upgrade() {
                page.data.borrow_mut().menu_open = true;
            }
        });
        let page = Rc::downgrade(self);
        popover.connect_closed(move |_| {
            let Some(page) = page.upgrade() else { return };
            let stale = {
                let mut d = page.data.borrow_mut();
                d.menu_open = false;
                d.stale
            };
            // Not inside the clicked item's own handler: the rebuild
            // rebinds the button that owns this popover.
            if stale {
                let page = Rc::downgrade(&page);
                glib::idle_add_local_once(move || {
                    if let Some(page) = page.upgrade() {
                        page.show_rows();
                    }
                });
            }
        });
        let Ok(entry) = object.try_borrow::<Entry>() else {
            return popover;
        };
        let name = entry.name();
        for action in entry.actions() {
            let label = match action {
                Action::Kill => gettext("Kill"),
                Action::ForceKill => gettext("Force Kill"),
                Action::KillName => fill(&gettext("Kill All “{}”"), &[&name]),
                Action::KillTree => gettext("Kill Process Tree"),
                Action::KillApp => gettext("Quit App"),
                Action::Restart => gettext("Restart"),
                Action::StopService => gettext("Stop service"),
                Action::SystemMonitor => gettext("Open in System Monitor"),
                Action::CopyPid => gettext("Copy PID"),
                Action::CopyPath => gettext("Copy Path"),
            };
            let text = gtk::Label::builder().xalign(0.0).build();
            // The name in "Kill All" is a process name: never markup.
            text.set_use_markup(false);
            text.set_text(&label);
            let button = gtk::Button::builder()
                .child(&text)
                .css_classes(["flat"])
                .build();
            let (page, object) = (Rc::downgrade(self), object.clone());
            button.connect_clicked(move |button| {
                if let Some(popover) = button
                    .ancestor(gtk::Popover::static_type())
                    .and_downcast::<gtk::Popover>()
                {
                    popover.popdown();
                }
                act(&page, &object, action, button);
            });
            column.append(&button);
        }
        popover
    }
}

fn act(page: &Weak<Page>, object: &glib::BoxedAnyObject, action: Action, button: &gtk::Button) {
    let Some(page) = page.upgrade() else { return };
    let Ok(entry) = object.try_borrow::<Entry>() else {
        return;
    };
    match action {
        Action::SystemMonitor => live::send(
            &page.proxy,
            ID,
            &page.root,
            "open_system_monitor",
            json!({}),
        ),
        // Copied here: the PID or path never goes to the service.
        Action::CopyPid => {
            if let Some(r) = entry.row() {
                button.clipboard().set_text(&r.pid.to_string());
            }
        }
        Action::CopyPath => {
            if let Some(path) = entry.row().and_then(|r| entry.listing.paths.get(&r.pid)) {
                button.clipboard().set_text(path);
            }
        }
        _ => page.ask(&entry, action),
    }
}

/// The children of an app group line, for the tree list.
fn children_of(item: &glib::Object) -> Option<gio::ListModel> {
    let object = item.downcast_ref::<glib::BoxedAnyObject>()?;
    let entry = object.try_borrow::<Entry>().ok()?;
    let Top::Group { children, .. } = &entry.top else {
        return None;
    };
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let objects: Vec<glib::BoxedAnyObject> = children
        .iter()
        .map(|&row| {
            glib::BoxedAnyObject::new(Entry {
                listing: entry.listing.clone(),
                marks: entry.marks.clone(),
                top: Top::Process { row, group: None },
            })
        })
        .collect();
    store.splice(0, 0, &objects);
    Some(store.upcast())
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();

    let top = adw::PreferencesGroup::builder()
        .title(gettext("Kill Process"))
        .build();
    let enabled = adw::SwitchRow::builder()
        .name("kill-process-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind(KEY_ENABLED, &enabled, "active").build();
    top.add(&enabled);
    shell.page.add(&top);

    let lines = Lines::new();
    let selection = gtk::SingleSelection::builder()
        .model(&lines.tree)
        .autoselect(false)
        .can_unselect(true)
        .build();
    let view = gtk::ColumnView::builder()
        .model(&selection)
        .show_row_separators(true)
        .reorderable(false)
        .build();
    view.append_column(&process_column());
    view.append_column(&text_column(
        &gettext("CPU"),
        Entry::cpu,
        Some(SortColumn::Cpu),
    ));
    view.append_column(&text_column(
        &gettext("Memory"),
        Entry::memory,
        Some(SortColumn::Memory),
    ));
    view.append_column(&text_column(
        &gettext("PID"),
        Entry::pid,
        Some(SortColumn::Pid),
    ));
    view.append_column(&text_column(&gettext("User"), Entry::user, None));

    let count = gtk::Label::builder()
        .css_classes(["dim-label"])
        .visible(false)
        .build();
    let list_group = adw::PreferencesGroup::builder()
        .name("kill-process-list")
        .title(gettext("Processes"))
        .header_suffix(&count)
        .sensitive(false)
        .build();
    let filter = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Filter by name or PID"))
        .margin_bottom(6)
        .build();
    filter.update_property(&[gtk::accessible::Property::Label(&gettext(
        "Filter by name or PID",
    ))]);
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&view)
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .min_content_height(260)
        .max_content_height(520)
        .propagate_natural_height(true)
        .build();
    let frame = gtk::Frame::builder().child(&scrolled).build();
    let more = gtk::Label::builder()
        .css_classes(["dim-label"])
        .xalign(0.0)
        .margin_top(6)
        .visible(false)
        .build();
    let empty = gtk::Label::builder()
        .label(gettext("No matching processes."))
        .css_classes(["dim-label"])
        .margin_top(6)
        .visible(false)
        .build();
    list_group.add(&filter);
    list_group.add(&frame);
    list_group.add(&more);
    list_group.add(&empty);
    shell.page.add(&list_group);

    let options = adw::PreferencesGroup::new();
    let grouped = adw::SwitchRow::builder()
        .name("kill-process-group")
        .title(gettext("Group related processes"))
        .build();
    settings.bind(KP_GROUP_RELATED, &grouped, "active").build();
    options.add(&grouped);
    let mine = adw::SwitchRow::builder()
        .name("kill-process-only-mine")
        .title(gettext("Only my processes"))
        .build();
    settings.bind(KP_ONLY_MINE, &mine, "active").build();
    options.add(&mine);
    let frozen = adw::ActionRow::builder()
        .name("kill-process-unresponsive-note")
        .title(gettext("Frozen windows"))
        .subtitle(gettext(
            "For a window that stops responding, GNOME itself offers to “Force Quit” it.",
        ))
        .build();
    options.add(&frozen);
    let others = adw::ActionRow::builder()
        .name("kill-process-others-note")
        .title(gettext("Other users' processes"))
        .subtitle(gettext(
            "Other users' and the system's processes are shown read-only. System services can be stopped through systemd's own authorization prompt; use System Monitor for the others.",
        ))
        .build();
    options.add(&others);
    shell.page.add(&options);

    let page = Rc::new(Page {
        proxy: proxy.clone(),
        settings: settings.clone(),
        root: shell.root.downgrade(),
        lines,
        view: view.downgrade(),
        list_group: list_group.downgrade(),
        count: count.downgrade(),
        more: more.downgrade(),
        empty: empty.downgrade(),
        filter: filter.downgrade(),
        data: RefCell::new(Data::default()),
    });
    view.append_column(&menu_column(&page));

    follow_sort(&view, &settings);
    let weak = Rc::downgrade(&page);
    settings.connect_changed(None, move |settings, key| {
        let Some(page) = weak.upgrade() else { return };
        match key {
            KP_SORT_COLUMN => {
                if let Some(view) = page.view.upgrade() {
                    show_sort(&view, SortColumn::parse(&settings.string(KP_SORT_COLUMN)));
                }
                page.show_rows();
            }
            KP_GROUP_RELATED => page.show_rows(),
            _ => {}
        }
    });

    let weak = Rc::downgrade(&page);
    filter.connect_search_changed(move |_| {
        if let Some(page) = weak.upgrade() {
            page.show_rows();
        }
    });
    // The page lists on open and every 3 s only while it is seen in the
    // focused window (§8.2, §17.1).
    let on_map = page.clone();
    shell.root.connect_map(move |_| on_map.list());
    let weak = Rc::downgrade(&page);
    columns::poll_while_visible(&shell.root, POLL, move || {
        if let Some(page) = weak.upgrade() {
            page.poll();
        }
    });

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let owner: gtk::Widget = shell.root.clone().upcast();
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        page.on_state(&state);
    });
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(pid: u32, ppid: u32, name: &str) -> Row {
        Row {
            pid,
            start: u64::from(pid) * 10,
            ppid,
            uid: 1000,
            user: "me".into(),
            name: name.into(),
            cpu: Some(1.0),
            rss: Some(1000),
            app_key: format!("exe:{name}"),
            app_name: name.into(),
            own: true,
            ubikit: false,
            protected: false,
            warn: None,
            service: None,
        }
    }

    fn in_app(mut r: Row, key: &str) -> Row {
        r.app_key = key.into();
        r
    }

    fn group(key: &str, name: &str, rows: &[&Row]) -> Group {
        Group {
            key: key.into(),
            name: name.into(),
            cpu: rows.iter().filter_map(|r| r.cpu).sum(),
            rss: rows.iter().filter_map(|r| r.rss).sum(),
            count: rows.len() as u32,
            pids: rows.iter().map(|r| r.pid).collect(),
            desktop: true,
            scopes: 1,
        }
    }

    fn listing(rows: Vec<Row>, groups: Vec<Group>) -> Listing {
        Listing {
            rev: 4,
            measured: true,
            truncated: 0,
            rows,
            groups,
            paths: HashMap::from([(10, "/usr/bin/editor".to_string())]),
        }
    }

    fn marks() -> Marks {
        Marks {
            system_monitor: true,
            ..Marks::default()
        }
    }

    #[test]
    fn confirm_texts_match_the_table() {
        let editor = json!(row(10, 1, "editor"));
        let check =
            |action: &str, row: &Value, group: Option<&Value>, heading: &str, body: &str| {
                let spec = confirm_for(action, row, group);
                assert_eq!(spec.heading, heading, "{action}");
                assert_eq!(spec.body, body, "{action}");
                assert!(spec.destructive, "{action}");
                assert!(spec.details.is_none() && spec.second.is_none(), "{action}");
            };
        check(
            "kill",
            &editor,
            None,
            "Kill “editor”?",
            "Unsaved changes may be lost. If the process does not close within 5 seconds, it is force killed.",
        );
        check(
            "force_kill",
            &editor,
            None,
            "Force kill “editor”?",
            "The process gets no chance to close itself; unsaved changes are lost.",
        );
        let three = json!({"count": 3});
        check(
            "kill_name",
            &editor,
            Some(&three),
            "Kill all “editor” processes?",
            "3 processes will be killed.",
        );
        check(
            "kill_tree",
            &editor,
            Some(&three),
            "Kill editor and all its child processes?",
            "3 processes will be killed.",
        );
        let app = json!({"key": "app:org.example.Editor", "name": "Text Editor", "count": 4});
        check(
            "kill_app",
            &app,
            Some(&app),
            "Quit “Text Editor” completely?",
            "This app's 4 processes (all its windows and tabs) will close.",
        );
        check(
            "restart",
            &app,
            Some(&app),
            "Restart “Text Editor”?",
            "The app is closed and opened again; unsaved changes may be lost.",
        );
        let mut cups = json!(row(30, 1, "cupsd"));
        cups["own"] = json!(false);
        cups["service"] = json!("cups.service");
        check(
            "stop_service",
            &cups,
            None,
            "Stop the “cups.service” service?",
            "Stopping the service may also affect programs that depend on it. Your administrator password may be asked.",
        );
        // The row's warning (a daemon sentence) closes the body of the
        // actions that signal it.
        let mut pipewire = json!(row(40, 1, "pipewire"));
        pipewire["warn"] = json!("Sound stops for a few seconds.");
        assert_eq!(
            confirm_for("kill", &pipewire, None).body,
            "Unsaved changes may be lost. If the process does not close within 5 seconds, it is force killed. Sound stops for a few seconds."
        );
        assert_eq!(
            confirm_for("force_kill", &pipewire, None).body,
            "The process gets no chance to close itself; unsaved changes are lost. Sound stops for a few seconds."
        );
        assert_eq!(
            confirm_for("kill_tree", &pipewire, Some(&json!({"count": 1}))).body,
            "1 process will be killed. Sound stops for a few seconds."
        );
        // One process of an app.
        let one = json!({"name": "Clock", "count": 1});
        assert_eq!(
            confirm_for("kill_app", &one, Some(&one)).body,
            "This app's 1 process (all its windows and tabs) will close."
        );
    }

    #[test]
    fn own_rows_offer_kills_and_copies() {
        use Action::*;
        let l = listing(vec![row(10, 1, "editor"), row(11, 1, "shell")], vec![]);
        assert_eq!(
            row_actions(&l, &marks(), 0, None),
            [Kill, ForceKill, CopyPid, CopyPath]
        );
        // No exe path known: no Copy Path.
        assert_eq!(
            row_actions(&l, &marks(), 1, None),
            [Kill, ForceKill, CopyPid]
        );
    }

    #[test]
    fn kill_all_needs_two_of_the_name_and_no_ubikit_window() {
        use Action::*;
        let mut pad = row(12, 1, "editor");
        pad.ubikit = true;
        let l = listing(
            vec![row(10, 1, "editor"), row(11, 1, "editor"), pad],
            vec![],
        );
        assert_eq!(
            row_actions(&l, &marks(), 1, None),
            [Kill, ForceKill, KillName, CopyPid]
        );
        // A Ubikit window quits on its own Kill, without a confirmation.
        assert_eq!(row_actions(&l, &marks(), 2, None), [Kill, CopyPid]);
        let l = listing(vec![row(10, 1, "editor"), row(11, 1, "shell")], vec![]);
        assert!(!row_actions(&l, &marks(), 0, None).contains(&KillName));
    }

    #[test]
    fn a_tree_needs_children_and_no_protected_foreign_or_ubikit_member() {
        use Action::*;
        let shell = row(20, 1, "bash");
        let child = row(21, 20, "make");
        let grandchild = row(22, 21, "cc");
        let l = listing(
            vec![shell.clone(), child.clone(), grandchild.clone()],
            vec![],
        );
        assert_eq!(
            row_actions(&l, &marks(), 0, None),
            [Kill, ForceKill, KillTree, CopyPid]
        );
        assert_eq!(tree_of(&l, &marks(), 0).len(), 3);
        // A leaf has no tree.
        assert!(!row_actions(&l, &marks(), 2, None).contains(&KillTree));
        for spoil in ["protected", "foreign", "ubikit"] {
            let mut bad = grandchild.clone();
            match spoil {
                "protected" => bad.protected = true,
                "foreign" => bad.own = false,
                _ => bad.ubikit = true,
            }
            let l = listing(vec![shell.clone(), child.clone(), bad], vec![]);
            assert!(
                !row_actions(&l, &marks(), 0, None).contains(&KillTree),
                "{spoil}"
            );
        }
    }

    #[test]
    fn protected_failed_and_foreign_rows_are_read_only() {
        use Action::*;
        let mut shell = row(5, 1, "gnome-shell");
        shell.protected = true;
        let mut cups = row(30, 1, "cupsd");
        cups.own = false;
        cups.uid = 0;
        cups.service = Some("cups.service".into());
        let mut dbus = cups.clone();
        dbus.pid = 31;
        dbus.service = Some("dbus.service".into());
        let mut root = cups.clone();
        root.pid = 32;
        root.service = None;
        let l = listing(vec![shell, cups, dbus, root, row(10, 1, "editor")], vec![]);
        assert_eq!(row_actions(&l, &marks(), 0, None), [CopyPid]);
        assert_eq!(
            row_actions(&l, &marks(), 1, None),
            [StopService, SystemMonitor, CopyPid]
        );
        // A protected unit is never offered.
        assert_eq!(row_actions(&l, &marks(), 2, None), [SystemMonitor, CopyPid]);
        // Without System Monitor (D19) only the copy is left.
        let no_monitor = Marks {
            system_monitor: false,
            ..Marks::default()
        };
        assert_eq!(row_actions(&l, &no_monitor, 3, None), [CopyPid]);
        // A process the last result could not kill is read-only.
        let failed = Marks {
            system_monitor: true,
            failed: HashMap::from([(10, "Could not stop the process.".to_string())]),
            ..Marks::default()
        };
        assert_eq!(row_actions(&l, &failed, 4, None), [CopyPid, CopyPath]);
    }

    #[test]
    fn app_actions_need_scopes_and_own_rows() {
        use Action::*;
        let a = in_app(row(10, 1, "editor"), "app:org.example.Editor");
        let b = in_app(row(11, 10, "editor-helper"), "app:org.example.Editor");
        let mut g = group("app:org.example.Editor", "Text Editor", &[&a, &b]);
        let l = listing(vec![a.clone(), b.clone()], vec![g.clone()]);
        assert_eq!(group_actions(&l, &marks(), 0), [KillApp, Restart]);
        // In a flat list a row carries its app's actions.
        assert_eq!(
            row_actions(&l, &marks(), 0, Some(0)),
            [Kill, ForceKill, KillTree, KillApp, Restart, CopyPid, CopyPath]
        );
        g.desktop = false;
        let l = listing(vec![a.clone(), b.clone()], vec![g.clone()]);
        assert_eq!(group_actions(&l, &marks(), 0), [KillApp]);
        g.scopes = 0;
        let l = listing(vec![a.clone(), b.clone()], vec![g.clone()]);
        assert!(group_actions(&l, &marks(), 0).is_empty());
        g.scopes = 1;
        g.desktop = true;
        for spoil in ["protected", "foreign", "ubikit"] {
            let mut bad = b.clone();
            match spoil {
                "protected" => bad.protected = true,
                "foreign" => bad.own = false,
                _ => bad.ubikit = true,
            }
            let l = listing(vec![a.clone(), bad], vec![g.clone()]);
            assert!(group_actions(&l, &marks(), 0).is_empty(), "{spoil}");
        }
    }

    fn pids(l: &Listing, tops: &[Top]) -> Vec<String> {
        tops.iter()
            .map(|t| match t {
                Top::Group { group, children } => format!(
                    "{}[{}]",
                    l.groups[*group].name,
                    children
                        .iter()
                        .map(|&c| l.rows[c].pid.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                ),
                Top::Process { row, .. } => l.rows[*row].pid.to_string(),
            })
            .collect()
    }

    fn sample() -> Listing {
        let mut a = in_app(row(10, 1, "firefox"), "app:org.mozilla.firefox");
        a.cpu = Some(2.0);
        let mut b = in_app(row(11, 10, "Isolated Web Co"), "app:org.mozilla.firefox");
        b.cpu = Some(3.0);
        let mut c = row(20, 1, "bash");
        c.cpu = Some(4.0);
        let mut d = row(30, 1, "cupsd");
        d.cpu = Some(0.5);
        let g = group("app:org.mozilla.firefox", "Firefox", &[&a, &b]);
        listing(vec![a, b, c, d], vec![g])
    }

    #[test]
    fn groups_sort_by_their_totals_and_rows_inside() {
        let l = sample();
        let none = HashSet::new();
        let tops = top_entries(&l, true, SortColumn::Cpu, "", &none);
        assert_eq!(pids(&l, &tops), ["Firefox[11,10]", "20", "30"]);
        let tops = top_entries(&l, true, SortColumn::Name, "", &none);
        assert_eq!(pids(&l, &tops), ["20", "30", "Firefox[10,11]"]);
        let tops = top_entries(&l, true, SortColumn::Pid, "", &none);
        assert_eq!(pids(&l, &tops), ["30", "20", "Firefox[11,10]"]);
        // Flat: every row on its own, still knowing its app group.
        let tops = top_entries(&l, false, SortColumn::Cpu, "", &none);
        assert_eq!(pids(&l, &tops), ["20", "11", "10", "30"]);
        assert!(matches!(tops[1], Top::Process { group: Some(0), .. }));
        assert!(matches!(tops[0], Top::Process { group: None, .. }));
    }

    #[test]
    fn the_filter_finds_rows_and_app_names() {
        let l = sample();
        let none = HashSet::new();
        let shown = |q: &str| pids(&l, &top_entries(&l, true, SortColumn::Cpu, q, &none));
        assert_eq!(shown("isolated"), ["Firefox[11]"]);
        assert_eq!(shown("FIREfox"), ["Firefox[11,10]"], "the app's name");
        assert_eq!(shown("20"), ["20"], "an exact PID");
        assert_eq!(shown("2"), Vec::<String>::new());
        assert_eq!(shown("zzz"), Vec::<String>::new());
        // Rows dropped after a kill are left out, and an empty group too.
        let gone = HashSet::from([
            Identity {
                pid: 10,
                start: 100,
            },
            Identity {
                pid: 11,
                start: 110,
            },
        ]);
        let tops = top_entries(&l, true, SortColumn::Cpu, "", &gone);
        assert_eq!(pids(&l, &tops), ["20", "30"]);
        // An old identity (a reused pid) hides nothing.
        let old = HashSet::from([Identity { pid: 20, start: 1 }]);
        assert_eq!(top_entries(&l, true, SortColumn::Cpu, "", &old).len(), 3);
    }

    #[test]
    fn cpu_reads_measuring_until_measured() {
        assert_eq!(cpu_text(None, false, "{}%", '.'), "Measuring…");
        assert_eq!(cpu_text(Some(0.0), false, "{}%", '.'), "Measuring…");
        assert_eq!(cpu_text(Some(12.25), true, "{}%", '.'), "12.2%");
        assert_eq!(cpu_text(Some(3.0), true, "%{}", ','), "%3,0");
    }

    #[test]
    fn the_list_reply_is_read_row_by_row() {
        let reply = json!({
            "rev": 7, "measured": true, "count": 5002, "truncated": 2,
            "rows": [json!(row(10, 1, "editor")), {"pid": "broken"}],
            "groups": [json!(group("app:x", "X", &[]))],
            "paths": {"10": "/usr/bin/editor", "x": "/nope"},
        });
        let l = Listing::parse(&reply).unwrap();
        assert_eq!((l.rev, l.measured, l.truncated), (7, true, 2));
        assert_eq!(l.rows.len(), 1, "a broken row is dropped, not the list");
        assert_eq!(l.groups.len(), 1);
        assert_eq!(
            l.paths.get(&10).map(String::as_str),
            Some("/usr/bin/editor")
        );
        assert_eq!(l.paths.len(), 1);
        assert!(Listing::parse(&json!({"rows": []})).is_none(), "no rev");
    }

    #[test]
    fn the_sort_column_has_one_direction() {
        assert_eq!(sort_order(SortColumn::Name), gtk::SortType::Ascending);
        for c in [SortColumn::Cpu, SortColumn::Memory, SortColumn::Pid] {
            assert_eq!(sort_order(c), gtk::SortType::Descending);
        }
    }

    #[test]
    fn hidden_and_failed_rows_leave_kill_all_and_trees() {
        use Action::*;
        let l = listing(vec![row(10, 1, "editor"), row(11, 1, "editor")], vec![]);
        let hidden = Marks {
            hidden: HashSet::from([Identity {
                pid: 11,
                start: 110,
            }]),
            ..marks()
        };
        assert!(!row_actions(&l, &hidden, 0, None).contains(&KillName));
        assert_eq!(same_name_of(&l, &hidden, "editor").len(), 1);
        let failed = Marks {
            failed: HashMap::from([(11, String::new())]),
            ..marks()
        };
        assert!(!row_actions(&l, &failed, 0, None).contains(&KillName));
        assert_eq!(same_name_of(&l, &marks(), "editor").len(), 2);

        let l = listing(
            vec![row(20, 1, "bash"), row(21, 20, "make"), row(22, 21, "cc")],
            vec![],
        );
        // A hidden child cuts the tree there.
        let hidden = Marks {
            hidden: HashSet::from([Identity {
                pid: 21,
                start: 210,
            }]),
            ..marks()
        };
        assert_eq!(tree_of(&l, &hidden, 0), [0]);
        assert!(!row_actions(&l, &hidden, 0, None).contains(&KillTree));
        // A failed leaf is left out of the tree and its count.
        let failed = Marks {
            failed: HashMap::from([(22, String::new())]),
            ..marks()
        };
        assert_eq!(tree_of(&l, &failed, 0), [1, 0]);
        assert!(row_actions(&l, &failed, 0, None).contains(&KillTree));
    }

    #[test]
    fn a_failed_member_closes_the_app_actions() {
        let a = in_app(row(10, 1, "editor"), "app:org.example.Editor");
        let b = in_app(row(11, 10, "editor-helper"), "app:org.example.Editor");
        let g = group("app:org.example.Editor", "Text Editor", &[&a, &b]);
        let l = listing(vec![a, b], vec![g]);
        let failed = Marks {
            failed: HashMap::from([(11, String::new())]),
            ..marks()
        };
        assert!(group_actions(&l, &failed, 0).is_empty());
        assert!(!group_actions(&l, &marks(), 0).is_empty());
    }

    #[test]
    fn protected_foreign_rows_offer_only_the_copy() {
        let mut daemon = row(40, 1, "cupsd");
        daemon.own = false;
        daemon.protected = true;
        daemon.service = Some("cups.service".into());
        let l = listing(vec![daemon], vec![]);
        assert_eq!(row_actions(&l, &marks(), 0, None), [Action::CopyPid]);
    }

    fn state(rev: u64, busy: bool, last: Value) -> Value {
        json!({"status": "running", "rev": rev, "busy": busy, "last": last,
               "env": {"system_monitor": true}})
    }

    fn reply(rev: u64) -> Listing {
        Listing {
            rev,
            ..listing(vec![row(10, 1, "editor")], vec![])
        }
    }

    #[test]
    fn it_lists_once_per_new_rev_and_never_while_a_list_runs() {
        let mut d = Data::default();
        let fx = d.on_state(&state(0, false, Value::Null));
        assert!(fx.relist, "the service runs: list");
        assert!(d.begin_list());
        assert!(!d.begin_list(), "one list at a time");
        assert!(!d.on_state(&state(0, false, Value::Null)).relist);
        assert!(!d.end_list(Some(reply(0))));
        assert!(
            !d.on_state(&state(0, false, Value::Null)).relist,
            "same rev"
        );
        assert!(
            d.on_state(&state(1, false, Value::Null)).relist,
            "a new rev"
        );
        assert!(d.begin_list());
        assert!(!d.on_state(&state(1, true, Value::Null)).relist);
        assert!(
            !d.on_state(&state(2, false, Value::Null)).relist,
            "a list runs"
        );
        assert!(
            d.end_list(Some(reply(1))),
            "rev 2 came meanwhile: once more"
        );
        assert!(d.begin_list());
        assert!(!d.end_list(Some(reply(2))));
        // A failed list keeps the good one and does not loop.
        assert!(d.begin_list());
        assert!(!d.end_list(None));
        assert_eq!(d.listing.as_ref().map(|l| l.rev), Some(2));
        // Stopped: no list.
        let stopped = json!({"status": "stopped", "rev": 3});
        assert!(!d.on_state(&stopped).relist);
        assert!(!d.begin_list());
    }

    #[test]
    fn a_refusal_frees_the_key_and_lists_again() {
        let mut d = Data::default();
        d.on_state(&state(0, false, Value::Null));
        assert!(d.claim("kill:10:100"));
        assert!(!d.claim("kill:10:100"), "already in progress");
        assert!(d.in_flight("kill:10:100"));
        assert!(d.refused("kill:10:100"), "list again");
        assert!(!d.in_flight("kill:10:100"));
        assert!(d.claim("kill:10:100"));
    }

    fn id(pid: u32) -> Identity {
        Identity {
            pid,
            start: u64::from(pid) * 10,
        }
    }

    #[test]
    fn rows_hide_until_their_result_and_failed_ones_stay() {
        let mut d = Data::default();
        d.on_state(&state(0, false, Value::Null));
        // Accepted while the service works on it: out of the list.
        assert!(d.claim("name:editor"));
        assert!(d.accepted("name:editor", "kill_name", vec![id(10), id(11)], true, 0));
        assert!(d.claim("app:app:x"));
        assert!(d.accepted("app:app:x", "restart", vec![id(20)], true, 0));
        assert_eq!(d.hidden(), HashSet::from([id(10), id(11), id(20)]));
        assert!(d.in_flight("name:editor"));
        // Another kind's result settles nothing of these.
        let fx = d.on_state(&state(
            1,
            true,
            json!({"action": "kill", "done": 1, "at": 1.0}),
        ));
        assert!(!fx.reshow && !fx.failure);
        assert_eq!(d.hidden().len(), 3);
        // Its own result: back, while the restart still runs; one process
        // could not be killed and shows, read-only.
        let last = json!({"action": "kill_name", "done": 1, "gone": 0,
                          "failed": [{"pid": 11, "reason": "Could not stop the process."}],
                          "at": 2.0});
        let fx = d.on_state(&state(2, true, last));
        assert!(fx.reshow && fx.failure);
        assert_eq!(d.hidden(), HashSet::from([id(20)]));
        assert!(!d.in_flight("name:editor"));
        assert!(d.in_flight("app:app:x"));
        assert_eq!(
            d.failed.get(&11).map(String::as_str),
            Some("Could not stop the process.")
        );
        // A failed process is never hidden, even by a pending action.
        assert!(d.claim("kill:11:110"));
        d.accepted("kill:11:110", "kill", vec![id(11)], true, 0);
        assert!(!d.hidden().contains(&id(11)));
    }

    #[test]
    fn hidden_rows_come_back_after_their_time_or_when_nothing_runs() {
        let mut d = Data::default();
        d.on_state(&state(0, false, Value::Null));
        d.claim("app:app:x");
        assert!(d.accepted("app:app:x", "restart", vec![id(20)], true, 1000));
        assert!(!d.expire(1000 + HIDE_MS - 1));
        assert_eq!(d.hidden().len(), 1);
        assert!(d.expire(1000 + HIDE_MS));
        assert!(d.hidden().is_empty() && !d.in_flight("app:app:x"));
        // Not busy any more: nothing waits.
        d.claim("kill:10:100");
        d.accepted("kill:10:100", "kill", vec![id(10)], true, 0);
        let fx = d.on_state(&state(1, false, Value::Null));
        assert!(fx.reshow && d.hidden().is_empty());
        // Done at once (the reply is not busy): nothing hides.
        d.claim("kill:10:100");
        assert!(!d.accepted("kill:10:100", "kill", vec![id(10)], false, 0));
        assert!(d.hidden().is_empty() && !d.in_flight("kill:10:100"));
    }

    #[test]
    fn the_first_result_seen_and_a_restart_mark_nothing() {
        let mut d = Data::default();
        let old = json!({"action": "kill", "failed": [{"pid": 7, "reason": "x"}], "at": 1.0});
        // A result from before the page opened is not shown.
        let fx = d.on_state(&state(0, false, old));
        assert!(!fx.failure && d.failed.is_empty());
        let new = json!({"action": "kill", "failed": [{"pid": 7, "reason": "x"}],
                         "message": "Force killed", "at": 2.0});
        let fx = d.on_state(&state(1, false, new));
        assert!(fx.failure);
        assert_eq!(fx.message.as_deref(), Some("Force killed"));
        assert!(d.failed.contains_key(&7));
        // The service went and came back: old pids mean nothing.
        d.on_state(&json!({"status": "error", "message": "gone"}));
        let fx = d.on_state(&state(0, false, Value::Null));
        assert!(fx.relist && fx.reshow);
        assert!(d.failed.is_empty());
    }

    /// The tree list and the sort headers under GTK. Needs a display and
    /// the compiled schemas, and GTK may be set up by one test thread only,
    /// so it runs alone:
    /// `GSETTINGS_SCHEMA_DIR=target/schemas cargo test -p ubikit-settings
    /// lines_and_sort_headers -- --ignored` under a headless display
    /// (gtk4-broadwayd) inside tests/tools/isolated-bus.sh.
    #[test]
    #[ignore = "needs a display; run alone (see the doc comment)"]
    fn lines_and_sort_headers_work_in_gtk() {
        gtk::init().expect("a display (see the doc comment)");
        let listing = Rc::new(sample());
        let marks = Rc::new(marks());
        let none = HashSet::new();
        let grouped = |l: &Listing| top_entries(l, true, SortColumn::Cpu, "", &none);
        let lines = Lines::new();
        let names = |lines: &Lines| {
            (0..lines.tree.n_items())
                .map(|i| {
                    let row = lines
                        .tree
                        .item(i)
                        .and_downcast::<gtk::TreeListRow>()
                        .unwrap();
                    let object = row.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
                    let entry = object.borrow::<Entry>();
                    format!("{}{}", "  ".repeat(row.depth() as usize), entry.name())
                })
                .collect::<Vec<_>>()
        };
        lines.fill(&listing, &marks, grouped(&listing));
        assert_eq!(names(&lines), ["Firefox", "bash", "cupsd"]);
        lines.tree.child_row(0).unwrap().set_expanded(true);
        let open = ["Firefox", "  Isolated Web Co", "  firefox", "bash", "cupsd"];
        assert_eq!(names(&lines), open);
        // Child lines carry no app actions of their own (the group has them).
        let child = lines
            .tree
            .item(1)
            .and_downcast::<gtk::TreeListRow>()
            .unwrap();
        let child = child.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
        assert!(matches!(
            child.borrow::<Entry>().top,
            Top::Process { group: None, .. }
        ));
        // A new list keeps the opened group open.
        let again = Rc::new(sample());
        lines.fill(&again, &marks, grouped(&again));
        assert_eq!(names(&lines), open);
        // Gone and back: it comes back closed.
        lines.fill(
            &again,
            &marks,
            top_entries(&again, true, SortColumn::Cpu, "bash", &none),
        );
        assert_eq!(names(&lines), ["bash"]);
        lines.fill(&again, &marks, grouped(&again));
        assert_eq!(names(&lines), ["Firefox", "bash", "cupsd"]);

        // The sort headers write `sort-column`, always in the column's own
        // direction.
        let schema = gio::SettingsSchemaSource::default()
            .and_then(|s| s.lookup(&schema_id(ID), true))
            .expect("GSETTINGS_SCHEMA_DIR with the compiled schemas");
        let backend = gio::memory_settings_backend_new();
        let settings = gio::Settings::new_full(&schema, Some(&backend), None);
        let view = gtk::ColumnView::new(None::<gtk::NoSelection>);
        view.append_column(&process_column());
        let cpu = text_column("CPU", Entry::cpu, Some(SortColumn::Cpu));
        let memory = text_column("Memory", Entry::memory, Some(SortColumn::Memory));
        view.append_column(&cpu);
        view.append_column(&memory);
        view.append_column(&text_column("User", Entry::user, None));
        follow_sort(&view, &settings);
        let sorter = view
            .sorter()
            .and_downcast::<gtk::ColumnViewSorter>()
            .unwrap();
        let primary = || {
            (
                sorter
                    .primary_sort_column()
                    .and_then(|c| c.id())
                    .map(|s| s.to_string()),
                sorter.primary_sort_order(),
            )
        };
        assert_eq!(primary(), (Some("cpu".into()), gtk::SortType::Descending));
        view.sort_by_column(Some(&memory), gtk::SortType::Ascending);
        assert_eq!(
            primary(),
            (Some("memory".into()), gtk::SortType::Descending)
        );
        assert_eq!(settings.string(KP_SORT_COLUMN), "memory");
        let name = view
            .columns()
            .item(0)
            .and_downcast::<gtk::ColumnViewColumn>()
            .unwrap();
        view.sort_by_column(Some(&name), gtk::SortType::Descending);
        assert_eq!(primary(), (Some("name".into()), gtk::SortType::Ascending));
        assert_eq!(settings.string(KP_SORT_COLUMN), "name");
        // A change of the key shows in the header.
        settings.set_string(KP_SORT_COLUMN, "pid").unwrap();
        show_sort(&view, SortColumn::Pid);
        assert_eq!(
            primary(),
            (Some("name".into()), gtk::SortType::Ascending),
            "no PID column here"
        );
        show_sort(&view, SortColumn::Cpu);
        assert_eq!(primary(), (Some("cpu".into()), gtk::SortType::Descending));
    }
}
