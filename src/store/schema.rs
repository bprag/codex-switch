//! Initialize empty stores, verify the current schema and back up live databases.
use crate::{
    Safe,
    files::{self, BACKUP, Directory},
};
use rusqlite::{
    Connection, OptionalExtension,
    backup::{Backup, StepResult},
};
use sha2::{Digest, Sha256};
use switch_core::{Fault, Result};

const SCHEMA: &str = include_str!("schema.sql");
const FORMAT: usize = 1;
const APP_ID: i64 = 0x43535731;
fn version(db: &Connection) -> Result<usize> {
    db.query_row("PRAGMA user_version", [], |r| r.get(0)).safe()
}

pub(super) fn verify(db: &Connection) -> Result<()> {
    if version(db)? != FORMAT
        || db
            .query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))
            .safe()?
            != APP_ID
    {
        return Err(Fault::StoreFormat);
    }
    check_integrity(db)?;
    let checksum: Vec<u8> = db
        .query_row("SELECT checksum FROM schema_info WHERE id=1", [], |row| {
            row.get(0)
        })
        .map_err(|_| Fault::StoreFormat)?;
    if checksum != Sha256::digest(SCHEMA).to_vec() {
        return Err(Fault::StoreFormat);
    }
    Ok(())
}

fn check_integrity(db: &Connection) -> Result<()> {
    if db
        .query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
        .safe()?
        != "ok"
        || db
            .query_row("PRAGMA foreign_key_check", [], |_| Ok(()))
            .optional()
            .safe()?
            .is_some()
    {
        return Err(Fault::Store);
    }
    Ok(())
}

pub(super) fn snapshot(dir: &Directory, db: &Connection) -> Result<()> {
    dir.check()?;
    let temp = tempfile::NamedTempFile::new_in(&dir.root).safe()?;
    {
        let mut to = Connection::open(temp.path()).safe()?;
        {
            let backup = Backup::new(db, &mut to).safe()?;
            loop {
                match backup.step(128).safe()? {
                    StepResult::Done => break,
                    StepResult::More => continue,
                    _ => return Err(Fault::Store),
                }
            }
        }
        to.execute_batch("PRAGMA journal_mode=DELETE").safe()?;
        verify(&to)?;
    }
    temp.as_file().sync_all().safe()?;
    for suffix in ["-wal", "-shm", "-journal"] {
        if files::regular(&dir.root.join(format!("{BACKUP}{suffix}")))? {
            return Err(Fault::Store);
        }
    }
    temp.persist(dir.root.join(BACKUP)).safe()?;
    files::sync_dir(&dir.root)
}

pub(super) fn initialize(db: &mut Connection) -> Result<()> {
    if rusqlite::version_number() < 3_051_003 {
        return Err(Fault::Store);
    }
    let empty = version(db)? == 0;
    if empty {
        let app_id: i64 = db
            .query_row("PRAGMA application_id", [], |row| row.get(0))
            .safe()?;
        let occupied: bool = db
            .query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema)", [], |row| {
                row.get(0)
            })
            .safe()?;
        if app_id != 0 || occupied {
            return Err(Fault::StoreFormat);
        }
    } else {
        verify(db)?;
    }
    let mode: String = db
        .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
        .safe()?;
    if mode != "wal" {
        return Err(Fault::Store);
    }
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL; PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON;").safe()?;
    if !empty {
        return Ok(());
    }
    let tx = db.transaction().safe()?;
    tx.execute_batch(SCHEMA).safe()?;
    tx.execute(
        "INSERT INTO schema_info(id,checksum) VALUES (1,?)",
        [Sha256::digest(SCHEMA).to_vec()],
    )
    .safe()?;
    tx.pragma_update(None, "application_id", APP_ID).safe()?;
    tx.pragma_update(None, "user_version", FORMAT).safe()?;
    verify(&tx)?;
    tx.commit().safe()
}

pub(super) fn active(db: &Connection) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM operations WHERE result IS NULL)",
        [],
        |r| r.get(0),
    )
    .safe()
}
