//! Only fixed pg_catalog probes. This intentionally supports an isolated
//! database with no user sequences, foreign tables or callable user code.
//! No implicit "looks like PG" acceptance, GUI pool or user-supplied SQL.
use super::{Failure, Field, Function, Pin, Target, approved, transport::Session};
use Failure::{Failed, Permissions};
use sha2::{Digest, Sha256};
use std::fmt;
use tokio_opengauss::{
    Transaction,
    types::{IsNull, ToSql, Type},
};

const IDENTITY: &str = r#"
SELECT current_user::text=$1 AND session_user::text=$1 AND current_database()::text=$2
 AND current_setting('transaction_read_only')='on'
 AND current_setting('default_transaction_read_only')='on'
 AND current_setting('search_path')='pg_catalog'
 AND (SELECT setting FROM pg_catalog.pg_settings WHERE name='statement_timeout')='3000'
 AND EXISTS (
  SELECT 1 FROM pg_catalog.pg_roles r JOIN pg_catalog.pg_database d ON d.datname=current_database()
   JOIN pg_catalog.pg_namespace n ON n.nspname::text=$3
   JOIN pg_catalog.pg_class c ON c.relnamespace=n.oid AND c.relname::text=$4
  WHERE r.rolname=current_user AND r.oid::bigint=$5 AND d.oid::bigint=$6 AND d.datcompatibility='PG'
    AND n.oid::bigint=$7 AND c.oid::bigint=$8 AND c.relfilenode::bigint=$9
    AND d.datdba<>r.oid AND n.nspowner<>r.oid AND c.relowner<>r.oid
    AND c.relkind='r' AND c.relpersistence='p' AND c.parttype='n' AND NOT c.relhassubclass
    AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_inherits i WHERE i.inhrelid=c.oid OR i.inhparent=c.oid)
    AND r.rolcanlogin AND NOT r.rolsuper AND NOT r.rolinherit AND NOT r.rolcreaterole
    AND NOT r.rolcreatedb AND NOT r.rolcatupdate AND NOT r.rolreplication
    AND NOT r.rolauditadmin AND NOT r.rolsystemadmin AND NOT r.roluseft AND NOT r.rolmonitoradmin
    AND NOT r.roloperatoradmin AND NOT r.rolpolicyadmin AND r.rolparentid=0
    AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_auth_members m WHERE m.member=r.oid)
    AND NOT EXISTS (SELECT 1 FROM pg_catalog.gs_db_privileges a
       WHERE a.rolename=current_user OR lower(a.rolename::text)='public')
    AND has_database_privilege(d.oid,'CONNECT')
    AND NOT has_database_privilege(d.oid,'CREATE,TEMPORARY,ALTER,DROP,COMMENT')
    AND has_schema_privilege(n.oid,'USAGE')
 ), NOT EXISTS (
    SELECT 1 FROM pg_catalog.pg_namespace n
    WHERE has_schema_privilege(n.oid,'CREATE,ALTER,DROP,COMMENT') IS NOT FALSE
 ) AND NOT EXISTS (
    SELECT 1 FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid=p.pronamespace
    WHERE (n.oid>=16384 OR n.nspname='public' OR p.oid>=16384)
      AND has_function_privilege(p.oid,'EXECUTE,ALTER,DROP,COMMENT') IS NOT FALSE
 ) AND NOT EXISTS (
    SELECT 1 FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
    WHERE (n.oid>=16384 OR n.nspname='public' OR c.oid>=16384)
      AND CASE WHEN c.relkind IN ('r','v','m') THEN
        (has_table_privilege(c.oid,'SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER,ALTER,DROP,COMMENT,INDEX,VACUUM') IS NOT FALSE
         OR has_any_column_privilege(c.oid,'SELECT,INSERT,UPDATE,COMMENT,REFERENCES') IS NOT FALSE)
       ELSE c.relkind NOT IN ('i','t','c') END
 ), (SELECT count(*)=1 AND bool_and(
       p.pronargs=0 AND p.oid<16384 AND p.proowner=10 AND p.prolang IN (12,13)
       AND NOT p.prosecdef AND p.prorettype IN (25,1043) AND NOT p.proretset)
      FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid=p.pronamespace
      WHERE n.nspname='pg_catalog' AND p.proname::text=$10)
