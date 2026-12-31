//! RESP2 ZMSCORE reads every named member from one sorted set in a single
//! server command. Null is neither a zero nor a successful empty snapshot.
//! The role does not need WATCH, TYPE, MULTI, EXEC or range access.
use super::super::{
    Failure::Failed,
    Result, Scalar,
    wire::{exact, receive, send},
};
use super::{Member, selection};
use tokio::io::{AsyncRead, AsyncWrite};
use zeroize::Zeroizing;

// Compare decimal digits directly. Neither a float conversion nor rounding
// can turn a fraction, an exponent or an out-of-range value into a score.
fn score(raw: &[u8]) -> Result<i32> {
    let (negative, digits) = match raw.strip_prefix(b"-") {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    if digits.is_empty()
        || digits.len() > 10
        || !digits.iter().all(u8::is_ascii_digit)
        || (digits[0] == b'0' && (negative || digits.len() != 1))
    {
        return Err(Failed);
    }
    let value = digits
        .iter()
        .fold(0i64, |n, b| n * 10 + i64::from(b - b'0'));
    i32::try_from(if negative { -value } else { value }).map_err(|_| Failed)
}

pub(super) async fn read<T: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut T,
    key: &str,
    members: &[Member],
    live: impl Fn() -> Result<()>,
) -> Result<Zeroizing<Vec<i32>>> {
    if !selection(key, members) {
        return Err(Failed);
    }
    let mut cmd = vec!["ZMSCORE", key];
    cmd.extend(members.iter().map(|item| item.name.as_str()));
    live()?;
    send(channel, &cmd).await?;
    live()?;
    exact(channel, format!("*{}\r\n", members.len()).as_bytes()).await?;
    let mut scores = Zeroizing::new(Vec::with_capacity(members.len()));
    for _ in members {
        live()?;
        let Scalar::Bulk(raw) = receive(channel, 11).await? else {
            return Err(Failed);
        };
        scores.push(score(&raw)?);
    }
    live()?;
    Ok(scores)
}

// These commands are arguments to ACL DRYRUN only. Positive checks use
// one member at a time to keep the existing RESP request bound of 12.
// Probes cannot prove the entire ACL. Deployment must supply a dedicated
// principal with exactly the documented command and single-key grants.
pub(super) fn rules<'a>(
    key: &'a str,
    members: &'a [Member],
    outside: &'a str,
    child: &'a str,
    principal: &'a str,
) -> Vec<(bool, Vec<&'a str>)> {
    let mut rules = Vec::new();
    for member in members {
        rules.push((true, vec!["ZMSCORE", key, member.name.as_str()]));
    }
    let Some(first) = members.first() else {
        return rules;
    };
    let sample = first.name.as_str();
    for other in [outside, child] {
        rules.push((false, vec!["ZMSCORE", other, sample]));
    }
    for command in [
        vec!["ZSCORE", key, sample],
        vec!["ZRANK", key, sample],
        vec!["ZREVRANK", key, sample],
        vec!["ZCARD", key],
        vec!["ZRANGE", key, "0", "0"],
        vec!["ZREVRANGE", key, "0", "0"],
        vec!["ZRANGEBYSCORE", key, "0", "1"],
        vec!["ZSCAN", key, "0"],
        vec!["ZRANDMEMBER", key],
        vec!["ZCOUNT", key, "0", "1"],
        vec!["ZINTER", "1", key],
        vec!["ZUNION", "1", key],
        vec!["ZDIFF", "1", key],
        vec!["ZADD", key, "1", sample],
        vec!["ZREM", key, sample],
        vec!["ZPOPMIN", key],
        vec!["ZPOPMAX", key],
        vec!["ZINCRBY", key, "1", sample],
        vec!["WATCH", key],
        vec!["TYPE", key],
        vec!["MULTI"],
        vec!["EXEC"],
        vec!["SMISMEMBER", key, sample],
        vec!["SMEMBERS", key],
        vec!["HGET", key, sample],
        vec!["HGETALL", key],
        vec!["EXISTS", key],
        vec!["GET", key],
        vec!["GETRANGE", key, "0", "8"],
        vec!["MGET", key],
        vec!["SORT", key],
        vec!["SORT_RO", key],
        vec!["DUMP", key],
        vec!["SET", key, "denied"],
        vec!["UNLINK", key],
        vec!["DEL", key],
        vec!["RENAME", key, child],
        vec!["EXPIRE", key, "1"],
        vec!["SELECT", "1"],
        vec!["KEYS", "*"],
        vec!["SCAN", "0"],
        vec!["FLUSHDB"],
        vec!["FLUSHALL"],
        vec!["EVAL", "return 0", "0"],
        vec!["FCALL", "taomni-denied", "0"],
        vec!["EVALSHA", "0000000000000000000000000000000000000000", "0"],
        vec!["ACL", "SETUSER", "taomni-denied", "off"],
        vec!["ACL", "GETUSER", principal],
    ] {
        rules.push((false, command));
    }
    rules
}
