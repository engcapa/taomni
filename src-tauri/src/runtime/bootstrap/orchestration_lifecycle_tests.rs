//! TASK-01 / D2: Windowless orchestration runtime lifecycle tests.
//! Covers drop-before-start, idempotent start, start failure rollback,
//! second-writer rejection, shared-desktop discovery preservation,
//! no-AppHandle run/event operations, and clean shutdown with zero leftovers.

use super::*;
use crate::orchestration::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
};
use crate::orchestration::ipc::DiscoveryRecord;
use crate::orchestration::service::OrchestrationService;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

fn headless_boot(dir: &std::path::Path) -> BootstrappedApplication {
    bootstrap(
        ProfilePaths::isolated(dir),
        StartupMode::Headless,
        Some(config()),
        false,
    )
    .expect("headless bootstrap")
}

fn desktop_boot(dir: &std::path::Path) -> BootstrappedApplication {
    bootstrap(
        ProfilePaths::isolated(dir),
        StartupMode::Desktop,
        Some(config()),
        false,
    )
    .expect("desktop bootstrap")
}

#[test]
fn drop_before_start_creates_no_listener_and_releases_writer_lease() {
    let root = tempfile::tempdir().unwrap();
    let discovery = root.path().join("orchestration.discovery.json");
    {
        let boot = headless_boot(root.path());
        assert!(!boot.runtime.started.load(Ordering::Acquire));
        assert!(!boot.state.core.orchestration.is_listening());
        assert!(boot.state.core.orchestration.service().is_primary_writer());
        assert!(!discovery.exists());
        // Drop without ever starting.
    }
    assert!(!discovery.exists());
    // Writer lease was cleanly released on drop; a fresh bootstrap succeeds.
    let recovered = headless_boot(root.path());
    assert!(
        recovered
            .state
            .core
            .orchestration
            .service()
            .is_primary_writer()
    );
}

#[tokio::test]
async fn start_is_idempotent_publishes_secure_socket_and_shutdown_leaves_no_residue() {
    let root = tempfile::tempdir().unwrap();
    let discovery_path = root.path().join("orchestration.discovery.json");
    let boot = headless_boot(root.path());
    assert!(!discovery_path.exists());
    assert!(!boot.state.core.orchestration.is_listening());

    boot.runtime.try_start().unwrap();
    assert!(boot.runtime.started.load(Ordering::Acquire));

    #[cfg(unix)]
    let (socket_path, socket_dir, first_instance_id) = {
        use std::os::unix::fs::PermissionsExt;
        assert!(boot.state.core.orchestration.is_listening());
        assert!(discovery_path.is_file());
        let raw = std::fs::read_to_string(&discovery_path).unwrap();
        let rec: DiscoveryRecord = serde_json::from_str(&raw).unwrap();
        assert_eq!(rec.protocol, ORCHESTRATION_PROTOCOL_V1);
        assert_eq!(rec.transport, "uds");
        assert_eq!(
            rec.instance_id,
            boot.state.core.orchestration.service().instance_id()
        );
        let sock = PathBuf::from(&rec.endpoint);
        assert!(sock.exists());
        let sock_dir = sock.parent().unwrap().to_path_buf();
        let dir_mode = std::fs::metadata(&sock_dir).unwrap().permissions().mode() & 0o777;
        let sock_mode = std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700, "UDS parent dir must be 0700");
        assert_eq!(sock_mode, 0o600, "UDS socket must be 0600");

        // Repeated start is strictly idempotent: same endpoint and instance ID.
        boot.runtime.try_start().unwrap();
        boot.runtime.start();
        let rec_after: DiscoveryRecord =
            serde_json::from_str(&std::fs::read_to_string(&discovery_path).unwrap()).unwrap();
        assert_eq!(rec_after.endpoint, rec.endpoint);
        assert_eq!(rec_after.instance_id, rec.instance_id);
        (sock, sock_dir, rec.instance_id)
    };

    // Graceful shutdown cleans up listener, discovery record, socket, and temp dir.
    boot.runtime.shutdown(&boot.state).await.unwrap();
    assert!(!boot.state.core.orchestration.is_listening());
    assert!(boot.state.core.orchestration.service().is_frozen());
    assert!(!discovery_path.exists());
    #[cfg(unix)]
    {
        assert!(!socket_path.exists(), "socket file must be removed");
        assert!(!socket_dir.exists(), "socket temp dir must be removed");
        let _ = first_instance_id;
    }

    // Starting after shutdown must fail and must not recreate discovery.
    assert!(boot.runtime.try_start().is_err());
    assert!(!boot.state.core.orchestration.is_listening());
    assert!(!discovery_path.exists());

    // Mutating requests are rejected after shutdown.
    let human = AuthenticatedPrincipal::desktop_human("headless", 100);
    let resp = boot.state.core.orchestration.execute(
        &human,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "post-shutdown-run".into(),
            command: "run.create".into(),
            params: json!({
                "projectId": "repo",
                "baseRef": "main",
                "objective": "Must fail after shutdown",
                "leadAgent": "Claude Code"
            }),
        },
    );
    assert!(!resp.ok);
    assert_eq!(resp.error.unwrap().code, ErrorCode::RuntimeUnavailable);
}

