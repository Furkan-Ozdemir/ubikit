// SPDX-License-Identifier: GPL-3.0-or-later
//! The live preview of the top bar readouts: GTK labels that mimic the
//! top bar, built from the same readout rules as the extension
//! (`ubikit_core::monitor::readouts`).

use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use ubikit_core::monitor::format::Locale;
use ubikit_core::monitor::readouts::{readout_blocks, readout_values, Bar, Block, ReadoutPrefs};

use super::Ctx;

/// The preview looks like the (dark) top bar in light and dark styles.
/// Single-line literals: xgettext's C lexer warns about multi-line ones.
pub const CSS: &str = concat!(
    ".ubikit-readout-preview {\n",
    "  background-color: #1e1e1e;\n",
    "  color: #ffffff;\n",
    "  border-radius: 12px;\n",
    "  padding: 6px 14px;\n",
    "}\n",
    ".ubikit-readout-preview .caption { font-size: 0.7em; font-weight: bold; }\n",
);

/// Pressure dot colors (GNOME palette), by `Block::dot`.
fn dot_color(dot: &str) -> &'static str {
    match dot {
        "normal" => "#33D17A",
        "caution" => "#F6D32D",
        "critical" => "#E01B24",
        _ => "#9A9996",
    }
}

/// The locale's decimal separator, as ubikitd reads it.
fn radix() -> char {
    // SAFETY: nl_langinfo returns a pointer to static storage that stays
    // valid until the next setlocale; it is copied at once, and the app
    // calls setlocale only at start-up (i18n::init).
    let p = unsafe { libc::nl_langinfo(libc::RADIXCHAR) };
    if p.is_null() {
        return '.';
    }
    // SAFETY: non-null and NUL-terminated per nl_langinfo's contract.
    let text = unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy();
    text.chars().next().unwrap_or('.')
}

/// Number formats with the translated patterns, the same as ubikitd's
/// `monitor_common::locale`.
pub fn locale() -> Locale {
    Locale {
        radix: radix(),
        // Translators: a percentage; Turkish puts the sign first ("%{}").
        percent: gettext("{}%"),
        // Translators: uptime of at least a day, e.g. "3d 4h".
        days_hours: gettext("{}d {}h"),
        // Translators: uptime of at least an hour, e.g. "5h 12min".
        hours_minutes: gettext("{}h {}min"),
        // Translators: uptime under an hour, e.g. "7min".
        minutes: gettext("{}min"),
        // Translators: battery time left, e.g. "3h 5m".
        remaining: gettext("{}h {}m"),
    }
}

/// The preview strip; it follows feature states and the settings until it
/// is destroyed.
pub fn build(ctx: &Rc<Ctx>) -> gtk::Box {
    let strip = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk::Align::Start)
        .margin_bottom(12)
        .css_classes(["card", "ubikit-readout-preview"])
        .build();
    strip.update_property(&[gtk::accessible::Property::Label(&gettext("Preview"))]);
    fill(&strip, ctx);
    let (weak, weak_ctx) = (strip.downgrade(), Rc::downgrade(ctx));
    ctx.on_change(move || {
        if let (Some(strip), Some(ctx)) = (weak.upgrade(), weak_ctx.upgrade()) {
            fill(&strip, &ctx);
        }
    });
    let (weak, weak_ctx) = (strip.downgrade(), Rc::downgrade(ctx));
    ctx.on_settings(&strip, move || {
        if let (Some(strip), Some(ctx)) = (weak.upgrade(), weak_ctx.upgrade()) {
            fill(&strip, &ctx);
        }
    });
    strip
}

fn fill(strip: &gtk::Box, ctx: &Ctx) {
    while let Some(child) = strip.first_child() {
        strip.remove(&child);
    }
    let prefs = ctx.prefs();
    let rp = ReadoutPrefs::from_prefs(&prefs);
    let values = readout_values(&ctx.states.borrow(), &rp);
    let blocks = readout_blocks(&rp, &values, &locale());
    if blocks.is_empty() {
        strip.append(
            &gtk::Label::builder()
                .label(gettext("No readouts on"))
                .css_classes(["dim-label"])
                .build(),
        );
        return;
    }
    for block in &blocks {
        strip.append(&block_widget(block, &prefs.bar_colors));
    }
}

