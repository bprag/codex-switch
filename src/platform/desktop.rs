//! Evidence from native desktop processes.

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
    super::windows::inspect().state
}
