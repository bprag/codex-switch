//! Identity binding, account metadata and paginated queries.
use super::Store;
use crate::{
    Safe,
    model::{Account, PAGE, Profile, Query, Slot},
};
use rusqlite::{OptionalExtension, Transaction, params};
use switch_core::{Fault, Identity, Result};
use uuid::Uuid;

fn valid_text(s: &str, max: usize) -> bool {
    s.chars().count() <= max && !s.chars().any(char::is_control)
}

fn validate_profile(p: &Profile) -> Result<()> {
    if [
        &p.email,
        &p.nickname,
        &p.plan,
        &p.identity.subject,
        &p.identity.workspace,
    ]
    .iter()
    .any(|v| !valid_text(v, 320))
    {
        return Err(Fault::BadInput);
    }
    if !p.identity.complete() {
        return Err(Fault::MissingIdentity);
    }
    Ok(())
}

fn insert_profile(tx: &Transaction<'_>, slot: Option<Slot>, p: &Profile) -> Result<()> {
    if let Some(slot) = slot {
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT subject,workspace FROM accounts WHERE slot=?",
                [slot.key()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .safe()?;
        if let Some((subject, workspace)) = existing {
            return Err(
                if subject == p.identity.subject && workspace == p.identity.workspace {
                    Fault::Duplicate
                } else {
                    Fault::IdentityMismatch
                },
            );
        }
    }
    if tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE subject=? AND workspace=?)",
            params![p.identity.subject, p.identity.workspace],
            |r| r.get::<_, bool>(0),
        )
        .safe()?
    {
        return Err(Fault::Duplicate);
    }
    let id = match slot {
        Some(Slot::Private(id)) => id,
        _ => Uuid::new_v4(),
    };
    tx.execute(
        "INSERT INTO accounts(id,subject,workspace,email,nickname,plan,slot) VALUES (?,?,?,?,?,?,?)",
        params![
            id.to_string(),
            p.identity.subject,
            p.identity.workspace,
            p.email,
            p.nickname,
            p.plan,
            slot.map(Slot::key)
        ],
    )
    .safe()?;
    Ok(())
}

impl Store {
    pub fn save_login(&mut self, slot: Slot, p: &Profile) -> Result<()> {
        self.insert_account(Some(slot), p)
    }

    pub(crate) fn insert_account(&mut self, slot: Option<Slot>, p: &Profile) -> Result<()> {
        self.available()?;
        validate_profile(p)?;
        let tx = self.db.transaction().safe()?;
        insert_profile(&tx, slot, p)?;
        tx.commit().safe()
    }

    pub fn slots(&self) -> Result<Vec<Slot>> {
        let _span = crate::perf::span("db.slots");
        self.db
            .prepare("SELECT slot FROM accounts WHERE slot IS NOT NULL")
            .safe()?
            .query_map([], |r| r.get::<_, String>(0))
            .safe()?
            .map(|s| Slot::parse(&s.safe()?))
            .collect()
    }

    pub(crate) fn destination(&self, slot: Slot) -> Result<Option<Identity>> {
        let _span = crate::perf::span("db.destination");
        let row = self
            .db
            .query_row(
                "SELECT subject,workspace FROM accounts WHERE slot=?",
                [slot.key()],
                |r| {
                    Ok(Identity {
                        subject: r.get(0)?,
                        workspace: r.get(1)?,
                    })
                },
            )
            .optional()
            .safe()?;
        match row {
            Some(id) if id.complete() => Ok(Some(id)),
            None if slot == Slot::Default => Ok(None),
            _ => Err(Fault::NotBound),
        }
    }

    pub fn remark(&mut self, id: &str, value: &str) -> Result<()> {
        self.available()?;
        if !valid_text(value, 80) {
            return Err(Fault::BadInput);
        }
        let tx = self.db.transaction().safe()?;
        if tx
            .execute(
                "UPDATE accounts SET remark=? WHERE id=?",
                params![value.trim(), id],
            )
            .safe()?
            != 1
        {
            return Err(Fault::BadInput);
        }
        tx.commit().safe()
    }

    pub fn list(&self, q: &Query) -> Result<(Vec<Account>, usize)> {
        let _span = crate::perf::span("db.list");
        let accounts = self.page(q)?;
        let count = if accounts.len() < PAGE && (q.page == 0 || !accounts.is_empty()) {
            q.page * PAGE + accounts.len()
        } else if q.search.is_empty() {
            self.db
                .prepare_cached("SELECT count(*) FROM accounts")
                .safe()?
                .query_row([], |r| r.get(0))
                .safe()?
        } else {
            self.db
                .prepare_cached(&format!("SELECT count(*) {}", Self::FILTER))
                .safe()?
                .query_row(params![q.search], |r| r.get(0))
                .safe()?
        };
        Ok((accounts, count))
    }

    // Skip building and lowercasing the search text on ordinary page loads.
    const FILTER: &str = "FROM accounts WHERE
        ?1='' OR instr(lower(email||char(10)||nickname||char(10)||remark),lower(?1))>0";

    pub(crate) fn page(&self, q: &Query) -> Result<Vec<Account>> {
        let _span = crate::perf::span("db.page");
        let mut stmt = self
            .db
            .prepare_cached(&format!(
                "SELECT id,email,nickname,remark,plan,auth,created,last_used,error,subject,workspace,slot,opened
            {} ORDER BY coalesce(opened,last_used) DESC,created DESC,id LIMIT ?2 OFFSET ?3", Self::FILTER
            ))
            .safe()?;
        stmt.query_map(params![q.search, PAGE, q.page.saturating_mul(PAGE)], |r| {
            Ok(Account {
                id: r.get(0)?,
                email: r.get(1)?,
                nickname: r.get(2)?,
                remark: r.get(3)?,
                plan: r.get(4)?,
                auth: r.get(5)?,
                created: r.get(6)?,
                last_used: r.get(7)?,
                error: r.get(8)?,
                slot: r
                    .get::<_, Option<String>>(11)?
                    .map(|s| Slot::parse(&s).map_err(|_| rusqlite::Error::InvalidQuery))
                    .transpose()?,
                opened: r.get(12)?,
                identity: Identity {
                    subject: r.get(9)?,
                    workspace: r.get(10)?,
                },
            })
        })
        .safe()?
        .collect::<rusqlite::Result<_>>()
        .safe()
    }

    pub(super) fn identity(&self, id: &str) -> Result<Identity> {
        self.db
            .query_row(
                "SELECT subject,workspace FROM accounts WHERE id=?",
                [id],
                |r| {
                    Ok(Identity {
                        subject: r.get(0)?,
                        workspace: r.get(1)?,
                    })
                },
            )
            .safe()
    }
}
