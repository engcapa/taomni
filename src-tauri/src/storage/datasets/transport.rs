//! The coordinator only ever sees sealed batches. One packet per MFA RPC,
//! even during first migration, keeps the SDK frame bound independent of history.
use super::Owner;
use std::collections::BTreeSet;
use taomni_storage::{Activity, Context, Fingerprint, ObjectStore, Upload};
use taomni_sync::{Action, Approval, Packet, Result, Review};
use uuid::Uuid;

const PREFIX: &str = "s1-";

fn name(op: Uuid) -> String {
    format!("{PREFIX}{}", op.simple())
}

async fn publish(
    owner: &Owner<'_>,
    objects: &ObjectStore,
    packet: Packet,
    ctx: &Context,
) -> Result<()> {
    let op = packet.op;
    ctx.activity(Activity::Transfer);
    ctx.check().map_err(|e| e.to_string())?;
    let file = tempfile::NamedTempFile::new()
        .map_err(|_| "LOCAL_IO")?
        .into_temp_path();
    tokio::fs::write(&file, packet.data.as_bytes())
        .await
        .map_err(|_| "LOCAL_IO")?;
    let upload = Upload {
        path: &file,
        fingerprint: Fingerprint::of_bytes(packet.data.as_bytes()),
        operation: op,
    };
    // append reconciles every same-name candidate and checks the acknowledged
    // locator before returning. Lost responses replay the identical bytes.
    owner.check()?;
    objects
        .append(&name(op), &upload, ctx)
        .await
        .map_err(|e| e.to_string())?;
    owner.run(Action::Ack { op }).await?;
    ctx.activity(Activity::Committed);
    Ok(())
}

pub(super) async fn list(objects: &ObjectStore, ctx: &Context) -> Result<BTreeSet<Uuid>> {
    objects
        .list(PREFIX, ctx)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|k| {
            let id = Uuid::parse_str(&k[PREFIX.len()..]).map_err(|_| "INTEGRITY")?;
            if name(id) != k || id.is_nil() {
                return Err("INTEGRITY".into());
            }
            Ok(id)
        })
        .collect()
}

async fn packet(
    objects: &ObjectStore,
    owner: &Owner<'_>,
    op: Uuid,
    ctx: &Context,
) -> Result<Packet> {
    let (path, _) = objects
        .read(&name(op), owner.kind.limit() as u64, ctx)
        .await
        .map_err(|e| e.to_string())?;
    let data = tokio::fs::read_to_string(&path)
        .await
        .map_err(|_| "INTEGRITY")?;
    ctx.check().map_err(|e| e.to_string())?;
    Ok(Packet { op, data })
}

/// A migration preview must never call sync(), which drains an approved outbox
/// and imports heads. The owner authenticates samples without changing either.
pub(in crate::storage) async fn inspect(
    app: &tauri::AppHandle,
    profile: Uuid,
    dataset: &super::Dataset,
    objects: &ObjectStore,
    ctx: &Context,
    session: Uuid,
) -> Result<(usize, usize, String)> {
    use taomni_storage::managed::digest;
    let owner = Owner {
        app,
        id: dataset.space.id,
        kind: dataset.kind,
        session: Some(session),
        grant: super::secrets::load(app, profile, &dataset.space, false).await?,
    };
    let listed = list(objects, ctx).await?;
    let status = owner.run(Action::Status).await?;
    let pending = status.pending.as_ref().map(|p| p.op);
    if listed.is_empty() && !dataset.creating && pending.is_none()
        || status
            .known
            .iter()
            .any(|op| !listed.contains(op) && Some(*op) != pending)
    {
        return Err("HISTORY_MISSING".into());
    }
    let mut samples = Vec::new();
    let ends: BTreeSet<_> = [listed.first(), listed.last()]
        .into_iter()
        .flatten()
        .copied()
        .collect();
    for op in ends {
        let packet = packet(objects, &owner, op, ctx).await?;
        samples.push(digest(packet.data.as_bytes()));
        let sample = owner.run(Action::Verify { packet }).await?;
        if !sample.known.contains(&op) || !sample.known.is_subset(&listed) {
            return Err("HISTORY_MISSING".into());
        }
    }
    let changes = owner.run(Action::LocalChanges).await?.local_changes;
    let basis = serde_json::to_vec(&(
        &listed,
        samples,
        status.current,
        status.known,
        pending,
        changes,
        dataset.confirmed,
        dataset.creating,
        dataset.recovering,
        dataset.automatic,
    ))
    .map_err(|_| "INTEGRITY")?;
    Ok((listed.len(), changes, digest(&basis)))
}

