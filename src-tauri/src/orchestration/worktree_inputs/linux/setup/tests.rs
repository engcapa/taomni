//! Finite configuration, audit and ownership tests. No subprocesses.
use super::super::tests::Fixture;
use super::*;
use crate::orchestration::worktrees::parse_and_validate_worktree_config;
const BODY: &str = "example_mode = preview\n";
const SCRIPT: &str = "print('example')\n";
const OUTPUT: &str = "generated.sample";

fn step() -> Value {
    json!({"program":"python3","args":["-I","-B","-S","preview.py"],"relativeCwd":"tools",
        "reviewedOutput":{"isolation":"linux-offline-v1","file":OUTPUT}})
}

fn config(raw: Value) -> Result<Catalog> {
    let (cfg, digest) = parse_and_validate_worktree_config(&raw.to_string())?;
    Catalog::from_config(cfg, digest, "root".into(), "git".into())
}

fn allowed(cmd: Value) -> Result<Catalog> {
    config(json!({"setup":[cmd]}))
}

fn original(f: &Fixture) -> Review {
    let mut r = f.item.clone();
    let c = allowed(step()).unwrap();
    r.catalog.names.clear();
    r.catalog.generators = c.generators;
    r.catalog.config = c.config;
    r.manifest = hash(&(SETUP, &r.plan, &r.catalog)).unwrap();
    r.selected = Stamp {
        file: OUTPUT.into(),
        evidence: "f".repeat(64),
        bytes: SCRIPT.len(),
        sha256: hex::encode(Sha256::digest(SCRIPT)),
    };
    r
}

fn started(f: &Fixture, r: &Review) -> String {
    let id = reference(&Uuid::new_v4().to_string()).unwrap();
    f.owner
        .commit(|s| audit::begin(s, r, &id, now_ms()))
        .unwrap()
}

fn done(f: &Fixture) -> (Review, String) {
    let r = original(f);
    let op = started(f, &r);
    let out = execution::make_output(&r, op.clone(), Zeroizing::new(BODY.to_owned())).unwrap();
    let digest = audit::receipt(&op, recipe(&r).unwrap(), &out.selected).unwrap();
    assert!(verified(&f.owner.store_guard().unwrap(), &out).is_err());
    f.owner
        .commit(|s| audit::finish(s, &op, Ok(&digest)))
        .unwrap();
    assert_eq!(
        verified(&f.owner.store_guard().unwrap(), &out).unwrap(),
        Some(op.clone())
    );
    (out, op)
}

fn permit(f: &Fixture, args: &Value) -> Result<Value> {
    f.owner.commit(|s| {
        decide(
            s,
            &AuthenticatedPrincipal::desktop_human("main", now_ms()),
            args,
            &args["worktreeInput"],
            Writer {
                entries: &f.owner.worktree_inputs,
                epoch: f.item.epoch,
                instance: f.owner.instance_id(),
            },
            now_ms(),
        )
    })
}

fn ready(f: &Fixture) -> (Review, Value) {
    let (item, _) = done(f);
    let review = Uuid::new_v4().to_string();
    let id = reference(&review).unwrap();
    let proof = &item.generated.as_ref().unwrap().proof;
    let args = json!({"decision":"approve","expectedBaseRef":item.plan.base,"expectedProjectId":item.plan.root,
        "runId":item.plan.run,"approvedScope":["worktree:read"],"worktreeInput":{"taskId":item.plan.task,
        "review":review,"manifest":item.manifest,"index":0,"sha256":item.selected.sha256,
        "public":true,"confirmed":true,"generated":proof}});
    f.owner.worktree_inputs.publish(id, item.clone()).unwrap();
    (item, args)
}

#[test]
fn r696_legacy_setup_is_inert_and_only_the_fixed_offline_programs_accept_a_public_output() {
    let mut legacy = step();
    legacy.as_object_mut().unwrap().remove("reviewedOutput");
    assert!(allowed(legacy).unwrap().generators.is_empty());
    let catalog = allowed(step()).unwrap();
    assert_eq!(
        script(&catalog.generators[0]).as_deref(),
        Some("tools/preview.py")
    );
    assert!(catalog.names.is_empty());
    let mut cmd = step();
    cmd["program"] = json!("node");
    cmd["relativeCwd"] = json!(".");
    cmd["args"] = json!(["--no-addons", "report.mjs"]);
    assert_eq!(
        script(&allowed(cmd).unwrap().generators[0]).as_deref(),
        Some("report.mjs")
    );
    let first = step();
    let mut other = first.clone();
    other["reviewedOutput"]["file"] = json!("Generated.sample");
    assert!(config(json!({"setup":[first,other]})).is_err());
    assert!(config(json!({"setup":[first],"copyIgnored":["GENERATED.sample"]})).is_err());
}

