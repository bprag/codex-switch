//! Exercise each platform's own decoder in the existing macOS / Windows CI jobs.
#[cfg(target_os = "macos")]
#[test]
fn macos_recognizes_all_ten_icon_representations() {
    use objc2_app_kit::NSBitmapImageRep;
    use objc2_foundation::NSData;

    let temp = tempfile::tempdir().unwrap();
    let set = temp.path().join("AppIcon.iconset");
    let status = std::process::Command::new("/usr/bin/iconutil")
        .args(["-c", "iconset", "assets/icons/macos/AppIcon.icns", "-o"])
        .arg(&set)
        .status()
        .unwrap();
    assert!(status.success());
    for pt in [16, 32, 128, 256, 512] {
        for (suffix, scale) in [("", 1), ("@2x", 2)] {
            let file = set.join(format!("icon_{pt}x{pt}{suffix}.png"));
            let data = NSData::with_bytes(&std::fs::read(file).unwrap());
            let rep = NSBitmapImageRep::imageRepWithData(&data).unwrap();
            assert_eq!(rep.pixelsWide(), pt * scale);
            assert_eq!(rep.pixelsHigh(), pt * scale);
            assert!(rep.hasAlpha());
        }
    }
}

#[cfg(windows)]
#[test]
fn windows_loads_app_and_tray_icons_from_the_built_exe() {
    use windows_sys::Win32::{
        Foundation::FreeLibrary,
        System::LibraryLoader::{LOAD_LIBRARY_AS_DATAFILE, LoadLibraryExW},
        UI::WindowsAndMessaging::{DestroyIcon, IMAGE_ICON, LoadImageW},
    };

    let path: Vec<_> = env!("CARGO_BIN_EXE_codex-switch")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: map only the resources, without executing the app. Release each private HICON.
    unsafe {
        let exe = LoadLibraryExW(
            path.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_AS_DATAFILE,
        );
        assert!(!exe.is_null());
        for id in 1..=3 {
            for size in [16, 20, 24, 32, 40, 48, 64] {
                let icon = LoadImageW(
                    exe,
                    std::ptr::without_provenance(id),
                    IMAGE_ICON,
                    size,
                    size,
                    0,
                );
                assert!(!icon.is_null(), "resource {id}, {size}px");
                DestroyIcon(icon);
            }
        }
        FreeLibrary(exe);
    }
}
