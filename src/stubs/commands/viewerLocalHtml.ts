/**
 * Browser-only counterpart to the offline native owner. A WebView has its own
 * in-memory instance, grants and blob URLs. Nothing is restored from storage.
 */
import type { LocalHtmlGrant, LocalHtmlPreview, LocalHtmlReference } from "../../lib/ipc/localHtml";
import type { LocalHtmlOpenSource } from "../../lib/openFile/localHtml";
import { parentOf, vfsReadBytes, vfsStat, VFS_ROOT } from "../localVfs";
import { readLocalHtmlAccessStub } from "../localHtmlAccessStub";
import { createOfflineHtmlPage } from "../offlineHtmlPage";
import { sha256Bytes } from "./workspace/encoding";

interface Pending {
  grant: LocalHtmlGrant;
  requestId: string;
  deadline: number;
}
interface Live {
  preview: LocalHtmlPreview;
  identity: string;
}
interface Authority {
  locked(): boolean;
  ownsTemp(path: string): boolean;
  isMail?(path: string): boolean;
}

type Selection = Pick<LocalHtmlPreview, "path" | "source">;
type CheckSelection = () => void;
const validating = new Set<Selection>();
const grants = new Map<string, Pending>();
const documents = new Map<string, Live>();
const references = new Map<string, LocalHtmlReference>();
let instance: string | null = null;
let mailRevision: string | undefined;

// Settings-only sample for the browser fixture. The native runtime has no
// equivalent storage key. Even a populated sample cannot authorize a file.
const mailSample = "taomni.preview.mail-html-permission.v1";
function mailPermission() {
  const value = localStorage.getItem(mailSample);
  const scope = value === '"persistent"' ? "persistent" : value === '"session"' ? "session" : null;
  if (value !== null && !scope) reject("mail-permission-storage");
  mailRevision ??= token();
  return { scope, pending: false, active: false, revision: mailRevision + "." + (scope ?? "none") };
}
let generation = 0;
const token = () => crypto.randomUUID().replace(/-/g, "");
const maxSize = 20 * 1024 * 1024;
const lifetimeMs = 60_000;

export function resetOfflineViewer(): void {
  references.clear();
  clearSessions();
}

export function suspendOfflineViewer(): void {
  for (const { preview } of documents.values()) {
    const { id, path, name, source, readOnlyReason } = preview;
    if (source !== "local" && source !== "workspace") continue;
    references.set(id, { id, path, name, source, readOnlyReason, generation: ++generation });
  }
  clearSessions();
}

function clearSessions(): void {
  instance = null;
  mailRevision = undefined;
  grants.clear();
  validating.clear();
  for (const { preview } of documents.values()) URL.revokeObjectURL(preview.url);
  documents.clear();
}

export function cancelOfflineGrant(id: string): void {
  grants.delete(id);
}

function reject(detailId: string, code = "POLICY_DENIED"): never {
  throw { code, detailId, retryable: code === "STALE_OWNER" || code === "SOURCE_CHANGED" ||
    code === "NOT_FOUND" || detailId === "too-many-grants" || detailId === "too-many-previews" };
}

async function track<T>(selection: Selection, operation: (check: CheckSelection) => Promise<T>): Promise<T> {
  if (validating.size >= 512) reject("too-many-grants", "TOO_LARGE");
  const ticket = { path: selection.path, source: selection.source };
  validating.add(ticket);
  try {
    return await operation(() => {
      if (!validating.has(ticket)) reject("preview-generation", "STALE_OWNER");
    });
  } finally {
    validating.delete(ticket);
  }
}

function retireSelection(previous: Selection): void {
  const matches = (value: Selection) => value.path === previous.path && value.source === previous.source;
  for (const [id, { grant }] of grants) if (matches(grant)) grants.delete(id);
  for (const ticket of validating) if (matches(ticket)) validating.delete(ticket);
}

function checkInstance(value: unknown, authority: Authority): void {
  if (authority.locked()) {
    suspendOfflineViewer();
    reject("preview-locked", "STALE_OWNER");
  }
  if (!instance || instance !== value) reject("preview-window", "STALE_OWNER");
}

function checkText(value: unknown, limit: number, detail: string): asserts value is string {
  if (typeof value !== "string" || !value || new TextEncoder().encode(value).length > limit ||
    /[\u0000-\u001f\u007f-\u009f]/.test(value)) reject(detail);
}

