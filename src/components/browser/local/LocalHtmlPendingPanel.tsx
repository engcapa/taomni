import { useCallback, useRef, useState, useSyncExternalStore } from "react";
import { FileCode2, FolderOpen, ShieldAlert, X } from "lucide-react";
import { useT } from "../../../lib/i18n";
import {
  PENDING_LOCAL_HTML_EVENT, PENDING_LOCAL_HTML_KEY, readPendingLocalHtml, removePendingLocalHtml,
  type PendingLocalHtmlRef,
} from "../../../lib/openFile/localHtmlRecovery";
import { openOfflineHtml } from "../../../lib/openFile/offlineHtml";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import { selectFilePath } from "../../../lib/ipc/files";
import { Button } from "../../ui/Button";

const listeners = new Set<() => void>();
function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  const onStorage = (event: StorageEvent) => { if (event.key === PENDING_LOCAL_HTML_KEY || event.key === null) listener(); };
  const onPending = () => listener();
  window.addEventListener("storage", onStorage);
  window.addEventListener(PENDING_LOCAL_HTML_EVENT, onPending);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", onStorage);
    window.removeEventListener(PENDING_LOCAL_HTML_EVENT, onPending);
  };
}
function pendingVersion(): string {
  try { return localStorage.getItem(PENDING_LOCAL_HTML_KEY) ?? ""; } catch { return ""; }
}

/** Reactive pending local references converted from legacy HTML preview records. */
export function usePendingLocalHtml(): PendingLocalHtmlRef[] {
  useSyncExternalStore(subscribe, pendingVersion, () => "");
  return readPendingLocalHtml();
}

export function usePendingLocalHtmlCount(): number {
  return usePendingLocalHtml().length;
}

/**
 * Explicit reopen cards for legacy HTML tabs that were converted into pending
 * local references. Each card grants and opens only when the user clicks it;
 * no script, request or grant happens on mount.
 */
export function LocalHtmlPendingPanel({ onOpened }: { onOpened?: (tabId: string) => void } = {}) {
  const t = useT();
  const pending = usePendingLocalHtml();
  const [busy, setBusy] = useState<string | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const opening = useRef(false);

  const open = useCallback(async (ref: PendingLocalHtmlRef, targetPath = ref.path) => {
    if (opening.current) return;
    opening.current = true;
    setBusy(ref.docKey);
    setErrors((current) => { const next = { ...current }; delete next[ref.docKey]; return next; });
    try {
      const stillCurrent = () => readPendingLocalHtml().some(item =>
        item.docKey === ref.docKey && item.path === ref.path && item.addedAt === ref.addedAt &&
        item.source === ref.source && item.readOnlyReason === ref.readOnlyReason);
      if (!stillCurrent()) return;
      const outcome = await openOfflineHtml({
        documentKey: documentPathKey(targetPath),
        path: targetPath,
        originalPath: ref.path,
        source: ref.source,
        readOnlyReason: ref.readOnlyReason,
        stillCurrent,
        // A document key can exceed the IPC limit and is stable across retries.
        // Each explicit attempt uses a different grant and replay identity.
        requestId: `pending-${crypto.randomUUID()}`,
      });
      if (outcome.kind === "opened" || outcome.kind === "reused") {
        if (!stillCurrent()) return;
        removePendingLocalHtml(ref.docKey);
        if (outcome.ownerId && !outcome.elsewhere) onOpened?.(outcome.ownerId);
      } else if (outcome.kind === "failed") {
        setErrors((current) => ({ ...current, [ref.docKey]: outcome.detail }));
      }
    } catch (cause) {
      setErrors((current) => ({ ...current, [ref.docKey]: cause instanceof Error ? cause.message : String(cause) }));
    } finally {
      opening.current = false;
      setBusy(null);
    }
  }, [onOpened]);

  const relocate = useCallback(async (ref: PendingLocalHtmlRef) => {
    let picked: string | null = null;
    try { picked = await selectFilePath(ref.path); } catch { picked = null; }
    if (picked) await open(ref, picked);
  }, [open]);

  if (!pending.length) return null;
  return (
    <section className="html-pending-list" data-testid="html-pending-list" aria-label={t("html.restoreCardTitle")}>
      <div className="html-pending-title">{t("html.restoreCardTitle")}</div>
      {pending.map((ref) => (
        <div key={ref.docKey} className="html-pending-card" data-testid="html-pending-card" data-doc-key={ref.docKey}>
          <FileCode2 aria-hidden="true" className="size-4" />
          <div className="html-pending-info">
            <div className="html-pending-name">{ref.name}{ref.readOnlyReason ? ` · ${t("html.readOnly")}` : ""}</div>
            <div className="html-pending-path" data-testid="html-pending-path" title={ref.path}>{ref.path}</div>
            {errors[ref.docKey] && <div className="html-pending-error" role="alert" data-testid="html-pending-error">{errors[ref.docKey]}</div>}
          </div>
          <div className="html-pending-actions">
            <Button className="fv-button" data-testid="html-pending-open" disabled={!!busy} busy={busy === ref.docKey} onClick={() => void open(ref)}>
              <ShieldAlert aria-hidden="true" className="size-3.5" />{t("html.restoreOpen")}
            </Button>
            <Button className="fv-button" data-testid="html-pending-relocate" disabled={!!busy} onClick={() => void relocate(ref)}>
              <FolderOpen aria-hidden="true" className="size-3.5" />{t("html.relocate")}
            </Button>
            <Button className="fv-button" data-testid="html-pending-remove" disabled={!!busy} onClick={() => removePendingLocalHtml(ref.docKey)}>
              <X aria-hidden="true" className="size-3.5" />{t("html.restoreRemove")}
            </Button>
          </div>
        </div>
      ))}
    </section>
  );
}
