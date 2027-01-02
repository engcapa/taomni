//! Fixed ZIP samples and independently calculated BLAKE2b-512 prehashes
//! (domain prefix followed by ZIP). Neither fixture contains a native binary.
//! Bind the actual host platform when signing the Minisign trusted comments.
use super::*;
use crate::plugin::verify::{
    TrustedComment, VerifiedCatalog, VerifiedPackage, package::verify_installed_with, sha256_hex,
    test_support,
};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
use std::io::Write;

const HOSTED: (&str, &str, &str) = (
    "hello-plugin",
    "2a581b0aad4d0dd632da1c81cb2b90aa69bfb6db377ba9f889fd76bca16db2946851991d59261ec0661d81f0c7c2817428975121b6ee1ee078cbbf58c3ce7ae4",
    concat!(
        "UEsDBBQAAAAIAAAAIQA2SrNjqAAAAOkAAAAKAAAAU0hBMjU2U1VNUw2OUW4DMQhE//cUPkECNsbmOGBAbdXuSk0i5f",
        "ix5m/0NPPSEWs1SGPASZOHm626g200HB2qoLVgFmYT0Mpjl1RbimCDUvL/Op9x+v379Hjffh5H81i2tM1YGyNyVoip",
        "UGNaTrKQlZL7qaey1gE8aCss7LrxnqV8XY/nAaRtdbDoSKOji3feo2o4hReQBwRMSCXWUbficCFSmdPQctRS/i5//c",
        "ZWus7jA1BLAwQUAAAACAAAACEAMNuU+RwAAAAaAAAAEQAAAGZyb250ZW5kL2luZGV4LmpzS60oyC8qUUhJTUsszSlR",
        "0NBUsLVTyCvNybEGAFBLAwQUAAAACAAAACEACfQvmREAAAARAAAABAAAAGhvc3QrzkzPS01RKEktLlFIqgRSAFBLAw",
        "QUAAAACAAAACEAKye2BxMBAADlAQAACwAAAG1vZHVsZS5qc29uXZBBa4QwEIX/S87qrlCW4q1QSqGXHkovZSmjjmu6",
        "SSYk0VWW/e+d2FhhT+Z975nMvKuQrahEANJG5lYNJ2nyHpWiJEQmPB84c0cNaGT6GinLEZ2XZJjsi7LYM2nI4ZOVn/",
        "9GyfAsTXyvIaWgJgchWvxEgDB4NqyjUcY8KMZWQejIaXa+hJJmmPLp8fB9eGDvTwK4pl/0hW+mi98CK9giLTiGWyLp",
        "NXDMBJrgZlFdRefIBFxmXY87vg+n4sfHwRwF4iVEVWaiJx9iP/Fzy7jLOs57jA1oDaZNyqLT0sfdEmghwLN0ceulVL",
        "+7q7iG5jzYdwh9+kPhCZr5A2qFiYwwqPAiJ2zfcE7MG7C+pzhTJxWK2y9QSwECFAMUAAAACAAAACEANkqzY6gAAADp",
        "AAAACgAAAAAAAAAAAAAA7YEAAAAAU0hBMjU2U1VNU1BLAQIUAxQAAAAIAAAAIQAw25T5HAAAABoAAAARAAAAAAAAAA",
        "AAAADtgdAAAABmcm9udGVuZC9pbmRleC5qc1BLAQIUAxQAAAAIAAAAIQAJ9C+ZEQAAABEAAAAEAAAAAAAAAAAAAADt",
        "gRsBAABob3N0UEsBAhQDFAAAAAgAAAAhACsntgcTAQAA5QEAAAsAAAAAAAAAAAAAAO2BTgEAAG1vZHVsZS5qc29uUE",
        "sFBgAAAAAEAAQA4gAAAIoCAAAAAA==",
    ),
);

