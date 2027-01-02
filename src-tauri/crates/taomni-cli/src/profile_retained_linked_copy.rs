//! One separately authorized, linked offline copy. No live profile path,
//! database access, ACL mutation, or restore permission is available.
use super::{ExitCode, Selection, failure, selection};

pub(in crate::profile_privacy::retained) const MODE: &str = "--agent-retained-linked-copy";

fn option(args: &[String]) -> Option<Selection<'_>> {
    let [mode, fields @ .., link, size, json] = args else {
        return None;
    };
    if mode != MODE
        || link != "--verified-member-commit-link"
        || size != "--verified-member-size"
        || json != "--json"
    {
        return None;
    }
    let row = selection(fields, "--linked-copy-stdin")?;
    (row.id != row.generation).then_some(row)
}

pub(in crate::profile_privacy::retained) fn run(args: &[String]) -> ExitCode {
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some(row) => inspect(row),
    }
}

#[cfg(windows)]
fn inspect(row: Selection<'_>) -> ExitCode {
    use std::io::IsTerminal;
    use taomni_profile_locks::windows_private_files::pending_agent_restore::{
        RetainedCopyError, inspect_retained_linked_copy,
    };
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return failure("RETAINED_LINKED_COPY_STREAM_REQUIRED", 2);
    }
    match inspect_retained_linked_copy(
        stdin.lock(),
        row.commit,
        row.generation,
        row.id,
        row.ordinal,
        row.name,
    ) {
        Ok(copy) => crate::emit_json_and_exit(
            &report(
                &copy.member.id,
                copy.member.ordinal,
                copy.member.name,
                copy.empty,
            ),
            0,
        ),
        Err(error) => failure(
            match error {
                RetainedCopyError::Stream => "RETAINED_LINKED_COPY_STREAM_INVALID",
                RetainedCopyError::Evidence => "RETAINED_LINKED_COPY_EVIDENCE_FAILED",
                RetainedCopyError::Content => "RETAINED_LINKED_COPY_CONTENT_FAILED",
            },
            5,
        ),
    }
}

#[cfg(any(windows, test))]
fn report(id: &str, ordinal: u32, name: &str, empty: bool) -> serde_json::Value {
    serde_json::json!({
        "ok":true,"scope":"agent-retained-linked-copy",
        "originalMatched":true,"memberCommitMatched":true,"memberDigestMatched":true,
        "copyLengthMatched":true,"copyDigestMatched":true,
        "sourceVerified":false,"profileChecked":false,"restoreAuthorized":false,"applied":false,
        "member":{"id":id,"ordinal":ordinal,"name":name,"empty":empty}
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile_privacy::retained;

    const GENERATION: &str = "31b4436f-441e-4627-a98d-302579666d19";
    const ID: &str = "7b1df879-a736-4c8f-b50f-6533c68960c8";

    fn words() -> Vec<String> {
        [
            MODE,
            "--linked-copy-stdin",
            "--commit-sha256",
            &"c".repeat(64),
            "--original-generation",
            GENERATION,
            "--restore-id",
            ID,
            "--ordinal",
            "7",
            "--agent-file",
            "orchestration.db-wal",
            "--verified-independent-record",
            "--verified-member-record",
            "--verified-member-commit-link",
            "--verified-member-size",
            "--json",
        ]
        .map(String::from)
        .into()
    }

    #[test]
    fn r2911_linked_single_copy_has_its_own_stream_and_explicit_independent_binding() {
        let args = words();
        assert!(retained::handles(&args));
        assert!(retained::option(&args).is_none());
        assert!(super::super::option(&args).is_none());
        assert!(super::super::published(&args).is_none());
        let row = option(&args).unwrap();
        assert_eq!(row.commit, [0xcc; 32]);
        assert_eq!(row.generation, GENERATION);
        assert_eq!(row.id, ID);
        assert_eq!(row.ordinal, 7);
        assert_eq!(row.name, "orchestration.db-wal");
        for n in 0..args.len() {
            let mut missing = args.clone();
            missing.remove(n);
            assert!(option(&missing).is_none(), "missing {n}");
            let mut repeated = args.clone();
            repeated.insert(n, args[n].clone());
            assert!(option(&repeated).is_none(), "repeated {n}");
        }
        for (n, value) in [
            (0, "--agent-retained-member-copy"),
            (0, "--agent-retained-copy-set"),
            (1, "--member-copy-stdin"),
            (1, "--copy-set-stdin"),
            (3, &"0".repeat(64)),
            (3, &"C".repeat(64)),
            (5, ID),
            (7, GENERATION),
            (9, "070"),
            (9, "8"),
            (11, "orchestration.db"),
            (11, "..\\orchestration.db-wal"),
            (12, "--confirm-review"),
            (13, "--verified-member-records"),
            (14, "--verified-independent-record"),
            (15, "--verified-member-sizes"),
        ] {
            let mut changed = words();
            changed[n] = value.into();
            assert!(option(&changed).is_none(), "field {n}");
        }
        for extra in [
            "--profile-dir",
            "--member-sha256",
            "--copy-path",
            "--journal-path",
            "--confirm-review",
            "--apply",
            "--restore-authorized",
        ] {
            let mut changed = words();
            changed.splice(16..16, [extra.into(), "unrelated".into()]);
            assert!(option(&changed).is_none(), "{extra}");
        }
    }

    #[test]
    fn r2912_linked_single_report_is_only_the_independently_matched_stream() {
        for empty in [false, true] {
            let value = report(ID, 7, "orchestration.db-wal", empty);
            assert_eq!(
                value,
                serde_json::json!({
                    "ok":true,"scope":"agent-retained-linked-copy",
                    "originalMatched":true,"memberCommitMatched":true,"memberDigestMatched":true,
                    "copyLengthMatched":true,"copyDigestMatched":true,
                    "sourceVerified":false,"profileChecked":false,"restoreAuthorized":false,"applied":false,
                    "member":{"id":ID,"ordinal":7,"name":"orchestration.db-wal","empty":empty}
                })
            );
            for private in [
                GENERATION,
                "memberSha256",
                "commitSha256",
                "bytes",
                "path",
                "token",
            ] {
                assert!(!value.to_string().contains(private));
            }
        }
    }

    #[test]
    fn r2912_cli_guide_declares_single_linked_record_and_exact_binary_framing() {
        let guide = include_str!("orchestration-skill.md");
        let prefix = format!("`taomni-cli orchestration profile-privacy {MODE} ");
        let line = guide
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap();
        let args: Vec<_> = line
            .trim_matches('`')
            .strip_prefix("taomni-cli orchestration profile-privacy ")
            .unwrap()
            .replace("\"<independent-commit-digest>\"", &"c".repeat(64))
            .replace("\"<independent-generation>\"", GENERATION)
            .replace("\"<original-id>\"", ID)
            .replace("\"<original-number>\"", "7")
            .replace("\"<agent-name>\"", "orchestration.db-wal")
            .split_ascii_whitespace()
            .map(String::from)
            .collect();
        assert_eq!(args, words());
        assert!(guide.contains("scope=agent-retained-linked-copy"));
        assert!(guide.contains("memberCommitMatched=true"));
    }
}
