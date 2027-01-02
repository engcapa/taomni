import { storageActivity } from "./storageSignals";
import { invoke } from "@tauri-apps/api/core";
import type { AuthorizationSession, BackupTarget } from "./remoteBackup";

export type StorageProxy = BackupTarget["proxy"];
export type Protection = "encrypted" | "original";
export type Change = { kind: "move" | "remove" | "save" } | { kind: "resolve" | "restore"; from: string };
export interface Space { id: string; managed?: string | null; connection: string; folder: string; protection: Protection; available: boolean; automatic?: boolean }
export type DatasetKind = "notes" | "totp";
export interface Dataset { id: string; managed?: string | null; folder?: string; connection: string; kind: DatasetKind; available: boolean; confirmed?: boolean; automatic?: boolean; recovering?: boolean }
export interface SyncReview {
  proof: string;
  local: number;
  excluded: number;
  additions: number;
  updates: number;
  deletions: number;
  removals: number;
  uploads: number;
  mergedBodies?: number;
  snapshotCount?: number;
  deferred?: number;
  tagConflict?: boolean;
  conflicts: { label: string; base?: string; field: string; options: string[]; sources: (string | null)[] }[];
}
export interface Inventory { notes: number; totp: number | null; excluded: number | null; error: string | null }
export interface Snapshot { version: string; created: number | null; current: boolean }
export interface Timeline { total: number; versions: Snapshot[] }
export interface SyncPlan { id: string; review: SyncReview }
export interface Approval { proof: string; choices: Record<number, number> }
export type SyncAction =
  | { op: "code"; dataset: DatasetKind }
  | { op: "bind"; dataset: DatasetKind; connection: string; folder: string; create: boolean; code: string; password: string | null }
  | { op: "review"; id: string; approval: Approval | null }
  | { op: "history"; id: string; offset: number }
  | { op: "restore"; id: string; version: string; proof: string | null }
  | { op: "automatic"; id: string; enabled: boolean }
  | { op: "leave"; id: string };
export interface StorageHealth {
  pending: number;
  conflicts: number;
  error: string | null;
  heads: string[];
  checkedAt?: number;
  lastSyncedAt?: number;
  linked?: number;
  linkErrors?: Record<string, string>;
}
export interface LocalStore {
  id: string;
  connection: string;
  folder: string;
  parent: string;
  device: string;
  generation: number;
  revision: number;
  bound: boolean;
}
export interface StorageStatus {
  providers?: import("./storageProviders").ProviderDescriptor[];
  stores?: LocalStore[];
  health?: Record<string, StorageHealth>;
  datasets?: Dataset[];
  spaces: Space[];
  connections: { providerId?: string; id: string; label: string; account: string; registered: boolean; detached?: boolean }[];
  proxy: StorageProxy;
  active: { id: string; sourceId?: string | null; purpose?: "probe" | "sync" | "transfer" | "foreground"; task?: string | null; background?: boolean; phase: string; done: number; total: number | null } | null;
}
export interface Revision {
  id: string;
  object: string;
  path: string;
  parents: string[];
  size: number | null;
  created: number;
  writer: string;
  deleted: boolean;
  change: Change;
  queued?: boolean;
}
export interface LocalLink { object: string; version: string; path: string; staged?: string | null }
export interface FileIndex { heads: Revision[]; pending: Revision[]; offline?: boolean; links?: LocalLink[] }
export interface ProbeReport {
  sameFile: boolean;
  distinctVersions: boolean;
  historicalBytes: boolean;
  currentUnchanged: boolean;
}
export interface Folder { name: string; token: string }
export type FileAction =
  | { kind: "import"; link?: boolean; object: string | null; path: string; parents: string[] }
  | { kind: "link"; object: string; version: string; existing: boolean }
  | { kind: "unlink"; object: string }
  | { kind: "export"; object: string; version: string }
  | { kind: "update"; object: string; change: Change; path: string; parents: string[] }
  | { kind: "stopDownload" | "retry" | "discard" | "exportPending"; operation: string }
  | { kind: "leave" };
export type EditorQuery =
  | { kind: "readText"; task: string; object: string; version: string }
  | { kind: "saveText"; task: string; object: string | null; base: string | null; path: string; text: string };
