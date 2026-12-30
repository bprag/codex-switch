//! Commands and snapshots shared by the window and the tray.
use crate::{
    model::{Account, Slot, ThemePreference, Usage},
    profiles::Stage,
};
use async_channel::Sender;
use switch_core::{Fault, Result};

pub enum Job {
    InitialList,
    List,
    SaveTheme(ThemePreference),
    /// Usage updates use their own channel, independent of foreground replies.
    Usage(Vec<String>, Sender<(String, Result<Usage>)>),
    Login,
    CancelLogin,
    OpenCancellable(Slot, crate::profiles::Cancelled),
    Poll,
    Remark(String, String),
    Remove(String),
}

#[derive(Default)]
pub struct Snapshot {
    pub rows: Vec<Account>,
    pub menu: Vec<Account>,
    pub count: usize,
    pub current_slot: Option<Slot>,
    pub switching: Option<Stage>,
    pub logging_in: bool,
    pub pending: bool,
}

pub enum Reply {
    Imported,
    ThemeSaveFailed,
    LoginDone(Result<()>),
    ProfileStarted,
    ProfileDone(Result<&'static str>),
    Ready(Box<Snapshot>, Result<&'static str>),
    Error(Fault),
}

impl Snapshot {
    pub fn is_current(&self, account: &Account) -> bool {
        self.current_slot.is_some()
            && self.current_slot == account.slot
            && account.bound()
            && account.was_active()
            && account.error.is_none()
            && !self.pending
    }

    pub fn needs_poll(&self) -> bool {
        self.logging_in || self.switching.is_some()
    }
}
