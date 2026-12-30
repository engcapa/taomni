//! Consent, original worker lease and local receipt checks. There is no
//! Redis connection in these tests. Only the hosted fixture uses TCP.
use super::*;

pub(super) fn selected() -> Value {
    let mut row = redis::entry(false);
    row["id"] = json!("shipping_methods");
    row["principal"] = json!("set_reader");
    row["classification"] = json!("public");
    row["redis"]["rootSha256"] = json!("b".repeat(64));
    row["redis"]["projection"] = json!("setMembers");
    row["redis"]["keys"] = json!(["public_set:shipping"]);
    row["redis"]["publicSet"] =
        json!({"allMembersPublic":true,"members":["standard","express","pickup"]});
    row
}

pub(super) fn decision(review: &Value) -> Value {
    let target = &review["target"];
    json!({"confirmed":true,"allMembersPublic":true,"targetRef":target["targetRef"],
        "setOwner":review["setOwner"],"key":target["redis"]["keys"][0],
        "members":target["redis"]["publicSet"]["members"]})
}

fn setup() -> Fixture {
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    Fixture::setup(selected(), "synthetic-db-value")
}
fn target() -> catalog::Target {
    serde_json::from_value(selected()).unwrap()
}
fn sample(op: &Operation) -> Projection {
    redis::sample_set(&op.approval.token, &target(), &[1, 0, 1])
}

#[test]
fn r886_set_catalog_requires_dedicated_private_credentials_public_enum_and_distinct_instance() {
    let parse = |entry| catalog::parse(&json!([entry]).to_string());
    let original = parse(selected()).unwrap().remove(0);
    assert_eq!(original.scope().action(), REDIS_SET_MEMBERS);
    assert_eq!(original.scope().destination(), "session:redis");
    assert_eq!(original.preview()["redis"], selected()["redis"]);
    assert_eq!(original.preview()["classification"], "public");
    redacted(&original.preview());
    for (path, value) in [
        ("/classification", json!("internal")),
        ("/environment", json!("production")),
        ("/principal", json!("root")),
        ("/principal", json!("default")),
        ("/principal", json!("standard")),
        ("/redis/databaseIndex", json!(1)),
        ("/redis/runId", json!("0".repeat(40))),
        ("/redis/rootSha256", json!("0".repeat(64))),
        ("/redis/rootSha256", Value::Null),
        ("/redis/projection", json!("hashFlags")),
        ("/redis/projection", json!("keys")),
        (
            "/redis/keys",
            json!(["public_set:shipping", "public_set:other"]),
        ),
        ("/redis/keys", json!(["public_set:tenant"])),
        ("/redis/keys", json!(["public_flags:checkout"])),
        ("/redis/publicSet", Value::Null),
        ("/redis/publicSet/allMembersPublic", json!(false)),
        ("/redis/publicSet/members", json!(["pickup", "pickup"])),
        ("/redis/publicSet/members", json!(["private_person"])),
        ("/redis/publicSet/members", json!([])),
        (
            "/redis/publicSet/members",
            json!(["a", "b", "c", "d", "e", "f", "g", "h", "i"]),
        ),
    ] {
        let mut forged = selected();
        *forged.pointer_mut(path).unwrap() = value;
        assert!(parse(forged).is_err(), "{path}");
    }
    let mut reordered = selected();
    reordered["redis"]["publicSet"]["members"]
        .as_array_mut()
        .unwrap()
        .reverse();
    assert_ne!(parse(reordered).unwrap()[0].digest(), original.digest());
    for field in ["rootSha256", "publicSet"] {
        let mut forged = selected();
        forged["redis"].as_object_mut().unwrap().remove(field);
        assert!(parse(forged).is_err());
    }
    for value in [
        Value::Null,
        redis_hash_flows::selected()["redis"]["publicHash"].clone(),
    ] {
        let mut forged = selected();
        forged["redis"]["publicHash"] = value;
        assert!(parse(forged).is_err());
    }
    for mut foreign in [
        redis::entry(true),
        redis::entry(false),
        redis_hash_flows::selected(),
    ] {
        foreign["redis"]["publicSet"] = selected()["redis"]["publicSet"].clone();
        assert!(parse(foreign).is_err());
    }
    for case in 0..6 {
        let mut other = redis::entry(true);
        other["sessionId"] = json!(Uuid::new_v4().to_string());
        other["credentialId"] = json!(Uuid::new_v4().to_string());
        match case {
            0 => other["sessionId"] = json!(SESSION),
            1 => other["credentialId"] = json!(CREDENTIAL),
            2 => other["sessionId"] = json!(CREDENTIAL),
            3 => other["credentialId"] = json!(SESSION),
            4 => other["principal"] = json!("set_reader"),
            _ => {
                other["principal"] = json!("set_reader");
                other["host"] = json!("alias.test");
            }
        }
        assert!(
            catalog::parse(&json!([selected(), other]).to_string()).is_err(),
            "{case}"
        );
    }
}

