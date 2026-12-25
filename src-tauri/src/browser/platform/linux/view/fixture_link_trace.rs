//! Closed QA-only observations from original callbacks. This type cannot navigate,
//! click, answer policy, inspect page contents, or return a receipt to the runner.
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Disposition {
    Allowed,
    ScopeDenied,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BrowserSourceField {
    SameOrigin,
    Missing,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fact {
    OriginalPageFinished {
        mapped: bool,
    },
    ExpectedLinkUnderOriginalPointer,
    ExpectedPolicy {
        clicked: bool,
        gesture: bool,
        source: BrowserSourceField,
        decision: Disposition,
    },
}

pub(super) struct Tracker {
    document: String,
    target: String,
    seen: Cell<u8>,
}

impl Tracker {
    pub(super) fn from_marker(qa_build: bool, private_job: bool, marker: &str) -> Option<Self> {
        if !qa_build || !private_job || marker.len() > 32 {
            return None;
        }
        let (family, raw_port) = marker.split_once(':')?;
        let port: u16 = raw_port.parse().ok()?;
        if port < 1024 || port.to_string() != raw_port {
            return None;
        }
        let (page, target) = match family {
            "home-file" => ("/", "/download"),
            "changed-file" => ("/downloads", "/download/changing"),
            "same-page" => ("/new-window", "/same-page"),
            "slow-file" => ("/downloads", "/download/slow?chunks=40&delay_ms=200"),
            _ => return None,
        };
        let root = format!("http://127.0.0.1:{port}");
        Some(Self {
            document: format!("{root}{page}"),
            target: format!("{root}{target}"),
            seen: Cell::new(0),
        })
    }

    fn once(&self, bit: u8, fact: Fact) -> Option<Fact> {
        let existing = self.seen.get();
        if existing & bit != 0 {
            return None;
        }
        self.seen.set(existing | bit);
        Some(fact)
    }

    pub(super) fn finished(&self, original: Option<&str>, mapped: bool) -> Option<Fact> {
        if original != Some(self.document.as_str()) {
            return None;
        }
        self.once(
            if mapped { 1 } else { 2 },
            Fact::OriginalPageFinished { mapped },
        )
    }

    pub(super) fn hover(
        &self,
        original: Option<&str>,
        target: Option<&str>,
        mapped: bool,
    ) -> Option<Fact> {
        if !mapped
            || original != Some(self.document.as_str())
            || target != Some(self.target.as_str())
        {
            return None;
        }
        self.once(4, Fact::ExpectedLinkUnderOriginalPointer)
    }

    pub(super) fn policy(
        &self,
        original: Option<&str>,
        target: &str,
        clicked: bool,
        gesture: bool,
        field: Option<&str>,
        decision: Disposition,
    ) -> Option<Fact> {
        if original != Some(self.document.as_str()) || target != self.target {
            return None;
        }
        let source = match field {
            None => BrowserSourceField::Missing,
            Some("same-origin") => BrowserSourceField::SameOrigin,
            _ => BrowserSourceField::Other,
        };
        self.once(
            if clicked && gesture { 8 } else { 16 },
            Fact::ExpectedPolicy {
                clicked,
                gesture,
                source,
                decision,
            },
        )
    }
}

pub(super) fn log(fact: Option<Fact>) {
    if let Some(fact) = fact {
        log::info!(target: "taomni::qa::browser_events", "original GTK fixture link: {fact:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PAGE: &str = "http://127.0.0.1:34567/downloads";
    const EXPECTED: &str = "http://127.0.0.1:34567/download/changing";
    fn trace() -> Tracker {
        Tracker::from_marker(true, true, "changed-file:34567").unwrap()
    }

    #[test]
    fn requires_qa_private_job_and_a_fixed_original_fixture_pair() {
        for marker in [
            "",
            "changed-file:80",
            "changed-file:034567",
            "http://outside.invalid:34567",
            "changed-file:34567/path",
            "changed-file:65536",
            "changed-file:34567:4",
        ] {
            assert!(Tracker::from_marker(true, true, marker).is_none());
        }
        assert!(Tracker::from_marker(false, true, "changed-file:34567").is_none());
        assert!(Tracker::from_marker(true, false, "changed-file:34567").is_none());
    }
    #[test]
    fn other_addresses_unknown_targets_and_unmapped_hover_emit_no_fact() {
        let t = trace();
        for page in [
            None,
            Some("http://127.0.0.2:34567/downloads"),
            Some("http://127.0.0.1:34568/downloads"),
            Some("http://127.0.0.1:34567/downloads?unknown"),
            Some("https://outside.invalid/"),
        ] {
            assert!(t.finished(page, true).is_none());
            assert!(t.hover(page, Some(EXPECTED), true).is_none());
            assert!(
                t.policy(page, EXPECTED, true, true, None, Disposition::ScopeDenied)
                    .is_none()
            );
        }
        assert!(t.hover(Some(PAGE), Some(EXPECTED), false).is_none());
        assert!(
            t.hover(
                Some(PAGE),
                Some("http://127.0.0.1:34567/download/changing#other"),
                true
            )
            .is_none()
        );
        assert!(
            t.policy(
                Some(PAGE),
                "http://other.invalid/",
                true,
                true,
                None,
                Disposition::Allowed
            )
            .is_none()
        );
    }
    #[test]
    fn hover_policy_and_actual_browser_fields_are_separate_and_bounded() {
        let t = trace();
        assert_eq!(
            t.finished(Some(PAGE), true),
            Some(Fact::OriginalPageFinished { mapped: true })
        );
        assert_eq!(
            t.hover(Some(PAGE), Some(EXPECTED), true),
            Some(Fact::ExpectedLinkUnderOriginalPointer)
        );
        let closed = t.policy(
            Some(PAGE),
            EXPECTED,
            true,
            true,
            None,
            Disposition::ScopeDenied,
        );
        assert_eq!(
            closed,
            Some(Fact::ExpectedPolicy {
                clicked: true,
                gesture: true,
                source: BrowserSourceField::Missing,
                decision: Disposition::ScopeDenied
            })
        );
        assert!(
            t.policy(
                Some(PAGE),
                EXPECTED,
                true,
                true,
                Some("same-origin"),
                Disposition::Allowed
            )
            .is_none()
        );
        assert!(t.hover(Some(PAGE), Some(EXPECTED), true).is_none());
        assert_eq!(
            t.policy(
                Some(PAGE),
                EXPECTED,
                false,
                false,
                Some("private-string-not-logged"),
                Disposition::Other
            ),
            Some(Fact::ExpectedPolicy {
                clicked: false,
                gesture: false,
                source: BrowserSourceField::Other,
                decision: Disposition::Other
            })
        );
    }
}
