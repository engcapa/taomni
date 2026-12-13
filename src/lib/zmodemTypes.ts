import type { Session } from "zmodem.js";

export type ZmodemState = "idle" | "receiving" | "sending";

export interface ZmodemProgress {
  fileName: string;
  fileSize: number;
  bytesTransferred: number;
}

export interface ZmodemSendFile {
  name: string;
  path: string;
}

export interface ZmodemReadStream {
  handleId: string;
  size: number;
  mtime: number;
}

export type ConflictActionType = "overwrite" | "skip" | "rename";

export interface ConflictAction {
  type: ConflictActionType;
  applyToAll: boolean;
}

export interface SendConflictAction {
  type: "skip" | "rename";
  applyToAll: boolean;
}

export interface ZmodemCallbacks {
  onTerminalData: (data: Uint8Array) => void;
  onStateChange: (state: ZmodemState, progress?: ZmodemProgress) => void;
  onProgress: (progress: ZmodemProgress) => void;
  /** Called once before the first file arrives. Return the directory to save into, or null to cancel. */
  onSelectSaveDir: () => Promise<string | null>;
  /** Called when the remote starts rz without a queued file. Return files to send, or null/empty to cancel. */
  onSelectSendFiles?: () => Promise<ZmodemSendFile[] | null>;
  /** Check whether a local path already exists. */
  onCheckFileExists: (path: string) => Promise<boolean>;
  /** Called when a receive target file already exists. hasMore=true when more files are pending. */
  onFileConflict: (fileName: string, hasMore: boolean) => Promise<ConflictAction>;
  /** Called when the remote rz skipped a file (remote file already exists).
   *  Return "skip" to skip, or "rename" to retry with a numbered name. */
  onSendConflict?: (fileName: string, hasMore: boolean) => Promise<SendConflictAction>;
  /** Optional hook invoked whenever an active/pending transfer is cancelled or disconnected so open dialogs close cleanly. */
  onCancelPendingPrompts?: () => void;
  onOpenReadStream: (path: string) => Promise<ZmodemReadStream>;
  onReadStream: (handleId: string, maxBytes: number) => Promise<Uint8Array>;
  onCloseReadStream: (handleId: string) => Promise<void>;
  onOpenWriteStream: (fullPath: string) => Promise<string>;
  onAppendWriteStream: (handleId: string, data: Uint8Array) => Promise<void>;
  onCloseWriteStream: (handleId: string) => Promise<void>;
  onAbortWriteStream: (handleId: string) => Promise<void>;
  onComplete: (fileName: string) => void;
  onError: (message: string) => void;
}

export type ZmodemSender = (data: Uint8Array) => void | Promise<void>;

type StoppableSession = Session & {
  stop_keepalive?: () => void;
  _stop_keepalive?: () => void;
};

export function stopSessionKeepaliveLocally(session: Session | null): void {
  if (!session) return;
  const stoppable = session as StoppableSession;
  try {
    if (typeof stoppable.stop_keepalive === "function") {
      stoppable.stop_keepalive();
    } else if (typeof stoppable._stop_keepalive === "function") {
      stoppable._stop_keepalive();
    }
  } catch {
    // Best-effort local cleanup must remain idempotent.
  }
}

export function isZfinHeader(payload: unknown): boolean {
  return (
    typeof payload === "object"
    && payload !== null
    && (payload as { NAME?: unknown }).NAME === "ZFIN"
  );
}

export function numberedName(name: string, n: number): string {
  const dot = name.lastIndexOf(".");
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const ext = dot > 0 ? name.slice(dot) : "";
  return `${stem}(${n})${ext}`;
}
