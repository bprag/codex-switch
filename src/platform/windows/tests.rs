use super::*;

#[test]
fn only_one_desktop_and_a_separate_bundled_cli_are_accepted() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let app = root.join("app");
    assert_eq!(
        layout(Path::new(".")).err(),
        Some(Fault::CodexPackageInvalid)
    );
    std::fs::create_dir_all(app.join("resources")).unwrap();
    assert_eq!(layout(root).err(), Some(Fault::CodexDesktopInvalid));
    std::fs::write(app.join("Codex.exe"), []).unwrap();
    assert_eq!(layout(root).err(), Some(Fault::CodexCliMissing));
    let cli = app.join("resources/codex.exe");
    std::fs::write(&cli, []).unwrap();
    let installed = layout(root).unwrap();
    assert_eq!(installed.cli, cli);
    assert!(known_cli(&installed, &app.join(r"resources\CODEX.EXE")));
    assert!(!known_cli(&installed, &installed.desktop));
    std::fs::write(app.join("ChatGPT.exe"), []).unwrap();
    assert_eq!(layout(root).err(), Some(Fault::CodexDesktopInvalid));
    std::fs::remove_file(app.join("Codex.exe")).unwrap();
    assert_eq!(layout(root).unwrap().desktop, app.join("ChatGPT.exe"));
}

fn process(pid: u32) -> Process {
    Process::open(&PROCESSENTRY32W {
        th32ProcessID: pid,
        ..Default::default()
    })
    .unwrap()
}

#[test]
fn main_process_requires_a_single_tree_and_checks_parent_creation_time() {
    let root = || process(std::process::id());
    let child = || Process {
        parent: std::process::id(),
        pid: 99,
        ..root()
    };
    assert_eq!(main_process(vec![]).err(), Some(DesktopState::NotRunning));
    let app = main_process(vec![child(), root()]).unwrap();
    assert_eq!(app.pid, std::process::id());
    let mut unrelated = child();
    unrelated.started -= 1;
    assert_eq!(
        main_process(vec![root(), unrelated]).err(),
        Some(DesktopState::Multiple)
    );
}

#[test]
fn only_the_same_process_gets_a_close_request() {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW,
            RegisterClassW, UnregisterClassW, WNDCLASSW,
        },
    };
    let process = process(std::process::id());
    let current = process.observation();
    let stale = Observation {
        started: Some(0),
        ..current
    };
    let class = windows_sys::w!("Chrome_WidgetWin_1");
    // SAFETY: create and destroy a hidden fixture on this thread. Filter by
    // our own process and window. No real desktop is touched.
    unsafe {
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            hInstance: instance,
            lpszClassName: class,
            lpfnWndProc: Some(DefWindowProcW),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&wc), 0);
        let hwnd = CreateWindowExW(
            0,
            class,
            null(),
            0,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        assert!(!hwnd.is_null());
        let mut msg = MSG::default();
        assert_eq!(close_windows(&process, stale), Err(Fault::DesktopChanged));
        assert_eq!(
            PeekMessageW(&mut msg, hwnd, WM_CLOSE, WM_CLOSE, PM_REMOVE),
            0
        );
        close_windows(&process, current).unwrap();
        assert_ne!(
            PeekMessageW(&mut msg, hwnd, WM_CLOSE, WM_CLOSE, PM_REMOVE),
            0
        );
        DestroyWindow(hwnd);
        UnregisterClassW(class, instance);
    }
}

#[test]
fn restart_manager_matches_the_file_owner_and_creation_time() {
    use std::{
        io::{BufRead, BufReader, Read},
        process::{Command, Stdio},
    };
    const MARKER: &str = "CODEX_SWITCH_TEST_MARKER";
    if let Some(path) = std::env::var_os(MARKER) {
        let _file = std::fs::File::open(path).unwrap();
        println!("marker open");
        let _ = std::io::stdin().read_exact(&mut [0]);
        return;
    }
    let marker = tempfile::NamedTempFile::new().unwrap().into_temp_path();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--nocapture",
            "restart_manager_matches_the_file_owner_and_creation_time",
        ])
        .env(MARKER, marker.as_os_str())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let ready = output
        .by_ref()
        .lines()
        .any(|line| line.is_ok_and(|s| s.ends_with("marker open")));
    assert!(ready);
    let obs = process(child.id()).observation();
    let actual = owns_file(obs, &marker);
    let stale = owns_file(
        Observation {
            started: Some(0),
            ..obs
        },
        &marker,
    );
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert_eq!(actual, Some(true));
    assert_eq!(stale, Some(false));
}

#[test]
#[ignore = "requires the official Microsoft Store package"]
fn store_cli_reads_a_disposable_empty_login() {
    let temp = tempfile::tempdir().unwrap();
    let cli = crate::platform::VerifiedCli::check().unwrap();
    let result =
        crate::platform::diagnose_file_login(temp.path(), &cli, &crossbeam_channel::never())
            .unwrap();
    assert!(result.current.is_none());
    assert_eq!(result.saved, 0);
    assert!(!temp.path().join("auth.json").exists());
}
