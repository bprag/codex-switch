//! Resolve the registered Store package, never PATH, app execution aliases,
//! or a relocated CLI under a user-writable directory.
mod evidence;
mod privacy;
pub(crate) use evidence::owns_file;
pub(crate) use privacy::private;

use super::DesktopState;
use crate::profiles::Observation;
use std::{
    ffi::OsString,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
};
use switch_core::{Fault, Result};
use windows::{
    ApplicationModel::PackageSignatureKind,
    Management::Deployment::{PackageManager, PackageTypes},
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::HSTRING,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_NO_MORE_FILES, FILETIME, GetLastError, HWND, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            QueryFullProcessImageNameW, WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    },
};

pub(crate) struct Installation {
    pub(crate) desktop: PathBuf,
    pub(crate) cli: PathBuf,
}

fn store_root() -> Result<PathBuf> {
    let query_failed = |_| Fault::CodexPackageQuery;
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: one successful RoInitialize on this worker thread.
            unsafe { RoUninitialize() }
        }
    }
    // SAFETY: worker and usage threads own their apartment for this query.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(query_failed)?;
    let _apartment = Apartment;
    let packages = PackageManager::new()
        .map_err(query_failed)?
        .FindPackagesByUserSecurityIdPackageFamilyNameWithPackageTypes(
            &HSTRING::new(),
            &HSTRING::from("OpenAI.Codex_2p2nqsd0c76g0"),
            PackageTypes::Main,
        )
        .map_err(query_failed)?;
    let iter = packages.First().map_err(query_failed)?;
    if !iter.HasCurrent().map_err(query_failed)? {
        return Err(Fault::CodexNotInstalled);
    }
    let package = iter.Current().map_err(query_failed)?;
    if iter.MoveNext().map_err(query_failed)?
        || package.IsDevelopmentMode().map_err(query_failed)?
        || package.SignatureKind().map_err(query_failed)? != PackageSignatureKind::Store
        || !package
            .Status()
            .and_then(|s| s.VerifyIsOK())
            .map_err(query_failed)?
    {
        return Err(Fault::CodexPackageInvalid);
    }
    Ok(PathBuf::from(
        package
            .InstalledPath()
            .map_err(query_failed)?
            .to_os_string(),
    ))
}

fn layout(root: &Path) -> Result<Installation> {
    if !root.is_absolute() {
        return Err(Fault::CodexPackageInvalid);
    }
    let app = root.join("app");
    let cli = app.join("resources").join("codex.exe");
    let mut candidates = ["ChatGPT.exe", "Codex.exe"]
        .into_iter()
        .map(|name| app.join(name))
        .filter(|path| path.is_file());
    let desktop = candidates.next().ok_or(Fault::CodexDesktopInvalid)?;
    if candidates.next().is_some() {
        return Err(Fault::CodexDesktopInvalid);
    }
    if !cli.is_file() {
        return Err(Fault::CodexCliMissing);
    }
    Ok(Installation { desktop, cli })
}

pub(crate) fn installation() -> Result<Installation> {
    layout(&store_root()?)
}

pub(crate) fn desktop_command(app: &Installation) -> std::process::Command {
    let mut cmd = super::process::clean_command(app.desktop.as_os_str());
    if let Some(dir) = app.desktop.parent() {
        cmd.current_dir(dir);
    }
    cmd
}

