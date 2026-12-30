//! Bind this product's runtime identity to the approved catalog. No untrusted SQL parameters.
pub(super) use super::super::hive_query::Query;
use super::super::{
    hive_columns,
    hive_query::{self, Proof},
};
use super::{Failure, Field, Target, approved};
use uuid::Uuid;
type Result<T> = std::result::Result<T, Failure>;

pub(super) trait Statements {
    fn command(self, t: &Target, tx: Option<Uuid>, witness: Uuid) -> Result<String>;
}
impl Statements for Query {
    fn command(self, t: &Target, tx: Option<Uuid>, witness: Uuid) -> Result<String> {
        let pin = approved(t)?;
        let (user, catalog, schema) = (&t.principal, &t.database, &t.schema);
        let identity = format!(
            "version() = '{}' AND current_user = '{user}' AND current_catalog = '{catalog}' AND current_schema = '{schema}' AND cardinality(current_groups()) = 0",
            pin.release
        );
        let proof = Proof {
            identity,
            catalogs: format!(
                "state = 'OPERATIONAL' AND ((catalog_name = '{catalog}' AND connector_name = 'hive') OR (catalog_name = 'system' AND connector_name = 'system'))"
            ),
            nodes: None,
        };
        hive_query::command(self, proof, t, tx, witness)
    }
}
pub(super) fn grants(query: Query, t: &Target, witness: Uuid, rows: &[Vec<String>]) -> Result<()> {
    approved(t)?;
    hive_query::grants(false, query, t, witness, rows)
}
pub(super) fn fields(t: &Target, witness: Uuid, rows: Vec<Vec<String>>) -> Result<Vec<Field>> {
    let pin = approved(t)?;
    hive_columns::fields(t, &pin.columns, witness, rows)
}
#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
