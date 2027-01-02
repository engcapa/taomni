//! Offline comparison of two independently preserved records. Never accept a
//! member digest on the command line or an authorization to write. Only
//! the separate published-primary check accepts an original profile path.
use super::{ExitCode, closed_member, failure};
use crate::profile_privacy::{previous, staged_evidence::AGENT, staged_remainder::count};

#[path = "profile_retained_member_copy.rs"]
pub(super) mod copy;
#[path = "profile_retained_linked_copy.rs"]
pub(super) mod linked;

const MEMBER_STREAM: &str = "--member-digest-and-journal-stdin";
pub(super) const MODE: &str = "--agent-retained-member-record";
pub(super) const PUBLISHED: &str = "--agent-retained-published-primary";

struct Selection<'a> {
    commit: [u8; 32],
    generation: &'a str,
    id: &'a str,
    ordinal: u32,
    name: &'static str,
}

fn option(args: &[String]) -> Option<Selection<'_>> {
    let [mode, fields @ .., json] = args else {
        return None;
    };
    if mode != MODE || json != "--json" {
        return None;
    }
    selection(fields, MEMBER_STREAM)
}

fn selection<'a>(args: &'a [String], required_stream: &str) -> Option<Selection<'a>> {
    let [
        input,
        hash_flag,
        hash,
        generation_flag,
        generation,
        id_flag,
        id,
        ordinal_flag,
        ordinal,
        name_flag,
        name,
        journal,
        member,
    ] = args
    else {
        return None;
    };
    if input != required_stream
        || hash_flag != "--commit-sha256"
        || generation_flag != "--original-generation"
        || id_flag != "--restore-id"
        || ordinal_flag != "--ordinal"
        || name_flag != "--agent-file"
        || journal != "--verified-independent-record"
        || member != "--verified-member-record"
        || !previous::valid(generation)
        || !previous::valid(id)
    {
        return None;
    }
    let ordinal = count(ordinal, 0, 7)?;
    // Notes, when included, consumes the first four positions. Only the
    // independently confirmed journal can resolve the actual offset and gaps.
    let expected = AGENT[ordinal % AGENT.len()];
    if name != expected {
        return None;
    }
    Some(Selection {
        commit: closed_member::witness(hash)?,
        generation,
        id,
        ordinal: ordinal as u32,
        name: expected,
    })
}

fn published(args: &[String]) -> Option<(Selection<'_>, &str)> {
    let [mode, fields @ .., missing, _, _, _] = args else {
        return None;
    };
    if mode != PUBLISHED || missing != "--numbered-primary-already-missing" {
        return None;
    }
    let row = selection(fields, MEMBER_STREAM)?;
    let (root, approval) = crate::profile_privacy::parse(args.get(args.len() - 3..)?)?;
    (approval.is_none() && row.name == AGENT[0] && matches!(row.ordinal, 0 | 4))
        .then_some((row, root))
}

pub(super) fn run_published(args: &[String]) -> ExitCode {
    match published(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some((row, path)) => {
            use std::{io::IsTerminal, path::Path};
            use taomni_profile_locks::windows_private_files::pending_agent_restore::inspect_retained_published_primary;
            let input = std::io::stdin();
            if input.is_terminal() {
                return failure("RETAINED_MEMBER_STREAM_REQUIRED", 2);
            }
            match inspect_retained_published_primary(
                Path::new(path),
                input.lock(),
                row.commit,
                row.generation,
                row.id,
                row.ordinal,
            ) {
                Ok(member) => {
                    crate::emit_json_and_exit(&published_report(&member.id, member.ordinal), 0)
                }
                Err(_) => failure("RETAINED_PRIMARY_CHECK_FAILED", 5),
            }
        }
    }
}

#[cfg(any(windows, test))]
fn published_report(id: &str, ordinal: u32) -> serde_json::Value {
    serde_json::json!({
        "ok":true,"scope":"agent-retained-published-primary",
        "originalMatched":true, "controlsAbsent":true, "profileChecked":true,
        "numberedPrimaryPresent":false,"publishedDigestMatched":true,
        "applied":false,"restoreAuthorized":false,
        "member":{"id":id,"ordinal":ordinal,"name":AGENT[0]}
    })
}

pub(super) fn run(args: &[String]) -> ExitCode {
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some(record) => inspect(record),
    }
}

