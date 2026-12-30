//! The official file backend uses CODEX_HOME/auth.json. Move only the selected
//! login, without reading, copying or rewriting its contents. All other data
//! stays in place. The owner marker is independent of the manager database so
//! removing a row cannot turn a private login into the original default login.
use super::{Slot, native};
use crate::files;
#[cfg(unix)]
use std::{
    ffi::CString,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    process::Stdio,
};
use std::{
    fs::{self, File, OpenOptions},
    io::ErrorKind,
    path::{Path, PathBuf},
};
use switch_core::{Fault, Result};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::ensure_closed;
#[cfg(windows)]
use windows::{ensure_dir, lock, present, relocate};

const AUTH: &str = "auth.json";
pub(super) const OWNER: &str = "active-login";

#[cfg(unix)]
fn ensure_dir(path: &Path, private: bool) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => (),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
        Err(_) => return Err(Fault::LoginStorage),
    }
    let meta = path.symlink_metadata().map_err(|_| Fault::LoginStorage)?;
    // SAFETY: geteuid takes no arguments.
    if !meta.is_dir()
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.mode() & (if private { 0o077 } else { 0o022 }) != 0
    {
        return Err(Fault::LoginStorage);
    }
    Ok(())
}

#[cfg(unix)]
fn present(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        // SAFETY: geteuid takes no arguments.
        Ok(m)
            if m.is_file()
                && m.nlink() == 1
                && m.uid() == unsafe { libc::geteuid() }
                && m.mode() & 0o077 == 0 =>
        {
            Ok(true)
        }
        _ => Err(Fault::LoginStorage),
    }
}

pub(super) fn active(home: &Path) -> Result<Slot> {
    let _span = crate::perf::span("fs.read_owner");
    let root = home.join(".codex-switch");
    match root.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Slot::Default),
        _ => native::private_dir(&root)?,
    }
    let marker = root.join(OWNER);
    if !present(&marker)? {
        return Ok(Slot::Default);
    }
    let key = fs::read_to_string(marker).map_err(|_| Fault::LoginStorage)?;
    Slot::parse(&key).map_err(|_| Fault::LoginStorage)
}

/// Read-only list hint. An owner marker can outlive a logout or be written
/// before the incoming file arrives. Never create directories or run the CLI.
pub(super) fn current_login(home: &Path) -> Option<Slot> {
    let slot = active(home).ok()?;
    let paths = native::paths(home, slot).ok()?;
    (present(&paths.codex.join(AUTH)).ok()? && !present(&paths.saved.join(AUTH)).ok()?)
        .then_some(slot)
}

/// Background reads must never prepare directories or move a parked login.
pub(super) fn usage_home(home: &Path, slot: Slot) -> Result<PathBuf> {
    let paths = native::paths(home, slot)?;
    let current = active(home)? == slot;
    if paths.saved.try_exists().map_err(|_| Fault::LoginStorage)? {
        native::private_dir(&paths.saved)?;
    }
    let parked = present(&paths.saved.join(AUTH))?;
    if current && present(&paths.codex.join(AUTH))? {
        if parked {
            return Err(Fault::LoginStorage);
        }
        Ok(paths.codex)
    } else if parked {
        Ok(paths.saved)
    } else {
        Err(Fault::LoginNotFound)
    }
}

fn prepare(home: &Path, slot: Slot) -> Result<super::paths::Paths> {
    let paths = native::paths(home, slot)?;
    ensure_dir(&paths.codex, false)?;
    ensure_dir(&home.join(".codex-switch"), true)?;
    ensure_dir(&paths.saved, true)?;
    Ok(paths)
}

pub(super) fn verify_login(
    dir: &Path,
    system: &super::System,
) -> Result<crate::platform::Diagnostic> {
    system.check()?;
    verify_with(dir, &system.verified_cli()?, system)
}

pub(super) fn verify_with(
    dir: &Path,
    cli: &crate::platform::VerifiedCli,
    system: &super::System,
) -> Result<crate::platform::Diagnostic> {
    system.check()?;
    let file = dir.join(AUTH);
    present(&file)?;
    let diagnostic = crate::platform::diagnose_file_login(dir, cli, &system.cancelled)?;
    if diagnostic.current.is_some() && !present(&file)? {
        return Err(Fault::LoginStorage);
    }
    Ok(diagnostic)
}

