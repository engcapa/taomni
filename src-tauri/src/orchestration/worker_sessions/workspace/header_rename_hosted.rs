//! Hosted Linux QA only. Real sealed worktree inputs, bwrap, clangd and CLI.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};
use sha2::{Digest, Sha256};

fn require_host() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert!(RENAME.available() && sessions::workspace::header_available());
}

async fn command(f: &Fixture, request: Value) -> Value {
    sessions::execute_workspace(f.owner.clone(), "main", f.request(request))
        .await
        .unwrap()
}

// The test server need only return the two real source uses and the
// definition. Independent protocol tests exercise changes in other headers.
fn translation_unit(n: usize) -> (Fixture, String, Vec<(String, String)>) {
    let (f, sub) = inputs(n);
    let mut originals = vec![(
        FILE.to_string(),
        if n == 1 { SOURCE } else { MAIN }.to_string(),
    )];
    if n > 1 {
        for pair in files(n).windows(2) {
            let path = format!("src/{}", pair[0]);
            let relay = format!("#pragma once\n#include \"{}\"\n", pair[1]);
            fs::write(f.tree.join(&path), &relay).unwrap();
            originals.push((path, relay));
        }
    }
    originals.push((SECOND.to_string(), HEADER.to_string()));
    (f, sub, originals)
}

