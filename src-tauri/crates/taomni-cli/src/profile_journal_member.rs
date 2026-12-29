//! Dedicated, local-only decision for one numbered Agent rollback file.
//! Never accept an archive pathname, a journal location or a target list.
use super::{ExitCode, failure, parse, previous};

#[derive(Debug, PartialEq)]
struct Target<'a> {
    id: &'a str,
    ordinal: u32,
    review: &'a str,
}

#[derive(Debug, PartialEq)]
struct Action<'a> {
    profile: &'a str,
    target: Option<Target<'a>>,
}

fn option(args: &[String]) -> Option<Action<'_>> {
    match args {
        [flag, tail @ ..] if flag == "--agent-journal-members" => {
            let (profile, review) = parse(tail)?;
            review.is_none().then_some(Action {
                profile,
                target: None,
            })
        }
        [flag, id, number, raw, source, history, tail @ ..]
            if flag == "--agent-journal-member"
                && previous::valid(id)
                && number == "--ordinal"
                && source == "--verified-original-journal"
                && history == "--verified-read-only-history" =>
        {
            let ordinal = raw.parse::<u32>().ok()?;
            if *raw != ordinal.to_string() || ordinal >= 12 {
                return None;
            }
            let (profile, approval) = parse(tail)?;
            Some(Action {
                profile,
                target: Some(Target {
                    id,
                    ordinal,
                    review: approval?,
                }),
            })
        }
        _ => None,
    }
}

#[cfg(any(windows, test))]
pub(super) fn digest(profile: &str, id: &str, ordinal: u32, name: &str, proof: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"taomni.profile-privacy.committed-member.v1\0");
    h.update(ordinal.to_le_bytes());
    for value in [profile.as_bytes(), id.as_bytes(), name.as_bytes(), proof] {
        h.update((value.len() as u64).to_le_bytes());
        h.update(value);
    }
    hex::encode(h.finalize())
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
pub(super) fn summary(
    plan: &taomni_profile_locks::windows_private_files::JournalReview,
    token: impl Fn(u32, &str) -> Option<String>,
) -> serde_json::Value {
    use serde_json::json;
    let members = plan
        .members
        .iter()
        .map(|m| {
            let review = if m.change {
                token(m.ordinal, m.name)
            } else {
                None
            };
            json!({
                "ordinal": m.ordinal,
                "name": m.name,
                "bytes": m.bytes.to_string(),
                "change": m.change,
                "review": review
            })
        })
        .collect::<Vec<_>>();
    json!({
        "id": plan.id,
        "members": members,
        "guardedFiles": plan.guarded_files,
        "remainingChanges": plan.remaining()
    })
}

#[cfg(windows)]
mod windows {
    use super::{Action, ExitCode, digest, failure};
    use crate::emit_json_and_exit;
    use serde_json::{Value, json};
    use std::path::Path;
    use taomni_profile_locks::windows_private_files::{
        JournalReview, review_committed_agent_member,
    };

