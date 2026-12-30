//! Direct worksheet values only. Check structural visibility of every
//! intersecting row and column, including empty positions in the rectangle.
use super::xml::{Node, tree};
use super::*;
use std::collections::BTreeSet;

fn off(node: &Node, key: &str) -> bool {
    matches!(node.attr(key), None | Some("0" | "false"))
}
fn zero(node: &Node, key: &str) -> bool {
    matches!(node.attr(key), None | Some("0"))
}
fn dimension(node: &Node, key: &str) -> bool {
    node.attr(key)
        .is_none_or(|s| decimal(s) && s.parse::<f64>().is_ok_and(|v| v.is_finite() && v >= 1.0))
}

pub(super) fn plain_default_style(root: &Node) -> Result<()> {
    // Even an unstyled cell inherits the first XF. A non-General number
    // format can conceal its raw value or turn it into a date on display.
    for part in ["cellXfs", "cellStyleXfs"] {
        let group = root.one(part)?;
        let first = group.children.first().ok_or(Unsupported)?;
        ensure(
            first.tag == "xf"
                && first.plain()?.is_empty()
                && group.children.len() == number(group.required("count")?, 4096, false)? as usize,
        )?;
        first.only_attrs(&["numFmtId", "fontId", "fillId", "borderId", "xfId"])?;
        ensure(first.attrs.values().all(|v| v == "0"))?;
    }
    for child in &root.children {
        if child.tag == "numFmts" {
            for f in &child.children {
                ensure(f.tag == "numFmt" && number(f.required("numFmtId")?, 65535, false)? >= 164)?;
            }
        }
    }
    Ok(())
}

fn strings(parts: &Parts, live: &dyn Fn() -> bool) -> Result<Vec<Zeroizing<String>>> {
    let Some(bytes) = parts.get("xl/sharedStrings.xml") else {
        return Ok(vec![]);
    };
    let root = tree(bytes, Some(("sst", MAIN)), live)?;
    root.container()?;
    root.only_attrs(&["count", "uniqueCount"])?;
    ensure(root.children.len() <= 8192)?;
    if let Some(count) = root.attr("uniqueCount") {
        ensure(number(count, 8192, true)? as usize == root.children.len())?;
    }
    let mut result = Vec::new();
    for node in root.children {
        ensure(node.tag == "si" && node.children.len() == 1)?;
        node.container()?;
        node.only_attrs(&[])?;
        let text = node.one("t")?;
        text.only_attrs(&["xml:space"])?;
        result.push(Zeroizing::new(text.plain()?.to_owned()));
    }
    Ok(result)
}

fn columns(node: &Node, area: Area) -> Result<()> {
    node.container()?;
    let mut prior = 0;
    for col in &node.children {
        ensure(col.tag == "col" && col.plain()?.is_empty())?;
        col.only_attrs(&[
            "min",
            "max",
            "hidden",
            "width",
            "style",
            "bestFit",
            "customWidth",
            "outlineLevel",
            "collapsed",
        ])?;
        let first = number(col.required("min")?, 16384, false)?;
        let last = number(col.required("max")?, 16384, false)?;
        ensure(first > prior && last >= first)?;
        prior = last;
        if first <= area.end.col && last >= area.start.col {
            ensure(
                off(col, "hidden")
                    && off(col, "collapsed")
                    && zero(col, "outlineLevel")
                    && zero(col, "style")
                    && dimension(col, "width"),
            )?;
        }
    }
    Ok(())
}

fn visible(node: &Node, area: Area) -> Result<()> {
    ensure(node.tag == "worksheet")?;
    node.container()?;
    node.only_attrs(&[])?;
    let mut ids = BTreeSet::new();
    for child in &node.children {
        ensure(ids.insert(&child.tag))?;
        match child.tag.as_str() {
            "sheetData" | "tableParts" => {}
            "dimension" | "pageMargins" | "printOptions" => ensure(child.plain()?.is_empty())?,
            "sheetViews" => {
                let view = child.one("sheetView")?;
                ensure(
                    child.children.len() == 1
                        && view
                            .attr("showZeros")
                            .is_none_or(|v| v == "1" || v == "true")
                        && view.children.iter().all(|n| {
                            matches!(n.tag.as_str(), "pane" | "selection") && n.children.is_empty()
                        }),
                )?;
            }
            "sheetFormatPr" => {
                ensure(
                    child.plain()?.is_empty()
                        && off(child, "zeroHeight")
                        && dimension(child, "defaultRowHeight")
                        && dimension(child, "defaultColWidth")
                        && dimension(child, "baseColWidth"),
                )?;
            }
            "cols" => columns(child, area)?,
            // No merged ranges, worksheet filters, protection, drawings,
            // conditional formats, data validation or extension overrides.
            _ => return Err(Unsupported),
        }
    }
    Ok(())
}

fn decimal(text: &str) -> bool {
    let raw = text.strip_prefix('-').unwrap_or(text);
    let (int, fraction) = raw
        .split_once('.')
        .map_or((raw, None), |(i, f)| (i, Some(f)));
    !int.is_empty()
        && (int == "0" || !int.starts_with('0'))
        && int.bytes().all(|c| c.is_ascii_digit())
        && fraction.is_none_or(|f| !f.is_empty() && f.bytes().all(|c| c.is_ascii_digit()))
        && int.len() + fraction.map_or(0, str::len) <= 15
}