async fn launch(f: &Fixture, sub: &str, n: usize, discover: bool) -> (String, Value) {
    let review = if discover {
        let mut row = command(f, discovery_preview::begin_review(sub, n)).await;
        for i in 0..n {
            assert_eq!(row["status"], "dependencies");
            assert_eq!(row["target"]["discovery"]["next"]["ordinal"], i + 1);
            assert_eq!(history(f), json!([]));
            row = command(f, discovery_preview::read_next(sub, &row)).await;
        }
        assert_eq!(row["target"]["discovery"]["next"], Value::Null);
        command(f, discovery_preview::finish_review(sub, &row)).await
    } else {
        command(f, preview(sub, select(n))).await
    };
    assert_eq!(
        review["target"]["headerSet"]["members"]
            .as_array()
            .unwrap()
            .len(),
        n
    );
    assert_eq!(history(f), json!([]));
    let start = preview(sub, confirm(&review));
    let started = command(f, start.clone()).await;
    assert!(f.command(start).is_err());
    assert_eq!(started["view"], "publicRename");
    let id = started["operationId"].as_str().unwrap().to_owned();
    timeout(Duration::from_secs(40), async {
        loop {
            let rows = history(f);
            let row = &rows[0];
            assert_eq!(row["view"], "publicRename");
            assert_eq!(row["operationId"], id);
            if row["state"] == "ready" {
                assert_eq!(row["exitCode"], 0);
                return;
            }
            assert_eq!(row["state"], "reading", "{row}");
            sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    let locations = preview(sub, json!({"type":"locations","operationId":id}));
    let projected = command(f, locations).await;
    assert_eq!(projected["status"], "locations");
    assert_eq!(projected["result"]["view"], "publicRename");
    assert_eq!(projected["result"]["query"], review["target"]["query"]);
    (id, projected["result"].clone())
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only. Requires pinned clangd 18, bwrap and matching CLI under UDS"]
async fn orchestration_native_clangd_rename_previews_preserve_all_files_and_allow_one_explicit_lease_claim()
 {
    require_host();
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for (n, discover) in [
        (1, false),
        (2, false),
        (8, false),
        (1, true),
        (2, true),
        (8, true),
    ] {
        let (f, sub, originals) = translation_unit(n);
        let socket = Listener::start(&f.owner).unwrap();
        let (id, body) = launch(&f, &sub, n, discover).await;
        assert_eq!(body["action"], "lsp.rename");
        assert_eq!(body["query"]["dryRun"], true);
        assert_eq!(body["headerDefinition"]["ordinal"], n);
        assert_eq!(
            body["headerDefinition"]["range"]["start"],
            json!({"line":1,"character":11})
        );
        let changes = &body["changes"];
        assert_eq!(changes["source"].as_array().unwrap().len(), 2);
        assert_eq!(changes["headers"].as_array().unwrap().len(), n);
        assert_eq!(
            changes["headers"][n - 1],
            json!([body["headerDefinition"]["range"]])
        );
        for (i, (_, original)) in originals.iter().enumerate() {
            let expected = original.replace("total", "amount");
            assert_eq!(
                body["candidateDigests"][i],
                hex::encode(Sha256::digest(expected.as_bytes()))
            );
            let before = if i == 0 {
                &body["sha256"]
            } else {
                &body["headerDigests"][i - 1]
            };
            assert_eq!(*before, hex::encode(Sha256::digest(original.as_bytes())));
        }
        for old in [
            "rename-preview",
            "definition-with-headers-result",
            "references-with-header-result",
        ] {
            let (code, _, _) = invoke_cli(
                &cli,
                Some(f._temp.path()),
                &[old, "--operation-id", &id],
                Some(&f.lease.token),
            );
            assert_ne!(code, 0);
        }
        let (code, wire, err) = invoke_cli(
            &cli,
            Some(f._temp.path()),
            &["rename-with-headers-preview", "--operation-id", &id],
            Some(&f.lease.token),
        );
        assert_eq!(code, 0);
        assert_eq!(wire["result"], body);
        assert!(
            !f.invoke(json!({"action":"lsp.rename","operationId":id,"view":"publicRename"}))
                .ok
        );
        let history = history(&f);
        assert_eq!(history[0]["state"], "consumed");
        for hidden in [
            "example.cpp",
            "bridge.hpp",
            "math.hpp",
            "unselected.h",
            "/review/",
            "file://",
            "return total",
            "return 7",
            "newText",
            "documentChanges",
        ] {
            assert!(!wire.to_string().contains(hidden) && !err.contains(hidden));
            assert!(!history.to_string().contains(hidden));
        }
        for (path, expected) in originals {
            assert_eq!(fs::read_to_string(f.tree.join(path)).unwrap(), expected);
        }
        socket.stop();
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only. Tests actual revocation and original file identities after clangd returned"]
async fn orchestration_native_clangd_rename_discards_a_ready_preview_when_the_approved_tree_or_authority_changes()
 {
    use std::os::unix::fs::PermissionsExt;
    require_host();
    for mode in [
        "permissions",
        "replacement",
        "subscription",
        "lease",
        "vault",
        "withdraw",
    ] {
        let (f, sub, originals) = translation_unit(2);
        let (id, _) = launch(&f, &sub, 2, false).await;
        let original = f.tree.join(SECOND);
        match mode {
            "permissions" => {
                fs::set_permissions(&original, fs::Permissions::from_mode(0o620)).unwrap()
            }
            "replacement" => change(&original, HEADER),
            "subscription" => assert!(f.owner.unsubscribe(&sub)),
            "lease" => assert_eq!(
                f.owner
                    .leases
                    .revoke_for_dispatch(f.lease.dispatch_id.as_deref().unwrap()),
                1
            ),
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            _ => {
                let withdrawn = command(&f, json!({"type":"cancel","operationId":id})).await;
                assert_eq!(withdrawn["status"], "revoked");
            }
        }
        let again = preview(&sub, json!({"type":"locations","operationId":id}));
        assert!(
            sessions::execute_workspace(f.owner.clone(), "main", f.request(again))
                .await
                .is_err(),
            "{mode}"
        );
        assert!(
            !f.invoke(json!({"action":"lsp.rename","operationId":id,"view":"publicRename"}))
                .ok,
            "{mode}"
        );
        for (path, expected) in originals {
            assert_eq!(fs::read_to_string(f.tree.join(path)).unwrap(), expected);
        }
    }
}
