//! The desktop can inspect or withdraw a single owner authorization. It
//! cannot run the query or collect the Worker projection through this API.
use super::{
    receipt::{self, Outcome, Verified},
    *,
};
use serde::Deserialize;

const COMMAND: &str = "sqlite.approval.owner";
type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    subscription_id: String,
    run_id: String,
    task_id: String,
    dispatch_id: String,
    approval_id: String,
    revision: String,
    owner_revision: i64,
    preview_hash: String,
    created_at_ms: i64,
    expires_at_ms: i64,
    target_id: String,
    branch: String,
    sqlite_approval: Command,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Command {
    Status {},
    Withdraw { review: String, confirmed: bool },
}

impl Request {
    fn gate(&self, s: &OrchestrationStore, item: &Verified) -> Result<()> {
        let record = &item.record;
        let latest = record.version.to_string() == self.revision;
        // A withdrawal response may be lost after COMMIT. A former v2
        // reviewer can still read the terminal v3 fact for the same ID.
        let committed = matches!(self.sqlite_approval, Command::Status {})
            && self.revision == "2"
            && record.version == 3
            && matches!(item.outcome, Outcome::Withdrawn | Outcome::Expired);
        if (!latest && !committed)
            || self.generation != s.generation()
            || self.owner_revision != 1
            || self.run_id != record.run
            || self.task_id != record.task
            || self.dispatch_id != record.dispatch
            || self.approval_id != record.id
            || self.preview_hash != record.hash
            || self.created_at_ms != record.born
            || self.expires_at_ms != record.expires
            || self.target_id != record.target
            || self.branch != record.branch
        {
            return Err(denied());
        }
        let owns: bool = s
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM runs r JOIN tasks t ON t.run_id=r.id
               JOIN dispatches d ON d.task_id=t.id
               WHERE r.id=?1 AND t.id=?2 AND d.id=?3 AND t.role='worker'
                 AND r.coordinator_principal='desktop-human' AND r.state IN ('active','settled'))",
                params![self.run_id, self.task_id, self.dispatch_id],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if !owns {
            return Err(denied());
        }
        Ok(())
    }

    fn active(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        vault: u64,
        item: &Verified,
    ) -> Result<()> {
        let now = s.authorization_now(now_ms());
        if item.outcome != Outcome::Allowed || item.at > now || item.record.expires <= now {
            return Err(denied());
        }
        let (actor, _, _) = owner.leases.current_worker(
            owner.generation(),
            owner.instance_id(),
            &self.dispatch_id,
            u64::try_from(item.record.attempt).map_err(|_| denied())?,
            now,
        )?;
        let (target, grant) = owner.sqlite_dispatch(s, &actor, vault)?;
        if !item.matches(&target, vault)
            || target.grant_expiry < item.record.expires
            || !grant.actions.contains(ACTION)
            || !grant.actions.contains("worktree:read")
            || !grant.permitted_labels.contains(&SensitivityLabel::Internal)
            || !grant.permitted_labels.contains(&SensitivityLabel::Public)
            || !grant.permitted_destinations.contains("local:workspace")
            || !grant.permitted_destinations.contains("local")
        {
            return Err(denied());
        }
        Ok(())
    }

    fn review(&self, owner: &OrchestrationService, epoch: u64, at: i64) -> String {
        record::hash(json!([
            "sqlite.withdraw.v1",
            owner.instance_id(),
            epoch,
            self.generation,
            self.subscription_id,
            self.run_id,
            self.task_id,
            self.dispatch_id,
            self.approval_id,
            self.preview_hash,
            self.revision,
            self.owner_revision,
            self.created_at_ms,
            self.expires_at_ms,
            self.target_id,
            self.branch,
            at
        ]))
    }

    fn withdraw(
        &self,
        owner: &OrchestrationService,
        s: &mut OrchestrationStore,
        vault: u64,
        item: &Verified,
        review: &str,
    ) -> Result<Verified> {
        if self.revision != "2" || review != self.review(owner, vault, item.at) {
            return Err(denied());
        }
        self.active(owner, s, vault, item)?;
        let now = s.authorization_now(now_ms());
        // This compare-and-set and the Worker consumption use the same
        // writer. A consumed grant is never reported as withdrawn.
        let n = s
            .conn
            .execute(
                "UPDATE approvals SET state='denied',decision='withdrawn',version=version+1
               WHERE id=?1 AND run_id=?2 AND task_id=?3 AND dispatch_id=?4 AND command=?5
                 AND version=2 AND state='allowed' AND consumed_at IS NULL
                 AND owner_revision=1 AND owner_label='main' AND principal_ref='desktop-human'
                 AND person_only=1 AND decision IN ('allow','allowed') AND expires_at>?6
                 AND preview_hash=?7 AND request_binding=?8",
                params![
                    self.approval_id,
                    self.run_id,
                    self.task_id,
                    self.dispatch_id,
                    ACTION,
                    now,
                    self.preview_hash,
                    item.record.attempt.to_string()
                ],
            )
            .map_err(|_| denied())?;
        if n != 1 {
            return Err(denied());
        }
        let seq=s.append_event(Some(&self.run_id),&self.approval_id,3,"approval.sqlite_withdrawn",
            &json!({"approvalId":self.approval_id,"state":"denied","decision":"withdrawn","desktopOnly":true}),now
        ).map_err(|_|denied())?;
        let end = receipt::withdrawn(s, &self.approval_id, seq, now)?;
        // Triggers cannot change ownership or the dispatch while recording
        // the terminal fact. Expiry and revocation still stop this decision.
        self.active(owner, s, vault, item)?;
        self.gate(s, item)?;
        if end.record.hash != self.preview_hash
            || end.record.born != self.created_at_ms
            || end.record.target != self.target_id
        {
            return Err(denied());
        }
        Ok(end)
    }

    fn apply(
        &self,
        owner: &OrchestrationService,
        s: &mut OrchestrationStore,
        vault: u64,
    ) -> Result<Value> {
        if self.approval_id.is_empty()
            || self.approval_id.len() > 128
            || self.preview_hash.len() != 64
            || self.target_id.len() > 650
            || self.branch.len() > 1024
        {
            return Err(denied());
        }
        let stored = receipt::inspect(s, &self.approval_id)?;
        self.gate(s, &stored)?;
        let item = match &self.sqlite_approval {
            Command::Status {} => stored,
            Command::Withdraw {
                review,
                confirmed: true,
            } => self.withdraw(owner, s, vault, &stored, review)?,
            _ => return Err(denied()),
        };
        let now = s.authorization_now(now_ms());
        if item.at > now {
            return Err(denied());
        }
        let state = match item.outcome {
            Outcome::Consumed => "consumed",
            Outcome::Withdrawn => "withdrawn",
            Outcome::Expired => "expired",
            Outcome::Allowed if item.record.expires <= now => "expired",
            Outcome::Allowed if self.active(owner, s, vault, &item).is_ok() => "pending",
            Outcome::Allowed => "inactive",
        };
        let review = (state == "pending").then(|| self.review(owner, vault, item.at));
        Ok(json!({
            "generation":self.generation,"subscriptionId":self.subscription_id,
            "runId":self.run_id,"taskId":self.task_id,"dispatchId":self.dispatch_id,
            "approvalId":self.approval_id,"revision":item.record.version.to_string(),
            "ownerRevision":self.owner_revision,"previewHash":self.preview_hash,
            "createdAtMs":self.created_at_ms,"expiresAtMs":self.expires_at_ms,
            "recordedAtMs":item.at,"state":state,"review":review
        }))
    }
}

fn handle(owner: &OrchestrationService, request: &Request, vault: u64) -> Result<Value> {
    // All work below resolves bounded existing SQL evidence. No file is
    // opened and no external call is made while holding the owner lock.
    owner.commit_then(
        |store| {
            let gate = owner.authority_guard(COMMAND, vault)?;
            let result = owner.with_owner_subscription(&request.subscription_id, || {
                request.apply(owner, store, vault)
            })?;
            Ok((gate, result))
        },
        |(_gate, result)| owner.with_owner_subscription(&request.subscription_id, || Ok(result)),
    )
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    if window != "main"
        || !owner.is_primary_writer()
        || owner.is_read_only()
        || owner.generation() != request.generation
    {
        return Err(denied());
    }
    let epoch = owner.capture_request_epoch(COMMAND)?;
    let subscription = request.subscription_id.clone();
    let host = owner.clone();
    let result = tokio::task::spawn_blocking(move || handle(&host, &request, epoch))
        .await
        .map_err(|_| denied())??;
    let _guard = owner.authority_guard(COMMAND, epoch)?;
    owner.with_owner_subscription(&subscription, || Ok(result))
}
