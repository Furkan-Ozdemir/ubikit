// SPDX-License-Identifier: GPL-3.0-or-later
//! Mute every microphone (R§4.2, §5.4). Only the mute switch is used (D8):
//! levels are never touched.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{Device, DeviceId};

pub const FILE_VERSION: u32 = 1;

/// `~/.local/state/ubikit/mic-mute.json`. `claimed: null` = no record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MuteFile {
    pub version: u32,
    pub muted: bool,
    pub claimed: Option<Vec<DeviceId>>,
}

impl Default for MuteFile {
    fn default() -> Self {
        MuteFile {
            version: FILE_VERSION,
            muted: false,
            claimed: Some(Vec::new()),
        }
    }
}

impl MuteFile {
    pub fn parse(text: &str) -> Option<MuteFile> {
        serde_json::from_str::<MuteFile>(text)
            .ok()
            .filter(|f| f.version == FILE_VERSION)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("mute file serializes")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Muted,
    Unmuted,
    PartialMute,
    PartialUnmute,
}

/// What the feature must do after a device or default change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reaction {
    Nothing,
    /// Run the mute flow again (new source or new default while muted).
    Remute,
    /// The default source was unmuted outside Ubikit: run the full unmute flow.
    FullUnmute,
    /// Pending claims came back while unmuted: unmute these.
    Release(Vec<DeviceId>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MuteState {
    pub muted: bool,
    /// While muted: sources Ubikit muted. While unmuted: sources still to
    /// unmute when they come back. `None`: no record.
    pub claimed: Option<Vec<DeviceId>>,
    /// Claimed sources not yet seen muted since Ubikit muted them; an
    /// unmuted state for these is not an outside change.
    pub expected_mute: BTreeSet<DeviceId>,
}

fn contains(list: &[DeviceId], id: &str) -> bool {
    list.iter().any(|x| x == id)
}

impl MuteState {
    pub fn from_file(f: &MuteFile) -> Self {
        let expected_mute = if f.muted {
            f.claimed.iter().flatten().cloned().collect()
        } else {
            BTreeSet::new()
        };
        MuteState {
            muted: f.muted,
            claimed: f.claimed.clone(),
            expected_mute,
        }
    }

    pub fn to_file(&self) -> MuteFile {
        MuteFile {
            version: FILE_VERSION,
            muted: self.muted,
            claimed: self.claimed.clone(),
        }
    }

    /// Every present source that is not muted yet.
    pub fn plan_mute(&self, sources: &[Device]) -> Vec<DeviceId> {
        sources
            .iter()
            .filter(|s| !s.muted)
            .map(|s| s.id.clone())
            .collect()
    }

    pub fn finish_mute(&mut self, results: &[(DeviceId, bool)], sources: &[Device]) -> Outcome {
        self.muted = true;
        let mut claimed = self.claimed.take().unwrap_or_default();
        let mut partial = false;
        for (id, ok) in results {
            if *ok {
                if !contains(&claimed, id) {
                    claimed.push(id.clone());
                }
                self.expected_mute.insert(id.clone());
            } else if sources.iter().any(|s| &s.id == id && s.running) {
                partial = true;
            }
        }
        self.claimed = Some(claimed);
        if partial {
            Outcome::PartialMute
        } else {
            Outcome::Muted
        }
    }

    /// Present claimed sources that are muted; with no record, every muted source.
    pub fn plan_unmute(&self, sources: &[Device]) -> Vec<DeviceId> {
        sources
            .iter()
            .filter(|s| s.muted)
            .filter(|s| self.claimed.as_ref().is_none_or(|c| contains(c, &s.id)))
            .map(|s| s.id.clone())
            .collect()
    }

    pub fn finish_unmute(&mut self, results: &[(DeviceId, bool)], sources: &[Device]) -> Outcome {
        self.muted = false;
        self.expected_mute.clear();
        let mut claimed = self.claimed.take().unwrap_or_default();
        let mut partial = false;
        for (id, ok) in results {
            if *ok {
                claimed.retain(|c| c != id);
            } else {
                partial = true;
                if !contains(&claimed, id) {
                    claimed.push(id.clone());
                }
            }
        }
        // Present claims that are open already need nothing more.
        claimed.retain(|c| !sources.iter().any(|s| &s.id == c && !s.muted));
        self.claimed = Some(claimed);
        if partial {
            Outcome::PartialUnmute
        } else {
            Outcome::Unmuted
        }
    }

    pub fn on_sources_changed(
        &mut self,
        sources: &[Device],
        default_source: Option<&str>,
        prev_ids: &BTreeSet<DeviceId>,
        prev_default: Option<&str>,
    ) -> Reaction {
        if self.muted {
            let mut full = false;
            if let Some(claimed) = self.claimed.as_mut() {
                let mut dropped: Vec<DeviceId> = Vec::new();
                for s in sources.iter().filter(|s| contains(claimed, &s.id)) {
                    if s.muted {
                        self.expected_mute.remove(&s.id);
                    } else if !self.expected_mute.contains(&s.id) {
                        dropped.push(s.id.clone());
                        full |= Some(s.id.as_str()) == default_source;
                    }
                }
                claimed.retain(|c| !dropped.contains(c));
            }
            if full {
                return Reaction::FullUnmute;
            }
            let appeared = sources.iter().any(|s| !prev_ids.contains(&s.id));
            if appeared || default_source != prev_default {
                return Reaction::Remute;
            }
            return Reaction::Nothing;
        }
        let Some(claimed) = self.claimed.as_mut() else {
            return Reaction::Nothing;
        };
        claimed.retain(|c| !sources.iter().any(|s| &s.id == c && !s.muted));
        let back: Vec<DeviceId> = sources
            .iter()
            .filter(|s| s.muted && contains(claimed, &s.id) && !prev_ids.contains(&s.id))
            .map(|s| s.id.clone())
            .collect();
        if back.is_empty() {
            Reaction::Nothing
        } else {
            Reaction::Release(back)
        }
    }

    pub fn finish_release(&mut self, results: &[(DeviceId, bool)]) {
        if let Some(claimed) = self.claimed.as_mut() {
            claimed.retain(|c| !results.iter().any(|(id, ok)| *ok && id == c));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::tests::dev;

    fn src(id: &str, muted: bool, running: bool) -> Device {
        Device {
            muted,
            running,
            ..dev(id, id)
        }
    }
    fn ids(v: &[&str]) -> Vec<DeviceId> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn set(v: &[&str]) -> BTreeSet<DeviceId> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn mutes_every_open_source_and_claims_only_those() {
        let sources = [
            src("builtin", true, false),
            src("usb", false, false),
            src("virt", false, false),
        ];
        let mut s = MuteState::default();
        assert_eq!(s.plan_mute(&sources), ids(&["usb", "virt"]));
        let out = s.finish_mute(&[("usb".into(), true), ("virt".into(), true)], &sources);
        assert_eq!(out, Outcome::Muted);
        assert!(s.muted);
        assert_eq!(s.claimed, Some(ids(&["usb", "virt"])));
    }

    #[test]
    fn a_failed_write_is_partial_only_while_recording() {
        let idle = [src("a", false, false)];
        let mut s = MuteState::default();
        assert_eq!(s.finish_mute(&[("a".into(), false)], &idle), Outcome::Muted);
        let rec = [src("a", false, true)];
        let mut s = MuteState::default();
        assert_eq!(
            s.finish_mute(&[("a".into(), false)], &rec),
            Outcome::PartialMute
        );
        assert!(s.muted);
    }

    #[test]
    fn unmute_opens_only_claimed_sources() {
        let sources = [src("builtin", true, false), src("usb", true, false)];
        let mut s = MuteState {
            muted: true,
            claimed: Some(ids(&["usb"])),
            ..Default::default()
        };
        assert_eq!(s.plan_unmute(&sources), ids(&["usb"]));
        assert_eq!(
            s.finish_unmute(&[("usb".into(), true)], &sources),
            Outcome::Unmuted
        );
        assert_eq!(s.claimed, Some(vec![]));
        assert!(!s.muted);
    }

    #[test]
    fn missing_record_opens_all_and_empty_record_opens_none() {
        let sources = [
            src("a", true, false),
            src("b", true, false),
            src("c", false, false),
        ];
        let s = MuteState {
            muted: true,
            claimed: None,
            ..Default::default()
        };
        assert_eq!(s.plan_unmute(&sources), ids(&["a", "b"]));
        let s = MuteState {
            muted: true,
            claimed: Some(vec![]),
            ..Default::default()
        };
        assert!(s.plan_unmute(&sources).is_empty());
    }

    #[test]
    fn a_failed_unmute_is_partial_and_stays_pending() {
        let sources = [src("a", true, false)];
        let mut s = MuteState {
            muted: true,
            claimed: Some(ids(&["a"])),
            ..Default::default()
        };
        assert_eq!(
            s.finish_unmute(&[("a".into(), false)], &sources),
            Outcome::PartialUnmute
        );
        assert_eq!(s.claimed, Some(ids(&["a"])));
    }

    #[test]
    fn unplugged_claims_are_released_when_they_return() {
        let mut s = MuteState {
            muted: true,
            claimed: Some(ids(&["a", "b"])),
            ..Default::default()
        };
        let only_a = [src("a", true, false)];
        assert_eq!(s.plan_unmute(&only_a), ids(&["a"]));
        s.finish_unmute(&[("a".into(), true)], &only_a);
        assert_eq!(s.claimed, Some(ids(&["b"])));
        let both = [src("a", false, false), src("b", true, false)];
        assert_eq!(
            s.on_sources_changed(&both, Some("a"), &set(&["a"]), Some("a")),
            Reaction::Release(ids(&["b"]))
        );
        s.finish_release(&[("b".into(), true)]);
        assert_eq!(s.claimed, Some(vec![]));
    }

    #[test]
    fn new_sources_and_default_changes_are_muted_while_muted() {
        let mut s = MuteState {
            muted: true,
            claimed: Some(ids(&["a"])),
            ..Default::default()
        };
        let now = [src("a", true, false), src("c", false, false)];
        assert_eq!(
            s.on_sources_changed(&now, Some("a"), &set(&["a"]), Some("a")),
            Reaction::Remute
        );
        assert_eq!(s.plan_mute(&now), ids(&["c"]));
        let same = [src("a", true, false)];
        assert_eq!(
            s.on_sources_changed(&same, Some("a"), &set(&["a"]), Some("a")),
            Reaction::Nothing
        );
        assert_eq!(
            s.on_sources_changed(&same, Some("a"), &set(&["a"]), Some("x")),
            Reaction::Remute
        );
    }

    #[test]
    fn an_outside_unmute_drops_the_claim_and_of_the_default_unmutes_all() {
        let mut s = MuteState {
            muted: true,
            claimed: Some(ids(&["a", "b"])),
            ..Default::default()
        };
        // Not yet seen muted after our write: not an outside change.
        s.expected_mute = set(&["a", "b"]);
        let pending = [src("a", false, false), src("b", false, false)];
        assert_eq!(
            s.on_sources_changed(&pending, Some("a"), &set(&["a", "b"]), Some("a")),
            Reaction::Nothing
        );
        let seen = [src("a", true, false), src("b", true, false)];
        s.on_sources_changed(&seen, Some("a"), &set(&["a", "b"]), Some("a"));
        assert!(s.expected_mute.is_empty());
        let b_opened = [src("a", true, false), src("b", false, false)];
        assert_eq!(
            s.on_sources_changed(&b_opened, Some("a"), &set(&["a", "b"]), Some("a")),
            Reaction::Nothing
        );
        assert_eq!(s.claimed, Some(ids(&["a"])));
        let a_opened = [src("a", false, false), src("b", false, false)];
        assert_eq!(
            s.on_sources_changed(&a_opened, Some("a"), &set(&["a", "b"]), Some("a")),
            Reaction::FullUnmute
        );
    }

    #[test]
    fn file_round_trip_keeps_missing_and_empty_records_apart() {
        let f = MuteFile {
            version: 1,
            muted: true,
            claimed: None,
        };
        assert_eq!(f.to_json(), r#"{"version":1,"muted":true,"claimed":null}"#);
        assert_eq!(MuteFile::parse(&f.to_json()), Some(f.clone()));
        assert_eq!(
            MuteFile::parse(r#"{"version":1,"muted":false,"claimed":[]}"#),
            Some(MuteFile::default())
        );
        assert_eq!(
            MuteFile::parse(r#"{"version":2,"muted":true,"claimed":[]}"#),
            None
        );
        assert_eq!(MuteFile::parse("nope"), None);
        let s = MuteState::from_file(&MuteFile {
            version: 1,
            muted: true,
            claimed: Some(ids(&["a"])),
        });
        assert_eq!(s.expected_mute, set(&["a"]));
        assert_eq!(
            s.to_file(),
            MuteFile {
                version: 1,
                muted: true,
                claimed: Some(ids(&["a"]))
            }
        );
    }
}
