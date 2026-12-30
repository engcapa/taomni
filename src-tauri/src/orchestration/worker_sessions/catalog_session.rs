//! Match an original saved session, its authentication route and engine-specific options.
use super::{Engine, Target, Value};
impl Target {
    pub(super) fn session(&self, db: &rusqlite::Connection) -> std::result::Result<(), String> {
        if let Some(pin) = &self.object {
            return pin.session(db, self, &self.session_id, &self.reference());
        }
        // Do not inherit default auth methods on unknown or invalid entries.
        let raw: String = db
            .query_row(
                r#"SELECT options_json FROM sessions
               WHERE id=?1 AND session_type=?5 AND host=?2 AND port=?3 AND username=?4
                AND auth_method='"Password"' AND length(CAST(options_json AS BLOB))<=65536"#,
                rusqlite::params![
                    self.session_id,
                    self.host,
                    self.clickhouse
                        .as_ref()
                        .map(|p| p.session_port())
                        .or_else(|| self.starrocks.as_ref().map(|p| p.session_port()))
                        .or_else(|| self.oracle.as_ref().map(|p| p.session_port()))
                        .unwrap_or(self.port),
                    self.principal,
                    self.engine.session_type()
                ],
                |row| row.get(0),
            )
            .map_err(|_| "unavailable")?;
        let options: Value = serde_json::from_str(&raw).map_err(|_| "unavailable")?;
        let network = &options["networkSettings"];
        let valid_options = if self.engine.remote() {
            [
                "password",
                "privateKey",
                "privateKeyRef",
                "keyPassphrase",
                "passphraseRef",
                "proxyCommand",
                "jumpSessionId",
            ]
            .iter()
            .all(|key| {
                options
                    .get(key)
                    .is_none_or(|value| value.is_null() || value == "")
            }) && ["remoteForwards", "dynamicForwards"].iter().all(|key| {
                network
                    .get(key)
                    .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
            })
        } else if let Some(pin) = &self.clickhouse {
            pin.session(self, &options)
        } else if let Some(pin) = &self.starrocks {
            pin.session(self, &options)
        } else if let Some(pin) = &self.trino {
            pin.session(self, &options)
        } else if let Some(pin) = &self.presto {
            pin.session(self, &options)
        } else if let Some(pin) = &self.sqlserver {
            pin.session(self, &options)
        } else if let Some(pin) = &self.oracle {
            pin.session(self, &options)
        } else if let Some(pin) = &self.hbase_flags {
            pin.session(&options)
        } else if let Some(pin) = &self.hbase {
            pin.session(&options)
        } else if self.engine == Engine::Redis {
            options["dbSsl"] == true
                && options["dbRedisIndex"] == "0"
                && options.get("dbDatabase").is_none_or(|v| v == "")
        } else {
            options["dbSsl"] == true && options["dbDatabase"] == self.database
        };
        if !valid_options
            || if matches!(self.engine, Engine::Hbase | Engine::Oracle) {
                options
                    .get("passwordRef")
                    .is_some_and(|v| v != "" && !v.is_null())
            } else {
                options["passwordRef"] != self.reference()
            }
            || options.get("password").is_some()
            || (!network.is_null()
                && (!network.is_object()
                    || !matches!(network["proxyKind"].as_str(), Some("" | "none"))
                    || network.get("jumpSessionId").is_some_and(|s| s != "")
                    || network
                        .get("localForwards")
                        .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))))
        {
            return Err("unavailable".into());
        }
        Ok(())
    }
}
