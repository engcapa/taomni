use super::Feishu;
use crate::{Context, Error, ObjectRef, Result};
use reqwest::header::{CONTENT_RANGE, RANGE};
use std::path::Path;
use tokio::io::AsyncWriteExt;

fn validate_range(header: &str, start: u64) -> Option<u64> {
    let (range, total) = header.strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = range.split_once('-')?;
    let total = total.parse::<u64>().ok()?;
    (first.parse::<u64>().ok()? == start
        && last.parse::<u64>().ok()?.checked_add(1)? == total
        && start < total)
        .then_some(total)
}

impl Feishu {
    pub(super) async fn download_file(
        &self,
        object: &ObjectRef,
        version: Option<&str>,
        to: &Path,
        limit: u64,
        ctx: &Context,
    ) -> Result<()> {
        let partial = self.state_path(
            "download",
            &format!("{}:{version:?}:{}", object.locator, object.key),
        );
        let _lock = super::lock(&partial)?;
        let mut start = match std::fs::symlink_metadata(&partial) {
            Ok(meta) if meta.is_file() && meta.len() <= limit => meta.len(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            _ => return Err(Error::Integrity),
        };
        let url = format!("{}/files/{}/download", self.base, object.locator);
        let (mut response, total) = loop {
            ctx.check()?;
            let response = self
                .raw(
                    || {
                        let mut request = self.client.get(&url);
                        if let Some(v) = version {
                            request = request.query(&[("version", v)])
                        }
                        if start != 0 {
                            request = request.header(RANGE, format!("bytes={start}-"));
                        }
                        request
                    },
                    ctx,
                )
                .await?;
            let length = response.content_length();
            let total = match response.status().as_u16() {
                200 if start == 0 => length,
                206 if start > 0 => {
                    let total = response
                        .headers()
                        .get(CONTENT_RANGE)
                        .and_then(|s| s.to_str().ok())
                        .and_then(|s| validate_range(s, start));
                    if let Some(total) = total.filter(|n| length.is_none_or(|l| l == n - start)) {
                        Some(total)
                    } else {
                        std::fs::remove_file(&partial)?;
                        start = 0;
                        ctx.report("restarting", 0, None);
                        continue;
                    }
                }
                200 | 416 if start > 0 => {
                    std::fs::remove_file(&partial)?;
                    start = 0;
                    ctx.report("restarting", 0, None);
                    continue;
                }
                _ => return Err(Error::Integrity),
            };
            if total.is_some_and(|n| n > limit) {
                return Err(Error::Limit);
            }
            break (response, total);
        };
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&partial)
            .await?;
        let mut done = start;
        ctx.report("downloading", done, total);
        while let Some(chunk) = ctx
            .run(response.chunk())
            .await?
            .map_err(|_| Error::Network)?
        {
            done = done.checked_add(chunk.len() as u64).ok_or(Error::Limit)?;
            if done > limit || total.is_some_and(|n| done > n) {
                drop(file);
                let _ = std::fs::remove_file(&partial);
                return Err(Error::Limit);
            }
            ctx.run(file.write_all(&chunk)).await??;
            ctx.report("downloading", done, total);
        }
        file.flush().await?;
        drop(file);
        if total.is_some_and(|n| done != n) {
            return Err(Error::Network);
        }
        ctx.check()?;
        tokio::fs::copy(&partial, to).await?;
        tokio::fs::remove_file(&partial).await?;
        Ok(())
    }
}
