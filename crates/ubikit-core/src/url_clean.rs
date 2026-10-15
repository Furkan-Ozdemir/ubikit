// SPDX-License-Identifier: GPL-3.0-or-later
//! Tracking-parameter removal for copied links (Phase 5 spec §9): Vorssaint's
//! `URLCleaning.clean`, its built-in tables and diff-based user rules.

use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::catalog::schema_id;
use crate::settings::{
    get_str_list, SettingsBackend, UC_CUSTOM_PARAMETERS, UC_DISABLED_PARAMETERS, UC_SITE_PARAMETERS,
};

/// Vorssaint `trackedParameters` (R§7.2), verbatim.
pub const BUILTIN_GLOBAL: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "utm_id",
    "utm_name",
    "utm_reader",
    "utm_viz_id",
    "utm_pubreferrer",
    "fbclid",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "yclid",
    "mc_cid",
    "mc_eid",
    "igshid",
    "twclid",
    "ttclid",
    "li_fat_id",
    "mkt_tok",
    "_hsenc",
    "_hsmi",
    "__twitter_impression",
    "fb_action_ids",
    "fb_action_types",
    "fb_source",
    "mibextid",
];

/// Every name starting with `utm_`; shown and disabled as one rule.
pub const UTM_PREFIX_RULE: &str = "utm_*";

/// Vorssaint `hostParameters` (R§7.2), verbatim. A key matches its host and
/// every subdomain.
pub const BUILTIN_SITES: &[(&str, &[&str])] = &[
    ("youtube.com", &["si", "pp", "feature", "kw"]),
    ("youtu.be", &["si", "pp", "feature", "kw"]),
    (
        "twitter.com",
        &["s", "t", "cn", "src", "refsrc", "ref_src", "ref_url"],
    ),
    (
        "x.com",
        &["s", "t", "cn", "src", "refsrc", "ref_src", "ref_url"],
    ),
    ("instagram.com", &["igsh"]),
    ("spotify.com", &["si"]),
    (
        "reddit.com",
        &[
            "correlation_id",
            "ref_campaign",
            "ref_source",
            "rdt",
            "share_id",
            "_branch_match_id",
            "$deep_link",
            "$3p",
            "$original_url",
        ],
    ),
    (
        "tiktok.com",
        &[
            "u_code",
            "preview_pb",
            "_d",
            "_t",
            "_r",
            "timestamp",
            "user_id",
            "share_app_name",
            "share_iid",
        ],
    ),
    (
        "bilibili.com",
        &[
            "spm_id_from",
            "from_spmid",
            "from_source",
            "share_source",
            "share_from",
            "share_medium",
            "share_plat",
            "share_tag",
            "share_session_id",
            "msource",
            "refer_from",
            "seid",
            "unique_k",
            "vd_source",
            "plat_id",
            "buvid",
            "bbid",
            "up_id",
            "is_story_h5",
            "timestamp",
            "ts",
            "visit_id",
            "session_id",
            "broadcast_type",
            "is_room_feed",
        ],
    ),
    (
        "xiaohongshu.com",
        &[
            "xhsshare",
            "author_share",
            "xsec_source",
            "share_from_user_hidden",
            "shareredid",
            "share_id",
            "exsource",
            "app_version",
            "app_platform",
            "apptime",
            "appuid",
        ],
    ),
];

const MAX_CUSTOM: usize = 256;
const MAX_SITE: usize = 1024;
pub const MAX_HTML: usize = 64 * 1024;
/// Longest trimmed text `clean` treats as a link; real share links are far
/// shorter, and longer copies (up to 4 MiB from the Shell) are left alone.
pub const MAX_URL: usize = 64 * 1024;

/// Built-in rules plus the user's differences (R§7.3): names added for all
/// sites, `(site, name)` added for one site, and built-ins turned off
/// (`("", name)` for every site, `("", "utm_*")` for the prefix).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    custom: Vec<String>,
    site: Vec<(String, String)>,
    disabled: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cleaned {
    pub url: String,
    pub removed: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    NotAUrl,
    Unchanged,
    Rewritten,
    Removed,
}

impl Outcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            Outcome::NotAUrl => "not_a_url",
            Outcome::Unchanged => "unchanged",
            Outcome::Rewritten => "rewritten",
            Outcome::Removed => "removed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleName {
    pub name: String,
    pub builtin: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleGroup {
    /// `None` for "All sites".
    pub site: Option<String>,
    pub names: Vec<RuleName>,
}

