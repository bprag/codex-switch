//! OS process boundaries and the official Codex protocol.
pub(crate) mod app_server;
#[cfg(target_os = "macos")]
mod bundle;
mod codex;
mod desktop;
#[cfg(test)]
mod probe;
mod process;
#[cfg(target_os = "macos")]
pub mod uninstall;
mod usage;
#[cfg(windows)]
pub(crate) mod windows;

pub(crate) use usage::read_usage;

#[cfg(windows)]
pub use process::Lock;
#[cfg(target_os = "macos")]
pub(crate) use process::{SwitchCli, command, verify_signature};
pub(crate) use process::{VerifiedCli, codex_command};
pub use process::{exclusive, parent};

#[cfg(target_os = "macos")]
pub(crate) use desktop::inspect_application;
pub use desktop::{DesktopState, desktop_state};

pub(crate) use codex::diagnose_file_login;
#[cfg(test)]
pub(crate) use codex::parse;
pub use codex::{CliLogin, Diagnostic};
