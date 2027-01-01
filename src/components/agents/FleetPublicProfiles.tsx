import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { publicProfiles } from "../../lib/orchestration/localPlan";
import {
  authorizeGroup, dismissGroup, groupHistory, groupPage, maxProfiles, reviewGroup, withdrawGroup, type ProfileGroup,
} from "../../lib/orchestration/publicProfiles";
import {
  profileStates, type Available, type Catalog,
} from "../../lib/orchestration/publicProfileWire";
import { useDisclosureOwner, type DisclosureTask } from "./useDisclosureOwner";
import { profileSessionKey, type ProfileSessionProps } from "./useProfileAccess";
import { usePublicNameHistory, type NameAction, type NameNotice } from "./usePublicNameHistory";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

const route = { capability: publicProfiles, history: groupHistory, dismiss: dismissGroup, withdraw: withdrawGroup } as const;
const notices = {
  owner: "orchestration.sessionDirectoryOwner",
  failed: "orchestration.publicProfileDenied",
  changed: "orchestration.publicProfilesChanged",
  discarded: "orchestration.publicProfileDiscarded",
  unknown: "orchestration.publicProfileUnknown",
} as const;
type Focus = "open" | "choice" | "discard" | "refresh" | "preview";

export function FleetPublicProfiles(props: DisclosureTask) {
  const { live, subscriptionId } = useDisclosureOwner(props, publicProfiles);
  if (props.readOnly || !subscriptionId) return null;
  const session = { ...props, live, subscriptionId };
  return <GroupSession key={profileSessionKey(session)} {...session} />;
}

