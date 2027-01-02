//! The application and independent editors share field validation, opaque
//! choices and secret staging. Only this window-bound path may publish a
//! change for a signed browser identity. No browser module receives a secret.
use super::{
    AppHandle, AppState, DENIED, SLUG, STALE, Value, WebviewWindow, WindowLease,
    application::Snapshot,
    independent::{self, Key, Record},
    json, live, route_guard, snapshot,
};
use crate::{
    proxy::editor::{Area, Edit, Owner, state_db},
    terminal::network::{NetworkSettings, establish_transport},
    vault::VaultStateKind,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager};
use uuid::Uuid;
use zeroize::Zeroize;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Review {
    policy_revision: u64,
    route_revision: u64,
    application_revision: String,
    tabs: u64,
    downloads: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Target {
    identity_id: Uuid,
    host_instance: Uuid,
    draft_id: Uuid,
    revision: u64,
    review: Review,
}

#[derive(Deserialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Operation {
    Open {},
    Options { edit_id: String },
    Stage { edit: Edit, password: String },
    Discard { edit_id: String, change: String },
    Test { edit: Edit },
    Prepare { edit: Edit },
    Save { edit: Edit, stamp: String },
    Close {},
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
    target: Target,
    operation: Operation,
}

enum Outcome {
    Reply(Value),
    Probe(Box<NetworkSettings>, String),
}

impl Target {
    fn check(&self, value: &Value) -> Result<Option<Key>> {
        let id = self.identity_id.to_string();
        let net = &value["networkStatus"];
        let row = &net["identities"][&id];
        if self.draft_id.get_version_num() != 4
            || self.identity_id.is_nil()
            || self.host_instance.is_nil()
            || value["hostInstance"] != self.host_instance.to_string()
            || value["revision"] != self.revision
            || value["engine"] != "ready"
            || net["repairRequired"] != false
            || net["policyRevision"] != self.review.policy_revision
            || net["applicationRevision"] != self.review.application_revision
            || row["routeRevision"] != self.review.route_revision
            || row["tabs"] != self.review.tabs
            || row["downloads"] != self.review.downloads
            || !value["settings"]["profile"]["identities"]
                .as_array()
                .is_some_and(|items| items.iter().any(|i| i["id"] == id && i["enabled"] == true))
        {
            return Err(STALE);
        }
        value["settings"]["bindings"]
            .get(&id)
            .map(|v| {
                serde_json::from_value(v.clone())
                    .map(|binding| Key {
                        identity: self.identity_id,
                        binding,
                    })
                    .map_err(|_| STALE)
            })
            .transpose()
    }

    fn payload(&self, binding: Uuid, application: Value) -> Value {
        json!({"hostInstance":self.host_instance, "identityId":self.identity_id,
            "revision":self.revision, "appSnapshot":application, "review":self.review,
            "edit":{"action":"bindProxy","binding":binding}})
    }
}

fn options(state: &AppState) -> Result<Vec<(String, String, String, u16)>> {
    state_db(state, |db| {
        let mut query = db
            .prepare(
                "SELECT id,name,host,port FROM sessions WHERE session_type='Proxy'
                 ORDER BY name,id LIMIT 513",
            )
            .map_err(|_| "proxy-options")?;
        query
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .map_err(|_| "proxy-options")?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|_| "proxy-options".into())
    })
    .map_err(|_| DENIED)
}

fn receipt(proxy: &Snapshot, edit: &Edit) -> Result<String> {
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(&proxy.value).map_err(|_| STALE)?);
    digest.update(serde_json::to_vec(edit).map_err(|_| STALE)?);
    Ok(hex::encode(digest.finalize()))
}

fn probe(proxy: &Snapshot) -> Result<Box<NetworkSettings>> {
    let network = &proxy.value["network"];
    if network["mode"] != "manual" {
        return Err(DENIED);
    }
    let mut options = NetworkSettings {
        proxy_kind: network["kind"].as_str().ok_or(DENIED)?.to_owned(),
        proxy_host: network["host"].as_str().ok_or(DENIED)?.to_owned(),
        proxy_port: serde_json::from_value(network["port"].clone()).map_err(|_| DENIED)?,
        ..Default::default()
    };
    if let Some(auth) = proxy.credentials.as_ref() {
        options.proxy_user.clone_from(&auth.username);
        options.proxy_pass.clone_from(&auth.password);
    }
    Ok(Box::new(options))
}

