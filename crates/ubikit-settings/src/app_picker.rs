// SPDX-License-Identifier: GPL-3.0-or-later
//! Choosing an installed app (spec §17.1).

use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::clipboard::paste_rules::app_key;
use ubikit_core::text::fold;

// `name` and `icon` are read by the pages of Tasks 13 and 17.
#[allow(dead_code)]
pub struct PickedApp {
    pub key: String,
    pub name: String,
    pub icon: Option<gio::Icon>,
}

/// The app key of a desktop id (`paste_rules::app_key`, shared with the shell).
pub fn key_for_desktop_id(id: &str) -> String {
    app_key(id)
}

/// Indexes of `apps` (`(key, name)`) whose name or key contains `query`
/// (folded), without the excluded keys, sorted by folded name.
pub fn matching(apps: &[(String, String)], query: &str, exclude: &[String]) -> Vec<usize> {
    let q = fold(query.trim());
    let mut found: Vec<usize> = apps
        .iter()
        .enumerate()
        .filter(|(_, (key, name))| {
            !exclude.contains(key) && (q.is_empty() || fold(name).contains(&q) || key.contains(&q))
        })
        .map(|(i, _)| i)
        .collect();
    found.sort_by_key(|i| fold(&apps[*i].1));
    found
}

/// Visible desktop apps as `(key, name, icon)`, one per key.
fn installed_apps() -> Vec<(String, String, Option<gio::Icon>)> {
    let mut out: Vec<(String, String, Option<gio::Icon>)> = Vec::new();
    for app in gio::AppInfo::all() {
        if !app.should_show() {
            continue;
        }
        let Some(id) = app.id() else {
            continue;
        };
        let key = key_for_desktop_id(&id);
        if key.is_empty() || out.iter().any(|(k, _, _)| *k == key) {
            continue;
        }
        out.push((key, app.display_name().to_string(), app.icon()));
    }
    out
}

/// Name and icon to show for an app key; unknown keys (WM classes) show as is.
pub fn app_display(key: &str) -> (String, Option<gio::Icon>) {
    installed_apps()
        .into_iter()
        .find(|(k, _, _)| k == key)
        .map(|(_, name, icon)| (name, icon))
        .unwrap_or_else(|| (key.to_string(), None))
}

fn app_row(name: &str, key: &str, icon: Option<&gio::Icon>) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(name)
        .subtitle(key)
        .activatable(true)
        .build();
    let image = match icon {
        Some(icon) => gtk::Image::from_gicon(icon),
        None => gtk::Image::from_icon_name("application-x-executable-symbolic"),
    };
    image.set_pixel_size(32);
    row.add_prefix(&image);
    row
}

/// A dialog over `parent` listing installed apps (minus `exclude`) with a
/// search field and a manual id entry; `on_pick` gets the chosen app.
pub fn pick_app(
    parent: &impl IsA<gtk::Widget>,
    exclude: &[String],
    on_pick: impl Fn(PickedApp) + 'static,
) {
    let apps = Rc::new(installed_apps());
    let pairs: Rc<Vec<(String, String)>> = Rc::new(
        apps.iter()
            .map(|(k, n, _)| (k.clone(), n.clone()))
            .collect(),
    );
    let exclude: Rc<Vec<String>> = Rc::new(exclude.to_vec());
    let on_pick: Rc<dyn Fn(PickedApp)> = Rc::new(on_pick);

    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Search apps"))
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .valign(gtk::Align::Start)
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    let manual = adw::EntryRow::builder()
        .title(gettext("Enter an ID manually"))
        .show_apply_button(true)
        .build();
    let manual_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    manual_list.append(&manual);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.append(&search);
    content.append(&scroller);
    content.append(&manual_list);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .title(gettext("Choose an App"))
        .content_width(420)
        .content_height(560)
        .child(&toolbar)
        .build();

    let fill_list = {
        let (list, apps, pairs, exclude, on_pick, dialog) = (
            list.downgrade(),
            apps.clone(),
            pairs.clone(),
            exclude.clone(),
            on_pick.clone(),
            dialog.downgrade(),
        );
        move |query: &str| {
            let Some(list) = list.upgrade() else {
                return;
            };
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            for i in matching(&pairs, query, &exclude) {
                let (key, name, icon) = &apps[i];
                let row = app_row(name, key, icon.as_ref());
                let (on_pick, dialog, picked) = (
                    on_pick.clone(),
                    dialog.clone(),
                    PickedApp {
                        key: key.clone(),
                        name: name.clone(),
                        icon: icon.clone(),
                    },
                );
                let picked = std::cell::RefCell::new(Some(picked));
                row.connect_activated(move |_| {
                    if let Some(app) = picked.borrow_mut().take() {
                        on_pick(app);
                    }
                    if let Some(d) = dialog.upgrade() {
                        d.close();
                    }
                });
                list.append(&row);
            }
        }
    };
    fill_list("");
    search.connect_search_changed(move |entry| fill_list(&entry.text()));

    let (on_manual, manual_dialog) = (on_pick.clone(), dialog.downgrade());
    manual.connect_apply(move |entry| {
        let key = key_for_desktop_id(&entry.text());
        if key.is_empty() {
            return;
        }
        on_manual(PickedApp {
            name: key.clone(),
            key,
            icon: None,
        });
        if let Some(d) = manual_dialog.upgrade() {
            d.close();
        }
    });
    dialog.present(Some(parent.as_ref()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> Vec<(String, String)> {
        vec![
            ("org.gnome.texteditor".into(), "Text Editor".into()),
            ("firefox_firefox".into(), "Firefox".into()),
            ("org.keepassxc.keepassxc".into(), "KeePassXC".into()),
            ("org.gnome.nautilus".into(), "Dosyalar".into()),
        ]
    }

    #[test]
    fn keys_are_app_keys_of_desktop_ids() {
        assert_eq!(
            key_for_desktop_id("org.gnome.TextEditor.desktop"),
            "org.gnome.texteditor"
        );
        assert_eq!(
            key_for_desktop_id(" Firefox_Firefox.desktop "),
            "firefox_firefox"
        );
    }

    #[test]
    fn matching_searches_names_and_keys_skips_excluded_and_sorts_by_name() {
        let a = apps();
        assert_eq!(matching(&a, "", &[]), vec![3, 1, 2, 0]);
        assert_eq!(matching(&a, "pass", &[]), vec![2]);
        assert_eq!(matching(&a, "texteditor", &[]), vec![0]);
        assert_eq!(matching(&a, "DOSYA", &[]), vec![3]);
        assert_eq!(
            matching(&a, "", &["firefox_firefox".to_string()]),
            vec![3, 2, 0]
        );
    }
}
