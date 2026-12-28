//! Hosted only. Stop a disposable process inside the second transaction
//! and again just after that transaction has been committed.
use super::*;
use crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1;
use std::{
    fs,
    process::{Command as Process, Stdio},
    time::{Duration, Instant},
};

const CUT: &str = "TAOMNI_QA_USAGE_IMPORT_CUT";
pub(super) fn cut(job: &Job, point: &str) {
    if job.batches != 2 || std::env::var(CUT).as_deref() != Ok(point) {
        return;
    }
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let dir = std::env::temp_dir().canonicalize().unwrap();
    fs::write(dir.join("checkpoint"), point).unwrap();
    std::thread::sleep(Duration::from_secs(30));
    panic!("parent did not stop the child");
}

fn request(dir: &Path, id: &str, ticket: Option<&str>) -> OrchestrationRequest {
    OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: id.into(),
        command: COMMAND.into(),
        params: json!({"directory":dir,"provider":"auto","resumeTicket":ticket}),
    }
}

#[test]
#[ignore = "Requires a hosted disposable process and OS termination"]
fn orchestration_native_usage_import_resumes_only_durable_batches() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
    if let Ok(stage) = std::env::var(CUT) {
        assert!(matches!(stage.as_str(), "during" | "after"));
        let root = std::env::temp_dir().canonicalize().unwrap();
        let owner = OrchestrationService::open_persistent(&root.join("profile"), "g").unwrap();
        owner.execute(&actor, request(&root.join("logs"), "original", None));
        panic!("expected stop during the second batch");
    }

    for (point, saved) in [("during", 64), ("after", 128)] {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap();
        let dir = root.join("logs");
        let profile = root.join("profile");
        fs::create_dir(&dir).unwrap();
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&profile).unwrap();
        fs::write(
            dir.join("meter.jsonl"),
            (0..150).map(tests::line).collect::<String>(),
        )
        .unwrap();
        let mut child = Process::new(std::env::current_exe().unwrap())
            .args([
                "orchestration_native_usage_import_resumes_only_durable_batches",
                "--ignored",
                "--test-threads=1",
            ])
            .env("TMPDIR", &root)
            .env(CUT, point)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while !fs::read_to_string(root.join("checkpoint")).is_ok_and(|s| s == point) {
            assert!(
                child.try_wait().unwrap().is_none(),
                "child exited before {point}"
            );
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("timed out before {point}");
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());

        let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
        let status = status(&owner, &actor, "g", owner.vault_epoch()).unwrap();
        let job = &status["job"];
        assert_eq!(job["phase"], "interrupted");
        assert_eq!(job["report"]["recordsUpserted"], saved);
        let bytes = (0..saved).map(|n| tests::line(n).len()).sum::<usize>();
        assert_eq!(job["committedBytes"], bytes.to_string());
        assert!(!owner.execute(&actor, request(&dir, "original", None)).ok);
        let ticket = Some(job["ticket"].as_str().unwrap());
        let reply = owner.execute(&actor, request(&dir, "continue", ticket));
        assert_eq!(reply.result.unwrap()["recordsUpserted"], 150 - saved);
        assert!(!owner.execute(&actor, request(&dir, "again", ticket)).ok);
        let total: i64 = owner
            .store_guard()
            .unwrap()
            .conn
            .query_row("SELECT COUNT(*) FROM usage_records", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 150);
        drop(owner);
        scratch.close().unwrap();
    }
}
