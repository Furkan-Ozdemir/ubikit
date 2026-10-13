// SPDX-License-Identifier: GPL-3.0-or-later
//! Consumer leases (§6.5): who shows what, until when. A crashed client's
//! lease simply expires, so sampling can never stay on forever.

use std::collections::BTreeMap;

use ubikit_core::monitor::{Client, Family, Lease, Mono, Need, Needs};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutOutcome {
    /// No lease of this (family, client) existed.
    New,
    /// It existed with other needs.
    Changed,
    /// Same needs; only the expiry moved.
    Refreshed,
}

#[derive(Clone, Debug, Default)]
pub struct LeaseTable {
    entries: BTreeMap<(Family, Client), (Needs, Mono)>,
}

impl LeaseTable {
    pub fn put(&mut self, f: Family, c: Client, needs: Needs, now: Mono) -> PutOutcome {
        let expires = now + c.ttl();
        match self.entries.insert((f, c), (needs.clone(), expires)) {
            None => PutOutcome::New,
            Some((old, _)) if old == needs => PutOutcome::Refreshed,
            Some(_) => PutOutcome::Changed,
        }
    }

    pub fn remove(&mut self, f: Family, c: Client) -> bool {
        self.entries.remove(&(f, c)).is_some()
    }

    pub fn remove_family(&mut self, f: Family) -> bool {
        let before = self.entries.len();
        self.entries.retain(|(family, _), _| *family != f);
        before != self.entries.len()
    }

    /// Drops leases that expired at `now`; `true` when any did.
    pub fn expire(&mut self, now: Mono) -> bool {
        let before = self.entries.len();
        self.entries.retain(|_, (_, expires)| *expires > now);
        before != self.entries.len()
    }

    pub fn leases(&self) -> Vec<Lease> {
        self.entries
            .iter()
            .map(|((family, client), (needs, _))| Lease {
                family: *family,
                client: *client,
                needs: needs.clone(),
            })
            .collect()
    }

    pub fn next_expiry(&self) -> Option<Mono> {
        self.entries.values().map(|(_, e)| *e).min()
    }

    /// Any client shows this family (D8: otherwise the state is frozen).
    pub fn has_ui(&self, f: Family) -> bool {
        self.entries.keys().any(|(family, _)| *family == f)
    }

    pub fn has_need(&self, f: Family, need: Need) -> bool {
        self.entries
            .iter()
            .any(|((family, _), (needs, _))| *family == f && needs.contains(&need))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn s(x: u64) -> Mono {
        Duration::from_secs(x)
    }

    #[test]
    fn put_reports_what_changed() {
        let mut t = LeaseTable::default();
        let needs = Needs::from([Need::Usage]);
        assert_eq!(
            t.put(Family::Cpu, Client::Panel, needs.clone(), s(0)),
            PutOutcome::New
        );
        assert_eq!(
            t.put(Family::Cpu, Client::Panel, needs.clone(), s(5)),
            PutOutcome::Refreshed
        );
        assert_eq!(
            t.put(
                Family::Cpu,
                Client::Panel,
                Needs::from([Need::Usage, Need::Cores]),
                s(6)
            ),
            PutOutcome::Changed
        );
        assert!(t.has_need(Family::Cpu, Need::Cores));
        assert!(t.has_ui(Family::Cpu));
        assert!(!t.has_ui(Family::Gpu));
    }

    #[test]
    fn leases_expire_by_client_ttl() {
        let mut t = LeaseTable::default();
        t.put(Family::Cpu, Client::Panel, Needs::from([Need::Usage]), s(0));
        t.put(
            Family::Cpu,
            Client::Topbar,
            Needs::from([Need::Temperature]),
            s(0),
        );
        assert_eq!(t.next_expiry(), Some(s(15)));
        assert!(!t.expire(s(14)));
        assert!(t.expire(s(15)));
        assert_eq!(t.leases().len(), 1);
        assert!(
            t.has_need(Family::Cpu, Need::Temperature) && !t.has_need(Family::Cpu, Need::Usage)
        );
        assert!(t.expire(s(60)));
        assert!(t.leases().is_empty());
    }

    #[test]
    fn removal_by_client_or_family() {
        let mut t = LeaseTable::default();
        t.put(
            Family::Disk,
            Client::Panel,
            Needs::from([Need::Usage]),
            s(0),
        );
        t.put(
            Family::Disk,
            Client::Settings,
            Needs::from([Need::Usage]),
            s(0),
        );
        assert!(t.remove(Family::Disk, Client::Panel));
        assert!(!t.remove(Family::Disk, Client::Panel));
        assert!(t.remove_family(Family::Disk));
        assert!(!t.has_ui(Family::Disk));
    }
}
