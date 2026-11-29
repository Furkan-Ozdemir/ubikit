// SPDX-License-Identifier: GPL-3.0-or-later
//! Port Manager settings (spec §7, §17.2): the listening ports, their
//! process or user, and what can be done to each.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::net::IpAddr;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::procs_list;
use ubikit_core::settings::{APP_MGMT_SHOW_IN_PANEL, KEY_ENABLED, PM_SHOW_UDP};
use ubikit_core::sockets;

use crate::app_mgmt::columns;
use crate::app_mgmt::confirm::{self, ConfirmSpec};
use crate::client::UbikitProxy;
use crate::i18n::{fill, fill_n};
use crate::live;
use crate::schemas;

const ID: &str = "port_manager";

/// A row of a `list` reply with the `rev` that list was shown under: an
/// action on the row sends that `rev` (spec §15.2, D17).
struct Listed {
    rev: u64,
    row: Value,
}

/// What the row menu offers (spec §7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Kill,
    ForceKill,
    StopService,
    SystemMonitor,
    CopyPort,
    CopyPid,
    CopyAddress,
    OpenBrowser,
}

/// The menu of `row`: only the user's own processes can be killed; other
/// users' rows are read-only apart from stopping their systemd service
/// when the daemon says it can be (`stoppable`) and System Monitor, when
/// it is installed (D19).
fn row_actions(row: &Value, system_monitor: bool) -> Vec<Action> {
    let own = row["own"] == true;
    let mut out = Vec::new();
    if own && row["pid"].is_u64() && row["start"].is_u64() {
        out.extend([Action::Kill, Action::ForceKill]);
    }
    if !own && row["unit"].is_string() && row["stoppable"] == true {
        out.push(Action::StopService);
    }
    if !own && system_monitor {
        out.push(Action::SystemMonitor);
    }
    out.push(Action::CopyPort);
    if row["pid"].is_u64() {
        out.push(Action::CopyPid);
    }
    out.push(Action::CopyAddress);
    if is_tcp(row) {
        out.push(Action::OpenBrowser);
    }
    out
}

fn is_tcp(row: &Value) -> bool {
    matches!(row["proto"].as_str(), Some("tcp" | "tcp6"))
}

fn port_of(row: &Value) -> Option<u16> {
    row["port"].as_u64().and_then(|p| u16::try_from(p).ok())
}

fn pid_of(row: &Value) -> Option<u32> {
    row["pid"].as_u64().and_then(|p| u32::try_from(p).ok())
}

