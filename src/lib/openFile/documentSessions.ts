import type { EditorKind, Location, OpenOutcome, WorkspaceOpenRequest } from "./editorRouting";
import { documentPathKey } from "./pathIdentity";

export type DocumentSaveKind = "original" | "save-as" | "export";

export type DocumentSaveResult =
  | { kind: "saved"; revision: number; path?: string }
  | { kind: "cancelled" }
  | { kind: "conflict"; detail: string }
  | { kind: "failed"; detail: string };

export type DocumentCloseDecision = "save" | "keep-draft" | "discard" | "cancel";

export interface DocumentCloseResult {
  closed: boolean;
  released: boolean;
  reason?: "cancelled" | "conflict" | "failed";
  detail?: string;
}

export interface DocumentCapabilities {
  canEdit: boolean;
  supportsMultiView: boolean;
  supportedLocations: readonly ("text" | "heading" | "page")[];
  canSafeEvict: boolean;
  canSwitchToCode: boolean;
}

export interface DocumentSessionSnapshot {
  docKey: string;
  path: string;
  editor: EditorKind;
  providerSlug?: string;
  revision: number;
  savedRevision: number;
  dirty: boolean;
  readOnlyReason?: string;
  saving: boolean;
  conflict: boolean;
  error: string | null;
  viewCount: number;
  writableViewCount: number;
  capabilities: DocumentCapabilities;
}

export interface EditorViewAdapter {
  readonly viewId: string;
  readonly groupId: string;
  readonly docKey: string;
  readonly editor: EditorKind;
  readonly ready: boolean;
  focus: () => boolean;
  reveal: (location: Location) => Promise<boolean> | boolean;
  captureState: () => Record<string, unknown> | null;
  restoreState: (state: Record<string, unknown> | null) => void;
  commands: Record<string, () => Promise<boolean> | boolean>;
  dispose: () => void;
}

export interface EditorHost {
  readonly windowId: string;
  getPortalRoot: () => HTMLElement | null;
  listDocuments: () => DocumentSessionSnapshot[];
  openDocument: (request: WorkspaceOpenRequest) => Promise<OpenOutcome>;
  closeView: (viewId: string) => Promise<boolean>;
  selectView: (viewId: string) => void;
  renameDocument: (oldPath: string, newPath: string) => Promise<boolean>;
  setStatus: (message: string) => void;
  registerCommands: (viewId: string, commands: Record<string, () => Promise<boolean> | boolean>) => () => void;
}

export interface DocumentSessionViewBinding {
  viewId: string;
  groupId: string;
  writable: boolean;
  adapter?: EditorViewAdapter;
}

export interface DocumentSessionHooks {
  onSave?: (params: {
    docKey: string;
    path: string;
    revision: number;
    kind: DocumentSaveKind;
    targetPath?: string;
  }) => Promise<DocumentSaveResult>;
  onKeepDraft?: (snapshot: DocumentSessionSnapshot) => Promise<void> | void;
  onDiscard?: (snapshot: DocumentSessionSnapshot) => Promise<void> | void;
  onLastWriterClose?: (snapshot: DocumentSessionSnapshot) => Promise<DocumentCloseDecision> | DocumentCloseDecision;
  onRelease?: (snapshot: DocumentSessionSnapshot) => Promise<void> | void;
}

export interface DocumentSessionInit {
  docKey?: string;
  path: string;
  editor: EditorKind;
  providerSlug?: string;
  readOnlyReason?: string;
  dirty?: boolean;
  revision?: number;
  capabilities?: Partial<DocumentCapabilities>;
  hooks?: DocumentSessionHooks;
}

export type DocumentSessionListener = (snapshot: DocumentSessionSnapshot) => void;

