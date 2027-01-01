//! Keep only the current worker's authority and a receipt reference.
//! No connection, credentials, table names, database rows or diagnostics
//! survive the operation. Losing this memory disables diagnostic handoff.
use super::*;
use crate::orchestration::contract::{AuthenticatedPrincipal, OrchestrationRequest};
use rusqlite::params;

// Keep this list separate from the broader database action catalogue.
// Neither index metadata nor a compatible server inherits a column check.
fn category(scope: Scope, reason: &str) -> Option<&'static str> {
    match (scope, reason) {
        (Scope::PostgresColumns, "permissions") => Some("postgresPermissions"),
        (Scope::PostgresColumns, "route") => Some("postgresRoute"),
        (Scope::MysqlColumns, "permissions") => Some("mysqlPermissions"),
        (Scope::MysqlColumns, "route") => Some("mysqlRoute"),
        (Scope::MariaColumns, "permissions") => Some("mariadbPermissions"),
        (Scope::MariaColumns, "route") => Some("mariadbRoute"),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct Recent {
    failures: Mutex<HashMap<String, Witness>>,
}

#[derive(Clone)]
struct Witness {
    subscriber: Option<String>,
    access: Access,
    operation: String,
    digest: String,
    reason: &'static str,
    started: i64,
    ended: i64,
    expires: i64,
}

/// Only the owner sees the exact operation and timestamps. The recipient
/// receives one fixed code. This object never crosses the IPC boundary.
#[derive(Clone)]
pub(in crate::orchestration) struct Evidence {
    // Only for the live dispatch guard. Do not add to the preview or proof.
    pub(in crate::orchestration) subscriber: Option<String>,
    pub(in crate::orchestration) task: String,
    pub(in crate::orchestration) run: String,
    pub(in crate::orchestration) revision: i64,
    pub(in crate::orchestration) code: &'static str,
    pub(in crate::orchestration) expires: i64,
    pub(in crate::orchestration) source: Value,
}

impl Operation {
    pub(super) fn finish_receipt(
        &self,
        owner: &OrchestrationService,
        state: &str,
        cancelled: bool,
    ) -> Result<()> {
        let reason = match state {
            "route" => "route",
            "permissions" => "permissions",
            _ => return owner.commit(|store| self.transition(store, state).map(|_| ())),
        };
        let access = &self.approval.access;
        if cancelled || category(access.scope, reason).is_none() {
            return owner.commit(|store| self.transition(store, state).map(|_| ()));
        }
        owner.commit_then(
            |store| {
                // Preserve the terminal receipt regardless of whether this
                // classified failure is eligible for a later human review.
                let start = store
                    .conn
                    .query_row(
                        "SELECT started_at FROM worker_session_receipts
                     WHERE operation_id=?1 AND state='reading'",
                        [&self.id],
                        |row| row.get::<_, i64>(0),
                    )
                    .ok();
                self.transition(store, state)?;
                Ok(start.and_then(|started| {
                    let now = now_ms();
                    if now >= self.expires
                        || now < started
                        || self.approval.verify(owner, store).is_err()
                    {
                        return None;
                    }
                    let ended = store
                        .conn
                        .query_row(
                            "SELECT updated_at FROM worker_session_receipts
                         WHERE operation_id=?1 AND state='failed'",
                            [&self.id],
                            |row| row.get::<_, i64>(0),
                        )
                        .ok()?;
                    // The MariaDB picker binds an individually confirmed
                    // selection to one main subscription. A later handoff
                    // cannot borrow it from a replacement subscription.
                    let subscriber = if access.scope == Scope::MariaColumns {
                        let grant = self.approval.remote().ok()?.selection_grant.as_ref()?;
                        if !grant.belongs_to(access.scope, &self.id) {
                            return None;
                        }
                        owner
                            .with_owner_subscription(grant.subscriber(), || Ok(()))
                            .ok()?;
                        Some(grant.subscriber().to_owned())
                    } else {
                        None
                    };
                    Some(Witness {
                        subscriber,
                        access: access.clone(),
                        operation: self.id.clone(),
                        digest: self.approval.resource.digest(),
                        reason,
                        started,
                        ended,
                        expires: self.expires,
                    })
                }))
            },
            |witness| {
                if let Some(witness) = witness {
                    owner.worker_sessions.diagnosis.remember(witness);
                }
                Ok(())
            },
        )
    }
}

impl Recent {
    fn remember(&self, value: Witness) {
        let Ok(mut entries) = self.failures.lock() else {
            return;
        };
        let now = now_ms();
        entries.retain(|_, prior| prior.expires > now);
        if value.expires > now
            && (entries.len() < MAX_PARALLEL || entries.contains_key(&value.access.task))
        {
            entries.insert(value.access.task.clone(), value);
        }
    }

    pub(super) fn clear(&self) {
        if let Ok(mut entries) = self.failures.lock() {
            entries.clear();
        }
    }

    fn get(&self, task: &str) -> Option<Witness> {
        let mut entries = self.failures.lock().ok()?;
        let now = now_ms();
        entries.retain(|_, prior| prior.expires > now);
        entries.get(task).cloned()
    }
}

impl Witness {
    fn current(
        &self,
        owner: &OrchestrationService,
        store: &OrchestrationStore,
    ) -> Option<Evidence> {
        let access = &self.access;
        let code = category(access.scope, self.reason)?;
        access.verify(owner, store).ok()?;
        let now = now_ms();
        if self.started <= 0
            || self.ended < self.started
            || now < self.ended
            || now >= self.expires
            || self.expires > access.deadline
        {
            return None;
        }
        // Both directions matter. A second approval, a newer request of
        // any outcome or a missing failure classification retires this one.
        let valid = store
            .conn
            .query_row(
                "SELECT EXISTS(
                SELECT 1 FROM worker_session_receipts r
                JOIN worker_session_failures f ON f.operation_id=r.operation_id
                JOIN audit_log a ON a.operation_id=r.operation_id
                WHERE r.operation_id=?1 AND r.task_id=?2 AND r.generation=?3
                    AND r.dispatch_id=?4 AND r.epoch=?5 AND r.target_digest=?6
                    AND r.state='failed' AND r.action=?7 AND f.reason=?8
                    AND r.started_at=?9 AND r.updated_at=?10 AND r.expires_at=?11
                    AND a.created_at=r.started_at AND a.actor='desktop:main'
                    AND a.policy=?12 AND a.decision='confirmed' AND a.result=f.reason
                    AND (SELECT COUNT(*) FROM audit_log WHERE operation_id=?1)=1
                    AND NOT EXISTS(SELECT 1 FROM worker_session_receipts n
                        WHERE n.task_id=r.task_id AND n.generation=r.generation
                            AND n.rowid>r.rowid)
            )",
                params![
                    self.operation,
                    access.task,
                    access.generation,
                    access.dispatch,
                    access.epoch,
                    self.digest,
                    access.scope.action(),
                    self.reason,
                    self.started,
                    self.ended,
                    self.expires,
                    access.scope.policy()
                ],
                |row| row.get::<_, bool>(0),
            )
            .ok()?;
        if !valid {
            return None;
        }
        Some(Evidence {
            subscriber: self.subscriber.clone(),
            task: access.task.clone(),
            run: access.run.clone(),
            revision: access.revision,
            code,
            expires: self.expires,
            source: json!({"operationId":self.operation,"dispatchId":access.dispatch,
                "startedAtMs":self.started,"finishedAtMs":self.ended}),
        })
    }
}

/// Called under the service's writer after admission. Confirmation always
/// follows the stored source. A caller cannot nominate an operation ID.
pub(in crate::orchestration) fn lookup(
    owner: &OrchestrationService,
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    request: &OrchestrationRequest,
) -> Option<Evidence> {
    if !matches!(
        request.command.as_str(),
        "handoff.prepare" | "handoff.confirm"
    ) || actor != &AuthenticatedPrincipal::desktop_human("main", actor.authenticated_at_ms)
    {
        return None;
    }
    let source = if request.command == "handoff.prepare" {
        if !request.params["fields"].as_array()?.iter().any(|field| {
            field == "readIssue" || field == "mysqlReadIssue" || field == "mariadbReadIssue"
        }) {
            return None;
        }
        request.params["sourceTaskId"].as_str()?.to_owned()
    } else {
        store.conn.query_row(
            "SELECT source_task_id FROM handoffs WHERE id=?1 AND delivery_state='awaiting_confirmation'
             AND json_type(allowed_item_ids_json,'$.review.sourceRead')='object'",
            [request.params["handoffId"].as_str()?], |row|row.get::<_,String>(0),
        ).ok()?
    };
    owner
        .worker_sessions
        .diagnosis
        .get(&source)?
        .current(owner, store)
}
