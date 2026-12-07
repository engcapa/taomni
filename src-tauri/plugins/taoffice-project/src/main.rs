use std::{io, sync::Arc, time::Duration};
use taomni_plugin_sdk::{HostConfig, serve_stdio_with};

mod import;
mod mpp_export;
mod sessions;

const ID: &str = "taomni-plugin-taoffice-project";
const COMMANDS: [&str; 8] = [
    "project/begin",
    "project/append",
    "project/convert",
    "project/convert-file",
    "project/export-mpp",
    "project/export-mpp-file",
    "project/read",
    "project/close",
];

fn main() -> io::Result<()> {
    let config = HostConfig {
        plugin_id: ID.into(),
        plugin_version: env!("CARGO_PKG_VERSION").into(),
        commands: COMMANDS.map(str::to_owned).into_iter().collect(),
        permissions: ["fs.readUserFile".into()].into_iter().collect(),
        required_services: Default::default(),
        optional_services: Default::default(),
        operation_timeout: Duration::from_secs(25),
        snapshot_timeout: Duration::from_secs(10),
    };
    serve_stdio_with(config, |storage| {
        let storage =
            storage.ok_or_else(|| io::Error::other("TaOffice Project requires a profile lease"))?;
        let transfer_dir = storage
            .root()
            .path()
            .join("plugins")
            .join("taoffice-project")
            .join("runtime")
            .join("transfers");
        Ok(Arc::new(sessions::Projects::new(Some(transfer_dir))))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn installed_manifest_matches_the_native_handshake_version() {
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../module.json")).unwrap();
        assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    }
}
