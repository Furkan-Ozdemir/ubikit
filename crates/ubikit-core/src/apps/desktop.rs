// SPDX-License-Identifier: GPL-3.0-or-later
//! `.desktop` entry parsing (spec §5.3, §6.4): a plain line parser, not
//! `glib::KeyFile`. Only the `[Desktop Entry]` group and unlocalized keys
//! are read; `Type=Application` is required.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopKeys {
    pub name: String,
    pub exec: Option<String>,
    pub try_exec: Option<String>,
    pub icon: Option<String>,
    pub no_display: bool,
    pub hidden: bool,
    pub startup_wm_class: Option<String>,
    pub snap_instance: Option<String>,
    pub flatpak: Option<String>,
    pub ubikit_appimage: Option<String>,
}

/// The `[Desktop Entry]` keys, or `None` when the file is not an application entry.
///
/// Like `GKeyFile`: a repeated group continues the first, a repeated key
/// replaces the earlier value, space around `=` is ignored.
pub fn parse(text: &str) -> Option<DesktopKeys> {
    let mut keys = DesktopKeys::default();
    let mut in_entry = false;
    let mut application = false;
    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line).trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_entry = line.trim_end() == "[Desktop Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !in_entry {
            continue;
        }
        let value = unescape(value.trim_start());
        let text = || (!value.is_empty()).then(|| value.clone());
        match key.trim_end() {
            "Type" => application = value == "Application",
            "Name" => keys.name = value.clone(),
            "Exec" => keys.exec = text(),
            "TryExec" => keys.try_exec = text(),
            "Icon" => keys.icon = text(),
            "NoDisplay" => keys.no_display = boolean(&value),
            "Hidden" => keys.hidden = boolean(&value),
            "StartupWMClass" => keys.startup_wm_class = text(),
            "X-SnapInstanceName" => keys.snap_instance = text(),
            "X-Flatpak" => keys.flatpak = text(),
            "X-Ubikit-AppImage" => keys.ubikit_appimage = text(),
            // Localized (`Name[tr]`) and other keys are not read.
            _ => {}
        }
    }
    application.then_some(keys)
}

fn boolean(value: &str) -> bool {
    matches!(value, "true" | "1")
}

/// The string escapes `\s`, `\n`, `\t`, `\r` and `\\`; an unknown escape is kept as is.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Drops leading `env` and VAR=value words, field codes (%f %U …), unquotes; returns the program word (absolute path or name).
///
/// `exec` is the parsed `Exec` value (string escapes already undone); this
/// applies the Exec quoting rules on top. An unterminated quote gives `None`.
pub fn exec_program(exec: &str) -> Option<String> {
    let words = exec_words(exec)?;
    let mut rest = words.iter().map(String::as_str).filter(|w| !w.is_empty());
    let mut word = rest.next()?;
    if word == "env" {
        word = rest.next()?;
    }
    while is_assignment(word) {
        word = rest.next()?;
    }
    Some(word.to_string())
}

/// `NAME=value` with a shell variable name.
fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Exec field codes, expanded over the whole line before quoting as GLib
/// does: `%%` is `%` (inside quotes too) and `%` with any other character
/// (`%f`, `%U`, `%i` …) is dropped.
fn expand_field_codes(exec: &str) -> String {
    let mut out = String::with_capacity(exec.len());
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
        } else if chars.next() == Some('%') {
            out.push('%');
        }
    }
    out
}

