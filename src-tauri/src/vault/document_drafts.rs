use super::{Vault, crypto, plugin_access};
use taomni_plugin_services::{FixedKeyOwner, OperationKind};
use zeroize::Zeroizing;

pub(super) const PDF_DRAFT_KEY_ID: &str = "taoffice-pdf.draft-key-v1";
pub(crate) const PDF_DRAFT_ENVELOPE_BYTES: usize = crypto::NONCE_LEN + 16;
const PDF_DRAFT_KEY: FixedKeyOwner = FixedKeyOwner {
    slug: "taoffice-pdf",
    id: PDF_DRAFT_KEY_ID,
    kind: "document_draft_key",
    label: "TaOffice PDF draft key",
};

impl Vault {
    pub(crate) fn seal_pdf_draft(
        &self,
        context: &[u8],
        compressed: &[u8],
    ) -> Result<Vec<u8>, String> {
        self.with_sensitive_data(OperationKind::WriteData, |inner| {
            let key = match plugin_access::load_data_key(inner, PDF_DRAFT_KEY_ID) {
                Ok(Some(key)) => key,
                Ok(None) => match plugin_access::create_data_key(inner, PDF_DRAFT_KEY, false) {
                    Ok(key) => key,
                    // A second process can insert the same fixed key after
                    // the initial lookup under its own read lease.
                    Err(error) => plugin_access::load_data_key(inner, PDF_DRAFT_KEY_ID)
                        .map_err(|error| error.to_string())?
                        .ok_or_else(|| error.to_string())?,
                },
                Err(error) => return Err(error.to_string()),
            };
            let nonce = crypto::random_nonce();
            let ciphertext =
                crypto::aead_encrypt_with_context(key.as_bytes(), &nonce, compressed, context)
                    .map_err(|_| "io: Could not encrypt the PDF draft")?;
            let mut envelope = Vec::with_capacity(nonce.len() + ciphertext.len());
            envelope.extend_from_slice(&nonce);
            envelope.extend_from_slice(&ciphertext);
            Ok(envelope)
        })
    }

    pub(crate) fn open_pdf_draft(
        &self,
        context: &[u8],
        envelope: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, String> {
        let (nonce, ciphertext) = envelope
            .split_first_chunk::<{ crypto::NONCE_LEN }>()
            .ok_or("io: The PDF draft envelope is incomplete")?;
        self.with_sensitive_data(OperationKind::ReadData, |inner| {
            let key = plugin_access::load_data_key(inner, PDF_DRAFT_KEY_ID)
                .map_err(|error| error.to_string())?
                .ok_or("io: The Vault key for this PDF draft is unavailable")?;
            crypto::aead_decrypt_with_context(key.as_bytes(), nonce, ciphertext, context)
                .map_err(|_| "io: The PDF draft authentication failed".into())
        })
    }
}
