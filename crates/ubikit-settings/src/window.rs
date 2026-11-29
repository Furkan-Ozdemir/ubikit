// SPDX-License-Identifier: GPL-3.0-or-later
//! The main window: a sidebar of pages (or of settings search results) and
//! the selected page.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use futures_util::StreamExt;
use gettextrs::gettext;

use crate::client::{self, Catalog, UbikitProxy};
use crate::search::{self, Item, Move};
use crate::{
    audio_priority, cleaning_mode, clipboard_history, general, hub, keep_awake, kill_process,
    landing, mic_mute, mixer, monitor, nautilus_cut_paste, output_switcher, package_installer,
    paste_plain, port_manager, quick_launcher, quick_toggles, scratchpad, shelf, url_cleaner,
};

thread_local! {
    static WINDOW: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct State {
    proxy: Option<UbikitProxy<'static>>,
    catalog: Option<Catalog>,
    error: Option<String>,
    page: String,
    /// A row `present` asked for before the catalog was loaded.
    pending_row: Option<String>,
}

/// Where a search result leads: a page, and on it maybe a row to land on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    page: String,
    row: Option<String>,
}

impl Target {
    fn of(item: &Item) -> Target {
        Target {
            page: item.page.clone(),
            row: item.row.clone(),
        }
    }
}

pub struct Ui {
    window: adw::ApplicationWindow,
    toast: adw::ToastOverlay,
    split: adw::NavigationSplitView,
    sidebar: gtk::ListBox,
    search: gtk::SearchEntry,
    /// "pages" (the sidebar list), "results" or "empty".
    sidebar_stack: gtk::Stack,
    results: gtk::ListBox,
    /// Where each row of `results` leads, by row index.
    targets: RefCell<Vec<Target>>,
    /// The query `results` were built for.
    results_query: RefCell<String>,
    content: adw::NavigationPage,
    body: adw::ToolbarView,
    hub: RefCell<Option<hub::Hub>>,
    /// Sound pages by feature id: one catalog change must not rebuild the
    /// page the user is working on (focus, scroll, a drag in progress).
    pages: RefCell<HashMap<String, gtk::Widget>>,
    /// The shared System Monitor page, kept like the sound pages.
    monitor: RefCell<Option<Rc<monitor::MonitorPage>>>,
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
    let (page, row) = route(page);
    let loaded = {
        let mut state = ui.state.borrow_mut();
        state.page = page.clone();
        state.pending_row = None;
        state.catalog.is_some()
    };
    ui.render();
    ui.window.present();
    match row {
        Some(row) if loaded => ui.land_on(&page, &row),
        // Landed on once the catalog arrives (see `reload`).
        row => ui.state.borrow_mut().pending_row = row,
    }
}

/// Sidebar pages: the hub, General, then each installed feature with
/// settings; the System Monitor features share one "monitor" entry, placed
/// where the first of them is.
pub fn sidebar_entries(catalog: Option<&Catalog>) -> Vec<(String, String)> {
    let mut entries = vec![
        ("hub".to_string(), gettext("Features")),
        ("general".to_string(), gettext("General")),
    ];
    for f in catalog.iter().flat_map(|c| c.pages()) {
        if !client::is_monitor(&f.id) {
            entries.push((f.id.clone(), f.name.clone()));
        } else if !entries.iter().any(|(id, _)| id == client::MONITOR_PAGE) {
            entries.push((client::MONITOR_PAGE.to_string(), gettext("System Monitor")));
        }
    }
    entries
}

/// A requested page: a monitor feature opens the shared page on its row.
pub fn route(page: &str) -> (String, Option<String>) {
    let row = client::is_monitor(page).then(|| monitor::feature_row(page));
    (client::page_of(page).to_string(), row)
}

