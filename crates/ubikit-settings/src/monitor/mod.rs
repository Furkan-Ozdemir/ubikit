// SPDX-License-Identifier: GPL-3.0-or-later
//! The System Monitor page: what the top bar and the panel show about the
//! computer, when to warn, and the seven monitor features themselves. The
//! page reads and writes the shared `monitor` GSettings schema; live values
//! come from the monitor features through the same watchers as the sound
//! pages.

pub mod access;
pub mod alerts;
pub mod features;
pub mod helper_install;
mod lease;
mod panel_layout;
mod preview;
pub mod readings;
mod snapshot;
mod topbar;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::monitor::prefs::MonitorPrefs;
use ubikit_core::settings::MONITOR_SCHEMA;

use crate::client::{Catalog, UbikitProxy, MONITOR_IDS};
use crate::{live, schemas};

pub use preview::CSS;

/// The row of feature `id` in the page's "Features" group
/// (`monitor-feature-connected-devices`, `monitor-feature-cpu`).
pub fn feature_row(id: &str) -> String {
    format!(
        "monitor-feature-{}",
        id.trim_start_matches("monitor_").replace('_', "-")
    )
}

/// What the groups of one built page share.
pub struct Ctx {
    pub proxy: UbikitProxy<'static>,
    /// The `monitor` schema.
    pub settings: gio::Settings,
    pub toast: glib::WeakRef<adw::ToastOverlay>,
    /// Installed and implemented monitor features when the page was built.
    pub installed: RefCell<BTreeSet<String>>,
    /// Latest state of each installed feature.
    pub states: RefCell<BTreeMap<String, Value>>,
    pub listeners: RefCell<Vec<Box<dyn Fn()>>>,
}

impl Ctx {
    fn new(
        proxy: UbikitProxy<'static>,
        settings: gio::Settings,
        toast: glib::WeakRef<adw::ToastOverlay>,
        installed: BTreeSet<String>,
    ) -> Rc<Ctx> {
        Rc::new(Ctx {
            proxy,
            settings,
            toast,
            installed: RefCell::new(installed),
            states: RefCell::new(BTreeMap::new()),
            listeners: RefCell::new(Vec::new()),
        })
    }

    /// Runs `f` whenever a feature's state changes. Listeners hold only
    /// weak references to widgets, so they may outlive them.
    pub fn on_change(&self, f: impl Fn() + 'static) {
        self.listeners.borrow_mut().push(Box::new(f));
    }

    fn notify(&self) {
        for listener in self.listeners.borrow().iter() {
            listener();
        }
    }

    /// The preferences, cleaned like ubikitd cleans them.
    pub fn prefs(&self) -> MonitorPrefs {
        snapshot::prefs(&self.settings)
    }

    pub fn is_installed(&self, id: &str) -> bool {
        self.installed.borrow().contains(id)
    }

    /// Runs `f` once after the settings change (changes that come in a
    /// burst are one call, and never inside the handler of the widget that
    /// made them) until `owner` is destroyed.
    pub fn on_settings(self: &Rc<Self>, owner: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
        let f = Rc::new(f);
        let pending = Rc::new(Cell::new(false));
        let id = self.settings.connect_changed(None, move |_, _| {
            if pending.replace(true) {
                return;
            }
            let (f, pending) = (f.clone(), pending.clone());
            glib::idle_add_local_once(move || {
                pending.set(false);
                f();
            });
        });
        let settings = self.settings.clone();
        let id = RefCell::new(Some(id));
        owner.connect_destroy(move |_| {
            if let Some(id) = id.take() {
                settings.disconnect(id);
            }
        });
    }
}

/// Keeps `value` (a list whose handlers hold it weakly) for as long as the
/// page's context lives.
pub fn keep_alive<T: 'static>(ctx: &Ctx, value: T) {
    ctx.on_change(move || {
        let _ = &value;
    });
}

/// The new order after `id` moved to final index `index` of `order`.
pub fn moved_order(order: &[String], id: &str, index: usize) -> Vec<String> {
    let mut out: Vec<String> = order.iter().filter(|o| *o != id).cloned().collect();
    out.insert(index.min(out.len()), id.to_string());
    out
}

/// Writes a string list; a read-only key (policy) is left as it is.
pub fn write_list(settings: &gio::Settings, key: &str, list: &[String]) {
    let refs: Vec<&str> = list.iter().map(String::as_str).collect();
    let _ = settings.set_strv(key, refs.as_slice());
}

/// Binds a string key with `<choices>` to a combo row; `values[i]` is item i.
pub fn bind_choice(
    settings: &gio::Settings,
    key: &'static str,
    row: &adw::ComboRow,
    values: &'static [&'static str],
) {
    settings
        .bind(key, row, "selected")
        .mapping(move |v, _| {
            let s: String = v.get()?;
            Some((values.iter().position(|x| *x == s).unwrap_or(0) as u32).to_value())
        })
        .set_mapping(move |v, _| {
            let i: u32 = v.get().ok()?;
            values.get(i as usize).map(|s| s.to_variant())
        })
        .build();
}

/// Like `bind_choice` for a `u32` key (`interval-seconds` 1/2/5).
// Used by the Task 18 "Readings" group.
#[allow(dead_code)]
pub fn bind_u32_choice(
    settings: &gio::Settings,
    key: &'static str,
    row: &adw::ComboRow,
    values: &'static [u32],
) {
    settings
        .bind(key, row, "selected")
        .mapping(move |v, _| {
            let n: u32 = v.get()?;
            Some((values.iter().position(|x| *x == n).unwrap_or(0) as u32).to_value())
        })
        .set_mapping(move |v, _| {
            let i: u32 = v.get().ok()?;
            values.get(i as usize).map(|n| n.to_variant())
        })
        .build();
}

