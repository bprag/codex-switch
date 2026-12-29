//! Desktop evidence and adapter contract.
use crate::{Identity, Result};
use std::time::Instant;

#[derive(Clone, PartialEq, Eq)]
pub struct Instance {
    /// Opaque proof tied to a process lifetime, user and connection generation, never a PID alone.
    pub generation: u64,
    pub identity: Identity,
}

pub enum Presence {
    Unknown,
    Foreign,
    Absent,
    Owned(Instance),
}

pub enum Work<P> {
    Busy,
    Unknown,
    Idle(P),
}

/// Only adapters with proven desktop support may return Owned, Absent or Idle.
/// Callbacks must enforce deadlines during I/O and reject stale generations.
pub trait Desktop {
    type Permit;
    fn inspect(&mut self) -> Result<Presence>;
    fn preflight(&mut self, target: &Identity) -> Result<()>;
    fn retained(&mut self, source: &Identity) -> Result<()>;
    fn work(&mut self, source: &Instance) -> Work<Self::Permit>;
    fn quit_if_idle(&mut self, permit: Self::Permit, deadline: Instant) -> Result<()>;
    fn focus(&mut self, source: &Instance) -> Result<()>;
    fn launch_silent(&mut self, target: &Identity, deadline: Instant) -> Result<u64>;
    fn verify(&mut self, generation: u64, deadline: Instant) -> Result<Instance>;
    /// Explicit user-initiated login only. The adapter must correlate the callback,
    /// verify the official saved binding, and check retention of previous bindings.
    fn authorize(&mut self, target: Option<&Identity>) -> Result<Identity>;
}
