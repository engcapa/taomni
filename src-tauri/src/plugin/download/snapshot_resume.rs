use super::{DownloadError, paths};
use reqwest::header::HeaderValue;
use std::path::{Path, PathBuf};
use tokio::io::AsyncReadExt;

fn sidecar(partial: &Path) -> PathBuf {
    partial.with_extension("etag")
}

fn strong(tag: &HeaderValue) -> bool {
    let tag = tag.as_bytes();
    (2..=1024).contains(&tag.len())
        && tag[0] == b'"'
        && tag[tag.len() - 1] == b'"'
        && tag[1..tag.len() - 1].iter().all(|byte| *byte != b'"')
}

pub(super) async fn read(partial: &Path) -> Result<Option<HeaderValue>, DownloadError> {
    let path = paths::canonical_candidate(&sidecar(partial))?;
    let file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(1025).read_to_end(&mut bytes).await?;
    Ok(HeaderValue::from_bytes(&bytes).ok().filter(strong))
}

pub(super) async fn write(partial: &Path, tag: Option<&HeaderValue>) -> Result<(), DownloadError> {
    let path = sidecar(partial);
    match tokio::fs::remove_file(&path).await {
        Ok(()) => (),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    if let Some(tag) = tag.filter(|tag| strong(tag)) {
        let mut options = tokio::fs::OpenOptions::new();
        let mut file = options.write(true).create_new(true).open(path).await?;
        use tokio::io::AsyncWriteExt;
        file.write_all(tag.as_bytes()).await?;
        file.sync_all().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn restores_only_strong_validators_for_a_partial_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let partial = root.path().join("rates.partial");
        assert!(read(&partial).await.unwrap().is_none());
        let original = HeaderValue::from_static("\"rates-v1\"");
        write(&partial, Some(&original)).await.unwrap();
        assert_eq!(read(&partial).await.unwrap(), Some(original));
        let weak = HeaderValue::from_static("W/\"rates-v2\"");
        write(&partial, Some(&weak)).await.unwrap();
        assert!(read(&partial).await.unwrap().is_none());
        let malformed = HeaderValue::from_static("\"broken\"tag\"");
        write(&partial, Some(&malformed)).await.unwrap();
        assert!(read(&partial).await.unwrap().is_none());
    }
}
