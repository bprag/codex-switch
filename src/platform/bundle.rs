//! Guard short-lived verification of CodexCLI.app. Watch the complete
//! small bundle, not just its executable. Any uncertainty disables reuse.
use std::{
    fs::{self, File, Metadata, OpenOptions},
    mem::MaybeUninit,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) struct Bundle {
    queue: OwnedFd,
    entries: Vec<(PathBuf, File, Metadata)>,
    invalid: AtomicBool,
}

impl Bundle {
    pub(super) fn watch(root: &Path) -> Option<Self> {
        // SAFETY: kqueue returns a new descriptor or -1. It is never shared
        // with the child and ownership is transferred exactly once.
        let fd = unsafe { libc::kqueue() };
        if fd < 0 {
            return None;
        }
        // SAFETY: fd is the new, valid queue descriptor.
        let queue = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: F_SETFD takes an integer flag for the live descriptor.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return None;
        }
        let mut bundle = Self {
            queue,
            entries: Vec::new(),
            invalid: AtomicBool::new(false),
        };
        bundle.add(root)?;
        Some(bundle)
    }

    fn add(&mut self, path: &Path) -> Option<()> {
        // Unexpected layouts use the normal uncached verifier.
        if self.entries.len() >= 64 {
            return None;
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_EVTONLY | libc::O_NOFOLLOW_ANY)
            .open(path)
            .ok()?;
        let event = libc::kevent {
            ident: file.as_raw_fd() as usize,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_ENABLE,
            // Running the signed CLI emits NOTE_ATTRIB even with unchanged
            // metadata. Compare ctime and permissions below on every use.
            fflags: libc::NOTE_WRITE
                | libc::NOTE_DELETE
                | libc::NOTE_EXTEND
                | libc::NOTE_LINK
                | libc::NOTE_RENAME
                | libc::NOTE_REVOKE,
            data: 0,
            udata: ptr::null_mut(),
        };
        // SAFETY: one initialized change, no output buffer. Both descriptors
        // remain owned by this bundle while the watch is installed.
        if unsafe {
            libc::kevent(
                self.queue.as_raw_fd(),
                &event,
                1,
                ptr::null_mut(),
                0,
                ptr::null(),
            )
        } != 0
        {
            return None;
        }
        let meta = file.metadata().ok()?;
        let dir = meta.is_dir();
        if !dir && (!meta.is_file() || meta.nlink() != 1) {
            return None;
        }
        self.entries.push((path.to_owned(), file, meta));
        if dir {
            for entry in fs::read_dir(path).ok()? {
                self.add(&entry.ok()?.path())?;
            }
        }
        Some(())
    }

    pub(super) fn unchanged(&self) -> bool {
        if self.invalid.load(Ordering::Acquire) {
            return false;
        }
        let same = self.entries.iter().all(|(path, _, before)| {
            path.symlink_metadata().is_ok_and(|now| {
                before.dev() == now.dev()
                    && before.ino() == now.ino()
                    && before.ctime() == now.ctime()
                    && before.ctime_nsec() == now.ctime_nsec()
                    && before.size() == now.size()
                    && before.mode() == now.mode()
                    && before.uid() == now.uid()
                    && before.gid() == now.gid()
                    && before.nlink() == now.nlink()
                    && before.mtime() == now.mtime()
                    && before.mtime_nsec() == now.mtime_nsec()
            })
        });
        let timeout = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let mut out = MaybeUninit::<libc::kevent>::uninit();
        // SAFETY: no changes, space for one event and a zero timeout. The
        // output need not be inspected: an event or error invalidates reuse.
        let clean = same
            && unsafe {
                libc::kevent(
                    self.queue.as_raw_fd(),
                    ptr::null(),
                    0,
                    out.as_mut_ptr(),
                    1,
                    &timeout,
                )
            } == 0;
        if !clean {
            self.invalid.store(true, Ordering::Release);
        }
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_updates_and_replacements_invalidate_trust() {
        for change in ["write", "replace", "new_resource", "permissions", "rename"] {
            let temp = tempfile::tempdir_in("/private/tmp").unwrap();
            let root = temp.path().join("Fixture.app");
            let folder = root.join("Contents");
            fs::create_dir_all(&folder).unwrap();
            let file = folder.join("Info.plist");
            fs::write(&file, b"old").unwrap();
            let watch = Bundle::watch(&root).unwrap();
            assert!(watch.unchanged());
            match change {
                "write" => fs::write(&file, b"new").unwrap(),
                "replace" => {
                    let other = temp.path().join("replacement");
                    fs::write(&other, b"old").unwrap();
                    fs::rename(other, file).unwrap();
                }
                "new_resource" => fs::write(folder.join("new"), b"").unwrap(),
                "permissions" => {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(file, fs::Permissions::from_mode(0o500)).unwrap()
                }
                _ => fs::rename(root, temp.path().join("old")).unwrap(),
            }
            assert!(!watch.unchanged());
            assert!(!watch.unchanged());
        }
    }
}
