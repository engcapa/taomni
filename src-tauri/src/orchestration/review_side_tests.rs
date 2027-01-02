//! Ordinary side-specific annotations on disposable persisted snapshots.
use super::*;
use serde_json::{Value, json};

fn fixture() -> OrchestrationStore {
    let s = OrchestrationStore::open_in_memory("review-sides").unwrap();
    s.conn.execute_batch(
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
         VALUES('run','fixture','main','review','desktop-human','Claude Code','supervised.v1','active',1);
         INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
         VALUES('task','run','diff','Claude Code','branch','{}','[]','ready',2,2);",
    ).unwrap();
    s
}

fn save(s: &OrchestrationStore, id: &str, revision: u32, base: &str, updated: &str) {
    let rows = compute_structured_diff_lines(base, updated);
    s.conn.execute(
        "INSERT INTO review_snapshots(snapshot_id,task_id,revision,repo_root,base_commit,file_path,
          base_blob,reviewed_blob,diff_lines_json,created_at)
         VALUES(?1,'task',?2,'/fixture',?3,'example.txt',?4,?5,?6,?7)",
        rusqlite::params![id, revision, "a".repeat(40), "b".repeat(40),
            format!("{revision:040x}"), serde_json::to_string(&rows).unwrap(), revision*10],
    ).unwrap();
}

fn note(id: &str, side: Option<Value>, start: i64, end: i64) -> Value {
    let mut p = json!({"id":id, "taskId":"task", "snapshotId":"one",
        "startLine":start, "endLine":end, "body":"review this range"});
    if let Some(side) = side {
        p["side"] = side;
    }
    p
}

fn annotate(s: &mut OrchestrationStore, p: &Value) -> Result<(String, u64), OrchestrationError> {
    s.review_command("review.annotate", p, "desktop-human", 11)
}

fn rows(s: &OrchestrationStore) -> Value {
    s.project_reviews(&mut json!([{"id":"task"}])).unwrap()
}

#[test]
fn ordinary_base_deleted_multiline_round_trips_without_becoming_modified() {
    let mut s = fixture();
    save(&s, "one", 1, "keep\nold first\nold second\n", "keep\n");
    annotate(&mut s, &note("base", Some(json!("base")), 2, 3)).unwrap();
    let r = rows(&s);
    assert_eq!(r[0]["side"], "base");
    assert_eq!(r[0]["startLine"], 2);
    assert_eq!(r[0]["endLine"], 3);
    assert_eq!(r[0]["filePath"], "example.txt");
    // Historical annotation retains its exact original side and slice.
    save(&s, "two", 2, "keep\nold first\nold second\n", "keep\nnew\n");
    let r = rows(&s);
    assert_eq!(r[0]["status"], "outdated");
    assert_eq!(r[0]["originalSnippet"], "old first\nold second");
    assert_eq!(r[0]["side"], "base");
}

#[test]
fn ordinary_deleted_only_rows_cannot_create_modified_line_annotations() {
    let mut s = fixture();
    save(&s, "one", 1, "keep\nold first\nold second\n", "keep\n");
    for (id, side) in [("legacy", None), ("explicit", Some(json!("modified")))] {
        assert!(annotate(&mut s, &note(id, side, 2, 3)).is_err(), "{id}");
    }
    assert_eq!(rows(&s), json!([]));
    assert_eq!(
        s.conn
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    annotate(&mut s, &note("legacyValid", None, 1, 1)).unwrap();
    annotate(
        &mut s,
        &note("explicitValid", Some(json!("modified")), 1, 1),
    )
    .unwrap();
    assert!(
        rows(&s)
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["side"] == "modified")
    );
}

