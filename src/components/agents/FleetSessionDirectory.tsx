import { useId, useLayoutEffect, useRef } from "react";
import { useT } from "../../lib/i18n";
import { publicDirectory } from "../../lib/orchestration/localPlan";
import { profileStates } from "../../lib/orchestration/publicProfileWire";
import { purposes, type DirectoryReceipt } from "../../lib/orchestration/sessionDirectory";
import { Button } from "../ui/Button";
import { useDisclosureOwner, type DisclosureTask } from "./useDisclosureOwner";
import { profileSessionKey, type ProfileSessionProps } from "./useProfileAccess";
import { useSessionDirectory } from "./useSessionDirectory";

const notices = {
  owner: "orchestration.sessionDirectoryOwner",
  changed: "orchestration.sessionDirectoryChanged",
  dismissed: "orchestration.sessionDirectoryDismissed",
  failed: "orchestration.publicProfileDenied",
  lost: "orchestration.sessionDirectoryLost",
  unknown: "orchestration.publicProfileUnknown",
} as const;

const states = {
  ...profileStates,
  reading: "orchestration.sessionDirectoryReading",
  ready: "orchestration.sessionDirectoryReady",
  consumed: "orchestration.sessionDirectoryConsumed",
} as const;

function recordState(record: DirectoryReceipt) {
  if (record.pagesReleased === null) {
    if (record.state === "ready") return "orchestration.sessionDirectoryUnknownReady";
    if (record.state === "consumed") return "orchestration.sessionDirectoryUnknownClaim";
  }
  return states[record.state];
}

function History({ records }: { records: DirectoryReceipt[] }) {
  const t = useT();
  return (
    <ol className="space-y-2 break-words" data-testid="fleet-sessions-dir-history" aria-live="polite">
      {!records.length && <li>{t("orchestration.publicProfileNoHistory")}</li>}
      {records.map((record) => <li key={record.operationId}>
        <p>{t(recordState(record))}</p>
        <p>{record.pagesReleased === null ? t("orchestration.sessionDirectoryUnknownPages")
          : t("orchestration.sessionDirectoryPages", { count: record.pagesReleased })}</p>
        <p className="break-all text-[var(--taomni-text-muted)]">
          {t("orchestration.publicProfileRecord", {
            time: new Date(record.updatedAtMs).toLocaleString(), dispatch: record.dispatchId, operation: record.operationId,
          })}
        </p>
      </li>)}
    </ol>
  );
}

export function FleetSessionDirectory(props: DisclosureTask) {
  const { live, subscriptionId } = useDisclosureOwner(props, publicDirectory);
  if (props.readOnly || !subscriptionId) return null;
  const session = { ...props, live, subscriptionId };
  return <Directory key={profileSessionKey(session)} {...session} />;
}

