import { useEffect, useRef, useState } from "react";
import { Cloud, CloudOff, CloudAlert, CloudSync, CloudCog, CloudUpload, CircleHelp } from "lucide-react";
import { useT } from "../../lib/i18n";
import type { StorageStatus } from "../../lib/storage";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { issue, projectHealth, projectName, projects, summarize } from "../../lib/storageSummary";
import { selectStorageTarget, useStorageStatus } from "../../stores/storageStatusStore";
import { Button } from "../ui/Button";
import { TaoPopover, useTaoPopover } from "../tao/ai-chat/Popover";
import { useStorageHost } from "./useStorageHost";

export { summarize };

function useTaskIndicator(active?: StorageStatus["active"]) {
  // No elapsed time can turn a probe into a real sync. Only the execution
  // layer can identify that transition. Legacy jobs still expose details.
  const actual = active && active.purpose !== "probe" && (!active.background || active.purpose);
  const delayedId = actual && active.background ? active.id : undefined;
  const [shown, setShown] = useState<string>();
  useEffect(() => {
    if (!delayedId) return;
    const timer = window.setTimeout(() => setShown(delayedId), 3000);
    return () => window.clearTimeout(timer);
  }, [delayedId]);
  return actual && (!active.background || shown === active.id);
}

export function StorageIndicator() {
  const t = useT();
  const { status, failed, offline, refresh } = useStorageStatus();
  useStorageHost(status);
  const bubble = useTaoPopover();
  const first = useRef<HTMLButtonElement>(null);
  const busy = useTaskIndicator(status?.active);
  useEffect(() => {
    if (bubble.open) first.current?.focus();
  }, [bubble.open]);
  const sources = status ? projects(status) : [];
  if (!sources.length && !failed) return null;
  const stable = status && !failed ? summarize(status, offline) : { label: "statusUnavailable", pending: 0 };
  const label = busy && !issue(stable.label) ? "statusBusy" : stable.label;
  const info = (state: string) => t("centralStorage." + state)
    + (stable.pending ? " · " + t("centralStorage.queue") + " " + stable.pending : "");
  const warning = issue(label) && label !== "statusWaiting";
  const Icon = label === "statusOffline" ? CloudOff : warning ? CloudAlert : label === "statusBusy" ? CloudSync
    : label === "statusManual" ? CloudCog : label === "statusInitial" ? CircleHelp
    : label === "statusWaiting" ? CloudUpload : Cloud;
  const title = t("centralStorage.title") + " · " + info(label);
  function navigate(target?: { connection: string; id: string }) {
    bubble.close(false);
    selectStorageTarget(target);
    openSettingsSection("central-storage");
  }
  return <>
    <button ref={bubble.triggerRef} type="button" data-testid="storage-indicator" data-state={label}
      aria-label={title} data-taomni-tooltip={title} aria-haspopup="dialog" aria-expanded={bubble.open}
      onClick={() => bubble.setOpen(!bubble.open)}
      className={`flex size-[24px] shrink-0 items-center justify-center focus-visible:keyboard-outline ${warning ? "text-ui-warning" : ""}`}>
      <Icon size={15} aria-hidden="true" />
    </button>
    <span className="sr-only" data-testid="storage-announcement" aria-live="polite" aria-atomic="true">{info(stable.label)}</span>
    {bubble.open && <TaoPopover owner={bubble} label={t("centralStorage.title")} className="w-80 p-3 taomni-scroll-y">
      <div data-testid="storage-bubble" className="space-y-2 break-words">
        <strong>{title}</strong>
        <div><Button ref={first} data-testid="storage-open-settings" onClick={() => navigate()}>
          {t("centralStorage.openStorage")}
        </Button></div>
        {failed && <Button data-testid="storage-status-retry" onClick={() => void refresh()}>{t("centralStorage.refresh")}</Button>}
        {!failed && status && sources.map((s) => {
          const state = projectHealth(s, status.health?.[s.id], offline);
          if (!issue(state)) return null;
          return <div key={s.id} className="space-y-1 border-t border-theme-border pt-2">
            <p>{projectName(t, status, s)}</p>
            <p>{t("centralStorage." + state)}</p>
            <Button data-testid={`storage-issue-${s.id}`} onClick={() => navigate({ id: s.id, connection: s.connection })}>
              {t("centralStorage.inspectProject")}
            </Button>
          </div>;
        })}
      </div>
    </TaoPopover>}
  </>;
}
