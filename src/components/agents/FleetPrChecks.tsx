import { type KeyboardEvent, type RefObject, useId, useLayoutEffect, useRef, useState } from "react";
import { FleetPrPage } from "./FleetPrPage";
import { FleetPrRefresh } from "./FleetPrRefresh";
import { useT } from "../../lib/i18n";
import { readPrChecks, validPr, type PrPage, type PrTarget } from "../../lib/orchestration/prChecks";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

type Reader = RefObject<HTMLButtonElement | null>;
type Props = Omit<PrTarget, "prNumber"> & { number: string; epoch: number; revision: string; readButton: Reader };
type Result = { failure: "expired" | "unavailable" } | { page: PrPage };

export function usePrInputs(repoId: string, number: string) {
  const t = useT();
  const uid = useId();
  const readButton = useRef<HTMLButtonElement>(null);
  const invalidRepo = !!repoId && !validPr(repoId, "1");
  const invalidNumber = !!number && !validPr("a/b", number);
  function read(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229 || event.repeat
      || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey || !readButton.current
      || readButton.current.disabled) return;
    event.preventDefault();
    event.stopPropagation();
    readButton.current.click();
  }
  const shared = { className: "taomni-input w-full", spellCheck: false, autoComplete: "off", onKeyDown: read };
  return {
    readButton,
    repository: { ...shared, "aria-invalid": invalidRepo, "aria-describedby": invalidRepo ? uid + "-repo" : undefined },
    number: { ...shared, "aria-invalid": invalidNumber, "aria-describedby": invalidNumber ? uid + "-pr" : undefined },
    repoHint: invalidRepo && <p id={uid + "-repo"} className="text-[var(--taomni-danger-text)]" role="alert" data-testid="fleet-pr-repository-error">
      {t("orchestration.checksRepoError")}
    </p>,
    numberHint: invalidNumber && <p id={uid + "-pr"} className="text-[var(--taomni-danger-text)]" role="alert" data-testid="fleet-pr-number-error">
      {t("orchestration.checksNumberError")}
    </p>,
  };
}

function current(target: PrTarget, epoch: number, revision: string) {
  const vault = useVaultStore.getState();
  const state = useOrchestrationStore.getState();
  return !vault.requiresUnlock && !vault.transitionPending && vault.state !== "locked" && vault.securityEpoch === epoch
    && state.connected && state.windowLabel === "main" && state.generation === target.generation
    && state.capabilities.includes("pr.checks")
    && state.runs.some((run) => run.id === target.runId && (run.state === "active" || run.state === "settled"))
    && state.tasks.some((task) => task.id === target.taskId && task.runId === target.runId && !task.parentTaskId
      && task.revision === revision);
}

// The owner keys this view by the complete selection, including the
// raw number. Editing a field unmounts the previous request immediately.
export function FleetPrChecks({ epoch, revision, number, readButton, ...scope }: Props) {
  const t = useT();
  const canRefresh = useOrchestrationStore((s) => s.capabilities.includes("pr.refresh"));
  const jobs = useOrchestrationStore((s) => s.capabilities.includes("pr.actionsTail"));
  const feedback = useOrchestrationStore((s) => s.capabilities.includes("pr.feedback"));
  const [manual, setManual] = useState(false);
  const target: PrTarget = { ...scope, prNumber: Number(number) };
  const [value, setValue] = useState<Result>();
  const [busy, setBusy] = useState(false);
  const serial = useRef(0);
  const pending = useRef(false);
  const nextButton = useRef<HTMLButtonElement>(null);
  const focus = useRef<"read" | "next" | null>(null);
  const page = value && "page" in value ? value.page : undefined;
  const report = page?.report;
  const allowed = validPr(scope.repoId, number);
  useLayoutEffect(() => { setManual(false); }, [canRefresh, feedback, jobs]);

  useLayoutEffect(() => () => { ++serial.current; }, []);
  useLayoutEffect(() => {
    if (busy || !focus.current) return;
    const button = focus.current === "next" && nextButton.current ? nextButton.current : readButton.current;
    focus.current = null;
    if (document.activeElement === document.body || !document.activeElement) button?.focus();
  }, [busy, value]);

  function withdraw(expired = false) {
    ++serial.current;
    pending.current = false;
    setBusy(false);
    focus.current = "read";
    setValue(expired ? { failure: "expired" } : undefined);
    if (!expired) readButton.current?.focus();
  }

  useLayoutEffect(() => {
    if (!report) return;
    const remaining = report.expiresAtMs - Date.now();
    if (remaining <= 0) { withdraw(true); return; }
    const timer = window.setTimeout(() => withdraw(true), remaining);
    return () => window.clearTimeout(timer);
  }, [report]);

  async function read(previous?: PrPage) {
    if (manual || !allowed || pending.current || !current(target, epoch, revision)) return;
    const request = ++serial.current;
    pending.current = true;
    setBusy(true);
    setValue(undefined);
    try {
      const result = await readPrChecks(target, previous);
      if (serial.current === request && current(target, epoch, revision)) {
        focus.current = previous ? "next" : "read";
        setValue({ page: result });
      }
    } catch {
      if (serial.current === request && current(target, epoch, revision)) {
        focus.current = "read";
        setValue({ failure: "unavailable" });
      }
    } finally {
      if (serial.current === request) {
        pending.current = false;
        setBusy(false);
      }
    }
  }

  return <section className="space-y-2" aria-label={t("orchestration.checksRead")} data-testid="fleet-pr-checks">
    <p>{t("orchestration.checksHelp")}</p>
    <div className="flex flex-wrap gap-2">
      <Button ref={readButton} busy={busy} disabled={manual || !allowed} data-testid="fleet-pr-read"
        onClick={() => void read()}>{t("orchestration.checksRead")}</Button>
      {(value || busy) && <Button data-testid="fleet-pr-clear" onClick={() => withdraw()}>
        {t(busy ? "orchestration.checksStop" : "orchestration.checksClear")}
      </Button>}
    </div>
    {value && "failure" in value && <p role="alert" data-testid="fleet-pr-error">
      {t(value.failure === "expired" ? "orchestration.checksExpired" : "orchestration.checksUnavailable")}
    </p>}
    {page && <FleetPrPage page={page} nextButton={nextButton} onNext={() => void read(page)} />}
    {canRefresh && <FleetPrRefresh key={JSON.stringify([feedback, jobs])} target={target} enabled={allowed && !busy} live={() => current(target, epoch, revision)}
      onActive={(active) => {
        if (active) setValue(undefined);
        setManual(active);
      }} />}
  </section>;
}
