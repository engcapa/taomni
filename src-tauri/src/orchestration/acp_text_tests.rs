use super::*;
use crate::orchestration::{
    acp_actor::{AcpLaunchPlan, AcpProtocolVersion},
    contract::{CreateRunParams, CreateTaskParams},
    ipc::ProxyLease,
    scheduler::ClaimedDispatch,
};
use serde_json::json;
use tempfile::TempDir;

struct Fixture {
    owner: OrchestrationService,
    claim: ClaimedDispatch,
    lease: ProxyLease,
    plan: AcpLaunchPlan,
    cli: PathBuf,
    program: PathBuf,
    pin: Pin,
    _dir: TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self::mode("windows-lpac-text-v1")
    }

    fn mode(isolation: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let pin: Pin = serde_json::from_value(json!({
            "name":"text.qa","version":"1.0","workerSha256":"a".repeat(64),
            "cliSha256":"b".repeat(64),"isolation":isolation
        }))
        .unwrap();
        let profile = root.join("private");
        #[cfg(not(windows))]
        crate::orchestration::provider_private::ensure_private_directory(&profile).unwrap();
        #[cfg(windows)]
        taomni_profile_locks::windows_private_files::create_sqlite_directory(&profile).unwrap();
        let owner = OrchestrationService::open_persistent(&profile, "generation").unwrap();
        let now = now_ms();
        let claim = owner
            .commit(|s| {
                let (run, _) = s.create_run(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: "example".into(),
                        base_ref: "main".into(),
                        objective: "classify text".into(),
                        lead_agent: "acp-v2".into(),
                        policy_ref: None,
                    },
                    now,
                )?;
                let (task, _, _) = s.create_task(
                    &CreateTaskParams {
                        run_id: run.clone(),
                        title: "classify".into(),
                        agent_id: "acp-v2".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        branch: None,
                        requested_scope: vec!["worktree:read".into()],
                        spec: json!({"acpPeerRef":pin.binding(),"phase":"analyze",
                    "planOnly":false,"approvedBy":"desktop-human","approvedAtMs":now}),
                    },
                    now,
                )?;
                let main = crate::orchestration::contract::AuthenticatedPrincipal::desktop_human(
                    "main", now,
                );
                let other = crate::orchestration::contract::AuthenticatedPrincipal::desktop_human(
                    "detached", now,
                );
                let scope = ["worktree:read".to_string()];
                let reference = json!(pin.binding());
                assert!(pin.verify_text_plan(s, &task, "acp-v2").is_err());
                assert!(
                    pin.record_text_approval(s, &other, &run, Some(&scope), Some(&reference), now)
                        .is_err()
                );
                assert!(
                    pin.record_text_approval(s, &main, &run, Some(&scope), None, now)
                        .is_err()
                );
                pin.record_text_approval(s, &main, &run, Some(&scope), Some(&reference), now)?;
                pin.verify_text_plan(s, &task, "acp-v2")?;
                Ok(s.claim_next(now)?.unwrap())
            })
            .unwrap();
        let lease = owner
            .leases
            .issue(
                format!("worker:{}", claim.task_id),
                PrincipalRole::Worker,
                owner.generation(),
                owner.instance_id(),
                Some(claim.run_id.clone()),
                Some(claim.dispatch_id.clone()),
                claim.epoch as u64,
                "cli",
                now,
            )
            .unwrap();
        let program = root.join("worker.exe");
        let cli = root.join("taomni-cli.exe");
        let dispatch = &claim.dispatch_id;
        let file = root
            .join(".leases")
            .join(dispatch)
            .join(format!("{dispatch}.lease"));
        let plan = AcpLaunchPlan {
            binary: program.to_str().unwrap().to_owned(),
            args: vec!["--acp".into()],
            worktree_cwd: root.clone(),
            requested_version: AcpProtocolVersion::V2,
            attempt_epoch: claim.epoch as u64,
            context_generation: claim.epoch as u64,
            proxy_url: None,
            extra_env: vec![
                ("TAOMNI_RUN_ID".into(), claim.run_id.clone()),
                ("TAOMNI_TASK_ID".into(), claim.task_id.clone()),
                ("TAOMNI_DISPATCH_ID".into(), dispatch.clone()),
                ("TAOMNI_LEASE_FILE".into(), file.to_str().unwrap().into()),
                ("TAOMNI_CLI_BIN".into(), cli.to_str().unwrap().into()),
                (
                    "TAOMNI_PROFILE_DIR".into(),
                    profile.to_str().unwrap().into(),
                ),
                ("TAOMNI_AGENT_ID".into(), "acp-v2".into()),
                ("TAOMNI_PROVIDER_INSTANCE".into(), "acp".into()),
                ("TAOMNI_MANAGED_PROVIDER".into(), "1".into()),
                ("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()),
            ],
        };
        Self {
            owner,
            lease,
            program,
            cli,
            claim,
            plan,
            pin,
            _dir: dir,
        }
    }

    fn bind(&self, plan: &AcpLaunchPlan) -> Result<Binding> {
        Binding::new(
            plan,
            &self.pin,
            &self.cli,
            &self.program,
            self.owner.vault_epoch(),
        )
    }

    fn discovery(&self) -> DiscoveryRecord {
        DiscoveryRecord {
            cli_pairing: cli_pairing(),
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            transport: "named_pipe".into(),
            instance_id: self.owner.instance_id().into(),
            generation: self.owner.generation().into(),
            endpoint: "test-pipe".into(),
        }
    }

    fn verify(&self, b: &Binding, record: &DiscoveryRecord, token: &str) -> Result<()> {
        b.verify(
            &self.owner,
            self.claim.epoch as u64,
            Some(&self.lease.token),
            |path, limit| {
                if path == b.lease {
                    assert_eq!(limit, 128);
                    Ok(format!("{token}\n").into_bytes())
                } else {
                    assert_eq!(path, b.profile.join("orchestration.discovery.json"));
                    Ok(serde_json::to_vec(record).unwrap())
                }
            },
        )
    }
}

