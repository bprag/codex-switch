//! Coordinate account deletion and credential references with the external vault.
use super::Store;
use crate::{
    Safe,
    vault::{Manifest, Vault},
};
use rusqlite::params;
use std::collections::BTreeSet;
use switch_core::{Fault, Result};
use uuid::Uuid;

impl Store {
    fn keys(&self) -> Result<BTreeSet<Uuid>> {
        self.db
            .prepare("SELECT key_id FROM credential_entries")
            .safe()?
            .query_map([], |row| row.get::<_, String>(0))
            .safe()?
            .map(|s| Uuid::parse_str(&s.safe()?).safe())
            .collect()
    }
    pub fn reconcile(&self, vault: &impl Vault) -> Result<()> {
        Manifest::read(&self.dir)?.reconcile(&self.dir, vault, self.keys()?)
    }

    pub fn replace_reference(&mut self, id: &str, vault: &impl Vault, value: &[u8]) -> Result<()> {
        self.available()?;
        self.identity(id)?;
        self.reconcile(vault)?;
        let key = Manifest::read(&self.dir)?.add(&self.dir, vault, value)?;
        let tx = self.db.transaction().safe()?;
        tx.execute(
            "INSERT INTO credential_entries(account_id,key_id) VALUES(?,?)
            ON CONFLICT(account_id) DO UPDATE SET key_id=excluded.key_id",
            params![id, key.to_string()],
        )
        .safe()?;
        tx.commit().safe()?;
        self.reconcile(vault)
    }

    pub fn delete(&mut self, id: &str, vault: &impl Vault) -> Result<()> {
        self.available()?;
        self.reconcile(vault)?;
        // Purge stale snapshots durably before the deletion can commit.
        self.dir.remove_backup()?;
        let tx = self.db.transaction().safe()?;
        if tx.execute("DELETE FROM accounts WHERE id=?", [id]).safe()? != 1 {
            return Err(Fault::BadInput);
        }
        // An intentionally emptied list is not a new installation.
        Self::finish_initial_import(&tx, "Removed")?;
        tx.commit().safe()?;
        self.reconcile(vault)
    }

    pub fn cleanup(mut self, vault: &impl Vault) -> Result<()> {
        self.available()?;
        self.dir.check_cleanup()?;
        self.reconcile(vault)?;
        self.dir.remove_backup()?;
        let tx = self.db.transaction().safe()?;
        tx.execute("DELETE FROM accounts", []).safe()?;
        tx.commit().safe()?;
        self.reconcile(vault)?;
        self.db.close().safe()?;
        self.dir.clear()
    }
}
