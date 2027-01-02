import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  chooseWave, clearVoice, transcribeWave, verifyVoice, inspectVoiceModel,
  type VoiceOwner, type VoiceChoice, type VoiceModelReport,
} from "../../lib/orchestration/localVoice";
import { useAiStore as ai } from "../../stores/aiStore";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { usePrivateRegistry } from "./usePrivateRegistry";

interface Props { generation: string; disabled: boolean }
type Stage = "model" | "checked" | "choose" | "review" | "running" | "visible";
interface Job extends VoiceOwner {
  controller: AbortController;
  expires?: number;
  timer?: number;
  checking?: Promise<void>;
  item?: VoiceChoice;
  stage: Stage;
}
const messages = {
  changed: "orchestration.localVoiceChanged",
  expired: "orchestration.localVoiceExpired",
  stopped: "orchestration.localVoiceStopped",
  modelFailed: "orchestration.localModelFailed",
  failed: "orchestration.localVoiceFailed",
} as const;
type Notice = keyof typeof messages;

function selection(state: ReturnType<typeof ai.getState>) {
  const asr = state.config?.asr;
  return JSON.stringify([asr?.mode, asr?.active, asr?.language]);
}

export function FleetLocalVoice(props: Props) {
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const blocked = ai((s) => s.config?.fully_disabled === true);
  const engine = ai(selection);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const allowed = fleet((s) => s.generation === props.generation && !s.loading && s.connected
    && s.windowLabel === "main" && s.capabilities.includes("voice.ownerTranscribe"));
  const [revision, invalidate] = useState(0);
  const tracking = usePrivateRegistry("ai-voice-local", unlocked, () => invalidate((v) => v + 1));
  if (!tracking || blocked || !unlocked || !allowed || !subscriptionId) return null;
  return <PrivateVoice key={JSON.stringify([props.generation, epoch, revision, subscriptionId, engine])}
    {...props} epoch={epoch} subscriptionId={subscriptionId} engine={engine} />;
}

