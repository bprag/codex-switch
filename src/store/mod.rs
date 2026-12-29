//! SQLite connection lifecycle and persistence API.
//! All mutations go through a single Store owned by the service worker.
mod accounts;
mod credentials;
mod operations;
mod schema;
#[cfg(test)]
mod tests;

use crate::{
    Safe,
    files::{DATABASE, Directory},
};
pub(crate) use operations::ProfileOperation;
use rusqlite::{Connection, OptionalExtension};
use schema::{active, initialize, snapshot};
use std::{path::Path, time::Duration};
use switch_core::{Fault, Result};

pub struct Store {
    db: Connection,
    dir: Directory,
}

impl Store {
    pub fn open(parent: &Path) -> Result<Self> {
        let dir = Directory::open(parent)?;
        let mut db = Connection::open(dir.root.join(DATABASE)).safe()?;
        db.busy_timeout(Duration::from_millis(1200)).safe()?;
        initialize(&mut db)?;
        db.execute("UPDATE accounts SET auth=1 WHERE auth=2", [])
            .safe()?;
        let mut store = Self { db, dir };
        // A profile launch is never replayed or upgraded to an authenticated switch.
        if let Some(id) = store
            .db
            .query_row(
                "SELECT id FROM operations WHERE kind='Profile' AND result IS NULL",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .safe()?
        {
            store.interrupt_profile(id)?;
        }
        store.recover(false)?;
        Ok(store)
    }

    /// Cancel preflight after a crash. Do not replay any external action or trust a stale PID.
    pub fn recover(&mut self, confirmed_absent: bool) -> Result<bool> {
        let Some((id, phase)) = self
            .db
            .query_row(
                "SELECT id,phase FROM operations WHERE result IS NULL",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .safe()?
        else {
            return Ok(false);
        };
        if !matches!(phase.as_str(), "Inspect" | "Prepare" | "Guard") && !confirmed_absent {
            return Ok(true);
        }
        self.db
            .execute(
                "DELETE FROM operations WHERE id=? AND result IS NULL",
                [&id],
            )
            .safe()?;
        Ok(false)
    }

    pub(crate) fn available(&self) -> Result<()> {
        if active(&self.db)? {
            return Err(Fault::InProgress);
        }
        Ok(())
    }

    pub fn backup(&self) -> Result<()> {
        self.available()?;
        snapshot(&self.dir, &self.db)
    }

    pub fn shutdown(self) -> Result<()> {
        self.db.close().safe()
    }
}
