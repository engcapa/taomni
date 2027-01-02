//! Durable state contains no target text, connection data, credentials,
//! column names or results. A restored database has no live authorizations.
use super::{
    ACTION, MYSQL, Operation, OrchestrationStore, REDIS_GET, REDIS_KEYS, Result, denied, now_ms,
};
use crate::orchestration::scheduler::{store_err, store_msg_err};
use rusqlite::params;
use serde_json::{Value, json};

#[path = "debug_history_evidence.rs"]
mod debug_history_evidence;
#[path = "language_history_evidence.rs"]
mod language_history_evidence;
#[path = "remote_history_phase.rs"]
mod remote_history_phase;
#[path = "storage_history_evidence.rs"]
mod storage_history_evidence;

pub(in crate::orchestration) fn recover(conn: &rusqlite::Connection, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE audit_log SET result=CASE WHEN result='ready' THEN 'revoked' ELSE 'interrupted' END
         WHERE policy IN ('worker.session.postgres.v1','worker.session.postgres.indexes.v1','worker.session.postgres.foreign-key.v1','worker.session.postgres.relation-stats.v1','worker.session.mysql.v1','worker.session.mariadb.columns.v1','worker.session.panweidb.columns.v1','worker.session.clickhouse.columns.v1','worker.session.starrocks.columns.v1','worker.session.trino.columns.v1','worker.session.presto.columns.v1','worker.session.sqlserver.columns.v1','worker.session.oracle.columns.v1','worker.session.hbase.flags.v1','worker.session.mysql.indexes.v1','worker.session.redis.keys.v1','worker.session.redis.flag.v1','worker.session.redis.counters.v1','worker.session.redis.hash-flags.v1','worker.session.redis.set-members.v1','worker.session.redis.public-scores.v1','worker.session.hbase.flag.v1','worker.workbook.cells.v1','worker.workbook.differences.v1','worker.word-table.cells.v1','worker.archive.members.v1','worker.directory.selected.v1','worker.workspace.include-graph.v1','worker.session.public-profile.v1','worker.session.public-profiles.v1','worker.session.public-directory.v1','worker.notes.read.v1','worker.notes.search.v1','worker.workspace.build.v1','worker.workspace.test.v1','worker.workspace.project.build.v1','worker.workspace.project.test.v1','worker.language.definition.v1','worker.language.references.v1','worker.language.header.definition.v1','worker.language.header.references.v1','worker.language.headers.definition.v1','worker.language.headers.references.v1','worker.language.headers.rename-preview.v1','worker.language.rename.v1','worker.debug.c-step.v1','worker.debug.c-steps.v1','worker.session.ssh.revision.v1','worker.session.ssh.tunnel.health.v1','worker.session.sftp.verify.v1','worker.session.sftp.release.v1','worker.session.sftp.public-text.v1','worker.session.object.size.v1','worker.session.object.verify.v1','worker.session.object.fields.v1','worker.session.object.paths.v1','worker.session.object.list.v1','worker.local.chat.v1','worker.browser.document.v1','worker.browser.link.v1') AND operation_id IN (
            SELECT operation_id FROM worker_session_receipts WHERE state IN ('reading','cancelling','ready'))", []
    ).map_err(|e|store_err("close interrupted session audit records",e))?;
    conn.execute(
        "UPDATE audit_log SET decision='interrupted'
         WHERE policy='mfa.authorize_authentication' AND decision='approved'
           AND operation_id IN (SELECT 'mfa.authorize_authentication.' || operation_id
             FROM worker_session_receipts WHERE action='terminal.run' AND state IN ('reading','cancelling'))", []
    ).map_err(|e|store_err("retire interrupted SSH authorizations",e))?;
    conn.execute(
        "UPDATE worker_session_receipts SET state=CASE WHEN state='ready' THEN 'revoked' ELSE 'interrupted' END,
            updated_at=?1 WHERE state IN ('reading','cancelling','ready')",
        [now]
    ).map_err(|e|store_err("retire interrupted independent sessions",e))?;
    Ok(())
}