fn run(
    app: &AppHandle,
    window: &WebviewWindow,
    lease: &WindowLease,
    request: &mut Request,
) -> Result<Outcome> {
    let state = app.state::<AppState>();
    let _routes = route_guard()?;
    let epoch = live(app, window, &state, lease)?;
    if !state.plugins.browser_policy_supported()
        || !state.plugins.browser_host_running()
        || !(window.label() == "main" && lease.tab.is_none()
            || window.label().starts_with("plugin-plugin-")
                && lease
                    .tab
                    .as_deref()
                    .is_some_and(|t| t.slug == SLUG && t.kind == SLUG))
    {
        return Err(DENIED);
    }
    let (activation, hash) = state.plugins.browser_package().map_err(|_| DENIED)?;
    let current = || {
        let (next, digest) = state.plugins.browser_package().map_err(|_| STALE)?;
        if !Arc::ptr_eq(&next, &activation)
            || digest != hash
            || live(app, window, &state, lease)? != epoch
            || !state.plugins.browser_host_running()
        {
            return Err(STALE);
        }
        Ok(())
    };
    let target = &request.target;
    let owner = Owner {
        area: Area::Browser,
        generation: format!(
            "{}:{epoch}:{hash}:{}:{}:{}:{}",
            state.core._profile.generation.as_str(),
            target.host_instance,
            target.identity_id,
            target.revision,
            target.draft_id
        ),
        window: lease.page_window()?.to_string(),
    };
    let book = &state.core.proxy_editor;
    if matches!(request.operation, Operation::Close {}) {
        book.lock().end_browser(&owner);
        return Ok(Outcome::Reply(Value::Null));
    }
    if !state
        .core
        .vault
        .status()
        .is_ok_and(|v| v.state == VaultStateKind::Unlocked)
        || !book.lock().browser_ready()
    {
        return Err("browser-proxy-vault");
    }
    let status = state
        .plugins
        .invoke(
            SLUG,
            "browser/state",
            json!({"appSnapshot":snapshot(&state,&Value::Null)}),
        )
        .map_err(|_| STALE)?;
    let prior = target.check(&status)?;
    let original = match prior {
        Some(key) => key.read(&state).unwrap_or_default(),
        None => Record::default(),
    };
    let base = original.editor_base();
    current()?;
    let reply = match &mut request.operation {
        Operation::Open {} => {
            let mut book = book.lock();
            if !book.browser_ready() {
                return Err(STALE);
            }
            json!(book.view(owner, &base, true))
        }
        Operation::Options { edit_id } => {
            let rows = options(&state)?;
            json!(
                book.lock()
                    .options(&owner, &base, edit_id, rows)
                    .map_err(|_| STALE)?
            )
        }
        Operation::Stage { edit, password } => {
            let change = book
                .lock()
                .stage_browser(&owner, &base, edit, std::mem::take(password))
                .map_err(|_| STALE)?;
            Value::String(change)
        }
        Operation::Discard { edit_id, change } => {
            book.lock()
                .discard(&owner, &base, edit_id, change)
                .map_err(|_| STALE)?;
            Value::Null
        }
        Operation::Test { edit } | Operation::Prepare { edit } | Operation::Save { edit, .. } => {
            let plan = book.lock().plan(&owner, &base, edit).map_err(|_| STALE)?;
            let record = original.apply(plan)?;
            let key = Key {
                identity: target.identity_id,
                binding: target.draft_id,
            };
            let projected = record.resolve(&state, key)?;
            let check = receipt(&projected, edit)?;
            match &request.operation {
                Operation::Test { .. } => return Ok(Outcome::Probe(probe(&projected)?, check)),
                Operation::Prepare { .. } => {
                    json!({"network":projected.value["network"],"stamp":check})
                }
                Operation::Save { stamp, .. } if *stamp == check => {
                    current()?;
                    let key = Key {
                        identity: target.identity_id,
                        binding: Uuid::new_v4(),
                    };
                    key.publish(&state, &record)?;
                    let values = snapshot(&state, &Value::Null);
                    if values["independent"][key.binding.to_string()]
                        != record.resolve(&state, key)?.value
                    {
                        return Err(STALE);
                    }
                    current()?;
                    let result = state
                        .plugins
                        .invoke(SLUG, "browser/edit", target.payload(key.binding, values))
                        .map_err(|_| STALE)?;
                    book.lock().end_browser(&owner);
                    let _ = app.emit("browser-policy-changed", ());
                    if result["settings"]["bindings"][target.identity_id.to_string()]
                        != key.binding.to_string()
                    {
                        return Err(STALE);
                    }
                    independent::collect(&state, &result)?;
                    json!({"saved":true})
                }
                _ => return Err(STALE),
            }
        }
        Operation::Close {} => return Err(STALE),
    };
    Ok(Outcome::Reply(reply))
}

pub(super) async fn handle(
    app: AppHandle,
    window: WebviewWindow,
    lease: WindowLease,
    request: Request,
) -> Result<Value> {
    let context = Arc::new((app, window, lease, std::sync::Mutex::new(request)));
    let dispatch = || {
        let ctx = context.clone();
        async move {
            let app = ctx.0.clone();
            let state = app.state::<AppState>();
            let _transition = state.core.vault_transition.lock().await;
            tauri::async_runtime::spawn_blocking(move || {
                let mut request = ctx.3.lock().map_err(|_| STALE)?;
                run(&ctx.0, &ctx.1, &ctx.2, &mut request)
            })
            .await
            .map_err(|_| DENIED)?
        }
    };
    match dispatch().await? {
        Outcome::Reply(reply) => Ok(reply),
        Outcome::Probe(mut network, stamp) => {
            let start = Instant::now();
            let result = tokio::time::timeout(
                Duration::from_secs(12),
                establish_transport("www.google.com", 443, Some(&network)),
            )
            .await;
            network.proxy_user.zeroize();
            network.proxy_pass.zeroize();
            drop(
                result
                    .map_err(|_| "proxy-test-failed")?
                    .map_err(|_| "proxy-test-failed")?,
            );
            // Neither lock nor any publication capability spans the network operation.
            let Outcome::Probe(mut current, revision) = dispatch().await? else {
                return Err(STALE);
            };
            current.proxy_user.zeroize();
            current.proxy_pass.zeroize();
            if revision != stamp {
                return Err(STALE);
            }
            Ok(json!(format!("OK ({}ms)", start.elapsed().as_millis())))
        }
    }
}
