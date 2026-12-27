//! Inert, bounded projection of direct WordprocessingML body paragraph runs.
//! Not a Word renderer: layout, styles, tables, drawing/text boxes, headers,
//! comments, fields, hyperlinks and other package parts are never returned.
use super::contract::{ErrorCode, OrchestrationError};
use quick_xml::{
    NsReader,
    events::{BytesStart, Event},
    name::ResolveResult,
};
use std::{
    collections::HashSet,
    io::{Cursor, Read},
};

pub(super) const MAX_DOCX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_XML_BYTES: u64 = 2 * 1024 * 1024;
const MAX_PACKAGE_XML: u64 = 64 * 1024;
const MAX_ENTRIES: usize = 512;
const MAX_DEPTH: usize = 64;
const MAX_TEXT_BYTES: usize = 128 * 1024;
const TYPES: &[u8] = b"http://schemas.openxmlformats.org/package/2006/content-types";
const RELS: &[u8] = b"http://schemas.openxmlformats.org/package/2006/relationships";
const WORD: &[u8] = b"http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const MAIN_TYPE: &[u8] =
    b"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
const MAIN_REL: &[u8] =
    b"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.docxInvalid")
}
fn limit() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.outputTooLarge")
}

pub(super) struct Projection {
    pub content: String,
    pub paragraphs: usize,
    pub omitted_paragraphs: usize,
    pub omitted_body_blocks: usize,
}

type Package = zip::ZipArchive<Cursor<Vec<u8>>>;
fn member(package: &mut Package, index: usize, cap: u64) -> Result<Vec<u8>, OrchestrationError> {
    let entry = package.by_index(index).map_err(|_| invalid())?;
    let declared = entry.size();
    if entry.is_dir() || entry.is_symlink() || entry.encrypted() {
        return Err(invalid());
    }
    if declared > cap {
        return Err(limit());
    }
    let mut bytes = Vec::new();
    entry
        .take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    if bytes.len() as u64 > cap {
        return Err(limit());
    }
    if bytes.len() as u64 != declared {
        return Err(invalid());
    }
    Ok(bytes)
}

pub(super) fn project(bytes: Vec<u8>) -> Result<Projection, OrchestrationError> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_DOCX_BYTES {
        return Err(limit());
    }
    let mut package = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid())?;
    if package.len() > MAX_ENTRIES {
        return Err(limit());
    }
    let mut seen = HashSet::new();
    let (mut types, mut rels, mut document) = (None, None, None);
    for i in 0..package.len() {
        let entry = package.by_index(i).map_err(|_| invalid())?;
        let name = entry.name().map_err(|_| invalid())?;
        let folded = name.trim_end_matches('/').to_ascii_lowercase();
        if name.len() > 512
            || name.contains(['\\', ':', '\0'])
            || name.chars().any(char::is_control)
            || name
                .trim_end_matches('/')
                .split('/')
                .any(|p| p.is_empty() || p == "." || p == "..")
            || !seen.insert(folded.clone())
            || entry.is_symlink()
            || entry.encrypted()
            || folded == "word/vbaproject.bin"
            || folded == "word/vbadata.xml"
        {
            return Err(invalid());
        }
        match name.as_ref() {
            "[Content_Types].xml" => types = Some(i),
            "_rels/.rels" => rels = Some(i),
            "word/document.xml" => document = Some(i),
            _ => {}
        }
    }
    let types = member(&mut package, types.ok_or_else(invalid)?, MAX_PACKAGE_XML)?;
    verify_package_xml(&types, true)?;
    let rels = member(&mut package, rels.ok_or_else(invalid)?, MAX_PACKAGE_XML)?;
    verify_package_xml(&rels, false)?;
    let document = member(&mut package, document.ok_or_else(invalid)?, MAX_XML_BYTES)?;
    project_body(&document)
}

