//! Package trust capabilities. Neither renderer paths nor JSON receipts can
//! construct a verified package or authorize code loading after a restart.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use tempfile::{NamedTempFile, TempDir};

use super::archive::{self, TreeDigests};
use super::catalog::{PLATFORMS, reject_symlink, valid_slug};
use super::install_timing::{InstallTiming, Phase};
use super::signature::{MAX_SIGNATURE_BYTES, SignatureVerifier, signature_envelope};
use super::{TrustError, TrustedComment, VerifiedCatalog, trusted_fields, verify_trusted_comment};
use crate::plugin::ModuleManifest;

const MAX_ARCHIVE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub(super) const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;
const TRUST_DIR: &str = ".taomni-trust";

pub(crate) fn installed_proof_paths(directory: &Path) -> (PathBuf, PathBuf) {
    let proof = directory.join(TRUST_DIR);
    (
        proof.join("package.taomni-plugin"),
        proof.join("signature.minisig"),
    )
}
pub(super) const KNOWN_PERMISSIONS: [&str; 15] = [
    "vault.ref",
    "vault.session-secret",
    "vault.fixed-key",
    "session.read",
    "network.egress",
    "fs.dataDir",
    "fs.readUserFile",
    "window.open",
    "capture.screen",
    "terminal.observe",
    "terminal.control",
    "chat.observe",
    "chat.control",
    "desktop.input",
    "backup.snapshot",
];

/// An archive snapshot with verified signature, metadata and exact tree. The
/// temporary directory and checksums are private so callers cannot turn an
/// arbitrary unpacked renderer directory into an install authorization.
#[derive(Debug)]
pub struct VerifiedPackage {
    directory: TempDir,
    archive: NamedTempFile,
    signature: String,
    archive_sha256: String,
    pub(super) manifest: ModuleManifest,
    pub(super) checksums: TreeDigests,
    pub(in crate::plugin) timing: InstallTiming,
}

#[derive(Debug, Clone)]
pub(super) struct InstalledPackage {
    pub(super) archive_sha256: String,
    signature_sha256: String,
    pub(super) manifest: ModuleManifest,
    pub(super) checksums: TreeDigests,
}

struct VerifiedArchiveSnapshot {
    workbench: bool,
    compat: Option<super::compat::Pin>,
    snapshot: NamedTempFile,
    archive_sha256: String,
    id: String,
    slug: String,
    version: String,
    api: String,
}

impl VerifiedPackage {
    pub fn from_catalog(
        archive: &Path,
        catalog: &VerifiedCatalog,
        plugin_id: &str,
        platform: &str,
    ) -> Result<Self, TrustError> {
        let plugin = catalog
            .catalog()
            .plugins
            .get(plugin_id)
            .ok_or_else(|| invalid("selected module is absent from the signed catalogue"))?;
        let asset = plugin
            .platforms
            .get(platform)
            .ok_or_else(|| invalid("selected module does not support this platform"))?;
        let expected = TrustedComment {
            id: &plugin.id,
            version: &plugin.version,
            platform,
            core_api_version: &plugin.core_api_version,
            sha256: &asset.sha256,
        };
        let package = Self::prepare(
            archive,
            &asset.signature,
            platform,
            &catalog.verifier,
            Some((&expected, asset.size)),
        )?;
        if plugin.document != package.manifest.document
            || plugin
                .kind
                .as_ref()
                .is_some_and(|kind| *kind != package.manifest.kind)
            || plugin
                .permissions
                .as_ref()
                .is_some_and(|permissions| *permissions != package.manifest.permissions)
        {
            return Err(invalid(
                "package document associations, permissions or category differ from the signed catalog",
            ));
        }
        Ok(package)
    }

    /// Offline packages pass the same signature, metadata and content checks.
    /// Their detached signature comes from the user's local sidecar file, but
    /// the verification key always comes from the application binary.
    pub fn from_offline(
        archive: &Path,
        detached_signature: &str,
        platform: &str,
    ) -> Result<Self, TrustError> {
        let verifier = match super::local_qa::candidate(detached_signature)? {
            Some(verifier) => verifier,
            None => super::compat::offline(detached_signature)?,
        };
        Self::prepare(archive, detached_signature, platform, &verifier, None)
    }

    pub fn manifest(&self) -> &ModuleManifest {
        &self.manifest
    }

