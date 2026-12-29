//! The publisher supplies one signed, active-cycle report in a fixed private
//! file. Preview and application use the same subscription ledger as a paste
//! but never exchange approvals or pass the envelope through the renderer.
use super::{
    COMMAND, OrchestrationService, OrchestrationStore, Origin, Result, TTL_MS, Ticket, changed,
    fingerprint, invalid, ledger, now_ms, take,
};
use crate::orchestration::billing_receipts::batch::inbox::delivery::{Account, Report};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Operation {
    Sources {},
    Review {
        source_ref: String,
    },
    Apply {
        source_ref: String,
        review: String,
        confirmed: bool,
    },
}

enum Permit {
    Preview(String),
    Apply(Ticket),
}

impl Permit {
    fn begin(
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        epoch: u64,
        request: &Operation,
    ) -> Result<(Self, Account)> {
        match request {
            Operation::Sources {} => Err(invalid()),
            Operation::Review { source_ref } => {
                let source = Account::select(s, source_ref)?;
                let id = uuid::Uuid::new_v4().to_string();
                // Reserve the slot before releasing the writer. A slow read
                // may never replace a newer review, including a manual one.
                *owner.subscription_review.lock().map_err(|_| changed())? = Some(Ticket {
                    id: id.clone(),
                    epoch,
                    origin: Origin::Reading,
                    issued: now_ms(),
                    since: Instant::now(),
                    digest: [0; 32],
                });
                Ok((Self::Preview(id), source))
            }
            Operation::Apply {
                source_ref,
                review,
                confirmed,
            } => {
                let ticket = take(owner, review, epoch)?;
                if !confirmed
                    || !matches!(&ticket.origin, Origin::Inbox(reference) if reference==source_ref)
                {
                    return Err(changed());
                }
                Ok((Self::Apply(ticket), Account::select(s, source_ref)?))
            }
        }
    }

    fn check(&self, owner: &OrchestrationService, epoch: u64) -> Result<()> {
        match self {
            Self::Apply(ticket) => ticket.check(epoch, now_ms()),
            Self::Preview(id) => {
                let slot = owner.subscription_review.lock().map_err(|_| changed())?;
                slot.as_ref()
                    .filter(|ticket| ticket.id == *id && matches!(&ticket.origin, Origin::Reading))
                    .ok_or_else(changed)?
                    .check(epoch, now_ms())
            }
        }
    }

    fn abandon(&self, owner: &OrchestrationService) {
        if let Self::Preview(id) = self
            && let Ok(mut slot) = owner.subscription_review.lock()
            && slot.as_ref().is_some_and(|ticket| ticket.id == *id)
        {
            slot.take();
        }
    }

