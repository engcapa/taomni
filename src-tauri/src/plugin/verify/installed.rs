//! Reusable signed file identities for immutable assets and host supervision.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::plugin::ModuleManifest;

use super::archive::validate_path;
use super::catalog::reject_symlink;
use super::package::{InstalledPackage, MAX_MANIFEST_BYTES, inspect_installed};
use super::{TrustError, sha256_hex};

const MAX_ASSET_BYTES: u64 = 256 * 1024 * 1024;

/// Cache this only for the immutable version directory. The constructor
/// authenticates its signed package and full tree once; each actual asset
/// read still checks the bytes against the authenticated hash, closing the
/// mutation gap without re-extracting a potentially large archive per GET.
#[derive(Debug, Clone)]
pub struct InstalledTrust {
    directory: PathBuf,
    package: InstalledPackage,
}

impl InstalledTrust {
    pub fn verify(directory: &Path, platform: &str) -> Result<Self, TrustError> {
        Ok(Self {
            directory: directory.to_owned(),
            package: inspect_installed(directory, platform)?,
        })
    }

    pub fn manifest(&self) -> &ModuleManifest {
        &self.package.manifest
    }

    pub(in crate::plugin) fn archive_sha256(&self) -> &str {
        &self.package.archive_sha256
    }

    pub(in crate::plugin) fn reverify_for_restart(
        &self,
        directory: &Path,
        manifest: &ModuleManifest,
    ) -> Result<(), TrustError> {
        if directory != self.directory || manifest != self.manifest() {
            return Err(TrustError::Package("different host activation".into()));
        }
        self.package.reverify_for_restart(directory, || {
            self.read_bounded("module.json", MAX_MANIFEST_BYTES)
        })
    }

    /// Use the signed archive's digest. The executable may be signed and the
    /// index regenerated on the macOS signing machine after the host build.
    pub(crate) fn browser_index_digest(&self) -> Option<String> {
        if self.manifest().slug != "tao-browser"
            || self.manifest().id != "taomni-plugin-tao-browser"
        {
            return None;
        }
        self.package
            .checksums
            .get(taomni_browser_routing::windows_release::INDEX)
            .cloned()
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn contains_file(&self, relative: &str) -> bool {
        self.package.checksums.contains_key(relative)
    }

    /// `relative` is relative to the version directory, e.g.
    /// `frontend/index.js`. The returned bytes are exactly those hashed here;
    /// callers must not reopen the file after this method succeeds.
    pub fn read_file(&self, relative: &str) -> Result<Vec<u8>, TrustError> {
        self.read_bounded(relative, MAX_ASSET_BYTES)
    }

    fn read_bounded(&self, relative: &str, limit: u64) -> Result<Vec<u8>, TrustError> {
        validate_path(relative)?;
        let expected = self.package.checksums.get(relative).ok_or_else(|| {
            TrustError::Package("asset is absent from the signed file tree".into())
        })?;
        for ancestor in self.directory.ancestors().take(4) {
            reject_symlink(ancestor)?;
        }
        let mut path = self.directory.clone();
        for component in relative.split('/') {
            path.push(component);
            reject_symlink(&path)?;
        }
        let mut file = File::open(&path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() > limit {
            return Err(TrustError::Package(
                "asset is not a regular file or exceeds its size limit".into(),
            ));
        }
        let canonical = fs::canonicalize(&path)?;
        if !canonical.starts_with(fs::canonicalize(&self.directory)?) {
            return Err(TrustError::Package(
                "asset escapes the verified version directory".into(),
            ));
        }
        let mut bytes = Vec::new();
        (&mut file).take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit || sha256_hex(&bytes) != *expected {
            return Err(TrustError::Package(
                "asset bytes differ from the signed package".into(),
            ));
        }
        Ok(bytes)
    }
}
