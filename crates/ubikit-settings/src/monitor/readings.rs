// SPDX-License-Identifier: GPL-3.0-or-later
//! "Readings" (spec §10.2): how often the monitors sample and the units
//! they show.

use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::settings::{
    MON_INTERVAL, MON_MEMORY_METRIC, MON_SPEED_UNIT, MON_TEMPERATURE_UNIT,
};

use super::{bind_choice, bind_u32_choice, string_list, Ctx};

pub fn group(ctx: &Rc<Ctx>) -> Option<adw::PreferencesGroup> {
    let settings = &ctx.settings;
    let group = adw::PreferencesGroup::builder()
        .name("monitor-readings")
        .title(gettext("Readings"))
        .build();

    let interval = adw::ComboRow::builder()
        .name("monitor-interval")
        .title(gettext("Update Interval"))
        .model(&string_list(&[
            gettext("1 second"),
            gettext("2 seconds"),
            gettext("5 seconds"),
        ]))
        .build();
    bind_u32_choice(settings, MON_INTERVAL, &interval, &[1, 2, 5]);
    group.add(&interval);

    let temperature = adw::ComboRow::builder()
        .name("monitor-temperature-unit")
        .title(gettext("Temperatures"))
        .model(&string_list(&["°C".to_string(), "°F".to_string()]))
        .build();
    bind_choice(
        settings,
        MON_TEMPERATURE_UNIT,
        &temperature,
        &["celsius", "fahrenheit"],
    );
    group.add(&temperature);

    let speed = adw::ComboRow::builder()
        .name("monitor-speed-unit")
        .title(gettext("Network Speed Unit"))
        .model(&string_list(&["MB/s".to_string(), "Mbps".to_string()]))
        .build();
    bind_choice(settings, MON_SPEED_UNIT, &speed, &["bytes", "bits"]);
    group.add(&speed);

    let memory = adw::ComboRow::builder()
        .name("monitor-memory-metric")
        .title(gettext("Measure Memory As"))
        .model(&string_list(&[
            gettext("Used memory"),
            gettext("App memory"),
        ]))
        .build();
    bind_choice(settings, MON_MEMORY_METRIC, &memory, &["used", "app"]);
    group.add(&memory);

    Some(group)
}
