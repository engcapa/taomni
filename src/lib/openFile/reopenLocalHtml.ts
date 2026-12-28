import { returnUnusedGrant, waitForPreviewPolicy, type LocalHtmlOpenProvider, type PreviewOpenOutcome } from "./localHtml";

interface RestoreRequest {
  ownerId: string;
  path: string;
  source: string;
  readOnlyReason?: string;
  stillCurrent?: () => boolean;
  signal?: AbortSignal;
}

interface RestoreProvider extends Pick<LocalHtmlOpenProvider,
  "preparePolicy" | "nextRequestId" | "grant" | "revoke" | "reference" | "failure"
> {
  reopen(ownerId: string, grantId: string): Promise<boolean>;
}

/** Only an explicit action may re-grant a restored document. Never route a
 * stale receipt into the general open path or select another preview owner.
 */
export async function reopenLocalHtmlWithProvider(
  provider: RestoreProvider,
  request: RestoreRequest,
): Promise<PreviewOpenOutcome> {
  const { ownerId, path, source, readOnlyReason } = request;
  if (!ownerId || !path.trim()) {
    return { kind: "failed", code: "NOT_FOUND", detail: "The local document is no longer available.", retryable: false };
  }
  const obsolete = (): { kind: "stale" } | { kind: "cancelled" } | undefined => {
    if (request.signal?.aborted) return { kind: "cancelled" };
    if (request.stillCurrent?.() === false) return { kind: "stale" };
  };
  const initial = obsolete();
  if (initial) return initial;
  if (source !== "local" && source !== "workspace" && source !== "mail-attachment" && source !== "remote-temp") {
    return { kind: "failed", code: "POLICY_DENIED", detail: "Unknown local document source.", retryable: false };
  }

  let unused: string | undefined;
  try {
    const migration = provider.preparePolicy().catch(() => undefined);
    const grant = await provider.grant({
      path, source,
      ...(source === "mail-attachment" ? { requestId: provider.nextRequestId() } : {}),
      ...(readOnlyReason ? { readOnlyReason } : {}),
    });
    unused = grant?.grantId;
    const afterGrant = obsolete();
    if (afterGrant) return afterGrant;
    if (!grant?.grantId) {
      return { kind: "failed", code: "UNAVAILABLE", detail: "The local file could not be granted.", retryable: true };
    }
    await waitForPreviewPolicy(migration, request.signal);
    const afterPolicy = obsolete();
    if (afterPolicy) return afterPolicy;
    const accepted = await provider.reopen(ownerId, grant.grantId);
    if (accepted) unused = undefined;
    const afterOpen = obsolete();
    if (afterOpen) return afterOpen;
    if (!accepted) {
      return { kind: "failed", code: "STALE_OWNER", detail: "The document changed while reopening. Try again.", retryable: true };
    }
    return {
      kind: "reused", ownerId, previewRef: provider.reference(ownerId),
      disposition: "focused", path: grant.path || path, source,
    };
  } catch (error) {
    return obsolete() ?? provider.failure(error);
  } finally {
    if (unused) await returnUnusedGrant(provider, unused);
  }
}
