//! Inert, bounded SpreadsheetML projection. Callers own the source snapshot,
//! authorization, privacy policy and cancellation. This module never opens a
//! path, executes a formula or sends the package to an extension.
mod book;
mod cells;
pub(crate) mod csv;
mod package;
pub(crate) use package::inventory::checked_inventory;
#[cfg(test)]
mod tests;
pub(crate) mod word;
mod xml;

use serde::Serialize;
use std::collections::BTreeMap;
use zeroize::Zeroizing;

pub(crate) const MAX_FILE: usize = 4 * 1024 * 1024;
const MAX_PART: usize = 2 * 1024 * 1024;
const MAX_EXPANDED: usize = 8 * 1024 * 1024;
const MAX_SHEETS: u32 = 10;
const MAX_TEXT: usize = 16 * 1024;
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
type Parts = BTreeMap<String, Zeroizing<Vec<u8>>>;
type Result<T> = std::result::Result<T, Unsupported>;
#[derive(Debug)]
pub(crate) struct Unsupported;

fn encoded(text: &str) -> bool {
    text.as_bytes().windows(7).any(|b| {
        b[0] == b'_'
            && b[1].eq_ignore_ascii_case(&b'x')
            && b[6] == b'_'
            && b[2..6].iter().all(u8::is_ascii_hexdigit)
    })
}

fn ensure(ok: bool) -> Result<()> {
    ok.then_some(()).ok_or(Unsupported)
}
fn number(raw: &str, max: u32, zero: bool) -> Result<u32> {
    ensure(!raw.is_empty() && raw.len() <= 10 && raw.bytes().all(|b| b.is_ascii_digit()))?;
    let n = raw.parse::<u32>().map_err(|_| Unsupported)?;
    ensure(n <= max && (n > 0 || zero) && n.to_string() == raw)?;
    Ok(n)
}
fn part<'a>(parts: &'a Parts, name: &str) -> Result<&'a [u8]> {
    parts.get(name).map(|b| b.as_slice()).ok_or(Unsupported)
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Sheet {
    pub index: u32,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Address {
    row: u32,
    col: u32,
}
impl Address {
    fn parse(value: &str) -> Result<Self> {
        ensure(value.is_ascii() && (2..=10).contains(&value.len()))?;
        let n = value.bytes().take_while(u8::is_ascii_uppercase).count();
        ensure((1..=3).contains(&n))?;
        let col = value
            .bytes()
            .take(n)
            .fold(0u32, |v, b| v * 26 + u32::from(b - b'A' + 1));
        ensure(col <= 16384)?;
        Ok(Self {
            row: number(&value[n..], 1048576, false)?,
            col,
        })
    }
    fn name(self) -> String {
        let mut n = self.col;
        let mut col = String::new();
        while n > 0 {
            n -= 1;
            col.insert(0, char::from(b'A' + (n % 26) as u8));
            n /= 26;
        }
        format!("{col}{}", self.row)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    start: Address,
    end: Address,
}

impl Area {
    pub(crate) fn parse(value: &str) -> Result<Self> {
        ensure(value.len() <= 21)?;
        let (a, b) = if let Some((a, b)) = value.split_once(':') {
            ensure(a != b)?;
            (a, b)
        } else {
            (value, value)
        };
        let start = Address::parse(a)?;
        let end = Address::parse(b)?;
        ensure(
            start.row <= end.row
                && start.col <= end.col
                && end.row - start.row < 20
                && end.col - start.col < 8,
        )?;
        Ok(Self { start, end })
    }
    pub(crate) fn width(&self) -> u32 {
        self.end.col - self.start.col + 1
    }
    pub(crate) fn height(&self) -> u32 {
        self.end.row - self.start.row + 1
    }
    fn contains(self, p: Address) -> bool {
        (self.start.row..=self.end.row).contains(&p.row)
            && (self.start.col..=self.end.col).contains(&p.col)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Kind {
    Text,
    Number,
    Boolean,
    Blank,
}

#[derive(Serialize)]
pub(crate) struct Cell {
    pub address: String,
    pub kind: Kind,
    pub value: String,
}
impl Drop for Cell {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.value.zeroize();
    }
}

pub(crate) fn inspect(raw: &[u8], live: &dyn Fn() -> bool) -> Result<Vec<Sheet>> {
    let parts = package::open(raw, live)?;
    let meta = book::metadata(&parts, live)?;
    Ok(meta.into_values().map(|(sheet, _)| sheet).collect())
}

pub(crate) fn project(
    raw: &[u8],
    target: &Sheet,
    area: Area,
    live: &dyn Fn() -> bool,
) -> Result<Vec<Cell>> {
    let parts = package::open(raw, live)?;
    let sheets = book::metadata(&parts, live)?;
    let (actual, path) = sheets.get(&target.index).ok_or(Unsupported)?;
    ensure(live() && actual == target)?;
    cells::project(&parts, path, area, live)
}

// Compare only two already resolved visible sheets in one immutable package.
// Neither sheet selection can introduce a second path or package.
pub(crate) fn project_pair(
    raw: &[u8],
    left: &Sheet,
    right: &Sheet,
    area: Area,
    live: &dyn Fn() -> bool,
) -> Result<(Vec<Cell>, Vec<Cell>)> {
    ensure(live() && left.index != right.index && !left.name.eq_ignore_ascii_case(&right.name))?;
    let parts = package::open(raw, live)?;
    let sheets = book::metadata(&parts, live)?;
    let (a, first) = sheets.get(&left.index).ok_or(Unsupported)?;
    let (b, second) = sheets.get(&right.index).ok_or(Unsupported)?;
    ensure(a == left && b == right && first != second && live())?;
    let baseline = cells::project(&parts, first, area, live)?;
    ensure(live())?;
    let compared = cells::project(&parts, second, area, live)?;
    ensure(
        live()
            && baseline.len() == compared.len()
            && baseline
                .iter()
                .zip(&compared)
                .all(|(l, r)| l.address == r.address),
    )?;
    Ok((baseline, compared))
}
