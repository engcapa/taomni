// Shared display of the selected server and catalog entry. This component
// does not retain recipients, review tickets or connection credentials.
import { useT } from "../../lib/i18n";
import type { DatabaseTarget } from "../../lib/orchestration/databaseSession";
import type { RemoteTarget } from "../../lib/orchestration/remoteSession";
import type { ObjectTarget } from "../../lib/orchestration/storageSession";
import { ThemedSelect } from "../ThemedSelect";

export type Target = DatabaseTarget | RemoteTarget | ObjectTarget;

export function table(target: Target) {
  if ("object" in target) return target.object.bucket + "/" + (target.object.key ?? target.object.prefix);
  if ("ssh" in target) return target.engine === "ssh" ? target.ssh.root : "/" + target.ssh.fileName;
  if (target.engine === "hbase") {
    if ("hbaseFlags" in target) {
      const p = target.hbaseFlags;
      return [p.namespace + ":" + p.table, p.family + ":" + p.qualifier, p.cells.map((cell) => cell.name).join(", ")].join(" · ");
    }
    const p = target.hbase;
    return p.namespace + ":" + p.table + "/" + p.row + "/" + p.family + ":" + p.qualifier;
  }
  if (target.redis) return target.redis.keys.join(", ");
  if (target.engine === "postgresql" && target.foreignKey) {
    return [target.database, target.schema, target.table].join(".") + " → "
      + [target.schema, target.foreignKey.table].join(".") + " · " + target.foreignKey.name;
  }
  return (target.mysql || target.engine === "mariadb" || target.engine === "clickhouse" || target.engine === "starrocks" ? [target.database, target.table] : [target.database, target.schema, target.table]).join(".");
}

export function endpoint(target: Target) {
  const host = target.host.includes(":") ? "[" + target.host + "]" : target.host;
  if ("object" in target) {
    const pin = target.object;
    const service = pin.provider === "azure" ? "Azure Blob" : pin.provider === "aws" ? "Amazon S3" : "MinIO";
    return [service, host + ":" + target.port, table(target), pin.region, pin.expectedOwner,
      pin.rootSha256 && "CA SHA-256 " + pin.rootSha256].filter(Boolean).join(" · ");
  }
  if ("ssh" in target) return [target.engine.toUpperCase(), target.principal + "@" + host + ":" + target.port,
    target.ssh.hostKeySha256, table(target)].join(" · ");
  if (target.engine === "hbase") {
    if ("hbaseFlags" in target) return ["HBase", target.principal + "@" + host + ":" + target.port].join(" · ");
    const pin = target.hbase;
    return ["HBase", target.principal + "@" + host + ":" + target.port, pin.serviceId,
      "TLS SHA-256 " + pin.certificateSha256, pin.rootSha256 && "CA SHA-256 " + pin.rootSha256].filter(Boolean).join(" · ");
  }
  if (target.redis) {
    const pin = target.redis;
    return ["Redis " + pin.serverVersion, pin.runId, target.principal + "@" + host + ":" + target.port + "/0",
      ...(pin.rootSha256 ? ["CA SHA-256 " + pin.rootSha256] : [])].join(" · ");
  }
  if (target.engine === "clickhouse" && target.clickhouse) {
    return ["ClickHouse " + target.clickhouse.release, target.principal + "@" + host + ":" + target.port, table(target)].join(" · ");
  }
  if (target.engine === "starrocks" && target.starrocks) {
    return ["StarRocks " + target.starrocks.release, target.principal + "@" + host + ":" + target.port, table(target)].join(" · ");
  }
  if (target.engine === "trino" && target.trino) {
    return ["Trino " + target.trino.release, target.principal + "@" + host + ":" + target.port, table(target)].join(" · ");
  }
  if (target.engine === "presto" && target.presto) {
    return ["PrestoDB " + target.presto.release, target.principal + "@" + host + ":" + target.port, table(target)].join(" · ");
  }
  if (target.engine === "sqlserver" && target.sqlserver) {
    return ["SQL Server " + target.sqlserver.release, target.principal + "@" + host + ":" + target.port, table(target)].join(" · ");
  }
  if (target.engine === "oracle" && target.oracle) {
    return ["Oracle " + target.oracle.release, target.principal + "@" + host + ":" + target.port, table(target)].join(" · ");
  }
  if (target.engine === "panweidb" && target.panwei) {
    return ["PanWeiDB " + target.panwei.release, target.principal + "@" + host + ":" + target.port, table(target)].join(" · ");
  }
  if (target.engine === "mariadb" && target.mariadb) {
    const pin = target.mariadb;
    return ["MariaDB " + pin.serverVersion, host + ":" + target.port + "/" + table(target),
      target.principal + "@" + pin.accountHost].join(" · ");
  }
  if (target.mysql) {
    const pin = target.mysql;
    return ["MySQL " + pin.serverVersion, pin.serverUuid, host + ":" + target.port + "/" + table(target),
      target.principal + "@" + pin.accountHost, ...(pin.rootSha256 ? ["CA SHA-256 " + pin.rootSha256] : [])].join(" · ");
  }
  return "PostgreSQL " + target.serverMajor + " · " + target.principal + "@" + host + ":" + target.port + "/" + table(target);
}

export function Picker({ targets, selected, onChange }: {
  targets: Target[];
  selected?: Target;
  onChange: (ref: string) => void;
}) {
  const t = useT();
  const options = [{ value: "", label: t(targets[0] && "object" in targets[0] ? targets[0].object.list ? "orchestration.objectListChoose" : "orchestration.objectChoose"
    : targets[0] && "ssh" in targets[0] ? "orchestration.remoteChoose"
    : targets[0]?.engine === "hbase" && "hbaseFlags" in targets[0] ? "orchestration.hbaseFlagsChoose"
    : targets[0]?.engine === "hbase" ? "orchestration.hbaseChoose"
    : targets[0]?.redis ? "orchestration.redisChoose" : "orchestration.dbTargetHint") }, ...targets.map((target) => ({
    value: target.targetRef, label: target.id + " · " + table(target),
  }))];
  const value = selected?.targetRef ?? "";
  const label = t("orchestration.dbTarget");
  return options.length > 12 ? <div className="min-w-0">
    <p className="mb-1">{label}</p>
    <ThemedSelect testId="fleet-db-target" label={label} value={value} className="w-full" options={options} onChange={onChange} />
  </div> : <label className="block">{label}
    <select className="taomni-input w-full" data-testid="fleet-db-target" value={value} onChange={(e) => onChange(e.target.value)}>
      {options.map((item) => <option key={item.value} value={item.value}>{item.label}</option>)}
    </select>
  </label>;
}
