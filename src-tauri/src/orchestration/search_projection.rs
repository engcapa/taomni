//! The domain search boundary. Apply document policy before matching,
//! including file names and Git subject lines. Never expose a partial read
//! of a linked, growing or replaced source through a search result.
use super::{
    contract::{ErrorCode, OrchestrationError},
    executor::EphemeralSecretFilter,
    local_document::{edit_path, file_identity},
    worktree_mgr::WorktreeManager,
};
use regex::{RegexBuilder, RegexSet};
use serde_json::{Value, json};
use std::{fs::File, io::Read, path::Path, sync::LazyLock};
use zeroize::Zeroizing;

const FILE_LIMIT: usize = 256 * 1024;
const TOTAL_INPUT: usize = 8 * 1024 * 1024;
const MAX_DOCUMENTS: usize = 500;
const MAX_VISITS: usize = 8192;
const OUTPUT_LIMIT: usize = 64 * 1024;
const HIT_LIMIT: u64 = 50;

type Result<T> = std::result::Result<T, OrchestrationError>;

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidQuery")
}

static SENSITIVE: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSet::new([
    r"(?i)-----BEGIN [A-Z0-9 ]*(PRIVATE KEY|CERTIFICATE|PGP MESSAGE)-----",
    r"(?i)(^|[^a-z0-9])(?:gh[pousr]_|github_pat_|sk-(?:proj-|ant-)?|xox[baprs]-|AKIA|ASIA)[A-Za-z0-9_-]{8,}",
    r"(?i)\b(?:bearer|basic)\s+[a-z0-9+/_.~=-]{6,}",
    r#"(?i)["']?(?:password|passwd|secret|token|api[_-]?key|client[_-]?secret|access[_-]?key|session[_-]?token|authorization|cookie|set-cookie)["']?\s*[:=]\s*\S"#,
    r"(?i)(?:vault:|[?&](?:sig|x-amz-signature|x-goog-signature|access_token)=)",
    r"(?i)[a-z][a-z0-9+.-]*://[^/\s@]+:[^/\s@]+@",
    r"\beyJ[a-zA-Z0-9_-]{6,}\.[a-zA-Z0-9_-]{8,}\.[a-zA-Z0-9_-]{8,}",
]).expect("constant search exclusions")
});

pub(super) fn restricted(value: &str, filter: &EphemeralSecretFilter) -> bool {
    value.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
            || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
    }) || filter.contains_secret(value)
        || SENSITIVE.is_match(value)
}

pub(super) fn sensitive_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.split('/').any(|part| {
        part.starts_with('.')
            || matches!(
                part,
                "id_rsa"
                    | "id_ecdsa"
                    | "id_ed25519"
                    | "credentials"
                    | "authorized_keys"
                    | "secrets.json"
                    | "kubeconfig"
                    | "netrc"
                    | "credentials.json"
                    | "passwd"
                    | "shadow"
            )
            || matches!(
                part.rsplit_once('.').map(|(_, suffix)| suffix),
                Some("pem" | "p12" | "pfx" | "key" | "jks" | "kdbx" | "env" | "keystore")
            )
    })
}

pub(super) struct Corpus {
    rows: Vec<(String, Zeroizing<String>)>,
    pub truncated: bool,
}

impl Corpus {
    pub(super) fn references(&self) -> Vec<(&str, &str)> {
        self.rows
            .iter()
            .map(|(id, body)| (id.as_str(), body.as_str()))
            .collect()
    }
}

fn open(root: &Path, relative: &Path) -> Option<File> {
    let path = edit_path(root, relative).ok()?;
    #[cfg(unix)]
    let file = super::usage_scan_io::open_log(root, &path).ok()?;
    #[cfg(not(unix))]
    let file = super::local_document::regular_file(&path).ok()?.0;
    Some(file)
}

#[derive(PartialEq, Eq)]
struct Stamp {
    identity: String,
    bytes: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    changed: (i64, i64),
}

fn stamp(file: &File) -> Option<Stamp> {
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > FILE_LIMIT as u64 {
        return None;
    }
    Some(Stamp {
        identity: file_identity(file).ok()?,
        bytes: meta.len(),
        modified: meta.modified().ok()?,
        #[cfg(unix)]
        changed: {
            use std::os::unix::fs::MetadataExt;
            (meta.ctime(), meta.ctime_nsec())
        },
    })
}