/// Whether `row` passes the filter: an empty query passes all; digits are
/// a port (exact or prefix) or an exact PID; other text is a substring of
/// the process name, or of the user name on rows without a process. The
/// PID and name rule is the Kill Process list's (`procs_list::filter`).
pub fn port_matches(row: &Value, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let digits = q.bytes().all(|b| b.is_ascii_digit());
    if digits && port_of(row).is_some_and(|p| p.to_string().starts_with(q)) {
        return true;
    }
    let pid = pid_of(row);
    if digits && pid.is_none() {
        return false;
    }
    let name = row["name"]
        .as_str()
        .or(row["user"].as_str())
        .unwrap_or_default();
    let probe = procs_list::Row {
        pid: pid.unwrap_or_default(),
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
    !procs_list::filter(std::slice::from_ref(&probe), q).is_empty()
}

/// `address:port`, IPv6 in brackets.
fn address_port(row: &Value) -> String {
    let (address, port) = (
        row["address"].as_str().unwrap_or_default(),
        port_of(row).unwrap_or_default(),
    );
    match address.parse::<IpAddr>() {
        Ok(ip) => sockets::display(&ip, port),
        Err(_) => format!("{address}:{port}"),
    }
}

/// The page in a browser; an any-address port is opened on loopback.
fn browser_uri(row: &Value) -> String {
    let (address, port) = (
        row["address"].as_str().unwrap_or_default(),
        port_of(row).unwrap_or_default(),
    );
    match address.parse::<IpAddr>() {
        Ok(ip) => format!("http://{}/", sockets::browser_url(&ip, port)),
        Err(_) => format!("http://{address}:{port}/"),
    }
}

// ---- columns ------------------------------------------------------------

fn port_text(l: &Listed) -> String {
    port_of(&l.row).map(|p| p.to_string()).unwrap_or_default()
}

fn proto_text(l: &Listed) -> String {
    l.row["proto"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_uppercase()
}

/// The process; for other users' ports the user, and the socket unit.
fn who_text(l: &Listed) -> String {
    let user = l.row["user"].as_str().unwrap_or_default();
    match (l.row["name"].as_str(), l.row["unit"].as_str()) {
        (Some(name), _) => name.to_string(),
        (None, Some(unit)) => format!("{user} · {unit}"),
        (None, None) => user.to_string(),
    }
}

fn pid_text(l: &Listed) -> String {
    pid_of(&l.row).map(|p| p.to_string()).unwrap_or_default()
}

fn by_port(a: &Listed, b: &Listed) -> Ordering {
    port_of(&a.row).cmp(&port_of(&b.row))
}

fn by_who(a: &Listed, b: &Listed) -> Ordering {
    who_text(a).to_lowercase().cmp(&who_text(b).to_lowercase())
}

/// No PID last.
fn by_pid(a: &Listed, b: &Listed) -> Ordering {
    match (pid_of(&a.row), pid_of(&b.row)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (a, b) => a.is_none().cmp(&b.is_none()),
    }
}

/// The `Listed` a list item shows.
fn listed_of(item: &gtk::ListItem) -> Option<glib::BoxedAnyObject> {
    item.item().and_downcast::<glib::BoxedAnyObject>()
}

/// The address with the "All interfaces" badge.
fn address_column() -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let address = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        address.set_use_markup(false);
        let badge = gtk::Label::builder()
            .label(gettext("All interfaces"))
            .tooltip_text(gettext(
                "Listening on every network interface, so other devices on the network may be able to connect.",
            ))
            .css_classes(["caption", "accent"])
            .visible(false)
            .build();
        let cell = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        cell.append(&address);
        cell.append(&badge);
        item.set_child(Some(&cell));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(listed), Some(cell)) = (listed_of(item), item.child()) else {
            return;
        };
        let Ok(listed) = listed.try_borrow::<Listed>() else {
            return;
        };
        let (Some(address), Some(badge)) = (
            cell.first_child().and_downcast::<gtk::Label>(),
            cell.last_child(),
        ) else {
            return;
        };
        address.set_text(listed.row["address"].as_str().unwrap_or_default());
        badge.set_visible(listed.row["all_interfaces"] == true);
    });
    let column = gtk::ColumnViewColumn::new(Some(&gettext("Address")), Some(factory));
    column.set_resizable(true);
    column
}

/// A menu button per row; its popover is made for the row when opened.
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
            let Some(listed) = listed_of(&item) else {
                return;
            };
            let popover = page.menu(&listed);
            button.set_popover(Some(&popover));
        });
        item.set_child(Some(&button));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        // A recycled row makes its menu anew for its new port.
        if let Some(button) = item.child().and_downcast::<gtk::MenuButton>() {
            button.set_popover(None::<&gtk::Popover>);
        }
    });
    gtk::ColumnViewColumn::new(None, Some(factory))
}

// ---- the page -----------------------------------------------------------

#[derive(Default)]
struct Data {
    /// The last `list` reply's rows and `rev`; kept when a list fails.
    rows: Vec<Value>,
    rev: Option<u64>,
    listing: bool,
    /// Another list was asked for while one was running.
    again: bool,
    running: bool,
    system_monitor: bool,
    /// Kills (`kill:<pid>:<start>`) and stops (`unit:<id>`) sent and not
    /// yet finished; cleared once the service is no longer busy.
    in_flight: HashSet<String>,
    /// The `last` result seen, so only new ones are shown.
    last: Option<Value>,
}

