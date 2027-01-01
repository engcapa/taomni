// Browser-only renderer fixture. No access to disk, credentials or real Drive.
import type { EditorQuery, Revision, StorageStatus, Space, FileAction, Dataset, SyncAction } from "../lib/storage";

const spaces: Space[] = [];
const datasets: Dataset[] = [];
const applied = new Set<string>();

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
    datasets.push({ kind: action.dataset, connection: action.connection, available: true, id });
  }
  const d = datasets.find((item) => item.id === id);
  if (!d) throw "NOT_FOUND";
  if (action.op === "automatic") {
    if (!d.confirmed) throw "FIRST_REVIEW";
    d.automatic = action.enabled;
    return;
  }
  const uploads = applied.has(id) ? 0 : 2;
  if (action.op === "review" && action.approval) {
    if (action.approval.proof !== id) throw "STALE_REVIEW";
    applied.add(id);
    d.confirmed = true;
  }
  return { id, review: { local: 2, excluded: d.kind === "totp" ? 1 : 0, additions: 0, updates: 0, deletions: 0, removals: 0, uploads, conflicts: [], proof: id } };
}
const catalog = new Map<string, Revision[]>();
const connections: StorageStatus["connections"] = [];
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
  if (action.kind === "list") return { heads: heads(records), pending: [] };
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
  return revision;
}

export function storageStub(command: string, args: Record<string, unknown>) {
  if (command === "storage_status") return structuredClone({ connections, proxy, spaces, datasets, active: null });
  if (command === "storage_connect") {
    if (!connections.length || args.restart) {
      connections.push({ id: "preview-" + (connections.length + 1), label: "Feishu", account: "Browser preview", registered: true });
    }
    return { id: "preview", phase: "connected", targetId: "storage" };
  }
  if (command === "storage_cancel") return;
  if (command === "storage_new_code") return "browser-preview-" + crypto.randomUUID();
  const req = args.request as { kind: string; connection: string; parent: string; proxy: StorageStatus["proxy"]; create: Space["protection"]; code: string; id: string; action: Action; folder: string };
  if (req.kind === "wake") return;
  if (req.kind === "dataset") return sync((args.request as { action: SyncAction }).action);
  if (req.kind === "proxy") { proxy = req.proxy; return; }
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
