//! Worker-local, in-memory proofs from completed quota reads. The UI only
//! receives the meters and cannot populate this cache from its display data.
use super::{CheckedLogin, Paths, Slot, Snapshot, selection};
use crate::{
    model::{USAGE_VALIDITY, Usage},
    platform::{self, Diagnostic, SwitchCli},
    profiles::{Cancelled, mac},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::Instant,
};
use switch_core::{Identity, Result};

struct Entry {
    checked: CheckedLogin,
    location: PathBuf,
    cli: Weak<SwitchCli>,
    fetched: Instant,
}

#[derive(Clone, Default)]
pub(crate) struct UsageLogins(Arc<Mutex<HashMap<Slot, Entry>>>);

impl UsageLogins {
    pub(crate) fn clear(&self) {
        if let Ok(mut entries) = self.0.lock() {
            entries.clear();
        }
    }

    pub(crate) fn read_usage(
        &self,
        slot: Slot,
        expected: Identity,
        cancelled: &Cancelled,
    ) -> Result<Usage> {
        self.refresh(
            &mac::home()?,
            slot,
            &SwitchCli::recent(),
            |location, cli| platform::read_usage(location, expected, &cli.check()?, cancelled),
        )
    }

    fn refresh(
        &self,
        home: &Path,
        slot: Slot,
        cli: &Arc<SwitchCli>,
        read: impl FnOnce(&Path, &SwitchCli) -> Result<(Usage, Diagnostic)>,
    ) -> Result<Usage> {
        // A failed or cancelled refresh must not leave an earlier success usable.
        if let Ok(mut entries) = self.0.lock() {
            entries.retain(|key, e| *key != slot && e.fetched.elapsed() < USAGE_VALIDITY);
        }
        let location = selection::usage_home(home, slot)?;
        let shared = Paths::at(home, slot).codex;
        let before = Snapshot::read(&location, &shared);
        let (usage, result) = read(&location, cli)?;
        if usage != Usage::default()
            && let Some(snapshot) = before
            && snapshot.auth.is_some()
            && selection::usage_home(home, slot).as_ref() == Ok(&location)
            && Snapshot::read(&location, &shared).as_ref() == Some(&snapshot)
            && let Ok(mut entries) = self.0.lock()
        {
            entries.insert(
                slot,
                Entry {
                    checked: CheckedLogin {
                        slot,
                        snapshot,
                        result,
                    },
                    location,
                    cli: Arc::downgrade(cli),
                    fetched: Instant::now(),
                },
            );
        }
        Ok(usage)
    }

    // The incoming file and shared backend were both verified. Preserve the
    // original deadline and CLI watch. The outgoing login gets no such transfer:
    // its parked backend has not necessarily been checked.
    pub(super) fn activated(&self, paths: &Paths, before: &Snapshot, checked: &CheckedLogin) {
        if let Ok(mut entries) = self.0.lock()
            && let Some(entry) = entries.get_mut(&checked.slot)
            && entry.location == paths.saved
            && &entry.checked.snapshot == before
            && let Some(profile) = &checked.result.current
            && entry.checked.result.login(&profile.identity) == platform::CliLogin::Current
        {
            entry.location.clone_from(&paths.codex);
            entry.checked.snapshot.clone_from(&checked.snapshot);
        }
    }

    // A replacement watch, even for the same path, cannot vouch for an
    // earlier invocation. Check the bundle once for both entries.
    pub(in crate::profiles) fn pair(
        &self,
        current: Slot,
        slot: Slot,
        shared: &Path,
        target: &Path,
        cli: &Arc<SwitchCli>,
        trusted: impl FnOnce() -> bool,
    ) -> (bool, Option<Diagnostic>) {
        let incoming = self.get(slot, target, shared, cli);
        let live = current != slot && self.get(current, shared, shared, cli).is_some();
        if (live || incoming.is_some()) && trusted() {
            (live, incoming)
        } else {
            (false, None)
        }
    }

    fn get(
        &self,
        slot: Slot,
        location: &Path,
        shared: &Path,
        cli: &Arc<SwitchCli>,
    ) -> Option<Diagnostic> {
        let mut entries = self.0.lock().ok()?;
        let entry = entries.get(&slot)?;
        if entry.fetched.elapsed() < USAGE_VALIDITY
            && entry.cli.ptr_eq(&Arc::downgrade(cli))
            && entry.location == location
            && entry.checked.matches(slot, location, shared)
        {
            return Some(entry.checked.result.clone());
        }
        entries.remove(&slot);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        files,
        model::UsageWindow,
        profiles::{System, reuse, tests::login},
    };
    use switch_core::Fault;
    use uuid::Uuid;

