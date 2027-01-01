use super::*;
use crate::orchestration::worker_sessions::Engine;
use russh_sftp::client::fs::Metadata;
use serde_json::{Value, json};

pub(in crate::orchestration::worker_sessions) fn entry(sftp: bool) -> Value {
    let mut pin = json!({"hostKeySha256":"SHA256:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE"});
    if sftp {
        pin["root"] = json!("/");
        pin["fileName"] = json!("release.bin");
        pin["fileSha256"] = json!("b".repeat(64));
        pin["bytes"] = json!(32);
    } else {
        pin["root"] = json!("/srv/taomni/example");
        pin["expectedRevision"] = json!("a".repeat(40));
    }
    let mut row = json!({"id":"release","sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
        "credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786","ssh":pin,
        "host":"localhost","port":22,"principal":"release_reader","environment":"test","classification":"internal"});
    row["engine"] = if sftp { json!("sftp") } else { json!("ssh") };
    row
}

#[test]
fn r178_catalog_limits_the_worktree_command_file_and_host_key_before_authentication() {
    for sftp in [false, true] {
        let raw = entry(sftp);
        let target = catalog::parse(&json!([raw]).to_string()).unwrap().remove(0);
        assert!(target.engine.remote());
        assert_eq!(target.scope().command(), super::super::REMOTE);
        let pin = target.ssh.as_ref().unwrap();
        assert_eq!(pin.valid(Engine::Sftp), sftp);
        assert_eq!(pin.valid(Engine::Ssh), !sftp);
        let cmd = revision::command(pin);
        if sftp {
            assert!(cmd.is_err());
        } else {
            let cmd = cmd.unwrap();
            assert!(cmd.contains("rev-parse --verify --end-of-options 'HEAD^{commit}'"));
            assert!(cmd.contains("GIT_NO_LAZY_FETCH=1"));
            assert!(!cmd.contains("release_reader"));
        }
        for (key, bad) in [
            (
                "hostKeySha256",
                json!("SHA256:".to_owned() + &"A".repeat(43)),
            ),
            ("hostKeySha256", json!("MD5:example")),
            ("root", json!("/srv/taomni/../foreign")),
            ("root", json!("/srv/taomni/abc;id")),
            ("root", json!("/srv/taomni/user's work")),
            ("root", json!("/etc")),
            ("fileName", json!("../../id")),
            ("fileName", json!(".private")),
            ("fileSha256", json!("a".repeat(40))),
            ("bytes", json!(8 * 1024 * 1024 + 1)),
            ("expectedRevision", json!("HEAD")),
            ("command", json!("alternate")),
        ] {
            let mut other = raw.clone();
            other["ssh"][key] = bad;
            assert!(
                catalog::parse(&json!([other]).to_string()).is_err(),
                "{key}"
            );
        }
        for (key, bad) in [
            ("principal", "root"),
            ("engine", "redis"),
            ("classification", "personal"),
            ("environment", "production"),
            ("database", "other"),
        ] {
            let mut other = raw.clone();
            other[key] = json!(bad);
            assert!(
                catalog::parse(&json!([other]).to_string()).is_err(),
                "{key}"
            );
        }
    }
}

fn text(s: &str) -> ChannelMsg {
    ChannelMsg::Data {
        data: s.as_bytes().to_vec().into(),
    }
}

#[test]
fn r178_revision_requires_one_oid_a_verified_exit_and_a_complete_channel() {
    let id = "a".repeat(40);
    let input = format!("{id}\n");
    for split in 0..=input.len() {
        let mut state = revision::Reply::default();
        for msg in [
            text(&input[..split]),
            text(&input[split..]),
            ChannelMsg::Eof,
            ChannelMsg::ExitStatus { exit_status: 0 },
        ] {
            assert!(!state.push(msg).unwrap());
        }
        assert!(state.push(ChannelMsg::Close).unwrap());
        assert!(state.matches(&id).unwrap());
    }
    for invalid in [
        "a".repeat(40),
        format!("{id}\n\n"),
        "z".repeat(40) + "\n",
        "0".repeat(40) + "\n",
        "ok 0\n".into(),
    ] {
        let mut state = revision::Reply::default();
        state.push(text(&invalid)).unwrap();
        state
            .push(ChannelMsg::ExitStatus { exit_status: 0 })
            .unwrap();
        state.push(ChannelMsg::Eof).unwrap();
        assert!(state.matches(&id).is_err());
    }
    let mut partial = revision::Reply::default();
    assert!(partial.push(text(&"a".repeat(66))).is_err());
    partial.push(text(&input)).unwrap();
    assert!(partial.push(ChannelMsg::Close).is_err());
    partial.push(ChannelMsg::Eof).unwrap();
    assert!(partial.push(text("0")).is_err());
    partial
        .push(ChannelMsg::ExitStatus { exit_status: 1 })
        .unwrap();
    assert!(
        partial
            .push(ChannelMsg::ExitStatus { exit_status: 0 })
            .is_err()
    );
    assert!(partial.matches(&id).is_err());
}

