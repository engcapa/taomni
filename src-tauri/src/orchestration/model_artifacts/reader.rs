//! Only the isolated inference runner can receive the location of a pinned
//! file. Its companion always verifies all bytes before parsing this image.
use super::{Folder, Model, Owner, Result, Stamp, catalog, denied};
use serde_json::{Value, json};
use std::path::PathBuf;

pub(in crate::orchestration) struct Image {
    pin: &'static Model,
    original: Stamp,
    folder: Folder,
}

impl Image {
    pub fn open(owner: &Owner, id: &str) -> Result<Self> {
        let pin = catalog::find(id)?;
        Self::bind(owner, pin)
    }
    fn bind(owner: &Owner, pin: &'static Model) -> Result<Self> {
        let folder =
            Folder::open(owner.data_dir().ok_or_else(denied)?, false)?.ok_or_else(denied)?;
        let original = folder.inspect(pin)?.ok_or_else(denied)?;
        if !original.installed || original.bytes != pin.bytes {
            return Err(denied());
        }
        Ok(Self {
            pin,
            original,
            folder,
        })
    }
    pub fn check(&self) -> Result<()> {
        if self.folder.inspect(self.pin)?.as_ref() != Some(&self.original) {
            return Err(denied());
        }
        Ok(())
    }
    pub fn pathname(&self) -> PathBuf {
        self.folder.path(self.pin, true)
    }
    pub fn id(&self) -> &str {
        &self.pin.id
    }
    pub fn details(&self) -> Value {
        json!(self.pin)
    }
}

pub(in crate::orchestration) fn present(owner: &Owner) -> Result<Vec<Value>> {
    let Some(folder) = Folder::open(owner.data_dir().ok_or_else(denied)?, false)? else {
        return Ok(vec![]);
    };
    let mut available = vec![];
    for pin in catalog::models()? {
        if folder
            .inspect(pin)?
            .is_some_and(|s| s.installed && s.bytes == pin.bytes)
        {
            available.push(json!(pin));
        }
    }
    Ok(available)
}

#[cfg(test)]
pub(in crate::orchestration) fn test_image(owner: &Owner) -> Image {
    static TEST: std::sync::LazyLock<Model> = std::sync::LazyLock::new(|| {
        let mut pin: Model = serde_json::from_value(json!(&catalog::models().unwrap()[0])).unwrap();
        pin.bytes = 6;
        pin.sha256 = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"sample"));
        pin
    });
    let folder = Folder::open(owner.data_dir().unwrap(), true)
        .unwrap()
        .unwrap();
    let path = folder.path(&TEST, true);
    crate::orchestration::provider_private::write_private_file(&path, b"sample").unwrap();
    Image::bind(owner, &TEST).unwrap()
}
