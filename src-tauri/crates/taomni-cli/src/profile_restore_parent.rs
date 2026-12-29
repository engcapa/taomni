//! Separate authorization to narrow one historical parent only. A
//! read-only list, an Agent file review and an outer review are distinct.
use super::{ExitCode, failure, parse, previous};

#[derive(Debug, PartialEq)]
enum Action<'a> {
    List(&'a str),
    Inspect {
        path: &'a str,
        id: &'a str,
        approval: Option<&'a str>,
    },
}

fn option(args: &[String]) -> Option<Action<'_>> {
    match args {
        [flag, rest @ ..] if flag == "--agent-restore-parent-list" => {
            let (path, proof) = parse(rest)?;
            proof.is_none().then_some(Action::List(path))
        }
        [flag, id, rest @ ..] if flag == "--agent-restore-parent" && previous::valid(id) => {
            // A present directory cannot prove its producer or every
            // prior permission. Require explicit, independent verification
            // of the original rotation in addition to read-only history.
            let (attested, rest) = match rest {
                [rotation, history, tail @ ..]
                    if rotation == "--verified-agent-rotation"
                        && history == "--verified-read-only-history" =>
                {
                    (true, tail)
                }
                _ => (false, rest),
            };
            let (path, approval) = parse(rest)?;
            (attested == approval.is_some()).then_some(Action::Inspect { path, id, approval })
        }
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn digest(path: &str, id: &str, proof: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.restore-parent.v1\0");
    for part in [path.as_bytes(), id.as_bytes(), proof] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hex::encode(hash.finalize())
}

pub(super) fn run(args: &[String]) -> ExitCode {
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some(action) => windows::run(action),
    }
}

#[cfg(windows)]
mod windows {
    use super::{Action, ExitCode, digest, failure};
    use crate::emit_json_and_exit;
    use serde_json::{Value, json};
    use std::path::Path;
    use taomni_profile_locks::windows_private_files::{
        RestoreParent, list_restore_parents_offline, review_restore_parent_acl,
    };
    const DENIED: &str = "AGENT_RESTORE_PARENT_UNSAFE_OR_BUSY";

    fn entry(row: &RestoreParent) -> Value {
        json!({"id":row.id,"files":row.files,"databaseBytes":row.database_bytes.to_string(),
            "numberedFiles":row.numbered_files,"numberedBytes":row.numbered_bytes.to_string(),
            "changeDirectory":row.change_directory})
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        match action {
            Action::List(path) => {
                let Ok(items) = list_restore_parents_offline(Path::new(path)) else {
                    return failure(DENIED, 3);
                };
                emit_json_and_exit(
                    &json!({
                        "ok":true,"scope":"agent-restore-parent-list",
                        "parents":items.parents.iter().map(entry).collect::<Vec<_>>(),
                        "needsPrevious":items.needs_previous,"blocked":items.blocked,
                        "empty":items.empty,"backupsReadShared":items.backups_read_shared,
                    }),
                    0,
                )
            }
            Action::Inspect { path, id, approval } => {
                let mut selected = None;
                let mut numbered = Vec::new();
                let mut token = None;
                let mut attempted = false;
                let result = review_restore_parent_acl(
                    Path::new(path),
                    id,
                    approval.is_some(),
                    |plan, guards, proof| {
                        token = plan.change_directory.then(|| digest(path, id, proof));
                        attempted = token.is_some() && token.as_deref() == approval;
                        selected = Some(entry(plan));
                        // Ordinals and sizes can be checked against independent
                        // records. No member name, path or contents are returned.
                        for (index, size) in guards {
                            numbered.push(json!({"ordinal":index,"bytes":size.to_string()}));
                        }
                        attempted
                    },
                );
                match result {
                    Err(_) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
                    Err(_) => failure(DENIED, 3),
                    Ok(None) if approval.is_some() => failure("PROFILE_REVIEW_CHANGED", 4),
                    Ok(current) => emit_json_and_exit(
                        &json!({
                            "ok":true,"scope":"agent-restore-parent","selected":selected,
                            "numbered":numbered,"verifiedAgentRotation":approval.is_some(),
                            "verifiedReadOnlyHistory":approval.is_some(),
                            "review":if current.is_some(){None}else{token},
                            "applied":current.is_some(),"current":current.as_ref().map(entry),
                            "membersChanged":false,"restoreAuthorized":false,
                        }),
                        0,
                    ),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "8a8360c7-9aaf-4d5e-9b52-146aab79fa1d";
    fn args(input: &str) -> Vec<String> {
        input.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn r546_restore_parent_requires_two_provenance_declarations_and_the_exact_review() {
        let root = r"C:\disposable";
        let path = format!("--profile-dir {root}");
        let target = format!("--agent-restore-parent {ID}");
        let list = format!("--agent-restore-parent-list {path}");
        let token = "a".repeat(64);
        let proof = format!("--confirm-review {token}");
        let history = "--verified-read-only-history";
        let rotation = "--verified-agent-rotation";
        assert_eq!(
            option(&args(&format!("{list} --json"))),
            Some(Action::List(root))
        );
        assert_eq!(
            option(&args(&format!("{target} {path} --json"))),
            Some(Action::Inspect {
                path: root,
                id: ID,
                approval: None
            })
        );
        let selected = args(&format!(
            "{target} {rotation} {history} {path} {proof} --json"
        ));
        assert_eq!(
            option(&selected),
            Some(Action::Inspect {
                path: root,
                id: ID,
                approval: Some(&token)
            })
        );
        assert!(crate::profile_privacy::safety_option(&selected).is_none());
        for bad in [
            format!("{target} {path} {proof} --json"),
            format!("{target} {rotation} {path} {proof} --json"),
            format!("{target} {history} {path} {proof} --json"),
            format!("{target} {history} {rotation} {path} {proof} --json"),
            format!("{target} {rotation} {history} {path} --json"),
            format!("{target} {rotation} {history} {path} {proof} {proof} --json"),
            format!("{target} {rotation} {history} {path} {proof} --json --restore"),
            format!("{target} --agent-previous {ID} {path} --json"),
            format!("{target} {path} --file 1 --json"),
            format!("{list} {proof} --json"),
            format!("{list} {rotation} {history} --json"),
            format!("--agent-previous {ID} {rotation} {history} {path} {proof} --json"),
        ] {
            assert!(option(&args(&bad)).is_none(), "{bad}");
        }
    }

    #[test]
    fn r546_restore_parent_never_accepts_a_path_or_an_archive_family_proof() {
        for id in [
            ID.to_ascii_uppercase(),
            format!("restore-{ID}"),
            format!("{ID}/previous-agent"),
            ID.replace("-4d5e-", "-1d5e-"),
            format!("{ID}:private"),
            "latest".into(),
            "*".into(),
        ] {
            let input = format!(r"--agent-restore-parent {id} --profile-dir C:\test --json");
            assert!(option(&args(&input)).is_none());
        }
        let token = digest("p", ID, b"x");
        assert_eq!(token.len(), 64);
        assert_ne!(token, previous::digest("p", ID, b"x"));
        assert_ne!(token, crate::profile_privacy::safety_digest("p", b"x"));
        assert_ne!(token, digest("other", ID, b"x"));
        assert_ne!(token, digest("p", &ID.replace("8a83", "7a83"), b"x"));
        assert_ne!(token, digest("p", ID, b"y"));
        assert_ne!(digest("ab", "c", b"d"), digest("a", "bc", b"d"));
    }
}
