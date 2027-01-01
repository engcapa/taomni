//! A single translation unit and an explicitly numbered include tree.
//! Manual review only validates owner-supplied names. A separate owner
//! review can present an unopened name and require its own next decision.
use super::*;
use std::collections::BTreeSet;
use zeroize::Zeroizing;

#[path = "language_rename.rs"]
mod rename;

type Files = [(String, Zeroizing<Vec<u8>>)];
const MAX_FILES: usize = 8;
const MAX_BYTES: usize = 512 * 1024;

fn includes(text: &str, header: bool) -> Result<Vec<&str>> {
    include_block(text, header, public_header_name)
}

// Only the project graph accepts relative subdirectories. Every older
// language query retains its exact single-component name predicate.
pub(in crate::orchestration::worker_sessions::workspace) fn project_includes(
    source: &[u8],
    header: bool,
    accept: fn(&str) -> bool,
) -> Result<Vec<&str>> {
    include_block(bounded(source)?, header, accept)
}

fn include_block(text: &str, header: bool, accept: fn(&str) -> bool) -> Result<Vec<&str>> {
    if text.chars().any(|c| matches!(c, '\u{00ad}' | '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')) {
        return Err(denied());
    }
    let mut code = if header {
        text.strip_prefix("#pragma once\n")
            .or_else(|| text.strip_prefix("#pragma once\r\n"))
            .unwrap_or(text)
    } else {
        text
    };
    let mut edges = Vec::new();
    while let Some(line) = code.strip_prefix("#include \"") {
        let (name, remaining) = line.split_once('\n').ok_or_else(denied)?;
        let name = name
            .strip_suffix('\r')
            .unwrap_or(name)
            .strip_suffix('"')
            .ok_or_else(denied)?;
        if !accept(name) || edges.len() >= MAX_FILES {
            return Err(denied());
        }
        edges.push(name);
        code = remaining;
    }
    if (!header && edges.is_empty())
        || !(safe_body(code) || (header && !edges.is_empty() && code.trim().is_empty()))
    {
        return Err(denied());
    }
    Ok(edges)
}

// Require a tree in first-inclusion order. No cycles, unused approvals,
// repeated parents, unlisted include, discovery or compiler search path.
fn edges(index: usize, links: &[Vec<&str>], files: &Files, parents: &mut Vec<usize>) -> Result<()> {
    for name in &links[index] {
        let next = parents.len();
        if files.get(next).is_none_or(|(wanted, _)| wanted != *name) {
            return Err(denied());
        }
        parents.push(index);
        edges(next + 1, links, files, parents)?;
    }
    Ok(())
}

