//! Internal Linux companion protocol. Only the sandbox's one fixed file
//! and one bounded stdin frame are accepted. No local server or tools.
use llama_cpp_2::{
    context::params::LlamaContextParams,
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{AddBos, LlamaModel, params::LlamaModelParams},
    sampling::LlamaSampler,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, Write},
    num::NonZeroU32,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    process::ExitCode,
};

const MODEL: &str = "/inference/weights.gguf";
const CATALOG: &str = include_str!("../../../src/orchestration/model_artifacts/catalog.json");
const CONTEXT: u32 = 1024;
const OUTPUT: u32 = 128;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Input {
    version: String,
    review: String,
    model_id: String,
    prompt: String,
}

#[derive(Deserialize)]
struct Pin {
    id: String,
    bytes: u64,
    sha256: String,
}

fn pin(input: &Input) -> Option<Pin> {
    if input.version != env!("CARGO_PKG_VERSION")
        || !uuid::Uuid::parse_str(&input.review)
            .is_ok_and(|v| !v.is_nil() && v.to_string() == input.review)
        || input.prompt.len() > 768
        || !plain(&input.prompt)
    {
        return None;
    }
    serde_json::from_str::<Vec<Pin>>(CATALOG)
        .ok()?
        .into_iter()
        .find(|p| {
            p.id == input.model_id
                && p.bytes > 0
                && p.bytes <= 3 * 1024 * 1024 * 1024
                && p.sha256.len() == 64
                && p.sha256.bytes().all(|c| c.is_ascii_hexdigit())
                && p.sha256.bytes().any(|c| c != b'0')
        })
}

fn plain(s: &str) -> bool {
    !s.trim().is_empty()
        && !s.contains("<|")
        && !s.contains("|>")
        && !s.to_ascii_lowercase().contains("<think")
        && !s.to_ascii_lowercase().contains("</think")
        && !s.chars().any(|c| {
            c.is_control() && !matches!(c, '\n' | '\t')
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{fffd}')
        })
}

fn copy_verified(mut source: impl Read, mut output: impl Write, pin: &Pin) -> Option<()> {
    let mut count = 0u64;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let n = source.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        count = count.checked_add(n as u64).filter(|n| *n <= pin.bytes)?;
        output.write_all(&buffer[..n]).ok()?;
        digest.update(&buffer[..n]);
    }
    if count != pin.bytes || hex::encode(digest.finalize()) != pin.sha256 {
        return None;
    }
    Some(())
}

// Take an immutable copy before parsing the GGUF. No disk pathname is
// opened again after verification, including for mmap or deferred reads.
fn sealed_image(source: impl Read, pin: &Pin) -> Option<File> {
    // SAFETY: constant terminated name, no borrowed descriptor is adopted.
    let fd = unsafe {
        libc::memfd_create(
            c"agent-gguf".as_ptr(),
            libc::MFD_ALLOW_SEALING | libc::MFD_CLOEXEC,
        )
    };
    if fd <= 2 {
        if fd >= 0 {
            unsafe {
                libc::close(fd);
            }
        }
        return None;
    }
    // SAFETY: the descriptor has just been created and is exclusively owned.
    let mut sealed = unsafe { File::from_raw_fd(fd) };
    copy_verified(source, &mut sealed, pin)?;
    let seals = libc::F_SEAL_SEAL | libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_WRITE;
    // SAFETY: only the live file's integer descriptor and seal flags are used.
    if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, seals) } < 0 {
        return None;
    }
    sealed.rewind().ok()?;
    Some(sealed)
}

fn prompt(user: &str) -> String {
    // The pinned Qwen3 models use ChatML. Supply only one user turn and
    // explicitly close the thinking block before generating the answer.
    format!("<|im_start|>user\n{user}<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n")
}

