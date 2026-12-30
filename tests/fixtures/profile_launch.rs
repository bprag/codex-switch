//! Standalone test executable launched via NSWorkspace in a disposable bundle.
use std::{
    env,
    ffi::{CString, c_char, c_int},
    fs::File,
    path::PathBuf,
    process, ptr, thread,
    time::Duration,
};

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    fn NSApplicationMain(argc: c_int, argv: *const *const c_char) -> c_int;
}

fn main() {
    let home = PathBuf::from(env::var_os("CODEX_HOME").unwrap());
    let desktop = PathBuf::from(env::var_os("CODEX_ELECTRON_USER_DATA_PATH").unwrap());
    for dir in [&home, &desktop] {
        assert!(dir.canonicalize().unwrap().starts_with("/private/tmp"));
    }
    assert!(home.ends_with(".codex"));
    assert!(desktop.ends_with("data"));
    assert!(!desktop.starts_with(&home));
    let flag = format!("--user-data-dir={}", desktop.display());
    assert!(env::args().any(|s| s == flag));
    let db = home.join("sqlite/codex.db");
    let _catalog = File::open(&db).unwrap();
    let _lock = File::open(desktop.join("Default/Session Storage/LOCK")).unwrap();
    thread::spawn(move || {
        for _ in 0..100 {
            if !db.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        process::exit(0);
    });
    // LaunchServices waits for AppKit's launch notification before returning the PID.
    let exe = CString::new(env::args().next().unwrap()).unwrap();
    let argv = [exe.as_ptr(), ptr::null()];
    // SAFETY: called on the main thread with a live, null-terminated argv.
    unsafe {
        NSApplicationMain(1, argv.as_ptr());
    }
}