fn global_builtins() -> impl Iterator<Item = &'static str> {
    BUILTIN_GLOBAL
        .iter()
        .copied()
        .filter(|n| !n.starts_with("utm_"))
}

fn builtin_site(site: &str) -> Option<&'static [&'static str]> {
    BUILTIN_SITES
        .iter()
        .find(|(s, _)| *s == site)
        .map(|(_, n)| *n)
}

fn is_builtin(site: &str, name: &str) -> bool {
    if site.is_empty() {
        name == UTM_PREFIX_RULE || global_builtins().any(|n| n == name)
    } else {
        builtin_site(site).is_some_and(|names| names.contains(&name))
    }
}

fn host_matches(host: &str, key: &str) -> bool {
    host == key
        || host
            .strip_suffix(key)
            .is_some_and(|rest| rest.ends_with('.'))
}

/// Splits `host|name`; the host part may be empty.
fn split_pair(entry: &str) -> Option<(&str, &str)> {
    entry.split_once('|')
}

static WARNED: AtomicBool = AtomicBool::new(false);

impl Rules {
    pub fn builtin() -> Rules {
        Rules::default()
    }

    /// Cleans the three stored lists: invalid, duplicate and redundant
    /// entries are dropped; only built-in rules can be turned off.
    pub fn from_lists(custom: &[String], site: &[String], disabled: &[String]) -> Rules {
        let mut c: BTreeSet<String> = BTreeSet::new();
        for raw in custom {
            if let Some(name) = validate_name(raw) {
                if !is_builtin("", &name) && c.len() < MAX_CUSTOM {
                    c.insert(name);
                }
            }
        }
        let mut s: BTreeSet<(String, String)> = BTreeSet::new();
        for raw in site {
            let Some((host, name)) = split_pair(raw) else {
                continue;
            };
            let (Some(host), Some(name)) = (site_key(host), validate_name(name)) else {
                continue;
            };
            if !is_builtin(&host, &name) && s.len() < MAX_SITE {
                s.insert((host, name));
            }
        }
        let mut d: BTreeSet<(String, String)> = BTreeSet::new();
        for raw in disabled {
            let Some((host, name)) = split_pair(raw) else {
                continue;
            };
            let host = if host.is_empty() {
                String::new()
            } else {
                match site_key(host) {
                    Some(h) => h,
                    None => continue,
                }
            };
            let name = name.trim().to_lowercase();
            if is_builtin(&host, &name) {
                d.insert((host, name));
            }
        }
        Rules {
            custom: c.into_iter().collect(),
            site: s.into_iter().collect(),
            disabled: d.into_iter().collect(),
        }
    }

    /// Phase 2 §5.3: anything outside the allowed set is ignored (the key is
    /// not rewritten) and logged once.
    pub fn from_settings(b: &dyn SettingsBackend) -> Rules {
        let schema = schema_id("url_cleaner");
        let read = |key| get_str_list(b, &schema, key).unwrap_or_default();
        let (custom, site, disabled) = (
            read(UC_CUSTOM_PARAMETERS),
            read(UC_SITE_PARAMETERS),
            read(UC_DISABLED_PARAMETERS),
        );
        let rules = Rules::from_lists(&custom, &site, &disabled);
        let kept = rules.custom.len() + rules.site.len() + rules.disabled.len();
        if kept != custom.len() + site.len() + disabled.len()
            && !WARNED.swap(true, Ordering::Relaxed)
        {
            tracing::warn!("url-cleaner rules: invalid or duplicate entries are ignored");
        }
        rules
    }

    fn off(&self, site: &str, name: &str) -> bool {
        self.disabled.iter().any(|(s, n)| s == site && n == name)
    }

    /// Lowercase names removed for `host`, and whether the `utm_` prefix is on.
    fn names_for(&self, host: &str) -> (BTreeSet<String>, bool) {
        let mut names = BTreeSet::new();
        for n in global_builtins().filter(|n| !self.off("", n)) {
            names.insert(n.to_string());
        }
        names.extend(self.custom.iter().cloned());
        for (site, list) in BUILTIN_SITES {
            if host_matches(host, site) {
                names.extend(
                    list.iter()
                        .filter(|n| !self.off(site, n))
                        .map(|n| n.to_string()),
                );
            }
        }
        for (site, name) in &self.site {
            if host_matches(host, site) {
                names.insert(name.clone());
            }
        }
        (names, !self.off("", UTM_PREFIX_RULE))
    }

