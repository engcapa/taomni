use super::*;

// A refreshed owner can read the receipt or withdraw an unread result.
// A single-range request still cannot act on this operation.
pub(super) fn control(
    owner: &OrchestrationService,
    request: &Request,
    vault: u64,
    cancellation: Option<&str>,
) -> Result<Value> {
    let scope = request.purpose.scope();
    if !matches!(
        scope,
        Scope::WorkbookDifferences | Scope::WordTable | Scope::ArchiveMembers
    ) {
        return Err(denied());
    }
    let sub = &request.subscription_id;
    if let Some(id) = cancellation {
        let dispatch = request.dispatch_id.as_deref().ok_or_else(denied)?;
        let op = owner.worker_sessions.find(dispatch)?.ok_or_else(denied)?;
        let a = &op.approval.access;
        if !uuid(id)
            || op.id != id
            || a.scope != scope
            || a.vault != vault
            || a.generation != request.generation
            || a.task != request.task_id
            || a.dispatch != dispatch
        {
            return Err(denied());
        }
        let state = owner.commit_admitted(WORKBOOK, vault, |s| {
            owner.with_owner_subscription(sub, || {
                let state = if op.data.lock().map_err(|_| denied())?.is_some() {
                    "revoked"
                } else {
                    "cancelling"
                };
                op.cancel();
                op.transition(s, state)?;
                Ok(state)
            })
        })?;
        Ok(json!({"status":state,"operationId":id}))
    } else {
        let s = owner.store_guard()?;
        let exact:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t JOIN settings p ON p.key='worker.session.plan.v1.'||t.id
                WHERE t.id=?1 AND t.role='worker' AND t.parent_task_id IS NULL
                AND json_extract(p.value_json,'$.generation')=?2
                AND json_extract(p.value_json,'$.run')=t.run_id
                AND json_extract(p.value_json,'$.agent')=t.agent_id
                AND json_extract(p.value_json,'$.action')=?3)",
            rusqlite::params![request.task_id,request.generation,scope.action()],|r|r.get(0)).map_err(|_|denied())?;
        if !exact {
            return Err(denied());
        }
        Ok(
            json!({"status":"history","items":receipts::matching_history(&s,&request.task_id,[scope.action()])?}),
        )
    }
}
