// SPDX-License-Identifier: GPL-3.0-or-later
//! Human labels for catalog enum values.

use gettextrs::gettext;

pub fn energy(id: &str) -> String {
    match id {
        "idle" => gettext("Idle when unused"),
        "polling" => gettext("Checks periodically"),
        "input" => gettext("Reads input events"),
        "pointer" => gettext("Follows the pointer"),
        "capture" => gettext("Captures while on"),
        other => other.to_string(),
    }
}

pub fn permission(id: &str) -> String {
    match id {
        "input_group" => gettext("Input devices"),
        "uinput" => gettext("Virtual input"),
        "i2c" => gettext("Display control"),
        "polkit" => gettext("Administrator"),
        "portal_screencast" => gettext("Screen capture"),
        "camera" => gettext("Camera"),
        other => other.to_string(),
    }
}

pub fn phase(phase: u8) -> String {
    gettext("Coming soon · Phase {}").replace("{}", &phase.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_ids_get_labels_and_unknown_pass_through() {
        assert_eq!(energy("idle"), "Idle when unused");
        assert_eq!(permission("polkit"), "Administrator");
        assert_eq!(energy("future"), "future");
        assert_eq!(permission("future"), "future");
        assert_eq!(phase(3), "Coming soon · Phase 3");
    }
}
