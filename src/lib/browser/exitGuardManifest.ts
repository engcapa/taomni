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

export function buildExitDocManifest(prepared: CoreExitPrepareResult): ExitDocManifest {
  const documents = useDocumentStore.getState().documents;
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
    for (const local of window.localTabs ?? []) addPath(local.path);
  }
  return manifest;
}

export function manifestStillValid(manifest: ExitDocManifest): boolean {
  const documents = useDocumentStore.getState().documents;
  const expectedKeys = new Set<string>();
  for (const entry of manifest) {
    expectedKeys.add(entry.key);
    const current = documents[entry.key];
    if (!current) {
      if (entry.loaded || entry.dirty) return false;
      continue;
    }
    if (!entry.loaded) return false;
    if (Boolean(current.dirty) !== entry.dirty) return false;
    if (current.revision !== entry.editVersion) return false;
  }
  // Bidirectional comparison: a newly loaded dirty document on any path not in
  // the frozen manifest must also invalidate the guard.
  for (const [key, document] of Object.entries(documents)) {
    if (!expectedKeys.has(key) && document.dirty) return false;
  }
  return true;
}

export function buildExitPageManifest(): ExitPageManifestEntry[] | null {
  const state = useBrowserStore.getState();
  if (state.status !== "ready" || !state.snapshot) return null;
  return orderedTabs(state.snapshot).map((tab) => ({
    id: tab.id,
    navId: tab.navId,
    kind: tab.kind,
    ...(tab.kind === "local" && tab.local?.path ? { localPath: tab.local.path } : {}),
    ...(tab.kind === "local" && tab.local ? { documentGeneration: tab.local.documentGeneration } : {}),
  }));
}

export function pagesStillValid(expected: ExitPageManifestEntry[] | null): boolean {
  const current = buildExitPageManifest();
  if (expected === null) return current === null;
  if (current === null || current.length !== expected.length) return false;
  return current.every((entry, index) => {
    const other = expected[index];
    return entry.id === other.id
      && entry.navId === other.navId
      && entry.kind === other.kind
      && entry.localPath === other.localPath
      && entry.documentGeneration === other.documentGeneration;
  });
}
