//! In-process ownership and Worker broker checks. No network or subprocess.
use super::*;

pub(super) fn selected() -> Value {
    let mut row = redis::entry(false);
    row["id"] = json!("build_metrics");
    row["principal"] = json!("score_reader");
    row["classification"] = json!("public");
    row["redis"]["rootSha256"] = json!("b".repeat(64));
    row["redis"]["projection"] = json!("publicScores");
    row["redis"]["keys"] = json!(["public_scores:builds"]);
    row["redis"]["publicScores"] = json!({"allScoresPublic":true,"members":[
        {"name":"linux_fast","alias":"cedar"},
        {"name":"mac_stable","alias":"alder"},
        {"name":"win_preview","alias":"elm"}
    ]});
    row
}

pub(super) fn decision(review: &Value) -> Value {
    let target = &review["target"];
    json!({"confirmed":true,"allScoresPublic":true,"aliasesOnly":true,"targetRef":target["targetRef"],
        "scoreOwner":review["scoreOwner"],"key":target["redis"]["keys"][0],
        "members":target["redis"]["publicScores"]["members"]})
}

fn setup() -> Fixture {
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    Fixture::setup(selected(), "synthetic-db-value")
}

fn target() -> catalog::Target {
    serde_json::from_value(selected()).unwrap()
}

fn sample(op: &Operation) -> Projection {
    redis::scores::sample(&op.approval.token, &target(), &[i32::MIN, 0, i32::MAX])
}

fn claim(op: &Operation) -> Value {
    json!({"action":REDIS_PUBLIC_SCORES,"operationId":op.id})
}

#[test]
fn r1386_score_catalog_requires_public_complete_dedicated_instance_and_exact_member_alias_pairs() {
    let parse = |entry| catalog::parse(&json!([entry]).to_string());
    let original = parse(selected()).unwrap().remove(0);
    assert_eq!(original.scope().action(), REDIS_PUBLIC_SCORES);
    assert_eq!(original.scope().destination(), "session:redis");
    assert_eq!(original.preview()["redis"], selected()["redis"]);
    redacted(&original.preview());
    for (path, value) in [
        ("/classification", json!("internal")),
        ("/environment", json!("production")),
        ("/principal", json!("default")),
        ("/principal", json!("administrator")),
        ("/principal", json!("cedar")),
        ("/principal", json!("linux_fast")),
        ("/id", json!("elm")),
        ("/host", json!("alder.test")),
        ("/redis/databaseIndex", json!(2)),
        ("/redis/runId", json!("0".repeat(40))),
        ("/redis/rootSha256", json!("0".repeat(64))),
        ("/redis/serverVersion", json!("8.1.1")),
        (
            "/redis/keys",
            json!(["public_scores:builds", "public_scores:extra"]),
        ),
        ("/redis/projection", json!("setMembers")),
        ("/redis/projection", json!("keys")),
        ("/redis/publicScores", Value::Null),
        ("/redis/publicScores/allScoresPublic", json!(false)),
        ("/redis/publicScores/members", json!([])),
        (
            "/redis/publicScores/members/0",
            json!({"name":"valid","alias":"poplar","value":1}),
        ),
        ("/redis/publicScores/members/0/name", json!("mac_stable")),
        ("/redis/publicScores/members/0/name", json!("paid_salary")),
        ("/redis/publicScores/members/0/alias", json!("win_preview")),
        ("/redis/publicScores/members/0/alias", json!("cedar:extra")),
        ("/redis/publicScores/members/0/alias", json!("alder")),
    ] {
        let mut changed = selected();
        *changed.pointer_mut(path).unwrap() = value;
        assert!(parse(changed).is_err(), "{path}");
    }
    for field in ["publicScores", "rootSha256"] {
        let mut changed = selected();
        changed["redis"].as_object_mut().unwrap().remove(field);
        assert!(parse(changed).is_err());
    }
    for (field, extra) in [
        (
            "publicSet",
            redis_set_flows::selected()["redis"]["publicSet"].clone(),
        ),
        (
            "publicHash",
            redis_hash_flows::selected()["redis"]["publicHash"].clone(),
        ),
    ] {
        let mut changed = selected();
        changed["redis"][field] = extra;
        assert!(parse(changed).is_err());
    }
    for mut old in [
        redis::entry(true),
        redis_set_flows::selected(),
        redis_hash_flows::selected(),
    ] {
        parse(old.clone()).unwrap();
        for extra in [Value::Null, selected()["redis"]["publicScores"].clone()] {
            old["redis"]["publicScores"] = extra;
            assert!(parse(old.clone()).is_err());
        }
    }
}

