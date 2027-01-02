//! Bridge to the existing profile keychain, proxy and Feishu refresh lock.
//! This layer never constructs a backup target or persists an OAuth token.
use crate::backup::{
    control,
    feishu::auth,
    model::{FeishuConnection, NetworkConfig},
    network,
};
use crate::state::AppState;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use taomni_storage::{
    Access, Context, Error, ObjectStore, Protection, SpaceKey, VersionedStore,
    feishu::{Authorization, Feishu},
};
use tauri::{AppHandle, Manager};
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Binding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    pub id: Uuid,
    pub connection: String,
    pub app_id: String,
    pub account_id: String,
    pub tenant_key: String,
    pub folder: String,
    pub protection: Protection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed: Option<Uuid>,
}

impl Binding {
    pub fn check(&self, conn: &FeishuConnection) -> Result<(), String> {
        super::providers::require(
            self.provider_id.as_deref(),
            Some(conn.provider_id.as_deref().unwrap_or("feishu")),
        )?;
        if self.managed.is_some() && self.protection == Protection::Original {
            return Err("CAPABILITY_UNSUPPORTED".into());
        }
        if self.connection != conn.id
            || self.app_id != conn.app_id
            || self.account_id != conn.account_id
            || self.tenant_key != conn.tenant_key
            || self.account_id.is_empty()
        {
            return Err("IDENTITY_CHANGED".into());
        }
        Ok(())
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Settings {
    pub proxy: NetworkConfig,
    pub spaces: Vec<Binding>,
    #[serde(default)]
    pub automatic_files: std::collections::BTreeSet<Uuid>,
    #[serde(default)]
    pub datasets: Vec<super::datasets::Dataset>,
    #[serde(default)]
    pub stores: Vec<super::security::Enrollment>,
}

pub(super) fn root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = control::root(app)?.with_file_name("storage-control");
    std::fs::create_dir_all(&dir).map_err(|_| "LOCAL_IO")?;
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("LOCAL_IO".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| "LOCAL_IO")?;
    }
    Ok(dir)
}
impl Settings {
    pub(super) fn allow_reassignment(&self, connection: &str) -> Result<(), String> {
        if self
            .spaces
            .iter()
            .chain(self.datasets.iter().map(|d| &d.space))
            .chain(self.stores.iter().map(|d| &d.binding))
            .any(|s| s.connection == connection)
        {
            Err("Feishu connection is used by centralized storage. Use the original account or add another connection.".into())
        } else {
            Ok(())
        }
    }