#[test]
fn ordinary_base_and_modified_ranges_use_distinct_snapshot_coordinates() {
    let mut s = fixture();
    save(
        &s,
        "one",
        1,
        "old first\nold second\n",
        "new first\nnew second\n",
    );
    annotate(&mut s, &note("base", Some(json!("base")), 1, 2)).unwrap();
    annotate(&mut s, &note("modified", Some(json!("modified")), 1, 2)).unwrap();
    save(
        &s,
        "two",
        2,
        "old first\nold second\n",
        "changed first\nchanged second\n",
    );
    let r = rows(&s);
    assert_eq!(r[0]["originalSnippet"], "old first\nold second");
    assert_eq!(r[1]["originalSnippet"], "new first\nnew second");
    assert_eq!(r[0]["side"], "base");
    assert_eq!(r[1]["side"], "modified");
}

#[test]
fn ordinary_base_insertion_and_unwitnessed_legacy_columns_fail_closed() {
    let mut s = fixture();
    save(&s, "one", 1, "keep\n", "keep\nnew first\nnew second\n");
    assert!(annotate(&mut s, &note("invalid", Some(json!("base")), 2, 3)).is_err());
    for side in [json!("file"), json!(null), json!("other")] {
        assert!(annotate(&mut s, &note("invalid", Some(side), 1, 1)).is_err());
    }
    // Older persisted snapshots can have no baseLine on a context row.
    // A modified-side range remains valid; do not infer an old base position.
    s.conn
        .execute(
            "UPDATE review_snapshots SET diff_lines_json=?1 WHERE snapshot_id='one'",
            [json!([{"line":1,"kind":"ctx","text":"keep"}]).to_string()],
        )
        .unwrap();
    assert!(annotate(&mut s, &note("unwitnessed", Some(json!("base")), 1, 1)).is_err());
    annotate(&mut s, &note("legacy", None, 1, 1)).unwrap();
    assert_eq!(rows(&s)[0]["side"], "modified");
}

#[test]
fn ordinary_legacy_plan_review_keeps_its_valid_modified_range() {
    let mut s = fixture();
    let mut tasks = json!([{"id":"task","title":"diff","agentId":"Claude Code",
        "branch":"branch","runId":"run"}]);
    s.project_reviews(&mut tasks).unwrap();
    let sid = tasks[0]["review"]["id"].clone();
    let mut p = note("plan", None, 1, 2);
    p["snapshotId"] = sid;
    annotate(&mut s, &p).unwrap();
    assert_eq!(rows(&s)[0]["side"], "modified");
    p["id"] = json!("unsupported");
    p["side"] = json!("base");
    assert!(annotate(&mut s, &p).is_err());
}

#[test]
fn ordinary_base_remap_requires_exact_unique_comparable_base_lines() {
    let mut s = fixture();
    let base = "duplicate\nunique\nduplicate\n";
    save(&s, "one", 1, base, "first change\n");
    annotate(&mut s, &note("unique", Some(json!("base")), 2, 2)).unwrap();
    annotate(&mut s, &note("duplicate", Some(json!("base")), 1, 1)).unwrap();
    save(&s, "two", 2, base, "second change\nnext\n");
    let report = s
        .remap_reviews_to_snapshot("task", "one", "two", 21)
        .unwrap();
    assert_eq!(report.remapped_ids, ["unique"]);
    assert_eq!(report.outdated_ids, ["duplicate"]);
    let r = rows(&s);
    assert_eq!(r[0]["snapshotId"], "two");
    assert_eq!(r[0]["side"], "base");
    assert_eq!(r[0]["startLine"], 2);
    assert_eq!(r[1]["snapshotId"], "one");
    assert_eq!(r[1]["side"], "base");
    assert_eq!(r[1]["originalSnippet"], "duplicate");
}

