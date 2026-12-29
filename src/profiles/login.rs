//! A login owns its child and disposable directory until the account commits.
use super::{Host, Slot, System};
use crate::store::Store;
use std::time::{Duration, Instant};
use switch_core::{Fault, Result};
#[cfg(target_os = "macos")]
use {super::mac, crate::platform, uuid::Uuid};

pub(crate) struct Login {
    child: std::process::Child,
    started: Instant,
    slot: Slot,
    directory: Option<tempfile::TempDir>,
}

impl Login {
    #[cfg(target_os = "macos")]
    pub(crate) fn start() -> Result<Self> {
        let mut cmd = platform::codex_command()?;
        let id = Uuid::new_v4();
        let slot = Slot::Private(id);
        let home = mac::home()?;
        let directory = mac::reserve(&home, id)?;
        let paths = mac::paths(&home, slot)?;
        let child = cmd
            .current_dir(&paths.saved)
            .env("CODEX_HOME", &paths.saved)
            .args(["login", "-c", r#"cli_auth_credentials_store="file""#])
            .spawn()
            .map_err(|_| Fault::LoginFailed)?;
        Ok(Self {
            child,
            started: Instant::now(),
            slot,
            directory: Some(directory),
        })
    }

    #[cfg(windows)]
    pub(crate) fn start() -> Result<Self> {
        Err(Fault::Unsupported)
    }

    pub(crate) fn poll(&mut self, db: &mut Store) -> Option<Result<()>> {
        match self.child.try_wait() {
            Ok(None) if self.started.elapsed() < Duration::from_secs(300) => None,
            Ok(Some(status)) if status.success() => Some(self.commit(db)),
            _ => Some(Err(Fault::LoginFailed)),
        }
    }

    fn commit(&mut self, db: &mut Store) -> Result<()> {
        // A separate Codex process must be able to restore the saved session.
        let profile = System::default()
            .probe(self.slot)?
            .current
            .ok_or(Fault::MissingIdentity)?;
        db.save_login(self.slot, &profile)?;
        if let Some(directory) = self.directory.take() {
            let _ = directory.keep();
        }
        Ok(())
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        // An uncommitted TempDir only contains this attempt's new profile.
    }
}
