use super::Action;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use taomni_storage::{Change, Context, Error, Mutation, Result, Version, VersionedStore};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

fn summary(v: &Version) -> Value {
    json!({"id":v.id,"object":v.object_id,"path":v.path,"parents":v.parents,"created":v.created_ms,
        "size":v.size(),"writer":v.writer,"deleted":v.deleted(),"change":v.change})
}

fn allowed(app: &AppHandle, path: &Path, save: bool) -> Result<()> {
    let canonical = if save {
        path.parent().ok_or(Error::Invalid)?.canonicalize()?
    } else {
        path.canonicalize()?
    };
    let paths = app.path();
    for root in [
        paths.app_data_dir(),
        paths.app_local_data_dir(),
        paths.app_config_dir(),
        paths.app_cache_dir(),
    ] {
        let root = root.map_err(|_| Error::Local)?;
        if root.try_exists()? && canonical.starts_with(root.canonicalize()?) {
            return Err(Error::Permission);
        }
    }
    let control = super::connection::root(app).map_err(|_| Error::Local)?;
    if canonical.starts_with(control.canonicalize()?) {
        return Err(Error::Permission);
    }
    crate::workspace::viewer_io::reject_private_document_target(&canonical)
        .map_err(|_| Error::Permission)?;
    Ok(())
}

/// File paths are selected in a native dialog. The renderer cannot supply
/// arbitrary paths to read, upload or overwrite.
async fn pick(window: &WebviewWindow, name: Option<String>, ctx: &Context) -> Result<PathBuf> {
    ctx.check()?;
    ctx.report("choosing", 0, None);
    let window = window.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = window.dialog().file().set_parent(&window);
        let chosen = match name {
            None => dialog.set_title("Select file to open").blocking_pick_file(),
            Some(name) => dialog
                .set_title("Save as")
                .set_file_name(name)
                .blocking_save_file(),
        };
        chosen
            .ok_or(Error::Cancelled)?
            .into_path()
            .map_err(|_| Error::Invalid)
    })
    .await
    .map_err(|_| Error::Local)?
}

async fn destination(
    app: &AppHandle,
    window: &WebviewWindow,
    record: &Version,
    ctx: &Context,
) -> Result<PathBuf> {
    let name = record
        .path
        .rsplit('/')
        .next()
        .ok_or(Error::Invalid)?
        .to_owned();
    let target = pick(window, Some(name), ctx).await?;
    ctx.check()?;
    super::admit(app, window).map_err(|_| Error::Permission)?;
    allowed(app, &target, true)?;
    Ok(target)
}

pub(super) async fn execute(
    app: &AppHandle,
    window: &WebviewWindow,
    store: &VersionedStore,
    action: Action,
    ctx: &Context,
) -> Result<Value> {
    match action {
        Action::Pending => {
            return Ok(json!(
                store.pending()?.iter().map(summary).collect::<Vec<_>>()
            ));
        }
        Action::ExportPending { operation } => {
            let record = store
                .pending()?
                .into_iter()
                .find(|v| v.id == operation)
                .ok_or(Error::Missing)?;
            let target = destination(app, window, &record, ctx).await?;
            store.export_pending(operation, &target, ctx).await?;
            return Ok(Value::Null);
        }
        Action::Retry { operation } => return Ok(summary(&store.publish(operation, ctx).await?)),
        Action::Discard { operation } => {
            store.discard(operation)?;
            return Ok(Value::Null);
        }
        _ => {}
    }
    let catalog = store.catalog(ctx).await?;
    let (request, source) = match action {
        Action::List => {
            let mut heads = vec![];
            for id in catalog.objects() {
                for v in catalog.heads(id) {
                    heads.push(summary(catalog.get(id, v)?));
                }
            }
            let pending = store.pending()?.iter().map(summary).collect::<Vec<_>>();
            return Ok(json!({"heads":heads,"pending":pending}));
        }
        Action::History { object, offset } => {
            let page = catalog.history(object, offset, 51);
            return Ok(
                json!({"versions":page.iter().take(50).map(|v|summary(v)).collect::<Vec<_>>(),"more":page.len()>50}),
            );
        }
        Action::Import {
            object,
            path,
            parents,
        } => {
            let source = pick(window, None, ctx).await?;
            ctx.check()?;
            super::admit(app, window).map_err(|_| Error::Permission)?;
            allowed(app, &source, false)?;
            let path = if path.is_empty() {
                source
                    .file_name()
                    .and_then(|s| s.to_str())
                    .ok_or(Error::Invalid)?
                    .to_owned()
            } else {
                path
            };
            (
                Mutation {
                    operation: Uuid::new_v4(),
                    object: object.unwrap_or_else(Uuid::new_v4),
                    parents,
                    path,
                    change: Change::Save,
                },
                Some(source),
            )
        }
        Action::Update {
            object,
            path,
            parents,
            change,
        } => (
            Mutation {
                operation: Uuid::new_v4(),
                object,
                parents,
                path,
                change,
            },
            None,
        ),
        Action::Export { object, version } => {
            let record = catalog.get(object, version)?;
            let target = destination(app, window, record, ctx).await?;
            store.export(record, &target, ctx).await?;
            return Ok(Value::Null);
        }
        _ => return Err(Error::Invalid),
    };
    let version = store
        .stage(&catalog, request, source.as_deref(), ctx)
        .await?;
    Ok(summary(&store.publish(version.id, ctx).await?))
}