fn read(root: &Path, relative: &Path, remaining: &mut usize) -> Option<Zeroizing<String>> {
    let mut file = open(root, relative)?;
    let original = stamp(&file)?;
    let approved = usize::try_from(original.bytes).ok()?;
    if approved == 0 || approved > *remaining {
        return None;
    }
    // Charge reads even if validation later fails or the text is omitted.
    *remaining -= approved;
    let mut text = Zeroizing::new(String::with_capacity(approved));
    (&mut file)
        .take(original.bytes + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() != approved || !unchanged(root, relative, &file, &original) {
        return None;
    }
    Some(text)
}

fn unchanged(root: &Path, relative: &Path, file: &File, before: &Stamp) -> bool {
    stamp(file).as_ref() == Some(before)
        && open(root, relative)
            .and_then(|current| stamp(&current))
            .as_ref()
            == Some(before)
}

fn request(input: &Value) -> Result<(&str, usize)> {
    let raw = input["query"].as_str().ok_or_else(invalid)?;
    if raw.trim().is_empty() || raw.len() > 512 || raw.chars().any(char::is_control) {
        return Err(invalid());
    }
    let limit = match input.get("maxResults") {
        None => HIT_LIMIT,
        Some(v) => v
            .as_u64()
            .filter(|v| (1..=HIT_LIMIT).contains(v))
            .ok_or_else(invalid)?,
    };
    Ok((raw, limit as usize))
}

pub(super) fn capture(
    root: &Path,
    input: &Value,
    human: bool,
    filter: &EphemeralSecretFilter,
) -> Result<Corpus> {
    request(input)?;
    let canonical = root.canonicalize().map_err(|_| invalid())?;
    if !canonical.is_dir()
        || !root
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
    {
        return Err(invalid());
    }
    let mut corpus = Corpus {
        rows: Vec::new(),
        truncated: false,
    };
    if input["source"] == "git" {
        if !human || input["humanConfirmed"] != true {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.historyNotGranted",
            ));
        }
        let history = Zeroizing::new(WorktreeManager::run_safe_git(
            &canonical,
            &[
                "log",
                "--no-show-signature",
                "-n",
                "101",
                "--format=%H %s",
                "HEAD",
                "--",
            ],
        )?);
        for (idx, line) in history.lines().enumerate() {
            if idx >= 100 {
                corpus.truncated = true;
                break;
            }
            if let Some((oid, title)) = line.split_once(' ')
                && matches!(oid.len(), 40 | 64)
                && oid.bytes().all(|b| b.is_ascii_hexdigit())
                && title.len() <= 4096
                && !restricted(title, filter)
            {
                corpus
                    .rows
                    .push((format!("git:{oid}"), Zeroizing::new(title.to_owned())));
            }
        }
        return Ok(corpus);
    }
    if input.get("source").is_some_and(|v| v != "files") {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidSearchSource",
        ));
    }
    let mut remaining = TOTAL_INPUT;
    let walker = ignore::WalkBuilder::new(&canonical)
        .follow_links(false)
        .parents(false)
        .git_global(false)
        .hidden(true)
        .max_depth(Some(32))
        .max_filesize(Some(FILE_LIMIT as u64))
        .build();
    for (visited, entry) in walker.enumerate() {
        if visited >= MAX_VISITS || corpus.rows.len() >= MAX_DOCUMENTS || remaining == 0 {
            corpus.truncated = true;
            break;
        }
        let Ok(entry) = entry else {
            corpus.truncated = true;
            continue;
        };
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(&canonical) else {
            continue;
        };
        let Some(name) = rel.to_str() else { continue };
        #[cfg(unix)]
        if name.contains('\\') {
            continue;
        }
        let name = name.replace('\\', "/");
        if name.len() > 1024
            || name.chars().any(char::is_control)
            || sensitive_name(&name)
            || restricted(&name, filter)
        {
            continue;
        }
        if let Some(text) = read(&canonical, rel, &mut remaining)
            && !restricted(&text, filter)
        {
            corpus.rows.push((name, text));
        }
    }
    Ok(corpus)
}

pub(super) fn matches(
    input: &Value,
    docs: &[(&str, &str)],
    filter: &EphemeralSecretFilter,
) -> Result<Value> {
    let (query, limit) = request(input)?;
    let literal = RegexBuilder::new(&regex::escape(query))
        .case_insensitive(true)
        .size_limit(1024 * 1024)
        .build()
        .map_err(|_| invalid())?;
    let mut hits = Vec::new();
    let mut more = false;
    let mut bytes = 2usize;
    for &(id, text) in docs {
        if restricted(id, filter) || restricted(text, filter) {
            continue;
        }
        let Some(found) = literal.find(text) else {
            continue;
        };
        if hits.len() == limit {
            more = true;
            break;
        }
        let begin = text[..found.start()]
            .char_indices()
            .rev()
            .nth(79)
            .map(|(i, _)| i)
            .unwrap_or(0);
        let row = json!({"docId":id,"snippet":text[begin..].chars().take(240).collect::<String>()});
        let cost =
            serde_json::to_vec(&row).map_err(|_| invalid())?.len() + usize::from(!hits.is_empty());
        if bytes.saturating_add(cost) > OUTPUT_LIMIT {
            more = true;
            break;
        }
        bytes += cost;
        hits.push(row);
    }
    Ok(json!({"hits":hits,"moreResults":more,"totalBytes":bytes}))
}

#[cfg(test)]
#[path = "search_projection_tests.rs"]
mod tests;
