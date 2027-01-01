import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { publicProfile } from "../../lib/orchestration/localPlan";
import {
  dismissPublicProfile, listPublicProfiles, profileHistory, profileStates, reviewPublicProfile,
  revokePublicProfile, startPublicProfile, type Catalog, type PublicNameOffer,
} from "../../lib/orchestration/publicProfile";
import { useDisclosureOwner, type DisclosureTask } from "./useDisclosureOwner";
import { profileSessionKey, type ProfileSessionProps } from "./useProfileAccess";
import { usePublicNameHistory, type NameAction, type NameNotice } from "./usePublicNameHistory";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

const route = { capability: publicProfile, history: profileHistory, dismiss: dismissPublicProfile, withdraw: revokePublicProfile } as const;
const notices = {
  owner: "orchestration.sessionDirectoryOwner",
  failed: "orchestration.publicProfileDenied",
  changed: "orchestration.publicProfileChanged",
  discarded: "orchestration.publicProfileDiscarded",
  unknown: "orchestration.publicProfileUnknown",
} as const;
type Focus = "list" | "choice" | "discard" | "refresh";

export function FleetPublicProfile(props: DisclosureTask) {
  const { live, subscriptionId } = useDisclosureOwner(props, publicProfile);
  if (props.readOnly || !subscriptionId) return null;
  const session = { ...props, live, subscriptionId };
  return <ProfileSession key={profileSessionKey(session)} {...session} />;
}

function ProfileSession(props: ProfileSessionProps) {
  const { task, live: available } = props;
  const t = useT();
  const intro = useId();
  const [page, setPage] = useState<Catalog>();
  const [selection, setSelection] = useState("");
  const [offer, setOffer] = useState<PublicNameOffer>();
  const [approved, setApproved] = useState(false);
  const focus = useRef<Focus | undefined>(undefined);
  const open = useRef<HTMLButtonElement>(null);
  const choose = useRef<HTMLSelectElement>(null);
  const discard = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const { binding, busy, notice, setNotice, history, active, held, sent, access, current, begin, readback, fail, finish } =
    usePublicNameHistory(props, route, () => {
      clearSelection();
      focus.current = "refresh";
    });
  const expired = useDeadline(offer?.expiresAtMs);
  const selected = page?.items.find((item) => item.operationId === selection);
  const row = selected?.status === "matches" ? selected : undefined;

  function clearSelection() {
    setPage(undefined);
    setSelection("");
    setOffer(undefined);
    held.current = undefined;
    setApproved(false);
  }

  function clear(message?: NameNotice) {
    clearSelection();
    setNotice(message);
  }

  useLayoutEffect(() => {
    if (busy || !focus.current) return;
    const target = focus.current;
    focus.current = undefined;
    const element = target === "choice" ? choose.current : target === "list" ? open.current
      : target === "discard" ? discard.current : refresh.current;
    if (!document.hidden) (element ?? discard.current ?? refresh.current)?.focus();
  }, [busy, page, offer, notice]);

  useEffect(() => {
    if (!expired || !offer || busy || !access()) return;
    focus.current = "list";
    clear("changed");
    void dismissPublicProfile(binding, offer.review).catch(() => undefined);
  }, [binding, expired, offer, busy]);

  async function perform(action: NameAction) {
    const ticket = begin(action);
    if (ticket === undefined) return;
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
      let grant;
      if (action === "start") {
        if (!approved || !offer || expired || !row || offer.review !== held.current) throw new Error();
        await reviewPublicProfile(binding, row, offer);
        if (!current(ticket, true)) return;
        grant = await startPublicProfile(binding, row, offer, approved,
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
      focus.current = refreshRequired ? "refresh" : "list";
    } finally {
      finish(ticket);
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
          onClick={() => void perform("refresh")}>{t("orchestration.publicProfileRefresh")}</Button>
        {active && active.state !== "cancelling" && <Button data-testid="fleet-profile-withdraw" disabled={!!busy}
          onClick={() => void perform("withdraw")}>{t("orchestration.publicProfileRevoke")}</Button>}
      </div>}
      {page && !offer && <>
        {!page.items.length && <p role="status" data-testid="fleet-profile-empty">{t("orchestration.publicProfileListEmpty")}</p>}
        {!!page.items.length && <label className="block">{t("orchestration.publicProfileChoose")} *
          <select ref={choose} className="taomni-input w-full" aria-required="true" aria-describedby={intro}
            value={selection} disabled={!!busy} data-testid="fleet-profile-choice"
            onChange={(event) => { if (access(true)) setSelection(event.target.value); }}>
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
            data-testid="fleet-profile-public" onChange={(e) => { if (access(true)) setApproved(e.target.checked); }} />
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