#[tokio::test]
async fn r886_set_membership_requires_an_exclusive_read_plan_and_a_live_main_subscription() {
    let f = setup();
    assert!(single_plan("Codex", &[REDIS_SET_MEMBERS.into()]).unwrap());
    for other in [
        REDIS_GET,
        REDIS_KEYS,
        REDIS_HASH_FLAGS,
        REDIS_COUNTERS,
        "worktree:write",
        "redis.info_readonly",
    ] {
        assert!(single_plan("Codex", &[other.into(), REDIS_SET_MEMBERS.into()]).is_err());
    }
    let main = f.owner.subscribe("main").unwrap();
    let foreign = f.owner.subscribe("other").unwrap();
    assert_eq!(main.settings["redisSetMembers"], true);
    assert_ne!(main.settings["redisHashFlags"], true);
    assert_ne!(foreign.settings["redisSetMembers"], true);
    assert!(
        execute(f.owner.clone(), "other", f.request(json!({"type":"list"})))
            .await
            .is_err()
    );
    let list = f.command(json!({"type":"list"})).unwrap();
    assert_eq!(list["targets"], json!([target().preview()]));
    redacted(&list);
    for issue in 0..5 {
        let mut proposal =
            json!({"type":"review","targetRef":target().digest(),"route":{"mode":"settings"}});
        match issue {
            0 => {}
            1 => proposal["setOwner"] = json!(foreign.subscription_id),
            2 => proposal["setOwner"] = json!("unknown"),
            3 => proposal["hashOwner"] = json!(main.subscription_id),
            _ => {
                proposal["setOwner"] = json!(main.subscription_id);
                proposal["hashOwner"] = json!(main.subscription_id);
            }
        }
        assert!(f.command(proposal).is_err(), "{issue}");
    }
    let preview = f.review().unwrap();
    assert_eq!(preview["target"], target().preview());
    assert!(preview.get("hashOwner").is_none());
    assert!(preview["setOwner"].is_string());
}

#[tokio::test]
async fn r886_reject_partial_reordered_extra_hash_and_foreign_set_acknowledgements_before_reservation()
 {
    let f = setup();
    let main = f.owner.subscribe("main").unwrap();
    for issue in 0..13 {
        let preview = f.review().unwrap();
        let mut accepted = decision(&preview);
        let mut begin = json!({"type":"start","review":preview["review"],"confirmed":true});
        match issue {
            0 => {}
            1 => accepted["confirmed"] = json!(false),
            2 => accepted["allMembersPublic"] = json!(false),
            3 => accepted["targetRef"] = json!("e".repeat(64)),
            4 => accepted["key"] = json!("public_set:billing"),
            5 => accepted["members"].as_array_mut().unwrap().reverse(),
            6 => accepted["members"] = json!(["standard", "express"]),
            7 => accepted["members"] = json!(["standard", "express", "pickup", "other"]),
            8 => accepted["members"] = json!(["standard", "standard", "pickup"]),
            9 => accepted["setOwner"] = json!(main.subscription_id),
            10 => {
                begin["acknowledgePublicHash"] = json!({"confirmed":true,"targetRef":target().digest(),
                "hashOwner":preview["setOwner"],"key":"public_flags:checkout","fields":["standard"]})
            }
            11 => begin["confirmed"] = json!(false),
            _ => assert!(f.owner.unsubscribe(preview["setOwner"].as_str().unwrap())),
        }
        if issue != 0 {
            begin["acknowledgePublicSet"] = accepted;
        }
        assert!(f.command(begin).is_err(), "{issue}");
        assert!(f.history().as_array().unwrap().is_empty());
    }
    let preview = f.review().unwrap();
    for issue in 0..5 {
        let mut payload = decision(&preview);
        match issue {
            0 => payload = Value::Null,
            1 => payload["fields"] = json!(["standard"]),
            2 => payload["command"] = json!("SSCAN"),
            3 => {
                payload.as_object_mut().unwrap().remove("allMembersPublic");
            }
            _ => payload["cursor"] = json!(0),
        }
        assert!(serde_json::from_value::<Request>(json!({"generation":"g","taskId":f.task,"dispatchId":f.dispatch(),
            "command":{"type":"start","confirmed":true,"review":preview["review"],"acknowledgePublicSet":payload}
        })).is_err());
    }
}