/// Exec words after `expand_field_codes`: unquoted ones split at spaces; a
/// double-quoted one unescapes `\"`, `` \` ``, `\$` and `\\`.
fn exec_words(exec: &str) -> Option<Vec<String>> {
    let expanded = expand_field_codes(exec);
    let mut words = Vec::new();
    let mut chars = expanded.chars().peekable();
    loop {
        while chars.next_if(|c| *c == ' ' || *c == '\t').is_some() {}
        let Some(&first) = chars.peek() else {
            return Some(words);
        };
        let mut word = String::new();
        if first == '"' {
            chars.next();
            loop {
                match chars.next()? {
                    '"' => break,
                    '\\' => word.push(chars.next()?),
                    c => word.push(c),
                }
            }
        } else {
            while let Some(c) = chars.next_if(|c| *c != ' ' && *c != '\t') {
                word.push(c);
            }
        }
        words.push(word);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(body: &str) -> String {
        format!("[Desktop Entry]\nType=Application\nName=App\n{body}")
    }

    fn program(exec_line: &str) -> Option<String> {
        let keys = parse(&entry(&format!("Exec={exec_line}\n"))).expect("valid entry");
        exec_program(keys.exec.as_deref()?)
    }

    #[test]
    fn desktop_exec_variants() {
        assert_eq!(
            program("env BAMF_DESKTOP_FILE_HINT=/x /snap/bin/firefox %u").as_deref(),
            Some("/snap/bin/firefox")
        );
        assert_eq!(
            program("\"/opt/My App/run\" --x %F").as_deref(),
            Some("/opt/My App/run")
        );
        assert_eq!(program("flatpak run org.x.Y").as_deref(), Some("flatpak"));
        assert_eq!(program("gedit %U").as_deref(), Some("gedit"));
        assert_eq!(program("A=1 B=2 prog").as_deref(), Some("prog"));
        // Exec quoting inside the string escape: `\\\\` is one `\`, `\\"` one `"`.
        assert_eq!(
            program(r#""/opt/a\\\\b \\"c\\"/run" %f"#).as_deref(),
            Some(r#"/opt/a\b "c"/run"#)
        );
        // I4: `%%` is `%` inside quotes too, as GLib and Phase 5's writer have it.
        assert_eq!(
            program(r#""/home/u/Tool%%20v2.AppImage" %U"#).as_deref(),
            Some("/home/u/Tool%20v2.AppImage")
        );
        assert_eq!(program("tool%%x").as_deref(), Some("tool%x"));
        assert_eq!(program("%U"), None);
        assert_eq!(program("env A=b"), None);
        assert_eq!(exec_program("   "), None);
        assert_eq!(exec_program("\"unterminated"), None);
    }

    #[test]
    fn exec_round_trips_phase_five_appimage_entries() {
        use crate::packages::appimage::{rewrite_desktop, DesktopRewrite};
        for path in [
            "/home/u/Applications/Test.AppImage",
            "/home/u/Applications/My Tool.AppImage",
            "/home/u/Applications/Tool%20v2.AppImage",
            "/home/u/Applications/A\\b.AppImage",
            "/home/u/Applications/a\"b`c$d.AppImage",
            "/home/u/Applications/Çizim Aracı.AppImage",
            "/home/u/Applications/x\nExec=evil\r\tz.AppImage",
        ] {
            let text = rewrite_desktop(
                Some("[Desktop Entry]\nType=Application\nName=T\nExec=orig %U\n"),
                "t",
                &DesktopRewrite {
                    exec_path: path.into(),
                    icon_path: None,
                },
            );
            let keys = parse(&text).expect("valid entry");
            assert_eq!(
                exec_program(keys.exec.as_deref().unwrap()).as_deref(),
                Some(path)
            );
            assert_eq!(keys.ubikit_appimage.as_deref(), Some(path));
        }
    }

    #[test]
    fn desktop_keys_and_flags() {
        let text = "# comment\n\
                    [Desktop Entry]\n\
                    Type=Application\n\
                    Name[tr]=Metin Düzenleyici\n\
                    Name=Text Editor\n\
                    Exec=gnome-text-editor %U\n\
                    TryExec=gnome-text-editor\n\
                    Icon=org.gnome.TextEditor\n\
                    NoDisplay=true\n\
                    Hidden=true\n\
                    StartupWMClass=gnome-text-editor\n\
                    X-SnapInstanceName=firefox\n\
                    X-Flatpak=org.x.Y\n\
                    X-Ubikit-AppImage=/home/u/Applications/A\\\\b.AppImage\n\
                    \n\
                    [Desktop Action new-window]\n\
                    Name=New Window\n\
                    Exec=gnome-text-editor --new-window\n";
        let keys = parse(text).expect("valid entry");
        assert_eq!(
            keys,
            DesktopKeys {
                name: "Text Editor".into(),
                exec: Some("gnome-text-editor %U".into()),
                try_exec: Some("gnome-text-editor".into()),
                icon: Some("org.gnome.TextEditor".into()),
                no_display: true,
                hidden: true,
                startup_wm_class: Some("gnome-text-editor".into()),
                snap_instance: Some("firefox".into()),
                flatpak: Some("org.x.Y".into()),
                ubikit_appimage: Some("/home/u/Applications/A\\b.AppImage".into()),
            }
        );
        let plain = parse(&entry("Exec=x\n")).unwrap();
        assert!(!plain.no_display && !plain.hidden);
        assert_eq!(parse(&entry("NoDisplay=false\nHidden=false\n")).unwrap(), {
            DesktopKeys {
                name: "App".into(),
                ..DesktopKeys::default()
            }
        });
    }

    #[test]
    fn desktop_localized_name_is_ignored() {
        let keys =
            parse("[Desktop Entry]\nName[tr]=Uygulama\nType=Application\nName=App\n").unwrap();
        assert_eq!(keys.name, "App");
        let keys = parse("[Desktop Entry]\nType=Application\nName[tr]=Uygulama\n").unwrap();
        assert_eq!(keys.name, "");
    }

    #[test]
    fn desktop_requires_application_type_in_the_entry_group() {
        assert_eq!(
            parse("[Desktop Entry]\nType=Link\nName=x\nURL=https://x\n"),
            None
        );
        assert_eq!(parse("[Desktop Entry]\nName=x\nExec=x\n"), None);
        assert_eq!(parse("Type=Application\nName=x\n"), None);
        assert_eq!(parse("[Other]\nType=Application\nName=x\n"), None);
        assert_eq!(parse(""), None);
        // Keys of other groups never leak into the entry.
        let keys =
            parse("[Desktop Entry]\nType=Application\nName=x\n[Desktop Action a]\nExec=evil\n")
                .unwrap();
        assert_eq!(keys.exec, None);
    }

    #[test]
    fn desktop_string_escapes_and_spacing() {
        let keys = parse(
            "[Desktop Entry]\r\nType = Application\r\nName=\\sTwo\\tTabs\\nLine\\\\\r\nIcon=\r\n",
        )
        .unwrap();
        assert_eq!(keys.name, " Two\tTabs\nLine\\");
        assert_eq!(keys.icon, None);
    }
}