    fn sample() -> Usage {
        Usage {
            five_hours: Some(UsageWindow {
                used_percent: 0,
                resets_at: None,
            }),
            week: None,
        }
    }

    #[test]
    fn both_usage_checks_can_seed_a_switch_but_only_the_target_follows_the_move() {
        let tmp = tempfile::tempdir_in("/private/tmp").unwrap();
        let home = tmp.path();
        let a = Slot::Default;
        let b = Slot::Private(Uuid::new_v4());
        let paths = mac::reserve_test_paths(home, b).unwrap();
        let root = selection::login_home(home, a).unwrap();
        let saved = &paths.saved;
        let system = System::for_switch(crossbeam_channel::never());
        let cli = system.cli.as_ref().unwrap();
        let cache = system.usage_logins.clone();
        for (slot, dir, subject) in [(a, &root, "a"), (b, saved, "b")] {
            files::atomic(&dir.join("auth.json"), subject.as_bytes()).unwrap();
            cache
                .refresh(home, slot, cli, |_, _| Ok((sample(), login(subject))))
                .unwrap();
        }
        let pair = |trusted| cache.pair(a, b, &root, saved, cli, || trusted);
        let (live, incoming) = pair(false);
        assert!(!live && incoming.is_none());
        let result = reuse::preflight(&system, b, saved, &root, || {
            let (live, incoming) = pair(true);
            assert!(live);
            incoming.ok_or(Fault::Probe)
        })
        .unwrap();
        assert_eq!(result.current.unwrap().identity.subject, "b");
        let fetched = cache.0.lock().unwrap()[&b].fetched;
        reuse::select(&system, home, b, || Ok(())).unwrap();
        for _ in 0..2 {
            let result = reuse::cached(&system, b, &root, || true).unwrap();
            assert_eq!(result.current.unwrap().identity.subject, "b");
        }
        let parked_a = Paths::at(home, a).saved;
        let (live, incoming) = cache.pair(b, a, &root, &parked_a, cli, || true);
        assert!(live && incoming.is_none());
        assert_eq!(cache.0.lock().unwrap()[&b].fetched, fetched);
        files::atomic(&root.join("auth.json"), b"other").unwrap();
        assert!(cache.get(b, &root, &root, cli).is_none());
    }

    #[test]
    fn stale_or_failed_usage_never_displaces_a_fresh_check_for_the_other_slot() {
        let tmp = tempfile::tempdir_in("/private/tmp").unwrap();
        let home = tmp.path();
        let a = Slot::Default;
        let b = Slot::Private(Uuid::new_v4());
        let saved = mac::reserve_test_paths(home, b).unwrap().saved;
        let root = selection::login_home(home, a).unwrap();
        let auth = saved.join("auth.json");
        files::atomic(&root.join("auth.json"), b"A").unwrap();
        files::atomic(&auth, b"B").unwrap();
        let cache = UsageLogins::default();
        let cli = Arc::new(SwitchCli::default());
        let pair = || cache.pair(a, b, &root, &saved, &cli, || true);
        let refresh = |slot| {
            cache
                .refresh(home, slot, &cli, |_, _| {
                    Ok((sample(), login(if slot == a { "a" } else { "b" })))
                })
                .unwrap()
        };
        refresh(a);
        for change in [
            "expire", "replace", "during", "config", "failed", "empty", "cli",
        ] {
            refresh(b);
            assert!(pair().1.is_some());
            match change {
                "expire" => cache.0.lock().unwrap().get_mut(&b).unwrap().fetched -= USAGE_VALIDITY,
                "replace" => files::atomic(&auth, b"new").unwrap(),
                "during" => {
                    cache
                        .refresh(home, b, &cli, |_, _| {
                            files::atomic(&auth, b"changed").unwrap();
                            Ok((sample(), login("b")))
                        })
                        .unwrap();
                }
                "config" => files::atomic(&saved.join("config.toml"), b"changed").unwrap(),
                "failed" => assert_eq!(
                    cache.refresh(home, b, &cli, |_, _| Err(Fault::Probe)),
                    Err(Fault::Probe)
                ),
                "empty" => {
                    cache
                        .refresh(home, b, &cli, |_, _| Ok((Usage::default(), login("b"))))
                        .unwrap();
                }
                "cli" => assert!(cache.get(b, &saved, &root, &Arc::default()).is_none()),
                _ => unreachable!(),
            }
            let (live, incoming) = pair();
            assert!(live && incoming.is_none(), "{change}");
        }
        refresh(b);
        files::atomic(&root.join("auth.json"), b"replaced").unwrap();
        let (live, incoming) = pair();
        assert!(!live && incoming.is_some());
        refresh(a);
        files::atomic(&root.join("config.toml"), b"changed").unwrap();
        let (live, incoming) = pair();
        assert!(!live && incoming.is_none());
    }
}
