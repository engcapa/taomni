import { useCallback, useEffect, useRef, useState } from "react";
import { Fullscreen, Maximize2, Maximize, Menu as MenuIcon, Minimize, Minimize2, Pin, PinOff, Power, ShieldAlert } from "lucide-react";
import { useT } from "../../../../src/lib/vnc/viewerHost";

/**
 * Brief dwell before sliding out the toolbar so moving the pointer across the
 * top edge toward a remote titlebar or tab strip never opens the toolbar in front
 * of the user's click.
 */
export const VNC_TOOLBAR_SHOW_MS = 120;
/**
 * Delay before an unpinned toolbar slides away once the pointer is off both
 * the top edge and the toolbar. RealVNC Viewer starts hiding as soon as the
 * pointer leaves (measured 2026-10-01); the few milliseconds only bridge the
 * hand-over from the edge strip to the toolbar sliding in under the pointer.
 */
export const VNC_TOOLBAR_HIDE_MS = 50;
/** Slide in/out duration (kept compact so hover-dwell + slide completes smoothly). */
const VNC_TOOLBAR_SLIDE_MS = 180;
/**
 * Height of the top-center trigger strip in device pixels. Because the hotzone
 * uses pointer-events: none and observes pointer coordinates on the VNC container,
 * clicks and drags along the entire top strip always reach the remote canvas.
 */
const VNC_TOOLBAR_EDGE_DEVICE_PX = 6;

export interface VncFullScreenToolbarProps {
  scaledTo100: boolean;
  viewOnly: boolean;
  maximized: boolean;
  fullScreen: boolean;
  onToggleMaximize: () => void;
  onToggleFullScreen?: () => void;
  onToggleScale: () => void;
  onSendCtrlAltDel: () => void;
  onOpenMenu: (x: number, y: number) => void;
  onEndSession: () => void;
}

const ICON_BUTTON: React.CSSProperties = {
  width: 30,
  flexShrink: 0,
  height: 30,
  display: "inline-flex",
  alignItems: "center",
  justifyContent: "center",
  borderRadius: 4,
  border: "none",
  background: "transparent",
  color: "var(--taomni-text, #eee)",
  cursor: "pointer",
};

/**
 * RealVNC Viewer's floating toolbar: hidden until the pointer rests at the
 * top-center edge, slides out at the top centre, hides again after the
 * pointer leaves unless pinned (VNC-VIEW-002). The trigger strip never intercepts
 * pointer events so the remote window's top bar remains directly clickable.
 */
