mod edits;
mod sessions;

use std::{io, sync::Arc, time::Duration};
use taomni_plugin_sdk::{HostConfig, serve_stdio_with};

const COMMANDS: [&str; 11] = [
    "pdf/begin",
    "pdf/append",
    "pdf/open",
    "pdf/apply",
    "pdf/history",
    "pdf/snapshot",
    "pdf/extract",
    "pdf/releaseExtract",
    "pdf/readChunk",
    "pdf/markSaved",
    "pdf/close",
];

fn main() -> io::Result<()> {
    serve_stdio_with(
        HostConfig {
            plugin_id: "taomni-plugin-taoffice-pdf".into(),
            plugin_version: env!("CARGO_PKG_VERSION").into(),
            commands: COMMANDS.map(str::to_owned).into_iter().collect(),
            permissions: ["fs.readUserFile".into()].into_iter().collect(),
            required_services: Default::default(),
            optional_services: Default::default(),
            operation_timeout: Duration::from_secs(30),
            snapshot_timeout: Duration::from_secs(10),
        },
        |storage| {
            storage.ok_or_else(|| io::Error::other("TaOffice PDF requires a profile lease"))?;
            Ok(Arc::new(sessions::Documents::default()))
        },
    )
}
