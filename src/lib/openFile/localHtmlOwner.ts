import type {
  LocalHtmlGrant, LocalHtmlLease, LocalHtmlPreview, LocalHtmlReference, LocalHtmlTransport, LocalHtmlVersion, UnownedLocalHtml,
} from "../ipc/localHtml";
import { returnUnusedGrant, type LocalHtmlFailure, type OpenLocalHtmlRequest, type PreviewOpenOutcome } from "./localHtml";
import { localPreviewHref, validatePreviewSession } from "./localHtmlBridge";
import { documentPathKey } from "./pathIdentity";

export interface ViewerSnapshot {
  readonly documents: readonly LocalHtmlPreview[];
  readonly activeId: string | null;
  readonly pending?: readonly LocalHtmlReference[];
  readonly order?: readonly string[];
  readonly covered?: boolean;
  readonly accessRefresh?: "checking" | "failed";
}

export function orderedHtmlReferences(state: ViewerSnapshot): readonly LocalHtmlReference[] {
  if (!state.pending?.length || !state.order) return state.documents;
  const byId = new Map([...state.documents, ...state.pending].map(doc => [doc.id, doc]));
  return state.order.map(id => byId.get(id)!);
}

const failureMessages = {
  NOT_FOUND: "The local HTML file could not be found.",
  UNSUPPORTED: "Only .html and .htm files can be previewed as local HTML.",
  TOO_LARGE: "The local HTML file is too large to preview.",
  POLICY_DENIED: "Access to this local file was denied.",
  SOURCE_CHANGED: "The file changed on disk. Reopen it to continue.",
  STALE_OWNER: "The preview changed or expired. Try opening the file again.",
  UNAVAILABLE: "The local HTML preview is unavailable.",
};

export function localPreviewFailure(cause: unknown): LocalHtmlFailure {
  const error = cause as Partial<LocalHtmlFailure> | null;
  const code = typeof error?.code === "string" && Object.hasOwn(failureMessages, error.code)
    ? error.code as keyof typeof failureMessages : "UNAVAILABLE";
  const detailId = typeof error?.detailId === "string" && /^[a-z0-9-]{1,64}$/.test(error.detailId)
    ? error.detailId : undefined;
  const detail = code === "TOO_LARGE" && detailId === "too-many-previews"
    ? "Close other local previews and try again." : failureMessages[code];
  return { kind: "failed", code, detail, detailId, retryable: error?.retryable ?? true };
}

function stale(detailId: string): never {
  throw localPreviewFailure({ code: "STALE_OWNER", detailId });
}

function sameFile(a: LocalHtmlReference, b: LocalHtmlGrant | LocalHtmlReference): boolean {
  return documentPathKey(a.path) === documentPathKey(b.path) && a.source === b.source
    && a.name === b.name && (a.readOnlyReason ?? null) === (b.readOnlyReason ?? null);
}

function validSuccessor(doc: LocalHtmlPreview, old: LocalHtmlPreview): boolean {
  if (!sameFile(doc, old) || doc.id !== old.id || doc.generation < old.generation) return false;
  if (doc.generation > old.generation) return doc.token !== old.token;
  return doc.token === old.token && doc.url === old.url && doc.allowScripts === old.allowScripts &&
    doc.allowNetwork === old.allowNetwork && doc.allowResources === old.allowResources;
}

function validateReference(doc: LocalHtmlReference): void {
  if (!doc.id || !Number.isSafeInteger(doc.generation) || doc.generation < 1 ||
    !doc.path || !doc.name ||
    !["local", "workspace", "remote-temp", "mail-attachment"].includes(doc.source) ||
    (doc.source === "remote-temp" && !doc.readOnlyReason) ||
    (doc.source === "mail-attachment" && doc.readOnlyReason !== "mail-attachment")) {
    stale("invalid-document");
  }
}