export function defaultCapabilitiesForEditor(
  editor: EditorKind,
  readOnlyReason?: string,
): DocumentCapabilities {
  const writable = !readOnlyReason;
  switch (editor) {
    case "code":
      return {
        canEdit: writable,
        supportsMultiView: true,
        supportedLocations: ["text"],
        canSafeEvict: true,
        canSwitchToCode: true,
      };
    case "notepad":
      return {
        canEdit: writable,
        supportsMultiView: true,
        supportedLocations: ["text"],
        canSafeEvict: true,
        canSwitchToCode: true,
      };
    case "markdown":
      return {
        canEdit: writable,
        supportsMultiView: true,
        supportedLocations: ["text", "heading"],
        canSafeEvict: true,
        canSwitchToCode: true,
      };
    case "module":
      return {
        canEdit: writable,
        supportsMultiView: false,
        supportedLocations: ["page"],
        canSafeEvict: false,
        canSwitchToCode: false,
      };
    case "table":
      return {
        canEdit: false,
        supportsMultiView: true,
        supportedLocations: ["text"],
        canSafeEvict: true,
        canSwitchToCode: true,
      };
    case "html":
      // Compatibility only: local HTML previews live in browser local tabs and
      // never create workspace entries/sessions. Kept so legacy records that
      // still resolve to `EditorKind: "html"` remain type-safe.
      return {
        canEdit: false,
        supportsMultiView: true,
        supportedLocations: ["text"],
        canSafeEvict: true,
        canSwitchToCode: true,
      };
    case "image":
      return {
        canEdit: false,
        supportsMultiView: true,
        supportedLocations: [],
        canSafeEvict: true,
        canSwitchToCode: false,
      };
    case "archive":
      return {
        canEdit: false,
        supportsMultiView: true,
        supportedLocations: [],
        canSafeEvict: true,
        canSwitchToCode: false,
      };
  }
}

export interface DocumentSession {
  readonly docKey: string;
  getSnapshot: () => DocumentSessionSnapshot;
  subscribe: (listener: DocumentSessionListener) => () => void;
  attachView: (binding: DocumentSessionViewBinding) => void;
  detachView: (viewId: string) => void;
  listViews: () => DocumentSessionViewBinding[];
  markEdited: (revision?: number) => number;
  markClean: (savedRevision?: number) => void;
  setConflict: (conflict: boolean, detail?: string | null) => void;
  setEditor: (editor: EditorKind, providerSlug?: string) => void;
  updateHooks: (hooks: Partial<DocumentSessionHooks>) => void;
  save: (options?: { kind?: DocumentSaveKind; targetPath?: string }) => Promise<DocumentSaveResult>;
  keepDraft: () => Promise<void>;
  discard: () => Promise<void>;
  close: (viewId?: string) => Promise<DocumentCloseResult>;
  rekey: (newPath: string, newDocKey?: string) => { ok: true; docKey: string } | { ok: false; detail: string };
}

class ManagedDocumentSession implements DocumentSession {
  private _docKey: string;
  private _path: string;
  private _editor: EditorKind;
  private _providerSlug?: string;
  private _readOnlyReason?: string;
  private _revision: number;
  private _savedRevision: number;
  private _dirty: boolean;
  private _saving = false;
  private _conflict = false;
  private _error: string | null = null;
  private _capabilities: DocumentCapabilities;
  private _hooks: DocumentSessionHooks;
  private readonly _views = new Map<string, DocumentSessionViewBinding>();
  private readonly _listeners = new Set<DocumentSessionListener>();
  private _saveQueue: Promise<unknown> = Promise.resolve();
  private _inFlightOriginalSave: { revision: number; promise: Promise<DocumentSaveResult> } | null = null;
  private _released = false;
  private _pendingWrites = 0;
  private _closing?: Promise<DocumentCloseResult>;
  private readonly _registry: DocumentSessionRegistry;

  constructor(registry: DocumentSessionRegistry, init: DocumentSessionInit) {
    this._registry = registry;
    this._path = init.path;
    this._docKey = init.docKey ?? documentPathKey(init.path);
    this._editor = init.editor;
    this._providerSlug = init.providerSlug;
    this._readOnlyReason = init.readOnlyReason;
    this._revision = init.revision ?? 0;
    this._dirty = Boolean(init.dirty);
    this._savedRevision = this._dirty ? Math.max(0, this._revision - 1) : this._revision;
    this._capabilities = {
      ...defaultCapabilitiesForEditor(init.editor, init.readOnlyReason),
      ...(init.capabilities ?? {}),
    };
    this._hooks = { ...(init.hooks ?? {}) };
  }

