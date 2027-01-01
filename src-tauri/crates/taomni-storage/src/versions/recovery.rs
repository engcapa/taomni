//! Durable, space-bound transfer intents. A pending draft alone is not
//! permission to upload: pre-upgrade drafts and explicit cancellations stay put.
use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Download {
    pub object: Uuid,
    pub version: Uuid,
    pub destination: PathBuf,
}

impl VersionedStore {
    fn intent(&self, op: Uuid, ext: &str) -> String {
        format!("transfer-v1/{}/{op}/{ext}", self.writer)
    }
    pub fn permit_retry(&self, op: Uuid) -> Result<()> {
        self.objects.require_write()?;
        let path = self.local(op, "resume");
        if !path.try_exists()? {
            persist(&path, &self.key.seal(&self.intent(op, "resume"), &op)?)?;
        }
        Ok(())
    }
    pub fn retry_permitted(&self, op: Uuid) -> Result<bool> {
        let path = self.local(op, "resume");
        if !path.try_exists()? {
            return Ok(false);
        }
        let value: Uuid = self
            .key
            .open(&self.intent(op, "resume"), &fs::read(path)?)?;
        Ok(value == op)
    }
    pub fn pause(&self, op: Uuid) -> Result<()> {
        remove(&self.local(op, "resume"))
    }
    pub fn start_download(
        &self,
        object: Uuid,
        version: Uuid,
        destination: PathBuf,
    ) -> Result<Uuid> {
        let op = Uuid::new_v4();
        let job = Download {
            object,
            version,
            destination,
        };
        persist(
            &self.local(op, "download"),
            &self.key.seal(&self.intent(op, "download"), &job)?,
        )?;
        Ok(op)
    }
    pub fn downloads(&self) -> Result<Vec<(Uuid, Download)>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(&self.objects.work)? {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != "download") {
                continue;
            }
            let op = path
                .file_stem()
                .and_then(|v| v.to_str())
                .and_then(|v| Uuid::parse_str(v).ok())
                .ok_or(Error::Integrity)?;
            let job = self
                .key
                .open(&self.intent(op, "download"), &fs::read(path)?)?;
            out.push((op, job));
        }
        Ok(out)
    }
    pub fn stop_download(&self, op: Uuid) -> Result<()> {
        remove(&self.local(op, "download"))
    }
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn restart_reopens_only_approved_work_and_keeps_paths_sealed() {
        let dir = tempfile::tempdir().unwrap();
        let key = SpaceKey::generate().unwrap();
        let code = key.recovery_code();
        let writer = Uuid::new_v4();
        let open = || async {
            VersionedStore::from_binding(
                ObjectStore::local_drafts(key.namespace(), dir.path())
                    .await
                    .unwrap(),
                SpaceKey::parse(&code).unwrap(),
                Protection::Encrypted,
                writer,
            )
            .unwrap()
        };
        let store = open().await;
        let op = Uuid::new_v4();
        assert!(!store.retry_permitted(op).unwrap());
        store.permit_retry(op).unwrap();
        let job = store
            .start_download(op, Uuid::new_v4(), "secret_file.txt".into())
            .unwrap();
        let path = store.local(job, "download");
        let content = fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&content).contains("secret_file"));
        drop(store);
        let store = open().await;
        assert!(store.retry_permitted(op).unwrap());
        store.pause(op).unwrap();
        assert!(!store.retry_permitted(op).unwrap());
        assert_eq!(store.downloads().unwrap()[0].1.object, op);
        fs::write(&path, b"modified").unwrap();
        assert!(store.downloads().is_err());
        store.stop_download(job).unwrap();
        assert!(store.downloads().unwrap().is_empty());
    }
}
