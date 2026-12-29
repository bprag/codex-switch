//! Application boundary. The worker serializes foreground commands and publishes snapshots.
mod bootstrap;
mod protocol;
#[cfg(target_os = "macos")]
mod usage;
mod worker;

pub use bootstrap::cleanup;
#[cfg(debug_assertions)]
pub use bootstrap::preview;
pub use protocol::{Job, Reply, Snapshot};

use crate::{
    model::Query,
    perf::{self, Trace},
};
use async_channel::{Receiver, Sender};
use std::{path::PathBuf, thread};
use switch_core::{Fault, Result};
use worker::Worker;

type Request = (Job, Query, Trace, perf::Span);

/// Window-facing API. Query snapshots travel with commands, never with poll or shutdown calls.
#[derive(Clone)]
pub struct Client {
    jobs: Sender<Request>,
    replies: async_channel::WeakReceiver<Reply>,
    stopped: Receiver<()>,
}

impl Client {
    pub fn connect(parent: PathBuf) -> (Self, Receiver<Reply>) {
        let (jobs, replies, stopped) = start_worker(parent);
        (
            Self {
                jobs,
                replies: replies.downgrade(),
                stopped,
            },
            replies,
        )
    }

    pub fn submit(&self, job: Job, query: &Query) -> Result<()> {
        self.jobs
            .try_send((
                job,
                query.clone(),
                perf::current(),
                perf::span("wait.worker_queue"),
            ))
            .map_err(|_| Fault::Store)
    }

    pub fn poll(&self) {
        // A slow probe must not fill the queue ahead of cancel or shutdown.
        if self.jobs.is_empty() {
            let _ = self.jobs.try_send((
                Job::Poll,
                Query::default(),
                perf::current(),
                perf::span("wait.poll_queue"),
            ));
        }
    }

    /// Stop accepting work, then drain accepted commands even if the window
    /// has stopped consuming snapshots. Do not hold the window receiver alive.
    pub async fn shutdown(&self) {
        self.jobs.close();
        if let Some(replies) = self.replies.upgrade() {
            while replies.recv().await.is_ok() {}
        }
        let _ = self.stopped.recv().await;
    }
}

fn start_worker(parent: PathBuf) -> (Sender<Request>, Receiver<Reply>, Receiver<()>) {
    let (tx, rx) = async_channel::bounded::<Request>(8);
    // Callback only enqueues a check. All validation and state transitions
    // stay on the single worker. A weak sender cannot keep it alive at exit.
    let wake = Some({
        let jobs = tx.downgrade();
        std::sync::Arc::new(move || {
            if let Some(jobs) = jobs.upgrade()
                && jobs.is_empty()
            {
                let _ = jobs.try_send((
                    Job::Poll,
                    Query::default(),
                    perf::current(),
                    perf::span("wait.callback_queue"),
                ));
            }
        }) as crate::profiles::Wake
    });
    let (out, replies) = async_channel::bounded(8);
    let (finished, stopped) = async_channel::bounded::<()>(1);
    thread::spawn(move || {
        // Closing the channel wakes every shutdown waiter, including on error.
        let _finished = finished;
        let mut worker = match Worker::start(parent, wake) {
            Ok(worker) => worker,
            Err(e) => {
                let _ = out.send_blocking(Reply::Error(e));
                return;
            }
        };
        while let Ok((job, q, trace, queue)) = rx.recv_blocking() {
            drop(queue);
            let _context = trace.enter();
            let _job = perf::span("worker.job");
            let reply = match job {
                Job::Usage(ids, updates) => {
                    #[cfg(target_os = "macos")]
                    worker.refresh_usage(&q, ids, updates);
                    #[cfg(windows)]
                    drop((ids, updates));
                    continue;
                }
                Job::Poll => match worker.poll() {
                    Some(reply) => reply,
                    None => continue,
                },
                _ => worker.respond(job, &q),
            };
            if trace.enabled() {
                match &reply {
                    Reply::ProfileDone(Err(error))
                    | Reply::Ready(_, Err(error), _)
                    | Reply::Error(error) => trace.mark(match error {
                        Fault::SwitchCancelled => "profile.cancelled",
                        Fault::QuitTimeout => "error.quit_timeout",
                        Fault::LaunchTimeout => "error.launch_timeout",
                        Fault::Probe => "error.probe",
                        Fault::IdentityMismatch => "error.identity",
                        Fault::LoginBusy => "error.login_busy",
                        Fault::ProfileMismatch => "error.profile_mismatch",
                        Fault::DesktopChanged => "error.desktop_changed",
                        Fault::LaunchFailed => "error.launch_failed",
                        Fault::NotBound => "error.not_bound",
                        _ => "error.other",
                    }),
                    _ => {}
                }
            }
            trace.mark("worker.reply");
            if perf::timed("wait.reply_send", || out.send_blocking(reply)).is_err() {
                // The window can disappear before its shutdown hook runs.
                // Reject new jobs but finish the commands it already accepted.
                rx.close();
            }
        }
        worker.shutdown();
    });
    (tx, replies, stopped)
}
