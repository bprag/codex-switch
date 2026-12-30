//! Account identity and errors shared across the application.
mod error;

pub use error::{Fault, Result};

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
