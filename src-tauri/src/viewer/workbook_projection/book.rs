//! Exact internal package graph. Reject URI aliases, unbound or duplicated
//! parts, external targets, macro types, defined names and alternate content.
use super::xml::{Node, tree};
use super::*;
use std::collections::BTreeSet;
const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const BOOK: &str = "xl/workbook.xml";
const ROOT_RELS: &str = "_rels/.rels";
const BOOK_RELS: &str = "xl/_rels/workbook.xml.rels";
const TYPES_FILE: &str = "[Content_Types].xml";
const PROPS: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";

fn numbered(path: &str, prefix: &str, suffix: &str) -> Option<u32> {
    let n = path.strip_prefix(prefix)?.strip_suffix(suffix)?;
    number(n, MAX_SHEETS, false).ok()
}
pub(super) fn worksheet(path: &str) -> bool {
    numbered(path, "xl/worksheets/sheet", ".xml").is_some()
}
fn table(path: &str) -> bool {
    numbered(path, "xl/tables/table", ".xml").is_some()
}
fn companion(path: &str) -> Option<u32> {
    numbered(path, "xl/worksheets/_rels/sheet", ".xml.rels")
}
pub(super) fn supported(name: &str) -> bool {
    matches!(name, TYPES_FILE | ROOT_RELS | BOOK_RELS)
        || companion(name).is_some()
        || mime(name).is_some()
}

fn mime(name: &str) -> Option<&'static str> {
    Some(match name {
        BOOK => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
        "xl/styles.xml" => "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml",
        "xl/sharedStrings.xml" => {
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"
        }
        "xl/theme/theme1.xml" => "application/vnd.openxmlformats-officedocument.theme+xml",
        "docProps/app.xml" => {
            "application/vnd.openxmlformats-officedocument.extended-properties+xml"
        }
        "docProps/core.xml" => "application/vnd.openxmlformats-package.core-properties+xml",
        p if worksheet(p) => {
            "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"
        }
        p if table(p) => "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml",
        _ => return None,
    })
}

fn control(
    parts: &Parts,
    name: &str,
    root: &str,
    ns: &str,
    live: &dyn Fn() -> bool,
) -> Result<Node> {
    let raw = part(parts, name)?;
    ensure(raw.len() <= 128 * 1024)?;
    let result = tree(raw, Some((root, ns)), live)?;
    result.container()?;
    result.only_attrs(&[])?;
    Ok(result)
}

fn types(parts: &Parts, live: &dyn Fn() -> bool) -> Result<()> {
    let all = control(parts, TYPES_FILE, "Types", TYPES, live)?;
    let mut seen = BTreeSet::new();
    let mut defaults = BTreeSet::new();
    for child in &all.children {
        ensure(child.plain()?.is_empty())?;
        let value = child.required("ContentType")?;
        match child.tag.as_str() {
            "Default" => {
                child.only_attrs(&["ContentType", "Extension"])?;
                let ext = child.required("Extension")?;
                ensure(
                    defaults.insert(ext)
                        && matches!(
                            (ext, value),
                            (
                                "rels",
                                "application/vnd.openxmlformats-package.relationships+xml"
                            ) | ("xml", "application/xml")
                        ),
                )?;
            }
            "Override" => {
                child.only_attrs(&["ContentType", "PartName"])?;
                let name = child
                    .required("PartName")?
                    .strip_prefix('/')
                    .ok_or(Unsupported)?;
                ensure(seen.insert(name) && parts.contains_key(name) && mime(name) == Some(value))?;
            }
            _ => return Err(Unsupported),
        }
    }
    ensure(
        defaults.len() == 2
            && parts
                .keys()
                .all(|n| mime(n).is_none() || seen.contains(n.as_str())),
    )
}

#[derive(Default)]
struct Relations {
    sheets: BTreeMap<String, String>,
    tables: BTreeMap<String, BTreeMap<String, String>>,
}

