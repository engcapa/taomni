//! Synthetic file and service contracts. No external process or networking.
use super::*;
use crate::orchestration::{
    contract::{ORCHESTRATION_PROTOCOL_V1, PrincipalRole},
    store::now_ms,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
};
use tempfile::TempDir;

pub(super) fn private_dir() -> TempDir {
    tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}
pub(super) fn image() -> [u8; 120] {
    let mut bytes = [0; 120];
    bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    bytes[16] = 3;
    bytes[18] = 62;
    bytes[20] = 1;
    bytes[32] = 64;
    bytes[52] = 64;
    bytes[54] = 56;
    bytes[56] = 1;
    bytes
}
pub(super) fn install(dir: &Path, bytes: &[u8]) -> Value {
    let path = dir.join("cline");
    let mut writer = OpenOptions::new()
        .create_new(true)
        .mode(0o700)
        .write(true)
        .open(&path)
        .unwrap();
    writer.write_all(bytes).unwrap();
    drop(writer);
    json!({"package":"@cline/cli-linux-x64","version":"3.0.65","agentName":"cline",
        "sha256":hex::encode(Sha256::digest(bytes)),"executable":path})
}

struct Fixture {
    service: OrchestrationService,
    principal: AuthenticatedPrincipal,
    request: OrchestrationRequest,
    epoch: u64,
    program: program::Pin,
    _root: TempDir,
    _image: TempDir,
}
impl Fixture {
    fn new() -> Self {
        let root = private_dir();
        let image_dir = private_dir();
        let pin = program::Pin::parse(&install(image_dir.path(), &image()).to_string()).unwrap();
        let service = OrchestrationService::open_persistent(root.path(), "profile").unwrap();
        let epoch = service.vault_epoch();
        let snapshot = service.subscribe("main").unwrap();
        assert!(
            snapshot
                .capabilities
                .iter()
                .any(|s| s == "provider.clineAcpProbe")
        );
        let principal = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let request = OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "review".into(),
            command: "platform.probe".into(),
            params: json!({"generation":"profile","subscriptionId":snapshot.subscription_id,
                "operationId":Uuid::new_v4().to_string(),"clineAcp":{"action":"review"}}),
        };
        Self {
            service,
            principal,
            request,
            epoch,
            program: pin,
            _root: root,
            _image: image_dir,
        }
    }

    fn call(
        &self,
        request: &OrchestrationRequest,
        run: impl FnOnce(&Owner<'_>, &program::Program, bool, &CancellationToken) -> process::Outcome,
    ) -> Result<Value> {
        checked(
            &self.service,
            &self.principal,
            request,
            self.epoch,
            |owner, live| {
                assert!(live());
                let program = program::Program::inspect(
                    self.program.clone(),
                    owner.service.data_dir().unwrap(),
                    live,
                )
                .unwrap();
                program::Preparation::Ready(program)
            },
            run,
        )
        .map(|(_, value)| value)
    }

    fn guarded(&self, request: &OrchestrationRequest) -> Result<Value> {
        self.call(request, |_, _, _, _| panic!("unexpected process"))
    }

    fn approve(&self) -> OrchestrationRequest {
        let response = self.guarded(&self.request).unwrap();
        assert_eq!(response["status"], "review");
        assert!(!response.to_string().contains(&self.program.executable));
        assert_eq!(response["review"]["sha256"], self.program.sha256);
        assert_eq!(response["review"]["bytes"], 120);
        assert_eq!(response["review"]["validForMs"], 90000);
        let mut call = self.request.clone();
        call.request_id = "open".into();
        call.params["clineAcp"] = json!({
            "action":"open","reviewId":response["review"]["reviewId"],
            "programRef":response["review"]["programRef"],"approved":true,"checkPlan":true
        });
        call
    }

    fn cancel(&self) -> OrchestrationRequest {
        let mut cancel = self.request.clone();
        cancel.params["clineAcp"] = json!({"action":"cancel"});
        cancel
    }
}

