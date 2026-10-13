// SPDX-License-Identifier: GPL-3.0-or-later
//! "In the Top Bar": the live preview, the readouts (order and on/off) and
//! how they look (spec §3.10, §10.2).

use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::monitor::prefs::{
    clean_color, clean_order, clean_thresholds, DEFAULT_COLORS, READOUTS,
};
use ubikit_core::settings::{
    MON_APPEARANCE, MON_BAR_CRITICAL, MON_BAR_ELEVATED, MON_BAR_HIGH, MON_BAR_MEDIUM,
    MON_BAR_NORMAL, MON_COMBINE_TEMPS, MON_DISK_STYLE, MON_HIDE_ICON, MON_MEMORY_STYLE,
    MON_READOUTS, MON_READOUT_ORDER, MON_SEPARATE, MON_SPACING, MON_UPLOAD_FIRST,
};

use super::{bind_choice, keep_alive, lease, moved_order, preview, string_list, write_list, Ctx};
use crate::device_list::{DeviceList, ListItem, Toggle};

/// The readout's name in the list.
fn readout_title(id: &str) -> String {
    match id {
        "cpu" => gettext("CPU usage"),
        "cpu-temperature" => gettext("CPU temperature"),
        "gpu" => gettext("GPU usage"),
        "gpu-temperature" => gettext("GPU temperature"),
        "memory" => gettext("Memory"),
        "battery" => gettext("Battery"),
        "battery-time" => gettext("Battery time remaining"),
        "battery-temperature" => gettext("Battery temperature"),
        "peripheral-battery" => gettext("Peripheral battery"),
        "network" => gettext("Network speed"),
        "disk-usage" => gettext("Disk usage"),
        "disk-activity" => gettext("Disk activity"),
        "connected-devices" => gettext("Connected Devices"),
        "power" => gettext("System power"),
        other => other.to_string(),
    }
}

/// `enabled` with `id` turned on or off, in `order` order, known ids only.
pub fn toggled_readouts(enabled: &[String], order: &[String], id: &str, on: bool) -> Vec<String> {
    order
        .iter()
        .filter(|o| if *o == id { on } else { enabled.contains(o) })
        .cloned()
        .collect()
}

/// `#RRGGBB` of a color, upper case.
pub fn hex(rgba: &gtk::gdk::RGBA) -> String {
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02X}{:02X}{:02X}",
        byte(rgba.red()),
        byte(rgba.green()),
        byte(rgba.blue())
    )
}

pub fn group(ctx: &Rc<Ctx>) -> Option<adw::PreferencesGroup> {
    let settings = &ctx.settings;
    let group = adw::PreferencesGroup::builder()
        .name("monitor-topbar")
        .title(gettext("In the Top Bar"))
        .description(gettext("Choose what appears next to the Ubikit icon."))
        .build();
    // Rows of a preferences group come before its other children, so the
    // option rows below the list live in a list of their own.
    group.add(&preview::build(ctx));
    group.add(&readout_list(ctx).widget());

    let options = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .margin_top(12)
        .build();

    let dot = adw::SwitchRow::builder()
        .name("monitor-memory-dot")
        .title(gettext("Memory pressure dot"))
        .build();
    settings
        .bind(MON_MEMORY_STYLE, &dot, "active")
        .mapping(|v, _| {
            let style: String = v.get()?;
            Some((style != "percent").to_value())
        })
        .set_mapping(|v, _| {
            let on: bool = v.get().ok()?;
            Some(if on { "both" } else { "percent" }.to_variant())
        })
        .build();
    options.append(&dot);

    let upload = adw::SwitchRow::builder()
        .name("monitor-upload-first")
        .title(gettext("Show upload first"))
        .build();
    settings.bind(MON_UPLOAD_FIRST, &upload, "active").build();
    options.append(&upload);

    let disk = adw::ComboRow::builder()
        .name("monitor-disk-style")
        .title(gettext("Disk display"))
        .model(&string_list(&[
            gettext("Usage percent"),
            gettext("Available space"),
            gettext("Used space"),
        ]))
        .build();
    bind_choice(
        settings,
        MON_DISK_STYLE,
        &disk,
        &["percent", "free", "used"],
    );
    options.append(&disk);

    let appearance = adw::ComboRow::builder()
        .name("monitor-readout-appearance")
        .title(gettext("Usage Display"))
        .subtitle(gettext(
            "Bars apply to CPU, GPU, memory and disk usage. Other readings stay numeric.",
        ))
        .model(&string_list(&[gettext("Values"), gettext("Bars")]))
        .build();
    bind_choice(settings, MON_APPEARANCE, &appearance, &["values", "bars"]);
    options.append(&appearance);

    options.append(&bar_colors(ctx));

    let combine = adw::SwitchRow::builder()
        .name("monitor-combine")
        .title(gettext("Combine Usage and Temperature"))
        .build();
    settings.bind(MON_COMBINE_TEMPS, &combine, "active").build();
    options.append(&combine);

    let separate = adw::SwitchRow::builder()
        .name("monitor-separate")
        .title(gettext("Separate Readouts"))
        .subtitle(gettext("Show each reading as its own top bar item."))
        .build();
    settings.bind(MON_SEPARATE, &separate, "active").build();
    options.append(&separate);

    let spacing = adw::ComboRow::builder()
        .name("monitor-spacing")
        .title(gettext("Top Bar Spacing"))
        .model(&string_list(&[gettext("Compact"), gettext("Standard")]))
        .build();
    bind_choice(settings, MON_SPACING, &spacing, &["compact", "standard"]);
    options.append(&spacing);

    let hide_icon = adw::SwitchRow::builder()
        .name("monitor-hide-icon")
        .title(gettext("Hide the App Icon While Showing Readings"))
        .build();
    settings.bind(MON_HIDE_ICON, &hide_icon, "active").build();
    options.append(&hide_icon);

    group.add(&options);
    Some(group)
}

