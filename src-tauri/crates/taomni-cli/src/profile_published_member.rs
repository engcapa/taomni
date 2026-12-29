//! Owner consent for a numbered file after publishing the entire Agent
//! family. Never approve a resumable prefix or infer permission from names.
use super::{ExitCode, failure, parse, previous};

#[derive(Debug, PartialEq)]
struct Selection<'a> {
    id: &'a str,
    ordinal: u32,
    moved: usize,
    published: usize,
    review: &'a str,
}

#[derive(Debug, PartialEq)]
struct Action<'a> {
    profile: &'a str,
    selected: Option<Selection<'a>>,
}

fn amount(raw: &str, range: std::ops::RangeInclusive<usize>) -> Option<usize> {
    let n = raw.parse::<usize>().ok()?;
    (n.to_string() == raw && range.contains(&n)).then_some(n)
}

fn option(args: &[String]) -> Option<Action<'_>> {
    match args {
        [mode, tail @ ..] if mode == "--agent-published-members" => {
            let (profile, review) = parse(tail)?;
            review.is_none().then_some(Action {
                profile,
                selected: None,
            })
        }
        [
            mode,
            id,
            member,
            n,
            old,
            moved,
            new,
            published,
            original,
            history,
            tail @ ..,
        ] if mode == "--agent-published-member"
            && previous::valid(id)
            && member == "--ordinal"
            && old == "--moved-files"
            && new == "--published-files"
            && original == "--verified-original-journal"
            && history == "--verified-read-only-history" =>
        {
            let (profile, confirm) = parse(tail)?;
            Some(Action {
                profile,
                selected: Some(Selection {
                    id,
                    ordinal: u32::try_from(amount(n, 0..=11)?).ok()?,
                    moved: amount(moved, 0..=4)?,
                    published: amount(published, 1..=4)?,
                    review: confirm?,
                }),
            })
        }
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn digest(
    profile: &str,
    id: &str,
    ordinal: u32,
    name: &str,
    counts: (usize, usize),
    proof: &[u8],
) -> String {
    use sha2::{Digest, Sha256};
    let member = super::journal_member::digest(profile, id, ordinal, name, proof);
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.published-member.v1\0");
    hash.update((counts.0 as u64).to_le_bytes());
    hash.update((counts.1 as u64).to_le_bytes());
    hash.update(member.as_bytes());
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
        JournalReview, RotationProgress, review_published_agent_member,
    };

    fn summary(
        plan: &JournalReview,
        progress: &RotationProgress,
        other: usize,
        profile: &str,
        proof: Option<&[u8]>,
    ) -> Value {
        let counts = (progress.moved.len(), progress.published.len());
        let mut result = journal_member::summary(plan, |ordinal, name| {
            proof.map(|raw| digest(profile, &plan.id, ordinal, name, counts, raw))
        });
        result["movedFiles"] = json!(counts.0);
        result["publishedFiles"] = json!(counts.1);
        result["moved"] = json!(progress.moved);
        result["published"] = json!(progress.published);
        result["remainingOld"] = json!(progress.remaining_old);
        result["pendingPublish"] = json!(progress.pending_publish);
        result["matchedGuardedCopies"] = json!(other);
        result
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let mut attempted = false;
        let mut preview = None;
        let selected = action
            .selected
            .as_ref()
            .map(|t| (t.id, t.ordinal, t.moved, t.published));
        let result = review_published_agent_member(
            Path::new(action.profile),
            selected,
            |plan, progress, other, proof| {
                let Some(target) = &action.selected else {
                    preview = Some(summary(plan, progress, other, action.profile, Some(proof)));
                    return false;
                };
                let counts = (progress.moved.len(), progress.published.len());
                attempted = target.id == plan.id
                    && counts == (target.moved, target.published)
                    && plan.members.iter().any(|m| {
                        m.change
                            && m.ordinal == target.ordinal
                            && digest(action.profile, &plan.id, m.ordinal, m.name, counts, proof)
                                == target.review
                    });
                attempted
            },
        );
        match (result, action.selected) {
            (Err(_), _) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _) => failure("AGENT_PUBLICATION_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(_)) => failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(None), None) if preview.is_some() => emit_json_and_exit(
                &json!({"ok":true,"scope":"agent-published-members","committed":true,
                    "agentPublished":true,"applied":false,"restoreAuthorized":false,"current":preview}),
                0,
            ),
            (Ok(Some((plan, progress, other))), Some(target)) if attempted => emit_json_and_exit(
                &json!({"ok":true,"scope":"agent-published-member","committed":true,
                    "agentPublished":true,"applied":true,"ordinal":target.ordinal,
                    "verifiedOriginalJournal":true,"verifiedReadOnlyHistory":true,
                    "journalChanged":false,"rotationChanged":false,"restoreAuthorized":false,
                    "current":summary(&plan,&progress,other,action.profile,None)}),
                0,
            ),
            _ => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "0d219fd7-e75f-4d14-926a-12994ef0cfed";
    const PROFILE: &str = r"C:\profile";
    const PREVIEW: &str = "--agent-published-members";
    const MEMBER: &str = "--agent-published-member";
    fn words(raw: &str) -> Vec<String> {
        raw.split_whitespace().map(str::to_owned).collect()
    }
    fn approve() -> String {
        format!(
            "{MEMBER} {ID} --ordinal 7 --moved-files 0 --published-files 4 --verified-original-journal --verified-read-only-history --profile-dir {PROFILE} --confirm-review {} --json",
            "a".repeat(64)
        )
    }

    #[test]
    fn r626_only_an_explicit_complete_publication_has_two_independent_counts_and_both_declarations()
    {
        let read = format!("{PREVIEW} --profile-dir {PROFILE} --json");
        assert_eq!(
            option(&words(&read)),
            Some(Action {
                profile: PROFILE,
                selected: None
            })
        );
        let expected = approve();
        assert_eq!(
            option(&words(&expected)),
            Some(Action {
                profile: PROFILE,
                selected: Some(Selection {
                    id: ID,
                    ordinal: 7,
                    moved: 0,
                    published: 4,
                    review: &"a".repeat(64)
                })
            })
        );
        for old in 0..=4 {
            for new in 1..=4 {
                let args = words(
                    &expected
                        .replace("moved-files 0", &format!("moved-files {old}"))
                        .replace("published-files 4", &format!("published-files {new}")),
                );
                let actual = option(&args).unwrap().selected.unwrap();
                assert_eq!((actual.moved, actual.published), (old, new));
            }
        }
        for invalid in [
            read.replace(
                "--json",
                &format!("--confirm-review {} --json", "b".repeat(64)),
            ),
            expected.replace(MEMBER, "--agent-rotating-member"),
            expected.replace(MEMBER, "--agent-journal-member"),
            expected.replace("--moved-files", "--completed-steps"),
            expected.replace("--published-files 4", ""),
            expected.replace("--moved-files 0", ""),
            expected.replace("--verified-original-journal", ""),
            expected.replace("--verified-read-only-history", ""),
            expected.replace(
                "--verified-original-journal",
                "--verified-read-only-history",
            ),
            expected.replace(&format!("--confirm-review {}", "a".repeat(64)), ""),
            expected.replace("--json", ""),
        ] {
            assert!(option(&words(&invalid)).is_none(), "{invalid}");
        }
    }

    #[test]
    fn r626_noncanonical_member_counts_ids_paths_and_extra_authorizations_are_rejected() {
        let expected = approve();
        for (old, bad) in [
            ("moved-files 0", "moved-files 00"),
            ("moved-files 0", "moved-files -1"),
            ("moved-files 0", "moved-files 5"),
            ("published-files 4", "published-files 0"),
            ("published-files 4", "published-files 1.0"),
            ("published-files 4", "published-files 5"),
            ("ordinal 7", "ordinal 07"),
            ("ordinal 7", "ordinal 12"),
            ("ordinal 7", r"ordinal ..\7"),
            ("--json", "--profile-dir Other --json"),
            ("--json", "--json --force"),
            (ID, "bad"),
        ] {
            assert!(
                option(&words(&expected.replace(old, bad))).is_none(),
                "{bad}"
            )
        }
        assert!(option(&words(&expected.replace(ID, &ID.to_ascii_uppercase()))).is_none());
        assert!(option(&words(&expected.replace(&"a".repeat(64), &"A".repeat(64)))).is_none());
    }

    #[test]
    fn r626_review_binds_publication_scope_each_family_count_and_one_numbered_identity() {
        let name = "orchestration.db";
        let raw = b"private file identities";
        let exact = digest(PROFILE, ID, 4, name, (3, 2), raw);
        assert_eq!(exact.len(), 64);
        for other in [
            super::super::journal_member::digest(PROFILE, ID, 4, name, raw),
            digest("other", ID, 4, name, (3, 2), raw),
            digest(PROFILE, "id", 4, name, (3, 2), raw),
            digest(PROFILE, ID, 7, name, (3, 2), raw),
            digest(PROFILE, ID, 4, "orchestration.db-wal", (3, 2), raw),
            digest(PROFILE, ID, 4, name, (2, 3), raw),
            digest(PROFILE, ID, 4, name, (3, 1), raw),
            digest(PROFILE, ID, 4, name, (3, 2), b"replacement"),
        ] {
            assert_ne!(exact, other)
        }
    }
}