    pub fn load(app: &AppHandle) -> Result<Self, String> {
        match std::fs::read(root(app)?.join("spaces.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "INTEGRITY".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            _ => Err("LOCAL_IO".into()),
        }
    }
    pub fn save(&self, app: &AppHandle) -> Result<(), String> {
        control::write_json(&root(app)?.join("spaces.json"), self).map_err(|_| "LOCAL_IO".into())
    }
}

struct SharedAuthorization {
    app: AppHandle,
    connection: FeishuConnection,
    client: reqwest::Client,
}

#[async_trait]
impl Authorization for SharedAuthorization {
    async fn token(
        &self,
        rejected: Option<&str>,
        ctx: &Context,
    ) -> taomni_storage::Result<Zeroizing<String>> {
        ctx.check()?;
        let bearer = auth::connection_token(
            &self.app,
            &self.connection,
            &self.client,
            &ctx.cancel,
            rejected,
        )
        .await
        .map(Zeroizing::new)
        .map_err(|e| {
            if ctx.cancel.is_cancelled() {
                Error::Cancelled
            } else if crate::backup::failure::classify(&e)
                == crate::backup::failure::FailureKind::Transient
            {
                Error::Network
            } else {
                Error::Authorization
            }
        })?;
        #[cfg(debug_assertions)]
        if self.connection.app_id == "cli_qa_fixture"
            && !matches!(
                bearer.as_str(),
                "synthetic-qa-access" | "synthetic-qa-fresh"
            )
        {
            return Err(Error::Authorization);
        }
        Ok(bearer)
    }
}

pub(super) async fn drive(
    app: &AppHandle,
    proxy: &NetworkConfig,
    conn: &FeishuConnection,
    folder: &str,
) -> Result<Arc<Feishu>, String> {
    super::providers::require(conn.provider_id.as_deref(), None)?;
    let client = network::client(&app.state::<AppState>(), proxy).map_err(|_| "PROXY")?;
    let auth = SharedAuthorization {
        app: app.clone(),
        connection: conn.clone(),
        client: client.clone(),
    };
    let work = root(app)?.join("transfers").join(
        Uuid::parse_str(&conn.id)
            .map_err(|_| "AUTH_REQUIRED")?
            .to_string(),
    );
    let provider = Feishu::new(client, Arc::new(auth), folder.into(), &work)
        .await
        .map_err(|e| e.to_string())?;
    // The backup fixture validates the QA-only application ID, profile and
    // explicit IPv4 loopback address. Only its synthetic grant can use it.
    #[cfg(debug_assertions)]
    if conn.app_id == "cli_qa_fixture" {
        let fixture = crate::backup::qa::fixture(app)?
            .filter(|fixture| fixture.connection_id == conn.id)
            .ok_or("PERMISSION")?;
        let port = reqwest::Url::parse(&fixture.endpoint)
            .ok()
            .and_then(|url| url.port())
            .ok_or("PERMISSION")?;
        return provider
            .with_qa_loopback(port)
            .map(Arc::new)
            .map_err(|e| e.to_string());
    }
    Ok(Arc::new(provider))
}

pub(super) async fn objects(
    app: &AppHandle,
    drive: Arc<Feishu>,
    id: Uuid,
) -> Result<ObjectStore, String> {
    ObjectStore::bind(drive, id, &root(app)?.join("objects"), Access::Append)
        .await
        .map_err(|e| e.to_string())
}

pub(super) async fn open(
    app: &AppHandle,
    drive: Option<Arc<Feishu>>,
    binding: &Binding,
    writer: Uuid,
) -> Result<VersionedStore, String> {
    let code = super::security::secrets::load(app, writer, binding, true).await?;
    let key = SpaceKey::parse(&code).map_err(|_| "KEY_REQUIRED")?;
    VersionedStore::from_binding(
        match drive {
            Some(drive) => super::security::gate::guarded(
                app,
                objects(app, drive, binding.id).await?,
                binding,
                writer,
            )?,
            None => ObjectStore::local_drafts(binding.id, &root(app)?.join("objects"))
                .await
                .map_err(|e| e.to_string())?,
        },
        key,
        binding.protection,
        writer,
    )
    .map_err(|e| e.to_string())
}

pub(super) async fn credentials<T: Send + 'static>(
    profile: Uuid,
    id: Uuid,
    action: impl FnOnce(keyring::Entry) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    keychain("taomni.storage.v1", profile, id, action).await
}

pub(super) async fn keychain<T: Send + 'static>(
    service: &'static str,
    profile: Uuid,
    id: Uuid,
    action: impl FnOnce(keyring::Entry) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    // Secret Service can create a nested runtime. Run the entire transaction
    // off the async worker, exactly as the existing credential service does.
    tauri::async_runtime::spawn_blocking(move || {
        crate::backup::credentials::with_os_store(move || {
            let entry = keyring::Entry::new(service, &format!("{profile}/{id}"))
                .map_err(|_| "KEY_REQUIRED")?;
            action(entry)
        })
    })
    .await
    .map_err(|_| "KEY_REQUIRED")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reauthorization_requires_same_tenant_user_and_application() {
        let conn = FeishuConnection {
            provider_id: None,
            id: "c".into(),
            app_id: "app".into(),
            label: "".into(),
            origin: "".into(),
            account_id: "user".into(),
            account_name: "".into(),
            tenant_key: "t".into(),
            auth_protocol_version: 1,
            scope_manifest_version: 1,
            registration_pending: false,
        };
        let b = Binding {
            provider_id: None,
            id: Uuid::new_v4(),
            connection: "c".into(),
            app_id: "app".into(),
            account_id: "user".into(),
            tenant_key: "t".into(),
            folder: "root".into(),
            protection: Protection::Encrypted,
            managed: None,
        };
        assert!(b.check(&conn).is_ok());
        let settings = Settings {
            spaces: vec![b.clone()],
            ..Default::default()
        };
        assert!(settings.allow_reassignment("c").is_err());
        let only_notes = Settings {
            datasets: vec![super::super::datasets::Dataset {
                kind: taomni_sync::Kind::Notes,
                space: b.clone(),
                creating: false,
                confirmed: false,
                automatic: false,
                recovering: false,
            }],
            ..Default::default()
        };
        assert!(only_notes.allow_reassignment("c").is_err());
        assert!(settings.allow_reassignment("other").is_ok());
        assert!(Settings::default().allow_reassignment("c").is_ok());
        assert!(
            b.check(&FeishuConnection {
                tenant_key: "other".into(),
                ..conn.clone()
            })
            .is_err()
        );
        assert!(
            b.check(&FeishuConnection {
                account_id: "other".into(),
                ..conn.clone()
            })
            .is_err()
        );
        assert!(
            b.check(&FeishuConnection {
                app_id: "other".into(),
                ..conn
            })
            .is_err()
        );
    }
}
