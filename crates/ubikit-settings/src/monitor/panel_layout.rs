// SPDX-License-Identifier: GPL-3.0-or-later
//! "In the Panel" (section and block order, shown or hidden) and "Graphs"
//! (spec §3.9, §10.2).

use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::monitor::prefs::{blocks_of, clean_order, SECTIONS, SYSTEM_ROWS};
use ubikit_core::settings::{
    MON_DISK_ORDER, MON_GRAPH_KEYS, MON_GRAPH_SCALE, MON_HIDDEN, MON_NETWORK_ORDER,
    MON_POWER_ORDER, MON_SECTION_ORDER, MON_SYSTEM_ORDER,
};

use super::{moved_order, write_list, Ctx};
use crate::device_list::{DeviceList, ListItem, Toggle};

/// The order key of a section's blocks.
fn order_key(section: &str) -> &'static str {
    match section {
        "system" => MON_SYSTEM_ORDER,
        "network" => MON_NETWORK_ORDER,
        "disk" => MON_DISK_ORDER,
        _ => MON_POWER_ORDER,
    }
}

fn section_title(section: &str) -> String {
    match section {
        "system" => gettext("System"),
        "network" => gettext("Network"),
        "disk" => gettext("Disks"),
        "power" => gettext("Power"),
        other => other.to_string(),
    }
}

fn block_title(section: &str, block: &str) -> String {
    match (section, block) {
        ("system", "temps") => gettext("Temperatures"),
        ("system", "usage") => gettext("Hardware usage"),
        ("system", "memory") => gettext("Memory"),
        ("system", "uptime") => gettext("Uptime"),
        ("system", "connected-devices") => gettext("Connected Devices"),
        ("network", "speed") => gettext("Speed"),
        ("network", "totals") => gettext("This session"),
        ("network", "addresses") => gettext("Local IPv4"),
        ("network", "test") => gettext("Speed test"),
        ("disk", "usage") => gettext("Disk usage"),
        ("disk", "activity") => gettext("Live activity"),
        ("disk", "smart") => gettext("SMART"),
        ("disk", "protection") => gettext("External protection"),
        ("disk", "tools") => gettext("Tools"),
        ("power", "charge") => gettext("Battery"),
        ("power", "temperature") => gettext("Battery temperature"),
        ("power", "system") => gettext("System"),
        ("power", "adapter") => gettext("Adapter"),
        ("power", "battery") => gettext("Battery flow"),
        ("power", "remaining") => gettext("Battery time remaining"),
        ("power", "health") => gettext("Battery health"),
        ("power", "peripherals") => gettext("Peripheral battery"),
        (_, other) => other.to_string(),
    }
}

/// The hideable rows of the system section's usage block.
fn system_row_title(row: &str) -> String {
    match row {
        "cpu" => gettext("CPU"),
        "gpu" => gettext("GPU"),
        "cpu-cores" => gettext("Per-core usage"),
        other => other.to_string(),
    }
}

/// `hidden` with `item` shown (`shown`) or hidden, sorted.
pub fn with_hidden(hidden: &BTreeSet<String>, item: &str, shown: bool) -> Vec<String> {
    let mut out = hidden.clone();
    if shown {
        out.remove(item);
    } else {
        out.insert(item.to_string());
    }
    out.into_iter().collect()
}

/// Writes the hidden list with `item` shown or hidden.
fn set_shown(ctx: &Ctx, item: &str, shown: bool) {
    let hidden = with_hidden(&ctx.prefs().hidden, item, shown);
    write_list(&ctx.settings, MON_HIDDEN, &hidden);
}

pub fn groups(ctx: &Rc<Ctx>) -> Vec<adw::PreferencesGroup> {
    vec![panel(ctx), graphs(ctx)]
}