"#;

const PRODUCT: &str = "SELECT CASE WHEN octet_length(v) BETWEEN 1 AND 1024 THEN v END FROM (SELECT pg_catalog.pw_version()::text AS v) p";
const KERNEL: &str = "SELECT CASE WHEN octet_length(v) BETWEEN 1 AND 1024 THEN v END FROM (SELECT pg_catalog.version()::text AS v) p";

const COLUMNS: &str = r#"
SELECT a.attname::text,a.attnum,t.oid::bigint,NOT a.attnotnull
FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_type t ON t.oid=a.atttypid
JOIN pg_catalog.pg_namespace n ON n.oid=t.typnamespace
WHERE a.attrelid::bigint=$1 AND a.attname::text=ANY($2::text[])
  AND n.nspname='pg_catalog' AND t.typtype='b' AND a.attnum>0
  AND NOT a.attisdropped AND NOT a.atthasdef AND a.attinhcount=0
ORDER BY a.attnum LIMIT 33
"#;

impl Function {
    fn name(self) -> &'static str {
        match self {
            Self::Product => "pw_version",
            Self::Kernel => "version",
        }
    }
    fn query(self) -> &'static str {
        match self {
            Self::Product => PRODUCT,
            Self::Kernel => KERNEL,
        }
    }
}

fn vendor(pin: &Pin, banner: &str) -> Result<(), Failure> {
    let token = |c: char| !c.is_ascii_alphanumeric() && !".-_".contains(c);
    if !pin.valid()
        || banner.len() > 1024
        || !banner.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
        || !banner.split(token).any(|v| v == pin.release)
        || (pin.version_function == Function::Kernel
            && !banner
                .split(token)
                .any(|v| v.eq_ignore_ascii_case("PanWeiDB")))
        || hex::encode(Sha256::digest(banner.as_bytes())) != pin.version_sha256
    {
        return Err(Permissions);
    }
    Ok(())
}

// tokio-opengauss may log Debug for every bind value. Even debug builds
// must not print the account, object names, deployment OIDs or selected columns.
struct Parameter<T>(T);
impl<T> fmt::Debug for Parameter<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[private]")
    }
}
impl<T: ToSql> ToSql for Parameter<T> {
    fn to_sql(
        &self,
        ty: &Type,
        out: &mut bytes::BytesMut,
    ) -> Result<IsNull, Box<dyn std::error::Error + Sync + Send>> {
        self.0.to_sql(ty, out)
    }
    fn accepts(ty: &Type) -> bool {
        T::accepts(ty)
    }
    tokio_opengauss::types::to_sql_checked!();
}

fn verified(
    identity: Option<bool>,
    grants: Option<bool>,
    builtin: Option<bool>,
) -> Result<(), Failure> {
    if [identity, grants, builtin] == [Some(true); 3] {
        Ok(())
    } else {
        Err(Permissions)
    }
}

async fn authority(
    session: &Session<'_>,
    tx: &Transaction<'_>,
    target: &Target,
    pin: &Pin,
) -> Result<(), Failure> {
    let rows = session
        .query(
            tx,
            IDENTITY,
            &[
                &Parameter(&target.principal),
                &Parameter(&target.database),
                &Parameter(&target.schema),
                &Parameter(&target.table),
                &Parameter(i64::from(pin.role_oid)),
                &Parameter(i64::from(pin.database_oid)),
                &Parameter(i64::from(pin.namespace_oid)),
                &Parameter(i64::from(pin.relation_oid)),
                &Parameter(i64::from(pin.file_node)),
                &Parameter(pin.version_function.name()),
            ],
        )
        .await?;
    let [row] = rows.as_slice() else {
        return Err(Permissions);
    };
    if row.len() != 3 {
        return Err(Permissions);
    }
    verified(
        row.try_get(0).map_err(|_| Permissions)?,
        row.try_get(1).map_err(|_| Permissions)?,
        row.try_get(2).map_err(|_| Permissions)?,
    )?;
    let rows = session.query(tx, pin.version_function.query(), &[]).await?;
    let [row] = rows.as_slice() else {
        return Err(Permissions);
    };
    if row.len() != 1 {
        return Err(Permissions);
    }
    vendor(pin, row.try_get::<_, &str>(0).map_err(|_| Permissions)?)
}

