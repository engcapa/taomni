//! Core owns connection identity, network and OS keychain. Business tables and
//! the encrypted checkpoint are committed together by their respective owners.
use super::connection::{self, Binding, Settings};
use crate::{backup::model::ControlConfig, state::AppState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taomni_storage::{Context, Protection};
use taomni_sync::{Action, Approval, Key, Kind, Outcome, Result};
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;
use zeroize::Zeroizing;

mod transport;
const SERVICE: &str = "taomni.dataset.v1";

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Dataset {
    pub kind: Kind,
    pub space: Binding,
    pub creating: bool,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub automatic: bool,
    // A crash can occur after the SQL transaction but before Drive confirms
    // receipt. Recovery may only replay that immutable, approved packet.
    #[serde(default)]
    pub recovering: bool,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Command {
    Code {
        dataset: Kind,
    },
    Bind {
        dataset: Kind,
        connection: String,
        folder: String,
        create: bool,
        code: String,
        password: Option<String>,
    },
    Automatic {
        id: Uuid,
        enabled: bool,
    },
    Review {
        id: Uuid,
        approval: Option<Approval>,
    },
    Leave {
        id: Uuid,
    },
}

struct Owner<'a> {
    app: &'a AppHandle,
    kind: Kind,
    id: Uuid,
    grant: Zeroizing<String>,
}
impl Owner<'_> {
    async fn run(&self, action: Action) -> Result<Outcome> {
        let out = match self.kind {
            Kind::Notes => {
                let key = Key::parse(Kind::Notes, &self.grant)?;
                if key.id != self.id {
                    return Err("KEY_REQUIRED".into());
                }
                let app = self.app.clone();
                tauri::async_runtime::spawn_blocking(move || {
                    let state = app.state::<AppState>();
                    let mut db = state.core.notes_db.lock().map_err(|_| "LOCAL_IO")?;
                    crate::notes::sync::execute(&mut db, &key, action)
                })
                .await
                .map_err(|_| "LOCAL_IO")??
            }
            Kind::Totp => {
                crate::mfa::backend::sync(
                    &self.app.state::<AppState>(),
                    self.id,
                    &self.grant,
                    action,
                )
                .await?
            }
        };
        if !out.changed.is_empty() {
            let token = Uuid::new_v4();
            match self.kind {
                Kind::Notes => {
                    let _ = self.app.emit(
                        "taomni://notes-synced",
                        json!({"ids":out.changed,"token":token}),
                    );
                }
                Kind::Totp => {
                    let _ = self
                        .app
                        .emit("taomni://mfa-changed", json!({"revision":token}));
                }
            }
        }
        Ok(out)
    }
}

