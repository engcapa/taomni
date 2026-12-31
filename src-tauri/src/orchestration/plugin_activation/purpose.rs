//! There is no generic renderer-provided switch or service-side grant.
//! Bind purpose when decoding the command and retain it in the same owner
//! used for the pending state, consent journal and final publication.
use super::{Action, Proof, Target};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Intent {
    Enable,
    DisableImage,
}

impl Action {
    pub(super) fn intent(&self) -> Intent {
        match self {
            Self::Inspect {} | Self::Review {} | Self::Cancel {} | Self::Enable { .. } => {
                Intent::Enable
            }
            Self::ReviewDisable {} | Self::CancelDisable {} | Self::Disable { .. } => {
                Intent::DisableImage
            }
        }
    }
}

impl Intent {
    pub(super) fn before(self) -> bool {
        self == Self::DisableImage
    }
    pub(super) fn supports(self, target: Target) -> bool {
        self == Self::Enable || target == Target::Image
    }
    pub(super) fn policy(self) -> &'static str {
        match self {
            Self::Enable => "enable",
            Self::DisableImage => "disable",
        }
    }
    pub(super) fn review(self) -> &'static str {
        match self {
            Self::Enable => "review",
            Self::DisableImage => "reviewDisable",
        }
    }
    pub(super) fn cancelled(self) -> &'static str {
        match self {
            Self::Enable => "cancelled",
            Self::DisableImage => "cancelledDisable",
        }
    }
    pub(super) fn observed_status(self) -> &'static str {
        match self {
            Self::Enable => "activated",
            Self::DisableImage => "deactivated",
        }
    }
    pub(super) fn observed(self, original: &Proof, fresh: &Proof) -> bool {
        match self {
            Self::Enable => original.observed_enabled(fresh),
            Self::DisableImage => original.observed_disabled(fresh),
        }
    }
}
