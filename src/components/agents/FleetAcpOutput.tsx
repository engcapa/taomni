import { invoke } from "@tauri-apps/api/core";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT, type TranslateFn } from "../../lib/i18n";
import {
  knownFiles, outputReceipt, outputTarget, queuedFollowUp, sameOutput, validFollowUp, validOutput, type OfflineAnswer, type OutputTarget,
} from "../../lib/orchestration/acpOutput";
import { workspaceAvailable } from "../../lib/orchestration/acpPeer";
import { canAttach, canExtend, canSelectJsonl, canSelectNdjson, canSelectTsv, canSelectObjects, canSelectColumns, canSelectRecords, canSelectSources, canSelectTables, canSelectQuotedTables, canSelectWorkspace, turnAction, type Selection } from "../../lib/orchestration/acpTurnFile";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { FleetAcpFollowUp, type FollowDraft } from "./FleetAcpFollowUp";
import { batchSummary, recordLayout } from "./FleetAcpTurnFile";
import { useDeadline } from "./FleetApproval";

const command = "orchestration_acp_background";
const messages = {
  unavailable: "orchestration.outputUnavailable",
  reviewLost: "orchestration.followReviewLost",
  expired: "orchestration.outputExpired",
  accepted: "orchestration.outputAccepted",
  failed: "orchestration.outputFailed",
  uncertain: "orchestration.outputUncertain",
  queued: "orchestration.followQueued",
  unknown: "orchestration.followUnknown",
  fileQueued: "orchestration.turnFileQueued",
  workspaceQueued: "orchestration.turnBatchQueued",
  fileUnknown: "orchestration.turnFileUnknown",
} as const;

type Owner = { generation: string; task: OrchestrationTask; epoch: number };
type Pending = "reading" | "checking" | "reporting" | "following" | null;

function followMode(capabilities: string[], isolation?: string) {
  if (!capabilities.includes("acp.textFollowup")) return undefined;
  const hasContext = capabilities.includes("acp.contextFollowup") && capabilities.includes("acp.document");
  if (isolation === "linux-bwrap-text-v1" || isolation === "windows-lpac-text-v1" || isolation === "macos-wasi-text-v1") {
    return hasContext ? "document" : "plain";
  }
  if (hasContext && capabilities.includes("acp.workspaceSnapshot") && (isolation === "windows-lpac-workspace-v1"
    || isolation === "macos-wasi-workspace-v1"
    || (isolation === "linux-bwrap-workspace-v1" && capabilities.includes("acp.linuxWorkspace")))) return "snapshot";
}

function describe(t: TranslateFn, file?: Selection) {
  if (!file) return "";
  if ("entries" in file) {
    const lines = file.entries.map((row) => [t("orchestration.turnBatchConfirm", {
      ordinal: row.ordinal, file: row.relative, bytes: row.bytes, digest: row.digest,
    }), recordLayout(t, file.added, row.text), row.text].filter((line) => line !== undefined).join("\n"));
    return "\n\n" + [batchSummary(t, file), ...lines].join("\n\n");
  }
  return "\n\n" + t("orchestration.turnFileConfirm", {
    file: file.relative, bytes: file.added.bytes, digest: file.digest,
  }) + "\n\n" + file.text;
}

function matchesMode(follow: ReturnType<typeof followMode>, answer: OfflineAnswer) {
  const original = answer.conversation?.original;
  return !!follow && (original ? original.kind === follow : follow !== "snapshot");
}

