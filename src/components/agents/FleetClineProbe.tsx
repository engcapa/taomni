import { useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  clineCapability, requestCline, type ClineObservation, type ClineOperation, type ClineReview, type ClineSignal,
} from "../../lib/orchestration/clineProbe";
import { isTauriRuntime } from "../../lib/runtime";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

interface Owner {
  generation: string;
  subscriptionId: string;
  epoch: number;
}

type Phase = "inspecting" | "review" | "opening" | "stopping";
interface Operation {
  scope: ClineOperation;
  phase: Phase;
  started: number;
  timer?: ReturnType<typeof setTimeout>;
  stopping: boolean;
}
type Notice = ClineSignal | "expired" | "unknown" | "late" | "failed";

interface Panel {
  phase?: Phase;
  review?: ClineReview;
  notice?: Notice;
  result?: ClineObservation;
}

const notices = {
  busy: "orchestration.clineBusy",
  cancelled: "orchestration.clineCancelled",
  unconfigured: "orchestration.clineUnconfigured",
  programMismatch: "orchestration.clineMismatch",
  readTimeout: "orchestration.clineTimeout",
  quarantined: "orchestration.clineQuarantined",
  discarded: "orchestration.clineDiscarded",
  cancelRequested: "orchestration.clineStopping",
  notActive: "orchestration.clineExpired",
  expired: "orchestration.clineExpired",
  unknown: "orchestration.clineUnknown",
  late: "orchestration.clineLate",
  failed: "orchestration.clineFailed",
} as const;
const stages = {
  programChanged: "orchestration.clineChanged",
  isolationFailed: "orchestration.clineIsolation",
  launchFailed: "orchestration.clineLaunchFailed",
  cancelled: "orchestration.clineCancelled",
  timedOut: "orchestration.clineTimeout",
  protocolMismatch: "orchestration.clineProtocol",
  identityMismatch: "orchestration.clineIdentity",
  sessionDenied: "orchestration.clineDenied",
  authenticationRequired: "orchestration.clineAuth",
  opened: "orchestration.clineOpened",
  exitFailed: "orchestration.clineExitFailed",
  exitUnconfirmed: "orchestration.clineQuarantined",
} as const;
const modes = {
  notRequested: "orchestration.clineNotRequested",
  notOffered: "orchestration.clineNotOffered",
  alreadyPlan: "orchestration.clineAlready",
  acknowledged: "orchestration.clineAcknowledged",
  confirmed: "orchestration.clineConfirmed",
  refused: "orchestration.clineRefused",
} as const;
const exitStates = {
  clean: "orchestration.clineClean",
  failed: "orchestration.clineNonzero",
  unconfirmed: "orchestration.clineUnconfirmed",
  notStarted: "orchestration.clineNotStarted",
} as const;
const progress = {
  inspecting: "orchestration.clineInspecting",
  review: "orchestration.clineConsent",
  opening: "orchestration.clineOpening",
  stopping: "orchestration.clineStopping",
} as const;

const eligible = (s: ReturnType<typeof fleet.getState>) => s.connected && !s.loading && s.newRunOpen
  && s.windowLabel === "main" && s.capabilities.includes("run.tools") && s.capabilities.includes(clineCapability);
const unlocked = (v: ReturnType<typeof vault.getState>) =>
  v.state === "unlocked" && !v.requiresUnlock && !v.transitionPending;

function current(owner: Owner) {
  const store = fleet.getState();
  const auth = vault.getState();
  return !document.hidden && eligible(store) && unlocked(auth) && auth.securityEpoch === owner.epoch
    && store.generation === owner.generation && store.subscriptionId === owner.subscriptionId;
}

export function FleetClineProbe({ isolated }: { isolated: boolean }) {
  const visible = fleet(eligible);
  const generation = fleet((s) => s.generation);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const epoch = vault((s) => s.securityEpoch);
  const unlockedNow = vault(unlocked);
  if (!visible || !generation || !subscriptionId || !unlockedNow) return null;
  return <Review key={JSON.stringify([generation, subscriptionId, epoch, isolated])}
    owner={{ generation, subscriptionId, epoch }} isolated={isolated} />;
}