/// The readouts in `readout-order`, each with a check for `readouts`.
fn readout_list(ctx: &Rc<Ctx>) -> Rc<DeviceList> {
    let weak = Rc::downgrade(ctx);
    let on_move = Rc::new(move |id: String, index: usize| {
        let Some(ctx) = weak.upgrade() else { return };
        let order = moved_order(&ctx.prefs().readout_order, &id, index);
        write_list(
            &ctx.settings,
            MON_READOUT_ORDER,
            &clean_order(&order, READOUTS),
        );
    });
    let weak = Rc::downgrade(ctx);
    let on_toggle = Rc::new(move |id: String, on: bool| {
        let Some(ctx) = weak.upgrade() else { return };
        let prefs = ctx.prefs();
        let enabled = toggled_readouts(&prefs.readouts, &prefs.readout_order, &id, on);
        write_list(&ctx.settings, MON_READOUTS, &enabled);
    });
    let list = DeviceList::with_toggle(on_move, on_toggle);
    fill_readouts(&list, ctx);
    let (weak_list, weak_ctx) = (Rc::downgrade(&list), Rc::downgrade(ctx));
    ctx.on_settings(&list.widget(), move || {
        if let (Some(list), Some(ctx)) = (weak_list.upgrade(), weak_ctx.upgrade()) {
            fill_readouts(&list, &ctx);
        }
    });
    keep_alive(ctx, list.clone());
    list
}

fn fill_readouts(list: &DeviceList, ctx: &Ctx) {
    let prefs = ctx.prefs();
    let items: Vec<ListItem> = prefs
        .readout_order
        .iter()
        .map(|id| {
            let installed = lease::feature_of(id).is_some_and(|f| ctx.is_installed(f));
            ListItem {
                id: id.clone(),
                title: readout_title(id),
                subtitle: (!installed).then(|| gettext("Feature not installed")),
                current: false,
                dimmed: !installed,
                toggle: Some(Toggle::Check(prefs.readouts.contains(id))),
            }
        })
        .collect();
    list.update(&items);
}