export function FleetAcpOutput({ generation, task, epoch }: Owner) {
  const subscription = useOrchestrationStore((s) => s.subscriptionId);
  const peer = useOrchestrationStore((s) => s.acpV2Peer);
  const allowFile = useOrchestrationStore((s) => canAttach(s.capabilities));
  const workspace = useOrchestrationStore((s) => canSelectWorkspace(s.capabilities));
  const jsonl = useOrchestrationStore((s) => canSelectJsonl(s.capabilities));
  const ndjson = useOrchestrationStore((s) => canSelectNdjson(s.capabilities));
  const tsv = useOrchestrationStore((s) => canSelectTsv(s.capabilities));
  const columns = useOrchestrationStore((s) => canSelectColumns(s.capabilities));
  const objects = useOrchestrationStore((s) => canSelectObjects(s.capabilities));
  const records = useOrchestrationStore((s) => canSelectRecords(s.capabilities));
  const tables = useOrchestrationStore((s) => canSelectTables(s.capabilities));
  const quotedTables = useOrchestrationStore((s) => canSelectQuotedTables(s.capabilities));
  const sources = useOrchestrationStore((s) => canSelectSources(s.capabilities));
  const series = useOrchestrationStore((s) => canExtend(s.capabilities));
  const follow = useOrchestrationStore((s) => followMode(s.capabilities, s.acpV2Peer?.isolation));
  const allowed = useOrchestrationStore((s) => s.connected && s.windowLabel === "main" && s.page === "feed"
    && !s.error && !s.newRunOpen && !s.settingsOpen && task.id === s.selectedTaskId
    && workspaceAvailable(s.acpV2Peer, s.capabilities)
    && s.generation === generation && s.capabilities.includes("acp.textOutput")
    && s.runs.some((run) => run.id === task.runId && run.state === "active"));
  const unlocked = useVaultStore((s) => s.securityEpoch === epoch
    && !s.requiresUnlock && s.state === "unlocked" && !s.transitionPending);
  const target = outputTarget(generation, task, peer);
  return allowed && unlocked && subscription && target && peer
    ? <OutputReview key={JSON.stringify([target, epoch, peer, subscription, follow, allowFile, series, workspace, sources, tables, quotedTables, records, objects, columns, tsv, jsonl, ndjson])}
      subscription={subscription} isolation={peer.isolation} quotedTables={quotedTables} objects={objects} columns={columns}
        ndjson={ndjson} jsonl={jsonl} tsv={tsv} records={records} tables={tables} sources={sources} workspace={workspace} follow={follow} allowFile={allowFile} series={series} target={target} epoch={epoch}
        name={peer.name} version={peer.version} />
    : null;
}

type ReviewProps = { subscription: string; isolation?: string; tsv: boolean; jsonl: boolean; ndjson: boolean; records: boolean; objects: boolean; columns: boolean; tables: boolean; quotedTables: boolean; sources: boolean; workspace: boolean; allowFile: boolean; series: boolean; follow: ReturnType<typeof followMode>; target: OutputTarget; epoch: number; name: string; version: string };

