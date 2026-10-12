// SPDX-License-Identifier: GPL-3.0-or-later
//! First-run wizard: welcome, a starting preset, permissions (only when the
//! choice needs any), done.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::catalog::ROOT_SCHEMA;
use ubikit_core::settings::KEY_HAS_ONBOARDED;

use crate::client::{self, Catalog, UbikitProxy};
use crate::{labels, schemas, window, APP_ID};

struct Wizard {
    app: adw::Application,
    window: adw::Window,
    nav: adw::NavigationView,
    toast: adw::ToastOverlay,
    proxy: RefCell<Option<UbikitProxy<'static>>>,
    catalog: RefCell<Option<Catalog>>,
    /// The chosen preset; `None` means "I'll choose myself".
    choice: RefCell<Option<String>>,
}

pub fn present(app: &adw::Application) {
    let nav = adw::NavigationView::new();
    let toast = adw::ToastOverlay::new();
    toast.set_child(Some(&nav));
    let window = adw::Window::builder()
        .application(app)
        .title(gettext("Welcome to Ubikit"))
        .default_width(560)
        .default_height(600)
        .content(&toast)
        .build();
    let wizard = Rc::new(Wizard {
        app: app.clone(),
        window: window.clone(),
        nav,
        toast,
        proxy: RefCell::new(None),
        catalog: RefCell::new(None),
        choice: RefCell::new(None),
    });
    wizard.nav.add(&wizard.welcome_page());
    window.present();

    let weak = Rc::downgrade(&wizard);
    glib::spawn_future_local(async move {
        let Ok(proxy) = client::connect().await else {
            return;
        };
        let catalog = client::load_catalog(&proxy).await.ok();
        if let Some(wizard) = weak.upgrade() {
            *wizard.proxy.borrow_mut() = Some(proxy);
            *wizard.catalog.borrow_mut() = catalog;
        }
    });
}

/// One wizard step: content with a single action button underneath.
fn step(
    tag: &str,
    title: &str,
    content: &impl IsA<gtk::Widget>,
    action: &str,
    on_action: impl Fn() + 'static,
) -> adw::NavigationPage {
    let button = gtk::Button::builder()
        .label(action)
        .css_classes(["pill", "suggested-action"])
        .halign(gtk::Align::Center)
        .margin_top(12)
        .margin_bottom(24)
        .build();
    button.connect_clicked(move |_| on_action());
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(content));
    view.add_bottom_bar(&button);
    adw::NavigationPage::builder()
        .tag(tag)
        .title(title)
        .child(&view)
        .build()
}

impl Wizard {
    fn welcome_page(self: &Rc<Self>) -> adw::NavigationPage {
        let status = adw::StatusPage::builder()
            .icon_name(APP_ID)
            .title(gettext("Welcome to Ubikit"))
            .description(gettext(
                "One top bar menu for the tools you choose. Install only what you use; nothing leaves your computer.",
            ))
            .build();
        let weak = Rc::downgrade(self);
        step(
            "welcome",
            &gettext("Welcome"),
            &status,
            &gettext("Get Started"),
            move || {
                if let Some(wizard) = weak.upgrade() {
                    wizard.nav.push(&wizard.preset_page());
                }
            },
        )
    }

