//! Manual, two-step expiry for archived runs. Never traverse paths supplied
//! by a task, remove a backup, or infer that an unverified process has exited.
use super::{
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest},
    dispatch_cmd::parse_params,
    scheduler::{store_err, store_msg_err},
    store::OrchestrationStore,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[cfg(target_os = "linux")]
#[path = "retention_history.rs"]
mod history;
#[cfg(target_os = "linux")]
pub(super) use history::{finish, index_archived};

#[path = "retention_restore.rs"]
pub(crate) mod restore;

type Result<T> = std::result::Result<T, OrchestrationError>;
const DAY: i64 = 86_400_000;
const POLICY: &str = "retention.policy.v1";
const PENDING: &str = "retention.preview.v1";
const MAX_BATCH: usize = 100;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.retentionReviewRequired",
    )
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Policy {
    audit_days: i64,
    usage_days: i64,
    content_days: i64,
}

impl Policy {
    fn validate(&self) -> Result<()> {
        if !(90..=3650).contains(&self.audit_days)
            || !(92..=3650).contains(&self.usage_days)
            || !(30..=3650).contains(&self.content_days)
        {
            return Err(denied());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    run_id: String,
    generation: String,
    mode: String,
    preview_id: Option<String>,
    confirm: Option<bool>,
    policy: Option<Policy>,
}

#[derive(Debug, Serialize, PartialEq, Eq, Copy, Clone)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Message,
    Audit,
    Usage,
    Snapshot,
    #[cfg(target_os = "linux")]
    History,
}

#[derive(Serialize)]
struct Row {
    kind: Kind,
    id: String,
    fingerprint: String,
}

#[derive(Default, Serialize)]
struct HistoryPage {
    after: String,
    next: Option<String>,
    unverified: usize,
}

#[derive(Serialize)]
struct Manifest {
    run: String,
    archived: i64,
    policy: Policy,
    rows: Vec<Row>,
    more: bool,
    history: HistoryPage,
    worktrees: Vec<(String, Option<String>)>,
    protected_snapshots: i64,
    protected_usage: i64,
}

impl Manifest {
    fn digest(&self) -> Result<String> {
        let bytes = serde_json::to_vec(self).map_err(|_| denied())?;
        Ok(hex::encode(Sha256::digest(bytes)))
    }
    fn projection(&self, id: &str, expires: i64) -> Value {
        let items: Vec<Value> = self
            .rows
            .iter()
            .map(|row| {
                // Record keys can include provider identifiers. An opaque digest
                // identifies the exact row without copying bodies or account labels.
                json!({"kind":row.kind,"id":hex::encode(Sha256::digest(row.id.as_bytes()))})
            })
            .collect();
        json!({"runId":self.run,"policy":self.policy,"items":items,"more":self.more,
            "previewId":id,"expiresAtMs":expires,"protectedWorktrees":self.worktrees.iter()
            .map(|(id,git)|json!({"id":id,"artifactRef":git})).collect::<Vec<_>>(),
            "protectedSnapshots":self.protected_snapshots,"protectedUsage":self.protected_usage,
            "unverifiedHistory":self.history.unverified,
            "backupsChanged":false,"index":"transient"})
    }
}

const MESSAGE_ROWS: &str = "SELECT m.id,m.payload_ref FROM messages m WHERE m.run_id=?1 AND m.created_at<=?2
              AND m.message_type NOT IN ('handoff.summary','plan.review') AND m.payload_ref!=''
              AND NOT EXISTS(SELECT 1 FROM messages replies WHERE replies.reply_to=m.id)
              AND NOT EXISTS(SELECT 1 FROM questions q WHERE q.answer_message_id=m.id)
              AND NOT EXISTS(SELECT 1 FROM deliveries d WHERE d.message_id=m.id AND d.acked_at IS NULL)
              AND NOT EXISTS(SELECT 1 FROM handoffs h WHERE EXISTS(
                SELECT 1 FROM json_tree(h.allowed_item_ids_json) j WHERE j.atom=m.id OR j.key=m.id))
              ORDER BY m.id LIMIT 101";

const AUDIT_ROWS: &str = "SELECT CAST(a.id AS TEXT),json_array(a.operation_id,a.actor,a.policy,a.decision,a.result,a.created_at)
              FROM audit_log a JOIN effects e ON e.operation_id=a.operation_id
              WHERE e.run_id=?1 AND e.state IN ('confirmed','failed') AND max(e.updated_at,a.created_at)<=?2
              ORDER BY a.id LIMIT 101";

const USAGE_ROWS: &str = "SELECT u.record_key,json_array(u.updated_at_ms,u.observed_at_ms,u.reported_cost_nano,u.estimated_cost_nano,
                u.input_tokens,u.output_tokens,u.cache_read_tokens,u.cache_write_5m_tokens,u.cache_write_1h_tokens,u.reasoning_tokens,u.cache_write_basis,
                u.messages_tier,u.messages_speed,u.messages_thinking_at)
              FROM usage_records u JOIN dispatches d ON d.id=u.dispatch_id JOIN tasks t ON t.id=d.task_id
              WHERE t.run_id=?1 AND max(u.observed_at_ms,u.updated_at_ms)<=?2 AND u.usage_quality='confirmed'
              AND u.source_kind!='realtime_provisional' AND u.reported_cost_nano IS NOT NULL
              AND NOT EXISTS(SELECT 1 FROM budget_reservations b WHERE b.dispatch_id=d.id)
              AND NOT EXISTS(SELECT 1 FROM billing_identities bi WHERE bi.dispatch_id=d.id)
              ORDER BY u.record_key LIMIT 101";

