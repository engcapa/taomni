//! Resume only explicitly approved transfers. One conflicting local path must
//! not prevent unrelated objects from advancing during the same pass.
use super::{allowed, download, publish, transient};
use crate::storage::background::Health;
use std::collections::BTreeSet;
use taomni_storage::{Catalog, Context, Error, LinkChange, LocalLink, Result, VersionedStore};
use tauri::{AppHandle, Emitter};

pub(in crate::storage) async fn recover_files(
    app: &AppHandle,
    store: &VersionedStore,
    ctx: &Context,
    health: &mut Health,
    sync_links: bool,
) -> Result<()> {
    let pending = store.pending()?;
    let downloads = store.downloads()?;
    health.pending = pending.len() + downloads.len();
    let mut problem = None;
    let links = store.links()?;
    health.linked = Some(links.len());
    let mut blocked = BTreeSet::new();
    for v in store.ordered_pending()? {
        if blocked.contains(&v.object_id) {
            continue;
        }
        if let Some(link) = links.iter().find(|l| l.staged == Some(v.id)) {
            if !sync_links {
                blocked.insert(v.object_id);
                continue;
            }
            if let Err(e) = permitted(app, link) {
                health.link_errors.insert(v.object_id, e.to_string());
                blocked.insert(v.object_id);
                problem = Some(e);
                continue;
            }
        }
        match publish(store, v.id, ctx).await {
            Ok(_) => health.pending -= 1,
            Err(e) if transient(&e) || ctx.cancel.is_cancelled() => {
                if sync_links && !ctx.cancel.is_cancelled() {
                    freeze_offline(app, store, ctx, health).await?;
                }
                return Err(e);
            }
            Err(e) => {
                blocked.insert(v.object_id);
                if links.iter().any(|l| l.staged == Some(v.id)) {
                    health
                        .link_errors
                        .insert(v.object_id, Error::Diverged.to_string());
                }
                problem = Some(e);
            }
        }
    }
    let mut catalog = match store.catalog(ctx).await {
        Ok(catalog) => catalog,
        Err(e) => {
            if sync_links && transient(&e) && !ctx.cancel.is_cancelled() {
                freeze_offline(app, store, ctx, health).await?;
            }
            return Err(e);
        }
    };
    if sync_links {
        let pending = store.pending()?;
        let mut changed = false;
        for link in store.links()? {
            if pending.iter().any(|v| v.object_id == link.object) {
                if !health.link_errors.contains_key(&link.object)
                    && pending.iter().any(|v| {
                        v.object_id == link.object && !store.retry_permitted(v.id).unwrap_or(false)
                    })
                {
                    health
                        .link_errors
                        .insert(link.object, Error::Diverged.to_string());
                }
                continue;
            }
            match reconcile(app, store, &catalog, &link, ctx, health).await {
                Ok(published) => changed |= published,
                Err(e) if ctx.cancel.is_cancelled() => return Err(e),
                Err(e) => {
                    health.link_errors.insert(link.object, e.to_string());
                    problem = Some(e);
                }
            }
        }
        if changed {
            catalog = store.catalog(ctx).await?;
        }
    }
    for object in catalog.objects() {
        let heads = catalog.heads(object);
        if heads.len() > 1
            || health
                .link_errors
                .get(&object)
                .is_some_and(|e| e == "LINK_DIVERGED")
        {
            health.conflicts += 1;
        }
        health.heads.extend(heads);
    }
    health.heads.sort();
    health.catalog_read = true;
    for (op, job) in downloads {
        let record = catalog.get(job.object, job.version)?;
        match download(app, store, op, record, &job.destination, ctx).await {
            Ok(()) => health.pending -= 1,
            Err(e) if ctx.cancel.is_cancelled() => return Err(e),
            Err(e) => problem = Some(e),
        }
    }
    if let Some(e) = problem {
        return Err(e);
    }
    Ok(())
}

fn permitted(app: &AppHandle, link: &LocalLink) -> Result<()> {
    if !link.path.try_exists()? {
        return Err(Error::LinkMissing);
    }
    allowed(app, &link.path, false)
}

async fn reconcile(
    app: &AppHandle,
    store: &VersionedStore,
    catalog: &Catalog,
    link: &LocalLink,
    ctx: &Context,
    health: &mut Health,
) -> Result<bool> {
    permitted(app, link)?;
    match store.sync_link(catalog, link, ctx).await? {
        LinkChange::Unchanged => Ok(false),
        LinkChange::Downloaded => {
            // Renderer checks only paths already open in this window.
            ctx.activity(taomni_storage::Activity::Committed);
            let _ = app.emit("taomni://storage-linked", ());
            Ok(false)
        }
        LinkChange::Queued(id) => {
            health.pending += 1;
            publish(store, id, ctx).await?;
            health.pending -= 1;
            Ok(true)
        }
    }
}

// Freeze the first disconnected change. Subsequent changes remain in the
// user's original file and are compared again after this draft is committed.
async fn freeze_offline(
    app: &AppHandle,
    store: &VersionedStore,
    ctx: &Context,
    health: &mut Health,
) -> Result<()> {
    let cache = match store.cached_catalog() {
        Ok(catalog) => catalog,
        Err(Error::NotCached) => return Ok(()),
        Err(e) => return Err(e),
    };
    let pending = store.pending()?;
    for link in store.links()? {
        if pending.iter().any(|v| v.object_id == link.object)
            || !cache
                .current(link.object)
                .is_ok_and(|v| v.id == link.version)
        {
            continue;
        }
        let result = match permitted(app, &link) {
            Ok(()) => store.sync_link(&cache, &link, ctx).await,
            Err(e) => Err(e),
        };
        match result {
            Ok(LinkChange::Queued(_)) => health.pending += 1,
            Ok(_) => {}
            Err(e) => {
                health.link_errors.insert(link.object, e.to_string());
            }
        }
        ctx.check()?;
    }
    Ok(())
}
