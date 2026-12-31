//! Fixed, owner-reviewed kernel registration metadata. No terminal access,
//! session lookup, device node, device configuration or transport.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(test, target_os = "linux"))]
mod registry;

pub(crate) const LIMIT: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Unavailable,
    Changed,
    Limit,
    Revoked,
}

pub(crate) struct Inventory {
    pub(crate) names: Vec<String>,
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
