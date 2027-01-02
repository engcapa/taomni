//! A later signed feed can retransmit *original* receipts. Only a
//! byte-for-byte copy witnessed on this installation may fill a gap.
//! This path never creates prices, windows, pins or billing records.
use super::*;
use sha2::{Digest, Sha256};

#[path = "pricing_receipt_batch.rs"]
mod batch;
pub(super) use batch::Batch;

const ORIGINAL: &str = "usage.pricing.original.v1";
const RESTORED: &str = "usage.pricing.restored.v1";

#[derive(Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Archive {
    sequence: i64,
    envelope: String,
}

// Omission is compatible with the original protocol. Explicit null is not.
pub(super) fn archive<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<Archive>, D::Error> {
    use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
    struct Object;
    impl<'de> Visitor<'de> for Object {
        type Value = Archive;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an archived price receipt")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Archive, A::Error> {
            Archive::deserialize(MapAccessDeserializer::new(map))
        }
    }
    de.deserialize_map(Object).map(Some)
}

fn operation(version: &str) -> String {
    format!("price:{}", hex::encode(Sha256::digest(version)))
}

struct Original {
    window: i64,
    fetched: i64,
    expiry: i64,
    rates: String,
}

impl Original {
    fn load(
        store: &OrchestrationStore,
        version: &str,
        limit: usize,
    ) -> Result<Option<Self>, OrchestrationError> {
        store.conn.query_row(
            "SELECT (SELECT w.id FROM usage_pricing_windows w
                       WHERE w.pricing_version=t.pricing_version AND w.fetched_at_ms=t.fetched_at_ms
                       AND w.stale_after_ms=t.stale_after_ms),
                    t.fetched_at_ms,t.stale_after_ms,
                    CASE WHEN length(CAST(t.rates_json AS BLOB)) BETWEEN 1 AND ?2 THEN t.rates_json END
               FROM usage_pricing_table t WHERE t.pricing_version=?1",
            params![version, limit.min(MAX_PRICING_BYTES) as i64],
            |r| Ok(Self { window:r.get(0)?, fetched:r.get(1)?, expiry:r.get(2)?, rates:r.get(3)? })
        ).optional().map_err(|_| invalid())
    }

    fn commitment(&self, version: &str, raw: &str) -> String {
        let mut hash = Sha256::new();
        hash.update(b"taomni.pricing.original.v1\0");
        for n in [self.window, self.fetched, self.expiry] {
            hash.update(n.to_be_bytes());
        }
        for s in [version, &self.rates, raw] {
            hash.update((s.len() as u64).to_be_bytes());
            hash.update(s.as_bytes());
        }
        hex::encode(hash.finalize())
    }

    /// Re-fetching a surviving receipt with an older witnessed cutoff is
    /// idempotent, including after the one authorized restoration. A second
    /// loss must never use that restoration audit as a new original witness.
    fn witnessed(
        &self,
        store: &OrchestrationStore,
        version: &str,
        raw: &str,
        carrier: Option<(&str, i64)>,
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        let id = operation(version);
        let digest = self.commitment(version, raw);
        let (carrier_id, carrier_fetched) = match carrier {
            Some((id, at)) => (Some(id), Some(at)),
            None => (None, None),
        };
        let (all, original, restored): (i64, i64, i64) = store
            .conn
            .query_row(
                "SELECT count(*),
                    count(CASE WHEN a.actor='core' AND a.policy=?2
                       AND a.decision='verified' AND a.result=?3 AND a.created_at=?4
                       THEN 1 END),
                    count(CASE WHEN a.actor='core' AND a.policy=?5
                       AND a.decision='restored' AND a.created_at>?4 AND a.created_at<=?6
                       AND a.result<>a.operation_id
                       AND a.result=?7 AND a.created_at>=?8
                       THEN 1 END)
                   FROM (SELECT * FROM audit_log WHERE operation_id=?1 LIMIT 3) a",
                params![
                    id,
                    ORIGINAL,
                    digest,
                    self.fetched,
                    RESTORED,
                    now,
                    carrier_id,
                    carrier_fetched
                ],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| invalid())?;
        Ok(original == 1 && (all == 1 || (carrier.is_some() && all == 2 && restored == 1)))
    }
}

