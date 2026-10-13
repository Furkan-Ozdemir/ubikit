// SPDX-License-Identifier: GPL-3.0-or-later
//! "Alerts" (spec §3.11, §10.2): the six alerts of the monitor features,
//! how often one repeats, and whether GNOME will show them at all.

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{
    ALERT_BATTERY_PERCENT, ALERT_BATTERY_TEMPERATURE, ALERT_BATTERY_TEMPERATURE_THRESHOLD,
    ALERT_CRITICAL_PRESSURE, ALERT_FREE_PERCENT, ALERT_LOW_BATTERY, ALERT_LOW_SPACE,
    ALERT_TEMPERATURE, ALERT_TEMPERATURE_THRESHOLD, ALERT_USAGE, ALERT_USAGE_THRESHOLD,
    MON_COOLDOWN, MON_TEMPERATURE_UNIT,
};

use super::access::toast;
use super::features::follow;
use super::{bind_u32_choice, string_list, Ctx};
use crate::schemas;

const APP_NOTIFICATIONS: &str =
    "/org/gnome/desktop/notifications/application/io-github-furkan-ubikit/";

/// Display value of a stored °C threshold.
pub fn shown(celsius: u32, fahrenheit: bool) -> f64 {
    if fahrenheit {
        (celsius as f64 * 9.0 / 5.0 + 32.0).round()
    } else {
        celsius as f64
    }
}

/// Stored °C of a displayed value, clamped to the key's range and rounded to the 5-step.
pub fn stored(display: f64, fahrenheit: bool, min: u32, max: u32) -> u32 {
    let c = if fahrenheit {
        (display - 32.0) * 5.0 / 9.0
    } else {
        display
    };
    let stepped = (c / 5.0).round() * 5.0;
    (stepped.max(min as f64).min(max as f64)) as u32
}

/// §10.2: notifications off for Ubikit → warning; banners off (Do Not Disturb) → info.
#[derive(Debug, PartialEq)]
pub enum NotifyNote {
    None,
    AppDisabled,
    DoNotDisturb,
}

pub fn notify_note(app_enabled: Option<bool>, show_banners: Option<bool>) -> NotifyNote {
    if app_enabled == Some(false) {
        NotifyNote::AppDisabled
    } else if show_banners == Some(false) {
        NotifyNote::DoNotDisturb
    } else {
        NotifyNote::None
    }
}

/// The threshold inside an alert row.
struct Threshold {
    title: String,
    key: &'static str,
    min: u32,
    max: u32,
    temperature: bool,
}

