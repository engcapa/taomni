import { pagePort } from "./channel";
import type { Api, Panel, Preview } from "./control";
import type { PagePort } from "./PageSurface";
import type { Tab } from "./TabStrip";

function failureStage(error: unknown): Tab["error"] {
  if (!(error instanceof Error)) return true;
  switch (error.name) {
    case "BrowserAdmissionError": return "admission";
    case "BrowserPairingError": return "pairing";
    case "BrowserStartupError": return "startup";
    default: return true;
  }
}

interface Navigation {
  api: Api;
  state: Panel["state"];
  identity: Panel["identity"];
  current: Tab;
  value: string;
  ready: boolean;
  workspace: string;
  signal: AbortSignal;
  confirm: (review: NonNullable<Preview["review"]>, signal: AbortSignal) => Promise<boolean>;
  focus: () => void;
  patch: (change: Partial<Tab>) => void;
  attached: (port: PagePort) => void;
}

/** All typed URLs, external handoffs and page-created tabs use the same
 * review and stream admission. Callbacks are bound to the original tab. */
export async function navigateTab(options: Navigation) {
  const { api, state, identity, current, ready, workspace, signal, value, confirm, focus, patch, attached } = options;
  const policy = state.networkStatus;
  patch({ draft: value, submitted: true, editing: false, error: false, preview: undefined });
  try {
    const result = await api.invoke<Preview>("browser/resolve", {
      input: value, hostInstance: state.hostInstance, revision: state.revision,
      ...(current.ephemeral && current.port && policy && { activeSurface: current.port.owner.surfaceId }),
      ...(current.ephemeral ? { ephemeral: true } : { identityId: identity.id }),
    }, { signal: signal });
    if (signal.aborted) return;
    if (result.identityId !== (current.ephemeral ? "private" : identity.id)) throw Error("stale");
    if (result.review && !await confirm(result.review, signal)) {
      if (!signal.aborted) {
        patch({ draft: value, editing: current.editing, preview: current.preview });
        focus();
      }
      return;
    }
    if (signal.aborted) return;
    const routeRevision = result.routeRevision ?? state.revision;
    if (result.effective === "blocked") {
      patch({ preview: result, draft: result.address });
      return;
    }
    if (!ready || !api.openPage || !["direct", "proxy"].includes(result.effective)) throw Error("blocked");
    if (current.port) {
      if (result.review || current.port.owner.routeRevision !== routeRevision) throw Error("stale");
      await current.port.navigate(result.address, routeRevision, signal);
      if (!signal.aborted) patch({ preview: result, draft: result.address });
      return;
    }
    const stream = await api.openPage({
      tabId: workspace + "/" + current.id, hostInstance: state.hostInstance, revision: state.revision,
      identityId: result.identityId, address: result.address, ephemeral: !!current.ephemeral,
      ...(result.routeRevision !== undefined && { routeRevision }),
      ...(result.review && { reviewId: result.review.id }),
    }, signal);
    const port = pagePort(stream);
    if (signal.aborted || port.owner.hostInstance !== state.hostInstance
      || port.owner.identityId !== result.identityId || !port.owner.surfaceId || !port.owner.windowInstance
      || !port.owner.generation || port.owner.routeRevision !== routeRevision) {
      await port.close(true);
      throw Error("stale");
    }
    attached(port);
    patch({ preview: result, draft: result.address, port });
  } catch (error) {
    if (!signal.aborted && error instanceof DOMException && error.name === "AbortError") {
      focus();
    } else if (!signal.aborted) patch({ error: failureStage(error) });
  }
}
