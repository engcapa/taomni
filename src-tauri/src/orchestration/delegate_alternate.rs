//! A different local adapter is a separate owner decision. No request from
//! the root or its delegate can select an adapter or supply a login.
use super::{
    Deserialize, OrchestrationStore, Result, Root, Serialize, Value, denied, digest, json, params,
};
use crate::orchestration::billing_admission::Login;
use rusqlite::OptionalExtension;

const POLICY: &str = "taomni.delegate.alternate.v1";

fn other(agent: &str) -> Result<&'static str> {
    match agent {
        "Codex" => Ok("Claude Code"),
        "Claude Code" => Ok("Codex"),
        _ => Err(denied()),
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration) struct Assignment {
    source: String,
    pub(super) target: String,
    // This commits to the slot, signed identity, witness and any price
    // ceiling together. A missing signed login is a distinct decision.
    login: Option<String>,
}

fn fingerprint(login: Option<&Login>) -> Result<Option<String>> {
    #[cfg(target_os = "linux")]
    if crate::orchestration::model_gateway::reserved_slot(login.and_then(|p| p.slot.as_deref())) {
        return Err(denied());
    }
    login
        .map(|entry| {
            let data = serde_json::to_value(entry).map_err(|_| denied())?;
            Ok(digest(json!([POLICY, "login", data])))
        })
        .transpose()
}

pub(super) fn candidate(
    s: &OrchestrationStore,
    root: &Root,
    now: i64,
) -> Result<(Assignment, Value)> {
    let target = other(&root.agent)?;
    let login = s.verified_login(target, None, now)?;
    let assignment = Assignment {
        source: root.agent.clone(),
        target: target.into(),
        login: fingerprint(login.as_ref())?,
    };
    let review = digest(json!([POLICY, s.generation(), root.view, assignment]));
    let view = json!({"review":review, "targetAgentId":target, "signedLogin":login.is_some()});
    Ok((assignment, view))
}

impl Assignment {
    pub(super) fn recheck(
        &self,
        s: &OrchestrationStore,
        lead: &str,
        agent: &str,
        now: i64,
    ) -> Result<()> {
        if self.source != lead || self.target != agent || other(lead)? != agent {
            return Err(denied());
        }
        self.match_login(s.verified_login(agent, None, now)?.as_ref())
    }

    pub(in crate::orchestration) fn match_login(&self, login: Option<&Login>) -> Result<()> {
        if fingerprint(login)? != self.login {
            return Err(denied());
        }
        Ok(())
    }
}

