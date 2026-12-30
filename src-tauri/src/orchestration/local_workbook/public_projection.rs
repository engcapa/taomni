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
    pub fn details(&self) -> Value {
        let file = &self.selected;
        json!({"name":file.name,"bytes":file.size(),"digest":file.digest,"sheets":file.sheets})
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
        let mut size = 0;
        for c in &cells {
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
        self.unchanged()?;
        Ok(Rectangle {
            sheet: target.sheet,
            range: target.reference,
            cells,
        })
    }
}