pub(super) fn login_home(home: &Path, slot: Slot) -> Result<PathBuf> {
    let paths = prepare(home, slot)?;
    let stored = present(&paths.saved.join(AUTH))?;
    if active(home)? == slot {
        let live = present(&paths.codex.join(AUTH))?;
        if live && stored {
            return Err(Fault::LoginStorage);
        }
        if !stored {
            return Ok(paths.codex);
        }
    }
    Ok(paths.saved)
}

#[cfg(unix)]
fn lock(path: &Path) -> Result<File> {
    let _span = crate::perf::span("fs.lock_file");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| Fault::LoginStorage)?;
    let m = file.metadata().map_err(|_| Fault::LoginStorage)?;
    // SAFETY: geteuid takes no arguments.
    if !m.is_file() || m.nlink() != 1 || m.uid() != unsafe { libc::geteuid() } {
        return Err(Fault::LoginStorage);
    }
    crate::perf::timed("wait.try_lock", || file.try_lock()).map_err(|_| Fault::LoginBusy)?;
    Ok(file)
}

#[cfg(unix)]
pub(super) fn ensure_closed(paths: &[PathBuf]) -> Result<()> {
    let _span = crate::perf::span("process.lsof_closed");
    let output = crate::platform::command("/usr/sbin/lsof")
        .args(["-nP", "-Fp"])
        .args(paths)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|_| Fault::LoginBusy)?;
    if output.status.code() != Some(1) || !output.stdout.is_empty() || !output.stderr.is_empty() {
        return Err(Fault::LoginBusy);
    }
    Ok(())
}