// Recheck the original approval before either worker is admitted. A leaf
// has no delegation scope of its own. Look up its coordinator independently
// so that an ordinary read-only claim cannot drop the login constraint.
pub(in crate::orchestration) fn admission(
    s: &OrchestrationStore,
    task: &str,
    agent: &str,
    managed: bool,
    initial: bool,
    now: i64,
) -> Result<Option<Assignment>> {
    let leaf_key = format!("delegate.plan.v1.leaf.{task}");
    let bound: Option<(String, i64)> = s
        .conn
        .query_row(
            "SELECT value_json,updated_at FROM settings WHERE key=?1",
            [&leaf_key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| denied())?;
    let branch: Option<(String, String)> = s
        .conn
        .query_row(
            "SELECT c.id,c.agent_id
         FROM tasks t JOIN tasks c ON c.id IN (t.id,t.parent_task_id,
             (SELECT d.task_id FROM delegated_tasks dt JOIN grants g ON g.id=dt.grant_id
               JOIN dispatches d ON d.id=g.dispatch_id AND d.grant_set_id=dt.grant_id
               WHERE dt.task_id=t.id))
         JOIN tasks r ON r.id=c.parent_task_id AND r.run_id=c.run_id
         WHERE t.id=?1 AND c.depth=1 AND c.run_id=t.run_id AND r.depth=0 AND
             (c.role='coordinator' OR json_type(c.spec_json,'$.subCoordinator') IS NOT NULL
              OR EXISTS(SELECT 1 FROM settings a WHERE a.key IN (
                'delegate.plan.v1.branch.'||r.id, 'delegate.plan.v1.sibling.'||r.id||'.'||c.id)
                AND json_extract(a.value_json,'$.child')=c.id))",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| denied())?;
    let Some((id, assigned)) = branch else {
        return if bound.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    };
    if assigned != agent {
        return Err(denied());
    }
    // Creating a delegated task holds its budget using the task ID, in
    // the same savepoint as the grant. Only a managed claim may replace
    // this reservation with an actual dispatch.
    if !cfg!(target_os = "linux") || (!managed && !(initial && task != id)) {
        return Err(denied());
    }
    let record = super::verified(s, &id, now)?;
    if task == id || record.alternate.is_none() {
        return if bound.is_none() {
            Ok(record.alternate)
        } else {
            Err(denied())
        };
    }
    let (title, branch, spec, run, grant, created): (String, String, String, String, String, i64) =
        s.conn
            .query_row(
                "SELECT t.title,t.branch,t.spec_json,t.run_id,dt.grant_id,t.created_at
              FROM tasks t JOIN tasks c ON c.id=t.parent_task_id
              JOIN delegated_tasks dt ON dt.task_id=t.id
              JOIN dispatches d ON d.task_id=c.id AND d.grant_set_id=dt.grant_id
              JOIN grants g ON g.id=dt.grant_id AND g.dispatch_id=d.id AND g.run_id=t.run_id
              WHERE t.id=?1 AND c.id=?2 AND t.agent_id=?3 AND t.role='worker' AND t.depth=2
                AND t.requested_scope_json='[\"worktree:read\"]'
                AND c.run_id=t.run_id AND t.agent_id=c.agent_id AND d.agent_id=c.agent_id
                AND g.parent_grant_id=?4 AND d.epoch=1 AND d.attempt_seq=1 AND d.fenced_at IS NULL
                AND d.environment_id='local' AND d.submission='accepted'
                AND NOT EXISTS (SELECT 1 FROM task_deps WHERE task_id=t.id)
                AND NOT EXISTS (SELECT 1 FROM tasks z WHERE z.parent_task_id=c.id AND z.id!=t.id)",
                params![task, id, agent, record.grant],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .map_err(|_| denied())?;
    let expected = crate::orchestration::delegate_mcp::inherit_budget(
        s,
        &run,
        &id,
        &json!({"objective":title,"strictBudget":true}),
    )?;
    if !super::valid_title(&title)
        || branch != format!("task/{}", crate::orchestration::scheduler::slugify(&title))
        || spec != expected.to_string()
    {
        return Err(denied());
    }
    // Bind the actual post-inheritance specification and grant. A valid
    // new title with a matching branch and objective is still a rewrite.
    let seal = json!(digest(json!([
        POLICY,
        "leaf",
        s.generation(),
        record,
        task,
        agent,
        grant,
        run,
        title,
        branch,
        spec,
        created
    ])))
    .to_string();
    if initial {
        if created != now
            || bound.is_some()
            || s.conn
                .execute(
                    "INSERT INTO settings(key,value_json,updated_at) VALUES (?1,?2,?3)",
                    params![leaf_key, seal, created],
                )
                .map_err(|_| denied())?
                != 1
        {
            return Err(denied());
        }
    } else if bound != Some((seal, created)) {
        return Err(denied());
    }
    Ok(record.alternate)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn r881_signed_and_unconfigured_logins_cannot_exchange_witness_slot_or_generation() {
    use crate::orchestration::billing_identity::Identity;
    let login = Login {
        identity: Identity {
            issuer: "example".into(),
            key_id: "public".into(),
            provider: "codex".into(),
            account: "example".into(),
            instance: "tester".into(),
            generation: 1,
            proof_id: "proof".into(),
        },
        witness: "first".into(),
        slot: Some("isolated".into()),
        ceiling: None,
    };
    let mut binding = Assignment {
        source: "Claude Code".into(),
        target: "Codex".into(),
        login: fingerprint(Some(&login)).unwrap(),
    };
    binding.match_login(Some(&login)).unwrap();
    assert!(binding.match_login(None).is_err());
    for n in 0..4 {
        let mut changed = login.clone();
        match n {
            0 => changed.witness = "again".into(),
            1 => changed.slot = None,
            2 => changed.identity.generation += 1,
            _ => changed.identity.account = "second".into(),
        }
        assert!(binding.match_login(Some(&changed)).is_err());
    }
    binding.login = None;
    binding.match_login(None).unwrap();
    assert!(binding.match_login(Some(&login)).is_err());
}
