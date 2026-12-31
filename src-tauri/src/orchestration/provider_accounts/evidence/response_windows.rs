//! Value a complete set of reconciled responses in their original price
//! windows. A refresh can overlap a still-valid older price. Never split a
//! single request at the boundary or select an edition from today's table.
use super::{Observed, OrchestrationStore, Quote, ResponseCounts, Value, json, pricing_authority};
use rusqlite::params;
use std::collections::BTreeMap;

#[path = "response_unlogged.rs"]
mod unlogged;

const LIMIT: usize = 16;

struct Request {
    key: String,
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

    pub(super) fn finish(self, store: &OrchestrationStore, expected: usize) -> Option<Quote> {
        if !(1..=LIMIT).contains(&expected)
            || self.0.values().map(Vec::len).sum::<usize>() != expected
        {
            return None;
        }
        let mut quote = Quote::default();
        // IDs are immutable. Read the actual next refresh, including
        // unsigned or otherwise unused ones. A missing intervening schedule
        // cannot be reconstructed by comparing the two endpoint prices.
        let mut statement = store
            .conn
            .prepare_cached(
                "SELECT w.id,w.fetched_at_ms,r.issuer,r.sequence
               FROM usage_pricing_windows w
               JOIN signed_price_receipts r ON r.pricing_version=w.pricing_version
              WHERE w.id=?1 AND w.pricing_version=?2
                AND (?3 IS NULL OR w.id=(
                  SELECT id FROM usage_pricing_windows WHERE id>?3 ORDER BY id LIMIT 1))",
            )
            .ok()?;
        let mut previous = None;
        let mut issuer = None;
        let mut sequence = 0;
        for (id, requests) in self.0 {
            let version = &requests.first()?.version;
            let (window, start, source, serial): (i64, i64, String, i64) = statement
                .query_row(params![id, version, previous], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .ok()?;
            if serial < 1
                || serial < sequence
                || issuer.as_ref().is_some_and(|s| s != &source)
                || (previous.is_some() && start <= quote.observed_through)
            {
                return None;
            }
            // Only one bounded catalog in memory at a time. Loading a
            // snapshot independently verifies the current authority, signed
            // receipt, stored rates, lifetime, version and original fetch.
            let snapshot = store.pricing_snapshot_for_observation(version, Some(window))?;
            if snapshot.version != *version
                || snapshot.window_id != Some(id)
                || !snapshot.is_verified()
                || !snapshot.valid_at(start)
            {
                return None;
            }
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
            quote.parts.push(Part { count, subtotal });
            previous = Some(id);
            issuer = Some(source);
            sequence = serial;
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
}

impl Quote {
    pub(super) fn project(&self, view: &mut Value) {
        view["referenceNanoUsd"] = json!(self.nano.to_string());
        // Preserve the original single-window shape. Expose neither price
        // identifiers nor times, log rows or private response identifiers.
        if self.parts.len() > 1 {
            view["referenceWindows"] = Value::Array(
                self.parts
                    .iter()
                    .map(|part| {
                        json!({
                            "requests":part.count,
                            "referenceNanoUsd":part.subtotal.to_string()
                        })
                    })
                    .collect(),
            );
        }
    }
}

#[cfg(test)]
#[path = "response_window_tests.rs"]
mod tests;