fn relationship(file: &str, target: &str) -> Result<(String, String)> {
    if file == ROOT_RELS {
        let kind = match target {
            BOOK => format!("{REL}/officeDocument"),
            "docProps/app.xml" => format!("{REL}/extended-properties"),
            "docProps/core.xml" => PROPS.to_owned(),
            _ => return Err(Unsupported),
        };
        return Ok((target.to_owned(), kind));
    }
    if file == BOOK_RELS {
        let path = format!("xl/{target}");
        let kind = match path.as_str() {
            "xl/styles.xml" => "styles",
            "xl/sharedStrings.xml" => "sharedStrings",
            "xl/theme/theme1.xml" => "theme",
            p if worksheet(p) => "worksheet",
            _ => return Err(Unsupported),
        };
        return Ok((path, format!("{REL}/{kind}")));
    }
    // A worksheet table has exactly one canonical relative parent step.
    ensure(companion(file).is_some())?;
    let path = format!("xl/{}", target.strip_prefix("../").ok_or(Unsupported)?);
    ensure(table(&path))?;
    Ok((path, format!("{REL}/table")))
}

fn relations(parts: &Parts, live: &dyn Fn() -> bool) -> Result<Relations> {
    let mut seen = BTreeSet::new();
    let mut out = Relations::default();
    ensure(
        parts.contains_key(ROOT_RELS) && parts.contains_key(BOOK_RELS) && parts.contains_key(BOOK),
    )?;
    for file in parts.keys().filter(|n| n.ends_with(".rels")) {
        let root = control(parts, file, "Relationships", RELS, live)?;
        ensure(!root.children.is_empty())?;
        let mut ids = BTreeSet::new();
        for child in &root.children {
            ensure(child.tag == "Relationship" && child.plain()?.is_empty())?;
            child.only_attrs(&["Id", "Type", "Target", "TargetMode"])?;
            let id = child.required("Id")?;
            number(id.strip_prefix("rId").ok_or(Unsupported)?, 65535, false)?;
            let (name, kind) = relationship(file, child.required("Target")?)?;
            ensure(
                ids.insert(id)
                    && parts.contains_key(&name)
                    && seen.insert(name.clone())
                    && child.required("Type")? == kind
                    && child.attr("TargetMode").is_none_or(|v| v == "Internal"),
            )?;
            if worksheet(&name) {
                ensure(out.sheets.insert(id.to_owned(), name).is_none())?;
            } else if let Some(index) = companion(file) {
                let source = format!("xl/worksheets/sheet{index}.xml");
                ensure(parts.contains_key(&source))?;
                let targets = out.tables.entry(source).or_default();
                ensure(targets.insert(id.to_owned(), name).is_none())?;
            }
        }
    }
    ensure(parts.keys().all(|n| mime(n).is_none() || seen.contains(n)))?;
    Ok(out)
}

fn sheets(root: &Node, links: &mut Relations) -> Result<BTreeMap<u32, (Sheet, String)>> {
    let mut book_nodes = BTreeSet::new();
    for part in &root.children {
        ensure(book_nodes.insert(&part.tag))?;
        match part.tag.as_str() {
            "sheets" => part.container()?,
            "fileVersion" | "workbookPr" | "calcPr" => ensure(part.plain()?.is_empty())?,
            "bookViews" => {
                let view = part.one("workbookView")?;
                ensure(
                    part.children.len() == 1
                        && view.plain()?.is_empty()
                        && view.attr("visibility").is_none_or(|s| s == "visible"),
                )?;
            }
            _ => return Err(Unsupported),
        }
    }
    let list = root.one("sheets")?;
    list.only_attrs(&[])?;
    let mut visible = BTreeMap::new();
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    for sheet in &list.children {
        ensure(sheet.tag == "sheet" && sheet.plain()?.is_empty())?;
        sheet.only_attrs(&["name", "sheetId", "r:id", "state"])?;
        let name = sheet.required("name")?;
        let id = number(sheet.required("sheetId")?, 65535, false)?;
        ensure(
            ids.insert(id)
                && names.insert(name.to_lowercase())
                && !encoded(name)
                && name.trim() == name
                && (1..=31).contains(&name.encode_utf16().count())
                && !name.contains(['\\', '/', ':', '?', '*', '[', ']', '<', '>']),
        )?;
        let path = links
            .sheets
            .remove(sheet.required("r:id")?)
            .ok_or(Unsupported)?;
        match sheet.attr("state") {
            None | Some("visible") => {
                let index = visible.len() as u32 + 1;
                visible.insert(
                    index,
                    (
                        Sheet {
                            index,
                            name: name.to_owned(),
                        },
                        path,
                    ),
                );
            }
            Some("hidden" | "veryHidden") => {}
            _ => return Err(Unsupported),
        }
    }
    ensure(links.sheets.is_empty() && !visible.is_empty())?;
    Ok(visible)
}