impl Operation {
    pub(super) fn open(&self, s: &OrchestrationStore) -> Result<()> {
        let access = &self.approval.access;
        let now = now_ms();
        if self.expires <= now || self.approval.expires <= now {
            return Err(denied());
        }
        s.conn.execute(
            "INSERT INTO worker_session_receipts(operation_id,generation,task_id,dispatch_id,epoch,
                action,target_digest,state,started_at,updated_at,expires_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,'reading',?8,?8,?9)",
            params![self.id,access.generation,access.task,access.dispatch,access.epoch,access.scope.action(),
                self.approval.resource.digest(),now,self.expires]
        ).map_err(|_|denied())?;
        self.approval.resource.opened(s, &self.id, now)?;
        s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main',?3,'confirmed','reading',?2)",
                params![self.id, now, self.approval.receipt_policy()],
            )
            .map_err(|e| store_err("audit independent session", e))?;
        self.opened_mysql(self.event(s, "reading", now)?)?;
        Ok(())
    }

    pub(super) fn event(&self, s: &OrchestrationStore, state: &str, now: i64) -> Result<u64> {
        let access = &self.approval.access;
        let mut event = json!({"operationId":self.id,"state":state,"action":access.scope.action()});
        if let Some(view) = self.approval.resource.header_view() {
            event["view"] = json!(view);
        }
        s.append_event(
            Some(&access.run),
            &access.dispatch,
            access.epoch,
            "domain.session.operation",
            &event,
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }

    pub(super) fn transition(&self, s: &OrchestrationStore, next: &str) -> Result<u64> {
        let now = now_ms();
        let access = &self.approval.access;
        let classified = matches!(next, "permissions" | "route");
        let state = if classified { "failed" } else { next };
        let changed = s
            .conn
            .execute(
                "UPDATE worker_session_receipts SET state=?1,updated_at=?2
             WHERE operation_id=?3 AND generation=?4 AND task_id=?5 AND dispatch_id=?6 AND epoch=?7
                AND action=?8 AND target_digest=?9 AND state IN ('reading','cancelling','ready')
                AND (?1 NOT IN ('consumed','ready') OR expires_at>?2)",
                params![
                    state,
                    now,
                    self.id,
                    access.generation,
                    access.task,
                    access.dispatch,
                    access.epoch,
                    access.scope.action(),
                    self.approval.resource.digest()
                ],
            )
            .map_err(|_| denied())?;
        if changed != 1 {
            return Err(denied());
        }
        if access.scope == super::Scope::SshRevision && !matches!(state, "ready" | "consumed") {
            s.conn
                .execute(
                    "UPDATE audit_log SET decision='interrupted'
                 WHERE operation_id='mfa.authorize_authentication.' || ?1 AND actor='desktop:main'
                   AND policy='mfa.authorize_authentication' AND decision='approved'",
                    [&self.id],
                )
                .map_err(|e| store_err("retire interrupted SSH authorization", e))?;
        }
        if classified {
            s.conn
                .execute(
                    "INSERT INTO worker_session_failures(operation_id,reason) VALUES(?1,?2)",
                    params![self.id, next],
                )
                .map_err(|e| store_err("record restricted database failure", e))?;
        }
        s.conn
            .execute(
                "UPDATE audit_log SET result=?1 WHERE operation_id=?2 AND policy=?3",
                params![next, self.id, self.approval.receipt_policy()],
            )
            .map_err(|e| store_err("record independent session outcome", e))?;
        self.event(s, next, now)
    }
}

