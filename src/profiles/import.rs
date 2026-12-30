//! First-run discovery only inspects the live default login. In particular,
//! login_home would create directories and could return a parked account.
use super::{Slot, System, Wake, native, paths::Paths, selection};
use crate::{model::Profile, store::Store};
use std::{
    convert::Infallible,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::SystemTime,
};
use switch_core::Result;

#[derive(PartialEq, Eq)]
struct LoginStamp {
    created: SystemTime,
    modified: SystemTime,
    len: u64,
    #[cfg(unix)]
    inode: u64,
}

impl LoginStamp {
    fn read(home: &Path) -> Option<Self> {
        let dir = selection::usage_home(home, Slot::Default).ok()?;
        if dir != Paths::at(home, Slot::Default).codex {
            return None;
        }
        let file = dir.join("auth.json").symlink_metadata().ok()?;
        Some(Self {
            created: file.created().ok()?,
            modified: file.modified().ok()?,
            len: file.len(),
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&file),
        })
    }
}

pub(crate) struct InitialImport {
    home: PathBuf,
    result: mpsc::Receiver<Option<(LoginStamp, Profile)>>,
    cancel: Option<crossbeam_channel::Sender<Infallible>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl InitialImport {
    pub(crate) fn start(wake: Wake) -> Option<Self> {
        Self::start_with(native::home().ok()?, wake, |dir, system| {
            Ok(selection::verify_login(dir, system)?.current)
        })
    }

    fn start_with(
        home: PathBuf,
        wake: Wake,
        read: impl FnOnce(&Path, &System) -> Result<Option<Profile>> + Send + 'static,
    ) -> Option<Self> {
        let (cancel, cancelled) = crossbeam_channel::bounded(0);
        let (tx, result) = mpsc::channel();
        let root = home.clone();
        let thread = thread::Builder::new()
            .name("initial-import".into())
            .spawn(move || {
                let system = System {
                    cancelled,
                    ..Default::default()
                };
                let candidate = LoginStamp::read(&root).and_then(|stamp| {
                    let dir = Paths::at(&root, Slot::Default).codex;
                    let profile = read(&dir, &system).ok()??;
                    Some((stamp, profile))
                });
                if tx.send(candidate).is_ok() {
                    wake();
                }
            })
            .ok()?;
        Some(Self {
            home,
            result,
            cancel: Some(cancel),
            thread: Some(thread),
        })
    }

    // None means still running. Only a successful, stable probe consumes the
    // one-time import. A failed check can retry on the next normal launch.
    pub(crate) fn finish(&self, db: &mut Store) -> Option<bool> {
        let candidate = match self.result.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        Some(candidate.is_some_and(|(before, profile)| {
            LoginStamp::read(&self.home) == Some(before)
                && db.import_default(&profile).unwrap_or(false)
        }))
    }
}

impl Drop for InitialImport {
    fn drop(&mut self) {
        drop(self.cancel.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        files,
        model::Query,
        service::{self, Snapshot},
        vault::SystemVault,
    };
    use std::{fs, sync::Arc, time::Duration};
    use switch_core::{Fault, Identity};

    fn profile() -> Profile {
        Profile {
            identity: Identity {
                subject: "fixture".into(),
                workspace: "personal".into(),
            },
            email: "fixture@example.com".into(),
            nickname: "Example".into(),
            plan: "plus".into(),
        }
    }

    fn home() -> tempfile::TempDir {
        #[cfg(unix)]
        let dir = tempfile::tempdir_in("/private/tmp").unwrap();
        #[cfg(windows)]
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".codex")).unwrap();
        dir
    }

    fn probe(
        home: &Path,
        read: impl FnOnce(&Path, &System) -> Result<Option<Profile>> + Send + 'static,
    ) -> InitialImport {
        let (tx, rx) = mpsc::channel();
        let task = InitialImport::start_with(
            home.to_owned(),
            Arc::new(move || tx.send(()).unwrap()),
            read,
        )
        .unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        task
    }

