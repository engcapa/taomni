use super::Feishu;
use crate::{Context, Error, Fingerprint, ObjectRef, Result, Upload, provider::scratch};
use serde::Serialize;
use uuid::Uuid;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeReport {
    pub multipart: bool,
    pub same_file: bool,
    pub distinct_versions: bool,
    pub historical_bytes: bool,
    pub current_unchanged: bool,
}

/// Explicit diagnostic restricted to newly created synthetic data. A green
/// result cannot establish cross-account visibility or a retention guarantee.
impl Feishu {
    pub async fn probe_versions(&self, multipart: bool, ctx: &Context) -> Result<ProbeReport> {
        if self.root.is_empty() {
            return Err(Error::Permission);
        }
        ctx.check_append()?;
        let operation = Uuid::new_v4();
        let key = format!("taomni-probe-{}.bin", operation.simple());
        let path = scratch(&self.work)?;
        let len = if multipart {
            self.small_limit as usize + 1
        } else {
            64
        };
        let first = vec![0x41; len];
        let a = Fingerprint::of_bytes(&first);
        tokio::fs::write(&path, first).await?;
        let prior = self
            .upload_file(
                &key,
                &Upload {
                    path: &path,
                    fingerprint: a,
                    operation,
                },
                None,
                ctx,
            )
            .await?;
        let object = ObjectRef {
            key: key.clone(),
            locator: prior.token.clone(),
        };
        let temp = scratch(&self.work)?;
        self.download_file(&object, None, &temp, a.length, ctx)
            .await?;
        if Fingerprint::of_file(&temp, ctx).await? != a {
            return Err(Error::Integrity);
        }
        let second = vec![0x42; len];
        let b = Fingerprint::of_bytes(&second);
        tokio::fs::write(&path, second).await?;
        let next = self
            .upload_file(
                &key,
                &Upload {
                    path: &path,
                    fingerprint: b,
                    operation: Uuid::new_v4(),
                },
                Some(&prior.token),
                ctx,
            )
            .await?;
        let distinct =
            prior.version.is_some() && next.version.is_some() && prior.version != next.version;
        let historical = if distinct {
            match self
                .download_file(&object, prior.version.as_deref(), &temp, a.length, ctx)
                .await
            {
                Ok(()) => Fingerprint::of_file(&temp, ctx).await? == a,
                Err(Error::Invalid | Error::Missing | Error::Permission) => false,
                Err(e) => return Err(e),
            }
        } else {
            false
        };
        self.download_file(&object, None, &temp, b.length, ctx)
            .await?;
        Ok(ProbeReport {
            multipart,
            same_file: prior.token == next.token,
            distinct_versions: distinct,
            historical_bytes: historical,
            current_unchanged: Fingerprint::of_file(&temp, ctx).await? == b,
        })
    }
}