/// One alert switch, as the repeat row needs it.
type Switch = (gio::Settings, &'static str);

fn fahrenheit(ctx: &Ctx) -> bool {
    ctx.settings.string(MON_TEMPERATURE_UNIT) == "fahrenheit"
}

pub fn group(ctx: &Rc<Ctx>) -> Option<adw::PreferencesGroup> {
    let group = adw::PreferencesGroup::builder()
        .name("monitor-alerts")
        .title(gettext("Alerts"))
        .description(gettext(
            "Ubikit checks these while the feature runs and sends a GNOME notification. The same alert repeats only after the time below.",
        ))
        .build();
    let (permission, note) = permission_row(ctx, &group);
    group.add(&permission);
    let recheck: Rc<dyn Fn()> = Rc::new(move || {
        let note = note.clone();
        glib::timeout_add_local_once(Duration::from_secs(1), move || check_notifications(&note));
    });

    let repeat = adw::ComboRow::builder()
        .name("monitor-alert-repeat")
        .title(gettext("Repeat the Same Alert After"))
        .model(&string_list(&[
            gettext("2 minutes"),
            gettext("5 minutes"),
            gettext("15 minutes"),
            gettext("30 minutes"),
            gettext("1 hour"),
        ]))
        .build();
    bind_u32_choice(&ctx.settings, MON_COOLDOWN, &repeat, &[2, 5, 15, 30, 60]);
    let switches: Rc<RefCell<Vec<Switch>>> = Rc::default();
    let update_repeat: Rc<dyn Fn()> = {
        let (weak, switches) = (repeat.downgrade(), switches.clone());
        Rc::new(move || {
            if let Some(repeat) = weak.upgrade() {
                let on = switches.borrow().iter().any(|(s, key)| s.boolean(key));
                repeat.set_sensitive(on);
            }
        })
    };
    let add = |row: adw::ExpanderRow, feature: &'static str, key, threshold| {
        let row = alert_row(
            ctx,
            row,
            feature,
            key,
            threshold,
            &switches,
            &update_repeat,
            &recheck,
        );
        group.add(&row);
    };

    add(
        adw::ExpanderRow::builder()
            .name("monitor-alert-cpu")
            .title(gettext("High CPU"))
            .build(),
        "monitor_cpu",
        ALERT_USAGE,
        Some(Threshold {
            title: gettext("Above (%)"),
            key: ALERT_USAGE_THRESHOLD,
            min: 50,
            max: 100,
            temperature: false,
        }),
    );
    add(
        adw::ExpanderRow::builder()
            .name("monitor-alert-cpu-temperature")
            .title(gettext("High CPU Temperature"))
            .build(),
        "monitor_cpu",
        ALERT_TEMPERATURE,
        Some(Threshold {
            title: gettext("Above"),
            key: ALERT_TEMPERATURE_THRESHOLD,
            min: 70,
            max: 105,
            temperature: true,
        }),
    );
    add(
        adw::ExpanderRow::builder()
            .name("monitor-alert-memory")
            .title(gettext("Critical Memory Pressure"))
            .build(),
        "monitor_memory",
        ALERT_CRITICAL_PRESSURE,
        None,
    );
    add(
        adw::ExpanderRow::builder()
            .name("monitor-alert-disk")
            .title(gettext("Low Disk Space"))
            .build(),
        "monitor_disk",
        ALERT_LOW_SPACE,
        Some(Threshold {
            // xgettext:no-c-format
            title: gettext("Below (% free)"),
            key: ALERT_FREE_PERCENT,
            min: 5,
            max: 30,
            temperature: false,
        }),
    );
    add(
        adw::ExpanderRow::builder()
            .name("monitor-alert-battery")
            .title(gettext("Low Battery"))
            .build(),
        "monitor_power",
        ALERT_LOW_BATTERY,
        Some(Threshold {
            title: gettext("At or below (%)"),
            key: ALERT_BATTERY_PERCENT,
            min: 5,
            max: 50,
            temperature: false,
        }),
    );
    add(
        adw::ExpanderRow::builder()
            .name("monitor-alert-battery-temperature")
            .title(gettext("High Battery Temperature"))
            .build(),
        "monitor_power",
        ALERT_BATTERY_TEMPERATURE,
        Some(Threshold {
            title: gettext("Above"),
            key: ALERT_BATTERY_TEMPERATURE_THRESHOLD,
            min: 30,
            max: 50,
            temperature: true,
        }),
    );

    group.add(&repeat);
    update_repeat();
    Some(group)
}

