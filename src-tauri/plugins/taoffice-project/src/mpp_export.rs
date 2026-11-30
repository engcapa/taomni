pub const MAX_MPP_BYTES: usize = 32 * 1024 * 1024;

#[cfg(not(windows))]
pub fn export_mpp(
    _xml: &[u8],
    _check: impl FnMut() -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    Err("MPP export requires Microsoft Project desktop on Windows.".into())
}

#[cfg(windows)]
pub use windows::export_mpp;

#[cfg(windows)]
mod windows {
    use super::MAX_MPP_BYTES;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::ffi::OsString;
    use std::io::{Read, Seek};
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::sync::Mutex;
    use std::time::Duration;

    const CREATE_NO_WINDOW: u32 = 0x08000000;
    const SCRIPT: &str = include_str!("mpp_export.ps1");
    static EXPORT: Mutex<()> = Mutex::new(());

    pub fn export_mpp(
        xml: &[u8],
        mut check: impl FnMut() -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        let _export = EXPORT
            .try_lock()
            .map_err(|_| "Another MPP export is already running.")?;
        let content = std::str::from_utf8(xml).map_err(|error| error.to_string())?;
        if !content.contains("http://schemas.microsoft.com/project")
            || content.contains("<!DOCTYPE")
            || content.contains("<!ENTITY")
        {
            return Err("Expected a Microsoft Project XML schedule.".into());
        }
        check()?;
        let temp = tempfile::Builder::new()
            .prefix("taoffice-mpp-")
            .tempdir()
            .map_err(display)?;
        let input = temp.path().join("schedule.xml");
        let output = temp.path().join("schedule.mpp");
        std::fs::write(&input, xml).map_err(display)?;
        let mut log = tempfile::tempfile().map_err(display)?;
        let stderr = log.try_clone().map_err(display)?;
        let system_root =
            std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows"));
        let powershell =
            PathBuf::from(system_root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let script = STANDARD.encode(
            SCRIPT
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        let mut child = Command::new(powershell)
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-STA",
                "-EncodedCommand",
                &script,
            ])
            .env("TAOMNI_PROJECT_XML", &input)
            .env("TAOMNI_PROJECT_MPP", &output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
            .map_err(display)?;
        let status = loop {
            match check().and_then(|()| child.try_wait().map_err(display)) {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(Duration::from_millis(80)),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(error);
                }
            }
        };
        if !status.success() {
            log.rewind().map_err(display)?;
            let mut details = String::new();
            log.take(4096)
                .read_to_string(&mut details)
                .map_err(display)?;
            return Err(if details.trim().is_empty() {
                "Microsoft Project could not export this schedule.".into()
            } else {
                details.trim().to_owned()
            });
        }
        let file = std::fs::File::open(output).map_err(display)?;
        let mut bytes = Vec::new();
        file.take((MAX_MPP_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(display)?;
        check()?;
        if bytes.len() > MAX_MPP_BYTES || !bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
            return Err("Microsoft Project did not produce a supported MPP file.".into());
        }
        Ok(bytes)
    }

    fn display(error: impl std::fmt::Display) -> String {
        error.to_string()
    }
}
