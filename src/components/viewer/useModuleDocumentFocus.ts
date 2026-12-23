import { useEffect, type RefObject } from "react";
import { hasBlockingFocusOverlay, isNonSupersedingActivationFocusTarget } from "../../lib/editorFocusPolicy";

const READY_CRAFT_FRAME = [
  '[data-testid="taoffice-craft"][data-phase="ready"] iframe',
  '[data-testid="taoffice-craft"][data-phase="dirty"] iframe',
  '[data-testid="taoffice-craft"][data-phase="saved"] iframe',
].join(", ");

const READY_DRAWIO_FRAME = '[data-testid="taoffice-drawio-editor"][data-ready="true"] iframe';

function isVisibleFocusTarget(el: HTMLElement | null): el is HTMLElement {
  return Boolean(el && el.isConnected && !el.closest("[hidden], [inert]"));
}

function findReadyEditorTarget(
  root: HTMLElement | null,
  pdfSurface: HTMLElement | null | undefined,
  slug: string,
): HTMLElement | null {
  if (!root) return null;
  if (slug === "taoffice-pdf" && pdfSurface) {
    if (root.querySelector('[data-testid="taoffice-pdf-password-open"], [data-testid="taoffice-pdf-notice"], .pdf-workspace-document > span[role="status"]')) {
      return null;
    }
    const frame = pdfSurface.querySelector<HTMLIFrameElement>("section:not([inert]) iframe");
    return isVisibleFocusTarget(frame) ? frame : null;
  }
  const frame = root.querySelector<HTMLIFrameElement>(READY_CRAFT_FRAME)
    ?? root.querySelector<HTMLIFrameElement>(READY_DRAWIO_FRAME);
  return isVisibleFocusTarget(frame) ? frame : null;
}

export function useModuleDocumentFocus({
  active,
  blocked,
  rootRef,
  pdfSurface,
  slug,
  readyKey,
}: {
  active: boolean;
  blocked: boolean;
  rootRef: RefObject<HTMLElement | null>;
  pdfSurface?: HTMLElement | null;
  slug: string;
  readyKey: string;
}) {
  useEffect(() => {
    if (!active || blocked) return;
    const root = rootRef.current;
    if (!root) return;
    const doc = root.ownerDocument;
    const view = doc.defaultView;
    let superseded = false;
    let settled = false;
    let frameId = 0;
    let observer: MutationObserver | null = null;

    const isOwnedTarget = (target: EventTarget | null) =>
      target instanceof Node && (root.contains(target) || Boolean(pdfSurface?.contains(target)));

    const onFocusIn = (event: FocusEvent) => {
      if (isOwnedTarget(event.target) || isNonSupersedingActivationFocusTarget(event.target)) return;
      superseded = true;
      observer?.disconnect();
      observer = null;
    };

    const focusReady = (target: HTMLElement) => {
      if (settled) return;
      settled = true;
      observer?.disconnect();
      observer = null;
      const apply = () => {
        doc.removeEventListener("focusin", onFocusIn, true);
        if (superseded || hasBlockingFocusOverlay(doc) || !isVisibleFocusTarget(target)) return;
        if (doc.activeElement !== target) target.focus({ preventScroll: true });
      };
      if (view?.requestAnimationFrame) frameId = view.requestAnimationFrame(apply);
      else apply();
    };

    doc.addEventListener("focusin", onFocusIn, true);
    const immediate = findReadyEditorTarget(root, pdfSurface, slug);
    if (immediate) {
      focusReady(immediate);
    } else if (typeof MutationObserver !== "undefined") {
      observer = new MutationObserver(() => {
        if (superseded || settled) return;
        const candidate = findReadyEditorTarget(root, pdfSurface, slug);
        if (candidate) focusReady(candidate);
      });
      observer.observe(root, {
        subtree: true,
        childList: true,
        attributes: true,
        attributeFilter: ["data-phase", "data-ready", "inert"],
      });
      if (slug === "taoffice-pdf" && pdfSurface) {
        observer.observe(pdfSurface, {
          subtree: true,
          childList: true,
          attributes: true,
          attributeFilter: ["inert"],
        });
      }
    }

    return () => {
      settled = true;
      doc.removeEventListener("focusin", onFocusIn, true);
      observer?.disconnect();
      if (frameId && view?.cancelAnimationFrame) view.cancelAnimationFrame(frameId);
    };
  }, [active, blocked, rootRef, pdfSurface, slug, readyKey]);
}
