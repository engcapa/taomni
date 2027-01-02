//! Only a complete, ordered set of independently retained Agent copies.
//! No profile path, per-member hash, size or write token is accepted here.
use super::{ExitCode, closed_member, failure};
use crate::profile_privacy::{previous, staged_evidence::AGENT, staged_remainder::count};

pub(super) const MODE: &str = "--agent-retained-copy-set";
type Members = Vec<(u32, &'static str)>;

fn selection(raw: &str) -> Option<Members> {
    let mut rows = Members::new();
    for pair in raw.split(',') {
        if rows.len() >= 4 {
            return None;
        }
        let (number, name) = pair.split_once(':')?;
        let ordinal = count(number, 0, 7)? as u32;
        let expected = AGENT[ordinal as usize % AGENT.len()];
        if name != expected
            || rows
                .last()
                .is_some_and(|&(prior, _)| prior >= ordinal || prior / 4 != ordinal / 4)
        {
            return None;
        }
        rows.push((ordinal, expected));
    }
    (rows.len() >= 2).then_some(rows)
}

fn option(args: &[String]) -> Option<([u8; 32], &str, &str, Members)> {
    let [
        mode,
        stream,
        hash_flag,
        hash,
        original,
        generation,
        restore,
        id,
        members,
        selected,
        independent,
        records,
        sizes,
        json,
    ] = args
    else {
        return None;
    };
    if mode != MODE
        || stream != "--copy-set-stdin"
        || hash_flag != "--commit-sha256"
        || original != "--original-generation"
        || restore != "--restore-id"
        || members != "--members"
        || independent != "--verified-independent-record"
        || records != "--verified-member-records"
        || sizes != "--verified-member-sizes"
        || json != "--json"
        || !previous::valid(generation)
        || !previous::valid(id)
        || generation == id
    {
        return None;
    }
    Some((
        closed_member::witness(hash)?,
        generation,
        id,
        selection(selected)?,
    ))
}

pub(super) fn run(args: &[String]) -> ExitCode {
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some((commit, generation, id, members)) => {
            use std::io::IsTerminal;
            use taomni_profile_locks::windows_private_files::pending_agent_restore::{
                RetainedCopyError, inspect_retained_copy_set,
            };
            let input = std::io::stdin();
            if input.is_terminal() {
                return failure("RETAINED_SET_STREAM_REQUIRED", 2);
            }
            match inspect_retained_copy_set(input.lock(), commit, generation, id, &members) {
                Ok(copies) => {
                    let rows: Vec<_> = copies
                        .iter()
                        .map(|copy| (copy.member.ordinal, copy.member.name, copy.empty))
                        .collect();
                    crate::emit_json_and_exit(&report(id, &rows), 0)
                }
                Err(error) => failure(
                    match error {
                        RetainedCopyError::Stream => "RETAINED_SET_STREAM_INVALID",
                        RetainedCopyError::Evidence => "RETAINED_SET_EVIDENCE_FAILED",
                        RetainedCopyError::Content => "RETAINED_SET_CONTENT_FAILED",
                    },
                    5,
                ),
            }
        }
    }
}

