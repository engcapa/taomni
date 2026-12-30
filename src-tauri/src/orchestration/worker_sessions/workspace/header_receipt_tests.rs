use super::*;

// Open the real decision and ledger, without running, manufacturing or
// publishing a language result. Hosted tests cover the process itself.
#[tokio::test]
async fn r776_header_receipt_lives_only_in_the_exact_approved_dispatch_and_is_retired_on_restart() {
    let recipe = Recipe::CppReferences;
    if !recipe.available() {
        assert!(recipe.require(Scope::References, FILE).is_err());
        return;
    }
    let (f, sub) = fixture(recipe);
    let preview = f.command(request(&sub, inspect(recipe))).unwrap();
    let review = f
        .owner
        .worker_sessions
        .take_for(
            f.lease.dispatch_id.as_deref().unwrap(),
            &f.task,
            preview["review"].as_str().unwrap(),
            f.owner.vault_epoch(),
            COMMAND,
        )
        .unwrap();
    let input = review.input().ok().unwrap();
    input
        .confirm_pair(
            &sub,
            preview["target"]["header"]["manifestDigest"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
    let op = sessions::Operation::new(review.clone()).unwrap();
    op.start(&f.owner).unwrap();
    assert!(
        input
            .confirm_pair(
                &sub,
                preview["target"]["header"]["manifestDigest"]
                    .as_str()
                    .unwrap()
            )
            .is_err()
    );
    assert!(op.ensure_current().is_ok());
    let row = history(&f)[0].clone();
    assert_eq!(row["view"], "publicHeader");
    assert_eq!(row["state"], "reading");
    assert!(row["exitCode"].is_null());
    let check = request(&sub, json!({"type":"locations","operationId":op.id}));
    assert!(f.command(check.clone()).is_err());
    assert!(
        !f.invoke(json!({"action":"lsp.references","operationId":op.id}))
            .ok
    );
    assert!(
        !f.invoke(json!({"action":"lsp.references","operationId":op.id,"view":"publicHeader"}))
            .ok
    );
    assert!(op.ensure_current().is_ok());
    {
        let store = f.owner.store_guard().unwrap();
        let query = || {
            store
                .conn
                .query_row(
                    "SELECT policy, result FROM audit_log WHERE operation_id=?1",
                    [&op.id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .unwrap()
        };
        assert_eq!(
            query(),
            (
                "worker.language.header.references.v1".to_owned(),
                "reading".into()
            )
        );
        sessions::recover(&store.conn, now_ms()).unwrap();
        sessions::recover(&store.conn, now_ms()).unwrap();
        assert_eq!(
            query(),
            (
                "worker.language.header.references.v1".to_owned(),
                "interrupted".to_owned()
            )
        );
    }
    assert!(op.ensure_current().is_err());
    assert!(f.command(check).is_err());
    assert_eq!(history(&f)[0]["state"], "interrupted");
    assert!(!history(&f).to_string().contains("math.hpp"));
    f.owner.worker_sessions.release(&op);
}
