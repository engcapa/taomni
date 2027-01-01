//! Narrow a single numbered Agent file during a verified rotation or
//! a verified uncommitted preimage or replacement prefix. Never restore, move, publish or repair the journal.
//! An ordinary previous-copy or restore-parent review cannot enter here.
use super::*;
use crate::committed_journal::{
    JournalMember, JournalReview, LIMIT, NOTES, Plan, ReplacementProgress, RotationProgress,
    SESSION,
};
use sha2::{Digest, Sha256};

#[path = "windows_journal_families.rs"]
mod families;
use crate::committed_journal::staged_copies::{CopyFamily, CopyMember};
#[path = "windows_journal_guards.rs"]
mod guards;
#[path = "windows_input_guards.rs"]
mod input_guards;
use crate::committed_journal::inputs::{InputMember, InputSource};
use guards::{Profile as PinnedProfile, Region, exact, item, note, size, verify_hash};

fn numbered(
    directory: &Folder,
    volume: u32,
    ordinal: u32,
    role: Role,
    write: bool,
) -> io::Result<Entry> {
    if write && role != Role::Target {
        return Err(unsafe_object());
    }
    let label = ordinal.to_string();
    let root = &directory.pin.dir;
    let access = READ | if write { WRITE_DAC } else { 0 };
    let file = root.open_child(&label, access, 0, OPEN, None)?;
    if named(&file, false, &label)?.volume_serial_number != volume {
        return Err(unsafe_object());
    }
    let proof = Evidence::read(&root.identity, &file, false, role)?;
    Ok(Entry { file, proof })
}