function PrivateVoice({ generation, disabled, epoch, subscriptionId, engine }: Props & {
  epoch: number; subscriptionId: string; engine: string;
}) {
  const t = useT();
  const [stage, setStage] = useState<Stage>();
  const [result, setResult] = useState("");
  const [report, setReport] = useState<VoiceModelReport>();
  const check = useRef<HTMLButtonElement>(null);
  const backToCheck = useRef(false);
  const [notice, setNotice] = useState<Notice>();
  const active = useRef<Job | undefined>(undefined);
  const open = useRef<HTMLButtonElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const clear = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);

  function current() {
    const v = vault.getState();
    const s = fleet.getState();
    const a = ai.getState();
    return v.state === "unlocked" && !v.transitionPending && !v.requiresUnlock && v.securityEpoch === epoch
      && s.windowLabel === "main" && s.settingsOpen && !s.loading && s.connected && s.generation === generation
      && s.subscriptionId === subscriptionId && s.capabilities.includes("voice.ownerTranscribe")
      && !a.config?.fully_disabled && selection(a) === engine;
  }

  function live(job: Job) {
    return active.current === job && !job.controller.signal.aborted && current();
  }

  function cancel() {
    const job = active.current;
    active.current = undefined;
    if (!job) return;
    window.clearTimeout(job.expires);
    window.clearTimeout(job.timer);
    job.controller.abort();
    void clearVoice(job, job.item?.review).catch(() => undefined);
  }

  function reset(reason?: Notice) {
    restore.current = (!reason && !backToCheck.current) || reason === "stopped" || document.activeElement === stop.current
      || document.activeElement === clear.current;
    cancel();
    setStage(undefined);
    setResult("");
    setReport(undefined);
    setNotice(reason);
  }

  useLayoutEffect(() => {
    // Abort before a pending decoder can advance to reveal. A loss followed
    // by restoration in one React render still ends the original decision.
    const checkOwner = () => {
      if (active.current && !current()) reset("changed");
    };
    const offFleet = fleet.subscribe(checkOwner);
    const offVault = vault.subscribe(checkOwner);
    const offAi = ai.subscribe(checkOwner);
    return () => { offFleet(); offVault(); offAi(); cancel(); };
  }, [generation, epoch, subscriptionId, engine]);
  useLayoutEffect(() => {
    if (stage === "visible" || stage === "checked") clear.current?.focus();
    else if (stage === "running" || stage === "model") stop.current?.focus();
    else if (!stage && restore.current) {
      restore.current = false;
      (backToCheck.current ? check : open).current?.focus();
      backToCheck.current = false;
    }
  }, [stage, notice]);

  function monitor(job: Job, item: VoiceChoice, viewing: boolean) {
    const expected = viewing ? "visible" : "review";
    job.timer = window.setTimeout(async () => {
      if (!live(job) || job.stage !== expected) return;
      try {
        job.checking = verifyVoice(job, item, viewing);
        await job.checking;
        if (live(job) && job.stage === expected) monitor(job, item, viewing);
      } catch {
        if (live(job) && job.stage === expected) reset(Date.now() >= item.expiresAtMs ? "expired" : "failed");
      } finally {
        job.checking = undefined;
      }
    }, 1000);
  }

  async function inspect() {
    if (active.current || disabled || !current()) return;
    backToCheck.current = true;
    const job: Job = { generation, subscriptionId, context: crypto.randomUUID(), controller: new AbortController(), stage: "model" };
    active.current = job;
    setNotice(undefined);
    setStage("model");
    job.expires = window.setTimeout(() => { if (live(job)) reset("modelFailed"); }, 120000);
    try {
      const value = await inspectVoiceModel(job);
      if (!live(job)) return;
      const settings = ai.getState().config?.asr;
      if (settings && (settings.mode !== "local" || settings.active !== value.model || settings.language !== value.language)) {
        return reset("modelFailed");
      }
      const remaining = value.checkedAtMs + 30000 - Date.now();
      if (remaining <= 0) return reset("modelFailed");
      window.clearTimeout(job.expires);
      job.expires = window.setTimeout(() => { if (live(job)) reset(); }, remaining);
      job.stage = "checked";
      setReport(value);
      setStage("checked");
    } catch {
      if (live(job)) reset("modelFailed");
    }
  }

  async function choose() {
    if (active.current || disabled || !current()) return;
    backToCheck.current = false;
    const job: Job = { generation, subscriptionId, context: crypto.randomUUID(), controller: new AbortController(), stage: "choose" };
    active.current = job;
    setNotice(undefined);
    setStage(job.stage);
    job.expires = window.setTimeout(() => { if (live(job)) reset("expired"); }, 120000);
    try {
      const item = await chooseWave(job);
      if (!live(job)) {
        void clearVoice(job, item?.review).catch(() => undefined);
        return;
      }
      if (!item) return reset("stopped");
      job.item = item;
      job.stage = "review";
      setStage(job.stage);
      window.clearTimeout(job.expires);
      job.expires = window.setTimeout(() => { if (live(job)) reset("expired"); }, Math.max(0, item.expiresAtMs - Date.now()));
      monitor(job, item, false);
      const confirmed = await confirmAppDialog({
        title: t("orchestration.localVoiceConfirm"),
        message: t("orchestration.localVoiceDetails", {
          name: item.name, bytes: item.bytes, seconds: (item.samples / 16000).toFixed(3), samples: item.samples,
          digest: item.digest, version: item.moduleVersion, model: item.model, language: item.language,
        }),
        danger: true, signal: job.controller.signal, confirmLabel: t("orchestration.localVoiceRun"),
      });
      if (!live(job)) return;
      if (!confirmed) return reset("stopped");
      if (Date.now() >= item.expiresAtMs) return reset("expired");
      window.clearTimeout(job.timer);
      // Finish any already-issued review poll before the original host
      // enters its blocking model preparation call.
      if (job.checking) await job.checking;
      if (!live(job)) return;
      window.clearTimeout(job.timer);
      job.stage = "running";
      setStage(job.stage);
      const text = await transcribeWave(job, item, job.controller.signal);
      if (!live(job)) return;
      if (Date.now() >= item.expiresAtMs) return reset("expired");
      job.stage = "visible";
      setResult(text);
      setStage(job.stage);
      monitor(job, item, true);
    } catch {
      if (live(job)) reset(job.item && Date.now() >= job.item.expiresAtMs ? "expired" : "failed");
    }
  }

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
      <h3 className="font-medium text-[var(--taomni-text)]">{t("orchestration.localVoiceTitle")}</h3>
      <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-voice-scope">{t("orchestration.localVoiceScope")}</p>
      <div className="flex flex-wrap items-center gap-2">
        <Button data-testid="fleet-voice-choose" ref={open} disabled={disabled || !!stage} onClick={() => void choose()}>
          {t("orchestration.localVoiceChoose")}
        </Button>
        <Button data-testid="fleet-voice-inspect" ref={check} disabled={disabled || !!stage} onClick={() => void inspect()}>
          {t("orchestration.localModelInspect")}
        </Button>
        {stage === "checked" && (
          <Button data-testid="fleet-voice-dismiss" ref={clear} onClick={() => reset()}>
            {t("orchestration.localModelClose")}
          </Button>
        )}
        {(stage === "running" || stage === "choose" || stage === "model") && (
          <Button data-testid="fleet-voice-stop" ref={stop} onClick={() => reset("stopped")}>
            {t("orchestration.localVoiceStop")}
          </Button>
        )}
        {stage === "visible" && (
          <Button data-testid="fleet-voice-clear" ref={clear} onClick={() => reset()}>
            {t("orchestration.localVoiceClear")}
          </Button>
        )}
      </div>
      {stage === "model" && <p role="status" data-testid="fleet-voice-inspecting">{t("orchestration.localModelChecking")}</p>}
      {stage === "checked" && report && <div data-testid="fleet-voice-model" className="select-text space-y-1 break-words">
        <p data-testid="fleet-voice-outcome" role={report.status === "verified" ? "status" : "alert"}>
          {t(report.status === "verified" ? "orchestration.localModelVerified"
            : report.status === "mismatch" ? "orchestration.localModelMismatch" : "orchestration.localModelAccess")}
        </p>
        <p>{t("orchestration.localModelInfo", { model: report.model, language: report.language,
          version: report.moduleVersion, bytes: report.expectedBytes, time: new Date(report.checkedAtMs).toISOString() })}</p>
        <p className="font-mono break-all" data-testid="fleet-voice-expected">{t("orchestration.localModelDigest")} {report.expectedSha256}</p>
      </div>}
      {(stage === "choose" || stage === "running") && (
        <p role="status" data-testid="fleet-voice-progress">
          {t(stage === "choose" ? "orchestration.localVoiceChoosing" : "orchestration.localVoiceWorking")}
        </p>
      )}
      {notice && <p role={notice === "failed" || notice === "modelFailed" ? "alert" : "status"} data-testid="fleet-voice-notice">{t(messages[notice])}</p>}
      {result && stage === "visible" && (
        <div data-testid="fleet-voice-result" className="space-y-1 break-words">
          <p role="status">{t("orchestration.localVoiceWarn")}</p>
          <div id="fleet-voice-text" data-testid="fleet-voice-text" className="max-h-48 select-text overflow-y-auto whitespace-pre-wrap break-all"
            tabIndex={0} dir="auto">{result}</div>
        </div>
      )}
    </section>
  );
}