fn panel(ctx: &Rc<Ctx>) -> adw::PreferencesGroup {
    let reset = gtk::Button::builder()
        .name("monitor-panel-reset")
        .label(gettext("Reset"))
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .build();
    let settings = ctx.settings.clone();
    reset.connect_clicked(move |_| {
        for key in [
            MON_SECTION_ORDER,
            MON_SYSTEM_ORDER,
            MON_NETWORK_ORDER,
            MON_DISK_ORDER,
            MON_POWER_ORDER,
        ] {
            settings.reset(key);
        }
        write_list(&settings, MON_HIDDEN, &[]);
    });
    let group = adw::PreferencesGroup::builder()
        .name("monitor-panel")
        .title(gettext("In the Panel"))
        .description(gettext(
            "Drag sections to reorder them; show or hide them with the eye.",
        ))
        .header_suffix(&reset)
        .build();

    // Sections: `section:<id>` ids, so a block cannot be dropped here.
    let weak = Rc::downgrade(ctx);
    let sections = DeviceList::with_toggle(
        Rc::new(move |id: String, index: usize| {
            let Some(ctx) = weak.upgrade() else { return };
            let id = id.trim_start_matches("section:");
            let order = moved_order(&ctx.prefs().section_order, id, index);
            write_list(
                &ctx.settings,
                MON_SECTION_ORDER,
                &clean_order(&order, SECTIONS),
            );
        }),
        section_toggle(ctx),
    );
    group.add(&sections.widget());

    // Rows of a preferences group come before its other children: the
    // expanders go in a list of their own, below the sections.
    let expanders_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .margin_top(12)
        .build();
    let mut blocks = Vec::new();
    let mut expanders = Vec::new();
    for section in SECTIONS {
        let expander = adw::ExpanderRow::builder()
            .use_markup(false)
            .title(section_title(section))
            .build();
        let list = block_list(ctx, section);
        let inner = list.widget();
        inner.remove_css_class("boxed-list");
        expander.add_row(&inner);
        if let Some(wrapper) = inner.parent().and_downcast::<gtk::ListBoxRow>() {
            wrapper.set_activatable(false);
        }
        let rows = (*section == "system").then(|| system_rows(ctx, &expander));
        blocks.push((*section, list, rows));
        expanders.push((*section, expander));
    }
    group.add(&expanders_list);

    let blocks = Rc::new(blocks);
    let expanders = Rc::new(expanders);
    let refresh = {
        let (sections, blocks, expanders) = (sections.clone(), blocks.clone(), expanders.clone());
        let list = expanders_list.downgrade();
        move |ctx: &Ctx| {
            let prefs = ctx.prefs();
            let items: Vec<ListItem> = prefs
                .section_order
                .iter()
                .map(|s| item(&format!("section:{s}"), section_title(s), &prefs.hidden))
                .collect();
            sections.update(&items);
            for (section, list, rows) in blocks.iter() {
                let items: Vec<ListItem> = prefs
                    .block_order(section)
                    .iter()
                    .map(|b| {
                        item(
                            &format!("{section}:{b}"),
                            block_title(section, b),
                            &prefs.hidden,
                        )
                    })
                    .collect();
                list.update(&items);
                for (row, eye) in rows.iter().flatten() {
                    let item = format!("system:{row}");
                    show_eye(eye, !prefs.hidden.contains(&item));
                }
            }
            // The expanders follow the section order.
            if let Some(list) = list.upgrade() {
                let current: Vec<gtk::Widget> =
                    std::iter::successors(list.first_child(), |w| w.next_sibling()).collect();
                let wanted: Vec<gtk::Widget> = prefs
                    .section_order
                    .iter()
                    .filter_map(|s| expanders.iter().find(|(id, _)| id == s))
                    .map(|(_, e)| e.clone().upcast())
                    .collect();
                if current != wanted {
                    list.remove_all();
                    for expander in &wanted {
                        list.append(expander);
                    }
                }
            }
        }
    };
    refresh(ctx);
    let weak = Rc::downgrade(ctx);
    ctx.on_settings(&group, move || {
        if let Some(ctx) = weak.upgrade() {
            refresh(&ctx);
        }
    });
    // `refresh`, kept by the settings handler while the group lives, holds
    // the section and block lists.
    group
}

fn item(id: &str, title: String, hidden: &BTreeSet<String>) -> ListItem {
    ListItem {
        id: id.to_string(),
        title,
        subtitle: None,
        current: false,
        dimmed: false,
        toggle: Some(Toggle::Eye(!hidden.contains(id))),
    }
}

fn section_toggle(ctx: &Rc<Ctx>) -> Rc<dyn Fn(String, bool)> {
    let weak = Rc::downgrade(ctx);
    Rc::new(move |id: String, shown: bool| {
        if let Some(ctx) = weak.upgrade() {
            set_shown(&ctx, &id, shown);
        }
    })
}

