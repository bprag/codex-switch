use super::paths::{Paths, matched};
use super::*;
use crate::model::Query;
use crate::{
    platform::{self, DesktopState, Diagnostic},
    store::Store,
};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::{path::Path, sync::mpsc};
use switch_core::{Fault, Result};
use uuid::Uuid;

pub(super) fn login(subject: &str) -> Diagnostic {
    platform::parse(
        &json!({"account":{"type":"chatgpt","email":"same@example.com"},"userId":subject}),
        &json!({"activeSessionId":"s","sessions":[{"sessionId":"s","isActive":true,"userId":subject,
        "selectedWorkspaceAccountId":"team","workspaces":[{"accountId":"team"}]}]}),
    )
    .unwrap()
}

fn running(slot: Slot, pid: i32) -> Observation {
    Observation {
        state: DesktopState::Running,
        pid: Some(pid),
        slot: Some(slot),
        started: Some(1),
    }
}

fn absent() -> Observation {
    Observation {
        state: DesktopState::NotRunning,
        ..Observation::default()
    }
}

struct Fake {
    current: Cell<Observation>,
    launches: RefCell<Vec<Slot>>,
    quits: Cell<usize>,
    reject: Cell<bool>,
    mismatch: Cell<bool>,
    race: Cell<bool>,
    active: Cell<Slot>,
    fail_launch: Cell<bool>,
    defer_receipt: Cell<bool>,
    receipt: RefCell<Option<mpsc::Sender<Result<i32>>>>,
    probe_error: Cell<Option<Fault>>,
}
impl Fake {
    fn new() -> Self {
        Self {
            current: Cell::new(absent()),
            launches: RefCell::default(),
            quits: Cell::new(0),
            reject: Cell::new(false),
            mismatch: Cell::new(false),
            race: Cell::new(false),
            active: Cell::default(),
            fail_launch: Cell::new(false),
            defer_receipt: Cell::new(false),
            receipt: RefCell::default(),
            probe_error: Cell::new(None),
        }
    }
}
impl Host for Fake {
    fn inspect(&self, _: &[Slot]) -> Observation {
        self.current.get()
    }
    fn prepare(&self, _: Slot) -> Result<()> {
        Ok(())
    }
    fn select_login(&self, slot: Slot) -> Result<Slot> {
        assert_eq!(self.current.get(), absent());
        Ok(self.active.replace(slot))
    }
    fn probe(&self, slot: Slot) -> Result<Diagnostic> {
        if let Some(error) = self.probe_error.get() {
            return Err(error);
        }
        if self.race.get() {
            self.current.set(running(Slot::Default, 99));
        }
        Ok(login(if self.mismatch.get() {
            "unexpected"
        } else if slot == Slot::Default {
            "a"
        } else {
            "b"
        }))
    }
    fn request_quit(&self, current: Observation) -> Result<()> {
        assert_eq!(current, self.current.get());
        self.quits.set(self.quits.get() + 1);
        if self.reject.get() {
            Err(Fault::QuitRejected)
        } else {
            Ok(())
        }
    }
    fn launch(&self, slot: Slot) -> Result<Receipt> {
        assert_eq!(slot, self.active.get());
        if self.fail_launch.get() {
            return Err(Fault::LaunchFailed);
        }
        let (tx, rx) = mpsc::channel();
        self.launches.borrow_mut().push(slot);
        if self.defer_receipt.get() {
            self.receipt.replace(Some(tx));
            return Ok(rx);
        }
        self.current.set(running(slot, 27));
        tx.send(Ok(27)).unwrap();
        Ok(rx)
    }
}

#[test]
fn selection_follows_exit_and_rolls_back_on_launch_failure() {
    let temp = tempfile::tempdir().unwrap();
    let mut db = Store::open(temp.path()).unwrap();
    let host = Fake::new();
    let mut launcher = Launcher::default();
    let b = Slot::Private(Uuid::new_v4());
    db.save_login(b, &login("b").current.unwrap()).unwrap();
    host.current.set(running(Slot::Default, 42));
    launcher.open(&mut db, &host, b, false).unwrap();
    assert_eq!(launcher.stage(), Some(Stage::Quitting));
    assert!(launcher.poll_host(&mut db, &host).is_none());
    assert_eq!(host.active.get(), Slot::Default);
    host.current.set(absent());
    host.mismatch.set(true);
    assert_eq!(
        launcher.poll_host(&mut db, &host),
        Some(Err(Fault::IdentityMismatch))
    );
    assert_eq!(host.active.get(), Slot::Default);
    assert!(host.launches.borrow().is_empty());
    host.mismatch.set(false);
    host.fail_launch.set(true);
    assert_eq!(
        launcher.open(&mut db, &host, b, false),
        Err(Fault::LaunchFailed)
    );
    assert_eq!(host.active.get(), Slot::Default);
    db.available().unwrap();
}