#[test]
fn r1196_cline_preflight_and_explicit_mode_belong_to_the_original_subscription_once() {
    let f = Fixture::new();
    let approved = f.approve();
    for (path, value) in [
        ("/operationId", json!(Uuid::new_v4().to_string())),
        (
            "/subscriptionId",
            json!(f.service.subscribe("main").unwrap().subscription_id),
        ),
        ("/generation", json!("replacement")),
        ("/clineAcp/reviewId", json!("other")),
        ("/clineAcp/programRef", json!("b".repeat(64))),
        ("/clineAcp/approved", json!(false)),
        ("/clineAcp/checkPlan", json!(null)),
    ] {
        let mut altered = approved.clone();
        *altered.params.pointer_mut(path).unwrap() = value;
        assert!(f.guarded(&altered).is_err(), "{path}");
    }
    let result = f
        .call(&approved, |owner, pin, plan, signal| {
            assert!(plan && owner.current() && !signal.is_cancelled());
            assert_eq!(pin.reference, approved.params["clineAcp"]["programRef"]);
            process::Outcome::before_spawn(wire::Stage::ProgramChanged)
        })
        .unwrap();
    assert_eq!(result["status"], "completed");
    assert_eq!(result["receipt"]["observation"]["stage"], "programChanged");
    assert!(f.guarded(&approved).is_err());
    assert_eq!(f.guarded(&f.cancel()).unwrap()["status"], "notActive");
}

#[test]
fn r1196_cline_denies_other_principals_subscriptions_and_parameter_smuggling() {
    let mut f = Fixture::new();
    let initial = f.principal.clone();
    for invalid in [
        "subject", "dispatch", "epoch", "audience", "device", "channel", "role", "run",
    ] {
        f.principal = initial.clone();
        match invalid {
            "subject" => f.principal.subject = "other".into(),
            "dispatch" => f.principal.dispatch_id = Some("id".into()),
            "epoch" => f.principal.epoch = Some(1),
            "audience" => f.principal.audience = "cli".into(),
            "device" => f.principal.device_id = None,
            "channel" => f.principal.channel = "desktop:detached".into(),
            "role" => f.principal.role = PrincipalRole::Worker,
            _ => f.principal.run_id = Some("run".into()),
        }
        assert!(f.guarded(&f.request).is_err(), "{invalid}");
    }
    f.principal = initial;
    let detached = f.service.subscribe("detached").unwrap();
    assert!(
        !detached
            .capabilities
            .iter()
            .any(|v| v == "provider.clineAcpProbe")
    );
    let mut bad = f.request.clone();
    bad.params["subscriptionId"] = json!(detached.subscription_id);
    assert!(f.guarded(&bad).is_err());
    for key in [
        "executable",
        "workerSha256",
        "prompt",
        "credential",
        "cwd",
        "mcpServers",
        "version",
        "account",
    ] {
        for nested in [false, true] {
            let mut req = f.request.clone();
            let target = if nested {
                &mut req.params["clineAcp"]
            } else {
                &mut req.params
            };
            target[key] = json!("denied");
            assert!(
                !f.service.execute(&f.principal, req).ok,
                "{key} nested={nested}"
            );
        }
    }
}

#[test]
fn r1196_cline_review_replacement_expiry_and_cancellation_cannot_resume() {
    let f = Fixture::new();
    let stale = f.approve();
    let current = f.approve();
    assert_ne!(stale.params, current.params);
    assert!(f.guarded(&stale).is_err());
    let mut wrong = f.cancel();
    wrong.params["operationId"] = json!(Uuid::new_v4().to_string());
    assert_eq!(f.guarded(&wrong).unwrap()["status"], "notActive");
    assert_eq!(f.guarded(&f.cancel()).unwrap()["status"], "discarded");
    assert!(f.guarded(&current).is_err());
    let expired = f.approve();
    f.service
        .cline_probe
        .inner
        .update(|slot| {
            let Slot::Reviewed(ticket) = slot else {
                panic!()
            };
            ticket.instant -= REVIEW_TTL;
            Ok(())
        })
        .unwrap();
    assert!(f.guarded(&expired).is_err());
}

