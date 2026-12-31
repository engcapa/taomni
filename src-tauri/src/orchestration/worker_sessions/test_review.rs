//! Typed decisions for disposable, in-process receipt fixtures only.
use super::*;
impl Fixture {
    pub(super) fn review(&self) -> Result<Value> {
        let list = self.command(json!({"type":"list"}))?;
        let target = &list["targets"][0];
        let mut command =
            json!({"type":"review","targetRef":target["targetRef"],"route":list["route"]});
        if target["engine"] == "redis" && target["redis"]["projection"] == "hashFlags" {
            command["hashOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target["engine"] == "redis" && target["redis"]["projection"] == "setMembers" {
            command["setOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target["engine"] == "redis" && target["redis"]["projection"] == "publicScores" {
            command["scoreOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("mariadb").is_some() {
            command["mariadbOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("panwei").is_some() {
            command["panweiOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("clickhouse").is_some() {
            command["clickhouseOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("starrocks").is_some() {
            command["starrocksOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("trino").is_some() {
            command["trinoOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("presto").is_some() {
            command["prestoOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("sqlserver").is_some() {
            command["sqlserverOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("oracle").is_some() {
            command["oracleOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("hbaseFlags").is_some() {
            command["flagsOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("relationStats").is_some() {
            command["statsOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("foreignKey").is_some() {
            command["foreignKeyOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        self.command(command)
    }

    pub(super) fn operation(&self) -> Arc<Operation> {
        let review = self.review().unwrap();
        let cached = self
            .owner
            .worker_sessions
            .take(
                self.dispatch(),
                &self.task,
                review["review"].as_str().unwrap(),
                self.owner.vault_epoch(),
            )
            .unwrap();
        if cached.access.scope == Scope::RedisHashFlags {
            let target = &review["target"];
            let decision = serde_json::from_value(json!({"confirmed":true,
                "hashOwner":review["hashOwner"],"targetRef":target["targetRef"],
                "key":target["redis"]["keys"][0],"fields":target["redis"]["publicHash"]["fields"]
            }))
            .unwrap();
            redis::hash_approval::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::MariaColumns {
            let decision = serde_json::from_value(maria_flows::consent(&review)).unwrap();
            mariadb::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::PanweiColumns {
            let decision = serde_json::from_value(panwei_flows::consent(&review)).unwrap();
            panwei::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::ClickhouseColumns {
            let decision = serde_json::from_value(clickhouse_flows::consent(&review)).unwrap();
            clickhouse::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::StarrocksColumns {
            let decision = serde_json::from_value(starrocks_flows::consent(&review)).unwrap();
            starrocks::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::TrinoColumns {
            let decision = serde_json::from_value(trino_flows::consent(&review)).unwrap();
            trino::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::PrestoColumns {
            let decision = serde_json::from_value(presto_flows::consent(&review)).unwrap();
            presto::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::SqlserverColumns {
            let decision = serde_json::from_value(sqlserver_flows::consent(&review)).unwrap();
            sqlserver::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::OracleColumns {
            let decision = serde_json::from_value(oracle_flows::consent(&review)).unwrap();
            oracle::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::HbaseFlags {
            let decision = serde_json::from_value(hbase_flags_flows::consent(&review)).unwrap();
            hbase_flags::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::PostgresStats {
            let decision = serde_json::from_value(stats_flows::consent(&review)).unwrap();
            relation_stats::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::PostgresForeignKey {
            let decision = serde_json::from_value(foreign_key_flows::consent(&review)).unwrap();
            foreign_key::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::RedisSetMembers {
            let decision = serde_json::from_value(redis_set_flows::decision(&review)).unwrap();
            redis::set_approval::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::RedisPublicScores {
            let consent = serde_json::from_value(redis_score_flows::decision(&review)).unwrap();
            redis::scores::confirm(&self.owner, &cached, Some(&consent)).unwrap();
        }
        let op = Operation::new(cached).unwrap();
        op.start(&self.owner).unwrap();
        op
    }
}