function checkSource(source: unknown): asserts source is LocalHtmlOpenSource {
  if (source === "mail-attachment") reject("attachment-handoff-only");
  if (source !== "local" && source !== "workspace" && source !== "remote-temp") reject("invalid-source");
}

async function readEntry(path: string, source: LocalHtmlOpenSource, authority: Authority) {
  checkText(path, 4096, "invalid-path");
  if (!path.startsWith(VFS_ROOT + "/") || path.includes("\\") ||
    path.slice(1).split("/").some(part => !part || part === "." || part === "..")) reject("invalid-path");
  if (!/\.html?$/i.test(path)) reject("not-html", "UNSUPPORTED");
  const temporary = source === "remote-temp" || source === "mail-attachment";
  if (authority.isMail?.(path)) reject("attachment-handoff-only");
  if (authority.ownsTemp(path) !== temporary) reject(temporary ? "temp-not-owned" : "temp-source-required");
  const stat = await vfsStat(path).catch(() => reject("missing", "NOT_FOUND"));
  if (stat.path !== path || stat.fileType !== "file") reject("not-regular");
  if (stat.size > maxSize) reject("html-too-large", "TOO_LARGE");
  const bytes = new Uint8Array(await vfsReadBytes(path).catch(() => reject("missing", "NOT_FOUND")));
  if (bytes.length !== stat.size) reject("source-changed", "SOURCE_CHANGED");
  const identity = path + "#" + stat.mtime + ":" + await sha256Bytes(bytes);
  return { path, bytes, identity, source, name: stat.name, root: temporary ? null : parentOf(path) };
}

type Entry = Awaited<ReturnType<typeof readEntry>>;

function expired(item: Pending): boolean {
  return item.deadline <= performance.now() || item.grant.expiresAt <= Date.now();
}

function current(id: string, version: number): Live {
  const live = documents.get(id);
  if (!live) reject("preview-owner", "STALE_OWNER");
  if (live.preview.generation !== version) reject("preview-generation", "STALE_OWNER");
  return live;
}

function waiting(entry: Entry, reason: string | null): LocalHtmlReference | undefined {
  for (const ref of references.values()) {
    if (ref.source !== entry.source || ref.path !== entry.path) continue;
    if (ref.readOnlyReason !== reason) reject("conflicting-read-only-grant");
    return ref;
  }
}

function existing(entry: Entry, reason: string | null, creating = true) {
  for (const { preview, identity } of documents.values()) {
    if (entry.path !== preview.path || entry.source !== preview.source) continue;
    if (identity !== entry.identity) reject("source-changed", "SOURCE_CHANGED");
    if (preview.readOnlyReason !== reason) reject("conflicting-read-only-grant");
    return { kind: "reused", preview: { ...preview } };
  }
  if (creating && !waiting(entry, reason) && documents.size + references.size >= 256) reject("too-many-previews", "TOO_LARGE");
}

async function render(
  authority: Authority, original: string, entry: Entry, reason: string | null,
  operation: { initial: Pending; check: CheckSelection } | { previous: LocalHtmlPreview; narrow?: boolean }
    | { reopen: LocalHtmlReference; check: CheckSelection },
) {
  const access = entry.source === "local" ? readLocalHtmlAccessStub() : undefined;
  const prior = "previous" in operation && operation.narrow ? operation.previous : undefined;
  const allowScripts = Boolean(access?.access.scripts && (!prior || prior.allowScripts));
  const allowNetwork = Boolean(access?.access.network && (!prior || prior.allowNetwork));
  const allowResources = entry.source === "workspace" ||
    Boolean(access?.access.resources && (!prior || prior.allowResources));
  const page = await createOfflineHtmlPage(entry.bytes, allowResources ? entry.root : null, allowScripts, allowNetwork);
  let published = false;
  try {
    const reread = await readEntry(entry.path, entry.source, authority);
    checkInstance(original, authority);
    if (access && readLocalHtmlAccessStub().revision !== access.revision) reject("preview-policy", "STALE_OWNER");
    if (entry.identity !== reread.identity) reject("source-changed", "SOURCE_CHANGED");
    let id: string;
    if ("reopen" in operation) {
      operation.check();
      if (references.get(operation.reopen.id) !== operation.reopen) reject("preview-generation", "STALE_OWNER");
      id = operation.reopen.id;
    } else if ("initial" in operation) {
      operation.check();
      if (expired(operation.initial)) reject("grant-expired", "STALE_OWNER");
      const raced = existing(entry, reason);
      if (raced) return raced;
      id = waiting(entry, reason)?.id ?? token();
    } else {
      id = operation.previous.id;
      current(id, operation.previous.generation);
    }
    const preview: LocalHtmlPreview = {
      id, generation: ++generation, path: entry.path, source: entry.source, name: entry.name,
      readOnlyReason: reason, allowScripts, allowNetwork, allowResources, url: page.url, token: page.token,
    };
    const resumed = references.delete(id);
    if (resumed) retireSelection(preview);
    documents.set(id, { identity: entry.identity, preview });
    published = true;
    if ("previous" in operation) {
      retireSelection(operation.previous);
      URL.revokeObjectURL(operation.previous.url);
      return { ...preview };
    }
    if ("reopen" in operation) return { ...preview };
    return { kind: resumed ? "reused" : "opened", preview: { ...preview } };
  } finally {
    if (!published) URL.revokeObjectURL(page.url);
  }
}

