const { React } = globalThis.__taomniHost;

const vectors = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
const clamp = (value, floor, ceiling) => Math.min(Math.max(Math.round(value), floor), ceiling);

export function offsetFrame(frame, dx, dy, resize, { widthEmu, heightEmu }, proportional = false) {
  if (resize) {
    if (proportional) {
      const horizontal = dx / frame.width;
      const vertical = dy / frame.height;
      const delta = Math.abs(horizontal) >= Math.abs(vertical) ? horizontal : vertical;
      const lower = Math.min(1, Math.max(widthEmu / 100 / frame.width, heightEmu / 100 / frame.height));
      const upper = Math.min((widthEmu - frame.x) / frame.width, (heightEmu - frame.y) / frame.height);
      const scale = Math.min(Math.max(1 + delta, lower), upper);
      return { ...frame, width: Math.max(1, Math.round(frame.width * scale)), height: Math.max(1, Math.round(frame.height * scale)) };
    }
    return { ...frame, width: clamp(frame.width + dx, Math.min(frame.width, widthEmu / 100), widthEmu - frame.x),
      height: clamp(frame.height + dy, Math.min(frame.height, heightEmu / 100), heightEmu - frame.y) };
  }
  return { ...frame, x: clamp(frame.x + dx, 0, widthEmu - frame.width),
    y: clamp(frame.y + dy, 0, heightEmu - frame.height) };
}

export function useCanvasTransform({ dimensions, extent, commit, revision, active, busy }) {
  const gesture = React.useRef(null);
  const dragged = React.useRef(null);
  const [preview, setPreview] = React.useState(null);

  function clear() {
    gesture.current = null;
    setPreview(null);
  }

  React.useLayoutEffect(clear, [active, busy, revision, extent?.width, extent?.height]);

  function pointer(box, frame, resize) {
    return {
      onPointerDown(event) {
        if (!commit || busy || !extent?.width || !extent?.height || !event.isPrimary || event.button !== 0) return;
        const target = event.currentTarget;
        dragged.current = null;
        const xScale = dimensions.widthEmu / extent.width;
        const yScale = dimensions.heightEmu / extent.height;
        gesture.current = { target, frame, xScale, yScale, x: event.clientX, y: event.clientY,
          id: event.pointerId, revision };
        if (!resize) target.focus({ preventScroll: true });
        target.setPointerCapture(event.pointerId);
      },
      onPointerMove(event) {
        const drag = gesture.current;
        if (!drag || drag.target !== event.currentTarget || drag.id !== event.pointerId || drag.revision !== revision) return;
        const x = event.clientX - drag.x;
        const y = event.clientY - drag.y;
        if (!drag.next && Math.hypot(x, y) < 4) return;
        drag.next = offsetFrame(drag.frame, x * drag.xScale, y * drag.yScale, resize, dimensions, box.picture);
        setPreview({ id: box.id, frame: drag.next });
      },
      onPointerUp(event) {
        const drag = gesture.current;
        if (!drag || drag.target !== event.currentTarget || drag.id !== event.pointerId) return;
        clear();
        if (drag.next) {
          dragged.current = drag.target;
          if (drag.revision === revision && !busy && active) commit(box, drag.next);
        }
      },
      onPointerCancel: clear,
      onLostPointerCapture: clear,
    };
  }

  function nudge(event, box, frame, resize) {
    const vector = vectors[event.key];
    if (!vector || event.nativeEvent.isComposing || event.keyCode === 229 || event.ctrlKey || event.metaKey
      || (resize ? event.altKey : !event.altKey)) return false;
    event.preventDefault();
    event.stopPropagation();
    if (!commit || !extent?.width || !extent?.height || busy) return true;
    const pixels = event.shiftKey ? 10 : 1;
    commit(box, offsetFrame(frame, vector[0] * pixels * dimensions.widthEmu / extent.width,
      vector[1] * pixels * dimensions.heightEmu / extent.height, resize, dimensions, box.picture));
    return true;
  }

  return { nudge, pointer, preview, clear, dragged };
}
