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
        let root = parent.join("CodexSwitch");
        if root.symlink_metadata().is_err() {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(&root).safe()?;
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

    pub fn clear(self) -> Result<()> {
        self.check()?;
        for name in DATA.iter().copied().chain([MANIFEST]) {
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
