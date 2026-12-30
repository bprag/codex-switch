//! Application paths, manager lock and child process construction.
use std::{
    env,
    path::PathBuf,
    process::{Command, Stdio},
};
use switch_core::{Fault, Result};

pub fn parent() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    let path =
        PathBuf::from(env::var_os("HOME").ok_or(Fault::Store)?).join("Library/Application Support");
    #[cfg(windows)]
    let path = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or(Fault::Store)?);
    if !path.is_absolute() {
        return Err(Fault::Store);
    }
    Ok(path)
}

// No network protocol, messages, or user-specific information. The exclusive
// loopback binding lives only for the lifetime of the manager (including cleanup).
#[cfg(target_os = "macos")]
pub fn exclusive() -> Result<std::net::UdpSocket> {
    std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 49738)).map_err(|_| Fault::InProgress)
}
#[cfg(windows)]
pub struct Lock(windows_sys::Win32::Foundation::HANDLE);
#[cfg(windows)]
impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: only a successful CreateMutexW constructs this unique owner.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}
#[cfg(windows)]
pub fn exclusive() -> Result<Lock> {
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
    };
    let name: Vec<_> = r"Global\CodexSwitch-0c6727a5"
        .encode_utf16()
        .chain([0])
        .collect();
    // No handle is inherited. An inaccessible or pre-existing object blocks startup.
    // SAFETY: name is a live NUL-terminated UTF-16 buffer. Null attributes
    // request the default security descriptor and a non-inheritable handle.
    let raw = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(Fault::InProgress);
    }
    let handle = Lock(raw);
    // SAFETY: reads this thread's last error before any other Win32 call.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Err(Fault::InProgress);
    }
    Ok(handle)
}

pub(crate) fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

pub(crate) fn codex_command() -> Result<Command> {
    Ok(VerifiedCli::check()?.command())
}

#[cfg(target_os = "macos")]
pub(crate) struct VerifiedCli(&'static str);

#[cfg(target_os = "macos")]
const CLI: &str =
    "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex";

#[cfg(target_os = "macos")]
#[derive(Default)]
pub(crate) struct SwitchCli(std::sync::OnceLock<Result<Option<super::bundle::Bundle>>>);

#[cfg(target_os = "macos")]
impl SwitchCli {
    /// This process-wide cache only holds the monitored CLI bundle. Login
    /// results stay with the worker and cannot outlive this watch.
    pub(crate) fn recent() -> std::sync::Arc<Self> {
        use std::{
            sync::{Arc, Mutex},
            time::{Duration, Instant},
        };
        static RECENT: Mutex<Option<(Instant, Arc<SwitchCli>)>> = Mutex::new(None);
        let Ok(mut recent) = RECENT.lock() else {
            return Arc::default();
        };
        if let Some((start, cli)) = recent.as_ref()
            && start.elapsed() < Duration::from_secs(300)
            && cli.unchanged()
        {
            return Arc::clone(cli);
        }
        let cli = Arc::default();
        *recent = Some((Instant::now(), Arc::clone(&cli)));
        cli
    }

    pub(crate) fn unchanged(&self) -> bool {
        matches!(self.0.get(), Some(Ok(Some(watch))) if watch.unchanged())
    }

    pub(crate) fn check(&self) -> Result<VerifiedCli> {
        let mut initial = false;
        let stamp = self
            .0
            .get_or_init(|| {
                initial = true;
                let root = std::path::Path::new(CLI)
                    .ancestors()
                    .nth(3)
                    .ok_or(Fault::Probe)?;
                let watch =
                    crate::perf::timed("fs.watch_cli", || super::bundle::Bundle::watch(root));
                VerifiedCli::check()?;
                Ok(watch)
            })
            .as_ref()
            .map_err(|error| *error)?;
        if initial {
            return Ok(VerifiedCli(CLI));
        }
        if let Some(watch) = stamp
            && crate::perf::timed("fs.check_cli", || watch.unchanged())
        {
            crate::perf::current().mark("cli.signature_reused");
            return Ok(VerifiedCli(CLI));
        }
        VerifiedCli::check()
    }
}

#[cfg(windows)]
pub(crate) struct VerifiedCli(PathBuf);

impl VerifiedCli {
    pub(crate) fn check() -> Result<Self> {
        #[cfg(windows)]
        return super::windows::installation().map(|app| Self(app.cli));
        #[cfg(target_os = "macos")]
        cli().map(Self)
    }

    pub(crate) fn command(&self) -> Command {
        clean_command(self.0.as_ref())
    }
}

pub(super) fn clean_command(program: &std::ffi::OsStr) -> Command {
    let mut cmd = command(program);
    for (key, _) in env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if name.starts_with("CODEX_") || name.starts_with("OPENAI_") {
            cmd.env_remove(key);
        }
    }
    cmd
}

#[cfg(target_os = "macos")]
fn cli() -> Result<&'static str> {
    let _span = crate::perf::span("process.codesign_cli");
    verify_signature(
        CLI,
        false,
        r#"anchor apple generic and identifier "codex" and certificate leaf[subject.OU] = "2DC432GLL2""#,
    )?;
    Ok(CLI)
}

// Each full validation uses a fresh static code object, system trust
// policy, strict checks and all slices.
#[cfg(target_os = "macos")]
pub(crate) fn verify_signature(path: &str, directory: bool, requirement: &str) -> Result<()> {
    use core_foundation::url::CFURL;
    use security_framework::os::macos::code_signing::{Flags, SecRequirement, SecStaticCode};
    let url = CFURL::from_path(path, directory).ok_or(Fault::Probe)?;
    let requirement = requirement
        .parse::<SecRequirement>()
        .map_err(|_| Fault::Probe)?;
    SecStaticCode::from_path(&url, Flags::NONE)
        .and_then(|code| {
            code.check_validity(
                Flags::STRICT_VALIDATE | Flags::CHECK_ALL_ARCHITECTURES,
                &requirement,
            )
        })
        .map_err(|_| Fault::Probe)
}
