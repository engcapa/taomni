import { createContext, useContext, useId, useLayoutEffect, useMemo, useSyncExternalStore, type ReactNode } from "react";
import { useT } from "../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { blockedBy, createFileReviews, type FileAction } from "./ownerFileReviews";

const formatId = {
  "viewer.ownerWorkbook": "xlsx",
  "viewer.ownerWordTable": "docx",
  "viewer.ownerCsvRange": "csv",
  "fs.ownerFilePair": "pair",
};
const Scope = createContext<ReturnType<typeof createFileReviews> | null>(null);

function owner() {
  const state = fleet.getState();
  const v = vault.getState();
  if (!state.connected || state.loading || state.windowLabel !== "main" || !state.subscriptionId || !state.generation
    || v.state !== "unlocked" || v.requiresUnlock || v.transitionPending) return "";
  return JSON.stringify([state.generation, state.subscriptionId, v.securityEpoch]);
}

function subscribe(notify: () => void) {
  const first = fleet.subscribe(notify);
  const second = vault.subscribe(notify);
  return () => { first(); second(); };
}

// The provider outlives the settings dialog only within the same live
// subscription. A transient loss also retires pending retry controls.
export function OwnerFileReviewScope({ children }: { children: ReactNode }) {
  const id = useId();
  const binding = useSyncExternalStore(subscribe, owner);
  const group = useMemo(() => createFileReviews(id), [id, binding]);
  useLayoutEffect(() => {
    const stop = subscribe(() => {
      const review = group.read();
      if (owner() !== binding || (review && !fleet.getState().capabilities.includes(review.action))) group.reset();
    });
    return () => { stop(); group.reset(); };
  }, [binding, group]);
  return <Scope.Provider value={group}>{children}</Scope.Provider>;
}

export function useFileChoice(action: FileAction, disabled: boolean) {
  const group = useContext(Scope)!;
  const current = useSyncExternalStore(group.subscribe, group.read);
  const occupied = !!current && current.action !== action;
  return {
    reserve: group.reserve,
    picker: {
      id: group.id + "-" + formatId[action],
      disabled: disabled || occupied,
      "aria-disabled": blockedBy(current, action) || undefined,
      "aria-describedby": current ? group.id : undefined,
    },
  };
}

function Guide() {
  const t = useT();
  const group = useContext(Scope)!;
  const current = useSyncExternalStore(group.subscribe, group.read);
  if (!current) return null;
  const format = {
    "viewer.ownerWorkbook": "XLSX",
    "viewer.ownerWordTable": "DOCX",
    "viewer.ownerCsvRange": "CSV",
    "fs.ownerFilePair": t("orchestration.ownerFilesPair"),
  }[current.action];
  const message = current.state === "active" ? "ownerFilesActive"
    : current.state === "unconfirmed" ? "ownerFilesUnknown"
    : current.picker ? "ownerFilesDialog" : "ownerFilesClosing";
  return (
    <div className="flex flex-wrap items-center gap-2 border-t border-[var(--taomni-card-border)] pt-3">
      <p id={group.id} role={current.state === "unconfirmed" ? "alert" : "status"} data-testid="fleet-owner-file-status">
        {t(`orchestration.${message}`, { format })}
      </p>
      {current.state === "active" && (
        <Button data-testid="fleet-owner-file-current" aria-describedby={group.id} onClick={() => { if (group.read() === current) current.focus(); }}>
          {t("orchestration.ownerFilesCurrent")}
        </Button>
      )}
      {current.state === "unconfirmed" && (
        <Button data-testid="fleet-owner-file-retry" aria-describedby={group.id} onClick={(event) => {
          if (current !== group.read()) return;
          event.currentTarget.ownerDocument.getElementById(group.id + "-" + formatId[current.action])?.focus();
          current.retry();
        }}>
          {t("orchestration.ownerFilesRetry")}
        </Button>
      )}
    </div>
  );
}

export function OwnerFileGroup({ children }: { children: ReactNode }) {
  const content = <><Guide />{children}</>;
  return useContext(Scope) ? content : <OwnerFileReviewScope>{content}</OwnerFileReviewScope>;
}
