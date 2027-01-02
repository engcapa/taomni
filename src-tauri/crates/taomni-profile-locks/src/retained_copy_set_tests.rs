use super::*;
use crate::committed_journal::retained::tests::{BASE, GENERATION, ID, fixture};
use serde_json::json;
use std::io::{self, Cursor};

struct Frame {
    commit: [u8; 32],
    journal: Vec<u8>,
    headers: Vec<Vec<u8>>,
    selection: Vec<(u32, &'static str)>,
    bodies: Vec<Vec<u8>>,
}

impl Frame {
    fn sample(families: usize, members: &[(usize, &[u8])]) -> Self {
        let mut original = fixture(BASE, families);
        let mut selection = Vec::new();
        let mut bodies = Vec::new();
        let mut headers = Vec::new();
        for &(index, bytes) in members {
            let ordinal = if families == 3 { index + 4 } else { index };
            let name = [MEMBERS[0], MEMBERS[3], MEMBERS[2], MEMBERS[1]][index];
            let item = &mut original["entries"][ordinal];
            item["existed"] = json!(true);
            item["saved_sha256"] = json!(hex::encode(Sha256::digest(bytes)));
            selection.push((ordinal as u32, name));
            bodies.push(bytes.to_vec());
        }
        let journal = format!(" \r\n{original}\n").into_bytes();
        let commit = Sha256::digest(&journal).into();
        for ((n, _), body) in selection.iter().zip(&bodies) {
            headers.push(
                format!(
                    "{n}\n{}\n{}\n{}\n",
                    hex::encode(commit),
                    hex::encode(Sha256::digest(body)),
                    body.len()
                )
                .into_bytes(),
            );
        }
        Self {
            commit,
            journal,
            headers,
            selection,
            bodies,
        }
    }

    fn pair() -> Self {
        Self::sample(3, &[(0, b"\0\r\n\xff"), (3, b"wal!")])
    }

    fn header(&self) -> Vec<u8> {
        let mut raw = format!("{}\n", self.journal.len()).into_bytes();
        raw.extend(&self.journal);
        raw.extend(self.headers.concat());
        raw
    }

    fn input(&self) -> Vec<u8> {
        [self.header(), self.bodies.concat()].concat()
    }

