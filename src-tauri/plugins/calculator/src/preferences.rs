use crate::rates::Snapshot;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
use taomni_plugin_api::{ErrorCode, RpcError};

const FILE_NAME: &str = "preferences.json";
const MAX_BYTES: u64 = 4096;
const RATES_FILE: &str = "rates.json";

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    mode: Mode,
    base: u8,
    word_size: u8,
    angle: Angle,
    format: Format,
    places: u8,
    group: bool,
    trailing_zeros: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Basic,
    Advanced,
    Financial,
    Programming,
    Keyboard,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Angle {
    Degrees,
    Radians,
    Gradians,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Format {
    Automatic,
    Fixed,
    Scientific,
    Engineering,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    schema: u8,
    options: Options,
}

impl Preferences {
    fn usable(&self) -> bool {
        self.schema == 1
            && matches!(self.options.base, 2 | 8 | 10 | 16)
            && matches!(self.options.word_size, 8 | 16 | 32 | 64)
            && self.options.places <= 30
    }
}

pub struct Store {
    profile: PathBuf,
    access: Mutex<()>,
}

fn data_error(_: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::InvalidState, "Calculator data are unavailable")
}

fn reparse(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

impl Store {
    pub fn new(profile: PathBuf) -> Self {
        Self {
            profile,
            access: Mutex::new(()),
        }
    }

    fn directory(&self, create: bool) -> io::Result<PathBuf> {
        let mut directory = self.profile.clone();
        for part in ["plugins", "calculator", "data"] {
            directory.push(part);
            if create {
                match fs::create_dir(&directory) {
                    Ok(()) => (),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                    Err(error) => return Err(error),
                }
            }
            let meta = fs::symlink_metadata(&directory)?;
            if !meta.is_dir() || reparse(&meta) {
                return Err(io::Error::other(
                    "Expected an ordinary module data directory",
                ));
            }
        }
        Ok(directory)
    }

    fn readable_file(directory: &Path, name: &str) -> io::Result<Option<PathBuf>> {
        let file = directory.join(name);
        match fs::symlink_metadata(&file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Ok(meta) if meta.is_file() && !reparse(&meta) => Ok(Some(file)),
            Ok(_) => Err(io::Error::other(
                "Expected an ordinary calculator data file",
            )),
            Err(error) => Err(error),
        }
    }

    pub fn read(&self) -> Result<Value, RpcError> {
        let _access = self.access.lock().map_err(data_error)?;
        let stored = self
            .read_data::<Preferences>(FILE_NAME)?
            .filter(Preferences::usable);
        serde_json::to_value(stored).map_err(data_error)
    }

    pub fn write(
        &self,
        value: Value,
        current: impl Fn() -> Result<(), RpcError>,
    ) -> Result<Value, RpcError> {
        let preferences: Preferences = serde_json::from_value(value)
            .map_err(|_| RpcError::from_code(ErrorCode::InvalidParams))?;
        if !preferences.usable() {
            return Err(RpcError::from_code(ErrorCode::InvalidParams));
        }
        let _access = self.access.lock().map_err(data_error)?;
        self.write_data(FILE_NAME, &preferences, current)
    }

    pub fn read_rates(&self) -> Result<Value, RpcError> {
        let _access = self.access.lock().map_err(data_error)?;
        let snapshot = self
            .read_data::<Snapshot>(RATES_FILE)?
            .filter(Snapshot::usable);
        serde_json::to_value(snapshot).map_err(data_error)
    }

    pub fn accept_rates(
        &self,
        xml: &str,
        current: impl Fn() -> Result<(), RpcError>,
    ) -> Result<Value, RpcError> {
        let snapshot = Snapshot::parse(xml)
            .map_err(|message| RpcError::new(ErrorCode::InvalidParams, message))?;
        let _access = self.access.lock().map_err(data_error)?;
        if self
            .read_data::<Snapshot>(RATES_FILE)?
            .is_some_and(|saved| saved.usable() && saved.date > snapshot.date)
        {
            return Err(RpcError::new(
                ErrorCode::InvalidParams,
                "ECB feed is older than the saved reference rates",
            ));
        }
        self.write_data(RATES_FILE, &snapshot, current)
    }

    fn read_data<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<Option<T>, RpcError> {
        let directory = match self.directory(false) {
            Ok(directory) => directory,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(data_error(error)),
        };
        let Some(path) = Self::readable_file(&directory, name).map_err(data_error)? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        fs::File::open(path)
            .map_err(data_error)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(data_error)?;
        Ok((bytes.len() <= MAX_BYTES as usize)
            .then(|| serde_json::from_slice(&bytes).ok())
            .flatten())
    }

    fn write_data(
        &self,
        name: &str,
        value: &impl Serialize,
        current: impl Fn() -> Result<(), RpcError>,
    ) -> Result<Value, RpcError> {
        current()?;
        let directory = self.directory(true).map_err(data_error)?;
        Self::readable_file(&directory, name).map_err(data_error)?;
        let encoded = serde_json::to_vec(value).map_err(data_error)?;
        let mut temporary = tempfile::NamedTempFile::new_in(&directory).map_err(data_error)?;
        temporary.write_all(&encoded).map_err(data_error)?;
        temporary.as_file().sync_all().map_err(data_error)?;
        current()?;
        temporary
            .persist(directory.join(name))
            .map_err(data_error)?;
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings() -> Value {
        json!({"schema":1,"options":{
            "mode":"financial", "base":16, "wordSize":64, "angle":"degrees",
            "format":"fixed", "places":3, "group":true, "trailingZeros":true
        }})
    }

    #[test]
    fn preferences_persist_across_hosts_and_invalid_writes_preserve_the_current_file() {
        let temporary = tempfile::tempdir().unwrap();
        let store = Store::new(temporary.path().to_path_buf());
        assert_eq!(store.read().unwrap(), Value::Null);
        let expected = settings();
        store.write(expected.clone(), || Ok(())).unwrap();
        let mut wrong = expected.clone();
        wrong["options"]["base"] = json!(7);
        assert!(store.write(wrong, || Ok(())).is_err());
        assert_eq!(
            Store::new(temporary.path().to_path_buf()).read().unwrap(),
            expected
        );
    }

    #[test]
    fn a_corrupt_preferences_file_loads_defaults() {
        let temporary = tempfile::tempdir().unwrap();
        let store = Store::new(temporary.path().to_path_buf());
        fs::write(store.directory(true).unwrap().join(FILE_NAME), "broken").unwrap();
        assert_eq!(store.read().unwrap(), Value::Null);
        assert!(
            store
                .write(settings(), || Err(RpcError::from_code(
                    ErrorCode::InvalidState
                )))
                .is_err()
        );
        assert_eq!(store.read().unwrap(), Value::Null);
    }
}
