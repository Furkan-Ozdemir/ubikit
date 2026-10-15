// SPDX-License-Identifier: GPL-3.0-or-later
//! The Features hub: presets and an install switch for every feature.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;

use crate::client::{self, Catalog, FeatureInfo, UbikitProxy};
use crate::labels;
use crate::preset_offer::OfferRow;

type Installed = Rc<RefCell<HashMap<String, bool>>>;

pub struct Hub {
    page: adw::PreferencesPage,
    offer: OfferRow,
    rows: HashMap<String, (adw::ActionRow, gtk::Switch)>,
    /// What the service last reported (or what we just asked for). Switch
    /// handlers ignore changes that only mirror it.
    installed: Installed,
}

impl Hub {
    pub fn new(
        catalog: &Catalog,
        proxy: UbikitProxy<'static>,
        toast: &adw::ToastOverlay,
        reload: Rc<dyn Fn()>,
    ) -> Hub {
        let page = adw::PreferencesPage::new();
        let offer = OfferRow::new(proxy.clone(), toast);
        page.add(&offer.widget());
        page.add(&presets_group(catalog, &proxy, toast));
        let installed: Installed = Rc::new(RefCell::new(HashMap::new()));
        let mut rows = HashMap::new();
        for group in &catalog.groups {
            let section = adw::PreferencesGroup::builder()
                .title(glib::markup_escape_text(&group.name).as_str())
                .build();
            for feature in catalog.features.iter().filter(|f| f.group == group.id) {
                let row = adw::ActionRow::builder()
                    .name(format!("feature:{}", feature.id))
                    .use_markup(false)
                    .title(feature.name.as_str())
                    .subtitle(feature.description.as_str())
                    .build();
                match availability(feature) {
                    Availability::Unsupported => {
                        row.set_sensitive(false);
                        row.add_suffix(&badge(&gettext("Not available on Ubuntu"), "dim-label"));
                    }
                    Availability::Installable => {
                        row.add_suffix(&badges(feature));
                        let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
                        connect_install(&switch, &feature.id, &proxy, toast, &installed, &reload);
                        row.add_suffix(&switch);
                        row.set_activatable_widget(Some(&switch));
                        rows.insert(feature.id.clone(), (row.clone(), switch));
                    }
                    // Sensitive, so the description stays readable; no switch.
                    Availability::NotPlanned => {
                        row.add_suffix(&badges(feature));
                        row.add_suffix(&badge(&labels::unplanned(), "dim-label"));
                    }
                    Availability::ComingSoon(phase) => {
                        row.add_suffix(&badges(feature));
                        row.add_suffix(&badge(&labels::phase(phase), "accent"));
                    }
                }
                section.add(&row);
            }
            page.add(&section);
        }
        let hub = Hub {
            page,
            offer,
            rows,
            installed,
        };
        hub.update(catalog);
        hub
    }

    pub fn widget(&self) -> gtk::Widget {
        self.page.clone().upcast()
    }

    /// Mirrors installed states and start errors without rebuilding the page,
    /// so the scroll position survives.
    pub fn update(&self, catalog: &Catalog) {
        self.offer.update(catalog);
        for feature in &catalog.features {
            let Some((row, switch)) = self.rows.get(&feature.id) else {
                continue;
            };
            self.installed
                .borrow_mut()
                .insert(feature.id.clone(), feature.installed);
            switch.set_active(feature.installed);
            match feature.error_message() {
                Some(message) => row.set_subtitle(&format!("{} — {message}", feature.description)),
                None => row.set_subtitle(&feature.description),
            }
        }
    }
}

/// What a hub row offers for a catalog entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Availability {
    Unsupported,
    Installable,
    NotPlanned,
    ComingSoon(u8),
}

fn availability(feature: &FeatureInfo) -> Availability {
    if feature.support == "none" {
        Availability::Unsupported
    } else if feature.implemented {
        Availability::Installable
    } else if !feature.planned {
        Availability::NotPlanned
    } else {
        Availability::ComingSoon(feature.phase)
    }
}