    fn preset_page(self: &Rc<Self>) -> adw::NavigationPage {
        let mut options: Vec<(Option<String>, String, String)> = self
            .catalog
            .borrow()
            .as_ref()
            .map(|c| {
                c.presets
                    .iter()
                    .map(|p| (Some(p.id.clone()), p.name.clone(), p.description.clone()))
                    .collect()
            })
            .unwrap_or_default();
        options.push((
            None,
            gettext("I'll Choose Myself"),
            gettext("Start empty and pick features in the Features hub."),
        ));
        *self.choice.borrow_mut() = options[0].0.clone();

        let group = adw::PreferencesGroup::builder()
            .title(gettext("How do you want to start?"))
            .description(gettext("You can install or remove any feature later."))
            .build();
        let mut leader: Option<gtk::CheckButton> = None;
        for (id, title, subtitle) in options {
            let check = gtk::CheckButton::builder()
                .valign(gtk::Align::Center)
                .build();
            if let Some(first) = leader.as_ref() {
                check.set_group(Some(first));
            } else {
                check.set_active(true);
                leader = Some(check.clone());
            }
            let weak = Rc::downgrade(self);
            check.connect_toggled(move |button| {
                if let (true, Some(wizard)) = (button.is_active(), weak.upgrade()) {
                    *wizard.choice.borrow_mut() = id.clone();
                }
            });
            let row = adw::ActionRow::builder()
                .title(title)
                .subtitle(subtitle)
                .use_markup(false)
                .activatable_widget(&check)
                .build();
            row.add_prefix(&check);
            group.add(&row);
        }
        let page = adw::PreferencesPage::new();
        page.add(&group);
        let weak = Rc::downgrade(self);
        step(
            "preset",
            &gettext("Choose a Start"),
            &page,
            &gettext("Continue"),
            move || {
                if let Some(wizard) = weak.upgrade() {
                    glib::spawn_future_local(wizard.apply_choice());
                }
            },
        )
    }

    async fn apply_choice(self: Rc<Self>) {
        let choice = self.choice.borrow().clone();
        let proxy = self.proxy.borrow().clone();
        match (&choice, proxy) {
            (Some(id), Some(proxy)) => {
                if let Err(e) = proxy.apply_preset(id).await {
                    self.toast
                        .add_toast(adw::Toast::new(&glib::markup_escape_text(
                            &client::error_text(&e),
                        )));
                    return;
                }
            }
            (Some(_), None) => {
                self.toast.add_toast(adw::Toast::new(&gettext(
                    "The Ubikit service is not running. Try again, or choose “I'll Choose Myself”.",
                )));
                return;
            }
            (None, _) => {}
        }
        let permissions = match (&choice, self.catalog.borrow().as_ref()) {
            (Some(id), Some(catalog)) => catalog.preset_permissions(id),
            _ => Vec::new(),
        };
        let next = if permissions.is_empty() {
            self.done_page()
        } else {
            self.permissions_page(&permissions)
        };
        self.nav.push(&next);
    }

    fn permissions_page(self: &Rc<Self>, permissions: &[String]) -> adw::NavigationPage {
        let list = permissions
            .iter()
            .map(|p| format!("• {}", labels::permission(p)))
            .collect::<Vec<_>>()
            .join("\n");
        let text = format!(
            "{}\n\n{list}",
            gettext("These features need extra access. Ubikit asks for each one when you turn the feature on.")
        );
        let status = adw::StatusPage::builder()
            .icon_name("security-medium-symbolic")
            .title(gettext("Permissions"))
            .description(glib::markup_escape_text(&text))
            .build();
        let weak = Rc::downgrade(self);
        step(
            "permissions",
            &gettext("Permissions"),
            &status,
            &gettext("Continue"),
            move || {
                if let Some(wizard) = weak.upgrade() {
                    wizard.nav.push(&wizard.done_page());
                }
            },
        )
    }

    fn done_page(self: &Rc<Self>) -> adw::NavigationPage {
        let status = adw::StatusPage::builder()
            .icon_name("emblem-ok-symbolic")
            .title(gettext("All Set"))
            .description(gettext(
                "Ubikit lives in the top bar. Open its menu to use your features, or open Ubikit Settings to install more.",
            ))
            .build();
        let weak = Rc::downgrade(self);
        step(
            "done",
            &gettext("All Set"),
            &status,
            &gettext("Finish"),
            move || {
                if let Some(wizard) = weak.upgrade() {
                    wizard.finish();
                }
            },
        )
    }

    fn finish(&self) {
        if let Some(settings) = schemas::open(ROOT_SCHEMA) {
            if let Err(e) = settings.set_boolean(KEY_HAS_ONBOARDED, true) {
                eprintln!("ubikit-settings: cannot save the setup state: {e}");
            }
            gio::Settings::sync();
        }
        // Open the hub before closing so the app keeps a window.
        if self.choice.borrow().is_none() {
            window::present(&self.app, "hub");
        }
        self.window.close();
    }
}
