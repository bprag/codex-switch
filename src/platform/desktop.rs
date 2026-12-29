//! Evidence from native desktop processes and the desktop policy adapter.
#[cfg(windows)]
use super::process::command;
#[cfg(windows)]
use std::process::Stdio;
use std::time::Instant;
use switch_core::{Desktop, Fault, Identity, Instance, Presence, Result, Work};

/// Process evidence only. None of these observations grants control of the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DesktopState {
    #[default]
    Checking,
    NotRunning,
    Starting,
    Running,
    Multiple,
    Unverified,
    Unavailable,
}

impl DesktopState {
    fn presence(self) -> Presence {
        match self {
            Self::Starting | Self::Running | Self::Multiple | Self::Unverified => Presence::Foreign,
            _ => Presence::Unknown,
        }
    }
}

#[cfg(target_os = "macos")]
pub fn desktop_state() -> DesktopState {
    inspect_application(|_| ()).0
}

#[cfg(target_os = "macos")]
pub(crate) fn inspect_application<T>(
    read: impl FnOnce(&objc2_app_kit::NSRunningApplication) -> T,
) -> (DesktopState, Option<T>) {
    let _span = crate::perf::span("os.inspect");
    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;
    use security_framework::os::macos::code_signing::{
        Flags, GuestAttributes, SecCode, SecRequirement,
    };

    objc2::rc::autoreleasepool(|_| {
        let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(
            &NSString::from_str("com.openai.codex"),
        );
        match apps.count() {
            0 => return (DesktopState::NotRunning, None),
            1 => (),
            _ => return (DesktopState::Multiple, None),
        }
        let app = apps.objectAtIndex(0);
        let pid = app.processIdentifier();
        if pid <= 0 || app.isTerminated() {
            return (DesktopState::Unavailable, None);
        }
        let Ok(requirement) = r#"anchor apple generic and identifier "com.openai.codex" and certificate leaf[subject.OU] = "2DC432GLL2""#.parse::<SecRequirement>() else {
            return (DesktopState::Unavailable, None);
        };
        let mut guest = GuestAttributes::new();
        guest.set_pid(pid);
        let signing = crate::perf::span("os.check_signature");
        let signed = SecCode::copy_guest_with_attribues(None, &guest, Flags::NONE)
            .and_then(|code| code.check_validity(Flags::NO_NETWORK_ACCESS, &requirement));
        drop(signing);
        if app.isTerminated() {
            (DesktopState::Unavailable, None)
        } else if signed.is_err()
            || app
                .bundleURL()
                .and_then(|url| url.path())
                .is_none_or(|s| s.to_string() != "/Applications/ChatGPT.app")
        {
            (DesktopState::Unverified, None)
        } else if !app.isFinishedLaunching() {
            (DesktopState::Starting, None)
        } else {
            let value = read(&app);
            if app.isTerminated() {
                (DesktopState::Unavailable, None)
            } else {
                (DesktopState::Running, Some(value))
            }
        }
    })
}

#[cfg(windows)]
pub fn desktop_state() -> DesktopState {
    let Ok(output) = command(r"C:\Windows\System32\tasklist.exe")
        .args(["/fo", "csv", "/nh"])
        .stdout(Stdio::piped())
        .output()
    else {
        return DesktopState::Unavailable;
    };
    if !output.status.success() || output.stdout.is_empty() {
        return DesktopState::Unavailable;
    }
    let candidate = String::from_utf8_lossy(&output.stdout).lines().any(|s| {
        let name = s.split(',').next().unwrap_or_default().trim_matches('"');
        name.eq_ignore_ascii_case("ChatGPT.exe") || name.eq_ignore_ascii_case("Codex.exe")
    });
    if candidate {
        DesktopState::Unverified
    } else {
        DesktopState::NotRunning
    }
}

pub struct Native;
impl Desktop for Native {
    type Permit = std::convert::Infallible;
    fn inspect(&mut self) -> Result<Presence> {
        Ok(desktop_state().presence())
    }
    fn preflight(&mut self, _: &Identity) -> Result<()> {
        Err(Fault::Unsupported)
    }
    fn retained(&mut self, _: &Identity) -> Result<()> {
        Err(Fault::Unsupported)
    }
    fn work(&mut self, _: &Instance) -> Work<Self::Permit> {
        Work::Unknown
    }
    fn quit_if_idle(&mut self, permit: Self::Permit, _: Instant) -> Result<()> {
        match permit {}
    }
    fn focus(&mut self, _: &Instance) -> Result<()> {
        Err(Fault::Unsupported)
    }
    fn launch_silent(&mut self, _: &Identity, _: Instant) -> Result<u64> {
        Err(Fault::Unsupported)
    }
    fn verify(&mut self, _: u64, _: Instant) -> Result<Instance> {
        Err(Fault::Unsupported)
    }
    fn authorize(&mut self, _: Option<&Identity>) -> Result<Identity> {
        Err(Fault::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn process_evidence_never_claims_account_ownership_or_idle() {
        for state in [
            DesktopState::Running,
            DesktopState::Starting,
            DesktopState::Multiple,
            DesktopState::Unverified,
        ] {
            assert!(matches!(state.presence(), Presence::Foreign));
        }
        for state in [
            DesktopState::Checking,
            DesktopState::NotRunning,
            DesktopState::Unavailable,
        ] {
            assert!(matches!(state.presence(), Presence::Unknown));
        }
    }
}
