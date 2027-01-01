//! There is no generic renderer-provided switch or service-side grant.
//! Bind purpose when decoding the command and retain it in the same owner
//! used for the pending state, consent journal and final publication.
use super::{Action, Proof, Target};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Intent {
    Enable,
    DisableImage,
    DisableEditor,
    DisablePdf,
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
            Self::ReviewDisableEditor {}
            | Self::CancelDisableEditor {}
            | Self::DisableEditor { .. } => Intent::DisableEditor,
            Self::ReviewDisablePdf {} | Self::CancelDisablePdf {} | Self::DisablePdf { .. } => {
                Intent::DisablePdf
            }
        }
    }
}

impl Intent {
    pub(super) fn before(self) -> bool {
        self != Self::Enable
    }
    pub(super) fn supports(self, target: Target) -> bool {
        match self {
            Self::Enable => true,
            Self::DisableImage => target == Target::Image,
            Self::DisableEditor => target.editor_disable(),
            Self::DisablePdf => target == Target::Pdf,
        }
    }
    pub(super) fn policy(self) -> &'static str {
        match self {
            Self::Enable => "enable",
            Self::DisableImage | Self::DisableEditor | Self::DisablePdf => "disable",
        }
    }
    pub(super) fn review(self) -> &'static str {
        match self {
            Self::Enable => "review",
            Self::DisableImage => "reviewDisable",
            Self::DisableEditor => "reviewDisableEditor",
            Self::DisablePdf => "reviewDisablePdf",
        }
    }
    pub(super) fn cancelled(self) -> &'static str {
        match self {
            Self::Enable => "cancelled",
            Self::DisableImage => "cancelledDisable",
            Self::DisableEditor => "cancelledDisableEditor",
            Self::DisablePdf => "cancelledDisablePdf",
        }
    }
    pub(super) fn observed_status(self) -> &'static str {
        match self {
            Self::Enable => "activated",
            Self::DisableImage => "deactivated",
            Self::DisableEditor => "deactivatedEditor",
            Self::DisablePdf => "deactivatedPdf",
        }
    }
    pub(super) fn observed(self, original: &Proof, fresh: &Proof) -> bool {
        match self {
            Self::Enable => original.observed_enabled(fresh),
            Self::DisableImage | Self::DisableEditor | Self::DisablePdf => {
                original.observed_disabled(fresh)
            }
        }
    }
}
