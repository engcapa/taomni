//! Value a complete set of reconciled responses in their original price
//! windows. A refresh can overlap a still-valid older price. Never split a
//! single request at the boundary or select an edition from today's table.
use super::{Observed, OrchestrationStore, Quote, ResponseCounts, Value, json, pricing_authority};
use std::collections::BTreeMap;

#[path = "response_unlogged.rs"]
mod unlogged;

const LIMIT: usize = 16;
// Bound verification work independently of the number of measured responses.
const MAX_WINDOWS: i64 = 32;

struct Request {
    key: String,
    pinned_at_dispatch: bool,
    version: String,
    model: String,
    sent: i64,
    received: i64,
    observed: i64,
    counts: ResponseCounts,
}

#[derive(Default)]
pub(super) struct Windows(BTreeMap<i64, Vec<Request>>);

impl Windows {
    pub(super) fn record(
        &mut self,
        measured: &Observed,
        log: &rusqlite::Row<'_>,
        counts: ResponseCounts,
    ) {
        // An incomplete match can still contribute to comparison counts.
        // It will keep the entire reference absent at finish().
        if let Some((id, request)) = Request::read(measured, log, counts) {
            self.0.entry(id).or_default().push(request);
        }
    }

    pub(super) fn finish(mut self, store: &OrchestrationStore, expected: usize) -> Option<Quote> {
        if !(1..=LIMIT).contains(&expected)
            || self.0.values().map(Vec::len).sum::<usize>() != expected
        {
            return None;
        }
        let first = *self.0.first_key_value()?.0;
        let last = *self.0.last_key_value()?.0;
        let distance = last.checked_sub(first)?;
        if first <= 0 || distance >= MAX_WINDOWS {
            return None;
        }
        // Legacy logs cannot prove the original dispatch window. Keep their
        // adjacent-only rule. Every request crossing unused refreshes must
        // carry its own dispatch-time pin, even when that price is unchanged.
        let all_pinned = self
            .0
            .values()
            .flatten()
            .all(|request| request.pinned_at_dispatch);
        if distance + 1 != self.0.len() as i64 && !all_pinned {
            return None;
        }
        let mut quote = Quote::default();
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
        let mut after_refresh = false;
        let mut changes = 0_u8;
        // The local journal is append-only. Look up each exact ID rather
        // than filtering out unsigned or absent editions in a range query.
        for id in first..=last {
            let (version, start, source, serial): (String, i64, String, i64) = statement
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .ok()?;
            if !pricing_authority::signed(&version)
                || serial < 1
                || previous_start
                    .is_some_and(|prior| start <= prior || start <= quote.observed_through)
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
                        || !pricing_authority::handover_matches(
                            (prior, sequence),
                            (&source, serial),
                        )
                    {
                        return None;
                    }
                    changes = changes.checked_add(1)?;
                }
            }
            previous_start = Some(start);
            issuer = Some(source);
            sequence = serial;
            let Some(requests) = self.0.remove(&id) else {
                after_refresh = true;
                continue;
            };
            let mut subtotal = 0_u128;
            let count = requests.len();
            for request in requests {
                if request.version != snapshot.version
                    || !snapshot.valid_at(request.sent)
                    || !snapshot.valid_at(request.received)
                {
                    return None;
                }
                let rate = snapshot.reference_rate_at(&request.model, request.observed)?;
                if rate.model_id != request.model {
                    return None;
                }
                let amount = rate.response_nano(request.counts)?;
                subtotal = subtotal.checked_add(amount)?;
                if quote.amounts.insert(request.key, amount).is_some() {
                    return None;
                }
                quote.observed_through = quote
                    .observed_through
                    .max(request.received)
                    .max(request.observed);
            }
            quote.nano = quote.nano.checked_add(subtotal)?;
            quote.parts.push(Part {
                count,
                subtotal,
                after_refresh,
                changes,
            });
            after_refresh = false;
            changes = 0;
        }
        (quote.amounts.len() == expected).then_some(quote)
    }
}

impl Request {
    fn read(
        measured: &Observed,
        log: &rusqlite::Row<'_>,
        counts: ResponseCounts,
    ) -> Option<(i64, Self)> {
        let model: String = log.get(6).ok()?;
        let version: String = log.get(7).ok()?;
        let window: i64 = log.get(8).ok()?;
        let observed: i64 = log.get(9).ok()?;
        if model != measured.model
            || !pricing_authority::signed(&version)
            || window <= 0
            || measured.pinned.is_some_and(|original| original != window)
            || measured.sent < 0
            || measured.received < measured.sent
            || observed < measured.sent
        {
            return None;
        }
        Some((
            window,
            Self {
                key: log.get(10).ok()?,
                pinned_at_dispatch: measured.pinned == Some(window),
                version,
                model,
                sent: measured.sent,
                received: measured.received,
                observed,
                counts,
            },
        ))
    }
}

pub(super) struct Part {
    count: usize,
    subtotal: u128,
    after_refresh: bool,
    changes: u8,
}

impl Quote {
    pub(super) fn project(&self, view: &mut Value) {
        view["referenceNanoUsd"] = json!(self.nano.to_string());
        // Preserve the original single-window shape. Expose neither price
        // identifiers nor times, log rows or private response identifiers.
        if self.parts.len() > 1 {
            // Keep the one-change wire format. With multiple transfers,
            // count each boundary exactly once on the next used window.
            let multiple = self
                .parts
                .iter()
                .map(|part| usize::from(part.changes))
                .sum::<usize>()
                > 1;
            view["referenceWindows"] = Value::Array(
                self.parts
                    .iter()
                    .map(|part| {
                        let mut row = json!({
                            "requests":part.count,
                            "referenceNanoUsd":part.subtotal.to_string()
                        });
                        if part.after_refresh {
                            row["afterUnusedRefresh"] = json!(true);
                        }
                        if part.changes > 0 && multiple {
                            row["issuerChanges"] = json!(part.changes);
                        } else if part.changes > 0 {
                            row["afterIssuerChange"] = json!(true);
                        }
                        row
                    })
                    .collect(),
            );
        }
    }
}

#[cfg(test)]
#[path = "response_window_tests.rs"]
mod tests;