#[test]
fn cold_open_starts_once_and_every_subsequent_open_restarts_even_the_same_profile() {
    let _context = crate::perf::Trace::start().enter();
    let temp = tempfile::tempdir().unwrap();
    let mut db = Store::open(temp.path()).unwrap();
    let host = Fake::new();
    let mut launcher = Launcher::default();
    let a = Slot::Default;
    let profile = login("a").current.unwrap();
    db.save_login(a, &profile).unwrap();
    let b = Slot::Private(Uuid::new_v4());
    assert_eq!(db.save_login(a, &profile), Err(Fault::Duplicate));
    assert_eq!(db.save_login(b, &profile), Err(Fault::Duplicate));
    db.save_login(b, &login("b").current.unwrap()).unwrap();
    assert_eq!(db.save_login(b, &profile), Err(Fault::IdentityMismatch));
    drop(db);
    let mut db = Store::open(temp.path()).unwrap();
    assert_eq!(db.slots().unwrap().len(), 2);
    let targets = [a, a, b, b, a];
    for (index, target) in targets.into_iter().enumerate() {
        assert_eq!(launcher.open(&mut db, &host, target, false), Ok(""));
        assert_eq!(host.quits.get(), index);
        if index > 0 {
            assert_eq!(launcher.stage(), Some(Stage::Quitting));
            assert!(launcher.poll_host(&mut db, &host).is_none());
            assert_eq!(host.launches.borrow().len(), index);
            host.current.set(absent());
            assert!(launcher.poll_host(&mut db, &host).is_none());
        }
        assert_eq!(launcher.stage(), Some(Stage::Opening));
        assert_eq!(
            launcher.open(&mut db, &host, target, false),
            Err(Fault::InProgress)
        );
        assert_eq!(launcher.poll_host(&mut db, &host), Some(Ok("")));
        let snapshot = crate::service::Snapshot {
            current_slot: Some(host.active.get()),
            rows: db.list(&Query::default()).unwrap().0,
            ..Default::default()
        };
        assert_eq!(snapshot.rows.len(), 2);
        for row in &snapshot.rows {
            assert_eq!(snapshot.is_current(row), row.slot == Some(target));
        }
    }
    assert_eq!(*host.launches.borrow(), targets);
    let (rows, count) = db.list(&Query::default()).unwrap();
    assert_eq!(count, 2);
    assert!(
        rows.iter()
            .all(|a| a.opened.is_some() && a.last_used.is_none() && a.auth == 1)
    );
}

#[test]
fn wrong_receipt_races_and_cancel_never_replay_a_launch() {
    let temp = tempfile::tempdir().unwrap();
    let mut db = Store::open(temp.path()).unwrap();
    let host = Fake::new();
    let mut launcher = Launcher::default();
    let b = Slot::Private(Uuid::new_v4());
    db.save_login(b, &login("b").current.unwrap()).unwrap();
    host.current.set(running(Slot::Default, 42));
    host.mismatch.set(true);
    assert_eq!(
        launcher.open(&mut db, &host, b, false),
        Err(Fault::IdentityMismatch)
    );
    assert_eq!(
        launcher.open(&mut db, &host, b, true),
        Err(Fault::IdentityMismatch)
    );
    host.mismatch.set(false);
    host.race.set(true);
    assert_eq!(
        launcher.open(&mut db, &host, b, false),
        Err(Fault::DesktopChanged)
    );
    assert_eq!(host.quits.get(), 0);
    host.race.set(false);
    launcher.open(&mut db, &host, b, false).unwrap();
    launcher.cancel(&mut db).unwrap();
    host.current.set(absent());
    assert!(launcher.poll_host(&mut db, &host).is_none());
    assert!(host.launches.borrow().is_empty());
    for obs in [running(b, 28), running(Slot::Default, 27)] {
        host.current.set(absent());
        launcher.open(&mut db, &host, b, false).unwrap();
        host.current.set(obs);
        assert_eq!(
            launcher.poll_host(&mut db, &host),
            Some(Err(Fault::ProfileMismatch))
        );
    }
    host.current.set(absent());
    launcher.open(&mut db, &host, b, false).unwrap();
    drop(db);
    let mut db = Store::open(temp.path()).unwrap();
    assert!(!db.recover(false).unwrap());
    assert!(db.list(&Query::default()).unwrap().0[0].opened.is_none());
    assert_eq!(host.launches.borrow().len(), 3);
}