#[cfg(any(windows, test))]
fn report(id: &str, rows: &[(u32, &str, bool)]) -> serde_json::Value {
    use serde_json::json;
    let members: Vec<_> = rows
        .iter()
        .map(|(ordinal, name, empty)| json!({"ordinal":ordinal, "name":name, "empty":empty}))
        .collect();
    json!({
        "ok":true, "scope":"agent-retained-copy-set", "originalMatched":true,
        "memberDigestsMatched":true, "copyLengthsMatched":true, "copyDigestsMatched":true,
        "sourceVerified":false, "profileChecked":false, "restoreAuthorized":false, "applied":false,
        "id":id, "members":members
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile_privacy::retained;

    const GENERATION: &str = "31b4436f-441e-4627-a98d-302579666d19";
    const ID: &str = "7b1df879-a736-4c8f-b50f-6533c68960c8";
    const ROWS: &str = "4:orchestration.db,7:orchestration.db-wal";

    fn words() -> Vec<String> {
        [
            MODE,
            "--copy-set-stdin",
            "--commit-sha256",
            &"a".repeat(64),
            "--original-generation",
            GENERATION,
            "--restore-id",
            ID,
            "--members",
            ROWS,
            "--verified-independent-record",
            "--verified-member-records",
            "--verified-member-sizes",
            "--json",
        ]
        .map(String::from)
        .into()
    }

    #[test]
    fn r2863_copy_set_requires_its_own_mode_and_all_independent_declarations() {
        let args = words();
        assert!(retained::handles(&args));
        assert!(retained::option(&args).is_none());
        assert_eq!(
            option(&args),
            Some((
                [0xaa; 32],
                GENERATION,
                ID,
                vec![(4, AGENT[0]), (7, AGENT[3])]
            ))
        );
        for index in 0..args.len() {
            let mut missing = words();
            missing.remove(index);
            assert!(option(&missing).is_none());
            let mut repeated = words();
            repeated.insert(index, args[index].clone());
            assert!(option(&repeated).is_none());
        }
        for (i, value) in [
            (0, "--agent-retained-member-copy"),
            (0, "--agent-retained-published-primary"),
            (1, "--member-copy-stdin"),
            (1, "--original-journal-stdin"),
            (3, &"0".repeat(64)),
            (3, &"B".repeat(64)),
            (5, ID),
            (5, "unknown"),
            (7, GENERATION),
            (7, "current"),
            (11, "--verified-member-record"),
            (12, "--verified-member-size"),
            (13, "--approve"),
        ] {
            let mut changed = words();
            changed[i] = value.into();
            assert!(option(&changed).is_none());
        }
        for flag in [
            "--profile-dir",
            "--copy-path",
            "--confirm-review",
            "--member-sha256",
            "--member-size",
            "--apply",
        ] {
            let mut changed = words();
            changed.splice(13..13, [flag.to_owned(), "private".to_owned()]);
            assert!(option(&changed).is_none());
        }
    }

    #[test]
    fn r2863_only_ordered_canonical_selections_in_one_numbered_family_are_accepted() {
        for start in [0, 4] {
            for mask in 0u8..16 {
                let selected = AGENT
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1 << i) != 0)
                    .map(|(i, name)| format!("{}:{name}", start + i))
                    .collect::<Vec<_>>()
                    .join(",");
                assert_eq!(selection(&selected).is_some(), mask.count_ones() >= 2);
            }
        }
        for bad in [
            "",
            "4:orchestration.db",
            "4:orchestration.db,4:orchestration.db",
            "7:orchestration.db-wal,4:orchestration.db",
            "0:orchestration.db,7:orchestration.db-wal",
            "4:orchestration.db,8:orchestration.db",
            "4:orchestration.db,7:orchestration.db-shm",
            "04:orchestration.db,7:orchestration.db-wal",
            "4:orchestration.db,+7:orchestration.db-wal",
            "4:Orchestration.db,7:orchestration.db-wal",
            "4:orchestration.db, 7:orchestration.db-wal",
            "4:orchestration.db,7:notes.db-wal",
            "4:orchestration.db,7:../orchestration.db-wal",
            "4:orchestration.db,7:orchestration.db-wal,",
            "4:orchestration.db,7:orchestration.db-wal\n",
        ] {
            assert!(selection(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn r2863_report_contains_only_the_selected_roles_and_byte_match_limits() {
        let result = report(ID, &[(4, AGENT[0], false), (7, AGENT[3], true)]);
        assert_eq!(
            result,
            serde_json::json!({
                "ok":true,"scope":"agent-retained-copy-set","originalMatched":true,
                "memberDigestsMatched":true,"copyLengthsMatched":true,"copyDigestsMatched":true,
                "sourceVerified":false,"profileChecked":false,"restoreAuthorized":false,"applied":false,
                "id":ID,"members":[{"ordinal":4,"name":"orchestration.db","empty":false},
                                  {"ordinal":7,"name":"orchestration.db-wal","empty":true}]
            })
        );
    }

    #[test]
    fn r2863_windows_example_sends_the_original_journal_then_all_headers_before_any_body() {
        let guide = include_str!("orchestration-skill.md");
        let prefix = format!("`taomni-cli orchestration profile-privacy {MODE} ");
        let line = guide
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap();
        let command = line.trim_matches('`').strip_prefix("taomni-cli ").unwrap();
        let args: Vec<_> = command
            .strip_prefix("orchestration profile-privacy ")
            .unwrap()
            .replace("\"<independent-commit-digest>\"", &"a".repeat(64))
            .replace("\"<independent-generation>\"", GENERATION)
            .replace("\"<original-id>\"", ID)
            .replace("\"<ordered-members>\"", ROWS)
            .split_ascii_whitespace()
            .map(String::from)
            .collect();
        assert_eq!(args, words());
        let mut section = guide.split_once(line).unwrap().1;
        assert!(section.contains(&format!("$info.Arguments = '{command}'")));
        for check in [
            "$file.Length -ne [int64]$row.Length",
            "$pipe.Write($prefix, 0, $prefix.Length)",
            "$pipe.Write($journal, 0, $journal.Length)",
            "foreach ($header in $headers)",
            "$pipe.Write($header, 0, $header.Length)",
            "foreach ($source in $opened)",
            "$source.CopyTo($pipe, 65536)",
            "$child.StandardInput.Close()",
            "$child.WaitForExit()",
        ] {
            section = section.split_once(check).unwrap().1;
        }
    }
}
