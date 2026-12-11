use std::io::Cursor;

use taomni_plugin_api::{ErrorCode, RpcError};
use zip::ZipArchive;

pub(crate) const MAX_ROWS: u32 = 1_048_576;
pub(crate) const MAX_COLUMNS: u32 = 16_384;
pub(crate) const MAX_INPUT_BYTES: usize = 512 << 20;
pub(crate) const MAX_ENTRY_BYTES: u64 = 24 * 1024 * 1024;
pub(crate) const MAX_EXPANDED_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) type Source<'a> = ZipArchive<Cursor<&'a [u8]>>;

pub(crate) fn invalid(message: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::InvalidParams, message.to_string())
}
