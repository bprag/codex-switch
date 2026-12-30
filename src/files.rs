use crate::Safe;
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use switch_core::{Fault, Result};
use uuid::Uuid;

pub const DATABASE: &str = "manager.sqlite";
pub const BACKUP: &str = "previous.sqlite";
pub const MANIFEST: &str = "keys.json";
pub const THEME: &str = "theme.json";
const ROOT: &str = "CodexSwitch";
const OWNER: &str = ".codex-switch";
const DATA: &[&str] = &[
    "previous.sqlite-wal",
    "previous.sqlite-shm",
    "previous.sqlite-journal",
    BACKUP,
    "manager.sqlite-wal",
    "manager.sqlite-shm",
    "manager.sqlite-journal",
    DATABASE,
];

fn link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(unix)]
    {
        meta.is_symlink()
    }
}

fn check_dir(path: &Path) -> Result<()> {
    let meta = path.symlink_metadata().safe()?;
    if !meta.is_dir() || link(&meta) {
        return Err(Fault::Store);
    }
    Ok(())
}

pub fn regular(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && !link(&meta) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.nlink() != 1 {
                    return Err(Fault::Store);
                }
            }
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        _ => Err(Fault::Store),
    }
}

pub fn sync_dir(root: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(root).and_then(|f| f.sync_all()).safe()?;
    #[cfg(windows)]
    let _ = root;
    Ok(())
}

pub fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let root = path.parent().ok_or(Fault::Store)?;
    regular(path)?;
    let mut tmp = tempfile::NamedTempFile::new_in(root).safe()?;
    tmp.write_all(bytes).safe()?;
    tmp.as_file().sync_all().safe()?;
    tmp.persist(path).safe()?;
    sync_dir(root)
}

/// The caller supplies the OS application data parent, never a file to remove.
pub struct Directory {
    pub root: PathBuf,
    pub installation: Uuid,
}

impl Directory {
    pub fn open(parent: &Path) -> Result<Self> {
        check_dir(parent)?;
        let root = parent.join(ROOT);
        if root.symlink_metadata().is_err() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new().mode(0o700).create(&root).safe()?;
            }
            #[cfg(not(unix))]
            fs::create_dir(&root).safe()?;
        }
        check_dir(&root)?;
        let marker = root.join(OWNER);
        if !regular(&marker)? {
            if fs::read_dir(&root).safe()?.next().is_some() {
                return Err(Fault::Store);
            }
            atomic(&marker, Uuid::new_v4().to_string().as_bytes())?;
        }
        let installation = Uuid::parse_str(&fs::read_to_string(marker).safe()?).safe()?;
        let dir = Self { root, installation };
        dir.check()?;
        Ok(dir)
    }

    pub fn check(&self) -> Result<()> {
        check_dir(&self.root)?;
        let marker = self.root.join(OWNER);
        if !regular(&marker)? || fs::read_to_string(marker).safe()? != self.installation.to_string()
        {
            return Err(Fault::Store);
        }
        for name in DATA.iter().copied().chain([MANIFEST]) {
            regular(&self.root.join(name))?;
        }
        Ok(())
    }

    /// Read the optional preference without creating a directory or opening SQLite.
    pub(crate) fn read_theme(parent: &Path) -> Result<crate::model::ThemePreference> {
        use std::io::Read;
        check_dir(parent)?;
        let root = parent.join(ROOT);
        check_dir(&root)?;
        let path = root.join(THEME);
        if !regular(&path)? {
            return Ok(Default::default());
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .safe()?
            .take(64)
            .read_to_end(&mut bytes)
            .safe()?;
        if bytes.len() == 64 {
            return Err(Fault::BadInput);
        }
        serde_json::from_slice(&bytes).safe()
    }

    pub fn remove_backup(&self) -> Result<()> {
        self.check()?;
        for name in DATA.iter().filter(|n| n.starts_with(BACKUP)) {
            let path = self.root.join(name);
            if regular(&path)? {
                fs::remove_file(path).safe()?;
            }
        }
        sync_dir(&self.root)
    }

    /// Reject unexpected files before removing account rows or vault entries.
    pub(crate) fn check_cleanup(&self) -> Result<()> {
        self.check()?;
        regular(&self.root.join(THEME))?;
        for entry in fs::read_dir(&self.root).safe()? {
            let name = entry.safe()?.file_name();
            let name = name.to_str().ok_or(Fault::Cleanup)?;
            if !matches!(name, OWNER | THEME | MANIFEST) && !DATA.contains(&name) {
                return Err(Fault::Cleanup);
            }
        }
        Ok(())
    }

    pub fn clear(self) -> Result<()> {
        self.check()?;
        for name in DATA.iter().copied().chain([THEME, MANIFEST]) {
            let path = self.root.join(name);
            if regular(&path)? {
                fs::remove_file(path).map_err(|_| Fault::Cleanup)?;
            }
        }
        if fs::read_dir(&self.root).safe()?.count() != 1 {
            return Err(Fault::Cleanup);
        }
        fs::remove_file(self.root.join(OWNER)).safe()?;
        fs::remove_dir(self.root).map_err(|_| Fault::Cleanup)
    }
}