const FRONTEND: (&str, &str, &str) = (
    "hello-document",
    "4a11901fba5fc74a50501daa5e584abe98a9f36ebbe1513e0eded97edac12ab7cd7786cbbe580db8c5217a935f73f13c1f7b20ac5393a9118e6783ad1bc4a684",
    concat!(
        "UEsDBBQAAAAIAAAAIQB6VlGvfAAAAKIAAAAKAAAAU0hBMjU2U1VNUw3MSw5CIQxA0flbBSvQfqC0y6EUEo3yEj+Jy5",
        "fc2RncGYhEDtMFULNKDfdOO+TKWAuQofMQMRE3aCR1YyaeZsiQ0nyd6zNWXG8rxu9yfx8YzCoALSMaqDC1SgYlA7lg",
        "NOqh4kVRqw0irpGtdBzcS7EukdLzjO9j7Ne5jj9QSwMEFAAAAAgAAAAhADDblPkcAAAAGgAAABEAAABmcm9udGVuZC",
        "9pbmRleC5qc0utKMgvKlFISU1LLM0pUdDQVLC1U8grzcmxBgBQSwMEFAAAAAgAAAAhAJuZhyIQAQAA3QEAAAsAAABt",
        "b2R1bGUuanNvbmWQzWrDMBCE30Vn20mghOJboZRCLz2UXkooa3kTq5G0Qj+OTci7d+Xa9SE3zTcjaWevQrWiFhHIWF",
        "U6nU7Klh1qTWVLMhm0URQiMOfUHbdgkPlr5ix79EGRZbKtdtWWiSSPT059/hs7hmdl85+StIaGPMRs8ScRYgpsOE+9",
        "ynnQjJ2GeCRv2PkSWtk0lMPj/nv/wN6fBPCym/SFX6ZLWAMLWCMteIZrYtZL4FAIruZHUV/F0ZONOM26HDf8Hg7VT8",
        "iDeYrEJUS9uxW8wSZPeMidjQHbzsqhNyrkNjNoIcKz8rnntO2wuVtrA/Kc3DvEbr6j8QRy/IBG40x6SDq+qAHbNxxn",
        "Fiy40FHM8yqN4vYLUEsBAhQDFAAAAAgAAAAhAHpWUa98AAAAogAAAAoAAAAAAAAAAAAAAO2BAAAAAFNIQTI1NlNVTV",
        "NQSwECFAMUAAAACAAAACEAMNuU+RwAAAAaAAAAEQAAAAAAAAAAAAAA7YGkAAAAZnJvbnRlbmQvaW5kZXguanNQSwEC",
        "FAMUAAAACAAAACEAm5mHIhABAADdAQAACwAAAAAAAAAAAAAA7YHvAAAAbW9kdWxlLmpzb25QSwUGAAAAAAMAAwCwAA",
        "AAKAIAAAAA",
    ),
);

fn input(slug: &str, sha: &str) -> Value {
    // Use the same public-key bytes as the ordinary unit-test verifier.
    // A domain mismatch must fail even when key material is identical.
    let signing = SigningKey::from_bytes(&[91; 32]);
    let mut raw = b"Ed".to_vec();
    raw.extend_from_slice(&[7; 8]);
    raw.extend_from_slice(signing.verifying_key().as_bytes());
    let public = format!("{LABEL}\n{}\n", STANDARD.encode(raw));
    json!({"slug":slug,"version":"0.1.0","platform":host_platform(),
           "sha256":sha,"publicKey":STANDARD.encode(public)})
}

fn sign(prehash: &str, comment: &str) -> String {
    let signing = SigningKey::from_bytes(&[91; 32]);
    let signature = signing.sign(&hex::decode(prehash).unwrap()).to_bytes();
    let mut packet = b"ED".to_vec();
    packet.extend_from_slice(&[7; 8]);
    packet.extend_from_slice(&signature);
    let mut global = signature.to_vec();
    global.extend_from_slice(comment.as_bytes());
    format!(
        "{LABEL}\n{}\ntrusted comment: {comment}\n{}\n",
        STANDARD.encode(packet),
        STANDARD.encode(signing.sign(&global).to_bytes())
    )
}

