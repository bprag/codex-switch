//! Uninstall owns parked logins and private Electron profiles, never the
//! current login in .codex or the official default desktop directory.
use super::{native, selection};
use crate::{Safe, files};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use switch_core::{Fault, Result};

pub(crate) fn home() -> Result<PathBuf> {
    native::home()
}

pub(crate) struct Profiles {
    root: PathBuf,
    directories: Vec<PathBuf>,
    marker: bool,
}

impl Profiles {
    // Removed accounts still have profiles, so checking just the live
    // database rows would leave their sessions behind.
    pub(crate) fn inspect(home: &Path) -> Result<Option<Self>> {
        let root = home.join(".codex-switch");
        if matches!(root.symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound) {
            return Ok(None);
        }
        native::private_dir(&root)?;
        let mut directories = Vec::new();
        let mut marker = false;
        let mut probes = Vec::new();
        for entry in fs::read_dir(&root).safe()? {
            let entry = entry.safe()?;
            let path = entry.path();
            let name = entry.file_name();
            match name.to_str().ok_or(Fault::Cleanup)? {
                selection::OWNER => {
                    selection::active(home)?;
                    marker = true;
                    continue;
                }
                "default" => {
                    native::private_dir(&path)?;
                    for file in fs::read_dir(&path).safe()? {
                        let file = file.safe()?;
                        if !matches!(
                            file.file_name().to_str(),
                            Some("auth.json" | "auth.lock" | "auth.json.lock")
                        ) || !files::regular(&file.path())?
                        {
                            return Err(Fault::Cleanup);
                        }
                        probes.push(file.path());
                    }
                }
                // See model::folder and native::reserve.
                id if id.len() == 16
                    && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) =>
                {
                    native::private_dir(&path)?;
                    for child in fs::read_dir(&path).safe()? {
                        let child = child.safe()?;
                        if !matches!(child.file_name().to_str(), Some("codex" | "data")) {
                            return Err(Fault::Cleanup);
                        }
                        native::private_dir(&child.path())?;
                    }
                    for relative in [
                        "codex/auth.json",
                        "codex/auth.lock",
                        "codex/auth.json.lock",
                        "data/Default/Local Storage/leveldb/LOCK",
                        "data/Default/Session Storage/LOCK",
                        "data/Local Storage/leveldb/LOCK",
                        "data/Session Storage/LOCK",
                    ] {
                        let file = path.join(relative);
                        if files::regular(&file)? {
                            probes.push(file);
                        }
                    }
                }
                _ => return Err(Fault::Cleanup),
            }
            directories.push(path);
        }
        // lsof with no file arguments would query unrelated processes.
        for batch in probes.chunks(128) {
            selection::ensure_closed(batch)?;
        }
        Ok(Some(Self {
            root,
            directories,
            marker,
        }))
    }

    pub(crate) fn clear(self) -> Result<()> {
        native::private_dir(&self.root)?;
        for dir in self.directories {
            native::private_dir(&dir)?;
            // remove_dir_all does not follow links inside Electron profiles.
            fs::remove_dir_all(dir).map_err(|_| Fault::Cleanup)?;
        }
        if self.marker {
            fs::remove_file(self.root.join(selection::OWNER)).map_err(|_| Fault::Cleanup)?;
        }
        fs::remove_dir(self.root).map_err(|_| Fault::Cleanup)
    }
}
