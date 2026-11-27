// SPDX-License-Identifier: GPL-3.0-or-later
//! Automatic clean-up of old pads (spec §10.5, D25): applied only when the
//! feature starts and on every load; an old pad keeps its name and date.

use super::Document;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retention {
    Never,
    Day,
    Week,
    Month,
}

impl Retention {
    /// The `retention` setting value.
    pub fn parse(s: &str) -> Option<Retention> {
        match s {
            "never" => Some(Retention::Never),
            "day" => Some(Retention::Day),
            "week" => Some(Retention::Week),
            "month" => Some(Retention::Month),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Retention::Never => "never",
            Retention::Day => "day",
            Retention::Week => "week",
            Retention::Month => "month",
        }
    }

    pub fn seconds(self) -> Option<u64> {
        match self {
            Retention::Never => None,
            Retention::Day => Some(86_400),
            Retention::Week => Some(604_800),
            Retention::Month => Some(2_592_000),
        }
    }
}

/// Empties the text of every pad last edited more than the retention ago
/// and returns how many were emptied. A pad never edited, or edited "in the
/// future" (the clock went back), is left alone.
pub fn apply(doc: &mut Document, retention: Retention, now: f64) -> usize {
    let Some(limit) = retention.seconds() else {
        return 0;
    };
    let mut emptied = 0;
    for pad in &mut doc.pads {
        let Some(at) = pad.modified_at else {
            continue;
        };
        if at <= now && now - at > limit as f64 && !pad.text.is_empty() {
            pad.text.clear();
            emptied += 1;
        }
    }
    emptied
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratchpad::{Document, Pad};

    fn pad(id: &str, text: &str, modified_at: Option<f64>) -> Pad {
        Pad {
            id: id.into(),
            name: format!("Pad {id}"),
            text: text.into(),
            modified_at,
        }
    }

    #[test]
    fn seconds_match_vorssaint() {
        assert_eq!(Retention::Day.seconds(), Some(86_400));
        assert_eq!(Retention::Week.seconds(), Some(604_800));
        assert_eq!(Retention::Month.seconds(), Some(2_592_000));
        assert_eq!(Retention::Never.seconds(), None);
        for r in [
            Retention::Never,
            Retention::Day,
            Retention::Week,
            Retention::Month,
        ] {
            assert_eq!(Retention::parse(r.as_str()), Some(r));
        }
        assert_eq!(Retention::parse("year"), None);
    }

    #[test]
    fn old_pads_are_emptied_and_keep_their_names() {
        let now = 1_000_000.0;
        let mut d = Document {
            pads: vec![
                pad("a", "x", Some(now - 86_401.0)),
                pad("b", "y", Some(now - 86_399.0)),
                pad("c", "z", None),
                pad("d", "w", Some(now + 10.0)),
            ],
            selected_id: "a".into(),
        };
        let mut untouched = d.clone();
        assert_eq!(apply(&mut untouched, Retention::Never, now), 0);
        assert_eq!(untouched, d);
        let before = d.clone();
        assert_eq!(apply(&mut d, Retention::Day, now), 1);
        assert_eq!(d.pads[0].text, "");
        assert_eq!(d.pads[0].name, before.pads[0].name);
        assert_eq!(d.pads[0].modified_at, before.pads[0].modified_at);
        assert_eq!(d.pads[1..], before.pads[1..]);
    }
}
