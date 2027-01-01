//! A fresh selection for an explicit public Worker plan. Never convert an
//! owner-private ticket, review, decision or result into a public one.
use super::*;
use zeroize::Zeroizing;

pub(in crate::orchestration) struct PublicFile {
    selected: source::Source,
    profile: PathBuf,
    epoch: u64,
}

pub(in crate::orchestration) struct Rectangle {
    pub sheet: viewer::Sheet,
    pub range: String,
    pub cells: Vec<viewer::Cell>,
}

impl PublicFile {
    pub fn new(profile: &Path, path: PathBuf, epoch: u64, live: &dyn Fn() -> bool) -> Result<Self> {
        let selected = source::Source::choose(profile, Selection::Native(path), epoch, live)?;
        selected.read(profile, live)?;
        Ok(Self {
            selected,
            profile: profile.to_owned(),
            epoch,
        })
    }
    pub fn word_table(
        profile: &Path,
        path: PathBuf,
        epoch: u64,
        live: &dyn Fn() -> bool,
    ) -> Result<Self> {
        let selected = source::Source::choose_kind(
            profile,
            Selection::Native(path),
            epoch,
            live,
            Format::WordTable,
        )?;
        selected.read(profile, live)?;
        Ok(Self {
            selected,
            profile: profile.to_owned(),
            epoch,
        })
    }

    pub fn details(&self) -> Value {
        let file = &self.selected;
        match file.kind {
            Format::Workbook => {
                json!({"name":file.name,"bytes":file.size(),"digest":file.digest,"sheets":file.sheets})
            }
            Format::WordTable => {
                json!({"name":file.name,"bytes":file.size(),"digest":file.digest,"tables":file.tables})
            }
            // No public constructor or upload protocol exists for a CSV ticket.
            Format::Csv | Format::FilePair => Value::Null,
        }
    }
    pub fn unchanged(&self) -> Result<()> {
        self.selected.same_object()
    }
    pub fn recheck(&self, live: &dyn Fn() -> bool) -> Result<()> {
        self.selected.read(&self.profile, live).map(drop)
    }
    pub fn pair(
        &self,
        baseline: u32,
        candidate: u32,
        range: String,
        live: &dyn Fn() -> bool,
    ) -> Result<(Rectangle, Rectangle)> {
        if baseline == candidate || !live() {
            return Err(denied());
        }
        let left = self.selected.range(baseline, range.clone())?;
        let right = self.selected.range(candidate, range)?;
        if left.area != right.area || left.area.height() > 8 || left.reference != right.reference {
            return Err(denied());
        }
        let bytes = self.selected.read(&self.profile, live)?;
        let (before, after) =
            viewer::project_pair(&bytes, &left.sheet, &right.sheet, left.area, live)
                .map_err(|_| denied())?;
        drop(bytes);
        let width = left.area.width() as usize;
        let left = self.checked(left, before, live)?;
        let right = self.checked(right, after, live)?;
        // Do not combine two harmless fragments into a label or a key in
        // the paired desktop preview. The Worker will receive neither value.
        let ordered = left
            .cells
            .iter()
            .zip(&right.cells)
            .flat_map(|(a, b)| [a, b])
            .filter(|c| !c.value.is_empty())
            .collect::<Vec<_>>();
        for adjacent in ordered.windows(2) {
            let joined = Zeroizing::new(format!(
                "{}{}",
                adjacent[0].value.trim_end(),
                adjacent[1].value.trim_start()
            ));
            if !live() || !source::permitted(&joined, self.epoch) {
                return Err(denied());
            }
        }
        guard_sequences(&left.cells, Some(&right.cells), width, self.epoch)?;
        if !live() {
            return Err(denied());
        }
        self.unchanged()?;
        Ok((left, right))
    }

