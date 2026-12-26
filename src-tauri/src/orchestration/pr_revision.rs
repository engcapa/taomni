//! Consume change notifications only when the matching commit already exists locally.
//! Never fetch or interpolate remote comments into agent instructions.
use super::{contract::CreateRunParams, scheduler::store_err, service::OrchestrationService};
use rusqlite::params;

pub(super) fn consume(service: &OrchestrationService, now: i64) {
    if service.is_frozen() || service.is_vault_locked() {
        return;
    }
    let rows = service
        .with_store(|s| {
            let mut stmt = s
                .conn
                .prepare(
                    "SELECT q.pr_key,q.head,q.wake_seq,r.coordinator_principal,
            r.pinned_repo_root,r.lead_agent FROM pr_revision_queue q
            JOIN pr_watches w ON w.pr_key=q.pr_key JOIN runs r ON r.id=w.run_id
            WHERE q.plan IS NULL AND w.head_oid=q.head AND w.paused=0 AND w.terminated=0
            AND r.pinned_repo_root IS NOT NULL AND r.lead_agent!='Taomni Built-in'
            ORDER BY q.wake_seq LIMIT 32",
                )
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            mapped
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())
        })
        .unwrap_or_default();
    for (key, head, seq, owner, root, lead) in rows {
        if head.len() != 40 || !head.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        if !std::path::Path::new(&root).join(".git").exists() {
            continue;
        }
        let result=service.commit(|s|{
            let inserted=s.conn.execute("UPDATE pr_revision_queue SET plan='preparing' WHERE pr_key=?1 AND wake_seq=?2 AND plan IS NULL
                AND EXISTS(SELECT 1 FROM pr_watches w WHERE w.pr_key=?1 AND w.head_oid=?3 AND w.paused=0 AND w.terminated=0)",
                params![key,seq,head]).map_err(|e|store_err("claim PR wake",e))?;
            if inserted==0{return Ok(());}
            let input=CreateRunParams{project_id:root,base_ref:head,lead_agent:lead,policy_ref:None,
                objective:format!("Review PR {key} at its pinned commit. Inspect the checkout and propose corrections for review.")};
            let (run,_,_)=s.create_plan(&owner,&input,now)?;
            s.narrow_plan_scope(&run,&["worktree:read".into()])?;
            s.conn.execute("UPDATE pr_revision_queue SET plan=?2 WHERE pr_key=?1",params![key,run])
                .map_err(|e|store_err("attach PR plan",e))?;
            Ok(())
        });
        if result.is_err() {
            tracing::debug!("PR revision waiting for matching local checkout");
        }
    }
}
