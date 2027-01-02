//! Optional Linux pairing context for two independently retained raw runs.
//! Scope the host tag to a single externally assigned comparison ID.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Command;

pub(super) struct Pair {
    id: String,
    boot_tag: String,
    tree: String,
}

fn lower_hex(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && value.bytes().any(|b| b != b'0')
}

fn scoped_tag(id: &str, boot: &str, namespace: u64) -> String {
    assert!(
        id.len() == 32 && lower_hex(id),
        "invalid TAOMNI_PERF_PAIR_ID"
    );
    let bytes = boot.as_bytes();
    assert!(bytes.len() == 36 && [8, 13, 18, 23].iter().all(|i| bytes[*i] == b'-'));
    let compact = boot.replace('-', "");
    assert!(compact.len() == 32 && lower_hex(&compact));
    assert!(namespace > 0);
    let mut digest = Sha256::new();
    digest.update(b"taomni.perf.linux.clock.v1\0");
    digest.update(id.as_bytes());
    digest.update(compact.as_bytes());
    digest.update(namespace.to_be_bytes());
    hex::encode(digest.finalize())
}

fn boot_tag(id: &str) -> String {
    use std::os::unix::fs::MetadataExt;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
    let namespace = std::fs::metadata("/proc/self/ns/time").unwrap().ino();
    scoped_tag(id, boot.trim_end(), namespace)
}

fn fixture_tree(repo: &Path) -> String {
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .args(args)
            .current_dir(repo)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "cannot verify the benchmark fixture"
        );
        result.stdout
    };
    assert!(
        git(&[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored"
        ])
        .is_empty(),
        "the benchmark requires a clean fixture"
    );
    let raw = git(&["rev-parse", "--verify", "HEAD^{tree}"]);
    let tree = std::str::from_utf8(&raw).unwrap().trim_end();
    assert!(matches!(tree.len(), 40 | 64) && lower_hex(tree));
    tree.to_owned()
}

fn protocol() -> String {
    // Binary hashes can legitimately change across revisions. Pin the measurement
    // sources independently so a changed probe cannot inherit an earlier series.
    let mut digest = Sha256::new();
    for source in [
        include_str!("orchestration_perf.rs"),
        include_str!("orchestration_pair.rs"),
        include_str!("orchestration_disk.rs"),
        include_str!("orchestration_latency.rs"),
        include_str!("orchestration_process_tree.rs"),
        include_str!("orchestration_process_interval.rs"),
    ] {
        digest.update((source.len() as u64).to_be_bytes());
        digest.update(source.as_bytes());
    }
    hex::encode(digest.finalize())
}

pub(super) fn begin(repo: &Path) -> Option<Pair> {
    let id = std::env::var_os("TAOMNI_PERF_PAIR_ID")?
        .into_string()
        .expect("comparison ID must be ASCII");
    Some(Pair {
        boot_tag: boot_tag(&id),
        tree: fixture_tree(repo),
        id,
    })
}

impl Pair {
    pub(super) fn finish(self, repo: &Path, start_us: u64, end_us: u64) -> Value {
        assert!(end_us > start_us && start_us > 0);
        assert!(boot_tag(&self.id) == self.boot_tag, "clock domain changed");
        assert!(fixture_tree(repo) == self.tree, "repository tree changed");
        json!({
            "id": self.id, "bootTag": self.boot_tag, "tree": self.tree,
            "protocolSha256": protocol(), "startUs": start_us, "endUs": end_us,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2306_host_tag_is_scoped_to_comparison_boot_and_clock_namespace() {
        let id = "babe".repeat(8);
        let boot = "01234567-89ab-cdef-0123-456789abcdef";
        let tag = scoped_tag(&id, boot, 3);
        assert_eq!(tag, scoped_tag(&id, boot, 3));
        assert_ne!(tag, scoped_tag(&"abcd".repeat(8), boot, 3));
        assert_ne!(tag, scoped_tag(&id, boot, 4));
        assert_ne!(tag, scoped_tag(&id, &boot.replace('9', "8"), 3));
        assert!(lower_hex(&tag) && tag.len() == 64);
        assert!(lower_hex(&protocol()) && protocol().len() == 64);
    }

    #[test]
    fn r2306_missing_or_malformed_identifiers_cannot_form_pairs() {
        for invalid in ["", &"0".repeat(32), &"A".repeat(32), &"f".repeat(31)] {
            assert!(
                std::panic::catch_unwind(|| scoped_tag(
                    invalid,
                    "01234567-89ab-cdef-0123-456789abcdef",
                    2
                ))
                .is_err()
            );
        }
        for boot in [
            "",
            "00000000-0000-0000-0000-000000000000",
            "012345678-9ab-cdef-0123-456789abcdef",
        ] {
            assert!(std::panic::catch_unwind(|| scoped_tag(&"a".repeat(32), boot, 2)).is_err());
        }
    }
}
