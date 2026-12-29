mod regular_owner;
use super::*;
use crate::browser::{
    model::{BrowserError, BrowserPreferences, BrowserPreferencesWriteResult},
    service::BrowserRuntime,
};
use rusqlite::Connection;
use serde_json::{Value, json};
pub(crate) fn readonly_network(
    n: &crate::browser::model::BrowserNetworkPreferences,
    area: Area,
) -> Value {
    json!({"mode":n.mode,"custom":View::of(area,&n.custom,None)})
}
pub(crate) fn readonly_prefs(p: &BrowserPreferences) -> Value {
    json!({"schemaVersion":p.schema_version,"revision":p.revision,"linkTarget":p.link_target,"searchTemplate":p.search_template,
  "network":readonly_network(&p.network,Area::Web),"localHtml":{"scripts":p.local_html.scripts,"networkPolicy":p.local_html.network_policy,"network":readonly_network(&p.local_html.network,Area::LocalHtml)}})
}
pub(crate) fn public_prefs(
    rt: &BrowserRuntime,
    db: &Connection,
    who: &str,
    p: &BrowserPreferences,
) -> Result<Value, BrowserError> {
    let _guard = rt.proxy_transition();
    let service = rt.service_for(who)?;
    if &service.settings(db, crate::browser::preferences::read_preferences)? != p {
        return Err(BrowserError::stale_owner("proxy-editor-identity"));
    }
    let ordinary = regular_owner::ordinary(
        service.scoped_id(),
        service.paths.private_browser(),
        service.paths.remote_browser(),
    );
    let view = |area, expected: &AppProxyConfig| {
        rt.with_editor_locked(who, db, area, false, |b, o, c, edit| {
            if c != expected {
                return Err("proxy-editor-stale".into());
            }
            Ok(b.view(o, c, edit))
        })
        .map_err(BrowserError::policy_denied)
    };
    Ok(
        json!({"regularOwner":ordinary,"schemaVersion":p.schema_version,"revision":p.revision,"linkTarget":p.link_target,"searchTemplate":p.search_template,
  "network":{"mode":p.network.mode,"custom":view(Area::Web,&p.network.custom)?},
  "localHtml":{"scripts":p.local_html.scripts,"networkPolicy":p.local_html.network_policy,"network":{"mode":p.local_html.network.mode,"custom":view(Area::LocalHtml,&p.local_html.network.custom)?}}}),
    )
}
pub(crate) fn public_result(
    rt: &BrowserRuntime,
    db: &Connection,
    who: &str,
    out: BrowserPreferencesWriteResult,
) -> Result<Value, BrowserError> {
    let mut v = json!({"accepted":out.accepted,"conflict":out.conflict,"revision":out.revision});
    if let Some(l) = out.leave_required {
        v["leaveRequired"] = json!(l)
    }
    if let Some(p) = out.preferences {
        v["preferences"] = public_prefs(rt, db, who, &p)?
    }
    Ok(v)
}
/// Older/non-editor callers may keep a Core-owned value but cannot supply
/// a raw config, vault reference, username or session ID for that value.
fn keep(v: &Value) -> bool {
    v == &json!({"keep":true})
}
pub(crate) fn private_prefs_locked(
    rt: &BrowserRuntime,
    db: &Connection,
    who: &str,
    mut value: Value,
    current: &BrowserPreferences,
) -> Result<(BrowserPreferences, Vec<Secret>), BrowserError> {
    // Never select a service from renderer input: compare to the current
    // service under the caller's existing identity/transition lock.
    let service = rt.service_for(who)?;
    let current_owner = regular_owner::ordinary(
        service.scoped_id(),
        service.paths.private_browser(),
        service.paths.remote_browser(),
    );
    if let Some(expected) = value.as_object_mut().and_then(|v| v.remove("regularOwner")) {
        let observed = match &expected {
            Value::String(id) => Some(id.as_str()),
            Value::Null => None,
            _ => return Err(BrowserError::stale_owner("settings-identity")),
        };
        if !regular_owner::matches(Some(observed), current_owner) {
            return Err(BrowserError::stale_owner("settings-identity"));
        }
    }
    let mut new = vec![];
    for (area, path, base) in [
        (Area::Web, "/network/custom", &current.network.custom),
        (
            Area::LocalHtml,
            "/localHtml/network/custom",
            &current.local_html.network.custom,
        ),
    ] {
        let v = value
            .pointer_mut(path)
            .ok_or_else(|| BrowserError::policy_denied("proxy-editor-input"))?;
        let conf = if keep(v) {
            base.clone()
        } else {
            let draft: Edit = serde_json::from_value(v.take())
                .map_err(|_| BrowserError::policy_denied("proxy-editor-input"))?;
            let p = rt
                .with_editor_locked(who, db, area, true, |book, o, c, _| {
                    book.plan(&o, c, &draft)
                })
                .map_err(BrowserError::policy_denied)?;
            if let Some(s) = p.secret {
                new.push(s)
            }
            p.config
        };
        *v = json!(conf);
    }
    Ok((
        serde_json::from_value(value)
            .map_err(|_| BrowserError::policy_denied("invalid-preferences"))?,
        new,
    ))
}
// Legacy browser callers retain the existing import while persistence is Core-owned.
pub(crate) use super::writes::Writes;
// This entry only handles the existing lease-authenticated settings actions.
// Incoming storage-shaped documents are not a second path to set credentials.
pub(crate) fn lease_input_locked(
    rt: &BrowserRuntime,
    db: &Connection,
    who: &str,
    mut value: Value,
    current: &BrowserPreferences,
) -> Result<(crate::browser::model::BrowserAction, Vec<Secret>), BrowserError> {
    let mut secrets = vec![];
    match value.get("type").and_then(Value::as_str) {
        Some("preferences.write") => {
            let v = value
                .get_mut("preferences")
                .ok_or_else(|| BrowserError::policy_denied("proxy-editor-input"))?;
            let (p, s) = private_prefs_locked(rt, db, who, v.take(), current)?;
            *v = json!(p);
            secrets = s;
        }
        Some("network.write") => {
            let v = value
                .get_mut("network")
                .ok_or_else(|| BrowserError::policy_denied("proxy-editor-input"))?;
            let mut doc = json!(current);
            doc["network"] = v.take();
            doc["localHtml"]["network"]["custom"] = json!({"keep":true});
            let (p, s) = private_prefs_locked(rt, db, who, doc, current)?;
            *v = json!(p.network);
            secrets = s;
        }
        _ => {}
    }
    Ok((
        serde_json::from_value(value).map_err(|_| BrowserError::policy_denied("invalid-action"))?,
        secrets,
    ))
}
