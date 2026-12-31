//! This log is evidence, never an executable receipt. A row without a final
//! observation proves consent only. Recovery inspects the registry afresh.
use super::*;
use crate::orchestration::store::OrchestrationStore;
use rusqlite::params;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    Reviewed,
    Cancelled,
    Approved,
    Unconfirmed,
    Observed,
}

impl Decision {
    fn wire(self, intent: Intent) -> &'static str {
        match self {
            Self::Reviewed => "reviewed",
            Self::Cancelled => "cancelled-before-approval",
            Self::Approved => "approved-once",
            Self::Observed if intent == Intent::DisableImage => "verified-disabled",
            Self::Observed => "verified-enabled",
            Self::Unconfirmed => "outcome-unconfirmed",
        }
    }
}

fn operation(owner: &Owner) -> String {
    let b = &owner.binding;
    let mut hash = Sha256::new();
    for field in [&b.generation, &b.subscription_id, &b.operation] {
        hash.update((field.len() as u64).to_be_bytes());
        hash.update(field.as_bytes());
    }
    hash.update(owner.epoch.to_be_bytes());
    hash.update(owner.renderer.to_be_bytes());
    format!("owner-module-{}", hex::encode(hash.finalize()))
}

fn append(
    store: &OrchestrationStore,
    owner: &Owner,
    d: Decision,
    proof: Option<&Proof>,
    now: i64,
) -> Result<()> {
    let target = owner.binding.module;
    let id = operation(owner);
    let policy = format!(
        "person-only.module.{}.v1/{}@{}",
        owner.intent.policy(),
        target.slug(),
        target.version()
    );
    if !owner.intent.supports(target) || store.generation() != owner.binding.generation || now <= 0
    {
        return Err(denied());
    }
    let result = match proof {
        Some(s)
            if d != Decision::Cancelled
                && target == s.target()
                && s.enabled() == (owner.intent.before() ^ (d == Decision::Observed)) =>
        {
            s.archive()
        }
        None if d == Decision::Cancelled => "redacted",
        _ => return Err(denied()),
    };
    let mut query = store
        .conn
        .prepare(
            "SELECT actor, policy, decision, result, created_at FROM audit_log
         WHERE operation_id=?1 ORDER BY id LIMIT 3",
        )
        .map_err(|_| denied())?;
    let mut rows = query.query([&id]).map_err(|_| denied())?;
    let mut previous = Vec::new();
    let mut time = 0i64;
    while let Some(row) = rows.next().map_err(|_| denied())? {
        let get = |i: usize| row.get::<_, String>(i).map_err(|_| denied());
        let created: i64 = row.get(4).map_err(|_| denied())?;
        if get(0)? != "desktop-human"
            || get(1)? != policy
            || !(time..=now).contains(&created)
            || (d != Decision::Cancelled && get(3)? != result)
        {
            return Err(denied());
        }
        previous.push(get(2)?);
        time = created;
    }
    let admissible = match d {
        Decision::Reviewed => previous.is_empty(),
        Decision::Cancelled => {
            previous.is_empty() || previous == [Decision::Reviewed.wire(owner.intent)]
        }
        Decision::Approved => previous == [Decision::Reviewed.wire(owner.intent)],
        Decision::Observed | Decision::Unconfirmed => {
            previous
                == [
                    Decision::Reviewed.wire(owner.intent),
                    Decision::Approved.wire(owner.intent),
                ]
        }
    };
    if !admissible {
        return Err(denied());
    }
    let count = store
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id, actor, policy, decision, result, created_at)
         VALUES (?1, 'desktop-human', ?2, ?3, ?4, ?5)",
            params![id, policy, d.wire(owner.intent), result, now],
        )
        .map_err(|_| denied())?;
    if count == 1 { Ok(()) } else { Err(denied()) }
}

impl Client {
    pub(super) fn record(&self, d: Decision, proof: Option<&Proof>) -> Result<()> {
        self.service
            .commit_admitted(COMMAND, self.owner.epoch, |store| {
                self.service
                    .with_owner_subscription(&self.owner.binding.subscription_id, || {
                        self.valid()?;
                        append(store, &self.owner, d, proof, now_ms())
                    })
            })
    }
}
