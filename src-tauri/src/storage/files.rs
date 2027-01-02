mod recovery;
use super::Action;
pub(super) use recovery::recover_files;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use taomni_storage::{Activity, Change, Context, Error, Mutation, Result, Version, VersionedStore};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

fn summary(v: &Version) -> Value {
    json!({"id":v.id,"object":v.object_id,"path":v.path,"parents":v.parents,"created":v.created_ms,
        "size":v.size(),"writer":v.writer,"deleted":v.deleted(),"change":v.change})
}

pub(super) fn allowed(app: &AppHandle, path: &Path, save: bool) -> Result<()> {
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
    let parent = target.parent().ok_or(Error::Invalid)?.canonicalize()?;
    Ok(parent.join(target.file_name().ok_or(Error::Invalid)?))
}

pub(super) async fn execute(
    app: &AppHandle,
    window: &WebviewWindow,
    id: Uuid,
    store: &VersionedStore,
    action: Action,
    ctx: &Context,
) -> Result<Value> {
    match action {
        Action::Unlink { object } => {
            store.unlink(object)?;
            update_links(app, id, store);
            return Ok(Value::Null);
        }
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
        Action::Retry { operation } => {
            if !store.pending()?.iter().any(|v| v.id == operation) {
                return Err(Error::Missing);
            }
            store.permit_retry(operation)?;
            return Ok(summary(&publish(store, operation, ctx).await?));
        }
        Action::StopDownload { operation } => {
            store.stop_download(operation)?;
            return Ok(Value::Null);
        }
        Action::Downloads => {
            return Ok(json!(
                store
                    .downloads()?
                    .iter()
                    .map(|(id, d)| json!({"id":id,"version":d.version}))
                    .collect::<Vec<_>>()
            ));
        }
        Action::Discard { operation } => {
            store.discard(operation)?;
            return Ok(Value::Null);
        }
        _ => {}
    }
    // Save against the last authenticated view first, before doing any IO
    // with Drive. Publishing performs an independent online parent check.
    let local_first = matches!(action, Action::SaveText { .. } | Action::Import { .. });
    let cached = store.cached_catalog();
    if let Action::ReadText {
        object, version, ..
    } = &action
        && let Ok(view) = &cached
        && let Ok(record) = view.get(*object, *version)
        && let Ok(text) = store.local_text(record, ctx).await
    {
        ctx.check()?;
        return Ok(Value::String(text));
    }
    let (base, offline) = match (local_first, cached) {
        (true, Ok(cached)) => (cached, false),
        (_, cache) => match store.catalog(ctx).await {
            Ok(online) => (online, false),
            Err(e) if transient(&e) && !ctx.cancel.is_cancelled() => (cache?, true),
            Err(e) => return Err(e),
        },
    };
    let catalog = store.editing_catalog(base)?;
    let import_link = matches!(action, Action::Import { link: true, .. });
    let (request, source) = match action {
        Action::ReadText {
            object, version, ..
        } => {
            let record = catalog.get(object, version)?;
            let text = if offline || store.is_queued(record.id)? {
                store.local_text(record, ctx).await?
            } else {
                match store.read_text(record, ctx).await {
                    Err(e) if transient(&e) && !ctx.cancel.is_cancelled() => {
                        store.local_text(record, ctx).await?
                    }
                    result => result?,
                }
            };
            return Ok(Value::String(text));
        }
        Action::SaveText {
            object,
            base,
            path,
            text,
            ..
        } => {
            if object.is_some() != base.is_some() {
                return Err(Error::Invalid);
            }
            let operation = Uuid::new_v4();
            let change = Mutation {
                operation,
                object: object.unwrap_or_else(Uuid::new_v4),
                parents: base.into_iter().collect(),
                path,
                change: Change::Save,
            };
            store.permit_retry(operation)?;
            let text = zeroize::Zeroizing::new(text);
            let record = match store.stage_text(&catalog, change, &text, ctx).await {
                Ok(v) => v,
                Err(e) => {
                    store.pause(operation)?;
                    return Err(e);
                }
            };
            return deliver(store, record, ctx, offline).await;
        }
        Action::Link {
            object,
            version,
            existing,
        } => {
            let record = catalog.current(object)?;
            if record.id != version || store.is_queued(version)? {
                return Err(Error::Stale);
            }
            let path = if existing {
                let source = pick(window, None, ctx).await?;
                super::admit(app, window).map_err(|_| Error::Permission)?;
                allowed(app, &source, false)?;
                source
            } else {
                let target = destination(app, window, record, ctx).await?;
                ctx.activity(Activity::Transfer);
                store.export(record, &target, ctx).await?;
                target
            };
            allowed(app, &path, false)?;
            store.link(record, &path, ctx).await?;
            update_links(app, id, store);
            return Ok(Value::Null);
        }
        Action::List => {
            let mut heads = vec![];
            for id in catalog.objects() {
                for v in catalog.heads(id) {
                    let mut head = summary(catalog.get(id, v)?);
                    head["queued"] = json!(store.is_queued(v)?);
                    heads.push(head);
                }
            }
            let pending = store.pending()?.iter().map(summary).collect::<Vec<_>>();
            let links = store.links()?.into_iter().map(|link|
                json!({"object":link.object,"version":link.version,"path":link.path,"staged":link.staged})
            ).collect::<Vec<_>>();
            return Ok(json!({"heads":heads,"pending":pending,"offline":offline,"links":links}));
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
            link,
        } => {
            if link && (object.is_some() || !parents.is_empty()) {
                return Err(Error::Invalid);
            }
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
            let op = store.start_download(object, version, target.clone())?;
            download(app, store, op, record, &target, ctx).await?;
            return Ok(Value::Null);
        }
        _ => return Err(Error::Invalid),
    };
    let result = stage_and_publish(
        store,
        &catalog,
        request,
        source.as_deref(),
        ctx,
        offline,
        import_link,
    )
    .await;
    if import_link {
        update_links(app, id, store);
    }
    result
}

