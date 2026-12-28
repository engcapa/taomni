import type {
  LocalHtmlGrant, LocalHtmlLease, LocalHtmlPreview, LocalHtmlTransport, LocalHtmlVersion,
} from "../ipc/localHtml";
import { returnUnusedGrant, type LocalHtmlFailure, type OpenLocalHtmlRequest, type PreviewOpenOutcome } from "./localHtml";
import { localPreviewHref, validatePreviewSession } from "./localHtmlBridge";
import { documentPathKey } from "./pathIdentity";

interface ViewerSnapshot {
  readonly documents: readonly LocalHtmlPreview[];
  readonly activeId: string | null;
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

function sameFile(a: LocalHtmlPreview, b: LocalHtmlGrant | LocalHtmlPreview): boolean {
  return documentPathKey(a.path) === documentPathKey(b.path) && a.source === b.source
    && a.name === b.name && (a.readOnlyReason ?? null) === (b.readOnlyReason ?? null);
}

function validSuccessor(doc: LocalHtmlPreview, old: LocalHtmlPreview): boolean {
  if (!sameFile(doc, old) || doc.id !== old.id || doc.generation < old.generation) return false;
  if (doc.generation > old.generation) return doc.token !== old.token;
  return doc.token === old.token && doc.url === old.url && doc.allowScripts === old.allowScripts;
}

function validateDocument(doc: LocalHtmlPreview): void {
  if (!doc.id || !Number.isSafeInteger(doc.generation) || doc.generation < 1 ||
    !doc.path || !doc.name || typeof doc.allowScripts !== "boolean" ||
    !["local", "workspace", "remote-temp", "mail-attachment"].includes(doc.source) ||
    ((doc.source === "remote-temp" || doc.source === "mail-attachment") && !doc.readOnlyReason)) {
    stale("invalid-document");
  }
  validatePreviewSession(doc);
  if (!localPreviewHref(doc.url, doc)) stale("invalid-entry");
}

function sameVersion(doc: LocalHtmlPreview, version: LocalHtmlVersion): boolean {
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
  private tail = Promise.resolve();
  private state: ViewerSnapshot = { documents: [], activeId: null };
  private readonly listeners = new Set<() => void>();

  constructor(private readonly transport: LocalHtmlTransport) {}

  getSnapshot = (): ViewerSnapshot => this.state;

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  private publish(documents: readonly LocalHtmlPreview[], activeId: string | null): void {
    this.state = { documents, activeId };
    for (const notify of this.listeners) notify();
  }

  /** The native profile lock, replacement or teardown has revoked the lease. */
  invalidate(): void {
    this.epoch++;
    this.lease = undefined;
    this.tail = Promise.resolve();
    this.publish([], null);
  }

  activate(id: string): boolean {
    if (!this.state.documents.some(doc => doc.id === id)) return false;
    if (this.state.activeId !== id) this.publish(this.state.documents, id);
    return true;
  }

  private serialize<T>(work: (epoch: number) => Promise<T>): Promise<T> {
    const epoch = this.epoch;
    const pending = this.tail.then(() => work(epoch)).catch((cause: unknown) => {
      const error = localPreviewFailure(cause);
      if (epoch === this.epoch && error.code === "STALE_OWNER" &&
        (error.detailId === "preview-window" || error.detailId === "preview-locked")) {
        this.invalidate();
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
      const active = next.find(doc => doc.id === this.state.activeId) ?? next[0];
      this.publish(next, active?.id ?? null);
    });
  }

  async open(request: OpenLocalHtmlRequest): Promise<PreviewOpenOutcome> {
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
      return await this.serialize<PreviewOpenOutcome>(async () => {
        let unused: string | undefined;
        const before = obsolete();
        if (before) return before;
        const lease = await this.attach(epoch);
        const afterAttach = obsolete();
        if (afterAttach) return afterAttach;
        const requestId = request.requestId ?? crypto.randomUUID();
        try {
          const grant = await this.transport.grant(lease, {
            path: request.path, source: request.source, requestId, readOnlyReason: request.readOnlyReason,
          });
          unused = grant.grantId;
          const afterGrant = obsolete();
          if (afterGrant) return afterGrant;
          if (!unused || grant.ownerWindow !== lease.label || grant.source !== request.source ||
            (request.readOnlyReason && grant.readOnlyReason !== request.readOnlyReason)) stale("grant-owner");
          const receipt = await this.transport.open(lease, unused, requestId);
          unused = undefined;
          const afterOpen = obsolete();
          if (receipt.kind === "elsewhere") {
            // The other WebView alone holds the bearer. Until a native focus
            // handoff succeeds this is not a successful open in this window.
            return afterOpen ?? localPreviewFailure({ code: "STALE_OWNER", detailId: "other-window" });
          }
          const doc = receipt.preview;
          let accepted = false;
          try {
            if (afterOpen) return afterOpen;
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
    return this.serialize(async epoch => {
      const [lease, old] = this.current(epoch, version);
      await this.transport.close(lease, old);
      this.assertCurrent(epoch);
      const { documents, activeId } = this.state;
      const remaining = documents.filter(doc => doc !== old);
      const neighbor = remaining[Math.min(documents.indexOf(old), remaining.length - 1)];
      this.publish(remaining, activeId === old.id ? neighbor?.id ?? null : activeId);
    });
  }
}