pub(super) async fn execute(
    app: &AppHandle,
    settings: &mut Settings,
    config: &ControlConfig,
    profile: Uuid,
    command: Command,
    ctx: &Context,
) -> Result<Value> {
    let lookup = |id: &str| {
        config
            .connections
            .iter()
            .find(|c| c.id == id && !c.account_id.is_empty())
            .ok_or("AUTH_REQUIRED")
    };
    match command {
        Command::Code { dataset } => Ok(Value::String(Key::generate(dataset)?.to_string())),
        Command::Leave { id } => {
            if !settings.datasets.iter().any(|d| d.space.id == id) {
                return Err("NOT_FOUND".into());
            }
            // Detaching never issues a remote tombstone. Retain the encrypted
            // checkpoint and any pending packet for a later explicit re-pair.
            connection::keychain(SERVICE, profile, id, |e| match e.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) => Err("KEY_REQUIRED".into()),
            })
            .await?;
            settings.datasets.retain(|d| d.space.id != id);
            settings.save(app)?;
            Ok(Value::Null)
        }
        Command::Bind {
            dataset,
            connection,
            folder,
            create,
            code,
            password,
        } => {
            let code = Zeroizing::new(code);
            let password = Zeroizing::new(password.unwrap_or_default());
            let id = Key::parse(dataset, &code)?.id;
            if settings
                .datasets
                .iter()
                .any(|d| d.kind == dataset || d.space.id == id)
            {
                return Err("NAME_CONFLICT".into());
            }
            let conn = lookup(&connection)?;
            let grant = match dataset {
                Kind::Notes => code,
                Kind::Totp => Zeroizing::new(
                    crate::mfa::backend::pair_sync(&app.state::<AppState>(), id, &code, password)
                        .await?,
                ),
            };
            let folder = if create {
                let parent = connection::drive(app, &settings.proxy, conn, &folder).await?;
                let name = format!("taomni-sync-v1-{}", id.simple());
                let dirs: Vec<_> = parent
                    .folders(ctx)
                    .await
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .filter(|f| f.name == name)
                    .collect();
                match dirs.as_slice() {
                    [] => {
                        parent
                            .create_folder(&name, ctx)
                            .await
                            .map_err(|e| e.to_string())?
                            .token
                    }
                    [d] => d.token.clone(),
                    _ => return Err("AMBIGUOUS".into()),
                }
            } else {
                folder
            };
            let provider = connection::drive(app, &settings.proxy, conn, &folder).await?;
            let objects = connection::objects(app, provider, id).await?;
            let owner = Owner {
                app,
                kind: dataset,
                id,
                grant,
            };
            let review = transport::sync(&owner, &objects, create, None, ctx).await?;
            ctx.check().map_err(|e| e.to_string())?;
            let grant = owner.grant;
            connection::keychain(SERVICE, profile, id, move |e| {
                e.set_password(&grant).map_err(|_| "KEY_REQUIRED".into())
            })
            .await?;
            settings.datasets.push(Dataset {
                kind: dataset,
                creating: create,
                confirmed: false,
                automatic: false,
                recovering: false,
                space: Binding {
                    id,
                    connection,
                    app_id: conn.app_id.clone(),
                    account_id: conn.account_id.clone(),
                    tenant_key: conn.tenant_key.clone(),
                    folder,
                    protection: Protection::Encrypted,
                },
            });
            settings.save(app)?;
            Ok(json!({"id":id,"review":review}))
        }
        Command::Automatic { id, enabled } => {
            let dataset = settings
                .datasets
                .iter_mut()
                .find(|d| d.space.id == id)
                .ok_or("NOT_FOUND")?;
            if enabled && !dataset.confirmed {
                return Err("FIRST_REVIEW".into());
            }
            dataset.automatic = enabled;
            settings.save(app)?;
            Ok(Value::Null)
        }
        Command::Review { id, approval } => {
            let index = settings
                .datasets
                .iter()
                .position(|d| d.space.id == id)
                .ok_or("NOT_FOUND")?;
            let dataset = &settings.datasets[index];
            let binding = &dataset.space;
            let conn = lookup(&binding.connection)?;
            binding.check(conn)?;
            let provider = connection::drive(app, &settings.proxy, conn, &binding.folder).await?;
            let objects = connection::objects(app, provider, id).await?;
            let grant = connection::keychain(SERVICE, profile, id, |e| {
                e.get_password()
                    .map(Zeroizing::new)
                    .map_err(|_| "KEY_REQUIRED".into())
            })
            .await?;
            let owner = Owner {
                app,
                kind: dataset.kind,
                id,
                grant,
            };
            let commit = approval.is_some();
            let creating = dataset.creating;
            if commit {
                settings.datasets[index].recovering = true;
                settings.save(app)?;
            }
            let result = transport::sync(&owner, &objects, creating, approval, ctx).await;
            if ctx.cancel.is_cancelled() || matches!(&result, Err(e) if e=="CANCELLED") {
                settings.datasets[index].recovering = false;
                settings.datasets[index].automatic = false;
                settings.save(app)?;
                return Err("CANCELLED".into());
            }
            let review = result?;
            let d = &mut settings.datasets[index];
            if commit || d.recovering {
                if commit {
                    d.creating = false;
                    d.confirmed = true;
                }
                d.recovering = false;
                settings.save(app)?;
            }
            Ok(json!({"id":id,"review":review}))
        }
    }
}

fn safe_to_commit(review: &taomni_sync::Review) -> Result<bool> {
    if !review.conflicts.is_empty() {
        return Err("CONFLICT".into());
    }
    if review.removals > 0 || review.deletions > 0 {
        return Err("DELETE_REVIEW".into());
    }
    Ok(review.uploads > 0 || review.additions > 0 || review.updates > 0)
}