#[test]
fn r182_text_transport_checks_each_environment_field_and_forbids_arguments_and_proxies() {
    let f = Fixture::new();
    let binding = f.bind(&f.plan).unwrap();
    assert!(binding.matches(&f.claim));
    assert_eq!(binding.cli, f.cli);
    assert_eq!(binding.program, f.program);
    for i in 0..f.plan.extra_env.len() {
        let mut bad = f.plan.clone();
        bad.extra_env.remove(i);
        assert!(f.bind(&bad).is_err());
        let mut bad = f.plan.clone();
        bad.extra_env.push(bad.extra_env[i].clone());
        assert!(f.bind(&bad).is_err());
    }
    let mut plan = f.plan.clone();
    plan.args.push("--model".into());
    assert!(f.bind(&plan).is_err());
    let mut plan = f.plan.clone();
    plan.proxy_url = Some("https://proxy.invalid".into());
    assert!(f.bind(&plan).is_err());
    let mut plan = f.plan.clone();
    plan.extra_env
        .push(("TAOMNI_PROVIDER_RESUME".into(), "1".into()));
    assert!(f.bind(&plan).is_err());
    let mut plan = f.plan.clone();
    plan.requested_version = AcpProtocolVersion::V1;
    assert!(f.bind(&plan).is_err());
    let mut plan = f.plan.clone();
    plan.extra_env.last_mut().unwrap().1 = "0".into();
    assert!(f.bind(&plan).is_err());
}

#[test]
fn r182_text_release_requires_exact_issuance_active_dispatch_and_original_vault() {
    let f = Fixture::new();
    let binding = f.bind(&f.plan).unwrap();
    let record = f.discovery();
    let token = &f.lease.token;
    f.verify(&binding, &record, token).unwrap();
    for bad in ["", "foreign token", "new-lease"] {
        assert!(f.verify(&binding, &record, bad).is_err());
    }
    let mut stale = record.clone();
    stale.instance_id = "previous".into();
    assert!(f.verify(&binding, &stale, token).is_err());
    let mut stale = record.clone();
    stale.cli_pairing = "other".into();
    assert!(f.verify(&binding, &stale, token).is_err());
    let mut other = binding.clone();
    other.task = "other".into();
    assert!(!other.matches(&f.claim));
    assert!(f.verify(&other, &record, token).is_err());
    f.owner
        .commit(|s| s.mark_dispatch_active(&f.claim.dispatch_id, now_ms()))
        .unwrap();
    f.verify(&binding, &record, token).unwrap();
    f.owner.on_vault_locked(now_ms()).unwrap();
    f.owner.on_vault_unlocked();
    assert!(f.verify(&binding, &record, token).is_err());
}

