// SPDX-License-Identifier: GPL-3.0-or-later
//! Clean URL settings (Phase 5 spec §17.4): the switch with "Active now",
//! the last cleaned link, a manual cleaner, the panel card switch and the
//! cleaning rules (built-in tables from ubikit-core, user differences in
//! the three list keys).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use serde_json::{json, Value};
use ubikit_core::catalog::schema_id;
use ubikit_core::settings::{
    UC_CUSTOM_PARAMETERS, UC_DISABLED_PARAMETERS, UC_SHOW_IN_PANEL, UC_SITE_PARAMETERS,
};
use ubikit_core::url_clean::{rule_groups, site_key, validate_name, Rules};

use crate::client::UbikitProxy;
use crate::i18n::fill;
use crate::live;
use crate::schemas;

const ID: &str = "url_cleaner";

fn pair(site: Option<&str>, name: &str) -> String {
    format!("{}|{name}", site.unwrap_or(""))
}

/// `disabled-parameters` with the `site|name` pairs of `names` turned off
/// (`off = true`) or back on; sorted, no duplicates.
pub fn with_disabled(
    disabled: &[String],
    site: Option<&str>,
    names: &[&str],
    off: bool,
) -> Vec<String> {
    let targets: Vec<String> = names.iter().map(|n| pair(site, n)).collect();
    let mut out: Vec<String> = disabled
        .iter()
        .filter(|e| !targets.contains(e))
        .cloned()
        .collect();
    if off {
        out.extend(targets);
    }
    out.sort();
    out.dedup();
    out
}

/// New `(custom-parameters, site-parameters)` with `raw` added to all sites
/// (`site = None`) or one site; the error is the inline message.
pub fn added(
    custom: &[String],
    sites: &[String],
    site: Option<&str>,
    raw: &str,
) -> Result<(Vec<String>, Vec<String>), String> {
    let name = validate_name(raw)
        .ok_or_else(|| gettext("A name cannot be empty or contain spaces, |, a comma, & or =."))?;
    let (mut custom, mut sites) = (custom.to_vec(), sites.to_vec());
    match site {
        None => custom.push(name),
        Some(s) => sites.push(pair(Some(s), &name)),
    }
    custom.sort();
    custom.dedup();
    sites.sort();
    sites.dedup();
    Ok((custom, sites))
}

pub fn removed(
    custom: &[String],
    sites: &[String],
    site: Option<&str>,
    name: &str,
) -> (Vec<String>, Vec<String>) {
    match site {
        None => (
            custom.iter().filter(|c| *c != name).cloned().collect(),
            sites.to_vec(),
        ),
        Some(s) => {
            let target = pair(Some(s), name);
            (
                custom.to_vec(),
                sites.iter().filter(|e| **e != target).cloned().collect(),
            )
        }
    }
}

pub fn parameter_count(n: usize) -> String {
    fill(
        &ngettext("{} parameter", "{} parameters", n as u32),
        &[&n.to_string()],
    )
}

/// §9.4 statuses of the manual cleaner.
pub fn status_text(outcome: &str, removed: &[String]) -> String {
    match outcome {
        "not_a_url" => gettext("Paste a valid URL."),
        "unchanged" => gettext("Nothing to clean."),
        "rewritten" => gettext("URL cleaned."),
        "removed" => fill(&gettext("Removed: {}"), &[&removed.join(", ")]),
        _ => String::new(),
    }
}

pub fn last_text(state: &Value) -> String {
    let removed: Vec<&str> = state["last_removed"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if removed.is_empty() {
        gettext("No link cleaned yet")
    } else {
        fill(&gettext("Removed: {}"), &[&removed.join(", ")])
    }
}

/// One expander of the rules list: `(name, built-in, enabled)` rows.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleRows {
    pub site: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub names: Vec<(String, bool, bool)>,
}

pub fn rule_rows(rules: &Rules) -> Vec<RuleRows> {
    rule_groups(rules)
        .into_iter()
        .map(|g| RuleRows {
            title: g.site.clone().unwrap_or_else(|| gettext("All sites")),
            subtitle: parameter_count(g.names.len()),
            site: g.site,
            names: g
                .names
                .into_iter()
                .map(|n| (n.name, n.builtin, n.enabled))
                .collect(),
        })
        .collect()
}

