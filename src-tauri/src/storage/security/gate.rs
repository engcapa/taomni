//! Preserve offline drafts. Check authorization at the point where an
//! immutable business object would actually become visible on Drive.
use super::*;
use std::sync::Arc;
use taomni_storage::{AppendGuard, Error};

struct Gate {
    app: AppHandle,
    binding: Binding,
    profile: Uuid,
    session: Uuid,
    store: Uuid,
}
pub(in crate::storage) fn guarded(
    app: &AppHandle,
    objects: ObjectStore,
    binding: &Binding,
    profile: Uuid,
) -> Result<ObjectStore> {
    let Some(store) = binding.managed else {
        return Ok(objects);
    };
    let session = app.state::<AppState>().core.vault.storage_session()?;
    Ok(objects.guarded(Arc::new(Gate {
        app: app.clone(),
        binding: binding.clone(),
        profile,
        session,
        store,
    })))
}

fn reason(code: &str) -> Error {
    match code {
        "VAULT_LOCKED" | "VAULT_EMPTY" => Error::VaultLocked,
        "AUTH_REQUIRED" => Error::Authorization,
        "ACCESS_REVOKED" | "IDENTITY_CHANGED" | "WRONG_RECOVERY" => Error::Revoked,
        "CANCELLED" => Error::Cancelled,
        "NETWORK" => Error::Network,
        "TIMEOUT" => Error::Timeout,
        "RATE_LIMITED" => Error::RateLimited,
        "FORKED" | "AMBIGUOUS" => Error::Forked,
        "NOT_FOUND" | "HISTORY_MISSING" => Error::HistoryMissing,
        "INCOMPATIBLE" => Error::Format,
        "LOCAL_IO" => Error::Local,
        _ => Error::Integrity,
    }
}
impl Gate {
    fn active(&self) -> Result<()> {
        if self.app.state::<AppState>().core.vault.storage_session()? != self.session {
            return Err("VAULT_LOCKED".into());
        }
        Ok(())
    }
    async fn verify(&self, id: Uuid, ctx: &Context) -> Result<()> {
        self.active()?;
        let app = &self.app;
        let settings = Settings::load(app)?;
        let config = crate::backup::control::load(app)?;
        let conn = config
            .connections
            .iter()
            .find(|c| c.id == self.binding.connection)
            .ok_or("AUTH_REQUIRED")?;
        self.binding.check(conn)?;
        let local = settings
            .stores
            .iter()
            .find(|s| s.id() == self.store && s.bound())
            .ok_or("ACCESS_REVOKED")?;
        local.binding.check(conn)?;
        if id != self.binding.id || Uuid::parse_str(&config.device.id) != Ok(self.profile) {
            return Err("IDENTITY_CHANGED".into());
        }
        let remote = remote::connect(
            app,
            &settings,
            conn,
            self.store,
            &local.parent,
            &local.binding.folder,
        )
        .await?;
        let head = remote.current(Some(local), ctx).await?;
        let locker = secrets::unlock(app, self.profile, local).await?;
        if head.identity(local.device)? != locker.key.public {
            return Err("ACCESS_REVOKED".into());
        }
        let directory = remote.open(&locker.recovery()?, &head, ctx).await?;
        if !directory
            .catalog
            .items
            .iter()
            .any(|i| i.id == id && i.folder == self.binding.folder)
        {
            return Err("ACCESS_REVOKED".into());
        }
        self.active()?;
        remote.remember(&head)
    }
}
#[async_trait::async_trait]
impl AppendGuard for Gate {
    async fn authorize(&self, id: Uuid, ctx: &Context) -> taomni_storage::Result<()> {
        self.verify(id, ctx).await.map_err(|e| reason(&e))
    }
}

#[test]
fn do_not_treat_a_fork_locked_vault_or_missing_control_as_transient_offline() {
    assert_eq!(reason("FORKED"), Error::Forked);
    assert_eq!(reason("VAULT_LOCKED"), Error::VaultLocked);
    assert_eq!(reason("NOT_FOUND"), Error::HistoryMissing);
    assert_eq!(reason("NETWORK"), Error::Network);
    assert_eq!(reason("unrecognized"), Error::Integrity);
}
