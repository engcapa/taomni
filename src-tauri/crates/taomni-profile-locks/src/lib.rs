//! Shared OS leases, without Tauri, business state or an async runtime.
//!
//! Lock paths deliberately match the existing core profile lock. Hold a
//! ProfileUseLease until *all* owned data handles are closed; a host owns its
//! own lease so a core crash cannot expose a still-running writer to restore.
//! Locks coordinate cooperating processes; they are not a filesystem sandbox.

#[cfg(any(windows, test))]
mod committed_journal;
mod lease;
#[cfg(any(windows, test))]
mod lease_batches;
mod paths;
#[cfg(any(windows, test))]
mod previous_agent;
#[cfg(any(windows, test))]
mod profile_inventory;
#[cfg(any(windows, test))]
mod restore_parent;
#[cfg(any(windows, test))]
mod safety_copy;
#[cfg(any(windows, test))]
mod staged_archive;
mod wait;

#[cfg(windows)]
pub mod windows_identity;
#[cfg(windows)]
pub mod windows_private_files;

pub use lease::{
    LegacyDesktopLease, LegacyUpgradeLease, PluginDataLease, ProfileRestoreLease,
    ProfileStateLease, ProfileUseLease, VaultOperationLease,
};
pub use paths::{PluginSlug, ProfileRoot};
pub use wait::{LeaseError, LeaseKind, WaitControl};

#[cfg(test)]
mod tests;