fn strv(settings: &gio::Settings, key: &str) -> Vec<String> {
    settings.strv(key).iter().map(|s| s.to_string()).collect()
}

fn write(settings: &gio::Settings, key: &str, value: Vec<String>) {
    if let Err(e) = settings.set_strv(key, value) {
        eprintln!("ubikit-settings: cannot save {key}: {e}");
    }
}

fn current_rules(settings: &gio::Settings) -> Rules {
    Rules::from_lists(
        &strv(settings, UC_CUSTOM_PARAMETERS),
        &strv(settings, UC_SITE_PARAMETERS),
        &strv(settings, UC_DISABLED_PARAMETERS),
    )
}

fn flat_button(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .build()
}

/// Rebuilds the expanders of the rules group from the stored lists.
fn fill_rules(
    group: &adw::PreferencesGroup,
    rows: &RefCell<Vec<adw::ExpanderRow>>,
    settings: &gio::Settings,
) {
    for row in rows.borrow_mut().drain(..) {
        group.remove(&row);
    }
    for g in rule_rows(&current_rules(settings)) {
        let expander = adw::ExpanderRow::builder()
            .use_markup(false)
            .title(g.title.as_str())
            .subtitle(g.subtitle.as_str())
            .build();
        let builtin: Vec<String> = g
            .names
            .iter()
            .filter(|(_, b, _)| *b)
            .map(|(n, _, _)| n.clone())
            .collect();
        if let (Some(site), false) = (&g.site, builtin.is_empty()) {
            let all_off = g.names.iter().filter(|(_, b, _)| *b).all(|(_, _, on)| !on);
            let toggle = gtk::Button::builder()
                .label(if all_off {
                    gettext("Turn on every rule for this site")
                } else {
                    gettext("Turn off every rule for this site")
                })
                .css_classes(["flat"])
                .valign(gtk::Align::Center)
                .build();
            let (s, site) = (settings.clone(), site.clone());
            toggle.connect_clicked(move |_| {
                let names: Vec<&str> = builtin.iter().map(String::as_str).collect();
                let d = strv(&s, UC_DISABLED_PARAMETERS);
                write(
                    &s,
                    UC_DISABLED_PARAMETERS,
                    with_disabled(&d, Some(&site), &names, !all_off),
                );
            });
            expander.add_suffix(&toggle);
        }
        for (name, is_builtin, enabled) in g.names {
            let (s, site) = (settings.clone(), g.site.clone());
            if is_builtin {
                let row = adw::SwitchRow::builder()
                    .use_markup(false)
                    .title(name.as_str())
                    .active(enabled)
                    .build();
                row.connect_active_notify(move |r| {
                    let d = strv(&s, UC_DISABLED_PARAMETERS);
                    let next = with_disabled(&d, site.as_deref(), &[name.as_str()], !r.is_active());
                    write(&s, UC_DISABLED_PARAMETERS, next);
                });
                expander.add_row(&row);
            } else {
                let row = adw::ActionRow::builder()
                    .use_markup(false)
                    .title(name.as_str())
                    .build();
                let delete = flat_button("user-trash-symbolic", &gettext("Delete name"));
                delete.connect_clicked(move |_| {
                    let (c, si) = removed(
                        &strv(&s, UC_CUSTOM_PARAMETERS),
                        &strv(&s, UC_SITE_PARAMETERS),
                        site.as_deref(),
                        &name,
                    );
                    write(&s, UC_CUSTOM_PARAMETERS, c);
                    write(&s, UC_SITE_PARAMETERS, si);
                });
                row.add_suffix(&delete);
                expander.add_row(&row);
            }
        }
        group.add(&expander);
        rows.borrow_mut().push(expander);
    }
}

