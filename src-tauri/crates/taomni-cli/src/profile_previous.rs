//! One exact local Windows history entry. Permission changes cannot grant
//! permission to read a database, adopt a backup or resume a restore.
use super::{ExitCode, failure, parse};

#[derive(Debug, PartialEq)]
enum Action<'a> {
    List(&'a str),
    Inspect {
        path: &'a str,
        id: &'a str,
        confirmation: Option<&'a str>,
    },
}

pub(super) fn valid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|v| {
        v.get_version_num() == 4 && v.get_variant() == uuid::Variant::RFC4122 && v.to_string() == id
    })
}

fn option(args: &[String]) -> Option<Action<'_>> {
    match args {
        [flag, rest @ ..] if flag == "--agent-previous-list" => {
            let (path, proof) = parse(rest)?;
            proof.is_none().then_some(Action::List(path))
        }
        [flag, id, rest @ ..] if flag == "--agent-previous" && valid(id) => {
            // No durable audit of every earlier ACL survives journal
            // cleanup. Make independent read-only provenance explicit.
            let (attested, rest) = match rest {
                [marker, other @ ..] if marker == "--verified-read-only-history" => (true, other),
                _ => (false, rest),
            };
            let (path, confirmation) = parse(rest)?;
            (attested == confirmation.is_some()).then_some(Action::Inspect {
                path,
                id,
                confirmation,
            })
        }
        _ => None,
    }
}

#[cfg(any(windows, test))]
pub(super) fn digest(path: &str, id: &str, evidence: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.agent-previous.v1\0");
    for part in [path.as_bytes(), id.as_bytes(), evidence] {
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
        PreviousCopy, list_previous_agents_offline, review_previous_agent_acl,
    };
    const DENIED: &str = "AGENT_PREVIOUS_UNSAFE_OR_BUSY";

    fn entry(copy: &PreviousCopy) -> Value {
        json!({
            "id":copy.id,"databaseBytes":copy.database_bytes.to_string(),
            "files":copy.files,"changeFiles":copy.change_files,
            "changeDirectory":copy.change_directory,"outerReadShared":copy.outer_read_shared,
        })
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        match action {
            Action::List(path) => {
                let Ok(list) = list_previous_agents_offline(Path::new(path)) else {
                    return failure(DENIED, 3);
                };
                emit_json_and_exit(
                    &json!({
                        "ok":true,"scope":"agent-previous-list","copies":list.copies.iter().map(entry).collect::<Vec<_>>(),
                        "empty":list.empty,"blocked":list.blocked,
                    }),
                    0,
                )
            }
            Action::Inspect {
                path,
                id,
                confirmation,
            } => {
                let mut report = None;
                let mut token = None;
                let mut attempted = false;
                let result = review_previous_agent_acl(
                    Path::new(path),
                    id,
                    confirmation.is_some(),
                    |plan, evidence| {
                        token = plan.changes().then(|| digest(path, id, evidence));
                        report = Some(entry(plan));
                        attempted = token.is_some() && token.as_deref() == confirmation;
                        attempted
                    },
                );
                match result {
                    Err(_) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
                    Err(_) => failure(DENIED, 3),
                    Ok(None) if confirmation.is_some() => failure("PROFILE_REVIEW_CHANGED", 4),
                    Ok(current) => emit_json_and_exit(
                        &json!({
                            "ok":true,"scope":"agent-previous","applied":current.is_some(),
                            "review":token,"selected":report,"current":current.as_ref().map(entry),
                            "verifiedReadOnlyHistory":confirmation.is_some(),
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
    const ID: &str = "862423d4-8efb-410a-b2a8-166def108a0b";
    fn args(raw: &str) -> Vec<String> {
        raw.split_whitespace().map(str::to_owned).collect()
    }
    #[test]
    fn r516_previous_inventory_and_confirmation_are_separate() {
        let root = r"C:\qa";
        let path = format!("--profile-dir {root}");
        let hash = "a".repeat(64);
        let attest = "--verified-read-only-history";
        let token = format!("--confirm-review {hash}");
        let list = format!("--agent-previous-list {path}");
        let one = format!("--agent-previous {ID}");
        assert_eq!(
            option(&args(&format!("{list} --json"))),
            Some(Action::List(root))
        );
        assert_eq!(
            option(&args(&format!("{one} {path} --json"))),
            Some(Action::Inspect {
                path: root,
                id: ID,
                confirmation: None
            })
        );
        let confirm = args(&format!("{one} {attest} {path} {token} --json"));
        assert_eq!(
            option(&confirm),
            Some(Action::Inspect {
                path: root,
                id: ID,
                confirmation: Some(hash.as_str())
            })
        );
        assert!(crate::profile_privacy::safety_option(&confirm).is_none());
        for bad in [
            format!("{list} {token} --json"),
            format!("{list} --restore --json"),
            format!("{one} {path} {token} --json"),
            format!("{one} {attest} {path} --json"),
            format!("{one} {attest} {path} {token} {token} --json"),
            format!("{one} {attest} {path} {token} --json --agent-staging"),
            format!("{one} --agent-safety-copy {path} --json"),
            format!("{one} --include-profile-root {path} --json"),
            format!("{one} {path} --file orchestration.db --json"),
            format!(
                "{one} {attest} {path} --confirm-review {} --json",
                hash.to_uppercase()
            ),
        ] {
            assert!(option(&args(&bad)).is_none(), "{bad}");
        }
    }

    #[test]
    fn r516_previous_uuid_cannot_name_a_folder_or_another_receipt() {
        for bad in [
            ID.replace("-410a-", "-110a-"),
            ID.replace("-b2a8-", "-02a8-"),
            ID.to_ascii_uppercase(),
            ID.replace("-", ""),
            format!("restore-{ID}"),
            format!("{ID}:stream"),
            format!("../{ID}"),
            format!("{ID}\\previous-agent"),
        ] {
            assert!(!valid(&bad), "{bad}");
        }
        let receipt = digest("p", ID, b"x");
        assert_eq!(receipt.len(), 64);
        assert_ne!(receipt, digest("q", ID, b"x"));
        assert_ne!(receipt, digest("p", ID, b"y"));
        assert_ne!(receipt, digest("p", &ID.replace("8624", "8625"), b"x"));
        assert_ne!(receipt, crate::profile_privacy::safety_digest("p", b"x"));
        assert_ne!(
            receipt,
            crate::profile_privacy::lease_digest("p", false, b"x")
        );
        assert_ne!(digest("ab", "c", b"x"), digest("a", "bc", b"x"));
    }
}