#[test]
fn r1386_score_catalog_rejects_shared_credentials_and_binds_order_name_alias_key_and_instance() {
    for issue in 0..6 {
        let mut other = redis::entry(true);
        other["sessionId"] = json!(Uuid::new_v4().to_string());
        other["credentialId"] = json!(Uuid::new_v4().to_string());
        match issue {
            0 => other["sessionId"] = json!(SESSION),
            1 => other["sessionId"] = json!(CREDENTIAL),
            2 => other["credentialId"] = json!(SESSION),
            3 => other["credentialId"] = json!(CREDENTIAL),
            4 => other["principal"] = json!("score_reader"),
            _ => {
                other["host"] = json!("alias.test");
                other["principal"] = json!("score_reader");
            }
        }
        assert!(
            catalog::parse(&json!([selected(), other]).to_string()).is_err(),
            "{issue}"
        );
    }
    for edit in ["order", "name", "alias", "key", "instance"] {
        let changed = catalog::parse(&json!([changed(edit)]).to_string())
            .unwrap()
            .remove(0);
        assert_ne!(target().digest(), changed.digest());
    }
}

fn changed(edit: &str) -> Value {
    let mut row = selected();
    let pin = &mut row["redis"];
    match edit {
        "name" => pin["publicScores"]["members"][0]["name"] = json!("linux_debug"),
        "alias" => pin["publicScores"]["members"][1]["alias"] = json!("birch"),
        "key" => pin["keys"] = json!(["public_scores:releases"]),
        "instance" => pin["runId"] = json!("f".repeat(40)),
        "order" => pin["publicScores"]["members"]
            .as_array_mut()
            .unwrap()
            .reverse(),
        _ => panic!("unsupported change"),
    }
    row
}

#[test]
fn r1386_score_owner_mapping_does_not_reinterpret_any_existing_selection() {
    let scopes = [
        Scope::RedisHashFlags,
        Scope::RedisSetMembers,
        Scope::RedisPublicScores,
        Scope::PostgresForeignKey,
        Scope::PostgresStats,
        Scope::MariaColumns,
        Scope::PanweiColumns,
        Scope::ClickhouseColumns,
        Scope::StarrocksColumns,
        Scope::TrinoColumns,
        Scope::PrestoColumns,
        Scope::SqlserverColumns,
        Scope::OracleColumns,
        Scope::HbaseFlags,
        Scope::ObjectPaths,
    ];
    for requested in scopes {
        assert!(selection_approval::original(requested, []).is_err());
        for supplied in scopes {
            let fields = scopes.map(|scope| (scope, (scope == supplied).then(|| "s".to_owned())));
            let result = selection_approval::original(requested, fields);
            assert_eq!(result.is_ok(), requested == supplied);
            assert!(
                selection_approval::original(
                    requested,
                    [(requested, Some("s".into())), (supplied, Some("s".into()))]
                )
                .is_err()
            );
        }
    }
}

