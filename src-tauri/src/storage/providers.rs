//! Only a known adapter can access a connection. Legacy records are typed
//! FeishuConnection/Binding structures, never an arbitrary untagged provider.
use super::{Binding, Request, Settings, datasets};
use crate::backup::model::ControlConfig;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use uuid::Uuid;

const FEISHU: &str = "feishu";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Routed {
    pub(super) provider_id: Option<String>,
    #[serde(flatten)]
    pub(super) request: Request,
}

pub(super) fn descriptors() -> Value {
    json!([{
        "id": FEISHU, "labelKey": "centralStorage.feishu", "available": true,
        "locationKind": "folder",
        "capabilities": {
            "notes": ["independent","managed"], "totp": ["independent","managed"],
            "files": ["independent","managed"], "protection": ["encrypted","original"],
            "browse": true, "devices": true, "links": true, "history": true
        }
    }])
}

fn all(s: &Settings) -> impl Iterator<Item = &Binding> {
    s.spaces
        .iter()
        .chain(s.datasets.iter().map(|d| &d.space))
        .chain(s.stores.iter().map(|s| &s.binding))
}

pub(super) fn occupied(s: &Settings, id: Uuid) -> bool {
    all(s).any(|b| b.id == id)
}

pub(super) fn unique(s: &Settings, c: &ControlConfig) -> Result<(), String> {
    let mut connections = HashSet::new();
    let mut ids = HashSet::new();
    if c.connections
        .iter()
        .any(|conn| !connections.insert(&conn.id))
        || all(s).any(|b| !ids.insert(b.id))
    {
        return Err("NAME_CONFLICT".into());
    }
    Ok(())
}

pub(super) fn owner<'a>(s: &'a Settings, c: &'a ControlConfig, id: &str) -> &'a str {
    // Do not downgrade an unknown, detached provider on reauthorization.
    all(s)
        .filter(|b| b.connection == id)
        .filter_map(|b| b.provider_id.as_deref())
        .chain(
            c.connections
                .iter()
                .filter(|v| v.id == id)
                .filter_map(|v| v.provider_id.as_deref()),
        )
        .find(|v| *v != FEISHU)
        .unwrap_or(FEISHU)
}

pub(super) fn require(requested: Option<&str>, actual: Option<&str>) -> Result<(), String> {
    if let (Some(want), Some(have)) = (requested, actual)
        && want != have
    {
        return Err("PROVIDER_MISMATCH".into());
    }
    if requested.or(actual).unwrap_or(FEISHU) != FEISHU {
        return Err("PROVIDER_UNAVAILABLE".into());
    }
    Ok(())
}

pub(super) fn source(request: &Request) -> Option<Uuid> {
    use datasets::Command::*;
    match request {
        Request::Space { id, .. }
        | Request::AutomaticFiles { id, .. }
        | Request::SyncNow { id }
        | Request::Dataset {
            action:
                Automatic { id, .. }
                | Review { id, .. }
                | History { id, .. }
                | Restore { id, .. }
                | Leave { id },
        } => Some(*id),
        _ => None,
    }
}

pub(super) fn validate(
    request: &Request,
    requested: Option<&str>,
    s: &Settings,
    c: &ControlConfig,
) -> Result<(), String> {
    unique(s, c)?;
    let binding = source(request).and_then(|id| all(s).find(|b| b.id == id));
    let connection = match request {
        Request::Folders { connection, .. }
        | Request::Security { connection, .. }
        | Request::Bind { connection, .. }
        | Request::Dataset {
            action: datasets::Command::Bind { connection, .. },
        } => Some(connection.as_str()),
        _ => binding.map(|b| b.connection.as_str()),
    };
    require(requested, connection.map(|id| owner(s, c, id)))?;
    if let Some(b) = binding
        && b.managed.is_some()
        && b.protection == taomni_storage::Protection::Original
    {
        return Err("CAPABILITY_UNSUPPORTED".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_is_read_only_and_unknown_providers_do_not_fall_back() {
        let old = json!({"id":Uuid::new_v4(),"folder":"f","connection":"same","appId":"a","accountId":"u","tenantKey":"t","protection":"encrypted"});
        let mut b: Binding = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(&b).unwrap(), old);
        assert!(require(None, b.provider_id.as_deref()).is_ok());
        b.provider_id = Some("other".into());
        assert_eq!(serde_json::to_value(&b).unwrap()["providerId"], "other");
        assert_eq!(
            require(None, b.provider_id.as_deref()).unwrap_err(),
            "PROVIDER_UNAVAILABLE"
        );
        assert_eq!(
            require(Some(FEISHU), b.provider_id.as_deref()).unwrap_err(),
            "PROVIDER_MISMATCH"
        );
        assert_eq!(descriptors().as_array().unwrap().len(), 1);
    }
    #[test]
    fn routes_preserve_top_level_ipc_fields() {
        let id = Uuid::new_v4();
        let r:Routed=serde_json::from_value(json!({"kind":"dataset","providerId":"other","action":{"op":"review","id":id,"approval":null}})).unwrap();
        let bind = json!({"kind":"bind","connection":"c","folder":"f","code":"test","create":"original","providerId":FEISHU});
        assert!(serde_json::from_value::<Routed>(bind.clone()).is_ok());
        let mut forged = bind;
        forged["managed"] = json!(id);
        assert!(serde_json::from_value::<Routed>(forged).is_err());
        assert_eq!(source(&r.request), Some(id));
        assert_eq!(r.provider_id.as_deref(), Some("other"));
        assert!(serde_json::from_value::<Routed>(json!({"kind":"dataset","action":{"op":"bind","folder":"f","dataset":"notes","connection":"c","create":true,"code":"test","managed":id}})).is_err());
    }
}
