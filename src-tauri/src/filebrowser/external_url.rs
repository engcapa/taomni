//! HTTP(S) handoff boundary. QA traces only fixed categories into the ordinary
//! isolated QA log, never a URL, host, path, error, or untrusted input.
const FIXTURE: &str = "https://example.invalid/external";

pub(super) fn receiver_ready(
    data: Option<&std::ffi::OsStr>,
    receiver: Option<&std::path::Path>,
    source: &str,
    url: &str,
) -> bool {
    // TC-BROWSER-008 separately verifies OS acceptance of its fixed,
    // reserved destination. A recorder can never stand in for that proof.
    data.is_some_and(|path| !path.is_empty())
        && match receiver {
            Some(path) => path.is_absolute(),
            None => source == "browser-local" && url == FIXTURE,
        }
}

pub(super) fn safe_web_target(value: &str) -> bool {
    (value.starts_with("http://") || value.starts_with("https://"))
        && !value.bytes().any(|byte| byte.is_ascii_control())
        && url::Url::parse(value).is_ok_and(|url| url.has_host())
}

fn trace(phase: &'static str) {
    log::info!(target: "taomni::qa::external_handoff", "qa-html-system-handoff {phase}");
}

pub(crate) fn trace_ready() {
    trace("ready");
}

pub(super) fn observe_open(
    enabled: bool,
    url: &str,
    intercepted: bool,
    open: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    observed(enabled, url, intercepted, open, trace)
}

fn observed(
    enabled: bool,
    url: &str,
    intercepted: bool,
    open: impl FnOnce() -> Result<(), String>,
    mut emit: impl FnMut(&'static str),
) -> Result<(), String> {
    if enabled {
        emit(if url == FIXTURE {
            "requested-original"
        } else {
            "requested-other"
        });
    }
    let result = open();
    if enabled {
        emit(match (intercepted, result.is_ok()) {
            (true, _) => "intercepted",
            (false, false) => "refused",
            (false, true) => "platform-accepted",
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn isolated_links_require_a_data_root_and_absolute_qa_receiver() {
        let root = std::env::temp_dir();
        let log = root.join("system-links.jsonl");
        let ordinary = |data, log| receiver_ready(data, log, "markdown", FIXTURE);
        assert!(ordinary(Some(root.as_os_str()), Some(&log)));
        assert!(!ordinary(None, Some(&log)));
        assert!(!ordinary(Some("".as_ref()), Some(&log)));
        assert!(!ordinary(Some(root.as_os_str()), None));
        assert!(!ordinary(
            Some(root.as_os_str()),
            Some("relative.log".as_ref())
        ));
        let offline = |url| receiver_ready(Some(root.as_os_str()), None, "browser-local", url);
        assert!(offline(FIXTURE));
        assert!(!offline("https://example.test/from-local"));
        assert!(!offline("https://example.invalid/external?changed"));
        assert!(!receiver_ready(None, None, "browser-local", FIXTURE));
    }

    #[test]
    fn require_one_parseable_http_argument_without_rewriting_it() {
        assert!(safe_web_target(FIXTURE));
        assert!(safe_web_target("http://localhost:8080/a%20b?c=d#part"));
        for bad in [
            "file:///tmp/demo",
            "https://",
            "https://example.test/\0x",
            "https://example.test/\n",
        ] {
            assert!(!safe_web_target(bad));
        }
    }

    #[test]
    fn emits_acceptance_only_after_a_real_success() {
        let events = RefCell::new(Vec::new());
        observed(
            true,
            FIXTURE,
            false,
            || {
                events.borrow_mut().push("platform");
                Ok(())
            },
            |s| events.borrow_mut().push(s),
        )
        .unwrap();
        assert_eq!(
            events.into_inner(),
            ["requested-original", "platform", "platform-accepted"]
        );
    }

    #[test]
    fn refuses_failed_foreign_and_intercepted_evidence_without_changing_result() {
        for (enabled, url, hook, success, expected) in [
            (
                true,
                FIXTURE,
                false,
                false,
                vec!["requested-original", "refused"],
            ),
            (
                true,
                FIXTURE,
                true,
                true,
                vec!["requested-original", "intercepted"],
            ),
            (
                true,
                "https://other.invalid",
                false,
                true,
                vec!["requested-other", "platform-accepted"],
            ),
            (false, FIXTURE, false, true, vec![]),
        ] {
            let mut phases = vec![];
            let result = if success {
                Ok(())
            } else {
                Err("failure".to_owned())
            };
            assert_eq!(
                observed(enabled, url, hook, || result.clone(), |s| phases.push(s)),
                result
            );
            assert_eq!(phases, expected);
        }
    }
}
