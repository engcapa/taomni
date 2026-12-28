//! Only register new provider transcripts moved by terminal cleanup. A legacy
//! directory, an arbitrary DB path or a caller-supplied file is never adopted.
use super::*;
use crate::orchestration::{
    provider_private::{private_directory, valid_dispatch_id},
    service::OrchestrationService,
    store::now_ms,
    usage_scan_io::open_log,
};
use std::ffi::CString;
use std::fs::{File, Metadata};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
};
use std::path::{Component, Path, PathBuf};

// Limit the total amount of I/O per terminal handoff and per manual deletion.
const FILE_MAX: u64 = 4 * 1024 * 1024;
const ARCHIVE_MAX: u64 = 16 * 1024 * 1024;
const ENTRY_MAX: usize = 256;

#[derive(Serialize, Deserialize, PartialEq)]
struct Seal {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    digest: String,
}
fn metadata(file: &File) -> Result<Metadata> {
    let meta = file.metadata().map_err(|_| denied())?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != unsafe { libc::geteuid() }
        || meta.len() > FILE_MAX
        || meta.mode() & 0o022 != 0
    {
        return Err(denied());
    }
    Ok(meta)
}
fn fingerprint(file: &File) -> Result<Seal> {
    let a = metadata(file)?;
    let mut data = Vec::new();
    let n = file
        .take(FILE_MAX + 1)
        .read_to_end(&mut data)
        .map_err(|_| denied())? as u64;
    let b = metadata(file)?;
    if n != a.len() || b.len() != n || (a.mtime(), a.mtime_nsec()) != (b.mtime(), b.mtime_nsec()) {
        return Err(denied());
    }
    Ok(Seal {
        device: a.dev(),
        inode: a.ino(),
        size: n,
        modified: (a.mtime(), a.mtime_nsec()),
        digest: hex::encode(Sha256::digest(&data)),
    })
}

fn archive_root(profile: &Path, dispatch: &str) -> Result<PathBuf> {
    if !valid_dispatch_id(dispatch) {
        return Err(denied());
    }
    let history = profile.join("provider-history");
    private_directory(&history)?;
    let root = history.join(dispatch);
    private_directory(&root)?;
    Ok(root)
}

fn valid_path(path: &Path) -> bool {
    matches!(
        path.components()
            .next()
            .and_then(|v| v.as_os_str().to_str()),
        Some("projects" | "sessions" | "archived_sessions")
    ) && path.components().count() <= 10
        && path.components().all(|v| matches!(v, Component::Normal(_)))
        && path.extension().is_some_and(|v| v == "jsonl")
}

pub(in crate::orchestration) fn index_archived(
    service: &OrchestrationService,
    profile: &Path,
    dispatch: &str,
    moved: &[PathBuf],
) -> Result<()> {
    if moved.is_empty() {
        return Ok(());
    }
    let root = archive_root(profile, dispatch)?;
    let mut dirs = moved.to_vec();
    let mut remaining = ARCHIVE_MAX;
    let mut visited = 0;
    let mut files = Vec::new();
    while let Some(dir) = dirs.pop() {
        if !dir.starts_with(&root) || dir.canonicalize().ok().as_ref() != Some(&dir) {
            return Err(denied());
        }
        for entry in std::fs::read_dir(&dir).map_err(|_| denied())? {
            visited += 1;
            if visited > ENTRY_MAX {
                break;
            }
            let entry = entry.map_err(|_| denied())?;
            let path = entry.path();
            let relative = path.strip_prefix(&root).map_err(|_| denied())?;
            let kind = entry.file_type().map_err(|_| denied())?;
            if kind.is_dir() && relative.components().count() < 10 {
                dirs.push(path);
                continue;
            }
            if !kind.is_file() || !valid_path(relative) {
                continue;
            }
            let Some(name) = relative.to_str() else {
                continue;
            };
            let Ok(file) = open_log(&root, &path) else {
                continue;
            };
            let Ok(meta) = metadata(&file) else { continue };
            let Some(next) = remaining.checked_sub(meta.len()) else {
                continue;
            };
            remaining = next;
            let Ok(seal) = fingerprint(&file) else {
                continue;
            };
            files.push((
                name.to_owned(),
                serde_json::to_string(&seal).map_err(|_| denied())?,
            ));
        }
        if visited > ENTRY_MAX {
            break;
        }
    }
    service.commit(|s| {
        let now=now_ms();
        for (name,raw) in files{
            s.conn.execute("INSERT INTO managed_history(id,dispatch_id,generation,relative_path,metadata_json,archived_at)
                VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(dispatch_id,relative_path) DO NOTHING",
                params![uuid::Uuid::new_v4().to_string(),dispatch,s.generation,name,raw,now])
                .map_err(|e|store_err("index managed transcript",e))?;
        }
        Ok(())
    })
}

