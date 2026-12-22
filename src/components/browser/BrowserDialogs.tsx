import { invoke } from "@tauri-apps/api/core";
import { useMemo, useState } from "react";
import { useT } from "../../lib/i18n";
import { validateWebUrl } from "../../lib/browser/url";
import type { BrowserError } from "../../lib/ipc/browser";
import {
  applyBrowserAction,
  applyBrowserLibraryOperation,
  openBrowserBookmarkDialog,
  useBrowserStore,
  type BrowserBookmarkDialogState,
} from "../../stores/browserStore";
import { Modal } from "../ui/Modal";
import { Button } from "../ui/Button";
import { emitBrowserLibraryChange } from "./bookmarks";

import { DownloadRouteDecision } from "./DownloadRouteDecision";
import { BrowserOfferPicker, forgetOfferPrompt } from "./BrowserOfferPicker";
export { BrowserOfferPicker, resetBrowserOfferPromptsForTests } from "./BrowserOfferPicker";

const EMPTY_DECISIONS: never[] = [];

function BookmarkEditorDialog({ dialog }: { dialog: BrowserBookmarkDialogState }) {
  const t = useT();
  const [title, setTitle] = useState(dialog.title);
  const [url, setUrl] = useState(dialog.url);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const close = () => {
    if (busy) return;
    openBrowserBookmarkDialog(null);
  };

  const save = async () => {
    if (busy) return;
    const trimmedTitle = title.trim();
    const trimmedUrl = url.trim();
    if (!trimmedTitle) {
      setError(t("browser.bookmarkNameRequired"));
      return;
    }
    const validated = validateWebUrl(trimmedUrl);
    if (!validated.ok) {
      setError(t("browser.bookmarkUrlInvalid"));
      return;
    }
    setBusy(true);
    setError("");
    try {
      if (dialog.mode === "edit" && dialog.bookmarkId) {
        await applyBrowserLibraryOperation({ kind: "update", id: dialog.bookmarkId, title: trimmedTitle, url: validated.url.href });
      } else {
        await applyBrowserLibraryOperation({ kind: "add", title: trimmedTitle, url: validated.url.href });
      }
      openBrowserBookmarkDialog(null);
      emitBrowserLibraryChange();
    } catch {
      setError(t("browser.bookmarkSaveFailed"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      title={t(dialog.mode === "edit" ? "browser.bookmarkEditorTitleEdit" : "browser.bookmarkEditorTitleAdd")}
      testId="browser-bookmark-dialog"
      initialFocus='[data-testid="browser-bookmark-name"]'
      onCancel={close}
      footer={(
        <>
          <Button data-testid="browser-bookmark-save" variant="primary" busy={busy} onClick={() => void save()}>
            {t("browser.save")}
          </Button>
          <Button data-testid="browser-bookmark-cancel" disabled={busy} onClick={close}>
            {t("browser.cancel")}
          </Button>
        </>
      )}
    >
      <div className="browser-dialog-form">
        <label className="browser-dialog-field">
          <span>{t("browser.bookmarkNameLabel")}</span>
          <input
            data-testid="browser-bookmark-name"
            type="text"
            value={title}
            placeholder={t("browser.bookmarkNamePlaceholder")}
            onChange={(event) => { setTitle(event.target.value); setError(""); }}
            onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing) { event.preventDefault(); void save(); } }}
          />
        </label>
        <label className="browser-dialog-field">
          <span>{t("browser.bookmarkUrlLabel")}</span>
          <input
            data-testid="browser-bookmark-url"
            type="text"
            dir="ltr"
            value={url}
            placeholder={t("browser.bookmarkUrlPlaceholder")}
            onChange={(event) => { setUrl(event.target.value); setError(""); }}
            onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing) { event.preventDefault(); void save(); } }}
          />
        </label>
        {error && <p className="browser-dialog-error" role="alert" data-testid="browser-bookmark-error">{error}</p>}
      </div>
    </Modal>
  );
}

