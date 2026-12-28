//! Legacy session adapter. The viewer owns routing, rendering and final admission.
use super::runtime::LocalSession;
use crate::viewer::local_html::{
    protocol::ResourceSession,
    resource::{self, PreparedResource},
};

impl ResourceSession for LocalSession {
    fn read(&self, relative: &str) -> Result<PreparedResource, String> {
        resource::read_resource(
            self.root.as_ref(),
            self.relative_entry(),
            &self.entry_identity,
            &self.associated,
            self.context(),
            relative,
        )
    }

    async fn legacy_fetch(&self, encoded: &str) -> Result<PreparedResource, String> {
        let network = self
            .network
            .as_ref()
            .ok_or("permission: Network is disabled for this HTML preview")?;
        let context = self.context();
        let (bytes, mime) = network.fetch(encoded, &context).await?;
        Ok(PreparedResource {
            bytes,
            mime,
            context,
        })
    }
}

#[cfg(test)]
use tauri::http::{Request, Response};

#[cfg(test)]
pub(crate) async fn serve_async(
    request: Request<Vec<u8>>,
    owner: Option<String>,
) -> Response<Vec<u8>> {
    crate::viewer::local_html::protocol::serve_async(request, owner, super::lookup_token).await
}

#[cfg(test)]
pub(crate) fn serve(request: &Request<Vec<u8>>, owner: &str) -> Response<Vec<u8>> {
    crate::viewer::local_html::protocol::serve(request, owner, super::lookup_token)
}
