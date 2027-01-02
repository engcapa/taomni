//! Owner reconciliation for an interrupted checkout removal. No command
//! here can remove a checkout, a reference, or an existing quarantine.
use super::*;
mod origin;
#[cfg(unix)]
mod retained;
pub(in crate::orchestration) use origin::Origin;
#[cfg(unix)]
pub(in crate::orchestration) use retained::{OfsReview, RefReview};
#[cfg(test)]
mod tests;

const TICKET: &str = "artifact.retire.v1.reconcile";
const OBSERVED: &str = "artifact.retire.v1.observed.";
mod observation;
#[cfg(unix)]
use observation::Side;
use observation::registered;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    deny_unknown_fields,
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(in crate::orchestration) enum Operation {
    #[cfg(unix)]
    ConflictRecovery {
        subscription_id: String,
        side: crate::orchestration::git_branch_read::retained::ConflictSide,
        action: retained::recovery::Action,
    },
    #[cfg(unix)]
    StageRecovery {
        subscription_id: String,
        action: retained::recovery::Action,
    },
    #[cfg(unix)]
    Registration {
        action: retained::registration::Action,
    },
    #[cfg(unix)]
    Unregistered {
        action: retained::registration::Action,
    },
    #[cfg(unix)]
    RetainedConflicts {
        subscription_id: String,
        action: retained::Action,
    },
    #[cfg(unix)]
    RetainedPackedConflicts {
        subscription_id: String,
        action: retained::PackedAction,
    },
    #[cfg(unix)]
    RetainedPackedOfsConflicts {
        subscription_id: String,
        action: retained::PackedAction,
    },
    #[cfg(unix)]
    RetainedPackedRefConflicts {
        subscription_id: String,
        action: retained::PackedAction,
    },
    #[cfg(unix)]
    #[serde(rename = "retainedIndexV4")]
    RetainedIndexV4 {
        subscription_id: String,
        action: retained::Action,
        reviewed_entries: Option<Vec<retained::ReviewedEntry>>,
    },
    #[cfg(unix)]
    #[serde(rename = "retainedIndexV3")]
    RetainedIndexV3 {
        subscription_id: String,
        action: retained::Action,
    },
    #[cfg(unix)]
    RetainedIndex {
        action: retained::Action,
    },
    #[cfg(unix)]
    RetainedTree {
        action: retained::Action,
    },
    #[cfg(unix)]
    Retained {
        action: retained::Action,
    },
    List {
        after: Option<String>,
    },
    Inspect {
        worktree_id: String,
    },
    Apply {
        review: String,
        worktree_id: String,
        decision: Choice,
        confirmed: bool,
    },
    Dismiss {
        review: String,
    },
}

#[derive(Deserialize, Serialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(in crate::orchestration) enum Choice {
    RecordAbsence,
    CloseReceipt,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    state: String,
    id: String,
    generation: String,
    dispatch: String,
    fingerprint: String,
    #[serde(default, rename = "stageHold", deserialize_with = "stage_hold")]
    stage_hold: Option<String>,
}

fn stage_hold<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    let reason = String::deserialize(d)?;
    if !matches!(reason.as_str(), "overlap" | "unresolved") {
        return Err(serde::de::Error::custom("invalid status hold"));
    }
    Ok(Some(reason))
}

struct Item {
    key: String,
    task: String,
    dispatch: String,
    quarantine: bool,
    raw: String,
    receipt: origin::Receipt,
    created: i64,
    stamp: String,
}

fn owned(s: &OrchestrationStore, run: &str, now: i64) -> Result<i64> {
    let time:i64=s.conn.query_row(
        "SELECT MAX(e.created_at) FROM runs r JOIN events e ON e.run_id=r.id AND e.generation=?2
         WHERE r.id=?1 AND r.coordinator_principal='desktop-human' AND r.state='archived'
           AND e.event_type='run.archived'",params![run,s.generation()],|r|r.get(0)
    ).map_err(|_|changed())?;
    if !(0..=now).contains(&time) {
        return Err(changed());
    }
    Ok(time)
}