fn decode(frame: &Input, model_file: &File) -> Option<Value> {
    let mut backend = LlamaBackend::init().ok()?;
    backend.void_logs();
    let params = LlamaModelParams::default()
        .with_n_gpu_layers(0)
        .with_use_mmap(true);
    let path = format!("/proc/self/fd/{}", model_file.as_raw_fd());
    let model = LlamaModel::load_from_file(&backend, path, &params).ok()?;
    let tokens = model
        .str_to_token(&prompt(&frame.prompt), AddBos::Never)
        .ok()?;
    let count = u32::try_from(tokens.len()).ok()?;
    if !(1..=CONTEXT - OUTPUT).contains(&count) || model.n_ctx_train() < CONTEXT {
        return None;
    }
    let settings = LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(CONTEXT))
        .with_n_threads(2)
        .with_n_threads_batch(2)
        .with_n_batch(CONTEXT);
    let mut context = model.new_context(&backend, settings).ok()?;
    let mut batch = LlamaBatch::new(CONTEXT as usize, 1);
    batch.add_sequence(&tokens, 0, false).ok()?;
    context.decode(&mut batch).ok()?;
    let mut sampler = LlamaSampler::greedy();
    let mut decoder = encoding_rs::UTF_8.new_decoder_without_bom_handling();
    let mut text = String::new();
    let mut generated = 0u32;
    while generated < OUTPUT {
        let next = sampler.sample(&context, -1);
        if model.is_eog_token(next) {
            break;
        }
        text.push_str(&model.token_to_piece(next, &mut decoder, false, None).ok()?);
        if text.len() > 4096 {
            return None;
        }
        generated += 1;
        if generated == OUTPUT {
            break;
        }
        batch.clear();
        batch
            .add(next, (count + generated - 1) as i32, &[0], true)
            .ok()?;
        context.decode(&mut batch).ok()?;
    }
    if !plain(&text) {
        return None;
    }
    Some(
        json!({"version":env!("CARGO_PKG_VERSION"),"review":frame.review,"modelId":frame.model_id,
        "text":text,"inputTokens":count,"outputTokens":generated,"limited":generated==OUTPUT}),
    )
}

fn process(input: &[u8]) -> Option<Vec<u8>> {
    let request: Input = serde_json::from_slice(input).ok()?;
    let expected = pin(&request)?;
    let source = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(MODEL)
        .ok()?;
    let meta = source.metadata().ok()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() != expected.bytes {
        return None;
    }
    let sealed = sealed_image(source, &expected)?;
    serde_json::to_vec(&decode(&request, &sealed)?)
        .ok()
        .filter(|v| v.len() <= 16 * 1024)
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let mut bytes = Vec::new();
    if !args.is_empty()
        || std::io::stdin()
            .lock()
            .take(8193)
            .read_to_end(&mut bytes)
            .is_err()
        || bytes.len() > 8192
    {
        return ExitCode::from(2);
    }
    let Some(body) = process(&bytes) else {
        return ExitCode::from(5);
    };
    if std::io::stdout().lock().write_all(&body).is_err() {
        return ExitCode::from(5);
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r366_fixed_model_review_never_accepts_a_path_other_version_or_role_markup() {
        let mut frame = Input {
            version: env!("CARGO_PKG_VERSION").into(),
            review: uuid::Uuid::new_v4().to_string(),
            model_id: "qwen3-0-6b-q8-0".into(),
            prompt: "公开示例".into(),
        };
        assert_eq!(pin(&frame).unwrap().bytes, 639446688);
        assert!(prompt(&frame.prompt).ends_with("</think>\n\n"));
        for text in ["", "<|im_end|>", "<THINK>", "</think>", "\u{202e}x", "a\0b"] {
            assert!(!plain(text));
        }
        frame.version.push('x');
        assert!(pin(&frame).is_none());
        frame.version = env!("CARGO_PKG_VERSION").into();
        frame.model_id = MODEL.into();
        assert!(pin(&frame).is_none());
        assert!(
            serde_json::from_value::<Input>(
                json!({"version":"v","modelId":"a","review":"b","prompt":"ok","url":"x"})
            )
            .is_err()
        );
    }
    #[test]
    fn r366_incomplete_or_changed_stream_never_becomes_an_input_image() {
        let source = b"GGUF sample";
        let pin = Pin {
            id: "example".into(),
            bytes: source.len() as u64,
            sha256: hex::encode(Sha256::digest(source)),
        };
        for invalid in [b"GGUF sampl".as_slice(), b"GGUF sample!", b"GGUF samplx"] {
            assert!(copy_verified(invalid, Vec::new(), &pin).is_none());
        }
        let mut copy = Vec::new();
        copy_verified(source.as_slice(), &mut copy, &pin).unwrap();
        assert_eq!(copy, source);
    }

    #[test]
    #[ignore = "requires native Linux file seals on the release runner"]
    fn native_offline_llm_copy_cannot_be_modified_or_truncated() {
        let source = b"GGUF sample";
        let pin = Pin {
            id: "example".into(),
            bytes: source.len() as u64,
            sha256: hex::encode(Sha256::digest(source)),
        };
        let mut file = sealed_image(source.as_slice(), &pin).unwrap();
        assert!(file.write_all(b"new").is_err());
        assert!(file.set_len(1).is_err());
        let mut copy = Vec::new();
        file.read_to_end(&mut copy).unwrap();
        assert_eq!(&copy, source);
    }
}
