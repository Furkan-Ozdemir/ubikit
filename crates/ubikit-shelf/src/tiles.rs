// SPDX-License-Identifier: GPL-3.0-or-later
//! Shelf tiles: titles, selection, what a drag carries and the context menu.

use std::path::PathBuf;

use gettextrs::{gettext, ngettext};
use gio::prelude::*;
use serde_json::Value;

use crate::i18n::fill;

/// Tile edge, logical pixels (spec §10.2).
pub const TILE_SIZE: i32 = 88;

/// Selected tile ids in display order, plus the Shift anchor.
#[derive(Default, Debug)]
pub struct Selection {
    ids: Vec<String>,
    anchor: Option<String>,
}

impl Selection {
    /// Plain click selects one; Ctrl toggles; Shift selects the range from the anchor.
    pub fn click(&mut self, order: &[String], id: &str, ctrl: bool, shift: bool) {
        let pos = |id: &str| order.iter().position(|o| o == id);
        if shift {
            if let (Some(a), Some(b)) = (self.anchor.as_deref().and_then(pos), pos(id)) {
                let (lo, hi) = (a.min(b), a.max(b));
                self.ids = order[lo..=hi].to_vec();
                return;
            }
        }
        if ctrl {
            if let Some(i) = self.ids.iter().position(|s| s == id) {
                self.ids.remove(i);
            } else {
                self.ids.push(id.to_string());
            }
            self.sort(order);
        } else {
            self.ids = vec![id.to_string()];
        }
        self.anchor = Some(id.to_string());
    }

    /// Button press. Pressing a selected tile without Shift waits: the press
    /// may start a drag of the whole selection, so the click is applied on
    /// release (true) instead of now (false), as file managers do.
    pub fn press(&mut self, order: &[String], id: &str, ctrl: bool, shift: bool) -> bool {
        if !shift && self.contains(id) {
            return true;
        }
        self.click(order, id, ctrl, shift);
        false
    }

    pub fn select_all(&mut self, order: &[String]) {
        self.ids = order.to_vec();
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    /// Drops ids that are no longer shown.
    pub fn retain(&mut self, order: &[String]) {
        self.ids.retain(|id| order.contains(id));
        if self.anchor.as_ref().is_some_and(|a| !order.contains(a)) {
            self.anchor = None;
        }
    }

    fn sort(&mut self, order: &[String]) {
        self.ids
            .sort_by_key(|id| order.iter().position(|o| o == id).unwrap_or(usize::MAX));
    }

    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|s| s == id)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// Dragging a selected tile drags the whole selection.
pub fn drag_ids(selection: &Selection, id: &str) -> Vec<String> {
    if selection.contains(id) {
        selection.ids().to_vec()
    } else {
        vec![id.to_string()]
    }
}

pub fn find_node<'a>(nodes: &'a [Value], id: &str) -> Option<&'a Value> {
    for node in nodes {
        if node["id"] == id {
            return Some(node);
        }
        if let Some(found) = node["children"].as_array().and_then(|c| find_node(c, id)) {
            return Some(found);
        }
    }
    None
}

fn leaves<'a>(node: &'a Value, out: &mut Vec<&'a Value>) {
    match node["children"].as_array() {
        Some(children) if node["kind"] == "batch" => {
            for child in children {
                leaves(child, out);
            }
        }
        _ => out.push(node),
    }
}

fn leaves_of<'a>(nodes: &'a [Value], ids: &[String]) -> Vec<&'a Value> {
    let mut out = Vec::new();
    for id in ids {
        if let Some(node) = find_node(nodes, id) {
            leaves(node, &mut out);
        }
    }
    out
}

/// MOVE is offered only with `remove-after-drop` and no pinned item or leaf (§10.4).
pub fn move_allowed(nodes: &[Value], ids: &[String], remove_after_drop: bool) -> bool {
    remove_after_drop
        && ids
            .iter()
            .all(|id| find_node(nodes, id).is_some_and(|n| n["pinned"] != true))
        && leaves_of(nodes, ids).iter().all(|n| n["pinned"] != true)
}

