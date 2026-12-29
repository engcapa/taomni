//! Reuse only an exit observed by the original supervisor. Recovery never
//! runs a PTY, replays a line, accepts work or authorizes a retry.
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Summary {
    generation: String,
    run_id: String,
    task_id: String,
    dispatch_id: String,
    agent_id: String,
    attempt: i64,
    exit_code: i32,
    bytes: u64,
    written_count: usize,
    observed_at_ms: i64,
    recovered_at_ms: i64,
    report: Report,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum Report {
    Pending,
    Accepted,
    Failed,
}

impl Summary {
    fn valid(&self) -> bool {
        (0..=255).contains(&self.exit_code)
            && self.attempt > 0
            && self.written_count <= 8
            && self.observed_at_ms > 0
            && self.observed_at_ms <= self.recovered_at_ms
            && self.recovered_at_ms <= 8_640_000_000_000_000
            && self.bytes <= 16 * 1024 * 1024
            && self.agent_id.starts_with("pty:")
            && (self.report != Report::Accepted || self.exit_code == 0 && self.written_count > 0)
    }
}

impl Observed {
    fn report(&self, s: &OrchestrationStore, seq: i64, now: i64) -> Result<Report> {
        let (state, outcome, refs): (String, Option<String>, String) = s
            .conn
            .query_row(
                "SELECT state,outcome,evidence_refs_json FROM dispatches
               WHERE id=?1 AND length(CAST(evidence_refs_json AS BLOB))<=256",
                [&self.dispatch],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| denied())?;
        let mut q=s.conn.prepare(
            "SELECT event_type,revision,projection_json,created_at,run_id FROM events
             WHERE generation=?1 AND entity_id=?2 AND seq>?3
               AND event_type IN ('dispatch.stopping','pty.reviewed','dispatch.fenced','dispatch.settled',
                   'dispatch.resumed','dispatch.claimed','pty.input','pty.exit_observed')
             ORDER BY seq LIMIT 3").map_err(|_|denied())?;
        let mut rows = q
            .query(params![self.generation, self.dispatch, seq])
            .map_err(|_| denied())?;
        if state == "active" && outcome.is_none() && refs == "[]" {
            return if rows.next().map_err(|_| denied())?.is_none() {
                Ok(Report::Pending)
            } else {
                Err(denied())
            };
        }
        let report = match (state.as_str(), outcome.as_deref()) {
            ("stopping", Some("succeeded")) => Report::Accepted,
            ("stopping", Some("failed")) => Report::Failed,
            _ => return Err(denied()),
        };
        let [reference]: [String; 1] = serde_json::from_str(&refs).map_err(|_| denied())?;
        let review = reference.strip_prefix("pty-review:").ok_or_else(denied)?;
        if review.len() != 64
            || !review
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(denied());
        }
        let stop = json!({"status":"reportAccepted","taskId":self.task,"dispatchId":self.dispatch,"outcome":outcome});
        let reviewed = json!({"accepted":report==Report::Accepted,"exitCode":exit_code(&self.proof)?,
            "bytes":self.bytes,"writtenCount":self.written,"binding":review_marker(&self.dispatch,review)});
        let mut at = None;
        for (kind, version, expected) in [
            (
                "dispatch.stopping",
                self.revision.checked_add(1).ok_or_else(denied)?,
                stop,
            ),
            ("pty.reviewed", 1, reviewed),
        ] {
            let row = rows.next().map_err(|_| denied())?.ok_or_else(denied)?;
            let when: i64 = row.get(3).map_err(|_| denied())?;
            if row.get::<_, String>(0).map_err(|_| denied())? != kind
                || row.get::<_, i64>(1).map_err(|_| denied())? != version
                || row.get::<_, String>(2).map_err(|_| denied())? != expected.to_string()
                || row.get::<_, String>(4).map_err(|_| denied())? != self.run
                || !(self.at..=now).contains(&when)
                || *at.get_or_insert(when) != when
            {
                return Err(denied());
            }
        }
        if rows.next().map_err(|_| denied())?.is_some() {
            return Err(denied());
        }
        Ok(report)
    }

    fn verify(
        &self,
        s: &OrchestrationStore,
        id: &str,
        when: i64,
        raw: &str,
        now: i64,
    ) -> Result<Summary> {
        let value = json!(self);
        if self.generation != s.generation()
            || id != self.dispatch
            || self.at != when
            || when > now
            || self.revision <= 0
            || self.instance.len() != 64
            || self.peer.len() != 64
            || value.to_string() != raw
        {
            return Err(denied());
        }
        let seq:i64=s.conn.query_row(
            "SELECT seq FROM events WHERE entity_id=?1 AND run_id=?2 AND generation=?3
               AND revision=1 AND event_type='pty.exit_observed' AND created_at=?4 AND projection_json=?5
               AND (SELECT COUNT(*) FROM events WHERE entity_id=?1 AND generation=?3
                    AND event_type='pty.exit_observed')=1",
            params![id,self.run,self.generation,when,marker(&value).to_string()],|r|r.get(0)).map_err(|_|denied())?;
        let report = self.report(s, seq, now)?;
        let view = Summary {
            generation: self.generation.clone(),
            dispatch_id: id.into(),
            task_id: self.task.clone(),
            run_id: self.run.clone(),
            agent_id: self.agent.clone(),
            attempt: self.attempt,
            exit_code: exit_code(&self.proof)?,
            bytes: self.bytes,
            written_count: self.written,
            observed_at_ms: when,
            recovered_at_ms: now,
            report,
        };
        if !view.valid() || self.origin != self.context(s, report != Report::Pending)? {
            return Err(denied());
        }
        Ok(view)
    }
}

fn read(s: &OrchestrationStore, id: &str, now: i64) -> Option<(Observed, Summary)> {
    let (raw, at): (String, i64) = s
        .conn
        .query_row(
            "SELECT value_json,updated_at FROM settings WHERE key=?1
         AND length(CAST(value_json AS BLOB)) BETWEEN 2 AND 4096",
            [format!("{PENDING}{id}")],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()??;
    let item: Observed = serde_json::from_str(&raw).ok()?;
    let view = item.verify(s, id, at, &raw, now).ok()?;
    Some((item, view))
}

fn finish(s: &mut OrchestrationStore, item: Observed, view: Summary) -> Result<()> {
    let id = &item.dispatch;
    let now = view.recovered_at_ms;
    // The proof came from child.stop() under the original writer, not
    // from a process lookup by PID or a client-supplied exit code.
    s.record_fenced_exit(id, &item.proof, now)?;
    let n=s.conn.execute(
        "UPDATE tasks SET failure_reason='PTY_REVIEW_INTERRUPTED'
         WHERE id=?1 AND active_dispatch_id=?2 AND state='failed' AND failure_reason='EXIT_UNVERIFIED'
           AND EXISTS(SELECT 1 FROM dispatches d JOIN fenced_dispatch_exits x ON x.dispatch_id=d.id
                WHERE d.id=?2 AND d.state='fenced' AND d.fenced_at=?3 AND d.slot_held=0
                 AND x.confirmed_at_ms=?3 AND x.pid=?4)",
        params![item.task,id,now,item.proof.pid]).map_err(|_|denied())?;
    if n != 1 {
        return Err(denied());
    }
    let value = json!(view);
    write(s, RECOVERED, id, &value, now)?;
    s.append_event(
        Some(&item.run),
        id,
        1,
        "pty.exit_recovered",
        &marker(&value),
        now,
    )
    .map_err(|_| denied())?;
    Ok(())
}

// Called only by the first writer during startup, inside its original
// transaction. A missing or inconsistent proof preserves ordinary fencing.
pub(in crate::orchestration) fn recover(
    s: &mut OrchestrationStore,
    id: &str,
    now: i64,
) -> Result<()> {
    if s.conn.is_autocommit() {
        return Err(denied());
    }
    let candidate = read(s, id, now);
    s.abandon_dispatch(id, now)?;
    if let Some((item, view)) = candidate {
        s.conn
            .execute_batch("SAVEPOINT pty_exit_recovery")
            .map_err(|_| denied())?;
        let recovered = finish(s, item, view);
        s.conn
            .execute_batch(if recovered.is_ok() {
                "RELEASE pty_exit_recovery"
            } else {
                "ROLLBACK TO pty_exit_recovery; RELEASE pty_exit_recovery"
            })
            .map_err(|_| denied())?;
    }
    Ok(())
}

pub(in crate::orchestration) fn project(s: &OrchestrationStore, tasks: &mut Value) -> Result<()> {
    let mut q=s.conn.prepare(
        "SELECT p.value_json,p.updated_at,e.projection_json FROM settings p
         JOIN dispatches d ON d.id=?1 AND d.state='fenced' AND d.slot_held=0 AND d.epoch=1 AND d.fenced_at=p.updated_at
         JOIN fenced_dispatch_exits x ON x.dispatch_id=d.id AND x.confirmed_at_ms=p.updated_at
         JOIN events e ON e.entity_id=d.id AND e.generation=?2 AND e.run_id=?3 AND e.revision=1
             AND e.event_type='pty.exit_recovered' AND e.created_at=p.updated_at
         WHERE p.key='pty.interrupted.v1.'||?1 AND length(CAST(p.value_json AS BLOB)) BETWEEN 2 AND 4096
         LIMIT 2").map_err(|_|denied())?;
    for row in tasks.as_array_mut().ok_or_else(denied)? {
        if row["failureReason"] != "PTY_REVIEW_INTERRUPTED"
            || row["slotHeld"] != false
            || row["dispatchState"] != "fenced"
            || row["state"] != "failed"
            || row["retryBlocked"] != true
        {
            continue;
        }
        let Some(id) = row["activeDispatchId"].as_str() else {
            continue;
        };
        let mut results = q
            .query(params![id, s.generation(), row["runId"].as_str()])
            .map_err(|_| denied())?;
        let Some(r) = results.next().map_err(|_| denied())? else {
            continue;
        };
        let Ok(raw) = r.get::<_, String>(0) else {
            continue;
        };
        let Ok(view) = serde_json::from_str::<Summary>(&raw) else {
            continue;
        };
        let value = json!(view);
        if view.valid()
            && value.to_string() == raw
            && view.generation == s.generation()
            && view.dispatch_id == id
            && view.agent_id == row["agentId"]
            && view.task_id == row["id"]
            && view.run_id == row["runId"]
            && view.attempt == row["attemptCount"]
            && r.get::<_, i64>(1).ok() == Some(view.recovered_at_ms)
            && r.get::<_, String>(2)
                .is_ok_and(|v| v == marker(&value).to_string())
            && results.next().map_err(|_| denied())?.is_none()
        {
            row["ptyInterruptedExit"] = value;
        }
    }
    Ok(())
}
