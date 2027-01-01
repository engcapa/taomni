/** Core local HTML opening transaction. The current preview provider is
 * supplied as a port: no online browser store, IPC, history, or focus state
 * belongs in this module. Only a successful, still-current receipt permits
 * the caller's layout/recent-file bookkeeping.
 */
export type LocalHtmlOpenSource = "local" | "remote-temp" | "mail-attachment" | "workspace";

export interface OpenLocalHtmlRequest {
  /** Canonical document identity (`documentPathKey`). */
  documentKey: string;
  /** Absolute path as given by the caller; Core re-validates the real path. */
  path: string;
  originalPath?: string;
  source: LocalHtmlOpenSource;
  readOnlyReason?: string;
  requestId?: string;
  workspaceId?: string;
  /** Re-checked around the grant and request-open steps. */
  stillCurrent?: () => boolean;
  /** Explicit cancellation (e.g. a workspace request that was superseded). */
  signal?: AbortSignal;
}
export type LocalHtmlDisposition = "opened" | "focused" | "queued";

export interface PreviewOpenSuccess {
  kind: "opened" | "reused";
  ownerId: string;
  previewRef: string;
  disposition?: LocalHtmlDisposition;
  /** Acknowledged by another owner. Do not activate this window's surface. */
  elsewhere?: true;
  path: string;
  source: LocalHtmlOpenSource;
}

export type LocalHtmlFailure = { kind: "failed"; code: string; detail: string; retryable: boolean; detailId?: string };
export type PreviewOpenOutcome = PreviewOpenSuccess | { kind: "stale" } | { kind: "cancelled" } | LocalHtmlFailure;

export interface LocalHtmlOpenProvider {
  preparePolicy(): Promise<unknown>;
  nextRequestId(): string;
  grant(request: { path: string; source: LocalHtmlOpenSource; requestId?: string; readOnlyReason?: string }):
    Promise<{ grantId: string; path?: string }>;
  revoke(grantId: string): Promise<void>;
  existingOwner(path: string, source: LocalHtmlOpenSource): string | undefined;
  open(grantId: string, requestId?: string): Promise<{ ownerId?: string; operationId: string; disposition: LocalHtmlDisposition }>;
  waitForOwner(path: string, source: LocalHtmlOpenSource, disposition: LocalHtmlDisposition, current: () => boolean): Promise<string | undefined>;
  reference(ownerOrOperationId: string): string;
  failure(error: unknown): LocalHtmlFailure | { kind: "cancelled" };
}

/** An unresolved policy read must not retain a cancelled grant. The shared
 * read can finish independently, including for a later document request.
 */
export function waitForPreviewPolicy(policy: Promise<unknown>, signal?: AbortSignal): Promise<unknown> {
  if (!signal) return policy;
  if (signal.aborted) return Promise.resolve();
  let abort!: () => void;
  const cancelled = new Promise<void>((resolve) => { abort = resolve; });
  signal.addEventListener("abort", abort, { once: true });
  return Promise.race([policy, cancelled]).finally(() => signal.removeEventListener("abort", abort));
}

export async function returnUnusedGrant(provider: Pick<LocalHtmlOpenProvider, "revoke">, id: string): Promise<void> {
  try {
    await provider.revoke(id);
  } catch {
    // Window teardown and native expiry also revoke outstanding grants.
    // Cleanup must not replace the original cancellation or failure.
  }
}

export async function openLocalHtmlWithProvider(
  provider: LocalHtmlOpenProvider,
  request: OpenLocalHtmlRequest,
): Promise<PreviewOpenOutcome> {
  const path = request.path?.trim();
  if (!path) return { kind: "failed", code: "NOT_FOUND", detail: "File path is empty", retryable: false };
  const obsolete = (): "cancelled" | "stale" | null => {
    if (request.signal?.aborted) return "cancelled";
    if (request.stillCurrent?.() === false) return "stale";
    return null;
  };
  const initial = obsolete();
  if (initial) return { kind: initial };

  // A grant may overlap policy migration, but must not be consumed before it
  // settles. Failure to read/migrate legacy preferences retains old safe policy.
  const migration = provider.preparePolicy().catch(() => undefined);
  const requestId = request.requestId ?? (request.source === "mail-attachment" ? provider.nextRequestId() : undefined);
  let unused: string | undefined;
  try {
    const grant = await provider.grant({
      path, source: request.source,
      ...(request.readOnlyReason ? { readOnlyReason: request.readOnlyReason } : {}),
      ...(requestId ? { requestId } : {}),
    });
    unused = grant?.grantId;
    const afterGrant = obsolete();
    if (afterGrant) return { kind: afterGrant };
    if (!grant?.grantId) {
      return { kind: "failed", code: "UNAVAILABLE", detail: "The local file could not be granted.", retryable: true };
    }
    const grantPath = grant.path || path;
    await waitForPreviewPolicy(migration, request.signal);
    const afterPolicy = obsolete();
    if (afterPolicy) return { kind: afterPolicy };
    const reusedBefore = Boolean(provider.existingOwner(grantPath, request.source));
    const result = await provider.open(grant.grantId, requestId);
    // Queued and detached opens now belong to the receiving window.
    unused = undefined;
    const afterOpen = obsolete();
    if (afterOpen) return { kind: afterOpen };
    const ownerId = result.ownerId || await provider.waitForOwner(
      grantPath, request.source, result.disposition, () => obsolete() === null,
    );
    const afterWait = obsolete();
    if (afterWait) return { kind: afterWait };
    return {
      kind: reusedBefore ? "reused" : "opened",
      ownerId: ownerId || "",
      previewRef: provider.reference(ownerId || result.operationId),
      disposition: result.disposition,
      path: grantPath,
      source: request.source,
    };
  } catch (error) {
    const reason = obsolete();
    return reason ? { kind: reason } : provider.failure(error);
  } finally {
    if (unused) await returnUnusedGrant(provider, unused);
  }
}
