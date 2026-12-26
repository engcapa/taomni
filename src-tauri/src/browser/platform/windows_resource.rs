//! Original WebView2 resource refusal outcomes. No URL, header, credential or
//! browsing identity enters this model. No result grants access to a resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    MissingEvent,
    MissingRequest,
    UnknownAddress,
    Reserved,
    Credentials,
    NoOriginalOwner,
    NoBrowserSource,
    ScopeNotAdmitted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ResourceClass {
    Unknown,
    DocumentGet,
    OtherDocument,
    Subresource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    ResponseInstalled,
    OriginalStopSubmitted,
    NotEnforced,
}

pub(super) fn reason(reserved: bool, owned: bool, source: bool) -> Refusal {
    if reserved {
        Refusal::Reserved
    } else if !owned {
        Refusal::NoOriginalOwner
    } else if !source {
        Refusal::NoBrowserSource
    } else {
        Refusal::ScopeNotAdmitted
    }
}

/// A submitted Stop is not proof that the SDK installed a refusal or that
/// bytes never left. Only an unchanged original owner may receive that Stop.
pub(super) fn enforce(
    respond: impl FnOnce() -> bool,
    original_still_owns: impl FnOnce() -> bool,
    stop: impl FnOnce() -> bool,
) -> Outcome {
    if respond() {
        Outcome::ResponseInstalled
    } else if original_still_owns() && stop() {
        Outcome::OriginalStopSubmitted
    } else {
        Outcome::NotEnforced
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_original_response_never_stops_an_unrelated_navigation() {
        assert_eq!(
            enforce(
                || true,
                || panic!("no need to re-query"),
                || panic!("must not stop")
            ),
            Outcome::ResponseInstalled
        );
    }
    #[test]
    fn absent_or_replaced_owner_cannot_stop_a_successor() {
        assert_eq!(
            enforce(|| false, || false, || panic!("not the owner")),
            Outcome::NotEnforced
        );
    }
    #[test]
    fn failed_and_submitted_stops_do_not_claim_a_response_was_installed() {
        assert_eq!(enforce(|| false, || true, || false), Outcome::NotEnforced);
        assert_eq!(
            enforce(|| false, || true, || true),
            Outcome::OriginalStopSubmitted
        );
    }
    #[test]
    fn bounded_reasons_identify_only_the_first_missing_proof() {
        assert_eq!(reason(true, false, false), Refusal::Reserved);
        assert_eq!(reason(false, false, false), Refusal::NoOriginalOwner);
        assert_eq!(reason(false, true, false), Refusal::NoBrowserSource);
        assert_eq!(reason(false, true, true), Refusal::ScopeNotAdmitted);
    }
}
