//! Original owner, live lease, real approval slot and SQLite gate over a
//! synthetic checkout. Only ignored hosted tests may actually run language tools.
use super::*;

fn enabled(recipe: Recipe) -> bool {
    if !recipe.available() {
        assert!(recipe.require(recipe.scope(), FILE).is_err());
        return false;
    }
    true
}
fn discovery(sub: &str, command: Value) -> Value {
    json!({"type":"headerDiscovery","discovery":{"subscriptionId":sub,"command":command}})
}
fn begin(sub: &str, recipe: Recipe, limit: usize) -> Value {
    discovery(
        sub,
        json!({"type":"begin","recipe":recipe,"relativePath":FILE,"limit":limit,
        "publicSource":true,"query":inspect(recipe)["query"]}),
    )
}
fn step(sub: &str, row: &Value) -> Value {
    let index = &row["target"]["discovery"];
    let mut next = index["next"].clone();
    next["type"] = json!("read");
    next["indexDigest"] = index["indexDigest"].clone();
    next["review"] = row["review"].clone();
    next["publicHeader"] = json!(true);
    discovery(sub, next)
}
fn finish(sub: &str, row: &Value) -> Value {
    discovery(
        sub,
        json!({"type":"finish","review":row["review"],
        "indexDigest":row["target"]["discovery"]["indexDigest"],"confirmedIndex":true}),
    )
}
fn discard(sub: &str, row: &Value) -> Value {
    discovery(
        sub,
        json!({"type":"discard","review":row["review"],
        "indexDigest":row["target"]["discovery"]["indexDigest"]}),
    )
}
fn scan(f: &Fixture, sub: &str, recipe: Recipe, n: usize) -> Value {
    let mut row = f.command(begin(sub, recipe, n)).unwrap();
    let initial = row["target"]["discovery"]["deadline"].as_i64().unwrap();
    assert_eq!(row["status"], "dependencies");
    assert_eq!(row["subscriptionId"], sub);
    assert_eq!(row["runId"], json!(f.lease.run_id));
    assert_eq!(row["target"]["discovery"]["reviewed"], json!([]));
    let requested = if n == 1 {
        vec!["math.hpp".to_owned()]
    } else {
        files(n)
    };
    for (i, name) in requested.iter().enumerate() {
        let selection = &row["target"]["discovery"];
        assert_eq!(selection["limit"], n);
        assert_eq!(selection["deadline"], initial);
        assert_eq!(selection["reviewed"].as_array().unwrap().len(), i);
        assert_eq!(
            selection["next"],
            json!({"ordinal":i+1,"parent":i,"name":name})
        );
        assert!(row["expiresAtMs"].as_i64().unwrap() <= initial);
        if i + 1 < n {
            assert!(!row.to_string().contains(&requested[i + 1]));
        }
        for forbidden in [
            "unselected.h",
            "compile_commands.json",
            "return total",
            "int main",
            "step0()",
            "return 7",
            "/tmp/",
            "body",
        ] {
            assert!(!row.to_string().contains(forbidden));
        }
        let command = step(sub, &row);
        let next = f.command(command.clone()).unwrap();
        assert!(f.command(command).is_err());
        assert_ne!(next["review"], row["review"]);
        let current = &next["target"]["discovery"];
        assert_ne!(current["indexDigest"], selection["indexDigest"]);
        assert_eq!(current["reviewed"][i]["name"], name.as_str());
        let contents = fs::read(f.tree.join("src").join(name)).unwrap();
        assert_eq!(current["reviewed"][i]["bytes"], contents.len());
        assert_eq!(
            current["reviewed"][i]["sha256"],
            hex::encode(<sha2::Sha256 as sha2::Digest>::digest(contents))
        );
        assert_eq!(current["reviewed"][i]["parent"], i);
        assert_eq!(current["reviewed"][i]["ordinal"], i + 1);
        row = next;
    }
    assert_eq!(row["target"]["discovery"]["next"], Value::Null);
    assert_eq!(history(f), json!([]));
    row
}