fn attr(node: &BytesStart<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, OrchestrationError> {
    // The expected OPC attributes are unqualified literal ASCII. The full
    // iterator validates duplicate attribute names; no entity expansion.
    let mut result = None;
    for attr in node.attributes() {
        let attr = attr.map_err(|_| invalid())?;
        if attr.key.as_ref() == key {
            result = Some(attr.value.into_owned());
        }
    }
    Ok(result)
}
fn bound(namespace: &ResolveResult<'_>, expected: &[u8]) -> bool {
    matches!(namespace, ResolveResult::Bound(ns) if ns.as_ref() == expected)
}

fn verify_package_xml(bytes: &[u8], content_types: bool) -> Result<(), OrchestrationError> {
    let xml = std::str::from_utf8(bytes).map_err(|_| invalid())?;
    let mut reader = NsReader::from_str(xml);
    let (ns, root_name) = if content_types {
        (TYPES, b"Types".as_slice())
    } else {
        (RELS, b"Relationships".as_slice())
    };
    let (mut root, mut depth, mut found, mut declared) = (false, 0usize, false, false);
    loop {
        let (name_space, event) = reader.read_resolved_event().map_err(|_| invalid())?;
        match event {
            Event::Start(ref node) | Event::Empty(ref node) => {
                if !bound(&name_space, ns) || depth > 1 {
                    return Err(invalid());
                }
                if depth == 0 {
                    if root
                        || node.local_name().as_ref() != root_name
                        || matches!(event, Event::Empty(_))
                    {
                        return Err(invalid());
                    }
                    root = true;
                } else if content_types {
                    match node.local_name().as_ref() {
                        b"Override"
                            if attr(node, b"PartName")?.as_deref()
                                == Some(b"/word/document.xml") =>
                        {
                            if found || attr(node, b"ContentType")?.as_deref() != Some(MAIN_TYPE) {
                                return Err(invalid());
                            }
                            found = true;
                        }
                        b"Override" | b"Default" => {}
                        _ => return Err(invalid()),
                    }
                } else if node.local_name().as_ref() == b"Relationship" {
                    if attr(node, b"Type")?.as_deref() == Some(MAIN_REL) {
                        let target = attr(node, b"Target")?;
                        if found
                            || !matches!(
                                target.as_deref(),
                                Some(b"word/document.xml" | b"/word/document.xml")
                            )
                            || !matches!(
                                attr(node, b"TargetMode")?.as_deref(),
                                None | Some(b"Internal")
                            )
                        {
                            return Err(invalid());
                        }
                        found = true;
                    }
                } else {
                    return Err(invalid());
                }
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                }
            }
            Event::End(_) => depth = depth.checked_sub(1).ok_or_else(invalid)?,
            Event::Text(t) if t.iter().all(u8::is_ascii_whitespace) => {}
            Event::Comment(_) => {}
            Event::Decl(d) if !root && !declared => {
                declared = true;
                if d.encoding()
                    .transpose()
                    .map_err(|_| invalid())?
                    .is_some_and(|v| !v.eq_ignore_ascii_case(b"UTF-8"))
                {
                    return Err(invalid());
                }
            }
            Event::Eof if found && root && depth == 0 => return Ok(()),
            _ => return Err(invalid()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tag {
    Document,
    Body,
    Paragraph,
    Run,
    RunProps,
    Text,
    Tab,
    Break,
    Hidden,
    Field,
    Section,
    Other,
}
fn tag(namespace: &ResolveResult<'_>, name: &[u8]) -> Tag {
    if !bound(namespace, WORD) {
        return Tag::Other;
    }
    match name {
        b"document" => Tag::Document,
        b"body" => Tag::Body,
        b"p" => Tag::Paragraph,
        b"r" => Tag::Run,
        b"rPr" => Tag::RunProps,
        b"t" => Tag::Text,
        b"tab" => Tag::Tab,
        b"br" | b"cr" => Tag::Break,
        b"vanish" | b"webHidden" | b"specVanish" => Tag::Hidden,
        b"fldChar" | b"instrText" | b"fldSimple" => Tag::Field,
        b"sectPr" => Tag::Section,
        _ => Tag::Other,
    }
}
const PARAGRAPH: &[Tag] = &[Tag::Document, Tag::Body, Tag::Paragraph];
const RUN: &[Tag] = &[Tag::Document, Tag::Body, Tag::Paragraph, Tag::Run];
const TEXT: &[Tag] = &[
    Tag::Document,
    Tag::Body,
    Tag::Paragraph,
    Tag::Run,
    Tag::Text,
];
const RUN_PROPS: &[Tag] = &[
    Tag::Document,
    Tag::Body,
    Tag::Paragraph,
    Tag::Run,
    Tag::RunProps,
];
fn push(out: &mut String, text: &str) -> Result<(), OrchestrationError> {
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
    {
        return Err(invalid());
    }
    if out.len().saturating_add(text.len()) > MAX_TEXT_BYTES {
        return Err(limit());
    }
    out.push_str(text);
    Ok(())
}

fn project_body(bytes: &[u8]) -> Result<Projection, OrchestrationError> {
    let xml = std::str::from_utf8(bytes).map_err(|_| invalid())?;
    let mut reader = NsReader::from_str(xml);
    let mut stack = Vec::new();
    let (mut root, mut body, mut declared) = (false, false, false);
    let (mut hidden, mut incomplete) = (false, false);
    let (mut paragraph, mut run) = (String::new(), String::new());
    let mut projection = Projection {
        content: String::new(),
        paragraphs: 0,
        omitted_paragraphs: 0,
        omitted_body_blocks: 0,
    };
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(|_| invalid())?;
        match event {
            Event::Start(ref node) | Event::Empty(ref node) => {
                if stack.len() >= MAX_DEPTH {
                    return Err(limit());
                }
                if matches!(namespace, ResolveResult::Unknown(_)) || stack.as_slice() == TEXT {
                    return Err(invalid());
                }
                let current = tag(&namespace, node.local_name().as_ref());
                // Reject duplicated XML attribute names even for ignored parts.
                for attribute in node.attributes() {
                    attribute.map_err(|_| invalid())?;
                }
                if stack.is_empty() {
                    if root || current != Tag::Document || matches!(event, Event::Empty(_)) {
                        return Err(invalid());
                    }
                    root = true;
                } else if stack.as_slice() == [Tag::Document] && current == Tag::Body {
                    if body {
                        return Err(invalid());
                    }
                    body = true;
                } else if stack.as_slice() == [Tag::Document, Tag::Body] {
                    if current == Tag::Paragraph {
                        paragraph.clear();
                        incomplete = false;
                    } else if current != Tag::Section {
                        projection.omitted_body_blocks += 1;
                    }
                } else if stack.as_slice() == PARAGRAPH {
                    if current == Tag::Run {
                        run.clear();
                        hidden = false;
                    } else if current == Tag::Field
                        || (current == Tag::Other
                            && (!bound(&namespace, WORD) || node.local_name().as_ref() != b"pPr"))
                    {
                        // Do not silently concatenate across hyperlinks, fields,
                        // tracked changes or other inline wrappers.
                        incomplete = true;
                    }
                } else if stack.as_slice() == RUN {
                    match current {
                        Tag::Tab => push(&mut run, "\t")?,
                        Tag::Break => push(&mut run, "\n")?,
                        Tag::Field => incomplete = true,
                        Tag::Text | Tag::RunProps => {}
                        _ => incomplete = true,
                    }
                } else if stack.as_slice() == RUN_PROPS && current == Tag::Hidden {
                    hidden = true;
                }
                if matches!(event, Event::Start(_)) {
                    stack.push(current);
                } else if stack.as_slice() == [Tag::Document, Tag::Body]
                    && current == Tag::Paragraph
                {
                    push(&mut projection.content, "\n")?;
                    projection.paragraphs += 1;
                }
            }
            Event::End(_) => {
                if stack.as_slice() == RUN {
                    if hidden {
                        incomplete = true;
                    } else {
                        push(&mut paragraph, &run)?;
                    }
                } else if stack.as_slice() == PARAGRAPH {
                    if incomplete {
                        projection.omitted_paragraphs += 1;
                    } else {
                        push(&mut projection.content, &paragraph)?;
                        push(&mut projection.content, "\n")?;
                        projection.paragraphs += 1;
                    }
                }
                stack.pop().ok_or_else(invalid)?;
            }
            Event::Text(t) => {
                if stack.as_slice() == TEXT {
                    let decoded = t.decode().map_err(|_| invalid())?;
                    push(&mut run, &decoded)?;
                } else if stack.is_empty() && !t.iter().all(u8::is_ascii_whitespace) {
                    return Err(invalid());
                }
            }
            Event::GeneralRef(reference) => {
                let decoded = reference.decode().map_err(|_| invalid())?;
                let escaped = format!("&{decoded};");
                let decoded = quick_xml::escape::unescape(&escaped).map_err(|_| invalid())?;
                if stack.as_slice() == TEXT {
                    push(&mut run, &decoded)?;
                } else if stack.is_empty() {
                    return Err(invalid());
                }
            }
            Event::Comment(_) => {}
            Event::Decl(d) if !root && !declared => {
                declared = true;
                if d.encoding()
                    .transpose()
                    .map_err(|_| invalid())?
                    .is_some_and(|v| !v.eq_ignore_ascii_case(b"UTF-8"))
                {
                    return Err(invalid());
                }
            }
            Event::Eof if root && body && stack.is_empty() => return Ok(projection),
            _ => return Err(invalid()),
        }
    }
}