/// The file a tile stands for: the item's path or the stored image.
pub fn local_path(node: &Value) -> Option<String> {
    match node["kind"].as_str()? {
        "file" => node["path"].as_str().map(str::to_string),
        "image" | "gif" => node["image"].as_str().map(str::to_string),
        _ => None,
    }
}

/// What "Copy" puts on the clipboard: a note's text or a link's URL.
pub fn copy_text(node: &Value) -> Option<String> {
    match node["kind"].as_str()? {
        "text" => node["text"].as_str().map(str::to_string),
        "link" => node["url"].as_str().map(str::to_string),
        _ => None,
    }
}

pub fn tile_title(node: &Value) -> String {
    let parts = &node["title_parts"];
    let text = parts["text"]
        .as_str()
        .or_else(|| parts.as_str())
        .unwrap_or_default();
    let kind = parts["kind"]
        .as_str()
        .or_else(|| node["kind"].as_str())
        .unwrap_or_default();
    match kind {
        "image" => gettext("Image"),
        "gif" => "GIF".to_string(),
        "batch" => {
            let n = node["children"].as_array().map_or(0, Vec::len);
            fill(
                &ngettext("{} item", "{} items", n as u32),
                &[&n.to_string()],
            )
        }
        _ => text.to_string(),
    }
}

/// "2 images, 3 links": the non-zero counts of a stack.
pub fn stack_tooltip(counts: &Value) -> String {
    let n = |key: &str| counts[key].as_u64().unwrap_or(0);
    let mut parts = Vec::new();
    let (images, files, notes, links) = (n("images"), n("files"), n("notes"), n("links"));
    if images > 0 {
        parts.push(fill(
            &ngettext("{} image", "{} images", images as u32),
            &[&images.to_string()],
        ));
    }
    if files > 0 {
        parts.push(fill(
            &ngettext("{} file", "{} files", files as u32),
            &[&files.to_string()],
        ));
    }
    if notes > 0 {
        parts.push(fill(
            &ngettext("{} note", "{} notes", notes as u32),
            &[&notes.to_string()],
        ));
    }
    if links > 0 {
        parts.push(fill(
            &ngettext("{} link", "{} links", links as u32),
            &[&links.to_string()],
        ));
    }
    parts.join(", ")
}

/// What dragging some tiles out carries (§10.4).
#[derive(Debug, Default, PartialEq)]
pub struct DragPayload {
    pub files: Vec<String>,
    pub texts: Vec<String>,
    pub links: Vec<String>,
    /// Set when the drag is exactly one stored image: also offered as a texture.
    pub image: Option<String>,
}

pub fn drag_content(nodes: &[Value], ids: &[String]) -> Option<DragPayload> {
    let leaves = leaves_of(nodes, ids);
    let mut p = DragPayload::default();
    for leaf in &leaves {
        match leaf["kind"].as_str().unwrap_or_default() {
            "file" if leaf["exists"] == true && leaf["mounted"] != false => {
                p.files.extend(local_path(leaf));
            }
            "image" | "gif" => p.files.extend(local_path(leaf)),
            "text" => p.texts.extend(copy_text(leaf)),
            "link" => {
                if let Some(url) = copy_text(leaf) {
                    p.texts.push(url.clone());
                    p.links.push(url);
                }
            }
            _ => {}
        }
    }
    if leaves.len() == 1 && leaves[0]["kind"] == "image" {
        p.image = local_path(leaves[0]);
    }
    (!p.files.is_empty() || !p.texts.is_empty()).then_some(p)
}

fn item(label: &str, action: &str, id: &str) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(action), Some(&id.to_variant()));
    item
}

