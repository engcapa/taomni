use super::*;
use std::fs;

#[test]
fn r202_projection_excludes_sensitive_sources_before_matching_any_excerpt() {
    let filter = EphemeralSecretFilter::new(1, vec!["synthetic-credential-canary".into()]);
    let raw = "no longer visible ".repeat(300);
    let marked = format!("{raw}match this line\n{raw}password=not-for-release");
    let rows = [
        ("visible", "Match this line"),
        ("named-secret", "match synthetic-credential-canary"),
        ("large", &marked),
        ("vault:synthetic", "match"),
        ("credential", "match\nAuthorization: Bearer example"),
        ("pem", "match\n-----BEGIN EC PRIVATE KEY-----"),
        ("connection", "match https://user:example@host.invalid"),
        (
            "redirect",
            "match\nhttps://localhost/?X-Amz-Signature=untrusted",
        ),
        ("bidi", "match\u{202e}hidden"),
    ];
    let result = matches(&json!({"query":"match"}), &rows, &filter).unwrap();
    assert_eq!(
        result["hits"],
        json!([{"docId":"visible","snippet":"Match this line"}])
    );
    assert_eq!(result["moreResults"], false);
    for query in [
        "synthetic-credential-canary",
        "not-for-release",
        "example",
        "untrusted",
    ] {
        let hidden = matches(&json!({"query":query}), &rows, &filter).unwrap();
        assert_eq!(hidden["hits"], json!([]));
        assert_eq!(hidden["totalBytes"], 2);
    }
}

#[test]
fn r202_unicode_literal_and_total_bytes_respect_both_output_limits() {
    let filter = EphemeralSecretFilter::new(1, vec![]);
    let content = format!("{}Résumé.[]检索{}", "前".repeat(200), "后".repeat(300));
    let docs = [("词条", content.as_str()); 52];
    let result = matches(
        &json!({"query":"résumé.[]检索","maxResults":2}),
        &docs,
        &filter,
    )
    .unwrap();
    assert_eq!(result["hits"].as_array().unwrap().len(), 2);
    assert_eq!(result["moreResults"], true);
    assert_eq!(
        result["totalBytes"],
        serde_json::to_vec(&result["hits"]).unwrap().len()
    );
    let snippet = result["hits"][0]["snippet"].as_str().unwrap();
    assert_eq!(snippet.chars().count(), 240);
    assert!(snippet.contains("Résumé.[]检索"));
    let long_name = "名".repeat(320);
    let many = [(long_name.as_str(), content.as_str()); 51];
    let limited = matches(&json!({"query":"résumé"}), &many, &filter).unwrap();
    assert!(limited["hits"].as_array().unwrap().len() < HIT_LIMIT as usize);
    assert_eq!(limited["moreResults"], true);
    assert!(limited["totalBytes"].as_u64().unwrap() <= OUTPUT_LIMIT as u64);
    let small = matches(&json!({"query":"a"}), &[("id", "a"); 51], &filter).unwrap();
    assert_eq!(small["hits"].as_array().unwrap().len(), 50);
    for bad in [
        json!({"query":""}),
        json!({"query":"x\n"}),
        json!({"query":"x","maxResults":0}),
        json!({"query":"x","maxResults":51}),
        json!({"query":"x","maxResults":2.5}),
    ] {
        assert!(matches(&bad, &docs, &filter).is_err());
    }
}

#[cfg(unix)]
#[test]
fn r202_live_search_omits_linked_replaced_hidden_and_non_text_inputs() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("note.md"), "needle approved").unwrap();
    fs::write(root.join("other.txt"), "needle linked").unwrap();
    fs::hard_link(root.join("other.txt"), root.join("hard")).unwrap();
    symlink(root.join("note.md"), root.join("sym")).unwrap();
    fs::write(root.join("secret.key"), "needle key").unwrap();
    fs::write(root.join(".metadata"), "needle hidden").unwrap();
    fs::write(root.join("bad"), [0xff, 0xfe]).unwrap();
    fs::write(root.join("binary"), "needle\0binary").unwrap();
    fs::write(root.join("source"), "needle\napi_key: unavailable").unwrap();
    let f = EphemeralSecretFilter::new(4, vec![]);
    let input = json!({"query":"needle","corpus":[{"docId":"injected","text":"needle"}]});
    let docs = capture(&root, &input, false, &f).unwrap();
    let hits = matches(&input, &docs.references(), &f).unwrap();
    assert_eq!(
        hits["hits"],
        json!([{"docId":"note.md","snippet":"needle approved"}])
    );
    let rel = Path::new("note.md");
    let file = open(&root, rel).unwrap();
    let baseline = stamp(&file).unwrap();
    assert!(unchanged(&root, rel, &file, &baseline));
    fs::rename(root.join(rel), root.join("moved")).unwrap();
    fs::write(root.join(rel), "needle approved").unwrap();
    assert!(!unchanged(&root, rel, &file, &baseline));
    let mut remaining = 1;
    assert!(read(&root, rel, &mut remaining).is_none());
    symlink(&root, root.join("linked-root")).unwrap();
    assert!(capture(&root.join("linked-root"), &input, false, &f).is_err());
    for source in ["git", "personal", "unknown"] {
        assert!(capture(&root, &json!({"query":"x","source":source}), false, &f).is_err());
    }
}
