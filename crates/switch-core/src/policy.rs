//! Ordered authorization, focus, exit and launch decisions.
use crate::{Action, Desktop, Fault, Identity, Limits, Outcome, Phase, Presence, Result, Work};
use std::time::{Duration, Instant};

fn timed<T>(
    duration: Duration,
    error: Fault,
    call: impl FnOnce(Instant) -> Result<T>,
) -> Result<T> {
    let end = Instant::now()
        .checked_add(duration)
        .ok_or(Fault::Uncalibrated)?;
    let value = call(end);
    if Instant::now() >= end {
        Err(error)
    } else {
        value
    }
}

fn require_absent(desktop: &mut impl Desktop) -> Result<()> {
    match desktop.inspect()? {
        Presence::Absent => Ok(()),
        Presence::Unknown => Err(Fault::TaskUnknown),
        _ => Err(Fault::ForeignInstance),
    }
}

/// Persist each intent **before** touching the desktop. Never retry side effects here.
pub fn execute<D: Desktop>(
    desktop: &mut D,
    action: Action,
    target: Option<&Identity>,
    limits: Option<Limits>,
    mut record: impl FnMut(Phase) -> Result<()>,
) -> Result<Outcome> {
    use Action::*;
    use Fault::*;
    let source = match desktop.inspect()? {
        Presence::Unknown => return Err(TaskUnknown),
        Presence::Foreign => return Err(ForeignInstance),
        Presence::Owned(app) if app.identity.complete() => Some(app),
        Presence::Owned(_) => return Err(MissingIdentity),
        Presence::Absent => None,
    };
    if matches!(action, Switch | Reauthorize) != target.is_some()
        || target.is_some_and(|id| !id.complete())
    {
        return Err(MissingIdentity);
    }
    if action == Close && source.is_none() {
        return Ok(Outcome::Closed);
    }
    record(Phase::Prepare)?;
    if action == Switch {
        let id = target.ok_or(MissingIdentity)?;
        if let Some(app) = &source
            && app.identity == *id
        {
            record(Phase::FocusIntent)?;
            desktop.focus(app)?;
            return Ok(Outcome::Focused);
        }
        desktop.preflight(id)?;
    }
    if let Some(app) = source {
        desktop.retained(&app.identity)?;
        record(Phase::Guard)?;
        let permit = match desktop.work(&app) {
            Work::Idle(permit) => permit,
            Work::Busy => return Err(TaskBusy),
            Work::Unknown => return Err(TaskUnknown),
        };
        let timeout = limits.ok_or(Uncalibrated)?.quit;
        record(Phase::QuitIntent)?;
        timed(timeout, QuitTimeout, |end| {
            desktop.quit_if_idle(permit, end)
        })?;
        require_absent(desktop)?;
        record(Phase::SourceClosed)?;
        desktop.retained(&app.identity)?;
    }
    if action == Close {
        return Ok(Outcome::Closed);
    }
    require_absent(desktop)?;
    if matches!(action, Add | Reauthorize) {
        record(Phase::LoginIntent)?;
        let actual = desktop.authorize(target)?;
        if !actual.complete() || target.is_some_and(|id| *id != actual) {
            return Err(IdentityMismatch);
        }
        return Ok(Outcome::Authorized(actual));
    }
    let limits = limits.ok_or(Uncalibrated)?;
    let target = target.ok_or(MissingIdentity)?;
    desktop.preflight(target)?;
    require_absent(desktop)?;
    record(Phase::LaunchIntent)?;
    let receipt = timed(limits.launch, LaunchTimeout, |end| {
        desktop.launch_silent(target, end)
    })?;
    record(Phase::Verify)?;
    let actual = timed(limits.verify, VerifyTimeout, |end| {
        desktop.verify(receipt, end)
    })?;
    if actual.generation != receipt || actual.identity != *target {
        return Err(IdentityMismatch);
    }
    Ok(Outcome::Switched)
}
