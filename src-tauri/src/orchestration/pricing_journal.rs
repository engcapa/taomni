//! Shared signed price history for account reconciliation and delayed log imports.
//! The caller must discard any partial result if a later window fails verification.
use super::{pricing_authority, pricing_table::PricingSnapshot, store::OrchestrationStore};

// Preserve the original admission rule through 32 windows. A longer
// journal can contain repeated fetches of the same editions, but must
// keep both the number of distinct price lists and the total work small.
const MAX_EDITIONS: i64 = 32;
pub(super) const MAX_WINDOWS: i64 = 64;
const EXTENDED_BYTES: i64 = 4 * 1024 * 1024;

pub(super) fn bounded_refreshes(store: &OrchestrationStore, first: i64, last: i64) -> bool {
    // Include both serialized prices and signed bodies once per window,
    // even for repetitions. Check actual bytes before decoding any body.
    // This is only a cost bound. Every row still undergoes the same
    // individual checks as the short path, including unused refreshes.
    let totals = store.conn.query_row(
        "SELECT count(*),count(DISTINCT w.pricing_version),
                sum(length(CAST(t.rates_json AS BLOB)) + length(CAST(r.envelope AS BLOB)))
           FROM usage_pricing_windows w
           JOIN usage_pricing_table t ON t.pricing_version=w.pricing_version
           JOIN signed_price_receipts r ON r.pricing_version=w.pricing_version
          WHERE w.id BETWEEN ?1 AND ?2
            AND length(CAST(w.pricing_version AS BLOB)) BETWEEN 1 AND 128",
        [first, last],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        },
    );
    totals.is_ok_and(|(count, editions, bytes)| {
        count == last - first + 1
            && (1..=MAX_EDITIONS).contains(&editions)
            && (1..=EXTENDED_BYTES).contains(&bytes)
    })
}

pub(super) struct Window {
    pub id: i64,
    pub start: i64,
    pub snapshot: PricingSnapshot,
    pub issuer_changed: bool,
}

/// Visit every exact ID in order. Do not retain a collection of decoded rate
/// tables or trust an interval just because the two endpoints verify.
pub(super) fn visit(
    store: &OrchestrationStore,
    first: i64,
    last: i64,
    all_pinned: bool,
    mut accept: impl FnMut(Window) -> Option<()>,
) -> Option<()> {
    let distance = last.checked_sub(first)?;
    if first <= 0 || !(0..MAX_WINDOWS).contains(&distance) {
        return None;
    }
    if distance >= MAX_EDITIONS && (!all_pinned || !bounded_refreshes(store, first, last)) {
        return None;
    }
    let mut statement = store
        .conn
        .prepare_cached(
            "SELECT w.pricing_version,w.fetched_at_ms,r.issuer,r.sequence
               FROM usage_pricing_windows w
               JOIN signed_price_receipts r ON r.pricing_version=w.pricing_version
              WHERE w.id=?1",
        )
        .ok()?;
    let mut previous_start = None;
    let mut issuer: Option<String> = None;
    let mut sequence = 0;
    // The local journal is append-only. Look up each exact ID rather
    // than filtering out unsigned or absent editions in a range query.
    for id in first..=last {
        let (version, start, source, serial): (String, i64, String, i64) = statement
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .ok()?;
        if !pricing_authority::signed(&version)
            || serial < 1
            || previous_start.is_some_and(|prior| start <= prior)
        {
            return None;
        }
        // Verify the original receipt, current authority, exact stored
        // rates and activation interval even for an unused edition.
        let snapshot = store.pricing_snapshot_for_observation(&version, Some(id))?;
        if snapshot.version != version
            || snapshot.window_id != Some(id)
            || !snapshot.is_verified()
            || !snapshot.valid_at(start)
        {
            return None;
        }
        let mut issuer_changed = false;
        if let Some(prior) = issuer.as_deref() {
            if prior == source {
                if serial < sequence {
                    return None;
                }
            } else {
                // Sequences are issuer-local. Even two adjacent used
                // windows require original pins and the exact directed
                // boundary pair from the release, in journal order.
                if !all_pinned
                    || !pricing_authority::handover_matches((prior, sequence), (&source, serial))
                {
                    return None;
                }
                issuer_changed = true;
            }
        }
        previous_start = Some(start);
        issuer = Some(source);
        sequence = serial;
        accept(Window {
            id,
            start,
            snapshot,
            issuer_changed,
        })?;
    }
    Some(())
}