struct Candidate {
    id: String,
    dispatch: String,
    relative: PathBuf,
    raw: String,
    intent: Option<String>,
}

fn child(parent: &File, name: &CString, directory: bool) -> Result<File> {
    let mut flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    if directory {
        flags |= libc::O_DIRECTORY;
    }
    // Callers pass a single validated component. The returned descriptor is
    // newly owned and stays pinned across the rename and final inspection.
    let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return Err(denied());
    }
    let file = unsafe { File::from_raw_fd(fd) };
    if directory {
        let meta = file.metadata().map_err(|_| denied())?;
        if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
            return Err(denied());
        }
    }
    Ok(file)
}

impl Candidate {
    fn stage(&self) -> PathBuf {
        PathBuf::from(format!(".expire-{}", self.id))
    }

    fn locate(&self, root: &Path) -> Result<(PathBuf, Seal)> {
        if uuid::Uuid::parse_str(&self.id).is_err() || !valid_path(&self.relative) {
            return Err(denied());
        }
        let original = root.join(&self.relative);
        let stage = root.join(self.stage());
        let path = match (original.try_exists(), stage.try_exists()) {
            (Ok(true), Ok(false)) => original,
            (Ok(false), Ok(true)) if self.intent.is_some() => stage,
            _ => return Err(denied()),
        };
        let seal: Seal = serde_json::from_str(&self.raw).map_err(|_| denied())?;
        let file = open_log(root, &path).map_err(|_| denied())?;
        if fingerprint(&file)? != seal {
            return Err(denied());
        }
        Ok((path, seal))
    }

