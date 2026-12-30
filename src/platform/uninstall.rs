//! Locate only this running installation. A source build must never remove
//! another copy, even if a packaged install exists on the same machine.
use std::path::Path;

fn matches_app(root: &Path, identifier: &str, exe: &Path) -> bool {
    identifier == "io.github.bprag.CodexSwitch"
        && root.extension().is_some_and(|ext| ext == "app")
        && root.join("Contents/MacOS/codex-switch") == exe
}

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

pub fn start() -> Result<(), &'static str> {
    use objc2_foundation::{NSBundle, NSFileManager};

    check_bundle()?;
    crate::service::cleanup_for_uninstall().map_err(|error| error.message())?;
    let url = NSBundle::mainBundle().bundleURL();
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|_| "本地数据已清除，但应用未移到废纸篓。请退出后手动移除应用。")
}

#[cfg(test)]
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
