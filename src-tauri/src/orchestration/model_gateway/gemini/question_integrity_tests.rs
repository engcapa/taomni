//! Receipt, rollback and reservation integrity remain mandatory on every read.
use super::*;

#[tokio::test]
async fn r1216_failed_new_record_or_late_task_substitution_restores_the_complete_original_decision()
{
    for action in [
        "SELECT RAISE(ABORT,'unit rollback');",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.objective','other')
          WHERE json_extract(spec_json,'$.planOnly')=1;",
        "UPDATE settings SET value_json=json_set(value_json,'$.revision','bad')
          WHERE key='provider.choice.v1.google-gemini';",
        "UPDATE budget_reservations SET limit_nano='19'
          WHERE state='policy' AND scope_key LIKE 'run:%' AND limit_nano='20';",
    ] {
        let (f, item, confirm) = prepared().await;
        let create = format!(
            "CREATE TRIGGER interfere AFTER INSERT ON audit_log
             WHEN NEW.policy='model.gemini.question-only.v1' BEGIN {action} END;"
        );
        f.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(&create)
            .unwrap();
        assert!(call(&f, &confirm).is_err(), "{action}");
        assert_eq!(decision(&f, &item), confirm);
        {
            let s = f.owner.store_guard().unwrap();
            let untouched:bool=s.conn.query_row(
                "SELECT (SELECT count(*) FROM runs)=2 AND
                 (SELECT count(*) FROM tasks WHERE state='ready' AND json_type(spec_json,'$.planOnly')='true')=1
                 AND NOT EXISTS(SELECT 1 FROM audit_log WHERE policy='model.gemini.question-only.v1')",
                [],|r|r.get(0)).unwrap();
            assert!(untouched);
            s.conn.execute_batch("DROP TRIGGER interfere").unwrap();
        }
        replace(&f, &confirm);
    }
}

#[tokio::test]
async fn r1216_without_both_owner_receipts_or_original_slot_the_replacement_is_never_an_ordinary_task()
 {
    for sql in [
        "DELETE FROM audit_log WHERE policy='model.gemini.context.v1'",
        "DELETE FROM audit_log WHERE policy='model.gemini.question-only.v1'",
        "DELETE FROM settings WHERE key GLOB 'model.plan.v1.context.*'",
        "DELETE FROM settings WHERE key GLOB 'provider.slot.v1.*'",
        "UPDATE tasks SET failure_reason=NULL WHERE state='cancelled'",
        "UPDATE tasks SET revision=revision+1 WHERE state='cancelled'",
        "UPDATE runs SET objective='no longer the original' WHERE objective='review'",
    ] {
        let (f, _, confirm) = prepared().await;
        let plan = replace(&f, &confirm);
        let request = target(&f, &plan);
        f.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(sql)
            .unwrap();
        assert!(call(&f, &request).is_err(), "{sql}");
        assert!(!approved(&f, &plan), "{sql}");
    }
}

#[tokio::test]
async fn r1216_loss_of_live_context_or_expiry_prevents_a_restored_plan_from_sending_one_or_three_parts()
 {
    for replace_plan in [true, false] {
        let (f, item, confirm) = prepared().await;
        let plan = if replace_plan {
            replace(&f, &confirm)
        } else {
            item
        };
        let request = target(&f, &plan);
        {
            let mut s = f.owner.store_guard().unwrap();
            let end = deadline(&s, &plan);
            assert!(
                crate::orchestration::model_gateway::check_gemini_plan(
                    &s,
                    plan["taskId"].as_str().unwrap(),
                    true,
                    end
                )
                .is_err()
            );
            s.gemini_contexts.clear();
        }
        assert!(call(&f, &request).is_err());
        assert!(!approved(&f, &plan));
    }
}

fn deadline(s: &crate::orchestration::store::OrchestrationStore, plan: &Value) -> i64 {
    s.conn.query_row(
        "SELECT json_extract(value_json,'$.expires') FROM settings WHERE key='model.plan.v1.context.'||?1",
        [plan["taskId"].as_str().unwrap()],|r|r.get(0)).unwrap()
}

#[tokio::test]
async fn r1216_withdrawal_refuses_any_other_charge_scope_or_an_unsettled_delegation() {
    for sql in [
        "UPDATE budget_reservations SET reset_at_ms=1 WHERE scope_key='run:'||?1",
        "UPDATE budget_reservations SET reserved_nano='1' WHERE scope_key='run:'||?1",
        "INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,reserved_nano,state,updated_at_ms)
             VALUES('acct:*|src:*|env:*|run:'||?1||'|reset:*','__policy__','__policy__','20','0','policy',1)",
        "INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,reserved_nano,state,updated_at_ms)
             SELECT 'source:google-gemini',id,'delegate-init','20','1','reserved',1 FROM tasks WHERE run_id=?1",
    ]{
        let (f,item,confirm)=prepared().await;
        let run=item["runId"].as_str().unwrap();
        assert_eq!(f.owner.store_guard().unwrap().conn.execute(sql,[run]).unwrap(),1);
        assert!(call(&f,&confirm).is_err(),"{sql}");
        let state:String=f.owner.store_guard().unwrap().conn.query_row("SELECT state FROM runs WHERE id=?1",[run],|r|r.get(0)).unwrap();
        assert_eq!(state,"active");
    }
}

#[tokio::test]
async fn r1216_an_ordinary_unapproved_model_plan_has_no_private_history_or_replacement_ticket() {
    let (f, _, mut confirm) = prepared().await;
    let (run, task, _) = f
        .owner
        .commit(|s| {
            let params = CreateRunParams {
                project_id: "fixture".into(),
                base_ref: "main".into(),
                objective: "different question".into(),
                lead_agent: "ACP · Gemini".into(),
                policy_ref: None,
            };
            let result = s.create_scoped_plan(
                "desktop-human",
                &params,
                &["model.request".to_owned()],
                now_ms(),
            )?;
            s.narrow_plan_scope(&result.0, &["worktree:read".into(), "model.request".into()])?;
            Ok(result)
        })
        .unwrap();
    let request = target(&f, &json!({"runId":run,"taskId":task}));
    let view = call(&f, &request).unwrap();
    assert_eq!(view["status"], "ordinary");
    assert_eq!(view.as_object().unwrap().len(), 6);
    confirm["taskId"] = request["taskId"].clone();
    confirm["runId"] = request["runId"].clone();
    confirm["subscriptionId"] = request["subscriptionId"].clone();
    assert!(call(&f, &confirm).is_err());
}
