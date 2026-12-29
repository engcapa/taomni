//! An offline approval for one numbered rollback file. Independently
//! verify original ownership, matching current files and access history.
use super::{ExitCode, failure, parse, previous};

const PREVIEW: &str = "--agent-uncommitted-members";
const MEMBER: &str = "--agent-uncommitted-member";

#[derive(Debug, PartialEq)]
struct Selection<'a> {
    id: &'a str,
    ordinal: u32,
    files: usize,
    absent: usize,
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
            matching,
            m,
            missing,
            k,
            original,
            current,
            history,
            tail @ ..,
        ] if mode == MEMBER
            && previous::valid(id)
            && ordinal == "--ordinal"
            && matching == "--matched-files"
            && missing == "--absent-slots"
            && original == "--verified-original-journal"
            && current == "--verified-current-set"
            && history == "--verified-read-only-history" =>
        {
            let (profile, confirmation) = parse(tail)?;
            let files = number(m, 12)?;
            let absent = number(k, 9)?;
            let ordinal = number(n, 11)?;
            let total = files + absent;
            if !matches!(total, 4 | 8 | 12) || files < total / 4 || ordinal >= total {
                return None;
            }
            Some(Action {
                profile,
                selected: Some(Selection {
                    id,
                    ordinal: u32::try_from(ordinal).ok()?,
                    files,
                    absent,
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
    files: usize,
    absent: usize,
    proof: &[u8],
) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.uncommitted-member.v1\0");
    hash.update(ordinal.to_le_bytes());
    hash.update((files as u64).to_le_bytes());
    hash.update((absent as u64).to_le_bytes());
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
        JournalReview, review_uncommitted_agent_member,
    };

    fn summary(
        plan: &JournalReview,
        files: usize,
        absent: usize,
        profile: &str,
        proof: Option<&[u8]>,
    ) -> Value {
        let mut result = journal_member::summary(plan, |ordinal, name| {
            proof.map(|raw| digest(profile, &plan.id, ordinal, name, files, absent, raw))
        });
        result["matchedFiles"] = json!(files);
        result["absentSlots"] = json!(absent);
        result["families"] = json!((files + absent) / 4);
        result
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let mut preview = None;
        let mut attempted = false;
        let selection = action
            .selected
            .as_ref()
            .map(|t| (t.id, t.ordinal, t.files, t.absent));
        let result = review_uncommitted_agent_member(
            Path::new(action.profile),
            selection,
            |plan, files, absent, proof| {
                let Some(target) = &action.selected else {
                    preview = Some(summary(plan, files, absent, action.profile, Some(proof)));
                    return false;
                };
                attempted = target.id == plan.id
                    && (files, absent) == (target.files, target.absent)
                    && plan.members.iter().any(|m| {
                        m.change
                            && m.ordinal == target.ordinal
                            && digest(
                                action.profile,
                                &plan.id,
                                m.ordinal,
                                m.name,
                                files,
                                absent,
                                proof,
                            ) == target.review
                    });
                attempted
            },
        );
        match (result, action.selected) {
            (Err(_), _) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _) => failure("AGENT_UNCOMMITTED_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(_)) => failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(None), None) if preview.is_some() => emit_json_and_exit(
                &json!({
                    "ok":true,"scope":"agent-uncommitted-members","committed":false,
                    "activeMatchesSaved":true,"applied":false,"current":preview,"restoreAuthorized":false
                }),
                0,
            ),
            (Ok(Some((plan, files, absent))), Some(target)) if attempted => emit_json_and_exit(
                &json!({
                    "ok":true,"scope":"agent-uncommitted-member","committed":false,
                    "activeMatchesSaved":true,"applied":true,"ordinal":target.ordinal,
                    "verifiedOriginalJournal":true,"verifiedCurrentSet":true,"verifiedReadOnlyHistory":true,
                    "journalChanged":false,"activeChanged":false,"rotationChanged":false,
                    "restoreAuthorized":false,"current":summary(&plan,files,absent,action.profile,None)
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
    const ID: &str = "b95e96ef-ad6f-44b3-b7a9-e9443c4a3b55";
    const PROFILE: &str = r"C:\private";

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    fn approve() -> String {
        format!(
            "{MEMBER} {ID} --ordinal 7 --matched-files 3 --absent-slots 5 --verified-original-journal --verified-current-set --verified-read-only-history --profile-dir {PROFILE} --confirm-review {} --json",
            "a".repeat(64)
        )
    }

    #[test]
    fn r651_uncommitted_preview_and_exact_three_declarations_are_separate() {
        let preview = format!("{PREVIEW} --profile-dir {PROFILE} --json");
        assert_eq!(
            option(&words(&preview)),
            Some(Action {
                profile: PROFILE,
                selected: None
            })
        );
        let raw = approve();
        let token = "a".repeat(64);
        assert_eq!(
            option(&words(&raw)),
            Some(Action {
                profile: PROFILE,
                selected: Some(Selection {
                    id: ID,
                    ordinal: 7,
                    files: 3,
                    absent: 5,
                    review: &token
                })
            })
        );
        for flag in [
            "--verified-original-journal",
            "--verified-current-set",
            "--verified-read-only-history",
            "--matched-files 3",
            "--absent-slots 5",
            "--json",
            "--profile-dir",
            "--confirm-review",
            "--ordinal 7",
        ] {
            assert!(option(&words(&raw.replace(flag, ""))).is_none(), "{flag}");
            assert!(option(&words(&format!("{raw} {flag}"))).is_none(), "{flag}");
        }
        assert!(
            option(&words(&preview.replace(
                "--json",
                &format!("--confirm-review {token} --json")
            )))
            .is_none()
        );
        for old in [
            "--agent-journal-member",
            "--agent-published-member",
            "--agent-rotating-member",
            "--agent-previous",
        ] {
            assert!(option(&words(&raw.replace(MEMBER, old))).is_none());
        }
        for (old, new) in [
            (ID, ID.to_uppercase()),
            ("--ordinal 7", "--ordinal 07".into()),
            ("--ordinal 7", "--ordinal 8".into()),
            ("--matched-files 3", "--matched-files 03".into()),
            ("--absent-slots 5", "--absent-slots -5".into()),
            (token.as_str(), "a".repeat(63)),
            (token.as_str(), "A".repeat(64)),
            (PROFILE, "--profile".into()),
        ] {
            assert!(option(&words(&raw.replace(old, &new))).is_none(), "{new}");
        }
    }

    #[test]
    fn r651_file_and_absence_counts_have_to_cover_one_to_three_complete_sqlite_families() {
        for present in 0..=13usize {
            for absent in 0..=12usize {
                let raw = approve()
                    .replace("--ordinal 7", "--ordinal 0")
                    .replace("--matched-files 3", &format!("--matched-files {present}"))
                    .replace("--absent-slots 5", &format!("--absent-slots {absent}"));
                let slots = present + absent;
                let valid = matches!(slots, 4 | 8 | 12) && present >= slots / 4;
                assert_eq!(option(&words(&raw)).is_some(), valid, "{present} {absent}");
            }
        }
    }

    #[test]
    fn r651_new_digest_is_bound_to_original_identity_role_counts_and_the_full_uncommitted_proof() {
        let name = "orchestration.db";
        let proof = b"pinned-snapshot";
        let known = digest(PROFILE, ID, 0, name, 2, 2, proof);
        for changed in [
            digest(r"C:\other", ID, 0, name, 2, 2, proof),
            digest(PROFILE, "other", 0, name, 2, 2, proof),
            digest(PROFILE, ID, 3, name, 2, 2, proof),
            digest(PROFILE, ID, 0, "orchestration.db-wal", 2, 2, proof),
            digest(PROFILE, ID, 0, name, 3, 1, proof),
            digest(PROFILE, ID, 0, name, 2, 6, proof),
            digest(PROFILE, ID, 0, name, 2, 2, b"another"),
            super::super::journal_member::digest(PROFILE, ID, 0, name, proof),
        ] {
            assert_ne!(known, changed);
        }
    }
}
