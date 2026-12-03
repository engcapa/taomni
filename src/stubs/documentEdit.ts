import { officeOpenBytes } from "../lib/openFile/preferences";
import type { DocumentDraftLease, DocumentDraftVersion, DocumentEditLease, DocumentSaveReceipt } from "../lib/openFile/documentEdit";
import { vfsReadBytes, vfsStat, vfsWriteBytes } from "./localVfs";
import { sha256Bytes } from "./commands/workspace/encoding";

const pending = new Map<string, Promise<DocumentSaveReceipt>>();

/** The browser stores byte snapshots in its fixture filesystem. Native tests
 * separately verify the real transaction journal, publication and permissions. */
export async function openPreviewDocumentEdit(path: string, previewDrafts = false, maxBytes = officeOpenBytes()): Promise<DocumentEditLease> {
  const initial = await readPreviewBytes(path, maxBytes);
  let baseline = await sha256Bytes(new Uint8Array(initial));
  let revision = 0;
  let lastReceipt: DocumentSaveReceipt | undefined;
  let closed = false;
  const baselineInfo = { digest: baseline, modifiedAt: (await vfsStat(path)).mtime };
  const drafts = previewDrafts ? previewDraftLease(path, baselineInfo, () => closed) : undefined;
  return {
    initial: new Blob([initial], { type: "application/octet-stream" }),
    baseline: baselineInfo,
    drafts,
    commit(request) {
      const previous = pending.get(path) ?? Promise.resolve();
      const task = previous.catch(() => {}).then(async () => {
        if (closed) throw new Error("revoked: The document has closed");
        const candidate = new Uint8Array(request.bytes);
        const digest = await sha256Bytes(candidate);
        if (lastReceipt?.requestId === request.requestId && lastReceipt.digest === digest && lastReceipt.revision === request.revision) {
          return lastReceipt;
        }
        if (request.revision <= revision) throw new Error("conflict: Stale editor revision");
        const before = await sha256Bytes(new Uint8Array(await vfsReadBytes(path)));
        if (before !== baseline) throw new Error("conflict: The document was modified on disk");
        if (closed) throw new Error("revoked: The document has closed");
        if (digest !== before) await vfsWriteBytes(path, candidate.buffer);
        revision = request.revision;
        baseline = digest;
        baselineInfo.digest = digest;
        baselineInfo.modifiedAt = (await vfsStat(path)).mtime;
        if (drafts) {
          const saved = (await drafts.list()).find((entry) => entry.draftId === drafts.id)?.version;
          if (saved && saved.revision <= revision) await drafts.discard(saved.draftId, saved.revision);
        }
        return lastReceipt = {
          requestId: request.requestId, revision, oldDigest: before, digest,
          modifiedAt: (await vfsStat(path)).mtime,
        };
      });
      pending.set(path, task);
      return task.finally(() => { if (pending.get(path) === task) pending.delete(path); });
    },
    close() { closed = true; },
  };
}

interface PreviewDraft {
  version: DocumentDraftVersion;
  bytes: number[];
}

function previewDraftLease(path: string, baseline: DocumentEditLease["baseline"], closed: () => boolean): DocumentDraftLease {
  const key = "taomni.preview.documentDrafts." + path;
  let id: string = crypto.randomUUID();
  const readDrafts = (): PreviewDraft[] => JSON.parse(localStorage.getItem(key) ?? "[]");
  const store = (drafts: PreviewDraft[]) => localStorage.setItem(key, JSON.stringify(drafts));
  const assertCurrent = () => {
    if (closed()) throw new Error("revoked: The document has closed");
  };
  return {
    get id() { return id; },
    async persist(revision, operations, bytes) {
      assertCurrent();
      const checksum = await sha256Bytes(bytes);
      assertCurrent();
      const drafts = readDrafts();
      const previous = drafts.find((item) => item.version.draftId === id);
      if (previous?.version.revision === revision && previous.version.checksum === checksum) return previous.version;
      if (previous && previous.version.revision >= revision) throw new Error("conflict: Stale draft");
      const version = { draftId: id, formatVersion: 1, baseDigest: baseline.digest,
        baseModifiedAt: baseline.modifiedAt, revision, updatedAt: Math.floor(Date.now() / 1000),
        operations, bytes: bytes.length, checksum };
      store([{ version, bytes: Array.from(bytes) }, ...drafts.filter((item) => item !== previous)]);
      return version;
    },
    async list() {
      assertCurrent();
      return readDrafts().map(({ version }) => ({ draftId: version.draftId, version, error: null }));
    },
    async discard(draftId, revision) {
      assertCurrent();
      const drafts = readDrafts();
      const remaining = drafts.filter(({ version }) => version.draftId !== draftId || version.revision !== revision);
      if (remaining.length === drafts.length) return false;
      store(remaining);
      return true;
    },
    async read(selected, resume = false) {
      assertCurrent();
      const checkpoint = readDrafts().find(({ version }) => version.draftId === selected.draftId
        && version.revision === selected.revision && version.checksum === selected.checksum);
      if (!checkpoint || (resume && selected.baseDigest !== baseline.digest)) throw new Error("conflict: The draft changed");
      if (resume) id = checkpoint.version.draftId;
      return new Blob([Uint8Array.from(checkpoint.bytes)]);
    },
  };
}

async function readPreviewBytes(path: string, maxBytes: number) {
  const metadata = await vfsStat(path);
  const tooLarge = () => new Error(`too_large: The document exceeds ${maxBytes >> 20} MiB`);
  if (metadata.size > maxBytes) throw tooLarge();
  const initial = await vfsReadBytes(path);
  if (initial.byteLength > maxBytes) throw tooLarge();
  return initial;
}

export async function readPreviewDocument(path: string, maxBytes: number) {
  return new Blob([await readPreviewBytes(path, maxBytes)], { type: "application/octet-stream" });
}
