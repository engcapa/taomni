//! Real scoped plans, private source reads, approval withdrawal and
//! single-use session receipts. No child process is started by these tests.
use super::*;
use std::os::unix::fs::symlink;

fn files(f: &Fixture) {
    fs::create_dir(f.tree.join("pkg")).unwrap();
    fs::write(f.tree.join("pkg/__init__.py"), "# package\n").unwrap();
    fs::write(f.tree.join("pkg/calc.py"), "n = 42\n").unwrap();
}

fn inspect(f: &Fixture) -> Value {
    f.command(
        json!({"type":"inspect","relativePath":INPUT,"recipe":"python-suite",
        "projectFiles":["pkg/__init__.py","pkg/calc.py"]}),
    )
    .unwrap()
}

fn command(p: &Value) -> Value {
    json!({"type":"start","confirmed":true,"review":p["review"],"projectDigest":p["target"]["project"]["sha256"]})
}

#[tokio::test]
async fn r416_review_binds_each_name_order_hash_entry_and_permission_separately() {
    if !Recipe::PythonSuite.available() {
        assert!(
            Recipe::PythonSuite
                .require(Scope::ProjectTest, INPUT)
                .is_err()
        );
        return;
    }
    let f = Fixture::new(Scope::ProjectTest);
    files(&f);
    for recipe in [
        "python-tests",
        "python-bytecode",
        "python-modules",
        "node-suite",
    ] {
        assert!(f.command(json!({"type":"inspect","relativePath":INPUT,"recipe":recipe,"projectFiles":["pkg/calc.py"]})).is_err());
    }
    assert!(f.inspect(Recipe::PythonSuite).is_err());
    let p = inspect(&f);
    let project = &p["target"]["project"];
    assert_eq!(project["files"][1]["relativePath"], "pkg/calc.py");
    assert_eq!(project["files"][1]["input"], "/review/pkg/calc.py");
    assert_eq!(project["files"][1]["bytes"], 7);
    assert_eq!(project["bytes"], CODE.len() + 17);
    assert_eq!(project["sha256"].as_str().unwrap().len(), 64);
    assert!(!p.to_string().contains("n = 42"));
    assert!(!p.to_string().contains(f.tree.to_str().unwrap()));
    let start = command(&p);
    let mut invalid = start.clone();
    invalid["projectDigest"] = json!("b".repeat(64));
    assert!(f.command(invalid).is_err());
    assert!(f.command(start).is_err());
    let p = inspect(&f);
    assert!(
        f.command(json!({"type":"start","review":p["review"],"confirmed":true}))
            .is_err()
    );
    let p = inspect(&f);
    assert!(
        f.command(json!({"type":"dismiss","review":p["review"]}))
            .is_ok()
    );
    let reversed = f
        .command(
            json!({"type":"inspect","relativePath":INPUT,"recipe":"python-suite",
        "projectFiles":["pkg/calc.py","pkg/__init__.py"]}),
        )
        .unwrap();
    assert_ne!(project["sha256"], reversed["target"]["project"]["sha256"]);
    assert!(f.command(command(&p)).is_err());
    assert_eq!(
        f.command(json!({"type":"history"})).unwrap()["items"],
        json!([])
    );
}

#[tokio::test]
async fn r416_source_swap_replacement_alias_and_vault_change_block_launch() {
    if !Recipe::PythonSuite.available() {
        assert!(
            Recipe::PythonSuite
                .require(Scope::ProjectTest, INPUT)
                .is_err()
        );
        return;
    }
    let f = Fixture::new(Scope::ProjectTest);
    files(&f);
    let path = f.tree.join("pkg/calc.py");
    let p = inspect(&f);
    fs::write(&path, "n = 43\n").unwrap();
    assert!(f.command(command(&p)).is_err());
    let p = inspect(&f);
    fs::rename(&path, f.tree.join("saved")).unwrap();
    fs::write(&path, "n = 43\n").unwrap();
    assert!(f.command(command(&p)).is_err());
    let p = inspect(&f);
    fs::remove_file(&path).unwrap();
    symlink(f.tree.join("saved"), &path).unwrap();
    assert!(f.command(command(&p)).is_err());
    fs::remove_file(&path).unwrap();
    fs::rename(f.tree.join("saved"), &path).unwrap();
    let p = inspect(&f);
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(f.command(command(&p)).is_err());
    assert!(
        sessions::receipts::jobs(&f.owner.store_guard().unwrap(), &f.task)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn r416_project_receipts_are_one_use_and_cannot_disclose_inputs_or_claim_a_different_recipe()
{
    if !Recipe::PythonSuite.available() {
        assert!(
            Recipe::PythonSuite
                .require(Scope::ProjectTest, INPUT)
                .is_err()
        );
        return;
    }
    let f = Fixture::new(Scope::ProjectTest);
    files(&f);
    let p = inspect(&f);
    let review = f
        .owner
        .worker_sessions
        .take_for(
            f.lease.dispatch_id.as_deref().unwrap(),
            &f.task,
            p["review"].as_str().unwrap(),
            f.owner.vault_epoch(),
            COMMAND,
        )
        .unwrap();
    assert_eq!(
        review.resource.project_digest().unwrap(),
        p["target"]["project"]["sha256"].as_str().unwrap()
    );
    let input = review.input().unwrap();
    let frozen = input.additional(f.owner.vault_epoch()).unwrap();
    assert_eq!(frozen.len(), 2);
    assert_eq!(frozen[1].0, "/review/pkg/calc.py");
    assert_eq!(frozen[1].1.as_slice(), b"n = 42\n");
    let op = sessions::Operation::new(review).unwrap();
    op.start(&f.owner).unwrap();
    let take = json!({"action":"workspace.test_project","operationId":op.id});
    assert!(!f.invoke(take.clone()).ok);
    assert!(
        op.publish(sessions::Projection::Process {
            recipe: Recipe::PythonTests,
            exit: 0
        })
        .is_err()
    );
    assert!(
        op.publish(sessions::Projection::Process {
            recipe: Recipe::PythonModules,
            exit: 0
        })
        .is_err()
    );
    op.publish(sessions::Projection::Process {
        recipe: Recipe::PythonSuite,
        exit: 3,
    })
    .unwrap();
    let history = f.command(json!({"type":"history"})).unwrap();
    assert!(!history.to_string().contains("pkg/"));
    assert_eq!(history["items"][0]["recipe"], "python-suite");
    assert_eq!(
        f.invoke(take.clone()).result.unwrap(),
        json!({"action":"workspace.test_project",
        "operationId":op.id,"recipe":"python-suite","exitCode":3})
    );
    assert!(!f.invoke(take).ok);
}

#[tokio::test]
async fn r416_legacy_single_file_authority_cannot_launch_or_approve_a_project() {
    for (scope, recipe) in [
        (Scope::Build, Recipe::PythonModules),
        (Scope::Test, Recipe::PythonSuite),
    ] {
        assert_ne!(scope.action(), recipe.scope().action());
        assert!(recipe.require(scope, INPUT).is_err());
        assert!(
            sessions::single_plan(
                "Codex",
                &[scope.action().into(), recipe.scope().action().into()]
            )
            .is_err()
        );
        if recipe.available() {
            let f = Fixture::new(scope);
            files(&f);
            let listed = f.command(json!({"type":"list"})).unwrap();
            assert!(
                listed["recipes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|r| r["action"] == scope.action())
            );
            assert!(f.command(json!({"type":"inspect","recipe":recipe,"relativePath":INPUT,"projectFiles":["pkg/calc.py"]})).is_err());
        }
    }
}