#[test]
fn r696_reject_shells_program_paths_script_aliases_credentials_and_ambiguous_sandbox_requests() {
    for field in [
        "program",
        "relativeCwd",
        "args",
        "env",
        "command",
        "reviewedOutput",
    ] {
        let changes = match field {
            "program" => vec![
                json!("sh"),
                json!("/usr/bin/python3"),
                json!("python"),
                json!("python3 "),
            ],
            "relativeCwd" => [
                "",
                "..",
                "a/../a",
                "/bin",
                "a//b",
                "a/./b",
                "a/",
                "../tools",
                "/",
                "a:b",
                "a\\\\b",
                ".git",
                "node_modules",
            ]
            .map(|v| json!(v))
            .to_vec(),
            "args" => vec![
                json!(["-I", "-B", "-S", "../a.py"]),
                json!(["-c", "print('x')"]),
                json!(["-I", "-S", "-B", "a.py"]),
                json!(["-I", "-B", "-S", "a.py", "extra"]),
            ],
            "reviewedOutput" => vec![
                Value::Null,
                json!({"file":"a.sample"}),
                json!({"file":"a.sample","isolation":"local"}),
                json!({"file":"a.sample","isolation":"linux-offline-v1","extra":false}),
            ],
            _ => vec![json!("foreign")],
        };
        for value in changes {
            let mut cmd = step();
            cmd[field] = value;
            assert!(allowed(cmd.clone()).is_err(), "{cmd}");
        }
    }
    for name in [
        "private.sample",
        "secret.example",
        "api_key.sample",
        ".env",
        "vault.example",
        "../out.sample",
        "dir/local.example",
        "a.txt",
        "link",
        "con.sample",
    ] {
        let mut cmd = step();
        cmd["reviewedOutput"]["file"] = json!(name);
        assert!(allowed(cmd).is_err(), "{name}");
    }
}

#[test]
fn r696_command_envelope_rejects_programs_text_extra_fields_and_missing_execution_permissions() {
    let body = json!({"type":"runSetup","manifest":"manifest","sha256":"hash","review":"ticket","index":0,
        "confirmed":true,"offline":true});
    let request = |input: Value| {
        serde_json::from_value::<Request>(json!({"generation":"g",
        "subscriptionId":"sub","taskId":"t","runId":"r","revision":"1","input":input}))
    };
    assert!(request(body.clone()).is_ok());
    for field in [
        "program",
        "args",
        "relativeCwd",
        "file",
        "destination",
        "bytes",
        "body",
        "script",
        "source",
        "setup",
        "output",
        "shell",
    ] {
        let mut bad = body.clone();
        bad[field] = json!("hidden");
        assert!(request(bad).is_err());
    }
    for key in [
        "confirmed",
        "offline",
        "manifest",
        "index",
        "sha256",
        "review",
    ] {
        let mut bad = body.clone();
        bad.as_object_mut().unwrap().remove(key);
        assert!(request(bad).is_err());
    }
    assert!(request(json!({"type":"listSetup","body":SCRIPT})).is_err());
}

