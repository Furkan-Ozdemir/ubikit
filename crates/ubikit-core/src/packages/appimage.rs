// SPDX-License-Identifier: GPL-3.0-or-later
//! AppImage checks and desktop integration rules (spec §12.5, D23).

use std::path::PathBuf;

/// AppImage type 1 or 2: an ELF file with `AI\x01`/`AI\x02` at byte 8.
pub fn appimage_type(head: &[u8]) -> Option<u8> {
    if head.len() < 11 || &head[..4] != b"\x7fELF" || &head[8..10] != b"AI" {
        return None;
    }
    matches!(head[10], 1 | 2).then_some(head[10])
}

fn le_u16(b: &[u8], at: usize) -> Result<u64, String> {
    b.get(at..at + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]) as u64)
        .ok_or_else(|| "truncated ELF header".to_string())
}

fn le_u32(b: &[u8], at: usize) -> Result<u64, String> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as u64)
        .ok_or_else(|| "truncated ELF header".to_string())
}

fn le_u64(b: &[u8], at: usize) -> Result<u64, String> {
    b.get(at..at + 8)
        .map(|s| u64::from_le_bytes(s.try_into().expect("8 bytes")))
        .ok_or_else(|| "truncated ELF header".to_string())
}

/// Where a type 2 AppImage's squashfs starts: the end of the ELF section
/// header table, `e_shoff + e_shentsize × e_shnum` (little-endian only).
pub fn squashfs_offset(elf: &[u8]) -> Result<u64, String> {
    if elf.len() < 6 || &elf[..4] != b"\x7fELF" {
        return Err("not an ELF file".into());
    }
    if elf[5] != 1 {
        return Err("big-endian ELF".into());
    }
    let (shoff, shentsize, shnum) = match elf[4] {
        1 => (le_u32(elf, 0x20)?, le_u16(elf, 0x2e)?, le_u16(elf, 0x30)?),
        2 => (le_u64(elf, 0x28)?, le_u16(elf, 0x3a)?, le_u16(elf, 0x3c)?),
        _ => return Err("unknown ELF class".into()),
    };
    shentsize
        .checked_mul(shnum)
        .and_then(|table| shoff.checked_add(table))
        .ok_or_else(|| "bad section header table".to_string())
}

const SLUG_MAX: usize = 64;

/// Lowercase ASCII letters, digits and single dashes (at most 64); `-2`, `-3`… when taken.
pub fn slug(stem: &str, taken: &dyn Fn(&str) -> bool) -> String {
    let mut base = String::new();
    for c in stem.chars() {
        if c.is_ascii_alphanumeric() {
            base.push(c.to_ascii_lowercase());
        } else if !base.ends_with('-') {
            base.push('-');
        }
    }
    let base = base.trim_matches('-');
    // ASCII only, so byte slicing is safe; keeps the .desktop name short.
    let base = base[..base.len().min(SLUG_MAX)].trim_end_matches('-');
    let base = if base.is_empty() { "app" } else { base };
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|s| !taken(s))
        .expect("some suffix is free")
}

pub struct DesktopRewrite {
    pub exec_path: PathBuf,
    pub icon_path: Option<PathBuf>,
}

