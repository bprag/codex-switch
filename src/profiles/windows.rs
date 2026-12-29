use super::{Host, Observation, Receipt, Slot, System};
use crate::platform::{self, Diagnostic};
use switch_core::{Fault, Result};

impl Host for System {
    fn check_cancelled(&self) -> Result<()> {
        self.check()
    }
    fn inspect(&self, _: &[Slot]) -> Observation {
        Observation {
            state: platform::desktop_state(),
            ..Observation::default()
        }
    }
    fn prepare(&self, _: Slot) -> Result<()> {
        Err(Fault::Unsupported)
    }
    fn probe(&self, _: Slot) -> Result<Diagnostic> {
        Err(Fault::Unsupported)
    }
    fn launch(&self, _: Slot) -> Result<Receipt> {
        Err(Fault::Unsupported)
    }
}