#[test]
fn r182_text_cannot_inherit_another_plan_write_scope_role_or_provider() {
    let f = Fixture::new();
    let b = f.bind(&f.plan).unwrap();
    let valid = || f.verify(&b, &f.discovery(), &f.lease.token);
    valid().unwrap();
    for expr in [
        "requested_scope_json='[\"worktree:read\",\"worktree:write\"]'",
        "role='coordinator'",
        "spec_json=json_remove(spec_json,'$.approvedBy')",
        "spec_json=json_set(spec_json,'$.approvedBy','other')",
        "spec_json=json_set(spec_json,'$.acpPeerRef','stale')",
        "spec_json=json_set(spec_json,'$.modelId','other')",
        "spec_json=json_set(spec_json,'$.planOnly',1)",
        "spec_json=json_set(spec_json,'$.phase','implement')",
    ] {
        f.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(&format!("SAVEPOINT altered; UPDATE tasks SET {expr};"))
            .unwrap();
        assert!(valid().is_err(), "{expr}");
        f.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch("ROLLBACK TO altered; RELEASE altered;")
            .unwrap();
        valid().unwrap();
    }
}

#[test]
fn r182_task_metadata_does_not_replace_the_local_approval_or_authorize_a_different_prompt() {
    let f = Fixture::new();
    let b = f.bind(&f.plan).unwrap();
    let valid = || f.verify(&b, &f.discovery(), &f.lease.token);
    valid().unwrap();
    let store = f.owner.store_guard().unwrap();
    store
        .conn
        .execute("UPDATE runs SET objective='replaced'", [])
        .unwrap();
    assert!(
        f.pin
            .verify_text_plan(&store, &f.claim.task_id, "acp-v2")
            .is_err()
    );
    store
        .conn
        .execute("UPDATE runs SET objective='classify text'", [])
        .unwrap();
    f.pin
        .verify_text_plan(&store, &f.claim.task_id, "acp-v2")
        .unwrap();
    store
        .conn
        .execute(
            "DELETE FROM settings WHERE key GLOB 'acp.text.plan.v1.*'",
            [],
        )
        .unwrap();
    assert!(
        f.pin
            .verify_text_plan(&store, &f.claim.task_id, "acp-v2")
            .is_err()
    );
}

#[test]
fn r182_text_preview_returns_only_the_original_program_reference_for_a_pending_task() {
    let f = Fixture::new();
    let mut rows = json!([{"agentId":"acp-v2","planOnly":true,"id":f.claim.task_id},
        {"agentId":"acp-v2","planOnly":false,"id":f.claim.task_id},
        {"agentId":"Codex","planOnly":true,"id":f.claim.task_id},
        {"agentId":"acp-v2","planOnly":true,"id":"missing"}]);
    crate::orchestration::acp_peer::text_plan::project(&f.owner.store_guard().unwrap(), &mut rows);
    assert_eq!(rows[0]["acpTextPeerRef"], f.pin.binding());
    assert!(!rows.to_string().contains("worker.exe"));
    assert!(rows[1].get("acpTextPeerRef").is_none());
    assert!(rows[2].get("acpTextPeerRef").is_none());
    assert_eq!(
        rows[3].get("acpTextPeerRef"),
        Some(&serde_json::Value::Null)
    );
}

