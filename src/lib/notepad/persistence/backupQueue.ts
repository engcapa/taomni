import {
  notepadBackupList,
  notepadBackupPrune,
  notepadBackupRead,
  notepadBackupWrite,
  notepadSaveBackupCopy,
  type NotepadBackupContent,
  type NotepadBackupEntry,
} from "../ipc";
import type { NotepadBackupMode } from "../../../stores/notepadPreferences";

export type DocumentBackupState = "idle" | "saving" | "saved" | "error";

export interface BackupDocumentSnapshot {
  docId: string;
  path: string | null;
  name: string;
  content: string;
  encoding: string;
  bom: boolean;
  eol: string;
  savedHash: string;
  dirty: boolean;
}

export interface BackupFingerprint {
  docId: string;
  path: string | null;
  name: string;
  length: number;
  digest: string;
  encoding: string;
  bom: boolean;
  eol: string;
  savedHash: string;
}

export interface FlushSnapshotOptions {
  force?: boolean;
  throwOnError?: boolean;
}

type BackupStateListener = (docId: string, state: DocumentBackupState, error?: string) => void;

type QueuedOperation =
  | {
    kind: "write";
    generation: number;
    snapshot: BackupDocumentSnapshot | null;
    fingerprint: BackupFingerprint | null;
    force: boolean;
    throwOnError: boolean;
    resolve: (entry: NotepadBackupEntry | null) => void;
    reject: (error: unknown) => void;
  }
  | {
    kind: "prune";
    generation: number;
    throwOnError: boolean;
    resolve: () => void;
    reject: (error: unknown) => void;
  };

interface DocChannel {
  generation: number;
  timer: ReturnType<typeof setTimeout> | null;
  pendingDebounceSnapshot: BackupDocumentSnapshot | null;
  running: boolean;
  runningOp: QueuedOperation | null;
  queue: QueuedOperation[];
  lastFlushed: BackupFingerprint | null;
  prunePending: boolean;
  refCount: number;
  released: boolean;
}

const SHA256_K = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);

const SHA256_W = new Uint32Array(64);
const SHA256_BLOCK = new Uint8Array(64);
const TEXT_ENCODER = typeof TextEncoder !== "undefined" ? new TextEncoder() : null;

