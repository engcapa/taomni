/**
 * Frozen app-exit manifests (documents and pages) used to revalidate the
 * main window's exit guard after approvals and before irreversible teardown.
 */
import { documentPathKey } from "../openFile/pathIdentity";
import { useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";
import { orderedTabs, type CoreExitPrepareResult } from "./closeProtocol";

export interface ExitDocManifestEntry {
  key: string;
  path: string;
  loaded: boolean;
  editVersion: number;
  dirty: boolean;
}

export type ExitDocManifest = ExitDocManifestEntry[];

export interface ExitPageManifestEntry {
  id: string;
  navId: number;
  kind: string;
  localPath?: string;
  documentGeneration?: number;
}

export function buildExitDocManifest(
  prepared: CoreExitPrepareResult,
  documents = useDocumentStore.getState().documents,
): ExitDocManifest {
  const seen = new Set<string>();
  const manifest: ExitDocManifest = [];
  const addPath = (path: string) => {
    const key = documentPathKey(path);
    if (seen.has(key)) return;
    seen.add(key);
    const document = documents[key];
    if (!document) {
      manifest.push({ key, path, loaded: false, editVersion: 0, dirty: false });
      return;
    }
    manifest.push({
      key,
      path,
      loaded: true,
      editVersion: document.revision,
      dirty: Boolean(document.dirty),
    });
  };
  for (const item of prepared.items) {
    if (item.local) addPath(item.local.path);
  }
  for (const window of prepared.exitWindows ?? []) {
    if (window.window !== "main") continue;
    for (const local of window.localTabs ?? []) addPath(local.path);
  }
  return manifest;
}

export function manifestStillValid(manifest: ExitDocManifest): boolean {
  const documents = useDocumentStore.getState().documents;
  for (const entry of manifest) {
    const current = documents[entry.key];
    if (!current) {
      if (entry.loaded || entry.dirty) return false;
      continue;
    }
    if (!entry.loaded) return false;
    if (Boolean(current.dirty) !== entry.dirty) return false;
    if (current.revision !== entry.editVersion) return false;
  }
  return true;
}

export interface ExitPages {
  windowLabel: string | null;
  groupId: string | null;
  leaseId: string | null;
  epoch: number;
  entries: ExitPageManifestEntry[];
}

export function buildExitPageManifest(): ExitPages | null {
  const state = useBrowserStore.getState();
  if (state.status !== "ready" || !state.snapshot) return null;
  const entries = orderedTabs(state.snapshot).map((tab) => ({
    id: tab.id,
    navId: tab.navId,
    kind: tab.kind,
    ...(tab.kind === "local" && tab.local?.path ? { localPath: tab.local.path } : {}),
    ...(tab.kind === "local" && tab.local ? { documentGeneration: tab.local.documentGeneration } : {}),
  }));
  const { windowLabel, groupId, leaseId, epoch } = state;
  return { windowLabel, groupId, leaseId, epoch, entries };
}

export function pagesStillValid(expected: ExitPages | null): boolean {
  const current = buildExitPageManifest();
  if (expected === null) return current === null;
  if (!current || current.windowLabel !== expected.windowLabel || current.leaseId !== expected.leaseId
    || current.epoch !== expected.epoch || current.groupId !== expected.groupId
    || current.entries.length !== expected.entries.length) return false;
  return current.entries.every((entry, index) => {
    const other = expected.entries[index];
    return entry.id === other.id
      && entry.navId === other.navId
      && entry.kind === other.kind
      && entry.localPath === other.localPath
      && entry.documentGeneration === other.documentGeneration;
  });
}
