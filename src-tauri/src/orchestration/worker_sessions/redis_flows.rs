use super::*;

#[tokio::test]
async fn r136_redis_isolates_list_and_single_boolean_grants_and_revokes_on_restart() {
    for flag in [false, true] {
        let target = redis::entry(flag);
        let alternate = redis::entry(!flag);
        catalog::CATALOG.set(Some(json!([target, alternate]).to_string()));
        let f = Fixture::setup(target.clone(), "synthetic-db-value");
        let list = f.command(json!({"type":"list"})).unwrap();
        redacted(&list);
        assert_eq!(list["targets"].as_array().unwrap().len(), 1);
        assert_eq!(list["targets"][0]["redis"], target["redis"]);
        let alternate_ref = catalog::configured().unwrap()[1].digest();
        assert!(
            f.command(json!({"type":"review","targetRef":alternate_ref,"route":{"mode":"direct"}}))
                .is_err()
        );
        let op = f.operation();
        let action = if flag { REDIS_GET } else { REDIS_KEYS };
        let other = if flag { REDIS_KEYS } else { REDIS_GET };
        let read = json!({"action":action,"operationId":op.id});
        op.publish(if flag {
            Projection::Flag(true)
        } else {
            Projection::Keys(vec![0])
        })
        .unwrap();
        assert!(!f.invoke(json!({"action":other,"operationId":op.id})).ok);
        assert!(
            !f.invoke(json!({"action":action,"operationId":op.id,"key":"any"}))
                .ok
        );
        let value = f.invoke(read.clone()).result.unwrap();
        redacted(&value);
        assert_eq!(value["action"], action);
        assert!(!value.to_string().contains("unused"));
        assert!(!value.to_string().contains("flag_reader"));
        if flag {
            assert_eq!(value["value"], true)
        } else {
            assert_eq!(value["keys"], json!(["qa_flags:review"]))
        }
        assert!(!f.invoke(read).ok);
        let history = f.history();
        assert_eq!(history[0]["state"], "consumed");
        assert!(!history.to_string().contains("qa_flags"));
        let current = f.operation();
        let mut restarted = target;
        restarted["redis"]["runId"] = json!("b".repeat(40));
        catalog::CATALOG.set(Some(json!([restarted]).to_string()));
        assert!(current.ensure_current().is_err());
        current.finish("revoked");
        f.db.execute(
            "UPDATE sessions SET options_json=json_set(options_json,'$.dbRedisIndex','1')",
            [],
        )
        .unwrap();
        assert!(f.review().is_err());
    }
}