impl Ui {
    fn new(app: &adw::Application) -> Rc<Ui> {
        let sidebar = gtk::ListBox::builder()
            .css_classes(["navigation-sidebar"])
            .build();
        let search = gtk::SearchEntry::builder()
            .placeholder_text(gettext("Search settings"))
            .search_delay(100)
            .margin_start(12)
            .margin_end(12)
            .margin_bottom(6)
            .build();
        search.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Search settings",
        ))]);
        let results = gtk::ListBox::builder()
            .css_classes(["navigation-sidebar"])
            .build();
        let empty = adw::StatusPage::builder()
            .title(gettext("No Results"))
            .css_classes(["compact"])
            .build();
        let sidebar_stack = gtk::Stack::new();
        for (name, child) in [
            ("pages", sidebar.clone().upcast::<gtk::Widget>()),
            ("results", results.clone().upcast()),
        ] {
            sidebar_stack.add_named(
                &gtk::ScrolledWindow::builder()
                    .child(&child)
                    .hscrollbar_policy(gtk::PolicyType::Never)
                    .vexpand(true)
                    .build(),
                Some(name),
            );
        }
        sidebar_stack.add_named(&empty, Some("empty"));
        let sidebar_view = adw::ToolbarView::new();
        sidebar_view.add_top_bar(&adw::HeaderBar::new());
        sidebar_view.add_top_bar(&search);
        sidebar_view.set_content(Some(&sidebar_stack));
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
            search,
            sidebar_stack,
            results,
            targets: RefCell::new(Vec::new()),
            results_query: RefCell::new(String::new()),
            content,
            body,
            hub: RefCell::new(None),
            pages: RefCell::new(HashMap::new()),
            monitor: RefCell::new(None),
            state: RefCell::new(State::default()),
        });
        let weak = Rc::downgrade(&ui);
        ui.sidebar.connect_row_activated(move |_, row| {
            let Some(ui) = weak.upgrade() else { return };
            ui.state.borrow_mut().page = row.widget_name().to_string();
            ui.split.set_show_content(true);
            ui.schedule_render();
        });
        ui.connect_search();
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
                *ui.monitor.borrow_mut() = None;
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
        let pending = {
            let mut state = self.state.borrow_mut();
            let row = state.pending_row.take();
            row.map(|row| (state.page.clone(), row))
        };
        if let Some((page, row)) = pending {
            self.land_on(&page, &row);
        }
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
        // Pages come and go with the catalog: so do their results.
        self.update_results(true);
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
        if !entries.iter().any(|(id, _)| id == client::MONITOR_PAGE) {
            *self.monitor.borrow_mut() = None;
        }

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
            "sound_output_switcher"
            | "audio_priority"
            | "mic_mute"
            | "mixer"
            | "url_cleaner"
            | "clipboard_history"
            | "paste_plain"
            | "nautilus_cut_paste"
            | "package_installer"
            | "shelf"
            | "cleaning_mode"
            | "quick_toggles"
            | "scratchpad"
            | "quick_launcher"
            | "port_manager"
            | "kill_process" => {
                let mut pages = self.pages.borrow_mut();
                pages
                    .entry(page.to_string())
                    .or_insert_with(|| match page {
                        "sound_output_switcher" => output_switcher::build(proxy),
                        "audio_priority" => audio_priority::build(proxy),
                        "mic_mute" => mic_mute::build(proxy),
                        "url_cleaner" => url_cleaner::build(proxy),
                        "clipboard_history" => clipboard_history::build(proxy),
                        "paste_plain" => paste_plain::build(proxy),
                        "nautilus_cut_paste" => nautilus_cut_paste::build(proxy),
                        "package_installer" => package_installer::build(proxy),
                        "shelf" => shelf::build(proxy),
                        "cleaning_mode" => cleaning_mode::build(proxy),
                        "quick_toggles" => quick_toggles::build(proxy),
                        "scratchpad" => scratchpad::build(proxy),
                        "quick_launcher" => quick_launcher::build(proxy),
                        "port_manager" => port_manager::build(proxy),
                        "kill_process" => kill_process::build(proxy),
                        _ => mixer::build(proxy),
                    })
                    .clone()
            }
            client::MONITOR_PAGE => {
                let mut slot = self.monitor.borrow_mut();
                let page = slot
                    .get_or_insert_with(|| monitor::MonitorPage::new(proxy, catalog, &self.toast));
                page.update(catalog);
                page.widget()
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

    // ---- settings search ----------------------------------------------

    fn connect_search(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.search.connect_search_changed(move |entry| {
            let Some(ui) = weak.upgrade() else { return };
            // A key may have built them already (see `flush_results`).
            if *ui.results_query.borrow() != entry.text().as_str() {
                ui.update_results(false);
            }
        });
        // Esc clears the search; the field keeps the focus.
        self.search.connect_stop_search(|entry| entry.set_text(""));
        let weak = Rc::downgrade(self);
        self.search.connect_activate(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            ui.flush_results();
            if let Some(row) = ui.results.selected_row() {
                ui.open_result(row.index());
            }
        });
        // Up/Down and Page Up/Page Down move through the results while
        // typing goes on. Home and End stay with the field's caret.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, state| {
            use gtk::gdk::Key;
            let Some(ui) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let page = ui.rows_per_page();
            let step = match key {
                Key::Up | Key::KP_Up => Move::Step(-1),
                Key::Down | Key::KP_Down => Move::Step(1),
                Key::Page_Up | Key::KP_Page_Up => Move::Page(-page),
                Key::Page_Down | Key::KP_Page_Down => Move::Page(page),
                _ => return glib::Propagation::Proceed,
            };
            // Caps Lock and Num Lock are not modifiers here.
            if !(state & gtk::accelerator_get_default_mod_mask()).is_empty() {
                return glib::Propagation::Proceed;
            }
            ui.flush_results();
            if ui.targets.borrow().is_empty() {
                return glib::Propagation::Proceed;
            }
            ui.move_selection(step);
            glib::Propagation::Stop
        });
        self.search.add_controller(keys);

        let weak = Rc::downgrade(self);
        self.results.connect_row_activated(move |_, row| {
            if let Some(ui) = weak.upgrade() {
                ui.open_result(row.index());
            }
        });

        // Ctrl+F: to the search field, showing the sidebar when folded.
        let weak = Rc::downgrade(self);
        let find = gtk::CallbackAction::new(move |_, _| {
            let Some(ui) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            ui.split.set_show_content(false);
            ui.search.grab_focus();
            glib::Propagation::Stop
        });
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("<Control>f"),
            Some(find),
        ));
        self.window.add_controller(shortcuts);
    }

    /// Rebuilds the results for the current query. With `keep`, the
    /// selected result stays selected if it is still there; otherwise the
    /// best match is selected and the list starts at the top.
    fn update_results(self: &Rc<Self>, keep: bool) {
        let query = self.search.text();
        *self.results_query.borrow_mut() = query.to_string();
        if search::fold(&query).is_empty() {
            self.results.remove_all();
            self.targets.borrow_mut().clear();
            self.sidebar_stack.set_visible_child_name("pages");
            return;
        }
        let previous = self
            .results
            .selected_row()
            .and_then(|row| self.targets.borrow().get(row.index() as usize).cloned());
        let items = search::items(self.state.borrow().catalog.as_ref());
        let found = search::search(&items, &query);
        self.results.remove_all();
        let mut targets = Vec::new();
        for group in &found.groups {
            for (i, child) in std::iter::once(group.page)
                .chain(group.children.iter().copied())
                .enumerate()
            {
                let item = &items[child];
                self.results.append(&result_row(&item.title, i == 0));
                targets.push(Target::of(item));
            }
        }
        let best = found.best.map(|best| Target::of(&items[best]));
        let select = search::reselect(&targets, previous.as_ref(), best.as_ref(), keep);
        let empty = targets.is_empty();
        *self.targets.borrow_mut() = targets;
        self.results.select_row(
            select
                .and_then(|i| self.results.row_at_index(i as i32))
                .as_ref(),
        );
        if !keep {
            // The best match is in the first group: show the list's top.
            if let Some(scrolled) = self
                .results
                .ancestor(gtk::ScrolledWindow::static_type())
                .and_downcast::<gtk::ScrolledWindow>()
            {
                scrolled.vadjustment().set_value(0.0);
            }
        }
        self.sidebar_stack
            .set_visible_child_name(if empty { "empty" } else { "results" });
    }

    /// Builds the results now if the search delay has not run out yet, so
    /// keys act on what the field shows.
    fn flush_results(self: &Rc<Self>) {
        if *self.results_query.borrow() != self.search.text().as_str() {
            self.update_results(false);
        }
    }

    /// Result rows that fit in the list's view, for Page Up/Page Down.
    fn rows_per_page(&self) -> i32 {
        let count = self.targets.borrow().len();
        let Some(scrolled) = self
            .results
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
        else {
            return 1;
        };
        let adj = scrolled.vadjustment();
        if count == 0 || adj.upper() <= 0.0 {
            return 1;
        }
        let row_height = adj.upper() / count as f64;
        ((adj.page_size() / row_height) as i32 - 1).max(1)
    }

    /// Moves the selected result (see `search::moved`).
    fn move_selection(&self, step: Move) {
        let count = self.targets.borrow().len();
        let current = self
            .results
            .selected_row()
            .and_then(|row| usize::try_from(row.index()).ok());
        let Some(next) = search::moved(count, current, step) else {
            return;
        };
        if let Some(row) = self.results.row_at_index(next as i32) {
            self.results.select_row(Some(&row));
            scroll_into_view(&row);
        }
    }

    /// Opens the result in row `index` once the current signal is done:
    /// the search is cleared, which removes the row that was activated.
    fn open_result(self: &Rc<Self>, index: i32) {
        let Some(target) = self.targets.borrow().get(index as usize).cloned() else {
            return;
        };
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(ui) = weak.upgrade() {
                ui.open(&target);
            }
        });
    }

    fn open(self: &Rc<Self>, target: &Target) {
        self.search.set_text("");
        self.update_results(false);
        self.state.borrow_mut().page = target.page.clone();
        self.split.set_show_content(true);
        self.render();
        if let Some(row) = &target.row {
            self.land_on(&target.page, row);
        }
    }

    /// Scrolls to and highlights the row named `row` on the shown `page`.
    fn land_on(self: &Rc<Self>, page: &str, row: &str) {
        // The page may be gone (the catalog changed meanwhile).
        let shown = sidebar_entries(self.state.borrow().catalog.as_ref())
            .iter()
            .any(|(id, _)| id == page);
        if !shown {
            return;
        }
        let Some(content) = self.body.content() else {
            return;
        };
        if let Some(widget) = landing::find_named(&content, row) {
            landing::land(&content, &widget, page == "hub");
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

/// A search result: a page in the sidebar's style, or one of its rows,
/// indented below it.
fn result_row(title: &str, is_page: bool) -> gtk::ListBoxRow {
    let label = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .has_tooltip(true)
        .margin_top(if is_page { 10 } else { 6 })
        .margin_bottom(if is_page { 10 } else { 6 })
        .margin_start(if is_page { 6 } else { 24 })
        .build();
    if is_page {
        label.add_css_class("heading");
    }
    // The full title, only when it does not fit.
    label.connect_query_tooltip(|label, _, _, _, tooltip| {
        if !label.layout().is_ellipsized() {
            return false;
        }
        tooltip.set_text(Some(&label.label()));
        true
    });
    gtk::ListBoxRow::builder().child(&label).build()
}

/// Scrolls the smallest distance that shows all of `widget`.
fn scroll_into_view(widget: &impl IsA<gtk::Widget>) {
    let Some(scrolled) = widget
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
    else {
        return;
    };
    let Some(bounds) = widget.compute_bounds(&scrolled) else {
        return;
    };
    let adj = scrolled.vadjustment();
    let (top, bottom) = (
        f64::from(bounds.y()),
        f64::from(bounds.y() + bounds.height()),
    );
    if top < 0.0 {
        adj.set_value(adj.value() + top);
    } else if bottom > adj.page_size() {
        adj.set_value(adj.value() + bottom - adj.page_size());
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

    fn catalog(installed: &[&str]) -> Catalog {
        let mut v = Runtime::new(MemoryBackend::with_defaults(), Vec::new())
            .catalog_json(&|s: &str| s.to_string());
        for f in v["features"].as_array_mut().unwrap() {
            if installed.contains(&f["id"].as_str().unwrap()) {
                f["installed"] = true.into();
                f["implemented"] = true.into();
            }
        }
        Catalog::parse(&v.to_string()).unwrap()
    }

    #[test]
    fn monitors_share_one_sidebar_entry() {
        let c = catalog(&["keep_awake", "monitor_cpu", "monitor_disk"]);
        let ids: Vec<_> = sidebar_entries(Some(&c))
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(ids, ["hub", "general", "keep_awake", "monitor"]);
    }

    #[test]
    fn monitor_pages_route_to_their_row() {
        assert_eq!(
            route("monitor_gpu"),
            ("monitor".into(), Some("monitor-feature-gpu".into()))
        );
        assert_eq!(
            route("connected_devices"),
            (
                "monitor".into(),
                Some("monitor-feature-connected-devices".into())
            )
        );
        assert_eq!(route("keep_awake"), ("keep_awake".into(), None));
    }
}
