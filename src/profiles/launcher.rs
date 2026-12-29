//! User-initiated profile switching. A quit request is never proof of exit.
use super::{Action, Host, Observation, Receipt, Slot};
use crate::{
    platform::DesktopState,
    store::{ProfileOperation, Store},
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use switch_core::{Fault, Identity, Result};

const QUIT_TIMEOUT: Duration = Duration::from_secs(20);
const OPEN_TIMEOUT: Duration = Duration::from_secs(90);

fn require_stopped(host: &impl Host) -> Result<()> {
    if host.inspect_process().state != DesktopState::NotRunning {
        return Err(Fault::DesktopChanged);
    }
    Ok(())
}

/// Confirm the checked login reached the shared root before launching.
/// A failed activation can only be reversed while the desktop is absent.
fn start_profile(
    host: &impl Host,
    slot: Slot,
    expected: &Option<Identity>,
    wake: Option<super::Wake>,
) -> Result<Step> {
    let _span = crate::perf::span("profile.start");
    require_stopped(host)?;
    host.check_cancelled()?;
    let previous = crate::perf::timed("profile.select", || host.select_login(slot))?;
    let check = || {
        let actual = crate::perf::timed("probe.shared", || host.probe(slot))?
            .current
            .map(|p| p.identity);
        if &actual != expected {
            return Err(Fault::IdentityMismatch);
        }
        host.check_cancelled()?;
        require_stopped(host)
    };
    let result = host
        .launch_after(slot, wake, check)
        .map(|receipt| Step::Opening {
            receipt,
            pid: None,
            previous,
        });
    if result.is_err() && previous != slot && require_stopped(host).is_ok() {
        crate::perf::timed("profile.rollback", || host.select_login(previous))?;
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Quitting,
    Opening,
}

enum Step {
    Quitting(Observation),
    Opening {
        receipt: Receipt,
        pid: Option<i32>,
        previous: Slot,
    },
}

struct Launch {
    op: ProfileOperation,
    slot: Slot,
    step: Step,
    expected: Option<Identity>,
    deadline: Instant,
}

#[derive(Default)]
pub struct Launcher {
    pending: Option<Launch>,
    wake: Option<super::Wake>,
    // NSWorkspace requests cannot be withdrawn. Do not change the login
    // again until the system has answered the abandoned request.
    outstanding: Option<Receipt>,
}

impl Launcher {
    pub(crate) fn with_wake(wake: Option<super::Wake>) -> Self {
        Self {
            wake,
            ..Self::default()
        }
    }

    fn retain_unanswered(&mut self, step: Step) {
        if let Step::Opening {
            receipt, pid: None, ..
        } = step
        {
            self.outstanding = Some(receipt);
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn stage(&self) -> Option<Stage> {
        Some(match self.pending.as_ref()?.step {
            Step::Quitting(_) => Stage::Quitting,
            Step::Opening { .. } => Stage::Opening,
        })
    }

    pub fn poll_host(&mut self, db: &mut Store, host: &impl Host) -> Option<Result<&'static str>> {
        self.poll_at(db, host, Instant::now())
    }

    pub(super) fn poll_at(
        &mut self,
        db: &mut Store,
        host: &impl Host,
        now: Instant,
    ) -> Option<Result<&'static str>> {
        let launch = self.pending.as_mut()?;
        let _span = crate::perf::span("profile.poll");
        let result = match launch.advance(db, host, now, &self.wake) {
            Ok(None) => return None,
            Ok(Some(message)) => Ok(message),
            Err(error) => {
                if error == Fault::LaunchFailed
                    && let Step::Opening { previous, .. } = launch.step
                    && previous != launch.slot
                    && require_stopped(host).is_ok()
                {
                    crate::perf::timed("profile.rollback", || host.select_login(previous))
                        .and(Err(error))
                } else {
                    Err(error)
                }
            }
        };
        let launch = self.pending.take()?;
        if matches!(result, Err(Fault::LaunchTimeout | Fault::SwitchCancelled)) {
            self.retain_unanswered(launch.step);
        }
        Some(db.slot_result(launch.op, result.map(drop)).and(result))
    }

    pub fn open(
        &mut self,
        db: &mut Store,
        host: &impl Host,
        slot: Slot,
        login: bool,
    ) -> Result<&'static str> {
        let _span = crate::perf::span("profile.open");
        if self.pending.is_some() {
            return Err(Fault::InProgress);
        }
        if let Some(receipt) = &self.outstanding {
            if matches!(receipt.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                return Err(Fault::InProgress);
            }
            self.outstanding = None;
        }
        host.check_cancelled()?;
        let expected = db.destination(slot)?;
        crate::perf::timed("fs.prepare", || host.prepare(slot))?;
        let current = host.inspect_process();
        let action = current.action()?;
        let actual = crate::perf::timed("probe.preflight", || host.preflight_login(slot))?
            .current
            .map(|p| p.identity);
        host.check_cancelled()?;
        if let Some(bound) = expected {
            match &actual {
                Some(id) if id.complete() && *id == bound => (),
                Some(_) => return Err(Fault::IdentityMismatch),
                None if login => (),
                None => return Err(Fault::LoginNotFound),
            }
        }
        // Never quit a replacement process that appeared during preflight.
        let observed = host.inspect_process();
        let quit = action == Action::Quit && observed == current;
        if !quit && observed.state != DesktopState::NotRunning {
            return Err(Fault::DesktopChanged);
        }
        let op = db.slot_intent(slot)?;
        let step = if quit {
            host.check_cancelled()
                .and_then(|_| crate::perf::timed("os.quit", || host.request_quit(current)))
                .map(|()| Step::Quitting(current))
        } else {
            start_profile(host, slot, &actual, self.wake.clone())
        };
        match step {
            Ok(step) => {
                let timeout = if quit { QUIT_TIMEOUT } else { OPEN_TIMEOUT };
                self.pending = Some(Launch {
                    op,
                    slot,
                    step,
                    expected: actual,
                    deadline: Instant::now() + timeout,
                });
                Ok("")
            }
            Err(e) => {
                db.slot_result(op, Err(e))?;
                Err(e)
            }
        }
    }

    pub fn cancel(&mut self, db: &mut Store) -> Result<()> {
        if let Some(launch) = self.pending.take() {
            crate::perf::current().mark("profile.cancelled");
            self.retain_unanswered(launch.step);
            db.slot_result(launch.op, Err(Fault::SwitchCancelled))?;
        }
        Ok(())
    }
}

impl Launch {
    fn advance(
        &mut self,
        db: &mut Store,
        host: &impl Host,
        now: Instant,
        wake: &Option<super::Wake>,
    ) -> Result<Option<&'static str>> {
        host.check_cancelled()?;
        if now >= self.deadline {
            return Err(match self.step {
                Step::Quitting(_) => Fault::QuitTimeout,
                Step::Opening { .. } => Fault::LaunchTimeout,
            });
        }
        match &mut self.step {
            Step::Quitting(previous) => {
                let obs = host.inspect_process();
                if obs.state != DesktopState::NotRunning {
                    crate::perf::current().mark("wait.exit");
                }
                match obs.state {
                    DesktopState::NotRunning => {
                        self.step = start_profile(host, self.slot, &self.expected, wake.clone())?;
                        self.deadline = Instant::now() + OPEN_TIMEOUT;
                    }
                    DesktopState::Running
                        if obs.pid == previous.pid && obs.started == previous.started => {}
                    // AppKit can temporarily lose the process during termination.
                    DesktopState::Unavailable | DesktopState::Checking => (),
                    _ => return Err(Fault::DesktopChanged),
                }
                Ok(None)
            }
            Step::Opening { receipt, pid, .. } => {
                use mpsc::TryRecvError;
                if pid.is_none() {
                    match receipt.try_recv() {
                        Ok(result) => {
                            crate::perf::current().mark("receipt.received");
                            *pid = Some(result?)
                        }
                        Err(TryRecvError::Empty) => {
                            crate::perf::current().mark("wait.receipt");
                            return Ok(None);
                        }
                        Err(TryRecvError::Disconnected) => return Err(Fault::LaunchFailed),
                    }
                }
                let slots = db.slots()?;
                let obs = host.inspect(&slots);
                match obs.state {
                    DesktopState::Running if obs.pid == *pid => match obs.slot {
                        Some(slot) if slot == self.slot => {
                            let actual =
                                crate::perf::timed("probe.final", || host.probe(self.slot))?
                                    .current
                                    .map(|p| p.identity);
                            let bound = db.destination(self.slot)?;
                            if host.inspect(&slots) != obs {
                                return Err(Fault::DesktopChanged);
                            }
                            host.check_cancelled()?;
                            if actual.is_none() && self.expected.is_none() {
                                return Ok(Some(
                                    "目标配置已打开，请在官方客户端完成登录并核对账号。",
                                ));
                            }
                            let expected = bound.as_ref().or(self.expected.as_ref());
                            if expected.is_some() && actual.as_ref() != expected {
                                return Err(Fault::IdentityMismatch);
                            }
                            Ok(Some(""))
                        }
                        None => {
                            crate::perf::current().mark("wait.storage");
                            Ok(None)
                        } // Storage may only open after entering Codex.
                        _ => Err(Fault::ProfileMismatch),
                    },
                    DesktopState::Starting | DesktopState::Checking => {
                        crate::perf::current().mark("wait.starting");
                        Ok(None)
                    }
                    DesktopState::NotRunning => Err(Fault::LaunchFailed),
                    _ => Err(Fault::ProfileMismatch),
                }
            }
        }
    }
}
