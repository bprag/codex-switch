use super::{
    Host, Observation, Receipt, System,
    paths::{Paths, matched},
    reuse, selection,
};
use crate::{
    model::{Slot, folder},
    platform::{self, DesktopState, Diagnostic},
};
use block2::RcBlock;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSString, NSURL};
use std::{
    fs,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt},
    },
    process::Stdio,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};
use switch_core::{Fault, Result};
use uuid::Uuid;

const APP: &str = "/Applications/ChatGPT.app";

pub(super) fn home() -> Result<PathBuf> {
    let path = PathBuf::from(std::env::var_os("HOME").ok_or(Fault::ProfileDirectory)?);
    if !path.is_absolute() {
        return Err(Fault::ProfileDirectory);
    }
    Ok(path)
}

pub(super) fn private_dir(path: &Path) -> Result<()> {
    let meta = path
        .symlink_metadata()
        .map_err(|_| Fault::ProfileDirectory)?;
    // SAFETY: geteuid takes no pointers and has no preconditions.
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(Fault::ProfileDirectory);
    }
    Ok(())
}

// Reserve the account’s private login and Electron directories before browser login.
pub(super) fn reserve(home: &Path, id: Uuid) -> Result<tempfile::TempDir> {
    use std::os::unix::fs::PermissionsExt;
    let root = home.join(".codex-switch");
    let create_dir = |p: &Path| {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(p)
            .map_err(|_| Fault::ProfileDirectory)
    };
    if !root.try_exists().map_err(|_| Fault::ProfileDirectory)? {
        create_dir(&root)?;
    }
    private_dir(&root)?;
    let dir = tempfile::Builder::new()
        .prefix(&folder(id))
        .rand_bytes(0)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(root)
        .map_err(|_| Fault::ProfileDirectory)?;
    create_dir(&dir.path().join("codex"))?;
    create_dir(&dir.path().join("data"))?;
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
    let paths = Paths::at(home, slot);
    paths.parameters()?;
    for path in [&paths.codex, &paths.desktop] {
        match path.symlink_metadata() {
            Ok(m) if m.is_dir() => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err(Fault::ProfileDirectory),
        }
    }
    if slot == Slot::Default {
        return Ok(paths);
    }
    private_dir(&home.join(".codex-switch"))?;
    for path in [
        paths.saved.parent().ok_or(Fault::ProfileDirectory)?,
        &paths.saved,
        &paths.desktop,
    ] {
        private_dir(path)?;
    }
    Ok(paths)
}

fn identify(pid: i32, slots: &[Slot]) -> Option<Slot> {
    let home = home().ok()?;
    let slot = identify_at(pid, slots, &home)?;
    if selection::active(&home).ok()? != slot {
        crate::perf::current().mark("storage.owner_mismatch");
        return None;
    }
    Some(slot)
}

pub(super) fn identify_at(pid: i32, slots: &[Slot], home: &Path) -> Option<Slot> {
    let _span = crate::perf::span("fs.identify");
    let mut candidates = Vec::new();
    for slot in
        std::iter::once(Slot::Default).chain(slots.iter().copied().filter(|s| *s != Slot::Default))
    {
        let Ok(paths) = paths(home, slot) else {
            continue;
        };
        for (index, path) in paths.markers().into_iter().enumerate() {
            if index < 2 && slot != Slot::Default {
                continue;
            }
            // An alias of a marker in another profile cannot establish ownership.
            if path.is_file() && path.canonicalize().ok().as_ref() == Some(&path) {
                candidates.push((path, slot, index < 2));
            }
        }
    }
    // A single family can never establish ownership. Avoid spawning lsof
    // until at least one real marker of each family exists.
    if !candidates.iter().any(|(_, _, catalog)| *catalog) {
        crate::perf::current().mark("storage.no_catalog_file");
        return None;
    }
    if !candidates.iter().any(|(_, _, catalog)| !*catalog) {
        crate::perf::current().mark("storage.no_desktop_file");
        return None;
    }
    let lsof = crate::perf::span("process.lsof_markers");
    let output = platform::command("/usr/sbin/lsof")
        .args(["-nP", "-a", "-p", &pid.to_string(), "-Fn0"])
        .args(candidates.iter().map(|(p, _, _)| p))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|_| crate::perf::current().mark("storage.lsof_failed"))
        .ok()?;
    drop(lsof);
    // macOS lsof returns 1 when *any* requested file isn't open. Other
    // profiles should be closed. Require positive matches from both groups.
    if !matches!(output.status.code(), Some(0 | 1)) || !output.stderr.is_empty() {
        crate::perf::current().mark("storage.lsof_failed");
        return None;
    }
    let names: std::collections::HashSet<_> = output
        .stdout
        .split(|c| *c == 0)
        .filter_map(|field| {
            field
                .strip_prefix(b"\n")
                .unwrap_or(field)
                .strip_prefix(b"n")
        })
        .collect();
    matched(
        candidates
            .iter()
            .filter(|(p, _, _)| names.contains(p.as_os_str().as_bytes()))
            .map(|(_, slot, catalog)| (*slot, *catalog)),
    )
}

