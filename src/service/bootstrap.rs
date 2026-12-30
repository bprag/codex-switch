//! Storage operations used while the UI worker is stopped.
use crate::{files::Directory, model::ThemePreference, store::Store, vault::SystemVault};
use std::path::Path;
use switch_core::{Fault, Result};

/// Read before creating the window so a saved override applies to the first frame.
pub fn load_theme(parent: &Path) -> ThemePreference {
    Directory::read_theme(parent).unwrap_or_default()
}

pub fn cleanup(parent: &Path) -> Result<()> {
    match parent.join("CodexSwitch").symlink_metadata() {
        Ok(_) => Store::open(parent)?.cleanup(&SystemVault)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => return Err(Fault::Cleanup),
    }
    Ok(())
}

/// Called under the single-instance lock, after all usage probes and the
/// database worker have stopped. Never derive profile paths from a DB row.
pub fn cleanup_for_uninstall() -> Result<()> {
    cleanup_at(
        &crate::platform::parent()?,
        &crate::profiles::cleanup::home()?,
    )
}

fn cleanup_at(parent: &Path, home: &Path) -> Result<()> {
    let profiles = crate::profiles::cleanup::Profiles::inspect(home)?;
    cleanup(parent)?;
    if let Some(profiles) = profiles {
        profiles.clear()?;
    }
    Ok(())
}

#[cfg(debug_assertions)]
pub fn preview() -> Result<tempfile::TempDir> {
    use crate::model::{Profile, Slot};
    use uuid::Uuid;

    let dir = tempfile::tempdir().map_err(|_| Fault::Store)?;
    let mut store = Store::open(dir.path())?;
    for n in 1..=1000 {
        let (name, mailbox, plan) = match n % 10 {
            1 => ("Luna Chen", "luna", "plus"),
            2 => ("", "michael.accounts+work", "pro"),
            3 => ("林晓", "xiaolin", "team"),
            4 => ("Alex Wu", "alex", "free"),
            5 => ("", "dev.customer.research+alice", "enterprise"),
            6 => ("Kai Lin", "kai", "pro"),
            7 => ("产品设计与跨团队协作项目专用账号", "design", "plus"),
            8 => ("", "qa", ""),
            9 => ("Sofia García", "sofia.garcia", "team"),
            _ => ("周宁", "ning", "business"),
        };
        // Stable synthetic slots keep adjacent cards in a predictable order.
        let id = Uuid::from_u128(n);
        store.save_login(
            Slot::Private(id),
            &Profile {
                identity: switch_core::Identity {
                    subject: format!("preview-{n:03}"),
                    workspace: "test".into(),
                },
                email: format!("{mailbox}{n:03}@example.com"),
                nickname: name.into(),
                plan: plan.into(),
            },
        )?;
        if n % 10 == 4 {
            store.remark(&id.to_string(), &format!("工作账号 · 项目 {n:03}"))?;
        }
    }
    Ok(dir)
}

#[cfg(all(test, debug_assertions))]
#[test]
fn preview_has_one_thousand_distinct_searchable_accounts() {
    use crate::model::Query;
    use std::collections::HashSet;

    let dir = preview().unwrap();
    let db = Store::open(dir.path()).unwrap();
    let (rows, count) = db.list(&Query::default()).unwrap();
    assert_eq!(count, 1000);
    let emails: HashSet<_> = rows.into_iter().map(|row| row.email).collect();
    assert_eq!(emails.len(), 1000);
    let (_, count) = db
        .list(&Query {
            search: "100@example.com".into(),
        })
        .unwrap();
    assert_eq!(count, 1);
}

#[cfg(test)]
mod uninstall_tests {
    use super::*;
    use crate::{files, model::folder};
    use std::{fs, path::PathBuf};
    use uuid::Uuid;

    fn private(path: &Path) {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(path).unwrap();
    }

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let db = Store::open(home).unwrap();
        db.save_theme(ThemePreference::Dark).unwrap();
        db.backup().unwrap();
        db.shutdown().unwrap();

        private(&home.join(".codex"));
        files::atomic(&home.join(".codex/auth.json"), b"live").unwrap();
        files::atomic(&home.join(".codex/state_5.sqlite"), b"history").unwrap();
        let root = home.join(".codex-switch");
        let active = Uuid::new_v4();
        // Include a removed account with no corresponding row in the database.
        for id in [active, Uuid::new_v4()] {
            let profile = root.join(folder(id));
            private(&profile.join("codex"));
            private(&profile.join("data"));
            files::atomic(&profile.join("data/Cookies"), b"private").unwrap();
            if id != active {
                files::atomic(&profile.join("codex/auth.json"), b"other").unwrap();
            }
        }
        private(&root.join("default"));
        files::atomic(&root.join("default/auth.json"), b"original").unwrap();
        files::atomic(&root.join("active-login"), active.to_string().as_bytes()).unwrap();
        (dir, root)
    }

    #[test]
    fn uninstall_removes_manager_and_parked_profiles_but_keeps_current_codex_home() {
        let (dir, root) = fixture();
        let home = dir.path();
        cleanup_at(home, home).unwrap();
        cleanup_at(home, home).unwrap();
        assert!(!home.join("CodexSwitch").exists());
        assert!(!root.exists());
        assert_eq!(fs::read(home.join(".codex/auth.json")).unwrap(), b"live");
        assert_eq!(
            fs::read(home.join(".codex/state_5.sqlite")).unwrap(),
            b"history"
        );
    }

    #[test]
    fn unrecognized_profile_blocks_cleanup_before_any_deletion() {
        let (dir, root) = fixture();
        let unknown = root.join("personal");
        fs::write(&unknown, b"keep").unwrap();
        assert_eq!(cleanup_at(dir.path(), dir.path()), Err(Fault::Cleanup));
        assert_eq!(fs::read(&unknown).unwrap(), b"keep");
        assert!(root.join("default/auth.json").exists());
        assert!(dir.path().join("CodexSwitch/theme.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn redirected_profile_is_never_used_for_cleanup() {
        let (dir, root) = fixture();
        let home = dir.path();
        let profile = root.join(folder(Uuid::new_v4()));
        private(&profile);
        std::os::unix::fs::symlink(home.join(".codex"), profile.join("codex")).unwrap();
        assert!(cleanup_at(home, home).is_err());
        assert_eq!(fs::read(home.join(".codex/auth.json")).unwrap(), b"live");
        assert!(home.join("CodexSwitch/theme.json").exists());
    }

    #[test]
    fn in_use_login_blocks_uninstall() {
        let (dir, root) = fixture();
        let _held = fs::File::open(root.join("default/auth.json")).unwrap();
        assert_eq!(cleanup_at(dir.path(), dir.path()), Err(Fault::LoginBusy));
        assert!(dir.path().join("CodexSwitch/theme.json").exists());
    }
}
