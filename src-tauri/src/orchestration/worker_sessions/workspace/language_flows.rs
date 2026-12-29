use super::*;
use sessions::workspace::language::PROGRAM;

const CPP: &str = "int main() {\n  int total = 1;\n  return total;\n}\n";
const SOURCE: &str = "sample.cpp";

fn inspector(recipe: Recipe) -> Value {
    let mut query = json!({"identifier":"total","position":{"line":2,"character":9},"dryRun":recipe.scope()==Scope::Rename});
    if recipe.scope() == Scope::Rename {
        query["replacement"] = json!("amount");
    }
    json!({"type":"inspect","relativePath":SOURCE,"recipe":recipe,"query":query})
}

#[tokio::test]
async fn r274_language_scope_cannot_be_inferred_from_a_build_or_missing_program() {
    for recipe in [
        Recipe::CppDefinition,
        Recipe::CppReferences,
        Recipe::CppRenamePreview,
    ] {
        let scope = recipe.scope();
        assert!(scope.language() && scope.workspace());
        assert_eq!(scope.destination(), "local:language");
        assert_eq!(recipe.program(), PROGRAM);
        assert_eq!(Scope::from_action(scope.action()), Some(scope));
        assert!(recipe.require(Scope::Build, SOURCE).is_err());
        assert!(recipe.require(scope, "other.c").is_err());
        assert!(recipe.require(scope, "../source.cpp").is_err());
        assert!(recipe.arguments().contains(&"--enable-config=0"));
        assert!(recipe.arguments().contains(&"--background-index=0"));
        assert!(
            sessions::single_plan("Codex", &[scope.action().into(), "workspace.build".into()])
                .is_err()
        );
        assert!(
            sessions::single_plan("Codex", &[scope.action().into()]).is_ok() == recipe.available()
        );
        if !recipe.available() {
            assert!(sessions::workspace::recipes(scope).is_empty());
            continue;
        }
        let f = Fixture::new(scope);
        fs::write(f.tree.join(SOURCE), CPP).unwrap();
        let mut wrong = inspector(recipe);
        wrong["query"]["identifier"] = json!("other");
        assert!(f.command(wrong).is_err());
        let mismatched = inspector(if scope == Scope::References {
            Recipe::CppDefinition
        } else {
            Recipe::CppReferences
        });
        assert!(f.command(mismatched).is_err());
        let inspect = inspector(recipe);
        assert!(
            sessions::execute_workspace(f.owner.clone(), "other", f.request(inspect.clone()))
                .await
                .is_err()
        );
        let view = f.command(inspect.clone()).unwrap();
        assert_eq!(view["target"]["query"], inspect["query"]);
        assert!(!view.to_string().contains("return total"));
        let start = json!({"type":"start","review":view["review"],"confirmed":true});
        fs::write(f.tree.join(SOURCE), "int different;\n").unwrap();
        assert!(f.command(start).is_err());
        assert_eq!(
            f.command(json!({"type":"history"})).unwrap()["items"],
            json!([])
        );
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only, requires clangd 18, user namespaces, matching CLI and isolated socket"]
async fn orchestration_native_language_locations_and_rename_preview_never_edit_the_worktree() {
    use crate::orchestration::{cli_test::invoke_cli, listener::Listener};
    use tokio::time::{Duration, sleep, timeout};
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for (recipe, cmd, expected) in [
        (Recipe::CppDefinition, "definition-result", 1),
        (Recipe::CppReferences, "references-result", 2),
        (Recipe::CppRenamePreview, "rename-preview", 2),
    ] {
        assert!(recipe.available());
        let f = Fixture::new(recipe.scope());
        let socket = Listener::start(&f.owner).unwrap();
        let original = f.tree.join(SOURCE);
        fs::write(&original, CPP).unwrap();
        fs::write(
            f.tree.join(".clangd"),
            "CompileFlags:\n  Add: [-Dtotal=not_selected]\n",
        )
        .unwrap();
        let input = inspector(recipe);
        let view = sessions::execute_workspace(f.owner.clone(), "main", f.request(input.clone()))
            .await
            .unwrap();
        assert_eq!(view["target"]["query"], input["query"]);
        let start = json!({"type":"start","review":view["review"],"confirmed":true});
        let started =
            sessions::execute_workspace(f.owner.clone(), "main", f.request(start.clone()))
                .await
                .unwrap();
        let id = started["operationId"].as_str().unwrap();
        assert!(f.command(start).is_err());
        timeout(Duration::from_secs(38), async {
            loop {
                let record = f.command(json!({"type":"history"})).unwrap();
                assert!(
                    !record.to_string().contains("total") && !record.to_string().contains(SOURCE)
                );
                let row = &record["items"][0];
                assert_eq!(row["operationId"], id);
                assert_eq!(row["action"], recipe.scope().action());
                if row["state"] == "ready" {
                    assert_eq!(row["exitCode"], 0);
                    break;
                }
                assert_eq!(row["state"], "reading", "{row}");
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        let run = |name: &str| {
            invoke_cli(
                &cli,
                Some(f._temp.path()),
                &[name, "--operation-id", id],
                Some(&f.lease.token),
            )
        };
        assert_ne!(run("build-result").0, 0);
        let (code, reply, errors) = run(cmd);
        assert_eq!(code, 0, "{reply}");
        assert!(!errors.contains(SOURCE));
        let body = &reply["result"];
        assert_eq!(body["query"], input["query"]);
        assert_eq!(body["action"], recipe.scope().action());
        assert_eq!(body["sha256"], view["target"]["sha256"]);
        assert_eq!(body["ranges"].as_array().unwrap().len(), expected);
        assert_eq!(body["ranges"][0]["start"], json!({"line":1,"character":6}));
        if expected == 2 {
            assert_eq!(body["ranges"][1]["start"], input["query"]["position"]);
        }
        assert!(!body.to_string().contains("return total") && !body.to_string().contains("file:"));
        assert_ne!(run(cmd).0, 0);
        assert_eq!(fs::read_to_string(original).unwrap(), CPP);
        assert_eq!(
            f.command(json!({"type":"history"})).unwrap()["items"][0]["state"],
            "consumed"
        );
        socket.stop();
    }
}
