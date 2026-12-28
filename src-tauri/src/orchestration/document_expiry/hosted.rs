//! Abruptly stop a disposable child at either side of the unlink. No
//! original profile path or filename is accepted from the test runner.
use super::*;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CUT: &str = "TAOMNI_QA_PRIVATE_COPY_CUT";
pub(in crate::orchestration::document_undo::expiry) fn cut(dir: &Path, stage: &str) {
    if std::env::var(CUT).as_deref() != Ok(stage) {
        return;
    }
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile = dir.parent().unwrap();
    assert_eq!(
        profile.parent().unwrap(),
        std::env::temp_dir().canonicalize().unwrap()
    );
    fs::write(profile.join("checkpoint"), stage).unwrap();
    std::thread::sleep(Duration::from_secs(30));
    panic!("parent did not stop the child");
}

#[test]
#[ignore = "Hosted Unix process interruption inside a disposable SQLite writer"]
fn orchestration_native_private_copy_interruption_needs_new_consent() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    if let Ok(stage) = std::env::var(CUT) {
        assert!(matches!(stage.as_str(), "staged" | "missing"));
        let f = Fixture::new();
        let confirm = f.apply(&f.review());
        fs::write(
            f.dir.parent().unwrap().join("decision"),
            json!([f.run, confirm]).to_string(),
        )
        .unwrap();
        f.command(confirm).unwrap();
        panic!("expected an interruption");
    }
    for state in ["staged", "missing"] {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "orchestration_native_private_copy_interruption_needs_new_consent",
                "--ignored",
                "--test-threads=1",
            ])
            .env("TMPDIR", &root)
            .env(CUT, state)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let profile = loop {
            assert!(
                child.try_wait().unwrap().is_none(),
                "child exited before checkpoint"
            );
            if let Some(p) = fs::read_dir(&root)
                .unwrap()
                .filter_map(|v| v.ok().map(|e| e.path()))
                .find(|path| {
                    fs::read_to_string(path.join("checkpoint")).is_ok_and(|value| value == state)
                })
            {
                break p;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("timed out before {state}");
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());
        let (run, previous): (String, Value) =
            serde_json::from_slice(&fs::read(profile.join("decision")).unwrap()).unwrap();
        let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
        let call = |command: Value| {
            execute(
                &owner,
                "main",
                owner.vault_epoch(),
                json!({"runId":run,"generation":"g","command":command}),
            )
        };
        assert!(call(previous.clone()).is_err());
        let page = call(json!({"type":"preview"})).unwrap();
        let row = &page["items"][0];
        assert_eq!(row["state"], state);
        assert_eq!(row["id"], previous["id"]);
        let path = profile
            .join("document-undo")
            .join(format!(".taomni-expire-{}", row["id"].as_str().unwrap()));
        assert_eq!(path.try_exists().unwrap(), state == "staged");
        let fresh =
            json!({"type":"apply","id":row["id"],"previewId":page["previewId"],"confirmed":true});
        let done = call(fresh.clone()).unwrap();
        assert_eq!(
            done["status"],
            if state == "staged" {
                "removed"
            } else {
                "absenceRecorded"
            }
        );
        assert!(call(fresh).is_err());
        assert!(!path.try_exists().unwrap());
        assert_eq!(
            fs::read_to_string(profile.join("tree/report-0.md")).unwrap(),
            "reviewed"
        );
        drop(owner);
        scratch.close().unwrap();
    }
}
