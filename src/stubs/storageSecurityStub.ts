// In-memory renderer fixture only. No Drive access, real keys or filesystem.
import type { Dataset, Revision, Snapshot, Space, SyncAction } from "../lib/storage";
import type { Decision, Device, Invitation, Item, Scope, SecurityAction, Store } from "../lib/storageSecurity";
import { loadStubVault } from "./commands/vault";

interface Fixture {
  datasets: Dataset[];
  spaces: Space[];
  versions: Map<string, Snapshot[]>;
  catalog: Map<string, Revision[]>;
  sync: (action: SyncAction) => unknown;
}
interface RecordState {
  store: Store;
  connection: string;
  parent: string;
  devices: Device[];
  items: Item[];
  poll: number;
  incoming?: Invitation;
  decision?: Decision;
}
const records = new Map<string, RecordState>();
const drafts = new Map<string, RecordState>();
let backup: { id: string; generation: number; fingerprint: string } | undefined;
const uuid = (): string => crypto.randomUUID();
const check = "AAAA-BBBB-CCCC-DDDD";
const sampleCode = (id: string) => "browser-store-" + id;

function record(connection: string, parent: string, name: string, fresh: boolean): RecordState {
  const device = uuid();
  return {
    connection, parent, poll: 0,
    store: {
      id: uuid(), folder: "preview-" + uuid().slice(-8), revision: 1, generation: 1,
      bound: fresh, device: fresh ? device : null, devices: [device],
    },
    devices: [{ id: device, name, platform: "Browser" }],
    items: fresh ? [] : (["notes", "totp", "files"] as const).map((scope) => itemOf(scope)),
  };
}

function itemOf(scope: Scope, id = uuid(), folder = "sample", original = false): Item {
  return { scope, id, folder, original, confirmed: false, enabled: false };
}

function install(state: RecordState, name: string) {
  const device = uuid();
  state.devices.push({ name, id: device, platform: "Browser" });
  state.store.devices.push(device);
  state.store.device = device;
  state.store.bound = true;
  state.store.pending = null;
  return structuredClone(state.store);
}

export function previewStores() {
  return [...records.values()].filter((entry) => entry.store.bound).map(({ connection, parent, store }) => ({
    connection, parent, id: store.id, folder: store.folder, device: store.device,
    revision: store.revision, generation: store.generation, bound: true,
  }));
}

async function fingerprint(value: string) {
  const data = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(value));
  return Array.from(new Uint8Array(data)).join(".");
}

