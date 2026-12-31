//! A selected header is only meaningful if the real definition resolves
//! to that exact mounted file. References are requested separately from
//! the same source cursor. Never infer a missing reference from a definition.
use super::*;
use sha2::{Digest, Sha256};
#[path = "language_set.rs"]
mod set;
pub(super) use set::SetAnswer;
pub(in crate::orchestration::worker_sessions::workspace) use set::project_includes;

pub(in crate::orchestration::worker_sessions::workspace) fn public_header_name(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    let lower = stem.to_ascii_lowercase();
    (1..=64).contains(&stem.len())
        && ![
            "password",
            "secret",
            "credential",
            "privatekey",
            "private-key",
            "private_key",
        ]
        .iter()
        .any(|s| lower.contains(*s))
        && !forbidden_prefix(stem)
        && matches!(ext, "hpp" | "h")
        && stem.as_bytes()[0].is_ascii_alphabetic()
        && stem
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        && !crate::orchestration::search_projection::sensitive_name(name)
        && !crate::orchestration::pty_catalog::sensitive(name)
        && !restricted(name)
}

fn forbidden_prefix(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    [
        "ghp_",
        "github_pat_",
        "ghs_",
        "gho_",
        "ghu_",
        "ghr_",
        "akia",
        "asia",
    ]
    .iter()
    .any(|v| lower.starts_with(*v))
}

fn restricted(text: &str) -> bool {
    crate::orchestration::search_projection::restricted(
        text,
        &crate::orchestration::executor::EphemeralSecretFilter::new(0, vec![]),
    )
}

fn safe_body(text: &str) -> bool {
    // Deliberately conservative even in comments or strings. Prevent
    // alternate tokens, line splicing, imports, file pragmas and builtins.
    !text.trim().is_empty()
        && !text.contains(['#', '\\', '@', '$', '\u{feff}'])
        && !text.contains("%:")
        && !text.contains("??")
        && !text
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|word| {
                word.starts_with("__") || matches!(word, "_Pragma" | "import" | "module" | "asm")
            })
}

fn bounded(data: &[u8]) -> Result<&str> {
    let text = std::str::from_utf8(data).map_err(|_| denied())?;
    if data.is_empty()
        || data.len() > 128 * 1024
        || text.lines().count() > 8192
        || text
            .lines()
            .any(|line| line.len() > 8192 || line.contains('\r'))
        || text
            .chars()
            .any(|v| v.is_control() && !matches!(v, '\r' | '\n' | '\t'))
        || restricted(text)
    {
        return Err(denied());
    }
    Ok(text)
}

fn location(item: &Value) -> Result<(&str, Span)> {
    if item.as_object().is_none_or(|m| m.len() != 2) {
        return Err(denied());
    }
    let uri = item["uri"].as_str().ok_or_else(denied)?;
    let span = serde_json::from_value(item["range"].clone()).map_err(|_| denied())?;
    Ok((uri, span))
}

fn ordered(ranges: &mut [Span]) -> Result<()> {
    ranges.sort_unstable();
    if ranges.windows(2).any(|v| v[0].end > v[1].start) {
        return Err(denied());
    }
    Ok(())
}

impl Query {
    pub(in crate::orchestration::worker_sessions::workspace) fn selection(&self) -> Value {
        json!([self.identifier, self.position.line, self.position.character])
    }
    pub(in crate::orchestration::worker_sessions::workspace) fn verify_pair(
        &self,
        recipe: Recipe,
        source: &[u8],
        name: &str,
        header: &[u8],
    ) -> Result<()> {
        let text = bounded(source)?;
        let header = bounded(header)?;
        self.verify(recipe, text)?;
        let (directive, body) = text.split_once('\n').ok_or_else(denied)?;
        let header = header
            .strip_prefix("#pragma once\n")
            .or_else(|| header.strip_prefix("#pragma once\r\n"))
            .unwrap_or(header);
        if !matches!(recipe.scope(), Scope::Definition | Scope::References)
            || forbidden_prefix(&self.identifier)
            || self.position.line == 0
            || self.dry_run
            || self.replacement.is_some()
            || !public_header_name(name)
            || directive.strip_suffix('\r').unwrap_or(directive) != format!("#include \"{name}\"")
            || !safe_body(body)
            || !safe_body(header)
        {
            return Err(denied());
        }
        Ok(())
    }

