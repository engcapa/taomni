import { useLayoutEffect, useRef, useState, type PointerEvent, type ReactNode } from "react";

const WIDTH = 38;
const HEIGHT = 32;
const INSET = 8;
type Position = { x: number; y: number };
const clamp = (value: number) => Math.max(0, Math.min(1, value));

function loadPosition(storageKey: string, defaultY: number): Position {
  try {
    const value = JSON.parse(localStorage.getItem(storageKey) ?? "null");
    if (value && Number.isFinite(value.x) && Number.isFinite(value.y)) {
      return { x: clamp(value.x), y: clamp(value.y) };
    }
  } catch { /* A blocked or stale preference must not hide the entry. */ }
  return { x: 1, y: defaultY };
}

/** A small entry inside the terminal; dragging never sends terminal input. */
export function FloatingToolButton({ onOpen, testId, storageKey, defaultY, label, hint, children }: {
  onOpen: () => void;
  testId: string;
  storageKey: string;
  defaultY: number;
  label: string;
  hint: string;
  children: ReactNode;
}) {
  const buttonRef = useRef<HTMLButtonElement>(null);
  const [position, setPosition] = useState(() => loadPosition(storageKey, defaultY));
  const [bounds, setBounds] = useState({ width: 0, height: 0 });
  const [dragging, setDragging] = useState(false);
  const suppressClick = useRef(false);
  const dragRef = useRef<{
    id: number; x: number; y: number; position: Position; moved: boolean;
  } | null>(null);
  const positionRef = useRef(position);
  const availableWidth = Math.max(0, bounds.width - WIDTH - INSET * 2);
  const availableHeight = Math.max(0, bounds.height - HEIGHT - INSET * 2);

  useLayoutEffect(() => {
    const parent = buttonRef.current?.parentElement;
    if (!parent) return;
    const measure = () => setBounds({ width: parent.clientWidth, height: parent.clientHeight });
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(parent);
    return () => observer.disconnect();
  }, []);

  function finishDrag(event: PointerEvent<HTMLButtonElement>, cancelled = false) {
    const drag = dragRef.current;
    if (!drag || drag.id !== event.pointerId) return;
    dragRef.current = null;
    setDragging(false);
    suppressClick.current = cancelled || drag.moved;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    if (cancelled) {
      positionRef.current = drag.position;
      setPosition(drag.position);
    } else if (drag.moved) {
      try { localStorage.setItem(storageKey, JSON.stringify(positionRef.current)); }
      catch { /* Keep the usable in-memory position when storage is unavailable. */ }
    }
  }

  return (
    <button
      ref={buttonRef}
      type="button"
      data-testid={testId}
      data-dragging={dragging || undefined}
      aria-label={label}
      title={hint}
      className="absolute z-[var(--taomni-z-docked-overlay)] flex flex-col items-center justify-center rounded-md border shadow-sm opacity-65 hover:opacity-100 focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-[var(--taomni-accent)]"
      style={{
        width: WIDTH, height: HEIGHT,
        left: Math.min(INSET, Math.max(0, bounds.width - WIDTH)) + position.x * availableWidth,
        top: Math.min(INSET, Math.max(0, bounds.height - HEIGHT)) + position.y * availableHeight,
        background: "var(--taomni-chrome-bg)", color: "var(--taomni-text-muted)",
        borderColor: "var(--taomni-divider)", cursor: dragging ? "grabbing" : "grab",
        touchAction: "none", userSelect: "none",
      }}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.preventDefault();
        event.stopPropagation();
        suppressClick.current = false;
        dragRef.current = {
          id: event.pointerId, x: event.clientX, y: event.clientY, position, moved: false,
        };
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event) => {
        const drag = dragRef.current;
        if (!drag || drag.id !== event.pointerId) return;
        const dx = event.clientX - drag.x;
        const dy = event.clientY - drag.y;
        if (!drag.moved && Math.hypot(dx, dy) < 5) return;
        drag.moved = true;
        setDragging(true);
        const next = {
          x: clamp(drag.position.x + dx / (availableWidth || 1)),
          y: clamp(drag.position.y + dy / (availableHeight || 1)),
        };
        positionRef.current = next;
        setPosition(next);
      }}
      onPointerUp={(event) => finishDrag(event)}
      onPointerCancel={(event) => finishDrag(event, true)}
      onLostPointerCapture={(event) => finishDrag(event, true)}
      onMouseDown={(event) => event.stopPropagation()}
      onContextMenu={(event) => { event.preventDefault(); event.stopPropagation(); }}
      onClick={(event) => {
        event.stopPropagation();
        if (suppressClick.current && event.detail !== 0) {
          suppressClick.current = false;
          return;
        }
        onOpen();
      }}
    >
      {children}
    </button>
  );
}
