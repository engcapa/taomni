use super::*;
use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn r90_only_fresh_owner_review_can_cancel_staging_or_record_observed_publication() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().canonicalize().unwrap();
    let service = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let tree = profile.join("tree");
    let vault = profile.join("document-undo");
    fs::create_dir(&tree).unwrap();
    crate::orchestration::provider_private::ensure_private_directory(&vault).unwrap();
    let path = tree.join("edit.md");
    let backup = vault.join(".taomni-undo-test");
    for (name, body) in [(&path, "new"), (&backup, "old")] {
        fs::write(name, body).unwrap();
        fs::set_permissions(name, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let digest = |value: &str| hex::encode(Sha256::digest(value.as_bytes()));
    let (task, id) = service
        .commit(|s| {
            let (run, _) = s
                .create_run(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: "project".into(),
                        base_ref: "main".into(),
                        objective: "fixture".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    100,
                )
                .unwrap();
            s.create_task(
                &CreateTaskParams {
                    run_id: run,
                    title: "fixture".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                101,
            )
            .unwrap();
            let claim = s.claim_next(102).unwrap().unwrap();
            s.conn
                .execute(
                    "INSERT INTO worktrees (id,run_id,task_id,repo_root,worktree_path,branch,
              base_commit,owner_dispatch_id,quarantined,created_at)
             VALUES ('wt',?1,?2,?3,?3,'main','0000',?4,0,103)",
                    params![
                        claim.run_id,
                        claim.task_id,
                        tree.to_str().unwrap(),
                        claim.dispatch_id
                    ],
                )
                .unwrap();
            let args = json!({
                "action":"document.edit", "worktreeRoot":tree,
                "path":"edit.md", "expectedSha256":digest("old")
            });
            let mut receipt = json!({"undoBackupPath":backup,"sha256":digest("new")});
            super::super::register(
                s,
                &profile,
                &args,
                "binding",
                &mut receipt,
                Some(&claim.dispatch_id),
                104,
            )?;
            Ok((
                claim.task_id,
                receipt["undoId"].as_str().unwrap().to_string(),
            ))
        })
        .unwrap();
    let held = vault.join(format!(".taomni-recover-{id}"));
    fs::rename(&path, &held).unwrap();
    let epoch = service.capture_request_epoch(COMMAND).unwrap();
    let inspect = || read(&service, "main", epoch, "g", &task).unwrap()["items"][0].clone();
    assert_eq!(inspect()["state"], "staged");
    assert!(inspect()["review"].is_null());
    service
        .commit(|s| {
            s.conn.execute(
            "UPDATE dispatches SET state='settled',slot_held=0,settled_at=105 WHERE task_id=?1",
            [&task],
        ).unwrap();
            Ok(())
        })
        .unwrap();
    let choose = |item: &Value| Decision {
        generation: "g".into(),
        task_id: task.clone(),
        id: id.clone(),
        state: item["state"].as_str().unwrap().into(),
        review: item["review"].as_str().unwrap().into(),
        confirmed: true,
    };
    let stage = inspect();
    assert!(recover(&service, "other", epoch, choose(&stage)).is_err());
    let mut declined = choose(&stage);
    declined.confirmed = false;
    assert!(recover(&service, "main", epoch, declined).is_err());
    fs::write(&path, "outside").unwrap();
    assert!(recover(&service, "main", epoch, choose(&stage)).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "outside");
    fs::remove_file(&path).unwrap();
    assert_eq!(
        recover(&service, "main", epoch, choose(&inspect())).unwrap()["state"],
        "ready"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    assert!(recover(&service, "main", epoch, choose(&stage)).is_err());
    fs::rename(&path, &held).unwrap();
    // An identical interruption after a completed repair needs its own review.
    assert_ne!(inspect()["review"], stage["review"]);
    assert!(recover(&service, "main", epoch, choose(&stage)).is_err());
    assert!(!path.exists());
    fs::rename(&backup, &path).unwrap();
    let published = inspect();
    assert_eq!(published["state"], "published_unrecorded");
    assert!(recover(&service, "main", epoch, choose(&stage)).is_err());
    let recorded = recover(&service, "main", epoch, choose(&published)).unwrap();
    assert_eq!(recorded["state"], "restored");
    assert!(recover(&service, "main", epoch, choose(&published)).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    assert_eq!(fs::read_to_string(&held).unwrap(), "new");
}
