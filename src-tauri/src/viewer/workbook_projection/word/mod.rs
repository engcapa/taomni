//! A DOCX table is a grid of stored literal runs. Do not use workbook
//! relationships, trust rendered layout or intersect Word with Worker grants.
use super::*;
use xml::Node;
mod bindings;
mod grid;
#[cfg(test)]
mod tests;

const MAIN_PATH: &str = "word/document.xml";
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const MAX_TABLES: usize = 8;
const MAX_CELLS: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct Table {
    pub index: u32,
    pub rows: u32,
    pub columns: u32,
}
impl Table {
    pub(crate) fn fits(self, area: Area) -> bool {
        area.end.col <= self.columns && area.end.row <= self.rows
    }
}

fn validate_nodes(
    node: &Node,
    root: bool,
    main: bool,
    refs: &BTreeMap<String, String>,
) -> Result<()> {
    let name = node.tag.rsplit(':').next().ok_or(Unsupported)?;
    if main {
        ensure(node.tag.starts_with("w:") && node.tag.matches(':').count() == 1)?;
    }
    // These elements can change the displayed value, refer to a different
    // data source, hide a run or shift the interpretation of a grid. Reject
    // them in styles and other parts as well, even when named via an alias.
    ensure(
        !matches!(
            name,
            "vanish"
                | "webHidden"
                | "specVanish"
                | "hidden"
                | "hideMark"
                | "bidiVisual"
                | "del"
                | "ins"
                | "moveFrom"
                | "moveTo"
                | "moveFromRangeStart"
                | "moveToRangeStart"
                | "trackRevisions"
                | "fldChar"
                | "fldSimple"
                | "instrText"
                | "delInstrText"
                | "delText"
                | "object"
                | "drawing"
                | "altChunk"
                | "hyperlink"
                | "dataBinding"
                | "sdt"
                | "customXml"
                | "AlternateContent"
                | "attachedTemplate"
                | "subDoc"
                | "vMerge"
                | "hMerge"
                | "gridSpan"
                | "gridBefore"
                | "gridAfter"
                | "cellMerge"
                | "cellDel"
                | "cellIns"
                | "bidi"
                | "rtl"
                | "tblpPr"
                | "trHeight"
                | "numPrChange"
        ) && !name.ends_with("Change"),
    )?;
    for (key, value) in &node.attrs {
        let declaration = key == "xmlns" || key.starts_with("xmlns:");
        ensure(!declaration || root)?;
        ensure(key != "xml:base" && !key.ends_with(":link") && !key.ends_with(":embed"))?;
        if main && !declaration {
            match key.as_str() {
                "r:id" => {
                    let role = match name {
                        "headerReference" => "header",
                        "footerReference" => "footer",
                        _ => return Err(Unsupported),
                    };
                    ensure(refs.get(value).map(String::as_str) == Some(role))?;
                }
                "mc:Ignorable" if root => {}
                "xml:space" => {
                    ensure(name == "t" && matches!(value.as_str(), "preserve" | "default"))?
                }
                _ => ensure(key.starts_with("w:") && key.matches(':').count() == 1)?,
            }
        }
    }
    for child in &node.children {
        if child.tag == "w:tbl" {
            ensure(main && node.tag == "w:body")?;
        }
        if child.tag == "w:body" {
            ensure(main && root && node.tag == "w:document")?;
        }
        validate_nodes(child, false, main, refs)?;
    }
    Ok(())
}

fn open(raw: &[u8], live: &dyn Fn() -> bool) -> Result<Node> {
    let parts = package::open_for(raw, live, bindings::supported)?;
    let document = bindings::document(&parts, live)?;
    document.container()?;
    ensure(document.children.len() == 1 && live())?;
    let body = document.one("w:body")?;
    body.container()?;
    body.only_attrs(&[])?;
    if !document.attrs.contains_key("xmlns:r") {
        ensure(!parts.contains_key("word/header1.xml") && !parts.contains_key("word/footer1.xml"))?;
    }
    Ok(document)
}

fn tables<'a>(doc: &'a Node, live: &dyn Fn() -> bool) -> Result<Vec<(Table, &'a Node)>> {
    let mut selected = Vec::new();
    let mut count = 0usize;
    let body = doc.one("w:body")?;
    for (i, node) in body.children.iter().enumerate() {
        match node.tag.as_str() {
            "w:tbl" => {
                ensure(live() && selected.len() < MAX_TABLES)?;
                let table = grid::size(node, selected.len() as u32 + 1)?;
                count += (table.columns * table.rows) as usize;
                ensure(count <= MAX_CELLS)?;
                selected.push((table, node));
            }
            "w:p" => {}
            "w:sectPr" if i + 1 == body.children.len() => {}
            _ => return Err(Unsupported),
        }
    }
    ensure(live() && !selected.is_empty())?;
    Ok(selected)
}

pub(crate) fn inspect(raw: &[u8], live: &dyn Fn() -> bool) -> Result<Vec<Table>> {
    let doc = open(raw, live)?;
    let mut result = Vec::new();
    for (table, node) in tables(&doc, live)? {
        grid::scan(node, table, None, live)?;
        result.push(table);
    }
    ensure(live())?;
    Ok(result)
}

pub(crate) fn project(
    raw: &[u8],
    target: Table,
    area: Area,
    live: &dyn Fn() -> bool,
) -> Result<Vec<Cell>> {
    ensure(target.fits(area))?;
    let doc = open(raw, live)?;
    let mut result = None;
    for (table, node) in tables(&doc, live)? {
        let hit = table == target;
        let values = grid::scan(node, table, hit.then_some(area), live)?;
        if hit {
            result = Some(values);
        }
    }
    let values = result.ok_or(Unsupported)?;
    ensure(
        live()
            && values.len() == (area.height() * area.width()) as usize
            && values.iter().any(|v| v.kind == Kind::Text),
    )?;
    Ok(values)
}
