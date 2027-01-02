//! Browsing a dataset never exports a database, pairing secret or TOTP URI.
//! New operation IDs carry a display time. Existing random IDs remain valid.
use super::*;
use taomni_storage::ObjectStore;

pub(super) async fn page(
    owner: &Owner<'_>,
    objects: &ObjectStore,
    offset: usize,
    ctx: &Context,
) -> Result<Value> {
    let listed = transport::list(objects, ctx).await?;
    let status = owner.run(Action::Status).await?;
    if status.pending.is_some() {
        return Err("PENDING_WRITES".into());
    }
    if !status.known.is_subset(&listed) {
        return Err("HISTORY_MISSING".into());
    }
    let mut versions: Vec<_> = listed.into_iter().map(|op| (created(op), op)).collect();
    versions.sort_unstable_by(|a, b| b.cmp(a));
    let total = versions.len();
    let items = versions
        .into_iter()
        .skip(offset)
        .take(30)
        .map(|(time, op)| json!({"version":op,"created":time,"current":Some(op)==status.current}))
        .collect::<Vec<_>>();
    Ok(json!({"total":total,"versions":items}))
}

fn created(id: Uuid) -> Option<u64> {
    if id.get_version_num() != 7 {
        return None;
    }
    let (secs, nanos) = id.get_timestamp()?.to_unix();
    Some(secs * 1000 + u64::from(nanos / 1_000_000))
}

#[test]
fn history_has_no_invented_date_for_earlier_snapshots() {
    assert_eq!(created(Uuid::new_v4()), None);
    assert!(created(Uuid::now_v7()).unwrap() > 0);
}
