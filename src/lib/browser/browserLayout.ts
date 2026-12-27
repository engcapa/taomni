/**
 * Browser native-view layout reporting and window-level occlusion (design
 * §4.1, contract §2). The trusted surface reports its measured rectangle; this
 * module combines it with occlusion counts, window visibility and lease state
 * and sends distinct-sequence `layout` actions. Any overlay (browser menu,
 * dialog, tooltip, shell modal, OS-level layer) hides the native view
 * immediately and restores the latest rectangle once the last layer closes.
 */
import { browserApply, nextBrowserRequestId, type BrowserApplyResult, type BrowserRect } from "../ipc/browser";
import { useBrowserStore } from "../../stores/browserStore";

let layoutSeq = 0;

export interface BrowserSurfaceFrame {
  rect: BrowserRect;
  surfaceVisible: boolean;
}
type MeasureSurface = () => BrowserSurfaceFrame | null;
type LayoutRequest = BrowserSurfaceFrame & { measure?: MeasureSurface };
let layoutRequest: LayoutRequest | null = null;
let lastSentLayout: { leaseId: string; epoch: number; rect: BrowserRect; visible: boolean } | null = null;

let occlusionObserverCleanup: (() => void) | null = null;

function sameRect(a: BrowserRect, b: BrowserRect): boolean {
  return a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;
}

function effectiveLayoutVisible(surfaceVisible: boolean): boolean {
  const state = useBrowserStore.getState();
  return state.status === "ready"
    && surfaceVisible
    && state.occlusionCount === 0
    && state.shellOcclusionCount === 0
    && !state.windowHidden;
}

function rectOrZero(rect: BrowserRect | null | undefined): BrowserRect {
  return rect ?? { x: 0, y: 0, width: 0, height: 0 };
}

function acceptedLayout(reply: BrowserApplyResult): boolean {
  if (!reply.accepted) return false;
  if (reply.result === undefined) return true; // accepted-only preview/older renderer
  return !!reply.result && typeof reply.result === "object" && "applied" in reply.result && reply.result.applied === true;
}

/** Send the latest layout when visibility, rect, occlusion or lease changed. */
export function flushBrowserLayout(force = false): void {
  deliverBrowserLayout(force, true);
}

function deliverBrowserLayout(force: boolean, mayRemeasure: boolean): void {
  const state = useBrowserStore.getState();
  if (!layoutRequest) return;
  if (state.status !== "ready" || !state.leaseId || !state.epoch) {
    lastSentLayout = null;
    return;
  }
  const visible = effectiveLayoutVisible(layoutRequest.surfaceVisible);
  const rect = layoutRequest.rect;
  if (
    !force
    && lastSentLayout
    && lastSentLayout.leaseId === state.leaseId
    && lastSentLayout.epoch === state.epoch
    && lastSentLayout.visible === visible
    && sameRect(lastSentLayout.rect, rect)
  ) {
    return;
  }
  layoutSeq += 1;
  const attempt = { leaseId: state.leaseId, epoch: state.epoch, rect, visible };
  const seq = layoutSeq;
  const measure = layoutRequest.measure;
  const activeId = state.snapshot?.group.activeTabId;
  const originalNav = state.snapshot?.group.tabs.find((tab) => tab.id === activeId)?.navId;
  lastSentLayout = attempt;
  const notApplied = () => {
    if (lastSentLayout !== attempt) return;
    lastSentLayout = null;
    if (!mayRemeasure || !measure || layoutRequest?.measure !== measure) return;
    const stillOwned = () => {
      const now = useBrowserStore.getState();
      return !lastSentLayout && layoutSeq === seq && now.status === "ready" && now.leaseId === attempt.leaseId
        && now.epoch === state.epoch && now.mountId === state.mountId && now.groupId === state.groupId
        && now.windowLabel === state.windowLabel && now.identityBinding === state.identityBinding
        && !now.identitySwitch && now.snapshot?.group.activeTabId === activeId
        && now.snapshot?.group.tabs.find((tab) => tab.id === activeId)?.navId === originalNav
        && !!layoutRequest && layoutRequest.measure === measure && effectiveLayoutVisible(layoutRequest.surfaceVisible) === visible;
    };
    requestAnimationFrame(() => {
      if (!stillOwned()) return;
      const measured = measure();
      if (!measured || !stillOwned()) return;
      layoutRequest = { ...measured, measure };
      deliverBrowserLayout(false, false);
    });
  };
  void browserApply({
    leaseId: state.leaseId,
    epoch: state.epoch,
    requestId: nextBrowserRequestId("layout"),
    baseRevision: state.revision,
    action: { type: "layout", rect, visible, layoutSeq },
  }).then((reply) => { if (!acceptedLayout(reply)) notApplied(); }, notApplied);
}