function sha256StringHex(content: string): string | null {
  if (!TEXT_ENCODER) return null;
  let h0 = 0x6a09e667;
  let h1 = 0xbb67ae85;
  let h2 = 0x3c6ef372;
  let h3 = 0xa54ff53a;
  let h4 = 0x510e527f;
  let h5 = 0x9b05688c;
  let h6 = 0x1f83d9ab;
  let h7 = 0x5be0cd19;

  let blockOffset = 0;
  let totalBytes = 0;

  const processBlock = (buf: Uint8Array, offset: number) => {
    for (let i = 0; i < 16; i += 1) {
      const base = offset + i * 4;
      SHA256_W[i] =
        ((buf[base] << 24) | (buf[base + 1] << 16) | (buf[base + 2] << 8) | buf[base + 3]) >>> 0;
    }
    for (let i = 16; i < 64; i += 1) {
      const s0 = ((SHA256_W[i - 15] >>> 7) | (SHA256_W[i - 15] << 25))
        ^ ((SHA256_W[i - 15] >>> 18) | (SHA256_W[i - 15] << 14))
        ^ (SHA256_W[i - 15] >>> 3);
      const s1 = ((SHA256_W[i - 2] >>> 17) | (SHA256_W[i - 2] << 15))
        ^ ((SHA256_W[i - 2] >>> 19) | (SHA256_W[i - 2] << 13))
        ^ (SHA256_W[i - 2] >>> 10);
      SHA256_W[i] = (SHA256_W[i - 16] + s0 + SHA256_W[i - 7] + s1) >>> 0;
    }

    let a = h0;
    let b = h1;
    let c = h2;
    let d = h3;
    let e = h4;
    let f = h5;
    let g = h6;
    let h = h7;

    for (let i = 0; i < 64; i += 1) {
      const S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
      const ch = (e & f) ^ (~e & g);
      const temp1 = (h + S1 + ch + SHA256_K[i] + SHA256_W[i]) >>> 0;
      const S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
      const maj = (a & b) ^ (a & c) ^ (b & c);
      const temp2 = (S0 + maj) >>> 0;

      h = g;
      g = f;
      f = e;
      e = (d + temp1) >>> 0;
      d = c;
      c = b;
      b = a;
      a = (temp1 + temp2) >>> 0;
    }

    h0 = (h0 + a) >>> 0;
    h1 = (h1 + b) >>> 0;
    h2 = (h2 + c) >>> 0;
    h3 = (h3 + d) >>> 0;
    h4 = (h4 + e) >>> 0;
    h5 = (h5 + f) >>> 0;
    h6 = (h6 + g) >>> 0;
    h7 = (h7 + h) >>> 0;
  };

  // Stream in 64 KiB string slices so hashing large (20 MiB) strings never allocates a second full copy.
  const SLICE_CHARS = 32768;
  for (let pos = 0; pos < content.length;) {
    let end = Math.min(content.length, pos + SLICE_CHARS);
    // Avoid splitting a UTF-16 surrogate pair across slices.
    if (end < content.length) {
      const code = content.charCodeAt(end - 1);
      if (code >= 0xd800 && code <= 0xdbff) end += 1;
    }
    const bytes = TEXT_ENCODER.encode(content.slice(pos, end));
    pos = end;
    totalBytes += bytes.length;

    let offset = 0;
    if (blockOffset > 0) {
      const take = Math.min(64 - blockOffset, bytes.length);
      SHA256_BLOCK.set(bytes.subarray(0, take), blockOffset);
      blockOffset += take;
      offset += take;
      if (blockOffset === 64) {
        processBlock(SHA256_BLOCK, 0);
        blockOffset = 0;
      }
    }
    while (offset + 64 <= bytes.length) {
      processBlock(bytes, offset);
      offset += 64;
    }
    if (offset < bytes.length) {
      const rest = bytes.length - offset;
      SHA256_BLOCK.set(bytes.subarray(offset), 0);
      blockOffset = rest;
    }
  }

  // Final padding
  SHA256_BLOCK[blockOffset++] = 0x80;
  if (blockOffset > 56) {
    SHA256_BLOCK.fill(0, blockOffset, 64);
    processBlock(SHA256_BLOCK, 0);
    blockOffset = 0;
  }
  SHA256_BLOCK.fill(0, blockOffset, 56);
  const bitLenHi = Math.floor(totalBytes / 0x20000000) >>> 0;
  const bitLenLo = (totalBytes << 3) >>> 0;
  SHA256_BLOCK[56] = (bitLenHi >>> 24) & 0xff;
  SHA256_BLOCK[57] = (bitLenHi >>> 16) & 0xff;
  SHA256_BLOCK[58] = (bitLenHi >>> 8) & 0xff;
  SHA256_BLOCK[59] = bitLenHi & 0xff;
  SHA256_BLOCK[60] = (bitLenLo >>> 24) & 0xff;
  SHA256_BLOCK[61] = (bitLenLo >>> 16) & 0xff;
  SHA256_BLOCK[62] = (bitLenLo >>> 8) & 0xff;
  SHA256_BLOCK[63] = bitLenLo & 0xff;
  processBlock(SHA256_BLOCK, 0);

  return [h0, h1, h2, h3, h4, h5, h6, h7]
    .map((word) => word.toString(16).padStart(8, "0"))
    .join("");
}

function sameFingerprint(a: BackupFingerprint | null, b: BackupFingerprint | null): boolean {
  if (!a || !b) return false;
  return (
    a.docId === b.docId
    && a.path === b.path
    && a.name === b.name
    && a.length === b.length
    && a.digest === b.digest
    && a.encoding === b.encoding
    && a.bom === b.bom
    && a.eol === b.eol
    && a.savedHash === b.savedHash
  );
}

let digestOverrideForTests: ((content: string) => string | null) | null = null;

export function setBackupDigestOverrideForTests(
  fn: ((content: string) => string | null) | null,
): void {
  digestOverrideForTests = fn;
}

function computeContentDigest(content: string): string | null {
  if (digestOverrideForTests) {
    try {
      return digestOverrideForTests(content);
    } catch {
      return null;
    }
  }
  try {
    return sha256StringHex(content);
  } catch {
    return null;
  }
}