#[cfg(unix)]
fn relocate(from: &Path, to: &Path) -> Result<()> {
    let _span = crate::perf::span("fs.rename_sync");
    let name = |dir: &Path| {
        CString::new(dir.join(AUTH).as_os_str().as_bytes()).map_err(|_| Fault::LoginStorage)
    };
    let (src, dst) = (name(from)?, name(to)?);
    // SAFETY: both strings are live, NUL-terminated paths. RENAME_EXCL forbids
    // replacing even a file created between our metadata check and this call.
    if unsafe { libc::renamex_np(src.as_ptr(), dst.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(Fault::LoginStorage);
    }
    files::sync_dir(to)?;
    files::sync_dir(from)
}

pub(super) fn select(
    home: &Path,
    target: Slot,
    stopped: impl FnOnce() -> Result<()>,
) -> Result<Slot> {
    let _span = crate::perf::span("fs.select");
    let previous = active(home)?;
    let from = prepare(home, previous)?;
    let to = prepare(home, target)?;
    let shared = &from.codex;
    if previous == target && login_home(home, target)? == *shared {
        return Ok(previous);
    }
    let mut locks = Vec::new();
    let mut dirs = vec![shared, &from.saved];
    if previous != target {
        dirs.push(&to.saved);
    }
    for dir in &dirs {
        for name in ["auth.lock", "auth.json.lock"] {
            locks.push(lock(&dir.join(name))?);
        }
    }
    if active(home)? != previous {
        return Err(Fault::LoginBusy);
    }
    let live = present(&shared.join(AUTH))?;
    let parked = present(&from.saved.join(AUTH))?;
    let incoming = present(&to.saved.join(AUTH))?;
    if live && parked {
        return Err(Fault::LoginStorage);
    }
    let mut in_use = Vec::new();
    for dir in dirs {
        for name in [
            AUTH,
            "state_5.sqlite",
            "sqlite/codex.db",
            ".codex-global-state.sqlite",
        ] {
            let path = dir.join(name);
            if files::regular(&path)? {
                in_use.push(path);
            }
        }
    }
    if !in_use.is_empty() {
        ensure_closed(&in_use)?;
    }
    stopped()?;
    let marker = home.join(".codex-switch").join(OWNER);
    // Between the two moves the live path is empty. The marker always names
    // the only slot that can own a live file. An interrupted empty interval
    // can be resumed on an explicit open without overwriting either copy.
    let change = || {
        if live {
            relocate(shared, &from.saved)?;
        }
        crate::perf::timed("fs.write_owner", || {
            files::atomic(&marker, target.key().as_bytes())
        })?;
        if incoming {
            relocate(&to.saved, shared)?;
        }
        Ok(())
    };
    if let Err(e) = change() {
        if !present(&shared.join(AUTH))? {
            files::atomic(&marker, previous.key().as_bytes())?;
            if present(&from.saved.join(AUTH))? {
                relocate(&from.saved, shared)?;
            }
        }
        return Err(e);
    }
    Ok(previous)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    use uuid::Uuid;

    fn temp_home() -> tempfile::TempDir {
        #[cfg(unix)]
        return tempfile::tempdir_in("/private/tmp").unwrap();
        #[cfg(windows)]
        return tempfile::tempdir().unwrap();
    }

    fn private(home: &Path, value: &[u8]) -> Slot {
        let slot = Slot::Private(Uuid::new_v4());
        let paths = native::reserve_test_paths(home, slot).unwrap();
        files::atomic(&paths.saved.join(AUTH), value).unwrap();
        files::atomic(&paths.desktop.join("Cookies"), value).unwrap();
        slot
    }

    fn round_trip_step(home: &Path, previous: Slot, target: Slot) -> Result<Slot> {
        // macOS lsof can catch a transient reader of the test catalog.
        // Only retry a busy preflight, never a move or a changed owner.
        #[cfg(target_os = "macos")]
        for delay_ms in [50, 100, 200] {
            match select(home, target, || Ok(())) {
                Err(Fault::LoginBusy) => {
                    assert_eq!(current_login(home), Some(previous));
                    std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                }
                result => return result,
            }
        }
        assert_eq!(current_login(home), Some(previous));
        select(home, target, || Ok(()))
    }

    #[test]
    fn usage_reads_only_existing_unambiguous_login_locations() {
        let tmp = temp_home();
        let home = tmp.path();
        let a = Slot::Default;
        assert_eq!(usage_home(home, a), Err(Fault::LoginNotFound));
        assert!(!home.join(".codex-switch").exists());
        assert!(!home.join(".codex").exists());
        let root = login_home(home, a).unwrap();
        files::atomic(&root.join(AUTH), b"A").unwrap();
        let b = private(home, b"B");
        let parked = native::paths(home, b).unwrap().saved;
        assert_eq!(usage_home(home, a).unwrap(), root);
        assert_eq!(usage_home(home, b).unwrap(), parked);
        assert_eq!(active(home), Ok(a));
        select(home, b, || Ok(())).unwrap();
        assert_eq!(usage_home(home, b).unwrap(), root);
        assert_eq!(
            usage_home(home, a).unwrap(),
            native::paths(home, a).unwrap().saved
        );
        files::atomic(&parked.join(AUTH), b"unknown").unwrap();
        assert_eq!(usage_home(home, b), Err(Fault::LoginStorage));
        assert_eq!(fs::read(root.join(AUTH)).unwrap(), b"B");
    }

    #[test]
    fn round_trip_preserves_default_and_refreshed_logins_and_keeps_desktop_data_private() {
        let _context = crate::perf::Trace::start().enter();
        let tmp = temp_home();
        let home = tmp.path();
        let a = Slot::Default;
        let root = login_home(home, a).unwrap();
        let b = private(home, b"B");
        let c = private(home, b"C");
        let original = root.join(AUTH);
        files::atomic(&original, b"A").unwrap();
        files::atomic(&root.join("config.toml"), b"shared").unwrap();
        files::atomic(&root.join("state_5.sqlite"), b"catalog").unwrap();
        #[cfg(unix)]
        let inode = original.metadata().unwrap().ino();
        for (previous, slot, value) in [(a, b, "B"), (b, c, "C"), (c, b, "B-new"), (b, a, "A")] {
            assert_eq!(round_trip_step(home, previous, slot), Ok(previous));
            assert_eq!(active(home), Ok(slot));
            assert_eq!(current_login(home), Some(slot));
            assert_eq!(login_home(home, slot).unwrap(), root);
            assert_eq!(fs::read_to_string(&original).unwrap(), value);
            assert_eq!(
                fs::read_to_string(root.join("config.toml")).unwrap(),
                "shared"
            );
            assert_eq!(
                fs::read_to_string(root.join("state_5.sqlite")).unwrap(),
                "catalog"
            );
            if value == "B" {
                files::atomic(&original, b"B-new").unwrap();
            }
        }
        #[cfg(unix)]
        assert_eq!(original.metadata().unwrap().ino(), inode);
        for (slot, cookie, saved) in [(b, "B", "B-new"), (c, "C", "C")] {
            let p = native::paths(home, slot).unwrap();
            assert_eq!(p.codex, root);
            assert_eq!(
                fs::read_to_string(p.desktop.join("Cookies")).unwrap(),
                cookie
            );
            assert_eq!(fs::read_to_string(p.saved.join(AUTH)).unwrap(), saved);
            assert!(!p.saved.join("state_5.sqlite").exists());
        }
    }

    #[test]
    fn empty_default_and_interrupted_moves_are_recoverable_on_explicit_selection() {
        let tmp = temp_home();
        let home = tmp.path();
        let a = Slot::Default;
        let b = private(home, b"B");
        let root = login_home(home, a).unwrap();
        select(home, b, || Ok(())).unwrap();
        let parked = native::paths(home, b).unwrap().saved;
        relocate(&root, &parked).unwrap();
        assert_eq!(current_login(home), None);
        assert_eq!(login_home(home, b).unwrap(), parked);
        select(home, b, || Ok(())).unwrap();
        assert_eq!(fs::read(root.join(AUTH)).unwrap(), b"B");
        select(home, a, || Ok(())).unwrap();
        assert_eq!(current_login(home), None);
        assert!(!root.join(AUTH).exists());
        assert_eq!(fs::read(parked.join(AUTH)).unwrap(), b"B");
    }

    #[test]
    fn late_destination_collision_preserves_both_logins_and_owner() {
        let tmp = temp_home();
        let home = tmp.path();
        let b = private(home, b"B");
        let p = prepare(home, Slot::Default).unwrap();
        files::atomic(&p.codex.join(AUTH), b"A").unwrap();
        let result = select(home, b, || files::atomic(&p.saved.join(AUTH), b"racing"));
        assert_eq!(result, Err(Fault::LoginStorage));
        assert_eq!(active(home), Ok(Slot::Default));
        assert_eq!(fs::read(p.codex.join(AUTH)).unwrap(), b"A");
        assert_eq!(fs::read(p.saved.join(AUTH)).unwrap(), b"racing");
        let incoming = native::paths(home, b).unwrap();
        assert_eq!(fs::read(incoming.saved.join(AUTH)).unwrap(), b"B");
    }

    #[test]
    fn busy_redirected_or_conflicting_login_is_never_overwritten() {
        let tmp = temp_home();
        let home = tmp.path();
        let a = Slot::Default;
        let b = private(home, b"B");
        let paths = prepare(home, a).unwrap();
        let live = paths.codex.join(AUTH);
        let stored = paths.saved.join(AUTH);
        files::atomic(&live, b"A").unwrap();
        let guard = lock(&paths.codex.join("auth.lock")).unwrap();
        assert_eq!(select(home, b, || Ok(())), Err(Fault::LoginBusy));
        drop(guard);
        let open = File::open(&live).unwrap();
        assert_eq!(select(home, b, || Ok(())), Err(Fault::LoginBusy));
        drop(open);
        assert_eq!(
            select(home, b, || Err(Fault::DesktopChanged)),
            Err(Fault::DesktopChanged)
        );
        #[cfg(unix)]
        symlink(&live, &stored).unwrap();
        #[cfg(windows)]
        fs::hard_link(&live, &stored).unwrap();
        assert_eq!(select(home, b, || Ok(())), Err(Fault::LoginStorage));
        fs::remove_file(&stored).unwrap();
        files::atomic(&stored, b"other").unwrap();
        assert_eq!(current_login(home), None);
        assert_eq!(select(home, b, || Ok(())), Err(Fault::LoginStorage));
        assert_eq!(active(home), Ok(a));
        assert_eq!(fs::read(live).unwrap(), b"A");
        assert_eq!(fs::read(stored).unwrap(), b"other");
    }
}