#[tokio::test]
async fn r886_set_approval_cannot_be_spent_twice_or_reserved_after_subscriber_removal() {
    let f = setup();
    for pending in [true, false] {
        let preview = f.review().unwrap();
        let cached = f
            .owner
            .worker_sessions
            .take(
                f.dispatch(),
                &f.task,
                preview["review"].as_str().unwrap(),
                f.owner.vault_epoch(),
            )
            .unwrap();
        if !pending {
            let consent = serde_json::from_value(decision(&preview)).unwrap();
            let approve = || redis::set_approval::confirm(&f.owner, &cached, Some(&consent));
            assert_eq!(approve().unwrap().unwrap(), target().digest());
            assert!(approve().is_err());
            assert!(f.owner.unsubscribe(preview["setOwner"].as_str().unwrap()));
        }
        let op = Operation::new(cached).unwrap();
        assert!(op.start(&f.owner).is_err());
        assert!(
            f.owner
                .worker_sessions
                .find(f.dispatch())
                .unwrap()
                .is_none()
        );
        assert_eq!(f.history(), json!([]));
    }
}

#[tokio::test]
async fn r886_bound_set_projection_delivers_only_the_ordered_bits_once_and_hides_everything_from_status()
 {
    let f = setup();
    let op = f.operation();
    let mut changed = selected();
    changed["redis"]["publicSet"]["members"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let other: catalog::Target = serde_json::from_value(changed).unwrap();
    assert!(op.publish(Projection::Flag(true)).is_err());
    assert!(op.publish(Projection::Keys(vec![0])).is_err());
    assert!(
        op.publish(redis::sample_hash(
            &op.approval.token,
            &target(),
            &[1, 0, 1]
        ))
        .is_err()
    );
    assert!(
        op.publish(redis::sample_set("wrong", &target(), &[1, 0, 1]))
            .is_err()
    );
    assert!(
        op.publish(redis::sample_set(&op.approval.token, &other, &[1, 0, 1]))
            .is_err()
    );
    for bits in [vec![], vec![1, 0], vec![1, 0, 1, 1], vec![1, 2, 1]] {
        assert!(
            op.publish(redis::sample_set(&op.approval.token, &target(), &bits))
                .is_err()
        );
    }
    op.publish(sample(&op)).unwrap();
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    let list = f.invoke(json!({"action":"session.list"})).result.unwrap();
    assert_eq!(status["state"], "ready");
    assert_eq!(status["action"], REDIS_SET_MEMBERS);
    assert_eq!(list["items"], json!([status]));
    let request = json!({"action":REDIS_SET_MEMBERS,"operationId":op.id});
    for action in [
        REDIS_KEYS,
        REDIS_GET,
        REDIS_COUNTERS,
        REDIS_HASH_FLAGS,
        "redis.smembers",
    ] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    for field in [
        "key", "member", "members", "offset", "command", "script", "view", "host", "route",
        "cursor",
    ] {
        let mut invalid = request.clone();
        invalid[field] = json!("other");
        assert!(!f.invoke(invalid).ok);
    }
    let result = f.invoke(request.clone()).result.unwrap();
    assert_eq!(
        result,
        json!({"action":REDIS_SET_MEMBERS,"operationId":op.id,"key":"public_set:shipping",
        "members":[{"member":"standard","present":true},{"member":"express","present":false},{"member":"pickup","present":true}]})
    );
    redacted(&result);
    assert!(!f.invoke(request).ok);
    assert_eq!(f.history()[0]["state"], "consumed");
    for private in [
        "public_set:",
        "standard",
        "express",
        "pickup",
        "set_reader",
        "targetRef",
        r#""members":"#,
        "present",
    ] {
        for value in [&status, &list, &f.history()] {
            assert!(!value.to_string().contains(private), "{private}");
        }
    }
}

#[path = "redis_set_lifecycle.rs"]
mod lifecycle;
