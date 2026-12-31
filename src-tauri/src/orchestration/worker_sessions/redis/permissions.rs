//! Validate the authenticated identity and the permissions required for this
//! fixed read. ACL DRYRUN checks the role without issuing a write or reading
//! ACL GETUSER (which would include credential material).
use super::{Connection, Failure::*, Result, Review, Scalar, Target};
use crate::orchestration::worker_sessions::catalog::{RedisPin, RedisProjection};

fn identity(body: &[u8], pin: &RedisPin) -> Result<()> {
    let data = std::str::from_utf8(body).map_err(|_| Failed)?;
    for (name, expected) in [
        ("redis_version", pin.server_version.as_str()),
        ("run_id", pin.run_id.as_str()),
        ("redis_mode", "standalone"),
    ] {
        let mut found = data
            .lines()
            .filter_map(|row| row.split_once(':'))
            .filter(|(k, _)| *k == name);
        if found.next() != Some((name, expected)) || found.next().is_some() {
            return Err(Failed);
        }
    }
    Ok(())
}

fn denied(response: Scalar) -> Result<()> {
    match response {
        Scalar::Bulk(v)
            if !v.is_empty()
                && v.len() <= 1024
                && v.is_ascii()
                && !v.iter().any(u8::is_ascii_control) =>
        {
            Ok(())
        }
        _ => Err(Failed),
    }
}

pub(super) async fn decision(
    channel: &mut Connection,
    t: &Target,
    command: &[&str],
    allow: bool,
) -> Result<()> {
    let mut request = vec!["ACL", "DRYRUN", t.principal.as_str()];
    request.extend_from_slice(command);
    let response = super::wire::exchange(channel, &request, 1024).await?;
    if allow {
        if !matches!(response, Scalar::Ok) {
            return Err(Permissions);
        }
        Ok(())
    } else {
        denied(response).map_err(|_| Permissions)
    }
}

pub(super) async fn check(channel: &mut Connection, review: &Review) -> Result<()> {
    super::live(review)?;
    let target = &review.remote()?.source.target;
    let pin = target.redis.as_ref().ok_or(Failed)?;
    let Scalar::Bulk(who) = super::wire::exchange(channel, &["ACL", "WHOAMI"], 64).await? else {
        return Err(Failed);
    };
    if who.as_slice() != target.principal.as_bytes() {
        return Err(Failed);
    }
    super::live(review)?;
    let Scalar::Bulk(info) = super::wire::exchange(channel, &["INFO", "SERVER"], 16384).await?
    else {
        return Err(Failed);
    };
    identity(&info, pin)?;
    drop(info);
    if pin.projection == RedisProjection::PublicScores {
        return super::scores::check(channel, review).await;
    }
    if pin.projection == RedisProjection::SetMembers {
        return super::set_members::check(channel, review).await;
    }
    if pin.projection == RedisProjection::HashFlags {
        super::hash_flags::check(channel, review).await?;
    }
    // The key prefix is explicitly reserved outside every catalog entry.
    // A second check tests for undesired access via the same namespace.
    let outside = format!("taomni-deny-{}", uuid::Uuid::new_v4().simple());
    let sibling = format!(
        "{}:taomni-deny-{}",
        pin.keys[0],
        uuid::Uuid::new_v4().simple()
    );
    for key in &pin.keys {
        super::live(review)?;
        let permission = match pin.projection {
            RedisProjection::SetMembers | RedisProjection::PublicScores => return Err(Failed),
            RedisProjection::HashFlags => vec!["WATCH", key.as_str()],
            RedisProjection::Keys => vec!["EXISTS", key.as_str()],
            RedisProjection::Counters => super::counters::command(key).to_vec(),
            RedisProjection::Boolean => vec!["GETRANGE", key.as_str(), "0", "5"],
        };
        decision(channel, target, &permission, true).await?;
        if pin.projection == RedisProjection::Counters {
            // Reject broader read or mutation rights on any selected key.
            // Only ACL decisions are requested here. Never change a counter.
            for action in ["INCR", "DECR", "GETDEL", "MGET"] {
                decision(channel, target, &[action, key], false).await?;
            }
            let child = format!("{key}:taomni-deny-{}", uuid::Uuid::new_v4().simple());
            decision(channel, target, &super::counters::command(&child), false).await?;
        }
        for rule in [
            vec!["SET", key, "denied"],
            vec!["DEL", key],
            vec!["GET", key],
            vec!["UNLINK", key],
        ] {
            decision(channel, target, &rule, false).await?;
        }
    }
    for key in [&outside, &sibling] {
        decision(channel, target, &["GETRANGE", key, "0", "5"], false).await?;
        decision(channel, target, &["EXISTS", key], false).await?;
    }
    for forbidden in [
        vec!["SELECT", "1"],
        vec!["SCAN", "0"],
        vec!["KEYS", "*"],
        vec!["FLUSHDB"],
        vec!["EVAL", "return 0", "0"],
        vec!["ACL", "GETUSER", &target.principal],
    ] {
        decision(channel, target, &forbidden, false).await?;
    }
    super::live(review)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r136_acl_checks_fail_closed_on_wrong_server_repeated_identity_or_an_unrestricted_command() {
        let target: Target = serde_json::from_value(super::super::entry(true)).unwrap();
        let pin = target.redis.as_ref().unwrap();
        let expected = format!(
            "# Server\r\nredis_version:7.0.15\r\nredis_mode:standalone\r\nrun_id:{}\r\n",
            pin.run_id
        );
        identity(expected.as_bytes(), pin).unwrap();
        for bad in [
            expected.replace("standalone", "cluster"),
            expected.replace("7.0.15", "7.0.16"),
            expected.replace(&pin.run_id, &"b".repeat(40)),
            expected.repeat(2),
            "".to_owned(),
        ] {
            assert!(identity(bad.as_bytes(), pin).is_err());
        }
        assert!(denied(Scalar::Ok).is_err());
        assert!(denied(Scalar::Exists(false)).is_err());
        assert!(denied(Scalar::Bulk(zeroize::Zeroizing::new(vec![]))).is_err());
        assert!(
            denied(Scalar::Bulk(zeroize::Zeroizing::new(
                b"Permission denied".to_vec()
            )))
            .is_ok()
        );
    }
}
