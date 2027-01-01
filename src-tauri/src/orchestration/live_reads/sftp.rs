//! One preview in an existing desktop SFTP session. SFTP v3 has no stable
//! file ID. Equal attributes cannot rule out a same-size, same-time swap.
use super::{OrchestrationError, denied, unavailable};
use russh_sftp::client::{
    SftpSession,
    fs::{File, Metadata},
};
use tokio::io::{AsyncRead, AsyncReadExt};
use zeroize::Zeroizing;

const LIMIT: u64 = 16 * 1024;
type Result<T> = std::result::Result<T, OrchestrationError>;

// Keep the observations separate so the same read order and close path
// can be exercised with an in-memory file and no server.
trait Source {
    type Handle: AsyncRead + Unpin;
    async fn realpath(&self, path: &str) -> Result<String>;
    async fn lstat(&self, path: &str) -> Result<Metadata>;
    async fn open_read(&self, path: &str) -> Result<Self::Handle>;
    async fn fstat(&self, file: &Self::Handle) -> Result<Metadata>;
    async fn close_file(&self, file: Self::Handle) -> Result<()>;
}

impl Source for SftpSession {
    type Handle = File;

    async fn realpath(&self, path: &str) -> Result<String> {
        self.canonicalize(path).await.map_err(|_| unavailable())
    }

    async fn lstat(&self, path: &str) -> Result<Metadata> {
        self.symlink_metadata(path).await.map_err(|_| unavailable())
    }

    async fn open_read(&self, path: &str) -> Result<File> {
        self.open(path).await.map_err(|_| unavailable())
    }

    async fn fstat(&self, file: &File) -> Result<Metadata> {
        file.metadata().await.map_err(|_| unavailable())
    }

    async fn close_file(&self, file: File) -> Result<()> {
        file.close().await.map_err(|_| unavailable())
    }
}

async fn inspect(source: &impl Source, home: &str, path: &str) -> Result<Metadata> {
    if source.realpath(".").await? != home || source.realpath(path).await? != path {
        return Err(denied());
    }
    source.lstat(path).await
}

fn verify(original: &Metadata, current: Metadata) -> Result<()> {
    // Reading can advance atime. Every other reported attribute must
    // preserve its presence and value, including optional ownership.
    if current.permissions != original.permissions
        || current.size != original.size
        || current.mtime != original.mtime
        || current.uid != original.uid
        || current.gid != original.gid
        || current.user != original.user
        || current.group != original.group
    {
        return Err(denied());
    }
    Ok(())
}

async fn read(source: &impl Source, home: &str, path: &str) -> Result<Zeroizing<String>> {
    let original = inspect(source, home, path).await?;
    if !original.is_regular() || original.mtime.is_none() {
        return Err(denied());
    }
    let size = original.size.filter(|n| *n <= LIMIT).ok_or_else(denied)?;
    let mut file = source.open_read(path).await?;
    let result = async {
        verify(&original, source.fstat(&file).await?)?;
        let mut text = Zeroizing::new(String::new());
        (&mut file)
            .take(size + 1)
            .read_to_string(&mut text)
            .await
            .map_err(|_| unavailable())?;
        if text.len() as u64 != size || text.contains('\0') {
            return Err(denied());
        }
        verify(&original, source.fstat(&file).await?)?;
        verify(&original, inspect(source, home, path).await?)?;
        Ok(text)
    }
    .await;
    // Await CLOSE even on a failed read. The shared session stays open.
    let closed = source.close_file(file).await;
    let text = result?;
    closed?;
    Ok(text)
}

