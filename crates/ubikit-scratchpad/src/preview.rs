// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only Markdown preview (spec §10.3): `markdown::render` blocks drawn
//! with text tags. It never changes the stored text.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::gdk;
use gtk::prelude::*;
use ubikit_core::scratchpad::markdown::{self, Block, Inline, Style};

/// Character range of a link in the preview buffer and its target.
type Link = (i32, i32, String);

pub struct Preview {
    root: gtk::ScrolledWindow,
    view: gtk::TextView,
    links: Rc<RefCell<Vec<Link>>>,
}

const HEADING_SCALES: [f64; 3] = [1.6, 1.35, 1.15];
const INDENT: i32 = 18;
const MARGIN: i32 = 12;

fn tag(table: &gtk::TextTagTable, name: &str) -> gtk::TextTag {
    let tag = gtk::TextTag::new(Some(name));
    table.add(&tag);
    tag
}

fn build_tags(table: &gtk::TextTagTable) {
    for (i, scale) in HEADING_SCALES.iter().enumerate() {
        let t = tag(table, &format!("h{}", i + 1));
        t.set_scale(*scale);
        t.set_weight(700);
        t.set_pixels_below_lines(4);
    }
    tag(table, "bold").set_weight(700);
    tag(table, "italic").set_style(gtk::pango::Style::Italic);
    tag(table, "strike").set_strikethrough(true);
    tag(table, "code").set_family(Some("monospace"));
    let link = tag(table, "link");
    link.set_underline(gtk::pango::Underline::Single);
    for depth in 0..=3 {
        tag(table, &format!("indent{depth}")).set_left_margin(MARGIN + INDENT * (depth + 1));
    }
    let quote = tag(table, "quote");
    quote.set_left_margin(MARGIN + INDENT / 2);
    tag(table, "dim");
    let block = tag(table, "code-block");
    block.set_family(Some("monospace"));
    block.set_left_margin(MARGIN + 6);
}

impl Preview {
    pub fn new() -> Preview {
        let table = gtk::TextTagTable::new();
        build_tags(&table);
        let buffer = gtk::TextBuffer::new(Some(&table));
        let view = gtk::TextView::builder()
            .buffer(&buffer)
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk::WrapMode::WordChar)
            .left_margin(MARGIN)
            .right_margin(MARGIN)
            .top_margin(8)
            .bottom_margin(8)
            .css_classes(["ubikit-scratchpad-text", "ubikit-scratchpad-preview"])
            .build();
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .child(&view)
            .build();
        let links: Rc<RefCell<Vec<Link>>> = Rc::default();

        let click = gtk::GestureClick::new();
        let at_click = links.clone();
        click.connect_released(move |g, _, x, y| {
            let Some(view) = g.widget().and_downcast::<gtk::TextView>() else {
                return;
            };
            // A drag that selected text is not a click on a link.
            if view.buffer().has_selection() {
                return;
            }
            let Some(url) = link_at(&view, &at_click.borrow(), x, y) else {
                return;
            };
            // Not gtk::UriLauncher: the browser opens in the session's language (§27).
            let context = view.display().app_launch_context();
            ubikit_core::language::launch::open_uri(&url, &context, |result| {
                if let Err(e) = result {
                    eprintln!(
                        "ubikit-scratchpad: cannot open a link: {:?}",
                        e.kind::<gio::IOErrorEnum>()
                    );
                }
            });
        });
        view.add_controller(click);

        let motion = gtk::EventControllerMotion::new();
        let at_motion = links.clone();
        motion.connect_motion(move |m, x, y| {
            let Some(view) = m.widget().and_downcast::<gtk::TextView>() else {
                return;
            };
            let over = link_at(&view, &at_motion.borrow(), x, y).is_some();
            view.set_cursor_from_name(Some(if over { "pointer" } else { "text" }));
        });
        view.add_controller(motion);