#[tokio::test]
async fn r178_sftp_rejects_links_writable_objects_short_reads_and_bytes_past_the_bound() {
    use sha2::{Digest, Sha256};
    let file = Metadata {
        uid: Some(0),
        gid: Some(0),
        permissions: Some(0o100444),
        mtime: Some(1),
        size: Some(32),
        ..Default::default()
    };
    assert!(sftp::stamp(&file).is_ok());
    for other in [
        Metadata {
            uid: Some(1),
            ..file.clone()
        },
        Metadata {
            mtime: None,
            ..file.clone()
        },
        Metadata {
            permissions: Some(0o120444),
            ..file.clone()
        },
        Metadata {
            permissions: Some(0o100664),
            ..file.clone()
        },
        Metadata {
            permissions: Some(0o40444),
            ..file.clone()
        },
        Metadata {
            size: None,
            ..file.clone()
        },
    ] {
        assert!(sftp::stamp(&other).is_err());
    }
    let content = vec![5u8; 66123];
    let len = content.len() as u64;
    let digest = hex::encode(Sha256::digest(&content));
    assert!(sftp::verify(&mut &content[..], len, &digest).await.unwrap());
    assert!(
        !sftp::verify(&mut &content[..], len, &"b".repeat(64))
            .await
            .unwrap()
    );
    for wrong in [0, len - 1, len + 1, 9 * 1024 * 1024] {
        assert!(
            sftp::verify(&mut &content[..], wrong, &digest)
                .await
                .is_err()
        );
    }
}

pub(in crate::orchestration::worker_sessions) async fn present_other_key(review: &Arc<Review>) {
    use russh::client::Handler;
    let key = russh::keys::ssh_key::PublicKey::from_openssh(
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFhmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZmZm",
    )
    .unwrap();
    let mut handler = Host {
        expected: review
            .remote()
            .unwrap()
            .source
            .target
            .ssh
            .as_ref()
            .unwrap()
            .host_key_sha256
            .clone(),
        checked: Arc::new(AtomicBool::new(true)),
        review: review.clone(),
    };
    assert!(!handler.check_server_key(&key.into()).await.unwrap());
    assert!(!handler.checked.load(Ordering::Acquire));
}

#[cfg(target_os = "linux")]
#[test]
fn r1541_only_the_tree_grant_can_issue_the_fixed_tree_comparison() {
    for width in [40, 64] {
        let mut raw = entry(false);
        let commit: Pin = serde_json::from_value(raw["ssh"].clone()).unwrap();
        assert!(revision::git_command(&commit, Scope::SshTree).is_err());
        raw["ssh"]
            .as_object_mut()
            .unwrap()
            .remove("expectedRevision");
        let id = "d".repeat(width);
        raw["ssh"]["expectedTree"] = json!(id);
        let target = catalog::parse(&json!([raw]).to_string()).unwrap().remove(0);
        let pin = target.ssh.as_ref().unwrap();
        assert_eq!(target.scope(), Scope::SshTree);
        assert_eq!(target.scope().command(), super::super::REMOTE);
        assert_eq!(target.scope().destination(), "session:ssh-tree");
        assert_eq!(target.scope().policy(), "worker.session.ssh.tree.v1");
        assert!(revision::command(pin).is_err());
        let cmd = revision::git_command(pin, Scope::SshTree).unwrap();
        assert_eq!(
            cmd,
            revision::command(&commit)
                .unwrap()
                .replace("HEAD^{commit}", "HEAD^{tree}")
        );
        assert!(!cmd.contains(&id));
        for (key, value) in [
            ("expectedTree", json!("0".repeat(width))),
            ("expectedTree", json!("A".repeat(width))),
            ("expectedTree", json!("d".repeat(width - 1))),
            ("expectedTree", Value::Null),
            ("expectedRevision", json!(id)),
            ("expectedRevision", Value::Null),
            ("bytes", json!(1)),
            ("fileName", json!("text")),
            ("root", json!("/srv/taomni/../example")),
            ("root", json!("/srv/taomni/foo bar")),
            ("command", json!("status")),
            (
                "authenticator",
                json!({"scheme":"totp-v1","accountId":uuid::Uuid::new_v4().to_string()}),
            ),
        ] {
            let mut altered = raw.clone();
            altered["ssh"][key] = value;
            assert!(
                catalog::parse(&json!([altered]).to_string()).is_err(),
                "{key}"
            );
        }
        let mut other = entry(false);
        other["id"] = json!("other");
        other["sessionId"] = json!(uuid::Uuid::new_v4().to_string());
        other["credentialId"] = json!(uuid::Uuid::new_v4().to_string());
        assert!(catalog::parse(&json!([raw, other]).to_string()).is_err());
        other["principal"] = json!("other_reader");
        assert!(catalog::parse(&json!([raw, other]).to_string()).is_ok());
        for key in ["sessionId", "credentialId"] {
            let mut reused = other.clone();
            reused[key] = raw[key].clone();
            assert!(
                catalog::parse(&json!([raw, reused]).to_string()).is_err(),
                "{key}"
            );
        }
    }
}

