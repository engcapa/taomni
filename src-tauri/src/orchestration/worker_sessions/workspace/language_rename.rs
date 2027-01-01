//! Closed C++ rename preview. The definition, references and every edit
//! must be independently returned by the same isolated clangd instance.
//! The source pass can only reject edits, never invent a missing range.
use super::*;

const RESERVED: &str = "alignas alignof and and_eq asm auto bitand bitor bool break case catch char char8_t \
char16_t char32_t class compl concept const consteval constexpr constinit const_cast continue co_await co_return \
co_yield decltype default delete do double dynamic_cast else enum explicit export extern false final float for \
friend goto if import inline int long main module mutable namespace new noexcept not not_eq nullptr operator \
or or_eq override private protected public register reinterpret_cast requires return short signed sizeof \
static static_assert static_cast struct switch template this thread_local throw true try typedef typeid \
typename union unsigned using virtual void volatile wchar_t while xor xor_eq";

fn allowed(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    identifier(name)
        && !forbidden_prefix(name)
        && !name.contains("__")
        && !RESERVED.split_ascii_whitespace().any(|v| v == name)
        && ![
            "password",
            "passwd",
            "secret",
            "token",
            "credential",
            "privatekey",
            "private_key",
            "api_key",
            "apikey",
            "cookie",
            "authorization",
            "bearer",
        ]
        .iter()
        .any(|p| lower.contains(*p))
        && !lower
            .split(|c: char| !c.is_ascii_hexdigit())
            .any(|v| v.len() >= 24)
}

fn body_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split_inclusive('\n')
        .enumerate()
        .filter(|(_, s)| !s.starts_with('#'))
}

pub(in crate::orchestration::worker_sessions::workspace) struct Evidence {
    answer: Answer,
    unit: String,
}