fn started(app: &NSRunningApplication) -> Option<u64> {
    app.launchDate()
        .map(|d| d.timeIntervalSince1970().to_bits())
}

pub(super) fn configuration(
    paths: &Paths,
) -> Result<objc2::rc::Retained<NSWorkspaceOpenConfiguration>> {
    let (env, arg) = paths.parameters()?;
    let config = NSWorkspaceOpenConfiguration::configuration();
    config.setCreatesNewApplicationInstance(false);
    config.setActivates(true);
    let vars = NSDictionary::<NSString, NSString>::from_slices(
        &[
            &*NSString::from_str(env[0].0),
            &*NSString::from_str(env[1].0),
        ],
        &[
            &*NSString::from_str(env[0].1),
            &*NSString::from_str(env[1].1),
        ],
    );
    config.setEnvironment(&vars);
    config.setArguments(&NSArray::from_retained_slice(&[NSString::from_str(&arg)]));
    Ok(config)
}

fn observe(slots: Option<&[Slot]>) -> Observation {
    let (state, details) = platform::inspect_application(|app| {
        let pid = app.processIdentifier();
        (
            pid,
            started(app),
            slots.and_then(|slots| identify(pid, slots)),
        )
    });
    if let Some((pid, started, slot)) = details {
        Observation {
            state,
            slot,
            pid: Some(pid),
            started,
        }
    } else {
        Observation {
            state,
            ..Observation::default()
        }
    }
}

pub(super) fn preflight_at(home: &Path, slot: Slot, system: &System) -> Result<Diagnostic> {
    let current = selection::active(home)?;
    let shared = Paths::at(home, slot).codex;
    let target = selection::login_home(home, slot)?;
    if current == slot && target != shared {
        // An interrupted move left this login parked. Its preflight alone
        // does not establish that the shared store is compatible.
        return selection::verify_login(&target, system);
    }
    reuse::preflight(system, slot, &target, &shared, || {
        verify_pair(home, current, slot, &shared, &target, system)
    })
}

fn verify_pair(
    home: &Path,
    current: Slot,
    slot: Slot,
    shared: &Path,
    target: &Path,
    system: &System,
) -> Result<Diagnostic> {
    system.check()?;
    if current != slot {
        selection::login_home(home, current)?;
        if target == shared {
            return Err(Fault::LoginBusy);
        }
    }
    // Check both locations before spawning any CLI. The launcher still compares
    // the incoming identity against the database before requesting quit.
    let (live, incoming) = system.cli.as_ref().map_or((false, None), |cli| {
        system
            .usage_logins
            .pair(current, slot, shared, target, cli, || cli.unchanged())
    });
    system.check()?;
    if live {
        crate::perf::current().mark("probe.live_usage_reused");
    }
    if let Some(result) = incoming {
        crate::perf::current().mark("probe.incoming_usage_reused");
        if current != slot && !live {
            crate::perf::timed("probe.live", || selection::verify_login(shared, system))?;
        }
        return Ok(result);
    }
    if current == slot || live {
        return crate::perf::timed("probe.incoming", || selection::verify_login(target, system));
    }
    // Cold path: run both read-only CLI probes with separate SQLite roots.
    let verified = system.verified_cli()?;
    let cli = &verified;
    std::thread::scope(|scope| {
        let trace = crate::perf::current();
        let queued = crate::perf::span("wait.live_queue");
        let live = std::thread::Builder::new()
            .spawn_scoped(scope, move || {
                drop(queued);
                let _context = trace.enter();
                crate::perf::timed("probe.live", || selection::verify_with(shared, cli, system))
            })
            .map_err(|_| Fault::Probe)?;
        let incoming = crate::perf::timed("probe.incoming", || {
            selection::verify_with(target, cli, system)
        });
        crate::perf::timed("wait.live_join", || live.join()).map_err(|_| Fault::Probe)??;
        incoming
    })
}

