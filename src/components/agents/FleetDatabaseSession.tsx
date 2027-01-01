import { remoteHistoryOwner, remoteTaskOwner } from "../../stores/remoteSessionOwner";
import { useObservedOwner } from "./useObservedOwner";
import { useEffect, useRef, useState } from "react";
import { catalogPanels, hasCatalogPanel } from "./catalogPanels";
import { FleetHealthTunnel } from "./FleetHealthTunnel";
import { FleetSshAuthentication } from "./FleetSshAuthentication";
import { FleetSftpTextReview } from "./FleetSftpTextReview";
import { startPublicText, textStatus } from "../../lib/orchestration/sftpPublicText";
import { foreignKeyPairs, useForeignKeyConsent } from "./useForeignKeyConsent";
import { decideForeignKey, reviewForeignKey } from "../../lib/orchestration/postgresForeignKey";
import { useHashConsent } from "./useHashConsent";
import { useHbaseReader } from "./useHbaseReader";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import {
  pgForeignKeyAction, validForeignKey, redisSetAction, validSetTarget,
  healthAction, isPublicHash, redisHashAction, startHashRead, bindHbaseReader, cancelDatabase, databaseStates, databaseTask, decideDatabase, liveRecord, readDatabaseCatalog, readDatabaseHistory,
  reviewDatabase, validDatabaseRoute, pgIndexesAction, mysqlIndexesAction, sshRevisionAction, sshTreeAction, databaseOptions, hbaseAction, redisAction, selectedDatabase, objectAction, objectFieldsAction, objectListAction, remoteAction, remoteSessionAction, sftpReleaseAction, sftpTextAction, type DatabaseRecord, type DatabaseRoute,
} from "../../lib/orchestration/databaseSession";
import {
  cancelRemote, decideRemote, isPublicRelease, readRemoteCatalog, readRemoteHistory, readRevisionHistory, remoteStatus, reviewRemote,
  checkedRemoteHistory, type RemoteStart, startTree, startRelease, isPublicText, readPublicTextHistory,
} from "../../lib/orchestration/remoteSession";
import {
  cancelStorage, decideStorage, readStorageCatalog, readStorageHistory, reviewStorage, storageStatus, type ObjectField,
} from "../../lib/orchestration/storageSession";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { endpoint, Picker, table, type Target } from "./FleetDatabaseTarget";
import { decideSet, reviewSet } from "../../lib/orchestration/redisMembership";
import { Button } from "../ui/Button";

interface Props {
  generation: string;
  epoch: number;
  task: OrchestrationTask;
  readOnly: boolean;
}

export function FleetDatabaseSession(props: Props) {
  const action = selectedDatabase(props.task.requestedScope);
  const membership = action === redisSetAction;
  const relationship = action === pgForeignKeyAction;
  // Catalog panels own their more specific per-field reviews.
  const observeSession = remoteSessionAction(action) && !hasCatalogPanel(action);
  const release = observeSession || action === redisHashAction || membership || relationship;
  const owner = useOrchestrationStore((s) => release ? s.subscriptionId : null);
  const unlocked = useVaultStore((s) => !release || (s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock));
  const sessionOwner = useObservedOwner(observeSession ? props.task.id : undefined,
    props.readOnly && action !== sshTreeAction ? remoteHistoryOwner : remoteTaskOwner);
  if (observeSession && !sessionOwner.binding) return null;
  if (hasCatalogPanel(action)) {
    const Panel = catalogPanels[action];
    return <Panel {...props} />;
  }
  if (release && (!owner || !unlocked)) return null;
  const identity = membership || relationship || observeSession ? JSON.stringify([owner, props.generation, props.epoch, props.task.id,
    props.task.runId, props.task.agentId, props.task.activeDispatchId, props.task.revision, props.readOnly, sessionOwner.binding]) : owner;
  if (action === healthAction && owner) return <FleetHealthTunnel key={identity} {...props}
    subscriber={owner} currentOwner={sessionOwner.current} />;
  return <SessionPanel key={identity} {...props} releaseOwner={owner} currentOwner={sessionOwner.current} />;
}