#[allow(clippy::too_many_arguments)]
fn alert_row(
    ctx: &Rc<Ctx>,
    row: adw::ExpanderRow,
    feature: &'static str,
    key: &'static str,
    threshold: Option<Threshold>,
    switches: &Rc<RefCell<Vec<Switch>>>,
    update_repeat: &Rc<dyn Fn()>,
    recheck: &Rc<dyn Fn()>,
) -> adw::ExpanderRow {
    row.set_show_enable_switch(true);
    let settings = ctx
        .is_installed(feature)
        .then(|| schemas::open(&schema_id(feature)))
        .flatten();
    let Some(settings) = settings else {
        row.set_enable_expansion(false);
        row.set_sensitive(false);
        row.set_subtitle(&gettext("Feature not installed"));
        return row;
    };
    settings.bind(key, &row, "enable-expansion").build();
    switches.borrow_mut().push((settings.clone(), key));
    {
        let (update_repeat, recheck) = (update_repeat.clone(), recheck.clone());
        follow(&settings, &row, move |changed| {
            if changed == key {
                update_repeat();
                // GNOME adds Ubikit's notification entry when the first
                // notification comes; look again shortly after a change.
                recheck();
            }
        });
    }
    if let Some(threshold) = threshold {
        let spin = if threshold.temperature {
            temperature_spin(ctx, &settings, threshold)
        } else {
            let spin = adw::SpinRow::builder()
                .title(threshold.title)
                .digits(0)
                .snap_to_ticks(true)
                .adjustment(&gtk::Adjustment::new(
                    f64::from(settings.uint(threshold.key)),
                    f64::from(threshold.min),
                    f64::from(threshold.max),
                    5.0,
                    5.0,
                    0.0,
                ))
                .build();
            settings.bind(threshold.key, &spin, "value").build();
            spin
        };
        row.add_row(&spin);
    }
    if feature == "monitor_power" {
        // Battery alerts need a battery.
        let (weak_ctx, weak_row) = (Rc::downgrade(ctx), row.downgrade());
        let update = move || {
            let (Some(ctx), Some(row)) = (weak_ctx.upgrade(), weak_row.upgrade()) else {
                return;
            };
            let none = ctx
                .states
                .borrow()
                .get(feature)
                .is_some_and(|s| s["battery"]["present"] == false);
            row.set_sensitive(!none);
            row.set_subtitle(&if none {
                gettext("This computer has no battery")
            } else {
                String::new()
            });
        };
        update();
        ctx.on_change(update);
    }
    row
}

/// A temperature threshold is stored in °C and shown in the chosen unit.
fn temperature_spin(ctx: &Rc<Ctx>, settings: &gio::Settings, t: Threshold) -> adw::SpinRow {
    let spin = adw::SpinRow::builder()
        .title(t.title)
        .digits(0)
        // °C steps of 5 from the minimum; the °F range lines up with step 9.
        .snap_to_ticks(true)
        .adjustment(&gtk::Adjustment::new(0.0, 0.0, 0.0, 1.0, 1.0, 0.0))
        .build();
    let (key, min, max) = (t.key, t.min, t.max);
    // Set while the page itself moves the value, so it is not written back.
    let quiet = Rc::new(Cell::new(false));
    let show = {
        let (weak, quiet, settings, weak_ctx) = (
            spin.downgrade(),
            quiet.clone(),
            settings.clone(),
            Rc::downgrade(ctx),
        );
        move || {
            let (Some(spin), Some(ctx)) = (weak.upgrade(), weak_ctx.upgrade()) else {
                return;
            };
            let f = fahrenheit(&ctx);
            let step = if f { 9.0 } else { 5.0 };
            quiet.set(true);
            // The same adjustment, reconfigured: replacing it under a
            // running value change would free it mid-signal.
            spin.adjustment().configure(
                shown(settings.uint(key), f),
                shown(min, f),
                shown(max, f),
                step,
                step,
                0.0,
            );
            spin.set_subtitle(if f { "°F" } else { "°C" });
            quiet.set(false);
        }
    };
    show();
    {
        let (quiet, settings, weak_ctx) = (quiet.clone(), settings.clone(), Rc::downgrade(ctx));
        spin.connect_value_notify(move |spin| {
            let Some(ctx) = weak_ctx.upgrade() else {
                return;
            };
            if quiet.get() {
                return;
            }
            let c = stored(spin.value(), fahrenheit(&ctx), min, max);
            if settings.uint(key) != c {
                let _ = settings.set_uint(key, c);
            }
        });
    }
    let show = Rc::new(show);
    {
        let show = show.clone();
        follow(settings, &spin, move |changed| {
            if changed == key {
                // Not inside the spin's own value change, which wrote it.
                let show = show.clone();
                glib::idle_add_local_once(move || show());
            }
        });
    }
    // The unit lives in the shared schema.
    let unit = Cell::new(fahrenheit(ctx));
    let weak_ctx = Rc::downgrade(ctx);
    ctx.on_settings(&spin, move || {
        if let Some(ctx) = weak_ctx.upgrade() {
            let f = fahrenheit(&ctx);
            if unit.replace(f) != f {
                show();
            }
        }
    });
    spin
}

