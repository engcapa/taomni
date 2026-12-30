import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  dismissInput, inputDecision, inputTarget, inspectInput, listInputs, sameInput,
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
  error?: "changed" | "expired" | "failed";
}

function release(review: InputReview | undefined) {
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
  const [loading, setLoading] = useState<"list" | "read">();
  const version = useRef(0);
  const pending = useRef(false);
  const ticket = useRef<InputReview | undefined>(undefined);
  const sent = useRef(false);
  const panel = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLButtonElement>(null);
  const choose = useRef<HTMLDivElement>(null);
  const preview = useRef<HTMLPreElement>(null);
  const remove = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);
  const current = selection && sameInput(selection.owner, owner) ? selection : undefined;
  const review = current?.review;
  const expired = useDeadline(review?.expiresAtMs);
  const decision = review && !expired && inputDecision(review, !!current?.confirmed, !!current?.disclosed);

  function clear() {
    version.current++;
    pending.current = false;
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
    if (!review || !expired || sent.current) return;
    clear();
    setSelection({ owner: review.target, error: "expired", choice: "", read: false });
  }, [review, expired]);

  useLayoutEffect(() => {
    if (loading || busy) return;
    if (!restore.current && document.activeElement !== document.body && !panel.current?.contains(document.activeElement)) return;
    if (review) preview.current?.focus({ preventScroll: true });
    else if (current?.error || current?.catalog?.files.length === 0) remove.current?.focus();
    else if (current?.catalog) choose.current?.querySelector<HTMLElement>('select,[role="combobox"]')?.focus();
    else if (restore.current) {
      list.current?.focus();
      restore.current = false;
    }
  }, [loading, busy, review, current?.catalog, current?.error]);

  function discard() {
    if (busy || sent.current) return;
    clear();
    restore.current = true;
    setLoading(undefined);
    setSelection(undefined);
  }

  async function load(step: "list" | "read") {
    if (busy || !owner || pending.current || sent.current || !task || review) return;
    const latest = () => inputTarget(fleet.getState(), vault.getState(), task);
    if (!sameInput(owner, latest())) return;
    if (step === "read" && (!current?.catalog || current.choice === "" || !current.read)) return;
    pending.current = true;
    const request = ++version.current;
    const live = () => request === version.current && sameInput(owner, latest());
    const initial = { owner, choice: "", read: false };
    setLoading(step);
    setSelection(initial);
    try {
      if (step === "list") {
        const catalog = await listInputs(owner);
        if (live()) setSelection({ ...initial, catalog });
      } else if (current?.catalog) {
        const data = await inspectInput(owner, current.catalog, Number(current.choice));
        if (!live()) {
          release(data);
          return;
        }
        ticket.current = data;
        setSelection({ ...initial, catalog: data.catalog, review: data });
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
    setSelection(ok ? undefined : { owner: review.target, error: "failed", choice: "", read: false });
  }

  const choices = [{ label: t("orchestration.inputChoose"), value: "" },
    ...(current?.catalog?.files ?? []).map((label, i) => ({ label, value: String(i) }))];
  function change(choice: string) {
    if (current && !busy && !sent.current) setSelection({ ...current, choice, read: false });
  }

  const control = owner && <div ref={panel} data-testid="fleet-input" className="space-y-2 break-words">
    <p>{t("orchestration.inputScope")}</p>
    {!current && <Button ref={list} data-testid="fleet-input-list" disabled={busy}
      onClick={() => void load("list")}>{t("orchestration.inputList")}</Button>}
    {current && <>
      {loading && <p role="status" data-testid="fleet-input-pending">
        {t(loading === "list" ? "orchestration.inputListing" : "orchestration.inputReading")}
      </p>}
      {current.error && <p role="alert" data-testid="fleet-input-error">
        {t(current.error === "expired" ? "orchestration.inputExpired" : current.error === "failed"
          ? "orchestration.inputFailed" : "orchestration.inputChanged")}
      </p>}
      {current.catalog && <div data-testid="fleet-input-catalog" className="space-y-2">
        <p className="select-text break-all"><bdi>{owner.projectId}</bdi> · <bdi>{owner.baseRef}</bdi> · {owner.agentId}</p>
        <p className="select-text break-all font-mono">{current.catalog.commit}</p>
        {!current.catalog.files.length && <p role="status" data-testid="fleet-input-empty">{t("orchestration.inputEmpty")}</p>}
        {!!current.catalog.files.length && !review && <>
          <div ref={choose}>
            {choices.length > 12 ? <>
              <p>{t("orchestration.inputFile")}</p>
              <ThemedSelect label={t("orchestration.inputFile")} className="w-full" testId="fleet-input-choice"
                value={current.choice} options={choices} disabled={busy} onChange={change} />
            </> : <label className="block">
              {t("orchestration.inputFile")}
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
            {t("orchestration.inputReadConsent")}
          </label>
          <Button data-testid="fleet-input-read" disabled={busy || !current.read || current.choice === ""}
            onClick={() => void load("read")}>{t("orchestration.inputRead")}</Button>
        </>}
      </div>}
      {review && !expired && <>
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
        {t("orchestration.inputClear")}
      </Button>
    </>}
  </div>;

  return { control, submit, resolved, active: !!current, missing: uncertain || (!!current && !decision) };
}