#[tokio::test]
async fn r1016_one_to_eight_discovered_inputs_still_need_the_original_exact_header_approval() {
    for recipe in [Recipe::CppDefinition, Recipe::CppReferences] {
        if !enabled(recipe) {
            continue;
        }
        for n in [1, 2, 8] {
            let (f, sub) = if n == 1 {
                fixture(recipe)
            } else {
                project(recipe, n)
            };
            assert_eq!(
                f.owner.subscribe("main").unwrap().settings["headerDiscovery"],
                true
            );
            let complete = scan(&f, &sub, recipe, n);
            let handoff = finish(&sub, &complete);
            let original = f.command(handoff.clone()).unwrap();
            assert!(f.command(handoff).is_err());
            assert_eq!(original["status"], "review");
            assert_ne!(original["review"], complete["review"]);
            let actual = &original["target"];
            assert!(actual.get("discovery").is_none());
            assert_eq!(actual["query"], complete["target"]["query"]);
            assert_eq!(actual["sha256"], complete["target"]["sha256"]);
            let bytes = &complete["target"]["discovery"]["reviewed"];
            if n == 1 {
                assert_eq!(actual["header"]["sha256"], bytes[0]["sha256"]);
                let mut changed = start(&original);
                changed["manifestDigest"] = complete["target"]["discovery"]["indexDigest"].clone();
                assert!(f.command(request(&sub, changed)).is_err());
            } else {
                let confirmed = &actual["headerSet"]["members"];
                for i in 0..n {
                    for key in ["ordinal", "parent", "bytes", "sha256"] {
                        assert_eq!(confirmed[i][key], bytes[i][key]);
                    }
                }
                let mut omitted = confirm(&original);
                omitted["reviewedHeaders"].as_array_mut().unwrap().pop();
                assert!(f.command(set(&sub, omitted)).is_err());
            }
            assert_eq!(history(&f), json!([]));
            let direct = if n == 1 {
                request(&sub, inspect(recipe))
            } else {
                set(&sub, inspect_set(recipe, n))
            };
            let old = f.command(direct).unwrap();
            assert_eq!(old["target"], original["target"]);
            assert_eq!(
                f.command(json!({"type":"dismiss","review":old["review"]}))
                    .unwrap()["status"],
                "dismissed"
            );
            let count:i64=f.owner.store_guard().unwrap().conn.query_row(
                "SELECT COUNT(*) FROM audit_log WHERE actor='desktop:main' AND policy LIKE 'worker.language.discovery.%.v1'
                AND decision='confirmed' AND result='checked' AND operation_id LIKE 'headers.%'",[],|r|r.get(0)).unwrap();
            assert_eq!(count, n as i64 + 1);
        }
    }
}

#[tokio::test]
async fn r1016_only_the_original_main_dispatch_may_consume_a_dependency_and_no_partial_ticket_can_start()
 {
    let recipe = Recipe::CppDefinition;
    if !enabled(recipe) {
        return;
    }
    let (f, sub) = project(recipe, 2);
    let command = begin(&sub, recipe, 2);
    assert!(
        sessions::execute_workspace(f.owner.clone(), "other", f.request(command.clone()))
            .await
            .is_err()
    );
    assert!(
        f.request(command.clone())
            .apply(&f.owner, f.owner.vault_epoch())
            .is_err()
    );
    assert!(f.command(begin(&sub, Recipe::CppRenamePreview, 2)).is_err());
    for cap in [0, 9] {
        let mut bad = command.clone();
        bad["discovery"]["command"]["limit"] = json!(cap);
        assert!(f.command(bad).is_err());
    }
    let mut denied = command.clone();
    denied["discovery"]["command"]["publicSource"] = json!(false);
    assert!(f.command(denied).is_err());
    let first = f.command(command.clone()).unwrap();
    assert!(f.command(command.clone()).is_err());
    let other = f.owner.subscribe("main").unwrap().subscription_id;
    assert!(f.command(step(&other, &first)).is_err());
    assert!(f.command(discard(&other, &first)).is_err());
    assert!(
        f.command(json!({"type":"start","review":first["review"],"confirmed":true}))
            .is_err()
    );
    assert!(
        f.command(json!({"type":"dismiss","review":first["review"]}))
            .is_err()
    );
    let own = f
        .owner
        .worker_sessions
        .reviews
        .lock()
        .unwrap()
        .get(f.lease.dispatch_id.as_ref().unwrap())
        .unwrap()
        .clone();
    assert!(sessions::Operation::new(own).is_err());
    assert!(f.command(finish(&sub, &first)).is_err());
    assert!(f.command(step(&sub, &first)).is_err());
    let current = f.command(command.clone()).unwrap();
    let mut forged = step(&sub, &current);
    forged["discovery"]["command"]["indexDigest"] = json!("0".repeat(64));
    assert!(f.command(forged).is_err());
    let advanced = f.command(step(&sub, &current)).unwrap();
    assert!(f.command(discard(&sub, &current)).is_err());
    let cancel = discard(&sub, &advanced);
    assert_eq!(f.command(cancel.clone()).unwrap()["status"], "discarded");
    assert!(f.command(cancel).is_err());
    assert!(f.command(step(&sub, &advanced)).is_err());
    assert_eq!(history(&f), json!([]));
}

#[tokio::test]
async fn r1016_missing_members_are_proposed_without_stat_until_individually_authorized() {
    let recipe = Recipe::CppReferences;
    if !enabled(recipe) {
        return;
    }
    for missing in [BRIDGE, SECOND] {
        let (f, sub) = project(recipe, 2);
        fs::remove_file(f.tree.join(missing)).unwrap();
        let initial = f.command(begin(&sub, recipe, 2)).unwrap();
        let ready = if missing == BRIDGE {
            initial
        } else {
            f.command(step(&sub, &initial)).unwrap()
        };
        assert_eq!(
            ready["target"]["discovery"]["next"]["name"],
            missing.strip_prefix("src/").unwrap()
        );
        assert!(f.command(step(&sub, &ready)).is_err());
        assert_eq!(history(&f), json!([]));
    }
    let (f, sub) = project(recipe, 2);
    for (key, wrong) in [
        ("name", json!("unselected.h")),
        ("ordinal", json!(2)),
        ("parent", json!(1)),
        ("publicHeader", json!(false)),
    ] {
        let initial = f.command(begin(&sub, recipe, 2)).unwrap();
        let mut injected = step(&sub, &initial);
        injected["discovery"]["command"][key] = wrong;
        assert!(f.command(injected).is_err());
        assert!(f.command(step(&sub, &initial)).is_err());
    }
    let first = f.command(begin(&sub, recipe, 1)).unwrap();
    assert!(f.command(step(&sub, &first)).is_err());
    assert_eq!(history(&f), json!([]));
}

#[tokio::test]
async fn r1016_a_slot_source_member_directory_head_lease_or_subscription_change_prevents_handoff() {
    let recipe = Recipe::CppDefinition;
    if !enabled(recipe) {
        return;
    }
    for mode in [
        "source",
        "header",
        "head",
        "directory",
        "vault",
        "subscription",
        "lease",
        "review",
        "decline",
    ] {
        let (f, sub) = project(recipe, 2);
        let completed = scan(&f, &sub, recipe, 2);
        let mut review = finish(&sub, &completed);
        match mode {
            "source" => change(&f.tree.join(FILE), MAIN),
            "header" => change(&f.tree.join(SECOND), HEADER),
            "head" => fs::write(&f.head, format!("{}\n", "c".repeat(40))).unwrap(),
            "directory" => fs::rename(f.tree.join("src"), f.tree.join("old")).unwrap(),
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "subscription" => assert!(f.owner.unsubscribe(&sub)),
            "lease" => assert_eq!(
                f.owner
                    .leases
                    .revoke_for_dispatch(f.lease.dispatch_id.as_deref().unwrap()),
                1
            ),
            "review" => {
                f.command(set(&sub, inspect_set(recipe, 2))).unwrap();
            }
            "decline" => review["discovery"]["command"]["confirmedIndex"] = json!(false),
            _ => unreachable!(),
        }
        assert!(f.command(review).is_err());
        assert!(f.command(finish(&sub, &completed)).is_err());
        assert!(
            f.owner
                .worker_sessions
                .find(f.lease.dispatch_id.as_ref().unwrap())
                .unwrap()
                .is_none()
        );
    }
}

#[tokio::test]
async fn r1016_expired_or_uncommitted_read_markers_do_not_create_a_usable_review() {
    let recipe = Recipe::CppDefinition;
    if !enabled(recipe) {
        return;
    }
    let (f, sub) = project(recipe, 2);
    let early = f.command(begin(&sub, recipe, 2)).unwrap();
    {
        let mut reviews = f.owner.worker_sessions.reviews.lock().unwrap();
        let expired = reviews
            .remove(f.lease.dispatch_id.as_ref().unwrap())
            .unwrap();
        let mut review = Arc::try_unwrap(expired).ok().unwrap();
        review.expires = now_ms() - 1;
        reviews.insert(review.access.dispatch.clone(), Arc::new(review));
    }
    assert!(f.command(step(&sub, &early)).is_err());
    let current = f.command(begin(&sub, recipe, 2)).unwrap();
    f.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TEMP TRIGGER block_index_audit BEFORE INSERT ON audit_log WHEN NEW.policy='worker.language.discovery.header.v1'
        BEGIN SELECT RAISE(ABORT,'fixture rollback'); END;").unwrap();
    assert!(f.command(step(&sub, &current)).is_err());
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER block_index_audit")
        .unwrap();
    assert!(f.command(step(&sub, &current)).is_err());
    assert_eq!(history(&f), json!([]));
    let again = f.command(begin(&sub, recipe, 2)).unwrap();
    assert_ne!(again["review"], current["review"]);
}

#[path = "header_discovery_hosted.rs"]
mod hosted;
