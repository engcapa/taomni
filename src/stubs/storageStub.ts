// Browser-only renderer fixture. No access to disk, credentials or real Drive.
import type { EditorQuery, Revision, StorageStatus, Space, FileAction, Dataset, SyncAction, Snapshot, LocalLink, StorageHealth } from "../lib/storage";

import { feishu, type ProviderDescriptor } from "../lib/storageProviders";
import { storageActivity } from "../lib/storageSignals";
import { previewStores, securityStub } from "./storageSecurityStub";
import type { SecurityAction } from "../lib/storageSecurity";

const spaces: Space[] = [];
const datasets: Dataset[] = [];
const applied = new Set<string>();
const versions = new Map<string, Snapshot[]>();
const linked = new Map<string, LocalLink[]>();
const health: Record<string, StorageHealth> = {};

function append(id: string) {
  const old = versions.get(id) ?? [];
  versions.set(id, [{ version: crypto.randomUUID(), created: Date.now(), current: true }, ...old.map((v) => ({ ...v, current: false }))]);
}

function sync(action: SyncAction) {
  if (action.op === "code") return "TS1-browser-" + crypto.randomUUID();
  const id = action.op === "bind" ? crypto.randomUUID() : action.id;
  if (action.op === "leave") {
    const index = datasets.findIndex((item) => item.id === id);
    if (index !== -1) datasets.splice(index, 1);
    return;
  }
  if (action.op === "bind") {
    if (!action.create && action.code !== "browser-fixture") throw "INVALID";
    if (action.dataset === "totp" && !action.password) throw "VAULT_PASSWORD_REQUIRED";
    datasets.push({ kind: action.dataset, folder: action.folder, connection: action.connection, available: true, id });
  }
  const d = datasets.find((item) => item.id === id);
  if (!d) throw "NOT_FOUND";
  if (action.op === "automatic") {
    if (!d.confirmed) throw "FIRST_REVIEW";
    d.automatic = action.enabled;
    return;
  }
  if (action.op === "history") {
    const items = versions.get(id) ?? [];
    return { versions: items.slice(action.offset, action.offset + 30), total: items.length };
  }
  if (action.op === "restore") {
    if (!versions.get(id)?.some((v) => v.version === action.version)) throw "HISTORY_MISSING";
    const proof = id + "/" + action.version + "/" + versions.get(id)?.length;
    if (action.proof) {
      if (action.proof !== proof) throw "STALE_REVIEW";
      append(id);
    }
    return { id, review: { local: 2, excluded: d.kind === "totp" ? 1 : 0, snapshotCount: 2,
      additions: 0, updates: 1, deletions: 0, removals: 0, uploads: 1, conflicts: [], proof } };
  }
  const uploads = applied.has(id) ? 0 : 2;
  if (action.op === "review" && action.approval) {
    if (action.approval.proof !== id) throw "STALE_REVIEW";
    if (!applied.has(id)) append(id);
    applied.add(id);
    d.confirmed = true;
  }
  return { id, review: { local: 2, excluded: d.kind === "totp" ? 1 : 0, additions: 0, updates: 0, deletions: 0, removals: 0, uploads, conflicts: [], proof: id } };
}
const catalog = new Map<string, Revision[]>();
const connections: StorageStatus["connections"] = [];
const providers: ProviderDescriptor[] = [feishu];
let active: StorageStatus["active"] = null;
// This module is aliased only into the web preview. Never register a test
// adapter in the desktop registry or on the native IPC boundary.
if ((import.meta.env.DEV || import.meta.env.MODE === "qa") && typeof window !== "undefined") {
  window.addEventListener("taomni:qa-storage-check", (event) => {
    const project = datasets.find((d) => d.kind === "notes");
    if (!project) return;
    const state = (event as CustomEvent<string>).detail;
    const error = state === "auth" ? "AUTH_REQUIRED" : state === "offline" ? "NETWORK" : null;
    const checkedAt = Date.now();
    health[project.id] = { pending: 0, conflicts: state === "conflict" ? 1 : 0, heads: [], checkedAt, error };
    const probe = state === "probe";
    active = probe || state === "known" || state === "unknown" ? {
      id: "qa-task", sourceId: project.id, background: true, purpose: probe ? "probe" : "transfer",
      phase: probe ? "connecting" : "uploading", done: probe ? 0 : 256, total: state === "known" ? 512 : null,
    } : null;
    storageActivity(false);
  });
  window.addEventListener("taomni:qa-storage-provider", () => {
    if (providers.length > 1) return;
    providers.push({ ...feishu, id: "test", labelKey: "centralStorage.testProvider",
      capabilities: { browse: true, files: ["independent"], protection: ["encrypted"] } });
    connections.push({ id: "preview-2", account: "Browser preview", label: "Fixture", providerId: "test", registered: true });
    storageActivity(false);
  });
}
let proxy: StorageStatus["proxy"] = {
  mode: "app",
  custom: { enabled: false, mode: "manual", host: "", port: 3128, kind: "http", session_id: "", password_ref: "", username: "" },
};

function heads(records: Revision[]) {
  const parents = new Set(records.flatMap((v) => v.parents));
  return records.filter((v) => !parents.has(v.id));
}

const text = new Map<string, string>();
type Action = FileAction | EditorQuery | { kind: "list" | "probe" | "pending" | "downloads" } | { kind: "history"; object: string; offset: number };

