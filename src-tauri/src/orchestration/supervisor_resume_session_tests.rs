//! Only the in-memory store and original supervisor record shapes are used.
use super::*;
use crate::orchestration::provider_label;

const SPEC: &str = r#"{"accountScope":"  team  "}"#;
const SCOPE: &str = r#"["worktree:read"]"#;
const GENERATION: &str = "local-generation";

fn claim() -> ClaimedDispatch {
    ClaimedDispatch {
        run_id: "r".into(),
        task_id: "t".into(),
        dispatch_id: "d".into(),
        attempt_seq: 2,
        epoch: 4,
        resumed: true,
    }
}

fn request(agent: &str, retired: bool, paid: bool) -> Reopen<'_> {
    Reopen {
        agent,
        provider: provider_label::parse(agent, None).unwrap().route.provider(),
        spec: SPEC,
        scope: SCOPE,
        origin: if retired {
            Origin::Stopped(Some("original".into()))
        } else {
            Origin::Detached
        },
        paid,
    }
}

fn fixture(req: &Reopen<'_>) -> OrchestrationStore {
    let s = OrchestrationStore::open_in_memory(GENERATION).unwrap();
    s.conn.execute("INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
        VALUES('r','project','main','read','desktop-human',?1,'1','active',1)",[req.agent]).unwrap();
    s.conn.execute("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,active_dispatch_id,attempt_count,created_at,updated_at)
        VALUES('t','r','read',?1,'branch',?2,?3,'running','d',2,2,2)",params![req.agent,req.spec,req.scope]).unwrap();
    s.conn.execute("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,epoch,state,slot_held,created_at)
        VALUES('d','t',2,?1,'local','provisional','grant',4,'active',1,3)",[req.agent]).unwrap();
    let (state, life) = if matches!(req.origin, Origin::Stopped(_)) {
        ("idle", "live")
    } else {
        ("hibernated", "exited_recoverable")
    };
    s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,
        context_generation,submission,resume_strategy,foreground_state,liveness,updated_at)
        VALUES('sess-d','d',?1,'1','team','original','worktree',3,'accepted','resume_or_resident',?2,?3,4)",
        params![req.provider,state,life]).unwrap();
    s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,quarantined,created_at)
        VALUES('adopted','r','t','project','checkout','branch','base','d',0,4)",[]).unwrap();
    s
}

