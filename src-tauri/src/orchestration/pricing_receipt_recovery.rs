//! A later signed feed can retransmit one *original* receipt. Only a
//! byte-for-byte copy witnessed on this installation may fill a gap.
//! This path never creates prices, windows, pins or billing records.
use super::*;
use sha2::{Digest, Sha256};

const ORIGINAL: &str = "usage.pricing.original.v1";
const RESTORED: &str = "usage.pricing.restored.v1";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Archive {
    sequence: i64,
    envelope: String,
}

// Omission is compatible with the original protocol. Explicit null is not.
pub(super) fn archive<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<Archive>, D::Error> {
    Archive::deserialize(de).map(Some)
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
    fn load(store: &OrchestrationStore, version: &str) -> Result<Option<Self>, OrchestrationError> {
        store.conn.query_row(
            "SELECT (SELECT w.id FROM usage_pricing_windows w
                       WHERE w.pricing_version=t.pricing_version AND w.fetched_at_ms=t.fetched_at_ms
                       AND w.stale_after_ms=t.stale_after_ms),
                    t.fetched_at_ms,t.stale_after_ms,
                    CASE WHEN length(CAST(t.rates_json AS BLOB)) BETWEEN 1 AND ?2 THEN t.rates_json END
               FROM usage_pricing_table t WHERE t.pricing_version=?1",
            params![version, MAX_PRICING_BYTES as i64],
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
}

// Only the transaction creating a verified version can record this witness.
// Re-fetches of the same edition must never backfill a missing witness.
pub(super) fn witness(
    store: &OrchestrationStore,
    version: &str,
    raw: &str,
    now: i64,
) -> Result<(), OrchestrationError> {
    let first = Original::load(store, version)?.ok_or_else(invalid)?;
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
    now: i64,
) -> Result<(), OrchestrationError> {
    let Some(candidate) = &current.restore_receipt else {
        return Ok(());
    };
    if !(1..current.sequence).contains(&candidate.sequence) || candidate.envelope.is_empty() {
        return Err(invalid());
    }
    let version = format!("{PREFIX}{}:{}", current.issuer, candidate.sequence);
    let Some(original) = Original::load(store, &version)? else {
        // This profile never fetched that edition. Do not import it.
        return Ok(());
    };
    let raw = candidate.envelope.as_str();
    let existing = store
        .conn
        .query_row(
            "SELECT issuer=?2 AND sequence=?3 AND envelope=?4
           FROM signed_price_receipts WHERE pricing_version=?1",
            params![version, current.issuer, candidate.sequence, raw],
            |r| r.get::<_, bool>(0),
        )
        .optional()
        .map_err(|_| invalid())?;
    if let Some(identical) = existing {
        return identical.then_some(()).ok_or_else(invalid);
    }
    let id = operation(&version);
    let digest = original.commitment(&version, raw);
    let recorded: bool = store
        .conn
        .query_row(
            "SELECT count(*)=1 AND count(CASE WHEN actor='core' AND policy=?2
             AND decision='verified' AND result=?3 AND created_at=?4 THEN 1 END)=1
           FROM audit_log WHERE operation_id=?1",
            params![id, ORIGINAL, digest, original.fetched],
            |r| r.get(0),
        )
        .map_err(|_| invalid())?;
    if !recorded || original.window <= 0 || original.fetched >= now {
        return Err(invalid());
    }
    // A witness proves local observation only. Verify the old signature
    // under today's revocation policy at the original observation instant.
    let old = policy.verify(raw, &current.endpoint, original.fetched)?;
    if old.version() != version
        || old.valid_until_ms != original.expiry
        || serde_json::to_string(&old.rates).map_err(|_| invalid())? != original.rates
    {
        return Err(invalid());
    }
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
            params![id, RESTORED, operation(&current.version()), now],
        )
        .map_err(|e| store_err("record signed price recovery", e))?;
    (inserted == 1 && recorded == 1)
        .then_some(())
        .ok_or_else(invalid)
}
