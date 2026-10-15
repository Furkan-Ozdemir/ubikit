// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 prototype (spec §4.2): a GTK4 window that stays hidden until the
//! dnd-probe extension calls its `show` action during a drag, then logs
//! what the drop target sees. Logs carry kinds and sizes, never content.

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

const APP_ID: &str = "io.github.furkan.Ubikit.ShelfProbe";

/// CLOCK_MONOTONIC in ms, the same clock as GLib.get_monotonic_time() in the shell.
fn now_ms() -> i64 {
    glib::monotonic_time() / 1000
}

fn log(event: &str) {
    println!("[shelf-dnd] t={} {event}", now_ms());
}

fn describe(value: &glib::Value) -> String {
    if let Ok(files) = value.get::<gdk::FileList>() {
        let all = files.files();
        let local = all.iter().filter(|f| f.path().is_some()).count();
        return format!("files count={} local={local}", all.len());
    }
    if let Ok(texture) = value.get::<gdk::Texture>() {
        return format!("texture {}x{}", texture.width(), texture.height());
    }
    if let Ok(text) = value.get::<String>() {
        let t = text.trim();
        let link = t.starts_with("http://") || t.starts_with("https://");
        return format!(
            "text chars={} lines={} link={link}",
            t.chars().count(),
            t.lines().count()
        );
    }
    format!("other type={}", value.type_())
}

fn build(app: &gtk::Application) -> gtk::ApplicationWindow {
    let label = gtk::Label::new(Some("Drop here (G2 probe)"));
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Shelf probe")
        .default_width(340)
        .default_height(260)
        .resizable(false)
        .decorated(false)
        .child(&label)
        .build();
    let target = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY);
    target.set_types(&[
        gdk::FileList::static_type(),
        gdk::Texture::static_type(),
        String::static_type(),
    ]);
    target.connect_enter(|t, x, y| {
        let formats = t
            .current_drop()
            .map(|d| d.formats().to_str().to_string())
            .unwrap_or_default();
        log(&format!("enter x={x:.0} y={y:.0} formats={formats}"));
        gdk::DragAction::COPY
    });
    target.connect_leave(|_| log("leave"));
    target.connect_drop(|_, value, _, _| {
        log(&format!("drop {}", describe(value)));
        true
    });
    window.add_controller(target);
    window.connect_map(|_| log("mapped"));
    window.connect_unmap(|_| log("unmapped"));
    window
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder().application_id(APP_ID).build();
    let window: Rc<RefCell<Option<gtk::ApplicationWindow>>> = Rc::default();
    app.connect_startup(|app| {
        // Stay alive without a window; the extension activates `show`.
        std::mem::forget(app.hold());
        log("ready");
    });
    app.connect_activate(|_| log("activate"));
    let show_window = window.clone();
    let show = gio::ActionEntry::builder("show")
        .parameter_type(Some(&<(i32, i32)>::static_variant_type()))
        .activate(move |app: &gtk::Application, _, param| {
            let (x, y) = param
                .and_then(|p| p.get::<(i32, i32)>())
                .unwrap_or((-1, -1));
            log(&format!("show requested pointer={x},{y}"));
            let w = show_window
                .borrow_mut()
                .get_or_insert_with(|| build(app))
                .clone();
            w.present();
        })
        .build();
    let hide_window = window.clone();
    let hide = gio::ActionEntry::builder("hide")
        .activate(move |_: &gtk::Application, _, _| {
            if let Some(w) = hide_window.borrow().as_ref() {
                w.set_visible(false);
            }
        })
        .build();
    app.add_action_entries([show, hide]);
    app.run_with_args::<&str>(&[])
}
