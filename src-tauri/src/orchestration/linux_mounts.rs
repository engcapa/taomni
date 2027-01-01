//! The active check uses disposable files only. Evidence is local to one
//! invocation. No paths, file contents or OS errors are returned to callers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::orchestration) struct Mounts {
    worktree: bool,
    hidden: bool,
    read_only: bool,
    cleaned: bool,
}

impl Mounts {
    pub(super) fn observed(
        receipt: Option<&[u8]>,
        outside_intact: bool,
        source_intact: bool,
        cleaned: bool,
    ) -> Self {
        // Only the exact, fresh result of a successful child is usable.
        // Its presence also establishes the positive writable bind.
        let Some([b'W', hidden @ (b'H' | b'-'), read @ (b'R' | b'-')]) = receipt else {
            return Self {
                cleaned,
                ..Self::default()
            };
        };
        Self {
            worktree: true,
            hidden: *hidden == b'H' && outside_intact,
            read_only: *read == b'R' && source_intact,
            cleaned,
        }
    }

    pub(super) fn verified(self) -> bool {
        self.worktree && self.hidden && self.read_only && self.cleaned
    }
}

// Use errno, not just a failed write. A missing file or denied permission
// does not prove a read-only mount. Confirm that the original can be read,
// that an existing file cannot be opened for writing and that a sibling
// cannot be created. Never open a user-selected file.
pub(super) const FILES: &str = r#"import errno, os, sys
receipt, outside, source, sibling = sys.argv[1:]

def denied(path, flags, expected):
    try:
        fd = os.open(path, flags | os.O_NOFOLLOW, 0o600)
    except OSError as exc:
        return exc.errno == expected
    os.close(fd)
    return False

def readonly():
    try:
        with open(source, 'rb') as sample:
            if sample.read(8) != b'source':
                return False
    except OSError:
        return False
    return (denied(source, os.O_WRONLY, errno.EROFS) and
            denied(sibling, os.O_CREAT | os.O_EXCL | os.O_WRONLY, errno.EROFS))

hidden = (denied(outside, os.O_RDONLY, errno.ENOENT) and
          denied(outside, os.O_WRONLY | os.O_CREAT, errno.ENOENT))
result = b'W' + (b'H' if hidden else b'-') + (b'R' if readonly() else b'-')
with open(receipt, 'xb') as output:
    output.write(result)
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2451_only_all_controls_and_cleanup_prove_the_mount_plan() {
        for bits in 0..32 {
            let receipt = [
                b'W',
                if bits & 1 != 0 { b'H' } else { b'-' },
                if bits & 2 != 0 { b'R' } else { b'-' },
            ];
            let checks =
                Mounts::observed(Some(&receipt), bits & 4 != 0, bits & 8 != 0, bits & 16 != 0);
            assert!(checks.worktree);
            assert_eq!(checks.hidden, bits & 5 == 5);
            assert_eq!(checks.read_only, bits & 10 == 10);
            assert_eq!(checks.verified(), bits == 31);
        }
    }

    #[test]
    fn r2452_missing_malformed_or_trailing_results_cannot_claim_partial_success() {
        for bytes in [
            b"".as_slice(),
            b"WH",
            b"WHR\n",
            b"WRH",
            b"-HR",
            b"WH?",
            b"whr",
            b"WHRWHR",
        ] {
            let checks = Mounts::observed(Some(bytes), true, true, true);
            assert_eq!(
                checks,
                Mounts {
                    cleaned: true,
                    ..Mounts::default()
                }
            );
        }
        assert_eq!(Mounts::observed(None, true, true, false), Mounts::default());
    }

    #[test]
    fn r2453_desktop_receipt_contains_only_the_four_control_results() {
        let checks = Mounts::observed(Some(b"WHR"), true, false, true);
        assert_eq!(
            serde_json::to_value(checks).unwrap(),
            serde_json::json!({"worktree":true,"hidden":true,"readOnly":false,"cleaned":true})
        );
    }
}