/// The three bar colors and the two thresholds, in an expander.
fn bar_colors(ctx: &Rc<Ctx>) -> adw::ExpanderRow {
    let expander = adw::ExpanderRow::builder()
        .name("monitor-bar-colors")
        .title(gettext("Bar Colors and Thresholds"))
        .build();
    let prefs = ctx.prefs();
    let keys = [MON_BAR_NORMAL, MON_BAR_ELEVATED, MON_BAR_CRITICAL];
    let titles = [gettext("Normal"), gettext("Medium"), gettext("High")];
    let mut buttons = Vec::new();
    for (i, title) in titles.into_iter().enumerate() {
        let button = gtk::ColorDialogButton::builder()
            .dialog(&gtk::ColorDialog::builder().with_alpha(false).build())
            .valign(gtk::Align::Center)
            .build();
        if let Ok(rgba) = gtk::gdk::RGBA::parse(prefs.bar_colors[i].as_str()) {
            button.set_rgba(&rgba);
        }
        let settings = ctx.settings.clone();
        let key = keys[i];
        button.connect_rgba_notify(move |button| {
            let color = clean_color(&hex(&button.rgba()), DEFAULT_COLORS[i]);
            if settings.string(key).as_str() != color {
                let _ = settings.set_string(key, &color);
            }
        });
        let row = adw::ActionRow::builder().title(title).build();
        row.add_suffix(&button);
        row.set_activatable_widget(Some(&button));
        expander.add_row(&row);
        buttons.push(button.downgrade());
    }

    let medium = adw::SpinRow::builder()
        .title(gettext("Medium starts at"))
        .adjustment(&gtk::Adjustment::new(
            f64::from(prefs.bar_medium),
            1.0,
            99.0,
            1.0,
            10.0,
            0.0,
        ))
        .build();
    let high = adw::SpinRow::builder()
        .title(gettext("High starts at"))
        .adjustment(&gtk::Adjustment::new(
            f64::from(prefs.bar_high),
            2.0,
            100.0,
            1.0,
            10.0,
            0.0,
        ))
        .build();
    let (weak_medium, weak_high) = (medium.downgrade(), high.downgrade());
    let settings = ctx.settings.clone();
    let write = Rc::new(move || {
        let (Some(medium), Some(high)) = (weak_medium.upgrade(), weak_high.upgrade()) else {
            return;
        };
        // High at or below medium puts both back to their defaults.
        let (m, h) = clean_thresholds(medium.value() as u32, high.value() as u32);
        if settings.uint(MON_BAR_MEDIUM) != m {
            let _ = settings.set_uint(MON_BAR_MEDIUM, m);
        }
        if settings.uint(MON_BAR_HIGH) != h {
            let _ = settings.set_uint(MON_BAR_HIGH, h);
        }
    });
    for spin in [&medium, &high] {
        let write = write.clone();
        spin.connect_value_notify(move |_| write());
        expander.add_row(spin);
    }

    // Changes made elsewhere (or cleaned values) show here.
    let (weak_medium, weak_high) = (medium.downgrade(), high.downgrade());
    let weak_ctx = Rc::downgrade(ctx);
    ctx.on_settings(&expander, move || {
        let Some(ctx) = weak_ctx.upgrade() else {
            return;
        };
        let prefs = ctx.prefs();
        for (button, color) in buttons.iter().zip(&prefs.bar_colors) {
            if let (Some(button), Ok(rgba)) =
                (button.upgrade(), gtk::gdk::RGBA::parse(color.as_str()))
            {
                if hex(&button.rgba()) != *color {
                    button.set_rgba(&rgba);
                }
            }
        }
        for (spin, value) in [
            (&weak_medium, prefs.bar_medium),
            (&weak_high, prefs.bar_high),
        ] {
            if let Some(spin) = spin.upgrade() {
                if spin.value() as u32 != value {
                    spin.set_value(f64::from(value));
                }
            }
        }
    });
    expander
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn toggling_keeps_the_readout_order() {
        let order = ids(&["memory", "cpu", "network"]);
        assert_eq!(
            toggled_readouts(&ids(&["network"]), &order, "cpu", true),
            ids(&["cpu", "network"])
        );
        assert_eq!(
            toggled_readouts(&ids(&["cpu", "network"]), &order, "network", false),
            ids(&["cpu"])
        );
        // Ids that are not in the order are dropped.
        assert_eq!(
            toggled_readouts(&ids(&["fan", "memory"]), &order, "cpu", false),
            ids(&["memory"])
        );
    }

    #[test]
    fn colors_are_upper_case_hex() {
        let rgba = gtk::gdk::RGBA::parse("#64d2ff").unwrap();
        assert_eq!(hex(&rgba), "#64D2FF");
        assert_eq!(hex(&gtk::gdk::RGBA::BLACK), "#000000");
    }

    #[test]
    fn every_readout_has_a_title() {
        for id in READOUTS {
            assert_ne!(readout_title(id), *id, "{id}");
        }
    }
}