    // Move into a private directory with NOREPLACE, then recheck the actual
    // moved object. A swapped entry is never unlinked or overwritten.
    fn remove(&self, root: &Path) -> Result<Seal> {
        let (path, seal) = self.locate(root)?;
        let archive = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(root)
            .map_err(|_| denied())?;
        let meta = archive.metadata().map_err(|_| denied())?;
        if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(denied());
        }
        let relative = path.strip_prefix(root).map_err(|_| denied())?;
        let mut parent = archive.try_clone().map_err(|_| denied())?;
        for component in relative.parent().ok_or_else(denied)?.components() {
            let Component::Normal(name) = component else {
                return Err(denied());
            };
            parent = child(
                &parent,
                &CString::new(name.as_bytes()).map_err(|_| denied())?,
                true,
            )?;
        }
        let original =
            CString::new(path.file_name().ok_or_else(denied)?.as_bytes()).map_err(|_| denied())?;
        let staged = CString::new(self.stage().as_os_str().as_bytes()).map_err(|_| denied())?;
        let rename = |from: &File, a: &CString, to: &File, b: &CString| unsafe {
            libc::renameat2(
                from.as_raw_fd(),
                a.as_ptr(),
                to.as_raw_fd(),
                b.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        let moved = path != root.join(self.stage());
        if moved && rename(&parent, &original, &archive, &staged) != 0 {
            return Err(denied());
        }
        let checked = child(&archive, &staged, false)
            .ok()
            .and_then(|file| fingerprint(&file).ok());
        if checked.as_ref() != Some(&seal) {
            if moved {
                rename(&archive, &staged, &parent, &original);
            }
            return Err(denied());
        }
        if unsafe { libc::unlinkat(archive.as_raw_fd(), staged.as_ptr(), 0) } != 0 {
            return Err(denied());
        }
        parent
            .sync_all()
            .and_then(|_| archive.sync_all())
            .map_err(|_| denied())?;
        Ok(seal)
    }
}

fn eligible(s: &OrchestrationStore, run: &str, cutoff: i64, after: &str) -> Result<Vec<Candidate>> {
    let mut stmt=s.conn.prepare("SELECT h.id,h.dispatch_id,h.relative_path,h.metadata_json,h.intent FROM managed_history h
       JOIN dispatches d ON d.id=h.dispatch_id JOIN tasks t ON t.id=d.task_id
       WHERE t.run_id=?1 AND h.generation=?2 AND h.deleted_at IS NULL AND h.archived_at<=?3
       AND d.state='settled' AND d.settled_at<=?3 AND d.slot_held=0
       AND NOT EXISTS(SELECT 1 FROM usage_records u WHERE u.dispatch_id=d.id AND
           (u.usage_quality!='confirmed' OR u.reported_cost_nano IS NULL OR u.updated_at_ms>?3))
       AND NOT EXISTS(SELECT 1 FROM handoffs x WHERE x.source_task_id=t.id)
       AND h.id>?4 ORDER BY h.id LIMIT 101").map_err(|e|store_err("prepare history review",e))?;
    stmt.query_map(params![run, s.generation, cutoff, after], |r| {
        Ok(Candidate {
            id: r.get(0)?,
            dispatch: r.get(1)?,
            relative: PathBuf::from(r.get::<_, String>(2)?),
            raw: r.get(3)?,
            intent: r.get(4)?,
        })
    })
    .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
    .map_err(|e| store_err("read history review", e))
}

pub(super) fn review(
    s: &OrchestrationStore,
    run: &str,
    cutoff: i64,
    rows: &mut Vec<Row>,
    more: &mut bool,
    page: &mut HistoryPage,
) -> Result<()> {
    let Some(profile) = s.conn.path().map(Path::new).and_then(Path::parent) else {
        return Ok(());
    };
    let entries = eligible(s, run, cutoff, &page.after)?;
    let mut remaining = ARCHIVE_MAX;
    for (i, c) in entries.iter().enumerate() {
        if !rows.is_empty() {
            *more = true;
            break;
        }
        let size = serde_json::from_str::<Seal>(&c.raw)
            .ok()
            .map(|seal| seal.size)
            .filter(|size| *size <= FILE_MAX);
        if i == MAX_BATCH || size.is_some_and(|size| size > remaining) {
            page.next = Some(entries[i - 1].id.clone());
            *more = true;
            break;
        }
        remaining -= size.unwrap_or_default();
        if size.is_none()
            || archive_root(profile, &c.dispatch)
                .and_then(|root| c.locate(&root))
                .is_err()
        {
            page.unverified += 1;
            continue;
        }
        // Keep file effects in a separate single-file batch. A failed file
        // deletion can never hide an already committed database redaction.
        let encoded =
            serde_json::to_vec(&(&c.dispatch, &c.relative, &c.raw)).map_err(|_| denied())?;
        rows.push(Row {
            kind: Kind::History,
            id: c.id.clone(),
            fingerprint: hex::encode(Sha256::digest(encoded)),
        });
        *more = i + 1 < entries.len();
        break;
    }
    Ok(())
}

pub(in crate::orchestration) fn finish(
    service: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    epoch: u64,
    value: &mut Value,
    replay: bool,
) -> Result<()> {
    let Some(intent) = value["historyIntent"].as_str().map(String::from) else {
        return Ok(());
    };
    let input: Input = parse_params(&req.params)?;
    let run = input.run_id;
    if actor.channel != "desktop:main"
        || !crate::orchestration::domain_auth::is_desktop_human(actor)
        || actor.audience != "taomni.orchestration.desktop"
        || input.generation != service.generation()
        || input.mode != "apply"
        || input.confirm != Some(true)
        || value["runId"] != run
    {
        return Err(denied());
    }
    let profile = service.data_dir().ok_or_else(denied)?;
    service.commit(|s| {
        let now=now_ms();
        let (id,deleted):(String,Option<i64>)=s.conn.query_row(
            "SELECT h.id,h.deleted_at FROM managed_history h JOIN dispatches d ON d.id=h.dispatch_id
             JOIN tasks t ON t.id=d.task_id JOIN runs r ON r.id=t.run_id
             WHERE h.intent=?1 AND h.generation=?2 AND r.id=?3 AND r.coordinator_principal=?4",
            params![intent,s.generation,run,actor.subject],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|denied())?;
        if deleted.is_some(){return Ok(());}
        // A previous request may have crashed or lost authority. A cached
        // receipt must not reattempt the effect without a fresh preview.
        if replay || value["executeBefore"].as_i64().is_none_or(|until|until<=now){return Err(denied());}
        let policy:Policy=parse_params(&s.retention_setting(POLICY)?.ok_or_else(denied)?)?;
        let cutoff=now-policy.usage_days.max(policy.content_days)*DAY;
        let after = value["historyAfter"].as_str().ok_or_else(denied)?;
        let manifest = s.retention_manifest(&run, &actor.subject, now, policy, after)?;
        if value["digest"]!=manifest.digest()? || manifest.rows.len()!=1
            || manifest.rows[0].kind!=Kind::History || manifest.rows[0].id!=id{return Err(denied());}
        let candidate=eligible(s,&run,cutoff,after)?.into_iter().find(|c|c.id==id).ok_or_else(denied)?;
        let root=archive_root(profile,&candidate.dispatch)?;
        let _guard=service.authority_guard("run.retention",epoch)?;
        let seal=candidate.remove(&root)?;
        s.conn.execute("DELETE FROM usage_scan_cursors WHERE file_id=?1",[format!("{}:{}",seal.device,seal.inode)])
            .map_err(|e|store_err("expire transcript cursor",e))?;
        s.conn.execute("UPDATE managed_history SET deleted_at=?2,relative_path=?3 WHERE id=?1",
            params![id,now,format!("expired-{id}")]).map_err(|e|store_err("record history deletion",e))?;
        s.append_event(Some(&run),&run,1,"run.history_expired",&json!({"intent":intent,"expired":1}),now)
            .map_err(|e|store_msg_err(&e))?;
        Ok(())
    })?;
    value["expired"] = json!(1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::contract::{CreateRunParams, ORCHESTRATION_PROTOCOL_V1};
    use crate::orchestration::provider_private::ensure_private_directory;
    use std::os::unix::fs::symlink;

    #[test]
    fn r62_managed_history_rechecks_disk_and_recovers_staging_only_after_new_consent() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().canonicalize().unwrap();
        let svc = OrchestrationService::open_persistent(&profile, "g").unwrap();
        let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let run=svc.commit(|s| {
            let (run,_)=s.create_run(&actor.subject,&CreateRunParams{
                project_id:"repo".into(),base_ref:"main".into(),objective:"archive".into(),
                lead_agent:"Codex".into(),policy_ref:None},1)?;
            s.conn.execute("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
                VALUES('t',?1,'title','Codex','main','{}','[]','completed',1,1)",[&run]).unwrap();
            s.conn.execute("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at,settled_at)
                VALUES('d','t',1,'Codex','env','wt','grants','settled',1,2)",[]).unwrap();
            s.archive_run(&run,3)?;
            Ok(run)
        }).unwrap();
        let history = profile.join("provider-history");
        let root = history.join("d");
        let sessions = root.join("sessions");
        for dir in [&history, &root, &sessions] {
            ensure_private_directory(dir).unwrap();
        }
        let log = sessions.join("usage.jsonl");
        let other = profile.join("unmanaged.jsonl");
        use std::os::unix::fs::PermissionsExt;
        crate::orchestration::provider_private::write_private_file(&log, b"original").unwrap();
        let shared = sessions.join("shared.jsonl");
        std::fs::write(&shared, b"untrusted").unwrap();
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o664)).unwrap();
        std::fs::write(&other, b"other").unwrap();
        symlink(&other, sessions.join("link.jsonl")).unwrap();
        std::fs::write(sessions.join("notes.txt"), b"unmanaged").unwrap();
        index_archived(&svc, &profile, "d", &[sessions.clone()]).unwrap();
        let id=svc.commit(|s| {
            s.conn.execute("UPDATE managed_history SET archived_at=4",[]).unwrap();
            assert_eq!(s.conn.query_row("SELECT COUNT(*) FROM managed_history",[],|r|r.get::<_,i64>(0)).unwrap(),1);
            let raw:String=s.conn.query_row("SELECT metadata_json FROM managed_history",[],|r|r.get(0)).unwrap();
            let seal:Seal=serde_json::from_str(&raw).unwrap();
            s.conn.execute("INSERT INTO usage_scan_cursors(account_scope,file_id,generation,byte_offset,prefix_hash,updated_at_ms)
                    VALUES('a',?1,1,8,'hash',1)",[format!("{}:{}",seal.device,seal.inode)]).unwrap();
            Ok(s.conn.query_row("SELECT id FROM managed_history",[],|r|r.get::<_,String>(0)).unwrap())
        }).unwrap();
        let send = |key: &str, params: Value| {
            svc.execute(
                &actor,
                OrchestrationRequest {
                    request_id: key.into(),
                    command: "run.retention".into(),
                    protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                    params,
                },
            )
        };
        let preview = json!({"runId":run,"generation":"g","mode":"preview"});
        let apply = |v: &Value| json!({"runId":run,"generation":"g","mode":"apply","confirm":true,"previewId":v["previewId"]});
        // Missing files with no conclusive deletion receipt are never
        // counted as expired. A second preview can reach the next page.
        svc.commit(|s| {
            for n in 0..100 {
                s.conn.execute(
                    "INSERT INTO managed_history(id,dispatch_id,generation,relative_path,metadata_json,archived_at,intent)
                     SELECT ?1,dispatch_id,generation,?2,metadata_json,archived_at,?3 FROM managed_history WHERE id=?4",
                    params![format!("00000000-0000-4000-8000-{n:012}"),format!("sessions/missing{n}.jsonl"),format!("lost{n}"),id],
                ).unwrap();
            }
            Ok(())
        }).unwrap();
        let skipped = send("skipped", preview.clone()).result.unwrap();
        assert_eq!(skipped["unverifiedHistory"], 100);
        assert_eq!(skipped["more"], true);
        assert_eq!(skipped["items"], json!([]));
        let first = send("first", preview.clone()).result.unwrap();
        assert_eq!(first["items"][0]["kind"], "history");
        assert!(!first.to_string().contains("usage.jsonl"));
        assert!(!send("first", preview.clone()).ok);
        let previous = sessions.join("saved");
        std::fs::rename(&log, &previous).unwrap();
        symlink(&other, &log).unwrap();
        assert!(!send("changed", apply(&first)).ok);
        assert_eq!(std::fs::read(&other).unwrap(), b"other");
        std::fs::remove_file(&log).unwrap();
        std::fs::rename(&previous, &log).unwrap();
        // Reconstruct a power loss between the staged rename and unlink.
        svc.commit(|s| {
            s.conn
                .execute("DELETE FROM managed_history WHERE id!=?1", [&id])
                .unwrap();
            s.conn
                .execute("UPDATE managed_history SET intent='previous'", [])
                .unwrap();
            Ok(())
        })
        .unwrap();
        let staged = root.join(format!(".expire-{id}"));
        std::fs::rename(&log, &staged).unwrap();
        let next = send("next", preview.clone()).result.unwrap();
        let confirmed = apply(&next);
        let receipt = send("confirm", confirmed.clone());
        assert!(receipt.ok, "{receipt:?}");
        assert_eq!(receipt.result.unwrap()["expired"], 1);
        assert!(!staged.exists());
        assert_eq!(std::fs::read(shared).unwrap(), b"untrusted");
        assert_eq!(
            std::fs::read(sessions.join("notes.txt")).unwrap(),
            b"unmanaged"
        );
        assert_eq!(send("confirm", confirmed).result.unwrap()["expired"], 1);
        assert_eq!(send("empty", preview).result.unwrap()["items"], json!([]));
        svc.with_store(|s| {
            assert_eq!(
                s.conn
                    .query_row("SELECT COUNT(*) FROM usage_scan_cursors", [], |r| r
                        .get::<_, i64>(0))
                    .unwrap(),
                0
            );
            Ok(())
        })
        .unwrap();
    }
}
