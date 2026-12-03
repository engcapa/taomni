import { pdfTextSelection } from "./pdfTextMarkup.js";

const { React } = globalThis.__taomniHost;
const { useEffect, useRef, useState } = React;

export function usePdfTextSelection(viewport, ribbon, enabled) {
  const saved = useRef(null);
  const [selected, setSelected] = useState(false);

  function readSaved() {
    const current = saved.current;
    if (!current || current.range.collapsed || current.page.dataset.ready !== "true"
      || !viewport.current?.contains(current.layer)
      || !current.layer.contains(current.range.startContainer)
      || !current.layer.contains(current.range.endContainer)) return null;
    return current;
  }

  function clear() {
    saved.current = null;
    setSelected(false);
  }

  function discard() {
    pdfTextSelection(viewport.current)?.selection.removeAllRanges();
    clear();
  }

  useEffect(() => {
    const container = viewport.current;
    if (!enabled || !container) {
      clear();
      return;
    }
    const owner = container.ownerDocument;
    const view = owner.defaultView;
    let frame = 0;

    function inRibbon(target) {
      if (ribbon.current?.contains(target)) return true;
      if (target?.closest?.('[data-testid="taoffice-pdf-context-menu"]')) return true;
      const menu = target?.closest?.('[role="menu"][id]');
      const triggers = ribbon.current?.querySelectorAll('[aria-haspopup="menu"][aria-expanded="true"][aria-controls]');
      return Boolean(menu && triggers && Array.from(triggers).some((trigger) => trigger.getAttribute("aria-controls") === menu.id));
    }

    function syncSelection() {
      view.cancelAnimationFrame(frame);
      const current = pdfTextSelection(container);
      if (current) {
        const { range, layer, page } = current;
        saved.current = { range: range.cloneRange(), layer, page };
        setSelected(true);
        return;
      }
      // GTK can collapse the native range as focus moves to a ribbon button.
      frame = view.requestAnimationFrame(() => {
        if (!inRibbon(owner.activeElement) || !readSaved()) clear();
      });
    }

    function onFocus(event) {
      if (!container.contains(event.target) && !inRibbon(event.target)) clear();
    }

    function onPointerDown(event) {
      if (event.button === 2) return;
      if (!inRibbon(event.target)) clear();
    }

    owner.addEventListener("selectionchange", syncSelection);
    owner.addEventListener("focusin", onFocus);
    owner.addEventListener("pointerdown", onPointerDown, true);
    syncSelection();
    return () => {
      owner.removeEventListener("selectionchange", syncSelection);
      owner.removeEventListener("focusin", onFocus);
      owner.removeEventListener("pointerdown", onPointerDown, true);
      view.cancelAnimationFrame(frame);
      saved.current = null;
    };
  }, [enabled, viewport, ribbon]);

  return { selected: enabled && selected, read: () => enabled && (pdfTextSelection(viewport.current) ?? readSaved()), discard };
}
