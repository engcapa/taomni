//! Offline Windows profile maintenance. No discovery, lease, environment
//! fallback, database connection or path supplied by a remote caller.
use super::{emit_json_and_exit, json};
use std::process::ExitCode;

fn parse(args: &[String]) -> Option<(&str, Option<&str>)> {
    let (path, review) = match args {
        [flag, path, json] if flag == "--profile-dir" && json == "--json" => (path, None),
        [flag, path, confirm, review, json]
            if flag == "--profile-dir"
                && confirm == "--confirm-review"
                && json == "--json"
                && review.len() == 64
                && review
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) =>
        {
            (path, Some(review.as_str()))
        }
        _ => return None,
    };
    if path.trim().is_empty() || path.starts_with('-') {
        return None;
    }
    Some((path.as_str(), review))
}

fn failure(code: &str, status: u8) -> ExitCode {
    emit_json_and_exit(&json!({"ok":false, "error":{"code":code}}), status)
}

pub(super) fn run(args: &[String]) -> ExitCode {
    match parse(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(windows)]
        Some((path, review)) => windows_review(path, review),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
    }
}

#[cfg(windows)]
fn windows_review(path: &str, expected: Option<&str>) -> ExitCode {
    use sha2::{Digest, Sha256};
    use taomni_profile_locks::windows_private_files::review_orchestration_acl;
    let mut files = Vec::new();
    let mut review = String::new();
    let mut attempted = false;
    let result = review_orchestration_acl(std::path::Path::new(path), |names, evidence| {
        let mut hash = Sha256::new();
        hash.update(b"taomni.profile-privacy.v1\0");
        hash.update(path.as_bytes());
        hash.update([0]);
        hash.update(evidence);
        review = hex::encode(hash.finalize());
        files.extend_from_slice(names);
        attempted = !names.is_empty() && expected == Some(review.as_str());
        attempted
    });
    match result {
        Err(_) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        Err(_) => failure("PROFILE_UNSAFE_OR_BUSY", 3),
        Ok(false) if expected.is_some() => failure("PROFILE_REVIEW_CHANGED", 4),
        Ok(applied) => emit_json_and_exit(
            &json!({"ok":true, "applied":applied, "files":files, "review":review}),
            0,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r86_profile_privacy_requires_one_target_and_explicit_preview_digest() {
        let args = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        let base = "--profile-dir C:\\qa";
        let token = "a".repeat(64);
        let preview = args(&format!("{base} --json"));
        assert_eq!(parse(&preview), Some(("C:\\qa", None)));
        let apply = args(&format!("{base} --confirm-review {token} --json"));
        assert_eq!(parse(&apply), Some(("C:\\qa", Some(token.as_str()))));
        for invalid in [
            "--json".into(),
            format!("{base} {base} --json"),
            format!("{base} --confirm-review 00 --json"),
            format!("{base} --confirm-review {} --json", "g".repeat(64)),
            format!("{base} --lease-stdin --json"),
            format!("{base} --json --confirm-review {token}"),
        ] {
            assert!(parse(&args(&invalid)).is_none());
        }
    }
}
