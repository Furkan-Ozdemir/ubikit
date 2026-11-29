// SPDX-License-Identifier: GPL-3.0-or-later
//! PackageKit numbers and the outcome of gate G1 (Phase 8 §4.1).
//!
//! The values follow `pk-enum.h` of PackageKit 1.2.8; G1 checked them against
//! the enum tables of `libpackagekit-glib2.so.18`. Filters and transaction
//! flags are bit fields (`1 << enum value`) on D-Bus.

/// Search and list filters (`PkFilterEnum`, as bits).
pub mod filter {
    pub const NONE: u64 = 1 << 1;
    pub const INSTALLED: u64 = 1 << 2;
    pub const NOT_INSTALLED: u64 = 1 << 3;
    pub const NOT_DEVEL: u64 = 1 << 5;
    pub const GUI: u64 = 1 << 6;
    pub const NEWEST: u64 = 1 << 16;
    pub const ARCH: u64 = 1 << 18;
    pub const APPLICATION: u64 = 1 << 24;
}

/// Transaction flags (`PkTransactionFlagEnum`, as bits).
pub mod flags {
    pub const ONLY_TRUSTED: u64 = 1 << 1;
    pub const SIMULATE: u64 = 1 << 2;
}

/// `info` of a `Package` signal (`PkInfoEnum`).
pub mod info {
    pub const INSTALLED: u32 = 1;
    pub const AVAILABLE: u32 = 2;
    pub const LOW: u32 = 3;
    pub const ENHANCEMENT: u32 = 4;
    pub const NORMAL: u32 = 5;
    pub const BUGFIX: u32 = 6;
    pub const IMPORTANT: u32 = 7;
    pub const SECURITY: u32 = 8;
    pub const BLOCKED: u32 = 9;
    pub const DOWNLOADING: u32 = 10;
    pub const UPDATING: u32 = 11;
    pub const INSTALLING: u32 = 12;
    pub const REMOVING: u32 = 13;
}

/// Transaction `Status` (`PkStatusEnum`); 20–25 are download sub-statuses.
pub mod status {
    pub const REMOVE: u32 = 6;
    pub const DOWNLOAD: u32 = 8;
    pub const INSTALL: u32 = 9;
    pub const UPDATE: u32 = 10;
    pub const CLEANUP: u32 = 11;
    pub const COMMIT: u32 = 16;
    pub const FINISHED: u32 = 18;
    pub const WAITING_FOR_LOCK: u32 = 30;
    pub const WAITING_FOR_AUTH: u32 = 31;
}

/// Transaction roles (`PkRoleEnum`).
pub mod role {
    pub const REFRESH_CACHE: u32 = 13;
}

/// `RequireRestart` / update detail restart kinds (`PkRestartEnum`).
pub mod restart {
    pub const SYSTEM: u32 = 4;
    pub const SECURITY_SYSTEM: u32 = 6;
}

/// What "applications only" means in an apt search (D6, G1 criterion 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppsFilter {
    /// PackageKit's own `application` filter.
    Pk,
    /// The DEP-11 catalog's `desktop-application` packages.
    Dep11,
}

/// Where the origin of an apt update comes from (G1 criterion 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The `data` field of the package id.
    PkData,
    /// `apt-cache policy` for the packages to update.
    AptPolicy,
}

/// G1 outcome (safe default until the gate has run).
pub const APPS_FILTER: AppsFilter = AppsFilter::Dep11;
/// G1 outcome (safe default until the gate has run).
pub const ORIGIN: Origin = Origin::AptPolicy;

/// The filter of an "applications only" search; with `Dep11` the result is
/// narrowed afterwards by the catalog.
pub fn apps_search_filter() -> u64 {
    match APPS_FILTER {
        AppsFilter::Pk => filter::APPLICATION | filter::NEWEST | filter::ARCH,
        AppsFilter::Dep11 => filter::NEWEST | filter::ARCH,
    }
}

/// The filter of an "All packages" search. The two search filters are
/// alternatives, never combined.
pub fn all_search_filter() -> u64 {
    filter::NEWEST | filter::ARCH
}

