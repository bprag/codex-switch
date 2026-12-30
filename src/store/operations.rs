//! Persist an intent before the external action and commit its result atomically.
use super::Store;
use crate::{Safe, model::Slot};
use rusqlite::params;
use switch_core::{Fault, Result};
use uuid::Uuid;

/// Only a persisted intent can be passed to `slot_result`. Completing it consumes the handle.
pub(crate) struct ProfileOperation(String);

impl Store {
    pub(crate) fn slot_intent(&mut self, slot: Slot) -> Result<ProfileOperation> {
        let _span = crate::perf::span("db.intent");
        self.available()?;
        let op = Uuid::new_v4().to_string();
        let tx = self.db.transaction().safe()?;
        tx.execute(
            "INSERT INTO operations(id,kind,target,phase) VALUES(?,'Profile',?,'ProfileLaunch')",
            params![op, slot.key()],
        )
        .safe()?;
        tx.commit().safe()?;
        Ok(ProfileOperation(op))
    }

    pub(super) fn interrupt_profile(&mut self, id: String) -> Result<()> {
        self.slot_result(ProfileOperation(id), Err(Fault::ProfileMismatch))
    }

    pub(crate) fn slot_result(
        &mut self,
        operation: ProfileOperation,
        result: Result<()>,
    ) -> Result<()> {
        let _span = crate::perf::span("db.result");
        let op = operation.0.as_str();
        let tx = self.db.transaction().safe()?;
        match result {
            Ok(()) => {
                tx.execute("UPDATE accounts SET opened=unixepoch(),error=NULL WHERE slot=(SELECT target FROM operations WHERE id=?)",[op]).safe()?;
            }
            Err(e) => {
                tx.execute("UPDATE accounts SET error=? WHERE slot=(SELECT target FROM operations WHERE id=?)",params![e.message(),op]).safe()?;
            }
        }
        if tx
            .execute(
                "DELETE FROM operations WHERE id=? AND kind='Profile' AND result IS NULL",
                [op],
            )
            .safe()?
            != 1
        {
            return Err(Fault::InProgress);
        }
        tx.commit().safe()
    }
}
