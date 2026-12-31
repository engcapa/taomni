//! An owner selects one identifier in the exact approved UTF-8 document.
//! Only positions for that identifier may leave the language process. Never
//! forward a server message, host path, arbitrary replacement or file edit.
use super::{Recipe, Result, Scope, denied};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroize;

pub(super) const PROGRAM: &str = "/usr/lib/llvm-18/bin/clangd";
pub(super) const URI: &str = "file:///review/source.cpp";
const LIMIT: usize = 128;
#[cfg(target_os = "linux")]
#[path = "language_pair.rs"]
mod pair;
#[cfg(target_os = "linux")]
pub(super) use pair::project_includes;
#[cfg(target_os = "linux")]
pub(super) use pair::public_header_name;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Position {
    line: u32,
    character: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Span {
    start: Position,
    end: Position,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::worker_sessions) struct Query {
    position: Position,
    identifier: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    replacement: Option<String>,
    dry_run: bool,
}
impl Drop for Query {
    fn drop(&mut self) {
        self.identifier.zeroize();
        self.replacement.zeroize();
    }
}

fn identifier(word: &str) -> bool {
    (1..=64).contains(&word.len())
        && word.as_bytes()[0].is_ascii_alphabetic()
        && word.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && !crate::orchestration::pty_catalog::sensitive(word)
        && !crate::orchestration::search_projection::restricted(
            word,
            &crate::orchestration::executor::EphemeralSecretFilter::new(0, vec![]),
        )
}

fn boundary(c: char) -> bool {
    c.is_ascii_whitespace() || (c.is_ascii_punctuation() && !matches!(c, '_' | '$' | '\\'))
}

impl Position {
    fn token(self, src: &str, word: &str) -> bool {
        let Some(line) = src.split('\n').nth(self.line as usize) else {
            return false;
        };
        let mut units = 0;
        for (byte, ch) in line.char_indices() {
            if units == self.character as usize {
                return line[..byte].chars().next_back().is_none_or(boundary)
                    && line[byte..]
                        .strip_prefix(word)
                        .is_some_and(|tail| tail.chars().next().is_none_or(boundary));
            }
            units += ch.len_utf16();
            if units > self.character as usize {
                return false;
            }
        }
        false
    }
}

impl Query {
    pub(super) fn verify(&self, recipe: Recipe, src: &str) -> Result<()> {
        let rename = recipe.scope() == Scope::Rename;
        if !recipe.scope().language()
            || self.dry_run != rename
            || self.replacement.is_some() != rename
            || !identifier(&self.identifier)
            || self
                .replacement
                .as_ref()
                .is_some_and(|v| !identifier(v) || v == &self.identifier)
            || !self.position.token(src, &self.identifier)
            || src.len() > 128 * 1024
            || src.lines().count() > 8192
            || src
                .split('\n')
                .any(|s| s.len() > 8192 || s.trim_end_matches('\r').contains('\r'))
            || crate::orchestration::search_projection::restricted(
                src,
                &crate::orchestration::executor::EphemeralSecretFilter::new(0, vec![]),
            )
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn request(&self, scope: Scope) -> Result<(&'static str, Value)> {
        let mut params = json!({"textDocument":{"uri":URI},"position":self.position});
        let method = match scope {
            Scope::Definition => "textDocument/definition",
            Scope::References => {
                params["context"] = json!({"includeDeclaration":true});
                "textDocument/references"
            }
            Scope::Rename if self.dry_run => {
                params["newName"] = json!(self.replacement.as_ref().ok_or_else(denied)?);
                "textDocument/rename"
            }
            _ => return Err(denied()),
        };
        Ok((method, params))
    }

    fn edits<'a>(&self, edit: &'a Value) -> Result<&'a Vec<Value>> {
        let valid = |v: &Value, n| v.as_object().is_some_and(|o| o.len() == n);
        if !self.dry_run || !valid(edit, 1) {
            return Err(denied());
        }
        let rows = if valid(&edit["changes"], 1) {
            edit["changes"][URI].as_array()
        } else {
            let [change] = edit["documentChanges"]
                .as_array()
                .ok_or_else(denied)?
                .as_slice()
            else {
                return Err(denied());
            };
            let document = &change["textDocument"];
            if !valid(change, 2)
                || !valid(document, 2)
                || document["uri"] != URI
                || document
                    .get("version")
                    .is_none_or(|v| !v.is_null() && *v != 1)
            {
                return Err(denied());
            }
            change["edits"].as_array()
        };
        rows.filter(|v| !v.is_empty() && v.len() <= LIMIT)
            .ok_or_else(denied)
    }

    pub(super) fn parse(
        &self,
        recipe: Recipe,
        source: &str,
        raw: &Value,
        binding: String,
    ) -> Result<Answer> {
        self.verify(recipe, source)?;
        let scope = recipe.scope();
        let items: &[Value] = match scope {
            Scope::Definition if raw.is_object() => std::slice::from_ref(raw),
            Scope::Definition | Scope::References if raw.is_null() => &[],
            Scope::Definition | Scope::References => raw.as_array().ok_or_else(denied)?,
            Scope::Rename => self.edits(raw)?,
            _ => return Err(denied()),
        };
        if items.len() > LIMIT {
            return Err(denied());
        }
        let mut ranges = Vec::with_capacity(items.len());
        for item in items {
            if !item.as_object().is_some_and(|o| o.len() == 2)
                || (self.dry_run && item["newText"].as_str() != self.replacement.as_deref())
                || (!self.dry_run && item["uri"] != URI)
            {
                return Err(denied());
            }
            let span: Span = serde_json::from_value(item["range"].clone()).map_err(|_| denied())?;
            if span.start.line != span.end.line
                || span
                    .start
                    .character
                    .checked_add(self.identifier.len() as u32)
                    != Some(span.end.character)
                || !span.start.token(source, &self.identifier)
            {
                return Err(denied());
            }
            ranges.push(span);
        }
        ranges.sort_unstable();
        if ranges.windows(2).any(|v| v[0].end > v[1].start)
            || (self.dry_run && !ranges.iter().any(|v| v.start == self.position))
        {
            return Err(denied());
        }
        Ok(Answer {
            recipe,
            binding,
            ranges,
            #[cfg(target_os = "linux")]
            paired: None,
            #[cfg(target_os = "linux")]
            headers: None,
        })
    }
}