#[cfg(windows)]
fn inspect(record: Selection<'_>) -> ExitCode {
    use std::io::IsTerminal;
    use taomni_profile_locks::windows_private_files::pending_agent_restore::{
        MemberRecordError, inspect_retained_member_record,
    };
    let input = std::io::stdin();
    if input.is_terminal() {
        return failure("RETAINED_MEMBER_STREAM_REQUIRED", 2);
    }
    let result = inspect_retained_member_record(
        input.lock(),
        record.commit,
        record.generation,
        record.id,
        record.ordinal,
        record.name,
    );
    match result {
        Ok(row) => crate::emit_json_and_exit(&report(&row.id, row.ordinal, row.name), 0),
        Err(error) => failure(
            match error {
                MemberRecordError::Header => "RETAINED_MEMBER_HEADER_INVALID",
                MemberRecordError::Record(inner) => super::record::record_error(inner),
                MemberRecordError::Selection => "RETAINED_MEMBER_SELECTION_MISMATCH",
                MemberRecordError::Digest => "RETAINED_MEMBER_DIGEST_MISMATCH",
            },
            5,
        ),
    }
}

#[cfg(any(windows, test))]
fn report(id: &str, ordinal: u32, name: &str) -> serde_json::Value {
    serde_json::json!({
        "ok":true,"scope":"agent-retained-member-record",
        "digestMatched":true,"generationMatched":true,"layoutMatched":true,
        "memberDigestMatched":true,"profileChecked":false,"filesChecked":false,
        "applied":false,"restoreAuthorized":false,
        "member":{"id":id,"ordinal":ordinal,"name":name}
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GENERATION: &str = "31b4436f-441e-4627-a98d-302579666d19";
    const ID: &str = "7b1df879-a736-4c8f-b50f-6533c68960c8";

    fn words() -> Vec<String> {
        [
            MODE,
            "--member-digest-and-journal-stdin",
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
            "--json",
        ]
        .map(String::from)
        .into()
    }

    #[test]
    fn r2552_published_primary_is_a_distinct_non_authorizing_mode() {
        let mut args = words();
        args[0] = PUBLISHED.into();
        args[11] = AGENT[0].into();
        args.pop();
        args.extend(
            [
                "--numbered-primary-already-missing",
                "--profile-dir",
                r"C:\Original profile",
                "--json",
            ]
            .map(String::from),
        );
        for n in 0..8 {
            args[9] = n.to_string();
            assert_eq!(published(&args).is_some(), matches!(n, 0 | 4));
            assert!(super::super::handles(&args));
            assert!(super::super::option(&args).is_none());
            assert!(option(&args).is_none());
        }
        args[9] = "0".into();
        assert_eq!(published(&args).unwrap().1, r"C:\Original profile");
        for i in 0..args.len() {
            let mut missing = args.clone();
            missing.remove(i);
            assert!(published(&missing).is_none());
            let mut doubled = args.clone();
            doubled.insert(i, args[i].clone());
            assert!(published(&doubled).is_none());
        }
        for alternate in [MODE, "--agent-retained-members", "--agent-retained-record"] {
            args[0] = alternate.into();
            assert!(published(&args).is_none());
        }
        args[0] = PUBLISHED.into();
        args[16] = "--json".into();
        assert!(published(&args).is_none());
        args[16] = r"C:\Original profile".into();
        args.splice(17..17, ["--confirm-review".into(), "e".repeat(64)]);
        assert!(published(&args).is_none());
    }

    #[test]
    fn r2553_report_never_confirms_the_absent_copy_or_exposes_profile_and_digests() {
        let report = published_report(ID, 4);
        assert_eq!(report.as_object().unwrap().len(), 10);
        assert_eq!(report["scope"], "agent-retained-published-primary");
        assert_eq!(
            report["member"],
            serde_json::json!({"id":ID,"name":AGENT[0],"ordinal":4})
        );
        for name in [
            "ok",
            "originalMatched",
            "controlsAbsent",
            "profileChecked",
            "publishedDigestMatched",
        ] {
            assert_eq!(report[name], true);
        }
        for name in ["numberedPrimaryPresent", "applied", "restoreAuthorized"] {
            assert_eq!(report[name], false);
        }
    }

    #[test]
    fn r2447_requires_the_exact_independent_mode_order_and_both_attestations() {
        let args = words();
        assert!(super::super::handles(&args));
        assert!(super::super::option(&args).is_none());
        let parsed = option(&args).unwrap();
        assert_eq!(parsed.generation, GENERATION);
        assert_eq!(parsed.id, ID);
        assert_eq!(parsed.commit, [0xcc; 32]);
        assert_eq!(parsed.name, AGENT[3]);
        assert_eq!(parsed.ordinal, 7);
        for i in 0..args.len() {
            let mut missing = words();
            missing.remove(i);
            assert!(option(&missing).is_none());
            let mut repeated = words();
            repeated.insert(i, args[i].clone());
            assert!(option(&repeated).is_none());
            let mut shifted = words();
            shifted.swap(i, (i + 1) % args.len());
            assert!(option(&shifted).is_none());
        }
    }

    #[test]
    fn r2447_keeps_gaps_and_only_accepts_exact_agent_positions() {
        for ordinal in 0..8 {
            for name in AGENT {
                let mut args = words();
                args[9] = ordinal.to_string();
                args[11] = name.into();
                assert_eq!(option(&args).is_some(), AGENT[ordinal % 4] == name);
            }
        }
        for bad in ["-1", "03", " 7", "7 ", "+7", "8", "11", ""] {
            let mut args = words();
            args[9] = bad.into();
            assert!(option(&args).is_none());
        }
        for bad in [
            "notes.db",
            "taomni.db",
            "orchestration.db",
            "orchestration.db-wal ",
            "Orchestration.db-wal",
            r"C:\copy\orchestration.db-wal",
        ] {
            let mut args = words();
            args[11] = bad.into();
            assert!(option(&args).is_none());
        }
    }

    #[test]
    fn r2447_forbids_other_input_modes_member_digest_arguments_paths_and_writes() {
        for (index, value) in [
            (0, super::super::MODE),
            (0, super::super::record::MODE),
            (1, "--original-journal-stdin"),
            (1, r"C:\retained.json"),
            (2, "--member-sha256"),
            (3, &"0".repeat(64)),
            (3, &"A".repeat(64)),
            (5, &GENERATION.to_ascii_uppercase()),
            (7, &ID.replace("-4", "-3")),
            (12, "--verified-read-only-history"),
            (13, "--confirm-review"),
        ] {
            let mut args = words();
            args[index] = value.into();
            assert!(option(&args).is_none());
        }
        for (flag, value) in [
            ("--member-sha256", "a".repeat(64)),
            ("--profile-dir", r"D:\Existing".into()),
            ("--confirm-review", "a".repeat(64)),
        ] {
            let mut args = words();
            args.splice(14..14, [flag.to_owned(), value]);
            assert!(option(&args).is_none());
        }
    }

    #[test]
    fn r2447_success_identifies_one_declaration_without_an_acl_file_or_authorization_claim() {
        assert_eq!(
            report(ID, 7, AGENT[3]),
            serde_json::json!({
                "ok":true,"scope":"agent-retained-member-record",
                "digestMatched":true,"generationMatched":true,"layoutMatched":true,
                "memberDigestMatched":true,"profileChecked":false,"filesChecked":false,
                "applied":false,"restoreAuthorized":false,
                "member":{"id":ID,"ordinal":7,"name":"orchestration.db-wal"}
            })
        );
    }

    #[test]
    fn r2555_published_primary_template_only_admits_the_primary_after_checked_inputs() {
        let guide = include_str!("orchestration-skill.md");
        let start = "`taomni-cli orchestration profile-privacy ";
        let line = guide
            .lines()
            .find(|s| s.starts_with(&format!("{start}{PUBLISHED} ")))
            .unwrap();
        let template = line
            .strip_prefix(start)
            .unwrap()
            .trim_end_matches('`')
            .replace("\"<independent-commit-digest>\"", &"a".repeat(64))
            .replace("\"<independent-generation>\"", GENERATION)
            .replace("\"<original-id>\"", ID)
            .replace("\"<original-profile>\"", r"C:\profile")
            .replace("\"orchestration.db\"", AGENT[0]);
        for n in 0..8 {
            let args: Vec<_> = template
                .replace("\"<original-number>\"", &n.to_string())
                .split_ascii_whitespace()
                .map(String::from)
                .collect();
            assert_eq!(published(&args).is_some(), matches!(n, 0 | 4));
            assert!(option(&args).is_none());
        }
    }

    #[test]
    fn r2447_windows_instructions_keep_the_member_digest_off_the_command_line() {
        let guide = include_str!("orchestration-skill.md");
        let start = "`taomni-cli orchestration profile-privacy --agent-retained-member-record ";
        let line = guide.lines().find(|s| s.starts_with(start)).unwrap();
        let command = line.trim_matches('`').strip_prefix("taomni-cli ").unwrap();
        assert!(guide.contains(&format!("$info.Arguments = '{command}'")));
        assert!(guide.contains("$child.StandardInput.BaseStream"));
        assert!(guide.contains("$pipe.Write($header, 0, 64)"));
        assert!(guide.contains("$pipe.WriteByte(10)"));
        assert!(guide.contains("$pipe.Write($journal, 0, $journal.Length)"));
        let args: Vec<_> = command
            .strip_prefix("orchestration profile-privacy ")
            .unwrap()
            .replace("\"<independent-commit-digest>\"", &"c".repeat(64))
            .replace("\"<independent-generation>\"", GENERATION)
            .replace("\"<original-id>\"", ID)
            .replace("\"<original-number>\"", "7")
            .replace("\"<agent-name>\"", AGENT[3])
            .split_ascii_whitespace()
            .map(String::from)
            .collect();
        assert_eq!(args, words());
        assert!(option(&args).is_some());
    }
}
