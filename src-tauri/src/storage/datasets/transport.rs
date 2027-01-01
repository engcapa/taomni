//! The coordinator only ever sees sealed batches. One packet per MFA RPC,
//! even during first migration, keeps the SDK frame bound independent of history.
use super::Owner;
use std::collections::BTreeSet;
use taomni_storage::{Context, Fingerprint, ObjectStore, Upload};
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
    objects
        .append(&name(op), &upload, ctx)
        .await
        .map_err(|e| e.to_string())?;
    owner.run(Action::Ack { op }).await?;
    Ok(())
}

async fn list(objects: &ObjectStore, ctx: &Context) -> Result<BTreeSet<Uuid>> {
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
        let (path, _) = objects
            .read(&name(*op), owner.kind.limit() as u64, ctx)
            .await
            .map_err(|e| e.to_string())?;
        let data = tokio::fs::read_to_string(&path)
            .await
            .map_err(|_| "INTEGRITY")?;
        ctx.check().map_err(|e| e.to_string())?;
        let outcome = owner
            .run(Action::Receive {
                packet: Packet { op: *op, data },
            })
            .await?;
        known.extend(outcome.known);
    }
    ctx.check().map_err(|e| e.to_string())?;
    let committing = approval.is_some();
    let result = owner.run(Action::Plan { listed, approval }).await?;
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
