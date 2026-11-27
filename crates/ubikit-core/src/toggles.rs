// SPDX-License-Identifier: GPL-3.0-or-later
//! Quick toggles (`quick_toggles`, Phase 6 spec §8): which rows show, which
//! volumes Eject All takes, one eject per physical drive and how the
//! results add up.

use crate::catalog;
use crate::monitor::disk::{is_excluded, VolumeView};
use crate::settings::{
    get_bool, SettingsBackend, QT_SHOW_EJECT_DISKS, QT_SHOW_EMPTY_TRASH, QT_SHOW_HIDDEN_FILES,
};

/// Which of the three rows show (spec §11.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TogglesPrefs {
    pub show_empty_trash: bool,
    pub show_eject_disks: bool,
    pub show_hidden_files: bool,
}

impl TogglesPrefs {
    pub fn read(b: &dyn SettingsBackend) -> TogglesPrefs {
        let id = catalog::schema_id("quick_toggles");
        let shown = |key: &str| get_bool(b, &id, key).unwrap_or(true);
        TogglesPrefs {
            show_empty_trash: shown(QT_SHOW_EMPTY_TRASH),
            show_eject_disks: shown(QT_SHOW_EJECT_DISKS),
            show_hidden_files: shown(QT_SHOW_HIDDEN_FILES),
        }
    }
}

/// ejectable ∧ ¬is_excluded (name, mount path or UUID, case-insensitive; an unlabeled
/// volume's name is its mount's last path component, so that rule is covered too).
pub fn eject_candidates<'a>(volumes: &'a [VolumeView], excluded: &[String]) -> Vec<&'a VolumeView> {
    volumes
        .iter()
        .filter(|v| v.ejectable && !is_excluded(v, excluded))
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct EjectTarget {
    pub device: String,
    pub names: Vec<String>,
}

/// One target per physical drive (key: the volume's `disks`, or its id when empty), in first-seen
/// order; `device` is that drive's first candidate.
pub fn eject_plan(candidates: &[&VolumeView]) -> Vec<EjectTarget> {
    let mut keys: Vec<Vec<String>> = Vec::new();
    let mut plan: Vec<EjectTarget> = Vec::new();
    for v in candidates {
        let key = if v.disks.is_empty() {
            vec![v.id.clone()]
        } else {
            v.disks.clone()
        };
        match keys.iter().position(|k| *k == key) {
            Some(i) => plan[i].names.push(v.name.clone()),
            None => {
                keys.push(key);
                plan.push(EjectTarget {
                    device: v.id.clone(),
                    names: vec![v.name.clone()],
                });
            }
        }
    }
    plan
}

#[derive(Clone, Debug, PartialEq)]
pub enum EjectResult {
    Ejected,
    /// The volume went with an earlier eject of its drive.
    Gone,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct EjectSummary {
    pub ok: bool,
    pub message: Option<String>,
}

/// `Gone` (already ejected with its drive) is success; the first failure's text is kept.
pub fn eject_summary(results: &[EjectResult]) -> EjectSummary {
    let message = results.iter().find_map(|r| match r {
        EjectResult::Failed(text) => Some(text.clone()),
        _ => None,
    });
    EjectSummary {
        ok: message.is_none(),
        message,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed,
}

/// Any item that could not be removed makes the run a failure.
pub fn trash_outcome(_removed: u32, failed: u32) -> Outcome {
    if failed > 0 {
        Outcome::Failed
    } else {
        Outcome::Done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vol(
        id: &str,
        name: &str,
        mount: &str,
        ejectable: bool,
        disks: &[&str],
        uuid: Option<&str>,
    ) -> VolumeView {
        VolumeView {
            id: id.into(),
            name: name.into(),
            mount: mount.into(),
            fs: None,
            internal: !ejectable,
            ejectable,
            total: 0,
            used: 0,
            available: 0,
            disks: disks.iter().map(|d| d.to_string()).collect(),
            uuid: uuid.map(str::to_string),
        }
    }

    #[test]
    fn candidates_skip_fixed_and_excluded_volumes() {
        let vols = [
            vol("/dev/sdb2", "System", "/", false, &["sdb"], None),
            vol(
                "/dev/sdc1",
                "USB STICK",
                "/media/u/USB STICK",
                true,
                &["sdc"],
                Some("ABCD-1234"),
            ),
            vol(
                "/dev/sdd1",
                "Backup",
                "/media/u/Backup",
                true,
                &["sdd"],
                None,
            ),
            vol(
                "/dev/mmcblk0p1",
                "SD",
                "/media/u/SD",
                true,
                &["mmcblk0"],
                None,
            ),
        ];
        let ids = |ex: &[&str]| -> Vec<String> {
            let ex: Vec<String> = ex.iter().map(|s| s.to_string()).collect();
            eject_candidates(&vols, &ex)
                .iter()
                .map(|v| v.id.clone())
                .collect()
        };
        assert_eq!(ids(&[]), ["/dev/sdc1", "/dev/sdd1", "/dev/mmcblk0p1"]);
        assert_eq!(ids(&["usb stick"]), ["/dev/sdd1", "/dev/mmcblk0p1"]);
        assert_eq!(ids(&["abcd-1234"]), ["/dev/sdd1", "/dev/mmcblk0p1"]);
        assert_eq!(ids(&["/MEDIA/U/BACKUP"]), ["/dev/sdc1", "/dev/mmcblk0p1"]);
        assert_eq!(ids(&["sd"]), ["/dev/sdc1", "/dev/sdd1"]);
    }

    #[test]
    fn one_eject_per_drive() {
        let vols = [
            vol("/dev/sdc1", "A", "/media/u/A", true, &["sdc"], None),
            vol("/dev/sdc2", "B", "/media/u/B", true, &["sdc"], None),
            vol("/dev/sdd1", "C", "/media/u/C", true, &["sdd"], None),
        ];
        let c: Vec<&VolumeView> = vols.iter().collect();
        assert_eq!(
            eject_plan(&c),
            vec![
                EjectTarget {
                    device: "/dev/sdc1".into(),
                    names: vec!["A".into(), "B".into()]
                },
                EjectTarget {
                    device: "/dev/sdd1".into(),
                    names: vec!["C".into()]
                },
            ]
        );
    }

    #[test]
    fn a_volume_gone_with_its_drive_is_not_an_error() {
        assert_eq!(
            eject_summary(&[EjectResult::Ejected, EjectResult::Gone]),
            EjectSummary {
                ok: true,
                message: None
            }
        );
        assert_eq!(
            eject_summary(&[
                EjectResult::Ejected,
                EjectResult::Failed("Device is busy".into()),
                EjectResult::Failed("x".into())
            ]),
            EjectSummary {
                ok: false,
                message: Some("Device is busy".into())
            }
        );
        assert_eq!(
            (
                trash_outcome(3, 0),
                trash_outcome(1, 2),
                trash_outcome(0, 0)
            ),
            (Outcome::Done, Outcome::Failed, Outcome::Done)
        );
    }
}