    pub(crate) fn archive_sha256(&self) -> &str {
        &self.archive_sha256
    }

    pub(crate) fn directory(&self) -> &Path {
        self.directory.path()
    }

    pub(crate) fn check_contents(&self, path: &Path) -> Result<(), TrustError> {
        archive::check_tree(path, &self.checksums)
    }

    pub(crate) fn check_installed_contents(&self, path: &Path) -> Result<(), TrustError> {
        archive::check_installed_tree(path, &self.checksums)?;
        let proof = path.join(TRUST_DIR);
        reject_symlink(&proof)?;
        reject_symlink(&proof.join("package.taomni-plugin"))?;
        reject_symlink(&proof.join("signature.minisig"))?;
        let proof_digest =
            archive::hash_file(&mut File::open(proof.join("package.taomni-plugin"))?)?;
        let stored = read_signature_proof(&proof.join("signature.minisig"))?;
        if proof_digest != self.archive_sha256
            || signature_envelope(&stored)? != signature_envelope(&self.signature)?
        {
            return Err(invalid(
                "stored signature proof does not match the verified package",
            ));
        }
        Ok(())
    }

    pub(crate) fn persist_proof(&self, destination: &Path) -> Result<(), TrustError> {
        let proof = destination.join(TRUST_DIR);
        fs::create_dir(&proof)?;
        let archive = proof.join("package.taomni-plugin");
        fs::copy(self.archive.path(), &archive)?;
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(archive)?
            .sync_all()?;
        let mut signature = File::create(proof.join("signature.minisig"))?;
        signature.write_all(self.signature.as_bytes())?;
        signature.sync_all()?;
        #[cfg(unix)]
        File::open(proof)?.sync_all()?;
        Ok(())
    }