  get docKey(): string {
    return this._docKey;
  }

  getSnapshot(): DocumentSessionSnapshot {
    let writableViewCount = 0;
    for (const view of this._views.values()) {
      if (view.writable) writableViewCount += 1;
    }
    return {
      docKey: this._docKey,
      path: this._path,
      editor: this._editor,
      providerSlug: this._providerSlug,
      revision: this._revision,
      savedRevision: this._savedRevision,
      dirty: this._dirty,
      readOnlyReason: this._readOnlyReason,
      saving: this._saving,
      conflict: this._conflict,
      error: this._error,
      viewCount: this._views.size,
      writableViewCount,
      capabilities: { ...this._capabilities },
    };
  }

  private emit(): void {
    const snap = this.getSnapshot();
    for (const listener of this._listeners) {
      listener(snap);
    }
  }

  subscribe(listener: DocumentSessionListener): () => void {
    this._listeners.add(listener);
    return () => {
      this._listeners.delete(listener);
    };
  }

  attachView(binding: DocumentSessionViewBinding): void {
    this._released = false;
    this._views.set(binding.viewId, { ...binding });
    this.emit();
  }

  detachView(viewId: string): void {
    const existing = this._views.get(viewId);
    if (!existing) return;
    this._views.delete(viewId);
    try {
      existing.adapter?.dispose();
    } catch {
      /* View disposal is best-effort during detach. */
    }
    this.emit();
    if (this._views.size === 0) {
      void this.releaseIfEmpty();
    }
  }

  listViews(): DocumentSessionViewBinding[] {
    return Array.from(this._views.values()).map((v) => ({ ...v }));
  }

  markEdited(revision?: number): number {
    this._revision = revision !== undefined ? Math.max(this._revision + 1, revision) : this._revision + 1;
    this._dirty = true;
    this._error = null;
    this.emit();
    return this._revision;
  }

  markClean(savedRevision = this._revision): void {
    this._savedRevision = Math.max(this._savedRevision, savedRevision);
    // Only clear dirty when no newer edit happened after the saved revision.
    if (this._revision <= this._savedRevision) {
      this._dirty = false;
    }
    this._conflict = false;
    this._error = null;
    this.emit();
  }

  setConflict(conflict: boolean, detail: string | null = null): void {
    this._conflict = conflict;
    this._error = detail;
    this.emit();
  }

  setEditor(editor: EditorKind, providerSlug?: string): void {
    if (this._editor === editor && this._providerSlug === providerSlug) return;
    this._editor = editor;
    this._providerSlug = providerSlug;
    this._capabilities = defaultCapabilitiesForEditor(editor, this._readOnlyReason);
    this.emit();
  }

  updateHooks(hooks: Partial<DocumentSessionHooks>): void {
    this._hooks = { ...this._hooks, ...hooks };
  }

