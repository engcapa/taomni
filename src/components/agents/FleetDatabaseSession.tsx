import { useEffect, useRef, useState } from "react";
import { FleetHealthTunnel } from "./FleetHealthTunnel";
import { FleetSshAuthentication } from "./FleetSshAuthentication";
import { FleetSftpTextReview } from "./FleetSftpTextReview";
import { startPublicText, textStatus } from "../../lib/orchestration/sftpPublicText";
import { useHashConsent } from "./useHashConsent";
import { useHbaseReader } from "./useHbaseReader";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import {
  healthAction, isPublicHash, redisHashAction, startHashRead, bindHbaseReader, cancelDatabase, databaseStates, databaseTask, decideDatabase, liveRecord, readDatabaseCatalog, readDatabaseHistory,
  reviewDatabase, validDatabaseRoute, pgIndexesAction, mysqlIndexesAction, sshRevisionAction, databaseOptions, hbaseAction, redisAction, selectedDatabase, objectAction, objectFieldsAction, objectListAction, remoteAction, sftpReleaseAction, sftpTextAction, type DatabaseRecord, type DatabaseRoute, type DatabaseTarget,
} from "../../lib/orchestration/databaseSession";
import {
  cancelRemote, decideRemote, isPublicRelease, readRemoteCatalog, readRemoteHistory, readRevisionHistory, remoteStatus, reviewRemote,
  startRelease, isPublicText, readPublicTextHistory, type RemoteTarget,
} from "../../lib/orchestration/remoteSession";
import {
  cancelStorage, decideStorage, readStorageCatalog, readStorageHistory, reviewStorage, storageStatus, type ObjectField, type ObjectTarget,
} from "../../lib/orchestration/storageSession";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";

interface Props {
  generation: string;
  epoch: number;
  task: OrchestrationTask;
  readOnly: boolean;
}

type Target = DatabaseTarget | RemoteTarget | ObjectTarget;

function table(target: Target) {
  if ("object" in target) return target.object.bucket + "/" + (target.object.key ?? target.object.prefix);
  if ("ssh" in target) return target.engine === "ssh" ? target.ssh.root : "/" + target.ssh.fileName;
  if (target.engine === "hbase") {
    const p = target.hbase;
    return p.namespace + ":" + p.table + "/" + p.row + "/" + p.family + ":" + p.qualifier;
  }
  if (target.redis) return target.redis.keys.join(", ");
  return (target.mysql ? [target.database, target.table] : [target.database, target.schema, target.table]).join(".");
}

function endpoint(target: Target) {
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
    const pin = target.hbase;
    return ["HBase", target.principal + "@" + host + ":" + target.port, pin.serviceId,
      "TLS SHA-256 " + pin.certificateSha256, pin.rootSha256 && "CA SHA-256 " + pin.rootSha256].filter(Boolean).join(" · ");
  }
  if (target.redis) {
    const pin = target.redis;
    return ["Redis " + pin.serverVersion, pin.runId, target.principal + "@" + host + ":" + target.port + "/0",
      ...(pin.rootSha256 ? ["CA SHA-256 " + pin.rootSha256] : [])].join(" · ");
  }
  if (target.mysql) {
    const pin = target.mysql;
    return ["MySQL " + pin.serverVersion, pin.serverUuid, host + ":" + target.port + "/" + table(target),
      target.principal + "@" + pin.accountHost, ...(pin.rootSha256 ? ["CA SHA-256 " + pin.rootSha256] : [])].join(" · ");
  }
  return "PostgreSQL " + target.serverMajor + " · " + target.principal + "@" + host + ":" + target.port + "/" + table(target);
}

