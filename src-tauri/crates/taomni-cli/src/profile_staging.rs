//! A separate Windows scope for an existing staged Agent snapshot.
//! Never create a file, process an archive or publish restore instructions.
use super::{ExitCode, failure, parse};

fn option(args: &[String]) -> Option<(&str, Option<&str>)> {
    match args {
        [scope, rest @ ..] if scope == "--agent-staging" => parse(rest),
        _ => None,
    }
}

pub(super) fn run(args: &[String]) -> ExitCode {
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some((path, expected)) => review(path, expected),
    }
}

#[cfg(any(windows, test))]
fn digest(path: &str, evidence: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut sha = Sha256::new();
    sha.update(b"taomni.profile-privacy.agent-staging.v1\0");
    sha.update((path.len() as u64).to_le_bytes());
    sha.update(path.as_bytes());
    sha.update(evidence);
    hex::encode(sha.finalize())
}

#[cfg(windows)]
fn review(path: &str, expected: Option<&str>) -> ExitCode {
    use super::{emit_json_and_exit, json};
    use taomni_profile_locks::windows_private_files::{
        StagedArchiveReview, review_staged_archive_acl,
    };
    let mut report = StagedArchiveReview::default();
    let mut token = String::new();
    let mut attempted = false;
    let result = review_staged_archive_acl(std::path::Path::new(path), |plan, evidence| {
        token = digest(path, evidence);
        report = plan;
        attempted = report.changes() && expected == Some(token.as_str());
        attempted
    });
    match result {
        Err(_) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        Err(_) => failure("AGENT_STAGING_UNSAFE_OR_BUSY", 3),
        Ok(false) if expected.is_some() => failure("PROFILE_REVIEW_CHANGED", 4),
        Ok(applied) => emit_json_and_exit(
            &json!({
                "ok":true,"scope":"agent-staging","review":token,"applied":applied,
                "stagedIntent":report.staged_intent,"liveDatabase":report.live_database,
                "changeStagingDirectory":report.change_staging_directory,
                "changeDatabasesDirectory":report.change_databases_directory,
                "files":["orchestration.db"],"changeFiles":report.change_files,
            }),
            0,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile_privacy::{lease_digest, safety_digest, safety_option};

    #[test]
    fn r491_staged_scope_is_exclusive_and_does_not_accept_member_names() {
        let args = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let scope = "--agent-staging";
        let path = r"C:\qa";
        let review = "a".repeat(64);
        let stem = format!("{scope} --profile-dir {path}");
        assert_eq!(option(&args(&format!("{stem} --json"))), Some((path, None)));
        let valid = args(&format!("{stem} --confirm-review {review} --json"));
        assert_eq!(option(&valid), Some((path, Some(review.as_str()))));
        assert!(safety_option(&valid).is_none());
        for wrong in [
            format!("{stem} --json --confirm-review {review}"),
            format!("{stem} --confirm-review {} --json", review.to_uppercase()),
            format!("{stem} --confirm-review {review} --confirm-review {review} --json"),
            format!("{scope} {stem} --json"),
            format!("{scope} --agent-safety-copy --profile-dir {path} --json"),
            format!("--worker-leases {stem} --json"),
            format!("{scope} --include-profile-root --profile-dir {path} --json"),
            format!("{stem} --intent other --json"),
            format!("{stem} --file orchestration.db-wal --json"),
            format!("{stem} --directory nested --json"),
            format!("{stem} --apply --json"),
            format!("{stem} --restore --json"),
            format!("{stem} --confirm-review {review}"),
        ] {
            assert!(option(&args(&wrong)).is_none(), "{wrong}");
        }
    }

    #[test]
    fn r491_staging_authorization_is_not_a_safety_copy_or_worker_review() {
        let path = r"C:\qa";
        let proof = b"same evidence";
        let token = digest(path, proof);
        assert_eq!(token.len(), 64);
        assert_ne!(token, safety_digest(path, proof));
        assert_ne!(token, lease_digest(path, false, proof));
        assert_ne!(token, lease_digest(path, true, proof));
        assert_ne!(token, digest(r"C:\second", proof));
        assert_ne!(token, digest(path, b"new evidence"));
        assert_ne!(digest("ab", b"c"), digest("a", b"bc"));
    }
}
