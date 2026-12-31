//! Local-only confirmation for the ordinary Windows profile scope. Use
//! length framing so the path, ordered plan and evidence cannot overlap.
use sha2::{Digest, Sha256};

pub(super) fn digest(path: &str, directory: bool, names: &[&str], evidence: &[u8]) -> String {
    fn bind(hash: &mut Sha256, field: &[u8]) {
        hash.update((field.len() as u64).to_le_bytes());
        hash.update(field);
    }
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.v2\0");
    hash.update([u8::from(directory)]);
    bind(&mut hash, path.as_bytes());
    hash.update((names.len() as u64).to_le_bytes());
    for name in names {
        bind(&mut hash, name.as_bytes());
    }
    bind(&mut hash, evidence);
    hex::encode(hash.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r1231_profile_approval_is_local_to_scope_path_and_observed_guards() {
        let path = r"C:\用户\local";
        let names = ["orchestration.db"];
        let observed = b"pinned markers";
        let current = digest(path, false, &names, observed);
        assert_eq!(current.len(), 64);
        assert_eq!(current, digest(path, false, &names, observed));
        for other in [
            digest(path, true, &names, observed),
            digest(r"D:\用户\local", false, &names, observed),
            digest(path, false, &names, b"pinned markerS"),
            digest(path, false, &[], observed),
            digest(path, false, &["orchestration.db-wal"], observed),
        ] {
            assert_ne!(current, other);
        }
    }

    #[test]
    fn r1231_framed_review_cannot_shift_order_or_reuse_an_old_cli_digest() {
        let path = r"C:\agent";
        let names = [".", "orchestration.db", "orchestration.db-shm"];
        let current = digest(path, true, &names, b"proof");
        let mut old = Sha256::new();
        old.update(b"taomni.profile-privacy.v1\0desktop-profile-root\0");
        old.update(path);
        old.update(b"\0proof");
        assert_ne!(current, hex::encode(old.finalize()));
        assert_ne!(
            current,
            digest(path, true, &[".", names[2], names[1]], b"proof")
        );
        assert_ne!(
            current,
            digest(
                path,
                true,
                &[".", names[1], "orchestration.db-sh"],
                b"mproof"
            )
        );
        assert_ne!(
            digest("a", false, &["bc"], b"d"),
            digest("ab", false, &["c"], b"d")
        );
        assert_ne!(
            digest(path, true, &["ab", "c"], b""),
            digest(path, true, &["a", "bc"], b"")
        );
    }
}
