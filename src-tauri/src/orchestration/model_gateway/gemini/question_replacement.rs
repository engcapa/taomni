//! This continuation has no access to the prior text. A separate marker
//! makes restoring a database without its live authorization fail closed.
use super::*;

impl Withdrawal {
    pub(in crate::orchestration::model_gateway::review::dialog) fn validate(
        &self,
        next: &Context,
        s: &OrchestrationStore,
    ) -> Result<()> {
        let revision = self.revision.checked_add(1).ok_or_else(denied)?;
        let evidence =
            json!({"review":self.binding,"operation":self.operation,"expires":next.expires});
        let valid:bool=s.conn.query_row(
            "SELECT EXISTS(
             SELECT 1 FROM tasks t JOIN runs r ON r.id=t.run_id
             JOIN runs n ON n.id=?3 AND n.project_id=r.project_id AND n.base_ref=r.base_ref
               AND n.pinned_base_commit IS r.pinned_base_commit AND n.pinned_repo_root IS r.pinned_repo_root
               AND n.id!=r.id AND n.objective=r.objective AND n.created_at=?6
             JOIN settings k ON k.key=?7 AND k.value_json=?8
             JOIN audit_log a ON a.operation_id=?9 AND a.result=k.value_json AND a.created_at=k.updated_at
             WHERE r.id=?1 AND t.id=?2 AND t.revision=?4 AND t.state='cancelled'
               AND t.agent_id='ACP · Gemini' AND r.lead_agent=t.agent_id AND r.coordinator_principal='desktop-human'
               AND r.state='settled' AND r.settled_at=?6 AND t.updated_at=?6
               AND t.failure_reason='PLAN_CANCELLED_UNAPPROVED' AND t.attempt_count=0
               AND t.active_dispatch_id IS NULL AND json_extract(t.spec_json,'$.cancelledBy')='desktop-human'
               AND json_type(t.spec_json,'$.planOnly')='false'
               AND json_type(t.spec_json,'$.approvedBy') IS NULL
               AND json_extract(t.spec_json,'$.geminiContext')=?5
               AND json_extract(t.spec_json,'$.objective')=n.objective
               AND json_extract(t.spec_json,'$.turnMode')='strict'
               AND json_extract(t.spec_json,'$.estimatedTurnNano')=?11
               AND a.policy=?10 AND a.actor='desktop:main' AND a.decision='confirmed'
               AND (SELECT count(*) FROM audit_log WHERE operation_id=?9)=1
               AND NOT EXISTS(SELECT 1 FROM tasks x WHERE x.run_id=r.id AND x.id!=t.id)
               AND NOT EXISTS(SELECT 1 FROM dispatches WHERE task_id=?2)
               AND NOT EXISTS(SELECT 1 FROM effects WHERE run_id=?1 OR task_id=?2)
               AND NOT EXISTS(SELECT 1 FROM settings WHERE key='model.plan.v1.'||?2))",
             params![self.run,self.task,next.run,revision,self.binding,self.cancelled_at,
                key(&self.task),evidence.to_string(),self.operation,super::super::POLICY,next.limit],
             |r|r.get(0)).map_err(|_|denied())?;
        if !valid {
            return Err(denied());
        }
        unused_limit(s, &self.run, &next.limit)
    }
}

pub(super) fn replace(
    s: &mut OrchestrationStore,
    owner: &OrchestrationService,
    pending: Pending,
    original: &Context,
    confirm: &Replacement,
) -> Result<(Arc<Context>, Value)> {
    if s.conn.is_autocommit()
        || !matches!(&original.payload, Payload::Pair { .. })
        || original.stop.is_cancelled()
        || original.expires <= now_ms()
    {
        return Err(denied());
    }
    let now = now_ms();
    let stop = owner.model_reviews.child()?;
    let (count, _) = s.approve_or_cancel_plan(
        &original.run,
        "desktop-human",
        "cancel",
        Some(&pending.project),
        Some(&pending.base),
        None,
        now,
    )?;
    if count != 1 {
        return Err(denied());
    }

    // Use only the checked question from the task. The caller cannot
    // change text, substitute a project or inherit an existing reservation.
    let (run, task) = draft(
        s,
        pending.project,
        pending.base,
        &pending.question,
        &confirm.limit_nano,
        now,
    )?;
    let operation = uuid::Uuid::new_v4().to_string();
    let binding = digest(
        json!([
            POLICY,
            s.generation(),
            owner.instance_id(),
            original.epoch,
            original.operation,
            original.binding,
            confirm.review,
            original.login,
            original.question_hash,
            original.expires,
            confirm.limit_nano,
            run,
            task,
            operation,
            now
        ])
        .to_string()
        .as_bytes(),
    );
    record(
        s,
        &task,
        &operation,
        &binding,
        original.expires,
        POLICY,
        now,
    )?;

    let proof = Withdrawal {
        run: original.run.clone(),
        task: original.task.clone(),
        revision: pending.revision,
        operation: original.operation.clone(),
        binding: original.binding.clone(),
        cancelled_at: now,
    };
    let fresh = Arc::new(Context {
        task: task.clone(),
        run: run.clone(),
        source_task: original.source_task.clone(),
        source_operation: original.source_operation.clone(),
        source_dispatch: original.source_dispatch.clone(),
        source_request: original.source_request.clone(),
        source_prompt_hash: original.source_prompt_hash.clone(),
        account: original.account.clone(),
        operation,
        binding,
        question_hash: original.question_hash.clone(),
        payload: Payload::Question(proof),
        limit: confirm.limit_nano.clone(),
        login: original.login.clone(),
        manifest: original.manifest.clone(),
        epoch: original.epoch,
        expires: original.expires,
        stop,
        timer: original.timer.clone(),
    });
    if s.gemini_contexts.contains_key(&task) {
        return Err(denied());
    }
    // Do not remove the original authorization until COMMIT succeeds.
    // A failed transaction can leave only an expired Weak for a new UUID.
    s.gemini_contexts
        .insert(task.clone(), Arc::downgrade(&fresh));
    s.append_event(
        Some(&run),
        &task,
        1,
        "model.gemini_question_only",
        &json!({"taskId":task,"previousTaskId":original.task,"operationId":fresh.operation}),
        now,
    )
    .map_err(|_| denied())?;
    let created = Pending::read(s, &run, &task)?;
    created.verify(s, &fresh, original.epoch)?;
    if original.stop.is_cancelled()
        || fresh.stop.is_cancelled()
        || now_ms() >= fresh.expires
        || created.question != pending.question
    {
        return Err(denied());
    }
    let receipt = json!({
        "status":"replaced","review":confirm.review,"expiresAtMs":fresh.expires,
        "nextRunId":run,"nextTaskId":task,"nextRevision":created.revision.to_string(),
        "limitNano":fresh.limit,"question":created.question,
        "previousCancelled":true,"requiresApproval":true,"sharesPair":false
    });
    Ok((fresh, receipt))
}
