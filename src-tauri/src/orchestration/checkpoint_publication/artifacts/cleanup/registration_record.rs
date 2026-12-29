//! One immutable observation for this exact unverified cleanup intent.
//! It can coexist with an earlier retained-file baseline. A later path
//! change never turns either receipt into an authorization to remove data.
use super::*;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Saved {
    source: String,
    pub proof: String,
    pub locked: bool,
    pub time: i64,
    review: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    directory_present: Option<bool>,
}

fn retained(base: &Candidate) -> Option<i64> {
    base.prior.as_ref().map(|prior| prior.time)
}

pub(super) fn stamp(s: &OrchestrationStore, base: &Candidate, side: Side) -> Result<String> {
    let slot:String=s.conn.query_row(
        "SELECT json_array(d.worktree_id,d.grant_set_id,d.outcome,d.submission,d.environment_id,
             t.agent_id,t.role,r.coordinator_principal,r.pinned_repo_root,r.pinned_base_commit)
         FROM dispatches d JOIN tasks t ON t.id=d.task_id JOIN runs r ON r.id=t.run_id
         WHERE d.id=?1 AND t.id=?2",
        params![base.item.dispatch,base.item.task],|r|r.get(0),
    ).map_err(|_|changed())?;
    digest(&(side.policy(), &base.item.stamp, &base.prior, slot))
}

impl Saved {
    fn receipt(&self, base: &Candidate) -> Value {
        let item = &base.item;
        if let (Some(directory), Some(prior)) = (self.directory_present, &base.prior) {
            return json!({
                "generation":base.generation,"runId":base.run,
                "status":"unregisteredRecorded","worktreeId":item.key,"dispatchId":item.dispatch,
                "taskId":item.task,"review":self.review,"recordedAtMs":self.time,"retainedAtMs":prior.time,
                "lockedAtBaseline":prior.locked,"currentLockKnown":false,"filesChanged":false,
                "files":prior.files,"bytes":prior.bytes,"directoryPresent":directory,
                "cleanupPending":true,"quarantined":true,"checkoutPresent":true,"adminMissingHere":true,
            });
        }
        json!({
            "status":"registrationRecorded","worktreeId":item.key,"dispatchId":item.dispatch,
            "taskId":item.task,"review":self.review,"recordedAtMs":self.time,
            "retainedAtMs":retained(base),"gitLocked":self.locked,"filesChanged":false,
            "cleanupPending":true,"quarantined":true,"checkoutMissingHere":true,"adminPresent":true,
        })
    }
    fn audit(&self, base: &Candidate) -> Result<String> {
        Ok(json!({"receipt":self.receipt(base),"binding":digest(self)?}).to_string())
    }
}

pub(super) fn load(
    s: &OrchestrationStore,
    base: &Candidate,
    now: i64,
    side: Side,
) -> Result<Option<Saved>> {
    let key = &base.item.key;
    let existing = read(s, &side.key(key))?;
    let mut query=s.conn.prepare(
        "SELECT result,created_at,actor,policy,decision FROM audit_log WHERE operation_id=?1 LIMIT 2"
    ).map_err(|_|changed())?;
    let audits = query
        .query_map([side.id(s, key)?], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .and_then(|q| q.collect::<rusqlite::Result<Vec<_>>>())
        .map_err(|_| changed())?;
    let Some(raw) = existing else {
        return if audits.is_empty() {
            Ok(None)
        } else {
            Err(changed())
        };
    };
    let saved: Saved = serde_json::from_value(raw).map_err(|_| changed())?;
    let [(receipt, time, actor, policy, status)] = audits.as_slice() else {
        return Err(changed());
    };
    if saved.directory_present.is_some() != (side==Side::Unregistered)
        || (side==Side::Unregistered && (base.prior.as_ref().is_none_or(|p|p.locked!=saved.locked||p.linked.is_none())
            || !s.conn.query_row("SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1 AND value_json=?2 AND updated_at=?3)",
            params![side.key(key),json!(saved).to_string(),saved.time],|r| r.get::<_,bool>(0)).map_err(|_|changed())?))
        || saved.source != stamp(s, base,side)?
        || saved.proof.len() != 64
        || !refs::oid(&saved.proof)
        || !valid_token(&saved.review)
        || saved.time < base.item.created
        || saved.time > now
        || retained(base).is_some_and(|v| v > saved.time)
        || *time != saved.time
        || actor != "desktop:main"
        || policy != side.policy()
        || status != "preserved"
        || *receipt != saved.audit(base)?
    {
        return Err(changed());
    }
    Ok(Some(saved))
}

pub(super) fn keep(
    s: &OrchestrationStore,
    base: &Candidate,
    observation: &Observation,
    witness: &Proof,
    review: &str,
    now: i64,
) -> Result<Value> {
    let side = observation.side();
    if s.conn.is_autocommit()
        || !valid_token(review)
        || registered(s, &base.item.key)?
        || load(s, base, now, side)?.is_some()
    {
        return Err(changed());
    }
    let key = &base.item.key;
    let saved = Saved {
        time: now,
        review: review.to_owned(),
        source: stamp(s, base, side)?,
        proof: witness.stamp().to_owned(),
        locked: observation.locked(base)?,
        directory_present: observation.directory(),
    };
    let inserted=s.conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3) ON CONFLICT(key) DO NOTHING",
        params![side.key(key),json!(saved).to_string(),now],
    ).map_err(|_|changed())?;
    if inserted != 1 {
        return Err(changed());
    }
    s.conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
            VALUES(?1,'desktop:main',?2,'preserved',?3,?4)",
            params![side.id(s, key)?, side.policy(), saved.audit(base)?, now],
        )
        .map_err(|_| changed())?;
    let result = load(s, base, now, side)?
        .filter(|item| item == &saved)
        .ok_or_else(changed)?;
    Ok(result.receipt(base))
}
