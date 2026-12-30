use super::*;
use crate::orchestration::{
    contract::{CreateRunParams, CreateTaskParams, PrincipalRole},
    scheduler::ClaimedDispatch,
};
use release::Release;
use std::fs;

#[path = "mac_workspace_tests.rs"]
mod mac_workspace_tests;
#[path = "workspace_tests.rs"]
mod workspace_tests;

const OBJECTIVE: &str = "review this example";
const PUBLIC: &str = "public excerpt 你好 ☀\n";
const NAME: &str = "readme-示例.md";

struct Test {
    owner: OrchestrationService,
    pin: Pin,
    root: PathBuf,
    run: String,
    task: String,
    _temp: tempfile::TempDir,
}

impl Test {
    fn new() -> Self {
        Self::mode("windows-lpac-text-v1")
    }

    fn mode(isolation: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let profile = base.join("profile");
        crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
        let root = base.join("project");
        fs::create_dir(&root).unwrap();
        fs::write(root.join(NAME), PUBLIC).unwrap();
        let owner = OrchestrationService::open_persistent(&profile, "generation").unwrap();
        let pin: Pin = serde_json::from_value(json!({
            "name":"local.qa","version":"1.0","isolation":isolation,
            "workerSha256":"a".repeat(64),"cliSha256":"b".repeat(64)
        }))
        .unwrap();
        let now = now_ms();
        let (run,task)=owner.commit(|s|{
            let (run,_)=s.create_run("desktop-human",&CreateRunParams{
                project_id:root.to_str().unwrap().into(),base_ref:"main".into(),
                objective:OBJECTIVE.into(),lead_agent:"acp-v2".into(),policy_ref:None,
            },now)?;
            let commit="a".repeat(40);
            s.conn.execute("UPDATE runs SET pinned_repo_root=project_id,pinned_base_commit=?1 WHERE id=?2",
                params![commit,run]).unwrap();
            let (task,_,_)=s.create_task(&CreateTaskParams{
                run_id:run.clone(),title:"Review".into(),agent_id:"acp-v2".into(),
                parent_task_id:None,depends_on:vec![],branch:None,
                requested_scope:vec!["worktree:read".into()],
                spec:json!({"acpPeerRef":pin.binding(),"phase":"analyze","planOnly":true,
                    "objective":OBJECTIVE,"projectId":root,"baseRef":"main","pinnedBaseCommit":commit})
            },now)?;
            Ok((run,task))
        }).unwrap();
        Self {
            owner,
            pin,
            root,
            run,
            task,
            _temp: temp,
        }
    }

    fn req(&self) -> Request {
        Request {
            generation: self.owner.generation().into(),
            run_id: self.run.clone(),
            task_id: self.task.clone(),
            peer_ref: self.pin.binding(),
            dismiss: None,
        }
    }

    fn select(&self) -> Value {
        let receipt = preview(&self.owner, "main", self.req(), self.pin.clone(), |root| {
            assert_eq!(root, self.root);
            Ok(Some(root.join(NAME)))
        })
        .unwrap();
        assert_eq!(receipt["bytes"], PUBLIC.len());
        assert_eq!(receipt["text"], PUBLIC);
        assert_eq!(receipt["relative"], NAME);
        assert_eq!(
            receipt["digest"],
            hex::encode(Sha256::digest(PUBLIC.as_bytes()))
        );
        assert!(!receipt.to_string().contains("project"));
        json!({"review":receipt["review"],"digest":receipt["digest"],"confirmed":true})
    }

    fn authorize(&self, c: &Value) -> Result<()> {
        self.owner.commit(|s| {
            self.owner.acp_documents.authorize(
                s,
                &self.pin,
                &self.run,
                self.owner.data_dir().unwrap(),
                self.owner.vault_epoch(),
                c,
                now_ms(),
            )
        })
    }

    fn activate(&self) -> ClaimedDispatch {
        self.activate_with(self.select())
    }

