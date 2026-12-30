//! Profile layout and the paired markers required to identify a running profile.
use crate::model::{Slot, folder};
use std::path::{Path, PathBuf};
use switch_core::{Fault, Result};

pub(super) struct Paths {
    pub(super) codex: PathBuf,
    pub(super) desktop: PathBuf,
    pub(super) saved: PathBuf,
}

impl Paths {
    pub(super) fn at(home: &Path, slot: Slot) -> Self {
        let root = home.join(".codex-switch");
        let (saved, desktop) = match slot {
            Slot::Default => (
                root.join("default"),
                #[cfg(target_os = "macos")]
                home.join("Library/Application Support/Codex"),
                #[cfg(windows)]
                home.join("AppData/Roaming/Codex"),
            ),
            Slot::Private(id) => {
                let dir = root.join(folder(id));
                (dir.join("codex"), dir.join("data"))
            }
        };
        Self {
            codex: home.join(".codex"),
            desktop,
            saved,
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn markers(&self) -> [PathBuf; 4] {
        [
            self.codex.join(".codex-global-state.sqlite"),
            self.codex.join("sqlite/codex.db"),
            self.desktop.join("Default/Local Storage/leveldb/LOCK"),
            self.desktop.join("Default/Session Storage/LOCK"),
        ]
    }

    #[cfg(windows)]
    pub(super) fn markers(&self) -> [PathBuf; 6] {
        // Chromium's profile may be at the user-data root or under Default.
        [
            self.codex.join(".codex-global-state.sqlite"),
            self.codex.join(r"sqlite\codex.db"),
            self.desktop.join(r"Default\Local Storage\leveldb\LOCK"),
            self.desktop.join(r"Default\Session Storage\LOCK"),
            self.desktop.join(r"Local Storage\leveldb\LOCK"),
            self.desktop.join(r"Session Storage\LOCK"),
        ]
    }

    pub(super) fn parameters(&self) -> Result<([(&'static str, &str); 2], String)> {
        let codex = self.codex.to_str().ok_or(Fault::ProfileDirectory)?;
        let data = self.desktop.to_str().ok_or(Fault::ProfileDirectory)?;
        #[cfg(target_os = "macos")]
        if format!("{codex}/app-server-control/app-server-control.sock").len() >= 104 {
            return Err(Fault::ProfileDirectory);
        }
        Ok((
            [
                ("CODEX_HOME", codex),
                ("CODEX_ELECTRON_USER_DATA_PATH", data),
            ],
            format!("--user-data-dir={data}"),
        ))
    }
}

pub(super) fn matched(evidence: impl IntoIterator<Item = (Slot, bool)>) -> Option<Slot> {
    // All accounts share one catalog. Only Electron locks identify the account.
    let mut catalog = false;
    let mut desktop = None;
    for (slot, is_catalog) in evidence {
        if is_catalog {
            if slot != Slot::Default {
                return None;
            }
            catalog = true;
        } else if desktop.replace(slot).is_some_and(|old| old != slot) {
            crate::perf::current().mark("storage.ambiguous");
            return None;
        }
    }
    if !catalog {
        crate::perf::current().mark("storage.catalog_not_open");
    }
    if desktop.is_none() {
        crate::perf::current().mark("storage.desktop_not_open");
    }
    desktop.filter(|_| catalog)
}
