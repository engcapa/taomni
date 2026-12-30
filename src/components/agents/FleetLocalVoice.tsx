import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  chooseWave, clearVoice, transcribeWave, verifyVoice, type VoiceOwner, type VoiceChoice,
} from "../../lib/orchestration/localVoice";
import { useAiStore as ai } from "../../stores/aiStore";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { usePrivateRegistry } from "./usePrivateRegistry";

interface Props { generation: string; disabled: boolean }
type Stage = "choose" | "review" | "running" | "visible";
interface Job extends VoiceOwner {
  controller: AbortController;
  expires?: number;
  timer?: number;
  checking?: Promise<void>;
  item?: VoiceChoice;
  stage: Stage;
}
const messages = {
  expired: "orchestration.localVoiceExpired",
  stopped: "orchestration.localVoiceStopped",
  failed: "orchestration.localVoiceFailed",
} as const;
type Notice = keyof typeof messages;

export function FleetLocalVoice(props: Props) {
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const blocked = ai((s) => s.config?.fully_disabled === true);
  const mode = ai((s) => s.config?.asr?.mode);
  const model = ai((s) => s.config?.asr?.active);
  const language = ai((s) => s.config?.asr?.language);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const allowed = fleet((s) => s.generation === props.generation && !s.loading && s.connected
    && s.windowLabel === "main" && s.capabilities.includes("voice.ownerTranscribe"));
  const [revision, invalidate] = useState(0);
  const tracking = usePrivateRegistry("ai-voice-local", unlocked, () => invalidate((v) => v + 1));
  if (!tracking || blocked || !unlocked || !allowed || !subscriptionId) return null;
  return <PrivateVoice key={[epoch, revision, subscriptionId, mode, model, language].join("/")}
    {...props} epoch={epoch} subscriptionId={subscriptionId} />;
}

function PrivateVoice({ generation, disabled, epoch, subscriptionId }: Props & { epoch: number; subscriptionId: string }) {
  const t = useT();
  const [stage, setStage] = useState<Stage>();
  const [result, setResult] = useState("");
  const [notice, setNotice] = useState<Notice>();
  const active = useRef<Job | undefined>(undefined);
  const open = useRef<HTMLButtonElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const clear = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);

  function live(job: Job) {
    const v = vault.getState();
    const s = fleet.getState();
    return active.current === job && !job.controller.signal.aborted
      && v.state === "unlocked" && !v.transitionPending && !v.requiresUnlock && v.securityEpoch === epoch
      && s.windowLabel === "main" && !s.loading && s.connected && s.generation === generation
      && s.subscriptionId === subscriptionId && s.capabilities.includes("voice.ownerTranscribe")
      && !ai.getState().config?.fully_disabled;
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
    restore.current = !reason || reason === "stopped" || document.activeElement === stop.current
      || document.activeElement === clear.current;
    cancel();
    setStage(undefined);
    setResult("");
    setNotice(reason);
  }

  useLayoutEffect(() => cancel, []);
  useLayoutEffect(() => {
    if (stage === "visible") clear.current?.focus();
    else if (stage === "running") stop.current?.focus();
    else if (!stage && restore.current) {
      restore.current = false;
      open.current?.focus();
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

  async function choose() {
    if (active.current || disabled) return;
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
        {(stage === "running" || stage === "choose") && (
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
      {(stage === "choose" || stage === "running") && (
        <p role="status" data-testid="fleet-voice-progress">
          {t(stage === "choose" ? "orchestration.localVoiceChoosing" : "orchestration.localVoiceWorking")}
        </p>
      )}
      {notice && <p role={notice === "failed" ? "alert" : "status"} data-testid="fleet-voice-notice">{t(messages[notice])}</p>}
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