function GroupSession(props: ProfileSessionProps) {
  const { task, live: available } = props;
  const t = useT();
  const intro = useId();
  const audience = useId();
  const [page, setPage] = useState<Catalog>();
  const [choice, setChoice] = useState("");
  const [selected, setSelected] = useState<Available[]>([]);
  const [offer, setOffer] = useState<ProfileGroup>();
  const [approved, setApproved] = useState(new Set<string>());
  const focus = useRef<Focus | undefined>(undefined);
  const open = useRef<HTMLButtonElement>(null);
  const choose = useRef<HTMLSelectElement>(null);
  const discard = useRef<HTMLButtonElement>(null);
  const preview = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const { binding, busy, notice, setNotice, history, active, held, sent, pending, access, current, begin, readback, fail, finish } =
    usePublicNameHistory(props, route, () => {
      clearSelection();
      focus.current = "refresh";
    });
  const expired = useDeadline(offer?.expiresAtMs);
  const selectedIds = new Set(selected.map((row) => row.operationId));
  const row = page?.items.find((item) => item.operationId === choice && !selectedIds.has(choice));
  const full = selected.length >= maxProfiles;
  const complete = selected.length >= 2 && selected.length === approved.size && selected.every((item) => approved.has(item.operationId));

  function clearSelection() {
    setPage(undefined);
    setChoice("");
    setSelected([]);
    setOffer(undefined);
    setApproved(new Set());
    held.current = undefined;
  }

  function clear(message?: NameNotice) {
    clearSelection();
    setNotice(message);
  }

  useLayoutEffect(() => {
    if (busy || !focus.current) return;
    const target = { open, choice: choose, discard, preview, refresh }[focus.current].current;
    focus.current = undefined;
    if (!document.hidden) (target && !target.disabled ? target : discard.current ?? refresh.current)?.focus();
  }, [busy, page, selected, offer, notice]);

  useEffect(() => {
    if (!expired || !offer || busy || !access()) return;
    focus.current = "open";
    clear("changed");
    void dismissGroup(binding, offer.review).catch(() => undefined);
  }, [binding, expired, offer, busy]);

  function select(rows: Available[]) {
    if (pending.current || !page || offer || rows.length > maxProfiles || !access(true)) return;
    setChoice("");
    setSelected(rows);
    focus.current = rows.length === maxProfiles ? "preview" : "choice";
  }

  async function perform(action: NameAction) {
    const ticket = begin(action);
    if (ticket === undefined) return;
    try {
      if (action === "list" || action === "next") {
        const after = action === "next" ? page?.items.at(-1) : undefined;
        if (action === "next" && !after) throw new Error();
        const next = await groupPage(binding, selected, after);
        if (!current(ticket, true)) return;
        setChoice("");
        setPage(next);
        focus.current = "choice";
        return;
      }
      if (action === "preview") {
        const next = await reviewGroup(binding, selected);
        if (!current(ticket, true)) {
          void dismissGroup(binding, next.review).catch(() => undefined);
          return;
        }
        held.current = next.review;
        setOffer(next);
        setApproved(new Set());
        focus.current = "discard";
        return;
      }
      if (action === "discard") {
        if (held.current) await dismissGroup(binding, held.current);
        if (!current(ticket)) return;
        clear("discarded");
        focus.current = "open";
        return;
      }
      let grant;
      if (action === "start") {
        if (!complete || !offer || expired || offer.review !== held.current) throw new Error();
        await reviewGroup(binding, selected, offer);
        if (!current(ticket, true)) return;
        grant = await authorizeGroup(binding, selected, offer, approved,
          () => current(ticket, true), () => { sent.current = ticket; });
      } else if (action !== "refresh" && action !== "withdraw") {
        throw new Error();
      }
      if (!await readback(ticket, grant) || !current(ticket)) return;
      clear();
      focus.current = "refresh";
    } catch {
      const refreshRequired = fail(ticket);
      if (refreshRequired === undefined) return;
      clearSelection();
      focus.current = refreshRequired ? "refresh" : "open";
    } finally {
      finish(ticket);
    }
  }

  return (
    <section className="space-y-2 break-words" data-testid="fleet-profiles-group" aria-busy={!!busy}
      onKeyDown={(e) => {
        if (!page || e.key !== "Escape" || e.defaultPrevented || e.repeat || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
        e.preventDefault();
        e.stopPropagation();
        if (!busy) void perform("discard");
      }}>
      <h4 className="font-medium">{t("orchestration.publicProfilesTitle")}</h4>
      <p id={intro} className="text-[var(--taomni-text-muted)]">{t("orchestration.publicProfilesScope")}</p>
      {!page && <div className="flex flex-wrap gap-2">
        <Button ref={open} data-testid="fleet-profiles-open" disabled={!available || !history || !!active || !!busy}
          onClick={() => void perform("list")}>{t("orchestration.publicProfileList")}</Button>
        <Button ref={refresh} data-testid="fleet-profiles-refresh" disabled={!!busy}
          onClick={() => void perform("refresh")}>{t("orchestration.publicProfileRefresh")}</Button>
        {active && active.state !== "cancelling" && <Button data-testid="fleet-profiles-withdraw" disabled={!!busy}
          onClick={() => void perform("withdraw")}>{t("orchestration.publicProfileRevoke")}</Button>}
      </div>}
      {page && !offer && <>
        {!page.items.length && <p role="status" data-testid="fleet-profiles-empty">{t("orchestration.publicProfileListEmpty")}</p>}
        {!!page.items.length && <div className="flex flex-wrap items-end gap-2">
          <label className="min-w-0 flex-1">{t("orchestration.publicProfileChoose")}
            <select ref={choose} className="taomni-input w-full" aria-describedby={intro} value={choice}
              disabled={!!busy || full} data-testid="fleet-profiles-choice" onChange={(event) => { if (access(true)) setChoice(event.target.value); }}>
              <option value="">{t("orchestration.publicProfileSelect")}</option>
              {page.items.map((item) => <option key={item.operationId} value={item.operationId}
                disabled={item.status !== "matches" || selectedIds.has(item.operationId)}>
                {item.status === "matches" ? item.name : t(item.status === "missing"
                  ? "orchestration.publicProfileSourceMissing" : "orchestration.publicProfileSourceChanged")}
              </option>)}
            </select>
          </label>
          <Button data-testid="fleet-profiles-add" disabled={!!busy || full || row?.status !== "matches"}
            onClick={() => { if (row?.status === "matches") select([...selected, row]); }}>{t("orchestration.publicProfilesAdd")}</Button>
        </div>}
        <p role="status" data-testid="fleet-profiles-count">{t("orchestration.publicProfilesCount", { count: selected.length })}</p>
        <ol className="space-y-1" data-testid="fleet-profiles-selected">
          {selected.map((item, index) => <li key={item.operationId} className="flex flex-wrap items-center gap-2">
            <span className="break-all" dir="auto">{index + 1}. {item.name}</span>
            <Button disabled={!!busy} data-testid={`fleet-profiles-remove-${index + 1}`}
              aria-label={t("orchestration.publicProfilesRemoveNamed", { name: item.name })}
              onClick={() => select(selected.filter((entry) => entry.operationId !== item.operationId))}>
              {t("orchestration.publicProfilesRemove")}
            </Button>
          </li>)}
        </ol>
        <div className="flex flex-wrap gap-2">
          {page.more && <Button data-testid="fleet-profiles-older" disabled={!!busy}
            onClick={() => void perform("next")}>{t("orchestration.publicProfileOlder")}</Button>}
          {page.after && <Button data-testid="fleet-profiles-newest" disabled={!!busy}
            onClick={() => void perform("list")}>{t("orchestration.publicProfileNewest")}</Button>}
          <Button ref={preview} data-testid="fleet-profiles-preview" disabled={selected.length < 2 || !!busy}
            onClick={() => void perform("preview")}>{t("orchestration.publicProfilesPreview")}</Button>
        </div>
      </>}
      {offer && <>
        <p className="break-all" id={audience} data-testid="fleet-profiles-recipient">{t("orchestration.publicProfileAudience", {
          run: offer.runId, agent: offer.agentId, task: task.id, dispatch: offer.dispatchId ?? "",
        })}</p>
        <p>{t("orchestration.publicProfilesVisible")}</p>
        <p>{t("orchestration.publicProfileDeadline", { time: new Date(offer.expiresAtMs).toLocaleTimeString() })}</p>
        <ol className="space-y-3" data-testid="fleet-profiles-projection">
          {offer.profiles.map((item, index) => <li key={item.profileOperationId} className="space-y-1">
            <p className="break-all font-medium" dir="auto">{index + 1}. {item.name}</p>
            <p>{t("orchestration.publicProfileProperties")}</p>
            <p className="break-all text-[var(--taomni-text-muted)]">{t("orchestration.publicProfileSource", {
              operation: item.profileOperationId, time: new Date(selected[index].authorizedAtMs).toLocaleString(),
            })}</p>
            <label className="flex min-h-6 items-start gap-2 break-words">
              <input type="checkbox" className="taomni-checkbox" aria-describedby={audience}
                checked={approved.has(item.profileOperationId)} disabled={!!busy || expired}
                data-testid={`fleet-profiles-public-${index + 1}`} onChange={(event) => {
                  if (!access(true)) return;
                  const next = new Set(approved);
                  if (event.target.checked) next.add(item.profileOperationId);
                  else next.delete(item.profileOperationId);
                  setApproved(next);
                }} />
              {t("orchestration.publicProfilesConsent", { name: item.name })}
            </label>
          </li>)}
        </ol>
      </>}
      {page && <div className="flex flex-wrap gap-2">
        <Button ref={discard} data-testid="fleet-profiles-dismiss" disabled={!!busy}
          onClick={() => void perform("discard")}>{t(offer ? "orchestration.publicProfileDismiss" : "orchestration.publicProfileClose")}</Button>
        {offer && <Button data-testid="fleet-profiles-allow" variant="primary" disabled={!complete || expired || !!busy}
          onClick={() => void perform("start")}>{t("orchestration.publicProfilesAllow", { count: selected.length })}</Button>}
      </div>}
      {busy && <p role="status" data-testid="fleet-profiles-progress">{t("orchestration.publicProfileWait")}</p>}
      {notice && <p role={notice === "discarded" ? "status" : "alert"} data-testid="fleet-profiles-notice">
        {t(notices[notice])}
      </p>}
      {!page && history && <>
        <p>{t("orchestration.publicProfilesLimit")}</p>
        <ol className="space-y-1 break-all" data-testid="fleet-profiles-history">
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
