use super::{Job, Journal, MAX_JOURNAL_BYTES, Phase, Snapshot, launch, operation_key, registry};
use crate::viewer::archive::{
    invalid,
    stage::{Stage, Target, save_json},
    writer,
};
use crate::viewer::document_access::reject_profile_paths;
use crate::viewer::paths::{absolute, display};
use std::fs;
use std::path::Path;

pub(crate) fn start_compression(
    profile: &Path,
    protected: &[&Path],
    owner: String,
    mut request: writer::Request,
) -> Result<Snapshot, String> {
    let key = operation_key(profile, &owner, true)?;
    let mut jobs = registry();
    if let Some(job) = jobs.get(&key) {
        return Ok(job.snapshot().clone());
    }
    if Journal::load(&key)?
        .is_some_and(|journal| journal.stage.is_some() || journal.snapshot.can_resume)
    {
        return Err(invalid("Retry or discard the previous archive job first"));
    }
    let destination = request.destination()?;
    let parent = destination
        .parent()
        .ok_or_else(|| invalid("Missing archive destination directory"))?;
    reject_profile_paths(protected, parent)?;
    request.destination = display(&destination);
    for path in request
        .additions
        .iter_mut()
        .chain(request.source.iter_mut())
    {
        let resolved = absolute(path)?;
        reject_profile_paths(protected, &resolved)?;
        if crate::viewer::is_owned_temp(&resolved) {
            return Err(invalid("Temporary documents cannot be compressed"));
        }
        *path = display(&resolved);
    }
    let target = Target::new(&display(parent))?;
    let snapshot = Snapshot {
        id: uuid::Uuid::new_v4().simple().to_string(),
        phase: Phase::Preparing,
        destination: request.destination.clone(),
        member: None,
        bytes: 0,
        total_bytes: None,
        retained_bytes: 0,
        can_resume: false,
        output: None,
        error: None,
    };
    fs::create_dir_all(key.parent().unwrap()).map_err(invalid)?;
    let journal = Journal {
        version: 1,
        snapshot,
        target,
        selection: None,
        source: None,
        stage: None,
        publication: None,
        compression: Some(request),
    };
    if serde_json::to_vec(&journal).map_err(invalid)?.len() as u64 > MAX_JOURNAL_BYTES - 64 * 1024 {
        return Err(invalid(
            "The selected archive changes exceed the stored request limit",
        ));
    }
    launch(&mut jobs, key, owner, journal)
}

pub(super) fn compress(key: &Path, journal: &mut Journal, job: &Job) -> Result<String, String> {
    if let Some(planned) = &journal.publication
        && let Some(output) = planned.recovered(&journal.target)?
    {
        return Ok(output);
    }
    let request = journal.compression.as_ref().unwrap();
    let destination = request.destination()?;
    if destination.parent() != Some(&journal.target.directory) {
        return Err(invalid("The archive destination has changed"));
    }
    if let Some(previous) = &journal.stage {
        previous.clean(&journal.target)?;
    }
    let (guard, stamp) = Stage::allocate(&journal.target)?;
    journal.stage = Some(stamp);
    journal.publication = None;
    save_json(key, journal)?;
    let _ = guard.keep();
    let stamp = journal.stage.as_ref().unwrap();
    let stage = Stage::open(&journal.target, stamp)?;
    let name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap();
    let candidate = writer::build_candidate(
        request,
        &stage,
        name,
        &job.cancel,
        |phase, member, bytes| {
            job.set_phase(match phase {
                writer::Phase::Compressing => Phase::Compressing,
                writer::Phase::Verifying => Phase::Verifying,
            })?;
            let mut snapshot = job.snapshot();
            snapshot.member = member.map(str::to_owned);
            snapshot.bytes = bytes;
            Ok(())
        },
    )?;
    job.set_phase(Phase::Publishing)?;
    job.snapshot().total_bytes = Some(candidate.bytes);
    journal.publication = Some(candidate.publication);
    journal.snapshot = job.snapshot().clone();
    save_json(key, journal)?;
    stage.publish(
        &journal.target,
        stamp,
        &candidate.relative,
        journal.publication.as_ref().unwrap(),
    )
}
