import { useEffectEvent, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { getLocale, useT } from "../../lib/i18n";
import {
  applyDirectory, completeDirectory, directoryStatus, dismissDirectory, reviewDirectory,
  type DirectoryBinding, type DirectoryChoice, type DirectoryReview, type DirectoryStatus,
} from "../../lib/orchestration/directoryLimit";
import type { DirectoryPage } from "../../lib/orchestration/fileList";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

interface Props {
  owner?: DirectoryBinding;
  syncing: boolean;
  page?: DirectoryPage;
  listing: boolean;
  current: () => boolean;
  resetPage: () => void;
  input: RefObject<HTMLInputElement | null>;
}
type Stage = "checking" | "reviewing" | "applying" | "closing";
type Notice = "unconfirmed" | "cancelled" | "expired" | "changed";
const labels = {
  checking: "orchestration.directoryAccessChecking",
  reviewing: "orchestration.directoryAccessReviewing",
  applying: "orchestration.directoryAccessApplying",
  closing: "orchestration.directoryAccessClosing",
};
const notices = {
  unconfirmed: "orchestration.directoryAccessUnknown",
  cancelled: "orchestration.directoryAccessCancelled",
  expired: "orchestration.directoryAccessExpired",
  changed: "orchestration.directoryAccessChanged",
};

function dismiss(review?: DirectoryReview) {
  if (review) void dismissDirectory(review).catch(() => undefined);
}

export function useDirectoryAccess({ owner, page, listing, current, resetPage, input, syncing }: Props) {
  const t = useT();
  const [stage, setStage] = useState<Stage | null>(owner ? "checking" : null);
  const [verified, setVerified] = useState<{ subscription: string; status: DirectoryStatus }>();
  const prior = useRef<string | null>(null);
  const status = !syncing && verified?.subscription === owner?.subscriptionId ? verified?.status : undefined;
  const [action, setAction] = useState<DirectoryChoice["type"]>();
  const [notice, setNotice] = useState<Notice>();
  const serial = useRef(0);
  const waiting = useRef(false);
  const hold = useRef<DirectoryReview | undefined>(undefined);
  const dialog = useRef<AbortController | undefined>(undefined);
  const refresh = useRef<HTMLButtonElement>(null);
  const limit = useRef<HTMLButtonElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const focus = useRef<"check" | "restrict" | "withdraw" | "input" | undefined>(undefined);
  const candidate = owner && status?.canRestrict ? completeDirectory(owner, page) : null;
  const visible = !owner || (!!status && status.mode !== "withdrawn");
  const blocked = !visible || !!stage;
  const registered = () => {
    const state = useOrchestrationStore.getState();
    return !state.loading && state.subscriptionId === owner?.subscriptionId;
  };

  // fs.list_read emits an event. Resubscribing on that event must not
  // erase every successful page. Only a read-only inventory can survive
  // and only for the same task, attempt, owner, profile and grant receipt.
  function update(fresh: DirectoryStatus) {
    if (!owner) return;
    const fingerprint = JSON.stringify(fresh);
    if (prior.current && prior.current !== fingerprint) resetPage();
    prior.current = fingerprint;
    setVerified({ subscription: owner.subscriptionId, status: fresh });
  }

  function live(id: number) {
    return serial.current === id && !document.hidden && current() && registered();
  }

  function close() {
    serial.current++;
    waiting.current = false;
    dialog.current?.abort();
    dismiss(hold.current);
    hold.current = undefined;
  }

  function invalidate(problem: Notice) {
    close();
    resetPage();
    setVerified(undefined);
    setStage(null);
    setNotice(problem);
  }

  async function inspect(initial: boolean) {
    if (!owner || waiting.current || (!initial && listing) || !live(serial.current)) return;
    waiting.current = true;
    const id = ++serial.current;
    if (!initial) {
      resetPage();
      focus.current = "check";
    }
    setNotice(undefined);
    setVerified(undefined);
    setAction(undefined);
    setStage("checking");
    try {
      const fresh = await directoryStatus(owner);
      if (live(id)) update(fresh);
    } catch {
      if (live(id)) invalidate("unconfirmed");
    } finally {
      if (id === serial.current) {
        waiting.current = false;
        setStage(null);
      }
    }
  }

  const initial = useEffectEvent(() => inspect(true));
  useLayoutEffect(() => {
    let mounted = true;
    const hide = () => {
      // Older directory-only subscriptions lack a scope receipt. Still
      // retire their pages on an interruption, even within one render.
      if (!owner) {
        if (!current()) resetPage();
      } else if (!current() || (!registered() && dialog.current)) invalidate("changed");
      else if (!registered()) close();
    };
    document.addEventListener("visibilitychange", hide);
    const offFleet = useOrchestrationStore.subscribe(hide);
    const offVault = useVaultStore.subscribe(hide);
    if (syncing) setStage("checking");
    else if (owner) queueMicrotask(() => {
      if (mounted) {
        if (document.hidden) invalidate("changed");
        else void initial();
      }
    });
    return () => {
      mounted = false;
      offFleet();
      offVault();
      document.removeEventListener("visibilitychange", hide);
      close();
    };
  }, [owner, syncing]);

  useLayoutEffect(() => {
    if (stage || !focus.current || document.hidden) return;
    const target = focus.current === "input" ? input.current : focus.current === "restrict" ? limit.current
      : focus.current === "withdraw" ? stop.current : refresh.current;
    focus.current = undefined;
    (target && !target.disabled ? target : refresh.current)?.focus();
  }, [stage, input]);

  async function change(choice: DirectoryChoice) {
    if (!owner || waiting.current || listing || !status || status.mode === "withdrawn"
      || !live(serial.current)) return;
    waiting.current = true;
    const id = ++serial.current;
    const controller = new AbortController();
    dialog.current = controller;
    let timer: number | undefined;
    setNotice(undefined);
    setAction(choice.type);
    setStage("reviewing");
    focus.current = "check";
    try {
      const prepared = await reviewDirectory(owner, status, choice);
      if (!live(id)) {
        dismiss(prepared);
        return;
      }
      hold.current = prepared;
      timer = window.setTimeout(() => {
        if (live(id) && hold.current === prepared) invalidate("expired");
      }, Math.max(1, prepared.expiresAtMs - Date.now()));
      const reviewed = prepared.choice;
      const limitOne = reviewed.type === "restrict";
      const operation = t(limitOne ? "orchestration.directoryAccessLimit" : "orchestration.directoryAccessStop");
      const lines = limitOne ? reviewed.entries.map((row) => (
        t(row.kind === "directory" ? "orchestration.directoryFolder" : "orchestration.directoryFile") + " · " + row.name
      )).join("\n") : "";
      const ownerText = t("orchestration.directoryAccessTarget", {
        run: owner.runId, task: owner.taskId, dispatch: owner.dispatchId,
        revision: owner.revision, expires: new Date(prepared.expiresAtMs).toLocaleString(getLocale()),
      });
      const decision = limitOne ? t("orchestration.directoryAccessExactConsent", {
        path: reviewed.path, count: reviewed.entries.length,
        rows: lines || t("orchestration.directoryEmpty"),
      }) : t("orchestration.directoryAccessStopConsent");
      const ok = await confirmAppDialog({
        title: operation,
        message: [ownerText, decision, t("orchestration.directoryAccessScope")].join("\n\n"),
        confirmLabel: operation,
        danger: true,
        signal: controller.signal,
      });
      if (!live(id) || controller.signal.aborted) return;
      window.clearTimeout(timer);
      if (Date.now() >= prepared.expiresAtMs) return invalidate("expired");
      hold.current = undefined;
      if (!ok) {
        setStage("closing");
        await dismissDirectory(prepared);
        if (live(id)) {
          focus.current = choice.type;
          setNotice("cancelled");
        }
        return;
      }
      resetPage();
      setStage("applying");
      const confirmed = await applyDirectory(prepared);
      if (live(id)) {
        update(confirmed);
        focus.current = limitOne ? "input" : "check";
      }
    } catch {
      if (live(id)) invalidate("unconfirmed");
    } finally {
      window.clearTimeout(timer);
      if (dialog.current === controller) dialog.current = undefined;
      if (serial.current === id) {
        waiting.current = false;
        setStage(null);
      }
    }
  }

  const panel = owner && <section className="min-w-0 space-y-2" data-testid="fleet-directory-access">
    <h4 className="font-medium">{t("orchestration.directoryAccessTitle")}</h4>
    <p>{t("orchestration.directoryAccessScope")}</p>
    {status && <div role="status" data-testid="fleet-directory-access-state" className="space-y-1">
      <p>{t(status.mode === "plan" ? "orchestration.directoryAccessPlan"
        : status.mode === "restricted" ? "orchestration.directoryAccessLimited"
        : "orchestration.directoryAccessWithdrawn", { count: status.entries ?? 0 })}</p>
      <p className="break-all text-[var(--taomni-text-muted)]">
        {t("orchestration.directoryAccessRecorded", { at: new Date(status.recordedAtMs).toLocaleString(getLocale()),
          receipt: status.receipt })}
      </p>
    </div>}
    {stage && <p role="status" data-testid="fleet-directory-access-busy">{t(labels[stage])}</p>}
    {status?.mode === "plan" && <p data-testid="fleet-directory-access-hint">
      {t(!status.canRestrict ? "orchestration.directoryAccessLease" : candidate
        ? "orchestration.directoryAccessReady" : "orchestration.directoryAccessSinglePage")}
    </p>}
    {notice && <p role={notice === "cancelled" ? "status" : "alert"}
      data-testid="fleet-directory-access-notice">{t(notices[notice])}</p>}
    <div className="flex flex-wrap gap-2">
      <Button ref={refresh} data-testid="fleet-directory-access-refresh" busy={stage === "checking"}
        disabled={!!stage || listing} onClick={() => void inspect(false)}>
        {t("orchestration.directoryAccessRefresh")}
      </Button>
      {status?.mode === "plan" && <Button ref={limit} data-testid="fleet-directory-access-limit"
        busy={!!stage && action === "restrict"}
        disabled={!candidate || !!stage || listing}
        onClick={() => { if (candidate) void change(candidate); }}>
        {t("orchestration.directoryAccessLimit")}
      </Button>}
      {status && status.mode !== "withdrawn" && <Button ref={stop} variant="danger"
        data-testid="fleet-directory-access-stop" busy={!!stage && action === "withdraw"} disabled={!!stage || listing}
        onClick={() => void change({ type: "withdraw" })}>
        {t("orchestration.directoryAccessStop")}
      </Button>}
    </div>
  </section>;
  const restrictedEntries = status?.mode === "restricted" ? status.entries : undefined;
  return { panel, blocked, visible, restrictedEntries, pending: () => waiting.current };
}