#[test]
fn r696_output_and_ordinary_input_review_channels_are_not_interchangeable() {
    let f = Fixture::new();
    let (item, args) = ready(&f);
    assert_eq!(item.bytes().unwrap().as_str(), BODY);
    assert!(!f.plan.root.join(OUTPUT).exists());
    let mut missing = args.clone();
    missing["worktreeInput"]
        .as_object_mut()
        .unwrap()
        .remove("generated");
    assert!(permit(&f, &missing).is_err());
    for (field, value) in [
        ("exit", json!(1)),
        ("scriptSha256", json!("d".repeat(64))),
        ("environment", json!("e".repeat(64))),
        ("operation", json!("c".repeat(64))),
        ("argv", json!(["other"])),
    ] {
        let mut bad = args.clone();
        bad["worktreeInput"]["generated"][field] = value;
        assert!(permit(&f, &bad).is_err());
    }
    for name in ["public", "confirmed"] {
        let mut no = args.clone();
        no["worktreeInput"][name] = json!(false);
        assert!(permit(&f, &no).is_err());
    }
    let mut write = args.clone();
    write["approvedScope"] = json!(["worktree:read", "worktree:write"]);
    assert!(permit(&f, &write).is_err());
    let reply = permit(&f, &args).unwrap();
    assert_eq!(reply["generated"], args["worktreeInput"]["generated"]);
    assert_eq!(reply["copied"], false);
    assert!(permit(&f, &args).is_err());
    let store = f.owner.store_guard().unwrap();
    let saved = delivery::approval(&store, &item.plan.task)
        .unwrap()
        .unwrap();
    assert_eq!(
        saved.generated.as_deref(),
        args["worktreeInput"]["generated"]["operation"].as_str()
    );
    let values: String = store
        .conn
        .query_row(
            "SELECT group_concat(data) FROM (
        SELECT result data FROM audit_log UNION ALL SELECT value_json FROM settings)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    for blocked in [
        BODY.trim(),
        SCRIPT.trim(),
        "preview.py",
        OUTPUT,
        "python3",
        args["worktreeInput"]["review"].as_str().unwrap(),
    ] {
        assert!(!values.contains(blocked));
    }
}

#[test]
fn r696_missing_duplicate_edited_or_unauthorized_generation_history_prevents_release() {
    let f = Fixture::new();
    let (r, args) = ready(&f);
    for fault in [
        "DELETE FROM audit_log WHERE decision='authorized'",
        "DELETE FROM audit_log WHERE decision='generated'",
        "UPDATE audit_log SET actor='worker' WHERE decision='authorized'",
        "UPDATE audit_log SET result='{}' WHERE decision='generated'",
        "UPDATE audit_log SET created_at=1 WHERE decision='authorized'",
        "UPDATE audit_log SET created_at=1 WHERE decision='generated'",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE decision='generated'",
    ]{
        let s=f.owner.store_guard().unwrap();
        s.conn.execute_batch(&format!("SAVEPOINT corrupt;{fault}")).unwrap();
        assert!(verified(&s,&r).is_err(),"{fault}");
        s.conn.execute_batch("ROLLBACK TO corrupt;RELEASE corrupt").unwrap();
    }
    f.set("DELETE FROM audit_log WHERE decision='generated'");
    assert!(permit(&f, &args).is_err());
    assert!(
        delivery::approval(&f.owner.store_guard().unwrap(), &r.plan.task)
            .unwrap()
            .is_none()
    );
    assert!(!r.plan.root.join(OUTPUT).exists());
}

#[test]
fn r696_unconfirmed_process_termination_and_nonzero_exits_leave_no_output_authority() {
    let f = Fixture::new();
    let r = original(&f);
    for status in [
        generator::Failure::Cancelled,
        generator::Failure::Nonzero(9),
        generator::Failure::Unconfirmed,
        generator::Failure::TooLarge,
        generator::Failure::Refused,
    ] {
        let op = started(&f, &r);
        f.owner
            .commit(|s| audit::finish(s, &op, Err(status)))
            .unwrap();
        let item = execution::make_output(&r, op.clone(), Zeroizing::new(BODY.to_owned())).unwrap();
        assert!(verified(&f.owner.store_guard().unwrap(), &item).is_err());
        assert!(
            f.owner
                .commit(|s| audit::finish(s, &op, Ok(&"b".repeat(64))))
                .is_err()
        );
    }
    assert!(
        delivery::approval(&f.owner.store_guard().unwrap(), &f.plan.task)
            .unwrap()
            .is_none()
    );
}