pub(super) async fn snapshot(
    session: &Session<'_>,
    tx: &Transaction<'_>,
    target: &Target,
) -> Result<Vec<Field>, Failure> {
    let pin = approved(target)?;
    authority(session, tx, target, pin).await?;
    let rows = session
        .query(
            tx,
            COLUMNS,
            &[
                &Parameter(i64::from(pin.relation_oid)),
                &Parameter(&target.columns),
            ],
        )
        .await?;
    if rows.len() != target.columns.len() {
        return Err(Permissions);
    }
    let fields = rows
        .into_iter()
        .map(|r| {
            if r.len() != 4 {
                return Err(Failed);
            }
            Ok(Field {
                name: r.try_get(0).map_err(|_| Failed)?,
                number: r.try_get(1).map_err(|_| Failed)?,
                type_oid: r.try_get(2).map_err(|_| Failed)?,
                nullable: r.try_get(3).map_err(|_| Failed)?,
            })
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    authority(session, tx, target, pin).await?;
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r1076_builtin_proof_release_token_and_digest_are_independent() {
        let target: Target = serde_json::from_value(super::super::example()).unwrap();
        let mut pin = approved(&target).unwrap().clone();
        let hash = |s: &str| hex::encode(Sha256::digest(s.as_bytes()));
        for banner in ["V3.0-S3.5.0_B02", "PanWeiDB V3.0-S3.5.0_B02 (PG)"] {
            pin.version_sha256 = hash(banner);
            assert!(vendor(&pin, banner).is_ok());
            assert!(vendor(&pin, &format!("{banner} ")).is_err());
        }
        pin.version_function = Function::Kernel;
        assert!(vendor(&pin, "PanWeiDB V3.0-S3.5.0_B02 (PG)").is_ok());
        for bad in [
            "openGauss V3.0-S3.5.0_B02",
            "PostgreSQL V3.0-S3.5.0_B02",
            "PanWeiDB V3.0-S3.5.0",
            "PanWeiDB V3.0-S3.5.0_B020",
            "PanWeiDB V3.0-S3.5.0_B02-rc",
            "OtherPanWeiDB V3.0-S3.5.0_B02",
            "PanWeiDB V3.0-S3.5.0_B02\n",
        ] {
            pin.version_sha256 = hash(bad);
            assert!(vendor(&pin, bad).is_err());
        }
        let long = format!("PanWeiDB V3.0-S3.5.0_B02 {}", "x".repeat(1024));
        pin.version_sha256 = hash(&long);
        assert!(vendor(&pin, &long).is_err());
    }

    #[test]
    fn r1076_role_permissions_and_original_builtin_must_all_be_known() {
        for a in [Some(true), Some(false), None] {
            for b in [Some(true), Some(false), None] {
                for c in [Some(true), Some(false), None] {
                    assert_eq!(verified(a, b, c).is_ok(), [a, b, c] == [Some(true); 3]);
                }
            }
        }
        for text in [
            "pg_catalog.gs_db_privileges",
            "rolpolicyadmin",
            "pg_auth_members",
            "c.relfilenode",
            "p.oid<16384",
            "transaction_read_only",
            "has_any_column_privilege",
            "parttype='n'",
        ] {
            assert!(IDENTITY.contains(text));
        }
        assert!(COLUMNS.contains("NOT a.atthasdef"));
        assert!(COLUMNS.contains("LIMIT 33"));
        assert_eq!(
            format!("{:?}", Parameter(vec!["sensitive_name"])),
            "[private]"
        );
    }
}
