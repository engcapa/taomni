//! Display metadata and a compare-only precondition, never an identity selector.
pub(super) fn ordinary(id: Option<&str>, private: bool, remote: bool) -> Option<&str> {
    id.filter(|_| !private && !remote)
}

pub(super) fn matches(observed: Option<Option<&str>>, current: Option<&str>) -> bool {
    observed.is_none_or(|observed| observed == current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_regular_physical_identity_is_projected() {
        assert_eq!(ordinary(Some("a"), false, false), Some("a"));
        assert_eq!(ordinary(None, false, false), None);
        assert_eq!(ordinary(Some("private"), true, false), None);
        assert_eq!(ordinary(Some("remote"), false, true), None);
    }

    #[test]
    fn a_matching_receipt_cannot_select_or_cast_another_subject() {
        assert!(matches(Some(Some("a")), Some("a")));
        assert!(!matches(Some(Some("a")), Some("b")));
        assert!(!matches(Some(Some("a")), None));
        assert!(!matches(Some(None), Some("a")));
        assert!(matches(Some(None), None));
        assert!(matches(None, Some("a"))); // old clients; other authorization still applies
    }
}
