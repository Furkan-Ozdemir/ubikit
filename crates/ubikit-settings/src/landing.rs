// SPDX-License-Identifier: GPL-3.0-or-later
//! Landing on a settings row picked in search: find it by widget name,
//! scroll it to the middle of its page and highlight it briefly.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use adw::prelude::*;

/// How long the highlight stays, and how long it takes to fade out.
const HOLD: Duration = Duration::from_millis(1800);
const FADE: Duration = Duration::from_millis(400);
/// Hub rows are short lists of switches: a shorter highlight.
const HUB_HOLD: Duration = Duration::from_millis(1200);
const HUB_FADE: Duration = Duration::from_millis(250);
/// How long a row may stay hidden on a shown page before its group stands
/// in for it, and how long landing is tried at all.
const HIDDEN_GRACE: Duration = Duration::from_millis(300);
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

/// Scrolls `target` into the middle of `page` and highlights it, as soon as
/// it has been laid out. A row its page hides for now (a switch is off,
/// the feature is not running) gets its nearest shown group highlighted
/// instead. `quick` selects the shorter hub highlight.
pub fn land(page: &gtk::Widget, target: &gtk::Widget, quick: bool) {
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
    let page_shown_at: Cell<Option<Instant>> = Cell::new(None);
    let weak = target.downgrade();
    // Ticks on the page: a hidden row is never realized and never ticks.
    page.add_tick_callback(move |page, _| {
        let Some(target) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if start.elapsed() > PATIENCE {
            return glib::ControlFlow::Break;
        }
        // A page that was just put back on screen is laid out once before
        // its scroll range is right: wait for the second frame that shows
        // the row, and for a scroll range that reaches it.
        let shown = target.is_drawable() && target.height() > 0;
        if shown_before.replace(shown) && shown && scroll_target(&target).is_some() {
            scroll_to_middle(&target);
            highlight(&target, quick);
            return glib::ControlFlow::Break;
        }
        // The page's state (sent by the service) may still show the row.
        if !shown && page.is_drawable() {
            let since = *page_shown_at.get().get_or_insert_with(Instant::now);
            page_shown_at.set(Some(since));
            if since.elapsed() >= HIDDEN_GRACE {
                if let Some(stand_in) = shown_group(page, &target) {
                    scroll_to_middle(&stand_in);
                    highlight(&stand_in, quick);
                }
                return glib::ControlFlow::Break;
            }
        }
        glib::ControlFlow::Continue
    });
}

/// What stands in for a hidden `target`: its nearest shown preferences
/// group, else the first shown group of the page (its header).
fn shown_group(page: &gtk::Widget, target: &gtk::Widget) -> Option<gtk::Widget> {
    let mut ancestor = target.ancestor(adw::PreferencesGroup::static_type());
    while let Some(group) = ancestor {
        if group.is_drawable() {
            return Some(group);
        }
        ancestor = group
            .parent()
            .and_then(|p| p.ancestor(adw::PreferencesGroup::static_type()));
    }
    first_shown_group(page)
}

fn first_shown_group(root: &gtk::Widget) -> Option<gtk::Widget> {
    if root.is::<adw::PreferencesGroup>() && root.is_drawable() {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = first_shown_group(&widget) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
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

const TARGET: &str = "ubikit-search-target";

/// The one highlight showing: a new one ends it at once.
struct Highlight {
    target: glib::WeakRef<gtk::Widget>,
    fade_class: &'static str,
    /// The pending hold or fade timer.
    timer: Option<glib::SourceId>,
}

thread_local! {
    static CURRENT: RefCell<Option<Highlight>> = const { RefCell::new(None) };
}

fn end_highlight() {
    let Some(old) = CURRENT.with(|c| c.borrow_mut().take()) else {
        return;
    };
    if let Some(timer) = old.timer {
        timer.remove();
    }
    if let Some(target) = old.target.upgrade() {
        target.remove_css_class(TARGET);
        target.remove_css_class(old.fade_class);
    }
}

fn highlight(target: &gtk::Widget, quick: bool) {
    end_highlight();
    let (hold, fade, fade_class) = if quick {
        (HUB_HOLD, HUB_FADE, "ubikit-search-fade-quick")
    } else {
        (HOLD, FADE, "ubikit-search-fade")
    };
    target.add_css_class(fade_class);
    target.add_css_class(TARGET);
    let timer = glib::timeout_add_local_once(hold, move || {
        CURRENT.with(|c| {
            let mut current = c.borrow_mut();
            let Some(shown) = current.as_mut() else {
                return;
            };
            // This timer has fired: it must not be removed again.
            shown.timer = None;
            // The fade class keeps the transition while the highlight goes.
            if let Some(target) = shown.target.upgrade() {
                target.remove_css_class(TARGET);
            }
            shown.timer = Some(glib::timeout_add_local_once(fade, || {
                CURRENT.with(|c| {
                    if let Some(shown) = c.borrow_mut().take() {
                        if let Some(target) = shown.target.upgrade() {
                            target.remove_css_class(shown.fade_class);
                        }
                    }
                });
            }));
        });
    });
    CURRENT.with(|c| {
        *c.borrow_mut() = Some(Highlight {
            target: target.downgrade(),
            fade_class,
            timer: Some(timer),
        })
    });
}