export function VncFullScreenToolbar(props: VncFullScreenToolbarProps) {
  const t = useT();
  const [shown, setShown] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [focused, setFocused] = useState(false);
  const hotzoneRef = useRef<HTMLDivElement>(null);
  const toolbarRef = useRef<HTMLDivElement>(null);
  const showTimerRef = useRef<number | null>(null);
  const hideTimerRef = useRef<number | null>(null);
  const inHotzoneRef = useRef(false);
  const inToolbarRef = useRef(false);
  const pinnedRef = useRef(pinned);
  pinnedRef.current = pinned;

  const cancelShow = useCallback(() => {
    if (showTimerRef.current !== null) {
      window.clearTimeout(showTimerRef.current);
      showTimerRef.current = null;
    }
  }, []);

  const cancelHide = useCallback(() => {
    if (hideTimerRef.current !== null) {
      window.clearTimeout(hideTimerRef.current);
      hideTimerRef.current = null;
    }
  }, []);

  const scheduleShow = useCallback(() => {
    cancelHide();
    if (showTimerRef.current !== null) return;
    showTimerRef.current = window.setTimeout(() => {
      showTimerRef.current = null;
      setShown(true);
    }, VNC_TOOLBAR_SHOW_MS);
  }, [cancelHide]);

  const scheduleHide = useCallback(() => {
    cancelShow();
    cancelHide();
    hideTimerRef.current = window.setTimeout(() => {
      hideTimerRef.current = null;
      setShown(false);
    }, VNC_TOOLBAR_HIDE_MS);
  }, [cancelHide, cancelShow]);

  useEffect(() => () => {
    cancelShow();
    cancelHide();
  }, [cancelHide, cancelShow]);

  // Observe pointer coordinates on the VNC container without blocking the canvas
  // underneath the top edge.
  useEffect(() => {
    const hotzone = hotzoneRef.current;
    const container = hotzone?.parentElement;
    if (!hotzone || !container) return;

    const onPointerMove = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (target && toolbarRef.current?.contains(target)) {
        inToolbarRef.current = true;
        cancelShow();
        cancelHide();
        return;
      }
      const rect = hotzone.getBoundingClientRect();
      const insideHotzone = rect.width > 0
        && rect.height > 0
        && event.clientX >= rect.left
        && event.clientX <= rect.right
        && event.clientY >= rect.top
        && event.clientY <= rect.bottom;

      if (insideHotzone && event.buttons === 0) {
        if (!inHotzoneRef.current) {
          inHotzoneRef.current = true;
          scheduleShow();
        } else {
          cancelHide();
        }
        return;
      }

      if (inHotzoneRef.current) {
        inHotzoneRef.current = false;
        cancelShow();
        if (!pinnedRef.current && !inToolbarRef.current) scheduleHide();
      } else if (event.buttons !== 0) {
        cancelShow();
      }
    };

    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (target && toolbarRef.current?.contains(target)) return;
      // Clicking directly on the remote canvas dismisses an unpinned bar.
      cancelShow();
      if (!pinnedRef.current) {
        cancelHide();
        setShown(false);
      }
    };

    const onPointerLeave = () => {
      inHotzoneRef.current = false;
      inToolbarRef.current = false;
      cancelShow();
      if (!pinnedRef.current) scheduleHide();
    };

    container.addEventListener("pointermove", onPointerMove);
    container.addEventListener("pointerdown", onPointerDown);
    container.addEventListener("pointerleave", onPointerLeave);
    return () => {
      container.removeEventListener("pointermove", onPointerMove);
      container.removeEventListener("pointerdown", onPointerDown);
      container.removeEventListener("pointerleave", onPointerLeave);
    };
  }, [cancelHide, cancelShow, scheduleHide, scheduleShow]);

  const visible = shown || pinned || focused;
  const button = (testId: string, label: string, icon: React.ReactNode, onClick: (event: React.MouseEvent<HTMLButtonElement>) => void) => (
    <button
      type="button"
      data-testid={testId}
      title={label}
      aria-label={label}
      style={ICON_BUTTON}
      className="hover:bg-[var(--taomni-hover)]"
      onClick={onClick}
    >
      {icon}
    </button>
  );

  return (
    <>
      {/* Non-blocking top-center trigger marker; pointer events pass through to the canvas. */}
      <div
        ref={hotzoneRef}
        data-testid="vnc-fullscreen-hotzone"
        aria-hidden="true"
        style={{
          position: "absolute",
          top: 0,
          left: "50%",
          transform: "translateX(-50%)",
          width: "min(240px, 50%)",
          height: VNC_TOOLBAR_EDGE_DEVICE_PX / (window.devicePixelRatio || 1),
          zIndex: "var(--taomni-z-sticky, 100)",
          pointerEvents: "none",
        }}
        onPointerEnter={() => {
          inHotzoneRef.current = true;
          scheduleShow();
        }}
        onPointerLeave={() => {
          inHotzoneRef.current = false;
          cancelShow();
          if (!pinned && !inToolbarRef.current) scheduleHide();
        }}
      />
      <div
        ref={toolbarRef}
        data-testid="vnc-fullscreen-toolbar"
        data-visible={visible ? "true" : "false"}
        role="toolbar"
        aria-label={t("vnc.fullScreenToolbar")}
        // Keep mouse actions from trapping keyboard focus on a hidden bar.
        // Tab focus still holds the controls open until focus leaves.
        onMouseDown={(event) => { if (event.button === 0) event.preventDefault(); }}
        onFocus={() => setFocused(true)}
        onBlur={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget)) setFocused(false);
        }}
        onPointerEnter={() => {
          inToolbarRef.current = true;
          cancelShow();
          cancelHide();
        }}
        onPointerLeave={() => {
          inToolbarRef.current = false;
          if (!pinned && !inHotzoneRef.current) scheduleHide();
        }}
        style={{
          position: "absolute",
          top: 0,
          left: "50%",
          transform: `translate(-50%, ${visible ? "0" : "-100%"})`,
          transition: `transform ${VNC_TOOLBAR_SLIDE_MS}ms ease-out`,
          zIndex: "var(--taomni-z-docked-overlay, 500)",
          pointerEvents: visible ? "auto" : "none",
          display: "flex",
          maxWidth: "100%",
          overflowX: "auto",
          gap: 4,
          padding: "4px 8px",
          background: "var(--taomni-panel-bg)",
          color: "var(--taomni-text)",
          border: "1px solid var(--taomni-divider)",
          borderTop: "none",
          borderRadius: "0 0 8px 8px",
          boxShadow: "var(--taomni-shadow-md)",
        }}
      >
        {!props.fullScreen && button("vnc-bar-maximize",
          props.maximized ? t("rdp.restore") : t("rdp.maximize"),
          props.maximized ? <Minimize2 size={16} /> : <Maximize2 size={16} />,
          props.onToggleMaximize)}
        {props.onToggleFullScreen && button("vnc-bar-fullscreen",
          props.fullScreen ? t("vnc.exitFullScreen") : t("vnc.fullScreen"),
          props.fullScreen ? <Minimize2 size={16} /> : <Fullscreen size={16} />,
          props.onToggleFullScreen)}
        {button(
          "vnc-fs-scale",
          props.scaledTo100 ? t("vnc.scaleAutomatically") : t("vnc.scaleTo100"),
          props.scaledTo100 ? <Minimize size={16} /> : <Maximize size={16} />,
          props.onToggleScale,
        )}
        {!props.viewOnly && button("vnc-fs-cad", t("vnc.sendCtrlAltDel"), <ShieldAlert size={16} />, props.onSendCtrlAltDel)}
        {button("vnc-fs-menu", t("vnc.sessionMenu"), <MenuIcon size={16} />, (event) => {
          const rect = event.currentTarget.getBoundingClientRect();
          props.onOpenMenu(rect.left, rect.bottom + 4);
        })}
        {button(
          "vnc-fs-pin",
          pinned ? t("vnc.unpinToolbar") : t("vnc.pinToolbar"),
          pinned ? <PinOff size={16} /> : <Pin size={16} />,
          () => setPinned((value) => !value),
        )}
        {button("vnc-fs-end", t("vnc.endSession"), <Power size={16} />, props.onEndSession)}
      </div>
    </>
  );
}
