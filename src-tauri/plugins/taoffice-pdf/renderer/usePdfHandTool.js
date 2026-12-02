const { React } = globalThis.__taomniHost;
const { useLayoutEffect, useRef, useState } = React;

export function usePdfHandTool(enabled) {
  const drag = useRef(null);
  const [dragging, setDragging] = useState(false);

  useLayoutEffect(() => {
    if (!enabled) setDragging(false);
    return () => {
      const current = drag.current;
      drag.current = null;
      if (current?.target.hasPointerCapture(current.id)) current.target.releasePointerCapture(current.id);
    };
  }, [enabled]);

  function onPointerDown(event) {
    if (!enabled || drag.current || event.button !== 0 || event.pointerType === "touch"
      || !event.target.closest(".taoffice-pdf-pages")) return;
    const target = event.currentTarget;
    target.focus({ preventScroll: true });
    target.setPointerCapture(event.pointerId);
    drag.current = {
      target, id: event.pointerId, x: event.clientX, y: event.clientY,
      left: target.scrollLeft, top: target.scrollTop,
    };
    event.preventDefault();
    setDragging(true);
  }

  function onPointerMove(event) {
    const current = drag.current;
    if (!current || current.id !== event.pointerId) return;
    current.target.scrollLeft = current.left + current.x - event.clientX;
    current.target.scrollTop = current.top + current.y - event.clientY;
  }

  function stopDrag(event) {
    if (drag.current?.id !== event.pointerId) return;
    drag.current = null;
    setDragging(false);
  }

  return {
    "data-panning": dragging ? "true" : undefined,
    onPointerDown, onPointerMove, onPointerUp: stopDrag,
    onPointerCancel: stopDrag, onLostPointerCapture: stopDrag,
  };
}
