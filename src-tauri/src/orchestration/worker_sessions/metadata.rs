//! Only typed metadata can be delivered to a worker. Do not carry a raw
//! database row or a driver response across this boundary.
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Column {
    name: String,
    pub(super) category: &'static str,
    nullable: bool,
}

impl Drop for Column {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.name);
    }
}

#[derive(Serialize)]
pub(super) struct Projection {
    pub columns: Vec<Column>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Failure {
    Failed,
    Cancelled,
    Revoked,
    Unconfirmed,
}
use Failure::*;
type Result<T> = std::result::Result<T, Failure>;

impl Column {
    pub(super) fn checked(
        expected: &str,
        name: String,
        category: &'static str,
        nullable: bool,
    ) -> Result<Self> {
        if expected != name || !super::catalog::identifier(expected) {
            return Err(Failed);
        }
        Ok(Self {
            name,
            category,
            nullable,
        })
    }
}