fn update_links(app: &AppHandle, id: Uuid, store: &VersionedStore) {
    if let Ok(links) = store.links() {
        app.state::<super::StorageJobs>()
            .worker()
            .links(id, links.len());
    }
}

pub(super) async fn stage_and_publish(
    store: &VersionedStore,
    catalog: &taomni_storage::Catalog,
    request: Mutation,
    source: Option<&Path>,
    ctx: &Context,
    offline: bool,
    link: bool,
) -> Result<Value> {
    let op = request.operation;
    store.permit_retry(op)?;
    let record = match store.stage(catalog, request, source, ctx).await {
        Ok(v) => v,
        Err(e) => {
            store.pause(op)?;
            return Err(e);
        }
    };
    if link
        && let Err(e) = store
            .link(&record, source.ok_or(Error::Invalid)?, ctx)
            .await
    {
        store.pause(op)?;
        return Err(e);
    }
    deliver(store, record, ctx, offline).await
}

async fn deliver(
    store: &VersionedStore,
    record: Version,
    ctx: &Context,
    offline: bool,
) -> Result<Value> {
    let mut queued = offline;
    for parent in &record.parents {
        queued |= store.is_queued(*parent)?;
    }
    if !queued {
        match publish(store, record.id, ctx).await {
            Ok(saved) => return Ok(summary(&saved)),
            Err(e) if transient(&e) && !ctx.cancel.is_cancelled() => {}
            Err(e) => return Err(e),
        }
    }
    ctx.check()?;
    let mut draft = summary(&record);
    draft["queued"] = json!(true);
    Ok(draft)
}

fn transient(e: &Error) -> bool {
    matches!(
        e,
        Error::Network
            | Error::Timeout
            | Error::RateLimited
            | Error::Unknown
            | Error::Authorization
            | Error::Quota
    )
}

pub(super) async fn publish(store: &VersionedStore, op: Uuid, ctx: &Context) -> Result<Version> {
    ctx.activity(Activity::Transfer);
    let result = store.publish(op, ctx).await;
    if result.is_ok() {
        ctx.activity(Activity::Committed);
    }
    if let Err(ref e) = result
        && (!transient(e) || ctx.cancel.is_cancelled())
    {
        store.pause(op)?;
    }
    result
}

pub(super) async fn download(
    app: &AppHandle,
    store: &VersionedStore,
    op: Uuid,
    record: &Version,
    target: &Path,
    ctx: &Context,
) -> Result<()> {
    let result = async {
        allowed(app, target, true)?;
        let parent = target.parent().ok_or(Error::Invalid)?;
        if parent.canonicalize()? != parent || target.try_exists()? {
            return Err(Error::Permission);
        }
        ctx.activity(Activity::Transfer);
        store.export(record, target, ctx).await
    }
    .await;
    if !result.as_ref().is_err_and(transient) || ctx.cancel.is_cancelled() {
        store.stop_download(op)?;
    }
    result
}
