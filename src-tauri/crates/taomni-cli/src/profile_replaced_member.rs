//! An offline approval for one numbered rollback file. Independently
//! verify original ownership, the observed replacement order and access history.
use super::{ExitCode, failure, parse, previous};

const PREVIEW: &str = "--agent-replaced-members";
const MEMBER: &str = "--agent-replaced-member";

#[derive(Debug, PartialEq)]
struct Selection<'a> {
    id: &'a str,
    ordinal: u32,
    primaries: usize,
    sidecars: usize,
    review: &'a str,
}

#[derive(Debug, PartialEq)]
struct Action<'a> {
    profile: &'a str,
    selected: Option<Selection<'a>>,
}

fn number(raw: &str, limit: usize) -> Option<usize> {
    let n = raw.parse::<usize>().ok()?;
    (n.to_string() == raw && n <= limit).then_some(n)
}

fn option(args: &[String]) -> Option<Action<'_>> {
    match args {
        [flag, tail @ ..] if flag == PREVIEW => {
            let (profile, confirmation) = parse(tail)?;
            confirmation.is_none().then_some(Action {
                profile,
                selected: None,
            })
        }
        [
            mode,
            id,
            ordinal,
            n,
            updated,
            m,
            removed,
            k,
            original,
            order,
            current,
            history,
            tail @ ..,
        ] if mode == MEMBER
            && previous::valid(id)
            && ordinal == "--ordinal"
            && updated == "--replaced-primaries"
            && removed == "--removed-sidecars"
            && original == "--verified-original-journal"
            && order == "--verified-manifest-order"
            && current == "--verified-replacement-set"
            && history == "--verified-read-only-history" =>
        {
            let (profile, confirmation) = parse(tail)?;
            let primaries = number(m, 3)?;
            let sidecars = number(k, 9)?;
            let ordinal = number(n, 11)?;
            if primaries == 0 || sidecars > primaries * 3 {
                return None;
            }
            Some(Action {
                profile,
                selected: Some(Selection {
                    id,
                    ordinal: u32::try_from(ordinal).ok()?,
                    primaries,
                    sidecars,
                    review: confirmation?,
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
    primaries: usize,
    sidecars: usize,
    proof: &[u8],
) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.uncommitted-replacement.v1\0");
    hash.update(ordinal.to_le_bytes());
    hash.update((primaries as u64).to_le_bytes());
    hash.update((sidecars as u64).to_le_bytes());
    for part in [profile.as_bytes(), id.as_bytes(), name.as_bytes(), proof] {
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
    use crate::{emit_json_and_exit, profile_privacy::journal_member};
    use serde_json::{Value, json};
    use std::path::Path;
    use taomni_profile_locks::windows_private_files::{
        JournalReview, ReplacementProgress, review_replaced_agent_member,
    };

    fn summary(
        plan: &JournalReview,
        active: &ReplacementProgress,
        profile: &str,
        proof: Option<&[u8]>,
    ) -> Value {
        let mut result = journal_member::summary(plan, |n, name| {
            proof.map(|raw| {
                digest(
                    profile,
                    &plan.id,
                    n,
                    name,
                    active.replaced.len(),
                    active.removed.len(),
                    raw,
                )
            })
        });
        result["families"] = json!(active.families());
        result["replacedPrimaries"] = json!(active.replaced.len());
        result["removedSidecars"] = json!(active.removed.len());
        result["replacedOrder"] = json!(active.replaced);
        result["waitingOrder"] = json!(active.waiting);
        result["removedRoles"] = json!(active.removed);
        result["retainedRoles"] = json!(active.retained);
        result["absentRoles"] = json!(active.absent);
        result
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let mut preview = None;
        let mut attempted = false;
        let selection = action
            .selected
            .as_ref()
            .map(|t| (t.id, t.ordinal, t.primaries, t.sidecars));
        let result = review_replaced_agent_member(
            Path::new(action.profile),
            selection,
            |plan, active, proof| {
                let Some(target) = &action.selected else {
                    preview = Some(summary(plan, active, action.profile, Some(proof)));
                    return false;
                };
                let primaries = active.replaced.len();
                let removed = active.removed.len();
                attempted = target.id == plan.id
                    && (primaries, removed) == (target.primaries, target.sidecars)
                    && plan.members.iter().any(|m| {
                        m.change
                            && m.ordinal == target.ordinal
                            && digest(
                                action.profile,
                                &plan.id,
                                m.ordinal,
                                m.name,
                                primaries,
                                removed,
                                proof,
                            ) == target.review
                    });
                attempted
            },
        );
        match (result, action.selected) {
            (Err(_), _) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _) => failure("AGENT_REPLACEMENT_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(_)) => failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(None), None) if preview.is_some() => emit_json_and_exit(
                &json!({
                    "ok":true,"scope":"agent-replaced-members","committed":false,
                    "activeMatchesSaved":false,"forwardPrefixMatched":true,
                    "applied":false,"restoreAuthorized":false,"current":preview
                }),
                0,
            ),
            (Ok(Some((plan, active))), Some(target)) if attempted => emit_json_and_exit(
                &json!({
                    "ok":true,"scope":"agent-replaced-member","committed":false,
                    "activeMatchesSaved":false,"forwardPrefixMatched":true,
                    "applied":true,"ordinal":target.ordinal,
                    "verifiedOriginalJournal":true,"verifiedManifestOrder":true,
                    "verifiedReplacementSet":true,"verifiedReadOnlyHistory":true,
                    "journalChanged":false,"activeChanged":false,"rotationChanged":false,
                    "restoreAuthorized":false,"current":summary(&plan,&active,action.profile,None)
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
    const ID: &str = "94cc9023-17cc-47b2-962d-d8abaae2664d";
    const PROFILE: &str = r"C:\private";

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }
    fn approve(primaries: usize, removed: usize) -> String {
        format!(
            "{MEMBER} {ID} --ordinal 7 --replaced-primaries {primaries} --removed-sidecars {removed} --verified-original-journal --verified-manifest-order --verified-replacement-set --verified-read-only-history --profile-dir {PROFILE} --confirm-review {} --json",
            "b".repeat(64)
        )
    }

    #[test]
    fn r681_replaced_member_demands_its_own_order_and_file_set_declarations() {
        let preview = format!("{PREVIEW} --profile-dir {PROFILE} --json");
        assert_eq!(
            option(&words(&preview)),
            Some(Action {
                profile: PROFILE,
                selected: None
            })
        );
        let valid = approve(2, 0);
        let review = "b".repeat(64);
        assert_eq!(
            option(&words(&valid)),
            Some(Action {
                profile: PROFILE,
                selected: Some(Selection {
                    id: ID,
                    ordinal: 7,
                    primaries: 2,
                    sidecars: 0,
                    review: &review
                })
            })
        );
        for flag in [
            "--verified-original-journal",
            "--verified-manifest-order",
            "--verified-replacement-set",
            "--verified-read-only-history",
            "--ordinal 7",
            "--replaced-primaries 2",
            "--removed-sidecars 0",
            "--json",
            "--confirm-review",
            "--profile-dir",
        ] {
            assert!(option(&words(&valid.replace(flag, ""))).is_none(), "{flag}");
            assert!(
                option(&words(&format!("{valid} {flag}"))).is_none(),
                "{flag}"
            );
        }
        for old in [
            "--agent-uncommitted-member",
            "--agent-journal-member",
            "--agent-published-member",
            "--agent-rotating-member",
            "--agent-previous",
            PREVIEW,
        ] {
            assert!(option(&words(&valid.replace(MEMBER, old))).is_none());
        }
        for (old, new) in [
            (ID, ID.to_uppercase()),
            ("--ordinal 7", "--ordinal 07".to_owned()),
            ("--ordinal 7", "--ordinal 12".to_owned()),
            (
                "--replaced-primaries 2",
                "--replaced-primaries 02".to_owned(),
            ),
            ("--removed-sidecars 0", "--removed-sidecars -1".to_owned()),
            (
                "--verified-replacement-set",
                "--verified-current-set".to_owned(),
            ),
            (review.as_str(), "a".repeat(63)),
            (review.as_str(), "A".repeat(64)),
        ] {
            assert!(option(&words(&valid.replace(old, &new))).is_none(), "{old}");
        }
        assert!(
            option(&words(&preview.replace(
                "--json",
                &format!("--confirm-review {review} --json")
            )))
            .is_none()
        );
    }

    #[test]
    fn r681_removed_companions_never_exceed_three_per_replaced_primary_and_zero_requires_consent() {
        for primaries in 0..=4 {
            for removed in 0..=10 {
                let allowed = (1..=3).contains(&primaries) && removed <= primaries * 3;
                assert_eq!(
                    option(&words(&approve(primaries, removed))).is_some(),
                    allowed
                );
            }
        }
    }

    #[test]
    fn r681_replaced_approval_binds_the_whole_forward_layout_and_cannot_reuse_a_committed_review() {
        let proof = b"active-order";
        let name = "orchestration.db";
        let known = digest(PROFILE, ID, 0, name, 1, 0, proof);
        for other in [
            digest(r"C:\other", ID, 0, name, 1, 0, proof),
            digest(PROFILE, "other", 0, name, 1, 0, proof),
            digest(PROFILE, ID, 3, name, 1, 0, proof),
            digest(PROFILE, ID, 0, "orchestration.db-wal", 1, 0, proof),
            digest(PROFILE, ID, 0, name, 2, 0, proof),
            digest(PROFILE, ID, 0, name, 1, 1, proof),
            digest(PROFILE, ID, 0, name, 1, 0, b"reordered"),
            super::super::journal_member::digest(PROFILE, ID, 0, name, proof),
        ] {
            assert_ne!(known, other);
        }
    }
}