    /// Enabled rows of "All sites", and site groups with an enabled row.
    pub fn counts(&self) -> (usize, usize) {
        let groups = rule_groups(self);
        let enabled = |g: &RuleGroup| g.names.iter().filter(|n| n.enabled).count();
        let global = groups.first().map(enabled).unwrap_or(0);
        let sites = groups.iter().skip(1).filter(|g| enabled(g) > 0).count();
        (global, sites)
    }
}

/// The authority's host: no user info, no port; IPv6 keeps its brackets.
fn host_of(authority: &str) -> &str {
    let after_user = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if after_user.starts_with('[') {
        return after_user
            .find(']')
            .map_or(after_user, |end| &after_user[..=end]);
    }
    after_user.split(':').next().unwrap_or_default()
}

fn valid_scheme(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s
                .get(i + 1..i + 3)
                .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Vorssaint `URLCleaning.clean` (§9.2). `None`: not a single http(s) URL.
/// An empty `removed` means nothing matched and `url` is the trimmed input.
pub fn clean(text: &str, rules: &Rules) -> Option<Cleaned> {
    let t = text.trim();
    if t.is_empty() || t.len() > MAX_URL || t.chars().any(char::is_whitespace) {
        return None;
    }
    let (scheme, rest) = t.split_once(':')?;
    if !valid_scheme(scheme) || !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return None;
    }
    let after = rest.strip_prefix("//")?;
    let authority = after
        .find(['/', '?', '#'])
        .map_or(after, |end| &after[..end]);
    let host = host_of(authority).to_lowercase();
    if host.is_empty() || host == "[]" {
        return None;
    }
    let frag = t.find('#').unwrap_or(t.len());
    let Some(q) = t[..frag].find('?') else {
        return Some(Cleaned {
            url: t.to_string(),
            removed: Vec::new(),
        });
    };
    let (names, utm) = rules.names_for(&host);
    let mut removed: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut kept: Vec<&str> = Vec::new();
    for part in t[q + 1..frag].split('&') {
        let raw = part.split('=').next().unwrap_or_default();
        let name = if raw.contains('%') {
            percent_decode(raw).unwrap_or_else(|| raw.to_string())
        } else {
            raw.to_string()
        };
        let lower = name.to_lowercase();
        let hit =
            !lower.is_empty() && (names.contains(&lower) || (utm && lower.starts_with("utm_")));
        if hit {
            if seen.insert(name.clone()) {
                removed.push(name);
            }
        } else {
            kept.push(part);
        }
    }
    if removed.is_empty() {
        return Some(Cleaned {
            url: t.to_string(),
            removed,
        });
    }
    let query = kept.join("&");
    let mut url = t[..q].to_string();
    if !query.is_empty() {
        url.push('?');
        url.push_str(&query);
    }
    url.push_str(&t[frag..]);
    Some(Cleaned { url, removed })
}

pub fn outcome(text: &str, rules: &Rules) -> (Outcome, Option<Cleaned>) {
    match clean(text, rules) {
        None => (Outcome::NotAUrl, None),
        Some(c) if !c.removed.is_empty() => (Outcome::Removed, Some(c)),
        Some(c) if c.url != text => (Outcome::Rewritten, Some(c)),
        Some(c) => (Outcome::Unchanged, Some(c)),
    }
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        // Entities are short; look for the ';' within 12 characters.
        let semi = tail
            .char_indices()
            .take(12)
            .find(|(_, c)| *c == ';')
            .map(|(i, _)| i);
        let Some(semi) = semi else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16)
                .ok()
                .and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &tail[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn has_tag(lower: &str, tag: &str) -> bool {
    let open = format!("<{tag}");
    lower.match_indices(&open).any(|(at, _)| {
        lower[at + open.len()..]
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || c == '>' || c == '/')
    })
}

/// Every `href` value of `html`, entities decoded.
fn hrefs(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = lower[from..].find("href") {
        let at = from + found;
        from = at + 4;
        let before = lower[..at].chars().next_back();
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = html[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let value = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or_default(),
            _ => rest
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                .unwrap_or_default(),
        };
        out.push(decode_entities(value).trim().to_string());
    }
    out
}

fn visible_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out).trim().to_string()
}