struct Page {
    proxy: UbikitProxy<'static>,
    root: glib::WeakRef<adw::ToastOverlay>,
    store: gio::ListStore,
    list_group: glib::WeakRef<adw::PreferencesGroup>,
    count: glib::WeakRef<gtk::Label>,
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

    /// Asks for the list (on open, "Refresh" and every new `rev`).
    fn list(self: &Rc<Self>) {
        {
            let mut d = self.data.borrow_mut();
            if !d.running {
                return;
            }
            if d.listing {
                d.again = true;
                return;
            }
            d.listing = true;
        }
        let (page, proxy) = (Rc::downgrade(self), self.proxy.clone());
        glib::spawn_future_local(async move {
            let result = live::invoke(&proxy, ID, "list", json!({})).await;
            let Some(page) = page.upgrade() else { return };
            let again = {
                let mut d = page.data.borrow_mut();
                d.listing = false;
                std::mem::take(&mut d.again)
            };
            match result {
                Ok(reply) => {
                    {
                        let mut d = page.data.borrow_mut();
                        d.rows = reply["rows"].as_array().cloned().unwrap_or_default();
                        d.rev = reply["rev"].as_u64();
                    }
                    page.show_rows();
                }
                // A failed read keeps the good list (R§6).
                Err(e) => page.toast(&e),
            }
            if again {
                page.list();
            }
        });
    }

    /// Fills the table with the rows that pass the filter.
    fn show_rows(&self) {
        let query = self
            .filter
            .upgrade()
            .map(|f| f.text().to_string())
            .unwrap_or_default();
        let (objects, total, listed) = {
            let d = self.data.borrow();
            let rev = d.rev.unwrap_or_default();
            let objects: Vec<glib::BoxedAnyObject> = d
                .rows
                .iter()
                .filter(|row| port_matches(row, &query))
                .map(|row| {
                    glib::BoxedAnyObject::new(Listed {
                        rev,
                        row: row.clone(),
                    })
                })
                .collect();
            (objects, d.rows.len(), d.rev.is_some())
        };
        self.store.splice(0, self.store.n_items(), &objects);
        if let Some(count) = self.count.upgrade() {
            count.set_visible(listed);
            let n = u32::try_from(total).unwrap_or(u32::MAX);
            count.set_text(&fill(
                &ngettext("{} open", "{} open", n),
                &[&total.to_string()],
            ));
        }
        if let Some(empty) = self.empty.upgrade() {
            empty.set_visible(listed && total == 0);
        }
    }

    fn on_state(self: &Rc<Self>, state: &Value) {
        let running = state["status"] == "running";
        let rev = state["rev"].as_u64();
        let relist = {
            let mut d = self.data.borrow_mut();
            let started = running && !d.running;
            d.running = running;
            d.system_monitor = state["env"]["system_monitor"] == true;
            if state["busy"] != true {
                d.in_flight.clear();
            }
            let last = state["last"].clone();
            // Only while the page is seen: a result that came while it was
            // hidden would show up long after its action.
            if !last.is_null()
                && d.last.is_some()
                && d.last.as_ref() != Some(&last)
                && self.mapped()
            {
                if let Some(message) = last["message"].as_str() {
                    self.toast(message);
                }
            }
            if !last.is_null() || d.last.is_none() {
                d.last = Some(last);
            }
            // A new rev makes the shown rows stale: list again, but only
            // while the page is seen (it lists on `map` anyway).
            running && (started || (d.rev.is_some() && rev != d.rev))
        };
        if let Some(group) = self.list_group.upgrade() {
            group.set_sensitive(running);
        }
        if relist && self.mapped() {
            self.list();
        }
    }

    /// Records `key` as sent; `false` (and the message) when it already is.
    fn claim(&self, key: &str) -> bool {
        let claimed = self.data.borrow_mut().in_flight.insert(key.to_string());
        if !claimed {
            self.toast(&gettext("This is already in progress."));
        }
        claimed
    }

