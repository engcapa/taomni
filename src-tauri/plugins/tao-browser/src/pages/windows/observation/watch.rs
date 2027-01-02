//! A separate comparison-only record of the first fault *after* admission.
//! A successful audit performs no I/O and does not emit a second admission.
use crate::pages::contexts::directory;
use std::{fs, io, path::Path};
use uuid::Uuid;

const STAGES: &[&str] = &[
    "watch-control",
    "verify-boundary",
    "job",
    "child-image",
    "child-job",
    "child-path",
    "child-file",
    "renderer-exit",
    "media-exit",
    "storage-exit",
    "required-exit",
    "unverified-exit",
    "renderer-churn",
    "child-command",
    "network-token",
    "gpu-token",
    "child-token",
    "required-children",
    "sockets",
    "socket-browser-v4",
    "socket-browser-v6",
    "socket-service-v4",
    "socket-service-v6",
    "gpu-modules",
    "gpu-warp",
    "gpu-swiftshader",
    "gpu-missing-d3d11",
    "renderer-settle",
    "renderer-missing",
    "renderer-rescan",
    "renderer-unannounced",
    "exit-code",
    "exit-ack",
    "exit-census",
    "exit-intents",
    "exit-ownership",
    "exit-dictionaries",
    "exit-container",
    "exit-files",
];

pub(super) fn write(install: &Path, stage: &str, line: u32, error: &io::Error) -> io::Result<()> {
    let Some(module) = install.parent().and_then(Path::parent) else {
        return Ok(());
    };
    if !module.ends_with("com.taomni.app.qa/plugins/tao-browser") || !STAGES.contains(&stage) {
        return Ok(());
    }
    let kind = match error.kind() {
        io::ErrorKind::TimedOut => "timeout",
        io::ErrorKind::BrokenPipe | io::ErrorKind::UnexpectedEof | io::ErrorKind::NotConnected => {
            "closed"
        }
        _ if error.raw_os_error().is_some() => "system",
        _ => "refused",
    };
    let dir = directory(&module.join("data"), ".qa-browser-watch")?;
    if fs::read_dir(&dir)?.take(256).count() == 256 {
        return Ok(());
    }
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer(
        file.as_file_mut(),
        &serde_json::json!({"schema": 1, "stage": stage, "kind": kind, "line": line}),
    )
    .map_err(io::Error::other)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(dir.join(format!("{}.json", Uuid::new_v4())))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::windows::observation::{failure, observe_watch, stage};

    #[test]
    fn only_failure_writes_an_independent_bounded_record_without_error_text() {
        let temp = tempfile::tempdir().unwrap();
        let module = temp.path().join("com.taomni.app.qa/plugins/tao-browser");
        let install = module.join("versions/0.2.0");
        let output = module.join("data/.qa-browser-watch");
        fs::create_dir_all(module.join("data")).unwrap();
        fs::create_dir_all(&install).unwrap();
        observe_watch(&install, || Ok(())).unwrap();
        assert!(!output.exists());
        let reject = || {
            stage("child-command");
            failure(419);
            Err(io::Error::other("secret path or URL"))
        };
        for _ in 0..2 {
            assert_eq!(
                observe_watch(&install, reject).unwrap_err().to_string(),
                "secret path or URL"
            );
        }
        let rows = fs::read_dir(&output)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(rows.len(), 2);
        for row in rows {
            let actual: serde_json::Value =
                serde_json::from_slice(&fs::read(row.path()).unwrap()).unwrap();
            assert_eq!(
                actual,
                serde_json::json!({
                    "schema": 1, "stage": "child-command", "line": 419, "kind": "refused"
                })
            );
        }
        assert!(!module.join("data/.qa-browser-metrics").exists());
        write(&install, "sensitive text", 9, &io::Error::other("secret")).unwrap();
        assert_eq!(fs::read_dir(&output).unwrap().count(), 2);
        let other = temp.path().join("com.taomni.app/plugins/tao-browser");
        fs::create_dir_all(other.join("data")).unwrap();
        assert!(observe_watch(&other.join("versions/0.2.0"), reject).is_err());
        assert!(!other.join("data/.qa-browser-watch").exists());
    }
}
