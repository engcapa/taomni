//! Local interface registration counters. No endpoints, sockets, interface
//! identifiers, addresses, driver operations or connection verdicts.
use crate::kernel_registry::Failure;
use serde::Serialize;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(test, target_os = "linux"))]
mod registry;

// Includes one positively identified and excluded loopback device.
pub(crate) const LIMIT: usize = 64;

#[derive(Default, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Counts {
    pub enabled: u8,
    pub disabled: u8,
    pub up: u8,
    pub down: u8,
    pub lower_layer_down: u8,
    pub dormant: u8,
    pub testing: u8,
    pub not_present: u8,
    pub unknown: u8,
}

impl Counts {
    // Only administratively enabled registrations contribute to the
    // operational-state breakdown. Unknown is never assumed to be down.
    pub(crate) fn valid(&self) -> bool {
        let subtotal: usize = [
            self.up,
            self.down,
            self.lower_layer_down,
            self.dormant,
            self.testing,
            self.not_present,
            self.unknown,
        ]
        .into_iter()
        .map(usize::from)
        .sum();
        subtotal == usize::from(self.enabled) && subtotal + usize::from(self.disabled) < LIMIT
    }
}

pub(crate) struct Inventory {
    pub(crate) counts: Counts,
    pub(crate) fingerprint: [u8; 32],
}

pub(crate) fn read(live: &dyn Fn() -> bool) -> Result<Inventory, Failure> {
    #[cfg(target_os = "linux")]
    {
        linux::read(live)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = live;
        Err(Failure::Unavailable)
    }
}
