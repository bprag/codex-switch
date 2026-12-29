//! Persist an intent before the external action and commit its result atomically.
use super::Store;
use crate::{Safe, model::Slot};
use rusqlite::params;
use switch_core::{Action, Fault, Outcome, Phase, Result};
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

    pub fn run(
        &mut self,
        desktop: &mut impl switch_core::Desktop,
        action: Action,
        id: Option<&str>,
    ) -> Result<Outcome> {
        self.available()?;
        let target = id.map(|key| self.identity(key)).transpose()?;
        let op = Uuid::new_v4().to_string();
        self.db
            .execute(
                "INSERT INTO operations(id,kind,target,phase) VALUES (?,?,?,'Inspect')",
                params![op, format!("{action:?}"), id],
            )
            .safe()?;
        let mut rev = 0;
        let mut phase = Phase::Inspect;
        let result = switch_core::execute(desktop, action, target.as_ref(), None, |next| {
            if self
                .db
                .execute(
                    "UPDATE operations SET phase=?,revision=revision+1,updated=unixepoch()
                WHERE id=? AND revision=? AND result IS NULL",
                    params![format!("{next:?}"), op, rev],
                )
                .safe()?
                != 1
            {
                return Err(Fault::InProgress);
            }
            phase = next;
            rev += 1;
            Ok(())
        });
        let tx = self.db.transaction().safe()?;
        let mut terminal = true;
        match &result {
            Ok(outcome) => match outcome {
                Outcome::Switched | Outcome::Focused => {
                    tx.execute("UPDATE accounts SET auth=2,last_used=unixepoch(),verified=unixepoch(),error=NULL WHERE id=?",[id]).safe()?;
                }
                Outcome::Authorized(identity) if action == Action::Add => {
                    tx.execute("INSERT INTO accounts(id,subject,workspace,email,nickname,plan,auth,verified)
                        VALUES(?,?,?,'','','',2,unixepoch())",params![Uuid::new_v4().to_string(),identity.subject,identity.workspace]).safe()?;
                }
                Outcome::Authorized(_) => {
                    tx.execute(
                        "UPDATE accounts SET auth=2,verified=unixepoch(),error=NULL WHERE id=?",
                        [id],
                    )
                    .safe()?;
                }
                Outcome::Closed => {}
            },
            Err(fault) => {
                terminal = !matches!(
                    phase,
                    Phase::QuitIntent | Phase::LaunchIntent | Phase::Verify | Phase::LoginIntent
                ) || matches!(
                    fault,
                    Fault::TaskBusy | Fault::Revoked | Fault::ReauthRequired
                );
                let auth = match fault {
                    Fault::Revoked => Some(3),
                    Fault::ReauthRequired => Some(1),
                    Fault::IdentityMismatch | Fault::Vault => Some(4),
                    _ => None,
                };
                tx.execute(
                    "UPDATE accounts SET auth=coalesce(?,auth),error=? WHERE id=?",
                    params![auth, fault.message(), id],
                )
                .safe()?;
            }
        };
        if terminal
            && tx
                .execute(
                    "DELETE FROM operations WHERE id=? AND revision=? AND result IS NULL",
                    params![op, rev],
                )
                .safe()?
                != 1
        {
            return Err(Fault::InProgress);
        }
        tx.commit().safe()?;
        result
    }
}
