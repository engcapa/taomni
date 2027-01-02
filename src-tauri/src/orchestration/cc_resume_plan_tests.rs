//! Parameter construction only. Never create a command or touch a credential.
use super::*;
use crate::orchestration::supervisor_actors::build_claude_launch_plan;

fn plan(id: Option<&str>) -> CcLaunchPlan {
    build_claude_launch_plan(
        "unused".into(),
        "synthetic".into(),
        3,
        3,
        id.map(str::to_owned),
        Some("claude-fixture"),
        true,
        None,
        Vec::new(),
    )
}

#[test]
fn r2791_explicit_invalid_resume_never_downgrades_to_a_fresh_prompt() {
    for invalid in [
        "",
        " ",
        "\t",
        " padded",
        "padded ",
        "a\nb",
        "x\0y",
        "--verbose",
    ] {
        let rejected = plan(Some(invalid)).checked_launch_args().unwrap_err();
        assert_eq!(rejected.code, ErrorCode::Conflict);
        assert_eq!(rejected.message_key, "orch.error.resumeContextMissing");
        assert!(!rejected.retryable && rejected.details.is_none());
    }
}

#[test]
fn r2791_fresh_and_explicit_reopen_keep_the_same_restrictions_and_exact_init_id() {
    let id = "cc-session-3";
    for request in [None, Some(id)] {
        let plan = plan(request);
        let (args, expected) = plan.checked_launch_args().unwrap();
        assert_eq!(expected.as_deref(), request);
        let mut resumes = args
            .iter()
            .enumerate()
            .filter(|(_, arg)| *arg == "--resume");
        assert_eq!(resumes.next().map(|(i, _)| args[i + 1].as_str()), request);
        assert!(resumes.next().is_none());
        assert!(args.contains(&"--restricted".to_owned()));
        for pair in [
            ["--permission-prompts", "host"],
            ["--disallowedTools", "Edit,Write,NotebookEdit"],
            ["--model", "claude-fixture"],
        ] {
            assert!(args.windows(2).any(|args| args == pair));
        }
        assert!(
            plan.extra_env
                .contains(&("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()))
        );
    }
}
