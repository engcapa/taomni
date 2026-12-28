import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { FileCode2, FolderOpen, ShieldAlert, X } from "lucide-react";
import { useT } from "../../../lib/i18n";
import {
  PENDING_LOCAL_HTML_EVENT, PENDING_LOCAL_HTML_KEY, readPendingLocalHtml, removePendingLocalHtml,
  type PendingLocalHtmlRef,
} from "../../../lib/openFile/localHtmlRecovery";
import { openLocalHtml } from "../../../lib/browser/openLocalHtml";
import { ensureLegacyHtmlPreferencesMigrated } from "../../../lib/browser/localHtmlPreferences";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import { selectFilePath } from "../../../lib/ipc/files";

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
  // Entering the browser (new-tab page hosts this panel) is one of the
  // one-time legacy preference migration triggers; it is idempotent and
  // concurrency-safe, and a failure stays visible in the settings notice.
  useEffect(() => { void ensureLegacyHtmlPreferencesMigrated().catch(() => undefined); }, []);

  const open = useCallback(async (ref: PendingLocalHtmlRef, targetPath = ref.path) => {
    if (busy) return;
    setBusy(ref.docKey);
    setErrors((current) => { const next = { ...current }; delete next[ref.docKey]; return next; });
    try {
      const outcome = await openLocalHtml({
        documentKey: documentPathKey(targetPath),
        path: targetPath,
        originalPath: ref.path,
        source: ref.source,
        readOnlyReason: ref.readOnlyReason,
        // A document key can exceed the IPC limit and is stable across retries.
        // Each explicit attempt uses a different grant and replay identity.
        requestId: `pending-${crypto.randomUUID()}`,
      });
      if (outcome.kind === "opened" || outcome.kind === "reused") {
        removePendingLocalHtml(ref.docKey);
        if (outcome.tabId) onOpened?.(outcome.tabId);
      } else if (outcome.kind === "failed") {
        setErrors((current) => ({ ...current, [ref.docKey]: outcome.detail }));
      }
    } catch (cause) {
      setErrors((current) => ({ ...current, [ref.docKey]: cause instanceof Error ? cause.message : String(cause) }));
    } finally {
      setBusy(null);
    }
  }, [busy, onOpened]);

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
            <button type="button" className="fv-button" data-testid="html-pending-open" disabled={busy === ref.docKey} onClick={() => void open(ref)}>
              <ShieldAlert />{t("html.restoreOpen")}
            </button>
            <button type="button" className="fv-button" data-testid="html-pending-relocate" disabled={busy === ref.docKey} onClick={() => void relocate(ref)}>
              <FolderOpen />{t("html.relocate")}
            </button>
            <button type="button" className="fv-button" data-testid="html-pending-remove" disabled={busy === ref.docKey} onClick={() => removePendingLocalHtml(ref.docKey)}>
              <X />{t("html.restoreRemove")}
            </button>
          </div>
        </div>
      ))}
    </section>
  );
}
