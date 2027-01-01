//! Desktop admission, profile scope and background progress for shared storage.
mod background;
mod connection;
mod datasets;
mod files;
mod jobs;
pub(crate) use jobs::StorageJobs;

use crate::backup::{
    control,
    feishu::auth,
    model::{AuthorizationSession, NetworkConfig},
};
use connection::{Binding, Settings};
use serde::Deserialize;
use serde_json::{Value, json};
use taomni_storage::{Change, Protection, SpaceKey, VersionedStore};
use tauri::{AppHandle, Manager, WebviewWindow};
use uuid::Uuid;
use zeroize::Zeroizing;

/// Called with the Feishu connection lock held. Never wait for a transfer
/// here, since it may itself be waiting to refresh the same grant.
pub(crate) fn guard_account_change(
    app: &AppHandle,
    connection: &str,
) -> Result<std::fs::File, String> {
    let lock = StorageJobs::lock_profile(app)?;
    Settings::load(app)?.allow_reassignment(connection)?;
    Ok(lock)
}

fn admit(app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    if !crate::windowing::origin::main_shell_allowed(app, window) {
        return Err("PERMISSION".into());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn storage_status(app: AppHandle, window: WebviewWindow) -> Result<Value, String> {
    admit(&app, &window)?;
    let settings = Settings::load(&app)?;
    let config = control::load(&app)?;
    let active = app.state::<StorageJobs>().progress();
    let health = app.state::<StorageJobs>().worker().snapshot();
    let mut connections: Vec<_> = config
        .connections
        .iter()
        .map(|c| {
            json!({"id": c.id, "label": c.label, "account": c.account_name,
            "registered": !c.account_id.is_empty()})
        })
        .collect();
    // Keep local recovery reachable if the shared account was removed.
    for space in settings
        .spaces
        .iter()
        .chain(settings.datasets.iter().map(|d| &d.space))
    {
        if !connections
            .iter()
            .any(|entry| entry["id"] == space.connection)
        {
            connections.push(json!({"id":space.connection,"label":"Feishu","account":"",
                "registered":false,"detached":true}));
        }
    }
    let spaces: Vec<_> = settings
        .spaces
        .iter()
        .map(|s| {
            json!({
                "id":s.id,"connection":s.connection,"folder":s.folder,"protection":s.protection,
                "available":config.connections.iter().any(|c|s.check(c).is_ok())
            })
        })
        .collect();
    let datasets: Vec<_> = settings
        .datasets
        .iter()
        .map(|d| {
            json!({
                "id":d.space.id,"connection":d.space.connection,"kind":d.kind,"confirmed":d.confirmed,"automatic":d.automatic,"recovering":d.recovering,
                "available":config.connections.iter().any(|c|d.space.check(c).is_ok())
            })
        })
        .collect();
    Ok(
        json!({"health":health,"datasets":datasets,"spaces":spaces,"connections":connections,"proxy":settings.proxy,"active":active}),
    )
}

#[tauri::command]
pub(crate) async fn storage_connect(
    app: AppHandle,
    window: WebviewWindow,
    selection: Option<String>,
    restart: bool,
) -> Result<AuthorizationSession, String> {
    admit(&app, &window)?;
    auth::start_storage(&app, selection, restart, Settings::load(&app)?.proxy)
}

#[tauri::command]
pub(crate) async fn storage_new_code(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<String, String> {
    admit(&app, &window)?;
    Ok(SpaceKey::generate()
        .map_err(|e| e.to_string())?
        .recovery_code()
        .to_string())
}

#[tauri::command]
pub(crate) async fn storage_cancel(
    app: AppHandle,
    window: WebviewWindow,
    id: Uuid,
) -> Result<(), String> {
    admit(&app, &window)?;
    app.state::<StorageJobs>().cancel(id)
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Request {
    Wake {
        changed: Option<taomni_sync::Kind>,
    },
    Dataset {
        action: datasets::Command,
    },
    Proxy {
        proxy: NetworkConfig,
    },
    Folders {
        connection: String,
        parent: String,
    },
    Bind {
        connection: String,
        folder: String,
        code: String,
        create: Option<Protection>,
    },
    Space {
        id: Uuid,
        action: Action,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Action {
    ReadText {
        object: Uuid,
        version: Uuid,
        task: Uuid,
    },
    SaveText {
        object: Option<Uuid>,
        base: Option<Uuid>,
        path: String,
        text: String,
        task: Uuid,
    },
    Downloads,
    StopDownload {
        operation: Uuid,
    },
    List,
    Pending,
    ExportPending {
        operation: Uuid,
    },
    History {
        object: Uuid,
        offset: usize,
    },
    Import {
        object: Option<Uuid>,
        path: String,
        parents: Vec<Uuid>,
    },
    Update {
        object: Uuid,
        path: String,
        parents: Vec<Uuid>,
        change: Change,
    },
    Export {
        object: Uuid,
        version: Uuid,
    },
    Retry {
        operation: Uuid,
    },
    Discard {
        operation: Uuid,
    },
    Leave,
    Probe {
        multipart: bool,
    },
}

#[tauri::command]
pub(crate) async fn storage_run(
    app: AppHandle,
    window: WebviewWindow,
    request: Request,
) -> Result<Value, String> {
    admit(&app, &window)?;
    if let Request::Wake { changed } = request {
        app.state::<StorageJobs>().worker().wake(&app, changed)?;
        return Ok(Value::Null);
    }
    let task = match &request {
        Request::Space {
            action: Action::ReadText { task, .. } | Action::SaveText { task, .. },
            ..
        } => Some(*task),
        _ => None,
    };
    // Admission happens before reading any binding, opening a native dialog or
    // applying an approval. Never retry a command whose effects may have begun.
    let jobs = app.state::<StorageJobs>();
    let _foreground = jobs.worker().foreground().await?;
    let lease = StorageJobs::acquire_for(&app, task)?;
    let ctx = &lease.ctx;
    let mut settings = Settings::load(&app)?;
    let config = control::load(&app)?;
    let writer = Uuid::parse_str(&config.device.id).map_err(|_| "INTEGRITY")?;
    let lookup = |id: &str| {
        config
            .connections
            .iter()
            .find(|c| c.id == id && !c.account_id.is_empty())
            .ok_or("AUTH_REQUIRED")
    };
    match request {
        Request::Wake { .. } => unreachable!(),
        Request::Dataset { action } => {
            datasets::execute(&app, &mut settings, &config, writer, action, ctx).await
        }
        Request::Proxy { proxy } => {
            crate::backup::network::client(&app.state::<crate::state::AppState>(), &proxy)
                .map_err(|_| "PROXY")?;
            settings.proxy = proxy;
            settings.save(&app)?;
            Ok(Value::Null)
        }
        Request::Folders { connection, parent } => {
            let provider =
                connection::drive(&app, &settings.proxy, lookup(&connection)?, &parent).await?;
            Ok(json!(
                provider.folders(ctx).await.map_err(|e| e.to_string())?
            ))
        }
        Request::Bind {
            connection,
            folder,
            code,
            create,
        } => {
            let code = Zeroizing::new(code);
            let key = SpaceKey::parse(code.trim()).map_err(|e| e.to_string())?;
            let id = key.namespace();
            let conn = lookup(&connection)?;
            if settings.spaces.iter().any(|s| s.id == id) {
                return Err("NAME_CONFLICT".into());
            }
            let folder = if create.is_some() {
                let parent = connection::drive(&app, &settings.proxy, conn, &folder).await?;
                // The pairing secret determines a random stable name. Recover an
                // interrupted folder creation without adopting an unrelated root.
                let name = format!("taomni-storage-v1-{}", id.simple());
                let choices: Vec<_> = parent
                    .folders(ctx)
                    .await
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .filter(|f| f.name == name)
                    .collect();
                match choices.as_slice() {
                    [] => {
                        parent
                            .create_folder(&name, ctx)
                            .await
                            .map_err(|e| e.to_string())?
                            .token
                    }
                    [existing] => existing.token.clone(),
                    _ => return Err("AMBIGUOUS".into()),
                }
            } else {
                folder
            };
            let provider = connection::drive(&app, &settings.proxy, conn, &folder).await?;
            let objects = connection::objects(&app, provider, id).await?;
            let space = match create {
                Some(mode) => VersionedStore::create(objects, key, mode, writer, ctx).await,
                None => VersionedStore::open(objects, key, writer, ctx).await,
            }
            .map_err(|e| e.to_string())?;
            space.catalog(ctx).await.map_err(|e| e.to_string())?;
            ctx.check().map_err(|e| e.to_string())?;
            connection::credentials(writer, id, move |entry| {
                entry
                    .set_password(code.trim())
                    .map_err(|_| "KEY_REQUIRED".into())
            })
            .await?;
            settings.spaces.push(Binding {
                id,
                connection,
                app_id: conn.app_id.clone(),
                account_id: conn.account_id.clone(),
                tenant_key: conn.tenant_key.clone(),
                folder,
                protection: space.protection(),
            });
            settings.save(&app)?;
            Ok(json!({"id":id}))
        }
        Request::Space { id, action } => {
            let binding = settings
                .spaces
                .iter()
                .find(|s| s.id == id)
                .ok_or("NOT_FOUND")?;
            if matches!(action, Action::Leave) {
                let dir = connection::root(&app)?
                    .join("objects")
                    .join(id.simple().to_string());
                if dir.try_exists().map_err(|_| "LOCAL_IO")? {
                    for item in std::fs::read_dir(&dir).map_err(|_| "LOCAL_IO")? {
                        if item
                            .map_err(|_| "LOCAL_IO")?
                            .path()
                            .extension()
                            .is_some_and(|v| v == "pending" || v == "download")
                        {
                            return Err("PENDING_WRITES".into());
                        }
                    }
                }
                connection::credentials(writer, id, |entry| match entry.delete_credential() {
                    Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                    Err(_) => Err("KEY_REQUIRED".into()),
                })
                .await?;
                settings.spaces.retain(|s| s.id != id);
                settings.save(&app)?;
                if dir.is_dir() {
                    std::fs::remove_dir_all(dir).map_err(|_| "LOCAL_IO")?
                }
                return Ok(Value::Null);
            }
            if matches!(
                action,
                Action::Downloads
                    | Action::StopDownload { .. }
                    | Action::Pending
                    | Action::ExportPending { .. }
                    | Action::Discard { .. }
            ) {
                let local = connection::open(&app, None, binding, writer).await?;
                return files::execute(&app, &window, &local, action, ctx)
                    .await
                    .map_err(|e| e.to_string());
            }
            let conn = lookup(&binding.connection)?;
            binding.check(conn)?;
            let drive = connection::drive(&app, &settings.proxy, conn, &binding.folder).await?;
            let space = connection::open(&app, Some(drive.clone()), binding, writer).await?;
            if let Action::Probe { multipart } = action {
                space.catalog(ctx).await.map_err(|e| e.to_string())?;
                return Ok(json!(
                    drive
                        .probe_versions(multipart, ctx)
                        .await
                        .map_err(|e| e.to_string())?
                ));
            }
            files::execute(&app, &window, &space, action, ctx)
                .await
                .map_err(|e| e.to_string())
        }
    }
}
