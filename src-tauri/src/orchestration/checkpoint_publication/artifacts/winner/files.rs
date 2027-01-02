//! The original desktop owner can request a small, complete pair of textual
//! revisions. No caller-supplied filename, object id or partial selection.
use super::*;
use crate::orchestration::{
    executor::EphemeralSecretFilter,
    search_projection::{restricted, sensitive_name},
};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

const FILES: usize = 8;
const SIDE: usize = 32 * 1024;
const TOTAL: usize = 128 * 1024;

#[derive(Serialize)]
pub(super) struct FileChange {
    path: String,
    before: Option<String>,
    after: Option<String>,
}

fn allowed_path(path: &str, filter: &EphemeralSecretFilter) -> bool {
    // Plain source and documentation only. Reject case aliases and Windows
    // reserved components even if the inspecting host is case sensitive.
    path.len() <= 240
        && path.split('/').count() <= 16
        && path.split('/').all(|part| {
            let lower = part.to_ascii_lowercase();
            let stem = lower.split('.').next().unwrap_or_default();
            refs::segment(part)
                && !matches!(stem, "con" | "prn" | "aux" | "nul")
                && !(stem.len() == 4
                    && (stem.starts_with("com") || stem.starts_with("lpt"))
                    && stem.as_bytes()[3].is_ascii_digit())
                && !matches!(
                    lower.as_str(),
                    "node_modules" | "vendor" | "dist" | "target" | "build.rs"
                )
        })
        && matches!(
            path.rsplit_once('.').map(|(_, ext)| ext),
            Some(
                "rs" | "ts"
                    | "tsx"
                    | "js"
                    | "jsx"
                    | "go"
                    | "java"
                    | "c"
                    | "h"
                    | "cpp"
                    | "hpp"
                    | "py"
                    | "md"
                    | "txt"
            )
        )
        && !sensitive_name(path)
        && !restricted(path, filter)
}

// Check every changed component before reading any content. A shared
// directory must have exactly one spelling and must never also be a file.
// allowed_path limits all components to ASCII.
fn register_path<'a>(paths: &mut BTreeMap<String, Option<&'a str>>, path: &'a str) -> bool {
    for (end, _) in path.match_indices('/') {
        let directory = &path[..end];
        let prior = paths
            .entry(directory.to_ascii_lowercase())
            .or_insert(Some(directory));
        if *prior != Some(directory) {
            return false;
        }
    }
    paths.insert(path.to_ascii_lowercase(), None).is_none()
}

pub(super) fn inspect(
    raw: &[u8],
    width: usize,
    epoch: u64,
    mut read: impl FnMut(&str, usize) -> Result<Vec<u8>>,
) -> Result<Vec<FileChange>> {
    let filter = EphemeralSecretFilter::new(epoch, Vec::new());
    let mut paths = BTreeMap::new();
    let mut plan = Vec::new();
    changes::walk(raw, width, |entry| {
        let path = std::str::from_utf8(entry.path).map_err(|_| changed())?;
        if plan.len() >= FILES
            || !allowed_path(path, &filter)
            || !register_path(&mut paths, path)
            || [entry.old, entry.new]
                .into_iter()
                .flatten()
                .any(|(mode, _)| mode != "100644")
        {
            return Err(changed());
        }
        plan.push((path, entry.old, entry.new));
        Ok(())
    })?;
    if plan.is_empty() {
        return Err(changed());
    }
    // Validate the entire path/mode set before reading even one blob.
    let mut remaining = TOTAL;
    let mut text = |(_, oid): (&str, &str)| {
        let limit = SIDE.min(remaining);
        let bytes = Zeroizing::new(read(oid, limit)?);
        if bytes.len() > limit {
            return Err(changed());
        }
        remaining -= bytes.len();
        let s = std::str::from_utf8(&bytes).map_err(|_| changed())?;
        if restricted(s, &filter)
            || s.contains([
                '\u{feff}', '\u{200b}', '\u{200c}', '\u{200d}', '\u{200e}', '\u{200f}', '\u{061c}',
                '\u{2028}', '\u{2029}', '\u{2060}',
            ])
            || s.replace("\r\n", "").contains('\r')
        {
            return Err(changed());
        }
        Ok(s.to_owned())
    };
    plan.into_iter()
        .map(|(path, old, new)| {
            let before = old.map(&mut text).transpose()?;
            let after = new.map(&mut text).transpose()?;
            if before == after {
                return Err(changed());
            }
            Ok(FileChange {
                path: path.into(),
                before,
                after,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