const SNAPSHOT_ROWS: &str = "SELECT r.snapshot_id,json_array(r.diff_lines_json,r.revision,r.file_path,r.viewed_blob,r.reviewed_blob)
              FROM review_snapshots r JOIN tasks t ON t.id=r.task_id
              WHERE t.run_id=?1 AND r.created_at<=?2
              AND EXISTS(SELECT 1 FROM review_snapshots newer WHERE newer.task_id=r.task_id
                  AND newer.file_path=r.file_path AND newer.revision>r.revision)
              AND NOT EXISTS(SELECT 1 FROM reviews v WHERE v.snapshot_id=r.snapshot_id)
              AND NOT EXISTS(SELECT 1 FROM worktree_artifacts a WHERE a.snapshot_id=r.snapshot_id OR a.task_id=t.id)
              AND NOT EXISTS(SELECT 1 FROM effects e WHERE e.task_id=t.id
                  OR instr(e.target_ref,r.snapshot_id)>0 OR instr(e.evidence_ref,r.snapshot_id)>0
                  OR instr(e.external_ref,r.snapshot_id)>0)
              AND NOT EXISTS(SELECT 1 FROM handoffs h WHERE h.source_task_id=t.id OR EXISTS(
                  SELECT 1 FROM json_tree(h.allowed_item_ids_json) j
                  WHERE j.atom=r.snapshot_id OR j.key=r.snapshot_id))
              AND NOT EXISTS(SELECT 1 FROM tasks x,json_tree(x.spec_json) j WHERE j.atom=r.snapshot_id OR j.key=r.snapshot_id)
              AND NOT EXISTS(SELECT 1 FROM dispatches d,json_tree(d.evidence_refs_json) j
                  WHERE j.atom=r.snapshot_id OR j.key=r.snapshot_id)
              AND NOT EXISTS(SELECT 1 FROM messages m WHERE instr(m.payload_ref,r.snapshot_id)>0)
              AND NOT EXISTS(SELECT 1 FROM approvals a WHERE instr(a.preview_json,r.snapshot_id)>0
                  OR instr(a.canonical_args_json,r.snapshot_id)>0 OR instr(a.action_binding_json,r.snapshot_id)>0)
              AND NOT EXISTS(SELECT 1 FROM idempotency_keys i WHERE instr(i.receipt_json,r.snapshot_id)>0)
              ORDER BY r.snapshot_id LIMIT 101";