pub(super) async fn background(
    app: &AppHandle,
    settings: &mut Settings,
    config: &ControlConfig,
    profile: Uuid,
    id: Uuid,
    ctx: &Context,
    pending: &mut usize,
) -> Result<()> {
    let index = settings
        .datasets
        .iter()
        .position(|d| d.space.id == id)
        .ok_or("NOT_FOUND")?;
    let dataset = &settings.datasets[index];
    let binding = &dataset.space;
    let conn = config
        .connections
        .iter()
        .find(|c| c.id == binding.connection && !c.account_id.is_empty())
        .ok_or("AUTH_REQUIRED")?;
    binding.check(conn)?;
    let provider = connection::drive(app, &settings.proxy, conn, &binding.folder).await?;
    let objects = connection::objects(app, provider, id).await?;
    let automatic = dataset.confirmed && dataset.automatic && !dataset.creating;
    if !automatic && !dataset.recovering {
        // Manual mode checks availability without decrypting any records.
        objects.list("s1-", ctx).await.map_err(|e| e.to_string())?;
        return Ok(());
    }
    *pending = usize::from(dataset.recovering);
    let grant = connection::keychain(SERVICE, profile, id, |entry| {
        entry
            .get_password()
            .map(Zeroizing::new)
            .map_err(|_| "KEY_REQUIRED".into())
    })
    .await?;
    let owner = Owner {
        app,
        kind: dataset.kind,
        id,
        grant,
    };
    if !automatic && owner.run(Action::Status).await?.pending.is_none() {
        settings.datasets[index].recovering = false;
        return settings.save(app);
    }
    let preview = transport::sync(&owner, &objects, dataset.creating, None, ctx).await?;
    if dataset.recovering {
        settings.datasets[index].recovering = false;
        settings.save(app)?;
    }
    *pending = 0;
    if !automatic {
        return Ok(());
    }
    *pending = preview.uploads + preview.additions + preview.updates + preview.deletions;
    if !safe_to_commit(&preview)? {
        return Ok(());
    }
    ctx.check().map_err(|e| e.to_string())?;
    // Re-list and recheck the exact proof in the owner's transaction. Neither
    // choices nor a delete acknowledgement may be manufactured by this path.
    let approval = Approval {
        proof: preview.proof,
        ..Default::default()
    };
    transport::sync(&owner, &objects, false, Some(approval), ctx).await?;
    *pending = 0;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_approval_never_resolves_conflicts_or_propagates_deletions() {
        let mut review = taomni_sync::Review::default();
        assert!(!safe_to_commit(&review).unwrap());
        review.updates = 1;
        assert!(safe_to_commit(&review).unwrap());
        review.deletions = 1;
        assert_eq!(safe_to_commit(&review).unwrap_err(), "DELETE_REVIEW");
        review.deletions = 0;
        review.removals = 1;
        assert_eq!(safe_to_commit(&review).unwrap_err(), "DELETE_REVIEW");
        review.conflicts.push(taomni_sync::Conflict {
            label: String::new(),
            field: "body".into(),
            base: None,
            options: vec![],
            sources: vec![],
        });
        assert_eq!(safe_to_commit(&review).unwrap_err(), "CONFLICT");
    }

    #[test]
    fn json_review_preserves_nonempty_choices_across_both_tagged_envelopes() {
        let id = Uuid::new_v4();
        let request: crate::storage::Request = serde_json::from_value(json!({
            "kind":"dataset","action":{"op":"review","id":id,
                "approval":{"proof":"preview","choices":{"0":1,"10":0}}}
        }))
        .unwrap();
        let crate::storage::Request::Dataset {
            action: Command::Review { approval, .. },
        } = request
        else {
            panic!()
        };
        let action: Action =
            serde_json::from_value(json!({"action":"plan","listed":[id],"approval":approval}))
                .unwrap();
        let Action::Plan {
            approval: Some(a), ..
        } = action
        else {
            panic!()
        };
        assert_eq!(a.choices["0"], 1);
        assert_eq!(a.choices["10"], 0);
    }
}