pub(in crate::orchestration::worker_sessions) struct Answer {
    pub(in crate::orchestration::worker_sessions) recipe: Recipe,
    binding: String,
    ranges: Vec<Span>,
    #[cfg(target_os = "linux")]
    paired: Option<pair::HeaderAnswer>,
    #[cfg(target_os = "linux")]
    headers: Option<pair::SetAnswer>,
}

#[cfg(target_os = "linux")]
impl Answer {
    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        input: &super::Input,
        operation: &str,
    ) -> Result<Value> {
        if input.recipe != self.recipe || input.digest() != self.binding {
            return Err(denied());
        }
        let query = input.query.as_ref().ok_or_else(denied)?;
        match (&self.headers, input.header_hashes()) {
            (None, None) => (),
            (Some(set), Some(hashes)) if self.paired.is_none() => {
                input.check()?;
                return set.response(self, query, &input.sha, &hashes, operation);
            }
            _ => return Err(denied()),
        }
        match (&self.paired, input.header_sha()) {
            (None, None) => {}
            (Some(pair), Some(sha)) if sha == pair.sha => {
                input.check()?;
                return pair.response(self, query, &input.sha, operation);
            }
            _ => return Err(denied()),
        }
        Ok(
            json!({"operationId":operation,"action":self.recipe.scope().action(),"recipe":self.recipe,
            "exitCode":0,"sha256":input.sha,"query":query,"ranges":self.ranges}),
        )
    }
}

#[cfg(test)]
#[path = "language_tests.rs"]
mod tests;