/// Right-click menu (§10.2): Pin, Open, Open With…, Show in Folder, Copy, Remove.
pub fn menu_for(node: &Value) -> gio::Menu {
    let id = node["id"].as_str().unwrap_or_default();
    let kind = node["kind"].as_str().unwrap_or_default();
    let usable = node["exists"] != false && node["mounted"] != false;
    let menu = gio::Menu::new();
    let top = gio::Menu::new();
    if node["pinned"] == true {
        top.append_item(&item(&gettext("Unpin"), "shelf.unpin", id));
    } else {
        top.append_item(&item(&gettext("Pin"), "shelf.pin", id));
    }
    menu.append_section(None, &top);
    let open = gio::Menu::new();
    match kind {
        "file" | "image" | "gif" if usable => {
            open.append_item(&item(&gettext("Open"), "shelf.open", id));
            open.append_item(&item(&gettext("Open With…"), "shelf.open-with", id));
            open.append_item(&item(&gettext("Show in Folder"), "shelf.show-folder", id));
        }
        "link" => {
            open.append_item(&item(&gettext("Open"), "shelf.open", id));
            open.append_item(&item(&gettext("Copy"), "shelf.copy", id));
        }
        "text" => open.append_item(&item(&gettext("Copy"), "shelf.copy", id)),
        "batch" => open.append_item(&item(&gettext("Open"), "shelf.open", id)),
        _ => {}
    }
    if open.n_items() > 0 {
        menu.append_section(None, &open);
    }
    let end = gio::Menu::new();
    end.append_item(&item(&gettext("Remove"), "shelf.remove", id));
    menu.append_section(None, &end);
    menu
}

/// Every stored image or GIF file of the shelf, stacks included.
pub fn image_paths(nodes: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for node in nodes {
        if matches!(node["kind"].as_str(), Some("image" | "gif")) {
            out.extend(local_path(node));
        }
        if let Some(children) = node["children"].as_array() {
            out.extend(image_paths(children));
        }
    }
    out
}

/// Thumbnail bounds: twice the 56×48 preview, for HiDPI.
pub const THUMB_SIZE: (i32, i32) = (112, 96);

/// Decoded thumbnail pixels, ready for a `GdkMemoryTexture` on the main thread.
pub struct Thumb {
    pub bytes: glib::Bytes,
    pub width: i32,
    pub height: i32,
    pub stride: usize,
    pub has_alpha: bool,
}

/// Loads `path` scaled into [`THUMB_SIZE`], or nothing when it is missing,
/// unreadable or over `max_pixels`. Blocking: run it off the main thread.
pub fn load_thumbnail(path: &std::path::Path, max_pixels: u64) -> Option<Thumb> {
    let (_, width, height) = gdk_pixbuf::Pixbuf::file_info(path)?;
    if width <= 0 || height <= 0 || width as u64 * height as u64 > max_pixels {
        return None;
    }
    let pixbuf =
        gdk_pixbuf::Pixbuf::from_file_at_scale(path, THUMB_SIZE.0, THUMB_SIZE.1, true).ok()?;
    Some(Thumb {
        bytes: pixbuf.read_pixel_bytes(),
        width: pixbuf.width(),
        height: pixbuf.height(),
        stride: usize::try_from(pixbuf.rowstride()).ok()?,
        has_alpha: pixbuf.has_alpha(),
    })
}

pub fn path_buf(node: &Value) -> Option<PathBuf> {
    local_path(node).map(PathBuf::from)
}

