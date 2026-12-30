//! Process evidence, the decision it permits, and the native adapter contract.
use crate::{
    model::Slot,
    platform::{DesktopState, Diagnostic},
};
use std::sync::mpsc;
use switch_core::{Fault, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Observation {
    pub state: DesktopState,
    pub slot: Option<Slot>,
    pub(crate) pid: Option<i32>,
    pub(crate) started: Option<u64>,
}

impl Observation {
    pub fn action(self) -> Result<Action> {
        match self.state {
            DesktopState::NotRunning => Ok(Action::Start),
            DesktopState::Running
                if self.pid.is_some_and(|pid| pid > 0) && self.started.is_some() =>
            {
                Ok(Action::Quit)
            }
            _ => Err(Fault::DesktopChanged),
        }
    }
}

#[derive(PartialEq, Eq, Debug)]
pub enum Action {
    Start,
    Quit,
}

pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;
pub type Receipt = mpsc::Receiver<Result<i32>>;

pub trait Host {
    fn check_cancelled(&self) -> Result<()> {
        Ok(())
    }
    fn inspect(&self, slots: &[Slot]) -> Observation;
    /// Opening any account restarts the verified process, regardless of its profile.
    fn inspect_process(&self) -> Observation {
        self.inspect(&[])
    }
    fn prepare(&self, slot: Slot) -> Result<()>;
    fn probe(&self, slot: Slot) -> Result<Diagnostic>;
    fn preflight_login(&self, slot: Slot) -> Result<Diagnostic> {
        self.probe(slot)
    }
    fn request_quit(&self, current: Observation) -> Result<()>;
    fn launch(&self, target: Slot) -> Result<Receipt>;
    /// A host may overlap independent preparation with this check, never the launch.
    fn launch_after(
        &self,
        target: Slot,
        _wake: Option<Wake>,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<Receipt>
    where
        Self: Sized,
    {
        check()?;
        self.launch(target)
    }
    fn select_login(&self, slot: Slot) -> Result<Slot>;
}

// Disconnecting the sole sender wakes both concurrent probes. Each switch
// has its own channel so a late cancellation cannot affect the next one.
pub type Cancelled = crossbeam_channel::Receiver<std::convert::Infallible>;

pub struct System {
    pub(crate) cancelled: Cancelled,
    #[cfg(windows)]
    pub(super) switching: bool,
    #[cfg(target_os = "macos")]
    pub(super) cli: Option<std::sync::Arc<crate::platform::SwitchCli>>,
    #[cfg(target_os = "macos")]
    pub(super) login: std::sync::Arc<std::sync::Mutex<Option<super::reuse::CheckedLogin>>>,
    #[cfg(target_os = "macos")]
    pub(crate) usage_logins: super::UsageLogins,
}

impl Default for System {
    fn default() -> Self {
        Self {
            cancelled: crossbeam_channel::never(),
            #[cfg(windows)]
            switching: false,
            #[cfg(target_os = "macos")]
            cli: None,
            #[cfg(target_os = "macos")]
            login: Default::default(),
            #[cfg(target_os = "macos")]
            usage_logins: Default::default(),
        }
    }
}

impl System {
    pub(crate) fn for_switch(cancelled: Cancelled) -> Self {
        Self {
            cancelled,
            #[cfg(windows)]
            switching: true,
            #[cfg(target_os = "macos")]
            cli: Some(crate::platform::SwitchCli::recent()),
            #[cfg(target_os = "macos")]
            login: Default::default(),
            #[cfg(target_os = "macos")]
            usage_logins: Default::default(),
        }
    }

    pub(super) fn verified_cli(&self) -> Result<crate::platform::VerifiedCli> {
        #[cfg(windows)]
        return crate::platform::VerifiedCli::check();
        #[cfg(target_os = "macos")]
        match &self.cli {
            Some(cli) => cli.check(),
            None => crate::platform::VerifiedCli::check(),
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        match self.cancelled.try_recv() {
            Err(crossbeam_channel::TryRecvError::Empty) => Ok(()),
            _ => Err(Fault::SwitchCancelled),
        }
    }
}