#[cfg(unix)]
#[test]
fn start_failure_rolls_back_cleanly_and_remains_retryable() {
    let root = tempfile::tempdir().unwrap();
    let discovery_path = root.path().join("orchestration.discovery.json");
    // Block atomic persist by placing a directory at the discovery file path.
    std::fs::create_dir(&discovery_path).unwrap();

    let boot = headless_boot(root.path());
    let err = boot
        .runtime
        .try_start()
        .expect_err("persist over directory must fail");
    assert!(!err.is_empty());
    assert!(
        !boot.runtime.started.load(Ordering::Acquire),
        "started flag must roll back on listener start failure"
    );
    assert!(!boot.state.core.orchestration.is_listening());
    assert!(boot.state.core.orchestration.listener_endpoint().is_none());

    // Remove blocker and retry — runtime must start cleanly.
    std::fs::remove_dir(&discovery_path).unwrap();
    boot.runtime.try_start().unwrap();
    assert!(boot.runtime.started.load(Ordering::Acquire));
    assert!(boot.state.core.orchestration.is_listening());
    assert!(discovery_path.is_file());
    let endpoint = boot.state.core.orchestration.listener_endpoint().unwrap();
    let sock_dir = endpoint.parent().unwrap().to_path_buf();

    // Dropping without explicit shutdown still tears down socket and discovery.
    drop(boot);
    assert!(!discovery_path.exists());
    assert!(!endpoint.exists());
    assert!(!sock_dir.exists());
}

#[tokio::test]
async fn second_writer_is_rejected_and_shared_desktop_preserves_primary_discovery() {
    let root = tempfile::tempdir().unwrap();
    let discovery_path = root.path().join("orchestration.discovery.json");
    let primary = desktop_boot(root.path());
    primary.runtime.try_start().unwrap();
    assert!(
        primary
            .state
            .core
            .orchestration
            .service()
            .is_primary_writer()
    );

    // Direct second writer attempt on the same profile fails immediately.
    let err = OrchestrationService::open_persistent(root.path(), "gen-2")
        .err()
        .expect("second writer must be rejected");
    assert_eq!(err, "orch.error.writerBusy");

    #[cfg(unix)]
    let primary_discovery = std::fs::read_to_string(&discovery_path).unwrap();

    // Shared Desktop mode allows a second desktop process, which must degrade
    // without touching the primary writer's discovery record or socket.
    let secondary = desktop_boot(root.path());
    assert!(
        !secondary
            .state
            .core
            .orchestration
            .service()
            .has_writer_lease()
    );
    assert!(secondary.state.core.orchestration.service().is_frozen());
    secondary.runtime.try_start().unwrap();
    assert!(!secondary.state.core.orchestration.is_listening());

    secondary.runtime.shutdown(&secondary.state).await.unwrap();
    drop(secondary);

    #[cfg(unix)]
    {
        assert!(discovery_path.is_file());
        assert_eq!(
            std::fs::read_to_string(&discovery_path).unwrap(),
            primary_discovery
        );
        let endpoint = primary
            .state
            .core
            .orchestration
            .listener_endpoint()
            .unwrap();
        assert!(endpoint.exists());
    }

    primary.runtime.shutdown(&primary.state).await.unwrap();
    assert!(!discovery_path.exists());
}

#[tokio::test]
async fn windowless_headless_creates_run_queries_events_and_persists_across_restart() {
    let root = tempfile::tempdir().unwrap();
    let run_id = {
        let boot = headless_boot(root.path());
        boot.runtime.try_start().unwrap();
        let human = AuthenticatedPrincipal::desktop_human("headless", 1_000);
        let generation = boot
            .state
            .core
            .orchestration
            .service()
            .generation()
            .to_string();

        let created = boot.state.core.orchestration.execute(
            &human,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: "headless-run-1".into(),
                command: "run.create".into(),
                params: json!({
                    "projectId": "/tmp/disposable-repo",
                    "baseRef": "main",
                    "objective": "Windowless headless run",
                    "leadAgent": "Claude Code"
                }),
            },
        );
        assert!(created.ok, "{created:?}");
        let run_id = created.result.unwrap()["runId"]
            .as_str()
            .unwrap()
            .to_string();

        assert!(boot.state.core.orchestration.is_supervisor_running());
        let task = boot.state.core.orchestration.execute(
            &human,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: "headless-task-1".into(),
                command: "task.create".into(),
                params: json!({
                    "runId": run_id,
                    "title": "Analyze repo without display",
                    "agentId": "Claude Code",
                    "dependsOn": [],
                    "spec": { "goal": "verify headless persistence", "planOnly": true },
                    "requestedScope": ["worktree:read"]
                }),
            },
        );
        assert!(task.ok, "{task:?}");

        let events = boot.state.core.orchestration.execute(
            &human,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: "headless-events-1".into(),
                command: "events.since".into(),
                params: json!({
                    "generation": generation,
                    "afterSeq": "0"
                }),
            },
        );
        assert!(events.ok, "{events:?}");
        let list = events.result.unwrap()["events"].as_array().unwrap().clone();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["eventType"], "run.created");
        assert_eq!(list[1]["eventType"], "task.ready");

        let snap = boot.state.core.orchestration.subscribe("headless").unwrap();
        assert_eq!(snap.runs.as_array().unwrap().len(), 1);
        assert_eq!(snap.tasks.as_array().unwrap().len(), 1);
        assert!(
            boot.state
                .core
                .orchestration
                .unsubscribe(&snap.subscription_id)
        );

        boot.runtime.shutdown(&boot.state).await.unwrap();
        run_id
    };

    // Reopen the same profile without a window and verify persisted Run & Task survive.
    let restarted = headless_boot(root.path());
    restarted.runtime.try_start().unwrap();
    let snap = restarted
        .state
        .core
        .orchestration
        .subscribe("headless")
        .unwrap();
    assert_eq!(snap.runs.as_array().unwrap()[0]["id"], run_id);
    assert_eq!(
        snap.tasks.as_array().unwrap()[0]["title"],
        "Analyze repo without display"
    );
    restarted.runtime.shutdown(&restarted.state).await.unwrap();
}