#[cfg(target_os = "linux")]
#[test]
fn ordinary_real_git_capture_preserves_base_and_modified_annotation_coordinates() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .current_dir(repo)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    // Only disposable synthetic content and local commits, no remotes.
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    std::fs::write(repo.join("example.txt"), "keep\nold first\nold second\n").unwrap();
    git(&["add", "example.txt"]);
    git(&["commit", "-qm", "base"]);
    let oid = WorktreeManager::run_safe_git(repo, &["rev-parse", "HEAD"]).unwrap();
    std::fs::write(repo.join("example.txt"), "keep\n").unwrap();
    let mut s = fixture();
    let snap =
        capture_git_diff_snapshot(&mut s, "task", repo, &oid, "example.txt", None, 10).unwrap();
    let base = snap
        .lines
        .iter()
        .filter(|row| row.kind == "del")
        .map(|row| (row.base_line, row.text.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(base, [(Some(2), "old first"), (Some(3), "old second")]);
    let mut p = note("base", Some(json!("base")), 2, 3);
    p["snapshotId"] = json!(snap.snapshot_id);
    annotate(&mut s, &p).unwrap();
    p["id"] = json!("modified");
    p["side"] = json!("modified");
    assert!(annotate(&mut s, &p).is_err());
    p["startLine"] = json!(1);
    p["endLine"] = json!(1);
    annotate(&mut s, &p).unwrap();
    std::fs::write(repo.join("example.txt"), "keep\nnew\n").unwrap();
    let next =
        capture_git_diff_snapshot(&mut s, "task", repo, &oid, "example.txt", None, 20).unwrap();
    let r = rows(&s);
    assert_eq!(r[0]["originalSnippet"], "old first\nold second");
    assert_eq!(r[0]["side"], "base");
    assert_eq!(r[1]["originalSnippet"], "keep");
    assert_eq!(r[1]["side"], "modified");
    let report = s
        .remap_reviews_to_snapshot("task", &snap.snapshot_id, &next.snapshot_id, 21)
        .unwrap();
    assert_eq!(report.remapped_ids.len(), 2);
    assert!(report.outdated_ids.is_empty());
    assert!(
        rows(&s)
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["snapshotId"] == next.snapshot_id)
    );
}

#[test]
fn ordinary_explicit_side_rejects_sparse_duplicate_and_nonexistent_coordinates() {
    let mut s = fixture();
    save(&s, "one", 1, "keep\nold\n", "keep\nnew\n");
    let invalid = [
        (
            "base",
            json!([
                {"line":1,"baseLine":1,"kind":"ctx","text":"keep"},
                {"line":3,"baseLine":3,"kind":"del","text":"old"}
            ]),
        ),
        (
            "base",
            json!([
                {"line":1,"baseLine":1,"kind":"ctx","text":"keep"},
                {"line":2,"baseLine":1,"kind":"del","text":"old"}
            ]),
        ),
        (
            "modified",
            json!([
                {"line":1,"baseLine":1,"kind":"ctx","text":"keep"},
                {"line":3,"kind":"add","text":"new"}
            ]),
        ),
        (
            "modified",
            json!([
                {"line":1,"baseLine":1,"kind":"ctx","text":"keep"},
                {"line":1,"kind":"add","text":"new"}
            ]),
        ),
    ];
    // Deliberately incomplete historical metadata, not a new writer format.
    for (side, rows) in invalid {
        s.conn
            .execute(
                "UPDATE review_snapshots SET diff_lines_json=?1 WHERE snapshot_id='one'",
                [rows.to_string()],
            )
            .unwrap();
        assert!(annotate(&mut s, &note("invalid", Some(json!(side)), 1, 1)).is_err());
    }
    let exact = compute_structured_diff_lines("keep\nold\n", "keep\nnew\n");
    s.conn
        .execute(
            "UPDATE review_snapshots SET diff_lines_json=?1 WHERE snapshot_id='one'",
            [serde_json::to_string(&exact).unwrap()],
        )
        .unwrap();
    for side in ["base", "modified"] {
        for (start, end) in [(0, 1), (2, 1), (1, 3), (i64::MAX, i64::MAX)] {
            assert!(annotate(&mut s, &note("invalid", Some(json!(side)), start, end)).is_err());
        }
        annotate(&mut s, &note(side, Some(json!(side)), 1, 2)).unwrap();
    }
    assert_eq!(rows(&s).as_array().unwrap().len(), 2);
}

