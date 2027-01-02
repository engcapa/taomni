//! Directory commits are immutable. A candidate, even if complete, is never
//! visible as a head until its authenticated commit can be read back.
use super::*;
use std::path::PathBuf;
use taomni_storage::{Fingerprint, Upload};
pub(super) const PREFIX: &str = "taomni-managed-v2-";
const CAP: u64 = 1024 * 1024;

pub(super) struct Remote {
    pub objects: ObjectStore,
    pub context: String,
    pub id: Uuid,
    pub folder: String,
    journal: PathBuf,
}

fn name(c: &Commit) -> String {
    format!("m2-{:08}-{}", c.revision(), c.operation.simple())
}
fn candidate(c: &Commit) -> String {
    format!("k2-{}", c.operation.simple())
}
pub(super) fn encode<T: Serialize>(t: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(t).map_err(|_| "INTEGRITY".into())
}
fn chain(names: &[String]) -> Result<()> {
    if names.len() > 4097 {
        return Err("LIMIT_EXCEEDED".into());
    }
    for (idx, n) in names.iter().enumerate() {
        let mut fields = n.split('-');
        let revision = fields
            .nth(1)
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or("INCOMPATIBLE")?;
        if revision <= idx {
            return Err("FORKED".into());
        }
        if revision != idx + 1 {
            return Err("HISTORY_MISSING".into());
        }
        if !n.starts_with(&format!("m2-{revision:08}-"))
            || !fields
                .next()
                .is_some_and(|s| s.len() == 32 && Uuid::parse_str(s).is_ok())
            || fields.next().is_some()
        {
            return Err("INCOMPATIBLE".into());
        }
    }
    Ok(())
}

