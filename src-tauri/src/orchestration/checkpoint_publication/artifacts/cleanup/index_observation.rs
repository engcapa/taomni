//! One local, separately authorized observation of matching original
//! index evidence and raw disk publication. No Git object is copied,
//! restored or deemed available. Neither receipt permits removal.
use super::*;

const PREFIX: &str = "artifact.retire.v1.index-observation.";
const POLICY: &str = "worktree.staging.observation.v3";

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Saved {
    binding: String,
    sample: String,
    decision: String,
    at: i64,
}

#[derive(Serialize, PartialEq, Eq)]
pub(super) struct History {
    previous: Option<Saved>,
}

impl History {
    pub(super) fn time(&self) -> Option<i64> {
        self.previous.as_ref().map(|v| v.at)
    }
}

fn id(s: &OrchestrationStore, c: &Candidate) -> Result<String> {
    digest(&(POLICY, s.generation(), &c.item.key))
}

fn binding(s: &OrchestrationStore, c: &Candidate, prior: &IndexWitness) -> Result<String> {
    let a = c.artifact.as_ref().ok_or_else(changed)?;
    if !prior.v3() || !prior.valid(&c.anchor()).map_err(|_| changed())? {
        return Err(changed());
    }
    digest(&(
        POLICY,
        s.generation(),
        &c.run,
        &c.item.key,
        &c.item.stamp,
        a,
        prior,
    ))
}

pub(super) fn load(
    s: &OrchestrationStore,
    candidate: &Candidate,
    prior: Option<&IndexWitness>,
    now: i64,
) -> Result<History> {
    let key = format!("{PREFIX}{}", candidate.item.key);
    let operation = id(s, candidate)?;
    let stored: Option<(String, i64)> = s
        .conn
        .query_row(
            "SELECT value_json,updated_at FROM settings WHERE key=?1",
            [&key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|_| changed())?;
    let count: i64 = s
        .conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE operation_id=?1",
            [&operation],
            |r| r.get(0),
        )
        .map_err(|_| changed())?;
    let Some((raw, time)) = stored else {
        return if count == 0 {
            Ok(History { previous: None })
        } else {
            Err(changed())
        };
    };
    if count != 1 || raw.len() > 512 || !(candidate.item.created..=now).contains(&time) {
        return Err(changed());
    }
    let record: Saved = serde_json::from_str(&raw).map_err(|_| changed())?;
    if raw != json!(record).to_string()
        || record.at != time
        || record.binding != binding(s, candidate, prior.ok_or_else(changed)?)?
        || record.sample.len() != 64
        || !refs::oid(&record.sample)
        || !valid_token(&record.decision)
    {
        return Err(changed());
    }
    let verified: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1 AND actor='desktop:main'
            AND policy=?2 AND decision='observed' AND result=?3 AND created_at=?4)",
            params![operation, POLICY, digest(&(POLICY, &record))?, time],
            |r| r.get(0),
        )
        .map_err(|_| changed())?;
    if !verified {
        return Err(changed());
    }
    Ok(History {
        previous: Some(record),
    })
}