pub fn build(proxy: UbikitProxy<'static>) -> gtk::Widget {
    let Some(settings) = schemas::open(&schema_id(ID)) else {
        return live::missing_settings();
    };
    let shell = live::shell();

    // The switch and the last cleaned link.
    let enabled = adw::SwitchRow::builder()
        .name("url-cleaner-enabled")
        .title(gettext("Clean URLs as you copy them"))
        .subtitle(gettext(
            "Removes tracking parameters from a link the moment it reaches the clipboard. Runs locally and uses no network.",
        ))
        .build();
    settings.bind("enabled", &enabled, "active").build();
    let active = gtk::Label::builder()
        .label(gettext("Active now"))
        .css_classes(["success", "caption"])
        .valign(gtk::Align::Center)
        .visible(false)
        .build();
    enabled.add_suffix(&active);
    let last = adw::ActionRow::builder()
        .name("url-cleaner-last")
        .use_markup(false)
        .title(gettext("Last cleaned"))
        .subtitle(gettext("No link cleaned yet"))
        .build();
    let top = adw::PreferencesGroup::builder()
        .title(gettext("Clean URL"))
        .build();
    top.add(&enabled);
    top.add(&last);
    shell.page.add(&top);

    // Manual cleaning (§9.4).
    let entry = adw::EntryRow::builder()
        .name("url-cleaner-clean-now")
        .title(gettext("Paste a URL"))
        .build();
    let paste = flat_button("edit-paste-symbolic", &gettext("Paste"));
    let copy = flat_button("edit-copy-symbolic", &gettext("Copy"));
    let clear = flat_button("edit-clear-symbolic", &gettext("Clear field"));
    entry.add_suffix(&paste);
    entry.add_suffix(&copy);
    entry.add_suffix(&clear);
    let status = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .margin_top(6)
        .build();
    let manual = adw::PreferencesGroup::builder()
        .title(gettext("Clean now"))
        .build();
    manual.add(&entry);
    manual.add(&status);
    shell.page.add(&manual);

    let cleaned: Rc<RefCell<Option<String>>> = Rc::default();
    let generation = Rc::new(Cell::new(0u64));
    {
        let (proxy, status, cleaned, generation) = (
            proxy.clone(),
            status.downgrade(),
            cleaned.clone(),
            generation.clone(),
        );
        entry.connect_changed(move |e| {
            let text = e.text().to_string();
            let call = generation.get() + 1;
            generation.set(call);
            cleaned.replace(None);
            if text.trim().is_empty() {
                if let Some(s) = status.upgrade() {
                    s.set_label("");
                }
                return;
            }
            let (proxy, status, cleaned, generation) = (
                proxy.clone(),
                status.clone(),
                cleaned.clone(),
                generation.clone(),
            );
            glib::spawn_future_local(async move {
                let result = live::invoke(&proxy, ID, "clean", json!({"text": text})).await;
                if generation.get() != call {
                    return;
                }
                let Some(s) = status.upgrade() else { return };
                match result {
                    Ok(r) => {
                        let removed: Vec<String> = r["removed"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(|v| v.as_str().map(String::from))
                                    .collect()
                            })
                            .unwrap_or_default();
                        s.set_label(&status_text(
                            r["outcome"].as_str().unwrap_or_default(),
                            &removed,
                        ));
                        cleaned.replace(r["text"].as_str().map(String::from));
                    }
                    Err(e) => s.set_label(&e),
                }
            });
        });
    }
    {
        let entry = entry.downgrade();
        paste.connect_clicked(move |button| {
            let entry = entry.clone();
            let clipboard = button.clipboard();
            glib::spawn_future_local(async move {
                if let (Ok(Some(text)), Some(e)) =
                    (clipboard.read_text_future().await, entry.upgrade())
                {
                    e.set_text(&text);
                }
            });
        });
    }
    {
        let (cleaned, status) = (cleaned.clone(), status.downgrade());
        copy.connect_clicked(move |button| {
            if let Some(text) = cleaned.borrow().as_deref() {
                button.clipboard().set_text(text);
                if let Some(s) = status.upgrade() {
                    s.set_label(&gettext("Copied."));
                }
            }
        });
    }
    {
        let entry = entry.downgrade();
        clear.connect_clicked(move |_| {
            if let Some(e) = entry.upgrade() {
                e.set_text("");
            }
        });
    }

    // The panel card.
    let panel = adw::SwitchRow::builder()
        .name("url-cleaner-show-in-panel")
        .title(gettext("Show in panel"))
        .subtitle(gettext(
            "Adds a link cleaning card to the Tools tab of the Ubikit menu.",
        ))
        .build();
    settings.bind(UC_SHOW_IN_PANEL, &panel, "active").build();
    let options = adw::PreferencesGroup::new();
    options.add(&panel);
    shell.page.add(&options);

    // Rules.
    let rules_group = adw::PreferencesGroup::builder()
        .name("url-cleaner-rules")
        .title(gettext("Cleaning rules"))
        .description(gettext(
            "A site adds these parameters to its own share links to track where a link came from. A name you turn off stays in the link.",
        ))
        .build();
    let rule_rows_now: Rc<RefCell<Vec<adw::ExpanderRow>>> = Rc::default();
    fill_rules(&rules_group, &rule_rows_now, &settings);
    shell.page.add(&rules_group);

    // Adding names and sites.
    let sites = gtk::StringList::new(&[]);
    sites.append(&gettext("All sites"));
    for g in rule_groups(&current_rules(&settings)).iter().skip(1) {
        if let Some(site) = &g.site {
            sites.append(site);
        }
    }
    let site_choice = adw::ComboRow::builder()
        .title(gettext("Site"))
        .model(&sites)
        .build();
    let add_name = adw::EntryRow::builder()
        .name("url-cleaner-add-name")
        .title(gettext("Add a name"))
        .show_apply_button(true)
        .build();
    let add_site = adw::EntryRow::builder()
        .name("url-cleaner-add-site")
        .title(gettext("Add a site"))
        .tooltip_text(gettext("A host, a www. address or a whole link."))
        .show_apply_button(true)
        .build();
    let add_status = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .margin_top(6)
        .build();
    let add_group = adw::PreferencesGroup::builder()
        .title(gettext("Add"))
        .description(gettext(
            "Write the name to the left of the = sign, for example utm_source.",
        ))
        .build();
    add_group.add(&site_choice);
    add_group.add(&add_name);
    add_group.add(&add_site);
    add_group.add(&add_status);
    shell.page.add(&add_group);
    {
        let (s, choice, sites, status) = (
            settings.clone(),
            site_choice.downgrade(),
            sites.clone(),
            add_status.downgrade(),
        );
        add_name.connect_apply(move |e| {
            let Some(choice) = choice.upgrade() else {
                return;
            };
            let selected = choice.selected();
            let site = (selected > 0)
                .then(|| sites.string(selected))
                .flatten()
                .map(|g| g.to_string());
            match added(
                &strv(&s, UC_CUSTOM_PARAMETERS),
                &strv(&s, UC_SITE_PARAMETERS),
                site.as_deref(),
                &e.text(),
            ) {
                Ok((c, si)) => {
                    write(&s, UC_CUSTOM_PARAMETERS, c);
                    write(&s, UC_SITE_PARAMETERS, si);
                    e.set_text("");
                    e.remove_css_class("error");
                    if let Some(l) = status.upgrade() {
                        l.set_label("");
                    }
                }
                Err(message) => {
                    e.add_css_class("error");
                    if let Some(l) = status.upgrade() {
                        l.set_label(&message);
                    }
                }
            }
        });
    }
    {
        let (choice, sites, status) = (
            site_choice.downgrade(),
            sites.clone(),
            add_status.downgrade(),
        );
        add_site.connect_apply(move |e| {
            let (Some(choice), Some(label)) = (choice.upgrade(), status.upgrade()) else {
                return;
            };
            match site_key(&e.text()) {
                Some(site) => {
                    let known = (0..sites.n_items())
                        .find(|i| sites.string(*i).is_some_and(|s| s.as_str() == site));
                    let index = known.unwrap_or_else(|| {
                        sites.append(&site);
                        sites.n_items() - 1
                    });
                    choice.set_selected(index);
                    e.set_text("");
                    e.remove_css_class("error");
                    label.set_label(&fill(&gettext("Now add a name for {}."), &[&site]));
                }
                None => {
                    e.add_css_class("error");
                    label.set_label(&gettext(
                        "Enter a host such as example.com, or paste a link.",
                    ));
                }
            }
        });
    }

    // Rebuild the rules when any list changes (also from another window).
    let weak_group = rules_group.downgrade();
    let rows_for_change = rule_rows_now.clone();
    let changed = settings.connect_changed(None, move |s, key| {
        if !matches!(
            key,
            UC_CUSTOM_PARAMETERS | UC_SITE_PARAMETERS | UC_DISABLED_PARAMETERS
        ) {
            return;
        }
        let (weak_group, rows, s) = (weak_group.clone(), rows_for_change.clone(), s.clone());
        glib::idle_add_local_once(move || {
            if let Some(group) = weak_group.upgrade() {
                fill_rules(&group, &rows, &s);
            }
        });
    });
    let settings_for_destroy = settings.clone();
    let changed = RefCell::new(Some(changed));
    shell.root.connect_destroy(move |_| {
        if let Some(id) = changed.take() {
            settings_for_destroy.disconnect(id);
        }
    });

    // Live state.
    let (banner, retry_proxy, toast) =
        (shell.banner.clone(), proxy.clone(), shell.root.downgrade());
    let owner: gtk::Widget = shell.root.clone().upcast();
    live::watch(proxy, ID, &owner, move |state| {
        let (retry_proxy, retry_toast) = (retry_proxy.clone(), toast.clone());
        live::show_status(&banner, &state, move || {
            live::send(&retry_proxy, ID, &retry_toast, "retry", json!({}));
        });
        active.set_visible(state["status"] == "running");
        last.set_subtitle(&last_text(&state));
    });
    shell.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn disabling_and_enabling_edits_one_pair() {
        let d = v(&["|fbclid"]);
        assert_eq!(
            with_disabled(&d, None, &["gclid"], true),
            v(&["|fbclid", "|gclid"])
        );
        assert_eq!(with_disabled(&d, None, &["fbclid"], false), v(&[]));
        assert_eq!(
            with_disabled(&d, Some("youtube.com"), &["si", "pp"], true),
            v(&["youtube.com|pp", "youtube.com|si", "|fbclid"])
        );
        assert_eq!(
            with_disabled(&d, None, &["fbclid"], true),
            d,
            "no duplicates"
        );
    }

    #[test]
    fn names_are_added_to_all_sites_or_one_site() {
        let (c, s) = added(&v(&["a"]), &v(&[]), None, " Ref ").unwrap();
        assert_eq!((c, s), (v(&["a", "ref"]), v(&[])));
        let (c, s) = added(&v(&[]), &v(&["x.org|b"]), Some("example.org"), "tag").unwrap();
        assert_eq!((c, s), (v(&[]), v(&["example.org|tag", "x.org|b"])));
        assert!(added(&v(&[]), &v(&[]), None, "a=b").is_err());
        let (c, s) = removed(&v(&["a", "ref"]), &v(&["example.org|tag"]), None, "ref");
        assert_eq!((c, s), (v(&["a"]), v(&["example.org|tag"])));
        let (c, s) = removed(
            &v(&["a"]),
            &v(&["example.org|tag"]),
            Some("example.org"),
            "tag",
        );
        assert_eq!((c, s), (v(&["a"]), v(&[])));
    }

    #[test]
    fn status_texts_follow_the_outcome() {
        assert_eq!(status_text("not_a_url", &[]), "Paste a valid URL.");
        assert_eq!(status_text("unchanged", &[]), "Nothing to clean.");
        assert_eq!(status_text("rewritten", &[]), "URL cleaned.");
        assert_eq!(
            status_text("removed", &v(&["utm_source", "fbclid"])),
            "Removed: utm_source, fbclid"
        );
        assert_eq!(
            last_text(&json!({"last_removed": []})),
            "No link cleaned yet"
        );
        assert_eq!(last_text(&json!({"last_removed": ["si"]})), "Removed: si");
        assert_eq!(parameter_count(1), "1 parameter");
        assert_eq!(parameter_count(4), "4 parameters");
    }

    #[test]
    fn rule_rows_come_from_the_core_groups() {
        let rules = Rules::from_lists(&v(&["ref"]), &v(&[]), &v(&["|gclid"]));
        let rows = rule_rows(&rules);
        assert_eq!(rows[0].title, "All sites");
        assert_eq!(rows[0].subtitle, "23 parameters");
        assert_eq!(rows[0].site, None);
        assert_eq!(rows[0].names[0], ("utm_*".to_string(), true, true));
        assert!(rows[0].names.contains(&("gclid".to_string(), true, false)));
        assert!(rows[0].names.contains(&("ref".to_string(), false, true)));
        assert_eq!(rows[1].site.as_deref(), Some("bilibili.com"));
        assert_eq!(rows.len(), 11);
    }
}
