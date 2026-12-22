//! Classify actual GTK network failures without changing native trust policy.
use super::*;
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
    let message = error.message().to_ascii_lowercase();
    if message.contains("timed out") || message.contains("timeout") {
        return LoadFailureKind::Timeout;
    }
    if message.contains("proxy") {
        return LoadFailureKind::Proxy;
    }
    if message.contains("tls")
        || message.contains("certificate")
        || message.contains("ssl")
        || message.contains("handshake")
    {
        return LoadFailureKind::Tls;
    }
    LoadFailureKind::Network
}
