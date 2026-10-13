// SPDX-License-Identifier: GPL-3.0-or-later
//! Live feature state for settings pages: GetState once, then follow
//! FeatureStateChanged until the page is destroyed.

use std::cell::RefCell;

use adw::prelude::*;
use futures_util::StreamExt;
use gettextrs::gettext;
use serde_json::Value;

use crate::client::{error_text, UbikitProxy};

thread_local! {
    /// The "Try Again" handler of each banner, so a new one replaces the old.
    static RETRY_HANDLERS: RefCell<Vec<(glib::WeakRef<adw::Banner>, glib::SignalHandlerId)>> =
        const { RefCell::new(Vec::new()) };
}

/// Calls `on_state` with the feature's state now and on every change, until
/// `owner` is gone.
pub fn watch(
    proxy: UbikitProxy<'static>,
    feature: &'static str,
    owner: &gtk::Widget,
    on_state: impl Fn(Value) + 'static,
) {
    let owner = owner.downgrade();
    glib::spawn_future_local(async move {
        // Subscribe first so a change between the two calls is not lost.
        let Ok(mut changes) = proxy.receive_feature_state_changed().await else {
            return;
        };
        if let Ok(text) = proxy.get_state(feature).await {
            if owner.upgrade().is_none() {
                return;
            }
            if let Ok(state) = serde_json::from_str(&text) {
                on_state(state);
            }
        }
        while let Some(signal) = changes.next().await {
            if owner.upgrade().is_none() {
                break;
            }
            let Ok(args) = signal.args() else { continue };
            if args.feature() != feature {
                continue;
            }
            if let Ok(state) = serde_json::from_str(args.state()) {
                on_state(state);
            }
        }
    });
}

pub async fn invoke(
    proxy: &UbikitProxy<'_>,
    feature: &str,
    action: &str,
    args: Value,
) -> Result<Value, String> {
    let text = proxy
        .invoke(feature, action, &args.to_string())
        .await
        .map_err(|e| error_text(&e))?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

/// Fire-and-forget `Invoke`; a failure becomes a toast.
pub fn send(
    proxy: &UbikitProxy<'static>,
    feature: &'static str,
    toast: &adw::ToastOverlay,
    action: &'static str,
    args: Value,
) {
    let (proxy, toast) = (proxy.clone(), toast.clone());
    glib::spawn_future_local(async move {
        if let Err(e) = invoke(&proxy, feature, action, args).await {
            self::toast(&toast, &e);
        }
    });
}

pub fn status_banner() -> adw::Banner {
    adw::Banner::builder().revealed(false).build()
}

/// error → message + "Try Again"; reconnecting → message, no button.
pub fn show_status(banner: &adw::Banner, state: &Value, retry: impl Fn() + 'static) {
    let old: Vec<_> = RETRY_HANDLERS.with(|h| h.borrow_mut().drain(..).collect());
    for (weak, id) in old {
        match weak.upgrade() {
            Some(b) if &b == banner => b.disconnect(id),
            Some(b) => RETRY_HANDLERS.with(|h| h.borrow_mut().push((b.downgrade(), id))),
            None => {}
        }
    }
    if state["status"] == "error" {
        banner.set_title(&glib::markup_escape_text(
            state["message"].as_str().unwrap_or_default(),
        ));
        banner.set_button_label(Some(&gettext("Try Again")));
        let id = banner.connect_button_clicked(move |_| retry());
        RETRY_HANDLERS.with(|h| h.borrow_mut().push((banner.downgrade(), id)));
        banner.set_revealed(true);
    } else if state["server"] == "reconnecting" {
        banner.set_title(&gettext("Reconnecting to the sound server…"));
        banner.set_button_label(None);
        banner.set_revealed(true);
    } else {
        banner.set_revealed(false);
    }
}

/// What every sound page is made of: a status banner above a preferences page.
pub struct Shell {
    pub root: adw::ToastOverlay,
    pub banner: adw::Banner,
    pub page: adw::PreferencesPage,
}

pub fn shell() -> Shell {
    let banner = status_banner();
    let page = adw::PreferencesPage::builder().vexpand(true).build();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&banner);
    column.append(&page);
    let root = adw::ToastOverlay::new();
    root.set_child(Some(&column));
    Shell { root, banner, page }
}

pub fn toast(overlay: &adw::ToastOverlay, text: &str) {
    overlay.add_toast(adw::Toast::new(&glib::markup_escape_text(text)));
}

/// Page shown when the feature's GSettings schema is not installed.
pub fn missing_settings() -> gtk::Widget {
    adw::StatusPage::builder()
        .icon_name("dialog-warning-symbolic")
        .title(gettext("Settings Are Missing"))
        .description(gettext("Reinstall Ubikit to restore its settings."))
        .build()
        .upcast()
}

/// Whether live controls should react: the feature runs and the sound
/// server is connected.
pub fn is_live(state: &Value) -> bool {
    state["status"] == "running" && state["server"] != "reconnecting"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn controls_are_live_only_while_running_and_connected() {
        assert!(is_live(
            &json!({"status": "running", "server": "connected"})
        ));
        assert!(!is_live(
            &json!({"status": "running", "server": "reconnecting"})
        ));
        assert!(!is_live(&json!({"status": "error", "message": "x"})));
        assert!(!is_live(&json!({"status": "stopped"})));
    }
}
