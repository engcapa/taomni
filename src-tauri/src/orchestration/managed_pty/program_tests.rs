use super::*;
use crate::orchestration::{adapters::agent_catalog, supervisor::SupervisorConfig};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
};

struct Fixture {
    _root: tempfile::TempDir,
    worker: PathBuf,
    cli: PathBuf,
    runtime: OrchestrationSupervisor,
    request: Value,
}

fn program(file: &Path, data: &[u8]) {
    fs::write(file, data).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
}

fn catalog(worker: &Path) -> String {
    let rows: Vec<_> = agent_catalog()
        .into_iter()
        .filter(|entry| entry.transport == "pty")
        .map(|entry| {
            json!({
                "id":entry.id, "version":"v2", "executable":worker,
                "workerSha256":hex::encode(Sha256::digest(b"worker sample")),
                "cliSha256":hex::encode(Sha256::digest(b"cli sample")),
            })
        })
        .collect();
    assert_eq!(rows.len(), 37);
    json!(rows).to_string()
}

fn payload(subscription: &str, id: &str) -> Value {
    let selected = pty_catalog::target(&format!("pty:{id}")).unwrap();
    json!({"generation":"g","subscriptionId":subscription,"verifyProgram":{
        "id":id,"version":selected.version,"peerRef":selected.binding()
    }})
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        let worker = dir.join("worker");
        let cli = dir.join("cli");
        program(&worker, b"worker sample");
        program(&cli, b"cli sample");
        pty_catalog::FIXTURE.with(|slot| slot.replace(Some(catalog(&worker))));
        let profile = dir.join("profile");
        fs::create_dir(&profile).unwrap();
        let service = Arc::new(OrchestrationService::open_persistent(&profile, "g").unwrap());
        let subscription = service.subscribe("main").unwrap().subscription_id;
        let runtime = OrchestrationSupervisor::new(
            service,
            SupervisorConfig {
                claude_binary: String::new(),
                cli_binary: Some(cli.clone()),
                worktree_base_dir: profile.join("worktrees"),
                default_repo_root: None,
                proxy_url: None,
            },
        );
        Self {
            _root: root,
            worker,
            cli,
            runtime,
            request: payload(&subscription, "aider"),
        }
    }

    fn verify(
        &self,
        request: Value,
        epoch: u64,
        label: &str,
        active: impl Fn() -> bool,
    ) -> Result<Value> {
        let Decision::Verify(check) = serde_json::from_value(request).unwrap() else {
            panic!()
        };
        inspect(
            &self.runtime.service,
            label,
            epoch,
            check,
            &self.runtime,
            active,
        )
    }

    fn run(&self) -> Result<Value> {
        self.verify(
            self.request.clone(),
            self.runtime.service.vault_epoch(),
            "main",
            || true,
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        pty_catalog::FIXTURE.with(|slot| slot.replace(None));
    }
}

