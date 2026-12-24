//! Report facts about an already refused native create callback. There is no
//! admission, child, request, address, retry, or external-open operation here.
use crate::browser::driver::DriverEvent;
use crate::browser::platform::decide::NewWindowVerdict;

pub(super) fn report_scope_refusal(
    tab_id: &str,
    native_verdict: &NewWindowVerdict,
    mut report: impl FnMut(DriverEvent),
) {
    report(DriverEvent::PermissionDenied {
        tab_id: tab_id.to_owned(),
        kind: "local-address-scope".into(),
    });
    if matches!(
        native_verdict,
        NewWindowVerdict::Blocked {
            reason: "popup",
            ..
        }
    ) {
        // Preserve the scope refusal above. Its rejected destination must not
        // become the Core notice's optional openExternal target.
        report(DriverEvent::NewWindowBlocked {
            tab_id: tab_id.to_owned(),
            url: String::new(),
            reason: "popup".into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independently_classified_blocked_popup_preserves_scope_and_has_no_target() {
        let mut events = Vec::new();
        report_scope_refusal(
            "original",
            &NewWindowVerdict::Blocked {
                url: "should-not-be-exported".into(),
                reason: "popup",
            },
            |e| events.push(e),
        );
        assert!(matches!(events.as_slice(), [
            DriverEvent::PermissionDenied {tab_id: t1, kind},
            DriverEvent::NewWindowBlocked {tab_id: t2, url, reason}
        ] if t1=="original" && t2=="original" && kind=="local-address-scope" && url.is_empty() && reason=="popup"));
    }

    #[test]
    fn strict_scope_denial_is_never_replaced_by_another_action_or_guess() {
        for verdict in [
            NewWindowVerdict::Blocked {
                url: "hidden".into(),
                reason: "unknown-method",
            },
            NewWindowVerdict::Blocked {
                url: "hidden".into(),
                reason: "post",
            },
            NewWindowVerdict::Blocked {
                url: "hidden".into(),
                reason: "reserved-address",
            },
            NewWindowVerdict::External {
                scheme: "example".into(),
            },
            NewWindowVerdict::Request {
                url: "hidden".into(),
                method: "GET".into(),
                user_gesture: true,
            },
        ] {
            let mut events = Vec::new();
            report_scope_refusal("original", &verdict, |e| events.push(e));
            assert!(
                matches!(events.as_slice(),[DriverEvent::PermissionDenied {tab_id,kind}]
                if tab_id=="original" && kind=="local-address-scope")
            );
        }
    }
}