function validateDocument(doc: LocalHtmlPreview): void {
  validateReference(doc);
  const temporary = doc.source === "mail-attachment" || doc.source === "remote-temp";
  if (typeof doc.allowScripts !== "boolean" ||
      (doc.allowNetwork !== undefined && typeof doc.allowNetwork !== "boolean") ||
      (doc.allowResources !== undefined && typeof doc.allowResources !== "boolean") ||
      (doc.source !== "local" && (doc.allowNetwork || doc.allowScripts)) ||
      (temporary && doc.allowResources)) stale("invalid-document");
  validatePreviewSession(doc);
  if (!localPreviewHref(doc.url, doc)) stale("invalid-entry");
}

function sameVersion(doc: LocalHtmlReference, version: LocalHtmlVersion): boolean {
  return doc.id === version.id && doc.generation === version.generation;
}

/**
 * One instance per shell WebView. Serialize native publication, rollback and
 * replacement so another open cannot adopt a cancelled document mid-cleanup.
 * No bearer, policy, history or temporary file ownership goes into storage.
 */
export class LocalHtmlOwner {
  private lease?: LocalHtmlLease;
  private epoch = 0;
  private accessCheck = 0;
  private tail = Promise.resolve();
  private state: ViewerSnapshot = { documents: [], activeId: null };
  private suspended?: { order: string[]; activeId: string | null; label?: string };
  private readonly listeners = new Set<() => void>();
  private readonly pendingFocus = new Set<() => void>();

  constructor(private readonly transport: LocalHtmlTransport) {}

  getSnapshot = (): ViewerSnapshot => this.state;

