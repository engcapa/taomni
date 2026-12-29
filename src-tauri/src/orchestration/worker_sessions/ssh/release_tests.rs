use super::*;
use serde_json::json;

const EXAMPLE: &[u8] = b"version=2.14.7\nchannel=stable\nstatus=ready\n";

fn entry() -> Value {
    let mut row = super::super::tests::entry(true);
    row["classification"] = json!("public");
    row["ssh"]["fileName"] = json!("release.txt");
    row["ssh"]["fileSha256"] = json!(hex::encode(Sha256::digest(EXAMPLE)));
    row["ssh"]["bytes"] = json!(EXAMPLE.len());
    row["ssh"]["publicRelease"] =
        json!({"format":"release-v1","rootModifiedSeconds":1234,"fileModifiedSeconds":1235});
    row
}

fn pin() -> Pin {
    serde_json::from_value(entry()["ssh"].clone()).unwrap()
}

#[test]
fn r641_release_requires_explicit_public_classification_one_file_and_two_fixed_times() {
    let row = entry();
    let target = sessions::catalog::parse(&json!([row]).to_string())
        .unwrap()
        .remove(0);
    assert_eq!(target.scope(), Scope::SftpRelease);
    assert_eq!(target.scope().command(), sessions::REMOTE);
    assert_eq!(target.scope().destination(), "session:sftp-release");
    assert_ne!(
        target.scope().destination(),
        Scope::SftpVerify.destination()
    );
    assert_eq!(target.preview()["classification"], "public");
    for (path, bad) in [
        ("/classification", json!("internal")),
        ("/engine", json!("ssh")),
        ("/environment", json!("production")),
        ("/principal", json!("root")),
        ("/ssh/root", json!("/srv")),
        ("/ssh/fileName", json!("release.TXT")),
        ("/ssh/fileName", json!("other.txt")),
        ("/ssh/fileName", json!("x/release.txt")),
        ("/ssh/publicRelease", Value::Null),
        ("/ssh/publicRelease/format", json!("release-v2")),
        ("/ssh/publicRelease/rootModifiedSeconds", json!(0)),
        ("/ssh/publicRelease/fileModifiedSeconds", json!(-1)),
        ("/ssh/publicRelease/fileModifiedSeconds", json!(u32::MAX)),
        ("/ssh/bytes", json!(39)),
        ("/ssh/bytes", json!(55)),
        ("/ssh/fileSha256", json!("A".repeat(64))),
        ("/ssh/fileSha256", json!("0".repeat(64))),
        ("/ssh/hostKeySha256", json!("weak")),
    ] {
        let mut bad_row = row.clone();
        *bad_row.pointer_mut(path).unwrap() = bad;
        assert!(
            sessions::catalog::parse(&json!([bad_row]).to_string()).is_err(),
            "{path}"
        );
    }
    let mut unknown = row.clone();
    unknown["ssh"]["publicRelease"]["directory"] = json!("other");
    assert!(sessions::catalog::parse(&json!([unknown]).to_string()).is_err());
    let mut duplicate = row.clone();
    duplicate["id"] = json!("other");
    duplicate["ssh"]["fileSha256"] = json!("d".repeat(64));
    assert!(sessions::catalog::parse(&json!([row, duplicate]).to_string()).is_err());
    let mut missing = row;
    missing["ssh"]
        .as_object_mut()
        .unwrap()
        .remove("publicRelease");
    assert!(sessions::catalog::parse(&json!([missing]).to_string()).is_err());
    missing["classification"] = json!("internal");
    missing["ssh"]["publicRelease"] = Value::Null;
    assert!(sessions::catalog::parse(&json!([missing]).to_string()).is_err());
    missing["ssh"]
        .as_object_mut()
        .unwrap()
        .remove("publicRelease");
    let verify = sessions::catalog::parse(&json!([missing]).to_string())
        .unwrap()
        .remove(0);
    assert_eq!(verify.scope(), Scope::SftpVerify);
    assert_ne!(target.digest(), verify.digest());
}

