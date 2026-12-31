//! Strict UTF-8 comma tables. The first record is row 1, including headings.
//! Inspection validates the entire bounded input, but retains no cell values.
//! The descriptor, digest, authorization and release are owned by the broker.
use super::{Address, Area, Cell, Kind, MAX_TEXT, Result, Unsupported, ensure};
use serde::Serialize;
use std::{iter::Peekable, str::Chars};
use zeroize::Zeroizing;

#[cfg(test)]
#[path = "csv_tests.rs"]
mod tests;

pub(crate) const LIMIT: usize = 512 * 1024;
const FIELD: usize = 256;
const ROWS: u32 = 4096;
const COLUMNS: u32 = 64;
const CELLS: u32 = 131072;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Endings {
    None,
    Lf,
    Crlf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Layout {
    rows: u32,
    columns: u32,
    bom: bool,
    endings: Endings,
    #[serde(rename = "maxLines", skip_serializing_if = "Option::is_none")]
    max_lines: Option<u8>,
}

impl Layout {
    pub(crate) fn fits(self, area: Area) -> bool {
        area.end.row <= self.rows && area.end.col <= self.columns
    }
}

pub(crate) fn inspect(raw: &[u8], live: &dyn Fn() -> bool) -> Result<Layout> {
    scan(raw, None, live).map(|(layout, _)| layout)
}

pub(crate) fn project(
    raw: &[u8],
    expected: Layout,
    area: Area,
    live: &dyn Fn() -> bool,
) -> Result<Vec<Cell>> {
    ensure(expected.fits(area))?;
    let (actual, cells) = scan(raw, Some(area), live)?;
    ensure(actual == expected && cells.len() == (area.width() * area.height()) as usize && live())?;
    Ok(cells)
}

fn scan(raw: &[u8], target: Option<Area>, live: &dyn Fn() -> bool) -> Result<(Layout, Vec<Cell>)> {
    ensure((1..=LIMIT).contains(&raw.len()) && live())?;
    let text = std::str::from_utf8(raw).map_err(|_| Unsupported)?;
    let plain = text.strip_prefix('\u{feff}');
    let mut layout = Layout {
        rows: 0,
        columns: 0,
        bom: plain.is_some(),
        endings: Endings::None,
        max_lines: None,
    };
    let mut output = Vec::new();
    let mut size = 0;
    // One iterator for the entire file. Only breaks *outside* a quoted
    // field advance the logical row. An empty record cannot meet the
    // delimiter requirement and a trailing terminator adds no extra row.
    let mut chars = plain.unwrap_or(text).chars().peekable();
    while chars.peek().is_some() {
        ensure(live() && layout.rows < ROWS)?;
        layout.rows += 1;
        let mut col = 0;
        loop {
            col += 1;
            ensure(col <= COLUMNS && layout.rows * col <= CELLS)?;
            let mut value = field(&mut chars, &mut layout)?;
            let address = Address {
                row: layout.rows,
                col,
            };
            if target.is_some_and(|area| area.contains(address)) {
                size += value.len();
                ensure(size <= MAX_TEXT)?;
                output.push(Cell {
                    address: address.name(),
                    kind: if value.is_empty() {
                        Kind::Blank
                    } else {
                        Kind::Text
                    },
                    value: std::mem::take(&mut *value),
                });
            }
            match chars.next() {
                None => break,
                Some(',') => {}
                Some(ch @ ('\n' | '\r')) => {
                    line_break(ch, &mut chars, &mut layout)?;
                    break;
                }
                _ => return Err(Unsupported),
            }
        }
        // Require an explicit delimiter. A one-column text file must not
        // acquire a CSV grant via a misleading extension or locale dialect.
        ensure(col >= 2 && (layout.rows == 1 || layout.columns == col))?;
        layout.columns = col;
    }
    ensure(layout.rows > 0 && live())?;
    Ok((layout, output))
}

fn line_break(ch: char, input: &mut Peekable<Chars<'_>>, layout: &mut Layout) -> Result<()> {
    let kind = match ch {
        '\n' => Endings::Lf,
        '\r' if input.next() == Some('\n') => Endings::Crlf,
        _ => return Err(Unsupported),
    };
    ensure(layout.endings == Endings::None || layout.endings == kind)?;
    layout.endings = kind;
    Ok(())
}

fn field(input: &mut Peekable<Chars<'_>>, layout: &mut Layout) -> Result<Zeroizing<String>> {
    let quoted = input.next_if_eq(&'"').is_some();
    let mut value = Zeroizing::new(String::with_capacity(FIELD));
    let mut lines = 1;
    loop {
        if !quoted && matches!(input.peek().copied(), None | Some(',' | '\n' | '\r')) {
            break;
        }
        let mut ch = input.next().ok_or(Unsupported)?;
        if ch == '"' {
            ensure(quoted)?;
            if input.next_if_eq(&'"').is_none() {
                break;
            }
        } else if matches!(ch, '\n' | '\r') {
            ensure(quoted && lines < 4)?;
            line_break(ch, input, layout)?;
            lines += 1;
            ch = '\n';
        }
        ensure(value.len() + ch.len_utf8() <= FIELD)?;
        value.push(ch);
    }
    ensure(literal(&value))?;
    if lines > 1 {
        layout.max_lines = Some(lines.max(layout.max_lines.unwrap_or(1)));
    }
    Ok(value)
}

pub(crate) fn literal(value: &str) -> bool {
    value.is_empty()
        || (value.len() <= FIELD
            && value.split('\n').count() <= 4
            && value.split('\n').all(line_literal))
}

// Each physical line must independently be an inert, nonempty label
// or unsigned decimal. The entire field still shares the byte limit.
fn line_literal(value: &str) -> bool {
    let s = value.trim_matches(' ');
    if s.is_empty() || s.starts_with('-') {
        return false;
    }
    if let Some((a, b)) = s.split_once('.') {
        return [a, b]
            .into_iter()
            .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit()));
    }
    s.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                ' ' | '一'..='鿿' | ',' | '-' | '_' | '(' | ')' | '"' | '\''
            )
    })
}