    fn view(plan: &JournalReview, profile: &str, proof: Option<&[u8]>) -> Value {
        super::summary(plan, |ordinal, name| {
            proof.map(|raw| digest(profile, &plan.id, ordinal, name, raw))
        })
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let mut preview = None;
        let mut attempted = false;
        let chosen = action.target.as_ref().map(|t| (t.id, t.ordinal));
        let result =
            review_committed_agent_member(Path::new(action.profile), chosen, |plan, proof| {
                let Some(target) = &action.target else {
                    preview = Some(view(plan, action.profile, Some(proof)));
                    return false;
                };
                attempted = plan.id == target.id
                    && plan.members.iter().any(|m| {
                        m.change
                            && m.ordinal == target.ordinal
                            && digest(action.profile, &plan.id, m.ordinal, m.name, proof)
                                == target.review
                    });
                attempted
            });
        match (result, action.target) {
            (Err(_), _) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _) => failure("AGENT_JOURNAL_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(_)) => failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(None), None) if preview.is_some() => emit_json_and_exit(
                &json!({
                    "ok":true,"scope":"agent-journal-members","committed":true,
                    "applied":false,"current":preview,"restoreAuthorized":false
                }),
                0,
            ),
            (Ok(Some(current)), Some(target)) if attempted => emit_json_and_exit(
                &json!({
                    "ok":true,"scope":"agent-journal-member","committed":true,
                    "applied":true,"ordinal":target.ordinal,"verifiedOriginalJournal":true,
                    "verifiedReadOnlyHistory":true,"journalChanged":false,"restoreAuthorized":false,
                    "current":view(&current,action.profile,None)
                }),
                0,
            ),
            _ => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "0d2641c1-e02c-4a8e-9ee5-59184d18bd04";

    fn split(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn r566_preview_has_no_selection_and_an_exact_member_needs_both_history_declarations() {
        let profile = r"C:\private";
        let read = format!("--agent-journal-members --profile-dir {profile} --json");
        assert_eq!(
            option(&split(&read)),
            Some(Action {
                profile,
                target: None
            })
        );
        let digest = "a".repeat(64);
        let root = format!("--profile-dir {profile}");
        let source = "--verified-original-journal";
        let history = "--verified-read-only-history";
        let consent = format!("--confirm-review {digest}");
        let subject = format!("--agent-journal-member {ID} --ordinal 4");
        let yes = split(&format!(
            "{subject} {source} {history} {root} {consent} --json"
        ));
        assert_eq!(
            option(&yes),
            Some(Action {
                profile,
                target: Some(Target {
                    id: ID,
                    ordinal: 4,
                    review: &digest
                })
            })
        );
        assert!(crate::profile_privacy::safety_option(&yes).is_none());
        for bad in [
            format!("--agent-journal-members {root} {consent} --json"),
            format!("--agent-journal-members {source} {history} {root} --json"),
            format!("{subject} {root} {consent} --json"),
            format!("{subject} {history} {root} {consent} --json"),
            format!("{subject} {source} {root} {consent} --json"),
            format!("{subject} {history} {source} {root} {consent} --json"),
            format!("{subject} {source} {history} {root} --json"),
            format!("{subject} {source} {history} {root} {consent} {consent} --json"),
            format!("{subject} {source} {history} {root} {consent} --json --restore"),
            format!("{subject} {source} {history} {root} --journal path {consent} --json"),
        ] {
            assert!(option(&split(&bad)).is_none(), "{bad}");
        }
    }

    #[test]
    fn r566_the_member_cannot_be_a_path_range_alias_or_another_acl_scope() {
        let valid = format!(
            "--agent-journal-member {ID} --ordinal 3 --verified-original-journal --verified-read-only-history --profile-dir p --confirm-review {} --json",
            "f".repeat(64)
        );
        assert!(option(&split(&valid)).is_some());
        for value in [
            "03",
            "3.0",
            "+3",
            "-1",
            "12",
            "4294967296",
            "3,4",
            "*",
            "0/../3",
            "0:raw",
            "3 --ordinal 4",
        ] {
            assert!(
                option(&split(
                    &valid.replace("--ordinal 3", &format!("--ordinal {value}"))
                ))
                .is_none()
            );
        }
        for value in [
            ID.to_uppercase(),
            format!("restore-{ID}"),
            "latest".into(),
            "../other".into(),
            ID.replace("-4a8e-", "-1a8e-"),
        ] {
            assert!(option(&split(&valid.replace(ID, &value))).is_none());
        }
        for scope in [
            "--agent-previous",
            "--agent-restore-parent",
            "--agent-journal-members",
            "--agent-staging",
        ] {
            assert!(option(&split(&valid.replace("--agent-journal-member", scope))).is_none());
        }
    }

    #[test]
    fn r566_approval_binds_original_profile_restore_id_ordinal_role_and_full_guard_set() {
        let name = "orchestration.db";
        let token = digest("a", ID, 0, name, b"before");
        assert_eq!(token.len(), 64);
        for other in [
            digest("b", ID, 0, name, b"before"),
            digest("a", "another", 0, name, b"before"),
            digest("a", ID, 1, name, b"before"),
            digest("a", ID, 0, "orchestration.db-wal", b"before"),
            digest("a", ID, 0, name, b"after"),
            previous::digest("a", ID, b"before"),
            crate::profile_privacy::safety_digest("a", b"before"),
        ] {
            assert_ne!(token, other);
        }
    }
}