function Review({ owner, isolated }: { owner: Owner; isolated: boolean }) {
  const t = useT();
  const [panel, setPanel] = useState<Panel>({});
  const [plan, setPlan] = useState(false);
  const active = useRef<Operation | null>(null);
  const inspectButton = useRef<HTMLButtonElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const isolationReason = useId();
  const moveFocus = useRef(false);
  const { phase, review, result, notice } = panel;
  const { generation, subscriptionId, epoch } = owner;
  const fenced = notice === "quarantined" || result?.exit === "unconfirmed";

  useLayoutEffect(() => {
    const captured = { generation, subscriptionId, epoch };
    const dispose = () => {
      const op = active.current;
      active.current = null;
      moveFocus.current = false;
      if (op) {
        clearTimeout(op.timer);
        if (!op.stopping) void requestCline(op.scope, { action: "cancel" });
      }
    };
    const invalidate = () => {
      if (current(captured)) return;
      dispose();
      setPlan(false);
      setPanel({});
    };
    const off = fleet.subscribe(invalidate);
    const unwatch = vault.subscribe(invalidate);
    // The parent closes the catalog on hide. Retire the operation here as
    // well, before a queued confirmation can reach the next visible frame.
    document.addEventListener("visibilitychange", invalidate);
    const moved = () => { moveFocus.current = false; };
    document.addEventListener("focusin", moved, true);
    window.addEventListener("blur", moved);
    return () => {
      off();
      unwatch();
      document.removeEventListener("visibilitychange", invalidate);
      document.removeEventListener("focusin", moved, true);
      window.removeEventListener("blur", moved);
      dispose();
    };
  }, [generation, subscriptionId, epoch]);

  useLayoutEffect(() => {
    if (!moveFocus.current || (phase && phase !== "review")) return;
    moveFocus.current = false;
    // Pressing Enter repeatedly must not choose the affirmative action.
    (phase === "review" ? cancelButton : inspectButton).current?.focus();
  }, [phase]);

  function live(op: Operation) {
    return active.current === op && current(owner);
  }

  function finish(op: Operation, next: Panel) {
    if (!live(op)) return;
    clearTimeout(op.timer);
    active.current = null;
    setPlan(false);
    setPanel(next);
  }

  function guard(op: Operation, ms: number, message: Notice) {
    clearTimeout(op.timer);
    op.timer = setTimeout(() => {
      if (!live(op)) return;
      if (!op.stopping) void requestCline(op.scope, { action: "cancel" });
      finish(op, { notice: message });
    }, Math.max(0, ms));
  }

  async function inspect() {
    if (!current(owner) || active.current || fenced) return;
    const op: Operation = {
      scope: { generation, subscriptionId, operationId: crypto.randomUUID() },
      phase: "inspecting", started: performance.now(), stopping: false,
    };
    moveFocus.current = document.activeElement === inspectButton.current;
    active.current = op;
    setPanel({ phase: op.phase });
    guard(op, 75_000, "failed");
    const response = await requestCline(op.scope, { action: "review" });
    if (!live(op)) {
      if (response?.status === "review") void requestCline(op.scope, { action: "cancel" });
      return;
    }
    if (response?.status !== "review") {
      if (!response) void requestCline(op.scope, { action: "cancel" });
      finish(op, { notice: response && response.status !== "completed" ? response.status : "failed" });
      return;
    }
    if (op.stopping) {
      // Cancellation may have reached the Core before the initial request.
      const removed = await requestCline(op.scope, { action: "cancel" });
      finish(op, { notice: removed?.status === "discarded" ? "discarded" : "failed" });
      return;
    }
    op.phase = "review";
    const remaining = response.review.validForMs - (performance.now() - op.started);
    guard(op, remaining, "expired");
    setPanel({ phase: op.phase, review: response.review });
  }

  async function open() {
    const op = active.current;
    if (!isolated || !op || !live(op) || op.phase !== "review" || !review || op.stopping) return;
    if (performance.now() - op.started >= review.validForMs) {
      void requestCline(op.scope, { action: "cancel" });
      finish(op, { notice: "expired" });
      return;
    }
    moveFocus.current = true;
    op.phase = "opening";
    setPanel({ phase: op.phase, review });
    guard(op, 100_000, "unknown");
    const response = await requestCline(op.scope, {
      action: "open", reviewId: review.reviewId, programRef: review.programRef, approved: true, checkPlan: plan,
    });
    if (!live(op)) return;
    if (response?.status !== "completed") {
      void requestCline(op.scope, { action: "cancel" });
      finish(op, { notice: "unknown" });
      return;
    }
    const result = response.observation;
    if (op.stopping && result.stage !== "cancelled" && result.exit !== "unconfirmed") {
      finish(op, { notice: "late", result: { ...result, loadSession: null, planMode: null } });
      return;
    }
    finish(op, { result });
  }

  async function cancel() {
    const op = active.current;
    if (!op || !live(op) || op.stopping) return;
    op.stopping = true;
    const wasReady = op.phase === "review";
    op.phase = "stopping";
    moveFocus.current = document.activeElement === cancelButton.current;
    setPanel({ phase: op.phase });
    if (wasReady) guard(op, 10_000, "failed");
    const response = await requestCline(op.scope, { action: "cancel" });
    // During execution, only the original request can confirm the exit.
    if (!live(op) || !wasReady) return;
    const status = response?.status;
    finish(op, { notice: status === "discarded" || status === "notActive" || status === "quarantined" ? status : "failed" });
  }

  return <section data-testid="fleet-cline-probe" aria-label={t("orchestration.clineTitle")}
    className="space-y-2 break-words rounded border border-[var(--taomni-card-border)] p-2"
    onKeyDownCapture={(event) => {
      if ((event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || event.repeat)
        && (event.key === "Enter" || event.key === " ")) {
        event.preventDefault();
        event.stopPropagation();
      }
    }}>
    <h4 className="font-medium">{t("orchestration.clineTitle")}</h4>
    {!isTauriRuntime() && <p data-testid="fleet-cline-example">{t("orchestration.clineExample")}</p>}
    <p data-testid="fleet-cline-policy">{t("orchestration.clinePolicy")}</p>
    {!isolated && <p id={isolationReason} role="alert">
      {t("orchestration.clineIsolation")} {t("orchestration.clineInspectOnly")}
    </p>}
    <Button ref={inspectButton} data-testid="fleet-cline-check" onClick={() => void inspect()}
      aria-describedby={isolated ? undefined : isolationReason}
      busy={phase === "inspecting"} disabled={!!phase || fenced}>
      {t("orchestration.clineCheck")}
    </Button>
    {review && <div data-testid="fleet-cline-review" className="space-y-1">
      <p>{t("orchestration.clineImage", {
        name: review.package, version: review.version, peer: review.agentName, bytes: String(review.bytes),
      })}</p>
      <p className="break-all" data-testid="fleet-cline-digest">{t("orchestration.clineDigest", { digest: review.sha256 })}</p>
      <label className="flex min-h-6 items-center gap-2">
        <input className="taomni-checkbox" type="checkbox" disabled={!isolated || phase !== "review"} checked={plan} data-testid="fleet-cline-plan"
          aria-describedby={isolated ? undefined : isolationReason}
          onChange={(event) => setPlan(event.target.checked)} />
        {t("orchestration.clineTryPlan")}
      </label>
    </div>}
    {(phase || notice || result) && <p data-testid="fleet-cline-status" role="status">
      {phase ? t(progress[phase]) : notice ? t(notices[notice]) : result ? t(stages[result.stage]) : null}
    </p>}
    {phase && <div className="flex flex-wrap items-center gap-2">
      <Button ref={cancelButton} data-testid="fleet-cline-cancel" onClick={() => void cancel()}
        busy={phase === "stopping"}>
        {t(phase === "review" ? "orchestration.clineDiscard" : "orchestration.clineCancel")}
      </Button>
      {review && <Button data-testid="fleet-cline-open" disabled={!isolated} busy={phase === "opening"}
        aria-describedby={isolated ? undefined : isolationReason}
        onClick={() => void open()}>
        {t(plan ? "orchestration.clineAllowPlan" : "orchestration.clineAllow")}
      </Button>}
    </div>}
    {result && <div className="space-y-1">
      {result.planMode && <p data-testid="fleet-cline-mode">{t(modes[result.planMode])}</p>}
      {result.loadSession !== null && <p data-testid="fleet-cline-load">
        {t(result.loadSession ? "orchestration.clineLoad" : "orchestration.clineResident")}
      </p>}
      <p data-testid="fleet-cline-exit">{t(exitStates[result.exit])}</p>
    </div>}
  </section>;
}