fn billed(s: &OrchestrationStore, provider: &str, session: &str) {
    let identity = serde_json::json!({"provider":provider,"issuer":"test","account":"team",
        "instance":"first","generation":3,"proofId":"original","keyId":"current"})
    .to_string();
    s.conn.execute("INSERT INTO billing_identities(dispatch_id,profile_generation,native_session_ref,identity_json,verified_at_ms)
        VALUES('d',?1,?2,?3,4)", params![GENERATION,session,identity]).unwrap();
    for epoch in 1..=4 {
        s.conn.execute("INSERT INTO dispatch_billing_pins(dispatch_id,epoch,profile_generation,identity_json,verified_at_ms)
            VALUES('d',?1,?2,?3,?1+2)",params![epoch,GENERATION,identity]).unwrap();
    }
}

#[test]
fn r2792_strict_and_hibernated_wakes_preserve_one_session_and_many_paid_turns() {
    for agent in ["Claude Code", "claude:sonnet", "Codex", "gpt-5-codex"] {
        for retired in [true, false] {
            for paid in [true, false] {
                let request = request(agent, retired, paid);
                let s = fixture(&request);
                if paid {
                    billed(&s, request.provider, "original");
                }
                let (tree, native) = lookup(&s, &claim(), request).unwrap();
                assert_eq!(tree.unwrap().0, "adopted");
                assert_eq!(native.as_deref(), Some("original"));
            }
        }
    }
}

#[test]
fn r2792_missing_is_distinct_from_an_unproven_or_colliding_session() {
    for removed in [
        "DELETE FROM sessions",
        "UPDATE sessions SET native_session_ref=NULL",
    ] {
        let req = request("Claude Code", false, false);
        let s = fixture(&req);
        s.conn.execute(removed, []).unwrap();
        assert_eq!(lookup(&s, &claim(), req).unwrap(), (None, None));
    }
    for changed in [
        "UPDATE sessions SET id='other'",
        "UPDATE sessions SET provider='claude-code'",
        "UPDATE sessions SET profile_ref='other'",
        "UPDATE sessions SET context_generation=2",
        "UPDATE sessions SET context_generation=4",
        "UPDATE sessions SET submission='prepared'",
        "UPDATE sessions SET workspace_identity='unrelated'",
        "UPDATE sessions SET resume_strategy='resident_only'",
        "UPDATE sessions SET foreground_state='idle',liveness='live'",
        "UPDATE sessions SET liveness='unverifiable'",
        "UPDATE sessions SET native_session_ref=' '",
        "UPDATE sessions SET native_session_ref=' original'",
        "UPDATE sessions SET native_session_ref='native'||char(10)||'other'",
        "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
            VALUES('other','d','claude-code','1','team','different','worktree',100)",
        "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,workspace_identity,updated_at)
            VALUES('other','d','codex','1','team','worktree',1)",
    ] {
        let req = request("Codex", false, false);
        let s = fixture(&req);
        s.conn.execute(changed, []).unwrap();
        assert!(lookup(&s, &claim(), req).is_err(), "{changed}");
    }
}

#[test]
fn r2793_current_claim_and_retired_actor_must_be_the_original_ones() {
    for changed in [
        "UPDATE runs SET state='cancelled'",
        "UPDATE tasks SET active_dispatch_id='replacement'",
        "UPDATE tasks SET agent_id='Codex'",
        "UPDATE tasks SET spec_json='{}'",
        "UPDATE tasks SET requested_scope_json='[]'",
        "UPDATE dispatches SET agent_id='Codex'",
        "UPDATE dispatches SET attempt_seq=1",
        "UPDATE dispatches SET slot_held=0",
        "UPDATE dispatches SET fenced_at=5",
        "UPDATE dispatches SET epoch=5",
        "UPDATE sessions SET foreground_state='running'",
        "UPDATE sessions SET foreground_state='hibernated',liveness='exited_recoverable'",
        "UPDATE sessions SET native_session_ref='replacement'",
        "UPDATE sessions SET native_session_ref='--verbose'",
    ] {
        let req = request("Claude Code", true, false);
        let s = fixture(&req);
        s.conn.execute(changed, []).unwrap();
        assert!(lookup(&s, &claim(), req).is_err(), "{changed}");
    }
    let mut req = request("Codex", false, false);
    let s = fixture(&req);
    req.origin = Origin::Stopped(None);
    assert!(lookup(&s, &claim(), req).is_err());
    let mut req = request("Codex", true, false);
    req.origin = Origin::Stopped(Some("-opaque".into()));
    let s = fixture(&req);
    s.conn
        .execute("UPDATE sessions SET native_session_ref='-opaque'", [])
        .unwrap();
    assert_eq!(
        lookup(&s, &claim(), req).unwrap().1.as_deref(),
        Some("-opaque")
    );
}

#[test]
fn r2794_signed_wake_requires_the_same_session_and_exact_current_and_prior_pins() {
    for changed in [
        "UPDATE sessions SET native_session_ref='other'",
        "DELETE FROM dispatch_billing_pins WHERE epoch=3",
        "DELETE FROM dispatch_billing_pins WHERE epoch=4",
        "INSERT INTO dispatch_billing_pins SELECT dispatch_id,5,profile_generation,identity_json,6
            FROM dispatch_billing_pins WHERE epoch=4",
        "DELETE FROM dispatch_billing_pins WHERE epoch=4;
         INSERT INTO dispatch_billing_pins SELECT dispatch_id,4,profile_generation,
            json_set(identity_json,'$.instance','other'),6 FROM dispatch_billing_pins WHERE epoch=3",
        "DELETE FROM dispatch_billing_pins WHERE epoch=3;
         INSERT INTO dispatch_billing_pins SELECT dispatch_id,3,'other',identity_json,6
            FROM dispatch_billing_pins WHERE epoch=4",
    ] {
        let req = request("Codex", false, true);
        let s = fixture(&req);
        billed(&s, req.provider, "original");
        s.conn.execute_batch(changed).unwrap();
        assert!(lookup(&s, &claim(), req).is_err(), "{changed}");
    }
    for paid in [false, true] {
        let req = request("Claude Code", true, paid);
        let s = fixture(&req);
        if !paid {
            billed(&s, req.provider, "original");
        }
        assert!(lookup(&s, &claim(), req).is_err());
    }
}

#[test]
fn r2795_bound_worktree_cannot_be_quarantined_ambiguous_or_missing_for_code() {
    for changed in [
        "UPDATE worktrees SET quarantined=1",
        "UPDATE worktrees SET task_id='other'",
        "UPDATE worktrees SET run_id='other'",
        "DELETE FROM worktrees",
        "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
            VALUES('extra','r','t','project','other','branch','base','d',5)",
    ] {
        let req = request("Codex", false, false);
        let s = fixture(&req);
        s.conn.execute(changed, []).unwrap();
        assert!(lookup(&s, &claim(), req).is_err(), "{changed}");
    }
    let mut req = request("Claude Code", true, false);
    req.spec = "{}";
    req.scope = "[]";
    let s = fixture(&req);
    s.conn
        .execute_batch("DELETE FROM worktrees;UPDATE sessions SET profile_ref='default'")
        .unwrap();
    assert_eq!(
        lookup(&s, &claim(), req).unwrap(),
        (None, Some("original".into()))
    );
}
