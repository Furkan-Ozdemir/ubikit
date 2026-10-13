// SPDX-License-Identifier: GPL-3.0-or-later
//! Landing on a settings row picked in search: find it by widget name,
//! scroll it to the middle of its page and highlight it briefly.

use std::cell::Cell;
use std::time::{Duration, Instant};

use adw::prelude::*;

/// How long the highlight stays, and how long it takes to fade out.
const HOLD: Duration = Duration::from_millis(1800);
const FADE: Duration = Duration::from_millis(400);
/// Hub rows are short lists of switches: a shorter highlight.
const HUB_HOLD: Duration = Duration::from_millis(1200);
const HUB_FADE: Duration = Duration::from_millis(250);
/// A row that does not show by then (its group is hidden) is not chased.
const PATIENCE: Duration = Duration::from_secs(1);

pub const CSS: &str = "
.ubikit-search-target {
  background-color: alpha(@accent_bg_color, 0.10);
  box-shadow: inset 0 0 0 2px @accent_color;
  border-radius: 12px;
}
.ubikit-search-fade { transition: background-color 400ms ease-out, box-shadow 400ms ease-out; }
.ubikit-search-fade-quick { transition: background-color 250ms ease-out, box-shadow 250ms ease-out; }
";

/// The first widget under `root` (itself included) named `name`.
pub fn find_named(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if root.widget_name() == name {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = find_named(&widget, name) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

/// Scrolls `target` into the middle of its page and highlights it, as soon
/// as it has been laid out. `quick` selects the shorter hub highlight.
pub fn land(target: &gtk::Widget, quick: bool) {
    // A row inside a collapsed expander (with its switch on) is revealed.
    if let Some(expander) = target
        .parent()
        .and_then(|p| p.ancestor(adw::ExpanderRow::static_type()))
        .and_downcast::<adw::ExpanderRow>()
    {
        if expander.enables_expansion() {
            expander.set_expanded(true);
        }
    }
    let start = Instant::now();
    let shown_before = Cell::new(false);
    target.add_tick_callback(move |target, _| {
        if start.elapsed() > PATIENCE {
            return glib::ControlFlow::Break;
        }
        // A page that was just put back on screen is laid out once before
        // its scroll range is right: wait for the second frame that shows
        // the row, and for a scroll range that reaches it.
        let shown = target.is_drawable() && target.height() > 0;
        let ready = shown_before.replace(shown) && shown && scroll_target(target).is_some();
        if !ready {
            return glib::ControlFlow::Continue;
        }
        scroll_to_middle(target);
        highlight(target, quick);
        glib::ControlFlow::Break
    });
}

/// The scrolled window around `target` and the scroll value that puts
/// `target` in its middle, once the scroll range covers `target`.
fn scroll_target(target: &gtk::Widget) -> Option<(gtk::ScrolledWindow, f64)> {
    let scrolled = target
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()?;
    let bounds = target.compute_bounds(&scrolled)?;
    let adj = scrolled.vadjustment();
    let top = adj.value() + f64::from(bounds.y());
    let bottom = top + f64::from(bounds.height());
    if bottom > adj.upper() + 1.0 {
        return None;
    }
    let middle = (top + bottom) / 2.0;
    let max = (adj.upper() - adj.page_size()).max(adj.lower());
    Some((
        scrolled,
        (middle - adj.page_size() / 2.0).clamp(adj.lower(), max),
    ))
}

fn scroll_to_middle(target: &gtk::Widget) {
    let Some((scrolled, to)) = scroll_target(target) else {
        return;
    };
    let adj = scrolled.vadjustment();
    // The animation keeps itself alive while it plays, and it is skipped
    // when animations are turned off.
    adw::TimedAnimation::builder()
        .widget(&scrolled)
        .value_from(adj.value())
        .value_to(to)
        .duration(300)
        .easing(adw::Easing::EaseInOutCubic)
        .target(&adw::PropertyAnimationTarget::new(&adj, "value"))
        .build()
        .play();
}

fn highlight(target: &gtk::Widget, quick: bool) {
    let (hold, fade, class) = if quick {
        (HUB_HOLD, HUB_FADE, "ubikit-search-fade-quick")
    } else {
        (HOLD, FADE, "ubikit-search-fade")
    };
    target.add_css_class(class);
    target.add_css_class("ubikit-search-target");
    let weak = target.downgrade();
    glib::timeout_add_local_once(hold, move || {
        let Some(target) = weak.upgrade() else { return };
        // The fade class keeps the transition while the highlight goes.
        target.remove_css_class("ubikit-search-target");
        let weak = target.downgrade();
        glib::timeout_add_local_once(fade, move || {
            if let Some(target) = weak.upgrade() {
                target.remove_css_class(class);
            }
        });
    });
}
