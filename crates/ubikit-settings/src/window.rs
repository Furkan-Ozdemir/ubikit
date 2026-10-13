// SPDX-License-Identifier: GPL-3.0-or-later
//! The main window: a sidebar of pages and the selected page.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use futures_util::StreamExt;
use gettextrs::gettext;

use crate::client::{self, Catalog, UbikitProxy};
use crate::{audio_priority, general, hub, keep_awake, mic_mute, mixer, output_switcher};

thread_local! {
    static WINDOW: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct State {
    proxy: Option<UbikitProxy<'static>>,
    catalog: Option<Catalog>,
    error: Option<String>,
    page: String,
}

pub struct Ui {
    window: adw::ApplicationWindow,
    toast: adw::ToastOverlay,
    split: adw::NavigationSplitView,
    sidebar: gtk::ListBox,
    content: adw::NavigationPage,
    body: adw::ToolbarView,
    hub: RefCell<Option<hub::Hub>>,
    /// Sound pages by feature id: one catalog change must not rebuild the
    /// page the user is working on (focus, scroll, a drag in progress).
    pages: RefCell<HashMap<String, gtk::Widget>>,
    state: RefCell<State>,
}

/// Shows the main window on `page`, creating it on first use.
pub fn present(app: &adw::Application, page: &str) {
    let ui = WINDOW.with(|w| w.borrow().clone()).unwrap_or_else(|| {
        let ui = Ui::new(app);
        WINDOW.with(|w| *w.borrow_mut() = Some(ui.clone()));
        ui.connect();
        ui
    });
    ui.state.borrow_mut().page = page.to_string();
    ui.render();
    ui.window.present();
}

/// Sidebar pages: the hub, General, then each installed feature with settings.
pub fn sidebar_entries(catalog: Option<&Catalog>) -> Vec<(String, String)> {
    let mut entries = vec![
        ("hub".to_string(), gettext("Features")),
        ("general".to_string(), gettext("General")),
    ];
    if let Some(catalog) = catalog {
        entries.extend(catalog.pages().map(|f| (f.id.clone(), f.name.clone())));
    }
    entries
}

impl Ui {
    fn new(app: &adw::Application) -> Rc<Ui> {
        let sidebar = gtk::ListBox::builder()
            .css_classes(["navigation-sidebar"])
            .build();
        let sidebar_view = adw::ToolbarView::new();
        sidebar_view.add_top_bar(&adw::HeaderBar::new());
        sidebar_view.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .child(&sidebar)
                .vexpand(true)
                .build(),
        ));
        let sidebar_page = adw::NavigationPage::builder()
            .title("Ubikit")
            .child(&sidebar_view)
            .build();

        let body = adw::ToolbarView::new();
        body.add_top_bar(&adw::HeaderBar::new());
        let content = adw::NavigationPage::builder()
            .title(gettext("Features"))
            .child(&body)
            .build();

        let split = adw::NavigationSplitView::builder()
            .sidebar(&sidebar_page)
            .content(&content)
            .build();
        let toast = adw::ToastOverlay::new();
        toast.set_child(Some(&split));
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Ubikit")
            .default_width(920)
            .default_height(680)
            .width_request(360)
            .height_request(294)
            .content(&toast)
            .build();
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            600.0,
            adw::LengthUnit::Sp,
        ));
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        window.add_breakpoint(narrow);

        let ui = Rc::new(Ui {
            window,
            toast,
            split,
            sidebar,
            content,
            body,
            hub: RefCell::new(None),
            pages: RefCell::new(HashMap::new()),
            state: RefCell::new(State::default()),
        });
        let weak = Rc::downgrade(&ui);
        ui.sidebar.connect_row_activated(move |_, row| {
            let Some(ui) = weak.upgrade() else { return };
            ui.state.borrow_mut().page = row.widget_name().to_string();
            ui.split.set_show_content(true);
            ui.schedule_render();
        });
        ui.window.connect_close_request(|_| {
            WINDOW.with(|w| w.borrow_mut().take());
            glib::Propagation::Proceed
        });
        ui
    }

    /// Connects to ubikitd, loads the catalog and follows CatalogChanged.
    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let proxy = match client::connect().await {
                Ok(proxy) => proxy,
                Err(e) => {
                    if let Some(ui) = weak.upgrade() {
                        ui.state.borrow_mut().error = Some(e);
                        ui.render();
                    }
                    return;
                }
            };
            if let Some(ui) = weak.upgrade() {
                // The pages hold the old proxy, if there was one.
                ui.pages.borrow_mut().clear();
                ui.state.borrow_mut().proxy = Some(proxy.clone());
                ui.reload().await;
            }
            let Ok(mut changes) = proxy.receive_catalog_changed().await else {
                return;
            };
            while changes.next().await.is_some() {
                let Some(ui) = weak.upgrade() else { break };
                ui.reload().await;
            }
        });
    }

    async fn reload(self: &Rc<Self>) {
        let Some(proxy) = self.state.borrow().proxy.clone() else {
            return;
        };
        let result = client::load_catalog(&proxy).await;
        {
            let mut state = self.state.borrow_mut();
            match result {
                Ok(catalog) => {
                    state.catalog = Some(catalog);
                    state.error = None;
                }
                Err(e) => state.error = Some(e),
            }
        }
        self.render();
    }

    fn reloader(self: &Rc<Self>) -> Rc<dyn Fn()> {
        let weak = Rc::downgrade(self);
        Rc::new(move || {
            if let Some(ui) = weak.upgrade() {
                glib::spawn_future_local(async move { ui.reload().await });
            }
        })
    }

    /// Re-renders after the current signal handler returns, so the widget
    /// that triggered it is not destroyed mid-emission.
    fn schedule_render(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(ui) = weak.upgrade() {
                ui.render();
            }
        });
    }

    fn render(self: &Rc<Self>) {
        let (proxy, catalog, error, requested) = {
            let s = self.state.borrow();
            (
                s.proxy.clone(),
                s.catalog.clone(),
                s.error.clone(),
                s.page.clone(),
            )
        };
        let entries = sidebar_entries(catalog.as_ref());
        let page = if entries.iter().any(|(id, _)| *id == requested) {
            requested
        } else {
            "hub".to_string()
        };

        // A page leaves the sidebar when its feature is uninstalled or not
        // implemented; it is built anew if that changes back.
        self.pages
            .borrow_mut()
            .retain(|id, _| entries.iter().any(|(entry, _)| entry == id));

        self.sidebar.remove_all();
        for (id, title) in &entries {
            let label = gtk::Label::builder()
                .label(title.as_str())
                .xalign(0.0)
                .margin_top(10)
                .margin_bottom(10)
                .margin_start(6)
                .build();
            let row = gtk::ListBoxRow::builder()
                .name(id.as_str())
                .child(&label)
                .build();
            self.sidebar.append(&row);
            if *id == page {
                self.sidebar.select_row(Some(&row));
            }
        }
        let title = entries
            .iter()
            .find(|(id, _)| *id == page)
            .map(|(_, t)| t.clone())
            .unwrap_or_default();
        self.content.set_title(&title);

        let widget = match (error, proxy, catalog) {
            (Some(message), _, _) => self.error_page(&message),
            (None, Some(proxy), Some(catalog)) => self.page_widget(&page, proxy, &catalog),
            _ => gtk::Spinner::builder()
                .spinning(true)
                .width_request(32)
                .height_request(32)
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .build()
                .upcast(),
        };
        // The cached hub page is the same widget on every render.
        if self.body.content().as_ref() != Some(&widget) {
            self.body.set_content(Some(&widget));
        }
    }

    fn page_widget(
        self: &Rc<Self>,
        page: &str,
        proxy: UbikitProxy<'static>,
        catalog: &Catalog,
    ) -> gtk::Widget {
        match page {
            "general" => general::build(proxy, &self.window, &self.toast).upcast(),
            "keep_awake" => keep_awake::build(),
            "sound_output_switcher" | "audio_priority" | "mic_mute" | "mixer" => {
                let mut pages = self.pages.borrow_mut();
                pages
                    .entry(page.to_string())
                    .or_insert_with(|| match page {
                        "sound_output_switcher" => output_switcher::build(proxy),
                        "audio_priority" => audio_priority::build(proxy),
                        "mic_mute" => mic_mute::build(proxy),
                        _ => mixer::build(proxy),
                    })
                    .clone()
            }
            _ => {
                let mut slot = self.hub.borrow_mut();
                let hub = slot.get_or_insert_with(|| {
                    hub::Hub::new(catalog, proxy, &self.toast, self.reloader())
                });
                hub.update(catalog);
                hub.widget()
            }
        }
    }

    fn error_page(self: &Rc<Self>, message: &str) -> gtk::Widget {
        let retry = gtk::Button::builder()
            .label(gettext("Try Again"))
            .css_classes(["pill", "suggested-action"])
            .halign(gtk::Align::Center)
            .build();
        let weak = Rc::downgrade(self);
        retry.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let has_proxy = {
                let mut state = ui.state.borrow_mut();
                state.error = None;
                state.proxy.is_some()
            };
            ui.schedule_render();
            if has_proxy {
                glib::spawn_future_local(async move { ui.reload().await });
            } else {
                ui.connect();
            }
        });
        adw::StatusPage::builder()
            .icon_name("dialog-warning-symbolic")
            .title(gettext("Ubikit Service Unavailable"))
            .description(glib::markup_escape_text(message))
            .child(&retry)
            .build()
            .upcast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ubikit_core::runtime::Runtime;
    use ubikit_core::settings::MemoryBackend;

    #[test]
    fn sidebar_lists_hub_general_and_feature_pages() {
        let ids = |c: Option<&Catalog>| {
            sidebar_entries(c)
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(None), ["hub", "general"]);

        let mut v = Runtime::new(MemoryBackend::with_defaults(), Vec::new())
            .catalog_json(&|s: &str| s.to_string());
        for f in v["features"].as_array_mut().unwrap() {
            if f["id"] == "keep_awake" {
                f["installed"] = true.into();
                f["implemented"] = true.into();
            }
        }
        let catalog = Catalog::parse(&v.to_string()).unwrap();
        assert_eq!(ids(Some(&catalog)), ["hub", "general", "keep_awake"]);
    }
}
