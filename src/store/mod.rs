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
        let mut store = Self { db, dir };
        // Report an interrupted launch without replaying it or marking the profile as opened.
        if let Some(id) = store
            .db
            .query_row(
                "SELECT id FROM operations WHERE kind='Profile' AND phase='ProfileLaunch' AND result IS NULL",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .safe()?
        {
            store.interrupt_profile(id)?;
        }
        Ok(store)
    }

    pub(crate) fn has_pending_operation(&self) -> Result<bool> {
        active(&self.db)
    }

    pub(crate) fn available(&self) -> Result<()> {
        if self.has_pending_operation()? {
            return Err(Fault::InProgress);
        }
        Ok(())
    }

    pub(crate) fn save_theme(&self, theme: crate::model::ThemePreference) -> Result<()> {
        self.dir.check()?;
        crate::files::atomic(
            &self.dir.root.join(crate::files::THEME),
            &serde_json::to_vec(&theme).safe()?,
        )
    }

    pub fn backup(&self) -> Result<()> {
        self.available()?;
        snapshot(&self.dir, &self.db)
    }

    pub fn shutdown(self) -> Result<()> {
        self.db.close().safe()
    }
}
