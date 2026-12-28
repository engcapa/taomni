use super::*;

#[test]
fn exit_code_mapping_matches_contract() {
    assert_eq!(error_exit_code("INVALID_INPUT"), 2);
    assert_eq!(error_exit_code("IDEMPOTENCY_PARAM_MISMATCH"), 2);
    assert_eq!(error_exit_code("UNAUTHORIZED"), 3);
    assert_eq!(error_exit_code("SCOPE_DENIED"), 3);
    assert_eq!(error_exit_code("DISPATCH_FENCED"), 4);
    assert_eq!(error_exit_code("STALE_REVISION"), 4);
    assert_eq!(error_exit_code("RUNTIME_UNAVAILABLE"), 5);
    assert_eq!(error_exit_code("EFFECT_UNKNOWN"), 6);
}

#[test]
fn body_file_rejects_missing_or_directory() {
    assert!(read_safe_body_file(Path::new("/nonexistent/taomni-body.txt")).is_err());
    assert!(read_safe_body_file(Path::new("/tmp")).is_err());
}

#[test]
fn skills_get_orchestration_exits_zero() {
    let args = vec!["skills".into(), "get".into(), "orchestration".into()];
    assert_eq!(run_cli(&args), ExitCode::from(0));
}

#[test]
fn invalid_outcome_exits_two() {
    let args = vec![
        "orchestration".into(),
        "worker-done".into(),
        "--task-id".into(),
        "t-1".into(),
        "--dispatch-id".into(),
        "d-1".into(),
        "--revision".into(),
        "1".into(),
        "--outcome".into(),
        "maybe".into(),
    ];
    assert_eq!(run_cli(&args), ExitCode::from(2));
}

#[test]
fn task_create_and_progress_parse_cleanly() {
    let args: Vec<String> = [
        "orchestration",
        "task-create",
        "--run-id",
        "r1",
        "--title",
        "Build parser",
        "--agent",
        "Claude Code",
        "--scope",
        "worktree:read",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let (cmd, params) = parse_subcommand("task-create", &args).unwrap();
    assert_eq!(cmd, "task.create");
    assert_eq!(params["requestedScope"], json!(["worktree:read"]));
}

#[test]
fn redis_version_requests_only_a_released_snapshot() {
    assert!(parse_subcommand("redis-version", &[]).is_err());
    let (cmd, p) =
        parse_subcommand("redis-version", &["--session-id".into(), "s1".into()]).unwrap();
    assert_eq!(cmd, "domain.execute");
    assert_eq!(
        p,
        json!({"action":"redis.info_readonly","engine":"redis","targetSessionId":"s1"})
    );
}

#[test]
fn sqlite_describe_requires_an_exact_path_and_table_and_supports_one_ticket() {
    assert!(parse_subcommand("sqlite-describe", &[]).is_err());
    let args = [
        "--db-path",
        "sample.sqlite3",
        "--table",
        "items",
        "--approval-id",
        "appr-1",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    let (command, params) = parse_subcommand("sqlite-describe", &args).unwrap();
    assert_eq!(command, "domain.execute");
    assert_eq!(
        params,
        json!({"action":"db.describe_table","engine":"sqlite","dbPath":"sample.sqlite3","tableName":"items","approvalId":"appr-1"})
    );
}

#[test]
fn git_branch_command_has_no_caller_selected_repository_or_ref() {
    let (cmd, p) = parse_subcommand("git-branch", &[]).unwrap();
    assert_eq!(cmd, "domain.execute");
    assert_eq!(p, json!({"action":"git.branch"}));
}

#[test]
fn viewer_docx_command_binds_only_relative_document_path() {
    assert!(parse_subcommand("viewer-docx", &[]).is_err());
    let (cmd, p) =
        parse_subcommand("viewer-docx", &["--path".into(), "docs/report.docx".into()]).unwrap();
    assert_eq!(cmd, "domain.execute");
    assert_eq!(
        p,
        json!({"action":"viewer.read_docx","path":"docs/report.docx"})
    );
}

#[test]
fn file_stat_command_selects_only_relative_path() {
    assert!(parse_subcommand("file-stat", &[]).is_err());
    let (command, args) =
        parse_subcommand("file-stat", &["--path".into(), "docs/report.md".into()]).unwrap();
    assert_eq!(command, "domain.execute");
    assert_eq!(args, json!({"action":"fs.stat","path":"docs/report.md"}));
}
