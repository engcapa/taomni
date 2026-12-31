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
    Csv,
    FilePair,
}
impl Format {
    pub(super) fn accepts(self, command: &Command) -> Result<()> {
        let compatible = match command {
            Command::Review { .. } => self == Self::Workbook,
            Command::ReviewTable { .. } => self == Self::WordTable,
            Command::ReviewCsv { .. } => self == Self::Csv,
            Command::ChoosePair {}
            | Command::ReviewPair { .. }
            | Command::ComparePair { .. }
            | Command::RevealPair { .. }
            | Command::CheckPair { .. } => self == Self::FilePair && supports_pair(),
            Command::Choose {}
            | Command::Read { .. }
            | Command::Reveal { .. }
            | Command::Check { .. } => self != Self::FilePair,
            Command::Clear { .. } => true,
        };
        if !compatible {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn extension(self) -> &'static str {
        match self {
            Self::Workbook => ".xlsx",
            Self::WordTable => ".docx",
            Self::Csv => ".csv",
            Self::FilePair => "", // No single file or content reader.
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
            Self::FilePair => (0, ""), // No document sample or content digest.
            Self::Csv => (
                108,
                "d64a26c93c0365048e5631c33e894af2b919407ffb4d9f92c5fa079ce5d05a7d",
            ),
        }
    }

    pub(super) fn mark(self, mut reply: Value) -> Value {
        if self == Self::WordTable {
            reply["kind"] = json!("wordTable");
        } else if self == Self::Csv {
            reply["kind"] = json!("csv");
        } else if self == Self::FilePair {
            reply["kind"] = json!("filePair");
        }
        reply
    }

    pub(super) fn check_output(self, cells: &[viewer::Cell], epoch: u64) -> Result<()> {
        if self == Self::FilePair {
            return Err(denied());
        }
        if cells.iter().any(|cell| {
            if self == Self::Csv && cell.value.contains('\n') {
                // CSV alone may carry the normalized separator. Keep all
                // other control characters under the shared denial rule.
                let spaced = Zeroizing::new(cell.value.replace('\n', " "));
                !source::permitted(&spaced, epoch)
                    || cell
                        .value
                        .split('\n')
                        .any(|line| !source::permitted(line, epoch))
            } else {
                !source::permitted(&cell.value, epoch)
            }
        }) {
            return Err(denied());
        }
        if self == Self::Csv {
            check_csv(cells)?;
        }
        if matches!(self, Self::WordTable | Self::Csv) {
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

// Check all approved fragments together to catch multi-cell markers even
// when interleaved with blank cells. Never retain the combined string.
fn check_csv(cells: &[viewer::Cell]) -> Result<()> {
    use std::sync::LazyLock;
    static PRIVATE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)(?:api|private|access)key|pass(?:word|phrase|code)|credential|token|bearer|secret|密码|验证码|口令|密钥|令牌|[0-9]{8}|_x[0-9a-f]{4}_",
        ).expect("constant CSV exclusions")
    });
    let mut joined = Zeroizing::new(String::with_capacity(16384));
    for cell in cells {
        if !viewer::csv::literal(&cell.value)
            || !matches!(
                (cell.kind, cell.value.is_empty()),
                (viewer::Kind::Text, false) | (viewer::Kind::Blank, true)
            )
            || joined.len() + cell.value.len() > 16384
        {
            return Err(denied());
        }
        joined.extend(
            cell.value
                .chars()
                .filter(|c| !matches!(*c, ' ' | '\n' | '-' | '_')),
        );
        if PRIVATE.is_match(&cell.value) {
            return Err(denied());
        }
    }
    if PRIVATE.is_match(&joined) {
        return Err(denied());
    }
    Ok(())
}