impl OrchestrationStore {
    fn retention_setting(&self, name: &str) -> Result<Option<Value>> {
        let row: Option<String> = self
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key=?1",
                [name],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("read retention settings", e))?;
        row.map(|raw| serde_json::from_str(&raw).map_err(|_| denied()))
            .transpose()
    }
    fn save_retention_setting(&self, name: &str, value: &Value, now: i64) -> Result<()> {
        self.conn.execute("INSERT INTO settings(key,value_json,updated_at)VALUES(?1,?2,?3)
            ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=MAX(excluded.updated_at,settings.updated_at+1)",
            params![name,value.to_string(),now]).map_err(|e|store_err("save retention settings",e))?;
        Ok(())
    }
    fn retention_manifest(
        &self,
        run: &str,
        owner: &str,
        now: i64,
        policy: Policy,
        after: &str,
    ) -> Result<Manifest> {
        policy.validate()?;
        let archived = checked_archive(&self.conn, run, owner, now)?.ok_or_else(denied)?;
        let mut rows = Vec::new();
        let content = now - policy.content_days * DAY;
        let mut more = false;
        let queries = [
            (Kind::Message, content, MESSAGE_ROWS),
            (Kind::Audit, now - policy.audit_days * DAY, AUDIT_ROWS),
            (Kind::Usage, now - policy.usage_days * DAY, USAGE_ROWS),
            (Kind::Snapshot, content, SNAPSHOT_ROWS),
        ];
        for (kind, boundary, sql) in queries {
            if matches!(kind, Kind::Message | Kind::Snapshot) && archived > boundary {
                continue;
            }
            let mut stmt = self
                .conn
                .prepare(sql)
                .map_err(|e| store_err("prepare retention batch", e))?;
            let entries = stmt
                .query_map(params![run, boundary], |r| {
                    let id: String = r.get(0)?;
                    let bytes = r.get_ref(1)?.as_bytes()?;
                    Ok((id, hex::encode(Sha256::digest(bytes))))
                })
                .map_err(|e| store_err("read retention batch", e))?;
            for entry in entries {
                let (id, fingerprint) =
                    entry.map_err(|e| store_err("decode retention batch", e))?;
                if rows.len() >= MAX_BATCH {
                    more = true;
                    break;
                }
                rows.push(Row {
                    kind,
                    id,
                    fingerprint,
                });
            }
            if more {
                break;
            }
        }
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut history = HistoryPage {
            after: after.into(),
            ..Default::default()
        };
        #[cfg(target_os = "linux")]
        if !more && archived <= content {
            history::review(
                self,
                run,
                now - policy.usage_days.max(policy.content_days) * DAY,
                &mut rows,
                &mut more,
                &mut history,
            )?;
        }
        let worktrees:Vec<(String,Option<String>)>=self.conn.prepare(
            "SELECT w.id,a.artifact_ref FROM worktrees w LEFT JOIN worktree_artifacts a ON w.id=a.worktree_id
             WHERE w.run_id=?1 ORDER BY w.id LIMIT 101").and_then(|mut q|
            q.query_map([run],|r|Ok((r.get(0)?,r.get(1)?)))?.collect::<rusqlite::Result<_>>())
            .map_err(|e|store_err("list protected worktrees",e))?;
        if worktrees.len() > MAX_BATCH {
            return Err(denied());
        }
        let count = |sql: &str| {
            self.conn
                .query_row(sql, [run], |r| r.get::<_, i64>(0))
                .map_err(|e| store_err("count retained rows", e))
        };
        let protected_snapshots = count(
            "SELECT COUNT(*) FROM review_snapshots s JOIN tasks t ON t.id=s.task_id WHERE t.run_id=?1",
        )? - rows.iter().filter(|r| r.kind == Kind::Snapshot).count()
            as i64;
        let protected_usage = count(
            "SELECT COUNT(*) FROM usage_records u JOIN dispatches d ON d.id=u.dispatch_id JOIN tasks t ON t.id=d.task_id WHERE t.run_id=?1",
        )? - rows.iter().filter(|r| r.kind == Kind::Usage).count() as i64;
        Ok(Manifest {
            run: run.into(),
            archived,
            policy,
            rows,
            more,
            history,
            worktrees,
            protected_snapshots,
            protected_usage,
        })
    }
}

/// The local owner may review a private copy only after all run effects
/// have settled. Share the archive gates and the content policy with the
/// normal retention command, without pooling their destructive approvals.
pub(super) fn document_window(
    store: &OrchestrationStore,
    run: &str,
    now: i64,
) -> Result<(i64, i64, Option<i64>)> {
    let archived = checked_archive(&store.conn, run, "desktop-human", now)?.ok_or_else(denied)?;
    let days = if let Some(raw) = store.retention_setting(POLICY)? {
        let policy: Policy = parse_params(&raw)?;
        policy.validate()?;
        policy.content_days
    } else {
        30
    };
    let revision = store
        .conn
        .query_row(
            "SELECT updated_at FROM settings WHERE key=?1",
            [POLICY],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| denied())?;
    Ok((archived, days, revision))
}

