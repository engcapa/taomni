//! Compare one separately supplied binary copy. No path, ACL, restore
//! authorization, member digest or database bytes can be passed in argv.
use super::{ExitCode, Selection, failure, selection};

pub(in crate::profile_privacy::retained) const MODE: &str = "--agent-retained-member-copy";

fn option(args: &[String]) -> Option<Selection<'_>> {
    let [mode, fields @ .., size, json] = args else {
        return None;
    };
    if mode != MODE || size != "--verified-member-size" || json != "--json" {
        return None;
    }
    selection(fields, "--member-copy-stdin")
}

pub(in crate::profile_privacy::retained) fn run(args: &[String]) -> ExitCode {
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some(selection) => inspect(selection),
    }
}

#[cfg(windows)]
fn inspect(selection: Selection<'_>) -> ExitCode {
    use std::io::IsTerminal;
    use taomni_profile_locks::windows_private_files::pending_agent_restore::{
        RetainedCopyError, inspect_retained_member_copy,
    };
    let input = std::io::stdin();
    if input.is_terminal() {
        return failure("RETAINED_COPY_STREAM_REQUIRED", 2);
    }
    match inspect_retained_member_copy(
        input.lock(),
        selection.commit,
        selection.generation,
        selection.id,
        selection.ordinal,
        selection.name,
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
                RetainedCopyError::Stream => "RETAINED_COPY_STREAM_INVALID",
                RetainedCopyError::Evidence => "RETAINED_COPY_EVIDENCE_FAILED",
                RetainedCopyError::Content => "RETAINED_COPY_CONTENT_FAILED",
            },
            5,
        ),
    }
}

#[cfg(any(windows, test))]
fn report(id: &str, ordinal: u32, name: &str, empty: bool) -> serde_json::Value {
    serde_json::json!({
        "ok":true,"scope":"agent-retained-member-copy","originalMatched":true,
        "memberDigestMatched":true,"copyLengthMatched":true,"copyDigestMatched":true,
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
            "--member-copy-stdin",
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
            "--verified-member-size",
            "--json",
        ]
        .map(String::from)
        .into()
    }

    #[test]
    fn r2748_copy_requires_its_own_exact_stream_and_all_independent_confirmations() {
        let args = words();
        assert!(retained::handles(&args));
        assert!(retained::option(&args).is_none());
        assert!(super::super::published(&args).is_none());
        assert!(super::super::option(&args).is_none());
        let row = option(&args).unwrap();
        assert_eq!(row.commit, [0xcc; 32]);
        assert_eq!(row.generation, GENERATION);
        assert_eq!(row.id, ID);
        assert_eq!(row.ordinal, 7);
        assert_eq!(row.name, "orchestration.db-wal");
        for i in 0..args.len() {
            let mut missing = words();
            missing.remove(i);
            assert!(option(&missing).is_none());
            let mut repeated = words();
            repeated.insert(i, args[i].clone());
            assert!(option(&repeated).is_none());
        }
        for (n, value) in [
            (0, super::super::MODE),
            (0, super::super::PUBLISHED),
            (0, "--agent-retained-members"),
            (1, super::super::MEMBER_STREAM),
            (1, "--original-journal-stdin"),
            (3, &"0".repeat(64)),
            (3, &"A".repeat(64)),
            (5, "bad"),
            (7, "unknown"),
            (9, "+7"),
            (9, "07"),
            (9, "8"),
            (11, "taomni.db"),
            (11, "Orchestration.db-wal"),
            (14, "--numbered-primary-already-missing"),
            (15, "--confirm-review"),
        ] {
            let mut changed = words();
            changed[n] = value.into();
            assert!(option(&changed).is_none());
        }
        for flag in [
            "--profile-dir",
            "--confirm-review",
            "--member-sha256",
            "--journal-path",
            "--copy-path",
            "--verified-read-only-history",
        ] {
            let mut changed = words();
            changed.splice(15..15, [flag.to_owned(), "private".to_owned()]);
            assert!(option(&changed).is_none());
        }
    }

    #[test]
    fn r2748_binary_instructions_match_the_copy_contract_and_close_the_input() {
        let guide = include_str!("orchestration-skill.md");
        let start = format!("`taomni-cli orchestration profile-privacy {MODE} ");
        let line = guide.lines().find(|line| line.starts_with(&start)).unwrap();
        let command = line.trim_matches('`').strip_prefix("taomni-cli ").unwrap();
        assert!(guide.contains(&format!("$info.Arguments = '{command}'")));
        let args: Vec<_> = command
            .strip_prefix("orchestration profile-privacy ")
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
        let mut section = guide.split_once(line).unwrap().1;
        for part in [
            "$source.Length -ne [int64]$recorded",
            "$pipe.Write($header, 0, 64)",
            "$pipe.WriteByte(10)",
            "$pipe.Write($lengths, 0, $lengths.Length)",
            "$pipe.Write($journal, 0, $journal.Length)",
            "$source.CopyTo($pipe, 65536)",
            "$child.StandardInput.Close()",
            "$child.WaitForExit()",
        ] {
            section = section.split_once(part).unwrap().1;
        }
    }

    #[test]
    fn r2748_all_original_positions_use_exact_sorted_names_without_a_path_or_positive_authority() {
        for ordinal in 0..8 {
            for (index, name) in [
                "orchestration.db",
                "orchestration.db-journal",
                "orchestration.db-shm",
                "orchestration.db-wal",
            ]
            .iter()
            .enumerate()
            {
                let mut args = words();
                args[9] = ordinal.to_string();
                args[11] = name.to_string();
                let parsed = option(&args);
                if ordinal % 4 != index {
                    assert!(parsed.is_none());
                    continue;
                }
                let row = parsed.unwrap();
                for empty in [false, true] {
                    if empty && index == 0 {
                        continue;
                    }
                    let result = report(row.id, row.ordinal, row.name, empty);
                    assert_eq!(
                        result,
                        serde_json::json!({
                            "ok":true,"scope":"agent-retained-member-copy","originalMatched":true,
                            "memberDigestMatched":true,"copyLengthMatched":true,"copyDigestMatched":true,
                            "sourceVerified":false,"profileChecked":false,"restoreAuthorized":false,"applied":false,
                            "member":{"id":ID,"ordinal":ordinal,"name":name,"empty":empty}
                        })
                    );
                    let raw = result.to_string();
                    assert!(!raw.contains(GENERATION));
                    assert!(!raw.contains(&args[3]));
                }
            }
        }
    }
}