    #[test]
    fn imported_login_is_current_without_launch_and_removal_survives_restart() {
        let temp = home();
        let home = temp.path();
        let auth = home.join(".codex/auth.json");
        files::atomic(&auth, b"fixture").unwrap();
        let mut db = Store::open(home).unwrap();
        let task = probe(home, |dir, _| {
            assert!(dir.ends_with(".codex"));
            Ok(Some(profile()))
        });
        assert_eq!(task.finish(&mut db), Some(true));
        assert!(!db.needs_initial_import().unwrap());
        assert!(!db.import_default(&profile()).unwrap());
        let (rows, count) = db.list(&Query::default()).unwrap();
        assert_eq!(count, 1);
        let account = &rows[0];
        assert_eq!(account.slot, Some(Slot::Default));
        assert!(account.opened.is_none());
        assert_eq!(account.email, profile().email);
        let snapshot = Snapshot {
            current_slot: selection::current_login(home),
            ..Default::default()
        };
        assert!(snapshot.is_current(account));
        db.delete(&account.id, &SystemVault).unwrap();
        db.shutdown().unwrap();
        let db = Store::open(home).unwrap();
        assert!(!db.needs_initial_import().unwrap());
        assert_eq!(db.list(&Query::default()).unwrap().1, 0);
        db.shutdown().unwrap();
        service::cleanup(home).unwrap();
        assert!(Store::open(home).unwrap().needs_initial_import().unwrap());
        assert_eq!(fs::read(auth).unwrap(), b"fixture");
        assert!(!home.join(".codex-switch").exists());
    }

    #[test]
    fn signed_out_failed_or_stale_probe_leaves_import_retryable() {
        let temp = home();
        let home = temp.path();
        let mut db = Store::open(home).unwrap();
        let no_login = probe(home, |_, _| panic!("must not start CLI when signed out"));
        assert_eq!(no_login.finish(&mut db), Some(false));
        let auth = home.join(".codex/auth.json");
        files::atomic(&auth, b"fixture").unwrap();
        for result in [Err(Fault::Probe), Ok(None)] {
            let task = probe(home, move |_, _| result);
            assert_eq!(task.finish(&mut db), Some(false));
        }
        let stale = probe(home, |_, _| Ok(Some(profile())));
        files::atomic(&auth, b"new login").unwrap();
        assert_eq!(stale.finish(&mut db), Some(false));
        assert!(db.needs_initial_import().unwrap());
        assert_eq!(db.list(&Query::default()).unwrap().1, 0);
        let retry = probe(home, |_, _| Ok(Some(profile())));
        assert_eq!(retry.finish(&mut db), Some(true));
    }

    #[test]
    fn late_result_cannot_replace_manual_addition_or_undo_removal() {
        let temp = home();
        let home = temp.path();
        files::atomic(&home.join(".codex/auth.json"), b"fixture").unwrap();
        let mut db = Store::open(home).unwrap();
        let task = probe(home, |_, _| Ok(Some(profile())));
        let id = uuid::Uuid::new_v4();
        db.save_login(Slot::Private(id), &profile()).unwrap();
        assert_eq!(task.finish(&mut db), Some(false));
        assert_eq!(db.slots().unwrap(), vec![Slot::Private(id)]);
        db.delete(&id.to_string(), &SystemVault).unwrap();
        assert!(!db.needs_initial_import().unwrap());
    }

    #[test]
    fn foreground_work_can_cancel_an_unfinished_probe() {
        let temp = home();
        let home = temp.path();
        files::atomic(&home.join(".codex/auth.json"), b"fixture").unwrap();
        let mut db = Store::open(home).unwrap();
        let (tx, rx) = mpsc::channel();
        let (done, cancelled) = mpsc::channel();
        let task = InitialImport::start_with(home.to_owned(), Arc::new(|| {}), move |_, system| {
            tx.send(()).unwrap();
            done.send(system.cancelled.recv_timeout(Duration::from_secs(5)))
                .unwrap();
            Err(Fault::SwitchCancelled)
        })
        .unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(task.finish(&mut db), None);
        drop(task);
        assert_eq!(
            cancelled.recv().unwrap(),
            Err(crossbeam_channel::RecvTimeoutError::Disconnected)
        );
        assert!(db.needs_initial_import().unwrap());
    }
}