function Picker({ targets, selected, onChange }: {
  targets: Target[];
  selected?: Target;
  onChange: (ref: string) => void;
}) {
  const t = useT();
  const options = [{ value: "", label: t(targets[0] && "object" in targets[0] ? targets[0].object.list ? "orchestration.objectListChoose" : "orchestration.objectChoose"
    : targets[0] && "ssh" in targets[0] ? "orchestration.remoteChoose"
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

export function FleetDatabaseSession(props: Props) {
  const action = selectedDatabase(props.task.requestedScope);
  const release = action === healthAction || action === sftpReleaseAction || action === sftpTextAction || action === redisHashAction;
  const owner = useOrchestrationStore((s) => release || action === sshRevisionAction ? s.subscriptionId : null);
  const unlocked = useVaultStore((s) => !release || (s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock));
  if (release && (!owner || !unlocked)) return null;
  if (action === healthAction && owner) return <FleetHealthTunnel {...props} subscriber={owner}
    key={JSON.stringify([owner, props.generation, props.epoch, props.task.id, props.task.activeDispatchId, props.task.revision])} />;
  return <SessionPanel key={owner} {...props} releaseOwner={owner} />;
}

function SessionPanel({ generation, task, epoch, readOnly, releaseOwner }: Props & { releaseOwner: string | null }) {
  const t = useT();
  const { locale } = useLocale();
  const [targets, setTargets] = useState<Target[]>([]);
  const [selected, select] = useState<string>("");
  const [publicConsent, setPublicConsent] = useState<string>();
  const consentInput = useRef<HTMLInputElement>(null);
  const [route, setRoute] = useState<DatabaseRoute>({ mode: "settings" });
  const [history, setHistory] = useState<DatabaseRecord[]>();
  const [busy, setBusy] = useState<"list" | "read" | "cancel" | "refresh">();
  const reader = useHbaseReader();
  const [notice, setNotice] = useState<"authUnknown" | "invalid" | "dismissed" | "readerBound" | "readerUnknown">();
  const [revision, setRevision] = useState(0);
  const mounted = useRef(false);
  const operation = useRef(0);
  const pending = useRef(false);
  const dialog = useRef<AbortController | null>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const reviewButton = useRef<HTMLButtonElement>(null);
  const action = selectedDatabase(task.requestedScope);
  const redis = redisAction(action);
  const hbase = action === hbaseAction;
  const remote = remoteAction(action);
  const revisionCheck = action === sshRevisionAction;
  const ownerReady = useVaultStore((s) => revisionCheck && !!releaseOwner && s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock);
  const release = action === sftpReleaseAction;
  const text = action === sftpTextAction;
  const hashing = action === redisHashAction;
  const publication = release || text || hashing;
  const storage = objectAction(action);
  const listing = action === objectListAction;
  const readingFields = action === objectFieldsAction;
  const describeFields = (fields: ObjectField[]) => fields.map((col) =>
    col.name + " · " + t(col.kind === "boolean" ? "orchestration.objectFieldBoolean" : "orchestration.objectFieldInteger")).join("\n");
  const readHistory = revisionCheck ? readRevisionHistory : text ? readPublicTextHistory : storage ? readStorageHistory : remote ? readRemoteHistory : readDatabaseHistory;
  const binding = { generation, taskId: task.id, dispatchId: task.activeDispatchId ?? null };
  const runnable = !readOnly && task.state === "running" && !!binding.dispatchId && task.dispatchState === "active";
  const target = targets.find((row) => row.targetRef === selected);
  const enrolled = target?.engine === "ssh" && !!target.ssh.authenticator;
  const published = release && target && "ssh" in target && isPublicRelease(target) ? target : undefined;
  const bulletin = text && target && "ssh" in target && isPublicText(target) ? target : undefined;
  const publicTarget = published ?? bulletin;
  const hash = hashing && target?.engine === "redis" && isPublicHash(target) ? target : undefined;
  const hashApproval = useHashConsent(hash, task, consentInput, !!busy || !validDatabaseRoute(route));
  const stamp = published?.ssh.publicRelease ?? bulletin?.ssh.publicText;
  const publicTimes = stamp && {
    root: new Date(stamp.rootModifiedSeconds * 1000).toISOString(),
    file: new Date(stamp.fileModifiedSeconds * 1000).toISOString(),
  };
  const canDisclose = hashing ? hashApproval.ready : enrolled ? ownerReady : !publication || (!!publicTarget && publicTarget.targetRef === publicConsent);
  const indexes = target && !("object" in target) && !("ssh" in target) && target.engine !== "hbase" && !target.redis
    ? target.mysqlIndexes?.map(({ name, keyParts }) => t("orchestration.mysqlIndexWidth", { name, keyParts }))
      ?? target.indexes : undefined;
  const active = history?.find((row) => row.dispatchId === binding.dispatchId && liveRecord(row));
  const mode = route.mode === "custom" ? "manual" : route.mode === "settings" ? "app" : "direct";
  const live = (write = false) => {
    const fleet = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    if (revisionCheck && releaseOwner !== fleet.subscriptionId) return false;
    if ((publication || (write && enrolled)) && (!releaseOwner || releaseOwner !== fleet.subscriptionId || vault.state !== "unlocked")) return false;
    const now = fleet.tasks.find((item) => item.id === task.id);
    return mounted.current && fleet.connected && fleet.windowLabel === "main" && fleet.generation === generation
      && epoch === vault.securityEpoch && !vault.transitionPending && !vault.requiresUnlock && vault.state !== "locked"
      && !!now && !now.planOnly && now.runId === task.runId && now.revision === task.revision
      && selectedDatabase(now.requestedScope) === action && now.agentId === task.agentId && now.activeDispatchId === task.activeDispatchId
      && (!write || (runnable && now.state === "running" && now.dispatchState === "active"
        && databaseTask(now, fleet.capabilities) && fleet.runs.some((r) => r.id === task.runId && r.state === "active")));
  };

  function clear() {
    setPublicConsent(undefined);
    hashApproval.reset();
    setTargets([]);
    select("");
    setRoute({ mode: "settings" });
  }

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; operation.current++; dialog.current?.abort(); };
  }, []);

  // A poll never replaces an explicit action or a newer task snapshot.
  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ticket = operation.current;
    async function poll() {
      if (!live() || stopped || pending.current || ticket !== operation.current) return;
      try {
        const rows = await readHistory(binding);
        if (stopped || !live() || ticket !== operation.current) return;
        setHistory(rows);
        if (rows.some(liveRecord)) timer = setTimeout(() => void poll(), 1400);
      } catch {
        if (!stopped && live() && ticket === operation.current) {
          setNotice("invalid");
          setHistory(undefined);
          clear();
        }
      }
    }
    void poll();
    return () => { stopped = true; clearTimeout(timer); };
  }, [revision]);

  async function act(kind: NonNullable<typeof busy>) {
    if (pending.current || !live(kind === "list" || kind === "read")) return;
    if (kind === "read" && !canDisclose) return;
    if (publication) setPublicConsent(undefined);
    if (hashing) hashApproval.reset();
    pending.current = true;
    setBusy(kind);
    setNotice(undefined);
    operation.current++;
    let bindingReader = false;
    try {
      let started: string | undefined;
      if (kind === "list") {
        clear();
        const catalog = storage ? await readStorageCatalog(binding, action)
          : remote ? await readRemoteCatalog(binding, action) : await readDatabaseCatalog(binding, action);
        if (!live(true)) return;
        setTargets(catalog.targets);
        setRoute(catalog.route);
      } else if (kind === "read") {
        if (!target || active || !validDatabaseRoute(route)) return;
        if (!action || remote !== ("ssh" in target) || storage !== ("object" in target)) throw new Error();
        const ticket = "object" in target ? await reviewStorage(binding, target, route, action)
          : "ssh" in target ? await reviewRemote(binding, target, route, action)
          : { ...await reviewDatabase(binding, target, route, hash ? releaseOwner ?? undefined : undefined), hostChanged: false };
        if (!live(true)) return;
        const via = route.mode === "custom" ? route.url
          : t(route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
        const controller = new AbortController();
        dialog.current = controller;
        const expire = setTimeout(() => controller.abort(), Math.max(0, ticket.expiresAtMs - Date.now()));
        const server = endpoint(target) + " · " + t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev");
        if ("needsReader" in ticket && ticket.needsReader) {
          try {
            if (target.engine !== "hbase") throw new Error();
            const token = await reader.ask(controller.signal, {
              server, cell: table(target), digest: target.scopeSha256, binding: target.targetRef.slice(0, 16),
              opener: reviewButton.current,
            });
            if (!live(true)) return;
            if (Date.now() >= ticket.expiresAtMs) throw new Error();
            if (token) {
              bindingReader = true;
              await bindHbaseReader(binding, ticket.review, target.targetRef, token);
            } else {
              await decideDatabase(binding, ticket.review, false);
            }
            if (live(true)) setNotice(token ? "readerBound" : "dismissed");
          } finally {
            clearTimeout(expire);
            dialog.current = null;
          }
          return;
        }
        const common = { server, route: via, agent: task.agentId, task: task.id };
        const message = "object" in target
          ? target.object.fields && target.object.verify
            ? t("orchestration.objectFieldsConsent", {
              ...common, bytes: target.object.verify.bytes, digest: target.object.verify.sha256, fields: describeFields(target.object.fields),
            })
            : target.object.list
            ? t("orchestration.objectListConsent", { ...common, ...target.object.list })
            : target.object.verify
            ? t("orchestration.objectVerifyConsent", { ...common, bytes: target.object.verify.bytes, digest: target.object.verify.sha256 })
            : t("orchestration.objectSizeConsent", common)
          : "ssh" in target
          ? target.engine === "ssh" ? t("orchestration.sshRevisionConsent", { ...common, oid: target.ssh.expectedRevision })
            : bulletin && publicTimes ? t("orchestration.sftpTextConsent", {
              ...common, ...publicTimes, bytes: bulletin.ssh.bytes, digest: bulletin.ssh.fileSha256,
            })
            : published && publicTimes ? t("orchestration.sftpReleaseConsent", {
              ...common, ...publicTimes, bytes: published.ssh.bytes, digest: published.ssh.fileSha256,
            })
            : t("orchestration.sftpVerifyConsent", { ...common, bytes: target.ssh.bytes, digest: target.ssh.fileSha256 })
          : hash ? t("orchestration.redisHashConsent", {
            ...common, key: hash.redis.keys[0], fields: hash.redis.publicHash.fields.join(", "),
            digest: hash.targetRef, run: task.runId, dispatch: binding.dispatchId ?? "",
          })
          : target.engine === "hbase"
          ? t("orchestration.hbaseConsent", { ...common, cell: table(target), digest: target.scopeSha256 })
          : !target.redis && indexes
          ? t("orchestration.dbIndexesConsent", {
            ...common, indexes: indexes.join(", "), columns: target.columns.join(", "),
          })
          : t(target.redis ? (target.redis.projection === "keys" ? "orchestration.redisKeyConsent"
            : target.redis.projection === "counters" ? "orchestration.redisCountersConsent"
            : "orchestration.redisFlagConsent") : "orchestration.dbConsent", {
            ...common, columns: (target.redis ? target.redis.keys : target.columns).join(", "),
          });
        let ok = false;
        try {
          const acknowledged = !ticket.hostChanged || await confirmAppDialog({
            signal: controller.signal, title: t("orchestration.remoteKeyChanged"),
            message: t("orchestration.remoteKeyMessage", { server }), danger: true,
            confirmLabel: t("orchestration.remoteKeyChecked"),
          });
          if (acknowledged && live(true) && Date.now() < ticket.expiresAtMs) {
            ok = await confirmAppDialog({
              signal: controller.signal, title: t("orchestration.dbReview"),
              message: enrolled ? message + "\n\n" + t("orchestration.sshAuthNecessary") : message,
              confirmLabel: t(hashing ? "orchestration.redisHashConfirm" : text ? "orchestration.sftpTextConfirm" : release ? "orchestration.sftpReleaseConfirm" : remote || storage ? "orchestration.remoteConfirm" : "orchestration.dbConfirm"), danger: true,
            });
          }
        } finally {
          clearTimeout(expire);
          dialog.current = null;
        }
        if (!live(true)) return;
        if (Date.now() >= ticket.expiresAtMs) throw new Error();
        started = storage ? await decideStorage(binding, ticket.review, ok)
          : ok && hash && releaseOwner ? await startHashRead(binding, ticket.review, releaseOwner, hash)
          : ok && bulletin ? await startPublicText(binding, ticket.review, bulletin, ticket.hostChanged)
          : ok && published ? await startRelease(binding, ticket.review, published, ticket.hostChanged)
          : remote ? await decideRemote(binding, ticket.review, ok, ok && ticket.hostChanged)
          : await decideDatabase(binding, ticket.review, ok);
        if (!live(true)) return;
        if (ok) clear();
        else setNotice("dismissed");
      } else if (kind === "cancel" && active) {
        await (storage ? cancelStorage : remote ? cancelRemote : cancelDatabase)(binding, active.operationId);
      }
      if (!live()) return;
      const rows = await readHistory(binding);
      if (!live()) return;
      if (started && !rows.some((row) => row.operationId === started && row.dispatchId === binding.dispatchId)) throw new Error();
      setHistory(rows);
    } catch {
      if (live()) {
        clear();
        setHistory(undefined);
        setNotice(bindingReader ? "readerUnknown" : "invalid");
      }
    } finally {
      pending.current = false;
      if (mounted.current) {
        setBusy(undefined);
        setRevision((n) => n + 1);
      }
    }
  }

  useEffect(() => {
    if (busy || !revision) return;
    const previous = publication && notice === "dismissed" ? consentInput.current
      : notice === "dismissed" || notice === "readerBound" ? reviewButton.current : null;
    // A nested discard confirmation can restore the history fallback
    // while the original review button is still disabled by the request.
    if (document.activeElement !== document.body
      && !((hbase || publication) && previous && document.activeElement === refresh.current)
      && !(publication && previous && document.activeElement === reviewButton.current)) return;
    const button = previous && !previous.disabled ? previous : refresh.current;
    button?.focus({ preventScroll: true });
  }, [busy, hbase, publication, notice, revision]);

  const uncertain = notice === "authUnknown" || notice === "invalid" || notice === "readerUnknown";
  return <section data-testid="fleet-db-session" className="space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs">
    {reader.dialog}
    <h4 className="font-semibold">{t(action ? databaseOptions[action].title : "orchestration.dbTitle")}</h4>
    <p className="text-[var(--taomni-text-muted)]">{t(!runnable ? "orchestration.dbReadOnly"
      : readingFields ? "orchestration.objectFieldsHint" : listing ? "orchestration.objectListHint" : storage ? "orchestration.objectTaskHint"
      : text ? "orchestration.sftpTextHint"
      : release ? "orchestration.sftpReleaseHint"
      : hashing ? "orchestration.redisHashHint"
      : remote ? "orchestration.remoteSessionHint" : redis ? "orchestration.redisHint"
      : hbase ? "orchestration.hbaseHint"
      : action === mysqlIndexesAction ? "orchestration.mysqlIndexesHint"
      : action === pgIndexesAction ? "orchestration.dbIndexesHint" : "orchestration.dbSafety")}</p>
    <div className="flex flex-wrap items-center gap-2">
      <Button ref={refresh} data-testid="fleet-db-refresh" disabled={!!busy} busy={busy === "refresh"}
        onClick={() => void act("refresh")}>{t("orchestration.dbRefresh")}</Button>
      {runnable && !active && <Button data-testid="fleet-db-list" disabled={!!busy || !history || uncertain} busy={busy === "list"}
        onClick={() => void act("list")}>{t(listing ? "orchestration.objectListChoose" : storage ? "orchestration.objectChoose" : remote ? "orchestration.remoteList" : hbase ? "orchestration.hbaseList" : redis ? "orchestration.redisList" : "orchestration.dbList")}</Button>}
      {active && active.state !== "cancelling" &&
        <Button variant="danger" data-testid="fleet-db-cancel" disabled={!!busy} busy={busy === "cancel"}
          onClick={() => void act("cancel")}>{t(active.state === "ready" || active.textPhase ? "orchestration.dbWithdraw" : "orchestration.dbStop")}</Button>}
    </div>
    {notice && <p role={uncertain ? "alert" : "status"} data-testid="fleet-db-notice">
      {t(notice === "authUnknown" ? "orchestration.sshAuthUnknown" : notice === "readerBound" ? "orchestration.hbaseBound" : notice === "readerUnknown"
        ? "orchestration.hbaseUnknown" : hashing && notice === "dismissed" ? "orchestration.redisHashDismissed"
        : hashing && notice === "invalid" ? "orchestration.redisHashUnknown"
        : publication && notice === "dismissed" ? "orchestration.sftpReleaseDismissed"
        : text && notice === "invalid" ? "orchestration.sftpTextUnknown"
        : notice === "invalid" ? "orchestration.dbInvalid" : "orchestration.dbDismissed")}
    </p>}
    {runnable && !active && targets.length > 0 && <fieldset disabled={!!busy} className="min-w-0 space-y-2">
      <Picker targets={targets} selected={target} onChange={(value) => {
        setPublicConsent(undefined);
        hashApproval.reset();
        select(value);
      }} />
      {target && <>
        <dl className="space-y-1 break-all" data-testid="fleet-db-selection">
          <dt>{t(storage ? "orchestration.objectOrigin" : "orchestration.dbServer")}</dt>
          <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")} · {endpoint(target)}</dd>
          {"object" in target ? <>
            <dt>{t("orchestration.objectScope")}</dt>
            <dd data-testid="fleet-storage-object" className="font-mono">
              {target.object.bucket}/{target.object.prefix}
              {" · "}{target.object.list
                ? <span data-testid="fleet-storage-list-limits">{t("orchestration.objectListLimits", target.object.list)}</span>
                : target.object.verify
                ? t("orchestration.remoteFilePin", { bytes: target.object.verify.bytes, digest: target.object.verify.sha256 })
                : t("orchestration.objectMetadataOnly")}
            </dd>
            {target.object.fields && <>
              <dt>{t("orchestration.objectFieldsCaption")}</dt>
              <dd data-testid="fleet-storage-fields" className="whitespace-pre-line break-all font-mono">
                {describeFields(target.object.fields)}
              </dd>
            </>}
          </> : "ssh" in target ? <>
            <dt>{t(target.engine === "ssh" ? "orchestration.remoteGitExpected" : "orchestration.remoteFileExpected")}</dt>
            <dd data-testid="fleet-remote-pin" className="font-mono">{target.engine === "ssh" ? target.ssh.expectedRevision
              : t("orchestration.remoteFilePin", { bytes: target.ssh.bytes, digest: target.ssh.fileSha256 })}</dd>
            {enrolled && <dd data-testid="fleet-ssh-auth-required">{t("orchestration.sshAuthNecessary")}</dd>}
            {publicTimes && <>
              <dt>{t("orchestration.sftpReleaseSnapshot")}</dt>
              <dd data-testid={text ? "fleet-sftp-text-times" : "fleet-sftp-release-times"}>{t("orchestration.sftpReleaseTimes", publicTimes)}</dd>
            </>}
          </> : target.engine === "hbase" ? <>
            <dt>{t("orchestration.hbaseCell")}</dt>
            <dd className="break-all font-mono" data-testid="fleet-hbase-cell">{table(target)}</dd>
            <dt>{t("orchestration.hbaseScope")}</dt>
            <dd className="break-all font-mono" data-testid="fleet-hbase-digest">{target.scopeSha256}</dd>
          </> : <>
            {indexes && <>
              <dt>{t("orchestration.dbIndexes")}</dt>
              <dd data-testid="fleet-db-indexes" className="font-mono">{indexes.join(", ")}</dd>
            </>}
            <dt>{t(redis ? "orchestration.redisKeys" : "orchestration.dbColumns")}</dt>
            <dd className="font-mono">{(target.redis ? target.redis.keys : target.columns).join(", ")}</dd>
          </>}
        </dl>
        <AcpProxyFields mode={mode} includeSession={false} testIdPrefix="fleet-db-route"
          proxyUrl={route.mode === "custom" ? route.url : ""} onChange={(patch) => {
            setPublicConsent(undefined);
            hashApproval.reset();
            if (patch.proxy_mode === "app") setRoute({ mode: "settings" });
            else if (patch.proxy_mode === "direct") setRoute({ mode: "direct" });
            else setRoute({ mode: "custom", url: patch.proxy_url ?? "" });
          }} />
        {!validDatabaseRoute(route) && <p role="alert">{t("orchestration.dbRouteInvalid")}</p>}
        {hashApproval.controls}
        {publicTarget && <label className="flex min-h-6 items-start gap-2">
          <input ref={consentInput} type="checkbox" className="taomni-checkbox" data-testid={text ? "fleet-sftp-text-consent" : "fleet-sftp-release-consent"}
            checked={canDisclose} disabled={!!busy || !validDatabaseRoute(route)}
            onChange={(e) => setPublicConsent(e.target.checked ? publicTarget.targetRef : undefined)} />
          {t(text ? "orchestration.sftpTextPublic" : "orchestration.sftpReleasePublic", { task: task.id, agent: task.agentId })}
        </label>}
        <Button ref={reviewButton} data-testid="fleet-db-review" variant="primary" disabled={!!busy || !validDatabaseRoute(route) || !canDisclose}
          busy={busy === "read"} onClick={() => void act("read")}>{t("orchestration.dbReview")}</Button>
      </>}
    </fieldset>}
    {revisionCheck && ownerReady && releaseOwner && runnable && !busy && !uncertain && active?.authentication === "awaitingAuthentication" &&
      <FleetSshAuthentication key={JSON.stringify([active.operationId, active.dispatchId, active.expiresAtMs, epoch])}
        record={active} binding={binding} agent={task.agentId} owner={releaseOwner}
        current={() => live(true) && !pending.current} withdraw={() => void act("cancel")}
        refresh={(lost) => {
          operation.current++;
          clear();
          setHistory(undefined);
          setNotice(lost ? "authUnknown" : undefined);
          setRevision((n) => n + 1);
          refresh.current?.focus();
        }} />}
    {text && runnable && active?.textPhase === "awaitingText" && !busy &&
      <FleetSftpTextReview key={JSON.stringify([active.operationId, active.dispatchId, active.expiresAtMs])}
        record={active} binding={binding} agent={task.agentId} current={() => live(true) && !pending.current}
        withdraw={() => void act("cancel")} refresh={(lost) => {
          operation.current++;
          clear();
          setHistory(undefined);
          setNotice(lost ? "invalid" : undefined);
          setRevision((n) => n + 1);
          refresh.current?.focus();
        }} />}
    <h5 className="font-medium">{t("orchestration.dbHistory")}</h5>
    {history && !history.length && <p>{t("orchestration.dbEmpty")}</p>}
    <ol className="space-y-2" data-testid="fleet-db-history">
      {history?.map((item) => <li key={item.operationId} className="break-words">
        <span className="text-[var(--taomni-text-muted)]">{new Date(item.updatedAtMs).toLocaleString(locale)}</span>
        <p role={item === active ? "status" : undefined}>{t(storage ? storageStatus(item.state, listing, readingFields) : text ? textStatus(item) ?? remoteStatus(item.state)
          : item.authentication === "awaitingAuthentication" ? "orchestration.sshAuthWaiting"
          : item.authentication === "authenticating" ? "orchestration.sshAuthSubmitting"
          : revisionCheck && item.state === "permissions" ? "orchestration.sshAuthPermissions"
          : hashing && item.state === "failed" ? "orchestration.redisHashFailed"
          : hashing && item.state === "permissions" ? "orchestration.redisHashPermissions"
          : remote ? remoteStatus(item.state, release) : redis && item.state === "reading" ? "orchestration.redisReading" : redis && item.state === "failed" ? "orchestration.redisFailed"
          : hbase && item.state === "permissions" ? "orchestration.hbasePermissions"
          : hbase && item.state === "reading" ? "orchestration.hbaseReading"
          : hbase && item.state === "failed" ? "orchestration.hbaseFailed"
          : action === mysqlIndexesAction && item.state === "permissions" ? "orchestration.mysqlIndexPermissions"
          : action === pgIndexesAction && item.state === "permissions" ? "orchestration.dbIndexPermissions"
          : databaseStates[item.state])}</p>
        {item.state === "ready" && <p>{t("orchestration.dbUntil", { time: new Date(item.expiresAtMs).toLocaleTimeString(locale) })}</p>}
        <p className="break-all font-mono">{item.operationId}</p>
      </li>)}
    </ol>
  </section>;
}
