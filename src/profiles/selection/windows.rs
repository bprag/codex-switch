//! NTFS equivalents of the file predicates and exclusive move in selection.
use super::*;
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, GetFileInformationByHandle, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    READ_CONTROL,
};

pub(super) fn ensure_dir(path: &Path, _: bool) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => (),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
        Err(_) => return Err(Fault::LoginStorage),
    }
    native::private_dir(path).map_err(|_| Fault::LoginStorage)
}

fn check(file: &File) -> Result<()> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is borrowed until the call returns and info is writable.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
        || !crate::platform::windows::private(file)
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(Fault::LoginStorage);
    }
    Ok(())
}

pub(super) fn present(path: &Path) -> Result<bool> {
    // Query metadata only. Never read the credential bytes.
    match OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | READ_CONTROL)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => check(&file).map(|_| true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Fault::LoginStorage),
    }
}

pub(super) fn lock(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| Fault::LoginStorage)?;
    check(&file)?;
    file.try_lock().map_err(|_| Fault::LoginBusy)?;
    Ok(file)
}

pub(in crate::profiles) fn ensure_closed(paths: &[PathBuf]) -> Result<()> {
    for path in paths {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|_| Fault::LoginBusy)?;
        check(&file)?;
    }
    Ok(())
}

pub(super) fn relocate(from: &Path, to: &Path) -> Result<()> {
    let name = |dir: &Path| {
        dir.join(AUTH)
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    let (src, dst) = (name(from), name(to));
    // SAFETY: both paths remain NUL-terminated and live for the call. Omit
    // REPLACE_EXISTING and COPY_ALLOWED so a collision or volume change fails.
    if unsafe { MoveFileExW(src.as_ptr(), dst.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(Fault::LoginStorage);
    }
    Ok(())
}
