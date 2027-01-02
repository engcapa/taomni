//! Provider-wide admission for an attested account and endpoint. Rotation
//! cannot remove a hold. A matching key, version and slot are required to
//! consume an explicitly authorized single availability check.
use super::{OrchestrationService, Result, contract::digest, denied};
use crate::orchestration::{
    billing_admission::Login,
    contract::{ErrorCode, OrchestrationError},
    scheduler::{store_err, store_msg_err},
    store::OrchestrationStore,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

pub(super) mod google;
mod permit_clock;
pub(super) mod signal;
pub(super) mod unavailable;
use signal::{Kind, Signal};
#[cfg(test)]
mod tests;

const HOLD: &str = "provider.limit.v1.";
const PERMIT: &str = "provider.recheck.v1.";
const TTL: i64 = 5 * 60 * 1000;
pub(in crate::orchestration) const BLOCKED: &str = "orch.error.providerLimited";

fn blocked() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, true, BLOCKED)
}

#[derive(PartialEq, Eq, Clone)]
pub(in crate::orchestration) struct Scope {
    key: String,
    credential: String,
    source: &'static str,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hold {
    revision: String,
    observed: i64,
    retry_at: Option<i64>,
    cause: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outage: Option<unavailable::Notice>,
    // A concurrent unknown restriction cannot be relaxed by a newer,
    // shorter cooldown. Neither can an unrelated successful request.
    manual: bool,
    trial: Option<String>,
    // Expiring local reads, never provider request identifiers or bodies.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    google_reads: std::collections::BTreeMap<String, i64>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
struct Permit {
    generation: String,
    instance: String,
    epoch: u64,
    revision: String,
    credential: String,
    approved: i64,
    expires: i64,
}

#[derive(Serialize, PartialEq, Eq, Clone)]
pub(super) struct Stamp {
    pub revision: Option<String>,
    pub trial: bool,
}

fn read<T: serde::de::DeserializeOwned>(s: &OrchestrationStore, key: &str) -> Result<Option<T>> {
    let raw: Option<String> = s
        .conn
        .query_row("SELECT value_json FROM settings WHERE key=?1", [key], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|e| store_err("read provider restriction", e))?;
    raw.map(|v| serde_json::from_str(&v).map_err(|_| denied()))
        .transpose()
}

fn save(s: &OrchestrationStore, key: &str, value: impl Serialize, now: i64) -> Result<()> {
    let raw = serde_json::to_string(&value).map_err(|_| denied())?;
    s.conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
        params![key,raw,now]).map_err(|e|store_err("record provider restriction",e))?;
    Ok(())
}

fn remove(s: &OrchestrationStore, key: &str) -> Result<()> {
    s.conn
        .execute("DELETE FROM settings WHERE key=?1", [key])
        .map_err(|e| store_err("retire provider recheck", e))?;
    Ok(())
}

impl Hold {
    fn expired(&self, now: i64) -> bool {
        !self.manual && self.cause == Kind::Rate && self.retry_at.is_some_and(|t| t <= now)
    }
    fn waiting(&self, now: i64) -> bool {
        now < self.observed || self.retry_at.is_some_and(|t| now < t)
    }
    fn bump(&mut self) {
        self.revision = Uuid::new_v4().to_string();
    }
    fn checking(&self, s: &OrchestrationStore, now: i64) -> Result<bool> {
        if self.google_reads.values().any(|&expires| now < expires) {
            return Ok(true);
        }
        let Some(op) = &self.trial else {
            return Ok(false);
        };
        s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM effects WHERE operation_id=?1 AND kind='model.request' AND state IN('prepared','dispatched'))",
            [op],|r|r.get(0)).map_err(|e|store_err("check live model attempt",e))
    }
}