fn checked_archive(
    conn: &rusqlite::Connection,
    run: &str,
    owner: &str,
    now: i64,
) -> Result<Option<i64>> {
    let archived: Option<i64> = conn.query_row(
            "SELECT MAX(e.created_at) FROM runs r JOIN events e ON e.run_id=r.id
             WHERE r.id=?1 AND r.coordinator_principal=?2 AND r.state='archived' AND e.event_type='run.archived'",
            params![run,owner],|r|r.get(0)).map_err(|e|store_err("verify archived owner",e))?;
    let Some(archived) = archived.filter(|t| *t >= 0 && *t <= now) else {
        return Ok(None);
    };
    let unsafe_state: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM worktrees WHERE run_id=?1 AND quarantined!=0)
             OR EXISTS(SELECT 1 FROM worktrees w JOIN settings s ON s.key='worktree.cleanup.v1.'||w.id
                WHERE w.run_id=?1 AND json_extract(s.value_json,'$.state') IS NOT 'removed')
             OR EXISTS(SELECT 1 FROM effects WHERE run_id=?1 AND state NOT IN ('confirmed','failed'))
             OR EXISTS(SELECT 1 FROM tasks WHERE run_id=?1 AND state NOT IN ('completed','failed','cancelled','circuit_broken'))
             OR EXISTS(SELECT 1 FROM tasks t JOIN dispatches d ON d.task_id=t.id WHERE t.run_id=?1 AND
               (d.state!='settled' OR d.settled_at IS NULL OR d.slot_held!=0 OR EXISTS(SELECT 1 FROM budget_reservations b
                WHERE b.dispatch_id=d.id AND b.state NOT IN ('settled','released'))))
             OR EXISTS(SELECT 1 FROM pr_watches WHERE run_id=?1 AND terminated=0)
             OR EXISTS(SELECT 1 FROM handoffs h JOIN tasks t ON t.id=h.source_task_id
                WHERE t.run_id=?1 AND h.delivery_state='pending')",
            [run],|r|r.get(0)).map_err(|e|store_err("check retention dependencies",e))?;
    if unsafe_state {
        return Ok(None);
    }
    Ok(Some(archived))
}

fn scrub_delivery_receipts(conn: &rusqlite::Connection, message: &str) -> Result<()> {
    // Bodies may also exist in prior mail.check replay receipts. Keep
    // the original delivery IDs, attempts and unrelated messages intact.
    let mut stmt=conn.prepare(
            "SELECT rowid,receipt_json FROM idempotency_keys i WHERE command='mail.check'
             AND receipt_json IS NOT NULL AND EXISTS(SELECT 1 FROM json_each(i.receipt_json,'$.deliveries') j
             WHERE json_extract(j.value,'$.messageId')=?1) LIMIT 1001"
        ).map_err(|e|store_err("prepare delivery redaction",e))?;
    let receipts = stmt
        .query_map([message], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })
        .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
        .map_err(|e| store_err("find prior delivery receipts", e))?;
    if receipts.len() > 1000 {
        return Err(denied());
    }
    drop(stmt);
    for (rowid, raw) in receipts {
        let mut data: Value = serde_json::from_str(&raw).map_err(|_| denied())?;
        for item in data["deliveries"].as_array_mut().ok_or_else(denied)? {
            if item["messageId"] == message {
                item["payload"] = json!("");
                item["expired"] = json!(true);
            }
        }
        conn.execute(
            "UPDATE idempotency_keys SET receipt_json=?2 WHERE rowid=?1",
            params![rowid, data.to_string()],
        )
        .map_err(|e| store_err("expire prior mail body", e))?;
    }
    Ok(())
}

fn expire_rows(conn: &rusqlite::Connection, rows: &[Row]) -> Result<()> {
    for item in rows {
        let sql = match item.kind {
            #[cfg(target_os = "linux")]
            Kind::History => return Err(denied()),
            Kind::Audit => "DELETE FROM audit_log WHERE id=?1",
            Kind::Usage => "DELETE FROM usage_records WHERE record_key=?1",
            Kind::Snapshot => "DELETE FROM review_snapshots WHERE snapshot_id=?1",
            Kind::Message => {
                scrub_delivery_receipts(conn, &item.id)?;
                "UPDATE messages SET payload_ref='' WHERE id=?1"
            }
        };
        if conn
            .execute(sql, [&item.id])
            .map_err(|e| store_err("apply retention batch", e))?
            != 1
        {
            return Err(denied());
        }
    }
    Ok(())
}