function ClearBrowsingDataDialog() {
  const t = useT();
  const [clearRestore, setClearRestore] = useState(false);
  const [clearSiteData, setClearSiteData] = useState(false);
  const [clearDownloadRecords, setClearDownloadRecords] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [failed, setFailed] = useState<{ scope: string; error: BrowserError }[]>([]);

  const close = () => {
    if (busy) return;
    useBrowserStore.getState().setClearDialogOpen(false);
  };

  const scopeLabel = (scope: string): string => {
    switch (scope) {
      case "history": return t("browser.historyClearHistoryFailed");
      case "restore": return t("browser.historyClearRestoreFailed");
      case "siteData": return t("browser.historyClearSiteDataFailed");
      case "downloads": return t("browser.historyClearDownloadsFailed");
      default: return scope;
    }
  };

  const confirm = async () => {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const result = await applyBrowserAction({
        type: "history.clear",
        clearRestore,
        clearSiteData,
        clearDownloadRecords,
      });
      const payload = result.result as { failed?: { scope: string; error: BrowserError }[] } | undefined;
      const failures = payload?.failed ?? [];
      emitBrowserLibraryChange();
      if (failures.length > 0) {
        setFailed(failures);
      } else {
        setFailed([]);
        useBrowserStore.getState().setClearDialogOpen(false);
      }
    } catch {
      setError(t("browser.historyClearFailed"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      title={t("browser.historyClearTitle")}
      testId="browser-clear-dialog"
      initialFocus='[data-testid="browser-clear-cancel"]'
      onCancel={close}
      footer={(
        <>
          {failed.length > 0 && (
            <Button data-testid="browser-clear-retry" busy={busy} onClick={() => void confirm()}>
              {t("browser.historyClearRetry")}
            </Button>
          )}
          <Button data-testid="browser-clear-confirm" variant="danger" busy={busy} onClick={() => void confirm()}>
            {t("browser.historyClearConfirm")}
          </Button>
          <Button data-testid="browser-clear-cancel" variant="primary" disabled={busy} onClick={close}>
            {t("browser.historyClearCancel")}
          </Button>
        </>
      )}
    >
      <p className="browser-dialog-note">{t("browser.historyClearBody")}</p>
      <div className="browser-dialog-choices">
        <label className="browser-dialog-choice">
          <input type="checkbox" data-testid="browser-clear-history" checked disabled readOnly />
          <span>
            {t("browser.historyClearHistory")}
            <span className="browser-dialog-choice-hint">{t("browser.historyClearHistoryHint")}</span>
          </span>
        </label>
        <label className="browser-dialog-choice">
          <input
            type="checkbox"
            data-testid="browser-clear-restore"
            checked={clearRestore}
            onChange={(event) => setClearRestore(event.target.checked)}
          />
          <span>
            {t("browser.historyClearRestore")}
            <span className="browser-dialog-choice-hint">{t("browser.historyClearRestoreHint")}</span>
          </span>
        </label>
        <label className="browser-dialog-choice">
          <input
            type="checkbox"
            data-testid="browser-clear-site-data"
            checked={clearSiteData}
            onChange={(event) => setClearSiteData(event.target.checked)}
          />
          <span>
            {t("browser.historyClearSiteData")}
            <span className="browser-dialog-choice-hint">{t("browser.historyClearSiteDataHint")}</span>
          </span>
        </label>
        <label className="browser-dialog-choice">
          <input
            type="checkbox"
            data-testid="browser-clear-downloads"
            checked={clearDownloadRecords}
            onChange={(event) => setClearDownloadRecords(event.target.checked)}
          />
          <span>
            {t("browser.historyClearDownloads")}
            <span className="browser-dialog-choice-hint">{t("browser.historyClearDownloadsHint")}</span>
          </span>
        </label>
      </div>
      {failed.length > 0 && (
        <div role="alert" data-testid="browser-clear-failed">
          <p className="browser-dialog-error">{t("browser.historyClearPartial")}</p>
          <ul className="browser-dialog-partial">
            {failed.map((item) => <li key={item.scope}>{scopeLabel(item.scope)}</li>)}
          </ul>
        </div>
      )}
      {error && <p className="browser-dialog-error" role="alert" data-testid="browser-clear-error">{error}</p>}
    </Modal>
  );
}

function OverwriteDecisionDialog() {
  const t = useT();
  const decisions = useBrowserStore((s) => s.snapshot?.decisions ?? EMPTY_DECISIONS);
  const offerList = useBrowserStore((s) => s.snapshot?.offers);
  const decision = useMemo(() => decisions.find(item => ["route", "overwrite", "risk", "publish-target"].includes(item.kind)), [decisions]);
  const [busy, setBusy] = useState<"overwrite" | "keep" | "cancel" | "keep-both" | "allow-once" | "save-here" | null>(null);
  const [error, setError] = useState("");

  if (!decision || decision.kind === "route") return null;
  const risk = decision.kind === "risk";
  const offer = offerList?.find((o) => o.offerId === decision.offerId);
  const publish = decision.kind === "publish-target";
  const newTarget = publish && decision.messageCode === "publish-new-target";
  const unavailable = decision.messageCode === "target-unavailable";
  const reserved = unavailable || decision.messageCode === "target-reserved";

  const answer = async (choice: "overwrite" | "keep" | "cancel" | "keep-both" | "allow-once" | "save-here") => {
    if (busy) return;
    setBusy(choice);
    setError("");
    try {
      if (publish && choice === "keep") {
        const {leaseId,epoch} = useBrowserStore.getState();
        await invoke("browser_download_pick_path", {decisionId:decision.decisionId,leaseId,epoch,language:document.documentElement.lang.toLowerCase().startsWith("zh")?"zh":"en"});
        return;
      }
      await applyBrowserAction({ type: "download.answer", decisionId: decision.decisionId, choice });
      if (choice === "keep") forgetOfferPrompt(decision.offerId);
    } catch {
      setError(t("browser.downloadAnswerFailed"));
    } finally {
      setBusy(null);
    }
  };

  return (
    <Modal
      title={t(risk ? "browser.downloadRiskTitle" : "browser.downloadOverwriteTitle")}
      testId={risk ? "browser-download-risk-dialog" : "browser-overwrite-dialog"}
      initialFocus='[data-testid="browser-overwrite-cancel"]'
      onCancel={() => { if (!busy) void answer("cancel"); }}
      footer={(
        <>
          {risk ? (
            <Button data-testid="browser-download-risk-allow" variant="danger" disabled={busy !== null} onClick={() => void answer("allow-once")}>
              {t("browser.downloadRiskAllow")}
            </Button>
          ) : <>
          <Button data-testid="browser-keep-both" disabled={busy !== null} onClick={() => void answer("keep-both")}>{t("browser.downloadKeepBoth")}</Button>
          <Button data-testid="browser-overwrite-replace" variant={newTarget ? "default" : "danger"} busy={busy === "overwrite" || busy === "save-here"} disabled={busy !== null || reserved} onClick={() => void answer(newTarget ? "save-here" : "overwrite")}>
            {t(newTarget ? "browser.downloadPublishSave" : "browser.downloadOverwriteReplace")}
          </Button>
          </>}
          <Button data-testid="browser-overwrite-keep" busy={busy === "keep"} disabled={busy !== null} onClick={() => void answer("keep")}>
            {t("browser.downloadOverwriteKeep")}
          </Button>
          <Button data-testid="browser-overwrite-cancel" variant="primary" busy={busy === "cancel"} disabled={busy !== null} onClick={() => void answer("cancel")}>
            {t("browser.downloadOverwriteCancel")}
          </Button>
        </>
      )}
    >
      <p className="browser-dialog-note">
        {t(risk ? (decision.messageCode === "download-low-space" ? "browser.downloadLowSpaceBody" : decision.messageCode === "download-risk-low-space" ? "browser.downloadRiskLowSpaceBody" : decision.messageCode === "download-type-mismatch" ? "browser.downloadMismatchBody" : "browser.downloadRiskBody")
          : newTarget ? "browser.downloadPublishReview" : unavailable ? "browser.downloadUnsafeTarget" : reserved ? "browser.downloadReservedBody" : decision.messageCode === "target-changed" ? "browser.downloadChangedBody" : "browser.downloadOverwriteBody",
          { name: decision.fileName ?? decision.targetPath ?? "" })}
      </p>
      {publish && decision.warningCode && <p role="note">{t(decision.warningCode === "download-low-space" ? "browser.downloadLowSpaceBody" : decision.warningCode === "download-risk-low-space" ? "browser.downloadRiskLowSpaceBody" : decision.warningCode === "download-type-mismatch" ? "browser.downloadMismatchBody" : "browser.downloadRiskBody",{name:decision.fileName??""})}</p>}
      {offer?.sourceOrigin && <p className="browser-dialog-note"><bdi dir="ltr">{offer.sourceOrigin}</bdi>{offer.mime ? ` · ${offer.mime}` : ""}</p>}
      {decision.targetPath && (
        <p className="browser-dialog-note"><bdi dir="ltr">{decision.targetPath}</bdi></p>
      )}
      {error && <p className="browser-dialog-error" role="alert" data-testid="browser-overwrite-error">{error}</p>}
    </Modal>
  );
}

/** Dialog host for the browser surface: bookmark editor, data clear, overwrite. */
export function BrowserDialogs() {
  const bookmarkDialog = useBrowserStore((s) => s.bookmarkDialog);
  const clearDialogOpen = useBrowserStore((s) => s.clearDialogOpen);
  return (
    <>
      <BrowserOfferPicker />
      {bookmarkDialog && <BookmarkEditorDialog key={`${bookmarkDialog.mode}:${bookmarkDialog.bookmarkId ?? bookmarkDialog.url}`} dialog={bookmarkDialog} />}
      {clearDialogOpen && <ClearBrowsingDataDialog />}
      <OverwriteDecisionDialog />
      <DownloadRouteDecision />
    </>
  );
}