        Preview { root, view, links }
    }

    pub fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    /// Draws `text` afresh.
    pub fn show(&self, text: &str) {
        self.color_tags();
        let buffer = self.view.buffer();
        buffer.set_text("");
        let mut links = Vec::new();
        let blocks = markdown::render(text);
        let last = blocks.len().saturating_sub(1);
        for (i, block) in blocks.iter().enumerate() {
            draw_block(&buffer, block, &mut links);
            if i != last {
                let mut end = buffer.end_iter();
                buffer.insert(&mut end, "\n");
            }
        }
        *self.links.borrow_mut() = links;
        if let Some(a) = self.view.vadjustment() {
            a.set_value(0.0);
        }
    }

    /// Colours follow the current theme, so they are set at each draw.
    fn color_tags(&self) {
        let table = self.view.buffer().tag_table();
        let fg = self.view.color();
        let dim = gdk::RGBA::new(fg.red(), fg.green(), fg.blue(), 0.6);
        let shade = gdk::RGBA::new(fg.red(), fg.green(), fg.blue(), 0.08);
        let accent = if adw::StyleManager::default().is_dark() {
            gdk::RGBA::new(0.47, 0.68, 0.93, 1.0)
        } else {
            gdk::RGBA::new(0.11, 0.42, 0.85, 1.0)
        };
        if let Some(t) = table.lookup("dim") {
            t.set_foreground_rgba(Some(&dim));
        }
        if let Some(t) = table.lookup("quote") {
            t.set_foreground_rgba(Some(&dim));
        }
        if let Some(t) = table.lookup("code") {
            t.set_background_rgba(Some(&shade));
        }
        if let Some(t) = table.lookup("code-block") {
            t.set_paragraph_background_rgba(Some(&shade));
        }
        if let Some(t) = table.lookup("link") {
            t.set_foreground_rgba(Some(&accent));
        }
    }
}

fn insert_tagged(buffer: &gtk::TextBuffer, text: &str, tags: &[&str]) {
    let mut end = buffer.end_iter();
    buffer.insert_with_tags_by_name(&mut end, text, tags);
}

fn draw_inline(
    buffer: &gtk::TextBuffer,
    inline: &Inline,
    line_tags: &[&str],
    links: &mut Vec<Link>,
) {
    let base = buffer.end_iter().offset();
    insert_tagged(buffer, &inline.text, line_tags);
    for run in &inline.runs {
        let start = base + i32::try_from(run.start).unwrap_or(i32::MAX - base);
        let end = base + i32::try_from(run.end).unwrap_or(i32::MAX - base);
        let name = match &run.style {
            Style::Bold => "bold",
            Style::Italic => "italic",
            Style::Strike => "strike",
            Style::Code => "code",
            Style::Link(url) => {
                links.push((start, end, url.clone()));
                "link"
            }
        };
        buffer.apply_tag_by_name(
            name,
            &buffer.iter_at_offset(start),
            &buffer.iter_at_offset(end),
        );
    }
}

fn draw_block(buffer: &gtk::TextBuffer, block: &Block, links: &mut Vec<Link>) {
    match block {
        Block::Heading { level, inline } => {
            let name = format!("h{}", (*level).clamp(1, 3));
            draw_inline(buffer, inline, &[&name], links);
        }
        Block::Item {
            ordered,
            depth,
            inline,
        } => {
            let indent = format!("indent{}", (*depth).min(3));
            let bullet = match ordered {
                Some(n) => format!("{n}. "),
                None => "\u{2022} ".to_string(),
            };
            insert_tagged(buffer, &bullet, &[&indent, "dim"]);
            draw_inline(buffer, inline, &[&indent], links);
        }
        Block::Quote { inline } => {
            insert_tagged(buffer, "\u{258E} ", &["quote"]);
            draw_inline(buffer, inline, &["quote"], links);
        }
        Block::Code { text } => insert_tagged(buffer, text, &["code-block"]),
        Block::Rule => insert_tagged(buffer, &"\u{2500}".repeat(24), &["dim"]),
        Block::Paragraph { inline } => draw_inline(buffer, inline, &[], links),
        Block::Blank => {}
    }
}

/// The target of the link under (x, y) in widget coordinates, if it may open.
fn link_at(view: &gtk::TextView, links: &[Link], x: f64, y: f64) -> Option<String> {
    let (bx, by) = view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
    let iter = view.iter_at_location(bx, by)?;
    let at = iter.offset();
    links
        .iter()
        .find(|(start, end, _)| *start <= at && at < *end)
        .map(|(_, _, url)| url.trim().to_string())
        .filter(|url| openable(url))
}

/// Only web and mail links open: note text is untrusted, and `file://` or a
/// custom handler could run something. An empty target (`[a]()`) is no link.
fn openable(url: &str) -> bool {
    glib::Uri::peek_scheme(url)
        .is_some_and(|scheme| matches!(scheme.as_str(), "http" | "https" | "mailto"))
}

#[cfg(test)]
mod tests {
    use super::openable;

    #[test]
    fn only_web_and_mail_links_open() {
        assert!(openable("https://example.org") && openable("HTTP://x") && openable("mailto:a@b"));
        for url in [
            "",
            " ",
            "file:///etc/passwd",
            "example.org",
            "ssh://h",
            "javascript:x",
        ] {
            assert!(!openable(url), "{url}");
        }
    }
}