    fn activate_with(&self, c: Value) -> ClaimedDispatch {
        let now = now_ms();
        let claim =
            self.owner
                .commit(|s| {
                    self.owner.acp_documents.authorize(
                        s,
                        &self.pin,
                        &self.run,
                        self.owner.data_dir().unwrap(),
                        self.owner.vault_epoch(),
                        &c,
                        now,
                    )?;
                    s.conn.execute(
                "UPDATE tasks SET spec_json=json_set(spec_json,'$.planOnly',json('false'),
                    '$.approvedBy','desktop-human','$.approvedAtMs',?1) WHERE id=?2",
                params![now,self.task]).unwrap();
                    self.pin.record_text_approval(
                        s,
                        &AuthenticatedPrincipal::desktop_human("main", now),
                        &self.run,
                        Some(&["worktree:read".into()]),
                        Some(&json!(self.pin.binding())),
                        now,
                    )?;
                    Ok(s.claim_next(now)?.unwrap())
                })
                .unwrap();
        let lease = self
            .owner
            .leases
            .issue(
                format!("worker:{}", claim.task_id),
                PrincipalRole::Worker,
                self.owner.generation(),
                self.owner.instance_id(),
                Some(claim.run_id.clone()),
                Some(claim.dispatch_id.clone()),
                claim.epoch as u64,
                "cli",
                now,
            )
            .unwrap();
        assert!(lease.expires_at_ms > now);
        claim
    }

    fn build(&self, claim: &ClaimedDispatch) -> Result<(Release, String)> {
        Release::build(
            &self.owner,
            self.owner.vault_epoch(),
            &self.pin,
            claim,
            OBJECTIVE,
        )?
        .ok_or_else(stale)
    }
}

#[test]
fn r221_document_picker_requires_main_current_vault_and_original_single_plan() {
    let t = Test::new();
    let fail = |_: &Path| -> Result<Option<PathBuf>> { panic!("must not open picker") };
    assert!(preview(&t.owner, "detached", t.req(), t.pin.clone(), fail).is_err());
    for i in 0..4 {
        let mut r = t.req();
        match i {
            0 => r.peer_ref.push('a'),
            1 => r.task_id.push('x'),
            2 => r.run_id.push('x'),
            _ => r.generation.push('x'),
        }
        assert!(preview(&t.owner, "main", r, t.pin.clone(), fail).is_err());
    }
    assert!(
        preview(&t.owner, "main", t.req(), t.pin.clone(), |_| {
            assert!(preview(&t.owner, "main", t.req(), t.pin.clone(), fail).is_err());
            Ok(None)
        })
        .unwrap()
        .is_null()
    );
    assert!(
        preview(&t.owner, "main", t.req(), t.pin.clone(), |root| {
            t.owner.on_vault_locked(now_ms())?;
            t.owner.on_vault_unlocked();
            Ok(Some(root.join(NAME)))
        })
        .is_err()
    );
    assert!(t.owner.acp_documents.pending.lock().unwrap().is_empty());
    t.owner
        .store_guard()
        .unwrap()
        .conn
        .execute("UPDATE runs SET coordinator_principal='other'", [])
        .unwrap();
    assert!(preview(&t.owner, "main", t.req(), t.pin.clone(), fail).is_err());
}

#[test]
fn r221_document_accepts_only_bounded_public_utf8_under_the_recorded_root() {
    let t = Test::new();
    let profile = t.owner.data_dir().unwrap();
    let capture = |path: &Path| Source::capture(&t.root, profile, path, 1);
    for name in [
        ".git/config.md",
        "secret.pem",
        "../note.txt",
        "note.txt:stream",
        "con.txt",
        "a\u{202e}b.md",
    ] {
        assert!(capture(&t.root.join(name)).is_err());
    }
    let file = t.root.join(NAME);
    for bytes in [
        vec![],
        vec![0xff],
        vec![b'x'; source::LIMIT + 1],
        b"ok\0after".to_vec(),
        b"public\npassword = TOPSECRET".to_vec(),
        b"before\rafter".to_vec(),
        "hidden\u{2067}text".as_bytes().to_vec(),
        b"Bearer sample-only-not-real".to_vec(),
    ] {
        fs::write(&file, bytes).unwrap();
        assert!(capture(&file).is_err());
    }
    fs::write(&file, vec![b'x'; source::LIMIT]).unwrap();
    assert_eq!(capture(&file).unwrap().1.len(), source::LIMIT);
    assert!(Source::capture(&t.root, &t.root, &file, 1).is_err());
    let original = t.root.join("original.md");
    let (first, _) = capture(&file).unwrap();
    fs::rename(&file, &original).unwrap();
    fs::write(&file, vec![b'x'; source::LIMIT]).unwrap();
    assert!(first.read(&t.root, profile, 1).is_err());
    let link = t.root.join("linked.md");
    fs::hard_link(&file, &link).unwrap();
    assert!(capture(&file).is_err());
    assert!(capture(&link).is_err());
    #[cfg(unix)]
    {
        let alias = t.root.join("alias.md");
        std::os::unix::fs::symlink(&original, &alias).unwrap();
        assert!(capture(&alias).is_err());
        let alias = t.root.join("folder");
        std::os::unix::fs::symlink(&t.root, &alias).unwrap();
        assert!(capture(&alias.join("original.md")).is_err());
    }
}

