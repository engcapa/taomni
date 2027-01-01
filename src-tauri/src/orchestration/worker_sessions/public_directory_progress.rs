//! Exercise the owner history and Worker boundaries with the disposable
//! directory fixture, including receipt damage after live memory is lost.
use super::*;

fn key(op: &str) -> String {
    format!("directory.progress.{op}")
}

fn checkpoint(local: &Local, op: &str) -> String {
    local
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE operation_id=?1
           AND actor='desktop:main' AND policy='worker.session.public-directory.progress.v1'
           AND decision='bound'",
            [key(op)],
            |r| r.get(0),
        )
        .unwrap()
}

fn change(local: &Local, sql: &str, operation: &str) {
    assert_eq!(
        local
            .f
            .owner
            .store_guard()
            .unwrap()
            .conn
            .execute(sql, [operation])
            .unwrap(),
        1
    );
}

fn failure(local: &Local, sql: &str) {
    local
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(sql)
        .unwrap();
}

fn recovered(local: &Local) -> Value {
    recover(&local.f.owner.store_guard().unwrap().conn, now_ms()).unwrap();
    let rows = history(local);
    private(local, &rows);
    rows
}

#[tokio::test]
async fn r2001_directory_three_pages_survive_recovery_without_reopening_a_choice() {
    let local = directory();
    let (offer, op) = ready(&local, &sessions(&local, 7)).await;
    let mut marks = std::collections::BTreeSet::new();
    assert!(marks.insert(checkpoint(&local, &op)));
    let one = first(&local, &op);
    assert!(marks.insert(checkpoint(&local, &op)));
    let two = local.f.invoke(next(&one)).result.unwrap();
    assert!(marks.insert(checkpoint(&local, &op)));
    let three = local.f.invoke(next(&two)).result.unwrap();
    assert!(marks.insert(checkpoint(&local, &op)));
    for mark in marks {
        let hash = mark.strip_prefix("4.").unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    let rows = recovered(&local);
    assert_eq!(rows[0]["state"], "revoked");
    assert_eq!(rows[0]["pagesReleased"], 3);
    assert!(!local.f.invoke(next(&three)).ok);
    assert!(!local.f.invoke(pick(&two, 1)).ok);
    assert!(!local.f.invoke(list(&op)).ok);
    assert!(owner(&local, approval(&offer)).is_err());
    change(
        &local,
        "DELETE FROM audit_log WHERE operation_id=?1",
        &format!("directory.page.{op}.2"),
    );
    let rows = recovered(&local);
    assert_eq!(rows[0]["state"], "revoked");
    assert_eq!(rows[0]["pagesReleased"], Value::Null);
}

#[tokio::test]
async fn r2002_directory_missing_or_inconsistent_progress_blocks_disclosure_but_allows_withdrawal()
{
    for mode in [
        "legacy", "copy", "digest", "limit", "extra", "actor", "lost",
    ] {
        let local = directory();
        let (_, op) = ready(&local, &sessions(&local, 5)).await;
        let one = first(&local, &op);
        let two = local.f.invoke(next(&one)).result.unwrap();
        let mark = key(&op);
        let page = format!("directory.page.{op}.1");
        match mode {
            "legacy" => change(&local, "DELETE FROM audit_log WHERE operation_id=?1", &mark),
            "copy" => change(&local, "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1", &mark),
            "digest" => change(&local, "UPDATE audit_log SET result=lower(hex(zeroblob(32))) WHERE operation_id=?1", &page),
            "limit" => change(&local, "UPDATE audit_log SET result='4.'||substr(result,3) WHERE operation_id=?1", &mark),
            "extra" => change(&local, "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                SELECT substr(operation_id,1,length(operation_id)-1)||'2',actor,policy,decision,result,created_at
                FROM audit_log WHERE operation_id=?1", &page),
            "actor" => change(&local, "UPDATE audit_log SET actor='worker:cli' WHERE operation_id=?1", &op),
            "lost" => change(&local, "DELETE FROM audit_log WHERE operation_id=?1", &page),
            _ => unreachable!(),
        }
        let before = history(&local);
        assert_eq!(before[0]["pagesReleased"], Value::Null, "{mode}");
        assert!(!local.f.invoke(next(&two)).ok, "{mode}");
        assert!(!local.f.invoke(pick(&one, 1)).ok, "{mode}");
        let cancelled = owner(&local, json!({"type":"cancel","operationId":op})).unwrap();
        assert_eq!(cancelled["status"], "revoked", "{mode}");
        let rows = recovered(&local);
        assert_eq!(rows[0]["state"], "revoked", "{mode}");
        assert_eq!(rows[0]["pagesReleased"], Value::Null, "{mode}");
        if mode == "legacy" {
            let count: i64 = local
                .f
                .owner
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT count(*) FROM audit_log WHERE operation_id=?1",
                    [mark],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(count, 0);
        }
    }
}

#[tokio::test]
async fn r2003_directory_claim_commits_the_exact_prefix_and_cannot_borrow_another_decision() {
    let local = directory();
    let ids = sessions(&local, 5);
    let (_, op) = ready(&local, &ids).await;
    let first_page = first(&local, &op);
    let later = local.f.invoke(next(&first_page)).result.unwrap();
    let before = checkpoint(&local, &op);
    let released = local.f.invoke(pick(&first_page, 1)).result.unwrap();
    assert_eq!(released["profile"]["name"], "Dev · Example 1");
    assert!(!local.f.invoke(next(&later)).ok);
    assert_ne!(checkpoint(&local, &op), before);
    let rows = recovered(&local);
    assert_eq!(rows[0]["state"], "consumed");
    assert_eq!(rows[0]["pagesReleased"], 2);
    let (_, other) = ready(&local, &ids).await;
    let page = first(&local, &other);
    let second = local.f.invoke(next(&page)).result.unwrap();
    // The other approval has identical sources, ceiling, dispatch and length.
    assert_eq!(
        local
            .f
            .owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "UPDATE audit_log SET result=?1 WHERE operation_id IN (?2,?3)",
                params![before, key(&other), key(&op)]
            )
            .unwrap(),
        2
    );
    let rows = history(&local);
    assert_eq!(rows[0]["operationId"], other);
    assert_eq!(rows[1]["operationId"], op);
    assert_eq!(rows[0]["pagesReleased"], Value::Null);
    assert_eq!(rows[1]["pagesReleased"], Value::Null);
    assert!(!local.f.invoke(pick(&page, 0)).ok);
    assert!(!local.f.invoke(next(&second)).ok);
}

#[tokio::test]
async fn r2004_directory_failed_progress_writes_roll_back_and_never_reissue_a_page_or_name() {
    for claim in [false, true] {
        let local = directory();
        let (_, op) = ready(&local, &sessions(&local, 5)).await;
        let one = first(&local, &op);
        let before = checkpoint(&local, &op);
        failure(
            &local,
            "CREATE TEMP TRIGGER break_directory_progress AFTER UPDATE OF result ON audit_log
            WHEN NEW.policy='worker.session.public-directory.progress.v1' AND NEW.result<>'damaged'
            BEGIN UPDATE audit_log SET result='damaged' WHERE id=NEW.id; END;",
        );
        let attempt = if claim { pick(&one, 0) } else { next(&one) };
        assert!(!local.f.invoke(attempt).ok);
        failure(&local, "DROP TRIGGER break_directory_progress;");
        assert_eq!(checkpoint(&local, &op), before);
        let rows = history(&local);
        assert_eq!(rows[0]["state"], "ready");
        assert_eq!(rows[0]["pagesReleased"], 1);
        assert!(!local.f.invoke(next(&one)).ok);
        assert!(!local.f.invoke(pick(&one, 1)).ok);
        assert_eq!(
            owner(&local, json!({"type":"cancel","operationId":op})).unwrap()["status"],
            "revoked"
        );
        assert_eq!(history(&local)[0]["pagesReleased"], 1);
    }
}

#[tokio::test]
async fn r2005_directory_failed_initial_checkpoint_leaves_no_authority_and_requires_fresh_approval()
{
    let local = directory();
    let ids = sessions(&local, 2);
    let offer = owner(&local, planned(&ids)).unwrap();
    failure(
        &local,
        "CREATE TEMP TRIGGER lose_directory_progress AFTER INSERT ON audit_log
        WHEN NEW.policy='worker.session.public-directory.progress.v1'
        BEGIN DELETE FROM audit_log WHERE id=NEW.id; END;",
    );
    assert!(owner(&local, approval(&offer)).is_err());
    failure(&local, "DROP TRIGGER lose_directory_progress;");
    assert_eq!(history(&local), json!([]));
    assert!(owner(&local, approval(&offer)).is_err());
    let (_, op) = ready(&local, &ids).await;
    let page = first(&local, &op);
    assert!(page["nextCursor"].is_null());
    change(&local, "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT substr(operation_id,1,length(operation_id)-1)||'1',actor,policy,decision,result,created_at
         FROM audit_log WHERE operation_id=?1", &format!("directory.page.{op}.0"));
    assert_eq!(history(&local)[0]["pagesReleased"], Value::Null);
    assert!(!local.f.invoke(pick(&page, 0)).ok);
}