#[test]
fn r1196_cline_missing_configuration_is_actionable_and_never_opens_a_peer() {
    let f = Fixture::new();
    for (preparation, status) in [
        (program::Preparation::Missing, "unconfigured"),
        (program::Preparation::Mismatch, "programMismatch"),
    ] {
        let (_, value) = checked(
            &f.service,
            &f.principal,
            &f.request,
            f.epoch,
            |_, _| preparation,
            |_, _, _, _| panic!("no launch"),
        )
        .unwrap();
        assert_eq!(value["status"], status);
        assert!(value.get("review").is_none());
    }
}

#[test]
fn r1196_cline_inspect_releases_writer_and_blocks_a_second_launch_until_cancelled() {
    let f = Fixture::new();
    let (_, value) = checked(
        &f.service,
        &f.principal,
        &f.request,
        f.epoch,
        |_, live| {
            f.service.commit(|_| Ok(())).unwrap();
            assert!(live());
            assert_eq!(f.guarded(&f.request).unwrap()["status"], "busy");
            assert_eq!(f.guarded(&f.cancel()).unwrap()["status"], "cancelRequested");
            assert!(!live());
            program::Preparation::Mismatch
        },
        |_, _, _, _| panic!("no launch"),
    )
    .unwrap();
    assert_eq!(value["status"], "cancelled");
    let open = f.approve();
    let response = f
        .call(&open, |_, _, _, token| {
            f.service.commit(|_| Ok(())).unwrap();
            assert_eq!(f.guarded(&f.request).unwrap()["status"], "busy");
            assert!(f.guarded(&open).is_err());
            assert_eq!(f.guarded(&f.cancel()).unwrap()["status"], "cancelRequested");
            assert!(token.is_cancelled());
            process::Outcome::before_spawn(wire::Stage::LaunchFailed)
        })
        .unwrap();
    assert_eq!(response["receipt"]["observation"]["stage"], "cancelled");
    assert!(f.guarded(&open).is_err());
}

#[test]
fn r1196_cline_lost_owner_relock_or_shutdown_revoke_the_live_ticket_and_withhold_output() {
    for step in ["unsubscribe", "window", "relock", "shutdown"] {
        let f = Fixture::new();
        let open = f.approve();
        let response = f.call(&open, |owner, _, _, token| {
            let id = &owner.scope.subscription;
            match step {
                "unsubscribe" => {
                    assert!(f.service.unsubscribe(id));
                }
                "window" => {
                    assert!(f.service.unsubscribe_window(id, "main"));
                }
                "relock" => {
                    f.service.on_vault_locked(now_ms()).unwrap();
                    f.service.on_vault_unlocked();
                }
                _ => f.service.shutdown(),
            }
            assert!(token.is_cancelled() && !owner.current());
            process::Outcome::before_spawn(wire::Stage::LaunchFailed)
        });
        assert!(response.is_err(), "{step}");
        assert!(f.guarded(&open).is_err());
    }
}

#[test]
fn r1196_cline_unconfirmed_exit_fences_fresh_reviews_even_after_relock() {
    let mut f = Fixture::new();
    let open = f.approve();
    let result = f
        .call(&open, |_, _, _, _| process::Outcome {
            exit: process::Exit::Unconfirmed,
            observation: wire::Observation::failure(wire::Stage::ExitUnconfirmed),
        })
        .unwrap();
    assert_eq!(result["receipt"]["observation"]["exit"], "unconfirmed");
    assert_eq!(f.guarded(&f.request).unwrap()["status"], "quarantined");
    f.service.on_vault_locked(now_ms()).unwrap();
    f.service.on_vault_unlocked();
    f.epoch = f.service.vault_epoch();
    f.request.params["subscriptionId"] =
        json!(f.service.subscribe("main").unwrap().subscription_id);
    assert_eq!(f.guarded(&f.request).unwrap()["status"], "quarantined");
    assert_eq!(f.guarded(&f.cancel()).unwrap()["status"], "quarantined");
}