#[test]
fn r1542_tree_equality_requires_a_single_canonical_oid_and_verified_exit() {
    for width in [40, 64] {
        let id = "d".repeat(width);
        let different = "c".repeat(width);
        for (line, status, want) in [
            (format!("{id}\n"), 0, Some(true)),
            (format!("{different}\n"), 0, Some(false)),
            (format!("{id}\n"), 1, None),
            (format!("{id}\r\n"), 0, None),
            (format!("{id}\n\n"), 0, None),
            (format!("{}\n", "a".repeat(104 - width)), 0, None),
            (format!("{}\n", "0".repeat(width)), 0, None),
            (format!("{}\n", "F".repeat(width)), 0, None),
            (id.clone(), 0, None),
        ] {
            let mut state = revision::Reply::default();
            let actual = (|| {
                state.push(text(&line[..13]))?;
                state.push(text(&line[13..]))?;
                state.push(ChannelMsg::Eof)?;
                state.push(ChannelMsg::ExitStatus {
                    exit_status: status,
                })?;
                assert!(state.push(ChannelMsg::Close)?);
                state.matches(&id)
            })();
            assert_eq!(actual.ok(), want);
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn r2066_subtree_is_a_bounded_literal_operator_path_only_for_the_tree_grant() {
    let mut raw = entry(false);
    let path = "docs/guide-v2.1";
    raw["ssh"]["treeDirectory"] = json!(path);
    assert!(catalog::parse(&json!([raw]).to_string()).is_err());
    raw["ssh"]
        .as_object_mut()
        .unwrap()
        .remove("expectedRevision");
    raw["ssh"]["expectedTree"] = json!("d".repeat(40));
    let target = catalog::parse(&json!([raw]).to_string()).unwrap().remove(0);
    let pin = target.ssh.as_ref().unwrap();
    assert!(revision::command(pin).is_err());
    let command = revision::git_command(pin, Scope::SshTree).unwrap();
    assert!(command.ends_with(
        "--literal-pathspecs ls-tree -d --full-tree -z 'HEAD^{tree}' -- 'docs/guide-v2.1'"
    ));
    assert!(command.contains("GIT_NO_LAZY_FETCH=1"));
    assert!(!command.contains(&"d".repeat(40)));
    for bad in [
        Value::Null,
        json!(7),
        json!(""),
        json!("/tmp"),
        json!("docs/"),
        json!("docs//a"),
        json!("docs/../next"),
        json!("x/.git"),
        json!("a:b"),
        json!("a'"),
        json!("*.txt"),
        json!("a/--help"),
        json!("x\n"),
        json!("a/b/c/d/e/f/g/h/i"),
        json!("a".repeat(97)),
        json!(vec!["s".repeat(85); 3].join("/")),
    ] {
        let mut invalid = raw.clone();
        invalid["ssh"]["treeDirectory"] = bad;
        assert!(catalog::parse(&json!([invalid]).to_string()).is_err());
    }
    let mut other = raw;
    other["ssh"]["treeDirectory"] = json!("docs/guide-v2.2");
    let changed = catalog::parse(&json!([other]).to_string())
        .unwrap()
        .remove(0);
    assert_ne!(target.digest(), changed.digest());
}

#[cfg(target_os = "linux")]
#[test]
fn r2067_subtree_requires_one_exact_tree_record_eof_and_a_verified_zero_exit() {
    for width in [40, 64] {
        let id = "b".repeat(width);
        let path = "docs/manual";
        let mut raw = entry(false);
        raw["ssh"]
            .as_object_mut()
            .unwrap()
            .remove("expectedRevision");
        raw["ssh"]["expectedTree"] = json!(id);
        raw["ssh"]["treeDirectory"] = json!(path);
        let pin: Pin = serde_json::from_value(raw["ssh"].clone()).unwrap();
        let line = format!("040000 tree {id}\t{path}\0");
        for (data, status, want) in [
            (line.clone(), 0, Some(true)),
            (line.replace(&id, &"c".repeat(width)), 0, Some(false)),
            (line.replace(&id, &"a".repeat(104 - width)), 0, None),
            (line.replace(path, "docs/Manual"), 0, None),
            (line.replace("040000 tree", "100644 blob"), 0, None),
            (line.replace("040000 tree", "160000 commit"), 0, None),
            (line.replace("040000 tree", "120000 blob"), 0, None),
            (line.replace('\0', "\n"), 0, None),
            (format!("{line}{line}"), 0, None),
            (format!("{id}\n"), 0, None),
            (line.clone(), 1, None),
        ] {
            let mut reply = revision::Reply::for_pin(&pin);
            let answer = (|| {
                reply.push(text(&data[..7]))?;
                reply.push(text(&data[7..]))?;
                reply.push(ChannelMsg::ExitStatus {
                    exit_status: status,
                })?;
                reply.push(ChannelMsg::Eof)?;
                assert!(reply.push(ChannelMsg::Close)?);
                reply.matches(&id)
            })();
            assert_eq!(answer.ok(), want);
        }
        let mut empty = revision::Reply::for_pin(&pin);
        empty.push(ChannelMsg::Eof).unwrap();
        empty
            .push(ChannelMsg::ExitStatus { exit_status: 0 })
            .unwrap();
        assert!(empty.matches(&id).is_err());
    }
}
