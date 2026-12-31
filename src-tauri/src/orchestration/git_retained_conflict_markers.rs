//! Retained evidence for a stationary index, a bounded merge, or one
//! cherry-pick/revert marker. Never read messages, follow refs or resume Git.
use super::*;
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Mode {
    Index,
    Merge,
    AutoMerge,
    MultiMerge,
    MultiMergeAuto,
    CherryPick,
    CherryPickAuto,
    Revert,
    RevertAuto,
}

impl Mode {
    pub(super) fn multiple(self) -> bool {
        matches!(self, Self::MultiMerge | Self::MultiMergeAuto)
    }
}

const ORIGINAL_MARKERS: usize = 5;
const KNOWN: [&str; 7] = [
    "MERGE_HEAD",
    "ORIG_HEAD",
    "AUTO_MERGE",
    "MERGE_MODE",
    "MERGE_MSG",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
];
const STOP: [&str; 9] = [
    "BISECT_HEAD",
    "REBASE_HEAD",
    "rebase-apply",
    "rebase-merge",
    "sequencer",
    "BISECT_START",
    "BISECT_LOG",
    "MERGE_AUTOSTASH",
    "SQUASH_MSG",
];

#[derive(Serialize)]
pub(super) struct State {
    pub(super) mode: Mode,
    pub(super) commits: Vec<tree::Oid>,
    pub(super) auto: Option<tree::Oid>,
    files: Vec<Option<Stamp>>,
    directories: Vec<(u64, u64, u32)>,
    // A transient change within one observation must invalidate it.
    // Later publications can update unrelated refs in the common root.
    #[serde(skip)]
    local: Stamp,
}

fn permissions(probe: &Probe) -> Result<Vec<(u64, u64, u32)>> {
    let mut out = Vec::new();
    let device = stamp(&probe.common, true)?.0;
    for dir in [
        &probe.common,
        &probe.worktrees,
        &probe.local,
        &probe.checkout,
    ] {
        let m = stamp(dir, true)?;
        if m.0 != device || m.7 & 0o7022 != 0 {
            return Err(Issue::UnsafeEntry);
        }
        out.push((m.0, m.1, m.7));
    }
    Ok(out)
}

fn files(probe: &Probe) -> Result<Vec<Option<Stamp>>> {
    for name in STOP {
        idle(&probe.local, name)?;
    }
    idle(&probe.local, "index.lock")?;
    let dev = stamp(&probe.local, true)?.0;
    let mut out = Vec::new();
    for name in KNOWN {
        idle(&probe.local, &format!("{name}.lock"))?;
        let value = regular(&probe.local, name)?;
        if let Some(m) = value
            && (m.0 != dev
                || m.7 & 0o7133 != 0
                || m.7 & 0o400 == 0
                || m.2
                    > match name {
                        "MERGE_MSG" => 512 * 1024,
                        "MERGE_MODE" => 64,
                        "MERGE_HEAD" => (41 * MAX_INCOMING) as u64,
                        _ => 41,
                    })
        {
            return Err(Issue::UnsafeEntry);
        }
        out.push(value);
    }
    // Marker stamps participate in the original canonical image digest.
    // Absent replay markers must not change an existing five-item proof.
    if out[ORIGINAL_MARKERS..].iter().all(Option::is_none) {
        out.truncate(ORIGINAL_MARKERS);
    }
    Ok(out)
}

fn read_id(probe: &Probe, name: &str) -> Result<tree::Oid> {
    let bytes = read(&probe.local, Path::new(name), 41).map_err(|_| Issue::Linkage)?;
    parse_id(bytes.strip_suffix('\n').ok_or(Issue::Unsupported)?)
}

fn parse_id(text: &str) -> Result<tree::Oid> {
    if !oid(text) {
        return Err(Issue::Unsupported);
    }
    let mut value = [0; 20];
    hex::decode_to_slice(text, &mut value).map_err(|_| Issue::Unsupported)?;
    Ok(value)
}

// MERGE_HEAD is ordered. Keep the complete order in the evidence, but
// never infer which incoming head supplied any one of the three stages.
fn merge_heads(probe: &Probe, original: tree::Oid) -> Result<Vec<tree::Oid>> {
    let lines = read(&probe.local, Path::new("MERGE_HEAD"), 41 * MAX_INCOMING)
        .map_err(|_| Issue::Linkage)?;
    let mut ids = vec![original];
    for line in lines
        .strip_suffix('\n')
        .ok_or(Issue::Unsupported)?
        .split('\n')
    {
        let id = parse_id(line)?;
        if ids.contains(&id) {
            return Err(Issue::Identity);
        }
        ids.push(id);
    }
    Ok(ids)
}

