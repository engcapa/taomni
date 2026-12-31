import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import type { ProfileTarget } from "../../lib/orchestration/developmentProfiles";
import {
  approveBookmark, checkBookmark, dismissBookmark, loopback, reviewBookmark, saveBookmark, validCopyChoice,
  type CopySource, type CopyReview, type CopyResult,
} from "../../lib/orchestration/libraryCopy";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
import { currentBookmark, publishBookmark, sameBookmark, watchBookmark } from "./libraryCopySelection";

type Work = "inspect" | "approve" | "save" | "dismiss" | "check";
const issues = {
  invalid: "orchestration.localCopyInvalid",
  failed: "orchestration.localCopyFailure",
  withdraw: "orchestration.localCopyWithdraw",
  changed: "orchestration.localCopyStale",
  detached: "orchestration.localCopyDetached",
  expired: "orchestration.devProfileExpired",
  unmatched: "orchestration.localCopyUnmatched",
} as const;

export function useLibraryCopy(target: ProfileTarget & { epoch: number }, original: () => boolean) {
  const t = useT();
  const { locale } = useLocale();
  const hint = useId();
  const allowed = fleet((s) => s.capabilities.includes("session.copyPublic"));
  const [screen, setScreen] = useState<{ source?: CopySource }>();
  const [name, setName] = useState("");
  const [view, setView] = useState<CopyReview>();
  const [lost, setLost] = useState<CopyReview>();
  const [result, setResult] = useState<CopyResult>();
  const [refresh, setRefresh] = useState(false);
  const [purpose, setPurpose] = useState(false);
  const [history, setHistory] = useState(false);
  const [approved, setApproved] = useState(false);
  const [issue, setIssue] = useState<keyof typeof issues>();
  const [busy, setBusy] = useState<Work>();
  const [returning, setReturning] = useState(false);
  const open = !!screen && allowed;
  const selected = screen?.source;
  const expired = useDeadline(view?.expiresAtMs);
  const editing = !!selected && !view && !lost && !result;
  const opener = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const edit = useRef<HTMLButtonElement>(null);
  const read = useRef<HTMLButtonElement>(null);
  const alive = useRef(false);
  const sequence = useRef(0);
  const held = useRef<CopyReview | undefined>(undefined);
  const pending = useRef<Work | undefined>(undefined);
  const prompt = useRef<AbortController | undefined>(undefined);
  const timer = useRef<number | undefined>(undefined);
  const owner = () => alive.current && original() && fleet.getState().capabilities.includes("session.copyPublic");
  const current = (id: number) => id === sequence.current && owner() && !!selected && sameBookmark(selected);
  const withdraw = (draft: CopyReview) => {
    if (original()) void dismissBookmark(target, draft).catch(() => undefined);
  };

  function forget() {
    sequence.current++;
    window.clearTimeout(timer.current);
    prompt.current?.abort();
    prompt.current = undefined;
    if (held.current && pending.current !== "save") withdraw(held.current);
    held.current = undefined;
    pending.current = undefined;
  }

  function resetReview() {
    setView(undefined);
    setApproved(false);
    setHistory(false);
    setPurpose(false);
  }

  function reset() {
    forget();
    resetReview();
    setLost(undefined);
    setResult(undefined);
    setRefresh(false);
    setName("");
    setBusy(undefined);
    setIssue(undefined);
  }

  useLayoutEffect(() => {
    alive.current = true;
    return () => { alive.current = false; forget(); };
  }, [target]);

  useLayoutEffect(() => {
    if (screen && !allowed) { reset(); setScreen(undefined); }
  }, [screen, allowed]);

  useLayoutEffect(() => {
    if (!selected || !open) return;
    return watchBookmark(selected, () => {
      const submitted = pending.current === "save" || !!lost || !!result;
      reset();
      setScreen({});
      setIssue(submitted ? "detached" : "changed");
    });
  }, [open, selected, lost, result]);

  useLayoutEffect(() => {
    if (!open) {
      if (returning) { opener.current?.focus(); setReturning(false); }
      return;
    }
    if (busy) return;
    if (expired && view) {
      if (held.current) withdraw(held.current);
      held.current = undefined;
      resetReview();
      setIssue("expired");
    } else if (view) edit.current?.focus();
    else if (lost) read.current?.focus();
    else if (editing) input.current?.focus();
    else back.current?.focus();
  }, [open, busy, editing, expired, view, lost, issue, returning]);

  function begin() {
    if (!owner() || open || pending.current) return;
    reset();
    setScreen({ source: currentBookmark() });
  }

  async function leave(close?: () => void) {
    if (!owner() || prompt.current || pending.current === "save") return;
    if (name && !lost && !result) {
      const controller = new AbortController();
      prompt.current = controller;
      try {
        const discard = await confirmAppDialog({
          title: t("orchestration.localCopyDiscard"), message: t("orchestration.localCopyDiscardHint"),
          danger: true, confirmLabel: t("orchestration.localCopyDiscardAction"),
          cancelLabel: t("orchestration.localCopyKeep"), signal: controller.signal,
        });
        if (!discard || !owner() || controller.signal.aborted) return;
      } catch {
        return;
      } finally {
        if (prompt.current === controller) prompt.current = undefined;
      }
    }
    reset();
    setScreen(undefined);
    if (close) close();
    else setReturning(true);
  }

  async function run(action: Work) {
    if (!selected || !current(sequence.current) || pending.current || prompt.current) return;
    const choice = { selected, label: name };
    if (action === "inspect" && !editing) return;
    if (action === "inspect" && !validCopyChoice(choice)) {
      setIssue("invalid");
      input.current?.focus();
      return;
    }
    if (action === "approve" && (!purpose || !history || view?.status !== "source")) return;
    if (action === "save" && (!approved || view?.status !== "copy")) return;
    if ((action === "approve" || action === "save") && (!view || Date.now() >= view.expiresAtMs)) return;
    const id = ++sequence.current;
    pending.current = action;
    setBusy(action);
    setIssue(undefined);

    function failed() {
      if (action === "save" && view) {
        held.current = undefined;
        setLost(view);
        resetReview();
      } else if (action === "check") setIssue("unmatched");
      else {
        if (held.current && action !== "dismiss") withdraw(held.current);
        held.current = undefined;
        resetReview();
        setIssue(action === "dismiss" ? "withdraw" : "failed");
      }
    }
    const deadline = window.setTimeout(() => {
      if (!current(id)) return;
      failed();
      sequence.current++;
      pending.current = undefined;
      setBusy(undefined);
    }, 15_000);
    timer.current = deadline;
    try {
      if (action === "inspect" || (action === "approve" && view)) {
        const next = action === "inspect" ? await reviewBookmark(target, choice)
          : await approveBookmark(target, choice, view!, purpose, history);
        if (!current(id)) { withdraw(next); return; }
        held.current = next;
        resetReview();
        setView(next);
      } else if (action === "dismiss" && view) {
        await dismissBookmark(target, view);
        if (!current(id)) return;
        held.current = undefined;
        resetReview();
      } else if ((action === "save" && view) || (action === "check" && lost)) {
        const proposal = action === "save" ? view! : lost!;
        const received = action === "save"
          ? await saveBookmark(target, choice, proposal, approved)
          : await checkBookmark(target, choice, proposal);
        if (!current(id)) return;
        held.current = undefined;
        resetReview();
        setLost(undefined);
        setResult(received);
        try {
          setRefresh(!publishBookmark(proposal, received));
        } catch {
          // The verified database receipt still stands if a local list
          // observer fails. Do not offer to repeat a successful save.
          if (current(id)) setRefresh(true);
        }
      }
    } catch {
      if (current(id)) failed();
    } finally {
      window.clearTimeout(deadline);
      if (current(id)) {
        timer.current = undefined;
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  function submit(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229 || event.repeat
      || event.shiftKey || event.metaKey || event.altKey || event.ctrlKey) return;
    event.preventDefault();
    void run("inspect");
  }

  const sourceStep = view?.status === "source";
  const receipt = (view ?? lost ?? result)?.receipt;
  const actions = <>
    <Button data-testid="fleet-library-back" ref={back} disabled={busy === "save"}
      onClick={() => void leave()}>{t("orchestration.localCopyBack")}</Button>
    {editing && <Button data-testid="fleet-library-inspect" busy={busy === "inspect"} disabled={!!busy}
      variant="primary" onClick={() => void run("inspect")}>{t("orchestration.localCopyInspect")}</Button>}
    {view && !expired && <>
      <Button data-testid="fleet-library-edit" busy={busy === "dismiss"} disabled={!!busy} ref={edit}
        onClick={() => void run("dismiss")}>{t("orchestration.localCopyChange")}</Button>
      {sourceStep
        ? <Button data-testid="fleet-library-approve" variant="primary" disabled={!!busy || !purpose || !history}
          busy={busy === "approve"} onClick={() => void run("approve")}>{t("orchestration.localCopyContinue")}</Button>
        : <Button data-testid="fleet-library-save" variant="primary" disabled={!!busy || !approved}
          busy={busy === "save"} onClick={() => void run("save")}>{t("orchestration.localCopySubmit")}</Button>}
    </>}
    {lost && <Button data-testid="fleet-library-check" ref={read} variant="primary" busy={busy === "check"}
      disabled={!!busy} onClick={() => void run("check")}>{t("orchestration.localCopyCheck")}</Button>}
  </>;
  const body = <section data-testid="fleet-library-panel" className="space-y-3 break-words text-ui-body">
    <h3 className="font-semibold">{t("orchestration.localCopyHeading")}</h3>
    {view && !expired && <p data-testid="fleet-library-step" role="status">
      {t(sourceStep ? "orchestration.localCopyStep1" : "orchestration.localCopyStep2")}
    </p>}
    {issue && <p role="alert" id={hint + "-error"} data-testid="fleet-library-error">{t(issues[issue])}</p>}
    {busy && <p role="status" data-testid="fleet-library-pending">{t(busy === "save"
      ? "orchestration.localCopySaving" : "orchestration.localCopyChecking")}</p>}
    {!selected ? <div className="space-y-2" data-testid="fleet-library-setup">
      <p>{t("orchestration.localCopyNoSource")}</p>
      <p>{t("orchestration.localCopySetup")}</p>
      <p>{t("orchestration.localCopyTag")}</p>
      <p>{t("orchestration.localCopyFormat")}</p>
    </div> : <>
      <div data-testid="fleet-library-source">
        <p>{t("orchestration.localCopySource")}</p><b dir="ltr">Dev {selected.label}</b>
        <p dir="ltr">{loopback(selected.port)}</p>
        <p dir="ltr">public-development</p>
      </div>
      <div data-testid="fleet-library-scope">
        <p>{t("orchestration.localCopyScope")}</p>
        <p>{t("orchestration.localCopyBackup")}</p>
      </div>
      {editing && <>
        <label className="block">{t("orchestration.localCopyLabel")}
          <input data-testid="fleet-library-name" ref={input} className="taomni-input w-full" autoComplete="off"
            spellCheck={false} maxLength={24} dir="ltr" value={name} disabled={!!busy} aria-invalid={issue === "invalid"}
            aria-describedby={issue === "invalid" ? hint + " " + hint + "-error" : hint}
            onChange={(event) => { setName(event.target.value); setIssue(undefined); }} onKeyDown={submit} />
        </label>
        <p id={hint}>{t("orchestration.localCopyFormat")}</p>
      </>}
      {!editing && <div data-testid="fleet-library-target" className="rounded border border-[var(--taomni-card-border)] p-2">
        <p>{t("orchestration.localCopyTarget")}</p><b dir="ltr">Dev · {name}</b>
        <p dir="ltr">{loopback(selected.port)}</p>
      </div>}
      {receipt && <p data-testid="fleet-library-operation">
        {t("orchestration.devProfileReceipt", { operation: receipt.operationId })}
      </p>}
      {view && !expired && <>
        <p>{t("orchestration.localCopyUntil", { time: new Date(view.expiresAtMs).toLocaleString(locale) })}</p>
        {sourceStep ? <>
          <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-library-purpose" disabled={!!busy}
              checked={purpose} onChange={(e) => setPurpose(e.target.checked)} />
            {t("orchestration.localCopyPurpose")}
          </label>
          <label data-testid="fleet-library-history-note" className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-library-history" disabled={!!busy}
              checked={history} onChange={(e) => setHistory(e.target.checked)} />
            {t("orchestration.localCopyHistory")}
          </label>
        </> : <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-library-consent" disabled={!!busy}
            checked={approved} onChange={(e) => setApproved(e.target.checked)} />
          {t("orchestration.localCopyConsent")}
        </label>}
      </>}
      {lost && <p role="alert" data-testid="fleet-library-lost">{t("orchestration.localCopyLost")}</p>}
      {result && <div role="status" data-testid="fleet-library-result">
        <p>{t(result.status === "saved" ? "orchestration.localCopySaved" : "orchestration.localCopyMatch")}</p>
        {refresh && <p>{t("orchestration.localCopyCache")}</p>}
      </div>}
    </>}
  </section>;

  return {
    open, body, actions, saving: busy === "save", leave,
    launch: allowed && <Button ref={opener} data-testid="fleet-library-open" onClick={begin}>
      {t("orchestration.localCopyOpen")}
    </Button>,
  };
}
