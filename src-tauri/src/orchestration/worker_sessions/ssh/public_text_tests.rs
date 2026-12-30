use super::*;
use crate::orchestration::worker_sessions::{catalog, ssh::tests::entry};
use russh_sftp::client::fs::Metadata;
const TEXT: &str = "Heading\nReview this <b>plain text</b> 公开资料\n";

fn text(body: &[u8]) -> Value {
    let mut row = entry(true);
    row["classification"] = json!("public");
    row["ssh"]["fileName"] = json!("public.txt");
    row["ssh"]["bytes"] = json!(body.len());
    row["ssh"]["fileSha256"] = json!(hex::encode(Sha256::digest(body)));
    row["ssh"]["publicText"] = json!({"format":"public-text-v1",
        "rootModifiedSeconds":1251,"fileModifiedSeconds":1252});
    row
}

#[test]
fn r731_only_an_explicit_dedicated_published_text_and_current_timestamps_qualify() {
    let row = text(TEXT.as_bytes());
    let target = catalog::parse(&json!([row]).to_string()).unwrap().remove(0);
    assert_eq!(target.scope(), Scope::SftpPublicText);
    assert_eq!(target.scope().destination(), "session:sftp-public-text");
    assert_eq!(target.scope().action(), "sftp.read_public_text");
    assert_eq!(target.scope().command(), sessions::REMOTE);
    assert_eq!(target.preview()["classification"], "public");
    assert_eq!(target.preview()["ssh"], row["ssh"]);
    for (field, invalid) in [
        ("/classification", json!("internal")),
        ("/environment", json!("production")),
        ("/engine", json!("ssh")),
        ("/ssh/root", json!("/data")),
        ("/ssh/fileName", json!("note.txt")),
        ("/ssh/fileName", json!("Public.txt")),
        ("/ssh/fileName", json!("../public.txt")),
        ("/ssh/bytes", json!(0)),
        ("/ssh/bytes", json!(4097)),
        ("/ssh/fileSha256", json!("0".repeat(64))),
        ("/ssh/publicText", Value::Null),
        ("/ssh/publicText/format", json!("release-v1")),
        ("/ssh/publicText/rootModifiedSeconds", json!(0)),
        ("/ssh/publicText/fileModifiedSeconds", json!(u32::MAX)),
        ("/ssh/publicText/fileModifiedSeconds", json!(-1)),
    ] {
        let mut bad = row.clone();
        *bad.pointer_mut(field).unwrap() = invalid;
        assert!(
            catalog::parse(&json!([bad]).to_string()).is_err(),
            "{field}"
        );
    }
    for extra in ["publicRelease", "expectedRevision", "command", "body"] {
        let mut bad = row.clone();
        bad["ssh"][extra] = if extra == "publicRelease" {
            json!({"format":"release-v1",
            "rootModifiedSeconds":1251,"fileModifiedSeconds":1252})
        } else {
            json!("extra")
        };
        assert!(catalog::parse(&json!([bad]).to_string()).is_err());
    }
    for shared in ["sessionId", "credentialId", "principal"] {
        let mut old = entry(true);
        old["id"] = json!("other");
        old["sessionId"] = json!(Uuid::new_v4().to_string());
        old["credentialId"] = json!(Uuid::new_v4().to_string());
        old["principal"] = json!("other_reader");
        assert!(catalog::parse(&json!([old, row]).to_string()).is_ok());
        old[shared] = row[shared].clone();
        assert!(
            catalog::parse(&json!([old, row]).to_string()).is_err(),
            "{shared}"
        );
    }
}