#[test]
fn r221_review_changes_expiry_and_approval_rollback_leave_no_document_authority() {
    let t = Test::new();
    let first = t.select();
    let c = t.select();
    assert!(t.authorize(&first).is_err());
    for (key, value) in [
        ("confirmed", json!(false)),
        ("digest", json!("b".repeat(64))),
        ("review", json!("fake")),
        ("relative", json!("other.txt")),
    ] {
        let mut bad = c.clone();
        bad[key] = value;
        assert!(t.authorize(&bad).is_err());
    }
    let rolled: Result<()> = t.owner.commit(|s| {
        t.owner.acp_documents.authorize(
            s,
            &t.pin,
            &t.run,
            t.owner.data_dir().unwrap(),
            1,
            &c,
            now_ms(),
        )?;
        assert!(bound(s, &t.task)?.is_some());
        Err(stale())
    });
    assert!(rolled.is_err());
    assert!(
        bound(&t.owner.store_guard().unwrap(), &t.task)
            .unwrap()
            .is_none()
    );
    fs::write(t.root.join(NAME), "new text").unwrap();
    assert!(t.authorize(&c).is_err());
    for review in t.owner.acp_documents.pending.lock().unwrap().values_mut() {
        review.issued -= TTL_MS;
    }
    let id = reference(c["review"].as_str().unwrap());
    assert!(t.owner.acp_documents.lookup(&id, 1, now_ms()).is_err());
    assert!(t.owner.acp_documents.pending.lock().unwrap().is_empty());
}

#[test]
fn r221_document_release_is_single_use_without_path_or_body_in_events_settings_or_backup() {
    let t = Test::new();
    let claim = t.activate();
    let epoch = t.owner.vault_epoch();
    assert!(Release::build(&t.owner, epoch, &t.pin, &claim, "wrong objective").is_err());
    let (frame, block) = t.build(&claim).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&block).unwrap(),
        json!({"untrustedPublicText":PUBLIC})
    );
    assert!(!block.contains(NAME));
    let (duplicate, _) = t.build(&claim).unwrap();
    frame.consume(&t.owner).unwrap();
    assert!(duplicate.consume(&t.owner).is_err());
    assert!(t.build(&claim).is_err());
    let s = t.owner.store_guard().unwrap();
    for table in [
        "SELECT group_concat(value_json) FROM settings",
        "SELECT group_concat(projection_json) FROM events",
    ] {
        let raw: String = s.conn.query_row(table, [], |r| r.get(0)).unwrap();
        assert!(!raw.contains(NAME) && !raw.contains("public excerpt"));
    }
    let count: i64 = s
        .conn
        .query_row(
            "SELECT count(*) FROM events WHERE event_type='dispatch.acp_document'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
    let file = t.root.join("backup.db");
    s.backup_to_path(&file).unwrap();
    let db = rusqlite::Connection::open(&file).unwrap();
    let keys: i64 = db
        .query_row(
            "SELECT count(*) FROM settings WHERE key GLOB 'acp.text.plan.v1.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(keys, 0);
}

#[test]
fn r221_dropping_document_marker_cannot_turn_it_into_an_ordinary_text_plan() {
    let t = Test::new();
    let claim = t.activate();
    let s = t.owner.store_guard().unwrap();
    t.pin.verify_text_plan(&s, &t.task, "acp-v2").unwrap();
    s.conn
        .execute("DELETE FROM settings WHERE key=?1", [key(&t.task)])
        .unwrap();
    assert!(t.pin.verify_text_plan(&s, &t.task, "acp-v2").is_err());
    drop(s);
    assert!(Release::build(&t.owner, 1, &t.pin, &claim, OBJECTIVE).is_err());
}

#[test]
fn r221_document_guard_rechecks_vault_lease_dispatch_grant_and_file_at_write_time() {
    for n in 0..7 {
        let t = Test::new();
        let claim = t.activate();
        let (frame, _) = t.build(&claim).unwrap();
        match n {
            0 => {
                t.owner.on_vault_locked(now_ms()).unwrap();
                t.owner.on_vault_unlocked();
            }
            1 => {
                t.owner.leases.revoke_for_dispatch(&claim.dispatch_id);
            }
            2 => {
                fs::write(t.root.join(NAME), "changed").unwrap();
            }
            3 => {
                t.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("UPDATE dispatches SET fenced_at=1", [])
                    .unwrap();
            }
            4 => {
                t.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("UPDATE runs SET pinned_base_commit='other'", [])
                    .unwrap();
            }
            5 => {
                t.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("UPDATE grants SET revoked_at=1", [])
                    .unwrap();
            }
            _ => t.owner.acp_documents.revoke(),
        }
        assert!(frame.consume(&t.owner).is_err(), "missed case {n}");
        let s = t.owner.store_guard().unwrap();
        assert!(
            !s.conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM events WHERE event_type='dispatch.acp_document')",
                    [],
                    |r| r.get::<_, bool>(0)
                )
                .unwrap()
        );
    }
}