// The signature does not depend on the selected identity. Do not open
// anything until both checks succeed and the live paths are checked again.
pub(super) fn check_launch(check_login: impl FnOnce() -> Result<()>) -> Result<()> {
    let _span = crate::perf::span("launch.checks");
    std::thread::scope(|scope| {
        let trace = crate::perf::current();
        let queued = crate::perf::span("wait.signing_queue");
        let signature = std::thread::Builder::new()
            .spawn_scoped(scope, move || {
                drop(queued);
                let _context = trace.enter();
                verify_app()
            })
            .map_err(|_| Fault::LaunchFailed)?;
        let login = check_login();
        let signed = crate::perf::timed("wait.signing_join", || signature.join());
        login?;
        signed.map_err(|_| Fault::LaunchFailed)?
    })
}

fn verify_app() -> Result<()> {
    let _signing = crate::perf::span("process.codesign_app");
    platform::verify_signature(APP, true, r#"anchor apple generic and identifier "com.openai.codex" and certificate leaf[subject.OU] = "2DC432GLL2""#)
        .map_err(|_| Fault::LaunchFailed)
}

impl Host for System {
    fn check_cancelled(&self) -> Result<()> {
        self.check()
    }
    fn inspect(&self, slots: &[Slot]) -> Observation {
        observe(Some(slots))
    }
    fn inspect_process(&self) -> Observation {
        observe(None)
    }
    fn prepare(&self, slot: Slot) -> Result<()> {
        let home = home()?;
        paths(&home, slot)?;
        selection::active(&home)?;
        Ok(())
    }
    fn preflight_login(&self, slot: Slot) -> Result<Diagnostic> {
        preflight_at(&home()?, slot, self)
    }
    fn select_login(&self, slot: Slot) -> Result<Slot> {
        reuse::select(self, &home()?, slot, || {
            if platform::desktop_state() != DesktopState::NotRunning {
                return Err(Fault::DesktopChanged);
            }
            Ok(())
        })
    }
    fn probe(&self, slot: Slot) -> Result<Diagnostic> {
        reuse::probe(self, &home()?, slot)
    }
    fn request_quit(&self, current: Observation) -> Result<()> {
        use objc2::Message;
        // Retain the verified instance, never look it up by name to send quit.
        let (state, app) = platform::inspect_application(|app| app.retain());
        match (state, app) {
            (DesktopState::NotRunning, _) => Ok(()),
            (_, Some(app)) => quit_instance(&app, current),
            _ => Err(Fault::DesktopChanged),
        }
    }
    fn launch(&self, target: Slot) -> Result<Receipt> {
        self.launch_after(target, None, || Ok(()))
    }
    fn launch_after(
        &self,
        target: Slot,
        wake: Option<super::Wake>,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<Receipt> {
        check_launch(check)?;
        self.check()?;
        let _span = crate::perf::span("os.launch");
        let home = home()?;
        let paths = paths(&home, target)?;
        if selection::active(&home)? != target
            || selection::login_home(&home, target)? != paths.codex
        {
            return Err(Fault::LoginStorage);
        }
        self.check()?;
        open_application(APP, &paths, wake, || {
            platform::desktop_state() == DesktopState::NotRunning
        })
    }
}

pub(super) fn quit_instance(app: &NSRunningApplication, current: Observation) -> Result<()> {
    if Some(app.processIdentifier()) != current.pid
        || current.started.is_none()
        || started(app) != current.started
    {
        return Err(Fault::DesktopChanged);
    }
    if app.isTerminated() || app.terminate() || app.isTerminated() {
        Ok(())
    } else {
        Err(Fault::QuitRejected)
    }
}

pub(super) fn open_application(
    app_path: &str,
    paths: &Paths,
    wake: Option<super::Wake>,
    can_start: impl FnOnce() -> bool,
) -> Result<Receipt> {
    objc2::rc::autoreleasepool(|_| {
        let config = configuration(paths)?;
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(app_path), true);
        let (tx, rx) = mpsc::channel();
        let trace = crate::perf::current();
        let callback = RcBlock::new(move |app: *mut NSRunningApplication, error: *mut NSError| {
            trace.mark("workspace.callback");
            // SAFETY: NSWorkspace supplies a live result during this callback.
            let pid = unsafe { app.as_ref() }.map(|a| a.processIdentifier());
            let delivered = tx.send(
                pid.filter(|p| *p > 0 && error.is_null())
                    .ok_or(Fault::LaunchFailed),
            );
            if delivered.is_ok()
                && let Some(wake) = &wake
            {
                let _context = trace.enter();
                wake();
            }
        });
        if !can_start() {
            return Err(Fault::DesktopChanged);
        }
        trace.mark("workspace.submit");
        NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
            &url,
            &config,
            Some(&callback),
        );
        Ok(rx)
    })
}