    pub fn project(&self, sheet: u32, range: String, live: &dyn Fn() -> bool) -> Result<Rectangle> {
        let target = self.selected.range(sheet, range)?;
        if target.area.height() > 8 {
            return Err(denied());
        }
        let bytes = self.selected.read(&self.profile, live)?;
        let cells =
            viewer::project(&bytes, &target.sheet, target.area, live).map_err(|_| denied())?;
        drop(bytes);
        self.checked(target, cells, live)
    }
    fn checked(
        &self,
        target: Decision,
        cells: Vec<viewer::Cell>,
        live: &dyn Fn() -> bool,
    ) -> Result<Rectangle> {
        self.public_cells(&cells, live)?;
        guard_sequences(&cells, None, target.area.width() as usize, self.epoch)?;
        if !live() {
            return Err(denied());
        }
        self.unchanged()?;
        Ok(Rectangle {
            sheet: target.sheet,
            range: target.reference,
            cells,
        })
    }

    pub fn table(
        &self,
        index: u32,
        reference: &str,
        live: &dyn Fn() -> bool,
    ) -> Result<(viewer::word::Table, Vec<viewer::Cell>)> {
        if self.selected.kind != Format::WordTable || !live() {
            return Err(denied());
        }
        let area = viewer::Area::parse(reference).map_err(|_| denied())?;
        let table = self
            .selected
            .tables
            .iter()
            .find(|t| t.index == index && t.fits(area))
            .copied()
            .ok_or_else(denied)?;
        if area.height() > 8 {
            return Err(denied());
        }
        let raw = self.selected.read(&self.profile, live)?;
        let cells = viewer::word::project(&raw, table, area, live).map_err(|_| denied())?;
        drop(raw);
        Format::WordTable.check_output(&cells, self.epoch)?;
        self.public_cells(&cells, live)?;
        guard_word_text(&cells, area.width() as usize, self.epoch)?;
        if !live() {
            return Err(denied());
        }
        self.unchanged()?;
        Ok((table, cells))
    }

    fn public_cells(&self, cells: &[viewer::Cell], live: &dyn Fn() -> bool) -> Result<()> {
        let mut size = 0;
        for c in cells {
            size += c.value.len();
            let lower = Zeroizing::new(c.value.to_ascii_lowercase());
            if [
                "www.",
                "api_key",
                "api-key",
                "apikey",
                "password",
                "passcode",
                "passphrase",
                "bearer",
                "token",
                "credential",
                "secret",
                "〈",
                "〉",
            ]
            .iter()
            .any(|word| lower.contains(*word))
                || !live()
                || size > 4096
                || !source::permitted(&c.value, self.epoch)
                || c.value.contains(['/', '\\', ':', '%', '`', '|'])
                || c.value
                    .chars()
                    .any(|c| matches!(c, '\u{ff01}'..='\u{ff5e}'))
            {
                return Err(denied());
            }
        }
        // Adjacent labels and values can form an assignment or a contact
        // even when the two cells would pass every per-value filter.
        for pair in cells.windows(2) {
            let joined = Zeroizing::new(format!(
                "{}{}",
                pair[0].value.trim_end(),
                pair[1].value.trim_start()
            ));
            if !source::permitted(&joined, self.epoch) {
                return Err(denied());
            }
        }
        Ok(())
    }
}

// Word accepts only literal text and blanks. Do not widen this contract
// when sharing the text checks with typed spreadsheet cells.
fn guard_word_text(cells: &[viewer::Cell], width: usize, epoch: u64) -> Result<()> {
    if !cells.iter().any(|v| v.kind == viewer::Kind::Text)
        || cells.iter().any(|cell| match cell.kind {
            viewer::Kind::Text => {
                cell.value.trim().is_empty()
                    || cell.value.len() > 256
                    || cell.value.trim_start().starts_with(['=', '+', '-', '@'])
            }
            viewer::Kind::Blank => !cell.value.is_empty(),
            _ => true,
        })
    {
        return Err(denied());
    }
    guard_sequences(cells, None, width, epoch)
}