#[test]
fn exact_finite_local_pins_exclude_the_browser_other_builds_and_ambiguous_matches() {
    let a = input("hello-plugin", &"a".repeat(64));
    let b = input("hello-document", &"b".repeat(64));
    assert_eq!(pins(&json!([a, b]).to_string()).unwrap().len(), 2);
    for invalid in [
        json!([]),
        json!([[
            a["slug"],
            a["version"],
            a["platform"],
            a["sha256"],
            a["publicKey"]
        ]]),
        json!([a, a]),
        json!([a, input("other", &"a".repeat(64))]),
        json!([a, input("hello-plugin", &"c".repeat(64))]),
        json!({"pins":[a]}),
    ] {
        assert!(pins(&invalid.to_string()).is_err());
    }
    for (key, value) in [
        ("slug", "tao-browser"),
        ("slug", "../wrong"),
        ("version", "00.1.0"),
        ("platform", "other"),
        ("sha256", &"A".repeat(64)),
        ("sha256", "ab"),
        ("publicKey", "invalid"),
        ("unused", "extra"),
    ] {
        let mut bad = a.clone();
        bad[key] = value.into();
        assert!(pins(&json!([bad]).to_string()).is_err(), "{key}");
    }
    let raw = json!([a]).to_string();
    assert!(pins(&raw.replace("publicKey", "public_key")).is_err());
    let bytes = STANDARD.decode(a["publicKey"].as_str().unwrap()).unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    for wrong in [text.replace(LABEL, "other"), format!("{text}extra\n")] {
        assert!(public_key(&STANDARD.encode(wrong)).is_err());
    }
    assert!(pins(&raw.replace("\"slug\":", "\"slug\":\"hello-plugin\",\"slug\":")).is_err());
    assert!(select(None, true, false, "").unwrap().is_none());
    assert!(select(Some(&raw), false, false, "").unwrap().is_none());
    assert!(select(Some(&raw), true, true, "").is_err());
}

#[test]
fn local_packages_do_not_authorize_release_catalogue_other_keys_or_unscoped_files() {
    let (slug, prehash, zip) = HOSTED;
    let bytes = STANDARD.decode(zip).unwrap();
    let sha = sha256_hex(&bytes);
    let raw = json!([input(slug, &sha)]).to_string();
    let comment = pins(&raw).unwrap().remove(0).comment();
    let signature = sign(prehash, &comment);
    let verifier = select(Some(&raw), true, false, &signature)
        .unwrap()
        .unwrap();
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(&bytes).unwrap();
    let prepare = |key: &SignatureVerifier, detached: &str| {
        VerifiedPackage::prepare(file.path(), detached, host_platform(), key, None)
    };
    // A valid ED prehash of just the archive, with the correct QA key,
    // comment and digest, still lacks the binary local-signature domain.
    let no_domain = sign(
        "4f7ecc2079c62607a4c1ee7acd5eea94bf050e36e74933b8fc97a4e696896bc7780056a631af347f86eb0ba9c022c6877ae605602adbb3429bf58fa96f6b0542",
        &comment,
    );
    assert!(prepare(&verifier, &no_domain).is_err());
    let catalogue = test_support::sign(b"catalogue", "catalogue");
    assert!(
        test_support::verifier()
            .verify_bytes(b"catalogue", &catalogue)
            .is_ok()
    );
    assert!(verifier.verify_bytes(b"catalogue", &catalogue).is_err());
    assert!(prepare(&test_support::verifier(), &signature).is_err());
    assert!(prepare(&SignatureVerifier::release_key().unwrap(), &signature).is_err());
    let unscoped = test_support::sign(&bytes, comment.strip_prefix("scope=local-qa ").unwrap());
    assert!(prepare(&test_support::verifier(), &unscoped).is_ok());
    assert!(
        select(Some(&raw), true, false, &unscoped)
            .unwrap()
            .is_none()
    );
    assert!(prepare(&verifier, &unscoped).is_err());
    let legacy =
        test_support::sign(&bytes, &comment).replace("untrusted comment: unit fixture", LABEL);
    assert!(prepare(&verifier, &legacy).is_err());
    assert!(prepare(&test_support::verifier(), &legacy).is_err());
    for other in [
        signature.replace(slug, "another"),
        signature.replace(&sha, &"e".repeat(64)),
        signature.replace("0.1.0", "0.1.1"),
        signature.replace(host_platform(), "wrong"),
        signature.replace("coreApiVersion=1", "coreApiVersion=2"),
    ] {
        assert!(select(Some(&raw), true, false, &other).is_err());
        assert!(prepare(&verifier, &other).is_err());
    }
    // Even a newly signed, matching pin cannot rename the manifest or
    // overrule the SHA-256 of the actual archive snapshot.
    for wrong in [input(slug, &"d".repeat(64)), input("other", &sha)] {
        let set = json!([wrong]).to_string();
        let detached = sign(prehash, &pins(&set).unwrap().remove(0).comment());
        let key = select(Some(&set), true, false, &detached).unwrap().unwrap();
        assert!(prepare(&key, &detached).is_err());
    }
    let expected = TrustedComment {
        id: "taomni-plugin-hello-plugin",
        version: "0.1.0",
        platform: host_platform(),
        core_api_version: "1",
        sha256: &sha,
    };
    assert!(
        VerifiedPackage::prepare(
            file.path(),
            &signature,
            host_platform(),
            &verifier,
            Some((&expected, bytes.len() as u64))
        )
        .is_err()
    );
    let cache = tempfile::tempdir().unwrap();
    assert!(VerifiedCatalog::verify_with(&bytes, &signature, cache.path(), verifier).is_err());
    assert!(!cache.path().join("catalog-sequence.json").exists());
}