fn list(s: &OrchestrationStore, run: &str, after: Option<&str>, now: i64) -> Result<Value> {
    let archived = owned(s, run, now)?;
    if let Some(id) = after
        && (!refs::segment(id)
            || !s
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM worktrees WHERE run_id=?1 AND id=?2)",
                    params![run, id],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(|_| changed())?)
    {
        return Err(invalid());
    }
    // Deliberately include malformed and pre-upgrade records in the
    // protected inventory. No path or Git data is read while listing.
    let mut q = s
        .conn
        .prepare(
            "SELECT w.id,w.task_id,w.quarantined,CASE
            WHEN z.key IS NOT NULL THEN 'observed'
            WHEN h.key IS NOT NULL THEN 'protected'
            WHEN c.key IS NULL OR NOT json_valid(c.value_json) THEN 'protected'
            WHEN json_extract(c.value_json,'$.state') IS NOT 'pending'
              OR json_extract(c.value_json,'$.generation') IS NOT ?3
              OR json_type(c.value_json,'$.stageHold') IS NOT NULL
              OR json_type(c.value_json,'$.detached') IS NOT NULL
              OR a.key IS NULL THEN 'protected'
            ELSE 'check' END
         FROM worktrees w JOIN tasks t ON t.id=w.task_id AND t.run_id=w.run_id
         LEFT JOIN settings c ON c.key='worktree.cleanup.v1.'||w.id
         LEFT JOIN settings a ON a.key='artifact.retire.v1.checkout.'||w.id
         LEFT JOIN settings z ON z.key='artifact.retire.v1.observed.'||w.id
         LEFT JOIN settings h ON h.key='artifact.retire.v1.retained.'||w.id
         WHERE w.run_id=?1 AND w.id>?2 AND (w.quarantined=1 OR CASE WHEN c.key IS NULL THEN 0
            WHEN NOT json_valid(c.value_json) THEN 1
            ELSE json_extract(c.value_json,'$.state') IS NOT 'removed' END)
         ORDER BY w.id LIMIT ?4",
        )
        .map_err(|_| changed())?;
    let mut items = q
        .query_map(
            params![
                run,
                after.unwrap_or_default(),
                s.generation(),
                (LIMIT + 1) as i64
            ],
            |r| {
                Ok(
                    json!({"worktreeId":r.get::<_,String>(0)?,"taskId":r.get::<_,String>(1)?,
            "quarantined":r.get::<_,bool>(2)?,"state":r.get::<_,String>(3)?}),
                )
            },
        )
        .map_err(|_| changed())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| changed())?;
    let more = items.len() > LIMIT;
    items.truncate(LIMIT);
    for item in &mut items {
        if item["state"] == "check"
            && registered(s, item["worktreeId"].as_str().ok_or_else(changed)?)?
        {
            item["state"] = json!("protected");
        }
    }
    Ok(json!({"status":"list","archivedAtMs":archived,"items":items,"more":more}))
}

