//! A usage check may seed preflight. Only a verified, exclusive move can
//! transfer that result from the parked directory to the shared root.
mod usage;
pub(crate) use usage::UsageLogins;

use super::{Slot, System, paths::Paths, selection};
use crate::platform::Diagnostic;
use std::{io::ErrorKind, os::unix::fs::MetadataExt, path::Path};
use switch_core::Result;

#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Stamp {
    fn read(path: &Path) -> std::io::Result<Option<Self>> {
        let m = match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        if !m.is_file() || m.nlink() != 1 {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(Some(Self {
            device: m.dev(),
            inode: m.ino(),
            size: m.size(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        }))
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Snapshot {
    auth: Option<Stamp>,
    config: Option<Stamp>,
    parked_config: Option<Stamp>,
}

impl Snapshot {
    fn read(login: &Path, shared: &Path) -> Option<Self> {
        Some(Self {
            auth: Stamp::read(&login.join("auth.json")).ok()?,
            config: Stamp::read(&shared.join("config.toml")).ok()?,
            parked_config: if login == shared {
                None
            } else {
                Stamp::read(&login.join("config.toml")).ok()?
            },
        })
    }
}

pub(super) struct CheckedLogin {
    slot: Slot,
    snapshot: Snapshot,
    result: Diagnostic,
}

impl CheckedLogin {
    fn matches(&self, slot: Slot, login: &Path, shared: &Path) -> bool {
        self.slot == slot && Snapshot::read(login, shared).as_ref() == Some(&self.snapshot)
    }

    // A rename on macOS updates ctime. Only accept that transition directly
    // around our exclusive move, after checking the original ctime under lock.
    fn moved(&mut self, shared: &Path) -> bool {
        let Some(now) = Snapshot::read(shared, shared) else {
            return false;
        };
        if let (Some(old), Some(new)) = (&mut self.snapshot.auth, &now.auth) {
            old.changed = new.changed;
        }
        // The parked config was checked under lock. Only the shared one applies now.
        self.snapshot.parked_config = None;
        self.snapshot == now
    }
}

pub(super) fn preflight(
    system: &System,
    slot: Slot,
    login: &Path,
    shared: &Path,
    verify: impl FnOnce() -> Result<Diagnostic>,
) -> Result<Diagnostic> {
    let before = Snapshot::read(login, shared);
    let result = verify()?;
    if let Some(snapshot) = before
        && Snapshot::read(login, shared).as_ref() == Some(&snapshot)
        && let Ok(mut cache) = system.login.lock()
    {
        *cache = Some(CheckedLogin {
            slot,
            snapshot,
            result: result.clone(),
        });
    }
    Ok(result)
}

pub(super) fn select(
    system: &System,
    home: &Path,
    slot: Slot,
    stopped: impl FnOnce() -> Result<()>,
) -> Result<Slot> {
    let paths = Paths::at(home, slot);
    let mut moving = None;
    let previous = selection::select(home, slot, || {
        stopped()?;
        if let Ok(mut cache) = system.login.lock() {
            moving = cache
                .take()
                .filter(|c| c.matches(slot, &paths.saved, &paths.codex));
        }
        Ok(())
    })?;
    if let Some(mut checked) = moving {
        let before = checked.snapshot.clone();
        if checked.moved(&paths.codex) {
            system.usage_logins.activated(&paths, &before, &checked);
            if let Ok(mut cache) = system.login.lock() {
                *cache = Some(checked);
            }
        }
    }
    Ok(previous)
}

pub(super) fn probe(system: &System, home: &Path, slot: Slot) -> Result<Diagnostic> {
    system.check()?;
    let location = selection::login_home(home, slot)?;
    if let Some(cli) = &system.cli {
        if location != Paths::at(home, slot).codex {
            return Err(switch_core::Fault::LoginStorage);
        }
        if let Some(result) = cached(system, slot, &location, || cli.unchanged()) {
            crate::perf::current().mark("probe.login_reused");
            return Ok(result);
        }
    }
    selection::verify_login(&location, system)
}

fn cached(
    system: &System,
    slot: Slot,
    shared: &Path,
    trusted: impl FnOnce() -> bool,
) -> Option<Diagnostic> {
    let mut cache = system.login.lock().ok()?;
    if let Some(checked) = cache.as_ref()
        && checked.matches(slot, shared, shared)
        && trusted()
    {
        return Some(checked.result.clone());
    }
    *cache = None;
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        files,
        profiles::{mac, tests::login},
    };
    use std::fs;
    use uuid::Uuid;

    #[test]
    fn only_an_unchanged_login_survives_the_move_and_launch() {
        for change in [
            "none", "during", "before", "rewrite", "replace", "remove", "config", "cli", "slot",
        ] {
            let temp = tempfile::tempdir_in("/private/tmp").unwrap();
            let home = temp.path();
            let slot = Slot::Private(Uuid::new_v4());
            let paths = mac::reserve_test_paths(home, slot).unwrap();
            let saved = paths.saved.join("auth.json");
            let root = selection::login_home(home, Slot::Default).unwrap();
            let live = root.join("auth.json");
            files::atomic(&saved, b"B").unwrap();
            let system = System::for_switch(crossbeam_channel::never());
            preflight(&system, slot, &paths.saved, &root, || {
                if change == "during" {
                    files::atomic(&saved, b"C").unwrap();
                }
                Ok(login("b"))
            })
            .unwrap();
            if change == "before" {
                files::atomic(&saved, b"C").unwrap();
            }
            select(&system, home, slot, || Ok(())).unwrap();
            let unchanged = || cached(&system, slot, &root, || true);
            if matches!(change, "during" | "before") {
                assert!(unchanged().is_none());
                continue;
            }
            assert_eq!(unchanged().unwrap().current.unwrap().identity.subject, "b");
            match change {
                "rewrite" => fs::write(&live, b"new").unwrap(),
                "replace" => files::atomic(&live, b"C").unwrap(),
                "remove" => fs::remove_file(&live).unwrap(),
                "config" => files::atomic(&root.join("config.toml"), b"changed").unwrap(),
                "cli" => assert!(cached(&system, slot, &root, || false).is_none()),
                "slot" => assert!(cached(&system, Slot::Default, &root, || true).is_none()),
                _ => (),
            }
            assert_eq!(unchanged().is_some(), change == "none", "{change}");
            let next = System::for_switch(crossbeam_channel::never());
            assert!(cached(&next, slot, &root, || true).is_none());
        }
    }

    #[test]
    fn cancellation_precedes_any_reuse() {
        let (guard, cancelled) = crossbeam_channel::bounded(0);
        let system = System::for_switch(cancelled);
        let temp = tempfile::tempdir_in("/private/tmp").unwrap();
        drop(guard);
        assert!(matches!(
            probe(&system, temp.path(), Slot::Default),
            Err(switch_core::Fault::SwitchCancelled)
        ));
    }
}
