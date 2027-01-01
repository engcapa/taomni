//! A separately preserved committed journal is evidence only. It must
//! never replace a live control, authorize a write or imply a completed restore.
use super::CONTROL_LIMIT;
use std::io::Read;

/// Read the original byte stream before pinning the profile. Do not trim,
/// parse and re-serialize, or accept a valid prefix of an oversized input.
pub(crate) fn read_exact_record(input: impl Read, out: &mut Vec<u8>) -> bool {
    if !out.is_empty() {
        return false;
    }
    input
        .take(CONTROL_LIMIT as u64 + 1)
        .read_to_end(out)
        .is_ok()
        && (1..=CONTROL_LIMIT).contains(&out.len())
}

/// All three absences are required in addition to a separately supplied
/// nonzero digest and complete publication of the original copies.
pub(crate) fn eligible(
    expected: &[u8; 32],
    observed: &[u8; 32],
    journal_present: bool,
    intent_present: bool,
    stage_present: bool,
) -> bool {
    *expected != [0; 32]
        && expected == observed
        && !journal_present
        && !intent_present
        && !stage_present
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn r2276_external_bytes_require_all_absences_and_the_original_commit() {
        for mask in 0..8 {
            let check = |expected: u8, actual: u8| {
                eligible(
                    &[expected; 32],
                    &[actual; 32],
                    mask & 1 != 0,
                    mask & 2 != 0,
                    mask & 4 != 0,
                )
            };
            assert_eq!(check(1, 1), mask == 0);
            assert!(!check(1, 2));
            assert!(!check(0, 0));
        }
    }

    #[test]
    fn r2276_external_bytes_are_bounded_and_not_normalized() {
        let bytes = b" { }\r\n";
        let mut out = vec![];
        assert!(read_exact_record(&bytes[..], &mut out));
        assert_eq!(out, bytes);
        assert!(!read_exact_record(&bytes[..], &mut out));
        assert!(!read_exact_record(io::empty(), &mut vec![]));
        let mut full = vec![];
        assert!(read_exact_record(
            io::repeat(4).take(CONTROL_LIMIT as u64),
            &mut full
        ));
        assert_eq!(full.len(), CONTROL_LIMIT);
        let mut overflow = vec![];
        assert!(!read_exact_record(io::repeat(1), &mut overflow));
        assert_eq!(overflow.len(), CONTROL_LIMIT + 1);

        struct InterruptedRecord;
        impl Read for InterruptedRecord {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
        assert!(!read_exact_record(
            bytes.as_slice().chain(InterruptedRecord),
            &mut vec![]
        ));
    }
}
