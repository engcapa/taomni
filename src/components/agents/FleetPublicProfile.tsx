import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { canApproveLocal, localAction, publicProfile } from "../../lib/orchestration/localPlan";
import {
  dismissPublicProfile, listPublicProfiles, liveName, profileHistory, profileStates, reviewPublicProfile,
  revokePublicProfile, startPublicProfile, type Catalog, type ProfileAudience, type ProfileReceipt, type PublicNameOffer,
} from "../../lib/orchestration/publicProfile";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

interface Props {
  generation: string;
  epoch: number;
  task: OrchestrationTask;
  readOnly: boolean;
}
const notices = {
  failed: "orchestration.publicProfileDenied",
  changed: "orchestration.publicProfileChanged",
  discarded: "orchestration.publicProfileDiscarded",
  unknown: "orchestration.publicProfileUnknown",
} as const;
type Notice = keyof typeof notices;
type Action = "list" | "next" | "preview" | "discard" | "start" | "history" | "withdraw";
type Focus = "list" | "choice" | "discard" | "history";

export function FleetPublicProfile(props: Props) {
  const subscriptionId = fleet((s) => s.subscriptionId);
  const allowed = fleet((s) => s.windowLabel === "main" && s.connected && !s.loading && s.generation === props.generation
    && canApproveLocal(props.task, s.capabilities, publicProfile));
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending && s.securityEpoch === props.epoch);
  if (!subscriptionId || !unlocked || !allowed || props.readOnly || props.task.planOnly) return null;
  const task = props.task;
  const owner = JSON.stringify([props.epoch, props.generation, subscriptionId, task.runId, task.agentId, task.id,
    task.activeDispatchId, task.revision, task.state, task.dispatchState]);
  return <ProfileSession key={owner} {...props} subscriptionId={subscriptionId} />;
}

