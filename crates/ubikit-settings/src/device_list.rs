// SPDX-License-Identifier: GPL-3.0-or-later
//! Reorderable device list: drag and drop plus a "Move Up / Move Down" menu.

use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;

/// A switch on a row of a list made with `DeviceList::with_toggle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    /// A check button before the title: on or off.
    Check(bool),
    /// An eye button after the title: shown or hidden.
    Eye(bool),
}

pub struct ListItem {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub current: bool,
    pub dimmed: bool,
    pub toggle: Option<Toggle>,
}

/// Final index of a row dragged from `from` and dropped before/after the row at `to`.
pub fn drop_index(from: usize, to: usize, after: bool) -> usize {
    let target = if after { to + 1 } else { to };
    if from < target {
        target - 1
    } else {
        target
    }
}

/// Final index for dragging device `dragged` onto the row at `to`; `None`
/// when the device is not in this list or would not move.
pub fn drop_move(ids: &[String], dragged: &str, to: usize, after: bool) -> Option<usize> {
    let from = ids.iter().position(|i| i == dragged)?;
    let index = drop_index(from, to, after);
    (index != from).then_some(index)
}

pub struct DeviceList {
    list: gtk::ListBox,
    on_move: Rc<dyn Fn(String, usize)>,
    /// `on_toggle(id, on)`; lists with it show no position numbers.
    on_toggle: Option<Rc<dyn Fn(String, bool)>>,
}

impl DeviceList {
    /// `on_move(id, index)` is called when the user moves a row to `index`.
    pub fn new(on_move: Rc<dyn Fn(String, usize)>) -> Rc<DeviceList> {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        Rc::new(DeviceList {
            list,
            on_move,
            on_toggle: None,
        })
    }

    /// Like `new`, and rows with a `toggle` call `on_toggle(id, on)` when the
    /// user flips it. The order of such a list is a layout, not a ranking,
    /// so its rows are not numbered.
    pub fn with_toggle(
        on_move: Rc<dyn Fn(String, usize)>,
        on_toggle: Rc<dyn Fn(String, bool)>,
    ) -> Rc<DeviceList> {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        Rc::new(DeviceList {
            list,
            on_move,
            on_toggle: Some(on_toggle),
        })
    }

    pub fn widget(&self) -> gtk::ListBox {
        self.list.clone()
    }

    /// Rebuilds the rows to show `items` in order.
    pub fn update(&self, items: &[ListItem]) {
        // A rebuild would drop keyboard focus; give it back to the same device.
        let focused = self.focused_id();
        self.list.remove_all();
        let ids: Rc<Vec<String>> = Rc::new(items.iter().map(|i| i.id.clone()).collect());
        for (index, item) in items.iter().enumerate() {
            let row = self.row(index, item, &ids);
            row.set_widget_name(&item.id);
            self.list.append(&row);
            if focused.as_deref() == Some(item.id.as_str()) {
                row.grab_focus();
            }
        }
    }

    /// The id of the row that holds keyboard focus, if any.
    fn focused_id(&self) -> Option<String> {
        let focus = gtk::prelude::RootExt::focus(&self.list.root()?)?;
        let mut child = self.list.first_child();
        while let Some(row) = child {
            if focus == row || focus.is_ancestor(&row) {
                return Some(row.widget_name().to_string());
            }
            child = row.next_sibling();
        }
        None
    }

    fn row(&self, index: usize, item: &ListItem, ids: &Rc<Vec<String>>) -> adw::ActionRow {
        let title = if self.on_toggle.is_some() {
            item.title.clone()
        } else {
            format!("{}. {}", index + 1, item.title)
        };
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(title)
            .build();
        let hidden = item.toggle == Some(Toggle::Eye(false));
        if let Some(subtitle) = &item.subtitle {
            row.set_subtitle(subtitle);
        } else if hidden {
            row.set_subtitle(&gettext("Hidden"));
        }
        if item.dimmed || hidden {
            row.add_css_class("dim-label");
        }
        if let (Some(toggle), Some(on_toggle)) = (item.toggle, &self.on_toggle) {
            self.add_toggle(&row, item, toggle, on_toggle);
        }
        if item.current {
            row.add_suffix(
                &gtk::Label::builder()
                    .label(gettext("Current"))
                    .css_classes(["accent", "caption"])
                    .valign(gtk::Align::Center)
                    .build(),
            );
        }
        row.add_suffix(&self.menu(&row, index, ids));
        self.add_drag_and_drop(&row, index, ids);
        row
    }