/// §3.4 phase of a Status value: "downloading" (8, 20–25), "installing" (9),
/// "removing" (6), "updating" (10), "finishing" (11, 16), "authorizing" (31);
/// 30 → None (message only); others None.
pub fn phase_of_status(status: u32) -> Option<&'static str> {
    match status {
        status::DOWNLOAD | 20..=25 => Some("downloading"),
        status::INSTALL => Some("installing"),
        status::REMOVE => Some("removing"),
        status::UPDATE => Some("updating"),
        status::CLEANUP | status::COMMIT => Some("finishing"),
        status::WAITING_FOR_AUTH => Some("authorizing"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ABI pin: the numbers PackageKit 1.2.8 sends on D-Bus. Cross-checked
    /// with the enum tables of libpackagekit-glib2.so.18 (`strings`, and
    /// `pk_*_enum_from_string`) in gate G1.
    #[test]
    fn filter_and_info_values_match_pk_enum() {
        assert_eq!(filter::NONE, 1 << 1);
        assert_eq!(filter::INSTALLED, 1 << 2);
        assert_eq!(filter::NOT_INSTALLED, 1 << 3);
        assert_eq!(filter::NOT_DEVEL, 1 << 5);
        assert_eq!(filter::GUI, 1 << 6);
        assert_eq!(filter::NEWEST, 1 << 16);
        assert_eq!(filter::ARCH, 1 << 18);
        assert_eq!(filter::APPLICATION, 1 << 24);
        assert_eq!(flags::ONLY_TRUSTED, 1 << 1);
        assert_eq!(flags::SIMULATE, 1 << 2);
        let infos = [
            info::INSTALLED,
            info::AVAILABLE,
            info::LOW,
            info::ENHANCEMENT,
            info::NORMAL,
            info::BUGFIX,
            info::IMPORTANT,
            info::SECURITY,
            info::BLOCKED,
            info::DOWNLOADING,
            info::UPDATING,
            info::INSTALLING,
            info::REMOVING,
        ];
        assert_eq!(infos, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]);
        assert_eq!(
            [
                status::REMOVE,
                status::DOWNLOAD,
                status::INSTALL,
                status::UPDATE,
                status::CLEANUP,
                status::COMMIT,
                status::FINISHED,
                status::WAITING_FOR_LOCK,
                status::WAITING_FOR_AUTH,
            ],
            [6, 8, 9, 10, 11, 16, 18, 30, 31]
        );
        assert_eq!(role::REFRESH_CACHE, 13);
        assert_eq!(restart::SYSTEM, 4);
        assert_eq!(restart::SECURITY_SYSTEM, 6);
    }

    #[test]
    fn g1_selected_paths() {
        let apps = apps_search_filter();
        assert_eq!(
            apps & filter::APPLICATION != 0,
            APPS_FILTER == AppsFilter::Pk
        );
        assert_eq!(apps & !filter::APPLICATION, filter::NEWEST | filter::ARCH);
        assert_eq!(all_search_filter(), filter::NEWEST | filter::ARCH);
        assert_eq!(all_search_filter() & filter::APPLICATION, 0);
    }

    #[test]
    fn status_phases() {
        assert_eq!(phase_of_status(8), Some("downloading"));
        for sub in 20..=25 {
            assert_eq!(phase_of_status(sub), Some("downloading"), "{sub}");
        }
        assert_eq!(phase_of_status(9), Some("installing"));
        assert_eq!(phase_of_status(6), Some("removing"));
        assert_eq!(phase_of_status(10), Some("updating"));
        assert_eq!(phase_of_status(11), Some("finishing"));
        assert_eq!(phase_of_status(16), Some("finishing"));
        assert_eq!(phase_of_status(31), Some("authorizing"));
        assert_eq!(phase_of_status(30), None);
        assert_eq!(phase_of_status(18), None);
        assert_eq!(phase_of_status(26), None);
        assert_eq!(phase_of_status(0), None);
    }
}