impl Item {
    fn load(s: &OrchestrationStore, run: &str, id: &str, now: i64) -> Result<Self> {
        if registered(s, id)? {
            return Err(changed());
        }
        Self::bound(s, run, id, now, false)
    }
    fn bound(
        s: &OrchestrationStore,
        run: &str,
        id: &str,
        now: i64,
        retained: bool,
    ) -> Result<Self> {
        let archived = owned(s, run, now)?;
        let (task,dispatch,quarantine,raw,created,revision):(String,String,bool,String,i64,i64)=s.conn.query_row(
            "SELECT w.task_id,w.owner_dispatch_id,w.quarantined,c.value_json,c.updated_at,t.revision
             FROM worktrees w JOIN settings c ON c.key='worktree.cleanup.v1.'||w.id
             JOIN tasks t ON t.id=w.task_id AND t.run_id=w.run_id
             JOIN dispatches d ON d.id=w.owner_dispatch_id AND d.task_id=t.id
             JOIN runs r ON r.id=w.run_id
             WHERE w.run_id=?1 AND w.id=?2 AND t.active_dispatch_id IS NULL
              AND t.state IN ('completed','failed','cancelled','circuit_broken')
              AND d.state='settled' AND d.settled_at<=c.updated_at AND d.slot_held=0
              AND (r.pinned_repo_root IS NULL OR r.pinned_repo_root=w.repo_root)
              AND (r.pinned_base_commit IS NULL OR r.pinned_base_commit=w.base_commit)
              AND (SELECT COUNT(*) FROM worktrees WHERE owner_dispatch_id=d.id)=1
              AND (SELECT COUNT(*) FROM worktrees WHERE worktree_path=w.worktree_path)=1
              AND NOT EXISTS(SELECT 1 FROM settings WHERE key='artifact.retire.v1.observed.'||w.id)
              AND (?3 OR NOT EXISTS(SELECT 1 FROM settings WHERE key='artifact.retire.v1.retained.'||w.id))
              AND NOT EXISTS(SELECT 1 FROM effects WHERE run_id=?1 AND state NOT IN ('confirmed','failed'))
              AND NOT EXISTS(SELECT 1 FROM budget_reservations WHERE dispatch_id=d.id AND state NOT IN ('settled','released'))
              AND NOT EXISTS(SELECT 1 FROM handoffs WHERE source_task_id=t.id AND delivery_state='pending')",
              params![run,id,retained],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))
        ).map_err(|_|changed())?;
        let intent: Intent = serde_json::from_str(&raw).map_err(|_| changed())?;
        if !refs::segment(id)
            || !refs::segment(&task)
            || !refs::segment(&dispatch)
            || id != format!("wt-{dispatch}")
            || !valid_token(&intent.id)
            || intent.dispatch != dispatch
            || intent.generation != s.generation()
            || intent.state != "pending"
            || !(0..=now).contains(&created)
            || intent.fingerprint.len() != 64
            || !intent
                .fingerprint
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Err(changed());
        }
        if let Some(reason) = &intent.stage_hold {
            if !retained || !quarantine {
                return Err(changed());
            }
            let recorded: bool = s.conn.query_row(
                "SELECT COUNT(*)=1 AND COALESCE(MAX(actor='core:worktree' AND policy='worktree.staging.hold.v1'
                   AND decision='quarantined' AND result=?2 AND created_at=?3),0)=1
                 FROM audit_log WHERE operation_id=?1",
                params![intent.id, reason, created], |r| r.get(0)
            ).map_err(|_|changed())?;
            if !recorded {
                return Err(changed());
            }
        }
        let receipt = origin::load(s, id, &raw)?;
        let path = &receipt.origin.checkout;
        if path.file_name().and_then(|s| s.to_str()) != Some(dispatch.as_str())
            || path
                .parent()
                .and_then(Path::file_name)
                .and_then(|s| s.to_str())
                != Some(run)
            || receipt
                .verified_at_ms
                .is_some_and(|t| t < created || t > now)
        {
            return Err(changed());
        }
        let stamp = digest(&(
            s.generation(),
            run,
            archived,
            revision,
            id,
            quarantine,
            &receipt,
        ))?;
        Ok(Self {
            key: id.into(),
            task,
            dispatch,
            quarantine,
            raw,
            receipt,
            created,
            stamp,
        })
    }
    fn decision(&self) -> Choice {
        if self.receipt.verified_at_ms.is_some() {
            Choice::CloseReceipt
        } else {
            Choice::RecordAbsence
        }
    }
    fn view(&self, id: &str, expires: i64) -> Value {
        let origin = &self.receipt.origin;
        json!({"status":"review","review":id,"expiresAtMs":expires,"worktreeId":self.key,
            "taskId":self.task,"dispatchId":self.dispatch,"quarantined":self.quarantine,
            "checkout":origin.checkout,"repoRoot":origin.repo.root,"branch":origin.branch,
            "head":origin.head,"startedAtMs":self.created,"verifiedAtMs":self.receipt.verified_at_ms,
            "decision":self.decision()})
    }
    fn commit(&self, s: &OrchestrationStore, review: &str, now: i64) -> Result<Value> {
        if registered(s, &self.key)? {
            return Err(changed());
        }
        let decision = self.decision();
        let status = match decision {
            Choice::RecordAbsence => {
                write(
                    s,
                    &format!("{OBSERVED}{}", self.key),
                    &json!({
                        "stamp":self.stamp,"time":now,"review":review
                    }),
                    now,
                )?;
                "absenceRecorded"
            }
            Choice::CloseReceipt => {
                let updated=s.conn.execute(
                    "UPDATE settings SET value_json=json_set(value_json,'$.state','removed'),updated_at=?3
                     WHERE key='worktree.cleanup.v1.'||?1 AND value_json=?2",
                    params![self.key,self.raw,now]
                ).map_err(|_|changed())?;
                if updated != 1 {
                    return Err(changed());
                }
                Origin::forget(s, &self.key)?;
                "receiptClosed"
            }
        };
        let summary = json!({"status":status,"review":review,"worktreeId":self.key,"taskId":self.task,
            "dispatchId":self.dispatch,"decision":decision,"quarantined":self.quarantine,"filesChanged":false});
        s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main','worktree.reconcile.v1',?2,?3,?4)",
                params![review, status, summary.to_string(), now],
            )
            .map_err(|_| changed())?;
        Ok(summary)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    target: String,
    id: String,
    worktree: String,
    stamp: String,
    created: i64,
    decision: Choice,
}

