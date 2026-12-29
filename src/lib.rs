//! Codex Switch application library.
//!
//! UI clients use [`service::Client`] and [`model`]. The service owns the
//! mutable store and delegates native actions to the profile and desktop adapters.
#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
)))]
compile_error!("Codex Switch supports macOS arm64 and Windows x64 only");

mod files;
pub mod model;
pub mod perf;
pub mod platform;
pub mod profiles;
pub mod service;
pub mod store;
pub mod vault;

use switch_core::{Fault, Result};

trait Safe<T> {
    fn safe(self) -> Result<T>;
}
impl<T, E> Safe<T> for std::result::Result<T, E> {
    fn safe(self) -> Result<T> {
        self.map_err(|_| Fault::Store)
    }
}