fn timestamp(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

struct Process {
    handle: OwnedHandle,
    pid: u32,
    parent: u32,
    image: PathBuf,
    started: u64,
}

impl Process {
    fn open(entry: &PROCESSENTRY32W) -> Option<Self> {
        let pid = entry.th32ProcessID;
        // SAFETY: query-only access plus waiting, no inheritance.
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if raw.is_null() {
            return None;
        }
        // SAFETY: OpenProcess transferred this non-null handle to us.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut image = vec![0u16; 32768];
        let mut len = image.len() as u32;
        let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: valid process and output buffers with their declared sizes.
        unsafe {
            if QueryFullProcessImageNameW(raw, 0, image.as_mut_ptr(), &mut len) == 0
                || GetProcessTimes(raw, &mut start, &mut end, &mut kernel, &mut user) == 0
                || WaitForSingleObject(raw, 0) != WAIT_TIMEOUT
            {
                return None;
            }
        }
        Some(Self {
            handle,
            pid,
            parent: entry.th32ParentProcessID,
            image: OsString::from_wide(&image[..len as usize]).into(),
            started: timestamp(start),
        })
    }

    fn observation(&self) -> Observation {
        Observation {
            state: DesktopState::Running,
            pid: i32::try_from(self.pid).ok(),
            started: Some(self.started),
            slot: None,
        }
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

// The desktop app also runs a relocated app-server. Exclude only known CLI
// locations from desktop detection. Never execute a user-writable copy.
fn known_cli(app: &Installation, image: &Path) -> bool {
    if same_path(image, &app.cli) {
        return true;
    }
    let Ok(parent) = super::parent() else {
        return false;
    };
    let bin = parent.join("OpenAI").join("Codex").join("bin");
    image
        .file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case("codex.exe"))
        && image
            .parent()
            .is_some_and(|p| same_path(p, &bin) || p.parent().is_some_and(|d| same_path(d, &bin)))
}

fn desktop() -> std::result::Result<Process, DesktopState> {
    use DesktopState::*;
    let app = installation().map_err(|_| Unverified)?;
    // SAFETY: snapshot includes process information only.
    let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if raw == INVALID_HANDLE_VALUE {
        return Err(Unavailable);
    }
    // SAFETY: this successful snapshot handle belongs to us.
    let _snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut processes = Vec::new();
    // SAFETY: snapshot is live and entry has the size expected by ToolHelp.
    if unsafe { Process32FirstW(raw, &mut entry) } == 0 {
        return Err(Unavailable);
    }
    loop {
        let len = entry
            .szExeFile
            .iter()
            .position(|v| *v == 0)
            .ok_or(Unavailable)?;
        let name = OsString::from_wide(&entry.szExeFile[..len]);
        if name.eq_ignore_ascii_case("ChatGPT.exe") || name.eq_ignore_ascii_case("Codex.exe") {
            let process = Process::open(&entry).ok_or(Checking)?;
            if same_path(&process.image, &app.desktop) {
                processes.push(process);
            } else if !known_cli(&app, &process.image) {
                return Err(Unverified);
            }
        }
        // SAFETY: same buffers as Process32FirstW. Only accept a complete enumeration.
        if unsafe { Process32NextW(raw, &mut entry) } == 0 {
            // SAFETY: read immediately after the failed enumeration call.
            if unsafe { GetLastError() } != ERROR_NO_MORE_FILES {
                return Err(Unavailable);
            }
            break;
        }
    }
    main_process(processes)
}

fn main_process(mut processes: Vec<Process>) -> std::result::Result<Process, DesktopState> {
    use DesktopState::*;
    if processes.is_empty() {
        return Err(NotRunning);
    }
    // Electron renderer/GPU children share the main executable.
    let mut roots = processes.iter().enumerate().filter(|(_, child)| {
        !processes
            .iter()
            .any(|p| p.pid == child.parent && p.started <= child.started)
    });
    let (index, _) = roots.next().ok_or(Unavailable)?;
    if roots.next().is_some() {
        return Err(Multiple);
    }
    Ok(processes.swap_remove(index))
}

pub(crate) fn inspect() -> Observation {
    match desktop() {
        Ok(process) => process.observation(),
        Err(state) => Observation {
            state,
            ..Default::default()
        },
    }
}

struct Windows {
    pid: u32,
    handles: Vec<HWND>,
}

unsafe extern "system" fn collect(hwnd: HWND, data: isize) -> i32 {
    // SAFETY: EnumWindows synchronously passes the exclusive Windows pointer.
    let windows = unsafe { &mut *(data as *mut Windows) };
    let mut pid = 0;
    let mut class = [0; 64];
    // SAFETY: window supplied by EnumWindows, valid local outputs.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == windows.pid {
            let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            if n > 0
                && class[..n as usize]
                    .iter()
                    .copied()
                    .eq("Chrome_WidgetWin_1".encode_utf16())
            {
                windows.handles.push(hwnd);
            }
        }
    }
    1
}

pub(crate) fn request_quit(current: Observation) -> Result<()> {
    let process = match desktop() {
        Err(DesktopState::NotRunning) => return Ok(()),
        Ok(process) => process,
        _ => return Err(Fault::DesktopChanged),
    };
    close_windows(&process, current)
}

fn close_windows(process: &Process, current: Observation) -> Result<()> {
    if process.observation() != current {
        return Err(Fault::DesktopChanged);
    }
    let mut windows = Windows {
        pid: process.pid,
        handles: Vec::new(),
    };
    // SAFETY: collect runs synchronously, borrowing windows only during this call.
    if unsafe { EnumWindows(Some(collect), (&mut windows as *mut Windows) as isize) } == 0
        || windows.handles.is_empty()
    {
        return Err(Fault::QuitRejected);
    }
    for hwnd in windows.handles {
        let mut pid = 0;
        // SAFETY: keep the verified process handle alive and recheck ownership.
        // WM_CLOSE can be refused. The launcher separately requires confirmed exit.
        unsafe {
            if WaitForSingleObject(process.handle.as_raw_handle(), 0) != WAIT_TIMEOUT {
                return Ok(());
            }
            if GetWindowThreadProcessId(hwnd, &mut pid) == 0
                || pid != process.pid
                || PostMessageW(hwnd, WM_CLOSE, 0, 0) == 0
            {
                return Err(Fault::QuitRejected);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
