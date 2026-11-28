// SPDX-License-Identifier: GPL-3.0-or-later
//! Column lists (`gtk::ColumnView` over a `gio::ListStore` of
//! `glib::BoxedAnyObject` rows) and polling that runs only while seen.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;

/// A text column: title (translated), the cell text of a row and, for a
/// sortable column, the order of two rows.
pub type Column<'a, T> = (&'a str, fn(&T) -> String, Option<fn(&T, &T) -> Ordering>);

/// A list with one plain-text column per `columns` entry over a store of
/// `glib::BoxedAnyObject`s holding `T`s. Clicking a sortable column's
/// header sorts by it; otherwise rows keep the store's order.
pub fn column_view<T: 'static>(columns: &[Column<'_, T>]) -> (gtk::ColumnView, gio::ListStore) {
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let view = gtk::ColumnView::builder()
        .show_row_separators(true)
        .reorderable(false)
        .build();
    let sorted = gtk::SortListModel::new(Some(store.clone()), view.sorter());
    let selection = gtk::SingleSelection::builder()
        .model(&sorted)
        .autoselect(false)
        .can_unselect(true)
        .build();
    view.set_model(Some(&selection));
    for &(title, text, order) in columns {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let label = gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            // Process names and the like are not ours: never markup.
            label.set_use_markup(false);
            item.set_child(Some(&label));
        });
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let (Some(row), Some(label)) = (
                item.item().and_downcast::<glib::BoxedAnyObject>(),
                item.child().and_downcast::<gtk::Label>(),
            ) else {
                return;
            };
            let shown = row.try_borrow::<T>().map(|row| text(&row));
            if let Ok(shown) = shown {
                label.set_text(&shown);
            }
        });
        let column = gtk::ColumnViewColumn::new(Some(title), Some(factory));
        column.set_resizable(true);
        if let Some(order) = order {
            column.set_sorter(Some(&gtk::CustomSorter::new(move |a, b| {
                let (Some(a), Some(b)) = (
                    a.downcast_ref::<glib::BoxedAnyObject>(),
                    b.downcast_ref::<glib::BoxedAnyObject>(),
                ) else {
                    return gtk::Ordering::Equal;
                };
                match (a.try_borrow::<T>(), b.try_borrow::<T>()) {
                    (Ok(a), Ok(b)) => order(&a, &b).into(),
                    _ => gtk::Ordering::Equal,
                }
            })));
        }
        view.append_column(&column);
    }
    (view, store)
}

/// Whether a list polls: its page is on screen in the focused window.
pub fn should_poll(mapped: bool, window_active: bool) -> bool {
    mapped && window_active
}

/// Calls `tick` every `period` while `widget` is mapped and its window is
/// active (`should_poll`); stops when it is unmapped, its window loses
/// focus, or it is destroyed. The first tick comes one `period` after it
/// becomes visible: a page lists on `map` itself. Holds `widget` weakly.
#[allow(dead_code)] // used by Task 17
pub fn poll_while_visible(
    widget: &impl IsA<gtk::Widget>,
    period: Duration,
    tick: impl Fn() + 'static,
) {
    let poll = Rc::new(Poll {
        period,
        tick: Rc::new(tick),
        widget: widget.upcast_ref::<gtk::Widget>().downgrade(),
        timer: RefCell::new(None),
        window: RefCell::new(None),
    });
    let widget = widget.upcast_ref::<gtk::Widget>();
    let on_map = poll.clone();
    widget.connect_map(move |_| {
        on_map.track_window();
        on_map.update();
    });
    let on_unmap = poll.clone();
    widget.connect_unmap(move |_| {
        on_unmap.untrack_window();
        on_unmap.stop();
    });
    let on_destroy = poll.clone();
    widget.connect_destroy(move |_| {
        on_destroy.untrack_window();
        on_destroy.stop();
    });
    if widget.is_mapped() {
        poll.track_window();
        poll.update();
    }
}

struct Poll {
    period: Duration,
    tick: Rc<dyn Fn()>,
    widget: glib::WeakRef<gtk::Widget>,
    timer: RefCell<Option<glib::SourceId>>,
    /// The window whose `is-active` is followed, and that handler.
    window: RefCell<Option<(glib::WeakRef<gtk::Window>, glib::SignalHandlerId)>>,
}

impl Poll {
    fn root_window(&self) -> Option<gtk::Window> {
        self.widget.upgrade()?.root().and_downcast::<gtk::Window>()
    }

    fn update(self: &Rc<Self>) {
        let mapped = self.widget.upgrade().is_some_and(|w| w.is_mapped());
        let active = self.root_window().is_some_and(|w| w.is_active());
        if should_poll(mapped, active) {
            self.start();
        } else {
            self.stop();
        }
    }

    fn start(self: &Rc<Self>) {
        if self.timer.borrow().is_some() {
            return;
        }
        let poll = self.clone();
        let id = glib::timeout_add_local(self.period, move || {
            if poll.widget.upgrade().is_none() {
                poll.timer.borrow_mut().take();
                return glib::ControlFlow::Break;
            }
            let tick = poll.tick.clone();
            tick();
            glib::ControlFlow::Continue
        });
        *self.timer.borrow_mut() = Some(id);
    }

    fn stop(&self) {
        let timer = self.timer.borrow_mut().take();
        if let Some(id) = timer {
            id.remove();
        }
    }

    /// Follows the focus of the window the widget is now in.
    fn track_window(self: &Rc<Self>) {
        let window = self.root_window();
        let same = self
            .window
            .borrow()
            .as_ref()
            .is_some_and(|(w, _)| w.upgrade() == window);
        if same {
            return;
        }
        self.untrack_window();
        if let Some(window) = window {
            let poll = Rc::downgrade(self);
            let id = window.connect_is_active_notify(move |_| {
                if let Some(poll) = poll.upgrade() {
                    poll.update();
                }
            });
            *self.window.borrow_mut() = Some((window.downgrade(), id));
        }
    }

    fn untrack_window(&self) {
        let tracked = self.window.borrow_mut().take();
        if let Some((window, id)) = tracked {
            if let Some(window) = window.upgrade() {
                window.disconnect(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polls_only_while_mapped_in_an_active_window() {
        assert!(should_poll(true, true));
        assert!(!should_poll(true, false));
        assert!(!should_poll(false, true));
        assert!(!should_poll(false, false));
    }
}
