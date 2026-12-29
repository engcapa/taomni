import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  cancelFile, decideFile, listModelFiles, prepareFile, transferring,
  type FileDecision, type FileOperation, type ModelFile, type ModelInventory,
} from "../../lib/orchestration/modelArtifacts";
import { validModelRoute, type ModelRoute } from "../../lib/orchestration/modelReview";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { AcpProxyFields } from "../settings/AcpProxyFields";
import { Button } from "../ui/Button";
import { CopyErrorDetails } from "../ui/Toast";

const phases = {
  missing: "filesMissing", unverified: "filesUnverified", paused: "filesPaused",
  connecting: "filesConnecting", downloading: "filesDownloading", verifying: "filesVerifying",
  stopping: "filesStopping", cancelled: "filesCancelled", failed: "filesFailed", ready: "filesReady",
} as const;
const problems = {
  digest: "filesDigest", network: "filesNetwork", proxy: "filesProxyError", range: "filesRange",
  source: "filesSource", file: "filesFile", http: "filesHttp", write: "filesWrite", space: "filesSpace",
} as const;
const confirmed = { download: "filesSave", verify: "filesCheck", remove: "filesDelete" } as const;
type Notice = "filesDismissed" | "filesExpired" | "filesRemoved";
type Failure = "filesUnknown" | "filesSpace" | "filesProxyError" | "filesFile";

type Props = { generation: string; disabled?: boolean; activity?: boolean };

function useLoading(loading: boolean) {
  const [visible, setVisible] = useState(false);
  const shown = useRef(0);
  useEffect(() => {
    if (visible === loading) return;
    const timer = window.setTimeout(() => {
      if (loading) shown.current = Date.now();
      setVisible(loading);
    }, loading ? 150 : Math.max(0, shown.current + 300 - Date.now()));
    return () => window.clearTimeout(timer);
  }, [visible, loading]);
  return visible;
}

function errorKey(error: unknown): Failure {
  if (error === "orch.error.modelSpace") return "filesSpace";
  if (error === "orch.error.proxyUnavailable") return "filesProxyError";
  if (error === "orch.error.artifactPathUnverified") return "filesFile";
  return "filesUnknown";
}

export function FleetModelArtifacts(props: Props) {
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock);
  const subscription = fleet((s) => s.connected && s.windowLabel === "main" && s.generation === props.generation
    && s.capabilities.includes("model.artifacts") && s.subscriptionId);
  if (!unlocked || !subscription) return null;
  return <Files key={JSON.stringify([subscription, props.generation, epoch])} {...props}
    epoch={epoch} subscription={subscription} />;
}