pub(super) fn history(s: &OrchestrationStore, task: &str) -> Result<Vec<Value>> {
    matching_history(
        s,
        task,
        [
            ACTION,
            super::PG_INDEXES,
            super::PG_FOREIGN_KEY,
            super::PG_STATS,
            MYSQL,
            super::MYSQL_INDEXES,
            super::MARIADB,
            super::PANWEI,
            super::CLICKHOUSE,
            super::STARROCKS,
            super::TRINO,
            super::PRESTO,
            super::SQLSERVER,
            super::ORACLE,
            super::HBASE_FLAGS,
            REDIS_GET,
            REDIS_KEYS,
            super::REDIS_COUNTERS,
            super::REDIS_HASH_FLAGS,
            super::REDIS_SET_MEMBERS,
            super::REDIS_PUBLIC_SCORES,
            super::HBASE_GET,
        ],
    )
}
pub(super) fn storage_history(s: &OrchestrationStore, task: &str) -> Result<Vec<Value>> {
    matching_history(
        s,
        task,
        [
            super::OBJECT_SIZE,
            super::OBJECT_VERIFY,
            super::OBJECT_FIELDS,
            super::OBJECT_PATHS,
            super::OBJECT_LIST,
        ],
    )
}
pub(super) fn web_history(s: &OrchestrationStore, task: &str) -> Result<Vec<Value>> {
    matching_history(s, task, [super::SNAPSHOT, super::FOLLOW])
}
pub(super) fn chat_history(s: &OrchestrationStore, task: &str) -> Result<Vec<Value>> {
    matching_history(s, task, [super::CHAT])
}
pub(super) fn notes_history(s: &OrchestrationStore, task: &str) -> Result<Vec<Value>> {
    matching_history(s, task, [super::NOTE_READ, super::NOTE_SEARCH])
}
pub(super) fn remote_history(s: &OrchestrationStore, task: &str) -> Result<Vec<Value>> {
    matching_history(
        s,
        task,
        [
            super::REVISION,
            super::SSH_TREE,
            super::TUNNEL_HEALTH,
            super::SFTP_VERIFY,
            super::SFTP_RELEASE,
            super::SFTP_TEXT,
        ],
    )
}
pub(super) fn matching_history<const N: usize>(
    s: &OrchestrationStore,
    task: &str,
    actions: [&str; N],
) -> Result<Vec<Value>> {
    let mut stmt = s
        .conn
        .prepare(
            "SELECT r.operation_id,r.dispatch_id,CASE
                WHEN r.state='failed' THEN COALESCE(f.reason,'failed') ELSE r.state END,
                r.started_at,r.updated_at,r.expires_at,r.action
         FROM worker_session_receipts r LEFT JOIN worker_session_failures f ON f.operation_id=r.operation_id
         WHERE generation=?1 AND task_id=?2 AND action IN (SELECT value FROM json_each(?3))
         ORDER BY updated_at DESC,r.rowid DESC LIMIT 20",
        )
        .map_err(|_| denied())?;
    let rows = stmt
        .query_map(
            params![s.generation(), task, json!(actions.as_slice()).to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, String>(6)?,
                ))
            },
        )
        .map_err(|_| denied())?;
    let mut output = Vec::new();
    // Keep the page statement active during the additional bounded receipt
    // checks, so the evidence comes from the same SQLite read snapshot.
    for row in rows {
        let (id, dispatch, mut state, started, updated, expires, action) =
            row.map_err(|_| denied())?;
        if state == "reading" && matches!(action.as_str(), super::REVISION | super::SFTP_TEXT) {
            state =
                remote_history_phase::reading_phase(s, &id, &action, started, updated, expires)?;
        } else if matches!(state.as_str(), "reading" | "cancelling" | "ready")
            && let Some(scope) = storage_history_evidence::scope(&action)
        {
            storage_history_evidence::verify(s, &id, scope, &state, started, updated, expires)?;
        } else if action == super::workspace::DEBUG
            && matches!(state.as_str(), "reading" | "cancelling" | "ready")
        {
            debug_history_evidence::verify(s, &id, &state, started, updated, expires)?;
        }
        output.push(json!({
            "operationId":id,"dispatchId":dispatch,"state":state,
            "startedAtMs":started,"updatedAtMs":updated,"expiresAtMs":expires
        }));
    }
    Ok(output)
}

