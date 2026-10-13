// SPDX-License-Identifier: GPL-3.0-or-later
//! The "new features in your preset" offer (§2.6) above the Features hub.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::catalog::ROOT_SCHEMA;
use ubikit_core::settings::{KEY_LAST_PRESET, KEY_PRESET_OFFERED};

use crate::client::{self, Catalog, UbikitProxy};
use crate::i18n::fill;
use crate::schemas;

/// Features of the last preset that exist now, are not installed and were
/// never offered (§2.6): presets[last].features ∩ implemented − installed − offered.
pub fn pending_offer(catalog: &Catalog, last_preset: &str, offered: &[String]) -> Vec<String> {
    let Some(preset) = catalog.presets.iter().find(|p| p.id == last_preset) else {
        return Vec::new();
    };
    preset
        .features
        .iter()
        .filter(|id| {
            catalog
                .features
                .iter()
                .any(|f| &f.id == *id && f.implemented && !f.installed)
                && !offered.contains(id)
        })
        .cloned()
        .collect()
}

pub struct OfferRow {
    group: adw::PreferencesGroup,
    row: adw::ActionRow,
    settings: Option<gio::Settings>,
    pending: Rc<RefCell<Vec<String>>>,
}

impl OfferRow {
    pub fn new(proxy: UbikitProxy<'static>, toast: &adw::ToastOverlay) -> OfferRow {
        let row = adw::ActionRow::builder().use_markup(false).build();
        let install = gtk::Button::builder()
            .label(gettext("Install"))
            .css_classes(["suggested-action"])
            .valign(gtk::Align::Center)
            .build();
        let later = gtk::Button::builder()
            .label(gettext("Not Now"))
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .build();
        row.add_suffix(&later);
        row.add_suffix(&install);
        let group = adw::PreferencesGroup::builder().visible(false).build();
        group.add(&row);

        let settings = schemas::open(ROOT_SCHEMA);
        let pending = Rc::new(RefCell::new(Vec::<String>::new()));
        // Hides the row and records the pending features as offered.
        let dismiss = {
            let (pending, settings, group) = (pending.clone(), settings.clone(), group.clone());
            Rc::new(move || {
                let ids = pending.take();
                if let Some(settings) = &settings {
                    mark_offered(settings, &ids);
                }
                group.set_visible(false);
                ids
            })
        };
        let not_now = dismiss.clone();
        later.connect_clicked(move |_| {
            not_now();
        });
        let toast = toast.clone();
        install.connect_clicked(move |_| {
            let ids = dismiss();
            let (proxy, toast) = (proxy.clone(), toast.clone());
            glib::spawn_future_local(async move {
                for id in ids {
                    if let Err(e) = proxy.set_installed(&id, true).await {
                        toast.add_toast(adw::Toast::new(&glib::markup_escape_text(
                            &client::error_text(&e),
                        )));
                    }
                }
            });
        });
        OfferRow {
            group,
            row,
            settings,
            pending,
        }
    }

    pub fn widget(&self) -> adw::PreferencesGroup {
        self.group.clone()
    }

    /// Recomputes the offer from the catalog and the root settings.
    pub fn update(&self, catalog: &Catalog) {
        let pending = self.settings.as_ref().map_or_else(Vec::new, |settings| {
            let last = settings.string(KEY_LAST_PRESET);
            let offered: Vec<String> = settings
                .strv(KEY_PRESET_OFFERED)
                .iter()
                .map(|s| s.to_string())
                .collect();
            pending_offer(catalog, &last, &offered)
        });
        let names: Vec<&str> = pending
            .iter()
            .filter_map(|id| catalog.features.iter().find(|f| &f.id == id))
            .map(|f| f.name.as_str())
            .collect();
        self.row.set_title(&fill(
            &gettext("New features were added to your preset: {}"),
            &[&names.join(", ")],
        ));
        self.group.set_visible(!pending.is_empty());
        *self.pending.borrow_mut() = pending;
    }
}

/// Adds `ids` to `preset-offered`, keeping what is already there.
fn mark_offered(settings: &gio::Settings, ids: &[String]) {
    let mut offered: Vec<String> = settings
        .strv(KEY_PRESET_OFFERED)
        .iter()
        .map(|s| s.to_string())
        .collect();
    for id in ids {
        if !offered.contains(id) {
            offered.push(id.clone());
        }
    }
    let refs: Vec<&str> = offered.iter().map(String::as_str).collect();
    if let Err(e) = settings.set_strv(KEY_PRESET_OFFERED, refs.as_slice()) {
        eprintln!("ubikit-settings: cannot save {KEY_PRESET_OFFERED}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Catalog;
    use serde_json::json;
    use ubikit_core::runtime::Runtime;
    use ubikit_core::settings::MemoryBackend;

    fn catalog(implemented: &[&str], installed: &[&str]) -> Catalog {
        let mut v = Runtime::new(MemoryBackend::with_defaults(), Vec::new())
            .catalog_json(&|s: &str| s.to_string());
        for f in v["features"].as_array_mut().unwrap() {
            let id = f["id"].as_str().unwrap().to_string();
            f["implemented"] = json!(implemented.contains(&id.as_str()));
            f["installed"] = json!(installed.contains(&id.as_str()));
        }
        Catalog::parse(&v.to_string()).unwrap()
    }

    #[test]
    fn offers_new_implemented_features_of_the_last_preset_once() {
        let c = catalog(
            &["keep_awake", "mixer", "sound_output_switcher", "mic_mute"],
            &["keep_awake", "mixer"],
        );
        assert_eq!(
            pending_offer(&c, "essential", &[]),
            ["sound_output_switcher", "mic_mute"]
        );
        assert_eq!(
            pending_offer(&c, "essential", &["mic_mute".into()]),
            ["sound_output_switcher"]
        );
        assert!(pending_offer(&c, "", &[]).is_empty());
        assert!(pending_offer(&c, "battery", &[]).is_empty());
        assert!(pending_offer(&c, "nope", &[]).is_empty());
    }
}
