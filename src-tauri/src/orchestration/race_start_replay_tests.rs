//! The request cache and roster are real in-memory rows. No checkout is needed.
use super::*;
use crate::orchestration::{races::tests::fixture, scheduler::IdempotencyCheck};

const RACE: &str = "race-123456abcdef";

struct Saved {
    store: OrchestrationStore,
    owner: AuthenticatedPrincipal,
    request: Value,
    receipt: Value,
}

impl Saved {
    fn new(bound: bool) -> Self {
        let (store, mut contestants) = fixture();
        // The older selection fixture uses display names. Creation persists
        // canonical provider ids in the task and its roster.
        for (member, provider) in contestants.iter_mut().zip(["codex", "claude-code"]) {
            member.provider_instance = provider.to_owned();
            store.conn.execute(
                "UPDATE tasks SET agent_id=?1, spec_json=json_set(spec_json,'$.providerInstance',?1) WHERE id=?2",
                params![provider, member.task_id],
            ).unwrap();
        }
        store
            .conn
            .execute("UPDATE dispatches SET agent_id='codex'", [])
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE races SET contestants_json=?1",
                [serde_json::to_string(&contestants).unwrap()],
            )
            .unwrap();
        let root = if cfg!(windows) {
            r"C:\unopened"
        } else {
            "/unopened"
        };
        let mut request = json!({"runId":"r","repoRoot":root,"baseRef":"main","objective":"goal",
            "models":["Codex:model","Claude:model"],"perModelBudgetNano":"100"});
        store
            .conn
            .execute("UPDATE runs SET project_id=?1 WHERE id='r'", [root])
            .unwrap();
        store
            .conn
            .execute("UPDATE worktrees SET repo_root=?1", [root])
            .unwrap();
        if bound {
            request["generation"] = json!("g");
            request["humanConfirmed"] = json!(true);
            request["sourceTaskId"] = json!("source");
            request["sourceRevision"] = json!("1");
            store.conn.execute(
                "INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
                 VALUES ('source','r','source','Codex','work','{}',?1,'ready',1,1)",
                [json!(["worktree:write"]).to_string()]).unwrap();
        }
        let start = Start::review(&store, &request).unwrap();
        let receipt = start
            .receipt(&CreatedRace {
                race_id: RACE.into(),
                run_id: "r".into(),
                contestants,
            })
            .unwrap();
        let owner = AuthenticatedPrincipal::desktop_human("main", 1);
        let principal = format!("{}:{}", owner.channel, owner.subject);
        assert_eq!(
            store
                .idempotency_check(&principal, "race.create", "click", &request, 2)
                .unwrap(),
            IdempotencyCheck::Proceed
        );
        store
            .append_event(
                Some("r"),
                RACE,
                1,
                "race.created",
                &json!({"raceId":RACE,"contestantCount":2}),
                2,
            )
            .unwrap();
        store
            .idempotency_commit(&principal, "race.create", "click", RACE, &receipt)
            .unwrap();
        let saved = Self {
            store,
            owner,
            request,
            receipt,
        };
        assert_eq!(saved.check().unwrap(), saved.receipt);
        saved
    }

    fn check(&self) -> Result<Value> {
        let start = Start::review(&self.store, &self.request)?;
        let principal = format!("{}:{}", self.owner.channel, self.owner.subject);
        let IdempotencyCheck::Cached(value) =
            self.store
                .idempotency_check(&principal, "race.create", "click", &self.request, 10)?
        else {
            panic!("expected the existing receipt")
        };
        start.replay(&self.store, &self.owner, "click", &value)?;
        Ok(value)
    }
}

#[test]
fn r2761_repeating_creation_releases_only_the_original_receipt_without_new_work() {
    for bound in [true, false] {
        let saved = Saved::new(bound);
        let seq = saved.store.watermark_seq().unwrap();
        for _ in 0..2 {
            assert_eq!(saved.check().unwrap(), saved.receipt);
        }
        assert_eq!(saved.store.watermark_seq().unwrap(), seq);
        assert_eq!(
            saved.receipt["contestants"][0]
                .get("worktreePath")
                .is_none(),
            bound
        );
        let count: i64 = saved
            .store
            .conn
            .query_row("SELECT count(*) FROM worktrees", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);
    }
}

#[test]
fn r2762_injected_paths_reordered_members_and_other_source_receipts_are_never_replayed() {
    for bound in [true, false] {
        let saved = Saved::new(bound);
        for i in 0..7 {
            let mut changed = saved.receipt.clone();
            match i {
                0 => changed["contestants"][0]["worktreePath"] = json!("other/private"),
                1 => changed["contestants"].as_array_mut().unwrap().reverse(),
                2 => changed["sourceRevision"] = json!("2"),
                3 => changed["contestants"][1]["budgetLimitNano"] = json!("101"),
                4 => changed["raceId"] = json!("race-another"),
                5 => changed["runId"] = json!("other"),
                _ => changed = Value::Null,
            }
            saved
                .store
                .conn
                .execute(
                    "UPDATE idempotency_keys SET receipt_json=?1",
                    [changed.to_string()],
                )
                .unwrap();
            assert!(saved.check().is_err(), "{bound} {i}");
        }
    }
}

#[test]
fn r2763_creation_needs_a_unique_event_from_its_committing_transaction() {
    for sql in [
        "UPDATE idempotency_keys SET entity_ref='race-another'",
        "UPDATE idempotency_keys SET created_at=3",
        "UPDATE events SET generation='other'",
        "UPDATE events SET run_id='other'",
        "UPDATE events SET revision=2",
        "UPDATE events SET projection_json=json_set(projection_json,'$.contestantCount',3)",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
         SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events",
        "DELETE FROM events",
    ] {
        let saved = Saved::new(true);
        saved.store.conn.execute_batch(sql).unwrap();
        assert!(saved.check().is_err(), "{sql}");
    }
}

#[test]
fn r2764_replay_checks_every_contestant_even_when_no_winner_is_requested() {
    for sql in [
        "UPDATE races SET objective='other'",
        "UPDATE races SET contestants_json=json_set(contestants_json,'$[0].modelId','other')",
        "UPDATE tasks SET requested_scope_json='[]' WHERE id='other-task'",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.modelId','other') WHERE id='winner'",
        "UPDATE worktrees SET quarantined=1 WHERE task_id='other-task'",
        "UPDATE worktrees SET owner_dispatch_id='d' WHERE task_id='other-task'",
        "UPDATE worktrees SET base_commit='changed' WHERE task_id='winner'",
        "DELETE FROM worktrees WHERE task_id='other-task'",
    ] {
        let saved = Saved::new(true);
        saved.store.conn.execute_batch(sql).unwrap();
        assert!(saved.check().is_err(), "{sql}");
    }
}

#[test]
fn r2765_default_and_explicit_model_cannot_exchange_roles_on_a_cached_request() {
    let saved = Saved::new(true);
    let mut request = saved.request.clone();
    request["models"][0] = json!("Codex");
    let other = Start::review(&saved.store, &request).unwrap();
    assert!(
        other
            .replay(&saved.store, &saved.owner, "click", &saved.receipt)
            .is_err()
    );
    let original = Start::review(&saved.store, &saved.request).unwrap();
    assert!(
        original
            .replay(&saved.store, &saved.owner, "other", &saved.receipt)
            .is_err()
    );
    assert!(
        original
            .replay(
                &saved.store,
                &AuthenticatedPrincipal::desktop_human("other", 1),
                "click",
                &saved.receipt
            )
            .is_err()
    );
}
