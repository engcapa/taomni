//! A storage projection, not a layout engine. A complete regular grid,
//! unit cells and single ordinary paragraphs are required in every table.
use super::*;

pub(super) fn size(node: &Node, index: u32) -> Result<Table> {
    node.container()?;
    node.only_attrs(&[])?;
    let head = node.children.first().ok_or(Unsupported)?;
    let offset = usize::from(head.tag == "w:tblPr");
    if offset != 0 {
        properties(head)?;
    }
    let grid = node.children.get(offset).ok_or(Unsupported)?;
    ensure(grid.tag == "w:tblGrid")?;
    grid.container()?;
    grid.only_attrs(&[])?;
    let n = grid.children.len();
    let rows = node.children.len() - offset - 1;
    ensure((1..=32).contains(&n) && (1..=256).contains(&rows))?;
    for col in &grid.children {
        ensure(col.tag == "w:gridCol" && col.plain()?.is_empty())?;
        col.only_attrs(&["w:w"])?;
        number(col.required("w:w")?, 65535, false)?;
    }
    Ok(Table {
        index,
        rows: rows as u32,
        columns: n as u32,
    })
}

fn properties(node: &Node) -> Result<()> {
    node.only_attrs(&[])?;
    node.container()?;
    let mut seen = std::collections::BTreeSet::new();
    for item in &node.children {
        ensure(seen.insert(item.tag.as_str()) && item.plain()?.is_empty())?;
        match (node.tag.as_str(), item.tag.as_str()) {
            ("w:tblPr", "w:tblStyle") => {
                item.only_attrs(&["w:val"])?;
                ensure(matches!(
                    item.required("w:val")?,
                    "TableGrid" | "TableNormal"
                ))?;
            }
            ("w:tblPr", "w:tblW") | ("w:tcPr", "w:tcW") => {
                item.only_attrs(&["w:type", "w:w"])?;
                match item.required("w:type")? {
                    "auto" if item.required("w:w")? == "0" => {}
                    "dxa" => {
                        number(item.required("w:w")?, 65535, false)?;
                    }
                    _ => return Err(Unsupported),
                }
            }
            ("w:tblPr", "w:tblLook") => item.only_attrs(&[
                "w:val",
                "w:firstColumn",
                "w:firstRow",
                "w:lastColumn",
                "w:lastRow",
                "w:noHBand",
                "w:noVBand",
            ])?,
            ("w:rPr", "w:b" | "w:i" | "w:bCs" | "w:iCs") => item.only_attrs(&["w:val"])?,
            ("w:rPr", "w:lang") => item.only_attrs(&["w:val", "w:bidi", "w:eastAsia"])?,
            ("w:rPr", "w:sz" | "w:szCs") => {
                item.only_attrs(&["w:val"])?;
                ensure(number(item.required("w:val")?, 144, false)? >= 16)?;
            }
            ("w:pPr", "w:jc") => item.only_attrs(&["w:val"])?,
            _ => return Err(Unsupported),
        }
    }
    Ok(())
}

fn paragraph(cell: &Node) -> Result<Zeroizing<String>> {
    cell.only_attrs(&[])?;
    cell.container()?;
    let nodes = &cell.children;
    let p = match nodes.as_slice() {
        [properties_node, p] if properties_node.tag == "w:tcPr" => {
            properties(properties_node)?;
            p
        }
        [p] => p,
        _ => return Err(Unsupported),
    };
    ensure(p.tag == "w:p")?;
    p.only_attrs(&[])?;
    p.container()?;
    let mut text = Zeroizing::new(String::new());
    for (i, run) in p.children.iter().enumerate() {
        if i == 0 && run.tag == "w:pPr" {
            properties(run)?;
            continue;
        }
        ensure(run.tag == "w:r")?;
        run.only_attrs(&[])?;
        run.container()?;
        for (j, t) in run.children.iter().enumerate() {
            if j == 0 && t.tag == "w:rPr" {
                properties(t)?;
                continue;
            }
            ensure(t.tag == "w:t")?;
            t.only_attrs(&["xml:space"])?;
            let value = t.plain()?;
            ensure(
                (value.trim() == value || t.attr("xml:space") == Some("preserve"))
                    && !value.chars().any(char::is_control)
                    && text.len() + value.len() <= 256,
            )?;
            text.push_str(value);
        }
    }
    let raw = text.trim_start();
    ensure(
        !encoded(&text)
            && (text.is_empty() || !raw.is_empty())
            && !raw.starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']),
    )?;
    Ok(text)
}

pub(super) fn scan(
    node: &Node,
    table: Table,
    selection: Option<Area>,
    live: &dyn Fn() -> bool,
) -> Result<Vec<Cell>> {
    let mut output = Vec::new();
    let mut total = 0usize;
    for (i, row) in node.children[node.children.len() - table.rows as usize..]
        .iter()
        .enumerate()
    {
        ensure(live() && row.tag == "w:tr" && row.children.len() == table.columns as usize)?;
        row.only_attrs(&[])?;
        row.container()?;
        for (j, cell) in row.children.iter().enumerate() {
            ensure(cell.tag == "w:tc")?;
            let text = paragraph(cell)?;
            let address = Address {
                row: i as u32 + 1,
                col: j as u32 + 1,
            };
            if selection.is_some_and(|area| area.contains(address)) {
                total += text.len();
                ensure(total <= MAX_TEXT)?;
                output.push(Cell {
                    address: address.name(),
                    kind: if text.is_empty() {
                        Kind::Blank
                    } else {
                        Kind::Text
                    },
                    value: text.to_string(),
                });
            }
        }
    }
    Ok(output)
}