fn validate_tables(sheet: &Node, mut tables: BTreeMap<String, String>) -> Result<()> {
    let groups = sheet
        .children
        .iter()
        .filter(|x| x.tag == "tableParts")
        .collect::<Vec<_>>();
    if tables.is_empty() {
        return ensure(groups.is_empty());
    }
    ensure(groups.len() == 1)?;
    let children = &groups[0].children;
    ensure(number(groups[0].required("count")?, MAX_SHEETS, false)? as usize == children.len())?;
    for entry in children {
        entry.only_attrs(&["r:id"])?;
        ensure(
            entry.tag == "tablePart"
                && entry.plain()?.is_empty()
                && tables.remove(entry.required("r:id")?).is_some(),
        )?;
    }
    ensure(tables.is_empty())
}

fn inert_table(root: &Node) -> Result<()> {
    root.container()?;
    root.only_attrs(&["id", "name", "displayName", "ref", "totalsRowShown"])?;
    ensure(
        root.attr("totalsRowShown")
            .is_none_or(|x| matches!(x, "0" | "false")),
    )?;
    let columns = root.one("tableColumns")?;
    columns.container()?;
    ensure(
        root.children.len() <= 2
            && number(columns.required("count")?, 16384, false)? as usize == columns.children.len(),
    )?;
    for child in &root.children {
        match child.tag.as_str() {
            "autoFilter" => ensure(
                child.plain()?.is_empty() && child.required("ref")? == root.required("ref")?,
            )?,
            "tableColumns" => {}
            _ => return Err(Unsupported),
        }
    }
    for column in &columns.children {
        column.only_attrs(&["id", "name"])?;
        ensure(column.tag == "tableColumn" && column.plain()?.is_empty())?;
    }
    Ok(())
}

pub(super) fn metadata(
    parts: &Parts,
    live: &dyn Fn() -> bool,
) -> Result<BTreeMap<u32, (Sheet, String)>> {
    types(parts, live)?;
    let mut links = relations(parts, live)?;
    let workbook = control(parts, BOOK, "workbook", MAIN, live)?;
    let visible = sheets(&workbook, &mut links)?;
    // Verify syntax and limits for every part, including those that never
    // contribute text. No hidden strings or formulas leave this module.
    for (name, raw) in parts {
        ensure(live())?;
        match name.as_str() {
            "xl/styles.xml" => {
                cells::plain_default_style(&tree(raw, Some(("styleSheet", MAIN)), live)?)?
            }
            "xl/sharedStrings.xml" => {
                tree(raw, Some(("sst", MAIN)), live)?;
            }
            p if worksheet(p) => {
                let sheet = tree(raw, Some(("worksheet", MAIN)), live)?;
                validate_tables(&sheet, links.tables.remove(p).unwrap_or_default())?;
            }
            p if table(p) => inert_table(&tree(raw, Some(("table", MAIN)), live)?)?,
            "docProps/core.xml" | "docProps/app.xml" | "xl/theme/theme1.xml" => {
                tree(raw, None, live)?;
            }
            _ => {}
        }
    }
    ensure(links.tables.is_empty())?;
    Ok(visible)
}
