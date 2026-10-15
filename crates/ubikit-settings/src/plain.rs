// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows that show text Ubikit does not write itself: app, device and site
//! names, file paths, package fields, catalog and service text.
//!
//! libadwaita binds a row's `use-markup` into its title and subtitle labels
//! through a binding that only runs once construction ends. A title or
//! subtitle given to the builder is therefore parsed as Pango markup first,
//! and a parse failure is logged together with the text. These helpers turn
//! markup off on the built row and only then set the texts.

use adw::prelude::*;

/// `row` (an action, switch or combo row) with a plain `title` and
/// `subtitle` (an empty subtitle sets none).
pub fn row<R: IsA<adw::ActionRow>>(row: R, title: &str, subtitle: &str) -> R {
    let action = row.upcast_ref::<adw::ActionRow>();
    action.set_use_markup(false);
    action.set_title(title);
    if !subtitle.is_empty() {
        action.set_subtitle(subtitle);
    }
    row
}

/// The same for an expander row.
pub fn expander(row: adw::ExpanderRow, title: &str, subtitle: &str) -> adw::ExpanderRow {
    row.set_use_markup(false);
    row.set_title(title);
    if !subtitle.is_empty() {
        row.set_subtitle(subtitle);
    }
    row
}
