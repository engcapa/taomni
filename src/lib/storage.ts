import { invoke } from "@tauri-apps/api/core";
import type { AuthorizationSession, BackupTarget } from "./remoteBackup";

export type StorageProxy = BackupTarget["proxy"];
export type Protection = "encrypted" | "original";
export type Change = { kind: "move" | "remove" | "save" } | { kind: "resolve" | "restore"; from: string };
export interface Space { id: string; connection: string; folder: string; protection: Protection; available: boolean }
export interface StorageStatus {
  spaces: Space[];
  connections: { id: string; label: string; account: string; registered: boolean; detached?: boolean }[];
  proxy: StorageProxy;
  active: { id: string; phase: string; done: number; total: number | null } | null;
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
}
export interface FileIndex { heads: Revision[]; pending: Revision[] }
export interface ProbeReport {
  sameFile: boolean;
  distinctVersions: boolean;
  historicalBytes: boolean;
  currentUnchanged: boolean;
}
export interface Folder { name: string; token: string }
export type FileAction =
  | { kind: "import"; object: string | null; path: string; parents: string[] }
  | { kind: "export"; object: string; version: string }
  | { kind: "update"; object: string; change: Change; path: string; parents: string[] }
  | { kind: "retry" | "discard" | "exportPending"; operation: string }
  | { kind: "leave" };
type Query = FileAction | { kind: "list" | "pending" } | { kind: "history"; object: string; offset: number } | { kind: "probe"; multipart: boolean };
function request<T>(value: Record<string, unknown>) {
  return invoke<T>("storage_run", { request: value });
}
function space<T>(id: string, action: Query) {
  return request<T>({ kind: "space", id, action });
}
export const storage = {
  status: () => invoke<StorageStatus>("storage_status"),
  connect: (selection: string | null, restart: boolean) => invoke<AuthorizationSession>("storage_connect", { selection, restart }),
  code: () => invoke<string>("storage_new_code"),
  cancel: (id: string) => invoke<void>("storage_cancel", { id }),
  proxy: (proxy: StorageProxy) => request<void>({ kind: "proxy", proxy }),
  folders: (connection: string, parent: string) => request<Folder[]>({ kind: "folders", connection, parent }),
  bind: (connection: string, folder: string, code: string, create: Protection | null) => request<{ id: string }>({ kind: "bind", connection, folder, code, create }),
  pending: (id: string) => space<Revision[]>(id, { kind: "pending" }),
  list: (id: string) => space<FileIndex>(id, { kind: "list" }),
  history: (id: string, object: string, offset: number) => space<{ versions: Revision[]; more: boolean }>(id, { kind: "history", object, offset }),
  file: (id: string, action: FileAction) => space<Revision | null>(id, action),
  probe: (id: string, multipart: boolean) => space<ProbeReport>(id, { kind: "probe", multipart }),
};
