use super::{Feishu, valid_token};
use crate::{Context, Error, Fingerprint, Result, Upload};
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

#[derive(Serialize, Deserialize)]
struct Checkpoint {
    fingerprint: Fingerprint,
    upload_id: String,
    block_size: u64,
    block_num: u64,
    next: u64,
}

impl Checkpoint {
    fn persist(&self, path: &Path) -> Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or(Error::Invalid)?)?;
        serde_json::to_writer(&mut temp, self).map_err(|_| Error::Local)?;
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|_| Error::Local)?;
        Ok(())
    }
}

pub(super) struct Receipt {
    pub token: String,
    pub version: Option<String>,
}

impl Feishu {
    pub(super) async fn upload_file(
        &self,
        key: &str,
        upload: &Upload<'_>,
        prior: Option<&str>,
        ctx: &Context,
    ) -> Result<Receipt> {
        ctx.check()?;
        let length = upload.fingerprint.length;
        ctx.report("uploading", 0, Some(length));
        let result = if length <= self.small_limit {
            let mut bytes = Vec::with_capacity(length as usize);
            let file = tokio::fs::File::open(upload.path).await?;
            ctx.run(file.take(length + 1).read_to_end(&mut bytes))
                .await??;
            if Fingerprint::of_bytes(&bytes) != upload.fingerprint {
                return Err(Error::Integrity);
            }
            self.json(
                || {
                    let mut form = Form::new()
                        .text("file_name", key.to_owned())
                        .text("parent_type", "explorer")
                        .text("parent_node", self.root.clone())
                        .text("size", length.to_string())
                        .part("file", Part::bytes(bytes.clone()).file_name(key.to_owned()));
                    if let Some(token) = prior {
                        form = form.text("file_token", token.to_owned())
                    }
                    self.client
                        .post(format!("{}/files/upload_all", self.base))
                        .multipart(form)
                },
                false,
                ctx,
            )
            .await?
        } else {
            self.multipart(key, upload, prior, ctx).await?
        };
        let token = result["file_token"]
            .as_str()
            .filter(|t| valid_token(t))
            .ok_or(Error::Unknown)?;
        if prior.is_some_and(|p| p != token) {
            return Err(Error::Integrity);
        }
        let version = match &result["version"] {
            Value::String(s) if !s.is_empty() && s.len() <= 256 => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        ctx.report("uploading", length, Some(length));
        Ok(Receipt {
            token: token.into(),
            version,
        })
    }

    async fn multipart(
        &self,
        key: &str,
        upload: &Upload<'_>,
        prior: Option<&str>,
        ctx: &Context,
    ) -> Result<Value> {
        let total = upload.fingerprint.length;
        let path = self.state_path(
            "multipart",
            &format!("{}:{prior:?}:{key}", upload.operation),
        );
        let _lock = super::lock(&path)?;
        let mut cp = match std::fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice::<Checkpoint>(&bytes).map_err(|_| Error::Integrity)?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut body = json!({"file_name":key,"parent_type":"explorer","parent_node":self.root,"size":total});
                if let Some(token) = prior {
                    body["file_token"] = json!(token)
                }
                let data = self
                    .json(
                        || {
                            self.client
                                .post(format!("{}/files/upload_prepare", self.base))
                                .json(&body)
                        },
                        false,
                        ctx,
                    )
                    .await?;
                Checkpoint {
                    fingerprint: upload.fingerprint,
                    upload_id: data["upload_id"].as_str().ok_or(Error::Unknown)?.to_owned(),
                    block_size: data["block_size"].as_u64().ok_or(Error::Unknown)?,
                    block_num: data["block_num"].as_u64().ok_or(Error::Unknown)?,
                    next: 0,
                }
            }
            Err(_) => return Err(Error::Local),
        };
        if cp.fingerprint != upload.fingerprint
            || cp.upload_id.is_empty()
            || cp.upload_id.len() > 4096
            || !(1..=32 * 1024 * 1024).contains(&cp.block_size)
            || cp.block_num != total.div_ceil(cp.block_size)
            || cp.next > cp.block_num
        {
            return Err(Error::Integrity);
        }
        cp.persist(&path)?;
        let mut input = tokio::fs::File::open(upload.path).await?;
        let offset = cp.next.saturating_mul(cp.block_size).min(total);
        input.seek(std::io::SeekFrom::Start(offset)).await?;
        ctx.report("uploading", offset, Some(total));
        while cp.next < cp.block_num {
            let size = cp.block_size.min(total - cp.next * cp.block_size);
            let mut bytes = vec![0; size as usize];
            ctx.run(input.read_exact(&mut bytes)).await??;
            let result = self
                .json(
                    || {
                        let form = Form::new()
                            .text("upload_id", cp.upload_id.clone())
                            .text("seq", cp.next.to_string())
                            .text("size", size.to_string())
                            .part("file", Part::bytes(bytes.clone()).file_name("block"));
                        self.client
                            .post(format!("{}/files/upload_part", self.base))
                            .multipart(form)
                    },
                    false,
                    ctx,
                )
                .await;
            if matches!(result, Err(Error::Invalid | Error::Missing)) {
                // An expired transaction is safe to abandon before publication.
                std::fs::remove_file(&path)?;
            }
            result?;
            cp.next += 1;
            cp.persist(&path)?;
            ctx.report(
                "uploading",
                cp.next.saturating_mul(cp.block_size).min(total),
                Some(total),
            );
        }
        if Fingerprint::of_file(upload.path, ctx).await? != upload.fingerprint {
            return Err(Error::Integrity);
        }
        let result = self
            .json(
                || {
                    self.client
                        .post(format!("{}/files/upload_finish", self.base))
                        .json(&json!({"upload_id":cp.upload_id,"block_num":cp.block_num}))
                },
                false,
                ctx,
            )
            .await;
        // A second finish for the same upload id must not be sent blindly.
        // The next operation starts with reconciliation by immutable key.
        if !matches!(result, Err(Error::Authorization | Error::RateLimited)) {
            let _ = std::fs::remove_file(path);
        }
        result
    }
}