    fn finish(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        epoch: u64,
        source: &Account,
        reference: &str,
        report: &Report,
    ) -> Result<Value> {
        let now = now_ms();
        let change = ledger::Change::prepare(s, &report.envelope, now)?;
        let b = &change.balance;
        let cycle = b.cycle();
        if change.replay
            || !source.matches(&b.identity)
            || !(b.cycle_start_ms..b.cycle_end_ms).contains(&now)
        {
            return Err(changed());
        }
        // A correction must retain its original report id. The common
        // ledger already enforces this within a cycle. Also reject reuse
        // of that issuer's report id for any other account, plan or cycle.
        let reused: bool = s
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM billing_subscription_balances
             WHERE profile_generation=?1 AND cycle_ref<>?2
               AND json_extract(json_extract(envelope,'$.payload'),'$.identity.provider')=?3
               AND json_extract(json_extract(envelope,'$.payload'),'$.identity.issuer')=?4
               AND json_extract(json_extract(envelope,'$.payload'),'$.reportId')=?5)",
                params![
                    s.generation(),
                    cycle,
                    b.identity.provider,
                    b.identity.issuer,
                    b.report_id
                ],
                |r| r.get(0),
            )
            .map_err(|_| invalid())?;
        if reused {
            return Err(changed());
        }
        let watermark:i64=s.conn.query_row(
            "SELECT COALESCE(MAX(id),0) FROM billing_subscription_balances WHERE profile_generation=?1",
            [s.generation()],|r|r.get(0)
        ).map_err(|_|invalid())?;
        let digest = fingerprint(&json!([
            "taomni.subscription.inbox.v1",
            s.generation(),
            source.view(),
            watermark,
            hex::encode(report.content),
            hex::encode(change.digest)
        ]));
        report.check()?;
        self.check(owner, epoch)?;
        match self {
            Self::Preview(id) => {
                let mut slot = owner.subscription_review.lock().map_err(|_| changed())?;
                let ticket = slot
                    .as_mut()
                    .filter(|ticket| ticket.id == *id && matches!(&ticket.origin, Origin::Reading))
                    .ok_or_else(changed)?;
                let expires = (ticket.issued + TTL_MS).min(b.cycle_end_ms);
                if now_ms() >= expires {
                    return Err(changed());
                }
                ticket.origin = Origin::Inbox(reference.to_owned());
                ticket.digest = digest;
                Ok(json!({"status":"review","source":source.view(),"review":id,
                    "expiresAtMs":expires,"summary":change.summary}))
            }
            Self::Apply(ticket) => {
                if ticket.digest != digest {
                    return Err(changed());
                }
                change.install(s, &report.envelope, now)?;
                // Read back the actual latest verified revision before
                // auditing or releasing success. Any discrepancy rolls back.
                let latest = ledger::latest(s, &cycle)?.ok_or_else(changed)?;
                if latest.raw != report.envelope.as_str()
                    || latest.balance.view() != change.summary["balance"]
                {
                    return Err(changed());
                }
                let receipt = json!({"cycleRef":cycle,"revision":b.revision.to_string()});
                s.conn.execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                     VALUES(?1,'desktop:main','billing.subscription.file.v1','confirmed',?2,?3)",
                    params![ticket.id,receipt.to_string(),now]
                ).map_err(|_|invalid())?;
                report.check()?;
                let finished = now_ms();
                ticket.check(epoch, finished)?;
                if finished >= b.cycle_end_ms {
                    return Err(changed());
                }
                Ok(
                    json!({"status":"applied","source":source.view(),"review":ticket.id,
                    "summary":change.summary,"recorded":latest.balance.view()}),
                )
            }
        }
    }
}

pub(super) fn execute(
    owner: &OrchestrationService,
    epoch: u64,
    generation: &str,
    request: &Operation,
) -> Result<Value> {
    let root = owner.data_dir().ok_or_else(invalid)?;
    let (permit, source, reference) = {
        let store = owner.store_guard()?;
        let _access = owner.authority_guard(COMMAND, epoch)?;
        if store.generation() != generation {
            return Err(changed());
        }
        let reference = match request {
            Operation::Sources {} => return Account::catalog(&store),
            Operation::Review { source_ref } | Operation::Apply { source_ref, .. } => source_ref,
        };
        let (permit, account) = Permit::begin(owner, &store, epoch, request)?;
        (permit, account, reference)
    };

    // File payload IO occurs outside the writer, including the second read
    // on approval. The transaction rechecks the selected object and ledger.
    let result = (|| {
        let file = source.report(root)?;
        let value = owner.commit_admitted(COMMAND, epoch, |s| {
            if s.generation() != generation || Account::select(s, reference)? != source {
                return Err(changed());
            }
            permit.check(owner, epoch)?;
            match file.as_ref() {
                Some(report) => permit.finish(owner, s, epoch, &source, reference, report),
                None if matches!(&permit, Permit::Preview(_)) => {
                    Ok(json!({"status":"waiting","source":source.view()}))
                }
                None => Err(changed()),
            }
        })?;
        let _guard = owner.authority_guard(COMMAND, epoch)?;
        Ok(value)
    })();
    if !result.as_ref().is_ok_and(|v| v["status"] == "review") {
        permit.abandon(owner);
    }
    result
}
