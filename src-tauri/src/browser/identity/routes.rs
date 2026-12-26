//! Application catalog integration for the shared, offline-testable router.
use super::types::{IdentityState, IdentitySummary};
use crate::browser::{model::BrowserError, policy::validate_web_url};
pub use taomni_browser_routing::{RouteRule, RouteSelector};
pub(crate) fn normalize(s: &RouteSelector) -> Result<RouteSelector, BrowserError> {
    taomni_browser_routing::normalize(s)
        .map_err(|_| BrowserError::policy_denied("identity-route-invalid"))
}
pub(crate) fn put(
    rules: &mut Vec<RouteRule>,
    id: Option<&str>,
    selector: &RouteSelector,
    target: &str,
) -> Result<(), BrowserError> {
    let key = normalize(selector)?;
    if rules
        .iter()
        .any(|r| Some(r.id.as_str()) != id && r.selector == key)
    {
        return Err(BrowserError::policy_denied("identity-route-duplicate"));
    }
    if let Some(id) = id {
        let r = rules
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| BrowserError::stale_owner("identity-rule"))?;
        r.selector = key;
        r.identity_id = target.into();
    } else {
        if rules.len() >= 512 {
            return Err(BrowserError::policy_denied("identity-route-limit"));
        }
        rules.push(RouteRule {
            id: super::new_id("rule"),
            selector: key,
            identity_id: target.into(),
        });
    }
    Ok(())
}
pub(crate) fn select<'a>(
    identities: &'a [IdentitySummary],
    rules: &'a [RouteRule],
    default: &'a str,
    explicit: Option<&'a str>,
    raw: &str,
    verified_module: Option<&str>,
) -> Result<&'a str, BrowserError> {
    let url = validate_web_url(raw)?;
    taomni_browser_routing::select(rules, default, explicit, &url, verified_module, |target| {
        identities
            .iter()
            .any(|i| i.id == target && i.state == IdentityState::Active)
    })
    .map_err(|e| {
        BrowserError::policy_denied(match e {
            taomni_browser_routing::RouteError::Invalid => "identity-route-invalid",
            taomni_browser_routing::RouteError::Choose => "identity-route-choose",
        })
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn entry(id: &str) -> IdentitySummary {
        IdentitySummary {
            id: id.into(),
            name: id.into(),
            avatar_ref: None,
            color: None,
            state: IdentityState::Active,
            is_default: false,
            revision: 1,
        }
    }
    #[test]
    fn canonical_host_port_then_longest_subdomain_then_verified_module_then_default() {
        let mut ids = (0..6).map(|i| entry(&i.to_string())).collect::<Vec<_>>();
        let mut r = Vec::new();
        put(
            &mut r,
            None,
            &RouteSelector::Module {
                module_id: "taomni-plugin-mail".into(),
            },
            "1",
        )
        .unwrap();
        for (s, id) in [("EXAMPLE.COM.", "2"), ("a.example.com", "3")] {
            put(
                &mut r,
                None,
                &RouteSelector::Subdomain { suffix: s.into() },
                id,
            )
            .unwrap();
        }
        for (s, id) in [("x.a.example.com", "4"), ("x.a.example.com:443", "5")] {
            put(
                &mut r,
                None,
                &RouteSelector::ExactHost {
                    authority: s.into(),
                },
                id,
            )
            .unwrap();
        }
        let sel = |url, explicit| {
            select(&ids, &r, "0", explicit, url, Some("taomni-plugin-mail"))
                .unwrap()
                .to_owned()
        };
        assert_eq!(sel("https://X.A.EXAMPLE.COM./p", None), "5");
        assert_eq!(sel("http://x.a.example.com", None), "4");
        assert_eq!(sel("https://z.a.example.com/", None), "3");
        assert_eq!(sel("https://z.example.com", None), "2");
        assert_eq!(sel("https://notexample.com", None), "1");
        assert_eq!(sel("https://x.a.example.com", Some("0")), "0");
        assert_eq!(
            select(&ids, &r, "0", None, "https://other.example", None).unwrap(),
            "0"
        );
        ids[5].state = IdentityState::Disabled;
        assert_eq!(
            select(&ids, &r, "0", None, "https://x.a.example.com", None)
                .unwrap_err()
                .detail_id
                .as_deref(),
            Some("identity-route-choose")
        );
        ids.pop();
        assert!(select(&ids, &r, "0", None, "https://x.a.example.com", None).is_err());
    }
    #[test]
    fn duplicate_normalized_selector_is_rejected_without_touching_earlier_rule() {
        let mut r = Vec::new();
        put(
            &mut r,
            None,
            &RouteSelector::ExactHost {
                authority: "BÜCHER.example.".into(),
            },
            "a",
        )
        .unwrap();
        assert!(
            put(
                &mut r,
                None,
                &RouteSelector::ExactHost {
                    authority: "xn--bcher-kva.example".into()
                },
                "b"
            )
            .is_err()
        );
        assert_eq!(r.len(), 1);
        for bad in [
            "x.example/path",
            "bad@name",
            "[::1]:",
            "x.example:65536",
            "*.example",
        ] {
            assert!(
                normalize(&RouteSelector::ExactHost {
                    authority: bad.into()
                })
                .is_err()
            );
        }
    }
}
