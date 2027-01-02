//! Core owns connection identity, network and OS keychain. Business tables and
//! the encrypted checkpoint are committed together by their respective owners.
use super::connection::{self, Binding, Settings};
use super::security::secrets;
use crate::{backup::model::ControlConfig, state::AppState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taomni_storage::{Context, Protection};
use taomni_sync::{Action, Approval, Key, Kind, Outcome, Result};
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;
use zeroize::Zeroizing;

mod timeline;
mod transport;
pub(super) use transport::inspect;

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
        // Only the native managed catalog may supply an authenticated store ID.
        #[serde(skip)]
        managed: Option<Uuid>,
    },
    Automatic {
        id: Uuid,
        enabled: bool,
    },
    Review {
        id: Uuid,
        approval: Option<Approval>,
    },
    History {
        id: Uuid,
        offset: usize,
    },
    Restore {
        id: Uuid,
        version: Uuid,
        proof: Option<String>,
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
    session: Option<Uuid>,
}
fn vault_session(app: &AppHandle, required: bool) -> Result<Option<Uuid>> {
    required
        .then(|| app.state::<AppState>().core.vault.storage_session())
        .transpose()
}

impl Owner<'_> {
    fn check(&self) -> Result<()> {
        if vault_session(self.app, self.session.is_some())? != self.session {
            return Err("VAULT_LOCKED".into());
        }
        Ok(())
    }

    async fn run(&self, action: Action) -> Result<Outcome> {
        self.check()?;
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
        self.check()?;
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
    execute_checked(app, settings, config, profile, command, ctx, || Ok(())).await
}

pub(super) async fn execute_checked(
    app: &AppHandle,
    settings: &mut Settings,
    config: &ControlConfig,
    profile: Uuid,
    command: Command,
    ctx: &Context,
    authorize: impl Fn() -> Result<()> + Send + Sync,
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
            let dataset = settings
                .datasets
                .iter()
                .find(|d| d.space.id == id)
                .ok_or("NOT_FOUND")?;
            // Detaching never issues a remote tombstone. Retain the encrypted
            // checkpoint and any pending packet for a later explicit re-pair.
            secrets::remove(profile, &dataset.space, false).await?;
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
            managed,
        } => {
            let code = Zeroizing::new(code);
            let password = Zeroizing::new(password.unwrap_or_default());
            let id = Key::parse(dataset, &code)?.id;
            if super::providers::occupied(settings, id)
                || settings.datasets.iter().any(|d| d.kind == dataset)
            {
                return Err("NAME_CONFLICT".into());
            }
            let conn = lookup(&connection)?;
            let session = vault_session(app, managed.is_some())?;
            let grant = match dataset {
                Kind::Notes => code,
                Kind::Totp => Zeroizing::new(
                    crate::mfa::backend::pair_sync(&app.state::<AppState>(), id, &code, password)
                        .await?,
                ),
            };
            let folder = if create && managed.is_none() {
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
                session,
            };
            let review = transport::sync(&owner, &objects, create, None, ctx).await?;
            ctx.check().map_err(|e| e.to_string())?;
            authorize()?;
            let space = Binding {
                provider_id: None,
                id,
                connection,
                app_id: conn.app_id.clone(),
                account_id: conn.account_id.clone(),
                tenant_key: conn.tenant_key.clone(),
                folder,
                protection: Protection::Encrypted,
                managed,
            };
            secrets::save(app, profile, &space, false, &owner.grant).await?;
            authorize()?;
            settings.datasets.push(Dataset {
                kind: dataset,
                creating: create,
                confirmed: false,
                automatic: false,
                recovering: false,
                space,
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
        cmd @ (Command::Review { id, .. }
        | Command::History { id, .. }
        | Command::Restore { id, .. }) => {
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
            let objects = super::security::gate::guarded(
                app,
                connection::objects(app, provider, id).await?,
                binding,
                profile,
            )?;
            let session = vault_session(app, binding.managed.is_some())?;
            let grant = secrets::load(app, profile, binding, false).await?;
            let owner = Owner {
                app,
                kind: dataset.kind,
                id,
                grant,
                session,
            };
            if !dataset.confirmed && !matches!(cmd, Command::Review { .. }) {
                return Err("FIRST_REVIEW".into());
            }
            if let Command::History { offset, .. } = cmd {
                return timeline::page(&owner, &objects, offset, ctx).await;
            }
            let commit = matches!(
                cmd,
                Command::Review {
                    approval: Some(_),
                    ..
                } | Command::Restore { proof: Some(_), .. }
            );
            let creating = dataset.creating;
            if commit {
                settings.datasets[index].recovering = true;
                settings.save(app)?;
            }
            let result = match cmd {
                Command::Restore { version, proof, .. } => {
                    transport::restore(&owner, &objects, version, proof, ctx).await
                }
                Command::Review { approval, .. } => {
                    transport::sync(&owner, &objects, creating, approval, ctx).await
                }
                _ => unreachable!(),
            };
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
    if review.tag_conflict {
        return Err("TAG_CONFLICT".into());
    }
    if !review.conflicts.is_empty() {
        return Err("CONFLICT".into());
    }
    if review.removals > 0 || review.deletions > 0 {
        return Err("DELETE_REVIEW".into());
    }
    Ok(review.checkpoint || review.uploads > 0 || review.additions > 0 || review.updates > 0)
}

pub(super) async fn background(
    app: &AppHandle,
    settings: &mut Settings,
    config: &ControlConfig,
    profile: Uuid,
    id: Uuid,
    ctx: &Context,
    (pending, once): (&mut usize, bool),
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
    let objects = super::security::gate::guarded(
        app,
        connection::objects(app, provider, id).await?,
        binding,
        profile,
    )?;
    if once && !dataset.confirmed {
        return Err("FIRST_REVIEW".into());
    }
    let automatic = dataset.confirmed && (once || dataset.automatic) && !dataset.creating;
    if !automatic && !dataset.recovering {
        // Manual mode checks availability without decrypting any records.
        objects.list("s1-", ctx).await.map_err(|e| e.to_string())?;
        return Ok(());
    }
    *pending = usize::from(dataset.recovering);
    let session = vault_session(app, binding.managed.is_some())?;
    let grant = secrets::load(app, profile, binding, false).await?;
    let owner = Owner {
        app,
        kind: dataset.kind,
        id,
        grant,
        session,
    };
    if !automatic && owner.run(Action::Status).await?.pending.is_none() {
        settings.datasets[index].recovering = false;
        return settings.save(app);
    }
    let preview = match transport::sync(&owner, &objects, dataset.creating, None, ctx).await {
        Ok(preview) => preview,
        Err(e) => {
            if !ctx.cancel.is_cancelled()
                && let Ok(state) = owner.run(Action::LocalChanges).await
            {
                *pending = state.local_changes;
            }
            return Err(e);
        }
    };
    if dataset.recovering {
        let recovered = &mut settings.datasets[index];
        // A pending immutable first packet can only exist after the original
        // local confirmation transaction committed. Its replay just succeeded.
        recovered.confirmed = true;
        recovered.creating = false;
        recovered.recovering = false;
        settings.save(app)?;
    }
    *pending = 0;
    if !automatic {
        return Ok(());
    }
    *pending = preview.uploads + preview.additions + preview.updates + preview.deletions;
    match safe_to_commit(&preview) {
        Ok(false) => return Ok(()),
        Err(reason) => {
            let held = transport::advance(&owner, &objects, preview.proof, ctx).await?;
            *pending = held.deferred;
            return Err(reason);
        }
        Ok(true) => {}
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
mod tests;