function file(id: string, action: Action): unknown {
  const records = catalog.get(id);
  if (!records) throw new Error("NOT_FOUND");
  if (action.kind === "readText") {
    const record = records.find((r) => r.id === action.version && r.object === action.object);
    if (!record || !text.has(record.id)) throw "UNSUPPORTED";
    return text.get(record.id);
  }
  if (action.kind === "saveText") {
    if (action.object && !heads(records).some((r) => r.object === action.object && r.id === action.base)) throw "STALE_BASE";
    const next = file(id, { kind: "import", path: action.path, object: action.object, parents: action.base ? [action.base] : [] }) as Revision;
    text.set(next.id, action.text);
    next.size = new TextEncoder().encode(action.text).length;
    return next;
  }
  if (action.kind === "pending" || action.kind === "downloads") return [];
  if (action.kind === "list") return { heads: heads(records), pending: [], links: linked.get(id) ?? [] };
  if (action.kind === "link") {
    const v = heads(records).find((r) => r.object === action.object && r.id === action.version);
    if (!v) throw "STALE_BASE";
    linked.set(id, [...(linked.get(id) ?? []), { object: v.object, version: v.id, path: "/preview/" + v.path }]);
    return null;
  }
  if (action.kind === "unlink") {
    linked.set(id, linked.get(id)?.filter((l) => l.object !== action.object) ?? []);
    return null;
  }
  if (action.kind === "history") return { versions: records.filter((v) => v.object === action.object).reverse().slice(action.offset), more: false };
  if (action.kind === "probe") return { sameFile: true, distinctVersions: false, historicalBytes: false, currentUnchanged: true };
  if (action.kind === "leave") {
    const index = spaces.findIndex((s) => s.id === id);
    if (index >= 0) spaces.splice(index, 1);
  }
  if (action.kind !== "import" && action.kind !== "update") return null;
  const object = action.object ?? crypto.randomUUID();
  const path = action.path || "sample.pdf";
  if (heads(records).some((v) => !v.deleted && v.path === path && v.object !== object)) throw "NAME_CONFLICT";
  const change = action.kind === "import" ? { kind: "save" as const } : action.change;
  const deleted = change.kind === "remove";
  const size = "from" in change ? records.find((v) => v.id === change.from)?.size : records.length + 256;
  const revision: Revision = { object, path, parents: action.parents, change, size: deleted ? null : size ?? 0, deleted, id: crypto.randomUUID(), created: Date.now(), writer: "browser-preview" };
  if ("from" in change && text.has(change.from)) text.set(revision.id, text.get(change.from)!);
  if (change.kind === "move" && text.has(action.parents[0])) text.set(revision.id, text.get(action.parents[0])!);
  records.push(revision);
  if (action.kind === "import" && action.link) {
    linked.set(id, [...(linked.get(id) ?? []), { object, version: revision.id, path: "/preview/" + revision.path }]);
  }
  return revision;
}

export function storageStub(command: string, args: Record<string, unknown>) {
  if (command === "storage_status") return structuredClone({ providers, connections, proxy, spaces, datasets, stores: previewStores(), health, active });
  if (command === "storage_connect") {
    if (args.providerId && !providers.some((p) => p.id === args.providerId)) throw "PROVIDER_UNAVAILABLE";
    if (!connections.length || args.restart) {
      connections.push({ providerId: String(args.providerId ?? "feishu"), id: "preview-" + (connections.length + 1), label: "Feishu", account: "Browser preview", registered: true });
    }
    return { id: "preview", phase: "connected", targetId: "storage" };
  }
  if (command === "storage_cancel") {
    if (active && args.id === active.id) {
      active = null;
      storageActivity(false);
    }
    return;
  }
  if (command === "storage_new_code") return "browser-preview-" + crypto.randomUUID();
  const req = args.request as { providerId?: string; kind: string; connection: string; parent: string; proxy: StorageStatus["proxy"]; create: Space["protection"]; code: string; id: string; action: Action; folder: string };
  const owner = connections.find((c) => c.id === req.connection);
  if (req.providerId && owner && req.providerId !== owner.providerId) throw "PROVIDER_MISMATCH";
  if (owner?.providerId === "test" && (req.kind === "security" || req.create === "original")) throw "CAPABILITY_UNSUPPORTED";
  if (req.kind === "security") {
    const { action } = args.request as { action: SecurityAction };
    return securityStub(req.connection, action, { datasets, spaces, versions, catalog, sync });
  }
  if (req.kind === "wake") return;
  if (req.kind === "inventory") return { notes: 2, totp: 2, excluded: 1, error: null };
  if (req.kind === "syncNow") {
    if (health[req.id]?.error === "NETWORK") throw "NETWORK";
    // One simulated peer edit after the initial migration. An unchanged
    // manual refresh must not create a new historical version.
    if (versions.get(req.id)?.length === 1 && datasets.some((v) => v.id === req.id && v.confirmed)) append(req.id);
    health[req.id] = { checkedAt: Date.now(), heads: heads(catalog.get(req.id) ?? []).map((v) => v.id), pending: 0, conflicts: 0, error: null };
    return;
  }
  if (req.kind === "automaticFiles") {
    const space = spaces.find((s) => s.id === req.id);
    if (!space) throw "NOT_FOUND";
    space.automatic = (args.request as { enabled: boolean }).enabled;
    return;
  }
  if (req.kind === "dataset") return sync((args.request as { action: SyncAction }).action);
  if (req.kind === "proxy") { proxy = req.proxy; return; }
  if (req.kind === "folders" && providers.length > 1 && req.connection === "preview-1") return new Promise((resolve) => setTimeout(() => resolve([{name:"Delayed", token:"old"}]), 1000));
  if (req.kind === "folders") return req.folder || req.parent ? [] : [{ name: "Example", token: "sample" }];
  if (req.kind === "bind") {
    if (!req.create && req.code !== "browser-fixture") throw "INVALID_INPUT";
    const id = crypto.randomUUID();
    spaces.push({ id, connection: req.connection, folder: req.folder, protection: req.create || "encrypted", available: true });
    catalog.set(id, []);
    return { id };
  }
  return file(req.id, req.action);
}