#[test]
fn r221_dismissal_targets_one_pending_ticket_and_never_reopens_the_picker() {
    let t = Test::new();
    let c = t.select();
    let id = reference(c["review"].as_str().unwrap());
    let epoch = t.owner.vault_epoch();
    assert!(
        t.owner
            .acp_documents
            .lookup(&id, epoch + 1, now_ms())
            .is_err()
    );
    assert!(t.owner.acp_documents.lookup(&id, epoch, now_ms()).is_ok());
    for _ in 0..2 {
        let mut dismiss = t.req();
        dismiss.dismiss = Some(c["review"].as_str().unwrap().into());
        assert_eq!(
            preview(&t.owner, "main", dismiss, t.pin.clone(), |_| panic!(
                "unexpected picker"
            ))
            .unwrap(),
            json!({"dismissed":true})
        );
        assert!(t.authorize(&c).is_err());
    }
}

#[test]
fn r221_preflight_refuses_replaced_or_already_released_documents_before_native_spawn() {
    for changed in [false, true] {
        let t = Test::new();
        let claim = t.activate();
        let verify = || {
            before_start(
                &t.owner,
                t.owner.vault_epoch(),
                &t.pin,
                &t.run,
                &t.task,
                &claim.dispatch_id,
            )
        };
        verify().unwrap();
        if changed {
            fs::write(t.root.join(NAME), "different").unwrap();
        } else {
            t.build(&claim).unwrap().0.consume(&t.owner).unwrap();
        }
        assert!(verify().is_err());
    }
}

#[test]
fn r686_the_first_document_receipt_has_no_name_payload_or_authority_to_reopen_a_file() {
    use std::sync::atomic::AtomicBool;
    for mode in ["windows-lpac-text-v1", "macos-wasi-text-v1"] {
        let t = Test::mode(mode);
        let c = t.activate();
        let (input, block) = t.build(&c).unwrap();
        assert!(block.contains("public excerpt"));
        let live = AtomicBool::new(true);
        let initial = input.commit_recorded(&t.owner, &live, None).unwrap();
        let data = json!(initial.evidence);
        assert_eq!(data["kind"], "document");
        assert_eq!(data["files"], 1);
        assert_eq!(data.as_object().unwrap().len(), 3);
        assert!(!data.to_string().contains(NAME) && !data.to_string().contains("public excerpt"));
        fs::rename(t.root.join(NAME), t.root.join("retired")).unwrap();
        let check = || initial.current(&t.owner.store_guard().unwrap(), &t.owner, &c, &t.pin);
        // Continuing the existing public text cannot follow a replacement.
        assert!(check());
        fs::write(t.root.join(NAME), "a completely different document").unwrap();
        assert!(check());
        assert!(input.commit_recorded(&t.owner, &live, None).is_err());
        assert!(t.build(&c).is_err());
        assert!(t.owner.acp_documents.pending.lock().unwrap().is_empty());
        t.owner.on_vault_locked(now_ms()).unwrap();
        assert!(!check());
    }
}