// Combine text fragments in display order and down each column. Typed
// numbers and booleans are not text, but still undergo the original
// per-cell and adjacent-value checks above.
fn guard_sequences(
    cells: &[viewer::Cell],
    after: Option<&[viewer::Cell]>,
    width: usize,
    epoch: u64,
) -> Result<()> {
    fn joined<'a>(cells: impl Iterator<Item = &'a viewer::Cell>, epoch: u64) -> Result<()> {
        let mut text = Zeroizing::new(String::new());
        let mut previous = Zeroizing::new(String::new());
        for cell in cells.filter(|c| c.kind == viewer::Kind::Text) {
            let plain = Zeroizing::new(
                cell.value
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect::<String>(),
            );
            if !plain.is_empty() {
                previous.push_str(&plain);
                if !source::permitted(&previous, epoch) {
                    return Err(denied());
                }
                previous = plain;
            }
            text.extend(
                cell.value
                    .chars()
                    .filter(|c| c.is_alphanumeric())
                    .map(|c| c.to_ascii_lowercase()),
            );
        }
        let mut digits = 0;
        for c in text.chars() {
            digits = if c.is_numeric() { digits + 1 } else { 0 };
            if digits >= 8 {
                return Err(denied());
            }
        }
        if [
            "password",
            "passcode",
            "passphrase",
            "passwd",
            "bearer",
            "token",
            "secret",
            "credential",
            "privatekey",
            "accesskey",
            "apikey",
            "authorization",
            "密钥",
            "密码",
            "验证码",
            "令牌",
            "口令",
        ]
        .iter()
        .any(|w| text.contains(*w))
        {
            return Err(denied());
        }
        Ok(())
    }
    if !(1..=8).contains(&width)
        || !(1..=64).contains(&cells.len())
        || !cells.len().is_multiple_of(width)
        || cells.len() / width > 8
        || after.is_some_and(|right| {
            right.len() != cells.len()
                || cells.iter().zip(right).any(|(a, b)| a.address != b.address)
        })
    {
        return Err(denied());
    }
    // Select addresses before interleaving the two grids so a column
    // includes both values for each matching address, even across blanks.
    let addresses = cells
        .iter()
        .enumerate()
        .map(|(i, cell)| std::iter::once(cell).chain(after.map(|right| &right[i])));
    joined(addresses.clone().flatten(), epoch)?;
    for col in 0..width {
        joined(addresses.clone().skip(col).step_by(width).flatten(), epoch)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use viewer::{Cell, Kind};
    fn cell(s: &str) -> Cell {
        Cell {
            address: "A1".to_owned(),
            kind: if s.is_empty() {
                Kind::Blank
            } else {
                Kind::Text
            },
            value: s.to_owned(),
        }
    }
    #[test]
    fn r1036_public_docx_blocks_split_private_labels_across_rows_columns_and_blanks() {
        for (left, right) in [
            ("pass", "word"),
            ("A p i", "K e Y"),
            ("口", "令"),
            ("1234", "5678"),
            ("123456789abc", "testdata0001"),
            ("验", "证码"),
            ("Ｔo", "ken"),
        ] {
            let mut cells = [
                cell(left),
                cell("first"),
                cell(""),
                cell("next"),
                cell(right),
                cell("last"),
            ];
            assert!(
                guard_word_text(&cells, 2, 3).is_err()
                    || Format::WordTable.check_output(&cells, 3).is_err()
            );
            cells.swap(1, 4);
            assert!(
                guard_word_text(&cells, 2, 3).is_err()
                    || Format::WordTable.check_output(&cells, 3).is_err()
            );
        }
        guard_word_text(
            &[cell("状态"), cell(""), cell("planned"), cell("approved")],
            2,
            3,
        )
        .unwrap();
    }
    #[test]
    fn r1036_public_docx_never_releases_formula_like_blank_only_or_typed_spreadsheet_results() {
        for s in ["", "  ", " =1", "+2", "@X", "-X", &"測".repeat(86)] {
            assert!(guard_word_text(&[cell(s)], 1, 3).is_err());
        }
        for kind in [Kind::Number, Kind::Boolean, Kind::Blank] {
            let mut c = cell("1");
            c.kind = kind;
            assert!(guard_word_text(&[c], 1, 3).is_err());
        }
        let rows = (0..64).map(|_| cell("ok")).collect::<Vec<_>>();
        guard_word_text(&rows, 8, 3).unwrap();
        assert!(guard_word_text(&rows, 4, 3).is_err());
        assert!(guard_word_text(&rows[..63], 8, 3).is_err());
        assert!(guard_word_text(&rows[..9], 9, 3).is_err());
    }
}