#[cfg(target_os = "linux")]
fn captured_base_end(base: &[u8], last_line: usize, expected: &str) {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .current_dir(repo)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    git(&["config", "core.autocrlf", "false"]);
    std::fs::write(repo.join("example.txt"), base).unwrap();
    git(&["add", "example.txt"]);
    git(&["commit", "-qm", "base"]);
    let oid = WorktreeManager::run_safe_git(repo, &["rev-parse", "HEAD"]).unwrap();
    std::fs::write(repo.join("example.txt"), "changed\n").unwrap();
    let mut s = fixture();
    let snap =
        capture_git_diff_snapshot(&mut s, "task", repo, &oid, "example.txt", None, 10).unwrap();
    let row = snap
        .lines
        .iter()
        .find(|r| r.base_line == Some(last_line))
        .expect("captured trailing base line");
    assert_eq!(row.text, expected);
    let mut p = note(
        "base-end",
        Some(json!("base")),
        last_line as i64,
        last_line as i64,
    );
    p["snapshotId"] = json!(snap.snapshot_id);
    annotate(&mut s, &p).unwrap();
    // A second snapshot projects the retained exact old-side text, even empty.
    std::fs::write(repo.join("example.txt"), "changed again\n").unwrap();
    capture_git_diff_snapshot(&mut s, "task", repo, &oid, "example.txt", None, 20).unwrap();
    assert_eq!(rows(&s)[0]["originalSnippet"], expected);
}

#[cfg(target_os = "linux")]
#[test]
fn ordinary_capture_lf_trailing_blank_base_line_is_not_discarded() {
    captured_base_end(b"first\n\n", 2, "");
    captured_base_end(b"\n", 1, "");
}

#[cfg(target_os = "linux")]
#[test]
fn ordinary_capture_crlf_trailing_blank_base_line_is_not_a_stray_carriage_return() {
    captured_base_end(b"first\r\n\r\n", 2, "");
}

#[cfg(target_os = "linux")]
#[test]
fn ordinary_capture_no_final_newline_preserves_the_real_last_line() {
    captured_base_end(b"first", 1, "first");
}

#[cfg(target_os = "linux")]
fn independent_capture_bytes(
    base: &[u8],
    modified: &[u8],
) -> (OrchestrationStore, tempfile::TempDir, CapturedDiffSnapshot) {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .current_dir(repo)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    std::fs::write(repo.join("example.txt"), base).unwrap();
    git(&["add", "example.txt"]);
    git(&["commit", "-qm", "base"]);
    let oid = WorktreeManager::run_safe_git(repo, &["rev-parse", "HEAD"]).unwrap();
    std::fs::write(repo.join("example.txt"), modified).unwrap();
    let mut s = fixture();
    let snap =
        capture_git_diff_snapshot(&mut s, "task", repo, &oid, "example.txt", None, 10).unwrap();
    (s, dir, snap)
}
#[cfg(target_os = "linux")]
#[test]
fn independent_real_git_base_trailing_blank_line_has_original_coordinate() {
    let (mut s, _repo, snap) = independent_capture_bytes(b"first\n\n", b"first\n");
    let raw = serde_json::to_string(&snap.lines).unwrap();
    println!("actual base trailing blank deletion: {raw}");
    let mut p = note("blank", Some(json!("base")), 2, 2);
    p["snapshotId"] = json!(snap.snapshot_id);
    let result = annotate(&mut s, &p);
    println!("actual base line2 annotation: {result:?}");
    assert_eq!(
        ranges::Side::Base.lines(&raw),
        Some(vec!["first".into(), "".into()])
    );
    assert!(result.is_ok());
}
#[cfg(target_os = "linux")]
#[test]
fn independent_real_git_unchanged_crlf_does_not_fabricate_final_line_change() {
    let (_s, _repo, snap) = independent_capture_bytes(b"one\r\ntwo\r\n", b"one\r\ntwo\r\n");
    println!(
        "actual unchanged CRLF original: {}",
        serde_json::to_string(&snap.lines).unwrap()
    );
    assert_eq!(snap.base_blob, snap.reviewed_blob);
    assert_eq!(snap.lines.len(), 2);
    assert!(snap.lines.iter().all(|row| row.kind == "ctx"));
    assert_eq!(snap.lines[1].text, "two");
}