function ProfileSession({ generation, epoch, task, subscriptionId }: Props & { subscriptionId: string }) {
  const t = useT();
  const intro = useId();
  const [binding] = useState<ProfileAudience>(() => ({
    generation, subscriptionId, taskId: task.id, dispatchId: task.activeDispatchId ?? null,
    context: crypto.randomUUID(), runId: task.runId, agentId: task.agentId,
  }));
  const [page, setPage] = useState<Catalog>();
  const [selection, setSelection] = useState("");
  const [offer, setOffer] = useState<PublicNameOffer>();
  const [approved, setApproved] = useState(false);
  const [busy, setBusy] = useState<Action>();
  const [notice, setNotice] = useState<Notice>();
  const [history, setHistory] = useState<ProfileReceipt[]>();
  const sequence = useRef(0);
  const mounted = useRef(false);
  const pending = useRef<Action | undefined>(undefined);
  const held = useRef<string | undefined>(undefined);
  const focus = useRef<Focus | undefined>(undefined);
  const open = useRef<HTMLButtonElement>(null);
  const choose = useRef<HTMLSelectElement>(null);
  const discard = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const expired = useDeadline(offer?.expiresAtMs);
  const available = !!binding.dispatchId && task.state === "running" && task.dispatchState === "active";
  const selected = page?.items.find((item) => item.operationId === selection);
  const row = selected?.status === "matches" ? selected : undefined;
  const active = history?.find((item) => item.dispatchId === binding.dispatchId && liveName(item));

  function current(ticket: number, disclosure = false) {
    const state = fleet.getState();
    const secret = vault.getState();
    const actual = state.tasks.find((item) => item.id === binding.taskId);
    return mounted.current && ticket === sequence.current && state.windowLabel === "main" && state.connected && !state.loading
      && state.subscriptionId === subscriptionId && state.generation === generation
      && secret.state === "unlocked" && secret.securityEpoch === epoch && !secret.requiresUnlock && !secret.transitionPending
      && !!actual && !actual.planOnly && actual.runId === binding.runId && actual.agentId === binding.agentId
      && (actual.activeDispatchId ?? null) === binding.dispatchId && actual.revision === task.revision
      && localAction(actual.requestedScope) === publicProfile && canApproveLocal(actual, state.capabilities, publicProfile)
      && (!disclosure || (available && actual.state === "running" && actual.dispatchState === "active"
        && state.runs.some((r) => r.id === binding.runId && r.state === "active")));
  }

  function clear(message?: Notice) {
    setPage(undefined);
    setSelection("");
    setOffer(undefined);
    held.current = undefined;
    setApproved(false);
    setNotice(message);
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      sequence.current++;
      if (held.current && pending.current !== "start") {
        void dismissPublicProfile(binding, held.current).catch(() => undefined);
      }
      held.current = undefined;
      pending.current = undefined;
    };
  }, [binding]);

  useLayoutEffect(() => {
    if (busy || !focus.current) return;
    const target = focus.current;
    focus.current = undefined;
    const element = target === "choice" ? choose.current : target === "list" ? open.current
      : target === "discard" ? discard.current : refresh.current;
    (element ?? discard.current ?? refresh.current)?.focus();
  }, [busy, page, offer, notice]);

  useEffect(() => {
    const ticket = ++sequence.current;
    void profileHistory(binding).then((rows) => {
      if (current(ticket)) setHistory(rows);
    }, () => {
      if (current(ticket)) setNotice("failed");
    });
  }, [binding]);

  useEffect(() => {
    if (!expired || !offer || pending.current) return;
    focus.current = "list";
    clear("changed");
    void dismissPublicProfile(binding, offer.review).catch(() => undefined);
  }, [binding, expired, offer, busy]);

  async function perform(action: Action) {
    if (pending.current) return;
    const sharing = action === "list" || action === "next" || action === "preview" || action === "start";
    if (sharing && (!history || active)) return;
    const ticket = ++sequence.current;
    if (!current(ticket, sharing)) return;
    pending.current = action;
    setBusy(action);
    setNotice(undefined);
    let submitted = false;
    try {
      if (action === "list" || action === "next") {
        const after = action === "next" ? page?.items.at(-1)?.operationId : null;
        if (after === undefined) throw new Error();
        const next = await listPublicProfiles(binding, after);
        if (!current(ticket, true)) return;
        clear();
        setPage(next);
        focus.current = "choice";
        return;
      }
      if (action === "preview" && row) {
        const next = await reviewPublicProfile(binding, row);
        if (!current(ticket, true)) {
          void dismissPublicProfile(binding, next.review).catch(() => undefined);
          return;
        }
        held.current = next.review;
        setOffer(next);
        setApproved(false);
        focus.current = "discard";
        return;
      }
      if (action === "discard") {
        if (offer) await dismissPublicProfile(binding, offer.review);
        if (!current(ticket)) return;
        clear("discarded");
        focus.current = "list";
        return;
      }
      let operation: string | undefined;
      if (action === "start") {
        if (!approved || !offer || expired || !row || offer.review !== held.current) throw new Error();
        await reviewPublicProfile(binding, row, offer);
        if (!current(ticket, true)) return;
        submitted = true;
        operation = await startPublicProfile(binding, row, offer, approved, () => current(ticket, true));
      } else if (action === "withdraw") {
        if (!active || active.state === "cancelling") return;
        submitted = true;
        operation = active.operationId;
        await revokePublicProfile(binding, operation);
      } else if (action !== "history") {
        throw new Error();
      }
      if (!current(ticket)) return;
      const records = await profileHistory(binding);
      if (!current(ticket)) return;
      if (operation && !records.some((r) => r.operationId === operation && r.dispatchId === binding.dispatchId
        && (action !== "withdraw" || !liveName(r) || r.state === "cancelling"))) throw new Error();
      clear();
      setHistory(records);
      focus.current = "history";
    } catch {
      if (!current(ticket)) return;
      if (action === "preview" || (offer && !submitted)) {
        void dismissPublicProfile(binding, offer?.review).catch(() => undefined);
      }
      const refreshRequired = submitted || action === "history";
      if (refreshRequired) setHistory(undefined);
      clear(submitted ? "unknown" : action === "start" || action === "preview" ? "changed" : "failed");
      focus.current = refreshRequired ? "history" : "list";
    } finally {
      if (mounted.current && sequence.current === ticket) {
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  return (
    <section className="space-y-2 break-words" data-testid="fleet-profile-name" aria-busy={!!busy}
      onKeyDown={(e) => {
        if (!page || e.key !== "Escape" || e.defaultPrevented || e.repeat || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
        e.preventDefault();
        e.stopPropagation();
        if (!busy) void perform("discard");
      }}>
      <h4 className="font-medium">{t("orchestration.publicProfileTitle")}</h4>
      <p id={intro} className="text-[var(--taomni-text-muted)]">{t("orchestration.publicProfileScope")}</p>
      {!page && <div className="flex flex-wrap gap-2">
        <Button ref={open} data-testid="fleet-profile-open" disabled={!available || !history || !!active || !!busy}
          onClick={() => void perform("list")}>{t("orchestration.publicProfileList")}</Button>
        <Button ref={refresh} data-testid="fleet-profile-refresh" disabled={!!busy}
          onClick={() => void perform("history")}>{t("orchestration.publicProfileRefresh")}</Button>
        {active && active.state !== "cancelling" && <Button data-testid="fleet-profile-withdraw" disabled={!!busy}
          onClick={() => void perform("withdraw")}>{t("orchestration.publicProfileRevoke")}</Button>}
      </div>}
      {page && !offer && <>
        {!page.items.length && <p role="status" data-testid="fleet-profile-empty">{t("orchestration.publicProfileListEmpty")}</p>}
        {!!page.items.length && <label className="block">{t("orchestration.publicProfileChoose")} *
          <select ref={choose} className="taomni-input w-full" aria-required="true" aria-describedby={intro}
            value={selection} disabled={!!busy} data-testid="fleet-profile-choice"
            onChange={(event) => setSelection(event.target.value)}>
            <option value="">{t("orchestration.publicProfileSelect")}</option>
            {page.items.map((item) => <option key={item.operationId} value={item.operationId} disabled={item.status !== "matches"}>
              {item.status === "matches" ? item.name : t(item.status === "missing"
                ? "orchestration.publicProfileSourceMissing" : "orchestration.publicProfileSourceChanged")}
            </option>)}
          </select>
        </label>}
        <div className="flex flex-wrap gap-2">
          {page.more && <Button data-testid="fleet-profile-older" disabled={!!busy}
            onClick={() => void perform("next")}>{t("orchestration.publicProfileOlder")}</Button>}
          {page.after && <Button data-testid="fleet-profile-newest" disabled={!!busy}
            onClick={() => void perform("list")}>{t("orchestration.publicProfileNewest")}</Button>}
          <Button data-testid="fleet-profile-preview" disabled={!row || !!busy}
            onClick={() => void perform("preview")}>{t("orchestration.publicProfileRead")}</Button>
        </div>
      </>}
      {offer && row && <>
        <p className="break-all" data-testid="fleet-profile-source">{t("orchestration.publicProfileSource", {
          operation: row.operationId, time: new Date(row.authorizedAtMs).toLocaleString(),
        })}</p>
        <p className="break-all" data-testid="fleet-profile-recipient">{t("orchestration.publicProfileAudience", {
          run: offer.runId, agent: offer.agentId, task: task.id, dispatch: offer.dispatchId ?? "",
        })}</p>
        <p>{t("orchestration.publicProfileVisible")}</p>
        <div className="space-y-1" data-testid="fleet-profile-projection">
          <p className="break-all font-medium" dir="auto">{offer.projection.name}</p>
          <p>{t("orchestration.publicProfileProperties")}</p>
        </div>
        <p>{t("orchestration.publicProfileDeadline", { time: new Date(offer.expiresAtMs).toLocaleTimeString() })}</p>
        <label className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" checked={approved} disabled={!!busy}
            data-testid="fleet-profile-public" onChange={(e) => setApproved(e.target.checked)} />
          {t("orchestration.publicProfileConsent")}
        </label>
      </>}
      {page && <div className="flex flex-wrap gap-2">
        <Button ref={discard} data-testid="fleet-profile-dismiss" disabled={!!busy}
          onClick={() => void perform("discard")}>{t(offer ? "orchestration.publicProfileDismiss" : "orchestration.publicProfileClose")}</Button>
        {offer && <Button data-testid="fleet-profile-allow" variant="primary" disabled={!approved || expired || !!busy}
          onClick={() => void perform("start")}>{t("orchestration.publicProfileAllow")}</Button>}
      </div>}
      {busy && <p role="status" data-testid="fleet-profile-progress">{t("orchestration.publicProfileWait")}</p>}
      {notice && <p role={notice === "discarded" ? "status" : "alert"} data-testid="fleet-profile-notice">
        {t(notices[notice])}
      </p>}
      {!page && history && <>
        <p>{t("orchestration.publicProfileLimit")}</p>
        <ol className="space-y-1 break-all" data-testid="fleet-profile-history">
          {!history.length && <li>{t("orchestration.publicProfileNoHistory")}</li>}
          {history.map((record) => <li key={record.operationId}>
            {t(profileStates[record.state])} · {t("orchestration.publicProfileRecord", {
              time: new Date(record.updatedAtMs).toLocaleString(), dispatch: record.dispatchId, operation: record.operationId,
            })}
          </li>)}
        </ol>
      </>}
    </section>
  );
}
