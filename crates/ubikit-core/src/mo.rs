// SPDX-License-Identifier: GPL-3.0-or-later
//! The smallest reader of GNU gettext .mo catalogs (G4: the default
//! screenshot name in gnome-shell's own catalog). It behaves like the
//! extension's `i18n/mo.js`: either byte order, a plural entry is found by its
//! singular msgid (first form returned), a context key is `msgctxt\x04msgid`,
//! and a truncated or malformed image is `None`, never a panic.

const MAGIC: u32 = 0x9504_12de;

/// msgid → msgstr from a GNU .mo image (either byte order); None when absent or malformed.
pub fn lookup(mo: &[u8], msgid: &str) -> Option<String> {
    if msgid.is_empty() {
        return None; // the "" entry is the catalog header, not a translation
    }
    let u32_at = |offset: usize, little: bool| -> Option<u32> {
        let bytes: [u8; 4] = mo.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    let little = if u32_at(0, true)? == MAGIC {
        true
    } else if u32_at(0, false)? == MAGIC {
        false
    } else {
        return None;
    };
    let word = |offset: usize| u32_at(offset, little).map(|w| w as usize);
    if word(4)? >> 16 > 1 {
        return None; // unsupported major revision
    }
    let (count, originals, translations) = (word(8)?, word(12)?, word(16)?);
    let string = |table: usize, i: usize| -> Option<&[u8]> {
        let entry = table.checked_add(i.checked_mul(8)?)?;
        let (length, offset) = (word(entry)?, word(entry.checked_add(4)?)?);
        mo.get(offset..offset.checked_add(length)?)
    };
    for i in 0..count {
        let key = string(originals, i)?;
        // A plural entry's key is "msgid\0msgid_plural".
        let singular = key.split(|&b| b == 0).next().unwrap_or(key);
        if singular == msgid.as_bytes() {
            let forms = string(translations, i)?;
            let first = forms.split(|&b| b == 0).next().unwrap_or(forms);
            return match std::str::from_utf8(first) {
                Ok(text) if !text.is_empty() => Some(text.to_owned()),
                _ => None,
            };
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    /// tests/vectors/mo-reader.po compiled by msgfmt, to stdout.
    fn compiled(flags: &[&str]) -> Vec<u8> {
        let po = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/mo-reader.po");
        let out = Command::new("msgfmt")
            .args(flags)
            .args(["-o", "-"])
            .arg(po)
            .output()
            .expect("msgfmt runs");
        assert!(
            out.status.success(),
            "msgfmt: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }

    #[test]
    fn lookup_reads_both_byte_orders() {
        for flags in [
            &[][..],
            &["--endianness=big"][..],
            &["--endianness=little"][..],
        ] {
            let mo = compiled(flags);
            assert_eq!(lookup(&mo, "Language").as_deref(), Some("Dil"), "{flags:?}");
            assert_eq!(
                lookup(&mo, "Copied").as_deref(),
                Some("Kopyalandı"),
                "{flags:?}"
            );
            assert_eq!(lookup(&mo, "Missing"), None, "{flags:?}");
        }
        assert_eq!(lookup(b"junk", "Language"), None);
    }

    #[test]
    fn plural_and_context_keys_match_the_js_reader() {
        let mo = compiled(&[]);
        assert_eq!(lookup(&mo, "%d item").as_deref(), Some("%d öğe (bir)"));
        assert_eq!(lookup(&mo, "%d items"), None);
        assert_eq!(
            lookup(&mo, "Scratchpad").as_deref(),
            Some("Karalama defteri")
        );
        assert_eq!(
            lookup(&mo, "tool\x04Scratchpad").as_deref(),
            Some("Karalama Defteri")
        );
        assert_eq!(lookup(&mo, "Untranslated"), None);
        assert_eq!(lookup(&mo, ""), None);
    }

    #[test]
    fn truncated_or_corrupt_images_are_none() {
        let mo = compiled(&[]);
        for len in 0..mo.len() {
            // Any prefix of the image is read without a panic.
            let _ = lookup(&mo[..len], "Language");
        }
        assert_eq!(lookup(&mo[..28], "Language"), None);
        let mut bad = mo.clone();
        bad[0] ^= 0xff;
        assert_eq!(lookup(&bad, "Language"), None);
        let mut future = mo.clone();
        // Major revision 2, written in the image's own byte order.
        let le = u32::from_le_bytes([mo[0], mo[1], mo[2], mo[3]]) == MAGIC;
        let rev: u32 = 2 << 16;
        future[4..8].copy_from_slice(&if le {
            rev.to_le_bytes()
        } else {
            rev.to_be_bytes()
        });
        assert_eq!(lookup(&future, "Language"), None);
    }
}
