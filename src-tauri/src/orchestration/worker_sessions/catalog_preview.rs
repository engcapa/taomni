//! Exact owner-side scope. Worker projections are separately typed.
use super::{Scope, Target, Value, json};
impl Target {
    pub(in crate::orchestration::worker_sessions) fn preview(&self) -> Value {
        if let Some(pin) = &self.object {
            return pin.preview(self);
        }
        if let Some(pin) = &self.ssh {
            if matches!(
                self.scope(),
                Scope::SftpRelease | Scope::SftpPublicText | Scope::TunnelHealth
            ) {
                return json!({"id":self.id,"targetRef":self.digest(),"engine":self.engine,"environment":self.environment,
                    "host":self.host,"port":self.port,"principal":self.principal,"ssh":pin,"classification":self.classification});
            }
            let mut ssh = json!(pin);
            if let Some(auth) = &pin.authenticator {
                ssh["authenticator"] = json!(auth.scheme);
            }
            return json!({"id":self.id,"targetRef":self.digest(),"engine":self.engine,"environment":self.environment,
                "host":self.host,"port":self.port,"principal":self.principal,"ssh":ssh});
        }
        if let Some(pin) = &self.hbase_flags {
            return pin.preview(self);
        }
        if let Some(pin) = &self.hbase {
            return pin.preview(self);
        }
        if let Some(pin) = &self.redis {
            let mut view = json!({"id":self.id,"targetRef":self.digest(),"engine":self.engine,"environment":self.environment,
                "host":self.host,"port":self.port,"serverMajor":self.server_major,"principal":self.principal,"redis":pin});
            if self.scope().reviewed_redis() {
                view["classification"] = json!(self.classification);
            }
            return view;
        }
        let mut preview = json!({"id":self.id,"targetRef":self.digest(),"engine":self.engine,
            "environment":self.environment,"host":self.host,"port":self.port,"serverMajor":self.server_major,
            "database":self.database,"schema":self.schema,"table":self.table,
            "principal":self.principal,"columns":self.columns});
        if let Some(stats) = &self.relation_stats {
            preview["relationStats"] = json!(stats);
        }
        if let Some(key) = &self.foreign_key {
            preview["foreignKey"] = json!(key);
        }
        if !self.indexes.is_empty() {
            preview["indexes"] = json!(self.indexes);
        }
        if !self.mysql_indexes.is_empty() {
            preview["mysqlIndexes"] = json!(self.mysql_indexes);
        }
        if let Some(pin) = &self.mysql {
            preview["mysql"] = json!(pin)
        }
        if let Some(pin) = &self.mariadb {
            preview["mariadb"] = json!(pin)
        }
        if let Some(pin) = &self.panwei {
            preview["panwei"] = json!(pin)
        }
        if let Some(pin) = &self.clickhouse {
            preview["clickhouse"] = json!(pin)
        }
        if let Some(pin) = &self.starrocks {
            preview["starrocks"] = json!(pin)
        }
        if let Some(pin) = &self.trino {
            preview["trino"] = json!(pin)
        }
        if let Some(pin) = &self.presto {
            preview["presto"] = json!(pin)
        }
        if let Some(pin) = &self.sqlserver {
            preview["sqlserver"] = json!(pin)
        }
        if let Some(pin) = &self.oracle {
            preview["oracle"] = json!(pin)
        }
        preview
    }
}
