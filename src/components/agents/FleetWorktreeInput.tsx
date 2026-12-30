import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  dismissInput, inputDecision, inputTarget, inspectInput, listInputs, sameInput,
  generateInput, inspectScript, type GenerationFailure, type ScriptReview,
  type InputCatalog, type InputReview, type InputTarget,
} from "../../lib/orchestration/worktreeInput";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

interface Session {
  owner: InputTarget;
  catalog?: InputCatalog;
  choice: string;
  read: boolean;
  review?: InputReview;
  confirmed?: boolean;
  disclosed?: boolean;
  generating?: boolean;
  script?: ScriptReview;
  offline?: boolean;
  execute?: boolean;
  error?: "changed" | "expired" | "failed" | "timedOut";
  generationError?: GenerationFailure;
}

function release(review: InputReview | ScriptReview | undefined) {
  if (review) void dismissInput(review.target, review.review).catch(() => {});
}

export function useWorktreeInput(task: string | undefined, editable: boolean, busy: boolean) {
  const t = useT();
  const epoch = vault((s) => s.securityEpoch);
  const locked = vault((s) => s.requiresUnlock || s.transitionPending || s.state !== "unlocked");
  const uncertain = fleet((s) => s.error === "orch.error.inputReceiptMissing");
  const key = fleet((s) => !editable && !locked && task
    ? JSON.stringify(inputTarget(s, vault.getState(), task)) : undefined);
  const owner = key ? inputTarget(fleet.getState(), vault.getState(), task!) : undefined;
  const [selection, setSelection] = useState<Session>();
  const [loading, setLoading] = useState<"list" | "read" | "run">();
  const version = useRef(0);
  const pending = useRef(false);
  const ticket = useRef<InputReview | ScriptReview | undefined>(undefined);
  const controller = useRef<AbortController | null>(null);
  const generate = useRef<HTMLButtonElement>(null);
  const sent = useRef(false);
  const panel = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLButtonElement>(null);
  const choose = useRef<HTMLDivElement>(null);
  const preview = useRef<HTMLPreElement>(null);
  const remove = useRef<HTMLButtonElement>(null);
  const restore = useRef<"sample" | "generator" | undefined>(undefined);
  const current = selection && sameInput(selection.owner, owner) ? selection : undefined;
  const review = current?.review;
  const script = current?.script;
  const viewed = review ?? script;
  const expired = useDeadline(viewed?.expiresAtMs);
  const decision = review && !expired && inputDecision(review, !!current?.confirmed, !!current?.disclosed);

  function clear() {
    version.current++;
    pending.current = false;
    controller.current?.abort();
    controller.current = null;
    if (!sent.current) release(ticket.current);
    ticket.current = undefined;
    sent.current = false;
  }

  useLayoutEffect(() => {
    setSelection(undefined);
    setLoading(undefined);
    return clear;
  }, [epoch, task, key]);

  useLayoutEffect(() => {
    if (!viewed || !expired || sent.current) return;
    clear();
    setLoading(undefined);
    setSelection({ owner: viewed.target, error: "expired", generating: !!current?.generating, choice: "", read: false });
  }, [viewed, expired]);

  // A lost reply cannot authorize a retry. Drop the original ticket and
  // separately dismiss any output review that arrives after this deadline.
  useLayoutEffect(() => {
    if (!loading || !current) return;
    const request = version.current;
    const timer = window.setTimeout(() => {
      if (!pending.current || request !== version.current) return;
      clear();
      setLoading(undefined);
      const initial = { owner: current.owner, choice: "", read: false, generating: current.generating };
      setSelection(loading === "run" ? { ...initial, generationError: "unconfirmed" } : { ...initial, error: "timedOut" });
    }, loading === "run" ? 35000 : 15000);
    return () => window.clearTimeout(timer);
  }, [loading, current]);

  useLayoutEffect(() => {
    if (loading || busy) return;
    if (!restore.current && document.activeElement !== document.body && !panel.current?.contains(document.activeElement)) return;
    if (viewed) preview.current?.focus({ preventScroll: true });
    else if (current?.generationError || current?.error || current?.catalog?.files.length === 0) remove.current?.focus();
    else if (current?.catalog) choose.current?.querySelector<HTMLElement>('select,[role="combobox"]')?.focus();
    else if (restore.current) {
      (restore.current === "generator" ? generate : list).current?.focus();
      restore.current = undefined;
    }
  }, [loading, busy, viewed, current?.catalog, current?.error, current?.generationError]);

  function discard() {
    if (busy || sent.current) return;
    clear();
    if (loading === "run" && owner) {
      setLoading(undefined);
      setSelection({ owner, generating: true, choice: "", read: false, generationError: "unconfirmed" });
      return;
    }
    restore.current = current?.generating ? "generator" : "sample";
    setLoading(undefined);
    setSelection(undefined);
  }

  async function load(step: "list" | "read", generating = !!current?.generating) {
    if (busy || !owner || pending.current || sent.current || !task || viewed || (generating && !owner.setup)) return;
    const latest = () => inputTarget(fleet.getState(), vault.getState(), task);
    if (!sameInput(owner, latest())) return;
    if (step === "read" && (!current?.catalog || current.choice === "" || !current.read)) return;
    pending.current = true;
    const request = ++version.current;
    const live = () => request === version.current && sameInput(owner, latest());
    const initial = { owner, choice: "", read: false, generating };
    setLoading(step);
    setSelection(initial);
    try {
      if (step === "list") {
        const catalog = await listInputs(owner, generating);
        if (live()) setSelection({ ...initial, catalog });
      } else if (current?.catalog) {
        const data = await (generating ? inspectScript : inspectInput)(owner, current.catalog, Number(current.choice));
        if (!live()) {
          release(data);
          return;
        }
        ticket.current = data;
        setSelection({ ...initial, catalog: data.catalog, ...(data.status === "script" ? { script: data } : { review: data }) });
      }
    } catch {
      if (live()) setSelection({ ...initial, error: "changed" });
    } finally {
      if (request === version.current) {
        pending.current = false;
        setLoading(undefined);
      }
    }
  }

  async function runSetup() {
    if (!current || !owner?.setup || !task || !script || expired || !current.execute || !current.offline
      || controller.current || ticket.current !== script || busy || pending.current || sent.current) return;
    const request = ++version.current;
    const live = () => request === version.current && sameInput(owner, inputTarget(fleet.getState(), vault.getState(), task));
    if (!live()) return;
    const dialog = new AbortController();
    controller.current = dialog;
    const stop = () => {
      if (document.hidden && !pending.current) dialog.abort();
    };
    document.addEventListener("visibilitychange", stop, { signal: dialog.signal });
    try {
      const allowed = await confirmAppDialog({
        signal: dialog.signal, title: t("orchestration.setupTitle"), danger: true,
        message: t("orchestration.setupDialog", { file: script.step.reviewedOutput.file, task,
          command: [script.step.program, ...script.step.args].join(" "), commit: script.catalog.commit,
          folder: script.step.relativeCwd, sha: script.sha256 }),
        confirmLabel: t("orchestration.setupGenerate"),
      });
      if (!allowed || dialog.signal.aborted || document.hidden || !live() || ticket.current !== script) return;
      if (script.expiresAtMs <= Date.now()) return;
      pending.current = true;
      setLoading("run");
      const initial = { owner, generating: true, choice: "", read: false };
      setSelection(initial);
      try {
        const output = await generateInput(owner, script, true, true);
        if (!live()) {
          if (typeof output !== "string") release(output);
          return;
        }
        if (typeof output === "string") {
          ticket.current = undefined;
          setSelection({ ...initial, generationError: output });
        } else {
          ticket.current = output;
          setSelection({ ...initial, catalog: output.catalog, review: output });
        }
      } catch {
        if (live()) {
          release(ticket.current);
          ticket.current = undefined;
          setSelection({ ...initial, generationError: "unconfirmed" });
        }
      }
    } finally {
      document.removeEventListener("visibilitychange", stop);
      if (controller.current === dialog) controller.current = null;
      if (request === version.current) {
        pending.current = false;
        setLoading(undefined);
      }
    }
  }

  // A successful approval refreshes subscriptions. Leave consumed previews
  // with Core for the first attempt. A failed response is never retried.
  function submit() {
    if (!decision || !task || ticket.current !== review || sent.current || pending.current
      || !sameInput(decision.target, inputTarget(fleet.getState(), vault.getState(), task))
      || decision.expiresAtMs <= Date.now()) return;
    sent.current = true;
    return decision;
  }

  function resolved(ok: boolean) {
    if (!sent.current || !review || ticket.current !== review) return;
    sent.current = ok;
    clear();
    setSelection(ok ? undefined : { owner: review.target, error: "failed", generating: !!review.generated, choice: "", read: false });
  }

  const choices = [{ label: t(current?.generating ? "orchestration.setupChoose" : "orchestration.inputChoose"), value: "" },
    ...(current?.catalog?.files ?? []).map((label, i) => ({ label, value: String(i) }))];
  function change(choice: string) {
    if (current && !busy && !sent.current) setSelection({ ...current, choice, read: false });
  }

  const fileLabel = t(current?.generating ? "orchestration.setupFile" : "orchestration.inputFile");
  const failureLabels = {
    unavailable: "orchestration.setupUnavailable", unconfirmed: "orchestration.setupUnknown",
    rejected: "orchestration.setupRejected", failed: "orchestration.setupFailed",
  } as const;
  const control = owner && <div ref={panel} data-testid="fleet-input" className="space-y-2 break-words">
    <p>{t("orchestration.inputScope")}</p>
    {!current && <Button ref={list} data-testid="fleet-input-list" disabled={busy}
      onClick={() => void load("list")}>{t("orchestration.inputList")}</Button>}
    {!current && owner.setup && <Button ref={generate} data-testid="fleet-setup-list" disabled={busy}
      onClick={() => void load("list", true)}>{t("orchestration.setupList")}</Button>}
    {current && <>
      {current.generating && <p data-testid="fleet-setup-scope">{t("orchestration.setupScope")}</p>}
      {current.generationError && <p role="alert" data-testid="fleet-setup-error">
        {t(failureLabels[current.generationError])}
      </p>}
      {loading && <p role="status" data-testid="fleet-input-pending">
        {t(loading === "run" ? "orchestration.setupRunning" : loading === "list" ? "orchestration.inputListing" : "orchestration.inputReading")}
      </p>}
      {current.error && <p role="alert" data-testid="fleet-input-error">
        {t(current.error === "timedOut" ? "orchestration.inputTimeout"
          : current.error === "expired" ? "orchestration.inputExpired" : current.error === "failed"
          ? "orchestration.inputFailed" : current.generating ? "orchestration.setupChanged" : "orchestration.inputChanged")}
      </p>}
      {current.catalog && <div data-testid="fleet-input-catalog" className="space-y-2">
        <p className="select-text break-all"><bdi>{owner.projectId}</bdi> · <bdi>{owner.baseRef}</bdi> · {owner.agentId}</p>
        <p className="select-text break-all font-mono">{current.catalog.commit}</p>
        {!current.catalog.files.length && <p role="status" data-testid="fleet-input-empty">{t(current.generating ? "orchestration.setupEmpty" : "orchestration.inputEmpty")}</p>}
        {!!current.catalog.files.length && !viewed && <>
          <div ref={choose}>
            {choices.length > 12 ? <>
              <p>{fileLabel}</p>
              <ThemedSelect label={fileLabel} className="w-full" testId="fleet-input-choice"
                value={current.choice} options={choices} disabled={busy} onChange={change} />
            </> : <label className="block">
              {fileLabel}
              <select data-testid="fleet-input-choice" className="taomni-input w-full" value={current.choice}
                disabled={busy} onChange={(event) => change(event.target.value)}>
                {choices.map(({ label, value }) => <option key={value} value={value}>{label}</option>)}
              </select>
            </label>}
          </div>
          <label className="flex items-start gap-2">
            <input data-testid="fleet-input-read-consent" type="checkbox" className="taomni-checkbox"
              disabled={busy || current.choice === ""} checked={current.read}
              onChange={(event) => setSelection({ ...current, read: event.target.checked })} />
            {t(current.generating ? "orchestration.setupReadConsent" : "orchestration.inputReadConsent")}
          </label>
          <Button data-testid="fleet-input-read" disabled={busy || !current.read || current.choice === ""}
            onClick={() => void load("read")}>{t(current.generating ? "orchestration.setupRead" : "orchestration.inputRead")}</Button>
        </>}
      </div>}
      {script && !expired && <>
        <div className="select-text space-y-1 break-all" data-testid="fleet-setup-details">
          <p className="font-mono">{[script.step.program, ...script.step.args].join(" ")}</p>
          <p>{t("orchestration.setupDetails", { cwd: script.step.relativeCwd, bytes: script.bytes,
            file: script.step.reviewedOutput.file, time: new Date(script.expiresAtMs).toISOString() })}</p>
          <p className="font-mono">SHA-256 · {script.sha256}</p>
          <p className="font-mono">{script.step.reviewedOutput.isolation} · {script.environment}</p>
        </div>
        <pre ref={preview} data-testid="fleet-setup-script" tabIndex={0} aria-label={t("orchestration.setupBody")}
          className="max-h-52 select-text overflow-auto whitespace-pre-wrap break-all rounded border border-[var(--taomni-card-border)] p-2">{script.text}</pre>
        <label className="flex items-start gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-setup-offline"
            disabled={busy} checked={!!current.offline} onChange={(event) => {
              controller.current?.abort();
              setSelection({ ...current, offline: event.target.checked });
            }} />
          {t("orchestration.setupOffline")}
        </label>
        <label className="flex items-start gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-setup-execute"
            disabled={busy} checked={!!current.execute} onChange={(event) => {
              controller.current?.abort();
              setSelection({ ...current, execute: event.target.checked });
            }} />
          {t("orchestration.setupConsent")}
        </label>
        <Button data-testid="fleet-setup-generate" disabled={busy || !current.offline || !current.execute}
          onClick={() => void runSetup()}>{t("orchestration.setupGenerate")}</Button>
      </>}
      {review && !expired && <>
        {review.generated && <p data-testid="fleet-setup-result">{t("orchestration.setupResult")}</p>}
        <div className="select-text space-y-1 break-all" data-testid="fleet-input-details">
          <p>{t("orchestration.inputDetails", { file: review.catalog.files[review.index], bytes: String(review.bytes),
            task: review.target.taskId, time: new Date(review.expiresAtMs).toISOString() })}</p>
          <p className="font-mono">SHA-256 · {review.sha256}</p>
        </div>
        <pre ref={preview} className="max-h-44 select-text overflow-auto whitespace-pre-wrap break-all rounded border border-[var(--taomni-card-border)] p-2"
          data-testid="fleet-input-text" tabIndex={0} aria-label={t("orchestration.inputBody")}>{review.text}</pre>
        <label className="flex items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-input-public"
            checked={!!current.disclosed} disabled={busy}
            onChange={(event) => setSelection({ ...current, disclosed: event.target.checked })} />
          {t("orchestration.inputPublic")}
        </label>
        <label className="flex items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-input-confirm"
            checked={!!current.confirmed} disabled={busy}
            onChange={(event) => setSelection({ ...current, confirmed: event.target.checked })} />
          {t("orchestration.inputConsent")}
        </label>
      </>}
      <Button ref={remove} data-testid="fleet-input-clear" disabled={busy} onClick={discard}>
        {t(loading === "run" ? "orchestration.setupCancel" : "orchestration.inputClear")}
      </Button>
    </>}
  </div>;

  return { control, submit, resolved, active: !!current, missing: uncertain || (!!current && !decision) };
}