fn record(
    s: &OrchestrationStore,
    c: &Candidate,
    observed: &Observed,
    locked: bool,
    ticket: &Ticket,
    sample: String,
    now: i64,
) -> Result<Value> {
    let original = c
        .index
        .as_ref()
        .and_then(|v| v.prior.as_ref())
        .ok_or_else(changed)?;
    let checkpoint = c.artifact.as_ref().ok_or_else(changed)?;
    if s.conn.is_autocommit()
        || !valid_token(&ticket.id)
        || ticket.sample.as_ref() != Some(&sample)
        || original != observed.index.witness()
        || !c.matches(&observed.sample)?
        || load(s, c, Some(original), now)?.previous.is_some()
    {
        return Err(changed());
    }
    let saved = Saved {
        binding: binding(s, c, original)?,
        decision: ticket.id.clone(),
        sample,
        at: now,
    };
    let stored=s.conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3) ON CONFLICT(key) DO NOTHING",
        params![format!("{PREFIX}{}",c.item.key),json!(saved).to_string(),now]
    ).map_err(|_|changed())?;
    let logged = s
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
            SELECT ?1,'desktop:main',?2,'observed',?3,?4
            WHERE NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1)",
            params![id(s, c)?, POLICY, digest(&(POLICY, &saved))?, now],
        )
        .map_err(|_| changed())?;
    if (stored, logged) != (1, 1)
        || load(s, c, Some(original), now)?.previous.as_ref() != Some(&saved)
    {
        return Err(changed());
    }
    // Read the original evidence back independently too. A conflicting
    // ledger update during either insert must roll back the whole decision.
    let current = Candidate::load(s, &c.run, &c.item.key, now, Basis::IndexV3)?;
    if current.item.stamp != c.item.stamp
        || current.prior != c.prior
        || current.index.as_ref().and_then(|v| v.prior.as_ref()) != Some(original)
        || read(s, TICKET)?.is_some()
    {
        return Err(changed());
    }
    Ok(
        json!({"status":"indexV3Observed","format":3,"worktreeId":c.item.key,
        "taskId":c.item.task,"dispatchId":c.item.dispatch,"review":saved.decision,
        "recordedAtMs":saved.at,"checkpointAtMs":checkpoint.preserved,
        "gitLocked":locked,"quarantined":true,"cleanupPending":true,
        "files":observed.sample.files,"bytes":observed.sample.bytes}),
    )
}

pub(super) fn finish(
    c: &Candidate,
    history: &History,
    probe: &Probe,
    claim: &Claim<'_, '_>,
    ticket: &Ticket,
    observed: Observed,
) -> Result<Value> {
    let sample = &observed.sample;
    let original = c.index.as_ref().and_then(|e| e.prior.as_ref());
    let proof = observed.index.witness();
    let verified = original == Some(proof) && c.matches(sample)?;
    // The seal includes current file attributes, the raw index witness,
    // flags, ignored/hidden files, lock status and all reported counts.
    let seal = digest(&(
        POLICY,
        proof,
        &sample.metadata,
        &sample.content,
        sample.bytes,
        sample.files,
        sample.omitted,
        probe.locked,
        &observed.report,
    ))?;
    let ctx = claim.context;
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let now = claim.check(s)?;
        c.current(s, ctx.run, now, probe, &ticket.stamp)?;
        observed.index.recheck(probe).map_err(|_| changed())?;
        sample.recheck(probe).map_err(|_| changed())?;
        let now = claim.check(s)?;
        let eligible = verified && c.prior.is_none() && history.previous.is_none();
        if ticket.sample.is_some() {
            if !eligible {
                return Err(changed());
            }
            let sub = ctx.index_owner.ok_or_else(changed)?;
            return ctx.service.with_owner_subscription(sub, || {
                if !(ticket.created..ticket.created.saturating_add(TTL)).contains(&now_ms()) {
                    return Err(changed());
                }
                clear(s)?;
                let result = record(s, c, &observed, probe.locked, ticket, seal, now)?;
                if c.anchor().open().map_err(|_| changed())?.stamp != probe.stamp {
                    return Err(changed());
                }
                observed.index.recheck(probe).map_err(|_| changed())?;
                sample.recheck(probe).map_err(|_| changed())?;
                Ok(result)
            });
        }
        let state = match &history.previous {
            Some(previous) if previous.sample == seal && verified => "same",
            Some(_) => "changed",
            None => "none",
        };
        let decision = eligible.then(|| Uuid::new_v4().to_string());
        if let Some(id) = &decision {
            let next = Ticket {
                id: id.clone(),
                target: ticket.target.clone(),
                worktree: ticket.worktree.clone(),
                sample: Some(seal),
                created: ticket.created,
                stamp: ticket.stamp.clone(),
            };
            write(s, TICKET, &json!(next), now)?;
        } else {
            clear(s)?;
        }
        let view = json!({"status":"indexV3Report","worktreeId":ticket.worktree,
            "inspection":ticket.id,"review":decision,"expiresAtMs":ticket.created+TTL,
            "comparedAtMs":now,"files":sample.files,"bytes":sample.bytes,
            "gitLocked":probe.locked,"previousAtMs":c.prior.as_ref().map(|p|p.time),
            "quarantined":true,"observation":state,"staging":observed.report});
        Ok(c.project(view, Some(sample.omitted)))
    })
}