function SessionPanel({ generation, task, epoch, readOnly, releaseOwner, currentOwner }: Props & {
  releaseOwner: string | null; currentOwner: () => boolean;
}) {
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
  const remoteStart = useRef<RemoteStart | undefined>(undefined);
  const dialog = useRef<AbortController | null>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const reviewButton = useRef<HTMLButtonElement>(null);
  const action = selectedDatabase(task.requestedScope);
  const redis = redisAction(action);
  const hbase = action === hbaseAction;
  const remote = remoteAction(action);
  const tree = action === sshTreeAction;
  const revisionCheck = action === sshRevisionAction;
  const ownerReady = useVaultStore((s) => revisionCheck && !!releaseOwner && s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock);
  const release = action === sftpReleaseAction;
  const text = action === sftpTextAction;
  const hashing = action === redisHashAction;
  const membership = action === redisSetAction;
  const relationship = action === pgForeignKeyAction;
  const pinnedRemote = tree || release || text;
  const publication = release || text || hashing || membership || relationship;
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
  const set = membership && target?.engine === "redis" && validSetTarget(target) ? target : undefined;
  const key = relationship && target?.engine === "postgresql" && validForeignKey(target) ? target : undefined;
  const tableConsent = useForeignKeyConsent(key, task, consentInput, !!busy || !validDatabaseRoute(route));
  const redisConsent = useHashConsent(hash, task, consentInput, !!busy || !validDatabaseRoute(route), set);
  const selection = relationship ? tableConsent : redisConsent;
  const stamp = published?.ssh.publicRelease ?? bulletin?.ssh.publicText;
  const publicTimes = stamp && {
    root: new Date(stamp.rootModifiedSeconds * 1000).toISOString(),
    file: new Date(stamp.fileModifiedSeconds * 1000).toISOString(),
  };
  const canDisclose = hashing || membership || relationship ? selection.ready : enrolled ? ownerReady : !publication || (!!publicTarget && publicTarget.targetRef === publicConsent);
  const indexes = target && !("object" in target) && !("ssh" in target) && target.engine !== "hbase" && !target.redis
    ? target.mysqlIndexes?.map(({ name, keyParts }) => t("orchestration.mysqlIndexWidth", { name, keyParts }))
      ?? target.indexes : undefined;
  const active = history?.find((row) => row.dispatchId === binding.dispatchId && liveRecord(row));
  const mode = route.mode === "custom" ? "manual" : route.mode === "settings" ? "app" : "direct";
  const live = (write = false) => {
    const fleet = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    if ((remote || storage) && !currentOwner()) return false;
    if ((remote || storage || publication) && (!releaseOwner || releaseOwner !== fleet.subscriptionId || vault.state !== "unlocked")) return false;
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
    selection.reset();
    setTargets([]);
    select("");
    setRoute({ mode: "settings" });
  }

  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; operation.current++; dialog.current?.abort(); };
  }, []);

  function acceptHistory(rows: DatabaseRecord[]) {
    if (remoteStart.current) remoteStart.current = checkedRemoteHistory(remoteStart.current, rows);
    setHistory(rows);
  }

  // A poll never replaces an explicit action or a newer task snapshot.
  useEffect(() => {
    if (pinnedRemote && notice === "invalid") return;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ticket = operation.current;
    async function poll() {
      if (!live() || stopped || pending.current || ticket !== operation.current) return;
      try {
        const rows = await readHistory(binding);
        if (stopped || !live() || ticket !== operation.current) return;
        acceptHistory(rows);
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
    if (hashing || membership || relationship) selection.reset();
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
          : "ssh" in target ? await reviewRemote(binding, target, route, action, tree ? releaseOwner ?? undefined : undefined)
          : key && releaseOwner ? await reviewForeignKey(binding, key, route, releaseOwner)
          : set && releaseOwner ? await reviewSet(binding, set, route, releaseOwner)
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
          ? target.engine === "ssh" ? "expectedTree" in target.ssh
            ? target.ssh.treeDirectory
              ? t("orchestration.sshSubtreeConsent", { ...common, oid: target.ssh.expectedTree, directory: target.ssh.treeDirectory })
              : t("orchestration.sshTreeConsent", { ...common, oid: target.ssh.expectedTree })
            : t("orchestration.sshRevisionConsent", { ...common, oid: target.ssh.expectedRevision })
            : bulletin && publicTimes ? t("orchestration.sftpTextConsent", {
              ...common, ...publicTimes, bytes: bulletin.ssh.bytes, digest: bulletin.ssh.fileSha256,
            })
            : published && publicTimes ? t("orchestration.sftpReleaseConsent", {
              ...common, ...publicTimes, bytes: published.ssh.bytes, digest: published.ssh.fileSha256,
            })
            : t("orchestration.sftpVerifyConsent", { ...common, bytes: target.ssh.bytes, digest: target.ssh.fileSha256 })
          : key ? t("orchestration.pgForeignKeyConsent", {
            ...common, digest: key.targetRef, run: task.runId, dispatch: binding.dispatchId ?? "",
            constraint: key.foreignKey.name, sourceOid: key.foreignKey.sourceOid, targetOid: key.foreignKey.targetOid,
            constraintOid: key.foreignKey.constraintOid, pairs: foreignKeyPairs(key).join("\n"),
          })
          : set ? t("orchestration.redisSetConsent", {
            ...common, key: set.redis.keys[0], members: set.redis.publicSet.members.join(", "),
            digest: set.targetRef, run: task.runId, dispatch: binding.dispatchId ?? "",
          })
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
              confirmLabel: t(tree ? "orchestration.sshTreeConfirm" : relationship ? "orchestration.pgForeignKeyConfirm" : membership ? "orchestration.redisSetConfirm" : hashing ? "orchestration.redisHashConfirm" : text ? "orchestration.sftpTextConfirm" : release ? "orchestration.sftpReleaseConfirm" : remote || storage ? "orchestration.remoteConfirm" : "orchestration.dbConfirm"), danger: true,
            });
          }
        } finally {
          clearTimeout(expire);
          dialog.current = null;
        }
        if (!live(true)) return;
        if (Date.now() >= ticket.expiresAtMs) throw new Error();
        if (pinnedRemote && ok) {
          if (!releaseOwner || !("ssh" in target) || !history || (!tree && !bulletin && !published)) throw new Error();
          remoteStart.current = undefined;
          const receipt = bulletin ? await startPublicText(binding, ticket.review, bulletin, ticket.hostChanged, history)
            : published ? await startRelease(binding, ticket.review, published, ticket.hostChanged, history)
            : await startTree(binding, ticket.review, target, releaseOwner, ticket.hostChanged, history);
          if (!live(true)) return;
          remoteStart.current = receipt;
          started = receipt.operationId;
        } else started = storage ? await decideStorage(binding, ticket.review, ok)
          : key && releaseOwner ? await decideForeignKey(binding, key, route, releaseOwner, ticket.review, ok)
          : set && releaseOwner ? await decideSet(binding, set, route, releaseOwner, ticket.review, ok)
          : ok && hash && releaseOwner ? await startHashRead(binding, ticket.review, releaseOwner, hash)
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
      acceptHistory(rows);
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
      : relationship ? "orchestration.pgForeignKeyHint"
      : membership ? "orchestration.redisSetHint"
      : hashing ? "orchestration.redisHashHint"
      : remote ? "orchestration.remoteSessionHint" : redis ? "orchestration.redisHint"
      : hbase ? "orchestration.hbaseHint"
      : action === mysqlIndexesAction ? "orchestration.mysqlIndexesHint"
      : action === pgIndexesAction ? "orchestration.dbIndexesHint" : "orchestration.dbSafety")}</p>
    <div className="flex flex-wrap items-center gap-2">
      <Button ref={refresh} data-testid="fleet-db-refresh" disabled={!!busy} busy={busy === "refresh"}
        onClick={() => void act("refresh")}>{t("orchestration.dbRefresh")}</Button>
      {runnable && !active && <Button data-testid="fleet-db-list" disabled={!!busy || !history || uncertain} busy={busy === "list"}
        onClick={() => void act("list")}>{t(relationship ? "orchestration.pgForeignKeyList" : listing ? "orchestration.objectListChoose" : storage ? "orchestration.objectChoose" : remote ? "orchestration.remoteList" : hbase ? "orchestration.hbaseList" : redis ? "orchestration.redisList" : "orchestration.dbList")}</Button>}
      {active && active.state !== "cancelling" &&
        <Button variant="danger" data-testid="fleet-db-cancel" disabled={!!busy} busy={busy === "cancel"}
          onClick={() => void act("cancel")}>{t(active.state === "ready" || active.textPhase ? "orchestration.dbWithdraw" : "orchestration.dbStop")}</Button>}
    </div>
    {notice && <p role={uncertain ? "alert" : "status"} data-testid="fleet-db-notice">
      {t(notice === "authUnknown" ? "orchestration.sshAuthUnknown" : notice === "readerBound" ? "orchestration.hbaseBound" : notice === "readerUnknown"
        ? "orchestration.hbaseUnknown" : relationship && notice === "dismissed" ? "orchestration.pgForeignKeyDismissed"
        : relationship && notice === "invalid" ? "orchestration.pgForeignKeyUnknown"
        : membership && notice === "dismissed" ? "orchestration.redisSetDismissed"
        : membership && notice === "invalid" ? "orchestration.redisSetUnknown"
        : hashing && notice === "dismissed" ? "orchestration.redisHashDismissed"
        : hashing && notice === "invalid" ? "orchestration.redisHashUnknown"
        : publication && notice === "dismissed" ? "orchestration.sftpReleaseDismissed"
        : text && notice === "invalid" ? "orchestration.sftpTextUnknown"
        : release && notice === "invalid" ? "orchestration.sftpReleaseUnknown"
        : tree && notice === "invalid" ? "orchestration.sshTreeUnconfirmed"
        : notice === "invalid" ? "orchestration.dbInvalid" : "orchestration.dbDismissed")}
    </p>}
    {runnable && !active && targets.length > 0 && <fieldset disabled={!!busy} className="min-w-0 space-y-2">
      <Picker targets={targets} selected={target} onChange={(value) => {
        setPublicConsent(undefined);
        selection.reset();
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
            {"expectedTree" in target.ssh && target.ssh.treeDirectory && <>
              <dt>{t("orchestration.remoteTreeDirectory")}</dt>
              <dd data-testid="fleet-remote-directory" className="break-all font-mono">{target.ssh.treeDirectory}</dd>
            </>}
            <dt>{t(tree ? "orchestration.remoteTreeExpected" : target.engine === "ssh" ? "orchestration.remoteGitExpected" : "orchestration.remoteFileExpected")}</dt>
            <dd data-testid="fleet-remote-pin" className="break-all font-mono">{target.engine === "ssh"
              ? "expectedTree" in target.ssh ? target.ssh.expectedTree : target.ssh.expectedRevision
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
            selection.reset();
            if (patch.proxy_mode === "app") setRoute({ mode: "settings" });
            else if (patch.proxy_mode === "direct") setRoute({ mode: "direct" });
            else setRoute({ mode: "custom", url: patch.proxy_url ?? "" });
          }} />
        {!validDatabaseRoute(route) && <p role="alert">{t("orchestration.dbRouteInvalid")}</p>}
        {selection.controls}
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
          : relationship && item.state === "failed" ? "orchestration.pgForeignKeyFailed"
          : relationship && item.state === "permissions" ? "orchestration.pgForeignKeyPermissions"
          : relationship && item.state === "ready" ? "orchestration.pgForeignKeyReady"
          : relationship && item.state === "consumed" ? "orchestration.pgForeignKeyConsumed"
          : membership && item.state === "failed" ? "orchestration.redisSetFailed"
          : membership && item.state === "permissions" ? "orchestration.redisSetPermissions"
          : membership && item.state === "ready" ? "orchestration.redisSetReady"
          : membership && item.state === "consumed" ? "orchestration.redisSetConsumed"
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