/// Skip filesystem and signature work while the pinned account is still
/// waiting. This is a negative-only fast path. The catalog and permit are
/// checked again before reserving any money or issuing a send.
pub(in crate::orchestration) fn waiting(
    s: &OrchestrationStore,
    task: &str,
    now: i64,
) -> Result<bool> {
    let Some(key) = read::<String>(s, &format!("provider.waiting.v1.{task}"))? else {
        return Ok(false);
    };
    let Some(hold) = read::<Hold>(s, &format!("{HOLD}{key}"))? else {
        return Ok(false);
    };
    if hold.expired(now) {
        return Ok(false);
    }
    let ready = read::<Permit>(s, &format!("{PERMIT}{key}"))?.is_some_and(|p| {
        p.revision == hold.revision
            && p.generation == s.generation()
            && p.approved.checked_add(TTL) == Some(p.expires)
            && permit_clock::current(&key, &p, now)
    });
    Ok(hold.waiting(now) || hold.checking(s, now)? || !ready)
}

impl Scope {
    pub(in crate::orchestration) fn new(login: &Login) -> Result<Self> {
        if !super::reserved_slot(login.slot.as_deref()) {
            return Err(denied());
        }
        let i = &login.identity;
        let source = match i.provider.as_str() {
            "claude-code" => "messages",
            "codex" => "responses",
            "google-gemini" => "generateContent",
            "deepseek" => "chatCompletions",
            _ => return Err(denied()),
        };
        Ok(Self {
            key: digest(
                json!([i.issuer, i.provider, i.account, source])
                    .to_string()
                    .as_bytes(),
            ),
            credential: digest(&serde_json::to_vec(login).map_err(|_| denied())?),
            source,
        })
    }
    fn key(&self) -> String {
        format!("{HOLD}{}", self.key)
    }
    fn permit(&self) -> String {
        format!("{PERMIT}{}", self.key)
    }
    fn retire(&self, s: &OrchestrationStore) -> Result<()> {
        if let Ok(Some(permit)) = read::<Permit>(s, &self.permit()) {
            permit_clock::retire(&self.key, &permit);
        }
        remove(s, &self.permit())
    }
    fn hold(&self, s: &OrchestrationStore) -> Result<Option<Hold>> {
        let h: Option<Hold> = read(s, &self.key())?;
        if h.as_ref().is_some_and(|h| {
            h.observed <= 0
                || h.retry_at.is_some_and(|t| t <= h.observed)
                || Uuid::parse_str(&h.revision).is_err()
                || h.outage
                    .is_some_and(|issue| !h.manual || !issue.valid(self.source, h.observed))
                || (self.source != "generateContent"
                    && (h.cause == Kind::ResourceQuota || !h.google_reads.is_empty()))
                || (self.source == "generateContent"
                    && !matches!(h.cause, Kind::ResourceQuota | Kind::Unknown))
                || (!h.google_reads.is_empty() && (!h.manual || h.trial.is_some()))
                || (!h.manual && h.cause == Kind::Rate && h.retry_at.is_none())
        }) {
            return Err(denied());
        }
        Ok(h)
    }
    fn grant(
        &self,
        s: &OrchestrationStore,
        owner: Option<&OrchestrationService>,
        hold: &Hold,
        now: i64,
    ) -> Result<Option<Permit>> {
        let Some(permit) = read::<Permit>(s, &self.permit())? else {
            return Ok(None);
        };
        if permit.generation != s.generation()
            || permit.revision != hold.revision
            || permit.credential != self.credential
            || permit.approved.checked_add(TTL) != Some(permit.expires)
        {
            return Ok(None);
        }
        if let Some(owner) = owner {
            // A different service must not observe or retire another
            // owner's clock. A lost authority on the actual instance is
            // terminal even before its durable cleanup has succeeded.
            if owner.instance_id() != permit.instance {
                return Ok(None);
            }
            if owner.generation() != permit.generation
                || owner.vault_epoch() != permit.epoch
                || owner.is_vault_locked()
                || owner.is_frozen()
            {
                permit_clock::retire(&self.key, &permit);
                return Ok(None);
            }
        }
        Ok(permit_clock::current(&self.key, &permit, now).then_some(permit))
    }
    fn stamp(
        &self,
        s: &OrchestrationStore,
        owner: Option<&OrchestrationService>,
        now: i64,
    ) -> Result<Stamp> {
        let Some(h) = self.hold(s)? else {
            return Ok(Stamp {
                revision: None,
                trial: false,
            });
        };
        let trial = !h.expired(now);
        if trial {
            // Observe a matching permit even during a wall-clock rollback
            // that makes the underlying hold look as though it is waiting.
            let ready = self.grant(s, owner, &h, now)?.is_some();
            if h.waiting(now) || h.checking(s, now)? || !ready {
                return Err(blocked());
            }
        }
        Ok(Stamp {
            revision: Some(h.revision),
            trial,
        })
    }

