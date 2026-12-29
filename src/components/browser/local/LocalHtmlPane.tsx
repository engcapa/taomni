import { useCallback, useEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { documentPathKey } from "../../../lib/openFile/pathIdentity";
import {
  browserErrorMessage, browserPreferencesRead, toBrowserError, type BrowserTab,
} from "../../../lib/ipc/browser";
import { applyBrowserAction, useBrowserStore } from "../../../stores/browserStore";
import { useDocumentStore } from "../../../stores/documentStore";
import { useT } from "../../../lib/i18n";
import { openWebLink, getDefaultLinkTarget, refreshDefaultLinkTarget } from "../../../lib/webLinks/openWebLink";
import { localHtmlErrorDetail } from "../../../lib/browser/openLocalHtml";
import { consumeLocalHtmlTransferRetention, resetLocalHtmlTabUiState } from "../../../lib/openFile/localHtmlTransferState";
import { onBrowserUiEvent } from "../browserCommands";
import { BROWSER_PREFERENCES_CHANGED_EVENT } from "../../../lib/settingsNavigation";
import { LocalHtmlDocument, type LocalHtmlControlState } from "../../viewer/localHtml/LocalHtmlDocument";
import { LocalHtmlNeedsOpen } from "./LocalHtmlNeedsOpen";
import { LocalNetworkAccess } from "./LocalNetworkAccess";
import { LocalProjectAccess } from "./LocalProjectAccess";

const linkProvider = {
  openWebLink,
  getDefaultLinkTarget: (): "internal" | "system" => getDefaultLinkTarget() === "system" ? "system" : "internal",
  allowInternal: true,
};

export interface LocalHtmlPaneProps {
  tab: BrowserTab;
  active: boolean;
}

/**
 * Browser local HTML tab. Restored/transferred tabs without an active preview
 * show an explicit reopen card; opening, saving, networking and external links
 * are all parent-window decisions and never inherited from the page.
 */
export function LocalHtmlPane({ tab, active }: LocalHtmlPaneProps) {
  const local = tab.local;
  if (!local || local.needsOpen) return <LocalHtmlNeedsOpen tab={tab} active={active} />;
  return <LocalHtmlContent key={tab.id} tab={tab} active={active} />;
}

function LocalHtmlContent({ tab, active }: LocalHtmlPaneProps) {
  const local = tab.local!;
  const path = local.path;
  const docKey = documentPathKey(path);
  const source = local.source ?? "local";
  const readOnlyReason = local.readOnlyReason;
  const temporary = source === "remote-temp" || source === "mail-attachment";
  const readOnly = Boolean(readOnlyReason);
  const [transferLocked, setTransferLocked] = useState(false);
  const listenSave = useCallback((listener: () => void) => onBrowserUiEvent(event => {
    if (event.type === "localSave" && (!event.tabId || event.tabId === tab.id)) listener();
  }), [tab.id]);

  // R05: block source edits while a transfer containing this tab is in flight.
  useEffect(() => {
    const sync = () => setTransferLocked(Boolean(useBrowserStore.getState().transfer?.tabIds.includes(tab.id)));
    sync();
    return useBrowserStore.subscribe(sync);
  }, [tab.id]);
  // Release the in-memory draft (and a temporary copy) only once the live
  // snapshot proves this tab is really gone. Unmounting because the surface
  // left browser mode, a window merge or a transfer keeps tabs alive in Core,
  // so drafts, view state and temporary copies must survive for the next owner.
  const hosts = useRef(new Map<string, number>());
  useEffect(() => {
    const counts = hosts.current;
    counts.set(docKey, (counts.get(docKey) ?? 0) + 1);
    return () => {
      counts.set(docKey, (counts.get(docKey) ?? 1) - 1);
      queueMicrotask(() => {
        if (counts.get(docKey) !== 0) return;
        counts.delete(docKey);
        const state = useBrowserStore.getState() as {
          status?: string;
          snapshot?: { group: { tabs: { id: string; kind?: string; local?: { path?: string } }[] } } | null;
        };
        if (!state.snapshot || (typeof state.status === "string" && state.status !== "ready")) return;
        const tabs = state.snapshot.group.tabs;
        if (tabs.some((item) => item.id === tab.id)) return;
        const stillReferenced = tabs.some((item) =>
          item.kind === "local" && !!item.local?.path && documentPathKey(item.local.path) === docKey);
        if (stillReferenced) return;
        // Closing the tab drops its transient console/history/device state.
        resetLocalHtmlTabUiState(tab.id);
        const transferred = consumeLocalHtmlTransferRetention(tab.id, path);
        // A transferred read-only/temporary tab keeps its source copy for the
        // target window; only the last owner releases it.
        if (transferred && (temporary || readOnly)) return;
        const store = useDocumentStore.getState();
        if (store.documents[docKey]) store.release(path);
        else if (temporary) void import("../../../lib/viewer").then((mod) => mod.viewerReleaseTemp(path)).catch(() => undefined);
      });
    };
  }, [docKey, path, readOnly, tab.id, temporary]);

  useEffect(() => { void refreshDefaultLinkTarget().catch(() => undefined); }, []);

  return (
    <LocalHtmlDocument
      id={tab.id}
      generation={local.documentGeneration}
      active={active}
      path={path}
      source={source}
      readOnlyReason={readOnlyReason}
      transferLocked={transferLocked}
      preview={local.preview}
      allowScripts={local.allowScripts}
      loadError={tab.phase === "failed" && tab.error && !local.preview ? localHtmlErrorDetail(tab.error).detail : ""}
      invalidSession={localHtmlErrorDetail("INVALID_URL").detail}
      rootIdentity={local.preview?.project?.id}
      links={linkProvider}
      reload={() => applyBrowserAction({ type: "local.reload", tabId: tab.id })}
      describeFailure={cause => {
        const error = toBrowserError(cause);
        return { message: browserErrorMessage(error), retryable: error.retryable };
      }}
      listenSave={listenSave}
      renderAccess={controls => <BrowserLocalAccess {...controls} tab={tab} temporary={temporary} />}
    />
  );
}

function BrowserLocalAccess({
  tab, temporary, busy, loading, runAction, clearConsole,
}: LocalHtmlControlState & { tab: BrowserTab; temporary: boolean }) {
  const t = useT();
  const local = tab.local!;
  const preview = local.preview;
  const policyRevision = useRef(0);
  const allowNetwork = preview?.allowNetwork ?? local.allowNetwork;
  const proxyMode = preview?.proxyMode ?? local.proxyMode ?? "app";
  const allowScripts = local.allowScripts;
  useEffect(() => {
    const onPolicy = () => { policyRevision.current += 1; };
    window.addEventListener(BROWSER_PREFERENCES_CHANGED_EVENT, onPolicy);
    return () => window.removeEventListener(BROWSER_PREFERENCES_CHANGED_EVENT, onPolicy);
  }, []);

  const networkErrorMessage = useCallback((cause: unknown): string => {
    const error = toBrowserError(cause);
    const detail = browserErrorMessage(error);
    if (error.code === "PROXY_FAILED") return `${t("html.proxyFailed")}${detail && detail !== error.code ? ` (${detail})` : ""}`;
    if (error.code === "POLICY_DENIED") return `${t("html.networkDenied")}${detail && detail !== error.code ? ` (${detail})` : ""}`;
    return detail && detail !== error.code ? detail : t("html.errorGeneric");
  }, [t]);

  const changeNetwork = useCallback((allow: boolean) => {
    void runAction("network", async (current) => {
      if (allow) {
        const revision = policyRevision.current;
        // Always read committed policy on a new gesture or explicit retry.
        // If reading fails the parent must ask before any legacy dispatch.
        let ask = true;
        try {
          const preferences = await browserPreferencesRead();
          ask = preferences.localHtml.networkPolicy !== "block";
        } catch { /* Keep the conservative confirmation. */ }
        if (!current() || revision !== policyRevision.current) return;
        if (ask && !await confirmAppDialog({ danger: true, message: t("html.networkAllowConfirm") })) return;
        if (!current() || revision !== policyRevision.current) return;
      }
      clearConsole();
      await applyBrowserAction({ type: "local.network", tabId: tab.id, allow });
    }, (cause) => ({ message: networkErrorMessage(cause), retryable: toBrowserError(cause).retryable }));
  }, [networkErrorMessage, clearConsole, runAction, t, tab.id]);

  const proxyLabel = proxyMode === "custom" ? t("html.networkProxyCustom")
    : proxyMode === "none" ? t("html.networkProxyNone") : t("html.networkProxyApp");
  return (
    <>
      <div className={`fv-banner html-network-banner${allowNetwork ? " network-allowed" : ""}`} data-testid="html-network-banner" role="status">
        <span>
          {allowNetwork ? t("html.networkAllowed") : t("html.networkBlocked")}
          {allowNetwork && (
            <span data-testid="html-network-proxy" data-proxy-mode={proxyMode}> · {proxyLabel}</span>
          )}
          <span className="html-script-policy"> · {allowScripts ? t("html.scriptsOn") : t("html.scriptsOff")}</span>
        </span>
        <span className="fv-spacer" />
        {!allowNetwork && <button type="button" className="fv-button" data-testid="html-network-allow" disabled={busy || loading} onClick={() => void changeNetwork(true)}>{t("html.networkAllow")}</button>}
        {allowNetwork && <button type="button" className="fv-button" data-testid="html-network-block" disabled={busy} onClick={() => void changeNetwork(false)}>{t("html.networkBlock")}</button>}
      </div>
      {allowNetwork && <LocalNetworkAccess key={preview?.token} tabId={tab.id} token={preview?.token} temporary={temporary} origin={preview?.developmentOrigin} />}
      <LocalProjectAccess tabId={tab.id} token={preview?.token} temporary={temporary} project={preview?.project} />
    </>
  );
}
