//! Storage operations used before the UI worker starts.
use crate::{store::Store, vault::SystemVault};
use std::path::Path;
use switch_core::{Fault, Result};

pub fn cleanup(parent: &Path) -> Result<()> {
    match parent.join("CodexSwitch").symlink_metadata() {
        Ok(_) => Store::open(parent)?.cleanup(&SystemVault)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => return Err(Fault::Cleanup),
    }
    Ok(())
}

#[cfg(debug_assertions)]
pub fn preview() -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir().map_err(|_| Fault::Store)?;
    let mut store = Store::open(dir.path())?;
    for (name, plan) in [
        ("Luna Chen", "plus"),
        ("Kai Lin", "pro"),
        ("Alex Wu", "team"),
    ] {
        // Synthetic bindings exercise the real row menu without creating profile directories.
        let slot =
            cfg!(target_os = "macos").then(|| crate::model::Slot::Private(uuid::Uuid::new_v4()));
        store.insert_account(
            slot,
            &crate::model::Profile {
                identity: switch_core::Identity {
                    subject: name.into(),
                    workspace: "test".into(),
                },
                email: format!(
                    "{}@example.com",
                    name.split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_lowercase()
                ),
                nickname: name.into(),
                plan: plan.into(),
            },
        )?;
    }
    Ok(dir)
}