#[test]
fn r731_text_requires_root_and_handle_owner_read_only_mode_exact_length_and_both_modification_times()
 {
    let pin: Pin = serde_json::from_value(text(TEXT.as_bytes())["ssh"].clone()).unwrap();
    let dir = Metadata {
        uid: Some(0),
        gid: Some(0),
        permissions: Some(0o40555),
        size: Some(123),
        mtime: Some(1251),
        ..Default::default()
    };
    let file = Metadata {
        uid: Some(0),
        gid: Some(0),
        permissions: Some(0o100444),
        size: pin.bytes,
        mtime: Some(1252),
        ..Default::default()
    };
    let first = release::stamp(&dir, &file, &pin).unwrap();
    assert_eq!(
        release::file(&file, &pin).unwrap(),
        (TEXT.len() as u64, 1252)
    );
    for invalid in [
        Metadata {
            uid: Some(4),
            ..file.clone()
        },
        Metadata {
            gid: None,
            ..file.clone()
        },
        Metadata {
            permissions: Some(0o100644),
            ..file.clone()
        },
        Metadata {
            permissions: Some(0o120444),
            ..file.clone()
        },
        Metadata {
            size: Some(1),
            ..file.clone()
        },
        Metadata {
            mtime: Some(1253),
            ..file.clone()
        },
    ] {
        assert!(release::stamp(&dir, &invalid, &pin).is_err());
    }
    for invalid in [
        Metadata {
            uid: None,
            ..dir.clone()
        },
        Metadata {
            gid: Some(1),
            ..dir.clone()
        },
        Metadata {
            permissions: Some(0o40755),
            ..dir.clone()
        },
        Metadata {
            permissions: Some(0o120555),
            ..dir.clone()
        },
        Metadata {
            size: None,
            ..dir.clone()
        },
        Metadata {
            mtime: Some(1253),
            ..dir.clone()
        },
    ] {
        assert!(release::stamp(&invalid, &file, &pin).is_err());
    }
    assert_ne!(
        release::stamp(
            &Metadata {
                size: Some(125),
                ..dir
            },
            &file,
            &pin
        )
        .unwrap(),
        first
    );
}

#[tokio::test]
async fn r731_text_checks_actual_eof_exact_digest_and_blocks_credentials_controls_and_terminal_sequences()
 {
    let pin: Pin = serde_json::from_value(text(TEXT.as_bytes())["ssh"].clone()).unwrap();
    assert_eq!(
        consume(&mut TEXT.as_bytes(), &pin, 1)
            .await
            .unwrap()
            .as_str(),
        TEXT
    );
    for bad in [
        TEXT.as_bytes()[..4].to_vec(),
        format!("{TEXT}x").into_bytes(),
        TEXT.replace("Heading", "Another").into_bytes(),
    ] {
        assert!(consume(&mut bad.as_slice(), &pin, 1).await.is_err());
    }
    for value in [
        "a".repeat(257),
        "a\n".repeat(65),
        " ".into(),
        "\u{001b}]8;;command\u{0007}".into(),
        "\u{009b}text".into(),
        "hidden\u{200b}text".into(),
        "\u{202e}body".into(),
        "A\r\nB".into(),
        "symbol\u{0000}".into(),
        "api_key = example".into(),
        "https://example.invalid".into(),
        "Bearer abcdef123456".into(),
        format!("lease-{}", "1".repeat(32)),
        "private@example.invalid".into(),
    ] {
        let pin = serde_json::from_value(text(value.as_bytes())["ssh"].clone()).unwrap();
        assert!(consume(&mut value.as_bytes(), &pin, 1).await.is_err());
    }
    let mut invalid = &[0xf0u8, 0x9f, 0x8a][..];
    let pin = serde_json::from_value(text(invalid)["ssh"].clone()).unwrap();
    assert!(consume(&mut invalid, &pin, 1).await.is_err());
    let boundary = ("a".repeat(255) + "\n").repeat(16);
    let pin = serde_json::from_value(text(boundary.as_bytes())["ssh"].clone()).unwrap();
    assert_eq!(
        consume(&mut boundary.as_bytes(), &pin, 1)
            .await
            .unwrap()
            .len(),
        4096
    );
}