/// One 88×88 tile; the inner box carries the node id as its widget name. A
/// stored image or GIF gets an empty picture for its thumbnail, which the
/// caller fills off the main thread (never decoded here).
pub fn tile_widget(node: &Value, selected: bool) -> (gtk::Box, Option<gtk::Picture>) {
    use gtk::prelude::*;
    let id = node["id"].as_str().unwrap_or_default();
    let kind = node["kind"].as_str().unwrap_or_default();
    let tile = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .width_request(TILE_SIZE)
        .height_request(TILE_SIZE)
        .css_classes(["ubikit-shelf-tile"])
        .name(id)
        .build();
    if selected {
        tile.add_css_class("ubikit-shelf-selected");
    }
    let overlay = gtk::Overlay::builder().halign(gtk::Align::Center).build();
    let picture = matches!(kind, "image" | "gif").then(|| {
        gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .width_request(56)
            .height_request(48)
            .build()
    });
    let visual: gtk::Widget = match &picture {
        Some(picture) => picture.clone().upcast(),
        None => {
            let image = match kind {
                "file" => {
                    let path = node["path"].as_str().unwrap_or_default();
                    let (content_type, _) = gio::content_type_guess(Some(path), None);
                    gtk::Image::from_gicon(&gio::content_type_get_icon(&content_type))
                }
                "link" => gtk::Image::from_icon_name("insert-link-symbolic"),
                "text" => gtk::Image::from_icon_name("text-x-generic-symbolic"),
                _ => gtk::Image::from_icon_name("view-paged-symbolic"),
            };
            image.set_pixel_size(48);
            image.upcast()
        }
    };
    overlay.set_child(Some(&visual));
    if node["pinned"] == true {
        let pin = gtk::Image::builder()
            .icon_name("view-pin-symbolic")
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .css_classes(["ubikit-shelf-badge"])
            .build();
        overlay.add_overlay(&pin);
    }
    if kind == "batch" {
        let n = node["children"].as_array().map_or(0, Vec::len);
        let badge = gtk::Label::builder()
            .label(n.to_string())
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .css_classes(["ubikit-shelf-badge"])
            .build();
        overlay.add_overlay(&badge);
        tile.set_tooltip_text(Some(&stack_tooltip(&node["counts"])));
    }
    tile.append(&overlay);
    let title = gtk::Label::builder()
        .label(tile_title(node))
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .lines(2)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(10)
        .justify(gtk::Justification::Center)
        .css_classes(["caption"])
        .build();
    tile.append(&title);
    if node["mounted"] == false {
        tile.add_css_class("ubikit-shelf-unmounted");
        tile.set_tooltip_text(Some(&gettext("Not mounted")));
    }
    (tile, picture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn clicks_select_like_a_file_manager() {
        let order = ids(&["a", "b", "c", "d"]);
        let mut s = Selection::default();
        s.click(&order, "b", false, false);
        assert_eq!(s.ids(), ["b"]);
        s.click(&order, "d", false, true);
        assert_eq!(s.ids(), ["b", "c", "d"]);
        s.click(&order, "a", true, false);
        assert_eq!(s.ids(), ["a", "b", "c", "d"]);
        s.click(&order, "c", true, false);
        assert_eq!(s.ids(), ["a", "b", "d"]);
        s.click(&order, "a", false, false);
        assert_eq!(s.ids(), ["a"]);
        s.select_all(&order);
        assert_eq!(s.len(), 4);
        s.retain(&ids(&["a", "c"]));
        assert_eq!(s.ids(), ["a", "c"]);
        s.clear();
        assert!(s.is_empty());
        s.click(&order, "c", false, true);
        assert_eq!(s.ids(), ["c"]);
    }

    #[test]
    fn dragging_a_selected_tile_drags_the_selection() {
        let order = ids(&["a", "b", "c"]);
        let mut s = Selection::default();
        s.click(&order, "a", false, false);
        s.click(&order, "c", true, false);
        assert_eq!(drag_ids(&s, "c"), ["a", "c"]);
        assert_eq!(drag_ids(&s, "b"), ["b"]);
    }

    #[test]
    fn pressing_a_selected_tile_waits_for_release() {
        let order = ids(&["a", "b", "c"]);
        let mut s = Selection::default();
        s.click(&order, "a", false, false);
        s.click(&order, "c", true, false);
        // A press on a selected tile leaves the selection for the drag…
        assert!(s.press(&order, "c", false, false));
        assert_eq!(s.ids(), ["a", "c"]);
        assert_eq!(drag_ids(&s, "c"), ["a", "c"]);
        assert!(s.press(&order, "a", true, false));
        assert_eq!(drag_ids(&s, "a"), ["a", "c"]);
        // …and a release without a drag finishes the click.
        s.click(&order, "a", true, false);
        assert_eq!(s.ids(), ["c"]);
        // Unselected tiles and Shift act at once.
        assert!(!s.press(&order, "b", false, false));
        assert_eq!(s.ids(), ["b"]);
        assert!(!s.press(&order, "c", false, true));
        assert_eq!(s.ids(), ["b", "c"]);
        assert!(!s.press(&order, "b", false, true));
        assert_eq!(s.ids(), ["b"]);
    }

    fn shelf() -> Vec<serde_json::Value> {
        vec![
            json!({"id": "f", "kind": "file", "pinned": false, "path": "/tmp/f.txt", "exists": true, "mounted": true,
                   "title_parts": {"kind": "file", "text": "f.txt"}}),
            json!({"id": "i", "kind": "image", "pinned": true, "image": "/s/i.png", "exists": true, "mounted": true,
                   "title_parts": {"kind": "image"}}),
            json!({"id": "t", "kind": "text", "pinned": false, "text": "a note", "exists": true, "mounted": true,
                   "title_parts": {"kind": "text", "text": "a note"}}),
            json!({"id": "l", "kind": "link", "pinned": false, "url": "https://x.org/p", "exists": true, "mounted": true,
                   "title_parts": {"kind": "host", "text": "x.org"}}),
            json!({"id": "s", "kind": "batch", "pinned": false, "exists": true, "mounted": true,
            "title_parts": {"kind": "batch"},
            "counts": {"images": 0, "files": 1, "notes": 1, "links": 0},
            "children": [
                {"id": "s1", "kind": "file", "pinned": false, "path": "/tmp/s1", "exists": true, "mounted": true,
                 "title_parts": {"kind": "file", "text": "s1"}},
                {"id": "s2", "kind": "text", "pinned": true, "text": "x", "exists": true, "mounted": true,
                 "title_parts": {"kind": "text", "text": "x"}}
            ]}),
            json!({"id": "u", "kind": "file", "pinned": false, "path": "/media/u/STICK/a", "exists": false, "mounted": false,
                   "title_parts": {"kind": "file", "text": "a"}}),
        ]
    }

    #[test]
    fn titles_come_from_title_parts() {
        let nodes = shelf();
        assert_eq!(tile_title(&nodes[0]), "f.txt");
        assert_eq!(tile_title(&nodes[1]), "Image");
        assert_eq!(tile_title(&nodes[3]), "x.org");
        assert_eq!(tile_title(&nodes[4]), "2 items");
        assert_eq!(
            tile_title(&json!({"kind": "gif", "title_parts": {"kind": "gif"}})),
            "GIF"
        );
        assert_eq!(
            tile_title(&json!({"kind": "text", "title_parts": "plain"})),
            "plain"
        );
        assert_eq!(stack_tooltip(&nodes[4]["counts"]), "1 file, 1 note");
        assert_eq!(
            stack_tooltip(&json!({"images": 2, "files": 0, "notes": 0, "links": 3})),
            "2 images, 3 links"
        );
    }

    #[test]
    fn nodes_are_found_at_any_depth() {
        let nodes = shelf();
        assert_eq!(find_node(&nodes, "s2").unwrap()["text"], "x");
        assert!(find_node(&nodes, "nope").is_none());
        assert_eq!(local_path(&nodes[0]).as_deref(), Some("/tmp/f.txt"));
        assert_eq!(local_path(&nodes[1]).as_deref(), Some("/s/i.png"));
        assert_eq!(local_path(&nodes[2]), None);
        assert_eq!(copy_text(&nodes[2]).as_deref(), Some("a note"));
        assert_eq!(copy_text(&nodes[3]).as_deref(), Some("https://x.org/p"));
        assert_eq!(copy_text(&nodes[0]), None);
    }

    #[test]
    fn move_needs_remove_after_drop_and_no_pinned_leaf() {
        let nodes = shelf();
        assert!(move_allowed(&nodes, &ids(&["f", "t"]), true));
        assert!(!move_allowed(&nodes, &ids(&["f", "t"]), false));
        assert!(!move_allowed(&nodes, &ids(&["f", "i"]), true));
        assert!(!move_allowed(&nodes, &ids(&["s"]), true));
    }

    #[test]
    fn a_drag_carries_files_texts_and_links() {
        let nodes = shelf();
        let p = drag_content(&nodes, &ids(&["f", "t", "l", "u"])).unwrap();
        assert_eq!(p.files, ["/tmp/f.txt"]);
        assert_eq!(p.texts, ["a note", "https://x.org/p"]);
        assert_eq!(p.links, ["https://x.org/p"]);
        assert_eq!(p.image, None);
        let p = drag_content(&nodes, &ids(&["i"])).unwrap();
        assert_eq!(p.files, ["/s/i.png"]);
        assert_eq!(p.image.as_deref(), Some("/s/i.png"));
        let p = drag_content(&nodes, &ids(&["s"])).unwrap();
        assert_eq!(p.files, ["/tmp/s1"]);
        assert_eq!(p.texts, ["x"]);
        assert!(drag_content(&nodes, &ids(&["u"])).is_none());
    }

    #[test]
    fn stored_images_are_listed_at_any_depth() {
        let mut nodes = shelf();
        nodes[4]["children"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "g", "kind": "gif", "image": "/s/g.gif"}));
        assert_eq!(image_paths(&nodes), ["/s/i.png", "/s/g.gif"]);
    }

    #[test]
    fn thumbnails_are_small_and_bounded() {
        let dir = std::env::temp_dir().join(format!("ubikit-shelf-{}-thumb", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.png");
        let pixbuf =
            gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, true, 8, 600, 400).unwrap();
        pixbuf.fill(0x3366ccff);
        pixbuf.savev(&path, "png", &[]).unwrap();
        let thumb = load_thumbnail(&path, 1_000_000).unwrap();
        assert_eq!((thumb.width, thumb.height), (THUMB_SIZE.0, 75));
        assert!(thumb.has_alpha);
        assert!(thumb.stride >= thumb.width as usize * 4);
        assert!(thumb.bytes.len() >= thumb.stride * (thumb.height as usize - 1));
        assert!(load_thumbnail(&path, 1000).is_none());
        assert!(load_thumbnail(&dir.join("missing.png"), 1_000_000).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn actions(menu: &gio::Menu) -> Vec<String> {
        use gio::prelude::*;
        let mut out = Vec::new();
        for section in 0..menu.n_items() {
            let link = menu.item_link(section, "section").unwrap();
            for i in 0..link.n_items() {
                let action = link
                    .item_attribute_value(i, "action", Some(glib::VariantTy::STRING))
                    .and_then(|v| v.get::<String>())
                    .unwrap();
                out.push(action);
            }
        }
        out
    }

    #[test]
    fn context_menus_fit_the_item() {
        let nodes = shelf();
        assert_eq!(
            actions(&menu_for(&nodes[0])),
            [
                "shelf.pin",
                "shelf.open",
                "shelf.open-with",
                "shelf.show-folder",
                "shelf.remove"
            ]
        );
        assert_eq!(
            actions(&menu_for(&nodes[1])),
            [
                "shelf.unpin",
                "shelf.open",
                "shelf.open-with",
                "shelf.show-folder",
                "shelf.remove"
            ]
        );
        assert_eq!(
            actions(&menu_for(&nodes[2])),
            ["shelf.pin", "shelf.copy", "shelf.remove"]
        );
        assert_eq!(
            actions(&menu_for(&nodes[3])),
            ["shelf.pin", "shelf.open", "shelf.copy", "shelf.remove"]
        );
        assert_eq!(
            actions(&menu_for(&nodes[4])),
            ["shelf.pin", "shelf.open", "shelf.remove"]
        );
        assert_eq!(actions(&menu_for(&nodes[5])), ["shelf.pin", "shelf.remove"]);
    }
}
