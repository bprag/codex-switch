//! Manual macOS integration test. The locally built fixture only opens synthetic
//! marker files in /private/tmp. No instance of the real client is launched.
use super::{Observation, Slot, mac};
use objc2_app_kit::NSRunningApplication;
use std::{fs, process::Command, thread, time::Duration};
use uuid::Uuid;

#[test]
#[ignore = "requires LaunchServices and a logged-in macOS session"]
fn workspace_launch_and_normal_quit_use_the_same_fixture_instance() {
    let temp = tempfile::Builder::new()
        .prefix("cs")
        .tempdir_in("/private/tmp")
        .unwrap();
    let home = temp.path();
    let slot = Slot::Private(Uuid::new_v4());
    let paths = mac::reserve_test_paths(home, slot).unwrap();
    for marker in paths.markers() {
        fs::create_dir_all(marker.parent().unwrap()).unwrap();
        fs::write(marker, b"test").unwrap();
    }
    let bundle = home.join("Fixture.app");
    let contents = bundle.join("Contents");
    fs::create_dir_all(contents.join("MacOS")).unwrap();
    let identifier = format!("local.codexswitch.fixture.{}", Uuid::new_v4().simple());
    fs::write(
        contents.join("Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>Fixture</string>
<key>CFBundleIdentifier</key><string>{identifier}</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><true/>
</dict></plist>"#
        ),
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .args(["--edition=2024", "tests/fixtures/profile_launch.rs", "-o"])
            .arg(contents.join("MacOS/Fixture"))
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(&bundle)
            .status()
            .unwrap()
            .success()
    );
    let trace = crate::perf::Trace::start();
    let _context = trace.enter();
    let (notified, signal) = std::sync::mpsc::channel();
    let wake = std::sync::Arc::new(move || {
        let _ = notified.send(());
    });
    let rx = mac::open_application(bundle.to_str().unwrap(), &paths, Some(wake), || true).unwrap();
    signal.recv_timeout(Duration::from_secs(10)).unwrap();
    let pid = rx.try_recv().unwrap().unwrap();
    trace.mark("receipt.received");
    for _ in 0..25 {
        if mac::identify_at(pid, &[slot], home) == Some(slot) {
            let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid).unwrap();
            assert_eq!(app.bundleIdentifier().unwrap().to_string(), identifier);
            let current = Observation {
                pid: Some(pid),
                started: Some(app.launchDate().unwrap().timeIntervalSince1970().to_bits()),
                ..Observation::default()
            };
            let stale = Observation {
                started: Some(0),
                ..current
            };
            assert_eq!(
                mac::quit_instance(&app, stale),
                Err(switch_core::Fault::DesktopChanged)
            );
            assert!(!app.isTerminated());
            mac::quit_instance(&app, current).unwrap();
            for _ in 0..30 {
                if NSRunningApplication::runningApplicationWithProcessIdentifier(pid).is_none()
                    || app.isTerminated()
                {
                    trace.mark("switch.done");
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            panic!("test app did not exit after a normal quit request");
        }
        thread::sleep(Duration::from_millis(100));
    }
    panic!("unable to match the launched test process to both marker groups");
}

#[test]
#[ignore = "requires the signed CLI and uses only disposable Codex homes"]
fn official_cli_accepts_file_login_and_rejects_ephemeral_backend() {
    let _context = crate::perf::Trace::start().enter();
    let _span = crate::perf::span("bench.cli_three");
    let diagnose_file_login =
        |path: &std::path::Path| super::selection::verify_login(path, &super::System::default());
    let dir = tempfile::tempdir_in("/private/tmp").unwrap();
    assert!(diagnose_file_login(dir.path()).unwrap().current.is_none());
    let config = dir.path().join("config.toml");
    fs::write(&config, "cli_auth_credentials_store = \"file\"\n").unwrap();
    let result = diagnose_file_login(dir.path()).unwrap();
    assert!(result.current.is_none());
    fs::write(&config, "cli_auth_credentials_store = \"ephemeral\"\n").unwrap();
    assert!(matches!(
        diagnose_file_login(dir.path()),
        Err(switch_core::Fault::LoginStorage)
    ));
}

/// Measure the native portion of a cross-profile switch with no account data.
/// No request to terminate or launch the real desktop is made.
#[test]
#[ignore = "requires the signed macOS application and CLI"]
fn disposable_switch_cost() {
    use super::{reuse, selection};
    use crate::perf::{Trace, timed};
    let temp = tempfile::tempdir_in("/private/tmp").unwrap();
    let home = temp.path();
    let private = Slot::Private(Uuid::new_v4());
    mac::reserve_test_paths(home, private).unwrap();
    let root = selection::login_home(home, Slot::Default).unwrap();
    for target in [private, Slot::Default, private] {
        let system = super::System::for_switch(crossbeam_channel::never());
        let trace = Trace::start();
        let _context = trace.enter();
        timed("bench.cross_profile", || {
            let before = timed("probe.preflight", || {
                mac::preflight_at(home, target, &system)
            })
            .unwrap();
            assert!(before.current.is_none());
            reuse::select(&system, home, target, || Ok(())).unwrap();
            assert_eq!(selection::login_home(home, target).unwrap(), root);
            let probe = || reuse::probe(&system, home, target).map(|d| d.current.is_none());
            mac::check_launch(|| {
                assert_eq!(timed("probe.shared", probe), Ok(true));
                Ok(())
            })
            .unwrap();
            assert_eq!(timed("probe.final", probe), Ok(true));
        });
        trace.mark("switch.done");
    }
}

#[test]
#[ignore = "requires the signed CLI and uses only disposable Codex homes"]
fn disposable_switch_rechecks_changed_storage() {
    use super::{System, reuse, selection};
    let temp = tempfile::tempdir_in("/private/tmp").unwrap();
    let home = temp.path();
    let slot = Slot::Private(Uuid::new_v4());
    mac::reserve_test_paths(home, slot).unwrap();
    let root = selection::login_home(home, Slot::Default).unwrap();
    let system = System::for_switch(crossbeam_channel::never());
    mac::preflight_at(home, slot, &system).unwrap();
    reuse::select(&system, home, slot, || Ok(())).unwrap();
    assert!(reuse::probe(&system, home, slot).unwrap().current.is_none());
    fs::write(
        root.join("config.toml"),
        "cli_auth_credentials_store = \"ephemeral\"\n",
    )
    .unwrap();
    assert!(matches!(
        reuse::probe(&system, home, slot),
        Err(switch_core::Fault::LoginStorage)
    ));
}