  /** The native exit challenge must match the already attached instance. */
  exitInstance(): string | undefined {
    return this.lease?.instance;
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  private publish(
    documents: readonly LocalHtmlPreview[], activeId: string | null,
    pending: readonly LocalHtmlReference[] = this.state.pending ?? [],
  ): void {
    const live = new Map(documents.map(doc => [doc.id, doc]));
    const waiting = pending.filter(doc => !live.has(doc.id));
    const ids = new Set([...live.keys(), ...waiting.map(doc => doc.id)]);
    const order = (this.suspended?.order ?? this.state.order ?? []).filter(id => ids.has(id));
    for (const id of ids) if (!order.includes(id)) order.push(id);
    const arranged = order.flatMap(id => live.has(id) ? [live.get(id)!] : []);
    this.suspended = undefined;
    const status = this.state.accessRefresh && arranged.some(doc => doc.source === "local")
      ? { accessRefresh: this.state.accessRefresh } : {};
    this.state = waiting.length
      ? { documents: arranged, activeId, pending: waiting, order, ...status }
      : { documents: arranged, activeId, ...status };
    for (const notify of this.listeners) notify();
  }

  private revoke(): void {
    this.epoch++;
    this.accessCheck++;
    for (const cancel of this.pendingFocus) cancel();
    this.pendingFocus.clear();
    this.lease = undefined;
    this.tail = Promise.resolve();
  }

  /** Profile replacement or teardown forgets the entire window. */
  invalidate(): void {
    this.revoke();
    this.publish([], null, []);
  }

  /** Keep only opaque ordering hints. The native authority owns any path
   * references, and the document store continues to own unsaved text. */
  suspend(cover = false): void {
    this.suspended ??= {
      order: orderedHtmlReferences(this.state).map(item => item.id),
      activeId: this.state.activeId,
      label: this.lease?.label,
    };
    this.revoke();
    const visible = cover || this.suspended.order.length > 0 || this.state.covered;
    this.state = { documents: [], activeId: null, ...(visible && { covered: true }) };
    for (const notify of this.listeners) notify();
  }

  /** A successful unlock may recover references, never bearer URLs. */
  resume(stillCurrent: () => boolean = () => true): Promise<void> {
    if (!this.suspended) return Promise.resolve();
    return this.serialize(async epoch => {
      this.assertCurrent(epoch);
      const selection = this.suspended;
      if (!selection || !stillCurrent()) return;
      if (!this.state.covered) {
        this.publish([], null, []);
        return;
      }
      // Do not expose the new instance to an exit, focus or close handler
      // until this observer has validated the complete reference list.
      const lease = await this.transport.attach();
      this.assertCurrent(epoch);
      if (!stillCurrent()) return;
      if (!lease.instance || !lease.label || (selection.label && lease.label !== selection.label)) {
        stale("preview-window");
      }
      const pending = await this.transport.pending(lease);
      this.assertCurrent(epoch);
      if (!stillCurrent()) return;
      this.checkPending(pending, []);
      if (pending.some(ref => ref.source !== "local" && ref.source !== "workspace")) stale("invalid-reference");
      const current = pending.find(ref => ref.id === selection.activeId) ?? pending[0];
      this.lease = lease;
      this.publish([], current?.id ?? null, pending);
    }, true);
  }

  activate(id: string): boolean {
    if (!orderedHtmlReferences(this.state).some(doc => doc.id === id)) return false;
    if (this.state.activeId !== id) this.publish(this.state.documents, id);
    return true;
  }

  reorder(id: string, anchor: string, after: boolean): void {
    const tabs = [...orderedHtmlReferences(this.state)];
    const from = tabs.findIndex(item => item.id === id);
    if (id === anchor || from < 0 || !tabs.some(item => item.id === anchor)) return;
    const [moving] = tabs.splice(from, 1);
    tabs.splice(tabs.findIndex(item => item.id === anchor) + Number(after), 0, moving);
    const order = tabs.map(item => item.id);
    this.state = { ...this.state, order };
    this.publish(this.state.documents, this.state.activeId);
  }

  private serialize<T>(work: (epoch: number) => Promise<T>, resuming = false): Promise<T> {
    if (this.suspended && !resuming) {
      return Promise.reject(localPreviewFailure({ code: "STALE_OWNER", detailId: "preview-locked" }));
    }
    const epoch = this.epoch;
    const pending = this.tail.then(() => work(epoch)).catch((cause: unknown) => {
      const error = localPreviewFailure(cause);
      if (epoch === this.epoch && error.code === "STALE_OWNER" &&
        (error.detailId === "preview-window" || error.detailId === "preview-locked")) {
        if (error.detailId === "preview-locked" || this.suspended) this.suspend();
        else this.invalidate();
      }
      throw error;
    });
    this.tail = pending.then(() => undefined, () => undefined);
    return pending;
  }

  private assertCurrent(epoch: number): void {
    if (epoch !== this.epoch) stale("old-lease");
  }

  private async attach(epoch: number): Promise<LocalHtmlLease> {
    this.assertCurrent(epoch);
    if (this.lease) return this.lease;
    const lease = await this.transport.attach();
    this.assertCurrent(epoch);
    if (!lease.label || !lease.instance) stale("preview-window");
    this.lease = lease;
    return lease;
  }

  /** Retire an executing iframe before waiting for IPC. Only the native
   * snapshot may supply the replacement capability. Never adopt a different
   * file, a transferred reference or a new document from a policy event. */
  async refreshAccess(revoked = false): Promise<void> {
    if (!this.lease || this.suspended) return;
    const check = ++this.accessCheck;
    const mark = (status?: "checking" | "failed") => {
      if (check !== this.accessCheck || this.state.accessRefresh === status) return;
      const { accessRefresh: _, ...next } = this.state;
      this.state = status ? { ...next, accessRefresh: status } : next;
      for (const notify of this.listeners) notify();
    };
    if (revoked && this.state.documents.some(doc => doc.source === "local")) mark("checking");
    try {
      await this.serialize(async epoch => {
        this.assertCurrent(epoch);
        if (!this.lease || check !== this.accessCheck ||
            !this.state.documents.some(doc => doc.source === "local")) return;
        const incoming = await this.transport.snapshot(this.lease);
        this.assertCurrent(epoch);
        if (check !== this.accessCheck) return;
        let changed = false;
        const next = this.state.documents.map(old => {
          if (old.source !== "local") return old;
          const matches = incoming.filter(doc => doc.id === old.id);
          if (matches.length !== 1) stale("preview-owner");
          const doc = matches[0];
          validateDocument(doc);
          if (!validSuccessor(doc, old)) stale("preview-generation");
          if (doc.generation === old.generation) return old;
          changed = true;
          return doc;
        });
        if (changed) this.publish(next, this.state.activeId);
      });
      mark();
    } catch {
      if (revoked || this.state.accessRefresh) mark("failed");
    }
  }

  /** Explicit resync after native ownership or policy changes. Preserve the
   * order of existing tabs even when a reload advanced their generations. */
  synchronize(): Promise<void> {
    return this.serialize(async epoch => {
      const lease = await this.attach(epoch);
      this.assertCurrent(epoch);
      const documents = await this.transport.snapshot(lease);
      this.assertCurrent(epoch);
      const incoming = new Map<string, LocalHtmlPreview>();
      for (const doc of documents) {
        validateDocument(doc);
        if (incoming.has(doc.id)) stale("duplicate-document");
        incoming.set(doc.id, doc);
      }
      const next: LocalHtmlPreview[] = [];
      for (const old of this.state.documents) {
        const doc = incoming.get(old.id);
        if (!doc) continue;
        if (!validSuccessor(doc, old)) stale("preview-generation");
        next.push(doc);
        incoming.delete(doc.id);
      }
      next.push(...incoming.values());
      const pending = await this.transport.pending(lease);
      this.assertCurrent(epoch);
      this.checkPending(pending, next);
      const active = [...next, ...pending].find(doc => doc.id === this.state.activeId) ?? next[0] ?? pending[0];
      this.publish(next, active?.id ?? null, pending);
    });
  }

  private checkPending(waiting: readonly LocalHtmlReference[], live: readonly LocalHtmlPreview[]): void {
    const seen = new Set(live.map(doc => doc.id));
    for (const doc of waiting) {
      validateReference(doc);
      if (seen.has(doc.id) || Object.keys(doc).some(field =>
        !["id", "generation", "path", "name", "source", "readOnlyReason"].includes(field))) {
        stale("invalid-reference");
      }
      seen.add(doc.id);
    }
  }

  /** Snapshot the exact group before starting a native window. A late
   * request must not transfer a replacement document or a changed order. */
  detach(group: ViewerSnapshot, selection: readonly string[] = group.documents.map(doc => doc.id)): Promise<void> {
    const ids = new Set(selection);
    return this.serialize(async epoch => {
      this.assertCurrent(epoch);
      if (this.state !== group || this.lease?.label !== "main" || !group.activeId ||
        group.pending?.length || !group.documents.length) stale("transfer-source");
      const selected = group.documents.filter(doc => ids.has(doc.id));
      const remaining = group.documents.filter(doc => !ids.has(doc.id));
      if (!selected.length || ids.size !== selection.length || selected.length !== ids.size ||
        remaining.some(doc => selected.some(other => documentPathKey(other.path) === documentPathKey(doc.path)))) {
        stale("transfer-source");
      }
      await this.transport.detach(this.lease, selected, ids.has(group.activeId) ? group.activeId : selected[0].id);
      this.assertCurrent(epoch);
      const index = group.documents.findIndex(doc => doc.id === group.activeId);
      this.publish(remaining, ids.has(group.activeId)
        ? remaining[Math.min(index, remaining.length - 1)]?.id ?? null : group.activeId, []);
    });
  }

  /** The child keeps every version and draft until the main WebView has
   * claimed this exact selection. Never accept a partial window return. */
  returnToMain(group: ViewerSnapshot, selection: readonly string[]): Promise<void> {
    const ids = [...selection];
    return this.serialize(async epoch => {
      this.assertCurrent(epoch);
      const docs = orderedHtmlReferences(group);
      if (group !== this.state || !group.activeId || !this.lease ||
        !/^html-preview-[a-f0-9]{32}$/.test(this.lease.label) || !docs.length ||
        docs.length !== ids.length || docs.some((doc, i) => doc.id !== ids[i]) ||
        !ids.includes(group.activeId)) stale("transfer-source");
      await this.transport.returnToMain(this.lease, docs, group.activeId);
      this.assertCurrent(epoch);
      this.publish([], null, []);
    });
  }

  /** A native notice conveys no document authority. A successful claim
   * appends only pending references, retaining the main window's editors. */
  acceptReturn(notice: string, ready: () => boolean = () => true): Promise<readonly LocalHtmlReference[]> {
    return this.serialize(async epoch => {
      this.assertCurrent(epoch);
      if (!/^[a-f0-9]{32}$/.test(notice)) stale("transfer-notice");
      const lease = await this.attach(epoch);
      this.assertCurrent(epoch);
      if (lease.label !== "main") stale("transfer-target");
      // Another queued operation or the native attach may have opened a
      // review. Decline before committing any change of ownership.
      if (!ready()) {
        await this.transport.declineReturn(lease, notice);
        return [];
      }
      const group = await this.transport.acceptReturn(lease, notice);
      this.assertCurrent(epoch);
      const pending = [...(this.state.pending ?? []), ...group.documents];
      this.checkPending(pending, this.state.documents);
      if (!group.documents.some(doc => doc.id === group.activeId)) stale("transfer-active");
      this.publish(this.state.documents, group.activeId, pending);
      return group.documents;
    });
  }

  receiveDetach(label: string): Promise<void> {
    return this.serialize(async epoch => {
      const lease = await this.attach(epoch);
      this.assertCurrent(epoch);
      if (label !== lease.label || !/^html-preview-[a-f0-9]{32}$/.test(label) ||
        orderedHtmlReferences(this.state).length) stale("transfer-target");
      const group = await this.transport.receiveDetach(lease);
      this.assertCurrent(epoch);
      this.checkPending(group.documents, []);
      if (!group.documents.some(item => item.id === group.activeId)) stale("transfer-active");
      this.publish([], group.activeId, group.documents);
    });
  }

  reopen(version: LocalHtmlVersion): Promise<void> {
    return this.serialize(async epoch => {
      this.assertCurrent(epoch);
      const old = this.state.pending?.find(doc => sameVersion(doc, version));
      if (!old || !this.lease) stale("preview-generation");
      const next = await this.transport.reopen(this.lease, old, crypto.randomUUID());
      this.assertCurrent(epoch);
      validateDocument(next);
      if (!sameFile(old, next) || next.id !== old.id || next.generation <= old.generation) stale("preview-owner");
      this.publish([...this.state.documents, next], this.state.activeId);
    });
  }

  open(request: OpenLocalHtmlRequest): Promise<PreviewOpenOutcome>;
  open(request: OpenLocalHtmlRequest, target: "existing"): Promise<PreviewOpenOutcome | UnownedLocalHtml>;
  async open(request: OpenLocalHtmlRequest, target?: "existing"): Promise<PreviewOpenOutcome | UnownedLocalHtml> {
    const epoch = this.epoch;
    const obsolete = () => {
      if (request.signal?.aborted) return { kind: "cancelled" } as const;
      if (epoch !== this.epoch || request.stillCurrent?.() === false) return { kind: "stale" } as const;
    };
    const initial = obsolete();
    if (initial) return initial;
    if (!request.path.trim()) return localPreviewFailure({ code: "NOT_FOUND", retryable: false });
    if (documentPathKey(request.path) !== request.documentKey) return { kind: "stale" };

    try {
      return await this.serialize<PreviewOpenOutcome | UnownedLocalHtml>(async () => {
        let unused: string | undefined;
        const before = obsolete();
        if (before) return before;
        const lease = await this.attach(epoch);
        const afterAttach = obsolete();
        if (afterAttach) return afterAttach;
        const mail = request.source === "mail-attachment";
        if (mail && (lease.label !== "main" || target)) stale("mail-origin");
        const requestId = request.requestId ?? crypto.randomUUID();
        try {
          const grant = await this.transport.grant(lease, {
            path: request.path, source: request.source, requestId, readOnlyReason: request.readOnlyReason,
          });
          unused = grant.grantId;
          const afterGrant = obsolete();
          if (afterGrant) return afterGrant;
          if (!unused || grant.ownerWindow !== lease.label || grant.source !== request.source ||
            (mail ? grant.readOnlyReason !== "mail-attachment" || documentPathKey(grant.path) !== request.documentKey
              : request.readOnlyReason && grant.readOnlyReason !== request.readOnlyReason)) stale("grant-owner");
          if (target === "existing" && grant.source !== "local") stale("grant-owner");
          if (grant.source === "local" && documentPathKey(grant.path) !== request.documentKey) stale("grant-owner");
          const receipt = target === "existing"
            ? await this.transport.open(lease, unused, requestId, target)
            : await this.transport.open(lease, unused, requestId);
          unused = undefined;
          const afterOpen = obsolete();
          if (receipt.kind === "unowned") {
            if (target !== "existing") stale("preview-owner");
            return afterOpen ?? receipt;
          }
          if (receipt.kind === "elsewhere") {
            // A native ticket, bound to the consumed grant, targets the
            // original window. Never take a destination label from the UI.
            let withdrawn = false;
            const cancel = () => {
              if (withdrawn) return;
              withdrawn = true;
              void this.transport.cancelFocus(lease, grant.grantId, requestId).catch(() => undefined);
            };
            if (afterOpen || !receipt.documentId || !receipt.owner || receipt.owner === lease.label) {
              cancel();
              return afterOpen ?? localPreviewFailure({ code: "STALE_OWNER", detailId: "other-window" });
            }
            this.pendingFocus.add(cancel);
            request.signal?.addEventListener("abort", cancel, { once: true });
            try {
              const ack = await this.transport.focus(lease, grant.grantId, requestId);
              const afterFocus = obsolete();
              if (afterFocus) return afterFocus;
              if (ack.id !== receipt.documentId || !Number.isSafeInteger(ack.generation) || ack.generation < 1) {
                stale("other-window");
              }
              return {
                kind: "reused", ownerId: ack.id, previewRef: `preview:${ack.id}`, disposition: "focused",
                elsewhere: true, path: grant.path, source: grant.source,
              };
            } finally {
              this.pendingFocus.delete(cancel);
              request.signal?.removeEventListener("abort", cancel);
            }
          }
          const doc = receipt.preview;
          let accepted = false;
          try {
            if (afterOpen) return afterOpen;
            if (target === "existing" && receipt.kind !== "reused") stale("preview-owner");
            validateDocument(doc);
            const old = this.state.documents.find(current => current.id === doc.id);
            if (!sameFile(doc, grant) || (old && (receipt.kind !== "reused" || !validSuccessor(doc, old)))) {
              stale("preview-owner");
            }
            const next = old ? this.state.documents.map(item => item === old ? doc : item)
              : [...this.state.documents, doc];
            accepted = true;
            this.publish(next, doc.id);
            return {
              kind: receipt.kind, ownerId: doc.id, previewRef: `preview:${doc.id}`,
              disposition: receipt.kind === "reused" ? "focused" : "opened", path: doc.path, source: doc.source,
            };
          } finally {
            // Never close a reused document, even when cancellation races a
            // successful native response. Only the exact new version is ours.
            if (!accepted && receipt.kind === "opened") await this.transport.close(lease, doc);
          }
        } finally {
          if (unused) await returnUnusedGrant(this.transport, unused);
        }
      });
    } catch (error) {
      return obsolete() ?? localPreviewFailure(error);
    }
  }

  /** Notifications have no authority on their own. Only the receiving native
   * instance may claim the unexpired notice and recover its own preview. */
  acceptFocus(notice: string): Promise<void> {
    return this.serialize(async epoch => {
      this.assertCurrent(epoch);
      if (!this.lease || !/^[a-f0-9]{32}$/.test(notice)) stale("focus-notice");
      const doc = await this.transport.acceptFocus(this.lease, notice);
      this.assertCurrent(epoch);
      validateDocument(doc);
      const current = this.state.documents.find(item => item.id === doc.id);
      if (current && !validSuccessor(doc, current)) stale("preview-generation");
      const waiting = this.state.pending?.find(item => item.id === doc.id);
      if (waiting && (!sameFile(waiting, doc) || waiting.generation >= doc.generation)) stale("preview-generation");
      const next = current
        ? this.state.documents.map(item => item === current ? doc : item)
        : [...this.state.documents, doc];
      this.publish(next, doc.id);
    });
  }

  private current(epoch: number, version: LocalHtmlVersion): [LocalHtmlLease, LocalHtmlPreview] {
    this.assertCurrent(epoch);
    const doc = this.state.documents.find(item => sameVersion(item, version));
    if (!doc || !this.lease) stale("preview-generation");
    return [this.lease, doc];
  }

  reload(version: LocalHtmlVersion): Promise<void> {
    return this.serialize(async epoch => {
      const [lease, old] = this.current(epoch, version);
      const next = await this.transport.reload(lease, old);
      this.assertCurrent(epoch);
      validateDocument(next);
      if (!validSuccessor(next, old) || next.generation === old.generation) stale("preview-generation");
      this.publish(this.state.documents.map(doc => doc === old ? next : doc), this.state.activeId);
    });
  }

  close(version: LocalHtmlVersion): Promise<void> {
    return this.closeMany([version]);
  }

  closeMany(versions: readonly LocalHtmlVersion[]): Promise<void> {
    const selection = versions.map(({ id, generation }) => ({ id, generation }));
    return this.serialize(async epoch => {
      this.assertCurrent(epoch);
      const tabs = orderedHtmlReferences(this.state);
      const ids = new Set(selection.map(item => item.id));
      const selected = tabs.filter(item => selection.some(version => sameVersion(item, version)));
      if (!this.lease || !ids.size || ids.size !== selection.length || selected.length !== ids.size) {
        stale("preview-generation");
      }
      if (selected.length === 1) await this.transport.close(this.lease, selected[0]);
      else await this.transport.closeMany(this.lease, selected);
      this.assertCurrent(epoch);
      this.forget(ids);
    });
  }

  /** A native Mail wakeup may only withdraw existing attachments. It cannot
   * publish bearers, remove unrelated tabs or select a new document. */
  refreshMail(current: () => boolean): Promise<readonly LocalHtmlReference[]> {
    return this.serialize(async epoch => {
      this.assertCurrent(epoch);
      const mail = orderedHtmlReferences(this.state).filter(doc => doc.source === "mail-attachment");
      if (!current() || !mail.length || !this.lease) return [];
      const lease = this.lease;
      const active = await this.transport.snapshot(lease);
      this.assertCurrent(epoch);
      if (!current()) return [];
      const waiting = this.state.pending?.some(doc => doc.source === "mail-attachment")
        ? await this.transport.pending(lease) : [];
      this.assertCurrent(epoch);
      if (!current()) return [];
      const live = new Set([...active, ...waiting].filter(doc => doc.source === "mail-attachment").map(doc => doc.id));
      const retired = mail.filter(doc => !live.has(doc.id));
      if (retired.length) this.forget(new Set(retired.map(doc => doc.id)));
      return retired;
    });
  }

  private forget(ids: ReadonlySet<string>): void {
    const { documents, activeId, pending } = this.state;
    const current = orderedHtmlReferences(this.state);
    const keep = (doc: LocalHtmlReference) => !ids.has(doc.id);
    const refs = current.filter(keep);
    const index = current.findIndex(doc => doc.id === activeId);
    const neighbor = refs[Math.min(index, refs.length - 1)];
    this.publish(documents.filter(keep), activeId && ids.has(activeId) ? neighbor?.id ?? null : activeId, pending?.filter(keep));
  }
}
