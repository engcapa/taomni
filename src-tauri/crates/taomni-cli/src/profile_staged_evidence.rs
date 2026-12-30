//! The same direct restore records are required for ordinal and
//! published-family reviews. The two selection grammars and tickets are distinct.
use super::{
    previous,
    staged_remainder::{count, digest},
};

pub(super) const AGENT: [&str; 4] = [
    "orchestration.db",
    "orchestration.db-journal",
    "orchestration.db-shm",
    "orchestration.db-wal",
];

pub(super) struct Records<'a> {
    pub id: &'a str,
    pub original: usize,
    pub cleared: usize,
    pub commit: [u8; 32],
    pub stage: [u8; 32],
    pub tail: Option<[u8; 32]>,
    pub write: bool,
    pub args: &'a [String],
}

pub(super) fn records<'a>(args: &'a [String], inspect: &str, apply: &str) -> Option<Records<'a>> {
    let [
        mode,
        id,
        a,
        files,
        b,
        removed,
        c,
        first,
        d,
        second,
        rest @ ..,
    ] = args
    else {
        return None;
    };
    if (mode != inspect && mode != apply)
        || !previous::valid(id)
        || a != "--staged-files"
        || b != "--cleared"
        || c != "--commit-sha256"
        || d != "--stage-sha256"
        || first == second
    {
        return None;
    }
    let original = count(files, 1, 3)?;
    let cleared = count(removed, 0, original - 1)?;
    let commit = digest(first)?;
    let stage = digest(second)?;
    let (tail, rest) = if cleared > 0 {
        let [flag, value, rest @ ..] = rest else {
            return None;
        };
        if flag != "--tail-sha256" || value == first || value == second {
            return None;
        }
        (Some(digest(value)?), rest)
    } else {
        (None, rest)
    };
    let [statement, args @ ..] = rest else {
        return None;
    };
    if statement != "--verified-independent-record" {
        return None;
    }
    Some(Records {
        id,
        original,
        cleared,
        commit,
        stage,
        tail,
        write: mode == apply,
        args,
    })
}

pub(super) fn length(name: &str, bytes: &str) -> Option<u64> {
    let size = bytes.parse::<u64>().ok()?;
    if bytes != size.to_string() || size > 8 * 1024 * 1024 * 1024 || (size == 0 && name == AGENT[0])
    {
        return None;
    }
    Some(size)
}