/// Vorssaint's rule for clipboards that also carry HTML (§9.3/2).
pub fn can_rewrite_html(html: &str, original: &str, cleaned: &str) -> bool {
    if html.len() > MAX_HTML {
        return false;
    }
    let lower = html.to_ascii_lowercase();
    let media = [
        "img", "video", "audio", "picture", "svg", "iframe", "object", "embed",
    ];
    if media.iter().any(|tag| has_tag(&lower, tag)) {
        return false;
    }
    let same = |v: &str| v == original || v == cleaned;
    if !hrefs(html).iter().all(|h| same(h)) {
        return false;
    }
    if has_tag(&lower, "a") {
        return true;
    }
    let text = visible_text(html);
    text.is_empty() || same(&text)
}

/// A site entered by the user: host, `www.` host or a whole link (§9.2).
pub fn site_key(input: &str) -> Option<String> {
    let mut s = input.trim().to_lowercase();
    if let Some(at) = s.find("://") {
        s = s[at + 3..].to_string();
    }
    if let Some(end) = s.find(['/', '?', '#']) {
        s.truncate(end);
    }
    let s = s.strip_prefix("www.").unwrap_or(&s).to_string();
    let bad = s.is_empty()
        || !s.contains('.')
        || s.starts_with('.')
        || s.ends_with('.')
        || s.chars().any(|c| c.is_whitespace() || c == '|' || c == ',');
    (!bad).then_some(s)
}

/// A parameter name entered by the user (§9.2).
pub fn validate_name(input: &str) -> Option<String> {
    let name = input.trim().to_lowercase();
    let bad = name.is_empty()
        || name
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '|' | ',' | '&' | '='));
    (!bad).then_some(name)
}