  save(options?: { kind?: DocumentSaveKind; targetPath?: string }): Promise<DocumentSaveResult> {
    const kind = options?.kind ?? "original";
    const targetPath = options?.targetPath;
    if (kind === "original" && this._readOnlyReason) {
      return Promise.resolve({
        kind: "failed",
        detail: this._readOnlyReason,
      });
    }

    // Deduplicate concurrent original saves targeting the exact same revision.
    if (
      kind === "original"
      && this._inFlightOriginalSave
      && this._inFlightOriginalSave.revision === this._revision
    ) {
      return this._inFlightOriginalSave.promise;
    }

    const capturedRevision = this._revision;
    const write = this._hooks.onSave;
    const path = this._path;
    const docKey = this._docKey;
    this._pendingWrites += 1;
    const runSave = async (): Promise<DocumentSaveResult> => {
      if (kind === "original") {
        this._saving = true;
        this._error = null;
        this.emit();
      }
      try {
        const result: DocumentSaveResult = write
          ? await write({
              docKey,
              path,
              revision: capturedRevision,
              kind,
              targetPath,
            })
          : { kind: "failed", detail: "No save handler for this document" };

        if (kind === "original") {
          if (result.kind === "saved") {
            const committedRevision = Math.min(capturedRevision, result.revision);
            this._savedRevision = Math.max(this._savedRevision, committedRevision);
            if (this._revision <= this._savedRevision) {
              this._dirty = false;
            }
            this._conflict = false;
            this._error = null;
          } else if (result.kind === "conflict") {
            this._conflict = true;
            this._error = result.detail;
          } else if (result.kind === "failed") {
            this._error = result.detail;
          }
        }
        return result;
      } catch (err) {
        const detail = err instanceof Error ? err.message : String(err);
        if (kind === "original") {
          this._error = detail;
        }
        return { kind: "failed", detail };
      } finally {
        this._pendingWrites -= 1;
        if (kind === "original") {
          this._saving = false;
          if (this._inFlightOriginalSave?.revision === capturedRevision) {
            this._inFlightOriginalSave = null;
          }
          this.emit();
        }
      }
    };

    const queued = this._saveQueue.catch(() => undefined).then(runSave);
    this._saveQueue = queued;
    if (kind === "original") {
      this._inFlightOriginalSave = { revision: capturedRevision, promise: queued };
    }
    return queued;
  }

  async keepDraft(): Promise<void> {
    if (!this._hooks.onKeepDraft) throw new Error("No draft handler for this document");
    await this._hooks.onKeepDraft(this.getSnapshot());
  }

  async discard(): Promise<void> {
    const snapshot = this.getSnapshot();
    await this._hooks.onDiscard?.(snapshot);
    if (snapshot.revision !== this._revision || snapshot.docKey !== this._docKey) return;
    this._dirty = false;
    this._savedRevision = this._revision;
    this._conflict = false;
    this._error = null;
    this.emit();
  }

  close(viewId?: string): Promise<DocumentCloseResult> {
    if (this._closing) return Promise.resolve({ closed: false, released: false, reason: "cancelled" });
    this._closing = this.closeView(viewId).catch((error): DocumentCloseResult => ({
      closed: false, released: false, reason: "failed",
      detail: error instanceof Error ? error.message : String(error),
    })).finally(() => { this._closing = undefined; });
    return this._closing;
  }

  private async closeView(viewId?: string): Promise<DocumentCloseResult> {
    const snapshot = this.getSnapshot();
    const targets = new Map(this._views);
    const changed = () => snapshot.docKey !== this._docKey || snapshot.path !== this._path
      || snapshot.revision !== this._revision || snapshot.editor !== this._editor
      || targets.size !== this._views.size
      || Array.from(targets).some(([key, value]) => this._views.get(key) !== value);
    const stale: DocumentCloseResult = { closed: false, released: false, reason: "cancelled" };
    if (this._pendingWrites > 0) {
      await this._saveQueue;
      if (changed() || this._pendingWrites > 0) return stale;
    }
    if (viewId !== undefined && !this._views.has(viewId)) {
      return { closed: true, released: this._views.size === 0 };
    }

    const closingTarget = viewId !== undefined ? this._views.get(viewId) : undefined;
    let remainingWritable = 0;
    if (viewId !== undefined) {
      for (const [id, view] of this._views.entries()) {
        if (id !== viewId && view.writable) remainingWritable += 1;
      }
    }

    const isLastWriter = viewId === undefined
      ? this._dirty
      : Boolean(closingTarget?.writable) && remainingWritable === 0 && this._dirty;

    if (isLastWriter) {
      const decision: DocumentCloseDecision = this._hooks.onLastWriterClose
        ? await this._hooks.onLastWriterClose(this.getSnapshot())
        : "keep-draft";
      if (changed() || this._pendingWrites > 0 || decision === "cancel") {
        return { closed: false, released: false, reason: "cancelled" };
      }
      if (decision === "save") {
        const saved = await this.save({ kind: "original" });
        if (saved.kind !== "saved") {
          return {
            closed: false,
            released: false,
            reason: saved.kind,
            detail: saved.kind === "cancelled" ? undefined : saved.detail,
          };
        }
        if (this._dirty) return stale;
      } else if (decision === "keep-draft") {
        await this.keepDraft();
      } else if (decision === "discard") {
        await this.discard();
      }
      if (changed() || this._pendingWrites > 0) return stale;
    }

    if (viewId !== undefined) {
      const removed = this._views.get(viewId);
      this._views.delete(viewId);
      try {
        removed?.adapter?.dispose();
      } catch {
        /* best effort */
      }
    } else {
      for (const view of this._views.values()) {
        try {
          view.adapter?.dispose();
        } catch {
          /* best effort */
        }
      }
      this._views.clear();
    }

    this.emit();
    const released = await this.releaseIfEmpty();
    return { closed: true, released };
  }

