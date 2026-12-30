//! Read-only Restart Manager queries. Never ask RM to shut down a process.
use super::timestamp;
use crate::profiles::Observation;
use std::{os::windows::ffi::OsStrExt, path::Path, ptr::null};
use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    System::RestartManager::{
        CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
        RmStartSession,
    },
};

struct Session(u32);
impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: this object owns a successfully started session.
        unsafe {
            RmEndSession(self.0);
        }
    }
}

pub(crate) fn owns_file(process: Observation, path: &Path) -> Option<bool> {
    let mut id = 0;
    let mut key = [0; CCH_RM_SESSION_KEY as usize + 1];
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut entries = [RM_PROCESS_INFO::default(); 16];
    let mut count = entries.len() as u32;
    let (mut needed, mut reasons) = (0, 0);
    // SAFETY: local buffers live through both calls. Each session covers just
    // one marker so an owner of another file cannot vouch for this one.
    unsafe {
        if RmStartSession(&mut id, 0, key.as_mut_ptr()) != ERROR_SUCCESS {
            return None;
        }
        let session = Session(id);
        if RmRegisterResources(session.0, 1, &path.as_ptr(), 0, null(), 0, null()) != ERROR_SUCCESS
            || RmGetList(
                session.0,
                &mut needed,
                &mut count,
                entries.as_mut_ptr(),
                &mut reasons,
            ) != ERROR_SUCCESS
        {
            return None;
        }
    }
    Some(entries[..count as usize].iter().any(|e| {
        i32::try_from(e.Process.dwProcessId).ok() == process.pid
            && Some(timestamp(e.Process.ProcessStartTime)) == process.started
    }))
}
