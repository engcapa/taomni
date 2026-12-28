//! Legacy session adapter. The viewer owns routing, rendering and final admission.
use super::runtime::LocalSession;
use crate::viewer::local_html::{protocol::ResourceSession, resource::PreparedResource};

impl ResourceSession for LocalSession {
    fn read(&self, relative: &str) -> Result<PreparedResource, String> {
        self.document.read_local(relative, self.allow_network)
    }

    async fn legacy_fetch(&self, encoded: &str) -> Result<PreparedResource, String> {
        let network = self
            .network
            .as_ref()
            .ok_or("permission: Network is disabled for this HTML preview")?;
        let context = self.document.context(self.allow_network);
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
