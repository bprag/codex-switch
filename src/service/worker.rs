//! Single owner of the store and outstanding login and launch operations.
use super::{Job, Reply, Snapshot};
use crate::{
    model::{Account, Query, Slot},
    profiles::{Launcher, Login, System},
    store::Store,
    vault::SystemVault,
};
use std::path::PathBuf;
use switch_core::{Fault, Result};

const RECENT_MENU_SIZE: usize = 8;

pub(super) struct Worker {
    pub(super) db: Store,
    launcher: Launcher,
    host: System,
    login: Option<Login>,
    current_slot: Option<Slot>,
    usage: Option<super::usage::Batch>,
    #[cfg(target_os = "macos")]
    usage_logins: crate::profiles::UsageLogins,
}

impl Worker {
    pub(super) fn start(parent: PathBuf, wake: Option<crate::profiles::Wake>) -> Result<Self> {
        let db = Store::open(&parent)?;
        db.reconcile(&SystemVault)?;
        Ok(Self {
            db,
            launcher: Launcher::with_wake(wake),
            host: System::default(),
            login: None,
            current_slot: None,
            usage: None,
            #[cfg(target_os = "macos")]
            usage_logins: Default::default(),
        })
    }

    pub(super) fn refresh_usage(
        &mut self,
        query: &Query,
        ids: Vec<String>,
        updates: async_channel::Sender<(String, Result<crate::model::Usage>)>,
    ) {
        drop(self.usage.take());
        if self.login.is_some() || self.launcher.busy() || self.db.available().is_err() {
            return;
        }
        if let Ok((rows, _)) = self.db.list(query) {
            self.usage = super::usage::Batch::start(
                rows,
                ids,
                updates,
                #[cfg(target_os = "macos")]
                self.usage_logins.clone(),
            );
        }
    }

    // Only poll work explicitly started by the user.
    pub(super) fn poll(&mut self) -> Option<Reply> {
        if let Some(login) = &mut self.login {
            let result = login.poll(&mut self.db)?;
            self.login = None;
            return Some(Reply::LoginDone(result));
        }
        let before = self.launcher.stage();
        if let Some(result) = self.launcher.poll_host(&mut self.db, &self.host) {
            self.host = System::default();
            return Some(Reply::ProfileDone(result));
        }
        (before != self.launcher.stage()).then_some(Reply::ProfileStarted)
    }

    pub(super) fn shutdown(mut self) {
        drop(self.usage.take());
        drop(self.login.take());
        let _ = self.db.shutdown();
    }

    pub(super) fn respond(&mut self, job: Job, query: &Query) -> Reply {
        drop(self.usage.take());
        let result = self.execute(job);
        if !self.launcher.busy() {
            self.host = System::default();
        }
        match self.snapshot(query) {
            Ok(snapshot) => Reply::Ready(Box::new(snapshot), result),
            Err(e) => {
                self.login = None;
                let _ = self.launcher.cancel(&mut self.db);
                self.host = System::default();
                Reply::Error(e)
            }
        }
    }

    fn execute(&mut self, job: Job) -> Result<&'static str> {
        if self.login.is_some() && !matches!(job, Job::List | Job::CancelLogin) {
            return Err(Fault::InProgress);
        }
        let msg = match job {
            Job::List | Job::InitialList => "",
            Job::Login => {
                if self.launcher.busy() {
                    return Err(Fault::InProgress);
                }
                self.db.available()?;
                self.login = Some(Login::start()?);
                ""
            }
            Job::CancelLogin => {
                if self.login.take().is_some() {
                    "已取消登录"
                } else {
                    ""
                }
            }
            Job::OpenCancellable(slot, cancelled) => {
                if self.launcher.busy() {
                    return Err(Fault::InProgress);
                }
                self.host = System::for_switch(cancelled);
                #[cfg(target_os = "macos")]
                {
                    self.host.usage_logins = self.usage_logins.clone();
                }
                self.launcher.open(&mut self.db, &self.host, slot)?
            }
            Job::Remark(id, value) => {
                self.db.remark(&id, &value)?;
                "备注已更新"
            }
            Job::Remove(id) => {
                self.db.delete(&id, &SystemVault)?;
                #[cfg(target_os = "macos")]
                self.usage_logins.clear();
                "已移除本地资料，Codex 登录保持不变"
            }
            Job::Poll | Job::Usage(..) | Job::SaveTheme(_) => unreachable!(),
        };
        Ok(msg)
    }

    fn snapshot(&mut self, q: &Query) -> Result<Snapshot> {
        let _span = crate::perf::span("worker.snapshot");
        let (rows, count) = self.db.list(q)?;
        // Search only filters the window, never the tray.
        let unfiltered;
        let candidates = if q.search.is_empty() {
            &rows
        } else {
            unfiltered = self.db.list(&Query::default())?.0;
            &unfiltered
        };
        // The login file moves before the launch is confirmed. Keep the last
        // confirmed slot for both the checkmark and menu order during a switch.
        if !self.launcher.busy() {
            self.current_slot = if candidates.iter().any(Account::was_active) {
                crate::profiles::current_login()
            } else {
                None
            };
        }
        let mut snapshot = Snapshot {
            current_slot: self.current_slot,
            switching: self.launcher.stage(),
            logging_in: self.login.is_some(),
            pending: !self.launcher.busy() && self.db.has_pending_operation()?,
            count,
            ..Default::default()
        };
        snapshot.menu = recent_menu(&snapshot, candidates);
        snapshot.rows = rows;
        Ok(snapshot)
    }
}

// Store::list returns the most recent switches first. Pin the current account
// before applying the cap, even when it falls outside the first eight rows.
fn recent_menu(snapshot: &Snapshot, accounts: &[Account]) -> Vec<Account> {
    let current = accounts.iter().find(|a| snapshot.is_current(a));
    current
        .into_iter()
        .chain(
            accounts
                .iter()
                .filter(|a| a.slot.is_some() && current.is_none_or(|active| active.id != a.id)),
        )
        .take(RECENT_MENU_SIZE)
        .cloned()
        .collect()
}
