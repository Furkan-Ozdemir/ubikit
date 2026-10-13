// SPDX-License-Identifier: GPL-3.0-or-later
//! First-run wizard: welcome, a starting preset, permissions (only when the
//! choice needs any), done.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::catalog::ROOT_SCHEMA;
use ubikit_core::settings::KEY_HAS_ONBOARDED;

use crate::client::{self, Catalog, UbikitProxy};
use crate::{labels, schemas, window, APP_ID};

thread_local! {
    /// The open wizard; the window's closures only hold weak references.
    static WIZARD: RefCell<Option<Rc<Wizard>>> = const { RefCell::new(None) };
}

struct Wizard {
    app: adw::Application,
    window: adw::Window,
    nav: adw::NavigationView,
    toast: adw::ToastOverlay,
    proxy: RefCell<Option<UbikitProxy<'static>>>,
    catalog: RefCell<Option<Catalog>>,
    /// The chosen preset; `None` means "I'll choose myself".
    choice: RefCell<Option<String>>,
    /// True while an async step runs, so repeated clicks are ignored.
    busy: Cell<bool>,
}

/// Shows the wizard, or the one that is already open.
pub fn present(app: &adw::Application) {
    if let Some(wizard) = WIZARD.with(|w| w.borrow().clone()) {
        wizard.window.present();
        return;
    }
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
        busy: Cell::new(false),
    });
    wizard.nav.add(&wizard.welcome_page());
    WIZARD.with(|w| *w.borrow_mut() = Some(wizard.clone()));
    window.connect_close_request(|_| {
        // Take first so the wizard drops outside the thread-local borrow.
        let wizard = WIZARD.with(|w| w.borrow_mut().take());
        drop(wizard);
        glib::Propagation::Proceed
    });
    window.present();
}

trait NoGoingBack {
    /// A preset is already applied past this page, so Back is disabled.
    fn with_can_pop(self, can_pop: bool) -> Self;
}

impl NoGoingBack for adw::NavigationPage {
    fn with_can_pop(self, can_pop: bool) -> Self {
        self.set_can_pop(can_pop);
        self
    }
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
    /// Runs one async step unless another is still in flight.
    fn run<F: Future<Output = ()> + 'static>(self: &Rc<Self>, step: fn(Rc<Self>) -> F) {
        if self.busy.replace(true) {
            return;
        }
        let wizard = self.clone();
        glib::spawn_future_local(async move {
            step(wizard.clone()).await;
            wizard.busy.set(false);
        });
    }

    fn toast_error(&self, message: &str) {
        self.toast
            .add_toast(adw::Toast::new(&glib::markup_escape_text(message)));
    }

    /// The cached service proxy and catalog, connecting and loading on first use.
    async fn ensure_service(self: &Rc<Self>) -> Result<(UbikitProxy<'static>, Catalog), String> {
        let cached = (self.proxy.borrow().clone(), self.catalog.borrow().clone());
        if let (Some(proxy), Some(catalog)) = cached {
            return Ok((proxy, catalog));
        }
        let known = self.proxy.borrow().clone();
        let proxy = match known {
            Some(proxy) => proxy,
            None => {
                let proxy = client::connect().await?;
                *self.proxy.borrow_mut() = Some(proxy.clone());
                proxy
            }
        };
        let catalog = client::load_catalog(&proxy).await?;
        *self.catalog.borrow_mut() = Some(catalog.clone());
        Ok((proxy, catalog))
    }

    /// "Get Started": loads the catalog, then shows the preset page; without
    /// the service only "I'll Choose Myself" is offered.
    async fn start(self: Rc<Self>) {
        if let Err(e) = self.ensure_service().await {
            eprintln!("ubikit-settings: wizard cannot reach the service: {e}");
            self.toast_error(&e);
        }
        self.nav.push(&self.preset_page());
    }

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
                    wizard.run(Wizard::start);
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
                .use_markup(false)
                .title(title)
                .subtitle(subtitle)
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
                    wizard.run(Wizard::apply_choice);
                }
            },
        )
    }

    async fn apply_choice(self: Rc<Self>) {
        let choice = self.choice.borrow().clone();
        let mut permissions = Vec::new();
        if let Some(id) = &choice {
            let (proxy, catalog) = match self.ensure_service().await {
                Ok(service) => service,
                Err(e) => {
                    eprintln!("ubikit-settings: wizard cannot reach the service: {e}");
                    self.toast_error(&e);
                    return;
                }
            };
            if let Err(e) = proxy.apply_preset(id).await {
                let message = client::error_text(&e);
                eprintln!("ubikit-settings: cannot apply preset {id}: {message}");
                self.toast_error(&message);
                return;
            }
            permissions = catalog.preset_permissions(id);
        }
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
        .with_can_pop(false)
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
        .with_can_pop(false)
    }

    fn finish(&self) {
        match schemas::open(ROOT_SCHEMA) {
            Some(settings) => {
                if let Err(e) = settings.set_boolean(KEY_HAS_ONBOARDED, true) {
                    eprintln!("ubikit-settings: cannot save the setup state: {e}");
                }
                gio::Settings::sync();
            }
            None => eprintln!(
                "ubikit-settings: schema {ROOT_SCHEMA} is not installed; setup state not saved"
            ),
        }
        // Open the hub before closing so the app keeps a window.
        if self.choice.borrow().is_none() {
            window::present(&self.app, "hub");
        }
        self.window.close();
    }
}
