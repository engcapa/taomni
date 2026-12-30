//! Stable MFA request and response types used by the core and independent host.
pub mod models;
mod otp;
#[cfg(all(feature = "ssh-authentication", target_os = "linux"))]
pub mod ssh_authentication;
pub use otp::{OtpAlgorithm, OtpKind};

#[cfg(feature = "legacy-snapshot")]
pub mod legacy;

/// Reserved for the typed native Linux SSH broker. Never renderer-dispatched.
pub const SSH_TOTP_METHOD: &str = "mfa_ssh_totp_v1";
pub const ERR_KEY_MISSING: &str = "MFA_KEY_MISSING";
pub const ERR_KEY_MISMATCH: &str = "MFA_KEY_MISMATCH";
pub const ERR_INVALID_INPUT: &str = "MFA_INVALID_INPUT";
pub const ERR_NOT_FOUND: &str = "MFA_NOT_FOUND";
pub const INITIALIZATION_REQUIRED: &str = "MFA_INITIALIZATION_REQUIRED";
pub const LEGACY_MIGRATION_REQUIRED: &str = "MFA_LEGACY_MIGRATION_REQUIRED";