pub(super) async fn restore(
    owner: &Owner<'_>,
    objects: &ObjectStore,
    version: Uuid,
    proof: Option<String>,
    ctx: &Context,
) -> Result<Review> {
    let listed = list(objects, ctx).await?;
    if !listed.contains(&version) {
        return Err("HISTORY_MISSING".into());
    }
    let packet = packet(objects, owner, version, ctx).await?;
    let committing = proof.is_some();
    finish(
        owner,
        objects,
        Action::Restore {
            listed,
            packet,
            proof,
        },
        committing,
        ctx,
    )
    .await
}

pub(super) async fn advance(
    owner: &Owner<'_>,
    objects: &ObjectStore,
    proof: String,
    ctx: &Context,
) -> Result<Review> {
    let listed = list(objects, ctx).await?;
    finish(owner, objects, Action::Advance { listed, proof }, true, ctx).await
}

pub(super) async fn sync(
    owner: &Owner<'_>,
    objects: &ObjectStore,
    creating: bool,
    approval: Option<Approval>,
    ctx: &Context,
) -> Result<Review> {
    let mut listed = list(objects, ctx).await?;
    let status = owner.run(Action::Status).await?;
    // A first upload may have been interrupted before the folder contained
    // anything. Re-pairing can only replay a previously approved local packet.
    // Never initialize a blank folder with a fresh join or an incomplete chain.
    if listed.is_empty() && !creating && status.pending.is_none() {
        return Err("HISTORY_MISSING".into());
    }
    let mut known = status.known;
    if let Some(packet) = status.pending {
        // Never resurrect an old outbox under a directory with missing history.
        if known
            .iter()
            .any(|op| *op != packet.op && !listed.contains(op))
        {
            return Err("HISTORY_MISSING".into());
        }
        let op = packet.op;
        publish(owner, objects, packet, ctx).await?;
        listed.insert(op);
    }
    if !known.is_subset(&listed) {
        return Err("HISTORY_MISSING".into());
    }
    for op in &listed {
        if known.contains(op) {
            continue;
        }
        ctx.activity(Activity::Transfer);
        let packet = packet(objects, owner, *op, ctx).await?;
        let outcome = owner.run(Action::Receive { packet }).await?;
        known.extend(outcome.known);
        ctx.activity(Activity::Observed);
    }
    ctx.check().map_err(|e| e.to_string())?;
    let committing = approval.is_some();
    finish(
        owner,
        objects,
        Action::Plan { listed, approval },
        committing,
        ctx,
    )
    .await
}

async fn finish(
    owner: &Owner<'_>,
    objects: &ObjectStore,
    action: Action,
    committing: bool,
    ctx: &Context,
) -> Result<Review> {
    ctx.check().map_err(|e| e.to_string())?;
    if committing {
        ctx.activity(Activity::Sync);
    }
    let result = owner.run(action).await?;
    if committing && !result.changed.is_empty() {
        ctx.activity(Activity::Committed);
    }
    if let Some(packet) = result.pending {
        publish(owner, objects, packet, ctx)
            .await
            .map_err(|_| "SYNC_PENDING")?;
    }
    if committing {
        let now = list(objects, ctx).await?;
        if !result.known.is_subset(&now) {
            return Err("HISTORY_MISSING".into());
        }
        if result.known != now {
            return Err("SYNC_AGAIN".into());
        }
    }
    result.review.ok_or_else(|| "INTEGRITY".into())
}
