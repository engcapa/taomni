//! Per-file random identifier shared by normal and private provenance. It
//! carries no profile, session, URL, task, path or timestamp. The extra
//! witness prevents acting on a different object after inode reuse.
use super::{BrowserError, File, Path, fail};
pub(in crate::browser::download) fn ensure(f: &File, p: &Path) -> Result<String, BrowserError> {
    if let Some(id) = get(f, p)? {
        return Ok(id);
    }
    let id = uuid::Uuid::new_v4().to_string();
    #[cfg(unix)]
    super::super::provenance::attribute(f, c"user.taomni.file-id", &id)?;
    #[cfg(windows)]
    {
        use std::io::Write;
        use std::os::windows::fs::OpenOptionsExt;
        let _pin = pin(f, p)?;
        let mut s = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .custom_flags(0x0020_0000)
            .open(stream(p))
            .map_err(|_| fail())?;
        s.write_all(id.as_bytes())
            .and_then(|_| s.sync_all())
            .map_err(|_| fail())?;
    }
    if get(f, p)?.as_ref() != Some(&id) {
        return Err(fail());
    }
    Ok(id)
}
pub(super) fn get(f: &File, p: &Path) -> Result<Option<String>, BrowserError> {
    let _ = p;
    #[cfg(unix)]
    let data = super::super::provenance::read_attr(f, c"user.taomni.file-id");
    #[cfg(windows)]
    let data = {
        use std::io::Read;
        use std::os::windows::fs::OpenOptionsExt;
        let _pin = pin(f, p)?;
        match std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x0020_0000)
            .open(stream(p))
        {
            Ok(s) => {
                let mut b = Vec::new();
                s.take(64).read_to_end(&mut b).map_err(|_| fail())?;
                Some(b)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(fail()),
        }
    };
    #[cfg(not(any(windows, unix)))]
    let data: Option<Vec<u8>> = None;
    data.map(|b| {
        let v = String::from_utf8(b).map_err(|_| fail())?;
        if uuid::Uuid::parse_str(&v)
            .map(|x| x.to_string())
            .ok()
            .as_deref()
            != Some(v.as_str())
        {
            return Err(fail());
        }
        Ok(v)
    })
    .transpose()
}
#[cfg(windows)]
fn stream(p: &Path) -> std::ffi::OsString {
    let mut p = p.as_os_str().to_owned();
    p.push(":Taomni.FileId");
    p
}
#[cfg(windows)]
fn pin(f: &File, p: &Path) -> Result<File, BrowserError> {
    use std::os::windows::fs::OpenOptionsExt;
    // Share read/write, not delete: the ADS path cannot be renamed out from
    // underneath the live main-file handle while inspecting/creating it.
    let guard = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .custom_flags(0x0020_0000)
        .open(p)
        .map_err(|_| fail())?;
    if super::physical(f)? != super::physical(&guard)? {
        return Err(fail());
    }
    Ok(guard)
}
