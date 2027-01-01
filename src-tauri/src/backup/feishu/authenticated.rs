//! Record the bearer actually used by each request separately. The provider's
//! shared cache can already point at a later grant when an error arrives.
use super::{FeishuProvider, TransferContext, auth, request};
use crate::backup::{failure, transfer};
use serde_json::Value;
use std::path::Path;

impl FeishuProvider {
    pub(super) async fn send<F: Fn() -> reqwest::RequestBuilder>(
        &self,
        build: F,
        read_only: bool,
        ctx: &TransferContext,
    ) -> Result<Value, String> {
        let bearer = self.bearer.lock().await.clone();
        let used = tokio::sync::Mutex::new(zeroize::Zeroizing::new(bearer.clone()));
        let result = request::json(
            |token| build().bearer_auth(token),
            bearer,
            |rejected| self.refresh(rejected, ctx, &used),
            read_only,
            ctx,
        )
        .await;
        if result
            .as_ref()
            .err()
            .is_some_and(|e| failure::classify(e) == failure::FailureKind::Authorization)
        {
            auth::require_authorization(
                &self.app,
                &self.target,
                used.lock().await.as_str(),
                &ctx.cancel,
            )
            .await?;
        }
        result
    }

    async fn refresh(
        &self,
        rejected: String,
        ctx: &TransferContext,
        used: &tokio::sync::Mutex<zeroize::Zeroizing<String>>,
    ) -> Result<String, String> {
        let token = auth::access_token_after_rejection(
            &self.app,
            &self.target,
            &self.client,
            &ctx.cancel,
            &rejected,
        )
        .await?;
        *used.lock().await = zeroize::Zeroizing::new(token.clone());
        let mut cache = self.bearer.lock().await;
        if *cache == rejected {
            *cache = token.clone();
        }
        Ok(token)
    }

    pub(super) async fn download_file(
        &self,
        token: &str,
        path: &Path,
        ctx: &TransferContext,
    ) -> Result<(), String> {
        let bearer = self.bearer.lock().await.clone();
        let used = tokio::sync::Mutex::new(zeroize::Zeroizing::new(bearer.clone()));
        let result = transfer::download_with_refresh(
            &self.client,
            &format!("{}/files/{token}/download", self.base),
            &bearer,
            token,
            path,
            ctx,
            |rejected| self.refresh(rejected, ctx, &used),
        )
        .await;
        if result
            .as_ref()
            .err()
            .is_some_and(|e| failure::classify(e) == failure::FailureKind::Authorization)
        {
            auth::require_authorization(
                &self.app,
                &self.target,
                used.lock().await.as_str(),
                &ctx.cancel,
            )
            .await?;
        }
        result
    }
}