impl State {
    pub(super) fn read(
        probe: &Probe,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let directories = permissions(probe)?;
        let local = stamp(&probe.local, true)?;
        let mut seen = BTreeSet::new();
        probe.spelling(check)?;
        for (i, item) in Dir::read_from(&probe.local)
            .map_err(|_| Issue::Linkage)?
            .enumerate()
        {
            if !check() {
                return Err(Issue::Interrupted);
            }
            if i >= 514 {
                return Err(Issue::Limit);
            }
            let raw = item.map_err(|_| Issue::Linkage)?;
            let name = raw.file_name().to_str().map_err(|_| Issue::Unsupported)?;
            if name.to_ascii_lowercase().ends_with(".lock")
                || STOP.iter().any(|x| x.eq_ignore_ascii_case(name))
            {
                return Err(Issue::Busy);
            }
            if let Some(canonical) = KNOWN.iter().find(|key| key.eq_ignore_ascii_case(name)) {
                if name != *canonical || !seen.insert(*canonical) {
                    return Err(Issue::Identity);
                }
            } else if [
                "MERGE_",
                "CHERRY_PICK_",
                "REVERT_",
                "REBASE_",
                "REBASE-",
                "BISECT_",
            ]
            .iter()
            .any(|prefix| name.to_ascii_uppercase().starts_with(*prefix))
            {
                return Err(Issue::Unsupported);
            }
        }
        let files = files(probe)?;
        if KNOWN
            .iter()
            .enumerate()
            .any(|(i, name)| seen.contains(*name) != files.get(i).is_some_and(Option::is_some))
        {
            return Err(Issue::Identity);
        }
        let mut state = Self {
            mode: Mode::Index,
            commits: Vec::new(),
            auto: None,
            files,
            local,
            directories,
        };
        let pick = seen.contains("CHERRY_PICK_HEAD");
        let revert = seen.contains("REVERT_HEAD");
        if pick || revert {
            if pick == revert
                || seen.contains("MERGE_HEAD")
                || seen.contains("MERGE_MODE")
                || !seen.contains("MERGE_MSG")
                || state.files[4].is_none_or(|m| m.2 == 0)
            {
                return Err(Issue::Partial);
            }
            let marker = if pick {
                "CHERRY_PICK_HEAD"
            } else {
                "REVERT_HEAD"
            };
            let original = parse_id(anchor.head)?;
            let changed = read_id(probe, marker)?;
            if changed == original
                || (seen.contains("ORIG_HEAD") && read_id(probe, "ORIG_HEAD")? != original)
            {
                return Err(Issue::Identity);
            }
            state.commits = vec![original, changed];
            state.auto = seen
                .contains("AUTO_MERGE")
                .then(|| read_id(probe, "AUTO_MERGE"))
                .transpose()?;
            state.mode = match (pick, state.auto.is_some()) {
                (true, false) => Mode::CherryPick,
                (true, true) => Mode::CherryPickAuto,
                (false, false) => Mode::Revert,
                (false, true) => Mode::RevertAuto,
            };
        } else if seen.contains("MERGE_HEAD") {
            if !seen.contains("ORIG_HEAD")
                || !seen.contains("MERGE_MODE")
                || !seen.contains("MERGE_MSG")
            {
                return Err(Issue::Partial);
            }
            let from = read_id(probe, "ORIG_HEAD")?;
            if hex::encode(from) != anchor.head {
                return Err(Issue::Identity);
            }
            state.commits = merge_heads(probe, from)?;
            state.auto = seen
                .contains("AUTO_MERGE")
                .then(|| read_id(probe, "AUTO_MERGE"))
                .transpose()?;
            state.mode = match (state.commits.len() > 2, state.auto.is_some()) {
                (false, false) => Mode::Merge,
                (false, true) => Mode::AutoMerge,
                (true, false) => Mode::MultiMerge,
                (true, true) => Mode::MultiMergeAuto,
            };
        } else if seen.iter().any(|v| *v != "ORIG_HEAD") {
            return Err(Issue::Partial);
        }
        state.recheck(probe)?;
        Ok(state)
    }

    pub(super) fn recheck(&self, probe: &Probe) -> Result<()> {
        if permissions(probe)? != self.directories
            || stamp(&probe.local, true)? != self.local
            || files(probe)? != self.files
            || stamp(&probe.local, true)? != self.local
        {
            return Err(Issue::Identity);
        }
        Ok(())
    }
}
