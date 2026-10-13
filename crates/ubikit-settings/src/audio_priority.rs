// SPDX-License-Identifier: GPL-3.0-or-later
//! Audio Device Priority settings: ordered output and microphone lists.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{PRIORITY_INPUT_ENABLED, PRIORITY_OUTPUT_ENABLED};

use crate::client::UbikitProxy;
use crate::device_list::{DeviceList, ListItem};
use crate::live::{self, is_live};
use crate::schemas;

const ID: &str = "audio_priority";

struct SideSpec {
    kind: &'static str,
    /// Widget name of the group, for settings search.
    name: &'static str,
    enabled_key: &'static str,
    title: String,
    switch_title: String,
    empty: String,
}

/// One side of the page: an on/off switch and its ordered list.
struct Side {
    kind: &'static str,
    group: adw::PreferencesGroup,
    list: Rc<DeviceList>,
    last: RefCell<Value>,
}

impl Side {
    fn new(
        settings: &gio::Settings,
        proxy: &UbikitProxy<'static>,
        toast: &adw::ToastOverlay,
        spec: SideSpec,
    ) -> Side {
        let SideSpec {
            kind,
            name,
            enabled_key,
            title,
            switch_title,
            empty,
        } = spec;
        let group = adw::PreferencesGroup::builder()
            .name(name)
            .title(title)
            .build();
        let switch = adw::SwitchRow::builder().title(switch_title).build();
        settings.bind(enabled_key, &switch, "active").build();
        group.add(&switch);

        let (move_proxy, move_toast) = (proxy.clone(), toast.downgrade());
        let list = DeviceList::new(Rc::new(move |id, index| {
            live::send(
                &move_proxy,
                ID,
                &move_toast,
                "move",
                json!({"kind": kind, "id": id, "index": index}),
            );
        }));
        let placeholder = gtk::Label::builder()
            .label(empty)
            .css_classes(["dim-label"])
            .margin_top(12)
            .margin_bottom(12)
            .build();
        list.widget().set_placeholder(Some(&placeholder));
        group.add(&list.widget());
        Side {
            kind,
            group,
            list,
            last: RefCell::new(Value::Null),
        }
    }

    fn update(&self, state: &Value) {
        let devices = state[self.kind]["devices"].clone();
        if *self.last.borrow() == devices {
            return;
        }
        let items: Vec<ListItem> = devices
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|d| {
                let available = d["available"] == true;
                ListItem {
                    id: d["id"].as_str().unwrap_or_default().to_string(),
                    title: d["name"].as_str().unwrap_or_default().to_string(),
                    subtitle: (!available).then(|| gettext("Unavailable")),
                    current: d["current"] == true,
                    dimmed: !available,
                }
            })
            .collect();
        self.list.update(&items);
        *self.last.borrow_mut() = devices;
    }
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();

    let enabled = adw::SwitchRow::builder()
        .name("priority-enabled")
        .title(gettext("Enabled"))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    let top = adw::PreferencesGroup::builder()
        .title(gettext("Audio Device Priority"))
        .description(gettext(
            "Devices are chosen in priority order. A higher-priority device takes over when it connects. When the active device disconnects, the next available one takes over.",
        ))
        .build();
    top.add(&enabled);
    shell.page.add(&top);

    let outputs = Side::new(
        &settings,
        &proxy,
        &shell.root,
        SideSpec {
            kind: "output",
            name: "priority-output",
            enabled_key: PRIORITY_OUTPUT_ENABLED,
            title: gettext("Output priority"),
            switch_title: gettext("Switch to the highest-priority output automatically"),
            empty: gettext("No outputs found"),
        },
    );
    let inputs = Side::new(
        &settings,
        &proxy,
        &shell.root,
        SideSpec {
            kind: "input",
            name: "priority-input",
            enabled_key: PRIORITY_INPUT_ENABLED,
            title: gettext("Microphone priority"),
            switch_title: gettext("Switch to the highest-priority microphone automatically"),
            empty: gettext("No microphones found"),
        },
    );
    shell.page.add(&outputs.group);
    shell.page.add(&inputs.group);
    outputs.group.set_visible(false);
    inputs.group.set_visible(false);

    let (banner, toast, retry_proxy) =
        (shell.banner.clone(), shell.root.downgrade(), proxy.clone());
    let owner: gtk::Widget = shell.root.clone().upcast();
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        let running = state["status"] == "running";
        for side in [&outputs, &inputs] {
            side.group.set_visible(running);
            side.group.set_sensitive(is_live(&state));
            side.update(&state);
        }
    });
    shell.root.upcast()
}