impl Query {
    fn unit(&self, source: &[u8], files: &Files) -> Result<String> {
        let names = files.iter().map(|(name, _)| name).collect::<Vec<_>>();
        let unit = json!([
            self.rename_selection()?,
            hex::encode(Sha256::digest(source)),
            names
        ]);
        Ok(hex::encode(Sha256::digest(unit.to_string().as_bytes())))
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn rename_selection(
        &self,
    ) -> Result<Value> {
        let new = self.replacement.as_deref().ok_or_else(denied)?;
        if !self.dry_run || !allowed(&self.identifier) || !allowed(new) || self.identifier == new {
            return Err(denied());
        }
        Ok(json!([
            self.identifier,
            self.position.line,
            self.position.character,
            new,
            true
        ]))
    }

    pub(super) fn reject_existing_replacement(&self, text: &str) -> Result<()> {
        let replacement = self.replacement.as_deref().ok_or_else(denied)?;
        if body_lines(text).any(|(_, line)| {
            line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .any(|word| word == replacement)
        }) {
            return Err(denied());
        }
        Ok(())
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn verify_group(
        &self,
        recipe: Recipe,
        source: &[u8],
        files: &Files,
    ) -> Result<Vec<usize>> {
        if recipe.scope() != Scope::Rename {
            return self.verify_headers(recipe, source, files);
        }
        if !(1..=MAX_FILES).contains(&files.len()) {
            return Err(denied());
        }
        self.rename_selection()?;
        let parents = self.verified_tree(recipe, source, files)?;
        for file in std::iter::once(source).chain(files.iter().map(|(_, data)| data.as_slice())) {
            self.reject_existing_replacement(bounded(file)?)?;
        }
        Ok(parents)
    }

    // Run before requesting a WorkspaceEdit. This object cannot be emitted
    // as an answer until confirm_rename also verifies the server's full edit.
    pub(in crate::orchestration::worker_sessions::workspace) fn rename_evidence(
        &self,
        recipe: Recipe,
        source: &[u8],
        files: &Files,
        definition: &Value,
        references: &Value,
        binding: String,
    ) -> Result<Evidence> {
        if recipe.scope() != Scope::Rename {
            return Err(denied());
        }
        self.verify_group(recipe, source, files)?;
        let mut checked =
            self.checked_locations(recipe, source, files, definition, Some(references), binding)?;
        let headers = checked.headers.as_mut().ok_or_else(denied)?;
        // Some clangd responses list only uses. Still require a *separate*
        // edit at the exact definition and disclose it as an edit, not a use.
        let required = &mut headers.references[headers.ordinal - 1];
        if !required.contains(&headers.definition) {
            required.push(headers.definition);
            ordered(required)?;
        }
        let total = checked.ranges.len() + headers.references.iter().map(Vec::len).sum::<usize>();
        if !(2..=LIMIT).contains(&total) {
            return Err(denied());
        }
        Ok(Evidence {
            answer: checked,
            unit: self.unit(source, files)?,
        })
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn confirm_rename(
        &self,
        evidence: Evidence,
        source: &[u8],
        files: &Files,
        edit: &Value,
    ) -> Result<Answer> {
        let mut checked = evidence.answer;
        if checked.recipe.scope() != Scope::Rename
            || checked.paired.is_some()
            || evidence.unit != self.unit(source, files)?
        {
            return Err(denied());
        }
        self.verify_group(checked.recipe, source, files)?;
        let set = checked.headers.as_mut().ok_or_else(denied)?;
        if set.after.is_some()
            || set.hashes.len() != files.len()
            || set
                .hashes
                .iter()
                .zip(files)
                .any(|(sha, (_, bytes))| *sha != hex::encode(Sha256::digest(bytes.as_slice())))
        {
            return Err(denied());
        }
        let replacement = self.replacement.as_deref().ok_or_else(denied)?;
        let groups = workspace_edit(edit, files, replacement)?;
        let required = std::iter::once(&checked.ranges).chain(set.references.iter());
        if groups.iter().ne(required) {
            return Err(denied());
        }
        let mut after = Vec::with_capacity(files.len() + 1);
        let mut total = 0;
        for (content, ranges) in std::iter::once(source)
            .chain(files.iter().map(|(_, data)| data.as_slice()))
            .zip(groups)
        {
            let (sha, size) = self.preview_file(bounded(content)?, &ranges, replacement)?;
            total += size;
            if total > MAX_BYTES {
                return Err(denied());
            }
            after.push(sha);
        }
        set.after = Some(after);
        Ok(checked)
    }

    // One UTF-16 range has one corresponding byte slice. The independent
    // lexical pass vetoes omitted, ambiguous and shadowed occurrences.
    // No generated text is returned, logged, written or sent back to clangd.
    fn preview_file(&self, text: &str, ranges: &[Span], new: &str) -> Result<(String, usize)> {
        let mut changed = Zeroizing::new(String::with_capacity(text.len()));
        let mut expected = ranges.iter();
        for (row, line) in text.split_inclusive('\n').enumerate() {
            let mut offset = 0;
            if !line.starts_with('#') {
                for (start, word) in line.match_indices(self.identifier.as_str()) {
                    let end = start + word.len();
                    if !line[..start].chars().next_back().is_none_or(boundary)
                        || !line[end..].chars().next().is_none_or(boundary)
                    {
                        continue;
                    }
                    let range = expected.next().ok_or_else(denied)?;
                    if range.start.line as usize != row
                        || range.start.character as usize != line[..start].encode_utf16().count()
                        || !self.matches_token(*range, text)
                    {
                        return Err(denied());
                    }
                    changed.push_str(&line[offset..start]);
                    changed.push_str(new);
                    offset = end;
                }
            }
            changed.push_str(&line[offset..]);
        }
        if expected.next().is_some() {
            return Err(denied());
        }
        bounded(changed.as_bytes())?;
        Ok((
            hex::encode(Sha256::digest(changed.as_bytes())),
            changed.len(),
        ))
    }
}

fn exact(v: &Value, n: usize) -> bool {
    v.as_object().is_some_and(|map| map.len() == n)
}

fn workspace_edit(edit: &Value, files: &Files, replacement: &str) -> Result<Vec<Vec<Span>>> {
    if !exact(edit, 1) {
        return Err(denied());
    }
    let mut groups = vec![Vec::<Span>::new(); files.len() + 1];
    let mut seen = BTreeSet::new();
    let mut total = 0;
    let mut visit = |uri: &str, version: Option<&Value>, edits: &Value| -> Result<()> {
        let index = if uri == URI {
            0
        } else {
            files
                .iter()
                .position(|(name, _)| uri == format!("file:///review/{name}"))
                .ok_or_else(denied)?
                + 1
        };
        if !seen.insert(index) || version.is_some_and(|v| !v.is_null() && (index != 0 || *v != 1)) {
            return Err(denied());
        }
        let list = edits
            .as_array()
            .filter(|items| !items.is_empty())
            .ok_or_else(denied)?;
        total += list.len();
        if total > LIMIT {
            return Err(denied());
        }
        for item in list {
            if !exact(item, 2) || item["newText"].as_str() != Some(replacement) {
                return Err(denied());
            }
            groups[index]
                .push(serde_json::from_value(item["range"].clone()).map_err(|_| denied())?);
        }
        ordered(&mut groups[index])
    };
    if let Some(changes) = edit["changes"].as_object() {
        for (uri, edits) in changes {
            visit(uri, None, edits)?;
        }
    } else {
        let changes = edit["documentChanges"].as_array().ok_or_else(denied)?;
        for doc in changes {
            let identity = &doc["textDocument"];
            if !exact(doc, 2) || !exact(identity, 2) {
                return Err(denied());
            }
            let uri = identity["uri"].as_str().ok_or_else(denied)?;
            let version = identity.get("version").ok_or_else(denied)?;
            visit(uri, Some(version), &doc["edits"])?;
        }
    }
    if !seen.contains(&0) || seen.len() < 2 {
        return Err(denied());
    }
    Ok(groups)
}

#[cfg(test)]
#[path = "language_rename_tests.rs"]
mod tests;
