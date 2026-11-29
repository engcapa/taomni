import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "../runtime";

export const DOCUMENT_SAVE_LIMIT = 32 << 20;

interface EditInfo {
  lease: string;
  digest: string;
  modifiedAt: number;
  mime: string;
  recoveryError?: string | null;
}

export interface DocumentSaveRequest {
  requestId: string;
  revision: number;
  bytes: Uint8Array;
}

export interface DocumentSaveReceipt {
  requestId: string;
  revision: number;
  oldDigest: string;
  digest: string;
  modifiedAt: number;
}

export interface DocumentEditLease {
  initial: Blob;
  baseline: { digest: string; modifiedAt: number };
  recoveryError?: string | null;
  commit: (request: DocumentSaveRequest) => Promise<DocumentSaveReceipt>;
  close: () => void;
}

export function editDocumentError(failure: unknown) {
  return failure instanceof Error ? failure.message : String(failure);
}

export async function openModuleDocumentEdit(
  path: string, slug: string, version: string,
): Promise<DocumentEditLease> {
  if (!isTauriRuntime()) {
    const { openPreviewDocumentEdit } = await import("../../stubs/documentEdit");
    return openPreviewDocumentEdit(path);
  }
  const response = await invoke<ArrayBuffer>("viewer_document_open_edit", { path, slug, version });
  const bytes = new Uint8Array(response);
  if (bytes.byteLength < 5) throw new Error("io: Incomplete document session");
  const length = new DataView(bytes.buffer).getUint32(0, true);
  if (length < 1 || length > 4096 || length + 4 >= bytes.byteLength) {
    throw new Error("io: Invalid document session information");
  }
  const info = JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length))) as EditInfo;
  const { lease, digest, modifiedAt, mime, recoveryError } = info;
  let closed = false;
  return {
    initial: new Blob([bytes.subarray(4 + length)], { type: mime }),
    baseline: { digest, modifiedAt },
    recoveryError,
    commit(request) {
      if (closed) return Promise.reject(new Error("revoked: The document has closed"));
      if (!request.bytes.byteLength || request.bytes.byteLength > DOCUMENT_SAVE_LIMIT) {
        return Promise.reject(new Error("too_large: Save candidates must fit in 32 MiB"));
      }
      return invoke<DocumentSaveReceipt>("viewer_document_commit", request.bytes, {
        headers: {
          "x-document-lease": lease,
          "x-document-request": request.requestId,
          "x-document-revision": String(request.revision),
        },
      });
    },
    close() {
      if (closed) return;
      closed = true;
      void invoke("viewer_document_close_edit", { lease }).catch(() => {});
    },
  };
}
