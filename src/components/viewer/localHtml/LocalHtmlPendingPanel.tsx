import { useCallback, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { FileCode2, FolderOpen, ShieldAlert, X } from "lucide-react";
import { useT } from "../../../lib/i18n";
import {
  readPendingLocalHtml, removePendingLocalHtml,
  type PendingLocalHtmlRef,
} from "../../../lib/openFile/localHtmlRecovery";
import { openOfflineHtml } from "../../../lib/openFile/offlineHtml";
import { pendingHtmlVersion, subscribePendingHtml } from "../../../lib/openFile/pendingHtmlChanges";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import { selectFilePath } from "../../../lib/ipc/files";
import { Button } from "../../ui/Button";

/** Reactive pending local references converted from legacy HTML preview records. */
function usePendingLocalHtml(): PendingLocalHtmlRef[] {
  const version = useSyncExternalStore(subscribePendingHtml, pendingHtmlVersion, () => "");
  return useMemo(() => readPendingLocalHtml(), [version]);
}

/**
 * Explicit reopen cards for legacy HTML tabs that were converted into pending
 * local references. Each card grants and opens only when the user clicks it;
 * no script, request or grant happens on mount.
 */
export function LocalHtmlPendingPanel({ onOpened, beginSelection, expanded = true }: {
  onOpened?: (tabId: string) => void;
  beginSelection?: () => AbortSignal;
  expanded?: boolean;
} = {}) {
  const t = useT();
  const pending = usePendingLocalHtml();
  const [busy, setBusy] = useState<{ key: string; relocate: boolean } | null>(null);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const opening = useRef(false);

  const open = useCallback(async (ref: PendingLocalHtmlRef, relocate = false) => {
    if (opening.current) return;
    const signal = beginSelection?.();
    if (signal?.aborted) return;
    opening.current = true;
    setBusy({ key: ref.docKey, relocate });
    setErrors((current) => { const next = { ...current }; delete next[ref.docKey]; return next; });
    const stillCurrent = () => !signal?.aborted && readPendingLocalHtml().some(item =>
      item.docKey === ref.docKey && item.path === ref.path && item.addedAt === ref.addedAt &&
      item.source === ref.source && item.readOnlyReason === ref.readOnlyReason);
    try {
      if (!stillCurrent()) return;
      const targetPath = relocate ? await selectFilePath(ref.path) : ref.path;
      if (!targetPath || !stillCurrent()) return;
      const outcome = await openOfflineHtml({
        documentKey: documentPathKey(targetPath),
        path: targetPath,
        originalPath: ref.path,
        source: ref.source,
        readOnlyReason: ref.readOnlyReason,
        signal,
        stillCurrent,
        // A document key can exceed the IPC limit and is stable across retries.
        // Each explicit attempt uses a different grant and replay identity.
        requestId: `pending-${crypto.randomUUID()}`,
      });
      if (!stillCurrent()) return;
      if (outcome.kind === "opened" || outcome.kind === "reused") {
        removePendingLocalHtml(ref.docKey);
        if (outcome.ownerId && !outcome.elsewhere) onOpened?.(outcome.ownerId);
      } else if (outcome.kind === "failed") {
        setErrors((current) => ({ ...current, [ref.docKey]: outcome.detail }));
      }
    } catch {
      if (stillCurrent()) setErrors((current) => ({ ...current, [ref.docKey]: t("html.errorGeneric") }));
    } finally {
      opening.current = false;
      setBusy(null);
    }
  }, [onOpened, beginSelection, t]);

  // Collapsing the list hides every path and keeps the one in-flight
  // selection. A quick reopen must not start a second picker or grant.
  if (!expanded || !pending.length) return null;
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
            <Button data-testid="html-pending-open" disabled={!!busy}
              busy={busy?.key === ref.docKey && !busy.relocate} onClick={() => void open(ref)}>
              <ShieldAlert aria-hidden="true" className="size-3.5" />{t("html.restoreOpen")}
            </Button>
            <Button data-testid="html-pending-relocate" disabled={!!busy}
              busy={busy?.key === ref.docKey && busy.relocate} onClick={() => void open(ref, true)}>
              <FolderOpen aria-hidden="true" className="size-3.5" />{t("html.relocate")}
            </Button>
            <Button data-testid="html-pending-remove" disabled={!!busy} onClick={() => removePendingLocalHtml(ref.docKey)}>
              <X aria-hidden="true" className="size-3.5" />{t("html.restoreRemove")}
            </Button>
          </div>
        </div>
      ))}
    </section>
  );
}
