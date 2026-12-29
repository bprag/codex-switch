//! Desktop policy. A CLI observation can never become an owned desktop or an exit permit.
mod desktop;
mod error;
mod policy;

pub use desktop::{Desktop, Instance, Presence, Work};
pub use error::{Fault, Result};
pub use policy::execute;

use std::time::Duration;

#[derive(Clone, PartialEq, Eq)]
pub struct Identity {
    pub subject: String,
    pub workspace: String,
}

impl Identity {
    pub fn complete(&self) -> bool {
        !self.subject.trim().is_empty() && !self.workspace.trim().is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Add,
    Reauthorize,
    Switch,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Inspect,
    Prepare,
    Guard,
    FocusIntent,
    QuitIntent,
    SourceClosed,
    LaunchIntent,
    LoginIntent,
    Verify,
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub quit: Duration,
    pub launch: Duration,
    pub verify: Duration,
}

pub enum Outcome {
    Closed,
    Focused,
    Switched,
    Authorized(Identity),
}

impl Outcome {
    pub fn hide_window(&self, tray_healthy: bool) -> bool {
        tray_healthy && matches!(self, Self::Switched | Self::Focused)
    }
}
