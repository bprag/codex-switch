//! Single owner of the store and outstanding login and launch operations.
use super::{Job, Reply, Snapshot};
use crate::{
    model::Query,
    platform::Native,
    profiles::{Launcher, Login, System},
    store::Store,
    vault::SystemVault,
};
use std::path::PathBuf;
use switch_core::{Fault, Outcome, Result};

pub(super) struct Worker {
    db: Store,
    launcher: Launcher,
    host: System,
    login: Option<Login>,
    #[cfg(target_os = "macos")]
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
            #[cfg(target_os = "macos")]
            usage: None,
            #[cfg(target_os = "macos")]
            usage_logins: Default::default(),
        })
    }

    #[cfg(target_os = "macos")]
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
        if let Ok(rows) = self.db.page(query) {
            self.usage = super::usage::Batch::start(rows, ids, updates, self.usage_logins.clone());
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
        #[cfg(target_os = "macos")]
        drop(self.usage.take());
        drop(self.login.take());
        let _ = self.db.shutdown();
    }

    pub(super) fn respond(&mut self, job: Job, query: &Query) -> Reply {
        #[cfg(target_os = "macos")]
        drop(self.usage.take());
        let result = self.execute(job);
        let hide = matches!(result, Ok((_, true)));
        if !self.launcher.busy() {
            self.host = System::default();
        }
        match self.snapshot(query) {
            Ok(snapshot) => Reply::Ready(Box::new(snapshot), result.map(|(msg, _)| msg), hide),
            Err(e) => {
                self.login = None;
                let _ = self.launcher.cancel(&mut self.db);
                self.host = System::default();
                Reply::Error(e)
            }
        }
    }

    fn execute(&mut self, job: Job) -> Result<(&'static str, bool)> {
        if self.login.is_some() && !matches!(job, Job::List | Job::CancelLogin) {
            return Err(Fault::InProgress);
        }
        let msg = match job {
            Job::List => "",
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
            Job::OpenCancellable(slot, login, cancelled) => {
                if self.launcher.busy() {
                    return Err(Fault::InProgress);
                }
                self.host = System::for_switch(cancelled);
                #[cfg(target_os = "macos")]
                if !login {
                    self.host.usage_logins = self.usage_logins.clone();
                }
                self.launcher.open(&mut self.db, &self.host, slot, login)?
            }
            Job::CancelOpen if !self.launcher.busy() => "",
            Job::CancelOpen => {
                self.launcher.cancel(&mut self.db)?;
                "已停止等待。已发出的退出或启动请求无法撤回。"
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
            Job::Desktop(action, id) => {
                let result = self.db.run(&mut Native, action, id.as_deref())?;
                let hide = result.hide_window(true);
                return Ok((
                    match result {
                        Outcome::Closed => "客户端已退出",
                        Outcome::Authorized(_) => "授权已确认",
                        Outcome::Switched => "已完成切换",
                        Outcome::Focused => "已唤醒当前账号",
                    },
                    hide,
                ));
            }
            Job::Poll | Job::Usage(..) => unreachable!(),
        };
        Ok((msg, false))
    }

    fn snapshot(&mut self, q: &Query) -> Result<Snapshot> {
        let _span = crate::perf::span("worker.snapshot");
        let (rows, count) = self.db.list(q)?;
        // The tray always shows the first recent page, independent of the current search.
        let menu = if q.page == 0 && q.search.is_empty() {
            rows.clone()
        } else {
            self.db.page(&Query::default())?
        };
        Ok(Snapshot {
            #[cfg(target_os = "macos")]
            current_slot: if !self.launcher.busy()
                && rows.iter().chain(&menu).any(|a| a.opened.is_some())
            {
                crate::profiles::current_login()
            } else {
                None
            },
            #[cfg(windows)]
            current_slot: None,
            rows,
            count,
            menu,
            switching: self.launcher.stage(),
            logging_in: self.login.is_some(),
            pending: !self.launcher.busy() && self.db.recover(false)?,
        })
    }
}