    pub(super) fn review(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        now: i64,
    ) -> Result<Stamp> {
        self.stamp(s, Some(owner), now)
    }

    pub(in crate::orchestration) fn admit(
        &self,
        s: &OrchestrationStore,
        task: &str,
        now: i64,
    ) -> Result<()> {
        let key = format!("provider.waiting.v1.{task}");
        let prior: Option<String> = read(s, &key)?;
        if prior.as_ref().is_some_and(|value| value != &self.key) {
            return Err(blocked());
        }
        if let Err(error) = self.stamp(s, None, now) {
            if error.message_key == BLOCKED && prior.is_none() {
                save(s, &key, &self.key, now)?;
            }
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn consume(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        expected: &Stamp,
        op: &str,
        now: i64,
    ) -> Result<()> {
        if &self.review(s, owner, now)? != expected {
            return Err(blocked());
        }
        if expected.trial {
            let mut hold = self.hold(s)?.ok_or_else(denied)?;
            let permit = read::<Permit>(s, &self.permit())?.ok_or_else(blocked)?;
            // Consume the exact volatile lifetime under the same registry
            // lock that observes deadlines. A lost SQLite transaction can
            // leave an unused row, never a resurrected one-shot approval.
            if !permit_clock::take(&self.key, &permit, now) {
                return Err(blocked());
            }
            hold.bump();
            hold.trial = Some(op.to_owned());
            remove(s, &self.permit())?;
            save(s, &self.key(), hold, now)?;
        }
        Ok(())
    }

    pub(super) fn finish(
        &self,
        s: &OrchestrationStore,
        op: &str,
        success: bool,
        now: i64,
    ) -> Result<()> {
        let Some(mut h) = self.hold(s)? else {
            return Ok(());
        };
        if h.trial.as_deref() != Some(op) {
            return Ok(());
        }
        if success {
            remove(s, &self.key())?;
        } else {
            h.trial = None;
            h.bump();
            save(s, &self.key(), h, now)?;
        }
        self.event(s, now)
    }

    // Record 429 and the failed effect together before awaiting the error
    // body. A disconnect at any later point leaves the conservative hold.
    pub(super) fn observe(
        &self,
        s: &OrchestrationStore,
        op: &str,
        signal: &Signal,
    ) -> Result<String> {
        let prior = self.hold(s)?.filter(|h| {
            !h.expired(signal.at) && (h.outage.is_some() || h.trial.as_deref() != Some(op))
        });
        let observed = signal
            .at
            .max(prior.as_ref().map_or(signal.at, |h| h.observed));
        let retry_at = signal
            .after
            .max(prior.as_ref().and_then(|h| h.retry_at))
            .filter(|time| *time > observed);
        let revision = Uuid::new_v4().to_string();
        let google = self.source == "generateContent";
        let mut google_reads = prior
            .as_ref()
            .map(|h| h.google_reads.clone())
            .unwrap_or_default();
        if google {
            google_reads.retain(|_, expires| *expires > observed);
            google_reads.insert(
                revision.clone(),
                observed
                    .checked_add(google::READ_FENCE_MS)
                    .ok_or_else(denied)?,
            );
        }
        let hold = Hold {
            observed,
            retry_at,
            cause: Kind::Unknown,
            outage: prior.as_ref().and_then(|h| h.outage),
            revision,
            google_reads,
            trial: None,
            manual: google
                || retry_at.is_none()
                || signal.after.is_none()
                || prior
                    .is_some_and(|h| h.manual || h.cause != Kind::Rate || h.observed > signal.at),
        };
        self.retire(s)?;
        save(s, &self.key(), &hold, observed)?;
        self.event(s, observed)?;
        Ok(hold.revision)
    }

    pub(super) fn classify(
        &self,
        s: &OrchestrationStore,
        revision: &str,
        kind: Kind,
        now: i64,
    ) -> Result<()> {
        let Some(mut h) = self.hold(s)? else {
            return Ok(());
        };
        if self.source == "generateContent" || kind == Kind::ResourceQuota {
            return Err(denied());
        }
        if kind == Kind::Unknown || h.revision != revision || h.cause != Kind::Unknown {
            return Ok(());
        }
        h.cause = kind;
        h.bump();
        save(s, &self.key(), h, now)?;
        self.event(s, now)
    }

    fn event(&self, s: &OrchestrationStore, now: i64) -> Result<()> {
        s.append_event(
            None,
            "provider",
            1,
            "provider.limit_changed",
            &json!({"source":self.source}),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        Ok(())
    }

    pub(in crate::orchestration) fn project(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        now: i64,
    ) -> Result<Value> {
        let Some(h) = self.hold(s)?.filter(|h| !h.expired(now)) else {
            return Ok(Value::Null);
        };
        let ready = self.grant(s, Some(owner), &h, now)?;
        let phase = if h.waiting(now) {
            "waiting"
        } else if h.google_reads.values().any(|&expires| now < expires) {
            "reading"
        } else if h.checking(s, now)? {
            "checking"
        } else if ready.is_some() {
            "armed"
        } else {
            "review"
        };
        let mut value = json!({"phase":phase,"source":self.source,"cause":h.cause,"revision":h.revision,
            "observedAtMs":h.observed, "retryAtMs":h.retry_at,"expiresAtMs":ready.map(|p|p.expires)});
        if let Some(issue) = h.outage {
            value["outage"] = json!(issue);
        }
        Ok(value)
    }

    pub(in crate::orchestration) fn cancel(&self, s: &OrchestrationStore) -> Result<()> {
        self.retire(s)
    }

    #[cfg(test)]
    pub(in crate::orchestration) fn decide(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        allow: bool,
        now: i64,
    ) -> Result<()> {
        self.decide_at(s, owner, allow, now, permit_clock::now())
    }

    pub(in crate::orchestration) fn decide_at(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        allow: bool,
        now: i64,
        issued: std::time::Instant,
    ) -> Result<()> {
        if owner.is_vault_locked() || owner.is_frozen() || owner.generation() != s.generation() {
            return Err(blocked());
        }
        let mut h = self
            .hold(s)?
            .filter(|h| !h.expired(now))
            .ok_or_else(blocked)?;
        let ready = self.grant(s, Some(owner), &h, now)?.is_some();
        if h.waiting(now) || h.checking(s, now)? || ready == allow {
            return Err(blocked());
        }
        h.bump();
        h.trial = None;
        h.google_reads.clear();
        self.retire(s)?;
        let grant = if allow {
            let grant = Permit {
                generation: owner.generation().into(),
                instance: owner.instance_id().into(),
                epoch: owner.vault_epoch(),
                revision: h.revision.clone(),
                credential: self.credential.clone(),
                approved: now,
                expires: now.checked_add(TTL).ok_or_else(denied)?,
            };
            save(s, &self.permit(), &grant, now)?;
            Some(grant)
        } else {
            None
        };
        save(s, &self.key(), h, now)?;
        self.event(s, now)?;
        if let Some(grant) = grant {
            // Registration is only possible here, with a newly bumped
            // durable decision. A later transaction rollback leaves any
            // volatile entry unmatched, never a reconstructed permission.
            permit_clock::register(&self.key, &grant, &owner.vault_epoch, issued)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod permit_clock_tests;