const fields: Record<string, readonly string[]> = {
  attach: ["op"],
  reviewMail: ["op", "instance", "path", "requestId", "language"],
  reopenMail: ["op", "instance", "id", "generation"],
  mailPermission: ["op", "instance"],
  revokeMail: ["op", "instance", "revision"],
  grant: ["op", "instance", "path", "source", "requestId", "readOnlyReason"],
  open: ["op", "instance", "grantId", "requestId"],
  reuse: ["op", "instance", "grantId", "requestId"],
  snapshot: ["op", "instance"],
  pending: ["op", "instance"],
  reopen: ["op", "instance", "id", "generation", "requestId"],
  reload: ["op", "instance", "id", "generation"],
  close: ["op", "instance", "id", "generation"],
  closeMany: ["op", "instance", "documents"],
};

export async function invokeOfflineViewer(input: unknown, authority: Authority): Promise<unknown> {
  if (!input || typeof input !== "object" || Array.isArray(input)) reject("invalid-operation");
  const args = input as Record<string, unknown>;
  const { op, instance: original, id, generation: version, path, source, requestId, readOnlyReason, grantId } = args;
  if (typeof op !== "string" || !Object.hasOwn(fields, op) ||
    Object.keys(args).some(key => !fields[op].includes(key))) reject("invalid-operation");
  if (op === "attach") {
    if (authority.locked()) {
      suspendOfflineViewer();
      reject("preview-locked", "STALE_OWNER");
    }
    instance ??= token();
    return { label: "main", instance };
  }
  if (typeof original !== "string") reject("invalid-operation");
  checkInstance(original, authority);
  switch (op) {
    // A VFS reservation has no signed native actor or delivery proof.
    // It must never unlock a preview or inherit the Browser test ledger.
    case "reviewMail":
      if (args.language !== "zh" && args.language !== "en") reject("invalid-operation");
      checkText(requestId, 128, "invalid-request");
      checkText(path, 4096, "invalid-path");
      reject("mail-registration");
    case "reopenMail":
      if (typeof id !== "string" || !Number.isSafeInteger(version)) reject("invalid-operation");
      reject("mail-transfer-required");
    case "mailPermission":
      return mailPermission();
    case "revokeMail":
      if (typeof args.revision !== "string") reject("invalid-operation");
      if (mailPermission().revision !== args.revision) reject("mail-permission-changed", "STALE_OWNER");
      localStorage.removeItem(mailSample);
      mailRevision = token();
      return null;
    case "grant": {
      checkText(requestId, 128, "invalid-request");
      checkSource(source);
      checkText(path, 4096, "invalid-path");
      if (readOnlyReason != null) checkText(readOnlyReason, 256, "invalid-read-only-reason");
      return track({ path, source }, async check => {
        const entry = await readEntry(path, source, authority);
        checkInstance(original, authority);
        check();
        for (const [key, item] of grants) if (expired(item)) grants.delete(key);
        if (grants.size >= 512) reject("too-many-grants", "TOO_LARGE");
        const reason = readOnlyReason ?? (source === "remote-temp" ? source : undefined);
        const grant: LocalHtmlGrant = {
          grantId: token(), path: entry.path, name: entry.name, source, ownerWindow: "main",
          ...(reason ? { readOnlyReason: reason } : {}), expiresAt: Date.now() + lifetimeMs, identityKey: entry.identity,
        };
        grants.set(grant.grantId, { grant, requestId, deadline: performance.now() + lifetimeMs });
        return { ...grant };
      });
    }
    case "reuse":
    case "open": {
      if (typeof grantId !== "string" || typeof requestId !== "string") reject("invalid-operation");
      const pending = grants.get(grantId);
      if (!pending) reject("grant-unknown", "STALE_OWNER");
      if (pending.requestId !== requestId) reject("grant-request", "STALE_OWNER");
      grants.delete(grantId);
      if (expired(pending)) reject("grant-expired", "STALE_OWNER");
      const { grant } = pending;
      return track(grant, async check => {
        const entry = await readEntry(grant.path, grant.source, authority);
        checkInstance(original, authority);
        check();
        if (entry.identity !== grant.identityKey) reject("source-changed", "SOURCE_CHANGED");
        if (expired(pending)) reject("grant-expired", "STALE_OWNER");
        const reason = grant.readOnlyReason ?? null;
        if (op === "reuse" && grant.source !== "local") reject("local-selection-required");
        const live = existing(entry, reason, op === "open");
        if (live) return live;
        if (op === "reuse" && !waiting(entry, reason)) return { kind: "unowned" };
        return render(authority, original, entry, reason, { initial: pending, check });
      });
    }
    case "snapshot":
      for (const { preview, identity } of [...documents.values()]) {
        if (preview.source !== "local") continue;
        const { access } = readLocalHtmlAccessStub();
        if (!(preview.allowNetwork && !access.network) && !(preview.allowScripts && !access.scripts) &&
            !(preview.allowResources && !access.resources)) continue;
        const entry = await readEntry(preview.path, preview.source, authority);
        checkInstance(original, authority);
        if (entry.identity !== identity) reject("source-changed", "SOURCE_CHANGED");
        await render(authority, original, entry, preview.readOnlyReason, { previous: preview, narrow: true });
      }
      return [...documents.values()].map(({ preview }) => ({ ...preview })).sort((a, b) => a.generation - b.generation);
    case "pending":
      return [...references.values()].map(item => ({ ...item })).sort((a, b) => a.generation - b.generation);
    case "reopen": {
      checkText(requestId, 128, "invalid-request");
      const ref = typeof id === "string" && references.get(id);
      if (!ref || ref.generation !== version) reject("preview-generation", "STALE_OWNER");
      return track(ref, async check => {
        const entry = await readEntry(ref.path, ref.source, authority);
        checkInstance(original, authority);
        check();
        if (references.get(ref.id) !== ref) reject("preview-generation", "STALE_OWNER");
        return render(authority, original, entry, ref.readOnlyReason, { reopen: ref, check });
      });
    }
    case "close":
    case "closeMany": {
      const list = op === "close" ? [{ id, generation: version }] : args.documents;
      if (!Array.isArray(list) || !list.length || list.length > 256) reject("invalid-close");
      const ids = new Set<string>();
      const selected = list.map((doc): LocalHtmlReference => {
        if (!doc || typeof doc.id !== "string" || !Number.isSafeInteger(doc.generation) ||
          Object.keys(doc).some(key => key !== "id" && key !== "generation")) reject("invalid-operation");
        if (ids.has(doc.id)) reject("duplicate-close");
        ids.add(doc.id);
        const ref = references.get(doc.id);
        if (ref) {
          if (ref.generation !== doc.generation) reject("preview-generation", "STALE_OWNER");
          return ref;
        }
        return current(doc.id, doc.generation).preview;
      });
      for (const preview of selected) {
        retireSelection(preview);
        if (references.delete(preview.id)) continue;
        const live = documents.get(preview.id)!;
        documents.delete(preview.id);
        URL.revokeObjectURL(live.preview.url);
      }
      return;
    }
    case "reload": {
      if (typeof id !== "string" || typeof version !== "number" || !Number.isSafeInteger(version)) reject("invalid-operation");
      const { preview } = current(id, version);
      const entry = await readEntry(preview.path, preview.source, authority);
      checkInstance(original, authority);
      current(id, version);
      return render(authority, original, entry, preview.readOnlyReason, { previous: preview });
    }
    default: reject("invalid-operation");
  }
}