    fn in_flight(&self, key: &str) -> bool {
        let busy = self.data.borrow().in_flight.contains(key);
        if busy {
            self.toast(&gettext("This is already in progress."));
        }
        busy
    }

    /// Sends a confirmed kill or stop. A refusal (an old `rev`, a port that
    /// moved, one already in progress) is shown and the list is renewed.
    fn run(self: &Rc<Self>, action: &'static str, key: String, args: Value) {
        if !self.claim(&key) {
            return;
        }
        let (page, proxy) = (Rc::downgrade(self), self.proxy.clone());
        glib::spawn_future_local(async move {
            let result = live::invoke(&proxy, ID, action, args).await;
            let Some(page) = page.upgrade() else { return };
            if let Err(e) = result {
                page.data.borrow_mut().in_flight.remove(&key);
                page.toast(&e);
                page.list();
            }
        });
    }

    fn confirm_kill(self: &Rc<Self>, listed: &Listed, force: bool) {
        let row = &listed.row;
        let (Some(pid), Some(start), Some(inode), Some(port), Some(root)) = (
            pid_of(row),
            row["start"].as_u64(),
            row["inode"].as_u64(),
            port_of(row),
            self.root.upgrade(),
        ) else {
            return;
        };
        let key = format!("kill:{pid}:{start}");
        if self.in_flight(&key) {
            return;
        }
        let spec = ConfirmSpec {
            heading: fill(
                &gettext("Terminate “{}”?"),
                &[row["name"].as_str().unwrap_or_default()],
            ),
            body: fill_n(
                &gettext("This closes port {1} by terminating PID {2}."),
                &[&port.to_string(), &pid.to_string()],
            ),
            details: None,
            cancel: gettext("Cancel"),
            accept: if force {
                gettext("Force Kill")
            } else {
                gettext("Kill")
            },
            destructive: true,
            second: None,
        };
        let args = json!({"rev": listed.rev, "pid": pid, "start": start, "inode": inode,
                          "signal": if force { "kill" } else { "term" }, "confirmed": true});
        let page = Rc::downgrade(self);
        confirm::show(&root, spec, move || {
            if let Some(page) = page.upgrade() {
                page.run("kill", key, args);
            }
        });
    }

    fn confirm_stop(self: &Rc<Self>, listed: &Listed) {
        let (Some(unit), Some(root)) = (listed.row["unit"].as_str(), self.root.upgrade()) else {
            return;
        };
        let key = format!("unit:{unit}");
        if self.in_flight(&key) {
            return;
        }
        let spec = ConfirmSpec {
            heading: fill(&gettext("Stop “{}”?"), &[unit]),
            body: gettext(
                "To close this port, the systemd service and its socket are stopped. Your administrator password may be asked.",
            ),
            details: None,
            cancel: gettext("Cancel"),
            accept: gettext("Stop service"),
            destructive: true,
            second: None,
        };
        let args = json!({"rev": listed.rev, "unit": unit, "confirmed": true});
        let page = Rc::downgrade(self);
        confirm::show(&root, spec, move || {
            if let Some(page) = page.upgrade() {
                page.run("stop_service", key, args);
            }
        });
    }