function buildFingerprint(snapshot: BackupDocumentSnapshot): BackupFingerprint | null {
  const digest = computeContentDigest(snapshot.content);
  if (!digest) return null;
  return {
    docId: snapshot.docId,
    path: snapshot.path,
    name: snapshot.name,
    length: snapshot.content.length,
    digest,
    encoding: snapshot.encoding,
    bom: snapshot.bom,
    eol: snapshot.eol,
    savedHash: snapshot.savedHash,
  };
}

export class NotepadBackupManager {
  private readonly channels = new Map<string, DocChannel>();
  private readonly prunePendingDocs = new Set<string>();
  private periodicTimer: ReturnType<typeof setInterval> | null = null;
  private onBackupState?: BackupStateListener;

  constructor(onBackupState?: BackupStateListener) {
    this.onBackupState = onBackupState;
  }

  setStateListener(listener?: BackupStateListener): void {
    this.onBackupState = listener;
  }

  private getOrCreateChannel(docId: string): DocChannel {
    let channel = this.channels.get(docId);
    if (!channel) {
      channel = {
        generation: 0,
        timer: null,
        pendingDebounceSnapshot: null,
        running: false,
        runningOp: null,
        queue: [],
        lastFlushed: null,
        prunePending: this.prunePendingDocs.has(docId),
        refCount: 0,
        released: false,
      };
      this.channels.set(docId, channel);
    }
    return channel;
  }

  private maybeGarbageCollect(docId: string, channel: DocChannel): void {
    if (channel.prunePending) {
      this.prunePendingDocs.add(docId);
    } else {
      this.prunePendingDocs.delete(docId);
    }
    if (
      channel.released
      && channel.refCount === 0
      && !channel.running
      && channel.queue.length === 0
      && channel.timer === null
    ) {
      channel.pendingDebounceSnapshot = null;
      channel.lastFlushed = null;
      this.channels.delete(docId);
    }
  }

  acquireDoc(docId: string): () => void {
    const channel = this.getOrCreateChannel(docId);
    channel.released = false;
    channel.refCount += 1;
    let releasedOnce = false;
    return () => {
      if (releasedOnce) return;
      releasedOnce = true;
      const current = this.channels.get(docId);
      if (!current) return;
      current.refCount = Math.max(0, current.refCount - 1);
      if (current.refCount === 0) {
        this.cancelTimer(current);
      }
    };
  }

  private cancelTimer(channel: DocChannel): void {
    if (channel.timer !== null) {
      clearTimeout(channel.timer);
      channel.timer = null;
    }
    channel.pendingDebounceSnapshot = null;
  }

  scheduleDebouncedBackup(snapshot: BackupDocumentSnapshot, delayMs = 300): void {
    const channel = this.getOrCreateChannel(snapshot.docId);
    channel.released = false;
    this.cancelTimer(channel);
    if (!snapshot.dirty) return;
    const generation = channel.generation;
    channel.pendingDebounceSnapshot = snapshot;
    channel.timer = setTimeout(() => {
      channel.timer = null;
      const pending = channel.pendingDebounceSnapshot;
      channel.pendingDebounceSnapshot = null;
      if (!pending || channel.generation !== generation) return;
      void this.flushSnapshot(pending);
    }, delayMs);
  }

  flushSnapshot(
    snapshot: BackupDocumentSnapshot,
    options?: FlushSnapshotOptions,
  ): Promise<NotepadBackupEntry | null> {
    if (!snapshot.dirty) return Promise.resolve(null);
    const channel = this.getOrCreateChannel(snapshot.docId);
    channel.released = false;
    const force = options?.force === true;
    const throwOnError = options?.throwOnError === true;

    const fingerprint = buildFingerprint(snapshot);

    // Deduplicate only consecutive identical-version intents; never collapse A -> B -> A.
    if (!force && fingerprint && !channel.prunePending) {
      const tailOp = channel.queue.length > 0
        ? channel.queue[channel.queue.length - 1]
        : channel.runningOp;
      if (tailOp) {
        if (tailOp.kind === "write" && sameFingerprint(tailOp.fingerprint, fingerprint)) {
          return Promise.resolve(null);
        }
      } else if (sameFingerprint(channel.lastFlushed, fingerprint)) {
        return Promise.resolve(null);
      }
    }

    const opGeneration = ++channel.generation;

    return new Promise<NotepadBackupEntry | null>((resolve, reject) => {
      const op: QueuedOperation = {
        kind: "write",
        generation: opGeneration,
        snapshot,
        fingerprint,
        force,
        throwOnError,
        resolve,
        reject,
      };
      channel.queue.push(op);
      void this.drain(snapshot.docId, channel);
    });
  }

