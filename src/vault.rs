//! Only for manager-owned opaque references. Current CLI diagnostics need no such secret.
use crate::{
    Safe,
    files::{self, Directory, MANIFEST},
};
use keyring::{Entry, Error};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs};
use switch_core::{Fault, Result};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    installation: Uuid,
    id: Uuid,
}

pub trait Vault {
    fn put_verified(&self, key: Key, value: &[u8]) -> Result<()>;
    fn remove(&self, key: Key) -> Result<()>;
}

pub struct SystemVault;

fn entry(key: Key) -> Result<Entry> {
    Entry::new(
        &format!("CodexSwitch/v1/{}", key.installation),
        &key.id.to_string(),
    )
    .map_err(|_| Fault::Vault)
}

impl Vault for SystemVault {
    fn put_verified(&self, key: Key, value: &[u8]) -> Result<()> {
        let item = entry(key)?;
        if !matches!(item.get_secret(), Err(Error::NoEntry)) {
            return Err(Fault::Vault);
        }
        item.set_secret(value).map_err(|_| Fault::Vault)?;
        if item.get_secret().map_err(|_| Fault::Vault)? != value {
            return Err(Fault::Vault);
        }
        Ok(())
    }
    fn remove(&self, key: Key) -> Result<()> {
        let item = entry(key)?;
        match item.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            _ => Err(Fault::Vault),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    installation: Uuid,
    keys: BTreeSet<Uuid>,
}

impl Manifest {
    pub fn read(dir: &Directory) -> Result<Self> {
        let path = dir.root.join(MANIFEST);
        if !files::regular(&path)? {
            return Ok(Self {
                installation: dir.installation,
                keys: BTreeSet::new(),
            });
        }
        let value: Self = serde_json::from_slice(&fs::read(path).safe()?).safe()?;
        if value.installation != dir.installation {
            return Err(Fault::Vault);
        }
        Ok(value)
    }

    fn save(&self, dir: &Directory) -> Result<()> {
        files::atomic(&dir.root.join(MANIFEST), &serde_json::to_vec(self).safe()?)
    }

    pub fn add(&mut self, dir: &Directory, vault: &impl Vault, value: &[u8]) -> Result<Uuid> {
        if value.is_empty() || value.len() > 2560 {
            return Err(Fault::Vault);
        }
        let id = Uuid::new_v4();
        self.keys.insert(id);
        self.save(dir)?;
        vault.put_verified(
            Key {
                installation: self.installation,
                id,
            },
            value,
        )?;
        Ok(id)
    }

    /// Includes pending writes that never became active, and pending deletions.
    pub fn reconcile(
        &mut self,
        dir: &Directory,
        vault: &impl Vault,
        keep: BTreeSet<Uuid>,
    ) -> Result<()> {
        if !keep.is_subset(&self.keys) {
            return Err(Fault::Vault);
        }
        let old: Vec<_> = self.keys.difference(&keep).copied().collect();
        for id in old {
            vault.remove(Key {
                installation: self.installation,
                id,
            })?;
            self.keys.remove(&id);
            self.save(dir)?;
        }
        Ok(())
    }
}