#[test]
fn r696_only_safe_nonempty_bounded_text_and_the_exact_declared_output_can_be_released() {
    let f = Fixture::new();
    let r = original(&f);
    let op = started(&f, &r);
    let large = "文".repeat(2731);
    for value in [
        "",
        " ",
        "file\u{202e}data",
        "api_key = abc",
        "Bearer abcdefg",
        "file:///tmp/a",
        "person@example.test",
        &large,
    ] {
        assert!(execution::make_output(&r, op.clone(), Zeroizing::new(value.to_owned())).is_err());
    }
    let (r, op) = done(&f);
    let raw = json!({"setup":[step()]});
    let (cfg, _) = parse_and_validate_worktree_config(&raw.to_string()).unwrap();
    let store = f.owner.store_guard().unwrap();
    let mut target = r.selected.clone();
    target.evidence = "3".repeat(64);
    assert!(reclaim(&store, &op, &cfg, &target).unwrap());
    let mut other = cfg.clone();
    other.setup[0].relative_cwd = "different".into();
    assert!(!reclaim(&store, &op, &other, &target).unwrap_or(false));
    target.sha256 = "a".repeat(64);
    assert!(!reclaim(&store, &op, &cfg, &target).unwrap_or(false));
    target.file = "other.example".into();
    assert!(!reclaim(&store, &op, &cfg, &target).unwrap());
}

#[test]
fn r696_dismissal_lock_expiry_and_new_task_revision_invalidate_a_ready_result() {
    for reason in ["dismiss", "relock", "expired", "task"] {
        let f = Fixture::new();
        let (r, args) = ready(&f);
        let token = args["worktreeInput"]["review"].as_str().unwrap().to_owned();
        match reason {
            "dismiss" => {
                let req = Request {
                    generation: r.plan.generation.clone(),
                    subscription_id: r.subscription.clone(),
                    task_id: r.plan.task.clone(),
                    run_id: r.plan.run.clone(),
                    revision: r.plan.revision.to_string(),
                    input: Action::Dismiss { review: token },
                };
                assert_eq!(
                    req.run(&f.owner, r.epoch).unwrap()["result"]["status"],
                    "dismissed"
                );
                assert!(req.run(&f.owner, r.epoch).is_err());
            }
            "relock" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                f.owner.on_vault_unlocked();
            }
            "expired" => {
                let mut slots = f.owner.worktree_inputs.0.lock().unwrap();
                slots.get_mut(&reference(&token).unwrap()).unwrap().started -= TTL;
            }
            "task" => f.set("UPDATE tasks SET revision=revision+1"),
            _ => unreachable!(),
        }
        assert!(permit(&f, &args).is_err(), "{reason}");
        assert!(
            delivery::approval(&f.owner.store_guard().unwrap(), &f.plan.task)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn r696_write_failure_rolls_back_generation_and_keeps_the_approved_source_unmodified() {
    let f = Fixture::new();
    let r = original(&f);
    let op = started(&f, &r);
    let item = execution::make_output(&r, op.clone(), Zeroizing::new(BODY.into())).unwrap();
    let receipt = audit::receipt(&op, recipe(&item).unwrap(), &item.selected).unwrap();
    f.set(
        "CREATE TRIGGER reject_output BEFORE INSERT ON audit_log WHEN NEW.decision='generated'
        BEGIN SELECT RAISE(ABORT,'no receipt'); END;",
    );
    assert!(
        f.owner
            .commit(|s| audit::finish(s, &op, Ok(&receipt)))
            .is_err()
    );
    let s = f.owner.store_guard().unwrap();
    assert!(audit::pending(&s, &op).is_ok());
    assert!(verified(&s, &item).is_err());
    assert!(!r.plan.root.join(OUTPUT).exists());
}

#[test]
fn r696_manifest_is_ordered_and_the_private_runtime_never_receives_a_custom_working_directory() {
    let mut second = step();
    second["reviewedOutput"]["file"] = json!("second.example");
    second["relativeCwd"] = json!("tools/examples");
    let first = step();
    let catalog = config(json!({"setup":[first,second]})).unwrap();
    let reversed = config(json!({"setup":[second,first]})).unwrap();
    assert_ne!(hash(&catalog).unwrap(), hash(&reversed).unwrap());
    assert_eq!(
        script(&catalog.generators[1]).as_deref(),
        Some("tools/examples/preview.py")
    );
    let f = Fixture::new();
    let list = catalog_value(&f.plan, &catalog, "manifest");
    assert_eq!(list["files"], json!([OUTPUT, "second.example"]));
    for value in [
        "preview.py",
        "tools",
        "python3",
        "args",
        "isolation",
        "scriptSha256",
        SCRIPT,
    ] {
        assert!(!list.to_string().contains(value));
    }
}