pub(super) async fn preview(
    channel: &SftpSession,
    home: &str,
    path: &str,
) -> Result<Zeroizing<String>> {
    read(channel, home, path).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, io::Cursor};

    const HOME: &str = "/data/项目";
    const PATH: &str = "/data/项目/report.txt";
    const CHECKS: [&str; 9] = [
        "home", "path", "lstat", "open", "fstat", "fstat", "home", "path", "lstat",
    ];

    struct Script {
        // Path before, handle before, handle after, path after.
        attrs: [Metadata; 4],
        home: [&'static str; 2],
        path: [&'static str; 2],
        data: Vec<u8>,
        step: Cell<usize>,
        closed_at: Cell<Option<u64>>,
        fail: Option<usize>,
    }

    impl Script {
        fn new(data: &[u8]) -> Self {
            let attrs = Metadata {
                permissions: Some(0o100640),
                size: Some(data.len() as u64),
                mtime: Some(42),
                uid: Some(101),
                gid: Some(23),
                ..Metadata::default()
            };
            Self {
                attrs: std::array::from_fn(|_| attrs.clone()),
                home: [HOME; 2],
                path: [PATH; 2],
                data: data.to_vec(),
                step: Cell::new(0),
                closed_at: Cell::new(None),
                fail: None,
            }
        }

        fn check(&self, call: &str) -> Result<usize> {
            let index = self.step.get();
            assert_eq!(CHECKS[index], call);
            self.step.set(index + 1);
            if self.fail == Some(index) {
                return Err(unavailable());
            }
            Ok(index)
        }

        async fn rejected(&self) {
            let result = read(self, HOME, PATH).await.unwrap_err();
            assert_eq!(result.message_key, "orch.error.sessionBindingRequired");
        }
    }

    impl Source for Script {
        type Handle = Cursor<Vec<u8>>;

        async fn realpath(&self, path: &str) -> Result<String> {
            if path == "." {
                let step = self.check("home")?;
                return Ok(self.home[usize::from(step != 0)].into());
            }
            assert_eq!(path, PATH);
            let step = self.check("path")?;
            Ok(self.path[usize::from(step != 1)].into())
        }

        async fn lstat(&self, path: &str) -> Result<Metadata> {
            assert_eq!(path, PATH);
            let step = self.check("lstat")?;
            Ok(self.attrs[if step == 2 { 0 } else { 3 }].clone())
        }

        async fn open_read(&self, path: &str) -> Result<Self::Handle> {
            assert_eq!(path, PATH);
            self.check("open")?;
            Ok(Cursor::new(self.data.clone()))
        }

        async fn fstat(&self, file: &Self::Handle) -> Result<Metadata> {
            let step = self.check("fstat")?;
            assert_eq!(
                file.position(),
                if step == 4 { 0 } else { self.data.len() as u64 }
            );
            Ok(self.attrs[if step == 4 { 1 } else { 2 }].clone())
        }

        async fn close_file(&self, file: Self::Handle) -> Result<()> {
            assert_eq!(self.closed_at.replace(Some(file.position())), None);
            if self.fail == Some(CHECKS.len()) {
                return Err(unavailable());
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn r2486_preview_requires_regular_file_type_size_and_modified_time_before_open() {
        let invalid: [fn(&mut Metadata); 6] = [
            |m| m.permissions = None,
            |m| m.permissions = Some(0o120777),
            |m| m.permissions = Some(0o040755),
            |m| m.size = None,
            |m| m.size = Some(LIMIT + 1),
            |m| m.mtime = None,
        ];
        for change in invalid {
            let mut script = Script::new(b"ok");
            change(&mut script.attrs[0]);
            script.rejected().await;
            assert_eq!(script.step.get(), 3);
            assert_eq!(script.closed_at.get(), None);
        }
    }

    #[tokio::test]
    async fn r2487_both_handle_checks_and_the_final_path_must_match_the_original() {
        let changes: [fn(&mut Metadata); 12] = [
            |m| m.permissions = Some(0o120640),
            |m| m.permissions = Some(0o100644),
            |m| m.size = Some(3),
            |m| m.size = None,
            |m| m.mtime = Some(43),
            |m| m.mtime = None,
            |m| m.uid = Some(102),
            |m| m.uid = None,
            |m| m.gid = Some(24),
            |m| m.gid = None,
            |m| m.user = Some("other".into()),
            |m| m.group = Some("other".into()),
        ];
        for index in 1..=3 {
            for change in changes {
                let mut script = Script::new(b"ok");
                change(&mut script.attrs[index]);
                script.rejected().await;
                assert_eq!(script.closed_at.get(), Some(if index == 1 { 0 } else { 2 }));
            }
        }
    }

    #[tokio::test]
    async fn r2487_reconnected_home_or_resolved_path_cannot_replace_the_approved_location() {
        for index in 0..=1 {
            for change_home in [false, true] {
                let mut script = Script::new(b"ok");
                if change_home {
                    script.home[index] = "/other";
                } else {
                    script.path[index] = "/other/report.txt";
                }
                script.rejected().await;
                assert_eq!(
                    script.closed_at.get(),
                    if index == 0 { None } else { Some(2) }
                );
            }
        }
    }

    #[tokio::test]
    async fn r2488_preview_must_read_exactly_the_original_number_of_utf8_bytes() {
        for data in [
            Vec::new(),
            "报告".as_bytes().to_vec(),
            vec![b'a'; LIMIT as usize],
        ] {
            let mut script = Script::new(&data);
            for attrs in &mut script.attrs {
                attrs.uid = None;
                attrs.gid = None;
            }
            script.attrs[2].atime = Some(44);
            let text = read(&script, HOME, PATH).await.unwrap();
            assert_eq!(text.as_bytes(), data.as_slice());
            assert_eq!(script.closed_at.get(), Some(data.len() as u64));
            assert_eq!(script.step.get(), CHECKS.len());
        }
        for data in [b"x".as_slice(), b"extra", b"a\0", b"\xffa"] {
            let mut script = Script::new(b"ok");
            script.data = data.to_vec();
            assert!(read(&script, HOME, PATH).await.is_err());
            assert_eq!(script.closed_at.get(), Some(data.len().min(3) as u64));
        }
    }

    #[tokio::test]
    async fn r2489_errors_never_return_content_and_every_opened_file_is_closed_once() {
        for step in 0..=CHECKS.len() {
            let mut script = Script::new(b"ok");
            script.fail = Some(step);
            let error = read(&script, HOME, PATH).await.unwrap_err();
            assert_eq!(error.message_key, "orch.error.sessionReadUnavailable");
            assert_eq!(script.closed_at.get().is_some(), step > 3);
        }
    }
}