export async function securityStub(connection: string, action: SecurityAction, fixture: Fixture) {
  const { spaces, datasets, versions, catalog, sync } = fixture;
  const vault = loadStubVault();
  if (vault.state !== "unlocked") throw "VAULT_LOCKED";
  if ("password" in action && (!action.password || (vault.masterPassword && vault.masterPassword !== action.password))) {
    throw "VAULT_BAD_PASSWORD";
  }
  const entries = [...records.values()].filter((entry) => entry.connection === connection);
  const local = [...spaces, ...datasets].filter((entry) => entry.connection === connection);
  if (action.op === "discover" || action.op === "prepare") {
    const { parent } = action;
    const key = JSON.stringify([connection, parent]);
    const found = entries.filter((entry) => entry.parent === parent);
    if (parent === "sample" && !found.length) {
      const sample = record(connection, parent, "Example desktop", false);
      records.set(sample.store.id, sample);
      found.push(sample);
    }
    const draft = drafts.get(key);
    if (action.op === "discover") {
      return structuredClone({ stores: found.map((entry) => entry.store), draft: draft ? { id: draft.store.id } : null });
    }
    if (found.length) throw "STORAGE_EXISTS";
    const entry = draft ?? record(connection, parent, action.name, true);
    drafts.set(key, entry);
    return { id: entry.store.id, code: sampleCode(entry.store.id), ttl: 30 };
  }
  if (action.op === "inspectFile" || action.op === "recoverFile") {
    if (!backup || backup.fingerprint !== await fingerprint(action.passphrase)) throw "WRONG_PASSPHRASE";
    if (action.op === "inspectFile") return { id: backup.id, generation: backup.generation };
    if (action.id !== backup.id) throw "WRONG_RECOVERY";
  }
  const { id } = action;
  if (action.op === "create") {
    const draft = [...drafts].find(([, entry]) => entry.connection === connection && entry.store.id === id);
    if (!draft) throw "NOT_FOUND";
    drafts.delete(draft[0]);
    records.set(id, draft[1]);
    return structuredClone(draft[1].store);
  }
  if (action.op === "reveal" && action.scope !== "store") {
    const legacy = local.find((v) => v.id === id && !v.managed && ("kind" in v ? v.kind : "files") === action.scope);
    if (!legacy) throw "RECOVERY_MISSING";
    return { id, code: "browser-fixture", ttl: 30 };
  }

  const state = entries.find((entry) => entry.store.id === id);
  if (!state || ("parent" in action && state.parent !== action.parent)) throw "NOT_FOUND";
  const store = state.store;
  if (action.op === "request") {
    if (store.bound || !store.devices.includes(action.receiver)) throw "PAIR_MISMATCH";
    state.poll = 0;
    store.pending = { request: uuid(), receiver: action.receiver, check, expires: Date.now() + 600_000 };
    return structuredClone(store.pending);
  }
  if (action.op === "cancelRequest" || action.op === "receive") {
    if (action.request !== store.pending?.request) throw "PAIR_CLOSED";
    if (action.op === "cancelRequest") {
      store.pending = null;
      return { state: "cancelled" };
    }
    if (store.pending.expires <= Date.now()) throw "PAIR_EXPIRED";
    if (action.check !== check) throw "PAIR_MISMATCH";
    if (++state.poll === 1) return { state: "waiting" };
    install(state, "Joined browser");
    return { state: "joined" };
  }
  if (action.op === "recover" || action.op === "recoverFile") {
    if (store.bound) throw "STORAGE_EXISTS";
    if (action.op === "recover" && action.code !== sampleCode(id)) throw "WRONG_RECOVERY";
    return install(state, action.name);
  }
  if (!store.bound) throw "ACCESS_REVOKED";

  const available = local.filter((v) => !v.managed).map((v) => "kind" in v
    ? itemOf(v.kind, v.id, v.folder) : itemOf("files", v.id, v.folder, v.protection === "original"));
  const items = state.items.map((v) => {
    const binding = local.find((entry) => entry.id === v.id && entry.managed === id);
    return { ...v, enabled: !!binding, confirmed: !!binding && (!("kind" in binding) || !!binding.confirmed) };
  });

  switch (action.op) {
    case "reveal": return { id, code: sampleCode(id), ttl: 30 };
    case "export": {
      if (action.passphrase === action.password || [...action.passphrase.trim()].length < 12) throw "WRONG_PASSPHRASE";
      backup = { id, generation: store.generation, fingerprint: await fingerprint(action.passphrase) };
      return { verified: true };
    }
    case "requests": {
      if (!state.incoming && !state.decision) state.incoming = {
        request: uuid(), check, name: "Example laptop", platform: "Browser", receiver: store.device!,
        created: Date.now(), expires: Date.now() + 600_000,
      };
      if (state.decision?.state === "approved") state.decision.state = "joined";
      return structuredClone({
        incoming: state.incoming ? [state.incoming] : [], decisions: state.decision ? [state.decision] : [],
      });
    }
    case "decide": {
      if (action.request !== state.incoming?.request || action.check !== state.incoming.check) throw "PAIR_MISMATCH";
      if (state.incoming.expires <= Date.now()) throw "PAIR_EXPIRED";
      state.incoming = undefined;
      state.decision = { request: action.request, state: action.approve ? "approved" : "rejected" };
      return { state: state.decision.state };
    }
    case "catalog": return structuredClone({ items, devices: state.devices, available, self: store.device });
    case "migrate": {
      const selected = available.filter((v) => action.items.includes(v.id));
      if (!selected.length || selected.length !== action.items.length) throw "STALE_REVIEW";
      if (selected.some((v) => v.original)) throw "ORIGINAL_REQUIRES_COPY";
      const count = selected.length;
      const total = selected.reduce((n, v) => n + (versions.get(v.id)?.length ?? catalog.get(v.id)?.length ?? 0), 0);
      const proof = [id, store.revision, ...action.items, total].join("/");
      if (action.proof) {
        if (action.proof !== proof) throw "STALE_REVIEW";
        for (const v of selected) {
          const binding = local.find((entry) => entry.id === v.id)!;
          binding.managed = id;
          if (!items.some((item) => item.id === v.id)) state.items.push(v);
        }
        store.revision++;
      }
      return { proof, count, versions: total, pending: 0, committed: !!action.proof };
    }
    case "add":
    case "enable": {
      const item = action.op === "add" ? itemOf(action.scope) : items.find((v) => v.id === action.item);
      if (!item) throw "NOT_FOUND";
      if (local.some((entry) => entry.id === item.id) || datasets.some((entry) => entry.kind === item.scope)) throw "NAME_CONFLICT";
      if (action.op === "add") {
        state.items.push(item);
        store.revision++;
      }
      const binding = { id: item.id, folder: item.folder, connection, managed: id, available: true };
      if (item.scope === "files") {
        spaces.push({ ...binding, protection: "encrypted" });
        if (!catalog.has(item.id)) catalog.set(item.id, []);
        return { id: item.id };
      }
      datasets.push({ ...binding, kind: item.scope });
      return sync({ op: "review", id: item.id, approval: null });
    }
    case "detach":
      if (items.some((v) => v.enabled)) throw "BINDINGS_ACTIVE";
      store.bound = false;
      store.device = null;
      return { detached: true };
  }
}