#[test]
fn both_families_of_markers_must_agree() {
    let a = Slot::Default;
    let b = Slot::Private(Uuid::new_v4());
    assert_eq!(matched([(a, true), (a, false), (a, false)]), Some(a));
    assert_eq!(matched([(b, true), (a, false)]), None);
    assert_eq!(matched([(a, true), (b, false)]), Some(b));
    assert_eq!(matched([(a, true), (b, false), (a, false)]), None);
    assert_eq!(matched([(a, true), (a, false), (b, true)]), None);
    assert_eq!(matched([(a, true)]), None);
    assert_eq!(matched([]), None);
    assert!(Slot::parse("../a").is_err());
    let home = Path::new("/Users/test");
    let p = Paths::at(home, b);
    let default = Paths::at(home, a);
    assert_eq!(p.codex, default.codex);
    assert_eq!(
        p.parameters().unwrap().0[0],
        ("CODEX_HOME", "/Users/test/.codex")
    );
    assert_ne!(p.desktop, default.desktop);
    assert_ne!(p.saved, default.saved);
    assert_eq!(p.markers()[..2], default.markers()[..2]);
    assert!(p.parameters().is_ok());
    assert!(
        Paths::at(&home.join("x".repeat(110)), b)
            .parameters()
            .is_err()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn private_folders_are_exclusive_and_real_lsof_ignores_closed_profiles() {
    let _context = crate::perf::Trace::start().enter();
    use std::{fs, os::unix::fs::symlink};
    let temp = tempfile::Builder::new()
        .prefix("cs")
        .tempdir_in("/private/tmp")
        .unwrap();
    let home = temp.path();
    let a = Slot::Private(Uuid::new_v4());
    let b = Slot::Private(Uuid::new_v4());
    let first = mac::reserve_test_paths(home, a).unwrap();
    let second = mac::reserve_test_paths(home, b).unwrap();
    assert!(mac::reserve_test_paths(home, a).is_err());
    let pid = std::process::id() as i32;
    for marker in first.markers().into_iter().chain(second.markers()) {
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        fs::write(marker, b"dummy").unwrap();
    }
    let _catalog = fs::File::open(&first.markers()[0]).unwrap();
    let _desktop = fs::File::open(&first.markers()[2]).unwrap();
    assert_eq!(mac::identify_at(pid, &[a, b], home), Some(a));
    let _other = fs::File::open(&second.markers()[3]).unwrap();
    assert_eq!(mac::identify_at(pid, &[a, b], home), None);
    let c = Slot::Private(Uuid::new_v4());
    symlink(&first.desktop, Paths::at(home, c).saved.parent().unwrap()).unwrap();
    assert!(mac::paths(home, c).is_err());
    assert!(mac::reserve_test_paths(home, c).is_err());
    objc2::rc::autoreleasepool(|_| {
        let config = mac::configuration(&first).unwrap();
        assert_eq!(config.arguments().count(), 1);
        assert_eq!(config.environment().count(), 2);
        assert!(!config.createsNewApplicationInstance());
    });
}

#[test]
fn failed_quit_timeout_or_process_replacement_never_launch() {
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let mut db = Store::open(temp.path()).unwrap();
    let host = Fake::new();
    let mut launcher = Launcher::default();
    let b = Slot::Private(Uuid::new_v4());
    db.save_login(b, &login("b").current.unwrap()).unwrap();
    for state in [
        DesktopState::Multiple,
        DesktopState::Unverified,
        DesktopState::Starting,
    ] {
        host.current.set(Observation { state, ..absent() });
        assert_eq!(
            launcher.open(&mut db, &host, b, false),
            Err(Fault::DesktopChanged)
        );
    }
    assert_eq!(host.quits.get(), 0);
    let background = Observation {
        slot: None,
        ..running(Slot::Default, 42)
    };
    host.current.set(background);
    host.reject.set(true);
    assert_eq!(
        launcher.open(&mut db, &host, b, false),
        Err(Fault::QuitRejected)
    );
    host.reject.set(false);
    launcher.open(&mut db, &host, b, false).unwrap();
    let later = Instant::now() + Duration::from_secs(120);
    assert_eq!(
        launcher.poll_at(&mut db, &host, later),
        Some(Err(Fault::QuitTimeout))
    );
    launcher.open(&mut db, &host, b, false).unwrap();
    host.current.set(Observation {
        started: Some(2),
        ..background
    });
    assert_eq!(
        launcher.poll_host(&mut db, &host),
        Some(Err(Fault::DesktopChanged))
    );
    assert!(host.launches.borrow().is_empty());
    assert_eq!(host.quits.get(), 3);
    host.current.set(absent());
    launcher.open(&mut db, &host, b, false).unwrap();
    assert_eq!(
        launcher.poll_at(&mut db, &host, later),
        Some(Err(Fault::LaunchTimeout))
    );
    assert!(!launcher.busy());
    db.available().unwrap();
}

#[test]
fn wrong_login_cannot_be_restarted_or_confirmed_after_launch() {
    let temp = tempfile::tempdir().unwrap();
    let mut db = Store::open(temp.path()).unwrap();
    let host = Fake::new();
    let mut launcher = Launcher::default();
    let slot = Slot::Private(Uuid::new_v4());
    db.save_login(slot, &login("b").current.unwrap()).unwrap();
    launcher.open(&mut db, &host, slot, false).unwrap();
    host.mismatch.set(true);
    assert_eq!(
        launcher.poll_host(&mut db, &host),
        Some(Err(Fault::IdentityMismatch))
    );
    assert_eq!(
        launcher.open(&mut db, &host, slot, false),
        Err(Fault::IdentityMismatch)
    );
    assert_eq!(host.quits.get(), 0);
    assert!(db.list(&Query::default()).unwrap().0[0].opened.is_none());
}

#[test]
fn late_system_reply_cannot_race_a_second_switch() {
    use std::time::{Duration, Instant};
    for cancel in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let mut db = Store::open(temp.path()).unwrap();
        let host = Fake::new();
        let mut launcher = Launcher::default();
        let b = Slot::Private(Uuid::new_v4());
        db.save_login(b, &login("b").current.unwrap()).unwrap();
        host.defer_receipt.set(true);
        launcher.open(&mut db, &host, b, false).unwrap();
        assert!(launcher.poll_host(&mut db, &host).is_none());
        if cancel {
            launcher.cancel(&mut db).unwrap();
        } else {
            let later = Instant::now() + Duration::from_secs(91);
            assert_eq!(
                launcher.poll_at(&mut db, &host, later),
                Some(Err(Fault::LaunchTimeout))
            );
        }
        for _ in 0..10 {
            assert_eq!(
                launcher.open(&mut db, &host, Slot::Default, false),
                Err(Fault::InProgress)
            );
        }
        assert_eq!(host.active.get(), b);
        assert_eq!(host.launches.borrow().len(), 1);
        assert!(db.list(&Query::default()).unwrap().0[0].opened.is_none());
        host.receipt
            .take()
            .unwrap()
            .send(Err(Fault::LaunchFailed))
            .unwrap();
        host.defer_receipt.set(false);
        launcher.open(&mut db, &host, Slot::Default, false).unwrap();
        assert!(launcher.poll_host(&mut db, &host).unwrap().is_ok());
        assert_eq!(host.active.get(), Slot::Default);
    }
}

#[test]
fn probe_outage_before_quit_and_after_exit_is_recoverable() {
    let temp = tempfile::tempdir().unwrap();
    let mut db = Store::open(temp.path()).unwrap();
    let host = Fake::new();
    let mut launcher = Launcher::default();
    let b = Slot::Private(Uuid::new_v4());
    db.save_login(b, &login("b").current.unwrap()).unwrap();
    host.current.set(running(Slot::Default, 7));
    host.probe_error.set(Some(Fault::Probe));
    assert_eq!(launcher.open(&mut db, &host, b, false), Err(Fault::Probe));
    assert_eq!(host.quits.get(), 0);
    host.probe_error.set(None);
    launcher.open(&mut db, &host, b, false).unwrap();
    host.current.set(absent());
    host.probe_error.set(Some(Fault::Probe));
    assert_eq!(launcher.poll_host(&mut db, &host), Some(Err(Fault::Probe)));
    assert_eq!(host.active.get(), Slot::Default);
    assert!(host.launches.borrow().is_empty());
    db.available().unwrap();
    host.probe_error.set(None);
    launcher.open(&mut db, &host, b, false).unwrap();
    assert!(launcher.poll_host(&mut db, &host).unwrap().is_ok());
    assert_eq!(host.active.get(), b);
}