fn take(context: &Context<'_>, id: &str, apply: bool) -> Result<Approval> {
    context
        .service
        .commit_admitted(COMMAND, context.epoch, |s| {
            let ticket: Approval = serde_json::from_value(read(s, TICKET)?.ok_or_else(changed)?)
                .map_err(|_| changed())?;
            if !valid_token(id) || ticket.id != id || ticket.target != context.target()? {
                return Err(changed());
            }
            if s.conn
                .execute("DELETE FROM settings WHERE key=?1", [TICKET])
                .map_err(|_| changed())?
                != 1
            {
                return Err(changed());
            }
            if apply {
                write(s, TICKET, &json!({"claimed":id}), now_ms())?;
            }
            Ok(ticket)
        })
}

fn inspect(context: &Context<'_>, key: &str) -> Result<Value> {
    let owner = context.service;
    let target = context.target()?;
    let id = Uuid::new_v4().to_string();
    let started = now_ms();
    // Reserve a slot before any Git query. A late result from an old
    // selection cannot supersede a newer approval.
    let placeholder = json!({"loading":id,"target":target});
    let candidate = owner.commit_admitted(COMMAND, context.epoch, |s| {
        owned(s, context.run, started)?;
        write(s, TICKET, &placeholder, started)?;
        Ok(Item::load(s, context.run, key, started))
    })?;
    let reject = || Ok(json!({"status":"protected","worktreeId":key}));
    let Ok(row) = candidate else {
        return reject();
    };
    if row.receipt.origin.verify().is_err() {
        return reject();
    }
    owner.commit_admitted(COMMAND, context.epoch, |s| {
        let now = now_ms();
        if !(started..started + TTL).contains(&now)
            || read(s, TICKET)?.as_ref() != Some(&placeholder)
            || Item::load(s, context.run, key, now)?.stamp != row.stamp
        {
            return Err(changed());
        }
        row.receipt.origin.missing()?;
        let ticket = Approval {
            target,
            id: id.clone(),
            worktree: key.into(),
            stamp: row.stamp.clone(),
            created: started,
            decision: row.decision(),
        };
        write(s, TICKET, &json!(ticket), now)?;
        Ok(row.view(&id, started + TTL))
    })
}