#[test]
fn r641_exact_root_and_file_attributes_are_required_before_and_after_the_read() {
    let pin = pin();
    let root = Metadata {
        uid: Some(0),
        gid: Some(0),
        permissions: Some(0o40555),
        size: Some(4096),
        mtime: Some(1234),
        ..Default::default()
    };
    let entry = Metadata {
        uid: Some(0),
        gid: Some(0),
        permissions: Some(0o100444),
        size: pin.bytes,
        mtime: Some(1235),
        ..Default::default()
    };
    let original = stamp(&root, &entry, &pin).unwrap();
    for mode in [0o40755, 0o40575, 0o120555, 0o100555] {
        assert!(
            stamp(
                &Metadata {
                    permissions: Some(mode),
                    ..root.clone()
                },
                &entry,
                &pin
            )
            .is_err()
        );
    }
    for mode in [0o100644, 0o100464, 0o120444, 0o104444, 0o40444, 0o100555] {
        assert!(
            file(
                &Metadata {
                    permissions: Some(mode),
                    ..entry.clone()
                },
                &pin
            )
            .is_err()
        );
    }
    for changed in [
        Metadata {
            uid: Some(1),
            ..entry.clone()
        },
        Metadata {
            gid: None,
            ..entry.clone()
        },
        Metadata {
            mtime: Some(1236),
            ..entry.clone()
        },
        Metadata {
            size: Some(44),
            ..entry.clone()
        },
    ] {
        assert!(stamp(&root, &changed, &pin).is_err());
    }
    for changed in [
        Metadata {
            uid: None,
            ..root.clone()
        },
        Metadata {
            gid: Some(1),
            ..root.clone()
        },
        Metadata {
            mtime: None,
            ..root.clone()
        },
        Metadata {
            mtime: Some(1235),
            ..root.clone()
        },
    ] {
        assert!(stamp(&changed, &entry, &pin).is_err());
    }
    assert_ne!(
        original,
        stamp(
            &Metadata {
                size: Some(8192),
                ..root
            },
            &entry,
            &pin
        )
        .unwrap()
    );
}

#[tokio::test]
async fn r641_release_needs_exact_digest_eof_and_size_before_projecting_a_typed_result() {
    let pin = pin();
    for i in 0..=EXAMPLE.len() {
        let mut stream = (&EXAMPLE[..i]).chain(&EXAMPLE[i..]);
        let values = consume(&mut stream, &pin).await.unwrap();
        assert_eq!(values.version, [2, 14, 7]);
        assert_eq!(values.channel, "stable");
        assert_eq!(values.status, "ready");
    }
    let mut longer = EXAMPLE.chain(&b"\nignored"[..]);
    assert!(consume(&mut longer, &pin).await.is_err());
    assert!(consume(&mut &EXAMPLE[1..], &pin).await.is_err());
    let mut modified = EXAMPLE.to_vec();
    modified[8] = b'3';
    assert!(consume(&mut modified.as_slice(), &pin).await.is_err());
    let mut equality = pin;
    equality.public_release = None;
    assert!(consume(&mut &EXAMPLE[..], &equality).await.is_err());
}

#[test]
fn r641_release_parser_rejects_free_text_duplicate_lines_and_noncanonical_metadata() {
    for version in ["0.0.0", "1.2.3", "9999.9999.9999"] {
        for channel in ["stable", "beta", "preview"] {
            for status in ["ready", "paused", "retired"] {
                let line = format!("version={version}\nchannel={channel}\nstatus={status}\n");
                assert!((40..=54).contains(&line.len()));
                assert!(parse(line.as_bytes()).is_ok());
            }
        }
    }
    let sample = std::str::from_utf8(EXAMPLE).unwrap();
    for (key, replacement) in [
        ("2.14.7", "2.014.7"),
        ("2.14.7", "2.14.-7"),
        ("2.14.7", "2.14.7.0"),
        ("2.14.7", "2.14.7+firmware"),
        ("2.14.7", "2.14.10000"),
        ("2.14.7", "2.14"),
        ("stable", "test"),
        ("ready", "private"),
        ("ready", "ready\nstatus=ready"),
        ("version=", "password="),
        ("channel=", "version="),
        ("\n", "\r\n"),
        ("\n", "\0\n"),
        ("ready", "ready\u{202e}"),
        ("stable", "stable\nsecret=private"),
    ] {
        assert!(parse(sample.replace(key, replacement).as_bytes()).is_err());
    }
    assert!(parse(sample.trim_end().as_bytes()).is_err());
    assert!(parse(&[0xff]).is_err());
}
