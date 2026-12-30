//! Launch and login workflows. Only Host implementations touch the desktop.
pub(crate) mod cleanup;
mod host;
mod import;
mod launcher;
mod login;
#[cfg(target_os = "macos")]
mod mac;
mod paths;
#[cfg(target_os = "macos")]
mod reuse;
mod selection;
#[cfg(all(target_os = "macos", test))]
mod smoke;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

use crate::model::Slot;
pub use host::{Action, Cancelled, Host, Observation, Receipt, System, Wake};
pub(crate) use import::InitialImport;
pub use launcher::{Launcher, Stage};
pub(crate) use login::Login;
#[cfg(target_os = "macos")]
pub(crate) use reuse::UsageLogins;

#[cfg(target_os = "macos")]
use mac as native;
#[cfg(windows)]
use windows as native;
#[cfg(windows)]
pub(crate) use windows::read_usage;

pub(crate) fn current_login() -> Option<Slot> {
    selection::current_login(&native::home().ok()?)
}