/// A section's blocks; ids are the hidden items (`<section>:<block>`).
fn block_list(ctx: &Rc<Ctx>, section: &'static str) -> Rc<DeviceList> {
    let weak = Rc::downgrade(ctx);
    let list = DeviceList::with_toggle(
        Rc::new(move |id: String, index: usize| {
            let Some(ctx) = weak.upgrade() else { return };
            let block = id.split_once(':').map_or(id.as_str(), |(_, b)| b);
            let order = moved_order(&ctx.prefs().block_order(section), block, index);
            write_list(
                &ctx.settings,
                order_key(section),
                &clean_order(&order, blocks_of(section)),
            );
        }),
        section_toggle(ctx),
    );
    list
}

/// An eye button's look for `shown`.
fn show_eye(eye: &gtk::ToggleButton, shown: bool) {
    let tip = if shown {
        gettext("Hide")
    } else {
        gettext("Show")
    };
    eye.set_icon_name(if shown {
        "view-reveal-symbolic"
    } else {
        "view-conceal-symbolic"
    });
    eye.set_tooltip_text(Some(&tip));
    eye.update_property(&[gtk::accessible::Property::Label(&tip)]);
    if eye.is_active() != shown {
        eye.set_active(shown);
    }
}

/// "CPU", "GPU" and "Per-core usage" eye rows of the system section.
fn system_rows(
    ctx: &Rc<Ctx>,
    expander: &adw::ExpanderRow,
) -> Vec<(&'static str, gtk::ToggleButton)> {
    SYSTEM_ROWS
        .iter()
        .map(|row| {
            let action = adw::ActionRow::builder()
                .use_markup(false)
                .title(system_row_title(row))
                .build();
            let eye = gtk::ToggleButton::builder()
                .css_classes(["flat"])
                .valign(gtk::Align::Center)
                .build();
            let weak = Rc::downgrade(ctx);
            let item = format!("system:{row}");
            eye.connect_toggled(move |eye| {
                let Some(ctx) = weak.upgrade() else { return };
                // Only a change the user made; `show_eye` keeps them equal.
                if ctx.prefs().hidden.contains(&item) == eye.is_active() {
                    set_shown(&ctx, &item, eye.is_active());
                }
            });
            action.add_suffix(&eye);
            expander.add_row(&action);
            (*row, eye)
        })
        .collect()
}

fn graphs(ctx: &Rc<Ctx>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .name("monitor-graphs")
        .title(gettext("Graphs"))
        .build();
    // In MON_GRAPH_KEYS order; the names are spelled out for search.
    let rows = [
        adw::SwitchRow::builder()
            .name("monitor-graph-cpu")
            .title(gettext("CPU"))
            .build(),
        adw::SwitchRow::builder()
            .name("monitor-graph-gpu")
            .title(gettext("GPU"))
            .build(),
        adw::SwitchRow::builder()
            .name("monitor-graph-memory")
            .title(gettext("Memory"))
            .build(),
        adw::SwitchRow::builder()
            .name("monitor-graph-network")
            .title(gettext("Network"))
            .build(),
        adw::SwitchRow::builder()
            .name("monitor-graph-disk")
            .title(gettext("Disk activity"))
            .build(),
        adw::SwitchRow::builder()
            .name("monitor-graph-power")
            .title(gettext("System power"))
            .build(),
        adw::SwitchRow::builder()
            .name("monitor-graph-battery")
            .title(gettext("Battery"))
            .build(),
    ];
    for (row, key) in rows.iter().zip(MON_GRAPH_KEYS) {
        ctx.settings.bind(key, row, "active").build();
        group.add(row);
    }
    let scale = adw::SwitchRow::builder()
        .name("monitor-graph-scale")
        .title(gettext("Show Graph Scale"))
        .build();
    ctx.settings.bind(MON_GRAPH_SCALE, &scale, "active").build();
    group.add(&scale);
    group
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_items_stay_sorted_and_unique() {
        let hidden: BTreeSet<String> = ["system:gpu", "section:power"].map(String::from).into();
        assert_eq!(
            with_hidden(&hidden, "disk:smart", false),
            ["disk:smart", "section:power", "system:gpu"]
        );
        assert_eq!(with_hidden(&hidden, "system:gpu", true), ["section:power"]);
        assert_eq!(
            with_hidden(&hidden, "section:power", false),
            ["section:power", "system:gpu"]
        );
    }

    #[test]
    fn every_block_and_section_has_a_title() {
        for section in SECTIONS {
            assert_ne!(section_title(section), *section);
            for block in blocks_of(section) {
                assert_ne!(block_title(section, block), *block, "{section}:{block}");
            }
        }
        for row in SYSTEM_ROWS {
            assert_ne!(system_row_title(row), *row);
        }
    }
}