function OutputReview({ subscription, isolation, target, epoch, name, version, follow, allowFile, series, workspace, sources, tables, quotedTables, records, objects, columns, tsv, jsonl, ndjson }: ReviewProps) {
  const t = useT();
  const [answer, setAnswer] = useState<OfflineAnswer>();
  const original = answer?.conversation?.original;
  const originalNotice = original?.kind === "snapshot"
    ? t(allowFile ? "orchestration.turnFileSnapshot" : "orchestration.followSnapshot", { count: original.files })
    : original ? t(allowFile ? "orchestration.turnFileOriginal" : "orchestration.followDocument") : "";
  const prior = knownFiles(answer);
  const priorNotice = prior.map(({ turn, bytes, files, sources: code, tables: measurements, quotedTables: quoted, records: data, objects: singleRecords, columns: byColumn, tsv: delimited, jsonl: lines, ndjson }) => files
    ? t(ndjson ? "orchestration.turnNdjsonPrior" : lines ? "orchestration.turnJsonlPrior" : delimited ? "orchestration.turnTsvPrior"
      : byColumn ? "orchestration.turnColumnsPrior"
      : singleRecords ? "orchestration.turnObjectsPrior"
      : data ? "orchestration.turnRecordsPrior"
      : quoted ? "orchestration.turnQuotedTablesPrior"
      : measurements ? "orchestration.turnTablesPrior" : code ? "orchestration.turnSourcesPrior" : "orchestration.turnBatchPrior", { turn, bytes, files })
    : t(series ? "orchestration.turnSeriesPrior" : "orchestration.turnFilePrior", { turn, bytes })).join("\n");
  const sendingFile = useRef(false);
  const [status, setStatus] = useState<keyof typeof messages>();
  const [phase, setPhase] = useState<Pending>(null);
  const busy = phase !== null;
  const expired = useDeadline(answer?.expiresAtMs);
  const dialog = useRef<AbortController | null>(null);
  const read = useRef<HTMLButtonElement>(null);
  const active = useRef(false);
  const reviewing = useRef(false);
  const sequence = useRef(0);
  const pending = useRef<Pending>(null);
  const refresh = useOrchestrationStore((s) => s.refresh);
  const loading = useOrchestrationStore((s) => s.loading);
  const followResult = status === "workspaceQueued" || status === "unknown" || status === "queued" || status === "fileUnknown" || status === "fileQueued";
  const reported = followResult || status === "accepted" || status === "failed" || status === "uncertain";

  function setPending(next: Pending) {
    pending.current = next;
    setPhase(next);
  }

  function current(id: number) {
    const vault = useVaultStore.getState();
    const fleet = useOrchestrationStore.getState();
    if (fleet.subscriptionId !== subscription || fleet.page !== "feed" || fleet.error
      || fleet.settingsOpen || fleet.newRunOpen || target.taskId !== fleet.selectedTaskId) return false;
    const matchingRuns = fleet.runs.filter((run) => run.id === target.runId);
    const matches = fleet.tasks.filter((task) => task.id === target.taskId);
    const selected = matches.length === 1 ? matches[0] : undefined;
    const actual = outputTarget(fleet.generation, selected, fleet.acpV2Peer);
    return active.current && id === sequence.current && !vault.requiresUnlock && !vault.transitionPending
      && vault.state === "unlocked" && vault.securityEpoch === epoch && fleet.connected && fleet.windowLabel === "main"
      && workspaceAvailable(fleet.acpV2Peer, fleet.capabilities)
      && workspace === canSelectWorkspace(fleet.capabilities)
      && jsonl === canSelectJsonl(fleet.capabilities)
      && ndjson === canSelectNdjson(fleet.capabilities)
      && tsv === canSelectTsv(fleet.capabilities)
      && columns === canSelectColumns(fleet.capabilities)
      && objects === canSelectObjects(fleet.capabilities)
      && records === canSelectRecords(fleet.capabilities)
      && tables === canSelectTables(fleet.capabilities)
      && quotedTables === canSelectQuotedTables(fleet.capabilities)
      && sources === canSelectSources(fleet.capabilities)
      && allowFile === canAttach(fleet.capabilities) && series === canExtend(fleet.capabilities)
      && follow === followMode(fleet.capabilities, fleet.acpV2Peer?.isolation)
      && fleet.capabilities.includes("acp.textOutput") && fleet.acpV2Peer?.name === name
      && fleet.acpV2Peer.version === version && JSON.stringify(actual) === JSON.stringify(target)
      && fleet.acpV2Peer.isolation === isolation && matchingRuns.length === 1 && matchingRuns[0].state === "active";
  }

  function discard(reason?: "unavailable" | "expired" | "reviewLost", withdrawn = false) {
    const outcome = pending.current === "following" ? (sendingFile.current ? "fileUnknown" : "unknown")
      : pending.current === "reporting" ? "uncertain" : undefined;
    if (outcome && !withdrawn) return;
    reviewing.current = false;
    sequence.current++;
    dialog.current?.abort();
    dialog.current = null;
    setPending(null);
    setAnswer(undefined);
    setStatus(outcome ?? reason);
  }

  useLayoutEffect(() => {
    active.current = true;
    // A revoke and restore can happen in one render. Cancel the original
    // ticket and its dialog at the first change, even when the next state
    // has the same IDs. An action already submitted is never retried.
    const withdraw = () => {
      if (!reviewing.current || reported) return;
      discard(undefined, true);
    };
    const check = () => { if (reviewing.current && !current(sequence.current)) withdraw(); };
    const hide = () => { if (document.hidden) withdraw(); };
    const stopFleet = useOrchestrationStore.subscribe(check);
    const stopVault = useVaultStore.subscribe(check);
    document.addEventListener("visibilitychange", hide);
    return () => {
      active.current = false;
      reviewing.current = false;
      stopFleet();
      stopVault();
      sequence.current++;
      dialog.current?.abort();
      document.removeEventListener("visibilitychange", hide);
    };
  }, [reported]);

  useEffect(() => {
    if (status && document.activeElement === document.body) read.current?.focus({ preventScroll: true });
  }, [status]);

  useEffect(() => {
    if (!phase) return;
    const id = sequence.current;
    const timer = window.setTimeout(() => {
      if (!current(id) || pending.current !== phase) return;
      if (phase === "reading" || phase === "checking") {
        discard(phase === "checking" ? "reviewLost" : "unavailable");
        return;
      }
      // A timed out write may already have committed. Never send it again.
      sequence.current++;
      const outcome = pending.current === "following" ? (sendingFile.current ? "fileUnknown" : "unknown") : "uncertain";
      setPending(null);
      setStatus(outcome);
    }, phase === "checking" ? 3000 : 15_000);
    return () => window.clearTimeout(timer);
  }, [phase]);

  const request = () => invoke(command, { request: { ...target, action: { type: "readText" } } });

  useEffect(() => {
    if (!answer) return;
    if (expired) {
      discard("expired");
      return;
    }
    const id = sequence.current;
    let closed = false;
    let timeout: number | undefined;
    const check = async () => {
      if (closed || !current(id)) return;
      timeout = window.setTimeout(() => {
        if (!closed && current(id)) discard("unavailable");
      }, 3000);
      try {
        const next = await request();
        if (closed || !current(id)) return;
        if (sameOutput(next, answer)) {
          timer = window.setTimeout(check, 2000);
          return;
        }
      } catch {
        // A poll without a verified answer also withdraws an open decision.
      } finally {
        window.clearTimeout(timeout);
      }
      if (!closed && current(id)) discard(Date.now() >= answer.expiresAtMs ? "expired" : "unavailable");
    };
    let timer = window.setTimeout(check, 2000);
    return () => {
      closed = true;
      window.clearTimeout(timeout);
      window.clearTimeout(timer);
    };
  }, [answer, expired]);

  async function show() {
    if (answer || reported || document.hidden || pending.current || !current(sequence.current)) return;
    const id = ++sequence.current;
    reviewing.current = true;
    setPending("reading");
    setStatus(undefined);
    try {
      const reply = await request();
      if (!current(id)) return;
      if (validOutput(reply, target) && (allowFile || !reply.conversation?.added)
        && (series || !reply.conversation?.documents)
        && (workspace || !knownFiles(reply).some((item) => item.files))
        && (jsonl || !knownFiles(reply).some((item) => item.jsonl))
        && (ndjson || !knownFiles(reply).some((item) => item.ndjson))
        && (tsv || !knownFiles(reply).some((item) => item.tsv))
        && (columns || !knownFiles(reply).some((item) => item.columns))
        && (objects || !knownFiles(reply).some((item) => item.objects))
        && (records || !knownFiles(reply).some((item) => item.records))
        && (tables || !knownFiles(reply).some((item) => item.tables))
        && (quotedTables || !knownFiles(reply).some((item) => item.quotedTables))
        && (sources || !knownFiles(reply).some((item) => item.sources))
        && (!reply.conversation || matchesMode(follow, reply))) setAnswer(structuredClone(reply));
      else setStatus("unavailable");
    } catch {
      if (current(id)) setStatus("unavailable");
    } finally {
      if (current(id)) setPending(null);
    }
  }

  function canFollow(draft: FollowDraft) {
    const fleet = useOrchestrationStore.getState();
    return answer?.conversation?.canFollow && draft.current() && validFollowUp(draft.text)
      && (!(draft.file || prior.length) || (allowFile && canAttach(fleet.capabilities)))
      && (series || !(draft.file && prior.length) && prior.length < 2)
      && matchesMode(followMode(fleet.capabilities, fleet.acpV2Peer?.isolation), answer);
  }

  async function decide(accepted: boolean | FollowDraft) {
    let id = sequence.current;
    if (!answer || expired || document.hidden || pending.current || dialog.current || !current(id)) return;
    const controller = new AbortController();
    dialog.current = controller;
    const draft = typeof accepted === "boolean" ? null : accepted;
    if (draft && !canFollow(draft)) { dialog.current = null; return; }
    const title = t(draft ? "orchestration.followSubmit" : accepted ? "orchestration.outputAccept" : "orchestration.outputFail");
    try {
      const confirmed = await confirmAppDialog({
        signal: controller.signal, title, confirmLabel: title, danger: true,
        message: draft ? t("orchestration.followQuestion", {
          name, version, task: target.taskId, turn: answer.conversation!.turn + 1,
        }) + (originalNotice ? "\n\n" + originalNotice : "") + (priorNotice ? "\n\n" + priorNotice : "")
          + "\n\n" + draft.text + describe(t, draft.file)
          + (draft.reviewedJsonl ? "\n\n" + t("orchestration.turnJsonlConsent") : "")
          + (draft.reviewedNdjson ? "\n\n" + t("orchestration.turnNdjsonConsent") : "")
          + (draft.reviewedTsv ? "\n\n" + t("orchestration.turnTsvConsent") : "")
          + (draft.reviewedColumns ? "\n\n" + t("orchestration.turnColumnsConsent") : "")
          + (draft.reviewedObjects ? "\n\n" + t("orchestration.turnObjectsConsent") : "")
          + (draft.reviewedRecords ? "\n\n" + t("orchestration.turnRecordsConsent") : "")
          + (draft.reviewedQuotedTables ? "\n\n" + t("orchestration.turnQuotedTablesConsent") : "")
          + (draft.reviewedTables ? "\n\n" + t("orchestration.turnTablesConsent") : "")
          + (draft.reviewedSources ? "\n\n" + t("orchestration.turnSourcesConsent") : "") : t("orchestration.outputConfirm", { name, version, task: target.taskId }),
      });
      if (!confirmed || controller.signal.aborted || !current(id) || document.hidden) return;
      if (Date.now() >= answer.expiresAtMs) { discard("expired"); return; }
      if (draft && !canFollow(draft)) return;
      if (draft && original?.kind === "snapshot" && (draft.file || prior.length)) {
        // The last periodic read may predate the confirmation. A discrepancy
        // here is a withdrawn review, never an uncertain write or a retry.
        id = ++sequence.current;
        setPending("checking");
        const latest = await request();
        if (!current(id)) return;
        if (controller.signal.aborted || document.hidden || !sameOutput(latest, answer) || !canFollow(draft)) {
          discard("reviewLost");
          return;
        }
      }
      const action = draft ? turnAction(answer, draft.text, draft.file, series, workspace,
        draft.reviewedSources, draft.reviewedTables, draft.reviewedRecords, draft.reviewedTsv, draft.reviewedJsonl, draft.reviewedNdjson, draft.reviewedQuotedTables, draft.reviewedObjects, draft.reviewedColumns)
        : { type: "reportText", review: answer.review, confirmed: true, accepted };
      if (draft && !draft.submit()) { discard("reviewLost"); return; }
      sendingFile.current = !!draft?.file;
      // Invalidate a pending read poll before consuming this decision.
      id = ++sequence.current;
      setPending(draft ? "following" : "reporting");
      setAnswer(undefined);
      const reply = await invoke(command, { request: { ...target, action } });
      if (!current(id)) return;
      if (typeof accepted !== "boolean") {
        const queued = queuedFollowUp(reply, answer, Date.now(), accepted.file);
        const sent = accepted.file?.added.files ? "workspaceQueued" : "fileQueued";
        setStatus(accepted.file ? (queued ? sent : "fileUnknown") : (queued ? "queued" : "unknown"));
      } else setStatus(outputReceipt(reply, answer, accepted) ? (accepted ? "accepted" : "failed") : "uncertain");
    } catch {
      if (current(id) && pending.current === "checking") discard("reviewLost");
      else if (current(id)) {
        setAnswer(undefined);
        setStatus(pending.current === "following" ? (sendingFile.current ? "fileUnknown" : "unknown") : pending.current === "reporting" ? "uncertain" : "unavailable");
      }
    } finally {
      if (dialog.current === controller) dialog.current = null;
      if (current(id)) setPending(null);
    }
  }

  return <fieldset data-testid="fleet-output" disabled={busy} aria-busy={busy}
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs">
    <legend className="font-medium">{t("orchestration.outputTitle")}</legend>
    <p className="break-words">{t("orchestration.outputPeer", { name, version })}</p>
    {!reported && <Button ref={read} busy={busy} data-testid="fleet-output-read"
      onClick={() => {
        if (answer) discard();
        else void show();
      }}>
      {t(answer ? "orchestration.outputHide" : "orchestration.outputRead")}
    </Button>}
    {status && <p role={status === "accepted" || status === "failed" || status === "queued" || status === "fileQueued" || status === "workspaceQueued" ? "status" : "alert"}
      data-testid="fleet-output-status">{t(messages[status])}</p>}
    {followResult && <Button data-testid="fleet-follow-refresh" disabled={loading} onClick={() => void refresh()}>
      {t("orchestration.followRefresh")}
    </Button>}
    {answer && !expired && <>
      <p>{t("orchestration.outputHint", { count: answer.messages.length,
        time: new Date(answer.expiresAtMs).toLocaleTimeString() })}</p>
      {answer.conversation && <p data-testid="fleet-follow-turn">
        {t("orchestration.followTurn", { turn: answer.conversation.turn })}
      </p>}
      {originalNotice && <p data-testid="fleet-follow-original">{originalNotice}</p>}
      {priorNotice && <p className="whitespace-pre-wrap" data-testid="fleet-turn-file-prior">{priorNotice}</p>}
      <ol data-testid="fleet-output-text" className="max-h-64 space-y-2 overflow-auto rounded bg-[var(--taomni-bg)] p-2"
        tabIndex={0} aria-label={t("orchestration.outputTitle")}>
        {answer.messages.map((text, i) =>
          <li key={i}><pre dir="auto" className="whitespace-pre-wrap break-all">{text}</pre></li>)}
      </ol>
      <div className="flex flex-wrap gap-2">
        <Button variant="danger" data-testid="fleet-output-fail" onClick={() => void decide(false)}>
          {t("orchestration.outputFail")}
        </Button>
        <Button data-testid="fleet-output-accept" onClick={() => void decide(true)}>
          {t("orchestration.outputAccept")}
        </Button>
      </div>
      {follow && answer.conversation && (answer.conversation.canFollow
        ? <FleetAcpFollowUp key={answer.review} decide={decide} answer={answer} allowFile={allowFile} series={series}
          ndjson={ndjson && follow === "snapshot"} jsonl={jsonl && follow === "snapshot"} tsv={tsv && follow === "snapshot"} records={records && follow === "snapshot"}
          quotedTables={quotedTables && follow === "snapshot"} objects={objects && follow === "snapshot"}
          columns={columns && follow === "snapshot"}
          tables={tables && follow === "snapshot"} sources={sources && follow === "snapshot"} workspace={workspace && follow === "snapshot"}
            cancel={() => dialog.current?.abort()} />
        : <p data-testid="fleet-follow-limit">{t("orchestration.followLimit")}</p>)}
    </>}
  </fieldset>;
}
