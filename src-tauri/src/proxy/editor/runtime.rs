mod regular_owner;
use super::*;
use crate::{
    browser::{
        model::{BrowserError, BrowserPreferences, BrowserPreferencesWriteResult},
        service::BrowserRuntime,
    },
    state::AppState,
    vault::Vault,
};
use rusqlite::Connection;
use serde_json::{Value, json};
pub(crate) fn project(
    rt: &BrowserRuntime,
    db: &Connection,
    who: &str,
    area: Area,
) -> Result<View, String> {
    rt.with_editor(who, db, area, false, |book, owner, c, can_edit| {
        let mut view=book.view(owner,c,can_edit);
        if area==Area::Application && c.enabled {
            // Device-side prompting needs only a safe endpoint and whether a
            // password exists. Never return a stored username, ref or row key.
            let choice=match c.mode.as_str() {
              "manual"=>Some((c.host.clone(),c.port,c.kind.clone(),!c.password_ref.is_empty())),
              "session"=>db.query_row("SELECT host,port,COALESCE(json_extract(options_json,'$.proxyKind'),'http'),length(COALESCE(json_extract(options_json,'$.passwordRef'),''))>0 FROM sessions WHERE session_type='Proxy' AND id=? AND json_valid(options_json)",[&c.session_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).ok(),
              _=>None };
            view.active_endpoint=choice.and_then(|(h,port,kind,needs_password)|Some(Endpoint{host:safe_host(&h).filter(|s|!s.is_empty())?,port:(port>0).then_some(port)?,kind:matches!(kind.as_str(),"http"|"socks5").then_some(kind)?,needs_password}));
        }
        Ok(view)
    })
}
pub(crate) fn planned(
    rt: &BrowserRuntime,
    db: &Connection,
    who: &str,
    area: Area,
    draft: &Edit,
) -> Result<Planned, String> {
    rt.with_editor(who, db, area, true, |book, o, c, _| book.plan(&o, c, draft))
}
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
/// Reserve a fresh native-generated identity during review. Only a successful
/// owner commit keeps the Vault row. A cancelled/failed preflight never
/// leaves a newly written credential behind or exposes its identifier.
pub(crate) struct Writes<'a> {
    vault: &'a Vault,
    inserted: Vec<Secret>,
    keep: bool,
}
impl<'a> Writes<'a> {
    pub(crate) fn prepare(
        vault: &'a Vault,
        secrets: impl IntoIterator<Item = Secret>,
    ) -> Result<Self, String> {
        let mut x = Self {
            vault,
            inserted: vec![],
            keep: false,
        };
        for s in secrets {
            if !s.kept.load(std::sync::atomic::Ordering::Acquire)
                && !x.inserted.iter().any(|v| v.id == s.id)
            {
                vault
                    .put_with_id(
                        s.id,
                        "browser_proxy_password",
                        "Proxy credentials",
                        &s.value,
                    )
                    .map_err(|_| "proxy-vault-write")?;
                x.inserted.push(s)
            }
        }
        Ok(x)
    }
    pub(crate) fn keep(&mut self) {
        for s in &self.inserted {
            s.kept.store(true, std::sync::atomic::Ordering::Release)
        }
        self.keep = true
    }
}
impl Drop for Writes<'_> {
    fn drop(&mut self) {
        if !self.keep {
            for id in &self.inserted {
                let _ = self.vault.delete(&id.id.to_string());
            }
        }
    }
}
pub(crate) fn state_db<T>(
    s: &AppState,
    f: impl FnOnce(&Connection) -> Result<T, String>,
) -> Result<T, String> {
    let db = s.core.db.lock().map_err(|_| "database-unavailable")?;
    f(&db)
}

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