pub fn string_list(labels: &[String]) -> gtk::StringList {
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    gtk::StringList::new(&refs)
}

/// Installed and implemented monitor features of the catalog.
fn installed_of(catalog: &Catalog) -> BTreeSet<String> {
    catalog
        .pages()
        .filter(|f| crate::client::is_monitor(&f.id))
        .map(|f| f.id.clone())
        .collect()
}

pub struct MonitorPage {
    /// Stays in the window while the page inside it is rebuilt.
    holder: gtk::Box,
    proxy: UbikitProxy<'static>,
    toast: glib::WeakRef<adw::ToastOverlay>,
    settings: Option<gio::Settings>,
    built_for: RefCell<Option<BTreeSet<String>>>,
}

impl MonitorPage {
    pub fn new(
        proxy: UbikitProxy<'static>,
        catalog: &Catalog,
        toast: &adw::ToastOverlay,
    ) -> Rc<MonitorPage> {
        let page = Rc::new(MonitorPage {
            holder: gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .vexpand(true)
                .build(),
            proxy,
            toast: toast.downgrade(),
            settings: schemas::open(MONITOR_SCHEMA),
            built_for: RefCell::new(None),
        });
        page.update(catalog);
        page
    }

    /// Follows the catalog: the page is built anew only when the set of
    /// installed monitors changes (a rebuild loses scroll and focus).
    pub fn update(&self, catalog: &Catalog) {
        let installed = installed_of(catalog);
        if self.built_for.borrow().as_ref() == Some(&installed) {
            return;
        }
        while let Some(child) = self.holder.first_child() {
            self.holder.remove(&child);
        }
        let inner = match &self.settings {
            Some(settings) => self.build(settings.clone(), installed.clone()),
            None => live::missing_settings(),
        };
        self.holder.append(&inner);
        *self.built_for.borrow_mut() = Some(installed);
    }

    pub fn widget(&self) -> gtk::Widget {
        self.holder.clone().upcast()
    }

    fn build(&self, settings: gio::Settings, installed: BTreeSet<String>) -> gtk::Widget {
        let ctx = Ctx::new(
            self.proxy.clone(),
            settings,
            self.toast.clone(),
            installed.clone(),
        );
        let banner = live::status_banner();
        let page = adw::PreferencesPage::builder()
            .vexpand(true)
            .description(gettext(
                "What the top bar and the panel show about your computer, and when you are warned.",
            ))
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .vexpand(true)
            .build();
        root.append(&banner);
        root.append(&page);

        let mut groups: Vec<adw::PreferencesGroup> = Vec::new();
        groups.extend(topbar::group(&ctx));
        groups.extend(panel_layout::groups(&ctx));
        groups.extend(readings::group(&ctx));
        groups.extend(alerts::group(&ctx));
        groups.extend(features::group(&ctx));
        groups.extend(access::group(&ctx));
        groups.extend(helper_install::group(&ctx));
        for group in &groups {
            page.add(group);
        }

        let owner: gtk::Widget = root.clone().upcast();
        for id in MONITOR_IDS.into_iter().filter(|id| installed.contains(*id)) {
            let (ctx, banner) = (ctx.clone(), banner.downgrade());
            live::watch(self.proxy.clone(), id, &owner, move |state| {
                ctx.states.borrow_mut().insert(id.to_string(), state);
                if let Some(banner) = banner.upgrade() {
                    show_status(&ctx, &banner);
                }
                ctx.notify();
            });
        }
        lease::attach(&root, &ctx);
        root.upcast()
    }
}

/// The banner shows the first monitor in an error state, with a retry for
/// every monitor that has one.
fn show_status(ctx: &Rc<Ctx>, banner: &adw::Banner) {
    let failing: Vec<(&'static str, Value)> = {
        let states = ctx.states.borrow();
        MONITOR_IDS
            .into_iter()
            .filter_map(|id| states.get(id).map(|s| (id, s.clone())))
            .filter(|(_, s)| s["status"] == "error")
            .collect()
    };
    let (proxy, toast) = (ctx.proxy.clone(), ctx.toast.clone());
    match failing.first() {
        Some((_, state)) => {
            let ids: Vec<&'static str> = failing.iter().map(|(id, _)| *id).collect();
            live::show_status(banner, state, move || {
                for id in &ids {
                    live::send(&proxy, id, &toast, "retry", json!({}));
                }
            });
        }
        None => live::show_status(banner, &json!({}), || {}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn feature_rows_are_kebab_case_without_the_monitor_prefix() {
        assert_eq!(feature_row("monitor_cpu"), "monitor-feature-cpu");
        assert_eq!(feature_row("monitor_gpu"), "monitor-feature-gpu");
        assert_eq!(
            feature_row("connected_devices"),
            "monitor-feature-connected-devices"
        );
    }

    #[test]
    fn a_moved_item_lands_at_its_final_index() {
        let order = ids(&["a", "b", "c", "d"]);
        assert_eq!(moved_order(&order, "a", 2), ids(&["b", "c", "a", "d"]));
        assert_eq!(moved_order(&order, "d", 0), ids(&["d", "a", "b", "c"]));
        assert_eq!(moved_order(&order, "b", 1), order);
        assert_eq!(moved_order(&order, "a", 9), ids(&["b", "c", "d", "a"]));
    }
}
