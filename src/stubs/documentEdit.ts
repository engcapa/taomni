import type { DocumentEditLease, DocumentSaveReceipt } from "../lib/openFile/documentEdit";
import { vfsReadBytes, vfsStat, vfsWriteBytes } from "./localVfs";
import { sha256Bytes } from "./commands/workspace/encoding";

const pending = new Map<string, Promise<DocumentSaveReceipt>>();

/** The browser stores byte snapshots in its fixture filesystem. Native tests
 * separately verify the real transaction journal, publication and permissions. */
export async function openPreviewDocumentEdit(path: string): Promise<DocumentEditLease> {
  const initial = await vfsReadBytes(path);
  let baseline = await sha256Bytes(new Uint8Array(initial));
  let revision = 0;
  let lastReceipt: DocumentSaveReceipt | undefined;
  let closed = false;
  return {
    initial: new Blob([initial], { type: "application/octet-stream" }),
    baseline: { digest: baseline, modifiedAt: (await vfsStat(path)).mtime },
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