// Permit a literal scalar arithmetic expression outside the selection.
// Shared, spill, array and other binding attributes are forbidden even
// when their cached cells, anchor or reference lie outside the rectangle.
fn ignored_formula(node: &Node) -> Result<()> {
    node.only_attrs(&[])?;
    let source = node.plain()?;
    ensure(source.len() <= 32)?;
    let (reference, scalar) = source.split_once(['*', '+', '-', '/']).ok_or(Unsupported)?;
    Address::parse(reference)?;
    ensure(decimal(scalar))
}

fn value(cell: &Node, selected: bool, table: &[Zeroizing<String>]) -> Result<(Kind, String)> {
    cell.container()?;
    cell.only_attrs(&["r", "t", "s"])?;
    if selected {
        ensure(zero(cell, "s"))?;
    }
    if cell.children.iter().any(|n| n.tag == "f") {
        ensure(
            !selected
                && cell.children.len() == 2
                && cell.children[0].tag == "f"
                && cell.attr("t").is_none_or(|v| v == "n"),
        )?;
        ignored_formula(cell.one("f")?)?;
        let cache = cell.one("v")?;
        cache.only_attrs(&[])?;
        ensure(decimal(cache.plain()?))?;
        return Ok((Kind::Blank, String::new()));
    }
    if cell.children.is_empty() {
        ensure(cell.attr("t").is_none())?;
        return Ok((Kind::Blank, String::new()));
    }
    ensure(cell.children.len() == 1)?;
    let kind = cell.attr("t").unwrap_or("n");
    let (tag, text) = if kind == "inlineStr" {
        let inline = cell.one("is")?;
        inline.container()?;
        inline.only_attrs(&[])?;
        ensure(inline.children.len() == 1)?;
        let text = inline.one("t")?;
        text.only_attrs(&["xml:space"])?;
        (Kind::Text, text.plain()?)
    } else {
        let v = cell.one("v")?;
        v.only_attrs(&[])?;
        let raw = v.plain()?;
        match kind {
            "n" if decimal(raw) => (Kind::Number, raw),
            "b" if raw == "0" || raw == "1" => {
                (Kind::Boolean, if raw == "1" { "true" } else { "false" })
            }
            "s" => {
                let index = number(raw, 8191, true)? as usize;
                (Kind::Text, table.get(index).ok_or(Unsupported)?.as_str())
            }
            _ => return Err(Unsupported),
        }
    };
    if !selected {
        return Ok((Kind::Blank, String::new()));
    }
    ensure(!text.trim().is_empty() && text.len() <= 256 && !text.chars().any(char::is_control))?;
    if tag == Kind::Text {
        // Avoid spreadsheet escape sequences and instructions disguised as
        // literal cell text. The caller separately applies its privacy policy.
        ensure(!text.trim_start().starts_with(['=', '+', '-', '@']) && !encoded(text))?;
    }
    Ok((tag, text.to_owned()))
}

pub(super) fn project(
    parts: &Parts,
    path: &str,
    area: Area,
    live: &dyn Fn() -> bool,
) -> Result<Vec<Cell>> {
    ensure(live())?;
    let table = strings(parts, live)?;
    let sheet = tree(part(parts, path)?, Some(("worksheet", MAIN)), live)?;
    visible(&sheet, area)?;
    let data = sheet.one("sheetData")?;
    data.container()?;
    data.only_attrs(&[])?;
    let mut cells = BTreeMap::new();
    let mut last = 0;
    let mut total = 0;
    for row in &data.children {
        ensure(live() && row.tag == "row")?;
        row.container()?;
        row.only_attrs(&[
            "r",
            "spans",
            "s",
            "customFormat",
            "ht",
            "hidden",
            "customHeight",
            "outlineLevel",
            "collapsed",
        ])?;
        let n = number(row.required("r")?, 1048576, false)?;
        ensure(n > last)?;
        last = n;
        if (area.start.row..=area.end.row).contains(&n) {
            ensure(
                off(row, "hidden")
                    && off(row, "collapsed")
                    && zero(row, "outlineLevel")
                    && zero(row, "s")
                    && off(row, "customFormat")
                    && dimension(row, "ht"),
            )?;
        }
        let mut col = 0;
        for item in &row.children {
            ensure(item.tag == "c")?;
            let pos = Address::parse(item.required("r")?)?;
            ensure(pos.row == n && pos.col > col)?;
            col = pos.col;
            let selected = area.contains(pos);
            let (kind, value) = value(item, selected, &table)?;
            if selected {
                total += value.len();
                ensure(
                    total <= MAX_TEXT
                        && cells
                            .insert(
                                pos,
                                Cell {
                                    address: pos.name(),
                                    kind,
                                    value,
                                },
                            )
                            .is_none(),
                )?;
            }
        }
    }
    ensure(total > 0 && live())?;
    let mut projection = Vec::new();
    for row in area.start.row..=area.end.row {
        for col in area.start.col..=area.end.col {
            let pos = Address { row, col };
            projection.push(cells.remove(&pos).unwrap_or_else(|| Cell {
                address: pos.name(),
                kind: Kind::Blank,
                value: String::new(),
            }));
        }
    }
    ensure(cells.is_empty())?;
    Ok(projection)
}