    fn check(&self, input: impl Read) -> Result<Vec<RetainedMemberCopy>, RetainedCopyError> {
        inspect_retained_copy_set(input, self.commit, GENERATION, ID, &self.selection)
    }
}

#[test]
fn r2861_one_journal_fixes_every_selected_ordinal_including_gaps_and_empty_companions() {
    for families in 1..=3 {
        for rows in [
            vec![(0, b"main".as_slice()), (3, b"wal".as_slice())],
            vec![
                (1, b"".as_slice()),
                (2, b"shm".as_slice()),
                (3, b"".as_slice()),
            ],
            vec![
                (0, b"db".as_slice()),
                (1, b"a".as_slice()),
                (2, b"a".as_slice()),
                (3, b"".as_slice()),
            ],
        ] {
            let sample = Frame::sample(families, &rows);
            let reports = sample.check(sample.input().as_slice()).unwrap();
            assert_eq!(reports.len(), sample.selection.len());
            for (i, report) in reports.iter().enumerate() {
                assert_eq!(report.member.id, ID);
                assert_eq!(
                    (report.member.ordinal, report.member.name),
                    sample.selection[i]
                );
                assert_eq!(report.empty, rows[i].1.is_empty());
            }
        }
    }
}

#[test]
fn r2861_reject_empty_single_duplicate_reordered_mixed_or_unlisted_roles() {
    let original = Frame::pair();
    for selection in [
        vec![],
        vec![(4, MEMBERS[0])],
        vec![(4, MEMBERS[0]); 5],
        vec![(4, MEMBERS[0]), (4, MEMBERS[0])],
        vec![(7, MEMBERS[1]), (4, MEMBERS[0])],
        vec![(0, MEMBERS[0]), (7, MEMBERS[1])],
        vec![(4, MEMBERS[0]), (8, MEMBERS[1])],
        vec![(4, MEMBERS[0]), (5, MEMBERS[3])],
        vec![(4, MEMBERS[0]), (7, MEMBERS[2])],
        vec![(4, "orchestration.db"), (7, "notes.db-wal")],
    ] {
        let mut cursor = Cursor::new(original.input());
        assert_eq!(
            inspect_retained_copy_set(&mut cursor, original.commit, GENERATION, ID, &selection),
            Err(RetainedCopyError::Evidence)
        );
        assert!(cursor.position() <= original.header().len() as u64);
    }
    for (commit, generation, id) in [
        ([0; 32], GENERATION, ID),
        ([8; 32], GENERATION, ID),
        (original.commit, ID, GENERATION),
        (original.commit, GENERATION, GENERATION),
        (original.commit, GENERATION, "other"),
    ] {
        assert_eq!(
            inspect_retained_copy_set(
                original.input().as_slice(),
                commit,
                generation,
                id,
                &original.selection
            ),
            Err(RetainedCopyError::Evidence)
        );
    }
}

#[test]
fn r2862_another_commit_or_a_changed_last_header_stops_before_any_candidate_bytes() {
    let sample = Frame::pair();
    let other = Frame::sample(3, &[(0, b"different"), (3, b"wal!")]);
    // Even the identical WAL must independently refer to this commit.
    for mode in ["commit", "digest", "ordinal", "order", "journal"] {
        let mut changed = Frame::pair();
        match mode {
            "commit" => changed.headers[1] = other.headers[1].clone(),
            "digest" => {
                changed.headers[1][67] = if changed.headers[1][67] == b'a' {
                    b'b'
                } else {
                    b'a'
                }
            }
            "ordinal" => changed.headers[1][0] = b'4',
            "order" => changed.headers.swap(0, 1),
            _ => *changed.journal.last_mut().unwrap() = b' ',
        }
        let mut input = Cursor::new(changed.input());
        assert_eq!(
            sample.check(&mut input),
            Err(RetainedCopyError::Evidence),
            "{mode}"
        );
        assert!(input.position() <= changed.header().len() as u64);
    }
}

#[test]
fn r2862_exact_counts_and_single_copy_framing_remain_disjoint() {
    let sample = Frame::pair();
    for prefix in [
        "0\n",
        "65537\n",
        "01\n",
        "2\r\n",
        "+1\n",
        "\u{feff}4\n",
        "3",
        "\n",
    ] {
        assert_eq!(
            sample.check(prefix.as_bytes()),
            Err(RetainedCopyError::Stream)
        );
    }
    for size in ["0", "01", "1\r", "+2", "8589934593", "18446744073709551616"] {
        let mut changed = Frame::pair();
        changed.headers[0].truncate(132);
        changed.headers[0].extend(format!("{size}\n").as_bytes());
        assert_eq!(
            changed.check(changed.input().as_slice()),
            Err(RetainedCopyError::Stream),
            "{size}"
        );
    }
    let mut changed = Frame::pair();
    changed.headers[1][66] = b'\r';
    assert_eq!(
        changed.check(changed.input().as_slice()),
        Err(RetainedCopyError::Stream)
    );
    let mut single = format!(
        "{}\n{}\n4\n",
        hex::encode(Sha256::digest(&sample.bodies[0])),
        sample.journal.len()
    )
    .into_bytes();
    single.extend(&sample.journal);
    single.extend(sample.bodies.concat());
    assert_eq!(
        super::super::inspect_retained_member_copy(
            single.as_slice(),
            sample.commit,
            GENERATION,
            ID,
            4,
            MEMBERS[0]
        ),
        Err(RetainedCopyError::Content)
    );
    assert!(sample.check(single.as_slice()).is_err());
}

#[test]
fn r2862_one_corrupt_member_truncation_overrun_second_frame_or_unconfirmed_eof_fails_the_set() {
    let sample = Frame::pair();
    let whole = sample.input();
    for n in 0..whole.len() {
        assert!(sample.check(&whole[..n]).is_err(), "truncated at {n}");
    }
    for i in sample.header().len()..whole.len() {
        let mut changed = whole.clone();
        changed[i] ^= 1;
        assert_eq!(
            sample.check(changed.as_slice()),
            Err(RetainedCopyError::Content)
        );
    }
    for tail in [b"\n".as_slice(), b"\0".as_slice(), whole.as_slice()] {
        assert_eq!(
            sample.check(whole.as_slice().chain(tail)),
            Err(RetainedCopyError::Content)
        );
    }
    let mut reverse = Frame::pair();
    reverse.bodies.reverse();
    assert_eq!(
        sample.check(reverse.input().as_slice()),
        Err(RetainedCopyError::Content)
    );
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    assert_eq!(
        sample.check(whole.as_slice().chain(Broken)),
        Err(RetainedCopyError::Content)
    );
}

#[test]
fn r2862_copies_are_streamed_in_bounded_blocks_across_short_reads() {
    struct Chunks {
        body: Cursor<Vec<u8>>,
        max: usize,
    }
    impl Read for Chunks {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            self.max = self.max.max(out.len());
            let take = out.len().min(929);
            self.body.read(&mut out[..take])
        }
    }
    let sample = Frame::sample(
        2,
        &[(0, &vec![0xab; 1024 * 1024 + 53]), (3, &vec![0; 131073])],
    );
    let mut source = Chunks {
        body: Cursor::new(sample.input()),
        max: 0,
    };
    assert_eq!(sample.check(&mut source).unwrap().len(), 2);
    assert_eq!(source.max, 65536);
    let mut large = Frame::pair();
    large.headers[0].truncate(132);
    large.headers[0].extend(b"8589934592\n");
    assert_eq!(
        large.check(large.input().as_slice()),
        Err(RetainedCopyError::Content)
    );
}