/**
 * Report the measured native-view rectangle from the surface. Visibility is
 * combined here with occlusion, window visibility and lease state so any
 * overlay immediately hides the native view.
 */
export function reportBrowserLayout(rect: BrowserRect | null, surfaceVisible: boolean, measure?: MeasureSurface): void {
  layoutRequest = { rect: rectOrZero(rect), surfaceVisible, measure };
  flushBrowserLayout();
}

export function resetBrowserLayoutReport(): void {
  layoutRequest = null;
  lastSentLayout = null;
}

/** Increment the window-level occlusion count; returns a one-shot release. */
export function browserOcclude(): () => void {
  let released = false;
  useBrowserStore.setState((state) => ({ occlusionCount: state.occlusionCount + 1 }));
  flushBrowserLayout();
  return () => {
    if (released) return;
    released = true;
    browserReleaseOcclusion();
  };
}

export function browserReleaseOcclusion(): void {
  useBrowserStore.setState((state) => ({ occlusionCount: Math.max(0, state.occlusionCount - 1) }));
  flushBrowserLayout();
}

/** Shell-owned overlays (native dialogs, Vault gate) may register a count. */
export function setBrowserShellOcclusion(count: number): void {
  useBrowserStore.setState({ shellOcclusionCount: Math.max(0, Math.floor(count)) });
  flushBrowserLayout();
}

export function setBrowserWindowHidden(hidden: boolean): void {
  if (useBrowserStore.getState().windowHidden === hidden) return;
  useBrowserStore.setState({ windowHidden: hidden });
  flushBrowserLayout();
}

const OVERLAY_SELECTORS = [
  "[data-taomni-context-menu]",
  '[role="menu"]',
  '[role="dialog"]',
  '[role="alertdialog"]',
  '[aria-modal="true"]',
  "dialog[open]",
  "#taomni-control-tooltip",
  ".taomni-control-tooltip",
  '[data-testid="context-menu"]',
  '[data-testid="confirm-dialog"]',
  '[data-testid="choice-dialog"]',
  '[data-testid="alert-dialog"]',
  '[data-testid="text-input-dialog"]',
  ".taomni-modal",
].join(",");

/** Count visible overlay roots currently attached to the document. */
export function countDomOverlays(root: ParentNode = document): number {
  let count = 0;
  for (const node of Array.from(root.querySelectorAll(OVERLAY_SELECTORS))) {
    if (!(node instanceof HTMLElement)) continue;
    if (node.closest("[data-browser-ignore-occlusion]")) continue;
    count += 1;
  }
  return count;
}

/**
 * Observe shell-owned DOM overlays (context menus, dialogs, tooltips, app
 * dialogs) and register them as occlusions so native page views never cover
 * them. Idempotent; returns an uninstall function.
 */
export function installBrowserOcclusionObserver(doc: Document = document): () => void {
  if (typeof MutationObserver === "undefined" || !doc.body) return () => undefined;
  let lastCount = countDomOverlays(doc);
  if (lastCount > 0) setBrowserShellOcclusion(lastCount);
  const rescan = () => {
    const next = countDomOverlays(doc);
    if (next === lastCount) return;
    lastCount = next;
    setBrowserShellOcclusion(next);
  };
  const observer = new MutationObserver(rescan);
  observer.observe(doc.body, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ["open", "role", "aria-modal", "data-taomni-context-menu", "class"],
  });
  return () => {
    observer.disconnect();
    lastCount = 0;
    setBrowserShellOcclusion(0);
  };
}

export function installBrowserWindowOcclusionObserver(doc: Document = document): () => void {
  if (occlusionObserverCleanup) return occlusionObserverCleanup;
  const stopObserver = installBrowserOcclusionObserver(doc);
  const onVisibility = () => setBrowserWindowHidden(doc.visibilityState === "hidden");
  doc.addEventListener("visibilitychange", onVisibility);
  setBrowserWindowHidden(doc.visibilityState === "hidden");
  occlusionObserverCleanup = () => {
    doc.removeEventListener("visibilitychange", onVisibility);
    stopObserver();
    setBrowserWindowHidden(false);
    occlusionObserverCleanup = null;
  };
  return occlusionObserverCleanup;
}

/** Disconnect observers and forget layout state (tests / full reset). */
export function resetBrowserLayoutStateForTests(): void {
  occlusionObserverCleanup?.();
  occlusionObserverCleanup = null;
  layoutRequest = null;
  lastSentLayout = null;
  layoutSeq = 0;
}