fn apply(
    context: &Context<'_>,
    id: &str,
    key: &str,
    choice: Choice,
    confirmed: bool,
) -> Result<Value> {
    let decision = take(context, id, true)?;
    let fresh = |now: i64| decision.created <= now && now < decision.created.saturating_add(TTL);
    if !confirmed || !fresh(now_ms()) || decision.worktree != key || decision.decision != choice {
        return Err(changed());
    }
    let owner = context.service;
    let row = {
        let store = owner.store_guard()?;
        Item::load(&store, context.run, key, now_ms())?
    };
    if decision.stamp != row.stamp || choice != row.decision() {
        return Err(changed());
    }
    row.receipt.origin.verify()?;
    owner.commit_admitted(COMMAND, context.epoch, |s| {
        let now = now_ms();
        if !fresh(now)
            || Item::load(s, context.run, key, now)?.stamp != row.stamp
            || read(s, TICKET)? != Some(json!({"claimed":id}))
        {
            return Err(changed());
        }
        if s.conn
            .execute("DELETE FROM settings WHERE key=?1", [TICKET])
            .map_err(|_| changed())?
            != 1
        {
            return Err(changed());
        }
        row.receipt.origin.missing()?;
        row.commit(s, id, now)
    })
}

pub(super) fn execute(context: &Context<'_>, op: Operation) -> Result<Value> {
    match op {
        #[cfg(unix)]
        Operation::ConflictRecovery { side, action, .. } => {
            retained::recovery::for_conflict(context, side, action)
        }
        #[cfg(unix)]
        Operation::StageRecovery { action, .. } => retained::recovery::execute(context, action),
        #[cfg(unix)]
        Operation::Registration { action } => {
            retained::registration::execute(context, action, Side::Registration)
        }
        #[cfg(unix)]
        Operation::Unregistered { action } => {
            retained::registration::execute(context, action, Side::Unregistered)
        }
        #[cfg(unix)]
        Operation::Retained { action } => {
            retained::execute(context, action, retained::Basis::Fingerprint)
        }
        #[cfg(unix)]
        Operation::RetainedConflicts { action, .. } => {
            retained::execute(context, action, retained::Basis::Conflicts)
        }
        #[cfg(unix)]
        Operation::RetainedPackedConflicts { action, .. } => {
            retained::execute_packed(context, action)
        }
        #[cfg(unix)]
        Operation::RetainedPackedOfsConflicts { action, .. } => {
            retained::execute_packed_ofs(context, action)
        }
        #[cfg(unix)]
        Operation::RetainedPackedRefConflicts { action, .. } => {
            retained::execute_ref(context, action)
        }
        #[cfg(unix)]
        Operation::RetainedIndexV4 {
            action,
            reviewed_entries,
            ..
        } => retained::compressed(context, action, reviewed_entries.as_deref()),
        #[cfg(unix)]
        Operation::RetainedIndexV3 { action, .. } => {
            retained::execute(context, action, retained::Basis::IndexV3)
        }
        #[cfg(unix)]
        Operation::RetainedIndex { action } => {
            retained::execute(context, action, retained::Basis::Index)
        }
        #[cfg(unix)]
        Operation::RetainedTree { action } => {
            retained::execute(context, action, retained::Basis::Checkpoint)
        }
        Operation::List { after } => {
            let store = context.service.store_guard()?;
            list(&store, context.run, after.as_deref(), now_ms())
        }
        Operation::Inspect { worktree_id } if refs::segment(&worktree_id) => {
            inspect(context, &worktree_id)
        }
        Operation::Apply {
            worktree_id,
            review,
            decision,
            confirmed,
        } if refs::segment(&worktree_id) => {
            apply(context, &review, &worktree_id, decision, confirmed)
        }
        Operation::Dismiss { review } => {
            take(context, &review, false)?;
            Ok(json!({"status":"dismissed","review":review}))
        }
        _ => Err(invalid()),
    }
}