/// A quoted Exec argument, escaped for both the Exec and the string rules
/// of the Desktop Entry spec (a literal `\` becomes four, `%` becomes `%%`
/// so it is not read as a field code, and newline, CR and tab use the
/// string escapes so they cannot start a new line).
pub fn exec_quote(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A Desktop Entry string value: `\` doubled, newline, CR and tab as
/// `\n`, `\r`, `\t` and a leading space as `\s`, so a file name can never
/// add lines or keys.
fn string_value(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' ' if i == 0 => out.push_str("\\s"),
            _ => out.push(c),
        }
    }
    out
}

/// One `[group]` of a desktop file: its name and `key=value` lines in order.
fn groups(text: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push((name.to_string(), Vec::new()));
        } else if let (Some((key, value)), Some(group)) = (line.split_once('='), out.last_mut()) {
            group
                .1
                .push((key.trim().to_string(), value.trim().to_string()));
        }
    }
    out
}

fn base_key(key: &str) -> &str {
    key.split('[').next().unwrap_or(key)
}

const FIELD_CODES: [&str; 7] = ["%f", "%F", "%u", "%U", "%i", "%c", "%k"];
const KEPT_KEYS: [&str; 9] = [
    "Name",
    "GenericName",
    "Comment",
    "Categories",
    "MimeType",
    "StartupWMClass",
    "Terminal",
    "Keywords",
    "Actions",
];

/// `"<path>" <codes>`: the program becomes the AppImage; the main entry
/// keeps only the field codes, actions keep their arguments (§12.5).
fn exec_line(original: &str, path: &str, keep_args: bool) -> String {
    let mut out = exec_quote(path);
    for arg in original.split_whitespace().skip(1) {
        if keep_args || FIELD_CODES.contains(&arg) {
            out.push(' ');
            out.push_str(arg);
        }
    }
    out
}

/// The `~/.local/share/applications/ubikit-appimage-<slug>.desktop` text (§12.5 item 5).
pub fn rewrite_desktop(embedded: Option<&str>, stem: &str, r: &DesktopRewrite) -> String {
    let path = r.exec_path.to_string_lossy();
    let icon = r
        .icon_path
        .as_ref()
        .map(|p| string_value(&p.to_string_lossy()))
        .unwrap_or_else(|| "application-x-executable".to_string());
    let path_value = string_value(&path);
    let stem = string_value(stem);
    let parsed = embedded.map(groups).unwrap_or_default();
    let entry = parsed.iter().find(|(name, _)| name == "Desktop Entry");
    let mut out = String::from("[Desktop Entry]\nType=Application\n");
    let mut actions: Vec<String> = Vec::new();
    let original_exec;
    match entry {
        Some((_, keys)) => {
            let mut has_name = false;
            for (key, value) in keys {
                let base = base_key(key);
                if !KEPT_KEYS.contains(&base) || base == "Actions" {
                    continue;
                }
                has_name |= key == "Name";
                out.push_str(&format!("{key}={value}\n"));
            }
            if !has_name {
                const HEAD: &str = "[Desktop Entry]\nType=Application\n";
                out = format!("{HEAD}Name={stem}\n{}", &out[HEAD.len()..]);
            }
            original_exec = keys
                .iter()
                .find(|(k, _)| k == "Exec")
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            if let Some((_, list)) = keys.iter().find(|(k, _)| k == "Actions") {
                actions = list
                    .split(';')
                    .map(str::trim)
                    .filter(|a| !a.is_empty())
                    .filter(|a| {
                        parsed
                            .iter()
                            .any(|(n, _)| *n == format!("Desktop Action {a}"))
                    })
                    .map(str::to_string)
                    .collect();
            }
        }
        None => {
            out.push_str(&format!("Name={stem}\nCategories=Utility;\n"));
            original_exec = String::new();
        }
    }
    out.push_str(&format!(
        "Exec={}\nTryExec={path_value}\nIcon={icon}\nX-Ubikit-AppImage={path_value}\n",
        exec_line(&original_exec, &path, false)
    ));
    if !actions.is_empty() {
        out.push_str(&format!("Actions={};\n", actions.join(";")));
    }
    for action in &actions {
        let name = format!("Desktop Action {action}");
        let Some((_, keys)) = parsed.iter().find(|(n, _)| *n == name) else {
            continue;
        };
        out.push_str(&format!("\n[{name}]\n"));
        for (key, value) in keys {
            if base_key(key) == "Name" {
                out.push_str(&format!("{key}={value}\n"));
            }
        }
        let exec = keys
            .iter()
            .find(|(k, _)| k == "Exec")
            .map(|(_, v)| v.as_str())
            .unwrap_or_default();
        out.push_str(&format!("Exec={}\n", exec_line(exec, &path, true)));
    }
    out
}

/// The root-level `*.desktop` of an `unsquashfs -l` listing.
pub fn root_desktop_file(listing: &str) -> Option<String> {
    listing.lines().map(str::trim).find_map(|line| {
        let name = line.strip_prefix("squashfs-root/")?;
        (!name.contains('/') && name.ends_with(".desktop") && name.len() > 8)
            .then(|| name.to_string())
    })
}

/// `Icon=` of `[Desktop Entry]`, only when it is a plain theme name.
pub fn desktop_icon_name(desktop: &str) -> Option<String> {
    let parsed = groups(desktop);
    let (_, keys) = parsed.iter().find(|(name, _)| name == "Desktop Entry")?;
    let icon = keys.iter().find(|(k, _)| k == "Icon")?.1.as_str();
    let plain = !icon.is_empty()
        && icon
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !icon.starts_with('.');
    plain.then(|| icon.to_string())
}

/// Electron apps ship `chrome-sandbox` or `resources/app.asar` at the root.
pub fn root_listing_is_electron(listing: &str) -> bool {
    listing.lines().map(str::trim).any(|line| {
        line == "squashfs-root/chrome-sandbox" || line == "squashfs-root/resources/app.asar"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A little-endian ELF header with an AppImage marker.
    fn elf(class: u8, ai: u8, shoff: u64, shentsize: u16, shnum: u16) -> Vec<u8> {
        let mut h = vec![0u8; 64];
        h[..4].copy_from_slice(b"\x7fELF");
        h[4] = class;
        h[5] = 1;
        h[6] = 1;
        h[8..11].copy_from_slice(&[b'A', b'I', ai]);
        if class == 2 {
            h[0x28..0x30].copy_from_slice(&shoff.to_le_bytes());
            h[0x3a..0x3c].copy_from_slice(&shentsize.to_le_bytes());
            h[0x3c..0x3e].copy_from_slice(&shnum.to_le_bytes());
        } else {
            h[0x20..0x24].copy_from_slice(&(shoff as u32).to_le_bytes());
            h[0x2e..0x30].copy_from_slice(&shentsize.to_le_bytes());
            h[0x30..0x32].copy_from_slice(&shnum.to_le_bytes());
        }
        h
    }

    #[test]
    fn appimage_types_need_elf_and_the_marker() {
        assert_eq!(appimage_type(&elf(2, 2, 0, 0, 0)), Some(2));
        assert_eq!(appimage_type(&elf(1, 1, 0, 0, 0)), Some(1));
        assert_eq!(appimage_type(&elf(2, 3, 0, 0, 0)), None);
        let mut plain = elf(2, 2, 0, 0, 0);
        plain[8] = 0;
        assert_eq!(appimage_type(&plain), None);
        assert_eq!(appimage_type(b"PK\x03\x04 not an elf"), None);
        assert_eq!(appimage_type(b"\x7fELF"), None);
    }

    #[test]
    fn squashfs_starts_after_the_section_headers() {
        assert_eq!(squashfs_offset(&elf(2, 2, 64, 64, 15)), Ok(1024));
        assert_eq!(squashfs_offset(&elf(2, 2, 189_000, 64, 30)), Ok(190_920));
        assert_eq!(squashfs_offset(&elf(1, 2, 52_000, 40, 28)), Ok(53_120));
        let mut big_endian = elf(2, 2, 64, 64, 15);
        big_endian[5] = 2;
        assert!(squashfs_offset(&big_endian).is_err());
        assert!(squashfs_offset(&elf(2, 2, 64, 64, 15)[..40]).is_err());
        assert!(squashfs_offset(&elf(3, 2, 64, 64, 15)).is_err());
        assert!(squashfs_offset(b"nope").is_err());
    }

    #[test]
    fn slugs_are_ascii_and_unique() {
        let none = |_: &str| false;
        assert_eq!(slug("Test", &none), "test");
        assert_eq!(slug("My App_1.2-x86_64", &none), "my-app-1-2-x86-64");
        assert_eq!(slug("Çizim", &none), "izim");
        assert_eq!(slug("...", &none), "app");
        let taken = |s: &str| s == "test" || s == "test-2";
        assert_eq!(slug("Test", &taken), "test-3");
        let long = "A".repeat(300);
        assert_eq!(slug(&long, &none), "a".repeat(64));
        assert_eq!(
            slug(&format!("{}-b", "a".repeat(63)), &none),
            "a".repeat(63)
        );
    }

    fn rewrite() -> DesktopRewrite {
        DesktopRewrite {
            exec_path: PathBuf::from("/home/u/Applications/Test.AppImage"),
            icon_path: Some(PathBuf::from(
                "/home/u/.local/share/icons/ubikit-appimage/test.png",
            )),
        }
    }

    const EMBEDDED: &str = "[Desktop Entry]\nType=Application\nName=Ubikit Test\nName[tr]=Ubikit Deneme\nComment=Ubikit test AppImage\nExec=AppRun --no-sandbox %U\nIcon=test\nCategories=Utility;\nTryExec=AppRun\nX-AppImage-Version=1.0\nActions=second;\n\n# comment\n[Desktop Action second]\nName=Second Window\nName[tr]=İkinci Pencere\nExec=AppRun --second %F\nIcon=test\n\n[Other Group]\nKey=Value\n";

    #[test]
    fn embedded_entries_keep_names_and_point_at_the_appimage() {
        let out = rewrite_desktop(Some(EMBEDDED), "Test", &rewrite());
        assert_eq!(
            out,
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Ubikit Test\n\
             Name[tr]=Ubikit Deneme\n\
             Comment=Ubikit test AppImage\n\
             Categories=Utility;\n\
             Exec=\"/home/u/Applications/Test.AppImage\" %U\n\
             TryExec=/home/u/Applications/Test.AppImage\n\
             Icon=/home/u/.local/share/icons/ubikit-appimage/test.png\n\
             X-Ubikit-AppImage=/home/u/Applications/Test.AppImage\n\
             Actions=second;\n\
             \n\
             [Desktop Action second]\n\
             Name=Second Window\n\
             Name[tr]=İkinci Pencere\n\
             Exec=\"/home/u/Applications/Test.AppImage\" --second %F\n"
        );
    }

    #[test]
    fn missing_entries_get_a_generic_one() {
        let r = DesktopRewrite {
            exec_path: PathBuf::from("/home/u/Applications/My Tool.AppImage"),
            icon_path: None,
        };
        assert_eq!(
            rewrite_desktop(None, "My Tool", &r),
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=My Tool\n\
             Categories=Utility;\n\
             Exec=\"/home/u/Applications/My Tool.AppImage\"\n\
             TryExec=/home/u/Applications/My Tool.AppImage\n\
             Icon=application-x-executable\n\
             X-Ubikit-AppImage=/home/u/Applications/My Tool.AppImage\n"
        );
        // An embedded file without [Desktop Entry] counts as missing.
        assert_eq!(
            rewrite_desktop(Some("garbage"), "My Tool", &r),
            rewrite_desktop(None, "My Tool", &r)
        );
    }

    #[test]
    fn exec_paths_are_quoted_for_desktop_files() {
        assert_eq!(exec_quote("/a b/c"), "\"/a b/c\"");
        assert_eq!(exec_quote("/a$b"), "\"/a\\\\$b\"");
        assert_eq!(exec_quote("/a\"b"), "\"/a\\\\\"b\"");
        assert_eq!(exec_quote("/a\\b"), "\"/a\\\\\\\\b\"");
        // `%` is a field-code prefix; control characters use the string escapes.
        assert_eq!(exec_quote("/Tool%20v2"), "\"/Tool%%20v2\"");
        assert_eq!(exec_quote("/a\nb\tc\rd"), "\"/a\\nb\\tc\\rd\"");
    }

    fn generic(path: &str, stem: &str) -> String {
        let r = DesktopRewrite {
            exec_path: PathBuf::from(path),
            icon_path: None,
        };
        rewrite_desktop(None, stem, &r)
    }

    #[test]
    fn hostile_file_names_are_escaped() {
        assert_eq!(
            generic("/home/u/Tool%20v2.AppImage", "Tool%20v2"),
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Tool%20v2\n\
             Categories=Utility;\n\
             Exec=\"/home/u/Tool%%20v2.AppImage\"\n\
             TryExec=/home/u/Tool%20v2.AppImage\n\
             Icon=application-x-executable\n\
             X-Ubikit-AppImage=/home/u/Tool%20v2.AppImage\n"
        );
        assert_eq!(
            generic("/home/u/A\\b.AppImage", "A\\b"),
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=A\\\\b\n\
             Categories=Utility;\n\
             Exec=\"/home/u/A\\\\\\\\b.AppImage\"\n\
             TryExec=/home/u/A\\\\b.AppImage\n\
             Icon=application-x-executable\n\
             X-Ubikit-AppImage=/home/u/A\\\\b.AppImage\n"
        );
        assert_eq!(
            generic("/home/u/a\"b.AppImage", "a\"b"),
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=a\"b\n\
             Categories=Utility;\n\
             Exec=\"/home/u/a\\\\\"b.AppImage\"\n\
             TryExec=/home/u/a\"b.AppImage\n\
             Icon=application-x-executable\n\
             X-Ubikit-AppImage=/home/u/a\"b.AppImage\n"
        );
        assert_eq!(
            generic("/home/u/Çizim Aracı.AppImage", " Çizim Aracı"),
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=\\sÇizim Aracı\n\
             Categories=Utility;\n\
             Exec=\"/home/u/Çizim Aracı.AppImage\"\n\
             TryExec=/home/u/Çizim Aracı.AppImage\n\
             Icon=application-x-executable\n\
             X-Ubikit-AppImage=/home/u/Çizim Aracı.AppImage\n"
        );
        let r = DesktopRewrite {
            exec_path: PathBuf::from("/home/u/x\nExec=evil\r\tz.AppImage"),
            icon_path: Some(PathBuf::from("/home/u/i\ncon.png")),
        };
        assert_eq!(
            rewrite_desktop(Some(EMBEDDED), "x\nExec=evil", &r),
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Ubikit Test\n\
             Name[tr]=Ubikit Deneme\n\
             Comment=Ubikit test AppImage\n\
             Categories=Utility;\n\
             Exec=\"/home/u/x\\nExec=evil\\r\\tz.AppImage\" %U\n\
             TryExec=/home/u/x\\nExec=evil\\r\\tz.AppImage\n\
             Icon=/home/u/i\\ncon.png\n\
             X-Ubikit-AppImage=/home/u/x\\nExec=evil\\r\\tz.AppImage\n\
             Actions=second;\n\
             \n\
             [Desktop Action second]\n\
             Name=Second Window\n\
             Name[tr]=İkinci Pencere\n\
             Exec=\"/home/u/x\\nExec=evil\\r\\tz.AppImage\" --second %F\n"
        );
        assert!(generic("/home/u/x.AppImage", "x\ny").contains("\nName=x\\ny\n"));
    }

    /// Paths GLib must read back unchanged from the generated file.
    const HOSTILE: [(&str, &str); 7] = [
        ("/tmp/u/Tool%20v2.AppImage", "Tool%20v2"),
        ("/tmp/u/A\\b.AppImage", "A\\b"),
        ("/tmp/u/x\nExec=evil.AppImage", "x\nExec=evil"),
        ("/tmp/u/a\"b`c$d.AppImage", "a\"b`c$d"),
        ("/tmp/u/My Tool.AppImage", "My Tool"),
        ("/tmp/u/Çizim Aracı.AppImage", "Çizim Aracı"),
        ("/tmp/u/%f %%.AppImage", " %f"),
    ];

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ubikit-core-appimage-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_hostile(dir: &std::path::Path) -> Vec<PathBuf> {
        HOSTILE
            .iter()
            .enumerate()
            .map(|(i, (path, stem))| {
                let file = dir.join(format!("ubikit-appimage-t{i}.desktop"));
                let embedded = (i % 2 == 0).then_some(EMBEDDED);
                let r = DesktopRewrite {
                    exec_path: PathBuf::from(path),
                    icon_path: Some(PathBuf::from(format!("{path}.png"))),
                };
                std::fs::write(&file, rewrite_desktop(embedded, stem, &r)).unwrap();
                file
            })
            .collect()
    }

    #[test]
    fn generated_files_pass_desktop_file_validate() {
        if std::process::Command::new("desktop-file-validate")
            .arg("--help")
            .output()
            .is_err()
        {
            eprintln!("desktop-file-validate not found; skipping");
            return;
        }
        let dir = scratch("validate");
        for file in write_hostile(&dir) {
            let out = std::process::Command::new("desktop-file-validate")
                .arg(&file)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string()
                + &String::from_utf8_lossy(&out.stderr);
            let errors: Vec<&str> = text.lines().filter(|l| l.contains("error:")).collect();
            assert!(
                out.status.success() && errors.is_empty(),
                "{}: {text}",
                file.display()
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// GLib reads TryExec/X-Ubikit-AppImage/Icon back as the path, sees no
    /// injected keys, and the Exec program (after `%%` → `%` and shell
    /// parsing, as GIO does) is the path too.
    #[test]
    fn glib_reads_hostile_paths_back() {
        const SCRIPT: &str = r#"
const GLib = imports.gi.GLib;
const kf = new GLib.KeyFile();
kf.load_from_file(ARGV[0], GLib.KeyFileFlags.NONE);
const g = 'Desktop Entry';
const exec = kf.get_string(g, 'Exec');
const argv = GLib.shell_parse_argv(exec.replace(/%%/g, '%'))[1];
print(JSON.stringify({
    keys: kf.get_keys(g)[0],
    tryexec: kf.get_string(g, 'TryExec'),
    marker: kf.get_string(g, 'X-Ubikit-AppImage'),
    icon: kf.get_string(g, 'Icon'),
    name: kf.get_string(g, 'Name'),
    program: argv[0],
}));
"#;
        if std::process::Command::new("gjs")
            .arg("--version")
            .output()
            .is_err()
        {
            eprintln!("gjs not found; skipping");
            return;
        }
        let dir = scratch("glib");
        let script = dir.join("read.js");
        std::fs::write(&script, SCRIPT).unwrap();
        for (i, (file, (path, stem))) in write_hostile(&dir).iter().zip(HOSTILE).enumerate() {
            let out = std::process::Command::new("gjs")
                .arg(&script)
                .arg(file)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let json = String::from_utf8(out.stdout).unwrap();
            let quoted = |s: &str| {
                let mut q = String::from("\"");
                for c in s.chars() {
                    match c {
                        '"' => q.push_str("\\\""),
                        '\\' => q.push_str("\\\\"),
                        '\n' => q.push_str("\\n"),
                        _ => q.push(c),
                    }
                }
                q.push('"');
                q
            };
            for key in ["tryexec", "marker", "program"] {
                assert!(
                    json.contains(&format!("\"{key}\":{}", quoted(path))),
                    "{key} of {path:?}: {json}"
                );
            }
            assert!(
                json.contains(&format!("\"icon\":{}", quoted(&format!("{path}.png")))),
                "icon of {path:?}: {json}"
            );
            let (name, keys) = if i % 2 == 0 {
                (
                    "Ubikit Test".to_string(),
                    r#"["Type","Name","Comment","Categories","Exec","TryExec","Icon","X-Ubikit-AppImage","Actions"]"#,
                )
            } else {
                (
                    stem.to_string(),
                    r#"["Type","Name","Categories","Exec","TryExec","Icon","X-Ubikit-AppImage"]"#,
                )
            };
            assert!(
                json.contains(&format!("\"name\":{}", quoted(&name))),
                "name of {path:?}: {json}"
            );
            assert!(
                json.contains(&format!("\"keys\":{keys}")),
                "keys of {path:?}: {json}"
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    const LISTING: &str = "Parallel unsquashfs: Using 8 processors\n3 inodes (3 blocks) to write\n\nsquashfs-root\nsquashfs-root/.DirIcon\nsquashfs-root/AppRun\nsquashfs-root/test.desktop\nsquashfs-root/test.png\nsquashfs-root/usr\nsquashfs-root/usr/share/applications/other.desktop\n";

    #[test]
    fn listings_name_the_root_desktop_file_and_electron() {
        assert_eq!(root_desktop_file(LISTING).as_deref(), Some("test.desktop"));
        assert_eq!(
            root_desktop_file("squashfs-root\nsquashfs-root/AppRun\n"),
            None
        );
        assert!(!root_listing_is_electron(LISTING));
        assert!(root_listing_is_electron(
            "squashfs-root\nsquashfs-root/chrome-sandbox\n"
        ));
        assert!(root_listing_is_electron(
            "squashfs-root/resources/app.asar\n"
        ));
        assert!(!root_listing_is_electron(
            "squashfs-root/usr/lib/x/chrome-sandbox\n"
        ));
        assert_eq!(desktop_icon_name(EMBEDDED).as_deref(), Some("test"));
        assert_eq!(desktop_icon_name("[Desktop Entry]\nName=x\n"), None);
        assert_eq!(
            desktop_icon_name("[Desktop Entry]\nIcon=../../etc/x\n"),
            None
        );
    }
}