#[tokio::test]
async fn r1386_score_review_is_exclusive_to_the_original_main_subscription_and_separate_permission()
{
    let f = setup();
    assert!(single_plan("Codex", &[REDIS_PUBLIC_SCORES.into()]).unwrap());
    for other in [
        REDIS_GET,
        REDIS_KEYS,
        REDIS_SET_MEMBERS,
        REDIS_HASH_FLAGS,
        REDIS_COUNTERS,
        "worktree:write",
        "redis.zrange",
    ] {
        assert!(single_plan("Codex", &[other.into(), REDIS_PUBLIC_SCORES.into()]).is_err());
    }
    let main = f.owner.subscribe("main").unwrap();
    let foreign = f.owner.subscribe("other").unwrap();
    assert_eq!(main.settings["redisPublicScores"], true);
    assert_ne!(main.settings["redisSetMembers"], true);
    assert_ne!(foreign.settings["redisPublicScores"], true);
    assert!(
        execute(f.owner.clone(), "other", f.request(json!({"type":"list"})))
            .await
            .is_err()
    );
    let list = f.command(json!({"type":"list"})).unwrap();
    assert_eq!(list["targets"], json!([target().preview()]));
    redacted(&list);
    // A malformed command never reaches apply. Keep those checks on the
    // production decoder and only use the typed helper for valid wire shapes.
    let malformed = |cmd: Value| {
        let request =
            json!({"generation":"g","taskId":f.task,"dispatchId":f.dispatch(),"command":cmd});
        assert!(serde_json::from_value::<Request>(request).is_err());
    };
    for invalid in [Value::Null, json!(0), json!(true), json!([]), json!({})] {
        malformed(
            json!({"type":"review","route":list["route"],"targetRef":target().digest(),"scoreOwner":invalid}),
        );
    }
    for random in [json!("unknown"), json!(foreign.subscription_id)] {
        assert!(f.command(json!({"type":"review","route":list["route"],"targetRef":target().digest(),"scoreOwner":random})).is_err());
    }
    for mixed in [false, true] {
        let mut input =
            json!({"type":"review","route":list["route"],"targetRef":target().digest()});
        if mixed {
            input["scoreOwner"] = json!(main.subscription_id);
        } else {
            assert!(f.command(input.clone()).is_err());
        }
        for owner in ["setOwner", "hashOwner", "pathsOwner", "flagsOwner"] {
            let mut other = input.clone();
            other[owner] = json!(main.subscription_id);
            assert!(f.command(other).is_err());
        }
        input["unknownOwner"] = json!(main.subscription_id);
        malformed(input);
    }
    let review = f.review().unwrap();
    assert_eq!(review["target"], target().preview());
    assert!(review["scoreOwner"].is_string());
    assert!(review.get("setOwner").is_none());
}

#[tokio::test]
async fn r1386_score_confirm_rejects_wrong_subscriber_partial_mapping_duplicate_and_second_approval()
 {
    let f = setup();
    let extra = f.owner.subscribe("main").unwrap();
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
    assert!(redis::scores::confirm(&f.owner, &cached, None).is_err());
    for issue in 0..12 {
        let mut input = decision(&preview);
        match issue {
            0 => input["confirmed"] = json!(false),
            1 => input["aliasesOnly"] = json!(false),
            2 => input["allScoresPublic"] = json!(false),
            3 => input["scoreOwner"] = json!(extra.subscription_id),
            4 => input["key"] = json!("public_scores:releases"),
            5 => input["targetRef"] = json!("c".repeat(64)),
            6 => input["members"].as_array_mut().unwrap().reverse(),
            7 => {
                input["members"].as_array_mut().unwrap().pop();
            }
            8 => input["members"][0]["name"] = json!("other"),
            9 => input["members"][1]["alias"] = json!("other"),
            10 => input["members"][2] = input["members"][0].clone(),
            _ => input["members"][0]["value"] = json!(22),
        }
        match serde_json::from_value::<redis::scores::Consent>(input) {
            Ok(value) => assert!(
                redis::scores::confirm(&f.owner, &cached, Some(&value)).is_err(),
                "{issue}"
            ),
            Err(_) => assert_eq!(issue, 11),
        }
    }
    let good = serde_json::from_value(decision(&preview)).unwrap();
    let consent = || redis::scores::confirm(&f.owner, &cached, Some(&good));
    assert_eq!(consent().unwrap(), Some(target().digest()));
    assert!(consent().is_err());
    assert!(f.owner.unsubscribe(preview["scoreOwner"].as_str().unwrap()));
    let op = Operation::new(cached).unwrap();
    assert!(op.start(&f.owner).is_err());
    assert!(
        f.owner
            .worker_sessions
            .find(f.dispatch())
            .unwrap()
            .is_none()
    );
}

#[path = "redis_score_lifecycle.rs"]
mod lifecycle;
