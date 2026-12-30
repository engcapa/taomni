//! Fixed relationships and content types for small, text-only DOCX files.
//! No path resolution. Even the inert, empty bibliography shipped by common
//! producers is optional and has one exact spelling, parent and binding.
use super::*;
use std::collections::BTreeSet;

const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006/relationships/metadata";
const PREFIX: &str = "application/vnd.openxmlformats-officedocument.";
const BIB: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
const ROOT: &str = "_rels/.rels";
const DOC: &str = "word/_rels/document.xml.rels";
const CUSTOM: &str = "customXml/_rels/item1.xml.rels";

// archive path, owner, literal target, relationship type suffix, MIME suffix
type Part = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);
const ITEMS: &[Part] = &[
    (
        MAIN_PATH,
        ROOT,
        MAIN_PATH,
        "officeDocument",
        "wordprocessingml.document.main+xml",
    ),
    (
        "docProps/core.xml",
        ROOT,
        "docProps/core.xml",
        "core-properties",
        "application/vnd.openxmlformats-package.core-properties+xml",
    ),
    (
        "docProps/app.xml",
        ROOT,
        "docProps/app.xml",
        "extended-properties",
        "extended-properties+xml",
    ),
    (
        "docProps/thumbnail.jpeg",
        ROOT,
        "docProps/thumbnail.jpeg",
        "thumbnail",
        "image/jpeg",
    ),
    (
        "word/styles.xml",
        DOC,
        "styles.xml",
        "styles",
        "wordprocessingml.styles+xml",
    ),
    (
        "word/stylesWithEffects.xml",
        DOC,
        "stylesWithEffects.xml",
        "stylesWithEffects",
        "application/vnd.ms-word.stylesWithEffects+xml",
    ),
    (
        "word/numbering.xml",
        DOC,
        "numbering.xml",
        "numbering",
        "wordprocessingml.numbering+xml",
    ),
    (
        "word/settings.xml",
        DOC,
        "settings.xml",
        "settings",
        "wordprocessingml.settings+xml",
    ),
    (
        "word/webSettings.xml",
        DOC,
        "webSettings.xml",
        "webSettings",
        "wordprocessingml.webSettings+xml",
    ),
    (
        "word/fontTable.xml",
        DOC,
        "fontTable.xml",
        "fontTable",
        "wordprocessingml.fontTable+xml",
    ),
    (
        "word/theme/theme1.xml",
        DOC,
        "theme/theme1.xml",
        "theme",
        "theme+xml",
    ),
    (
        "word/header1.xml",
        DOC,
        "header1.xml",
        "header",
        "wordprocessingml.header+xml",
    ),
    (
        "word/footer1.xml",
        DOC,
        "footer1.xml",
        "footer",
        "wordprocessingml.footer+xml",
    ),
    (
        "customXml/item1.xml",
        DOC,
        "../customXml/item1.xml",
        "customXml",
        "application/xml",
    ),
    (
        "customXml/itemProps1.xml",
        CUSTOM,
        "itemProps1.xml",
        "customXmlProps",
        "customXmlProperties+xml",
    ),
];

pub(super) fn supported(name: &str) -> bool {
    matches!(name, "[Content_Types].xml" | ROOT | DOC | CUSTOM)
        || ITEMS.iter().any(|role| name == role.0)
}

fn control(
    parts: &Parts,
    path: &str,
    name: &str,
    ns: &str,
    live: &dyn Fn() -> bool,
) -> Result<Node> {
    let bytes = part(parts, path)?;
    ensure(bytes.len() <= 65536)?;
    let root = xml::tree(bytes, Some((name, ns)), live)?;
    root.only_attrs(&[])?;
    root.container()?;
    ensure(root.children.len() <= 32)?;
    for item in &root.children {
        ensure(item.plain()?.is_empty())?;
    }
    Ok(root)
}

fn types(parts: &Parts, live: &dyn Fn() -> bool) -> Result<()> {
    let root = control(parts, "[Content_Types].xml", "Types", TYPES, live)?;
    let mut defaults = BTreeMap::new();
    let mut overrides = BTreeMap::new();
    for node in &root.children {
        let mime = node.required("ContentType")?;
        match node.tag.as_str() {
            "Default" => {
                node.only_attrs(&["Extension", "ContentType"])?;
                let ext = node.required("Extension")?;
                let expected = match ext {
                    "xml" => "application/xml",
                    "rels" => "application/vnd.openxmlformats-package.relationships+xml",
                    "jpeg" if parts.contains_key("docProps/thumbnail.jpeg") => "image/jpeg",
                    _ => return Err(Unsupported),
                };
                ensure(mime == expected && defaults.insert(ext, mime).is_none())?;
            }
            "Override" => {
                node.only_attrs(&["PartName", "ContentType"])?;
                let name = node
                    .required("PartName")?
                    .strip_prefix('/')
                    .ok_or(Unsupported)?;
                ensure(
                    parts.contains_key(name)
                        && ITEMS.iter().any(|v| v.0 == name)
                        && overrides.insert(name, mime).is_none(),
                )?;
            }
            _ => return Err(Unsupported),
        }
    }
    ensure(defaults.contains_key("xml") && defaults.contains_key("rels"))?;
    for &(name, _, _, _, suffix) in ITEMS {
        if parts.contains_key(name) {
            let expected = if suffix.contains('/') {
                suffix.to_owned()
            } else {
                format!("{PREFIX}{suffix}")
            };
            let (_, ext) = name.rsplit_once('.').ok_or(Unsupported)?;
            let mime = overrides.get(name).or_else(|| defaults.get(ext)).copied();
            ensure(mime == Some(expected.as_str()))?;
        }
    }
    Ok(())
}