/// The row above the alerts that says when GNOME will not show them.
#[derive(Clone)]
struct Note {
    row: glib::WeakRef<adw::ActionRow>,
    icon: glib::WeakRef<gtk::Image>,
    button: glib::WeakRef<gtk::Button>,
}

fn permission_row(ctx: &Rc<Ctx>, group: &adw::PreferencesGroup) -> (adw::ActionRow, Note) {
    let row = adw::ActionRow::builder()
        .name("monitor-alert-permission")
        .visible(false)
        .build();
    let icon = gtk::Image::builder().valign(gtk::Align::Center).build();
    row.add_prefix(&icon);
    let button = gtk::Button::builder()
        .label(gettext("Open Notification Settings"))
        .valign(gtk::Align::Center)
        .build();
    let weak = Rc::downgrade(ctx);
    button.connect_clicked(move |_| {
        let argv = [
            OsStr::new("gnome-control-center"),
            OsStr::new("notifications"),
        ];
        if let Err(e) = gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE) {
            if let Some(ctx) = weak.upgrade() {
                toast(&ctx, e.message());
            }
        }
    });
    row.add_suffix(&button);
    let note = Note {
        row: row.downgrade(),
        icon: icon.downgrade(),
        button: button.downgrade(),
    };
    check_notifications(&note);
    for settings in [app_notifications(), notifications()].into_iter().flatten() {
        let note = note.clone();
        follow(&settings, group, move |_| check_notifications(&note));
    }
    (row, note)
}

/// GNOME's per-app notification settings for Ubikit (relocatable schema).
fn app_notifications() -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?
        .lookup("org.gnome.desktop.notifications.application", true)?;
    Some(gio::Settings::new_full(
        &schema,
        None::<&gio::SettingsBackend>,
        Some(APP_NOTIFICATIONS),
    ))
}

fn notifications() -> Option<gio::Settings> {
    schemas::open("org.gnome.desktop.notifications")
}

fn read_bool(settings: Option<gio::Settings>, key: &str) -> Option<bool> {
    let settings = settings?;
    settings
        .settings_schema()?
        .has_key(key)
        .then(|| settings.boolean(key))
}

fn check_notifications(note: &Note) {
    let (Some(row), Some(icon), Some(button)) = (
        note.row.upgrade(),
        note.icon.upgrade(),
        note.button.upgrade(),
    ) else {
        return;
    };
    let note = notify_note(
        read_bool(app_notifications(), "enable"),
        read_bool(notifications(), "show-banners"),
    );
    let (title, off) = match note {
        NotifyNote::None => return row.set_visible(false),
        NotifyNote::AppDisabled => (
            gettext("Ubikit notifications are off in GNOME Settings, so alerts cannot appear."),
            true,
        ),
        NotifyNote::DoNotDisturb => (
            gettext("Do Not Disturb is on; alerts only appear in the notification list."),
            false,
        ),
    };
    row.set_title(&title);
    icon.set_icon_name(Some(if off {
        "dialog-warning-symbolic"
    } else {
        "dialog-information-symbolic"
    }));
    button.set_visible(off);
    row.set_visible(true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperatures_show_in_the_chosen_unit() {
        assert_eq!(shown(90, true), 194.0);
        assert_eq!(shown(40, false), 40.0);
    }

    #[test]
    fn shown_temperatures_are_stored_in_celsius_steps() {
        assert_eq!(stored(194.0, true, 70, 105), 90);
        assert_eq!(stored(250.0, true, 70, 105), 105);
        assert_eq!(stored(33.0, false, 30, 50), 35);
    }

    #[test]
    fn notification_notes() {
        assert_eq!(
            notify_note(Some(false), Some(false)),
            NotifyNote::AppDisabled
        );
        assert_eq!(notify_note(None, Some(false)), NotifyNote::DoNotDisturb);
        assert_eq!(notify_note(Some(true), Some(true)), NotifyNote::None);
        assert_eq!(notify_note(None, None), NotifyNote::None);
    }
}