    /// The row menu of `object` (a `Listed`).
    fn menu(self: &Rc<Self>, object: &glib::BoxedAnyObject) -> gtk::Popover {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let popover = gtk::Popover::builder()
            .child(&column)
            .css_classes(["menu"])
            .build();
        let Ok(listed) = object.try_borrow::<Listed>() else {
            return popover;
        };
        let system_monitor = self.data.borrow().system_monitor;
        for action in row_actions(&listed.row, system_monitor) {
            let label = match action {
                Action::Kill => gettext("Kill"),
                Action::ForceKill => gettext("Force Kill"),
                Action::StopService => gettext("Stop service"),
                Action::SystemMonitor => gettext("Open in System Monitor"),
                Action::CopyPort => gettext("Copy port"),
                Action::CopyPid => gettext("Copy PID"),
                Action::CopyAddress => gettext("Copy address"),
                Action::OpenBrowser => gettext("Open in browser"),
            };
            let text = gtk::Label::builder().label(label).xalign(0.0).build();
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
    let Ok(listed) = object.try_borrow::<Listed>() else {
        return;
    };
    let row = &listed.row;
    match action {
        Action::Kill => page.confirm_kill(&listed, false),
        Action::ForceKill => page.confirm_kill(&listed, true),
        Action::StopService => page.confirm_stop(&listed),
        Action::SystemMonitor => live::send(
            &page.proxy,
            ID,
            &page.root,
            "open_system_monitor",
            json!({}),
        ),
        // Copied here: the port, PID or address never goes to the service.
        Action::CopyPort => button.clipboard().set_text(&port_text(&listed)),
        Action::CopyPid => button.clipboard().set_text(&pid_text(&listed)),
        Action::CopyAddress => button.clipboard().set_text(&address_port(row)),
        Action::OpenBrowser => {
            let root = page.root.clone();
            ubikit_core::language::launch::open_uri(
                &browser_uri(row),
                &button.display().app_launch_context(),
                move |result| {
                    if let (Err(e), Some(root)) = (result, root.upgrade()) {
                        live::toast(&root, &e.to_string());
                    }
                },
            );
        }
    }
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();

    let top = adw::PreferencesGroup::builder()
        .title(gettext("Port Manager"))
        .build();
    let enabled = adw::SwitchRow::builder()
        .name("port-manager-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind(KEY_ENABLED, &enabled, "active").build();
    top.add(&enabled);
    shell.page.add(&top);

    let (view, store) = columns::column_view::<Listed>(&[
        (&gettext("Port"), port_text, Some(by_port)),
        (&gettext("Protocol"), proto_text, None),
        (&gettext("Process / User"), who_text, Some(by_who)),
        (&gettext("PID"), pid_text, Some(by_pid)),
    ]);
    view.insert_column(2, &address_column());
    if let Some(who) = view
        .columns()
        .item(3)
        .and_downcast::<gtk::ColumnViewColumn>()
    {
        who.set_expand(true);
    }
    let count = gtk::Label::builder()
        .css_classes(["dim-label"])
        .visible(false)
        .build();
    let refresh = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text(gettext("Refresh"))
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .build();
    let suffix = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    suffix.append(&count);
    suffix.append(&refresh);
    let list_group = adw::PreferencesGroup::builder()
        .name("port-manager-list")
        .title(gettext("Listening ports"))
        .header_suffix(&suffix)
        .sensitive(false)
        .build();
    let filter = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Filter by port, process, or PID"))
        .margin_bottom(6)
        .build();
    filter.update_property(&[gtk::accessible::Property::Label(&gettext(
        "Filter by port, process, or PID",
    ))]);
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&view)
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .min_content_height(220)
        .max_content_height(440)
        .propagate_natural_height(true)
        .build();
    let frame = gtk::Frame::builder().child(&scrolled).build();
    let empty = gtk::Label::builder()
        .label(gettext("No listening ports."))
        .css_classes(["dim-label"])
        .margin_top(6)
        .visible(false)
        .build();
    list_group.add(&filter);
    list_group.add(&frame);
    list_group.add(&empty);
    shell.page.add(&list_group);

    let options = adw::PreferencesGroup::new();
    let udp = adw::SwitchRow::builder()
        .name("port-manager-show-udp")
        .title(gettext("Show UDP sockets"))
        .build();
    settings.bind(PM_SHOW_UDP, &udp, "active").build();
    options.add(&udp);
    let panel = adw::SwitchRow::builder()
        .name("port-manager-show-in-panel")
        .title(gettext("Show in panel"))
        .build();
    settings
        .bind(APP_MGMT_SHOW_IN_PANEL, &panel, "active")
        .build();
    options.add(&panel);
    let others = adw::ActionRow::builder()
        .name("port-manager-others-note")
        .title(gettext("Other users' ports"))
        .subtitle(gettext(
            "Other users' and the system's ports are shown read-only. A port that belongs to a systemd service can be stopped.",
        ))
        .build();
    options.add(&others);
    shell.page.add(&options);

    let page = Rc::new(Page {
        proxy: proxy.clone(),
        root: shell.root.downgrade(),
        store,
        list_group: list_group.downgrade(),
        count: count.downgrade(),
        empty: empty.downgrade(),
        filter: filter.downgrade(),
        data: RefCell::new(Data::default()),
    });
    view.append_column(&menu_column(&page));

    let on_refresh = page.clone();
    refresh.connect_clicked(move |_| on_refresh.list());
    let on_filter = page.clone();
    filter.connect_search_changed(move |_| on_filter.show_rows());
    // The page asks only while it is seen (§17.1).
    let on_map = page.clone();
    shell.root.connect_map(move |_| on_map.list());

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

    fn own(port: u16, pid: u32, name: &str) -> Value {
        json!({"proto": "tcp", "address": "127.0.0.1", "port": port, "all_interfaces": false,
               "inode": 1, "uid": 1000, "user": "me", "own": true, "pid": pid, "start": 9,
               "name": name})
    }

    #[test]
    fn filter_rules() {
        let http = own(80, 100, "nginx");
        let alt = own(8080, 101, "python3");
        let pid = own(5432, 4242, "postgres");
        let ids = |q: &str| {
            [&http, &alt, &pid]
                .iter()
                .filter(|r| port_matches(r, q))
                .map(|r| r["port"].as_u64().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("80"), [80, 8080], "a port prefix");
        assert_eq!(ids("8080"), [8080], "never a shorter port");
        assert_eq!(ids("pyth"), [8080], "a name substring");
        assert_eq!(ids("PYTH"), [8080]);
        assert_eq!(ids("4242"), [5432], "an exact PID");
        assert_eq!(ids("424"), Vec::<u64>::new(), "PIDs match whole");
        assert_eq!(ids("  "), [80, 8080, 5432]);
        // Other users' rows: no PID, their user name stands for the process.
        let other = json!({"proto": "tcp", "address": "0.0.0.0", "port": 631,
                           "all_interfaces": true, "inode": 2, "uid": 0, "user": "root",
                           "own": false, "unit": "cups.socket", "stoppable": true});
        assert!(port_matches(&other, "roo"));
        assert!(port_matches(&other, "63"));
        assert!(!port_matches(&other, "0"));
    }

    #[test]
    fn menu_follows_the_row() {
        use Action::*;
        assert_eq!(
            row_actions(&own(8080, 101, "python3"), true),
            [Kill, ForceKill, CopyPort, CopyPid, CopyAddress, OpenBrowser]
        );
        let mut other = json!({"proto": "udp6", "address": "::", "port": 5353,
                               "all_interfaces": true, "inode": 2, "uid": 0, "user": "root",
                               "own": false});
        assert_eq!(row_actions(&other, false), [CopyPort, CopyAddress]);
        assert_eq!(
            row_actions(&other, true),
            [SystemMonitor, CopyPort, CopyAddress]
        );
        other["unit"] = json!("avahi-daemon.socket");
        other["stoppable"] = json!(false);
        assert_eq!(
            row_actions(&other, true),
            [SystemMonitor, CopyPort, CopyAddress]
        );
        other["stoppable"] = json!(true);
        assert_eq!(
            row_actions(&other, true),
            [StopService, SystemMonitor, CopyPort, CopyAddress]
        );
    }

    #[test]
    fn addresses_for_copy_and_browser() {
        let v6 = json!({"proto": "tcp6", "address": "::", "port": 631});
        assert_eq!(address_port(&v6), "[::]:631");
        assert_eq!(browser_uri(&v6), "http://[::1]:631/");
        let v4 = json!({"proto": "tcp", "address": "0.0.0.0", "port": 8000});
        assert_eq!(address_port(&v4), "0.0.0.0:8000");
        assert_eq!(browser_uri(&v4), "http://127.0.0.1:8000/");
    }
}
