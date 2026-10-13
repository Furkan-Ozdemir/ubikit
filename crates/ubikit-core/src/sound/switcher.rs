// SPDX-License-Identifier: GPL-3.0-or-later
//! Output switcher cycle rules (R§2.3, §5.2).

use super::prefs::clean_id;
use super::DeviceId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoneAvailable;

/// The next output to switch to. Candidates are the selected, currently
/// available outputs in selection order. `Ok(None)`: the only candidate is
/// already current (success, nothing to do).
pub fn next_output(
    selected: &[DeviceId],
    available: &[DeviceId],
    current: Option<&str>,
) -> Result<Option<DeviceId>, NoneAvailable> {
    let mut candidates: Vec<DeviceId> = Vec::new();
    for id in selected.iter().filter_map(|s| clean_id(s)) {
        if available.contains(&id) && !candidates.contains(&id) {
            candidates.push(id);
        }
    }
    if candidates.is_empty() {
        return Err(NoneAvailable);
    }
    let Some(i) = current.and_then(|c| candidates.iter().position(|x| x == c)) else {
        return Ok(Some(candidates[0].clone()));
    };
    let next = &candidates[(i + 1) % candidates.len()];
    Ok((Some(next.as_str()) != current).then(|| next.clone()))
}

/// The stored selection after (un)selecting `id`: visible outputs in their
/// visible order first, then selected ids that are not connected now.
pub fn reorder_selection(
    stored: &[DeviceId],
    visible: &[DeviceId],
    id: &str,
    selected: bool,
) -> Vec<DeviceId> {
    let mut set: Vec<DeviceId> = stored
        .iter()
        .filter(|s| s.as_str() != id)
        .cloned()
        .collect();
    if selected {
        set.push(id.to_string());
    }
    let mut out: Vec<DeviceId> = visible
        .iter()
        .filter(|v| set.contains(v))
        .cloned()
        .collect();
    for s in set {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<DeviceId> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn cycles_in_selection_order_and_wraps() {
        let sel = ids(&["b", "a", "c"]);
        let avail = ids(&["a", "b", "c"]);
        assert_eq!(next_output(&sel, &avail, Some("b")), Ok(Some("a".into())));
        assert_eq!(next_output(&sel, &avail, Some("a")), Ok(Some("c".into())));
        assert_eq!(next_output(&sel, &avail, Some("c")), Ok(Some("b".into())));
    }

    #[test]
    fn skips_unavailable_and_starts_at_the_first_candidate() {
        let sel = ids(&["b", "x", "a"]);
        let avail = ids(&["a", "b"]);
        assert_eq!(next_output(&sel, &avail, Some("b")), Ok(Some("a".into())));
        assert_eq!(
            next_output(&sel, &avail, Some("other")),
            Ok(Some("b".into()))
        );
        assert_eq!(next_output(&sel, &avail, None), Ok(Some("b".into())));
    }

    #[test]
    fn a_single_current_selection_is_a_successful_no_op() {
        assert_eq!(
            next_output(&ids(&["a"]), &ids(&["a", "b"]), Some("a")),
            Ok(None)
        );
        assert_eq!(
            next_output(&ids(&["a"]), &ids(&["a", "b"]), Some("b")),
            Ok(Some("a".into()))
        );
    }

    #[test]
    fn nothing_available_is_an_error() {
        assert_eq!(
            next_output(&ids(&["x"]), &ids(&["a"]), Some("a")),
            Err(NoneAvailable)
        );
        assert_eq!(next_output(&[], &ids(&["a"]), None), Err(NoneAvailable));
        assert_eq!(
            next_output(&ids(&[" ", "a\nb"]), &ids(&["a"]), None),
            Err(NoneAvailable)
        );
    }

    #[test]
    fn rapid_presses_continue_from_the_optimistic_current() {
        let sel = ids(&["a", "b", "c"]);
        let avail = ids(&["a", "b", "c"]);
        let first = next_output(&sel, &avail, Some("a")).unwrap().unwrap();
        let second = next_output(&sel, &avail, Some(&first)).unwrap().unwrap();
        assert_eq!((first.as_str(), second.as_str()), ("b", "c"));
    }

    #[test]
    fn selection_follows_the_visible_order_and_keeps_missing_ids() {
        let visible = ids(&["a", "b", "c"]);
        assert_eq!(
            reorder_selection(&ids(&["x", "c"]), &visible, "a", true),
            ids(&["a", "c", "x"])
        );
        assert_eq!(
            reorder_selection(&ids(&["a", "c", "x"]), &visible, "c", false),
            ids(&["a", "x"])
        );
        assert_eq!(
            reorder_selection(&ids(&["a"]), &visible, "a", false),
            Vec::<DeviceId>::new()
        );
    }
}
