//! A delivery receipt must not predate the external Git transaction.
//! Replays inspect the intended state. They never submit ref edits again.
use super::*;

fn key(repo: &Repo) -> String {
    format!("checkpoint.intent.v1.{}", repo.identity)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    pub id: String,
    pub plan: Plan,
    pub request: String,
    pub principal: String,
    pub generation: String,
    pub epoch: u64,
    pub created: i64,
    pub expires: i64,
}

pub(super) fn load(s: &OrchestrationStore, repo: &Repo) -> Result<Option<Intent>> {
    let Some(raw) = read(s, &key(repo))? else {
        return Ok(None);
    };
    let old: Intent = serde_json::from_value(raw).map_err(|_| unknown())?;
    if old.generation != s.generation()
        || old.plan.repo.identity != repo.identity
        || old.plan.repo.common != repo.common
        || old.created <= 0
        || old.expires < old.created
        || old.expires.saturating_sub(old.created) > TTL
        || old.plan.cp.ref_name != name(&old.plan.cp.thread_id, &old.plan.cp.turn_id)?
        || old.plan.retire.len() > MAX_RETIRE
        || !refs::oid(&old.plan.cp.tree_oid)
    {
        return Err(unknown());
    }
    Ok(Some(old))
}

pub(super) fn reserve(
    s: &OrchestrationStore,
    plan: Plan,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    epoch: u64,
    expires: i64,
) -> Result<Value> {
    let intent = Intent {
        id: Uuid::new_v4().to_string(),
        plan,
        principal: format!("{}:{}", actor.channel, actor.subject),
        generation: s.generation().to_owned(),
        request: req.request_id.clone(),
        created: now,
        expires,
        epoch,
    };
    let selected = key(&intent.plan.repo);
    if read(s, &selected)?.is_some() {
        return Err(unknown());
    }
    write(s, &selected, &json!(intent), now)?;
    Ok(json!({"checkpointIntent":intent.id}))
}

fn forget(s: &OrchestrationStore, intent: &Intent) -> Result<()> {
    let updated = s
        .conn
        .execute(
            "DELETE FROM settings WHERE key=?1 AND json_extract(value_json,'$.id')=?2",
            params![key(&intent.plan.repo), intent.id],
        )
        .map_err(|_| unknown())?;
    if updated != 1 {
        return Err(unknown());
    }
    Ok(())
}

#[derive(PartialEq, Debug)]
pub(super) enum Outcome {
    Published,
    NotPublished,
    Uncertain,
}

pub(super) fn classify(plan: &Plan, refs: &Inventory) -> Result<Outcome> {
    let hash = digest(refs)?;
    if hash == plan.after
        && refs.get(&plan.cp.ref_name) == Some(&plan.cp.tree_oid)
        && plan
            .retire
            .iter()
            .all(|old| !refs.contains_key(&old.reference))
    {
        return Ok(Outcome::Published);
    }
    if hash == plan.before
        && !refs.contains_key(&plan.cp.ref_name)
        && plan
            .retire
            .iter()
            .all(|old| refs.get(&old.reference) == Some(&old.tree))
    {
        return Ok(Outcome::NotPublished);
    }
    Ok(Outcome::Uncertain)
}

pub(super) fn observed(s: &mut OrchestrationStore, intent: &Intent) -> Result<(u64, Value)> {
    let plan = &intent.plan;
    plan.repo.check().map_err(|_| unknown())?;
    if classify(plan, &plan.repo.inventory()?)? != Outcome::Published {
        return Err(unknown());
    }
    for row in &plan.retire {
        row.remove(s, &plan.repo)?;
    }
    s.record_checkpoint(&plan.repo.root, &plan.cp, intent.created)
        .map_err(|_| unknown())?;
    inventory::attest(s, &plan.repo, &plan.cp, intent.created)?;
    let result = json!(plan.cp);
    s.idempotency_commit(
        &intent.principal,
        COMMAND,
        &intent.request,
        &plan.cp.thread_id,
        &result,
    )?;
    forget(s, intent)?;
    let seq = s
        .append_event(
            None,
            &plan.cp.thread_id,
            1,
            "checkpoint.captured",
            &result,
            now_ms(),
        )
        .map_err(|_| unknown())?;
    Ok((seq, result))
}

pub(super) fn reconcile(s: &mut OrchestrationStore, repo: &Repo, now: i64) -> Result<()> {
    let Some(old) = load(s, repo)? else {
        return Ok(());
    };
    if old.plan.repo != *repo {
        return Err(unknown());
    }
    let refs = repo.inventory()?;
    match classify(&old.plan, &refs)? {
        Outcome::Published => {
            observed(s, &old)?;
        }
        Outcome::NotPublished if old.expires <= now => {
            // Only release a timed-out reservation after proving that the
            // full prior inventory, including the old refs, is intact.
            s.idempotency_commit(
                &old.principal,
                COMMAND,
                &old.request,
                &old.plan.cp.thread_id,
                &json!({"checkpointAborted":old.id}),
            )?;
            forget(s, &old)?;
            s.append_event(
                None,
                &old.plan.cp.thread_id,
                1,
                "checkpoint.publication_aborted",
                &json!({"intent":old.id}),
                now,
            )
            .map_err(|_| unknown())?;
        }
        _ => return Err(unknown()),
    }
    Ok(())
}