function Directory(props: ProfileSessionProps) {
  const t = useT();
  const help = useId();
  const audience = useId();
  const open = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const source = useRef<HTMLSelectElement>(null);
  const preview = useRef<HTMLButtonElement>(null);
  const dismiss = useRef<HTMLButtonElement>(null);
  const form = useSessionDirectory(props);
  const { history, open: operation, busy, page, offer, notice, selected, focus, setFocus, perform } = form;
  const disabled = !!busy;
  const drafting = !!page || busy === "list" || busy === "older";
  useLayoutEffect(() => {
    if (!focus || busy) return;
    const target = { open, refresh, source, preview, dismiss }[focus].current;
    setFocus(undefined);
    if (!document.hidden) (target && !target.disabled ? target : dismiss.current ?? refresh.current)?.focus();
  }, [focus, busy, setFocus]);

  return (
    <section data-testid="fleet-sessions-dir" className="space-y-2 break-words" aria-busy={disabled}
      onKeyDown={(event) => {
        if (!drafting || event.key !== "Escape" || event.defaultPrevented || event.repeat
          || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
        event.preventDefault();
        event.stopPropagation();
        if (busy !== "start") form.discard();
      }}>
      <h4 className="font-medium">{t("orchestration.sessionDirectoryTitle")}</h4>
      <p id={help} className="text-[var(--taomni-text-muted)]" data-testid="fleet-sessions-dir-scope">
        {t("orchestration.sessionDirectoryScope")}
      </p>
      {!drafting && <div className="flex flex-wrap gap-2">
        {props.live && <Button ref={open} data-testid="fleet-sessions-dir-open"
          disabled={disabled || !!operation || !history} onClick={() => void perform("list")}>
          {t("orchestration.publicProfileList")}
        </Button>}
        <Button ref={refresh} data-testid="fleet-sessions-dir-refresh" disabled={disabled} busy={busy === "refresh"}
          onClick={() => void perform("refresh")}>{t("orchestration.publicProfileRefresh")}</Button>
        {operation && operation.state !== "cancelling" && <Button data-testid="fleet-sessions-dir-revoke"
          disabled={disabled} busy={busy === "withdraw"} onClick={() => void perform("withdraw")}>
          {t("orchestration.sessionDirectoryRevoke")}
        </Button>}
      </div>}
      {page && !offer && <>
        {!page.items.length && <p role="status" data-testid="fleet-sessions-dir-empty">{t("orchestration.publicProfileListEmpty")}</p>}
        {!!page.items.length && <div className="flex flex-wrap items-end gap-2">
          <label className="min-w-0 flex-auto">{t("orchestration.publicProfileChoose")}
            <select ref={source} className="taomni-input w-full" aria-describedby={help} value={form.source}
              data-testid="fleet-sessions-dir-source" disabled={disabled || form.full}
              onChange={(e) => form.setSource(e.target.value)}>
              <option value="">{t("orchestration.publicProfileSelect")}</option>
              {page.items.map((item) => <option key={item.operationId} value={item.operationId}
                disabled={item.status !== "matches" || selected.some((t) => t.source.operationId === item.operationId)}>
                {item.status === "matches" ? item.name : t(item.status === "missing"
                  ? "orchestration.publicProfileSourceMissing" : "orchestration.publicProfileSourceChanged")}
              </option>)}
            </select>
          </label>
          <label className="min-w-0 flex-auto">{t("orchestration.sessionDirectoryCategory")}
            <select className="taomni-input w-full" aria-describedby={help} value={form.purpose}
              data-testid="fleet-sessions-dir-purpose" disabled={disabled || form.full}
              onChange={(e) => form.setPurpose(e.target.value)}>
              <option value="">{t("orchestration.sessionDirectorySelect")}</option>
              {Object.entries(purposes).map(([value, text]) => <option key={value} value={value}
                disabled={selected.some((row) => row.purpose === value)}>{t(text)}</option>)}
            </select>
          </label>
          <Button data-testid="fleet-sessions-dir-add" disabled={disabled || !form.canAdd} onClick={form.add}>
            {t("orchestration.publicProfilesAdd")}
          </Button>
        </div>}
        <p role="status" data-testid="fleet-sessions-dir-count">{t("orchestration.publicProfilesCount", { count: selected.length })}</p>
        <ol className="space-y-2" data-testid="fleet-sessions-dir-selected">
          {selected.map((item, index) => <li key={item.source.operationId} className="flex flex-wrap items-center gap-2">
            <span>{index + 1}. {t(purposes[item.purpose])}</span>
            <bdi className="break-all">{item.source.name}</bdi>
            <Button disabled={disabled} data-testid={`fleet-sessions-dir-remove-${index + 1}`}
              aria-label={t("orchestration.publicProfilesRemoveNamed", { name: item.source.name })}
              onClick={() => form.remove(item.source.operationId)}>{t("orchestration.publicProfilesRemove")}</Button>
          </li>)}
        </ol>
        <div className="flex flex-wrap gap-2">
          {page.more && <Button data-testid="fleet-sessions-dir-older" disabled={disabled || form.full}
            onClick={() => void perform("older")}>{t("orchestration.publicProfileOlder")}</Button>}
          {page.after && <Button data-testid="fleet-sessions-dir-newest" disabled={disabled || form.full}
            onClick={() => void perform("list")}>{t("orchestration.publicProfileNewest")}</Button>}
          <Button ref={preview} data-testid="fleet-sessions-dir-preview" disabled={disabled || selected.length < 2}
            onClick={() => void perform("preview")}>{t("orchestration.sessionDirectoryReview")}</Button>
        </div>
      </>}
      {offer && <>
        <p id={audience} className="break-all" data-testid="fleet-sessions-dir-recipient">{t("orchestration.publicProfileAudience", {
          agent: offer.agentId, run: offer.runId, task: offer.taskId, dispatch: offer.dispatchId ?? "",
        })}</p>
        <p>{t("orchestration.publicProfileDeadline", { time: new Date(offer.expiresAtMs).toLocaleTimeString() })}</p>
        <p>{t("orchestration.sessionDirectoryReviewHelp")}</p>
        <ol data-testid="fleet-sessions-dir-review" className="space-y-3">
          {offer.profiles.map((row, index) => <li key={row.profileOperationId} className="space-y-1">
            <p className="font-medium">{index + 1}. {t(purposes[row.purpose])} · <bdi className="break-all">{row.name}</bdi></p>
            <p>{t("orchestration.publicProfileProperties")}</p>
            <p className="break-all text-[var(--taomni-text-muted)]">{t("orchestration.publicProfileSource", {
              operation: row.profileOperationId, time: new Date(selected[index].source.authorizedAtMs).toLocaleString(),
            })}</p>
            <label className="flex min-h-6 items-start gap-2 break-words">
              <input type="checkbox" className="taomni-checkbox" aria-describedby={audience} disabled={disabled || form.expired}
                data-testid={`fleet-sessions-dir-agree-${index + 1}`} checked={form.consent.get(row.profileOperationId) === row.purpose}
                onChange={(e) => form.approve(row.profileOperationId, row.purpose, e.target.checked)} />
              {t("orchestration.sessionDirectoryConsent", { name: row.name, purpose: t(purposes[row.purpose]) })}
            </label>
          </li>)}
        </ol>
        <label className="flex min-h-6 items-start gap-2 break-words">
          <input type="checkbox" className="taomni-checkbox" checked={form.one} aria-describedby={audience}
            data-testid="fleet-sessions-dir-one" disabled={disabled || form.expired} onChange={(e) => form.setOne(e.target.checked)} />
          {t("orchestration.sessionDirectoryOne")}
        </label>
      </>}
      {drafting && <div className="flex flex-wrap gap-2">
        <Button ref={dismiss} data-testid="fleet-sessions-dir-dismiss" disabled={busy === "start"}
          onClick={() => form.discard()}>{t(offer ? "orchestration.publicProfileDismiss" : "orchestration.publicProfileClose")}</Button>
        {offer && <Button variant="primary" disabled={disabled || !form.complete} data-testid="fleet-sessions-dir-allow"
          onClick={() => void perform("start")}>{t("orchestration.sessionDirectoryAllow")}</Button>}
      </div>}
      {busy && <p role="status" data-testid="fleet-sessions-dir-busy">{t("orchestration.publicProfileWait")}</p>}
      {notice && <p role={notice === "dismissed" ? "status" : "alert"} data-testid="fleet-sessions-dir-notice">
        {t(notices[notice])}
      </p>}
      {!drafting && history && <>
        <p>{t("orchestration.sessionDirectoryLimits")}</p>
        <History records={history} />
      </>}
    </section>
  );
}