    fn matches_token(&self, span: Span, text: &str) -> bool {
        span.start.line == span.end.line
            && span
                .start
                .character
                .checked_add(self.identifier.len() as u32)
                == Some(span.end.character)
            && span.start.token(text, &self.identifier)
            && text
                .lines()
                .nth(span.start.line as usize)
                .is_some_and(|line| !line.starts_with('#'))
    }

    fn definition(&self, uri: &str, text: &str, raw: &Value) -> Result<Span> {
        let row = match raw {
            Value::Array(rows) if rows.len() == 1 => &rows[0],
            Value::Object(_) => raw,
            _ => return Err(denied()),
        };
        let (found, span) = location(row)?;
        if uri != found || !self.matches_token(span, text) {
            return Err(denied());
        }
        Ok(span)
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn confirm_header_definition(
        &self,
        header: (&str, &[u8]),
        value: &Value,
    ) -> Result<()> {
        let (name, bytes) = header;
        self.definition(&format!("file:///review/{name}"), bounded(bytes)?, value)
            .map(|_| ())
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn parse_pair(
        &self,
        recipe: Recipe,
        source: &[u8],
        header: (&str, &[u8]),
        definition: &Value,
        references: Option<&Value>,
        binding: String,
    ) -> Result<Answer> {
        let (name, bytes) = header;
        self.verify_pair(recipe, source, name, bytes)?;
        let source = bounded(source)?;
        let text = bounded(bytes)?;
        let uri = format!("file:///review/{name}");
        let definition = self.definition(&uri, text, definition)?;
        let mut ranges = Vec::new();
        let mut in_header = Vec::new();
        match (recipe.scope(), references) {
            (Scope::Definition, None) => {}
            (Scope::References, Some(raw)) => {
                let list = raw
                    .as_array()
                    .filter(|v| (1..=LIMIT).contains(&v.len()))
                    .ok_or_else(denied)?;
                for row in list {
                    let (file, span) = location(row)?;
                    if file == URI && self.matches_token(span, source) {
                        ranges.push(span);
                    } else if file == uri && self.matches_token(span, text) {
                        in_header.push(span);
                    } else {
                        return Err(denied());
                    }
                }
                if !ranges.iter().any(|span| span.start == self.position) {
                    return Err(denied());
                }
                ordered(&mut ranges)?;
                ordered(&mut in_header)?;
            }
            _ => return Err(denied()),
        }
        Ok(Answer {
            recipe,
            binding,
            ranges,
            headers: None,
            paired: Some(HeaderAnswer {
                definition,
                references: in_header,
                sha: hex::encode(Sha256::digest(bytes)),
            }),
        })
    }
}

pub(super) struct HeaderAnswer {
    pub(super) sha: String,
    definition: Span,
    references: Vec<Span>,
}

impl HeaderAnswer {
    pub(super) fn response(
        &self,
        answer: &Answer,
        query: &Query,
        source_sha: &str,
        id: &str,
    ) -> Result<Value> {
        let mut result = json!({"operationId":id,"action":answer.recipe.scope().action(),"recipe":answer.recipe,
            "exitCode":0,"sha256":source_sha,"query":query,"view":"publicHeader",
            "headerSha256":self.sha,"headerDefinition":self.definition});
        match answer.recipe.scope() {
            Scope::Definition if answer.ranges.is_empty() && self.references.is_empty() => {}
            Scope::References if !answer.ranges.is_empty() => {
                result["references"] = json!({"source":answer.ranges,"header":self.references});
            }
            _ => return Err(denied()),
        }
        Ok(result)
    }
}

#[cfg(test)]
#[path = "language_pair_tests.rs"]
mod tests;