fn block_widget(block: &Block, colors: &[String; 3]) -> gtk::Box {
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .build();
    let label = block
        .label
        .clone()
        .or_else(|| block.bar.as_ref().map(|b| b.letters.clone()));
    if let Some(label) = label {
        column.append(
            &gtk::Label::builder()
                .label(label)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
    }
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(4)
        .halign(gtk::Align::Center)
        .build();
    if let Some(icon) = &block.icon {
        row.append(&gtk::Image::from_icon_name(icon));
    }
    if let Some(bar) = &block.bar {
        row.append(&bar_widget(bar, colors));
    }
    if !block.lines.is_empty() {
        let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
        for line in &block.lines {
            lines.append(
                &gtk::Label::builder()
                    .label(line.as_str())
                    .css_classes(["numeric"])
                    .build(),
            );
        }
        row.append(&lines);
    }
    if let Some(dot) = &block.dot {
        row.append(&dot_widget(dot));
    }
    column.append(&row);
    column
}

fn rgba(text: &str) -> gtk::gdk::RGBA {
    gtk::gdk::RGBA::parse(text).unwrap_or(gtk::gdk::RGBA::WHITE)
}

/// A 10×20 bar: a frame filled `filled`/17 from the bottom in the level's
/// color; an unknown value is a dashed line across the middle.
fn bar_widget(bar: &Bar, colors: &[String; 3]) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(10)
        .content_height(20)
        .valign(gtk::Align::Center)
        .build();
    let color = rgba(match bar.level.as_str() {
        "critical" => &colors[2],
        "elevated" => &colors[1],
        _ => &colors[0],
    });
    let filled = bar.filled;
    area.set_draw_func(move |_, cr, width, height| {
        let (w, h) = (f64::from(width), f64::from(height));
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.6);
        cr.set_line_width(1.0);
        cr.rectangle(0.5, 0.5, w - 1.0, h - 1.0);
        let _ = cr.stroke();
        let inner = h - 3.0;
        match filled {
            Some(filled) => {
                let fill = inner * f64::from(filled.min(17)) / 17.0;
                cr.set_source_rgba(
                    f64::from(color.red()),
                    f64::from(color.green()),
                    f64::from(color.blue()),
                    1.0,
                );
                cr.rectangle(1.5, h - 1.5 - fill, w - 3.0, fill);
                let _ = cr.fill();
            }
            None => {
                cr.set_dash(&[2.0, 2.0], 0.0);
                cr.move_to(1.5, h / 2.0);
                cr.line_to(w - 1.5, h / 2.0);
                let _ = cr.stroke();
            }
        }
    });
    area
}

/// An 8 px round dot in the pressure color.
fn dot_widget(dot: &str) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(8)
        .content_height(8)
        .valign(gtk::Align::Center)
        .build();
    let color = rgba(dot_color(dot));
    area.set_draw_func(move |_, cr, width, height| {
        let r = f64::from(width.min(height)) / 2.0;
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            1.0,
        );
        cr.arc(
            f64::from(width) / 2.0,
            f64::from(height) / 2.0,
            r,
            0.0,
            std::f64::consts::TAU,
        );
        let _ = cr.fill();
    });
    area
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_use_the_c_locale_formats() {
        let loc = locale();
        assert_eq!(loc.radix, '.');
        assert_eq!(loc.percent, "{}%");
        assert_eq!(loc, Locale::english('.'));
    }

    #[test]
    fn unknown_pressure_is_grey() {
        assert_eq!(dot_color("critical"), "#E01B24");
        assert_eq!(dot_color("anything"), "#9A9996");
    }
}
