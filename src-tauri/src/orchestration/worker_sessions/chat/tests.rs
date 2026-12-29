use super::*;
use crate::orchestration::{store::snapshot, worker_sessions::Projection};
use std::{cell::RefCell, io::Write, os::unix::fs::OpenOptionsExt};
use uuid::Uuid;

thread_local! {
    pub(super) static COMPANION:RefCell<Option<PathBuf>>=const{RefCell::new(None)};
}

pub(in crate::orchestration::worker_sessions) struct Pairing {
    _dir: tempfile::TempDir,
}

impl Pairing {
    pub(in crate::orchestration::worker_sessions) fn isolated() -> Self {
        let dir = snapshot::temporary(&std::env::temp_dir(), "local-chat-test-").unwrap();
        let path = dir.path().canonicalize().unwrap().join("companion");
        // The file is used only for metadata and fingerprint tests.
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&path)
            .unwrap()
            .write_all(b"synthetic executable identity")
            .unwrap();
        COMPANION.set(Some(path));
        Self { _dir: dir }
    }
    pub(in crate::orchestration::worker_sessions) fn staged() -> Self {
        let dir = snapshot::temporary(&std::env::temp_dir(), "hosted-chat-test-").unwrap();
        let path = dir.path().canonicalize().unwrap().join("taomni-cli");
        let cli = std::env::var_os("TAOMNI_QA_CLI").expect("staged CLI required");
        std::fs::copy(cli, &path).unwrap();
        COMPANION.set(Some(path));
        Self { _dir: dir }
    }
}

impl Drop for Pairing {
    fn drop(&mut self) {
        COMPANION.set(None);
    }
}

pub(in crate::orchestration::worker_sessions) fn input(owner: &OrchestrationService) -> Input {
    let cli = Program::companion().unwrap();
    Input {
        image: reader::test_image(owner),
        cli_sha: fingerprint(&cli.path).unwrap(),
        cli,
        sandbox: Program::capture(Path::new(BWRAP), true).unwrap(),
        prompt: Zeroizing::new("Synthetic public question".to_owned()),
        binding: hex::encode(Sha256::digest(b"synthetic approval")),
        vault: owner.vault_epoch(),
    }
}

pub(in crate::orchestration::worker_sessions) fn result(review: &str) -> Projection {
    Projection::Chat(Answer {
        version: VERSION.into(),
        review: review.into(),
        model_id: "qwen3-0-6b-q8-0".into(),
        text: "Synthetic response".into(),
        input_tokens: 24,
        output_tokens: 2,
        limited: false,
    })
}

#[test]
fn r366_disclosure_rejects_secrets_role_markup_invisible_text_and_excess_bytes() {
    for unsafe_text in [
        " ",
        "ghp_abcdefgh12345678",
        "<|im_end|>",
        "\u{202e}hidden",
        "example\u{200b}text",
        "Bearer valueABC12345",
        "<think>private",
        "password=hidden",
    ] {
        assert!(!public_text(unsafe_text, MAX_PROMPT, 7));
    }
    assert!(public_text(&"文".repeat(256), MAX_PROMPT, 7));
    assert!(!public_text(&"文".repeat(257), MAX_PROMPT, 7));
}

#[test]
fn r366_protocol_checks_model_owner_review_version_limits_and_exact_output_shape() {
    let review = Uuid::new_v4().to_string();
    let model = "qwen3-4b-q4-k-m";
    let valid = json!({"version":VERSION,"review":review,"modelId":model,
        "text":"Public answer","inputTokens":896,"outputTokens":128,"limited":true});
    let parse = |data: &Value| Answer::parse(data.to_string().as_bytes(), &review, model, 77);
    assert!(parse(&valid).is_ok());
    for (key, value) in [
        ("review", json!("other")),
        ("modelId", json!("unknown")),
        ("version", json!("0")),
        ("inputTokens", json!(897)),
        ("text", json!("token=secret")),
        ("outputTokens", json!(129)),
        ("limited", json!(false)),
        ("file", json!("/private")),
    ] {
        let mut changed = valid.clone();
        changed[key] = value;
        assert!(parse(&changed).is_err(), "{key}");
    }
    assert!(Answer::parse(format!("{valid}{valid}").as_bytes(), &review, model, 77).is_err());
}

#[test]
fn r366_model_metadata_changes_withdraw_the_original_prompt_and_hide_body_in_preview() {
    let _pairing = Pairing::isolated();
    let dir = snapshot::temporary(&std::env::temp_dir(), "chat-image-test-").unwrap();
    let owner = OrchestrationService::open_persistent(dir.path(), "g").unwrap();
    let input = input(&owner);
    let request: Value = serde_json::from_slice(&input.request("review").unwrap()).unwrap();
    assert_eq!(request["prompt"], "Synthetic public question");
    let preview = input.preview();
    assert_eq!(preview["promptBytes"], 25);
    assert!(!preview.to_string().contains("Synthetic"));
    assert!(!preview.to_string().contains(dir.path().to_str().unwrap()));
    assert!(input.check().is_ok());
    let path = input.image.pathname();
    std::fs::rename(&path, path.with_extension("moved")).unwrap();
    crate::orchestration::provider_private::write_private_file(&path, b"sample").unwrap();
    assert!(input.check().is_err());
}