  cancelDoc(docId: string): void {
    const channel = this.channels.get(docId);
    if (!channel) return;
    this.cancelTimer(channel);
  }

  pruneDoc(docId: string, options?: { throwOnError?: boolean }): Promise<void> {
    const channel = this.getOrCreateChannel(docId);
    this.cancelTimer(channel);
    const opGeneration = ++channel.generation;
    channel.lastFlushed = null;

    // Cancel any unstarted queued writes preceding this prune.
    const remaining: QueuedOperation[] = [];
    for (const queued of channel.queue) {
      if (queued.kind === "write") {
        queued.snapshot = null;
        queued.resolve(null);
      } else {
        remaining.push(queued);
      }
    }
    channel.queue = remaining;

    return new Promise<void>((resolve, reject) => {
      const op: QueuedOperation = {
        kind: "prune",
        generation: opGeneration,
        throwOnError: options?.throwOnError === true,
        resolve,
        reject,
      };
      channel.queue.push(op);
      void this.drain(docId, channel);
    });
  }

  async rekeyDoc(
    oldDocId: string,
    newDocId: string,
    dirtySnapshot?: BackupDocumentSnapshot | null,
  ): Promise<NotepadBackupEntry | null> {
    if (oldDocId !== newDocId) {
      await this.pruneDoc(oldDocId);
      this.releaseDoc(oldDocId);
    } else if (!dirtySnapshot?.dirty) {
      await this.pruneDoc(newDocId);
      return null;
    }
    if (dirtySnapshot && dirtySnapshot.dirty) {
      return this.flushSnapshot({ ...dirtySnapshot, docId: newDocId }, { force: true });
    }
    return null;
  }

  releaseDoc(docId: string, options?: { pruneIfClean?: boolean }): void {
    const channel = this.channels.get(docId);
    if (!channel) {
      if (options?.pruneIfClean) {
        void this.pruneDoc(docId).finally(() => this.releaseDoc(docId));
      }
      return;
    }
    this.cancelTimer(channel);
    channel.refCount = 0;
    channel.released = true;
    channel.lastFlushed = null;

    if (options?.pruneIfClean) {
      void this.pruneDoc(docId).finally(() => {
        channel.released = true;
        channel.lastFlushed = null;
        this.maybeGarbageCollect(docId, channel);
      });
      return;
    }

    const kept: QueuedOperation[] = [];
    for (const op of channel.queue) {
      if (op.kind === "write" && !op.force) {
        op.snapshot = null;
        op.resolve(null);
      } else {
        kept.push(op);
      }
    }
    channel.queue = kept;
    this.maybeGarbageCollect(docId, channel);
  }

  hasPendingPrune(docId: string): boolean {
    return this.prunePendingDocs.has(docId) || Boolean(this.channels.get(docId)?.prunePending);
  }

  private async drain(docId: string, channel: DocChannel): Promise<void> {
    if (channel.running) return;
    channel.running = true;
    try {
      while (channel.queue.length > 0) {
        const op = channel.queue.shift()!;
        channel.runningOp = op;

        let settle: () => void;
        if (op.kind === "write") {
          settle = await this.executeWrite(docId, channel, op);
        } else {
          settle = await this.executePrune(docId, channel, op);
        }

        channel.runningOp = null;
        if (channel.queue.length === 0) {
          channel.running = false;
          this.maybeGarbageCollect(docId, channel);
        }
        settle();
        if (channel.queue.length > 0 && !channel.running) {
          channel.running = true;
        }
      }
    } finally {
      channel.running = false;
      channel.runningOp = null;
      this.maybeGarbageCollect(docId, channel);
    }
  }

