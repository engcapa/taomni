//! Review one numbered rollback file in a partially rotated, committed
//! Windows Agent family. There is no path, destination or replay option.
use super::{ExitCode, failure, parse, previous};

#[derive(Debug, PartialEq)]
struct Target<'a> {
    id: &'a str,
    ordinal: u32,
    steps: usize,
    review: &'a str,
}

#[derive(Debug, PartialEq)]
struct Action<'a> {
    profile: &'a str,
    target: Option<Target<'a>>,
}

fn option(args: &[String]) -> Option<Action<'_>> {
    match args {
        [scope, tail @ ..] if scope == "--agent-rotating-members" => {
            let (profile, review) = parse(tail)?;
            review.is_none().then_some(Action {
                profile,
                target: None,
            })
        }
        [
            scope,
            id,
            index,
            number,
            position,
            completed,
            original,
            history,
            tail @ ..,
        ] if scope == "--agent-rotating-member"
            && previous::valid(id)
            && index == "--ordinal"
            && position == "--completed-steps"
            && original == "--verified-original-journal"
            && history == "--verified-read-only-history" =>
        {
            let ordinal = number.parse::<u32>().ok()?;
            let steps = completed.parse::<usize>().ok()?;
            if ordinal >= 12
                || *number != ordinal.to_string()
                || !(1..8).contains(&steps)
                || *completed != steps.to_string()
            {
                return None;
            }
            let (profile, confirmation) = parse(tail)?;
            Some(Action {
                profile,
                target: Some(Target {
                    id,
                    ordinal,
                    steps,
                    review: confirmation?,
                }),
            })
        }
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn digest(profile: &str, id: &str, ordinal: u32, steps: usize, name: &str, proof: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let selected = super::journal_member::digest(profile, id, ordinal, name, proof);
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.rotating-member.v1\0");
    hash.update((steps as u64).to_le_bytes());
    hash.update(selected.as_bytes());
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
    use crate::{emit_json_and_exit, profile_privacy::journal_member};
    use serde_json::{Value, json};
    use std::path::Path;
    use taomni_profile_locks::windows_private_files::{
        JournalReview, RotationProgress, review_rotating_agent_member,
    };

    fn view(
        plan: &JournalReview,
        position: &RotationProgress,
        profile: &str,
        proof: Option<&[u8]>,
    ) -> Value {
        let steps = position.completed_steps();
        let mut current = journal_member::summary(plan, |ordinal, name| {
            proof.map(|raw| digest(profile, &plan.id, ordinal, steps, name, raw))
        });
        current["completedSteps"] = json!(steps);
        current["totalSteps"] = json!(position.total_steps());
        current["moved"] = json!(position.moved);
        current["remainingOld"] = json!(position.remaining_old);
        current["published"] = json!(position.published);
        current["pendingPublish"] = json!(position.pending_publish);
        current
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let mut preview = None;
        let mut attempted = false;
        let selected = action.target.as_ref().map(|t| (t.id, t.ordinal, t.steps));
        let result = review_rotating_agent_member(
            Path::new(action.profile),
            selected,
            |plan, position, proof| {
                let Some(target) = &action.target else {
                    preview = Some(view(plan, position, action.profile, Some(proof)));
                    return false;
                };
                attempted = plan.id == target.id
                    && position.completed_steps() == target.steps
                    && plan.members.iter().any(|m| {
                        m.change
                            && target.ordinal == m.ordinal
                            && digest(
                                action.profile,
                                &plan.id,
                                m.ordinal,
                                target.steps,
                                m.name,
                                proof,
                            ) == target.review
                    });
                attempted
            },
        );
        match (result, action.target) {
            (Err(_), _) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _) => failure("AGENT_ROTATION_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(_)) => failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(None), None) if preview.is_some() => emit_json_and_exit(
                &json!({"ok":true,"scope":"agent-rotating-members","committed":true,
                    "applied":false,"restoreAuthorized":false,"current":preview}),
                0,
            ),
            (Ok(Some((plan, position))), Some(target)) if attempted => emit_json_and_exit(
                &json!({"ok":true,"scope":"agent-rotating-member","committed":true,
                    "applied":true,"ordinal":target.ordinal,"verifiedOriginalJournal":true,
                    "verifiedReadOnlyHistory":true,"journalChanged":false,"rotationChanged":false,
                    "restoreAuthorized":false,"current":view(&plan,&position,action.profile,None)}),
                0,
            ),
            _ => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "ab324b75-ca65-4677-9ae0-5d18cbd23a53";
    const PROFILE: &str = r"C:\private";
    const SOURCE: &str = "--verified-original-journal";
    const HISTORY: &str = "--verified-read-only-history";
    fn words(raw: &str) -> Vec<String> {
        raw.split_whitespace().map(str::to_owned).collect()
    }
    fn selection() -> String {
        format!(
            "--agent-rotating-member {ID} --ordinal 4 --completed-steps 3 {SOURCE} {HISTORY} --profile-dir {PROFILE} --confirm-review {} --json",
            "6".repeat(64)
        )
    }

    #[test]
    fn r596_partial_rotation_requires_progress_and_two_independent_history_declarations() {
        let start = format!("--agent-rotating-members --profile-dir {PROFILE} --json");
        assert_eq!(
            option(&words(&start)),
            Some(Action {
                profile: PROFILE,
                target: None
            })
        );
        let review = "6".repeat(64);
        let approve = selection();
        assert_eq!(
            option(&words(&approve)),
            Some(Action {
                profile: PROFILE,
                target: Some(Target {
                    id: ID,
                    ordinal: 4,
                    steps: 3,
                    review: &review
                })
            })
        );
        assert!(crate::profile_privacy::safety_option(&words(&approve)).is_none());
        for wrong in [
            start.replace("--json", &format!("--confirm-review {review} --json")),
            start.replace("--profile-dir", "--completed-steps 1 --profile-dir"),
            approve.replace(SOURCE, ""),
            approve.replace(HISTORY, ""),
            approve.replace(SOURCE, HISTORY),
            approve.replace("--completed-steps 3", ""),
            approve.replace(
                "--completed-steps 3",
                "--completed-steps 3 --completed-steps 3",
            ),
            approve.replace("--json", "--json --restore"),
            approve.replace("--profile-dir", "--journal changed --profile-dir"),
            approve.replace(&format!("--confirm-review {review}"), ""),
            approve.replace("--agent-rotating-member", "--agent-journal-member"),
            approve.replace("--agent-rotating-member", "--agent-previous"),
        ] {
            assert!(option(&words(&wrong)).is_none(), "{wrong}");
        }
    }

    #[test]
    fn r596_partial_rotation_rejects_paths_aliases_and_out_of_bounds_steps() {
        let approve = selection();
        for n in [
            "0",
            "03",
            "-1",
            "+2",
            "8",
            "9",
            "1.0",
            "1:2",
            "*",
            "18446744073709551616",
        ] {
            assert!(option(&words(&approve.replace("steps 3", &format!("steps {n}")))).is_none());
        }
        for n in [
            "12",
            "04",
            "+4",
            "-1",
            "0,1",
            "previous-agent",
            "../4",
            "4:raw",
        ] {
            assert!(
                option(&words(
                    &approve.replace("ordinal 4", &format!("ordinal {n}"))
                ))
                .is_none()
            );
        }
        for id in [
            "latest".into(),
            ID.to_uppercase(),
            format!("restore-{ID}"),
            ID.replace("-4677-", "-5677-"),
        ] {
            assert!(option(&words(&approve.replace(ID, &id))).is_none());
        }
        assert!(option(&words(&approve.replace("steps 3", "steps 7"))).is_some());
    }

    #[test]
    fn r596_partial_rotation_review_binds_exact_progress_scope_member_and_file_identities() {
        let name = "orchestration.db";
        let token = digest(PROFILE, ID, 4, 3, name, b"evidence");
        assert_eq!(token.len(), 64);
        for other in [
            super::super::journal_member::digest(PROFILE, ID, 4, name, b"evidence"),
            digest("another", ID, 4, 3, name, b"evidence"),
            digest(PROFILE, "other", 4, 3, name, b"evidence"),
            digest(PROFILE, ID, 1, 3, name, b"evidence"),
            digest(PROFILE, ID, 4, 2, name, b"evidence"),
            digest(PROFILE, ID, 4, 3, "orchestration.db-wal", b"evidence"),
            digest(PROFILE, ID, 4, 3, name, b"changed"),
        ] {
            assert_ne!(token, other);
        }
    }
}