    pub(super) fn prepare(
        archive_path: &Path,
        detached: &str,
        platform: &str,
        verifier: &SignatureVerifier,
        expected: Option<(&TrustedComment<'_>, u64)>,
    ) -> Result<Self, TrustError> {
        let timing = InstallTiming::start(verifier.compat.is_some(), crate::qa_profile_active());
        timing.enter(Phase::AuthenticateSnapshot);
        let mut verified =
            verify_archive_snapshot(archive_path, detached, platform, verifier, expected)?;
        timing.enter(Phase::Extract);
        let directory = tempfile::tempdir()?;
        let inspection = archive::extract(
            verified.snapshot.as_file_mut(),
            directory.path(),
            MAX_MANIFEST_BYTES,
        )?;
        let manifest = validate_manifest(
            &inspection.manifest_bytes,
            &verified,
            platform,
            &inspection.checksums,
        )?;
        timing.enter(Phase::AwaitRegistry);
        Ok(Self {
            directory,
            archive: verified.snapshot,
            signature: detached.to_owned(),
            archive_sha256: verified.archive_sha256,
            manifest,
            checksums: inspection.checksums,
            timing,
        })
    }
}

fn verify_archive_snapshot(
    archive_path: &Path,
    detached: &str,
    platform: &str,
    verifier: &SignatureVerifier,
    expected: Option<(&TrustedComment<'_>, u64)>,
) -> Result<VerifiedArchiveSnapshot, TrustError> {
    if !PLATFORMS.contains(&platform) {
        return Err(invalid("unsupported plugin platform"));
    }
    reject_symlink(archive_path)?;
    let metadata = fs::symlink_metadata(archive_path)?;
    if !metadata.is_file() || metadata.len() > MAX_ARCHIVE_BYTES {
        return Err(invalid(
            "plugin archive must be a regular file no larger than 4 GiB",
        ));
    }
    let mut source = File::open(archive_path)?;
    if !source.metadata()?.is_file() {
        return Err(invalid("plugin archive must be a regular file"));
    }
    // Copy one private snapshot so unprivileged file mutation cannot swap bytes
    // after signature verification while reading or extracting archive entries.
    let mut snapshot = NamedTempFile::new()?;
    let copied = std::io::copy(
        &mut (&mut source).take(MAX_ARCHIVE_BYTES + 1),
        &mut snapshot,
    )?;
    if copied > MAX_ARCHIVE_BYTES || expected.is_some_and(|(_, size)| copied != size) {
        return Err(invalid(
            "archive size differs from the signed catalogue or exceeds 4 GiB",
        ));
    }
    snapshot.flush()?;
    let comment = verifier.verify_file(snapshot.as_file_mut(), detached)?;
    let fields = trusted_fields(&comment)?;
    let get = |name: &str| -> Result<&str, TrustError> {
        fields
            .get(name)
            .copied()
            .ok_or_else(|| invalid(&format!("signed metadata is missing {name}")))
    };
    let id = get("id")?;
    let version = get("version")?;
    let api = get("coreApiVersion")?;
    let sha256 = get("sha256")?;
    if get("platform")? != platform || api != crate::plugin::CORE_API_VERSION {
        return Err(invalid(
            "signed package platform or coreApiVersion is incompatible",
        ));
    }
    let slug = id
        .strip_prefix("taomni-plugin-")
        .filter(|slug| valid_slug(slug))
        .ok_or_else(|| invalid("signed plugin id is invalid"))?;
    super::compare_versions(version, version)?;
    snapshot.as_file_mut().seek(SeekFrom::Start(0))?;
    let actual_sha = archive::hash_file(snapshot.as_file_mut())?;
    if sha256 != actual_sha {
        return Err(invalid(
            "archive SHA-256 does not match its signed metadata",
        ));
    }
    if verifier.local_qa.is_some() && expected.is_some() {
        return Err(invalid("local QA package cannot come from a catalogue"));
    }
    if let Some((expected, _)) = expected {
        verify_trusted_comment(&comment, expected)?;
    }
    snapshot.as_file_mut().seek(SeekFrom::Start(0))?;
    if let Some(pin) = &verifier.workbench
        && (pin != &actual_sha || slug != "tao-browser" || platform != "windows-x86_64")
    {
        return Err(invalid("different workbench archive"));
    }
    if let Some(pin) = &verifier.compat
        && (verifier.workbench.is_some()
            || slug != "tao-browser"
            || pin.platform != platform
            || pin.version != version
            || pin.digest != actual_sha
            || expected.is_some())
    {
        return Err(invalid("different browser comparison archive"));
    }
    Ok(VerifiedArchiveSnapshot {
        workbench: verifier.workbench.is_some(),
        compat: verifier.compat.clone(),
        snapshot,
        archive_sha256: actual_sha,
        id: id.to_owned(),
        slug: slug.to_owned(),
        version: version.to_owned(),
        api: api.to_owned(),
    })
}

fn validate_manifest(
    raw_manifest: &[u8],
    verified: &VerifiedArchiveSnapshot,
    platform: &str,
    checksums: &TreeDigests,
) -> Result<ModuleManifest, TrustError> {
    if raw_manifest.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(invalid("module.json exceeds 2 MiB"));
    }
    let manifest: ModuleManifest = serde_json::from_slice(raw_manifest)?;
    if let Some(types) = &manifest.document {
        types.validate().map_err(invalid)?;
        if manifest.entry.frontend.is_none() {
            return Err(invalid("document renderer requires a frontend"));
        }
    }
    if manifest.id != verified.id
        || manifest.slug != verified.slug
        || manifest.version != verified.version
        || manifest.core_api_version != verified.api
        || !manifest.platforms.contains(platform)
        || manifest
            .platforms
            .iter()
            .any(|value| !PLATFORMS.contains(&value.as_str()))
        || manifest.data_dir != format!("plugins/{}", verified.slug)
    {
        return Err(invalid(
            "module.json does not match the signed package identity",
        ));
    }
    if manifest.entry.protocol != taomni_plugin_api::RPC_PROTOCOL_VERSION as u16 {
        return Err(invalid("module.json has an incompatible RPC protocol"));
    }
    if manifest
        .permissions
        .iter()
        .any(|permission| !KNOWN_PERMISSIONS.contains(&permission.as_str()))
    {
        return Err(invalid(
            "module.json declares a permission unknown to this core",
        ));
    }
    if let Some(pin) = &verified.compat {
        pin.check(&manifest, checksums)?;
    } else if verified.workbench {
        super::workbench::check(&manifest, checksums)?;
    } else if manifest.slug == "tao-browser" && !browser_control_only(&manifest) {
        use taomni_browser_routing::windows_release;
        if !windows_release::payload_for_manifest(
            platform,
            &serde_json::from_slice(raw_manifest)?,
            checksums,
            true,
        ) {
            return Err(invalid("unqualified browser module capability"));
        }
    }
    crate::plugin::services::manifest_grants(&manifest)
        .map_err(|_| invalid("module.json declares an unauthorized fixed-key owner"))?;
    for entry in [&manifest.entry.host, &manifest.entry.frontend]
        .into_iter()
        .flatten()
    {
        archive::validate_path(entry)?;
        if !checksums.contains_key(entry) {
            return Err(invalid("module entry is absent from the signed file tree"));
        }
    }
    crate::plugin::data_contract::validate_manifest(&manifest)
        .map_err(|error| invalid(&error.to_string()))?;
    Ok(manifest)
}

fn browser_control_only(manifest: &ModuleManifest) -> bool {
    // Disposable archives are only verified by the isolated, test-key runner.
    #[cfg(test)]
    if manifest.name == "Taomni CEF QA only"
        && manifest.entry.frontend.is_none()
        && manifest.permissions.is_empty()
        && manifest.backup_paths.is_empty()
        && manifest.tabs.is_empty()
        && manifest.vault_fixed_keys.is_empty()
    {
        return true;
    }
    // Support the signed control-only revision as well as the version
    // with Core-only page admission. Neither gets network permission.
    let mut commands = manifest.commands.clone();
    commands.remove("browser/openPage");
    manifest.status == crate::plugin::PluginStatus::Provisional
        && manifest.data_schema_version == 1
        && manifest.document.is_none()
        && manifest.min_core_version.is_some()
        && manifest.legacy_tables.is_empty()
        && manifest.vault_fixed_keys.is_empty()
        && manifest.backup_paths == ["plugins/tao-browser/data/preferences.json"]
        && manifest.snapshot == crate::plugin::SnapshotMode::File
        && manifest.permissions == ["fs.dataDir".to_owned()].into()
        && commands
            == [
                "browser/state",
                "browser/edit",
                "browser/resolve",
                "links/open",
                "links/claim",
            ]
            .map(String::from)
            .into()
        && manifest.entry.frontend.as_deref() == Some("frontend/index.js")
        && matches!(
            manifest.entry.host.as_deref(),
            Some("taomni-plugin-tao-browser" | "taomni-plugin-tao-browser.exe")
        )
        && manifest.tabs.len() == 1
        && manifest.tabs[0].kind == "tao-browser"
}

#[cfg(test)]
#[test]
fn browser_candidate_rejects_extra_commands_permissions_and_backup_paths() {
    use taomni_browser_routing::windows_release;
    let mut source: serde_json::Value =
        serde_json::from_str(include_str!("../../../plugins/tao-browser/module.json")).unwrap();
    let mut manifest: ModuleManifest = serde_json::from_value(source.clone()).unwrap();
    assert!(!browser_control_only(&manifest));
    source["entry"]["host"] = windows_release::HOST.into();
    assert!(windows_release::manifest_allowed(
        windows_release::PLATFORM,
        &source
    ));
    assert!(!windows_release::manifest_allowed(
        "darwin-aarch64",
        &source
    ));
    assert!(!windows_release::manifest_allowed("linux-x86_64", &source));
    // The previous settings-only package remains readable without inheriting
    // the new network grant or the stable release identity.
    manifest.status = crate::plugin::PluginStatus::Provisional;
    assert!(manifest.permissions.remove("network.egress"));
    assert!(browser_control_only(&manifest));
    let mut previous = manifest.clone();
    assert!(previous.commands.remove("browser/openPage"));
    assert!(browser_control_only(&previous));
    let mut changed = manifest.clone();
    changed.permissions.insert("network.egress".into());
    assert!(!browser_control_only(&changed));
    let mut changed = manifest.clone();
    changed.commands.insert("agent/start".into());
    assert!(!browser_control_only(&changed));
    let mut changed = manifest;
    changed.backup_paths.push("plugins/tao-browser/data".into());
    assert!(!browser_control_only(&changed));
}

/// Re-establish trust before scanning, enabling, rollback or code loading.
/// A forged receipt JSON is insufficient: retain and verify the actual signed
/// archive, then compare every installed payload byte with that archive.
pub fn verify_installed(path: &Path, platform: &str) -> Result<ModuleManifest, TrustError> {
    Ok(inspect_installed(path, platform)?.manifest)
}

pub(super) fn inspect_installed(
    path: &Path,
    platform: &str,
) -> Result<InstalledPackage, TrustError> {
    inspect_proof(path, platform, |signature| installed_key(path, signature))
}

fn installed_key(path: &Path, signature: &str) -> Result<SignatureVerifier, TrustError> {
    match super::local_qa::candidate(signature)? {
        Some(verifier) => Ok(verifier),
        None => super::workbench::installed_key(path),
    }
}

#[cfg(test)]
pub(super) fn verify_installed_with(
    path: &Path,
    platform: &str,
    verifier: &SignatureVerifier,
) -> Result<ModuleManifest, TrustError> {
    Ok(inspect_installed_with(path, platform, verifier)?.manifest)
}

#[cfg(test)]
pub(super) fn inspect_installed_with(
    path: &Path,
    platform: &str,
    verifier: &SignatureVerifier,
) -> Result<InstalledPackage, TrustError> {
    inspect_proof(path, platform, |_| Ok(verifier.clone()))
}

fn authenticate_proof(
    path: &Path,
    platform: &str,
    select: impl FnOnce(&str) -> Result<SignatureVerifier, TrustError>,
) -> Result<(VerifiedArchiveSnapshot, String), TrustError> {
    // The immutable version itself, its `versions`, slug and plugin-root
    // directories are part of the trust boundary, not just the leaf files.
    for ancestor in path.ancestors().take(4) {
        reject_symlink(ancestor)?;
    }
    let proof = path.join(TRUST_DIR);
    reject_symlink(&proof)?;
    let (archive_path, signature_path) = installed_proof_paths(path);
    reject_symlink(&signature_path)?;
    let signature = read_signature_proof(&signature_path)?;
    let verifier = select(&signature)?;
    if let Some(pin) = &verifier.local_qa {
        pin.check_path(path)?;
    }
    let verified = verify_archive_snapshot(&archive_path, &signature, platform, &verifier, None)?;
    let signature_sha256 = super::sha256_hex(signature_envelope(&signature)?.as_bytes());
    Ok((verified, signature_sha256))
}

fn inspect_proof(
    path: &Path,
    platform: &str,
    select: impl FnOnce(&str) -> Result<SignatureVerifier, TrustError>,
) -> Result<InstalledPackage, TrustError> {
    let (mut verified, signature_sha256) = authenticate_proof(path, platform, select)?;
    let inspection = archive::inspect(verified.snapshot.as_file_mut(), MAX_MANIFEST_BYTES)?;
    let manifest = validate_manifest(
        &inspection.manifest_bytes,
        &verified,
        platform,
        &inspection.checksums,
    )?;
    archive::check_installed_tree(path, &inspection.checksums)?;
    Ok(InstalledPackage {
        archive_sha256: verified.archive_sha256,
        signature_sha256,
        manifest,
        checksums: inspection.checksums,
    })
}

impl InstalledPackage {
    /// A supervised restart keeps the original process's grants. Re-select the
    /// signing key and authenticate every ZIP byte before reusing the original
    /// ZIP-to-file mapping. Even a valid replacement requires fresh activation.
    pub(super) fn reverify_for_restart(
        &self,
        path: &Path,
        read_manifest: impl FnOnce() -> Result<Vec<u8>, TrustError>,
    ) -> Result<(), TrustError> {
        let platform = host_platform();
        let (verified, signature_sha256) =
            authenticate_proof(path, platform, |signature| installed_key(path, signature))?;
        if verified.archive_sha256 != self.archive_sha256
            || signature_sha256 != self.signature_sha256
        {
            return Err(invalid("installed proof changed since host activation"));
        }
        let manifest = validate_manifest(&read_manifest()?, &verified, platform, &self.checksums)?;
        if manifest != self.manifest {
            return Err(invalid("installed manifest changed since host activation"));
        }
        archive::check_installed_tree(path, &self.checksums)
    }
}

fn read_signature_proof(path: &Path) -> Result<String, TrustError> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(invalid("signature proof must be a regular file"));
    }
    let mut signature = String::new();
    File::open(path)?
        .take(MAX_SIGNATURE_BYTES as u64 + 1)
        .read_to_string(&mut signature)?;
    Ok(signature)
}

pub fn host_platform() -> &'static str {
    crate::plugin::current_platform()
}

fn invalid(message: &str) -> TrustError {
    TrustError::Package(message.to_owned())
}
