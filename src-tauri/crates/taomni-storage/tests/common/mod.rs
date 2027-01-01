use async_trait::async_trait;
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use taomni_storage::*;
use uuid::Uuid;

#[derive(Default)]
pub struct Memory {
    pub files: Mutex<Vec<(String, Vec<u8>)>>,
    pub lose_ack: AtomicBool,
    pub loop_cursor: AtomicBool,
}

impl Memory {
    pub async fn bind(self: &Arc<Self>, id: Uuid, root: &Path) -> ObjectStore {
        ObjectStore::bind(self.clone(), id, root, Access::Append)
            .await
            .unwrap()
    }
}

#[async_trait]
impl StorageProvider for Memory {
    async fn list(&self, prefix: &str, cursor: Option<&str>, _: &Context) -> Result<Page> {
        let start = cursor.unwrap_or("0").parse::<usize>().unwrap();
        let files = self.files.lock().unwrap();
        let entries = files
            .iter()
            .enumerate()
            .skip(start)
            .take(1)
            .filter(|(_, (key, _))| key.starts_with(prefix))
            .map(|(i, (key, _))| ObjectRef {
                key: key.clone(),
                locator: i.to_string(),
            })
            .collect();
        let next = if self.loop_cursor.load(Ordering::SeqCst) {
            Some("0".into())
        } else {
            (start + 1 < files.len()).then(|| (start + 1).to_string())
        };
        Ok(Page { entries, next })
    }
    async fn append(&self, key: &str, upload: &Upload<'_>, _: &Context) -> Result<ObjectRef> {
        let bytes = std::fs::read(upload.path)?;
        let mut files = self.files.lock().unwrap();
        let locator = files.len().to_string();
        files.push((key.to_owned(), bytes));
        if self.lose_ack.swap(false, Ordering::SeqCst) {
            return Err(Error::Unknown);
        }
        Ok(ObjectRef {
            key: key.into(),
            locator,
        })
    }
    async fn download(&self, object: &ObjectRef, to: &Path, limit: u64, _: &Context) -> Result<()> {
        let files = self.files.lock().unwrap();
        let (key, bytes) = &files[object.locator.parse::<usize>().unwrap()];
        assert_eq!(key, &object.key);
        if bytes.len() as u64 > limit {
            return Err(Error::Limit);
        }
        std::fs::write(to, bytes)?;
        Ok(())
    }
}