fn edges(parts: &Parts, path: &str, live: &dyn Fn() -> bool) -> Result<BTreeMap<String, String>> {
    let root = control(parts, path, "Relationships", RELS, live)?;
    let mut targets = BTreeSet::new();
    let mut roles = BTreeMap::new();
    for node in &root.children {
        ensure(node.tag == "Relationship")?;
        node.only_attrs(&["Id", "Type", "Target"])?;
        let id = node.required("Id")?;
        number(id.strip_prefix("rId").ok_or(Unsupported)?, 65535, false)?;
        let dest = node.required("Target")?;
        let &(name, _, _, role, _) = ITEMS
            .iter()
            .find(|e| e.1 == path && e.2 == dest)
            .ok_or(Unsupported)?;
        let prefix = match role {
            "thumbnail" | "core-properties" => PACKAGE,
            "stylesWithEffects" => "http://schemas.microsoft.com/office/2007/relationships",
            _ => REL,
        };
        ensure(
            node.required("Type")? == format!("{prefix}/{role}")
                && parts.contains_key(name)
                && targets.insert(name)
                && roles.insert(id.to_owned(), role.to_owned()).is_none(),
        )?;
    }
    for &(name, parent, _, _, _) in ITEMS {
        if parent == path {
            ensure(parts.contains_key(name) == targets.contains(name))?;
        }
    }
    Ok(roles)
}

pub(super) fn document(parts: &Parts, live: &dyn Fn() -> bool) -> Result<Node> {
    types(parts, live)?;
    edges(parts, ROOT, live)?;
    let refs = edges(parts, DOC, live)?;
    let bib = parts.contains_key("customXml/item1.xml");
    ensure(
        bib == parts.contains_key(CUSTOM) && bib == parts.contains_key("customXml/itemProps1.xml"),
    )?;
    if bib {
        edges(parts, CUSTOM, live)?;
    }
    for (name, bytes) in parts {
        if !name.ends_with(".xml") || matches!(name.as_str(), MAIN_PATH | "[Content_Types].xml") {
            continue;
        }
        let node = xml::tree(bytes, None, live)?;
        if name == "customXml/item1.xml" {
            ensure(
                node.tag == "b:Sources"
                    && node.required("xmlns:b")? == BIB
                    && node.plain()?.is_empty(),
            )?;
        }
        let (tag, attribute, namespace) = match name.as_str() {
            "word/styles.xml" | "word/stylesWithEffects.xml" => ("w:styles", "xmlns:w", WORD),
            "word/settings.xml" => ("w:settings", "xmlns:w", WORD),
            "word/webSettings.xml" => ("w:webSettings", "xmlns:w", WORD),
            "word/numbering.xml" => ("w:numbering", "xmlns:w", WORD),
            "word/header1.xml" => ("w:hdr", "xmlns:w", WORD),
            "word/footer1.xml" => ("w:ftr", "xmlns:w", WORD),
            "word/fontTable.xml" => ("w:fonts", "xmlns:w", WORD),
            "word/theme/theme1.xml" => (
                "a:theme",
                "xmlns:a",
                "http://schemas.openxmlformats.org/drawingml/2006/main",
            ),
            "docProps/app.xml" => (
                "Properties",
                "xmlns",
                "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties",
            ),
            "docProps/core.xml" => (
                "cp:coreProperties",
                "xmlns:cp",
                "http://schemas.openxmlformats.org/package/2006/metadata/core-properties",
            ),
            "customXml/item1.xml" => ("b:Sources", "xmlns:b", BIB),
            "customXml/itemProps1.xml" => (
                "ds:datastoreItem",
                "xmlns:ds",
                "http://schemas.openxmlformats.org/officeDocument/2006/customXml",
            ),
            _ => return Err(Unsupported),
        };
        ensure(node.tag == tag && node.required(attribute)? == namespace)?;
        validate_nodes(&node, true, false, &refs)?;
    }
    let main = xml::tree(part(parts, MAIN_PATH)?, None, live)?;
    ensure(
        main.tag == "w:document"
            && main.required("xmlns:w")? == WORD
            && main.attr("xmlns:r").is_none_or(|n| n == REL),
    )?;
    validate_nodes(&main, true, true, &refs)?;
    Ok(main)
}