#[test]
fn r182_backup_omits_the_local_activation_and_leaves_the_original_untouched() {
    let f = Fixture::new();
    let backup = f._dir.path().join("backup.db");
    let s = f.owner.store_guard().unwrap();
    s.backup_to_path(&backup).unwrap();
    let copy = rusqlite::Connection::open(&backup).unwrap();
    assert_eq!(
        copy.query_row(
            "SELECT count(*) FROM settings WHERE key GLOB 'acp.text.plan.v1.*'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    f.pin
        .verify_text_plan(&s, &f.claim.task_id, "acp-v2")
        .unwrap();
}

#[test]
fn r186_wasi_text_is_bound_to_a_distinct_program_and_local_transport() {
    let f = Fixture::mode("macos-wasi-text-v1");
    let b = f.bind(&f.plan).unwrap();
    assert!(b.pin.mac_text());
    assert_eq!(b.pin.preview()["isolation"], "macos-wasi-text-v1");
    let mut record = f.discovery();
    assert!(f.verify(&b, &record, &f.lease.token).is_err());
    record.transport = "uds".into();
    f.verify(&b, &record, &f.lease.token).unwrap();
    let mut different = b.clone();
    different.pin = Fixture::new().pin.clone();
    assert_ne!(different.pin.binding(), b.pin.binding());
    record.transport = "named_pipe".into();
    assert!(f.verify(&different, &record, &f.lease.token).is_err());
}

#[cfg(unix)]
#[test]
fn r186_wasi_rechecks_the_exact_lease_file_prior_to_release() {
    use crate::orchestration::{
        lease_renewal::source::read_private,
        provider_private::{ensure_private_directory, write_private_file},
    };
    let f = Fixture::mode("macos-wasi-text-v1");
    let b = f.bind(&f.plan).unwrap();
    let mut record = f.discovery();
    record.transport = "uds".into();
    write_private_file(
        &b.profile.join("orchestration.discovery.json"),
        &serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    let folder = b.lease.parent().unwrap();
    ensure_private_directory(folder.parent().unwrap()).unwrap();
    ensure_private_directory(folder).unwrap();
    write_private_file(&b.lease, format!("{}\n", f.lease.token).as_bytes()).unwrap();
    let valid = || {
        b.verify(
            &f.owner,
            f.claim.epoch as u64,
            Some(&f.lease.token),
            read_private,
        )
    };
    valid().unwrap();
    assert!(read_private(&b.lease, 2).is_err());
    let alias = folder.join("other");
    std::fs::hard_link(&b.lease, &alias).unwrap();
    assert!(valid().is_err());
    std::fs::remove_file(&b.lease).unwrap();
    std::os::unix::fs::symlink(&alias, &b.lease).unwrap();
    assert!(valid().is_err());
    std::fs::remove_file(&b.lease).unwrap();
    write_private_file(&b.lease, b"different\n").unwrap();
    assert!(valid().is_err());
}

#[path = "acp_output_owner_tests.rs"]
mod output;

#[test]
fn r941_linux_offline_text_checks_the_private_socket_and_requires_its_own_approval() {
    let f = Fixture::mode("linux-bwrap-text-v1");
    let binding = f.bind(&f.plan).unwrap();
    let mut record = f.discovery();
    assert!(binding.pin.linux_text());
    assert!(!binding.pin.workspace_snapshot());
    assert!(f.verify(&binding, &record, &f.lease.token).is_err());
    record.transport = "uds".into();
    f.verify(&binding, &record, &f.lease.token).unwrap();
    let previous = binding.pin.binding();
    for other in ["windows-lpac-text-v1", "macos-wasi-text-v1"] {
        let mut wrong = binding.clone();
        wrong.pin = Fixture::mode(other).pin.clone();
        assert_ne!(previous, wrong.pin.binding());
        assert!(f.verify(&wrong, &record, &f.lease.token).is_err());
    }
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(f.verify(&binding, &record, &f.lease.token).is_err());
}

#[test]
fn r941_offline_claim_rejects_a_login_requirement_automation_and_paid_dispatch_evidence() {
    use crate::orchestration::acp_peer::text_plan::unbilled;
    let f = Fixture::mode("linux-bwrap-text-v1");
    let dispatch = &f.claim.dispatch_id;
    let check = |login, broker, indirect| {
        let s = f.owner.store_guard().unwrap();
        unbilled(&s, dispatch, login, broker, indirect)
    };
    check(false, false, false).unwrap();
    assert!(check(true, false, false).is_err());
    assert!(check(false, true, false).is_err());
    assert!(check(false, false, true).is_err());
    f.owner.store_guard().unwrap().conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES('provider.slot.v1.'||?1,'null',?2)",
        rusqlite::params![dispatch, now_ms()]
    ).unwrap();
    assert!(check(false, false, false).is_err());
    #[cfg(target_os = "linux")]
    {
        let binding = f.bind(&f.plan).unwrap();
        let mut record = f.discovery();
        record.transport = "uds".into();
        assert!(f.verify(&binding, &record, &f.lease.token).is_err());
    }
}
