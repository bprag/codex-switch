//! Windows uses the same owner marker, file transaction and CLI checks as
//! macOS. Re-probe on every boundary without relying on a bundle watch.
use super::{
    Host, Observation, Receipt, Slot, System,
    paths::{Paths, matched},
    selection,
};
use crate::{
    model::{Usage, folder},
    platform::{self, DesktopState, Diagnostic, windows},
};
use std::{
    fs,
    io::ErrorKind,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::mpsc,
};
use switch_core::{Fault, Identity, Result};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::ERROR_SHARING_VIOLATION,
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        READ_CONTROL,
    },
};

pub(super) fn home() -> Result<PathBuf> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE").ok_or(Fault::ProfileDirectory)?);
    if !home.is_absolute() {
        return Err(Fault::ProfileDirectory);
    }
    plain_dir(&home)?;
    Ok(home)
}

pub(super) fn private_dir(path: &Path) -> Result<()> {
    plain_dir(path)?;
    let dir = fs::OpenOptions::new()
        .access_mode(READ_CONTROL)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .map_err(|_| Fault::ProfileDirectory)?;
    if !windows::private(&dir) {
        return Err(Fault::ProfileDirectory);
    }
    Ok(())
}

fn plain_dir(path: &Path) -> Result<()> {
    let m = path
        .symlink_metadata()
        .map_err(|_| Fault::ProfileDirectory)?;
    if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(Fault::ProfileDirectory);
    }
    Ok(())
}

pub(super) fn reserve(home: &Path, id: Uuid) -> Result<tempfile::TempDir> {
    let root = home.join(".codex-switch");
    match fs::create_dir(&root) {
        Ok(()) => (),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
        Err(_) => return Err(Fault::ProfileDirectory),
    }
    private_dir(&root)?;
    let dir = tempfile::Builder::new()
        .prefix(&folder(id))
        .rand_bytes(0)
        .tempdir_in(root)
        .map_err(|_| Fault::ProfileDirectory)?;
    for name in ["codex", "data"] {
        fs::create_dir(dir.path().join(name)).map_err(|_| Fault::ProfileDirectory)?;
    }
    Ok(dir)
}

#[cfg(test)]
pub(super) fn reserve_test_paths(home: &Path, slot: Slot) -> Result<Paths> {
    let Slot::Private(id) = slot else {
        return Err(Fault::ProfileDirectory);
    };
    let _ = reserve(home, id)?.keep();
    paths(home, slot)
}

pub(super) fn paths(home: &Path, slot: Slot) -> Result<Paths> {
    let p = Paths::at(home, slot);
    p.parameters()?;
    for path in [&p.codex, &home.join(".codex-switch")] {
        match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            _ => private_dir(path)?,
        }
    }
    if slot == Slot::Default {
        if p.saved.try_exists().map_err(|_| Fault::ProfileDirectory)? {
            private_dir(&p.saved)?;
        }
    } else {
        private_dir(p.saved.parent().ok_or(Fault::ProfileDirectory)?)?;
        private_dir(&p.saved)?;
        private_dir(&p.desktop)?;
    }
    Ok(p)
}

pub(crate) fn read_usage(
    slot: Slot,
    expected: Identity,
    cancelled: &super::Cancelled,
) -> Result<Usage> {
    let location = selection::usage_home(&home()?, slot)?;
    let cli = platform::VerifiedCli::check()?;
    platform::read_usage(&location, expected, &cli, cancelled).map(|(usage, _)| usage)
}

fn identify(process: Observation, slots: &[Slot]) -> Option<Slot> {
    let home = home().ok()?;
    let active = selection::active(&home).ok()?;
    let canonical_home = home.canonicalize().ok()?;
    let mut evidence = Vec::new();
    for slot in
        std::iter::once(Slot::Default).chain(slots.iter().copied().filter(|s| *s != Slot::Default))
    {
        let Ok(p) = paths(&home, slot) else { continue };
        for (idx, marker) in p.markers().into_iter().enumerate() {
            let catalog = idx < 2;
            if catalog && slot != Slot::Default {
                continue;
            }
            if !crate::files::regular(&marker).ok()?
                || marker.canonicalize().ok()?
                    != canonical_home.join(marker.strip_prefix(&home).ok()?)
            {
                continue;
            }
            // Skip unused profiles cheaply before asking Restart Manager for
            // positive evidence of the exact PID and process creation time.
            match fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&marker)
            {
                Ok(_) => continue,
                Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => (),
                Err(_) => return None,
            }
            if windows::owns_file(process, &marker)? {
                evidence.push((slot, catalog));
            }
        }
    }
    matched(evidence).filter(|slot| *slot == active)
}

impl Host for System {
    fn check_cancelled(&self) -> Result<()> {
        self.check()
    }
    fn inspect_process(&self) -> Observation {
        windows::inspect()
    }
    fn inspect(&self, slots: &[Slot]) -> Observation {
        let mut obs = self.inspect_process();
        if obs.state == DesktopState::Running {
            obs.slot = identify(obs, slots);
        }
        obs
    }
    fn prepare(&self, slot: Slot) -> Result<()> {
        let home = home()?;
        paths(&home, slot)?;
        selection::active(&home)?;
        windows::installation().map(|_| ())
    }
    fn preflight_login(&self, slot: Slot) -> Result<Diagnostic> {
        let home = home()?;
        let current = selection::active(&home)?;
        let target = selection::login_home(&home, slot)?;
        if current != slot {
            selection::login_home(&home, current)?;
            selection::verify_login(&Paths::at(&home, current).codex, self)?;
        }
        selection::verify_login(&target, self)
    }
    fn probe(&self, slot: Slot) -> Result<Diagnostic> {
        let home = home()?;
        let location = selection::login_home(&home, slot)?;
        if self.switching && location != Paths::at(&home, slot).codex {
            return Err(Fault::LoginStorage);
        }
        selection::verify_login(&location, self)
    }
    fn select_login(&self, slot: Slot) -> Result<Slot> {
        selection::select(&home()?, slot, || {
            if platform::desktop_state() != DesktopState::NotRunning {
                return Err(Fault::DesktopChanged);
            }
            Ok(())
        })
    }
    fn request_quit(&self, current: Observation) -> Result<()> {
        windows::request_quit(current)
    }
    fn launch(&self, slot: Slot) -> Result<Receipt> {
        let home = home()?;
        let paths = paths(&home, slot)?;
        if selection::active(&home)? != slot || selection::login_home(&home, slot)? != paths.codex {
            return Err(Fault::LoginStorage);
        }
        let app = windows::installation().map_err(|_| Fault::LaunchFailed)?;
        let (env, arg) = paths.parameters()?;
        let mut command = platform::windows::desktop_command(&app);
        command.envs(env).arg(arg);
        if platform::desktop_state() != DesktopState::NotRunning {
            return Err(Fault::DesktopChanged);
        }
        self.check()?;
        let child = command.spawn().map_err(|_| Fault::LaunchFailed)?;
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(i32::try_from(child.id()).map_err(|_| Fault::LaunchFailed));
        Ok(rx)
    }
}