fn permitted(name: &str) -> Role {
    if MEMBERS.contains(&name) {
        Role::Target
    } else {
        Role::Private
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Uncommitted,
    Replaced,
    Original,
    Partial,
    Published,
    Closed([u8; 32]),
    Remaining([u8; 32]),
}

impl Stage {
    fn before_commit(self) -> bool {
        matches!(self, Self::Uncommitted | Self::Replaced)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Inspection {
    Standard,
    Ordinals,
    Copies,
    Inputs,
    // Only for separately witnessed, post-cleanup diagnostics. Never
    // construct a JournalReview or approval from this incomplete set.
    PublishedPrimary(u32),
}

impl Inspection {
    fn omitted(self, ordinal: u32) -> bool {
        self == Self::PublishedPrimary(ordinal)
    }
}

struct Journal {
    mode: Inspection,
    base: PinnedProfile,
    plan: Plan,
    staging: Option<(Region, Region)>,
    outer: Outer,
    rolling: Region,
    saved: Region,
    previous: Option<Region>,
    progress: Option<RotationProgress>,
    replacement: Option<ReplacementProgress>,
    published_companions: Option<usize>,
    entries: BTreeMap<u32, Entry>,
}

impl Journal {
    fn open(path: &Path, phase: Stage) -> io::Result<Self> {
        Self::pin(path, phase, Inspection::Standard)
    }

    fn pin(path: &Path, phase: Stage, mode: Inspection) -> io::Result<Self> {
        Self::pin_source(path, phase, mode, None)
    }

    fn pin_source(
        path: &Path,
        phase: Stage,
        mode: Inspection,
        retained: Option<&[u8]>,
    ) -> io::Result<Self> {
        let incomplete = matches!(mode, Inspection::PublishedPrimary(_));
        if incomplete && retained.is_none()
            || retained.is_some()
                && ((!incomplete && mode != Inspection::Standard)
                    || !matches!(phase, Stage::Closed(_)))
            || mode == Inspection::Inputs && !phase.before_commit()
            || !incomplete
                && !matches!(mode, Inspection::Standard | Inspection::Inputs)
                && !matches!(phase, Stage::Remaining(_))
                && !(mode == Inspection::Copies
                    && matches!(
                        phase,
                        Stage::Closed(_)
                            | Stage::Published
                            | Stage::Partial
                            | Stage::Original
                            | Stage::Uncommitted
                            | Stage::Replaced
                    ))
        {
            return Err(unsafe_object());
        }
        let (base, plan) = PinnedProfile::open(path, phase, mode == Inspection::Inputs, retained)?;
        let volume = base.volume;
        let staging = if matches!(phase, Stage::Closed(_) | Stage::Remaining(_)) {
            if !plan.stage.is_empty()
                || present(&path.join(STAGED))? != matches!(phase, Stage::Remaining(_))
            {
                return Err(unsafe_object());
            }
            None
        } else {
            let staged = Region::open(path.join(STAGED), [], volume)?;
            let databases = families::pin(
                if mode == Inspection::Inputs {
                    mode
                } else {
                    Inspection::Standard
                },
                staged.path.join(DATABASES),
                plan.stage.keys().copied(),
                volume,
            )?;
            Some((staged, databases))
        };
        let outer = Outer::open(path, &base.owner)?.ok_or_else(unsafe_object)?;
        if outer.backups.proof.state() != State::Private
            || !candidates(&outer, &|| true)?.contains(&plan.id)
        {
            return Err(unsafe_object());
        }
        let rolling = families::pin(
            mode,
            outer.path.join(ROLLING),
            MEMBERS.into_iter().chain(SESSION).chain(NOTES),
            volume,
        )?;
        let saved = Region::open(outer.path.join(format!("restore-{}", plan.id)), [], volume)?;
        // The original finish() can create this folder before discovering
        // a shared saved member. An empty name never proves origin. Only
        // the private committed journal and complete inputs authorize it.
        let folder = saved.path.join(PREVIOUS);
        // previous-agent is created by finish() only after commit. Even an
        // empty directory cannot belong to this pre-commit state.
        let has_previous = present(&folder)?;
        if phase.before_commit() && has_previous {
            return Err(unsafe_object());
        }
        let previous = has_previous
            .then(|| {
                let names = MEMBERS.into_iter().filter(|_| phase != Stage::Original);
                families::pin(mode, folder, names, volume)
            })
            .transpose()?;
        let progress = if matches!(
            phase,
            Stage::Partial | Stage::Published | Stage::Closed(_) | Stage::Remaining(_)
        ) {
            // Both post-move scopes require the original private folder,
            // even when the previous family was empty.
            let archive = previous.as_ref().ok_or_else(unsafe_object)?;
            let moved = MEMBERS.map(|name| archive.entries[name].is_some());
            let visible = MEMBERS.map(|name| rolling.entries[name].is_some());
            let current = match phase {
                Stage::Partial => plan.partial_rotation(moved, visible),
                Stage::Published | Stage::Closed(_) | Stage::Remaining(_) => {
                    plan.published_rotation(moved, visible)
                }
                Stage::Uncommitted | Stage::Replaced | Stage::Original => None,
            };
            Some(current.ok_or_else(unsafe_object)?)
        } else {
            None
        };
        let published_companions = if matches!(phase, Stage::Closed(_) | Stage::Remaining(_)) {
            Some(
                plan.closed_companions(|name| rolling.entries[name].is_some())
                    .ok_or_else(unsafe_object)?,
            )
        } else if phase == Stage::Published {
            Some(
                plan.companion_prefix(|name| rolling.entries[name].is_some())
                    .ok_or_else(unsafe_object)?,
            )
        } else {
            None
        };
        let mut entries = BTreeMap::new();
        for (&ordinal, record) in &plan.numbered {
            if mode.omitted(ordinal) {
                // Errors opening an existing file are not evidence of absence.
                if present(&saved.path.join(ordinal.to_string()))? {
                    return Err(unsafe_object());
                }
                continue;
            }
            let entry = numbered(
                &saved.folder,
                volume,
                ordinal,
                permitted(record.name),
                false,
            )?;
            if matches!(phase, Stage::Remaining(_))
                && mode == Inspection::Standard
                && entry.proof.change
            {
                return Err(unsafe_object());
            }
            entries.insert(ordinal, entry);
        }
        if let Inspection::PublishedPrimary(ordinal) = mode
            && (!base.retained()
                || !crate::committed_journal::retained::member::exactly_missing_primary(
                    &plan,
                    ordinal,
                    entries.keys().copied(),
                ))
        {
            return Err(unsafe_object());
        }
        Ok(Self {
            mode,
            base,
            plan,
            staging,
            outer,
            rolling,
            saved,
            previous,
            progress,
            published_companions,
            replacement: None,
            entries,
        })
    }

    fn verify_bytes(&self) -> io::Result<Option<ReplacementProgress>> {
        self.verify_budget(LIMIT)
    }

    fn verify_budget(&self, mut left: u64) -> io::Result<Option<ReplacementProgress>> {
        let replacement = self.base.verify_active(&self.plan, &mut left)?;
        for (name, (expected, bytes)) in &self.plan.stage {
            let (_, databases) = self.staging.as_ref().ok_or_else(unsafe_object)?;
            let file = item(&databases.entries, name)?;
            if size(file)? != *bytes {
                return Err(unsafe_object());
            }
            verify_hash(file, expected, &mut left, true)?;
        }
        if let Some(progress) = &self.progress {
            self.verify_progress(progress, &mut left)?;
        } else {
            // The pre-rotation scope never accepts a partial publication.
            for (index, name) in MEMBERS.into_iter().enumerate() {
                match (&self.plan.previous[index], &self.rolling.entries[name]) {
                    (None, None) => {}
                    (Some(sha), Some(entry)) => {
                        verify_hash(&entry.file, sha, &mut left, index == 0)?
                    }
                    _ => return Err(unsafe_object()),
                }
            }
        }
        for family in [SESSION, NOTES] {
            if self.rolling.entries[family[0]].is_none()
                && family[1..]
                    .iter()
                    .any(|n| self.rolling.entries[*n].is_some())
            {
                return Err(unsafe_object());
            }
        }
        if let Some(count) = self.published_companions {
            for other in self
                .plan
                .numbered
                .values()
                .filter(|v| permitted(v.name) == Role::Private)
                .take(count)
            {
                verify_hash(
                    item(&self.rolling.entries, other.name)?,
                    &other.sha256,
                    &mut left,
                    other.name.ends_with(".db"),
                )?;
            }
        }
        for (ordinal, record) in &self.plan.numbered {
            if self.mode.omitted(*ordinal) {
                // verify_progress checked the separate published bytes
                // against this exact journal role above.
                continue;
            }
            let entry = self.entries.get(ordinal).ok_or_else(unsafe_object)?;
            verify_hash(
                &entry.file,
                &record.sha256,
                &mut left,
                record.name.ends_with(".db"),
            )?;
        }
        Ok(replacement)
    }

    fn verify_progress(&self, progress: &RotationProgress, left: &mut u64) -> io::Result<()> {
        let archive = self.previous.as_ref().ok_or_else(unsafe_object)?;
        for (index, name) in MEMBERS.into_iter().enumerate() {
            if let Some(expected) = &self.plan.previous[index] {
                let family = if progress.moved.contains(&name) {
                    archive
                } else {
                    &self.rolling
                };
                verify_hash(item(&family.entries, name)?, expected, left, index == 0)?;
            }
            // Published files are distinct private copies. Pin and verify
            // both the copied bytes and the original ordinal independently.
            if progress.published.contains(&name) {
                let expected = self.plan.published_digest(name).ok_or_else(unsafe_object)?;
                verify_hash(
                    item(&self.rolling.entries, name)?,
                    expected,
                    left,
                    index == 0,
                )?;
            }
        }
        Ok(())
    }

    fn snapshot(&self, changed: Option<u32>) -> io::Result<Vec<u8>> {
        self.snapshot_for(changed, None)
    }

    fn snapshot_for(&self, changed: Option<u32>, copy: Option<CopyMember>) -> io::Result<Vec<u8>> {
        self.snapshot_overlay(changed, copy, None)
    }

    fn snapshot_overlay(
        &self,
        changed: Option<u32>,
        copy: Option<CopyMember>,
        input: Option<InputMember>,
    ) -> io::Result<Vec<u8>> {
        if copy.is_some() && (self.mode != Inspection::Copies || changed.is_some())
            || changed.is_some() && matches!(self.mode, Inspection::Copies | Inspection::Inputs)
            || input.is_some() && self.mode != Inspection::Inputs
        {
            return Err(unsafe_object());
        }
        let base = &self.base;
        let mut out = base.check_excluding(input)?;
        if let Inspection::PublishedPrimary(ordinal) = self.mode {
            if changed.is_some() || present(&self.saved.path.join(ordinal.to_string()))? {
                return Err(unsafe_object());
            }
            out.extend_from_slice(b"missing-primary");
            out.extend_from_slice(&ordinal.to_le_bytes());
        }
        self.outer.check(&base.owner)?;
        note(
            &self.outer.backups,
            &base.owner,
            BACKUPS,
            base.volume,
            &mut out,
        )?;
        if !candidates(&self.outer, &|| true)?.contains(&self.plan.id) {
            return Err(unsafe_object());
        }
        if let Some((staged, databases)) = &self.staging {
            staged.check(base, &mut out)?;
            if self.mode == Inspection::Inputs {
                note(
                    &databases.folder,
                    &base.owner,
                    DATABASES,
                    base.volume,
                    &mut out,
                )?;
                families::record(
                    &databases.folder.pin,
                    &databases.entries,
                    base.volume,
                    input
                        .filter(|target| target.source == InputSource::Staged)
                        .map(|target| target.name),
                    &mut out,
                )?;
            } else {
                databases.check(base, &mut out)?;
            }
            exact(&staged.path, [DATABASES.to_owned()])?;
            exact(
                &databases.path,
                self.plan.stage.keys().map(|name| (*name).to_owned()),
            )?;
        } else if !self.plan.stage.is_empty() {
            return Err(unsafe_object());
        }
        families::snapshot(self, &self.rolling, CopyFamily::Rolling, copy, &mut out)?;
        self.saved.check(base, &mut out)?;
        exact(
            &self.rolling.path,
            self.rolling
                .entries
                .iter()
                .filter(|(_, v)| v.is_some())
                .map(|(name, _)| (*name).to_owned()),
        )?;
        if let Some(dir) = &self.previous {
            families::snapshot(self, dir, CopyFamily::Previous, copy, &mut out)?;
            if let Some(progress) = &self.progress {
                if let Some(count) = self.published_companions {
                    progress.bind_publication(count, &mut out);
                } else {
                    progress.bind(&mut out);
                }
                exact(&dir.path, progress.moved.iter().map(|v| (*v).to_owned()))?;
            } else {
                exact(&dir.path, [])?;
            }
        }
        exact(
            &self.saved.path,
            self.plan
                .numbered
                .keys()
                .filter(|&&n| !self.mode.omitted(n))
                .map(u32::to_string)
                .chain(self.previous.as_ref().map(|_| PREVIOUS.to_owned())),
        )?;
        let owner = &base.owner.profile.pin.dir.identity;
        for (&ordinal, record) in &self.plan.numbered {
            if self.mode.omitted(ordinal) {
                continue;
            }
            let label = ordinal.to_string();
            let entry = self.entries.get(&ordinal).ok_or_else(unsafe_object)?;
            if named(&entry.file, false, &label)?.volume_serial_number != base.volume {
                return Err(unsafe_object());
            }
            entry
                .proof
                .verify(owner, &entry.file, false, permitted(record.name))?;
            out.extend_from_slice(&ordinal.to_le_bytes());
            out.extend_from_slice(record.name.as_bytes());
            out.push(0);
            if Some(ordinal) == changed {
                // Only this one descriptor and ChangeTime may differ.
                out.extend_from_slice(&entry.proof.object);
            } else {
                append_entry(&mut out, &label, Some(&entry.proof));
                stamp(&mut out, &entry.file)?;
            }
        }
        Ok(out)
    }

    fn review(&self) -> io::Result<JournalReview> {
        if matches!(self.mode, Inspection::PublishedPrimary(_)) {
            return Err(unsafe_object());
        }
        let mut result = JournalReview {
            id: self.plan.id.clone(),
            members: vec![],
            guarded_files: 0,
        };
        for (&ordinal, record) in &self.plan.numbered {
            if permitted(record.name) != Role::Target {
                result.guarded_files += 1;
                continue;
            }
            let entry = self.entries.get(&ordinal).ok_or_else(unsafe_object)?;
            result.members.push(JournalMember {
                ordinal,
                name: record.name,
                bytes: size(&entry.file)?,
                change: entry.proof.change,
            });
        }
        Ok(result)
    }

    fn inspected(path: &Path, phase: Stage) -> io::Result<(Self, Vec<u8>, JournalReview)> {
        let mut journal = Self::open(path, phase)?;
        let proof = journal.snapshot(None)?;
        journal.replacement = journal.verify_bytes()?;
        let review = journal.review()?;
        if journal.snapshot(None)? != proof {
            return Err(unsafe_object());
        }
        Ok((journal, proof, review))
    }

    fn protect(
        mut self,
        target: &JournalMember,
        expected: JournalReview,
        approved: &[u8],
    ) -> io::Result<JournalReview> {
        self.protect_checked(target, expected, approved, |_| Ok(()))
    }

    fn protect_checked(
        &mut self,
        target: &JournalMember,
        mut expected: JournalReview,
        approved: &[u8],
        verify_remaining: impl Fn(&Self) -> io::Result<()>,
    ) -> io::Result<JournalReview> {
        let n = target.ordinal;
        let Some(record) = self.plan.numbered.get(&n) else {
            return Err(unsafe_object());
        };
        if self.base.retained()
            || !target.change
            || record.name != target.name
            || permitted(record.name) != Role::Target
            || self.snapshot(None)? != approved
        {
            return Err(unsafe_object());
        }
        verify_remaining(self)?;
        let fixed = self.snapshot(Some(n))?;
        // Keep every other handle and directory pinned. Acquire WRITE_DAC
        // only on this ordinal after all independent declarations, then
        // recheck the object ID, previous ACL, ChangeTime and exact bytes.
        let prior = self.entries.remove(&n).ok_or_else(unsafe_object)?;
        drop(prior.file);
        let elevated = numbered(&self.saved.folder, self.base.volume, n, Role::Target, true)?;
        if elevated.proof != prior.proof {
            return Err(unsafe_object());
        }
        self.entries.insert(n, elevated);
        if self.verify_bytes()? != self.replacement {
            return Err(unsafe_object());
        }
        let id = &self.base.owner.profile.pin.dir.identity;
        let descriptor = Descriptor::from_sddl(&id.private_file_sddl())?;
        verify_remaining(self)?;
        if self.snapshot(None)? != approved {
            return Err(unsafe_object());
        }
        let entry = self.entries.get_mut(&n).ok_or_else(unsafe_object)?;
        entry.proof.protect(id, &entry.file, false, &descriptor)?;
        if self.verify_bytes()? != self.replacement {
            return Err(unsafe_object());
        }
        let row = expected
            .members
            .iter_mut()
            .find(|m| m.ordinal == n)
            .ok_or_else(unsafe_object)?;
        row.change = false;
        verify_remaining(self)?;
        if self.snapshot(Some(n))? != fixed || self.review()? != expected {
            return Err(unsafe_object());
        }
        Ok(expected)
    }
}

#[path = "windows_pending_agent_restore.rs"]
pub mod pending_agent_restore;

#[path = "windows_replaced_member.rs"]
mod replaced;
pub use replaced::review_replaced_agent_member;

#[path = "windows_uncommitted_member.rs"]
mod uncommitted;
pub use uncommitted::review_uncommitted_agent_member;

/// Only the caller's explicit selection can authorize one DACL change.
/// The raw evidence includes private ACLs and identities. Hash it locally
/// and never display or persist it. An interrupted call requires re-review.
pub fn review_committed_agent_member(
    path: &Path,
    selected: Option<(&str, u32)>,
    confirm: impl FnOnce(&JournalReview, &[u8]) -> bool,
) -> io::Result<Option<JournalReview>> {
    if selected.is_some_and(|(id, n)| !valid_id(id) || n >= 12) {
        return Err(unsafe_object());
    }
    let (journal, proof, review) = Journal::inspected(path, Stage::Original)?;
    if !confirm(&review, &proof) {
        return Ok(None);
    }
    let Some(target) = selected.and_then(|(id, n)| review.find(id, n)).cloned() else {
        return Ok(None);
    };
    journal.protect(&target, review, &proof).map(Some)
}

/// A separate consent for an interrupted rotation. No caller can select
/// a rolling or retired file. The immutable plan and both directory states
/// are included in the evidence before and after the one DACL change.
pub fn review_rotating_agent_member(
    path: &Path,
    selected: Option<(&str, u32, usize)>,
    confirm: impl FnOnce(&JournalReview, &RotationProgress, &[u8]) -> bool,
) -> io::Result<Option<(JournalReview, RotationProgress)>> {
    if selected.is_some_and(|(id, n, steps)| !valid_id(id) || n >= 12 || !(1..8).contains(&steps)) {
        return Err(unsafe_object());
    }
    let (journal, proof, review) = Journal::inspected(path, Stage::Partial)?;
    let progress = journal.progress.clone().ok_or_else(unsafe_object)?;
    if !confirm(&review, &progress, &proof) {
        return Ok(None);
    }
    let Some(target) = selected
        .filter(|(_, _, steps)| *steps == progress.completed_steps())
        .and_then(|(id, n, _)| review.find(id, n))
        .cloned()
    else {
        return Ok(None);
    };
    let current = journal.protect(&target, review, &proof)?;
    Ok(Some((current, progress)))
}

/// The original private journal AND intent still exist after the Agent
/// primary is published. Selection refers to one numbered rollback file
/// only. Moved and published counts are explicit separate decisions.
pub fn review_published_agent_member(
    path: &Path,
    selected: Option<(&str, u32, usize, usize)>,
    confirm: impl FnOnce(&JournalReview, &RotationProgress, usize, &[u8]) -> bool,
) -> io::Result<Option<(JournalReview, RotationProgress, usize)>> {
    complete(path, Stage::Published, selected, confirm)
}

/// After both the original instruction and staging have been removed, a
/// separately recorded SHA-256 of the committed journal is indispensable.
/// This entry point never generates that witness from the surviving file.
pub fn review_closed_agent_member(
    path: &Path,
    witness: [u8; 32],
    selected: Option<(&str, u32, usize, usize, usize)>,
    confirm: impl FnOnce(&JournalReview, &RotationProgress, usize, &[u8]) -> bool,
) -> io::Result<Option<(JournalReview, RotationProgress, usize)>> {
    if witness == [0u8; 32] || selected.is_some_and(|(_, n, _, _, c)| n > 7 || c > 8) {
        return Err(unsafe_object());
    }
    complete(
        path,
        Stage::Closed(witness),
        selected.map(|(id, n, m, p, _)| (id, n, m, p)),
        |r, p, c, proof| {
            r.guarded_files == c
                && selected.is_none_or(|(_, _, _, _, n)| n == c)
                && confirm(r, p, c, proof)
        },
    )
}

fn complete(
    path: &Path,
    stage: Stage,
    selected: Option<(&str, u32, usize, usize)>,
    confirm: impl FnOnce(&JournalReview, &RotationProgress, usize, &[u8]) -> bool,
) -> io::Result<Option<(JournalReview, RotationProgress, usize)>> {
    if matches!(stage, Stage::Remaining(_))
        || selected.is_some_and(|(id, n, moved, published)| {
            !valid_id(id) || n >= 12 || moved > 4 || !(1..=4).contains(&published)
        })
    {
        return Err(unsafe_object());
    }
    let (journal, proof, review) = Journal::inspected(path, stage)?;
    let (progress, others) = publication(&journal, &review)?;
    if !confirm(&review, &progress, others, &proof) {
        return Ok(None);
    }
    let Some(target) = selected
        .filter(|(_, _, m, p)| *m == progress.moved.len() && *p == progress.published.len())
        .and_then(|(id, n, _, _)| review.find(id, n))
        .cloned()
    else {
        return Ok(None);
    };
    let current = journal.protect(&target, review, &proof)?;
    Ok(Some((current, progress, others)))
}

fn publication(journal: &Journal, review: &JournalReview) -> io::Result<(RotationProgress, usize)> {
    let progress = journal.progress.clone().ok_or_else(unsafe_object)?;
    let others = journal.published_companions.ok_or_else(unsafe_object)?;
    if others > review.guarded_files
        || progress.published.len() != review.members.len()
        || !progress.remaining_old.is_empty()
        || !progress.pending_publish.is_empty()
        || progress.completed_steps() != progress.total_steps()
        || progress.published.last().copied() != Some(MEMBERS[0])
    {
        return Err(unsafe_object());
    }
    Ok((progress, others))
}