impl Query {
    // No filesystem access here. Reuse the same strict grammar during
    // discovery and during the final verification of the selected tree.
    pub(in crate::orchestration::worker_sessions::workspace) fn dependency_names(
        &self,
        recipe: Recipe,
        bytes: &[u8],
        header: bool,
    ) -> Result<Vec<String>> {
        let code = bounded(bytes)?;
        match recipe.scope() {
            Scope::Definition | Scope::References
                if !forbidden_prefix(&self.identifier)
                    && !self.dry_run
                    && self.replacement.is_none() => {}
            Scope::Rename => {
                self.rename_selection()?;
                self.reject_existing_replacement(code)?;
            }
            _ => return Err(denied()),
        }
        let names = includes(code, header)?;
        if !header {
            self.verify(recipe, code)?;
            if (self.position.line as usize) < names.len() {
                return Err(denied());
            }
        }
        Ok(names.into_iter().map(str::to_owned).collect())
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn verify_headers(
        &self,
        recipe: Recipe,
        source: &[u8],
        files: &Files,
    ) -> Result<Vec<usize>> {
        if !(2..=MAX_FILES).contains(&files.len())
            || !matches!(recipe.scope(), Scope::Definition | Scope::References)
            || forbidden_prefix(&self.identifier)
            || self.dry_run
            || self.replacement.is_some()
        {
            return Err(denied());
        }
        self.verified_tree(recipe, source, files)
    }

    fn verified_tree(&self, recipe: Recipe, source: &[u8], files: &Files) -> Result<Vec<usize>> {
        let code = bounded(source)?;
        self.verify(recipe, code)?;
        let root = includes(code, false)?;
        if (self.position.line as usize) < root.len() {
            return Err(denied());
        }
        let mut links = vec![root];
        let mut bytes = source.len();
        let mut names = BTreeSet::new();
        let mut hashes = BTreeSet::from([hex::encode(Sha256::digest(source))]);
        for (name, body) in files {
            bytes = bytes
                .checked_add(body.len())
                .filter(|n| *n <= MAX_BYTES)
                .ok_or_else(denied)?;
            if !public_header_name(name)
                || !names.insert(name.to_ascii_lowercase())
                || !hashes.insert(hex::encode(Sha256::digest(body.as_slice())))
            {
                return Err(denied());
            }
            links.push(includes(bounded(body)?, true)?);
        }
        let mut parents = Vec::with_capacity(files.len());
        edges(0, &links, files, &mut parents)?;
        if parents.len() != files.len() {
            return Err(denied());
        }
        Ok(parents)
    }

    fn header_location(&self, files: &Files, raw: &Value) -> Result<(usize, Span)> {
        let row = match raw {
            Value::Array(rows) if rows.len() == 1 => &rows[0],
            Value::Object(_) => raw,
            _ => return Err(denied()),
        };
        let (uri, span) = location(row)?;
        let (position, (_, text)) = files
            .iter()
            .enumerate()
            .find(|(_, (name, _))| uri == format!("file:///review/{name}"))
            .ok_or_else(denied)?;
        if !self.matches_token(span, bounded(text)?) {
            return Err(denied());
        }
        Ok((position + 1, span))
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn confirm_set_definition(
        &self,
        files: &Files,
        raw: &Value,
    ) -> Result<()> {
        self.header_location(files, raw).map(|_| ())
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn parse_headers(
        &self,
        recipe: Recipe,
        source: &[u8],
        files: &Files,
        definition: &Value,
        references: Option<&Value>,
        binding: String,
    ) -> Result<Answer> {
        self.verify_headers(recipe, source, files)?;
        self.checked_locations(recipe, source, files, definition, references, binding)
    }

    fn checked_locations(
        &self,
        recipe: Recipe,
        source: &[u8],
        files: &Files,
        definition: &Value,
        references: Option<&Value>,
        binding: String,
    ) -> Result<Answer> {
        let text = bounded(source)?;
        let (ordinal, reference) = self.header_location(files, definition)?;
        let mut ranges = Vec::new();
        let mut grouped = vec![Vec::new(); files.len()];
        match (recipe.scope(), references) {
            (Scope::Definition, None) => (),
            (Scope::References | Scope::Rename, Some(value)) => {
                let list = value
                    .as_array()
                    .filter(|rows| (1..=LIMIT).contains(&rows.len()))
                    .ok_or_else(denied)?;
                for row in list {
                    let (found, span) = location(row)?;
                    if found == URI && self.matches_token(span, text) {
                        ranges.push(span);
                    } else {
                        let (index, span) = self.header_location(files, row)?;
                        grouped[index - 1].push(span);
                    }
                }
                if !ranges.iter().any(|span| span.start == self.position) {
                    return Err(denied());
                }
                ordered(&mut ranges)?;
                for group in &mut grouped {
                    ordered(group)?;
                }
            }
            _ => return Err(denied()),
        }
        Ok(Answer {
            recipe,
            binding,
            ranges,
            paired: None,
            headers: Some(SetAnswer {
                ordinal,
                definition: reference,
                references: grouped,
                after: None,
                hashes: files
                    .iter()
                    .map(|(_, data)| hex::encode(Sha256::digest(data.as_slice())))
                    .collect(),
            }),
        })
    }
}

pub(in super::super) struct SetAnswer {
    ordinal: usize,
    definition: Span,
    references: Vec<Vec<Span>>,
    after: Option<Vec<String>>,
    hashes: Vec<String>,
}

impl SetAnswer {
    pub(in super::super) fn response(
        &self,
        answer: &Answer,
        query: &Query,
        source: &str,
        hashes: &[&str],
        id: &str,
    ) -> Result<Value> {
        let minimum = if answer.recipe.scope() == Scope::Rename {
            1
        } else {
            2
        };
        if !(minimum..=MAX_FILES).contains(&self.hashes.len())
            || self.after.is_some() != (answer.recipe.scope() == Scope::Rename)
            || self.hashes.len() != self.references.len()
            || self
                .hashes
                .iter()
                .map(String::as_str)
                .ne(hashes.iter().copied())
            || !(1..=self.hashes.len()).contains(&self.ordinal)
        {
            return Err(denied());
        }
        let mut result = json!({
            "operationId":id,"action":answer.recipe.scope().action(),"recipe":answer.recipe,
            "exitCode":0,"sha256":source,"query":query,"view":"publicHeaders",
            "headerDigests":self.hashes,
            "headerDefinition":{"ordinal":self.ordinal,"range":self.definition}
        });
        match answer.recipe.scope() {
            Scope::Definition
                if answer.ranges.is_empty() && self.references.iter().all(Vec::is_empty) =>
            {
                ()
            }
            Scope::References if !answer.ranges.is_empty() => {
                result["references"] = json!({"source":answer.ranges,"headers":self.references});
            }
            Scope::Rename if !answer.ranges.is_empty() => {
                let after = self.after.as_ref().ok_or_else(denied)?;
                if after.len() != hashes.len() + 1
                    || !self.references[self.ordinal - 1].contains(&self.definition)
                    || !query.dry_run
                    || query.replacement.is_none()
                {
                    return Err(denied());
                }
                result["view"] = json!("publicRename");
                result["changes"] = json!({"source":answer.ranges,"headers":self.references});
                result["candidateDigests"] = json!(after);
            }
            _ => return Err(denied()),
        }
        Ok(result)
    }
}

#[cfg(test)]
#[path = "language_set_tests.rs"]
mod tests;
