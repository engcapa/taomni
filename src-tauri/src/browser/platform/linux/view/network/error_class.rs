//! Classify actual GTK network failures without changing native trust policy.
use super::*;
use gtk::gio;
mod transport;

pub(super) fn classify_load_failure(error: &glib::Error) -> LoadFailureKind {
    if error.matches::<NetworkError>(NetworkError::Cancelled) {
        return LoadFailureKind::Cancelled;
    }
    if error.matches::<PolicyError>(PolicyError::FrameLoadInterruptedByPolicyChange) {
        return LoadFailureKind::Policy;
    }
    if error.domain() == PolicyError::quark() {
        return LoadFailureKind::Policy;
    }
    if error.matches::<NetworkError>(NetworkError::UnknownProtocol) {
        return LoadFailureKind::UnknownProtocol;
    }
    transport::classify(error)
}