fn connect_install(
    switch: &gtk::Switch,
    id: &str,
    proxy: &UbikitProxy<'static>,
    toast: &adw::ToastOverlay,
    installed: &Installed,
    reload: &Rc<dyn Fn()>,
) {
    let (id, proxy, toast, installed, reload) = (
        id.to_string(),
        proxy.clone(),
        toast.clone(),
        installed.clone(),
        reload.clone(),
    );
    switch.connect_state_set(move |_, on| {
        if installed.borrow().get(&id) == Some(&on) {
            return glib::Propagation::Proceed;
        }
        installed.borrow_mut().insert(id.clone(), on);
        let (id, proxy, toast, reload) = (id.clone(), proxy.clone(), toast.clone(), reload.clone());
        glib::spawn_future_local(async move {
            // Success arrives as CatalogChanged; on failure, show why and resync.
            if let Err(e) = proxy.set_installed(&id, on).await {
                toast.add_toast(adw::Toast::new(&glib::markup_escape_text(
                    &client::error_text(&e),
                )));
                reload();
            }
        });
        glib::Propagation::Proceed
    });
}

fn presets_group(
    catalog: &Catalog,
    proxy: &UbikitProxy<'static>,
    toast: &adw::ToastOverlay,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .name("hub-presets")
        .title(gettext("Presets"))
        .description(gettext(
            "A starting point. Applying one installs its features and uninstalls the rest; their settings are kept.",
        ))
        .build();
    for preset in &catalog.presets {
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(preset.name.as_str())
            .subtitle(preset.description.as_str())
            .build();
        let apply = gtk::Button::builder()
            .label(gettext("Apply"))
            .valign(gtk::Align::Center)
            .build();
        let (id, proxy, toast) = (preset.id.clone(), proxy.clone(), toast.clone());
        apply.connect_clicked(move |_| {
            let (id, proxy, toast) = (id.clone(), proxy.clone(), toast.clone());
            glib::spawn_future_local(async move {
                let text = match proxy.apply_preset(&id).await {
                    Ok(()) => gettext("Preset applied"),
                    Err(e) => client::error_text(&e),
                };
                toast.add_toast(adw::Toast::new(&glib::markup_escape_text(&text)));
            });
        });
        row.add_suffix(&apply);
        group.add(&row);
    }
    group
}

fn badge(text: &str, class: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .css_classes(["caption", class])
        .valign(gtk::Align::Center)
        .build()
}

fn badges(feature: &FeatureInfo) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_valign(gtk::Align::Center);
    row.append(&badge(&labels::energy(&feature.energy), "dim-label"));
    for permission in &feature.permissions {
        row.append(&badge(&labels::permission(permission), "warning"));
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn feature(support: &str, implemented: bool, planned: bool, phase: u8) -> FeatureInfo {
        FeatureInfo {
            id: "x".into(),
            group: "mouse_keyboard".into(),
            energy: "idle".into(),
            permissions: Vec::new(),
            support: support.into(),
            phase,
            implemented,
            planned,
            name: "X".into(),
            description: "x".into(),
            installed: false,
            state: json!({"status": "stopped"}),
        }
    }

    #[test]
    fn rows_show_install_coming_soon_not_planned_or_unsupported() {
        assert_eq!(
            availability(&feature("none", false, true, 5)),
            Availability::Unsupported
        );
        assert_eq!(
            availability(&feature("full", true, true, 5)),
            Availability::Installable
        );
        assert_eq!(
            availability(&feature("partial", false, false, 4)),
            Availability::NotPlanned
        );
        assert_eq!(
            availability(&feature("partial", false, true, 3)),
            Availability::ComingSoon(3)
        );
        // Unsupported wins even for a dropped phase.
        assert_eq!(
            availability(&feature("none", false, false, 4)),
            Availability::Unsupported
        );
    }
}
