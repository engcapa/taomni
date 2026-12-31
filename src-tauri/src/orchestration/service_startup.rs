//! Only typed startup failures may offer offline recovery. Never expose
//! an underlying error, input path or ACL to a window via this route.
use super::{ErrorCode, OrchestrationError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Issue {
    WriterBusy,
    WindowsProfile,
}

pub(super) fn classify(message: &str, windows: bool) -> Option<Issue> {
    match message {
        "orch.error.writerBusy" => Some(Issue::WriterBusy),
        "orch.error.writerLock" | "orch.error.unsafeDatabaseProfile" if windows => {
            Some(Issue::WindowsProfile)
        }
        _ => None,
    }
}

pub(super) fn unavailable(label: &str, issue: Option<Issue>) -> OrchestrationError {
    let key = match (label, issue) {
        ("main", Some(Issue::WriterBusy)) => "orch.error.writerBusy",
        ("main", Some(Issue::WindowsProfile)) => "orch.error.windowsProfileReview",
        _ => "orch.error.runtimeUnavailable",
    };
    OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, key)
}

pub(super) fn subscription_failure(
    label: &str,
    error: OrchestrationError,
    windows: bool,
) -> OrchestrationError {
    match classify(&error.message_key, windows) {
        Some(issue) => unavailable(label, Some(issue)),
        None => error,
    }
}

#[cfg(test)]
mod tests {
    use super::super::OrchestrationService;
    use super::*;

    #[test]
    fn r1231_profile_guidance_never_includes_a_private_path_or_reaches_another_window() {
        for reason in ["orch.error.unsafeDatabaseProfile", "orch.error.writerLock"] {
            for label in ["main", "Main", "main-other", "detached", "worker", ""] {
                let mut original = OrchestrationError::new(ErrorCode::StoreBusy, true, reason);
                original.details =
                    Some(serde_json::json!({"path":r"C:\profile\db","owner":"owner"}));
                let error = subscription_failure(label, original, true);
                assert_eq!(error.code, ErrorCode::RuntimeUnavailable);
                assert!(!error.retryable);
                assert!(error.details.is_none());
                assert_eq!(
                    error.message_key,
                    if label == "main" {
                        "orch.error.windowsProfileReview"
                    } else {
                        "orch.error.runtimeUnavailable"
                    }
                );
            }
        }
        let busy = OrchestrationError::new(ErrorCode::StoreBusy, true, "orch.error.storeBusy");
        let preserved = subscription_failure("main", busy, true);
        assert_eq!(preserved.code, ErrorCode::StoreBusy);
        assert!(preserved.retryable);
        for key in [
            "orch.error.windowsProfileReview",
            "orch.error.writerLock ",
            "orch.error.writerLock: C:\\profile",
            "permission denied",
            "",
        ] {
            assert_eq!(classify(key, true), None);
        }
    }

    #[test]
    fn r1231_frozen_profile_retries_are_inert_and_use_the_same_typed_failure() {
        let mut service = OrchestrationService::open_in_memory("offline").unwrap();
        service.disable_after_open_failure("orch.error.unsafeDatabaseProfile");
        assert_eq!(
            service.startup_error,
            classify("orch.error.unsafeDatabaseProfile", cfg!(windows))
        );
        service.startup_error = classify("orch.error.unsafeDatabaseProfile", true);
        for label in ["main", "detached", "main", "worker", "main"] {
            let error = service.subscribe(label).err().unwrap();
            let expected = unavailable(label, Some(Issue::WindowsProfile));
            assert_eq!(error.message_key, expected.message_key);
            assert_eq!(error.code, ErrorCode::RuntimeUnavailable);
            assert!(error.details.is_none());
            assert!(!error.retryable);
            assert!(service.is_frozen());
            assert!(service.subscriptions.lock().unwrap().is_empty());
        }
        service.disable_after_open_failure("sqlite at C:\\redacted");
        assert_eq!(
            service.subscribe("main").err().unwrap().message_key,
            "orch.error.runtimeUnavailable"
        );
    }
}
