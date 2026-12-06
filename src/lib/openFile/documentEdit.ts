import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "../runtime";

import { MAX_OFFICE_BYTES } from "../../../src-tauri/crates/taomni-plugin-api/frontend/taofficeLimits";
import { officeOpenBytes } from "./preferences";

export const DOCUMENT_SAVE_LIMIT = MAX_OFFICE_BYTES;

interface EditInfo {
  lease: string;
  digest: string;
  modifiedAt: number;
  mime: string;
  recoveryError?: string | null;
  draftId?: string | null;
  originalWrite?: boolean;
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

export interface DocumentBackupVersion {
  id: string;
  oldDigest: string;
  newDigest: string;
  previousModifiedAt: number;
  preparedAt: number;
}

export interface DocumentBackupList {
  currentDigest: string;
  modifiedAt: number;
  versions: DocumentBackupVersion[];
  recoveryError?: string | null;
}

export interface DocumentDraftVersion {
  draftId: string;
  formatVersion: number;
  baseDigest: string;
  baseModifiedAt: number;
  revision: number;
  updatedAt: number;
  operations: number;
  bytes: number;
  checksum: string;
}

export interface DocumentDraftEntry {
  draftId: string;
  version: DocumentDraftVersion | null;
  error: string | null;
}

export interface DocumentDraftLease {
  id: string;
  persist: (revision: number, operations: number, bytes: Uint8Array, protection?: "unencrypted-pdf") => Promise<DocumentDraftVersion>;
  list: () => Promise<DocumentDraftEntry[]>;
  read: (version: DocumentDraftVersion, resume?: boolean) => Promise<Blob>;
  discard: (id: string, revision: number) => Promise<boolean>;
}

export interface DocumentBackupLease {
  list: () => Promise<DocumentBackupList>;
  read: (id: string) => Promise<Uint8Array>;
  restore: (id: string, expected: string, requestId: string) => Promise<DocumentSaveReceipt>;
}

export interface DocumentEditLease {
  initial: Blob;
  baseline: { digest: string; modifiedAt: number };
  recoveryError?: string | null;
  originalWrite?: boolean;
  commit: (request: DocumentSaveRequest) => Promise<DocumentSaveReceipt>;
  backup?: DocumentBackupLease;
  drafts?: DocumentDraftLease;
  close: () => void;
}

export function editDocumentError(failure: unknown) {
  return failure instanceof Error ? failure.message : String(failure);
}

export async function openModuleDocumentEdit(
  path: string, slug: string, version: string, previewDrafts = false, maxBytes = officeOpenBytes(),
): Promise<DocumentEditLease> {
  if (!isTauriRuntime()) {
    const { openPreviewDocumentEdit } = await import("../../stubs/documentEdit");
    return openPreviewDocumentEdit(path, previewDrafts, maxBytes);
  }
  const response = await invoke<ArrayBuffer>("viewer_document_open_edit", { path, slug, version, maxBytes });
  const { info, bytes } = unpackDocument<EditInfo>(response);
  const { lease, digest, modifiedAt, mime, recoveryError } = info;
  let draftId = info.draftId;
  let closed = false;
  const baseline = { digest, modifiedAt };
  function active() {
    if (closed) throw new Error("revoked: The document has closed");
  }
  function acknowledge(receipt: DocumentSaveReceipt) {
    if (!closed && baseline.digest === receipt.oldDigest) {
      baseline.digest = receipt.digest;
      baseline.modifiedAt = receipt.modifiedAt;
    }
    return receipt;
  }
  return {
    initial: new Blob([bytes], { type: mime }),
    baseline,
    recoveryError,
    originalWrite: info.originalWrite,
    async commit(request) {
      active();
      checkBytes(request.bytes);
      return invoke<DocumentSaveReceipt>("viewer_document_commit", request.bytes, {
        headers: {
          "x-document-lease": lease,
          "x-document-request": request.requestId,
          "x-document-revision": String(request.revision),
        },
      }).then(acknowledge);
    },
    backup: info.originalWrite !== false ? {
      async list() {
        active();
        return invoke<DocumentBackupList>("viewer_document_list_backups", { lease });
      },
      async read(backup) {
        active();
        return new Uint8Array(await invoke<ArrayBuffer>("viewer_document_read_backup", { lease, backup }));
      },
      async restore(backup, expected, requestId) {
        active();
        return invoke<DocumentSaveReceipt>("viewer_document_restore_backup", { lease, backup, expected, requestId })
          .then(acknowledge);
      },
    } : undefined,
    drafts: draftId ? {
      get id() { return draftId!; },
      async persist(revision, operations, bytes, protection) {
        active();
        checkBytes(bytes);
        return invoke<DocumentDraftVersion>("viewer_document_persist_draft", bytes, {
          headers: {
            "x-document-lease": lease,
            "x-document-revision": String(revision),
            "x-document-operations": String(operations),
            ...(protection ? { "x-document-protection": protection } : {}),
          },
        });
      },
      async list() {
        active();
        return invoke<DocumentDraftEntry[]>("viewer_document_list_drafts", { lease });
      },
      async read(version, resume = false) {
        active();
        const response = await invoke<ArrayBuffer>("viewer_document_read_draft", {
          lease, id: version.draftId, revision: version.revision, resume,
        });
        active();
        const restored = unpackDocument<DocumentDraftVersion>(response);
        if (restored.info.draftId !== version.draftId || restored.info.revision !== version.revision
          || restored.info.checksum !== version.checksum) throw new Error("io: Unverified draft response");
        if (resume) draftId = version.draftId;
        return new Blob([restored.bytes], { type: mime });
      },
      async discard(id, revision) {
        active();
        return invoke<boolean>("viewer_document_discard_draft", { lease, id, revision });
      },
    } : undefined,
    close() {
      if (closed) return;
      closed = true;
      void invoke("viewer_document_close_edit", { lease }).catch(() => {});
    },
  };
}

function checkBytes(bytes: Uint8Array) {
  if (!bytes.byteLength || bytes.byteLength > DOCUMENT_SAVE_LIMIT) {
    throw new Error("too_large: Save candidates must fit in 512 MiB");
  }
}

export function unpackDocument<T>(response: ArrayBuffer) {
  const bytes = new Uint8Array(response);
  if (bytes.byteLength < 5) throw new Error("io: Incomplete document session");
  const length = new DataView(bytes.buffer).getUint32(0, true);
  if (length < 1 || length > 4096 || length + 4 > bytes.byteLength) {
    throw new Error("io: Invalid document session information");
  }
  const info = JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length))) as T;
  return { info, bytes: bytes.subarray(4 + length) };
}