function Files({ generation, epoch, subscription, disabled, activity }: Props & { epoch: number; subscription: string }) {
  const t = useT();
  const [view, setView] = useState<ModelInventory>();
  const [modelId, setModelId] = useState("");
  const [notice, setNotice] = useState<Notice>();
  const [error, setError] = useState<Failure>();
  const [busy, setBusy] = useState(false);
  const loading = useLoading(!view && !error);
  const [draft, setDraft] = useState<ModelRoute>();
  const [reload, setReload] = useState(0);
  const active = useRef(false);
  const serial = useRef(0);
  const waiting = useRef(false);
  const dialog = useRef<AbortController | undefined>(undefined);
  const pending = useRef<FileDecision | undefined>(undefined);
  const choice = useRef<HTMLSelectElement>(null);
  const restore = useRef(false);
  const current = view?.items.find((item) => item.model.id === modelId);
  const running = view?.items.filter(transferring) ?? [];
  const route = draft ?? view?.route ?? { mode: "settings" };

  function live(ticket: number) {
    const app = fleet.getState();
    const auth = vault.getState();
    return active.current && serial.current === ticket && auth.state === "unlocked"
      && !auth.transitionPending && !auth.requiresUnlock && auth.securityEpoch === epoch
      && app.generation === generation && app.connected && app.windowLabel === "main"
      && app.subscriptionId === subscription && app.capabilities.includes("model.artifacts");
  }

  function withdraw() {
    const approval = pending.current;
    pending.current = undefined;
    if (approval) void decideFile(approval, false).catch(() => {});
  }

  useLayoutEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
      serial.current++;
      dialog.current?.abort();
      withdraw();
    };
  }, []);

  // Restore focus when the fieldset becomes usable, before the next paint.
  // A late decision must leave a different settings control or dialog alone.
  useLayoutEffect(() => {
    if (!restore.current || busy) return;
    restore.current = false;
    const field = choice.current;
    if (!field?.isConnected || disabled) return;
    const doc = field.ownerDocument;
    const focused = doc.activeElement;
    if (focused === doc.body || focused === field.closest("dialog") || field.closest("fieldset")?.contains(focused)) {
      field.focus({ preventScroll: true });
    }
  }, [busy, disabled, reload, view]);

  useEffect(() => {
    let timer: number | undefined;
    let closed = false;
    async function read() {
      if (closed || waiting.current || !active.current) return;
      const ticket = ++serial.current;
      try {
        const latest = await listModelFiles(generation);
        if (closed || !live(ticket)) return;
        setView(latest);
        setModelId((old) => old || (latest.items.find(transferring) ?? latest.items[0]).model.id);
        if (latest.items.some(transferring)) timer = window.setTimeout(read, 1000);
      } catch (err) {
        if (!closed && live(ticket)) {
          setError(errorKey(err));
          if (activity) timer = window.setTimeout(read, 5000);
        }
      }
    }
    void read();
    return () => { closed = true; window.clearTimeout(timer); };
  }, [generation, reload, activity]);

  function explain(plan: FileDecision) {
    const via = plan.route?.mode === "custom" ? plan.route.url
      : t(plan.route?.mode === "direct" ? "orchestration.usageProxyDirect" : "orchestration.usageProxySettings");
    const detail = plan.operation === "remove" ? t("orchestration.filesClear")
      : plan.operation === "verify" ? t("orchestration.filesRecheck") : t("orchestration.filesConsent", { route: via });
    return [plan.model.filename, progressText(plan), detail, `SHA-256 · ${plan.model.sha256}`].join("\n");
  }

  function progressText(row: Pick<ModelFile, "receivedBytes" | "model">) {
    return t("orchestration.filesStatus", {
      bytes: row.receivedBytes, total: row.model.bytes, percent: Math.floor(row.receivedBytes / row.model.bytes * 100),
    });
  }

  async function operate(row: ModelFile, op: FileOperation | "cancel") {
    if (waiting.current || !live(serial.current) || disabled) return;
    const ticket = ++serial.current;
    waiting.current = true;
    setBusy(true);
    setError(undefined);
    setNotice(undefined);
    let expired = false;
    try {
      if (op === "cancel") {
        const next = await cancelFile(generation, row);
        if (live(ticket)) setView(next);
        return;
      }
      const plan = await prepareFile(generation, row, op, route);
      if (!live(ticket)) {
        void decideFile(plan, false).catch(() => {});
        return;
      }
      pending.current = plan;
      const controller = new AbortController();
      dialog.current = controller;
      const timeout = window.setTimeout(() => {
        expired = true;
        controller.abort();
      }, Math.max(0, plan.expiresAtMs - Date.now()));
      let answer = false;
      try {
        answer = await confirmAppDialog({
          title: t("orchestration.filesConfirm"), message: explain(plan),
          confirmLabel: t(`orchestration.${confirmed[op]}`), danger: true, signal: controller.signal,
        });
      } finally {
        window.clearTimeout(timeout);
      }
      if (!live(ticket) || pending.current !== plan) return;
      expired ||= Date.now() >= plan.expiresAtMs;
      pending.current = undefined;
      const allow = answer && !expired && !controller.signal.aborted;
      const next = await decideFile(plan, allow);
      if (!live(ticket)) return;
      setView(next);
      if (!allow) setNotice(expired ? "filesExpired" : "filesDismissed");
      else if (op === "remove") setNotice("filesRemoved");
      else if (op === "download") setDraft(undefined);
    } catch (err) {
      if (live(ticket)) {
        withdraw();
        if (expired) setNotice("filesExpired");
        else setError(errorKey(err));
      }
    } finally {
      if (live(ticket)) {
        dialog.current = undefined;
        waiting.current = false;
        restore.current = true;
        setBusy(false);
        setReload((n) => n + 1);
      }
    }
  }

  if (activity) return running.length && !error ? (
    <div className="flex flex-wrap items-center gap-2 px-4 py-1 text-xs" data-testid="fleet-files-activity">
      <span role="status">{t("orchestration.filesActivity", { count: running.length })}</span>
      {running.map((item) => <span key={item.model.id} className="break-all">
        {item.model.filename} · {t(`orchestration.${phases[item.phase]}`)} · {progressText(item)}
      </span>)}
      <Button data-testid="fleet-files-view" onClick={() => fleet.getState().setSettingsOpen(true)}>
        {t("orchestration.filesView")}
      </Button>
    </div>
  ) : null;

  const activeJob = current && transferring(current);
  const wrongSize = current && (current.receivedBytes > current.model.bytes
    || (current.storage === "final" && current.receivedBytes !== current.model.bytes));
  return <fieldset disabled={disabled || busy} data-testid="fleet-files-panel"
    className="min-w-0 space-y-2 border-t border-[var(--taomni-card-border)] pt-3 text-xs">
    <legend className="font-medium">{t("orchestration.filesTitle")}</legend>
    <p>{t("orchestration.filesHelp")}</p>
    {loading && <p role="status">{t("orchestration.filesPending")}</p>}
    {error && <div role="alert" data-testid="fleet-files-error" className="flex items-center gap-1">
      {t(`orchestration.${error}`)}<CopyErrorDetails message={t(`orchestration.${error}`)} />
    </div>}
    {notice && <p role="status" data-testid="fleet-files-notice">{t(`orchestration.${notice}`)}</p>}
    <div className="flex flex-wrap items-center gap-2">
      {view && <select className="taomni-input max-w-full" value={modelId} data-testid="fleet-files-choice"
        aria-label={t("orchestration.filesModel")} ref={choice}
        onChange={(e) => { setModelId(e.target.value); setNotice(undefined); }}>
        {view.items.map((item) => <option key={item.model.id} value={item.model.id}>
          {item.model.filename} · {t(`orchestration.${phases[item.phase]}`)}
        </option>)}
      </select>}
      <Button data-testid="fleet-files-refresh" busy={busy} onClick={() => {
        setNotice(undefined);
        setError(undefined);
        setReload((n) => n + 1);
      }}>{t("orchestration.filesRefresh")}</Button>
    </div>
    {current && <>
      <div data-testid="fleet-files-pin" dir="ltr" className="select-text break-all font-mono">
        <p>{current.model.repo} · {current.model.revision} · Apache-2.0</p>
        <p>SHA-256 · {current.model.sha256}</p>
      </div>
      <p role="status" data-testid="fleet-files-phase">{t(`orchestration.${phases[current.phase]}`)}</p>
      <p data-testid="fleet-files-bytes">{progressText(current)}</p>
      {activeJob && <progress className="w-full accent-[var(--taomni-accent)]" data-testid="fleet-files-progress"
        max={current.model.bytes} value={current.receivedBytes} aria-label={current.model.filename}
        aria-valuemin={0} aria-valuemax={current.model.bytes} aria-valuenow={current.receivedBytes} />}
      {current.restarted && <p data-testid="fleet-files-restart">{t("orchestration.filesRestart")}</p>}
      {!error && current.problem && <div role="alert" data-testid="fleet-files-problem" className="flex items-center gap-1">
        {t(`orchestration.${problems[current.problem]}`)}
        <CopyErrorDetails message={t(`orchestration.${problems[current.problem]}`)} />
      </div>}
      {wrongSize && <p role="alert">{t("orchestration.filesInvalidSize")}</p>}
      {!activeJob && current.storage !== "final" && !wrongSize && <>
        <p>{t("orchestration.filesProxy")} · {t("orchestration.filesRoute")}</p>
        <AcpProxyFields includeSession={false} testIdPrefix="fleet-files-route"
          mode={route.mode === "custom" ? "manual" : route.mode === "direct" ? "direct" : "app"}
          proxyUrl={route.mode === "custom" ? route.url : ""}
          onChange={(patch) => {
            if (patch.proxy_mode === "app") setDraft({ mode: "settings" });
            else if (patch.proxy_mode === "direct") setDraft({ mode: "direct" });
            else setDraft({ mode: "custom", url: patch.proxy_url ?? "" });
          }} />
        {!validModelRoute(route) && <p role="alert">{t("orchestration.modelProxyInvalid")}</p>}
      </>}
      <div className="flex flex-wrap gap-2">
        {activeJob ? <Button data-testid="fleet-files-stop" disabled={current.phase === "stopping"}
          onClick={() => void operate(current, "cancel")}>{t("orchestration.filesStop")}</Button> : <>
          {!wrongSize && (current.storage === "final"
            ? <Button data-testid="fleet-files-verify" disabled={!!error} onClick={() => void operate(current, "verify")}>
              {t("orchestration.filesVerify")}
            </Button>
            : <Button data-testid="fleet-files-start" disabled={!!error || !validModelRoute(route)}
              onClick={() => void operate(current, "download")}>
              {t(current.receivedBytes ? "orchestration.filesResume" : "orchestration.filesStart")}
            </Button>)}
          {current.storage !== "none" && <Button variant="danger" data-testid="fleet-files-remove" disabled={!!error}
            onClick={() => void operate(current, "remove")}>{t("orchestration.filesRemove")}</Button>}
        </>}
      </div>
    </>}
  </fieldset>;
}