#[test]
fn offline_and_installed_proof_recheck_exact_host_and_frontend_trees_under_qa_only() {
    for (slug, prehash, zip) in [HOSTED, FRONTEND] {
        let raw = STANDARD.decode(zip).unwrap();
        let entry = input(slug, &sha256_hex(&raw));
        let pins_json = json!([entry]).to_string();
        let comment = pins(&pins_json).unwrap().remove(0).comment();
        let signature = sign(prehash, &comment);
        let query = |sig| select(Some(&pins_json), true, false, sig).unwrap().unwrap();
        let key = query(&signature);
        let profile = tempfile::tempdir().unwrap();
        let path = profile
            .path()
            .join(crate::QA_APP_ID)
            .join("plugins")
            .join(slug)
            .join("versions/0.1.0");
        let archive = profile.path().join("example.taomni-plugin");
        fs::write(&archive, &raw).unwrap();
        let package =
            VerifiedPackage::prepare(&archive, &signature, host_platform(), &key, None).unwrap();
        let manifest = package.manifest();
        assert_eq!(manifest.slug, slug);
        assert_eq!(manifest.entry.host.is_some(), slug == "hello-plugin");
        fs::create_dir_all(path.join("frontend")).unwrap();
        for file in package.checksums.keys() {
            fs::copy(package.directory().join(file), path.join(file)).unwrap();
        }
        package.persist_proof(&path).unwrap();
        let verify = |dir: &Path| verify_installed_with(dir, host_platform(), &key);
        assert_eq!(verify(&path).unwrap(), *manifest);
        assert!(verify_installed_with(&path, host_platform(), &test_support::verifier()).is_err());
        for other in [
            profile
                .path()
                .join("com.taomni.app/plugins")
                .join(slug)
                .join("versions/0.1.0"),
            profile
                .path()
                .join("com.taomni.app.qa/plugins/other/versions/0.1.0"),
            path.with_file_name("0.1.1"),
        ] {
            fs::create_dir_all(other.parent().unwrap()).unwrap();
            fs::rename(&path, &other).unwrap();
            assert!(verify(&other).is_err());
            fs::rename(other, &path).unwrap();
        }
        let entry = path.join(
            manifest
                .entry
                .host
                .as_deref()
                .unwrap_or("frontend/index.js"),
        );
        let original = fs::read(&entry).unwrap();
        fs::write(&entry, b"changed").unwrap();
        assert!(verify(&path).is_err());
        fs::write(entry, original).unwrap();
        assert!(verify(&path).is_ok());
        let mut altered = raw;
        altered[7] ^= 1;
        fs::write(path.join(".taomni-trust/package.taomni-plugin"), altered).unwrap();
        assert!(verify(&path).is_err());
    }
}