type Query = FileAction | EditorQuery | { kind: "downloads" } | { kind: "list" | "pending" } | { kind: "history"; object: string; offset: number } | { kind: "probe"; multipart: boolean };
function request<T>(value: Record<string, unknown>) {
  const action = value.action as { kind?: string; op?: string; approval?: unknown; proof?: string | null } | undefined;
  const wake = value.kind === "space"
    ? !["readText", "downloads", "pending", "list", "history", "probe", "exportPending"].includes(action?.kind ?? "")
    : value.kind === "dataset"
      ? action?.op !== "code" && action?.op !== "history" && (action?.op !== "review" || !!action.approval) && (action?.op !== "restore" || !!action.proof)
      : value.kind === "bind" || value.kind === "proxy" || value.kind === "automaticFiles";
  const work = invoke<T>("storage_run", { request: value });
  if (!wake) return work;
  storageActivity(false);
  return work.finally(() => storageActivity(true));
}
function space<T>(id: string, action: Query) {
  return request<T>({ kind: "space", id, action });
}
function dataset<T>(action: SyncAction) {
  return request<T>({ kind: "dataset", action });
}
export interface WakeHint {
  reason: "startup" | "saved" | "module" | "activity" | "window" | "online" | "offline" | "unlock" | "config" | "retry" | "resume";
  sourceId?: string;
  scope?: DatasetKind | "files";
  visibility?: "visible" | "hidden";
}

export const storage = {
  readText: (id: string, version: Revision, task: string) => space<string>(id, { kind: "readText", object: version.object, version: version.id, task }),
  saveText: (id: string, path: string, text: string, version: Revision | null, task: string) =>
    space<Revision>(id, { kind: "saveText", object: version?.object ?? null, base: version?.id ?? null, path, text, task }),
  wake: (changed?: DatasetKind, hint?: WakeHint) => request<void>({ kind: "wake", changed, ...hint }),
  inventory: () => request<Inventory>({ kind: "inventory" }),
  syncNow: (id: string) => request<void>({ kind: "syncNow", id }),
  automaticFiles: (id: string, enabled: boolean) => request<void>({ kind: "automaticFiles", id, enabled }),
  timeline: (id: string, offset = 0) => dataset<Timeline>({ op: "history", id, offset }),
  restore: (id: string, version: string, proof: string | null = null) => dataset<SyncPlan>({ op: "restore", id, version, proof }),
  automatic: (id: string, enabled: boolean) => dataset<void>({ op: "automatic", id, enabled }),
  downloads: (id: string) => space<{ id: string; version: string }[]>(id, { kind: "downloads" }),
  syncCode: (kind: DatasetKind) => dataset<string>({ op: "code", dataset: kind }),
  pair: (options: Extract<SyncAction, { op: "bind" }>) => dataset<SyncPlan>(options),
  review: (id: string, approval: Approval | null = null) => dataset<SyncPlan>({ op: "review", id, approval }),
  detach: (id: string) => dataset<void>({ op: "leave", id }),
  status: () => invoke<StorageStatus>("storage_status"),
  connect: (selection: string | null, restart: boolean, providerId?: string) => invoke<AuthorizationSession>("storage_connect", { selection, restart, providerId }),
  code: () => invoke<string>("storage_new_code"),
  cancel: (id: string) => invoke<void>("storage_cancel", { id }),
  proxy: (proxy: StorageProxy) => request<void>({ kind: "proxy", proxy }),
  folders: (connection: string, parent: string, providerId?: string) => request<Folder[]>({ kind: "folders", connection, parent, providerId }),
  bind: (connection: string, folder: string, code: string, create: Protection | null, providerId?: string) => request<{ id: string }>({ kind: "bind", connection, folder, code, create, providerId }),
  pending: (id: string) => space<Revision[]>(id, { kind: "pending" }),
  list: (id: string) => space<FileIndex>(id, { kind: "list" }),
  history: (id: string, object: string, offset: number) => space<{ versions: Revision[]; more: boolean }>(id, { kind: "history", object, offset }),
  file: (id: string, action: FileAction) => space<Revision | null>(id, action),
  probe: (id: string, multipart: boolean) => space<ProbeReport>(id, { kind: "probe", multipart }),
};
