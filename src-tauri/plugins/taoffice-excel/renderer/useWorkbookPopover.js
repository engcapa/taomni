const { React } = globalThis.__taomniHost;

export function useWorkbookPopover(request, onClose) {
  const panel = React.useRef(null);
  const owner = request.opener.ownerDocument;
  const view = owner.defaultView;
  const close = React.useRef(onClose);
  React.useLayoutEffect(() => { close.current = onClose; }, [onClose]);
  React.useLayoutEffect(() => {
    const element = panel.current;
    const opener = request.opener;
    const place = () => {
      const anchor = opener.getBoundingClientRect();
      const gap = 4;
      const edge = 8;
      element.style.minWidth = Math.min(anchor.width, view.innerWidth - 2 * edge) + "px";
      const { width, height } = element.getBoundingClientRect();
      const below = anchor.bottom + gap;
      const above = anchor.top - gap - height;
      element.style.left = Math.max(edge, Math.min(anchor.left, view.innerWidth - edge - width)) + "px";
      element.style.top = (below + height <= view.innerHeight - edge
        ? below : Math.max(edge, Math.min(above, view.innerHeight - edge - height))) + "px";
    };
    const pointer = (event) => {
      if (!element.contains(event.target) && !opener.contains(event.target)) close.current(false);
    };
    const observer = new ResizeObserver(place);
    observer.observe(element);
    observer.observe(opener);
    view.addEventListener("resize", place);
    owner.addEventListener("scroll", place, true);
    owner.addEventListener("pointerdown", pointer, true);
    element.focus({ preventScroll: true });
    place();
    return () => {
      observer.disconnect();
      view.removeEventListener("resize", place);
      owner.removeEventListener("scroll", place, true);
      owner.removeEventListener("pointerdown", pointer, true);
    };
  }, [owner, request, view]);
  return { panel, owner, close };
}