pub(super) fn jobs(s: &OrchestrationStore, task: &str) -> Result<Vec<Value>> {
    let mut stmt = s
        .conn
        .prepare(
            "SELECT r.operation_id,r.dispatch_id,r.state,r.started_at,r.updated_at,r.expires_at,
            r.action,j.recipe,j.exit_code,r.epoch,
            EXISTS(SELECT 1 FROM audit_log a WHERE a.operation_id=r.operation_id
                AND a.actor='desktop:main' AND a.decision='confirmed' AND a.created_at=r.started_at
                AND ((r.action='lsp.definition' AND a.policy='worker.language.header.definition.v1')
                  OR (r.action='lsp.references' AND a.policy='worker.language.header.references.v1'))),
            EXISTS(SELECT 1 FROM audit_log h WHERE h.operation_id=r.operation_id
                AND h.actor='desktop:main' AND h.decision='confirmed' AND h.created_at=r.started_at
                AND ((r.action='lsp.definition' AND h.policy='worker.language.headers.definition.v1')
                  OR (r.action='lsp.references' AND h.policy='worker.language.headers.references.v1'))),
            EXISTS(SELECT 1 FROM audit_log p WHERE p.operation_id=r.operation_id
                AND p.actor='desktop:main' AND p.decision='confirmed' AND p.created_at=r.started_at
                AND r.action='lsp.rename' AND p.policy='worker.language.headers.rename-preview.v1')
         FROM worker_session_receipts r LEFT JOIN workspace_jobs j USING(operation_id)
         WHERE r.generation=?1 AND r.task_id=?2 AND r.action IN ('workspace.build','workspace.test','workspace.build_project','workspace.test_project','lsp.definition','lsp.references','lsp.rename')
           AND (j.operation_id IS NOT NULL OR (r.state IN ('reading','cancelling','ready')
                  AND r.action IN ('lsp.definition','lsp.references','lsp.rename')))
         ORDER BY r.updated_at DESC,r.rowid DESC LIMIT 20",
        )
        .map_err(|_| denied())?;
    let mut rows = stmt
        .query(params![s.generation(), task])
        .map_err(|_| denied())?;
    let mut output = Vec::new();
    // A missing job must not hide a selected nonterminal language receipt.
    // Keep this statement open through the bounded evidence reads.
    while let Some(row) = rows.next().map_err(|_| denied())? {
        let id: String = row.get(0).map_err(|_| denied())?;
        let dispatch: String = row.get(1).map_err(|_| denied())?;
        let state: String = row.get(2).map_err(|_| denied())?;
        let started: i64 = row.get(3).map_err(|_| denied())?;
        let updated: i64 = row.get(4).map_err(|_| denied())?;
        let expires: i64 = row.get(5).map_err(|_| denied())?;
        let action: String = row.get(6).map_err(|_| denied())?;
        let recipe: String = row.get(7).map_err(|_| denied())?;
        let exit: Option<u8> = row.get(8).map_err(|_| denied())?;
        let view = if matches!(state.as_str(), "reading" | "cancelling" | "ready")
            && let Some(scope) = language_history_evidence::scope(&action)
        {
            language_history_evidence::Witness {
                operation: &id,
                task,
                dispatch: &dispatch,
                epoch: row.get(9).map_err(|_| denied())?,
                scope,
                state: &state,
                started,
                updated,
                expires,
                recipe: &recipe,
                exit,
            }
            .verify(s)?
        } else {
            // Retain terminal and unrelated workspace history exactly as
            // before; historical recovery has no new receipt requirement.
            match (
                row.get::<_, bool>(10),
                row.get::<_, bool>(11),
                row.get::<_, bool>(12),
            ) {
                (Ok(true), Ok(false), Ok(false)) => Some("publicHeader"),
                (Ok(false), Ok(true), Ok(false)) => Some("publicHeaders"),
                (Ok(false), Ok(false), Ok(true)) => Some("publicRename"),
                (Ok(false), Ok(false), Ok(false)) => None,
                _ => return Err(denied()),
            }
        };
        let mut result = json!({"operationId":id,"dispatchId":dispatch,"state":state,
            "startedAtMs":started,"updatedAtMs":updated,"expiresAtMs":expires,
            "action":action,"recipe":recipe,"exitCode":exit});
        if let Some(view) = view {
            result["view"] = json!(view);
        }
        output.push(result);
    }
    Ok(output)
}
