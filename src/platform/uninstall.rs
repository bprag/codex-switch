//! Locate only this running installation. A source build must never remove
//! another copy, even if a packaged install exists on the same machine.
use std::path::Path;

#[cfg(target_os = "macos")]
fn matches_app(root: &Path, identifier: &str, exe: &Path) -> bool {
    identifier == "io.github.bprag.CodexSwitch"
        && root.extension().is_some_and(|ext| ext == "app")
        && root.join("Contents/MacOS/codex-switch") == exe
}

#[cfg(target_os = "macos")]
pub fn check_bundle() -> Result<(), &'static str> {
    use objc2_foundation::{NSBundle, NSFileManager};

    let bundle = NSBundle::mainBundle();
    let url = bundle.bundleURL();
    let verified = url
        .to_file_path()
        .zip(bundle.bundleIdentifier())
        .zip(std::env::current_exe().ok())
        .is_some_and(|((root, id), exe)| {
            matches_app(&root, &id.to_string(), &exe) && !root.is_symlink()
        });
    if !verified {
        return Err("无法确认当前应用包。请从已安装的 Codex Switch.app 中卸载。");
    }
    if !NSFileManager::defaultManager().isDeletableFileAtPath(&bundle.bundlePath()) {
        return Err("无法移除应用，请检查安装位置和写入权限。尚未删除数据。");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn start() -> Result<(), &'static str> {
    use objc2_foundation::{NSBundle, NSFileManager};

    check_bundle()?;
    crate::service::cleanup_for_uninstall().map_err(|error| error.message())?;
    let url = NSBundle::mainBundle().bundleURL();
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|_| "本地数据已清除，但应用未移到废纸篓。请退出后手动移除应用。")
}

#[cfg(windows)]
fn installer(parent: &Path) -> Option<std::process::Command> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows_sys::Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS},
        System::{
            ApplicationInstallationAndServicing::MsiEnumRelatedProductsW,
            SystemInformation::GetSystemDirectoryW,
        },
    };

    let installed = parent.join(r"Programs\Codex Switch\codex-switch.exe");
    if installed.canonicalize().ok()? != std::env::current_exe().ok()?.canonicalize().ok()? {
        return None;
    }
    // WiX generates the ProductCode for each release. Only accept one match
    // for the UpgradeCode in packaging/windows.wxs.
    let upgrade = windows_sys::w!("{58A5948E-962B-45C8-8703-C553FD45F1FB}");
    let mut product = [0u16; 39];
    let mut other = [0u16; 39];
    // SAFETY: the upgrade code is NUL-terminated and both output buffers
    // hold an entire braced GUID plus its terminator.
    unsafe {
        if MsiEnumRelatedProductsW(upgrade, 0, 0, product.as_mut_ptr()) != ERROR_SUCCESS
            || MsiEnumRelatedProductsW(upgrade, 0, 1, other.as_mut_ptr()) != ERROR_NO_MORE_ITEMS
        {
            return None;
        }
    }
    let mut system = [0u16; 260];
    // SAFETY: the size is the capacity of this writable UTF-16 buffer.
    let len = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    if len == 0 || len >= system.len() {
        return None;
    }
    let dir = PathBuf::from(OsString::from_wide(&system[..len]));
    let mut cmd = super::process::command(dir.join("msiexec.exe"));
    cmd.current_dir(dir)
        .arg("/x")
        .arg(OsString::from_wide(&product[..38]));
    Some(cmd)
}

#[cfg(windows)]
pub fn start() -> Result<(), &'static str> {
    // Keep the standard Installer UI. The MSI owns removal and runs the
    // existing manager-data cleanup only on commit, never on cancellation.
    super::parent()
        .ok()
        .and_then(|parent| installer(&parent))
        .ok_or("无法确认当前 MSI 安装。请在 Windows 设置的「已安装的应用」中检查 Codex Switch。")?
        .spawn()
        .map(|_| ())
        .map_err(|_| "无法启动 Windows Installer，请在「已安装的应用」中卸载。")
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn only_the_running_manager_bundle_matches() {
    let id = "io.github.bprag.CodexSwitch";
    assert!(include_str!("../../packaging/Info.plist").contains(id));
    let app = Path::new("/Applications/Codex Switch.app");
    let exe = app.join("Contents/MacOS/codex-switch");
    assert!(matches_app(app, id, &exe));
    assert!(!matches_app(app, "other", &exe));
    assert!(!matches_app(
        app,
        id,
        Path::new("/target/debug/codex-switch")
    ));
    assert!(!matches_app(Path::new("/Applications"), id, &exe));
    assert!(!matches_app(Path::new("/Other.app"), id, &exe));
}

#[cfg(all(test, windows))]
#[test]
fn another_installed_copy_cannot_be_uninstalled_from_a_source_build() {
    let parent = tempfile::tempdir().unwrap();
    let installed = parent
        .path()
        .join(r"Programs\Codex Switch\codex-switch.exe");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    std::fs::write(installed, b"fixture").unwrap();
    assert!(installer(parent.path()).is_none());
}