#[test]
fn r1121_each_pty_check_names_exactly_one_original_program_without_creating_a_session() {
    let f = Fixture::new();
    let owner = &f.runtime.service;
    let sub = f.request["subscriptionId"].as_str().unwrap();
    let rows = pty_catalog::projection();
    assert_eq!(rows.len(), 37);
    for item in rows {
        let id = item["id"].as_str().unwrap();
        let result = f
            .verify(payload(sub, id), owner.vault_epoch(), "main", || true)
            .unwrap();
        assert_eq!(
            result,
            json!({"generation":"g","subscriptionId":sub,"id":id,
            "version":"v2","peerRef":item["peerRef"],"status":"matched"})
        );
    }
    assert!(owner.pty_sessions.active.lock().unwrap().is_empty());
    let store = owner.store_guard().unwrap();
    for table in ["runs", "tasks", "effects"] {
        assert_eq!(
            store
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[test]
fn r1121_no_program_request_can_double_as_a_frame_or_override_a_host_path() {
    let f = Fixture::new();
    for key in [
        "taskId",
        "dispatchId",
        "answer",
        "propose",
        "capture",
        "executable",
        "cli",
        "confirmed",
    ] {
        let mut req = f.request.clone();
        req[key] = Value::Null;
        assert!(serde_json::from_value::<Decision>(req).is_err());
        let mut req = f.request.clone();
        req["verifyProgram"][key] = json!("/tmp/public");
        assert!(serde_json::from_value::<Decision>(req).is_err());
    }
    let mut mixed = json!({"generation":"g","taskId":"T","dispatchId":"D"});
    assert!(matches!(
        serde_json::from_value::<Decision>(mixed.clone()),
        Ok(Decision::Session(_))
    ));
    mixed["verifyProgram"] = Value::Null;
    assert!(serde_json::from_value::<Decision>(mixed).is_err());
}

#[test]
fn r1121_the_host_rejects_detached_stale_or_substituted_selections_before_reading() {
    let f = Fixture::new();
    let owner = &f.runtime.service;
    let epoch = owner.vault_epoch();
    let try_request = |request| f.verify(request, epoch, "main", || true);
    assert!(
        f.verify(f.request.clone(), epoch, "secondary", || true)
            .is_err()
    );
    let mut req = f.request.clone();
    req["subscriptionId"] = json!(owner.subscribe("mirror").unwrap().subscription_id);
    assert!(try_request(req).is_err());
    let mut req = f.request.clone();
    req["generation"] = json!("other");
    assert!(try_request(req).is_err());
    for (key, value) in [
        ("version", "v3"),
        ("id", "custom-pty"),
        ("peerRef", &"b".repeat(64)),
    ] {
        let mut req = f.request.clone();
        req["verifyProgram"][key] = json!(value);
        assert!(try_request(req).is_err());
    }
    let client = OrchestrationClient::new(owner.clone());
    assert!(
        decide(
            &client,
            "main",
            epoch,
            serde_json::from_value(f.request.clone()).unwrap()
        )
        .is_err()
    );
}

#[test]
fn r1121_changed_missing_unsafe_or_linked_programs_never_match() {
    let f = Fixture::new();
    for path in [&f.worker, &f.cli] {
        let status = if path == &f.worker {
            "workerMismatch"
        } else {
            "cliMismatch"
        };
        let original = fs::read(path).unwrap();
        program(path, b"different");
        assert_eq!(f.run().unwrap()["status"], status);
        program(path, &original);
        fs::set_permissions(path, fs::Permissions::from_mode(0o722)).unwrap();
        assert_eq!(f.run().unwrap()["status"], status);
        let target = path.with_extension("old");
        fs::rename(path, &target).unwrap();
        assert_eq!(f.run().unwrap()["status"], status);
        program(&target, &original);
        symlink(&target, path).unwrap();
        assert_eq!(f.run().unwrap()["status"], status);
        fs::remove_file(path).unwrap();
        fs::rename(target, path).unwrap();
        assert_eq!(f.run().unwrap()["status"], "matched");
    }
}

#[test]
fn r1121_program_bytes_inside_the_profile_are_ineligible_even_when_pinned() {
    let mut f = Fixture::new();
    let isolated = f.runtime.service.data_dir().unwrap().join("private");
    program(&isolated, b"cli sample");
    f.runtime.config.cli_binary = Some(isolated.clone());
    assert_eq!(f.run().unwrap()["status"], "cliMismatch");
    program(&isolated, b"worker sample");
    pty_catalog::FIXTURE.with(|slot| slot.replace(Some(catalog(&isolated))));
    assert!(f.run().is_err());
    f.request = payload(f.request["subscriptionId"].as_str().unwrap(), "aider");
    assert_eq!(f.run().unwrap()["status"], "workerMismatch");
}

#[test]
fn r1121_rotation_or_another_inspection_cannot_transfer_an_in_flight_result() {
    let f = Fixture::new();
    let owner = &f.runtime.service;
    let epoch = owner.vault_epoch();
    let held = owner.pty_sessions.checking.lock().unwrap();
    assert!(f.run().is_err());
    drop(held);
    let checks = Cell::new(0);
    assert!(
        f.verify(f.request.clone(), epoch, "main", || {
            checks.set(checks.get() + 1);
            checks.get() < 3
        })
        .is_err()
    );
    assert!(checks.get() >= 3);
    assert_eq!(f.run().unwrap()["status"], "matched");
    assert!(
        f.verify(f.request.clone(), epoch, "main", || {
            if checks.replace(0) > 0 {
                owner.unsubscribe(f.request["subscriptionId"].as_str().unwrap());
            }
            true
        })
        .is_err()
    );
}

#[test]
fn r1121_lock_and_unlock_during_read_does_not_revalidate_the_original_epoch() {
    let f = Fixture::new();
    let owner = &f.runtime.service;
    let epoch = owner.vault_epoch();
    let checks = Cell::new(0);
    assert!(
        f.verify(f.request.clone(), epoch, "main", || {
            checks.set(checks.get() + 1);
            if checks.get() == 3 {
                owner.on_vault_locked(1).unwrap();
                owner.on_vault_unlocked();
            }
            true
        })
        .is_err()
    );
    assert_ne!(epoch, owner.vault_epoch());
    assert!(f.verify(f.request.clone(), epoch, "main", || true).is_err());
}

#[test]
fn r1121_replacing_the_worker_with_identical_bytes_while_checking_cli_invalidates_the_pair() {
    let f = Fixture::new();
    let checks = Cell::new(0);
    let result = f
        .verify(
            f.request.clone(),
            f.runtime.service.vault_epoch(),
            "main",
            || {
                checks.set(checks.get() + 1);
                if checks.get() == 4 {
                    let alternate = f.worker.with_extension("next");
                    program(&alternate, b"worker sample");
                    fs::rename(alternate, &f.worker).unwrap();
                }
                true
            },
        )
        .unwrap();
    assert_eq!(result["status"], "workerMismatch");
    assert_eq!(f.run().unwrap()["status"], "matched");
}

#[test]
fn r1251_the_optional_check_does_not_offer_aliased_files_as_launchable() {
    let f = Fixture::new();
    for path in [&f.worker, &f.cli] {
        let alias = path.with_extension("alias");
        fs::hard_link(path, &alias).unwrap();
        let status = if *path == f.worker {
            "workerMismatch"
        } else {
            "cliMismatch"
        };
        assert_eq!(f.run().unwrap()["status"], status);
        fs::remove_file(&alias).unwrap();
        assert_eq!(f.run().unwrap()["status"], "matched");
    }
    let mut same = pty_catalog::target("pty:aider").unwrap();
    same.cli_sha256 = same.worker_sha256.clone();
    assert_eq!(
        compare(
            &same,
            f.runtime.service.data_dir().unwrap(),
            Some(&f.worker),
            || Ok(())
        ),
        "cliMismatch"
    );
}
