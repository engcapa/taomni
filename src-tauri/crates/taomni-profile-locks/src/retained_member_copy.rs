//! Compare the byte contents of one independently supplied offline stream.
//! Never interpret it as a path, open SQLite, or authorize use of the file.
use super::{MEMBERS, RetainedMemberRecord, compare, read_digest};
use crate::committed_journal::{CONTROL_LIMIT, LIMIT, retained::verified_plan};
use sha2::{Digest, Sha256};
use std::io::Read;
use zeroize::Zeroizing;

#[path = "retained_copy_set.rs"]
mod set;
#[cfg(windows)]
pub use set::{inspect_retained_copy_set, inspect_retained_linked_copy};

#[derive(Debug, PartialEq, Eq)]
pub struct RetainedMemberCopy {
    pub member: RetainedMemberRecord,
    pub empty: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RetainedCopyError {
    Stream,
    Evidence,
    Content,
}

// Nonempty canonical ASCII decimal, one LF, no BOM, sign, space or CR.
// Reject out-of-range prefixes before allocating or reading either payload.
fn length(input: &mut impl Read, max: u64) -> Result<u64, RetainedCopyError> {
    use RetainedCopyError::Stream;
    let mut value = None;
    loop {
        let mut b = [0];
        input.read_exact(&mut b).map_err(|_| Stream)?;
        if b[0] == b'\n' {
            return value.ok_or(Stream);
        }
        if value == Some(0) || !b[0].is_ascii_digit() {
            return Err(Stream);
        }
        value = Some(
            value
                .unwrap_or(0u64)
                .checked_mul(10)
                .and_then(|v| v.checked_add(u64::from(b[0] - b'0')))
                .filter(|&v| v <= max)
                .ok_or(Stream)?,
        );
    }
}

fn check_body(
    input: &mut impl Read,
    mut left: u64,
    expected: &str,
) -> Result<(), RetainedCopyError> {
    use RetainedCopyError::Content;
    let mut hash = Sha256::new();
    let mut block = Zeroizing::new(vec![0u8; 64 * 1024]);
    while left != 0 {
        let count = left.min(block.len() as u64) as usize;
        input.read_exact(&mut block[..count]).map_err(|_| Content)?;
        hash.update(&block[..count]);
        left -= count as u64;
    }
    // Even a matching prefix cannot absorb a second member, a changed line
    // ending or a stream error in place of the mandatory end-of-input.
    if !matches!(input.read(&mut block[..1]), Ok(0)) {
        return Err(Content);
    }
    let mut digest = Zeroizing::new([0u8; 32]);
    hex::decode_to_slice(expected, &mut digest[..]).map_err(|_| Content)?;
    if hash.finalize()[..] != digest[..] {
        return Err(Content);
    }
    Ok(())
}

/// Three LF-terminated ASCII lines (independent member SHA-256, length of
/// the preserved journal, independently recorded member length), then the
/// exact journal bytes followed immediately by ONE offline copy and EOF.
/// The returned facts concern only this stream. No origin or live-state
/// evidence is inferred, even when the selected role and all bytes match.
pub fn inspect_retained_member_copy(
    mut input: impl Read,
    commit: [u8; 32],
    generation: &str,
    id: &str,
    ordinal: u32,
    name: &str,
) -> Result<RetainedMemberCopy, RetainedCopyError> {
    use RetainedCopyError::{Evidence, Stream};
    let mut header = Zeroizing::new([0u8; 65]);
    let digest = read_digest(&mut input, &mut header).map_err(|_| Stream)?;
    let journal_bytes = length(&mut input, CONTROL_LIMIT as u64)?;
    let member_bytes = length(&mut input, LIMIT)?;
    if journal_bytes == 0 || (name == MEMBERS[0] && member_bytes == 0) {
        return Err(Stream);
    }
    let mut raw = Zeroizing::new(vec![0u8; journal_bytes as usize]);
    input.read_exact(&mut raw).map_err(|_| Stream)?;
    let plan = verified_plan(&raw, commit, Sha256::digest(&raw[..]).into(), generation)
        .map_err(|_| Evidence)?;
    let expected = digest.0;
    let member = compare(&plan, id, ordinal, name, digest).map_err(|_| Evidence)?;
    // Do not process any candidate bytes before the original was verified.
    check_body(&mut input, member_bytes, expected)?;
    Ok(RetainedMemberCopy {
        member,
        empty: member_bytes == 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::committed_journal::retained::tests::{BASE, GENERATION, ID, fixture};
    use serde_json::json;
    use std::io::{self, Cursor};

    struct Sample {
        commit: [u8; 32],
        digest: String,
        journal: Vec<u8>,
        ordinal: u32,
        name: &'static str,
    }

    impl Sample {
        fn new(families: usize, offset: usize, content: &[u8]) -> Self {
            let mut original = fixture(BASE, families);
            let ordinal = if families == 3 { 4 + offset } else { offset };
            let digest = hex::encode(Sha256::digest(content));
            let row = &mut original["entries"][ordinal];
            row["existed"] = json!(true);
            row["saved_sha256"] = json!(digest);
            let journal = format!(" \r\n{original}\r\n").into_bytes();
            let name = [MEMBERS[0], MEMBERS[3], MEMBERS[2], MEMBERS[1]][offset];
            Self {
                commit: Sha256::digest(&journal).into(),
                ordinal: ordinal as u32,
                name,
                digest,
                journal,
            }
        }
        fn frame(&self, len: u64) -> Vec<u8> {
            let mut raw = format!("{}\n{}\n{len}\n", self.digest, self.journal.len()).into_bytes();
            raw.extend(&self.journal);
            raw
        }
        fn read(&self, input: impl Read) -> Result<RetainedMemberCopy, RetainedCopyError> {
            inspect_retained_member_copy(
                input,
                self.commit,
                GENERATION,
                ID,
                self.ordinal,
                self.name,
            )
        }
    }

    #[test]
    fn r2746_binary_copy_matches_only_the_recorded_slot_and_full_journal() {
        let candidate = b"\x00\r\n\xff\x1a\x00\n";
        for families in 1..=3 {
            for offset in 0..4 {
                let sample = Sample::new(families, offset, candidate);
                let raw = sample.frame(candidate.len() as u64);
                let mut input = raw.as_slice().chain(&candidate[..]);
                let result = sample.read(&mut input).unwrap();
                assert_eq!(
                    result.member,
                    RetainedMemberRecord {
                        id: ID.into(),
                        ordinal: sample.ordinal,
                        name: sample.name
                    }
                );
                assert!(!result.empty);
                let mut changed = raw.clone();
                *changed.last_mut().unwrap() = b' ';
                assert_eq!(
                    sample.read(changed.as_slice().chain(&candidate[..])),
                    Err(RetainedCopyError::Evidence)
                );
            }
        }
    }

    #[test]
    fn r2746_original_evidence_mismatch_stops_before_any_copy_bytes() {
        let sample = Sample::new(3, 3, b"x");
        let header = sample.frame(1);
        let (commit, ordinal, name) = (sample.commit, sample.ordinal, sample.name);
        for (digest, generation, id, slot, role) in [
            ([0; 32], GENERATION, ID, ordinal, name),
            ([7; 32], GENERATION, ID, ordinal, name),
            (commit, ID, ID, ordinal, name),
            (commit, GENERATION, GENERATION, ordinal, name),
            (commit, GENERATION, ID, 3, name),
            (commit, GENERATION, ID, 5, MEMBERS[3]),
            (commit, GENERATION, ID, ordinal, MEMBERS[0]),
            (commit, GENERATION, ID, ordinal, "Orchestration.db-wal"),
            (commit, GENERATION, ID, 0, "notes.db"),
        ] {
            let mut input = Cursor::new([header.clone(), b"x".to_vec()].concat());
            let check =
                inspect_retained_member_copy(&mut input, digest, generation, id, slot, role);
            assert_eq!(check, Err(RetainedCopyError::Evidence));
            assert_eq!(input.position(), header.len() as u64);
        }
        let mut altered = header.clone();
        altered[0] = if altered[0] == b'1' { b'2' } else { b'1' };
        assert_eq!(sample.read(&altered[..]), Err(RetainedCopyError::Evidence));
    }

    #[test]
    fn r2747_stream_requires_canonical_bounded_lengths_and_exact_journal_framing() {
        let sample = Sample::new(1, 0, b"x");
        let read = |sizes: &str| sample.read(format!("{}\n{sizes}", sample.digest).as_bytes());
        for invalid in [
            "",
            "\n1\n",
            "0\n1\n",
            "01\n1\n",
            "1\n0\n",
            "1\n01\n",
            "1\n+1\n",
            "-1\n1\n",
            "1\n1\r\n",
            "1\r\n1\n",
            "1\n1 ",
            "1\n1",
            "1\n\n",
            "1\n-1\n",
            "1\n\u{feff}1\n",
            "65537\n1\n",
            "1\n8589934593\n",
            "1\n184467440737095516161\n",
        ] {
            assert_eq!(read(invalid), Err(RetainedCopyError::Stream));
        }
        assert_eq!(length(&mut "8589934592\n".as_bytes(), LIMIT), Ok(LIMIT));
        assert_eq!(
            length(&mut "65536\n".as_bytes(), CONTROL_LIMIT as u64),
            Ok(CONTROL_LIMIT as u64)
        );
        let mut frame = sample.frame(1);
        frame[64] = b'\r';
        assert_eq!(sample.read(&frame[..]), Err(RetainedCopyError::Stream));
        let mut frame = sample.frame(1);
        frame.pop();
        assert_eq!(sample.read(&frame[..]), Err(RetainedCopyError::Stream));
        let mut padded = sample;
        padded.journal.resize(CONTROL_LIMIT, b' ');
        padded.commit = Sha256::digest(&padded.journal).into();
        assert!(
            padded
                .read(padded.frame(1).as_slice().chain(&b"x"[..]))
                .is_ok()
        );
    }

    #[test]
    fn r2747_truncation_trailing_bytes_second_copy_and_failed_eof_are_rejected() {
        let sample = Sample::new(2, 0, b"abc");
        for content in ["", "ab", "abc\n", "abc\0", "abcabc", "abC"] {
            assert_eq!(
                sample.read(sample.frame(3).as_slice().chain(content.as_bytes())),
                Err(RetainedCopyError::Content)
            );
        }
        for len in [1, 2, 4, LIMIT] {
            assert_eq!(
                sample.read(sample.frame(len).as_slice().chain(&b"abc"[..])),
                Err(RetainedCopyError::Content)
            );
        }
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
        for bytes in [b"abc".as_slice(), b"a".as_slice()] {
            let stream = sample.frame(3);
            assert_eq!(
                sample.read(stream.as_slice().chain(bytes).chain(Broken)),
                Err(RetainedCopyError::Content)
            );
        }
    }

    #[test]
    fn r2747_sidecar_can_be_empty_but_a_primary_cannot_and_even_empty_requires_eof() {
        for offset in 0..4 {
            let sample = Sample::new(2, offset, b"");
            let raw = sample.frame(0);
            let result = sample.read(&raw[..]);
            if offset == 0 {
                assert_eq!(result, Err(RetainedCopyError::Stream));
            } else {
                assert!(result.unwrap().empty);
            }
            assert!(sample.read(raw.as_slice().chain(&b"\n"[..])).is_err());
        }
    }

    #[test]
    fn r2747_stream_consumes_only_one_bounded_block_at_a_time_even_with_short_reads() {
        struct Chunks {
            left: u64,
            max: usize,
        }
        impl Read for Chunks {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.max = self.max.max(buf.len());
                let n = buf.len().min(self.left as usize).min(935);
                buf[..n].fill(0x7f);
                self.left -= n as u64;
                Ok(n)
            }
        }
        let count = 1024 * 1024 + 17;
        let sample = Sample::new(1, 0, &vec![0x7f; count]);
        let mut copy = Chunks {
            left: count as u64,
            max: 0,
        };
        let frame = sample.frame(copy.left);
        assert!(sample.read(frame.as_slice().chain(&mut copy)).is_ok());
        assert_eq!(copy.left, 0);
        assert_eq!(copy.max, 64 * 1024);
        // A declared 8 GiB stream must not allocate a matching buffer.
        let mut short = Chunks { left: 9, max: 0 };
        assert_eq!(
            sample.read(sample.frame(LIMIT).as_slice().chain(&mut short)),
            Err(RetainedCopyError::Content)
        );
        assert_eq!(short.max, 64 * 1024);
    }
}