// Only the transaction creating a verified version can record this witness.
// Re-fetches of the same edition must never backfill a missing witness.
pub(super) fn witness(
    store: &OrchestrationStore,
    version: &str,
    raw: &str,
    now: i64,
) -> Result<(), OrchestrationError> {
    let first = Original::load(store, version, MAX_PRICING_BYTES)?.ok_or_else(invalid)?;
    if first.window <= 0 || first.fetched != now {
        return Err(invalid());
    }
    let wrote = store
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         VALUES(?1,'core',?2,'verified',?3,?4)",
            params![
                operation(version),
                ORIGINAL,
                first.commitment(version, raw),
                now
            ],
        )
        .map_err(|e| store_err("record original price receipt", e))?;
    (wrote == 1).then_some(()).ok_or_else(invalid)
}

// The maximum surviving receipt can trail the current price after a
// partial restore. Never let the same issuer publish an older edition.
pub(super) fn check_sequence(
    store: &OrchestrationStore,
    current: &Manifest,
) -> Result<(), OrchestrationError> {
    let active: Option<String> = store
        .conn
        .query_row(
            "SELECT w.pricing_version FROM usage_pricing_current c
         LEFT JOIN usage_pricing_windows w ON w.id=c.window_id WHERE c.singleton=1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| invalid())?;
    let namespace = format!("{PREFIX}{}:", current.issuer);
    if let Some(stored) = active.as_deref().and_then(|v| v.strip_prefix(&namespace)) {
        let sequence = stored.parse::<i64>().map_err(|_| invalid())?;
        if !(1..=current.sequence).contains(&sequence) || sequence.to_string() != stored {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) fn restore(
    store: &OrchestrationStore,
    policy: &Policy,
    current: &Manifest,
    current_raw: &str,
    now: i64,
) -> Result<(), OrchestrationError> {
    if current.restore_receipt.is_none() && current.restore_receipts.is_empty() {
        return Ok(());
    }
    let mut refresh = Refresh {
        store,
        policy,
        now,
        publication: operation(&current.version()),
        carrier: current,
        carrier_raw: current_raw,
        carrier_origin: None,
        remaining: 2 * MAX_PRICING_BYTES,
    };
    if let Some(candidate) = &current.restore_receipt {
        if !current.restore_receipts.is_empty()
            || !(1..current.sequence).contains(&candidate.sequence)
            || candidate.envelope.is_empty()
        {
            return Err(invalid());
        }
        // Legacy archives are same-issuer only, but need the same release
        // floor and exact enclosure authentication as the batch even when
        // no local observation exists. Never create a historical receipt
        // merely because its later carrier is itself valid.
        let rank = policy.archive_rank(&current.issuer, candidate.sequence, now)?;
        if let Observation::Unseen =
            refresh.recover(&current.issuer, candidate.sequence, &candidate.envelope)?
        {
            policy.check_unseen(rank, candidate.sequence, &candidate.envelope)?;
        }
        return Ok(());
    }
    current.restore_receipts.apply(&mut refresh, current)
}

// The caller keeps the writer transaction and route ownership through
// publication. Bound total local work as well as each received envelope.
struct Refresh<'a> {
    store: &'a OrchestrationStore,
    policy: &'a Policy,
    now: i64,
    publication: String,
    carrier: &'a Manifest,
    carrier_raw: &'a str,
    carrier_origin: Option<Option<i64>>,
    remaining: usize,
}

enum Observation {
    Local,
    Unseen,
}

impl Refresh<'_> {
    // The current carrier was authenticated before entering this transaction.
    // For a surviving already-restored archive, prove that this is also
    // precisely the originally observed carrier. Only a matching receipt,
    // original window/rates and first-verification commitment can justify
    // replaying that carrier's restore audit; unrelated genuine editions
    // must not substitute for it. Check the bounded carrier once per refresh.
    fn carrier_fetched(&mut self) -> Result<Option<i64>, OrchestrationError> {
        if let Some(cached) = self.carrier_origin {
            return Ok(cached);
        }
        let version = self.carrier.version();
        let store = self.store;
        let exact: Option<bool> = store
            .conn
            .query_row(
                "SELECT issuer=?2 AND sequence=?3 AND envelope=?4
                   FROM signed_price_receipts WHERE pricing_version=?1",
                params![
                    version,
                    self.carrier.issuer,
                    self.carrier.sequence,
                    self.carrier_raw
                ],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| invalid())?;
        let found = if exact == Some(true) {
            if let Some(original) = Original::load(store, &version, MAX_PRICING_BYTES)? {
                (original.window > 0
                    && original.fetched <= self.now
                    && original.witnessed(store, &version, self.carrier_raw, None, self.now)?)
                .then_some(original.fetched)
            } else {
                None
            }
        } else {
            None
        };
        self.carrier_origin = Some(found);
        Ok(found)
    }

    fn recover(
        &mut self,
        issuer: &str,
        sequence: i64,
        raw: &str,
    ) -> Result<Observation, OrchestrationError> {
        let version = format!("{PREFIX}{issuer}:{sequence}");
        let store = self.store;
        let now = self.now;
        self.remaining = self.remaining.checked_sub(raw.len()).ok_or_else(invalid)?;
        let Some(original) = Original::load(store, &version, self.remaining)? else {
            // Ignore wholly unseen editions, but do not mistake a partial
            // restore of the price table for a new installation.
            let unseen: bool = store
                .conn
                .query_row(
                    "SELECT NOT EXISTS(SELECT 1 FROM usage_pricing_windows WHERE pricing_version=?1)
                        AND NOT EXISTS(SELECT 1 FROM signed_price_receipts WHERE pricing_version=?1)
                        AND NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?2)",
                    params![version, operation(&version)],
                    |r| r.get(0),
                )
                .map_err(|_| invalid())?;
            return unseen.then_some(Observation::Unseen).ok_or_else(invalid);
        };
        self.remaining = self
            .remaining
            .checked_sub(original.rates.len())
            .ok_or_else(invalid)?;
        let existing = store
            .conn
            .query_row(
                "SELECT issuer=?2 AND sequence=?3 AND envelope=?4
                   FROM signed_price_receipts WHERE pricing_version=?1",
                params![version, issuer, sequence, raw],
                |r| r.get::<_, bool>(0),
            )
            .optional()
            .map_err(|_| invalid())?;
        if existing == Some(false) || original.window <= 0 || original.fetched >= now {
            return Err(invalid());
        }
        // A witness proves local observation only. Verify the old signature
        // under today's revocation policy at the original observation instant.
        let strict = self
            .policy
            .verify_original(raw, original.fetched, original.expiry, false);
        let old = match (existing.is_some(), strict) {
            // The existing exact receipt never needs the historical
            // workaround if its original interval verifies normally.
            (true, Ok(old)) => old,
            (surviving, strict) => {
                let carrier = if surviving {
                    self.carrier_fetched()?
                        .map(|at| (self.publication.as_str(), at))
                } else {
                    None
                };
                if !original.witnessed(store, &version, raw, carrier, now)? {
                    return Err(invalid());
                }
                match strict {
                    Ok(old) => old,
                    Err(_) => {
                        self.policy
                            .verify_original(raw, original.fetched, original.expiry, true)?
                    }
                }
            }
        };
        if old.version() != version
            || serde_json::to_string(&old.rates).map_err(|_| invalid())? != original.rates
        {
            return Err(invalid());
        }
        if existing.is_some() {
            return Ok(Observation::Local);
        }
        let id = operation(&version);
        let inserted = store
            .conn
            .execute(
                "INSERT INTO signed_price_receipts(pricing_version,issuer,sequence,envelope)
                 VALUES(?1,?2,?3,?4)",
                params![version, old.issuer, old.sequence, raw],
            )
            .map_err(|e| store_err("restore witnessed price receipt", e))?;
        let recorded = store
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                 VALUES(?1,'core',?2,'restored',?3,?4)",
                params![id, RESTORED, self.publication, now],
            )
            .map_err(|e| store_err("record signed price recovery", e))?;
        (inserted == 1 && recorded == 1)
            .then_some(Observation::Local)
            .ok_or_else(invalid)
    }
}
