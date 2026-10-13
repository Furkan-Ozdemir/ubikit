// SPDX-License-Identifier: GPL-3.0-or-later
//! Pinned rows and custom order (Vorssaint `MixerAppArrangement`, §5.1.5).

use std::collections::HashSet;

use serde_json::{json, Value};

use super::prefs::{clean_id, MAX_ENTRIES};
use super::AppKey;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arrangement {
    pub order: Vec<AppKey>,
    pub pinned: Vec<AppKey>,
}

fn clean_list(v: Option<&Value>) -> Vec<AppKey> {
    let mut out: Vec<AppKey> = Vec::new();
    for id in v
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| clean_id(x.as_str()?))
    {
        if out.len() >= MAX_ENTRIES {
            break;
        }
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

impl Arrangement {
    /// `None` for invalid JSON or a non-object; missing or wrong fields are empty.
    pub fn parse(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        let obj = v.as_object()?;
        Some(Arrangement {
            order: clean_list(obj.get("order")),
            pinned: clean_list(obj.get("pinned")),
        })
    }

    pub fn to_json(&self) -> String {
        json!({ "order": self.order, "pinned": self.pinned }).to_string()
    }

    pub fn is_pinned(&self, key: &str) -> bool {
        self.pinned.iter().any(|k| k == key)
    }

    /// Keys of `rows` in display order: by name (lowercased), ties by key;
    /// then a stable sort puts pinned rows first and, inside each group,
    /// rows in `order` before the rest.
    pub fn ordered(&self, rows: &[(AppKey, String)]) -> Vec<AppKey> {
        let mut keyed: Vec<(&AppKey, String)> =
            rows.iter().map(|(k, n)| (k, n.to_lowercase())).collect();
        keyed.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(b.0)));
        let rank = |k: &AppKey| self.order.iter().position(|o| o == k).unwrap_or(usize::MAX);
        keyed.sort_by_key(|(k, _)| (!self.is_pinned(k), rank(k)));
        keyed.into_iter().map(|(k, _)| k.clone()).collect()
    }

    /// Pins or unpins; `order` is untouched. `true` when something changed.
    pub fn set_pinned(&mut self, key: &str, pinned: bool) -> bool {
        let Some(key) = clean_id(key) else {
            return false;
        };
        let key = key.as_str();
        if self.is_pinned(key) == pinned {
            return false;
        }
        if pinned {
            if self.pinned.len() >= MAX_ENTRIES {
                return false;
            }
            self.pinned.push(key.to_string());
        } else {
            self.pinned.retain(|k| k != key);
        }
        true
    }

    /// Moves `key` one step up (`delta < 0`) or down among visible rows of
    /// its pin group. No neighbour → nothing happens.
    pub fn move_by(&mut self, key: &str, delta: i32, visible: &[(AppKey, String)]) -> bool {
        let pinned = self.is_pinned(key);
        let group: Vec<AppKey> = self
            .ordered(visible)
            .into_iter()
            .filter(|k| self.is_pinned(k) == pinned)
            .collect();
        let Some(i) = group.iter().position(|k| k == key) else {
            return false;
        };
        let j = i as i64 + i64::from(delta.signum());
        if delta == 0 || j < 0 || j as usize >= group.len() {
            return false;
        }
        let target = group[j as usize].clone();
        self.place(key, &target, delta > 0, visible)
    }

    /// Puts `key` before/after `target`. Both must be visible and in the same
    /// pin group. Only the slots of that group's visible keys are refilled,
    /// so hidden/closed apps and the other group keep their places.
    pub fn place(
        &mut self,
        key: &str,
        target: &str,
        after: bool,
        visible: &[(AppKey, String)],
    ) -> bool {
        if key == target || self.is_pinned(key) != self.is_pinned(target) {
            return false;
        }
        let pinned = self.is_pinned(key);
        let mut group: Vec<AppKey> = self
            .ordered(visible)
            .into_iter()
            .filter(|k| self.is_pinned(k) == pinned)
            .collect();
        if !group.iter().any(|k| k == key) || !group.iter().any(|k| k == target) {
            return false;
        }
        let members: HashSet<AppKey> = group.iter().cloned().collect();
        group.retain(|k| k != key);
        let at = group
            .iter()
            .position(|k| k == target)
            .expect("target is in group");
        group.insert(if after { at + 1 } else { at }, key.to_string());

        let mut merged: Vec<AppKey> = self.order.clone();
        for k in self.ordered(visible) {
            if !merged.contains(&k) {
                merged.push(k);
            }
        }
        let mut next = group.into_iter();
        for slot in merged.iter_mut() {
            if members.contains(slot) {
                *slot = next.next().expect("one slot per member");
            }
        }
        merged.truncate(MAX_ENTRIES);
        let changed = merged != self.order;
        self.order = merged;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(list: &[(&str, &str)]) -> Vec<(AppKey, String)> {
        list.iter()
            .map(|(k, n)| (k.to_string(), n.to_string()))
            .collect()
    }

    fn abc() -> Vec<(AppKey, String)> {
        rows(&[("b", "Beta"), ("c", "Gamma"), ("a", "alpha")])
    }

    #[test]
    fn alphabetical_until_arranged_with_key_as_tie_breaker() {
        let a = Arrangement::default();
        assert_eq!(a.ordered(&abc()), ["a", "b", "c"]);
        let same = rows(&[("y", "Same"), ("x", "same")]);
        assert_eq!(a.ordered(&same), ["x", "y"]);
    }

    #[test]
    fn place_moves_to_a_position_and_survives_close_and_reopen() {
        let mut a = Arrangement::default();
        assert!(a.place("c", "a", false, &abc()));
        assert_eq!(a.ordered(&abc()), ["c", "a", "b"]);
        let without_a = rows(&[("b", "Beta"), ("c", "Gamma")]);
        assert_eq!(a.ordered(&without_a), ["c", "b"]);
        assert_eq!(a.ordered(&abc()), ["c", "a", "b"]);
    }

    #[test]
    fn a_missing_row_keeps_its_slot() {
        let mut a = Arrangement::default();
        a.place("c", "a", false, &abc()); // order c, a, b
        let without_a = rows(&[("b", "Beta"), ("c", "Gamma")]);
        assert!(a.place("b", "c", false, &without_a));
        assert_eq!(a.order, ["b", "a", "c"]);
        assert_eq!(a.ordered(&abc()), ["b", "a", "c"]);
    }

    #[test]
    fn new_apps_follow_the_remembered_order() {
        let mut a = Arrangement::default();
        a.place("c", "a", false, &abc());
        let with_d = rows(&[
            ("b", "Beta"),
            ("c", "Gamma"),
            ("a", "alpha"),
            ("d", "Delta"),
        ]);
        assert_eq!(a.ordered(&with_d), ["c", "a", "b", "d"]);
    }

    #[test]
    fn pinned_rows_come_first_and_sort_among_themselves() {
        let mut a = Arrangement::default();
        assert!(a.set_pinned("c", true));
        assert!(a.set_pinned("b", true));
        assert!(!a.set_pinned("b", true));
        assert_eq!(a.ordered(&abc()), ["b", "c", "a"]);
        assert!(a.place("c", "b", false, &abc()));
        assert_eq!(a.ordered(&abc()), ["c", "b", "a"]);
        assert!(a.is_pinned("c"));
    }

    #[test]
    fn pin_keys_are_cleaned_and_invalid_ones_ignored() {
        let mut a = Arrangement::default();
        assert!(!a.set_pinned("  ", true));
        assert!(!a.set_pinned("bad\nkey", true));
        assert!(!a.set_pinned(&"x".repeat(1000), true));
        assert!(a.set_pinned("  b ", true));
        assert_eq!(a.pinned, ["b"]);
        assert!(a.is_pinned("b"));
        assert!(!a.set_pinned("b", true));
        assert!(a.set_pinned(" b", false));
        assert!(a.pinned.is_empty());
    }

    #[test]
    fn moves_never_cross_the_pin_boundary() {
        let mut a = Arrangement::default();
        a.set_pinned("b", true);
        assert_eq!(a.ordered(&abc()), ["b", "a", "c"]);
        assert!(!a.move_by("a", -1, &abc()));
        assert!(!a.place("a", "b", false, &abc()));
        assert!(a.move_by("c", -1, &abc()));
        assert_eq!(a.ordered(&abc()), ["b", "c", "a"]);
        assert!(!a.move_by("a", 1, &abc()));
    }

    #[test]
    fn dragging_keeps_the_pin_state() {
        let mut a = Arrangement::default();
        a.set_pinned("b", true);
        a.move_by("c", -1, &abc());
        assert_eq!(a.pinned, ["b"]);
    }

    #[test]
    fn storage_round_trip_and_bad_input() {
        let a = Arrangement::parse(r#"{"order":["x","","x","y"],"pinned":["y"]}"#).unwrap();
        assert_eq!(a.order, ["x", "y"]);
        assert_eq!(a.pinned, ["y"]);
        assert_eq!(Arrangement::parse(&a.to_json()), Some(a));
        assert_eq!(Arrangement::parse("{}"), Some(Arrangement::default()));
        assert_eq!(
            Arrangement::parse(r#"{"order":"x"}"#),
            Some(Arrangement::default())
        );
        assert_eq!(Arrangement::parse("[]"), None);
        assert_eq!(Arrangement::parse("nope"), None);
    }

    #[test]
    fn stored_and_grown_lists_stay_within_the_cap() {
        let many: Vec<String> = (0..MAX_ENTRIES + 50).map(|i| format!("k{i}")).collect();
        let text = json!({"order": many, "pinned": many}).to_string();
        let a = Arrangement::parse(&text).unwrap();
        assert_eq!(a.order.len(), MAX_ENTRIES);
        assert_eq!(a.pinned.len(), MAX_ENTRIES);

        let mut a = a;
        assert!(!a.set_pinned("one-more", true));
        let visible = rows(&[("one-more", "A"), ("k0", "B")]);
        a.place("one-more", "k0", false, &visible);
        assert!(a.order.len() <= MAX_ENTRIES);
    }
}
