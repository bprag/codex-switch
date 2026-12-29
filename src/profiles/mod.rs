//! Launch and login workflows. Only Host implementations touch the desktop.
mod host;
mod launcher;
mod login;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(any(target_os = "macos", test))]
mod paths;
#[cfg(target_os = "macos")]
mod reuse;
#[cfg(target_os = "macos")]
mod selection;
#[cfg(all(target_os = "macos", test))]
mod smoke;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

use crate::model::Slot;
pub use host::{Action, Cancelled, Host, Observation, Receipt, System, Wake};
pub use launcher::{Launcher, Stage};
pub(crate) use login::Login;
#[cfg(target_os = "macos")]
pub(crate) use reuse::UsageLogins;

#[cfg(target_os = "macos")]
pub(crate) fn current_login() -> Option<Slot> {
    selection::current_login(&mac::home().ok()?)
}
