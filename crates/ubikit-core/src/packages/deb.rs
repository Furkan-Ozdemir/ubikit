// SPDX-License-Identifier: GPL-3.0-or-later
//! `.deb` metadata from `dpkg-deb -f` and `dpkg-query -W` (spec §12.3).

use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebInfo {
    pub package: String,
    pub version: String,
    pub architecture: String,
    pub maintainer: String,
    pub size_kib: u64,
    /// First line of `Description`.
    pub summary: String,
}

/// Parses `dpkg-deb -f <deb> Package Version Architecture Maintainer
/// Installed-Size Description` ("Field: value" lines, continuation lines
/// start with a space). The error names the missing or bad field.
pub fn parse_control_fields(output: &str) -> Result<DebInfo, String> {
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in output.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            fields.push((key.trim().to_string(), value.trim().to_string()));
        }
    }
    let get = |name: &str| {
        fields
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let required = |name: &str| -> Result<String, String> {
        let value = get(name);
        if value.is_empty() || value.chars().any(char::is_whitespace) {
            Err(name.to_string())
        } else {
            Ok(value)
        }
    };
    Ok(DebInfo {
        package: required("Package")?,
        version: required("Version")?,
        architecture: required("Architecture")?,
        maintainer: get("Maintainer"),
        size_kib: get("Installed-Size").parse().unwrap_or(0),
        summary: get("Description"),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installed {
    None,
    Same,
    Older,
    Newer,
}

impl Installed {
    pub fn as_str(&self) -> &'static str {
        match self {
            Installed::None => "none",
            Installed::Same => "same",
            Installed::Older => "older",
            Installed::Newer => "newer",
        }
    }
}

/// `dpkg-query -W -f '${db:Status-Abbrev}\t${Version}' <pkg>` → (installed, version).
/// The second status letter is the current state; `i` means installed.
pub fn parse_query_status(output: &str) -> Option<(bool, String)> {
    let line = output.lines().next()?;
    let (status, version) = line.split_once('\t')?;
    let mut letters = status.chars();
    letters.next()?;
    let current = letters.next()?;
    Some((current == 'i', version.trim().to_string()))
}

/// `compare(a, b)` orders Debian versions (the daemon asks
/// `dpkg --compare-versions`).
pub fn classify_installed(
    installed: Option<&str>,
    candidate: &str,
    compare: &dyn Fn(&str, &str) -> Ordering,
) -> Installed {
    match installed {
        None => Installed::None,
        Some(v) => match compare(v, candidate) {
            Ordering::Equal => Installed::Same,
            Ordering::Less => Installed::Older,
            Ordering::Greater => Installed::Newer,
        },
    }
}

/// `all`, the native architecture or an enabled foreign one.
pub fn arch_ok(arch: &str, native: &str, foreign: &[String]) -> bool {
    !arch.is_empty() && (arch == "all" || arch == native || foreign.iter().any(|f| f == arch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    const FIELDS: &str = "Package: ubikit-test-pkg\nVersion: 1.0\nArchitecture: all\nMaintainer: Ubikit Tests <tests@ubikit.invalid>\nInstalled-Size: 4\nDescription: Ubikit test package\n A tiny package used by the Ubikit tests.\n .\n It installs one README file.\n";

    #[test]
    fn control_fields_are_parsed() {
        let info = parse_control_fields(FIELDS).unwrap();
        assert_eq!(
            info,
            DebInfo {
                package: "ubikit-test-pkg".into(),
                version: "1.0".into(),
                architecture: "all".into(),
                maintainer: "Ubikit Tests <tests@ubikit.invalid>".into(),
                size_kib: 4,
                summary: "Ubikit test package".into(),
            }
        );
    }

    #[test]
    fn optional_fields_may_be_missing_but_not_the_identity() {
        let info =
            parse_control_fields("Package: a\nVersion: 2:1.2-3\nArchitecture: amd64\n").unwrap();
        assert_eq!(
            (
                info.size_kib,
                info.maintainer.as_str(),
                info.summary.as_str()
            ),
            (0, "", "")
        );
        assert_eq!(info.version, "2:1.2-3");
        assert!(parse_control_fields("Version: 1\nArchitecture: all\n").is_err());
        assert!(parse_control_fields("Package: a\nArchitecture: all\n").is_err());
        assert!(parse_control_fields("Package: a\nVersion: 1\n").is_err());
        assert!(parse_control_fields("").is_err());
        assert!(parse_control_fields("Package: a b\nVersion: 1\nArchitecture: all\n").is_err());
        let info = parse_control_fields(
            "Package: a\nVersion: 1\nArchitecture: all\nInstalled-Size: lots\n",
        )
        .unwrap();
        assert_eq!(info.size_kib, 0);
    }

    #[test]
    fn dpkg_query_status() {
        assert_eq!(
            parse_query_status("ii \t1.0"),
            Some((true, "1.0".to_string()))
        );
        assert_eq!(
            parse_query_status("hi \t2.0\n"),
            Some((true, "2.0".to_string()))
        );
        assert_eq!(parse_query_status("un \t"), Some((false, String::new())));
        assert_eq!(
            parse_query_status("rc \t1.0"),
            Some((false, "1.0".to_string()))
        );
        assert_eq!(parse_query_status(""), None);
        assert_eq!(parse_query_status("garbage"), None);
    }

    fn naive(a: &str, b: &str) -> Ordering {
        a.cmp(b)
    }

    #[test]
    fn installed_versions_are_classified() {
        assert_eq!(classify_installed(None, "1.0", &naive), Installed::None);
        assert_eq!(
            classify_installed(Some("1.0"), "1.0", &naive),
            Installed::Same
        );
        assert_eq!(
            classify_installed(Some("0.9"), "1.0", &naive),
            Installed::Older
        );
        assert_eq!(
            classify_installed(Some("1.1"), "1.0", &naive),
            Installed::Newer
        );
        assert_eq!(Installed::None.as_str(), "none");
        assert_eq!(Installed::Same.as_str(), "same");
        assert_eq!(Installed::Older.as_str(), "older");
        assert_eq!(Installed::Newer.as_str(), "newer");
    }

    #[test]
    fn architectures_match_native_foreign_or_all() {
        let foreign = vec!["i386".to_string()];
        assert!(arch_ok("all", "amd64", &foreign));
        assert!(arch_ok("amd64", "amd64", &foreign));
        assert!(arch_ok("i386", "amd64", &foreign));
        assert!(!arch_ok("arm64", "amd64", &foreign));
        assert!(!arch_ok("", "amd64", &[]));
    }
}
