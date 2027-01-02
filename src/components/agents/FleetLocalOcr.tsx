import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  choosePng, clearOcr, readOcr, verifyOcr, type PngBinding, type OcrChoice, type OcrText,
} from "../../lib/orchestration/localOcr";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { FleetRegionCapture } from "./FleetRegionCapture";
import { usePrivateRegistry } from "./usePrivateRegistry";

interface Props { generation: string; disabled: boolean }
interface Job extends PngBinding {
  controller: AbortController;
  expiry?: number;
  timer?: number;
}
type Notice = "privateOcrExpired" | "privateOcrCancelled" | "privateOcrFailed";
type Stage = "choose" | "read" | "visible";

export function FleetLocalOcr(props: Props) {
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const subscription = fleet((s) => s.generation === props.generation && s.connected
    && s.windowLabel === "main" && s.capabilities.includes("ocr.recognize") && s.subscriptionId);
  const [revision, invalidate] = useState(0);
  const tracking = usePrivateRegistry("screenshot", unlocked, () => invalidate((v) => v + 1));
  if (!tracking || !subscription || !unlocked) return null;
  return <Reader key={epoch + "/" + revision + "/" + subscription} {...props} epoch={epoch} subscription={subscription} />;
}

function Reader({ generation, disabled, epoch, subscription }: Props & { epoch: number; subscription: string }) {
  const loading = fleet((s) => s.loading);
  const t = useT();
  const [capturing, setCapturing] = useState(false);
  const [stage, setStage] = useState<Stage>();
  const [notice, setNotice] = useState<Notice>();
  const [result, setResult] = useState<OcrText>();
  const active = useRef<Job | undefined>(undefined);
  const trigger = useRef<HTMLButtonElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const clear = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);

  function current(job: Job) {
    const guard = vault.getState();
    const state = fleet.getState();
    return active.current === job && !job.controller.signal.aborted
      && guard.state === "unlocked" && !guard.transitionPending && !guard.requiresUnlock
      && guard.securityEpoch === epoch && state.windowLabel === "main" && state.generation === job.generation
      && state.subscriptionId === job.subscription && !state.loading && state.connected && state.capabilities.includes("ocr.recognize");
  }

  function cancel() {
    const job = active.current;
    active.current = undefined;
    if (!job) return;
    job.controller.abort();
    window.clearTimeout(job.expiry);
    window.clearTimeout(job.timer);
    void clearOcr(job).catch(() => {});
  }

  function reset(reason?: Notice) {
    restore.current = reason === "privateOcrCancelled" || !reason
      || document.activeElement === stop.current || document.activeElement === clear.current;
    cancel();
    setStage(undefined);
    setResult(undefined);
    setNotice(reason);
  }

  useLayoutEffect(() => {
    // React may batch a loss and a recovery into a single render.
    const check = () => {
      if (active.current && !current(active.current)) reset("privateOcrExpired");
    };
    const unwatchFleet = fleet.subscribe(check);
    const unwatchVault = vault.subscribe(check);
    return () => { unwatchFleet(); unwatchVault(); cancel(); };
  }, [epoch, subscription]);
  useLayoutEffect(() => {
    if (stage === "visible") clear.current?.focus();
    else if (stage === "read") stop.current?.focus();
    else if (!stage && restore.current) {
      restore.current = false;
      trigger.current?.focus();
    }
  }, [stage, notice]);

  function monitor(job: Job, item: OcrChoice) {
    job.timer = window.setTimeout(async () => {
      if (!current(job)) return;
      try {
        await verifyOcr(job, item, true);
        if (current(job)) monitor(job, item);
      } catch {
        if (current(job)) reset(Date.now() >= item.expiresAtMs ? "privateOcrExpired" : "privateOcrFailed");
      }
    }, 3000);
  }

  async function choose() {
    if (active.current || disabled || capturing) return;
    const job: Job = { generation, subscription, context: crypto.randomUUID(), controller: new AbortController() };
    active.current = job;
    if (!current(job)) return reset("privateOcrExpired");
    setStage("choose");
    setNotice(undefined);
    try {
      const item = await choosePng(job);
      if (!current(job)) {
        void clearOcr(job).catch(() => {});
        return;
      }
      if (!item) return reset("privateOcrCancelled");
      job.expiry = window.setTimeout(() => {
        if (current(job)) reset("privateOcrExpired");
      }, Math.max(0, item.expiresAtMs - Date.now()));
      const confirm = await confirmAppDialog({
        title: t("orchestration.privateOcrTitleConfirm"),
        message: t("orchestration.privateOcrDetails", {
          name: item.name, width: item.width, height: item.height,
          bytes: item.bytes, digest: item.digest, version: item.version,
        }),
        danger: true, signal: job.controller.signal, confirmLabel: t("orchestration.privateOcrRun"),
      });
      if (!current(job)) return;
      if (!confirm) return reset("privateOcrCancelled");
      if (Date.now() >= item.expiresAtMs) return reset("privateOcrExpired");
      setStage("read");
      const text = await readOcr(job, item, job.controller.signal);
      if (!current(job)) return;
      if (Date.now() >= item.expiresAtMs) return reset("privateOcrExpired");
      setResult(text);
      setStage("visible");
      monitor(job, item);
    } catch {
      if (current(job)) reset("privateOcrFailed");
    }
  }

  return <><section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
    <h3 className="font-medium text-[var(--taomni-text)]">{t("orchestration.privateOcrTitle")}</h3>
    <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-ocr-scope">{t("orchestration.privateOcrScope")}</p>
    <div className="flex flex-wrap items-center gap-2">
      <Button data-testid="fleet-ocr-choose" ref={trigger} onClick={() => void choose()} disabled={disabled || loading || !!stage || capturing}>
        {t("orchestration.privateOcrChoose")}
      </Button>
      {stage === "read" && <Button ref={stop} data-testid="fleet-ocr-stop" onClick={() => reset("privateOcrCancelled")}>
        {t("orchestration.privateOcrStop")}
      </Button>}
      {stage === "visible" && <Button ref={clear} data-testid="fleet-ocr-clear" onClick={() => reset()}>
        {t("orchestration.privateOcrClear")}
      </Button>}
    </div>
    {stage === "choose" && <p role="status">{t("orchestration.privateOcrChoosing")}</p>}
    {stage === "read" && <p role="status">{t("orchestration.privateOcrWorking")}</p>}
    {notice && <p role={notice === "privateOcrFailed" ? "alert" : "status"} data-testid="fleet-ocr-notice">
      {t(`orchestration.${notice}`)}
    </p>}
    {result && <div data-testid="fleet-ocr-result" className="space-y-1 break-words">
      <p role="status">{t("orchestration.privateOcrWarn")}</p>
      {result.omitted && <p>{t("orchestration.privateOcrOmitted")}</p>}
      {result.lines.length === 0 ? <p>{t("orchestration.privateOcrEmpty")}</p> :
        <div data-testid="fleet-ocr-text" className="max-h-48 select-text overflow-y-auto whitespace-pre-wrap break-all"
          tabIndex={0} dir="auto">{result.lines.join("\n")}</div>}
    </div>}
  </section>
    <FleetRegionCapture generation={generation} epoch={epoch} disabled={disabled || !!stage} setBusy={setCapturing} />
  </>;
}
