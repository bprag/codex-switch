//! OS process boundaries and the official Codex protocol.
#[cfg(target_os = "macos")]
pub(crate) mod app_server;
#[cfg(target_os = "macos")]
mod bundle;
mod codex;
mod desktop;
#[cfg(test)]
mod probe;
mod process;
#[cfg(any(target_os = "macos", test))]
mod usage;

#[cfg(target_os = "macos")]
pub(crate) use usage::read_usage;

#[cfg(windows)]
pub use process::Lock;
#[cfg(target_os = "macos")]
pub(crate) use process::{SwitchCli, VerifiedCli, codex_command, command, verify_signature};
pub use process::{exclusive, parent};

#[cfg(target_os = "macos")]
pub(crate) use desktop::inspect_application;
pub use desktop::{DesktopState, Native, desktop_state};

#[cfg(target_os = "macos")]
pub(crate) use codex::diagnose_file_login;
#[cfg(test)]
pub(crate) use codex::parse;
pub use codex::{CliLogin, Diagnostic};