  private async executeWrite(
    docId: string,
    channel: DocChannel,
    op: Extract<QueuedOperation, { kind: "write" }>,
  ): Promise<() => void> {
    const snap = op.snapshot;
    op.snapshot = null;
    if (!snap) {
      return () => op.resolve(null);
    }
    const payload = {
      docId: snap.docId,
      path: snap.path,
      name: snap.name,
      content: snap.content,
      encoding: snap.encoding,
      bom: snap.bom,
      eol: snap.eol,
      savedHash: snap.savedHash,
    };
    const isCurrent = () => channel.generation === op.generation && !channel.released;

    if (isCurrent()) {
      this.onBackupState?.(docId, "saving");
    }

    try {
      const entry = await notepadBackupWrite(payload);
      if (isCurrent()) {
        channel.lastFlushed = op.fingerprint;
        channel.prunePending = false;
        this.prunePendingDocs.delete(docId);
        this.onBackupState?.(docId, "saved");
      }
      return () => op.resolve(entry);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (isCurrent()) {
        channel.lastFlushed = null;
        this.onBackupState?.(docId, "error", msg);
      }
      if (op.throwOnError) {
        return () => op.reject(err);
      }
      return () => op.resolve(null);
    }
  }

  private async executePrune(
    docId: string,
    channel: DocChannel,
    op: Extract<QueuedOperation, { kind: "prune" }>,
  ): Promise<() => void> {
    const isCurrent = () => channel.generation === op.generation;
    try {
      await notepadBackupPrune(docId);
      channel.prunePending = false;
      this.prunePendingDocs.delete(docId);
      if (isCurrent()) {
        channel.lastFlushed = null;
        if (!channel.released) {
          this.onBackupState?.(docId, "idle");
        }
      }
      return () => op.resolve();
    } catch (err) {
      channel.prunePending = true;
      this.prunePendingDocs.add(docId);
      if (isCurrent()) {
        channel.lastFlushed = null;
        const msg = err instanceof Error ? err.message : String(err);
        if (!channel.released) {
          this.onBackupState?.(docId, "error", msg);
        }
      }
      if (op.throwOnError) {
        return () => op.reject(err);
      }
      return () => op.resolve();
    }
  }

  async createSaveBackupCopy(
    sourcePath: string,
    mode: NotepadBackupMode,
    customDir: string,
  ): Promise<string | null> {
    if (mode === "none") return null;
    return notepadSaveBackupCopy({
      sourcePath,
      mode,
      customDir: customDir.trim() || null,
    });
  }

  startPeriodicBackup(
    intervalSec: number,
    collectDirty: () => BackupDocumentSnapshot[],
  ): () => void {
    this.stopPeriodicBackup();
    const ms = Math.max(5, intervalSec) * 1000;
    this.periodicTimer = setInterval(() => {
      for (const snap of collectDirty()) {
        if (snap.dirty) void this.flushSnapshot(snap);
      }
    }, ms);
    return () => this.stopPeriodicBackup();
  }

  stopPeriodicBackup(): void {
    if (this.periodicTimer) {
      clearInterval(this.periodicTimer);
      this.periodicTimer = null;
    }
  }

  dispose(): void {
    this.stopPeriodicBackup();
    for (const channel of this.channels.values()) {
      this.cancelTimer(channel);
      channel.generation += 1;
      channel.released = true;
      channel.lastFlushed = null;
      for (const op of channel.queue) {
        if (op.kind === "write") {
          op.snapshot = null;
          op.resolve(null);
        } else {
          op.resolve();
        }
      }
      channel.queue = [];
    }
    this.channels.clear();
    this.prunePendingDocs.clear();
  }

  getDiagnosticsForTests(): {
    activeChannels: number;
    activeTimers: number;
    retainedFingerprints: number;
    pendingPrunes: number;
    hasPeriodicTimer: boolean;
  } {
    let activeTimers = 0;
    let retainedFingerprints = 0;
    for (const ch of this.channels.values()) {
      if (ch.timer !== null) activeTimers += 1;
      if (ch.lastFlushed !== null) retainedFingerprints += 1;
    }
    return {
      activeChannels: this.channels.size,
      activeTimers,
      retainedFingerprints,
      pendingPrunes: this.prunePendingDocs.size,
      hasPeriodicTimer: this.periodicTimer !== null,
    };
  }
}

let coreManager: NotepadBackupManager | null = null;

export function getCoreNotepadBackupManager(): NotepadBackupManager {
  if (!coreManager) {
    coreManager = new NotepadBackupManager();
  }
  return coreManager;
}

export function resetCoreNotepadBackupForTests(): void {
  coreManager?.dispose();
  coreManager = null;
  digestOverrideForTests = null;
}

export async function listPendingBackups(): Promise<NotepadBackupEntry[]> {
  return notepadBackupList();
}

export async function loadPendingBackupContent(id: string): Promise<NotepadBackupContent> {
  return notepadBackupRead(id);
}