impl OrchestrationStore {
    pub(super) fn retention(
        &mut self,
        actor: &AuthenticatedPrincipal,
        req: &OrchestrationRequest,
        now: i64,
        epoch: u64,
    ) -> Result<(u64, Value, Option<&'static str>, String)> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.retention(actor, req, now, epoch));
        }
        let input: Input = parse_params(&req.params)?;
        if actor.channel != "desktop:main"
            || !super::domain_auth::is_desktop_human(actor)
            || actor.audience != "taomni.orchestration.desktop"
            || input.generation != self.generation
            || input.run_id.is_empty()
        {
            return Err(denied());
        }
        let now = self.authorization_now(now);
        let current = self.retention_setting(POLICY)?;
        let policy: Policy = match &current {
            Some(val) => parse_params(val)?,
            None => Policy {
                audit_days: 90,
                usage_days: 92,
                content_days: 30,
            },
        };
        let run = input.run_id;
        // A page containing only unverifiable entries must not permanently
        // hide the rest of the archive. Never accept a caller-provided cursor.
        let previous = self.retention_setting(PENDING)?.unwrap_or_default();
        let prior = &previous["binding"];
        let cursor = if input.mode == "preview" {
            "next"
        } else {
            "after"
        };
        let after = if prior["runId"] == run
            && prior["owner"] == actor.subject
            && prior["epoch"] == epoch
            && prior["generation"] == self.generation
        {
            previous[cursor].as_str().unwrap_or_default()
        } else {
            ""
        };
        let manifest = self.retention_manifest(&run, &actor.subject, now, policy, after)?;
        let digest = manifest.digest()?;
        let binding = json!({"owner":actor.subject,"generation":self.generation,"epoch":epoch,"runId":run,"digest":digest});
        let result = match input.mode.as_str() {
            "preview"
                if input.confirm.is_none()
                    && input.preview_id.is_none()
                    && input.policy.is_none() =>
            {
                if current.is_none() {
                    self.save_retention_setting(POLICY, &json!(manifest.policy), now)?;
                }
                let id = uuid::Uuid::new_v4().to_string();
                let expires = now.checked_add(300_000).ok_or_else(denied)?;
                self.save_retention_setting(
                    PENDING,
                    &json!({"binding":binding,"id":id,"created":now,"expires":expires,
                        "after":after,"next":manifest.history.next}),
                    now,
                )?;
                manifest.projection(&id, expires)
            }
            "apply" | "policy" if input.confirm == Some(true) && input.preview_id.is_some() => {
                let pending = previous;
                if pending["binding"] != binding
                    || pending["id"].as_str() != input.preview_id.as_deref()
                    || pending["created"].as_i64().is_none_or(|v| v > now)
                    || pending["expires"].as_i64().is_none_or(|v| v <= now)
                {
                    return Err(denied());
                }
                self.conn
                    .execute("DELETE FROM settings WHERE key=?1", [PENDING])
                    .map_err(|e| store_err("consume retention preview", e))?;
                if input.mode == "policy" {
                    let updated = input.policy.ok_or_else(denied)?;
                    updated.validate()?;
                    self.save_retention_setting(POLICY, &json!(updated), now)?;
                    json!({"runId":run,"mode":"policy","policy":updated,"expired":0})
                } else {
                    if input.policy.is_some() || manifest.rows.is_empty() {
                        return Err(denied());
                    }
                    let mut response = json!({"runId":run,"mode":"apply","expired":0,"more":manifest.more,"digest":digest});
                    #[cfg(target_os = "linux")]
                    if manifest.rows[0].kind == Kind::History {
                        let intent = uuid::Uuid::new_v4().to_string();
                        if manifest.rows.len()!=1 || self.conn.execute("UPDATE managed_history SET intent=?2 WHERE id=?1 AND deleted_at IS NULL",
                            params![manifest.rows[0].id,intent]).map_err(|e|store_err("commit transcript deletion intent",e))?!=1{return Err(denied());}
                        response["historyIntent"] = json!(intent);
                        response["executeBefore"] = pending["expires"].clone();
                        response["historyAfter"] = pending["after"].clone();
                    }
                    if response.get("historyIntent").is_none() {
                        restore::remember(&self.conn, &manifest, &actor.subject, now)?;
                        expire_rows(&self.conn, &manifest.rows)?;
                        response["expired"] = json!(manifest.rows.len());
                    }
                    response
                }
            }
            _ => return Err(denied()),
        };
        let seq = if input.mode == "preview" {
            self.watermark_seq().map_err(|e| store_msg_err(&e))?
        } else {
            self.append_event(Some(&run), &run, 1, "run.retention_applied", &result, now)
                .map_err(|e| store_msg_err(&e))?
        };
        Ok((seq, result, None, run))
    }
}

#[cfg(test)]
#[path = "retention_tests.rs"]
mod tests;