    /// The check or eye button; its handler gets the id and the new value
    /// and does not capture the button.
    fn add_toggle(
        &self,
        row: &adw::ActionRow,
        item: &ListItem,
        toggle: Toggle,
        on_toggle: &Rc<dyn Fn(String, bool)>,
    ) {
        let (on_toggle, id) = (on_toggle.clone(), item.id.clone());
        match toggle {
            Toggle::Check(on) => {
                let check = gtk::CheckButton::builder()
                    .active(on)
                    .valign(gtk::Align::Center)
                    .sensitive(!item.dimmed)
                    .build();
                check.update_property(&[gtk::accessible::Property::Label(&item.title)]);
                check.connect_toggled(move |check| on_toggle(id.clone(), check.is_active()));
                row.add_prefix(&check);
                row.set_activatable_widget(Some(&check));
            }
            Toggle::Eye(shown) => {
                let tip = if shown {
                    gettext("Hide")
                } else {
                    gettext("Show")
                };
                let eye = gtk::ToggleButton::builder()
                    .active(shown)
                    .icon_name(if shown {
                        "view-reveal-symbolic"
                    } else {
                        "view-conceal-symbolic"
                    })
                    .tooltip_text(&tip)
                    .css_classes(["flat"])
                    .valign(gtk::Align::Center)
                    .build();
                eye.update_property(&[gtk::accessible::Property::Label(&tip)]);
                eye.connect_toggled(move |eye| on_toggle(id.clone(), eye.is_active()));
                row.add_suffix(&eye);
            }
        }
    }

    fn menu(&self, row: &adw::ActionRow, index: usize, ids: &Rc<Vec<String>>) -> gtk::MenuButton {
        let menu = gio::Menu::new();
        menu.append(Some(&gettext("Move Up")), Some("row.up"));
        menu.append(Some(&gettext("Move Down")), Some("row.down"));
        let group = gio::SimpleActionGroup::new();
        for (name, target) in [
            ("up", index.checked_sub(1)),
            ("down", Some(index + 1).filter(|i| *i < ids.len())),
        ] {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(target.is_some());
            if let Some(target) = target {
                let (on_move, id) = (self.on_move.clone(), ids[index].clone());
                action.connect_activate(move |_, _| on_move(id.clone(), target));
            }
            group.add_action(&action);
        }
        row.insert_action_group("row", Some(&group));
        gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .css_classes(["flat"])
            .valign(gtk::Align::Center)
            .menu_model(&menu)
            .build()
    }

    fn add_drag_and_drop(&self, row: &adw::ActionRow, index: usize, ids: &Rc<Vec<String>>) {
        // The payload is the device id, so a drop from another list (whose
        // ids are not here) is refused instead of moving the wrong device.
        let source = gtk::DragSource::builder()
            .actions(gtk::gdk::DragAction::MOVE)
            .build();
        let dragged = ids[index].clone();
        source.connect_prepare(move |_, _, _| {
            Some(gtk::gdk::ContentProvider::for_value(&dragged.to_value()))
        });
        row.add_controller(source);

        let target = gtk::DropTarget::new(String::static_type(), gtk::gdk::DragAction::MOVE);
        let (on_move, ids, weak_row) = (self.on_move.clone(), ids.clone(), row.downgrade());
        target.connect_drop(move |_, value, _, y| {
            let (Ok(dragged), Some(row)) = (value.get::<String>(), weak_row.upgrade()) else {
                return false;
            };
            let after = y > f64::from(row.height()) / 2.0;
            match drop_move(&ids, &dragged, index, after) {
                Some(to) => {
                    on_move(dragged, to);
                    true
                }
                None => false,
            }
        });
        row.add_controller(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_positions_account_for_the_removed_row() {
        assert_eq!(drop_index(0, 2, false), 1); // before row 2, after removing row 0
        assert_eq!(drop_index(0, 2, true), 2);
        assert_eq!(drop_index(3, 0, false), 0);
        assert_eq!(drop_index(3, 0, true), 1);
        assert_eq!(drop_index(1, 1, true), 1);
    }

    #[test]
    fn drops_move_only_known_devices_to_a_new_place() {
        let ids: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        assert_eq!(drop_move(&ids, "a", 2, true), Some(2));
        assert_eq!(drop_move(&ids, "c", 0, false), Some(0));
        assert_eq!(drop_move(&ids, "b", 1, true), None, "onto itself");
        assert_eq!(drop_move(&ids, "a", 1, false), None, "no change");
        assert_eq!(drop_move(&ids, "x", 0, false), None, "from another list");
    }
}