/// The settings page's rows: "All sites" first (`utm_*`, then names A–Z),
/// then every built-in or user site A–Z with its names A–Z.
pub fn rule_groups(rules: &Rules) -> Vec<RuleGroup> {
    let mut global = vec![RuleName {
        name: UTM_PREFIX_RULE.to_string(),
        builtin: true,
        enabled: !rules.off("", UTM_PREFIX_RULE),
    }];
    let mut rest: Vec<RuleName> = global_builtins()
        .map(|n| RuleName {
            name: n.to_string(),
            builtin: true,
            enabled: !rules.off("", n),
        })
        .chain(rules.custom.iter().map(|n| RuleName {
            name: n.clone(),
            builtin: false,
            enabled: true,
        }))
        .collect();
    rest.sort_by(|a, b| a.name.cmp(&b.name));
    global.extend(rest);
    let mut groups = vec![RuleGroup {
        site: None,
        names: global,
    }];
    let mut sites: BTreeSet<String> = BUILTIN_SITES.iter().map(|(s, _)| s.to_string()).collect();
    sites.extend(rules.site.iter().map(|(s, _)| s.clone()));
    for site in sites {
        let mut names: Vec<RuleName> = builtin_site(&site)
            .unwrap_or_default()
            .iter()
            .map(|n| RuleName {
                name: n.to_string(),
                builtin: true,
                enabled: !rules.off(&site, n),
            })
            .chain(
                rules
                    .site
                    .iter()
                    .filter(|(s, _)| *s == site)
                    .map(|(_, n)| RuleName {
                        name: n.clone(),
                        builtin: false,
                        enabled: true,
                    }),
            )
            .collect();
        names.sort_by(|a, b| a.name.cmp(&b.name));
        groups.push(RuleGroup {
            site: Some(site),
            names,
        });
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{MemoryBackend, SettingValue, SettingsBackend};
    use serde_json::Value;

    fn list(v: &Value, key: &str) -> Vec<String> {
        v[key]
            .as_array()
            .map(|a| a.iter().map(|s| s.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    }

    #[test]
    fn shared_vectors() {
        let text = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/vectors/url-clean.json"
        ));
        let cases: Value = serde_json::from_str(text).unwrap();
        for case in cases.as_array().unwrap() {
            let r = &case["rules"];
            let rules =
                Rules::from_lists(&list(r, "custom"), &list(r, "site"), &list(r, "disabled"));
            let input = case["input"].as_str().unwrap();
            let got = clean(input, &rules);
            match case["expected"].as_str() {
                None => assert_eq!(got, None, "{case}"),
                Some(url) => {
                    let got = got.unwrap_or_else(|| panic!("not a URL: {case}"));
                    assert_eq!(got.url, url, "{case}");
                    assert_eq!(got.removed, list(case, "removed"), "{case}");
                }
            }
        }
    }

    #[test]
    fn every_builtin_global_name_is_removed() {
        assert_eq!(BUILTIN_GLOBAL.len(), 31);
        assert_eq!(BUILTIN_SITES.len(), 10);
        let rules = Rules::builtin();
        for name in BUILTIN_GLOBAL {
            let got = clean(&format!("https://example.com/?{name}=1&keep=1"), &rules).unwrap();
            assert_eq!(got.url, "https://example.com/?keep=1", "{name}");
            assert_eq!(got.removed, vec![name.to_string()]);
        }
    }

    #[test]
    fn oversized_input_is_left_alone_quickly() {
        let rules = Rules::builtin();
        let mut text = String::from("https://x.y/?");
        let mut i = 0;
        while text.len() < 4 * 1024 * 1024 {
            text.push_str(&format!("utm_{i}&"));
            i += 1;
        }
        let start = std::time::Instant::now();
        assert_eq!(clean(&text, &rules), None);
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
        let at_cap = format!("https://x.y/?{}", "a".repeat(MAX_URL - 13));
        assert_eq!(at_cap.len(), MAX_URL);
        assert!(clean(&at_cap, &rules).is_some());
        assert_eq!(clean(&format!("{at_cap}b"), &rules), None);
    }

    #[test]
    fn many_distinct_names_below_the_cap_are_removed_quickly() {
        let rules = Rules::builtin();
        let mut text = String::from("https://x.y/?keep=1");
        let mut n = 0;
        while text.len() < MAX_URL - 16 {
            text.push_str(&format!("&utm_{n}"));
            n += 1;
        }
        let start = std::time::Instant::now();
        let got = clean(&text, &rules).unwrap();
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
        assert_eq!(got.url, "https://x.y/?keep=1");
        assert_eq!(got.removed.len(), n);
        assert_eq!(got.removed[0], "utm_0");
    }

    #[test]
    fn percent_codes_need_two_hex_digits() {
        assert_eq!(percent_decode("%+5"), None);
        assert_eq!(percent_decode("%75tm"), Some("utm".into()));
    }

    #[test]
    fn outcomes_map_to_vorssaint_names() {
        let rules = Rules::builtin();
        let (o, c) = outcome("hello", &rules);
        assert_eq!((o, o.as_str(), c), (Outcome::NotAUrl, "not_a_url", None));
        let (o, _) = outcome("https://example.com/?a=1", &rules);
        assert_eq!((o, o.as_str()), (Outcome::Unchanged, "unchanged"));
        let (o, c) = outcome("  https://example.com/?a=1 ", &rules);
        assert_eq!((o, o.as_str()), (Outcome::Rewritten, "rewritten"));
        assert_eq!(c.unwrap().url, "https://example.com/?a=1");
        let (o, c) = outcome("https://example.com/?gclid=1", &rules);
        assert_eq!((o, o.as_str()), (Outcome::Removed, "removed"));
        assert_eq!(c.unwrap().removed, vec!["gclid"]);
    }

    #[test]
    fn site_keys_accept_hosts_www_and_links() {
        assert_eq!(site_key("Example.COM").as_deref(), Some("example.com"));
        assert_eq!(
            site_key(" www.example.com ").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            site_key("https://www.example.com/path?q=1#x").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            site_key("open.spotify.com/").as_deref(),
            Some("open.spotify.com")
        );
        for bad in [
            "",
            "localhost",
            ".example.com",
            "example.com.",
            "exa mple.com",
            "a|b.com",
            "a,b.com",
        ] {
            assert_eq!(site_key(bad), None, "{bad}");
        }
    }

    #[test]
    fn names_are_lowercased_and_checked() {
        assert_eq!(
            validate_name("  UTM_Source ").as_deref(),
            Some("utm_source")
        );
        assert_eq!(validate_name("$deep_link").as_deref(), Some("$deep_link"));
        for bad in ["", "  ", "a b", "a|b", "a,b", "a&b", "a=b"] {
            assert_eq!(validate_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn user_lists_are_cleaned() {
        let rules = Rules::from_lists(
            &["Ref".into(), "ref".into(), "a b".into(), "gclid".into()],
            &[
                "www.Example.org|Tag".into(),
                "nohost|x".into(),
                "example.org".into(),
                "youtube.com|si".into(),
            ],
            &[
                "|fbclid".into(),
                "|not_builtin".into(),
                "youtube.com|si".into(),
                "example.org|tag".into(),
                "|utm_*".into(),
                "|utm_source".into(),
            ],
        );
        assert_eq!(rules.custom, vec!["ref"]);
        assert_eq!(
            rules.site,
            vec![("example.org".to_string(), "tag".to_string())]
        );
        assert_eq!(
            rules.disabled,
            vec![
                (String::new(), "fbclid".to_string()),
                (String::new(), "utm_*".to_string()),
                ("youtube.com".to_string(), "si".to_string()),
            ]
        );
    }

    #[test]
    fn rules_read_settings_and_groups_list_utm_first() {
        let mut b = MemoryBackend::with_defaults();
        let schema = crate::catalog::schema_id("url_cleaner");
        b.set(
            &schema,
            "custom-parameters",
            SettingValue::StrList(vec!["ref".into()]),
        )
        .unwrap();
        b.set(
            &schema,
            "disabled-parameters",
            SettingValue::StrList(vec!["|gclid".into(), "spotify.com|si".into()]),
        )
        .unwrap();
        b.set(
            &schema,
            "site-parameters",
            SettingValue::StrList(vec!["example.org|tag".into()]),
        )
        .unwrap();
        let rules = Rules::from_settings(&b);
        let groups = rule_groups(&rules);
        assert_eq!(groups[0].site, None);
        assert_eq!(groups[0].names[0].name, "utm_*");
        assert!(groups[0].names[0].builtin && groups[0].names[0].enabled);
        let global: Vec<&str> = groups[0].names.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(global.len(), 23);
        let mut sorted = global[1..].to_vec();
        sorted.sort();
        assert_eq!(global[1..], sorted[..]);
        let gclid = groups[0].names.iter().find(|n| n.name == "gclid").unwrap();
        assert!(gclid.builtin && !gclid.enabled);
        let reff = groups[0].names.iter().find(|n| n.name == "ref").unwrap();
        assert!(!reff.builtin && reff.enabled);
        let sites: Vec<&str> = groups[1..]
            .iter()
            .map(|g| g.site.as_deref().unwrap())
            .collect();
        assert_eq!(sites.len(), 11);
        assert!(sites.windows(2).all(|w| w[0] < w[1]), "{sites:?}");
        let spotify = groups
            .iter()
            .find(|g| g.site.as_deref() == Some("spotify.com"))
            .unwrap();
        assert_eq!(spotify.names.len(), 1);
        assert!(!spotify.names[0].enabled);
        assert_eq!(rules.counts(), (22, 10));
        assert_eq!(Rules::builtin().counts(), (22, 10));
    }

    #[test]
    fn html_can_be_rewritten_only_when_it_is_the_same_link() {
        let o = "https://example.com/?gclid=1";
        let c = "https://example.com/";
        assert!(can_rewrite_html(&format!("<a href=\"{o}\">{o}</a>"), o, c));
        assert!(can_rewrite_html(
            "<meta charset='utf-8'><a href='https://example.com/?gclid=1'>Example</a>",
            o,
            c
        ));
        assert!(can_rewrite_html(
            "<a href=\"https://example.com/?gclid=1&amp;x\">x</a>",
            "https://example.com/?gclid=1&x",
            "https://example.com/?x"
        ));
        assert!(
            can_rewrite_html(&format!("<span>{o}</span>"), o, c),
            "no anchor, text is the link"
        );
        assert!(
            can_rewrite_html("<span> </span>", o, c),
            "no anchor, empty text"
        );
        assert!(!can_rewrite_html("<span>Look at this</span>", o, c));
        assert!(!can_rewrite_html(
            &format!("<a href=\"{o}\">a</a><a href=\"https://other.example/\">b</a>"),
            o,
            c
        ));
        assert!(!can_rewrite_html(
            &format!("<a href=\"{o}\"><img src=\"x.png\"></a>"),
            o,
            c
        ));
        for tag in [
            "video", "audio", "picture", "svg", "iframe", "object", "embed",
        ] {
            assert!(
                !can_rewrite_html(&format!("<a href=\"{o}\">x</a><{tag}>"), o, c),
                "{tag}"
            );
        }
        assert!(
            can_rewrite_html(&format!("<a href=\"{o}\">imgur</a>"), o, c),
            "a word, not a tag"
        );
        let big = format!("<a href=\"{o}\">{}</a>", "x".repeat(64 * 1024));
        assert!(!can_rewrite_html(&big, o, c));
    }
}
