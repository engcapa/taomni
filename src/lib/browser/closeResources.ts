/**
 * Tab and local-document resource helpers shared by the close and exit
 * coordinators (extracted from closeCoordinator.ts to keep modules small).
 */
import { documentPathKey } from "../openFile/pathIdentity";
import type { BrowserSnapshot, LocalDocSnapshot } from "../ipc/browser";
import { useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";
import { viewerReleaseTemp } from "../viewer";
import { orderedTabs, type BrowserCloseKind, type CoreClosePrepareResult } from "./closeProtocol";
import { resetLocalHtmlTabUiState } from "../openFile/localHtmlTransferState";
import type { DirtyBrowserDocument } from "./closePromptStore";

export function browserCloseTabIds(
  kind: BrowserCloseKind,
  anchorTabId: string | undefined,
  snapshot: BrowserSnapshot,
): string[] | null {
  const tabs = orderedTabs(snapshot);
  if (kind === "closeAll") return tabs.map((tab) => tab.id);
  if (kind === "close") {
    const tab = tabs.find((item) => item.id === anchorTabId);
    return tab ? [tab.id] : null;
  }
  const index = tabs.findIndex((item) => item.id === anchorTabId);
  if (index < 0) return null;
  if (kind === "closeOthers") return tabs.filter((_, position) => position !== index).map((tab) => tab.id);
  return tabs.slice(index + 1).map((tab) => tab.id);
}

/** Dirty local documents for a tab set (deduped by canonical path). */
export function collectDirtyLocalDocuments(
  tabIds: readonly string[],
  snapshot: BrowserSnapshot | null = useBrowserStore.getState().snapshot,
): DirtyBrowserDocument[] {
  if (!snapshot) return [];
  const wanted = new Set(tabIds);
  const documents = useDocumentStore.getState().documents;
  const seen = new Set<string>();
  const dirty: DirtyBrowserDocument[] = [];
  for (const tab of orderedTabs(snapshot)) {
    if (!wanted.has(tab.id) || tab.kind !== "local") continue;
    const local = tab.local;
    if (!local?.path) continue;
    const key = documentPathKey(local.path);
    if (seen.has(key)) continue;
    const document = documents[key];
    if (!document?.dirty) continue;
    seen.add(key);
    const readOnlyReason = local.readOnlyReason ?? document.readOnlyReason;
    dirty.push({
      tabId: tab.id,
      tabIds: [tab.id],
      path: local.path,
      key,
      name: local.name || local.path,
      editVersion: document.revision,
      readOnly: Boolean(readOnlyReason || document.readOnly),
      canSave: !readOnlyReason && !document.readOnly,
      ...(readOnlyReason ? { readOnlyReason } : {}),
      conflict: Boolean(document.external),
      source: local.source,
    });
  }
  return dirty;
}

/** One shell document snapshot per target local tab (never missing). */
export function collectLocalDocSnapshots(tabIds: readonly string[], snapshot: BrowserSnapshot): LocalDocSnapshot[] {
  const wanted = new Set(tabIds);
  const documents = useDocumentStore.getState().documents;
  const docs: LocalDocSnapshot[] = [];
  for (const tab of orderedTabs(snapshot)) {
    if (!wanted.has(tab.id) || tab.kind !== "local" || !tab.local) continue;
    const document = documents[documentPathKey(tab.local.path)];
    docs.push({
      tabId: tab.id,
      path: tab.local.path,
      editVersion: document?.revision ?? 0,
      dirty: Boolean(document?.dirty),
      readOnly: Boolean(tab.local.readOnlyReason),
      decision: "none",
    });
  }
  return docs;
}

export interface LocalTabResource {
  tabId: string;
  path: string;
  key: string;
  temporary: boolean;
  readOnly: boolean;
}

export function collectLocalResources(prepared: CoreClosePrepareResult): LocalTabResource[] {
  const resources: LocalTabResource[] = [];
  for (const item of prepared.items) {
    if (!item.local) continue;
    const temporary = item.local.source === "remote-temp" || item.local.source === "mail-attachment";
    resources.push({
      tabId: item.tabId,
      path: item.local.path,
      key: documentPathKey(item.local.path),
      temporary,
      readOnly: Boolean(item.local.readOnlyReason),
    });
  }
  return resources;
}

/**
 * Release resources for closed background local tabs. The active tab's pane
 * unmounts through LocalHtmlPane cleanup; background tabs are never rendered
 * at close time, so the coordinator releases them once no other tab still owns
 * the same canonical path.
 */
export function releaseClosedLocalResources(
  resources: readonly LocalTabResource[],
  remainingKeys: ReadonlySet<string>,
  activeTabId: string | null,
): void {
  const store = useDocumentStore.getState();
  for (const resource of resources) {
    if (resource.tabId === activeTabId || remainingKeys.has(resource.key)) continue;
    resetLocalHtmlTabUiState(resource.tabId);
    if (store.documents[resource.key]) {
      store.release(resource.path);
    } else if (resource.temporary) {
      void viewerReleaseTemp(resource.path).catch(() => undefined);
    }
  }
}

export function remainingLocalKeys(closedIds: ReadonlySet<string>, snapshot: BrowserSnapshot): Set<string> {
  const keys = new Set<string>();
  for (const tab of orderedTabs(snapshot)) {
    if (closedIds.has(tab.id) || tab.kind !== "local" || !tab.local?.path) continue;
    keys.add(documentPathKey(tab.local.path));
  }
  return keys;
}
