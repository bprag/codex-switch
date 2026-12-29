//! Fetch one page sequentially. The service owns the batch so it can stop
//! and reap our private CLI before a foreground command moves a login.
use crate::{
    model::{Account, Usage},
    profiles::UsageLogins,
};
use async_channel::Sender;
use std::thread;
use switch_core::{Fault, Result};

pub(super) struct Batch {
    cancel: Option<crossbeam_channel::Sender<std::convert::Infallible>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Batch {
    pub(super) fn start(
        rows: Vec<Account>,
        ids: Vec<String>,
        updates: Sender<(String, Result<Usage>)>,
        logins: UsageLogins,
    ) -> Option<Self> {
        let (cancel, cancelled) = crossbeam_channel::bounded(0);
        let thread = thread::Builder::new()
            .name("usage".into())
            .spawn(move || {
                for row in rows {
                    if updates.is_closed()
                        || matches!(
                            cancelled.try_recv(),
                            Err(crossbeam_channel::TryRecvError::Disconnected)
                        )
                    {
                        break;
                    }
                    if !row.bound() || !ids.contains(&row.id) {
                        continue;
                    }
                    let Some(slot) = row.slot else { continue };
                    let result = logins.read_usage(slot, row.identity, &cancelled);
                    if result == Err(Fault::SwitchCancelled)
                        || updates.try_send((row.id, result)).is_err()
                    {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            cancel: Some(cancel),
            thread: Some(thread),
        })
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        drop(self.cancel.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