impl Remote {
    pub async fn list(&self, prefix: &str, ctx: &Context) -> Result<Vec<String>> {
        self.objects
            .list(prefix, ctx)
            .await
            .map_err(|e| e.to_string())
    }
    pub async fn read(&self, key: &str, limit: u64, ctx: &Context) -> Result<Vec<u8>> {
        let (path, _) = self
            .objects
            .read(key, limit, ctx)
            .await
            .map_err(|e| e.to_string())?;
        tokio::fs::read(&path).await.map_err(|_| "LOCAL_IO".into())
    }
    pub async fn put(&self, key: &str, bytes: &[u8], operation: Uuid, ctx: &Context) -> Result<()> {
        if bytes.len() as u64 > CAP {
            return Err("LIMIT_EXCEEDED".into());
        }
        let path = tempfile::NamedTempFile::new()
            .map_err(|_| "LOCAL_IO")?
            .into_temp_path();
        tokio::fs::write(&path, bytes)
            .await
            .map_err(|_| "LOCAL_IO")?;
        self.objects
            .append(
                key,
                &Upload {
                    path: &path,
                    fingerprint: Fingerprint::of_bytes(bytes),
                    operation,
                },
                ctx,
            )
            .await
            .map_err(|e| e.to_string())
    }
    pub async fn latest(&self, ctx: &Context) -> Result<Option<Commit>> {
        let names = self.list("m2-", ctx).await?;
        chain(&names)?;
        let Some(key) = names.last() else {
            return Ok(None);
        };
        let head: Commit =
            serde_json::from_slice(&self.read(key, CAP, ctx).await?).map_err(|_| "INCOMPATIBLE")?;
        if head.id != self.id || name(&head) != *key || head.revision() != names.len() {
            return Err("INTEGRITY".into());
        }
        head.verify(&self.context)?;
        Ok(Some(head))
    }
    // A background publication runs with the profile lease and can observe
    // a more recent verified head than the foreground settings snapshot.
    fn witness(&self) -> PathBuf {
        self.journal
            .with_file_name(format!("witness-{}.json", self.context))
    }
    fn check_witness(&self, head: &Commit) -> Result<()> {
        match std::fs::read(self.witness()) {
            Ok(bytes) => {
                let (revision, hash): (usize, String) =
                    serde_json::from_slice(&bytes).map_err(|_| "INTEGRITY")?;
                head.extends(revision, &hash)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("LOCAL_IO".into()),
        }
    }
    pub fn remember(&self, head: &Commit) -> Result<()> {
        self.check_witness(head)?;
        crate::backup::control::write_json(&self.witness(), &(head.revision(), head.hash()?))
            .map_err(|_| "LOCAL_IO".into())
    }
    pub async fn current(&self, pin: Option<&Enrollment>, ctx: &Context) -> Result<Commit> {
        let head = self.latest(ctx).await?.ok_or("HISTORY_MISSING")?;
        self.check_witness(&head)?;
        if let Some(local) = pin {
            if local.binding.folder != self.folder || local.id() != head.id {
                return Err("IDENTITY_CHANGED".into());
            }
            if local.generation != head.generation {
                return Err("ACCESS_REVOKED".into());
            }
            head.extends(local.revision, &local.hash)?;
        }
        Ok(head)
    }
    pub async fn open(&self, key: &Recovery, head: &Commit, ctx: &Context) -> Result<Directory> {
        let bytes = self.read(&candidate(head), CAP, ctx).await?;
        Directory::open(&self.context, key, head, &bytes)
    }
    fn staged(
        &self,
        directory: &Directory,
        key: &Recovery,
        previous: Option<&Commit>,
    ) -> Result<Publication> {
        let prior = previous.map(Commit::hash).transpose()?;
        match std::fs::read(&self.journal) {
            Ok(bytes) => {
                let old: Publication = serde_json::from_slice(&bytes).map_err(|_| "INTEGRITY")?;
                if old.commit.ancestors.last() == prior.as_ref() {
                    let existing =
                        Directory::open(&self.context, key, &old.commit, &old.candidate)?;
                    if Zeroizing::new(encode(&directory.catalog)?)
                        == Zeroizing::new(encode(&existing.catalog)?)
                    {
                        return Ok(old);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("LOCAL_IO".into()),
        }
        let publication = directory.publish(&self.context, key, previous)?;
        crate::backup::control::write_json(&self.journal, &publication).map_err(|_| "LOCAL_IO")?;
        Ok(publication)
    }
    pub async fn commit(
        &self,
        access: &Access<'_>,
        auth: &Check,
        directory: &Directory,
        key: &Recovery,
        previous: Option<&Commit>,
    ) -> Result<Commit> {
        access.check(auth)?;
        let publication = self.staged(directory, key, previous)?;
        let head = &publication.commit;
        let ctx = access.ctx;
        self.put(
            &candidate(head),
            &publication.candidate,
            head.operation,
            ctx,
        )
        .await?;
        let latest = self.latest(ctx).await?;
        let seen = latest.as_ref().map(Commit::hash).transpose()?;
        if seen != Some(head.hash()?) {
            if seen != previous.map(Commit::hash).transpose()? {
                return Err("STALE_REVIEW".into());
            }
            access.check(auth)?;
            self.put(&name(head), &encode(head)?, head.operation, ctx)
                .await?;
        }
        let read = self.current(None, ctx).await?;
        read.extends(head.revision(), &head.hash()?)?;
        self.open(key, &read, ctx).await?;
        access.check(auth)?;
        Ok(read)
    }
    pub fn clear(&self) {
        let _ = std::fs::remove_file(&self.journal);
    }
}

pub(super) async fn connect(
    app: &AppHandle,
    settings: &Settings,
    conn: &FeishuConnection,
    id: Uuid,
    parent: &str,
    folder: &str,
) -> Result<Remote> {
    let context = digest(&encode(&(
        "taomni-feishu-v2",
        id,
        &conn.app_id,
        &conn.account_id,
        &conn.tenant_key,
        parent,
        folder,
    ))?);
    let drive = connection::drive(app, &settings.proxy, conn, folder).await?;
    let objects = connection::objects(app, drive, id).await?;
    let journal = connection::root(app)?.join(format!("commit-{id}.json"));
    Ok(Remote {
        objects,
        context,
        id,
        folder: folder.to_owned(),
        journal,
    })
}

impl Access<'_> {
    pub(super) async fn ensure_folder(
        &self,
        settings: &Settings,
        parent: &str,
        name: &str,
    ) -> Result<String> {
        let provider = connection::drive(self.app, &settings.proxy, self.conn()?, parent).await?;
        let mut matches = provider
            .folders(self.ctx)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|f| f.name == name);
        let first = matches.next();
        if matches.next().is_some() {
            return Err("AMBIGUOUS".into());
        }
        if let Some(folder) = first {
            return Ok(folder.token);
        }
        Ok(provider
            .create_folder(name, self.ctx)
            .await
            .map_err(|e| e.to_string())?
            .token)
    }
    pub(super) async fn remote(
        &self,
        settings: &Settings,
        id: Uuid,
        parent: &str,
        folder: &str,
    ) -> Result<Remote> {
        connect(self.app, settings, self.conn()?, id, parent, folder).await
    }
    pub(super) async fn find(&self, settings: &Settings, parent: &str) -> Result<Vec<Remote>> {
        let provider = connection::drive(self.app, &settings.proxy, self.conn()?, parent).await?;
        let mut folders: Vec<Remote> = vec![];
        for folder in provider
            .folders(self.ctx)
            .await
            .map_err(|e| e.to_string())?
        {
            if !folder.name.starts_with("taomni-managed-") {
                continue;
            }
            let suffix = folder.name.strip_prefix(PREFIX).ok_or("INCOMPATIBLE")?;
            let id = Uuid::parse_str(suffix).map_err(|_| "INCOMPATIBLE")?;
            if id.simple().to_string() != suffix || folders.iter().any(|f| f.id == id) {
                return Err("AMBIGUOUS".into());
            }
            if folders.len() >= 32 {
                return Err("LIMIT_EXCEEDED".into());
            }
            folders.push(self.remote(settings, id, parent, &folder.token).await?);
        }
        Ok(folders)
    }
    pub(super) async fn locate(
        &self,
        settings: &Settings,
        parent: &str,
        id: Uuid,
    ) -> Result<Remote> {
        self.find(settings, parent)
            .await?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| "NOT_FOUND".into())
    }
    pub(super) async fn open_store(&self, settings: &mut Settings, id: Uuid) -> Result<Opened> {
        let mut local = self.enrolled(settings, id)?;
        if !local.bound() {
            return Err("KEY_REQUIRED".into());
        }
        let locker = secrets::unlock(self.app, self.profile, &local).await?;
        let remote = self
            .remote(settings, id, &local.parent, &local.binding.folder)
            .await?;
        let head = remote.current(Some(&local), self.ctx).await?;
        if head.identity(local.device)? != locker.key.public {
            return Err("ACCESS_REVOKED".into());
        }
        let directory = remote.open(&locker.recovery()?, &head, self.ctx).await?;
        if local.revision != head.revision() {
            local.pin(&head)?;
            self.persist(settings, &local)?;
        }
        Ok(Opened {
            local,
            directory,
            head,
            locker,
            remote,
        })
    }
    pub(super) async fn publish(
        &self,
        settings: &mut Settings,
        opened: &mut Opened,
        auth: &Check,
    ) -> Result<()> {
        let head = opened
            .remote
            .commit(
                self,
                auth,
                &opened.directory,
                &opened.locker.recovery()?,
                Some(&opened.head),
            )
            .await?;
        opened.local.pin(&head)?;
        self.persist(settings, &opened.local)?;
        opened.head = head;
        opened.remote.clear();
        Ok(())
    }
}
#[test]
fn forks_gaps_and_foreign_names_never_win_by_listing_order() {
    let key = |n| format!("m2-{n:08}-{}", Uuid::new_v4().simple());
    assert!(chain(&[key(1), key(2)]).is_ok());
    assert_eq!(chain(&[key(1), key(1)]).unwrap_err(), "FORKED");
    assert_eq!(chain(&[key(1), key(3)]).unwrap_err(), "HISTORY_MISSING");
    assert!(chain(&["m2-00000001-foreign".into()]).is_err());
}
