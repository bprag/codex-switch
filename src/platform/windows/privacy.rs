//! Check the owner and DACL of login directories and files without changing
//! existing ACLs. A move on the same volume preserves the file's original ACL.
use std::{
    fs::File,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{addr_of, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, LocalFree},
    Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER,
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
        DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetTokenInformation, IsWellKnownSid,
        OWNER_SECURITY_INFORMATION, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser,
        WinBuiltinAdministratorsSid, WinLocalSystemSid,
    },
    System::{
        SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE},
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

pub(crate) fn private(file: &File) -> bool {
    let mut raw = null_mut();
    // SAFETY: process pseudo-handle is valid, raw receives an owned token.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
        return false;
    }
    // SAFETY: successful OpenProcessToken transfers ownership.
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    // Pointer-aligned space for TOKEN_USER and the inline SID.
    let mut storage = [0usize; 16];
    let mut length = 0;
    let (mut owner, mut acl, mut descriptor) = (null_mut(), null_mut(), null_mut());
    // SAFETY: buffers remain live while inspecting the returned SIDs. All ACL
    // and owner pointers are borrowed from the descriptor until LocalFree.
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            storage.as_mut_ptr().cast(),
            size_of_val(&storage) as u32,
            &mut length,
        ) == 0
            || GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut acl,
                null_mut(),
                &mut descriptor,
            ) != ERROR_SUCCESS
        {
            return false;
        }
        let user = (*storage.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let trusted = |sid: PSID| {
            !sid.is_null()
                && (EqualSid(user, sid) != 0
                    || IsWellKnownSid(sid, WinLocalSystemSid) != 0
                    || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0)
        };
        let ok = trusted(owner)
            && !acl.is_null()
            && (0..(*acl).AceCount).all(|i| {
                let mut ace = null_mut();
                if GetAce(acl, u32::from(i), &mut ace) == 0 {
                    return false;
                }
                match u32::from((*ace.cast::<ACE_HEADER>()).AceType) {
                    ACCESS_DENIED_ACE_TYPE => true,
                    ACCESS_ALLOWED_ACE_TYPE => {
                        let sid = addr_of!((*ace.cast::<ACCESS_ALLOWED_ACE>()).SidStart);
                        trusted(sid.cast_mut().cast())
                    }
                    _ => false,
                }
            });
        LocalFree(descriptor);
        ok
    }
}
