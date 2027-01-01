import { invoke } from "@tauri-apps/api/core";
import type { TranslateFn } from "./i18n";
import type { DatasetKind, SyncReview } from "./storage";
import { storageActivity } from "./storageSignals";

export type Scope = DatasetKind | "files";
export interface Pending { installing?: boolean; request: string; check: string; expires: number; receiver: string }
export interface Invitation extends Pending { created: number; name: string; platform: string }
export interface Decision { request: string; state: string }
export interface Store {
  id: string;
  folder: string;
  generation: number;
  revision: number;
  bound: boolean;
  device?: string | null;
  devices: string[];
  pending?: Pending | null;
}
export interface Discovery { stores: Store[]; draft?: { id: string } | null }
export interface Item { id: string; scope: Scope; folder: string; enabled: boolean; original: boolean; confirmed: boolean }
export interface Device { id: string; name: string; platform: string }
export interface Catalog { items: Item[]; devices: Device[]; available: Item[]; self: string }
export interface Migration { proof: string; count: number; versions: number; pending: number; committed: boolean }
export interface Recovery { id: string; code: string; ttl: number }

type Auth = { password: string };
type Target = { id: string };
type Folder = { parent: string };
type Registration = Auth & Folder & { name: string };
type Check = Target & Auth & { request: string; check: string };
type Backup = Auth & { passphrase: string };
type Reply = { state: string };
type Activation = { id: string; review?: SyncReview | null };
type Operations = {
  reveal: [Target & Auth & { scope: Scope | "store" }, Recovery];
  discover: [Folder, Discovery];
  prepare: [Registration, Recovery];
  create: [Target & Auth, Store];
  recover: [Target & Registration & { code: string }, Store];
  export: [Target & Backup, { verified: boolean }];
  inspectFile: [Backup, { id: string; generation: number }];
  recoverFile: [Target & Registration & Backup, Store];
  request: [Target & Registration & { receiver: string }, Pending];
  cancelRequest: [Target & Folder & { request: string }, Reply];
  requests: [Target, { incoming: Invitation[]; decisions: Decision[] }];
  decide: [Check & { approve: boolean }, Reply];
  receive: [Check & Folder, Reply];
  catalog: [Target, Catalog];
  migrate: [Target & Auth & { items: string[]; proof?: string | null }, Migration];
  add: [Target & Auth & { scope: Scope }, Activation];
  enable: [Target & Auth & { item: string }, Activation];
  detach: [Target & Auth, { detached: boolean }];
};
export type SecurityAction = { [Op in keyof Operations]: { op: Op } & Operations[Op][0] }[keyof Operations];

// Credentials are confined to one invocation. Status and activity events never
// include the action, response, or any local authorization material.
export function security<A extends SecurityAction>(connection: string, action: A): Promise<Operations[A["op"]][1]> {
  const task = invoke<Operations[A["op"]][1]>("storage_run", { request: { kind: "security", connection, action } });
  if (!["add", "enable", "detach", "recover", "recoverFile", "receive"].includes(action.op)
    && !(action.op === "migrate" && action.proof)) return task;
  storageActivity(false);
  return task.finally(() => storageActivity(true));
}

export function securityError(t: TranslateFn, error: unknown) {
  const code = error instanceof Error ? error.message : error;
  if (typeof code === "string" && /^[A-Z_]+$/.test(code)) {
    const key = "centralStorage." + code;
    const text = t(key);
    if (text !== key) return text;
  }
  return t("centralStorage.error");
}