  rekey(newPath: string, explicitNewDocKey?: string): { ok: true; docKey: string } | { ok: false; detail: string } {
    if (this._pendingWrites > 0) return { ok: false, detail: "A write is still pending" };
    const nextKey = explicitNewDocKey ?? documentPathKey(newPath);
    if (nextKey !== this._docKey) {
      const conflict = this._registry.get(nextKey);
      if (conflict && conflict !== this) {
        return {
          ok: false,
          detail: "Target document already has an open session",
        };
      }
      this._registry._rebindKey(this._docKey, nextKey, this);
      this._docKey = nextKey;
    }
    this._path = newPath;
    this.emit();
    return { ok: true, docKey: nextKey };
  }

  private async releaseIfEmpty(): Promise<boolean> {
    if (this._views.size > 0 || this._released) return false;
    this._released = true;
    const snap = this.getSnapshot();
    this._registry._deleteKey(this._docKey, this);
    try {
      await this._hooks.onRelease?.(snap);
    } catch {
      /* Release cleanup is best-effort. */
    }
    this._listeners.clear();
    return true;
  }
}

export class DocumentSessionRegistry {
  private readonly sessions = new Map<string, ManagedDocumentSession>();

  claim(init: DocumentSessionInit): DocumentSession {
    const key = init.docKey ?? documentPathKey(init.path);
    const existing = this.sessions.get(key);
    if (existing) {
      if (init.hooks) existing.updateHooks(init.hooks);
      return existing;
    }
    const created = new ManagedDocumentSession(this, { ...init, docKey: key });
    this.sessions.set(key, created);
    return created;
  }

  get(docKey: string): DocumentSession | undefined {
    return this.sessions.get(docKey);
  }

  getByPath(path: string): DocumentSession | undefined {
    return this.sessions.get(documentPathKey(path));
  }

  list(): DocumentSessionSnapshot[] {
    return Array.from(this.sessions.values()).map((session) => session.getSnapshot());
  }

  /** Save all dirty sessions once per docKey, deduplicating by docKey and summarizing failures. */
  async saveAll(): Promise<{ saved: string[]; failed: Array<{ docKey: string; detail: string }> }> {
    const saved: string[] = [];
    const failed: Array<{ docKey: string; detail: string }> = [];
    const targets = Array.from(this.sessions.values()).filter((s) => {
      const snap = s.getSnapshot();
      return snap.dirty && !snap.readOnlyReason;
    });
    for (const session of targets) {
      const result = await session.save({ kind: "original" });
      if (result.kind === "saved") {
        saved.push(session.docKey);
      } else if (result.kind !== "cancelled") {
        failed.push({ docKey: session.docKey, detail: result.detail });
      }
    }
    return { saved, failed };
  }

  clear(): void {
    this.sessions.clear();
  }

  /** @internal */
  _rebindKey(oldKey: string, newKey: string, session: ManagedDocumentSession): void {
    if (this.sessions.get(oldKey) === session) {
      this.sessions.delete(oldKey);
    }
    this.sessions.set(newKey, session);
  }

  /** @internal */
  _deleteKey(docKey: string, session: ManagedDocumentSession): void {
    if (this.sessions.get(docKey) === session) {
      this.sessions.delete(docKey);
    }
  }
}

export const workspaceDocumentSessions = new DocumentSessionRegistry();
