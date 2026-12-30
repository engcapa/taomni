//! Absent kind means the original XLSX protocol. Requests cannot switch a
//! ticket between formats, or turn owner-only results into Worker inputs.
use super::*;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Format {
    #[default]
    Workbook,
    WordTable,
}
impl Format {
    pub(super) fn accepts(self, command: &Command) -> Result<()> {
        if matches!(
            (self, command),
            (Self::Workbook, Command::ReviewTable { .. })
                | (Self::WordTable, Command::Review { .. })
        ) {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn extension(self) -> &'static str {
        match self {
            Self::Workbook => ".xlsx",
            Self::WordTable => ".docx",
        }
    }

    pub(super) fn sample(self) -> (u64, &'static str) {
        match self {
            Self::Workbook => (
                7115,
                "a90c23459760adafb951109ce2d94fa9bd21ab758d6e86e39f2bed7ca6bbee5f",
            ),
            Self::WordTable => (
                37997,
                "35c10a4762e536a56fb0c6d031b28ab7a9698b24faaea65600bb83c0b622fef8",
            ),
        }
    }

    pub(super) fn mark(self, mut reply: Value) -> Value {
        if self == Self::WordTable {
            reply["kind"] = json!("wordTable");
        }
        reply
    }

    pub(super) fn check_output(self, cells: &[viewer::Cell], epoch: u64) -> Result<()> {
        if cells
            .iter()
            .any(|cell| !source::permitted(&cell.value, epoch))
        {
            return Err(denied());
        }
        if self == Self::WordTable {
            // Plain text only. Check whole runs and neighboring cells after
            // removing whitespace so split credentials cannot pass by halves.
            let mut previous = Zeroizing::new(String::new());
            for cell in cells {
                if cell.value.contains(['/', '\\', ':', '|', '%', '\x60'])
                    || cell
                        .value
                        .chars()
                        .any(|ch| matches!(ch, '\u{ff01}'..='\u{ff5e}'))
                {
                    return Err(denied());
                }
                let flattened = Zeroizing::new(
                    cell.value
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .collect::<String>(),
                );
                if !flattened.is_empty() {
                    let both =
                        Zeroizing::new(format!("{}{}", previous.as_str(), flattened.as_str()));
                    if !source::permitted(&flattened, epoch) || !source::permitted(&both, epoch) {
                        return Err(denied());
                    }
                    previous = flattened;
                }
            }
        }
        Ok(())
    }
}
